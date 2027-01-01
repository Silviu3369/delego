//! Sources that sync, in Core (M9 T9.7; ADR-036, architecture.md §13.6): `source.add`,
//! `source.list`, `source.get`, `source.sync` and `source.remove`, and the sync itself.
//!
//! - **Adding** a source widens what Delego reads and keeps, so it is completed only in the
//!   desktop's native confirmation (or `ctl` in development builds), which names the account,
//!   its repository, the branch, the folder and the class (ADR-036, 1). Only an account of a
//!   connector that syncs folders may be named. Nothing is sent before the source is recorded;
//!   its first sync follows at once.
//! - **A sync** is Core's alone: no agent, no run, no model call, and no tool starts one (2). Its
//!   row is committed before the first request (`ledger::begin_sync`), at most one per source at
//!   a time; syncs of different sources may run side by side. It runs on its own thread, so a
//!   slow answer or a write to disk holds nothing else of Core.
//! - **Its order** is ADR-036's (3): the branch (with the `etag` of the last complete sync), the
//!   repository's own id, the folder, its whole listing, then only the files whose id differs
//!   from the one kept. The `etag` and the folder's tree are used only after a complete sync (9).
//! - **Each file** is stored with the content store's discipline (staging, hash, rename) and then
//!   kept by the ledger in one transaction with its passages and its event (9). Removals come
//!   only from a whole listing, after every file of it was kept. A file read and found not to be
//!   text is refused, and not read again while its id stays the same (5).
//! - **A PDF, Word or Excel file** is opened by the reader (M10 T10.7; ADR-037), which takes up
//!   to a few minutes, on another thread. What the reader refuses is read again only by another
//!   version of it, or, when the reader itself failed, at a sync the person starts; then also a
//!   folder that did not change is listed. A file that could not be read this time, for a reason
//!   that may not be its own, ends the sync incomplete: nothing is refused or removed for it.
//! - **Before each request** the sync asks whether it may go on: the source still active, its
//!   account not removed and waiting for no token, and no rate limit to wait for (11). Another
//!   source's sync may have been refused or limited meanwhile.
//! - **It ends** complete, with the source's last state, or incomplete with why. Delego tries
//!   none again by itself (10). A Core that stops while one runs closes it as interrupted when it
//!   starts again (`close_interrupted`), before any other sync; what it wrote is whole and stays.
//! - **Removing** a source narrows, so any client may: its documents are marked removed, a
//!   running sync ends, nothing is deleted (13).

use crate::reading::InHand;
use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::document::refusal_words;
use delego_domain::{
    Clock, DataClass, DocumentRemovalId, EventId, SourceId, SyncId, SyncSourceId, SystemIds,
    Timestamp, WorkspaceId,
};
use delego_ledger::sync_sources::{
    self as syncing, NewSyncSource, SkippedFile, SyncEnd, SyncRecord, SyncSourceRecord, SyncStart,
    SyncStartedBy, SyncStatus, SyncStop, SyncedState, UnderSync,
};
use delego_ledger::synced_files::{
    self as files, ReadingNow, RefusedBy, RefusedBytes, RemovalReason, SyncedFile, SyncedFileRecord,
};
use delego_ledger::{self as ledger, LedgerError};
use delego_observability::failpoint;
use delego_protocol::{
    ErrorCode, Message, SameContentView, SkippedFileView, SourceAdd, SourceAdded, SourceGet,
    SourceListing, SourceRemove, SourceRemoved, SourceShown, SourceSync, SourceSyncStarted,
    SourceView, SyncChangeView, SyncView, SyncedFromView,
};
use delego_secrets::{CredentialRef, CredentialStore};
use delego_storage::Database;
use delego_storage::documents::{NewPassage, NewReading};
use delego_tools::connectors::listing::{ListedFile, Listing};
use delego_tools::connectors::{
    FileRead, FolderTree, Head, HeadAt, ReadStop, Reading, RepositoryReader, connector,
};
use delego_tools::documents::{DocumentType, Documents, NotRead, NotTaken, ReadsDocuments};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

pub type Refusal = (ErrorCode, String);

/// Failpoints of a sync (recovery tests, development builds only).
pub mod failpoints {
    /// A file's content is stored and not yet kept: a Core killed here leaves bytes no row
    /// refers to, which its next start removes.
    pub const FILE_STORED: &str = "sync.file_stored";
    /// A file's transaction is committed; the sync goes on with the next.
    pub const FILE_KEPT: &str = "sync.file_kept";
}

/// How many syncs `source.get` shows.
const SYNCS_SHOWN: usize = 20;

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// A ledger refusal as clients get it. `InvalidOperation` is the request's fault when `state` is
/// false, and the source's state's when it is true.
fn refusal(error: LedgerError, state: bool) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) if state => (ErrorCode::Conflict, reason),
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        LedgerError::UnknownSyncSource | LedgerError::UnknownAccount => {
            (ErrorCode::NotFound, error.to_string())
        }
        LedgerError::SourcesOverlap(_) | LedgerError::AnotherRepository => {
            (ErrorCode::Conflict, error.to_string())
        }
        other => internal(other),
    }
}

fn now() -> Timestamp {
    crate::clock::SystemClock.now()
}

/// What a sync needs of Core: shared, so it runs on its own thread.
#[derive(Clone)]
pub struct Syncing {
    pub database: Arc<Database>,
    pub workspace: WorkspaceId,
    /// The data directory: its content store holds the synced files' bytes.
    pub data: PathBuf,
    /// Read once per sync for its account's token, which never leaves the sync.
    pub credentials: Arc<dyn CredentialStore>,
    /// Core's reader of PDF, Word and Excel files.
    pub reads: Arc<dyn ReadsDocuments>,
    /// What Core reads for the person; a sync looks there whether Core stops for an update.
    pub in_hand: Arc<InHand>,
}

/// Closes every sync a stopped Core left running (ADR-036, 2): called when Core starts, before
/// any sync can begin.
pub fn close_interrupted(database: &Database) {
    match syncing::close_interrupted_syncs(database, SystemIds, now()) {
        Ok(closed) if !closed.is_empty() => {
            tracing::info!(
                syncs = closed.len(),
                "syncs left running closed as interrupted"
            );
        }
        Ok(_) => {}
        Err(error) => tracing::error!(%error, "closing the interrupted syncs"),
    }
}

/// The person entered a new token for `account` (ADR-036, 11): its sources may sync again. No
/// sync starts by itself.
pub fn account_has_new_token(database: &Database, workspace: WorkspaceId, account: &str) {
    let event = EventId::new(&mut SystemIds);
    if let Err(error) = syncing::account_has_new_token(database, workspace, account, event, now()) {
        tracing::error!(%error, "an account's sources after its new token");
    }
}

// ---------------------------------------------------------------------------------------------
// The commands
// ---------------------------------------------------------------------------------------------

/// `source.add`, once confirmed: the source, and its first sync begun.
pub fn add(syncs: &Syncing, add: &SourceAdd, by: &str) -> Result<Message, Refusal> {
    let data_class = DataClass::parse(&add.data_class).ok_or_else(|| {
        (
            ErrorCode::InvalidBody,
            format!(
                "unknown data class `{}`: PUBLIC, INTERNAL or CONFIDENTIAL",
                add.data_class
            ),
        )
    })?;
    let account = {
        let reader = syncs.database.reader().map_err(internal)?;
        ledger::account(&reader, &add.account_id)
            .map_err(|error| refusal(error, false))?
            .filter(|account| {
                account.removed_at.is_none() && account.workspace_id == syncs.workspace.to_string()
            })
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no active account `{}`", add.account_id),
                )
            })?
    };
    if !connector(&account.connector).is_some_and(|info| info.syncs_folders) {
        return Err((
            ErrorCode::InvalidBody,
            "this account's connector does not sync folders: name an account of a repository"
                .to_string(),
        ));
    }
    let source = syncing::add_sync_source(
        &syncs.database,
        syncs.workspace,
        NewSyncSource {
            id: SyncSourceId::new(&mut SystemIds),
            name: add.name.clone(),
            account_id: add.account_id.clone(),
            branch: add.branch.clone(),
            folder: add.folder.clone(),
            data_class,
            by: by.to_string(),
        },
        EventId::new(&mut SystemIds),
        now(),
    )
    .map_err(|error| refusal(error, false))?;
    let (sync, not_started) = match begin(syncs, &source.id, SyncStartedBy::Added) {
        Ok(sync) => (Some(sync), None),
        Err((_, reason)) => (None, Some(reason)),
    };
    let reader = syncs.database.reader().map_err(internal)?;
    Ok(Message::SourceAdded(Box::new(SourceAdded {
        source: source_view(&reader, syncs.workspace, source)?,
        sync: sync
            .map(|sync| sync_view(&reader, syncs.workspace, sync))
            .transpose()?,
        not_started,
    })))
}

/// `source.list`: the active sources, each with its latest sync.
pub fn list(syncs: &Syncing) -> Result<Message, Refusal> {
    let reader = syncs.database.reader().map_err(internal)?;
    let sources = syncing::sync_sources(&reader, syncs.workspace).map_err(internal)?;
    let sources = sources
        .into_iter()
        .map(|source| source_view(&reader, syncs.workspace, source))
        .collect::<Result<_, _>>()?;
    Ok(Message::SourceListing(SourceListing { sources }))
}

/// `source.get`: one source, also a removed one, with its latest syncs and what the latest
/// changed.
pub fn get(syncs: &Syncing, get: &SourceGet) -> Result<Message, Refusal> {
    let reader = syncs.database.reader().map_err(internal)?;
    let source = syncing::sync_source(&reader, syncs.workspace, &get.sync_source_id)
        .map_err(internal)?
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no source `{}`", get.sync_source_id),
            )
        })?;
    let records =
        syncing::syncs(&reader, syncs.workspace, &source.id, SYNCS_SHOWN).map_err(internal)?;
    let (changes, same_content) = match records.first() {
        Some(latest) => (
            files::sync_changes(&reader, syncs.workspace, &latest.id)
                .map_err(internal)?
                .into_iter()
                .map(|change| SyncChangeView {
                    path: change.path,
                    change: change.change.as_str().to_string(),
                    source_id: change.source_id,
                    version: change.version,
                    removal_id: change.removal_id,
                    reason: change.reason.map(|reason| reason.as_str().to_string()),
                    refusal: change.refusal.as_ref().map(refusal_words),
                })
                .collect(),
            files::same_content_in_sync(&reader, syncs.workspace, &latest.id)
                .map_err(internal)?
                .into_iter()
                .map(|(removed, new)| SameContentView { removed, new })
                .collect(),
        ),
        None => (Vec::new(), Vec::new()),
    };
    let kept = files::synced_files(&reader, syncs.workspace, &source.id).map_err(internal)?;
    let with_document = || kept.iter().filter(|file| file.blob_id.is_some());
    let documents = with_document()
        .filter(|file| file.removed.is_none())
        .count();
    let removed_documents = with_document()
        .filter(|file| file.removed.is_some())
        .count();
    let syncs_shown = records
        .into_iter()
        .map(|sync| sync_view(&reader, syncs.workspace, sync))
        .collect::<Result<_, _>>()?;
    Ok(Message::SourceShown(Box::new(SourceShown {
        source: source_view(&reader, syncs.workspace, source)?,
        syncs: syncs_shown,
        changes,
        same_content,
        documents: u32::try_from(documents).unwrap_or(u32::MAX),
        removed_documents: u32::try_from(removed_documents).unwrap_or(u32::MAX),
    })))
}

/// `source.sync`: "Sync now". Refused with nothing sent while the source's account waits, before
/// a rate limit's time, and while a sync of the source runs.
pub fn sync(syncs: &Syncing, sync: &SourceSync) -> Result<Message, Refusal> {
    let started = begin(syncs, &sync.sync_source_id, SyncStartedBy::OnDemand)?;
    let reader = syncs.database.reader().map_err(internal)?;
    Ok(Message::SourceSyncStarted(SourceSyncStarted {
        sync: sync_view(&reader, syncs.workspace, started)?,
    }))
}

/// `source.remove` (ADR-036, 13): narrows, so any client may.
pub fn remove(syncs: &Syncing, remove: &SourceRemove, by: &str) -> Result<Message, Refusal> {
    let removed = syncing::remove_sync_source(
        &syncs.database,
        syncs.workspace,
        &remove.sync_source_id,
        by,
        SystemIds,
        now(),
    )
    .map_err(|error| refusal(error, true))?;
    let reader = syncs.database.reader().map_err(internal)?;
    Ok(Message::SourceRemoved(SourceRemoved {
        source: source_view(&reader, syncs.workspace, removed.source)?,
        documents: u32::try_from(removed.documents).unwrap_or(u32::MAX),
    }))
}

/// Begins a sync of `source` and runs it on its own thread: its record as it began.
pub fn begin(
    syncs: &Syncing,
    source: &str,
    started_by: SyncStartedBy,
) -> Result<SyncRecord, Refusal> {
    let start = syncing::begin_sync(
        &syncs.database,
        syncs.workspace,
        source,
        SyncId::new(&mut SystemIds),
        started_by,
        EventId::new(&mut SystemIds),
        now(),
    )
    .map_err(|error| refusal(error, true))?;
    let record = start.sync.clone();
    drive(syncs, start).map_err(internal)?;
    Ok(record)
}

/// Runs the sync `start` began, on its own thread: on demand, once a source is added, or for a
/// routine's firing that began it (M9 T9.7). A thread that cannot start ends the sync at once,
/// incomplete; a Core that stops before it starts leaves the sync to `close_interrupted`.
pub fn drive(syncs: &Syncing, start: SyncStart) -> Result<(), String> {
    let id = start.sync.id.clone();
    let running = syncs.clone();
    let spawned = std::thread::Builder::new()
        .name("sync".to_string())
        .spawn(move || run(&running, start));
    if let Err(error) = spawned {
        // The sync is recorded and cannot run: it ends at once, incomplete.
        let end = SyncEnd::Incomplete {
            because: SyncStop::Failed,
            detail: "Delego could not start the sync".to_string(),
        };
        let under = under(syncs.workspace, &id);
        if let Err(ended) = syncing::end_sync(&syncs.database, under, end) {
            tracing::error!(%ended, "a sync that could not start");
        }
        return Err(error.to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------------------------

/// Names where synced documents come from, each source read once (M9 T9.8, T9.9).
pub(crate) struct SourceNames<'a> {
    reader: &'a delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    known: BTreeMap<String, String>,
}

impl<'a> SourceNames<'a> {
    pub(crate) fn new(
        reader: &'a delego_storage::rusqlite::Connection,
        workspace: WorkspaceId,
    ) -> SourceNames<'a> {
        SourceNames {
            reader,
            workspace,
            known: BTreeMap::new(),
        }
    }

    /// The source and the path there of the document of `origin`; `None` for one added by hand
    /// or through the inbox. A source removed from Delego is still named, as its record is kept.
    pub(crate) fn synced_from(&mut self, origin: &str) -> Result<Option<SyncedFromView>, Refusal> {
        let Some(synced) = origin.strip_prefix("sync:") else {
            return Ok(None);
        };
        let (id, path) = synced.split_once('/').unwrap_or(("", synced));
        let source = match self.known.get(id) {
            Some(name) => name.clone(),
            None => {
                let name = syncing::sync_source(self.reader, self.workspace, id)
                    .map_err(internal)?
                    .map_or_else(
                        || "a source no longer known".to_string(),
                        |record| record.name,
                    );
                self.known.insert(id.to_string(), name.clone());
                name
            }
        };
        Ok(Some(SyncedFromView {
            source,
            path: path.to_string(),
        }))
    }
}

/// [`SourceNames::synced_from`] of one document.
pub(crate) fn synced_from(
    reader: &delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    origin: &str,
) -> Result<Option<SyncedFromView>, Refusal> {
    SourceNames::new(reader, workspace).synced_from(origin)
}

fn source_view(
    reader: &delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    source: SyncSourceRecord,
) -> Result<SourceView, Refusal> {
    let account = ledger::account(reader, &source.account_id).map_err(internal)?;
    let (account_name, repository) = account
        .map(|account| (account.name, account.destination))
        .unwrap_or_default();
    let last_sync = syncing::syncs(reader, workspace, &source.id, 1)
        .map_err(internal)?
        .into_iter()
        .next()
        .map(|sync| sync_view(reader, workspace, sync))
        .transpose()?;
    Ok(SourceView {
        sync_source_id: source.id,
        name: source.name,
        account_id: source.account_id,
        account_name,
        repository,
        branch: source.branch,
        folder: source.folder,
        data_class: source.data_class.as_str().to_string(),
        added_by: source.added_by,
        added_at_ms: source.added_at.unix_millis(),
        repository_id: source.repository_id,
        account_removed: source.account_removed,
        waits_for_account: source.waits_for_account,
        not_before_ms: source.not_before.map(Timestamp::unix_millis),
        removed_at_ms: source.removed_at.map(Timestamp::unix_millis),
        last_sync,
    })
}

fn sync_view(
    reader: &delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    sync: SyncRecord,
) -> Result<SyncView, Refusal> {
    let mut changes = BTreeMap::new();
    for change in files::sync_changes(reader, workspace, &sync.id).map_err(internal)? {
        *changes
            .entry(change.change.as_str().to_string())
            .or_insert(0u32) += 1;
    }
    let mut skipped = BTreeMap::new();
    let mut skipped_files = Vec::new();
    if let Some(left_out) = &sync.skipped {
        for (reason, count) in &left_out.counts {
            skipped.insert(
                reason.as_str().to_string(),
                u32::try_from(*count).unwrap_or(u32::MAX),
            );
        }
        if left_out.other_types > 0 {
            skipped.insert(
                "OTHER_TYPE".to_string(),
                u32::try_from(left_out.other_types).unwrap_or(u32::MAX),
            );
        }
        skipped_files = left_out
            .first
            .iter()
            .map(|file| SkippedFileView {
                path: file.path.clone(),
                reason: file.reason.as_str().to_string(),
                refusal: file.refusal.as_ref().map(refusal_words),
            })
            .collect();
    }
    Ok(SyncView {
        sync_id: sync.id,
        number: sync.number,
        started_by: sync.started_by.as_str().to_string(),
        status: sync.status.as_str().to_string(),
        found: sync.found.map(|found| found.as_str().to_string()),
        because: sync.because.map(|because| because.as_str().to_string()),
        detail: sync.detail,
        commit_id: sync.commit_id,
        changes,
        skipped,
        skipped_files,
        started_at_ms: sync.started_at.unix_millis(),
        ended_at_ms: sync.ended_at.map(Timestamp::unix_millis),
    })
}

// ---------------------------------------------------------------------------------------------
// The sync
// ---------------------------------------------------------------------------------------------

/// Each write of a sync: its own event id, at the time it is made.
fn under(workspace: WorkspaceId, sync: &str) -> UnderSync {
    UnderSync {
        workspace,
        sync: sync.to_string(),
        event: EventId::new(&mut SystemIds),
        now: now(),
    }
}

/// Why a sync stopped before its end was decided.
enum Stopped {
    /// The service, the check before a request, or the reading said so.
    Read(ReadStop),
    /// The ledger refused a write: the source was removed, the sync closed, or a rule.
    Ledger(LedgerError),
    /// A file's bytes could not be stored.
    Store(String),
    /// The file at this path was not read this time, in words for the person.
    NotNow(String, String),
}

impl From<ReadStop> for Stopped {
    fn from(stop: ReadStop) -> Stopped {
        Stopped::Read(stop)
    }
}

impl From<LedgerError> for Stopped {
    fn from(error: LedgerError) -> Stopped {
        Stopped::Ledger(error)
    }
}

/// The reader as this build runs it: the service's API, or in a development build the fake that
/// [`crate::tools::DEV_REPOSITORY_API`] names, under loopback rules.
fn reader() -> Result<RepositoryReader, String> {
    let clock: Arc<dyn Clock> = Arc::new(crate::clock::SystemClock);
    #[cfg(feature = "dev-fakes")]
    if let Ok(api) = std::env::var(crate::tools::DEV_REPOSITORY_API) {
        return RepositoryReader::with_api(
            &api,
            delego_models::egress::EgressRules::loopback(),
            delego_tools::connectors::reader_limits(),
            Arc::new(delego_models::egress::SystemLookup),
            clock,
        );
    }
    RepositoryReader::new(clock)
}

/// Runs one sync to its end on this thread, and records the end.
fn run(syncs: &Syncing, start: SyncStart) {
    let id = start.sync.id.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let end = match runtime {
        Ok(runtime) => runtime.block_on(sync_to_end(syncs, &start)),
        Err(error) => {
            tracing::error!(%error, "a sync's runtime");
            SyncEnd::Incomplete {
                because: SyncStop::Failed,
                detail: "Delego could not run the sync".to_string(),
            }
        }
    };
    let because = match &end {
        SyncEnd::Incomplete { because, .. } => Some(because.as_str()),
        SyncEnd::RateLimited { .. } => Some(SyncStop::RateLimited.as_str()),
        _ => None,
    };
    match syncing::end_sync(&syncs.database, under(syncs.workspace, &id), end) {
        Ok(record) => tracing::info!(
            sync = %record.id,
            status = record.status.as_str(),
            because,
            "a sync ended"
        ),
        // Removing the source, or its account, ended it already.
        Err(error) => tracing::info!(sync = %id, %error, "a sync ended before its end"),
    }
}

/// The sync's end, whatever stopped it.
async fn sync_to_end(syncs: &Syncing, start: &SyncStart) -> SyncEnd {
    let account = {
        let reader = match syncs.database.reader() {
            Ok(reader) => reader,
            Err(error) => return failed("Delego could not read its database", &error),
        };
        match ledger::account(&reader, &start.source.account_id) {
            Ok(Some(account)) => account,
            Ok(None) => {
                return SyncEnd::Incomplete {
                    because: SyncStop::AccountRemoved,
                    detail: "the source's account is gone".to_string(),
                };
            }
            Err(error) => return failed("Delego could not read the source's account", &error),
        }
    };
    // The token stays in this sync: read here, sent only in its requests' header.
    let token = match syncs
        .credentials
        .resolve(&CredentialRef::new(account.credential_ref.clone()))
    {
        Ok(token) => token,
        Err(_) => {
            return SyncEnd::Incomplete {
                because: SyncStop::Account,
                detail: "the account's token is not stored on this computer: enter it again"
                    .to_string(),
            };
        }
    };
    let reader = match reader() {
        Ok(reader) => reader,
        Err(error) => return failed("Delego could not prepare its requests", &error),
    };
    let checking = syncs.clone();
    let source_id = start.source.id.clone();
    let sync_id = start.sync.id.clone();
    let allowed = move || may_go_on(&checking, &source_id, &sync_id);
    let mut reading = match reader.reading(
        &account.destination,
        start.source.repository_id.as_deref(),
        &token,
        &allowed,
    ) {
        Ok(reading) => reading,
        Err(stop) => return SyncEnd::from(stop),
    };
    match steps(syncs, start, &mut reading).await {
        Ok(end) => end,
        Err(Stopped::Read(stop)) => SyncEnd::from(stop),
        Err(Stopped::Ledger(LedgerError::AnotherRepository)) => SyncEnd::Incomplete {
            because: SyncStop::AnotherRepository,
            detail: "another repository answers under the account's name now: nothing of it is \
                     read"
                .to_string(),
        },
        Err(Stopped::Ledger(LedgerError::SourcesOverlap(name))) => SyncEnd::Incomplete {
            because: SyncStop::Overlap,
            detail: format!(
                "this folder overlaps `{name}`, another source of the same repository: a file \
                 has one data class and is kept once"
            ),
        },
        Err(Stopped::Ledger(error)) => failed("Delego could not record what it read", &error),
        Err(Stopped::Store(error)) => failed("Delego could not store a file", &error),
        // The reader's log says why.
        Err(Stopped::NotNow(path, why)) => SyncEnd::Incomplete {
            because: SyncStop::Failed,
            detail: format!("`{path}` was not read: {why}"),
        },
    }
}

fn failed(what: &str, error: &dyn std::fmt::Display) -> SyncEnd {
    tracing::warn!(cause = what, %error, "a sync could not go on");
    SyncEnd::Incomplete {
        because: SyncStop::Failed,
        detail: what.to_string(),
    }
}

/// Asked before each request (ADR-036, 11): the source still active, its account not removed
/// and waiting for no token, no rate limit to wait for, and this sync still the one running.
fn may_go_on(syncs: &Syncing, source: &str, sync: &str) -> Result<(), ReadStop> {
    let stop = |because: SyncStop, detail: &str| Err(ReadStop::new(because, detail));
    let Ok(reader) = syncs.database.reader() else {
        return stop(SyncStop::Failed, "Delego could not read its database");
    };
    let record = match syncing::sync_source(&reader, syncs.workspace, source) {
        Ok(Some(record)) => record,
        Ok(None) => return stop(SyncStop::SourceRemoved, "the person removed the source"),
        Err(_) => return stop(SyncStop::Failed, "Delego could not read the source"),
    };
    if record.removed_at.is_some() {
        return stop(SyncStop::SourceRemoved, "the person removed the source");
    }
    if record.account_removed {
        return stop(
            SyncStop::AccountRemoved,
            "the person removed the source's account",
        );
    }
    if record.waits_for_account {
        return stop(
            SyncStop::Account,
            "the service refused the account's token: no source of the account syncs until a \
             new one is entered",
        );
    }
    if let Some(until) = record.not_before
        && now() < until
    {
        return Err(ReadStop {
            because: SyncStop::RateLimited,
            detail: "the service asked to wait".to_string(),
            until: Some(until),
        });
    }
    let running = syncing::syncs(&reader, syncs.workspace, source, 1)
        .ok()
        .and_then(|latest| latest.into_iter().next())
        .is_some_and(|latest| latest.id == sync && latest.status == SyncStatus::Running);
    if !running {
        return stop(SyncStop::Failed, "the sync was closed while it ran");
    }
    Ok(())
}

/// Whether a sync of the source ever saw its folder: one completed, or one kept a file of it,
/// even if it was cut off afterwards. A folder gone fails only a source that never saw it
/// (ADR-036, 11); once seen, its documents are removed (T9.7's independent review, finding 1).
fn folder_seen(syncs: &Syncing, source: &str, known: &[SyncedFileRecord]) -> Result<bool, Stopped> {
    let reader = syncs
        .database
        .reader()
        .map_err(|error| Stopped::Store(format!("Delego could not read its database: {error}")))?;
    let all = syncing::syncs(&reader, syncs.workspace, source, usize::MAX)?;
    if all.iter().any(|sync| sync.status == SyncStatus::Complete) {
        return Ok(true);
    }
    Ok(!known.is_empty())
}

fn kept_files(syncs: &Syncing, source: &str) -> Result<Vec<SyncedFileRecord>, Stopped> {
    let reader = syncs
        .database
        .reader()
        .map_err(|error| Stopped::Store(format!("Delego could not read its database: {error}")))?;
    Ok(files::synced_files(&reader, syncs.workspace, source)?)
}

/// One sync, in ADR-036's order (3): the branch, the repository, the folder, its whole listing,
/// the files whose bytes are not known. A file read is kept at once; removals only from a whole
/// listing, at the end.
async fn steps(
    syncs: &Syncing,
    start: &SyncStart,
    reading: &mut Reading<'_>,
) -> Result<SyncEnd, Stopped> {
    let source = &start.source;
    let sync = start.sync.id.as_str();
    let known = kept_files(syncs, &source.id)?;
    let reads_now = ReadingNow {
        reader: syncs.reads.version(),
        person: start.sync.started_by != SyncStartedBy::Routine,
    };
    // The last state only from a complete sync (9): after an incomplete one, no shortcut. None
    // either while the folder holds a file that was refused and is worth another reading.
    let last: Option<&SyncedState> = start
        .last
        .as_ref()
        .filter(|_| !known.iter().any(|file| file.to_read_again(reads_now)));
    let head: HeadAt = match reading
        .head(&source.branch, last.and_then(|state| state.etag.as_deref()))
        .await?
    {
        Head::NotModified => return Ok(SyncEnd::NotModified),
        Head::At(head) => head,
    };
    let repository = reading.repository().await?;
    syncing::record_repository(&syncs.database, under(syncs.workspace, sync), &repository)?;
    let tree: Option<FolderTree> = reading.folder(&head, &source.folder).await?;
    let etag = head.etag().map(str::to_string);
    let commit_id = head.commit_id().to_string();
    if let (Some(tree), Some(last)) = (&tree, last)
        && last.tree_id.as_deref() == Some(tree.tree_id())
    {
        return Ok(SyncEnd::SameFolder { commit_id, etag });
    }
    let Some(tree) = tree else {
        if !folder_seen(syncs, &source.id, &known)? {
            return Err(Stopped::Read(ReadStop::new(
                SyncStop::FolderGone,
                "the folder is not on the branch",
            )));
        }
        // The folder was there: each of its documents is removed.
        leave_unlisted(syncs, sync, &known, &Listing::default())?;
        return Ok(SyncEnd::Changed {
            state: SyncedState {
                commit_id,
                tree_id: None,
                etag,
            },
            skipped: Vec::new(),
            other_types: 0,
        });
    };
    let listing = reading.listing(&tree).await?;
    let by_path: BTreeMap<&str, &SyncedFileRecord> = known
        .iter()
        .map(|record| (record.path.as_str(), record))
        .collect();
    let to_read: BTreeSet<&str> = listing
        .to_read(&known, reads_now)
        .into_iter()
        .map(|file| file.path.as_str())
        .collect();
    // What the person is told was left out: also each file that was refused, now or before
    // (ADR-036, 5).
    let mut skipped = listing.skipped.clone();
    for file in &listing.files {
        let record = by_path.get(file.path.as_str()).copied();
        if to_read.contains(file.path.as_str()) {
            let read = reading.file(file).await?;
            match opened(syncs, file, read).await? {
                Opened::Kept(whole) => keep(syncs, sync, file, *whole)?,
                Opened::Refused(why) => {
                    refuse(syncs, sync, file, &why)?;
                    skipped.push(SkippedFile::refused(&file.path, &why));
                }
            }
            continue;
        }
        // Not read: its bytes are known, as refused or as a document's.
        let refused = record.filter(|record| record.refused(&file.blob_id, reads_now));
        if let Some(record) = refused {
            let why = record.refused_bytes();
            skipped.push(SkippedFile::refused(&file.path, &why));
            if has_document(record) {
                refuse(syncs, sync, file, &why)?;
            }
        } else if record.is_some_and(|record| record.removed.is_some()) {
            // A removed file there again with the bytes its document holds: the same document.
            files::bring_back_synced_file(
                &syncs.database,
                under(syncs.workspace, sync),
                &file.path,
                &file.blob_id,
            )?;
        }
    }
    // Removals, only now that the whole listing was kept.
    leave_unlisted(syncs, sync, &known, &listing)?;
    Ok(SyncEnd::Changed {
        state: SyncedState {
            commit_id,
            tree_id: Some(tree.tree_id().to_string()),
            etag,
        },
        skipped,
        other_types: listing.other_types,
    })
}

/// Whether the file has a document that is not removed.
fn has_document(record: &SyncedFileRecord) -> bool {
    record.blob_id.is_some() && record.removed.is_none()
}

/// What a whole listing does not name any more: the documents of its files are removed, and the
/// bytes refused before are forgotten.
fn leave_unlisted(
    syncs: &Syncing,
    sync: &str,
    known: &[SyncedFileRecord],
    listing: &Listing,
) -> Result<(), Stopped> {
    let listed: BTreeMap<&str, &str> = listing
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.blob_id.as_str()))
        .collect();
    for record in known {
        let path = record.path.as_str();
        let now = listed.get(path).copied();
        if now.is_none() && has_document(record) {
            let reason = listing.skipped_because(path);
            remove_file(syncs, sync, path, reason.unwrap_or(RemovalReason::Gone))?;
        }
        // Those refused before this sync; what it refused itself stays remembered.
        if let Some(refused) = record.refused_blob_id.as_deref()
            && now != Some(refused)
        {
            let under = under(syncs.workspace, sync);
            files::forget_refused_bytes(&syncs.database, under, path, refused)?;
        }
    }
    Ok(())
}

/// A file's bytes, once opened.
enum Opened {
    Kept(Box<Whole>),
    Refused(RefusedBytes),
}

/// A file's bytes and what stands in them.
struct Whole {
    bytes: Vec<u8>,
    /// For a PDF, Word or Excel file.
    reading: Option<NewReading>,
    passages: Vec<NewPassage>,
}

/// Opens the bytes the service sent: text as it is, another file with the reader, on a thread of
/// its own, so the connection to the service is kept meanwhile.
async fn opened(syncs: &Syncing, file: &ListedFile, read: FileRead) -> Result<Opened, Stopped> {
    let format = match file.kind {
        DocumentType::File(format) => format,
        DocumentType::Text(_) => {
            return Ok(match read.text {
                None => Opened::Refused(RefusedBytes::NotUtf8),
                Some(text) => Opened::Kept(Box::new(Whole {
                    bytes: read.bytes,
                    reading: None,
                    passages: delego_retrieval::passages_of(&text)
                        .into_iter()
                        .map(NewPassage::from)
                        .collect(),
                })),
            });
        }
    };
    if syncs.in_hand.is_closed() {
        let why = "Delego is stopping to install an update".to_string();
        return Err(Stopped::NotNow(file.path.clone(), why));
    }
    let (syncing, bytes) = (syncs.clone(), read.bytes);
    let (bytes, answer) = tokio::task::spawn_blocking(move || {
        let documents = Documents {
            reads: syncing.reads.as_ref(),
            store: &ContentStore::new(&syncing.data),
            database: &syncing.database,
            workspace: syncing.workspace,
        };
        let answer = documents.read(format, &bytes);
        (bytes, answer)
    })
    .await
    .map_err(|error| Stopped::Store(error.to_string()))?;
    match answer {
        Ok((reading, passages)) => Ok(Opened::Kept(Box::new(Whole {
            bytes,
            reading: Some(reading),
            passages,
        }))),
        Err(NotTaken::NotRead(NotRead::File(refusal))) => {
            Ok(Opened::Refused(RefusedBytes::NotRead(RefusedBy {
                refusal,
                reader: syncs.reads.version().to_string(),
            })))
        }
        Err(NotTaken::NotRead(NotRead::Now(why))) => Err(Stopped::NotNow(file.path.clone(), why)),
        Err(other) => Err(Stopped::Store(other.to_string())),
    }
}

/// Stores a file's bytes with the content store's discipline, then keeps it: its version, its
/// reading, its passages and its event in one transaction (ADR-036, 9).
fn keep(syncs: &Syncing, sync: &str, file: &ListedFile, whole: Whole) -> Result<(), Stopped> {
    let media_type = file.kind.media_type();
    let content = ContentStore::new(&syncs.data)
        .store(Kind::Source, &whole.bytes, media_type)
        .map_err(|error| Stopped::Store(error.to_string()))?;
    if failpoint::hit(failpoints::FILE_STORED) == failpoint::Action::Error {
        return Err(Stopped::Store("failpoint".to_string()));
    }
    files::keep_synced_file(
        &syncs.database,
        under(syncs.workspace, sync),
        SyncedFile {
            path: file.path.clone(),
            blob_id: file.blob_id.clone(),
            version_id: SourceId::new(&mut SystemIds),
            sha256: content.sha256,
            size: content.size,
            media_type: media_type.to_string(),
            reading: whole.reading,
            passages: whole.passages,
        },
    )?;
    if failpoint::hit(failpoints::FILE_KEPT) == failpoint::Action::Error {
        return Err(Stopped::Store("failpoint".to_string()));
    }
    Ok(())
}

fn refuse(
    syncs: &Syncing,
    sync: &str,
    file: &ListedFile,
    why: &RefusedBytes,
) -> Result<(), Stopped> {
    files::refuse_synced_file(
        &syncs.database,
        under(syncs.workspace, sync),
        &file.path,
        (&file.blob_id, why.clone()),
        DocumentRemovalId::new(&mut SystemIds),
    )?;
    Ok(())
}

fn remove_file(
    syncs: &Syncing,
    sync: &str,
    path: &str,
    reason: RemovalReason,
) -> Result<(), Stopped> {
    files::remove_synced_file(
        &syncs.database,
        under(syncs.workspace, sync),
        path,
        reason,
        DocumentRemovalId::new(&mut SystemIds),
    )?;
    Ok(())
}
