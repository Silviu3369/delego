//! Sources that sync, and each sync from its start to its end (M9 T9.5; ADR-036). The files a sync
//! keeps and removes are in [`crate::synced_files`].
//!
//! Invariants protected here:
//! - A source is one folder of one branch of the repository of one account the person added, with
//!   one data class, never SECRET (1). None of them ever changes: the person removes the source
//!   and adds another.
//! - Two active sources of one repository never overlap, on any branch and through any account
//!   (Silviu, 20 Dec 2026): a file has one class and is kept once. Checked by the repository's
//!   name when a source is added, and by the service's own id of it when a sync first sees it, so
//!   a renamed repository is still the same one.
//! - A sync is recorded before its first request (2), one at a time (10), and closed once. Only a
//!   running sync writes anything.
//! - The last state (commit, folder tree, etag) is written only by the transaction that closes a
//!   complete sync, and offered only to the sync right after one (9): after an incomplete sync no
//!   shortcut is taken. A sync that changed a document never ends as "unchanged".
//! - A source reads one repository, by the service's own id of it, recorded by the first sync that
//!   saw it. A sync completes only after it saw that repository (3), or when the service said that
//!   the branch is where a complete sync left it, asked with that sync's `etag`.
//! - A sync that stopped for its account, or for a rate limit, stops the next one of every source
//!   of that account before its first request, until the person enters a new token or the time
//!   passes (11).
//! - No column or event holds a token. Every change is an event on the workspace stream, in the
//!   same transaction. Another workspace's source reads as one that does not exist.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge::invalid;
use crate::synced_files::{RefusedBytes, RemovalReason, hides_text, mark_source_removed};
use delego_domain::reading::Refusal;
use delego_domain::text::{is_blank, is_invisible};
use delego_domain::{DataClass, EventId, IdSource, SyncId, SyncSourceId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, ToSql, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

/// The longest name of a source, in characters.
pub const SYNC_SOURCE_NAME_MAX_CHARS: usize = 80;
/// The most files left out of a listing that a sync names; all are counted.
pub const SYNC_SKIPPED_LISTED: usize = 100;
/// The longest part of a left-out file's name a sync keeps, in characters.
const SKIPPED_PATH_MAX_CHARS: usize = 200;
/// The longest sentence a sync keeps about why it stopped, in characters.
const DETAIL_MAX_CHARS: usize = 300;
/// The longest folder, in bytes.
const FOLDER_MAX_BYTES: usize = 1_024;
/// The longest branch name, in bytes.
const BRANCH_MAX_BYTES: usize = 255;
/// The wait after a rate limit that names no time: one minute, doubled at each one in a row, up
/// to an hour (ADR-036, 11).
const FIRST_WAIT_MS: i64 = 60_000;
const LONGEST_WAIT_MS: i64 = 3_600_000;
/// The longest wait a time the service names makes (Silviu, 20 Dec 2026, M9 T9.6): a wrong header
/// would otherwise stop every source of the account for years.
const LONGEST_NAMED_WAIT_MS: i64 = 86_400_000;

/// A source as the person adds it: named fields, so no two texts can be swapped.
#[derive(Clone, Debug)]
pub struct NewSyncSource {
    pub id: SyncSourceId,
    pub name: String,
    /// An account the person added; Core has checked that its connector can read.
    pub account_id: String,
    pub branch: String,
    /// The folder in the repository, with `/`; empty for the repository's root.
    pub folder: String,
    pub data_class: DataClass,
    pub by: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncSourceRecord {
    /// A `SyncSourceId`.
    pub id: String,
    pub name: String,
    pub account_id: String,
    pub branch: String,
    pub folder: String,
    pub data_class: DataClass,
    pub added_by: String,
    pub added_at: Timestamp,
    /// The service's own id of the repository, once a sync saw it.
    pub repository_id: Option<String>,
    /// Its account was removed: it no longer syncs.
    pub account_removed: bool,
    /// The service refused its account, for this source or another one: it waits for the person to
    /// enter a new token.
    pub waits_for_account: bool,
    /// The service asked to send nothing before this time, for this source or another one of its
    /// account. It may have passed.
    pub not_before: Option<Timestamp>,
    pub removed_at: Option<Timestamp>,
}

/// Who started a sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStartedBy {
    /// The first one, right after the source was added.
    Added,
    /// The person, with "Sync now".
    OnDemand,
    Routine,
}

impl SyncStartedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncStartedBy::Added => "ADDED",
            SyncStartedBy::OnDemand => "ON_DEMAND",
            SyncStartedBy::Routine => "ROUTINE",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            SyncStartedBy::Added,
            SyncStartedBy::OnDemand,
            SyncStartedBy::Routine,
        ]
        .into_iter()
        .find(|by| by.as_str() == text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Running,
    Complete,
    Incomplete,
}

impl SyncStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncStatus::Running => "RUNNING",
            SyncStatus::Complete => "COMPLETE",
            SyncStatus::Incomplete => "INCOMPLETE",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            SyncStatus::Running,
            SyncStatus::Complete,
            SyncStatus::Incomplete,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

/// What a complete sync found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncFound {
    /// The branch is where it was: one request.
    NotModified,
    /// The branch moved, and the folder is the same.
    SameFolder,
    /// The folder was listed whole.
    Changed,
}

impl SyncFound {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncFound::NotModified => "NOT_MODIFIED",
            SyncFound::SameFolder => "SAME_FOLDER",
            SyncFound::Changed => "CHANGED",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            SyncFound::NotModified,
            SyncFound::SameFolder,
            SyncFound::Changed,
        ]
        .into_iter()
        .find(|found| found.as_str() == text)
    }
}

/// Why a sync is incomplete (ADR-036, 3, 4, 6 and 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStop {
    /// Core stopped while it ran.
    Interrupted,
    /// The person removed the source while it ran.
    SourceRemoved,
    RateLimited,
    /// The service refused the account: the source waits for a new token.
    Account,
    /// The person removed the account while it ran.
    AccountRemoved,
    AnotherRepository,
    /// Its repository, seen now by its id, is one that another source's folder overlaps it in.
    Overlap,
    BranchGone,
    /// At the first sync only: later its files are removed.
    FolderGone,
    ListingNotWhole,
    AboveTheLimits,
    /// An answer that cannot be read.
    AnswerNotRead,
    /// A file's bytes are not those the listing named.
    NotWhatWasListed,
    /// Anything else: the network, an error of the service.
    Failed,
}

impl SyncStop {
    const ALL: [SyncStop; 14] = [
        SyncStop::Interrupted,
        SyncStop::SourceRemoved,
        SyncStop::RateLimited,
        SyncStop::Account,
        SyncStop::AccountRemoved,
        SyncStop::AnotherRepository,
        SyncStop::Overlap,
        SyncStop::BranchGone,
        SyncStop::FolderGone,
        SyncStop::ListingNotWhole,
        SyncStop::AboveTheLimits,
        SyncStop::AnswerNotRead,
        SyncStop::NotWhatWasListed,
        SyncStop::Failed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SyncStop::Interrupted => "INTERRUPTED",
            SyncStop::SourceRemoved => "SOURCE_REMOVED",
            SyncStop::RateLimited => "RATE_LIMITED",
            SyncStop::Account => "ACCOUNT",
            SyncStop::AccountRemoved => "ACCOUNT_REMOVED",
            SyncStop::AnotherRepository => "ANOTHER_REPOSITORY",
            SyncStop::Overlap => "OVERLAP",
            SyncStop::BranchGone => "BRANCH_GONE",
            SyncStop::FolderGone => "FOLDER_GONE",
            SyncStop::ListingNotWhole => "LISTING_NOT_WHOLE",
            SyncStop::AboveTheLimits => "ABOVE_THE_LIMITS",
            SyncStop::AnswerNotRead => "ANSWER_NOT_READ",
            SyncStop::NotWhatWasListed => "NOT_WHAT_WAS_LISTED",
            SyncStop::Failed => "FAILED",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stop| stop.as_str() == text)
    }
}

/// Where a complete sync left a source: what lets the next one end early.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedState {
    pub commit_id: String,
    /// The folder's tree; `None` when the folder is not there.
    pub tree_id: Option<String>,
    /// The branch's, as the service sent it.
    pub etag: Option<String>,
}

/// A file of a listing that is not kept, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedFile {
    pub path: String,
    pub reason: RemovalReason,
    /// With the reason `NotRead`, and only then: what the reader said.
    pub refusal: Option<Refusal>,
}

impl SkippedFile {
    /// One whose bytes were read and refused, now or before.
    pub fn refused(path: &str, why: &RefusedBytes) -> SkippedFile {
        SkippedFile {
            path: path.to_string(),
            reason: why.reason(),
            refusal: why.by().map(|by| by.refusal),
        }
    }
}

/// What a whole listing left out: every file counted, the first [`SYNC_SKIPPED_LISTED`] named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub counts: BTreeMap<RemovalReason, usize>,
    pub first: Vec<SkippedFile>,
    /// Files of types a source does not keep, only counted.
    pub other_types: usize,
}

/// How a sync ends.
#[derive(Clone, Debug)]
pub enum SyncEnd {
    /// The service said the branch is where the last sync left it.
    NotModified,
    /// The branch moved and the folder's tree is the last one's.
    SameFolder {
        commit_id: String,
        etag: Option<String>,
    },
    /// The folder was listed whole, and every change of it is written.
    Changed {
        state: SyncedState,
        skipped: Vec<SkippedFile>,
        other_types: usize,
    },
    /// It stopped. `detail` says what happened in a sentence that holds no token.
    Incomplete { because: SyncStop, detail: String },
    /// The service's limit stopped it; `until` is the time it named, if any.
    RateLimited {
        until: Option<Timestamp>,
        detail: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncRecord {
    /// A `SyncId`.
    pub id: String,
    pub sync_source_id: String,
    /// Of this source, from 1.
    pub number: u32,
    pub started_by: SyncStartedBy,
    pub status: SyncStatus,
    pub found: Option<SyncFound>,
    pub because: Option<SyncStop>,
    pub detail: Option<String>,
    /// What a complete sync read.
    pub commit_id: Option<String>,
    /// What a listing left out; `None` when nothing was listed.
    pub skipped: Option<LeftOut>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

/// A sync that has begun.
#[derive(Clone, Debug)]
pub struct SyncStart {
    pub sync: SyncRecord,
    pub source: SyncSourceRecord,
    /// The last state, only when the sync before this one was complete.
    pub last: Option<SyncedState>,
}

/// Which sync of which workspace writes, with the id and time of its event.
#[derive(Clone, Debug)]
pub struct UnderSync {
    pub workspace: WorkspaceId,
    /// A `SyncId`.
    pub sync: String,
    pub event: EventId,
    pub now: Timestamp,
}

/// What removing a source did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedSource {
    pub source: SyncSourceRecord,
    /// The documents it marked removed.
    pub documents: usize,
}

// ---------------------------------------------------------------------------------------------
// The fields
// ---------------------------------------------------------------------------------------------

/// One line that shows as written: a model is told it, and a confirmation shows it.
fn check_source_name(name: &str) -> Result<(), String> {
    let plain = !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= SYNC_SOURCE_NAME_MAX_CHARS
        && !name
            .chars()
            .any(|c| c.is_control() || is_invisible(c) || (is_blank(c) && c != ' '));
    if plain {
        Ok(())
    } else {
        Err(format!(
            "a source's name is one line of 1 to {SYNC_SOURCE_NAME_MAX_CHARS} characters, with \
             none that hides text and no space around it"
        ))
    }
}

/// A folder as the repository names it: parts joined with `/`, none empty, `.` or `..`. Empty is
/// the repository's root. It is compared with the listing and never put in an address or in a
/// path on this computer (ADR-036, 3 and 5), so Windows' rules for names do not apply.
pub fn check_sync_folder(folder: &str) -> Result<(), String> {
    if folder.is_empty() {
        return Ok(());
    }
    if folder.len() > FOLDER_MAX_BYTES {
        return Err(format!(
            "a source's folder is at most {FOLDER_MAX_BYTES} bytes"
        ));
    }
    if folder.contains('\\') {
        return Err("a source's folder is written with `/`, as the repository names it".into());
    }
    if folder.chars().any(hides_text) {
        return Err("a source's folder has no character that hides text".into());
    }
    if folder
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(
            "a source's folder is written as `a/b`: no `/` around it, and no part empty, `.` or \
             `..`"
                .into(),
        );
    }
    Ok(())
}

/// A branch's name by git's own rules (`git check-ref-format --branch`), so it is one name
/// wherever it is written.
pub fn check_sync_branch(branch: &str) -> Result<(), String> {
    let refused = |why: &str| Err(format!("not a branch's name: {why}"));
    if branch.is_empty() || branch.len() > BRANCH_MAX_BYTES {
        return refused(&format!("1 to {BRANCH_MAX_BYTES} bytes"));
    }
    if matches!(branch, "@" | "HEAD") || branch.starts_with('-') {
        return refused("`@`, `HEAD` and a name that begins with `-` are not names");
    }
    if branch.contains("..") || branch.contains("@{") || branch.ends_with('.') {
        return refused("it holds no `..` or `@{` and does not end with `.`");
    }
    if branch
        .chars()
        .any(|c| c.is_control() || is_invisible(c) || is_blank(c) || "~^:?*[\\".contains(c))
    {
        return refused("it holds no space, control or hidden character, nor any of `~^:?*[\\`");
    }
    if branch
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return refused("no part of it is empty, begins with `.` or ends with `.lock`");
    }
    Ok(())
}

/// A git id as ADR-036 (3) accepts it: 40 lowercase hexadecimal digits, so it can be put in an
/// address as it is.
pub(crate) fn check_git_id(what: &str, id: &str) -> Result<(), LedgerError> {
    let plain = id.len() == 40
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if plain {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} is not a git id: 40 lowercase hexadecimal digits"
        )))
    }
}

/// At most `max` characters of `text`, with `…` when there were more.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// Whether one folder is the other, holds it or is in it.
fn overlap(one: &str, other: &str) -> bool {
    let holds = |outer: &str, inner: &str| {
        outer.is_empty()
            || inner == outer
            || inner
                .strip_prefix(outer)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    holds(one, other) || holds(other, one)
}

// ---------------------------------------------------------------------------------------------
// A source
// ---------------------------------------------------------------------------------------------

/// A source with what its account waits for: adding a source again is no way around it.
const SELECT_SOURCE: &str = "SELECT s.id, s.name, s.account_id, s.branch, s.folder, s.data_class, \
     s.added_by, s.added_at, s.repository_id, a.removed_at IS NOT NULL, \
     COALESCE(w.waits_for_token, 0), w.not_before, s.removed_at \
     FROM sync_sources s JOIN accounts a ON a.id = s.account_id \
     LEFT JOIN sync_accounts w ON w.account_id = s.account_id";

fn read_source(
    row: &Row<'_>,
) -> Result<(SyncSourceRecord, String), delego_storage::rusqlite::Error> {
    let time = |value: Option<i64>| value.map(Timestamp::from_unix_millis);
    let class: String = row.get(5)?;
    let source = SyncSourceRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        account_id: row.get(2)?,
        branch: row.get(3)?,
        folder: row.get(4)?,
        // Replaced by `source_record`, which refuses a class it cannot read.
        data_class: DataClass::Secret,
        added_by: row.get(6)?,
        added_at: Timestamp::from_unix_millis(row.get(7)?),
        repository_id: row.get(8)?,
        account_removed: row.get(9)?,
        waits_for_account: row.get(10)?,
        not_before: time(row.get(11)?),
        removed_at: time(row.get(12)?),
    };
    Ok((source, class))
}

fn source_record(
    (source, class): (SyncSourceRecord, String),
) -> Result<SyncSourceRecord, LedgerError> {
    let data_class =
        DataClass::parse(&class).ok_or_else(|| invalid("a stored source's data class"))?;
    Ok(SyncSourceRecord {
        data_class,
        ..source
    })
}

/// Source `id` of `workspace`, active or removed; `None` for another workspace's, as for one that
/// does not exist.
pub fn sync_source(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<SyncSourceRecord>, LedgerError> {
    connection
        .query_row(
            &format!("{SELECT_SOURCE} WHERE s.id = ?1 AND s.workspace_id = ?2"),
            params![id, workspace.to_string()],
            read_source,
        )
        .optional()?
        .map(source_record)
        .transpose()
}

/// The active sources of `workspace`, by name.
pub fn sync_sources(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<SyncSourceRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "{SELECT_SOURCE} WHERE s.workspace_id = ?1 AND s.removed_at IS NULL
         ORDER BY s.name, s.id"
    ))?;
    statement
        .query_map(params![workspace.to_string()], read_source)?
        .map(|row| source_record(row?))
        .collect()
}

/// The active source `id` of `workspace`.
pub(crate) fn active_source(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<SyncSourceRecord, LedgerError> {
    sync_source(connection, workspace, id)?
        .filter(|source| source.removed_at.is_none())
        .ok_or(LedgerError::UnknownSyncSource)
}

/// The repository an active account of `workspace` acts on, as two accounts of one repository
/// name it alike: its connector and its destination in lower case.
fn repository_of(
    connection: &Connection,
    workspace: WorkspaceId,
    account: &str,
) -> Result<(String, String), LedgerError> {
    let found: Option<(String, String)> = connection
        .query_row(
            "SELECT connector, destination FROM accounts
             WHERE id = ?1 AND workspace_id = ?2 AND removed_at IS NULL",
            params![account, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (connector, destination) = found.ok_or(LedgerError::UnknownAccount)?;
    Ok((connector, destination.to_lowercase()))
}

/// Refuses a source that has the name of an active one, or that overlaps one of the same
/// repository (Silviu, 20 Dec 2026): each file of a repository has one class and is kept once.
fn check_beside_the_others(
    tx: &Connection,
    workspace: WorkspaceId,
    new: &NewSyncSource,
    repository: &(String, String),
) -> Result<(), LedgerError> {
    let mut statement = tx.prepare(
        "SELECT s.name, s.folder, a.connector, a.destination
         FROM sync_sources s JOIN accounts a ON a.id = s.account_id
         WHERE s.workspace_id = ?1 AND s.removed_at IS NULL ORDER BY s.name",
    )?;
    let others = statement
        .query_map(params![workspace.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<(String, String, String, String)>, _>>()?;
    for (name, folder, connector, destination) in others {
        if as_read(&name) == as_read(&new.name) {
            return Err(invalid(
                "a source with this name exists; remove it first or choose another name",
            ));
        }
        if (connector, destination.to_lowercase()) == *repository && overlap(&folder, &new.folder) {
            return Err(LedgerError::SourcesOverlap(name));
        }
    }
    Ok(())
}

/// A name as a person reads it: composed (NFC), in any case.
fn as_read(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// Refuses repository `repository_id` for a source when another active source of the workspace
/// already reads that repository where the two overlap, under whatever name it had then (T9.5's
/// independent review, finding 3).
fn check_beside_the_same_repository(
    tx: &Connection,
    workspace: WorkspaceId,
    source: &SyncSourceRecord,
    repository_id: &str,
) -> Result<(), LedgerError> {
    let mut statement = tx.prepare(
        "SELECT s.name, s.folder
         FROM sync_sources s JOIN accounts a ON a.id = s.account_id
         WHERE s.workspace_id = ?1 AND s.removed_at IS NULL AND s.id <> ?2
           AND s.repository_id = ?3
           AND a.connector = (SELECT connector FROM accounts WHERE id = ?4)
         ORDER BY s.name",
    )?;
    let others = statement
        .query_map(
            params![
                workspace.to_string(),
                source.id,
                repository_id,
                source.account_id
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<Vec<(String, String)>, _>>()?;
    for (name, folder) in others {
        if overlap(&folder, &source.folder) {
            return Err(LedgerError::SourcesOverlap(name));
        }
    }
    Ok(())
}

/// Adds a source, with `sync.source_added`. The person confirmed it in the native confirmation
/// (ADR-036, 1); nothing is sent or kept by adding it.
pub fn add_sync_source(
    database: &Database,
    workspace: WorkspaceId,
    new: NewSyncSource,
    event_id: EventId,
    now: Timestamp,
) -> Result<SyncSourceRecord, LedgerError> {
    check_source_name(&new.name).map_err(invalid)?;
    check_sync_folder(&new.folder).map_err(invalid)?;
    check_sync_branch(&new.branch).map_err(invalid)?;
    if new.data_class == DataClass::Secret {
        return Err(invalid(
            "a source is PUBLIC, INTERNAL or CONFIDENTIAL: nothing SECRET is ever synced",
        ));
    }
    if new.by.trim().is_empty() {
        return Err(invalid("a source names who added it"));
    }
    database.writer().transact(move |tx| {
        let repository = repository_of(tx, workspace, &new.account_id)?;
        check_beside_the_others(tx, workspace, &new, &repository)?;
        let id = new.id.to_string();
        tx.execute(
            "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder,
                                       data_class, added_by, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                workspace.to_string(),
                new.name,
                new.account_id,
                new.branch,
                new.folder,
                new.data_class.as_str(),
                new.by,
                now.unix_millis()
            ],
        )?;
        let payload = json!({
            "sync_source_id": id,
            "name": new.name,
            "account_id": new.account_id,
            "branch": new.branch,
            "folder": new.folder,
            "data_class": new.data_class.as_str(),
            "by": new.by,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "sync.source_added", &payload, now)?;
        active_source(tx, workspace, &id)
    })
}

/// The person removes a source (ADR-036, 13): each document not yet removed is marked removed
/// with the reason `SOURCE_REMOVED`, a running sync ends, and nothing is deleted.
/// `sync.source_removed`, in one transaction.
pub fn remove_sync_source<I>(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    by: &str,
    mut ids: I,
    now: Timestamp,
) -> Result<RemovedSource, LedgerError>
where
    I: IdSource + Send + 'static,
{
    if by.trim().is_empty() {
        return Err(invalid("a removal names who removed the source"));
    }
    let (id, by) = (id.to_string(), by.to_string());
    database.writer().transact(move |tx| {
        let source = active_source(tx, workspace, &id)?;
        if let Some(sync) = running_of(tx, &id)? {
            let under = UnderSync {
                workspace,
                sync,
                event: EventId::new(&mut ids),
                now,
            };
            let sync = running(tx, &under)?;
            stop(tx, &under, &sync, SyncStop::SourceRemoved, "", None)?;
        }
        let removed = mark_source_removed(tx, workspace, &id, &mut ids, now)?;
        let documents = removed.len();
        tx.execute(
            "UPDATE sync_sources SET removed_by = ?2, removed_at = ?3 WHERE id = ?1",
            params![id, by, now.unix_millis()],
        )?;
        let payload = json!({
            "sync_source_id": id,
            "name": source.name,
            "documents": documents,
            "removals": removed
                .iter()
                .map(|(source_id, removal)| json!({"source_id": source_id, "removal_id": removal}))
                .collect::<Vec<_>>(),
            "by": by,
        });
        let stream = StreamId::Workspace(workspace);
        let event = EventId::new(&mut ids);
        append_with_payload(tx, event, stream, "sync.source_removed", &payload, now)?;
        let source =
            sync_source(tx, workspace, &id)?.ok_or_else(|| invalid("the source is gone"))?;
        Ok(RemovedSource { source, documents })
    })
}

// ---------------------------------------------------------------------------------------------
// A sync
// ---------------------------------------------------------------------------------------------

const SYNC_COLUMNS: &str = "id, sync_source_id, number, started_by, status, found, because, \
     detail, commit_id, skipped_json, started_at, ended_at";

/// A sync's row, its words not yet read.
struct StoredSync {
    id: String,
    sync_source_id: String,
    number: i64,
    started_by: String,
    status: String,
    found: Option<String>,
    because: Option<String>,
    detail: Option<String>,
    commit_id: Option<String>,
    skipped: Option<String>,
    started_at: i64,
    ended_at: Option<i64>,
}

fn stored_sync(row: &Row<'_>) -> Result<StoredSync, delego_storage::rusqlite::Error> {
    Ok(StoredSync {
        id: row.get(0)?,
        sync_source_id: row.get(1)?,
        number: row.get(2)?,
        started_by: row.get(3)?,
        status: row.get(4)?,
        found: row.get(5)?,
        because: row.get(6)?,
        detail: row.get(7)?,
        commit_id: row.get(8)?,
        skipped: row.get(9)?,
        started_at: row.get(10)?,
        ended_at: row.get(11)?,
    })
}

fn sync_record(stored: StoredSync) -> Result<SyncRecord, LedgerError> {
    let corrupt = |what: &str| invalid(format!("stored sync record: {what}"));
    Ok(SyncRecord {
        number: u32::try_from(stored.number).map_err(|_| corrupt("number"))?,
        started_by: SyncStartedBy::parse(&stored.started_by).ok_or_else(|| corrupt("start"))?,
        status: SyncStatus::parse(&stored.status).ok_or_else(|| corrupt("status"))?,
        found: match stored.found.as_deref() {
            Some(found) => Some(SyncFound::parse(found).ok_or_else(|| corrupt("found"))?),
            None => None,
        },
        because: match stored.because.as_deref() {
            Some(because) => Some(SyncStop::parse(because).ok_or_else(|| corrupt("because"))?),
            None => None,
        },
        skipped: match stored.skipped.as_deref() {
            Some(text) => Some(left_out_from(text).ok_or_else(|| corrupt("left out"))?),
            None => None,
        },
        id: stored.id,
        sync_source_id: stored.sync_source_id,
        detail: stored.detail,
        commit_id: stored.commit_id,
        started_at: Timestamp::from_unix_millis(stored.started_at),
        ended_at: stored.ended_at.map(Timestamp::from_unix_millis),
    })
}

/// Sync `id` of `workspace`, if it exists there.
fn sync_of(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<SyncRecord>, LedgerError> {
    connection
        .query_row(
            &format!("SELECT {SYNC_COLUMNS} FROM syncs WHERE id = ?1 AND workspace_id = ?2"),
            params![id, workspace.to_string()],
            stored_sync,
        )
        .optional()?
        .map(sync_record)
        .transpose()
}

/// A document a sync added, changed or found again (M9 T9.8): the version it kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedDocument {
    pub source_id: String,
    /// Its path in the source's folder.
    pub path: String,
    pub version: u32,
}

/// What an ended sync added, changed or found again (M9 T9.8), as a plan's fan-out takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncDocuments {
    pub sync: SyncRecord,
    pub source: SyncSourceRecord,
    /// By path, one each.
    pub documents: Vec<SyncedDocument>,
}

/// The documents sync `id` of `workspace` added, changed or found again (M9 T9.8; Silviu, 21 Dec
/// 2026), by path, each the version it kept, and not one it removed. Refused: another
/// workspace's sync, as one that does not exist, and a running one. Invariant: an ended sync's
/// changes never change, and nothing else is read, so a plan's start reads exactly the list its
/// confirmation showed. A document removed since stays listed: a run that reads it finds it
/// removed (ADR-036, 7).
pub fn sync_documents(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<SyncDocuments, LedgerError> {
    let Some(sync) = sync_of(connection, workspace, id)? else {
        return Err(invalid("no such sync in this workspace"));
    };
    if sync.status == SyncStatus::Running {
        return Err(invalid(format!(
            "sync {} of its source is still running: name it once it has ended",
            sync.number
        )));
    }
    let Some(source) = sync_source(connection, workspace, &sync.sync_source_id)? else {
        return Err(invalid("no such sync in this workspace"));
    };
    // A file back with other content has two changes: one document, its version then.
    let mut statement = connection.prepare(
        "SELECT c.path, c.source_id, MAX(s.version) FROM sync_changes c
         JOIN sources s ON s.id = c.source_id AND s.workspace_id = ?2
         WHERE c.sync_id = ?1 AND c.change IN ('NEW', 'VERSION', 'BACK')
         GROUP BY c.path ORDER BY c.path",
    )?;
    let documents = statement
        .query_map(params![id, workspace.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .map(|row| {
            let (path, source_id, version) = row?;
            Ok(SyncedDocument {
                path,
                source_id,
                version: u32::try_from(version)
                    .map_err(|_| invalid("stored sync record: a version"))?,
            })
        })
        .collect::<Result<Vec<_>, LedgerError>>()?;
    Ok(SyncDocuments {
        sync,
        source,
        documents,
    })
}

/// The syncs of source `source` of `workspace`, the latest first, at most `limit`.
pub fn syncs(
    connection: &Connection,
    workspace: WorkspaceId,
    source: &str,
    limit: usize,
) -> Result<Vec<SyncRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {SYNC_COLUMNS} FROM syncs
         WHERE sync_source_id = ?1 AND workspace_id = ?2 ORDER BY number DESC LIMIT ?3"
    ))?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    statement
        .query_map(params![source, workspace.to_string(), limit], stored_sync)?
        .map(|row| sync_record(row?))
        .collect()
}

/// Ends, as `ACCOUNT_REMOVED`, each running sync of the account's sources, inside the
/// transaction that removes the account (ADR-036, 12). Invariant: once an account is removed,
/// no sync of it is running, so nothing it received afterwards is kept or removed, and none of
/// them ends as complete (`running` refuses every write under an ended sync).
pub(crate) fn stop_the_syncs_of_account<I: IdSource>(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    account: &str,
    ids: &mut I,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let running_now: Vec<String> = {
        let mut statement = tx.prepare(
            "SELECT y.id FROM syncs y JOIN sync_sources s ON s.id = y.sync_source_id
             WHERE s.account_id = ?1 AND s.workspace_id = ?2 AND y.status = 'RUNNING'
             ORDER BY y.id",
        )?;
        let rows =
            statement.query_map(params![account, workspace.to_string()], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for sync in running_now {
        let under = UnderSync {
            workspace,
            sync,
            event: EventId::new(ids),
            now,
        };
        let sync = running(tx, &under)?;
        stop(tx, &under, &sync, SyncStop::AccountRemoved, "", None)?;
    }
    Ok(())
}

/// The running sync of source `source`, if any.
fn running_of(tx: &Connection, source: &str) -> Result<Option<String>, LedgerError> {
    Ok(tx
        .query_row(
            "SELECT id FROM syncs WHERE sync_source_id = ?1 AND status = 'RUNNING'",
            params![source],
            |row| row.get(0),
        )
        .optional()?)
}

/// The running sync `under` names. Invariant: everything a sync writes goes through here, so a
/// sync that ended, or another workspace's, writes nothing.
pub(crate) fn running(tx: &Connection, under: &UnderSync) -> Result<SyncRecord, LedgerError> {
    sync_of(tx, under.workspace, &under.sync)?
        .filter(|sync| sync.status == SyncStatus::Running)
        .ok_or_else(|| invalid("this sync is not running: it ended, or there is none"))
}

/// The state the last sync before `sync` left, only if that sync was complete (ADR-036, 9).
fn last_state(tx: &Connection, sync: &SyncRecord) -> Result<Option<SyncedState>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT s.commit_id, s.tree_id, s.etag
             FROM sync_sources s JOIN syncs before ON before.sync_source_id = s.id
             WHERE s.id = ?1 AND before.number = ?2 - 1 AND before.status = 'COMPLETE'
               AND s.commit_id IS NOT NULL",
            params![sync.sync_source_id, sync.number],
            |row| {
                Ok(SyncedState {
                    commit_id: row.get(0)?,
                    tree_id: row.get(1)?,
                    etag: row.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(found)
}

/// Why a sync of a source does not begin now (ADR-036, 10 and 11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotBegun {
    /// The source was removed, or never was one of this workspace.
    Unknown,
    /// Its account was removed: it never syncs again (12).
    AccountRemoved,
    /// It waits: for a new token, or for the time the service named.
    Waits(&'static str),
    /// A sync of it runs: at most one at a time.
    Running,
}

const ACCOUNT_REMOVED: &str = "this source's account was removed, so it no longer syncs: remove \
                               the source, and add it again with another account";
const WAITS_FOR_TOKEN: &str =
    "the service refused this source's account: enter a new token for it first";
const WAITS_FOR_TIME: &str = "the service asked to wait: nothing is sent before the time it named";
const RUNNING: &str = "a sync of this source is already running";

impl NotBegun {
    /// The refusal `begin_sync` answers with, unchanged since T9.5.
    pub(crate) fn into_error(self) -> LedgerError {
        match self {
            NotBegun::Unknown => LedgerError::UnknownSyncSource,
            NotBegun::AccountRemoved => invalid(ACCOUNT_REMOVED),
            NotBegun::Waits(reason) => invalid(reason),
            NotBegun::Running => invalid(RUNNING),
        }
    }
}

/// The active source `source_id` of `workspace` if a sync of it may begin at `now`, or why not.
/// Reads only.
pub(crate) fn may_begin(
    tx: &Connection,
    workspace: WorkspaceId,
    source_id: &str,
    now: Timestamp,
) -> Result<Result<SyncSourceRecord, NotBegun>, LedgerError> {
    let source = match active_source(tx, workspace, source_id) {
        Ok(source) => source,
        Err(LedgerError::UnknownSyncSource) => return Ok(Err(NotBegun::Unknown)),
        Err(error) => return Err(error),
    };
    if source.account_removed {
        return Ok(Err(NotBegun::AccountRemoved));
    }
    if source.waits_for_account {
        return Ok(Err(NotBegun::Waits(WAITS_FOR_TOKEN)));
    }
    if source.not_before.is_some_and(|until| now < until) {
        return Ok(Err(NotBegun::Waits(WAITS_FOR_TIME)));
    }
    if running_of(tx, source_id)?.is_some() {
        return Ok(Err(NotBegun::Running));
    }
    Ok(Ok(source))
}

/// Begins a sync of an active source: its row is committed, with `sync.started`, before anything
/// is sent (ADR-036, 2). Refused, and nothing recorded, while one runs, while the source's account
/// is removed or waits for a new token, and before the time a rate limit named (11).
pub fn begin_sync(
    database: &Database,
    workspace: WorkspaceId,
    source_id: &str,
    sync: SyncId,
    started_by: SyncStartedBy,
    event_id: EventId,
    now: Timestamp,
) -> Result<SyncStart, LedgerError> {
    let source_id = source_id.to_string();
    database.writer().transact(move |tx| {
        let source = may_begin(tx, workspace, &source_id, now)?.map_err(NotBegun::into_error)?;
        begin_in(tx, workspace, source, sync, started_by, event_id, now)
    })
}

/// Records the sync of `source`, which [`may_begin`] returned in this same transaction, as
/// running, with `sync.started`.
pub(crate) fn begin_in(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    source: SyncSourceRecord,
    sync: SyncId,
    started_by: SyncStartedBy,
    event_id: EventId,
    now: Timestamp,
) -> Result<SyncStart, LedgerError> {
    let number: i64 = tx.query_row(
        "SELECT COALESCE(MAX(number), 0) + 1 FROM syncs WHERE sync_source_id = ?1",
        params![source.id],
        |row| row.get(0),
    )?;
    let id = sync.to_string();
    tx.execute(
        "INSERT INTO syncs (id, sync_source_id, workspace_id, number, started_by, status,
                            started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'RUNNING', ?6)",
        params![
            id,
            source.id,
            workspace.to_string(),
            number,
            started_by.as_str(),
            now.unix_millis()
        ],
    )?;
    let payload = json!({
        "sync_id": id,
        "sync_source_id": source.id,
        "number": number,
        "started_by": started_by.as_str(),
    });
    let stream = StreamId::Workspace(workspace);
    append_with_payload(tx, event_id, stream, "sync.started", &payload, now)?;
    let sync = sync_of(tx, workspace, &id)?.ok_or_else(|| invalid("the sync is gone"))?;
    let last = last_state(tx, &sync)?;
    Ok(SyncStart { sync, source, last })
}

/// Records the service's own id of the repository this sync sees: the first one fixes it, with
/// `sync.repository_recorded`, and any other is refused (ADR-036, 3). So is one that another
/// active source reads where the two overlap (1). Only after this does the sync keep or remove a
/// file.
pub fn record_repository(
    database: &Database,
    under: UnderSync,
    repository_id: &str,
) -> Result<(), LedgerError> {
    let plain = (1..=64).contains(&repository_id.len())
        && repository_id.bytes().all(|b| b.is_ascii_graphic());
    if !plain {
        return Err(invalid(
            "a repository's id is 1 to 64 characters, none a space or a control character",
        ));
    }
    let repository_id = repository_id.to_string();
    database.writer().transact(move |tx| {
        let sync = running(tx, &under)?;
        let source = active_source(tx, under.workspace, &sync.sync_source_id)?;
        match source.repository_id.as_deref() {
            Some(known) if known == repository_id => {}
            Some(_) => return Err(LedgerError::AnotherRepository),
            None => {
                check_beside_the_same_repository(tx, under.workspace, &source, &repository_id)?;
                tx.execute(
                    "UPDATE sync_sources SET repository_id = ?2 WHERE id = ?1",
                    params![source.id, repository_id],
                )?;
                let payload = json!({
                    "sync_id": sync.id,
                    "sync_source_id": source.id,
                    "repository_id": repository_id,
                });
                append_sync_event(tx, &under, "sync.repository_recorded", &payload)?;
            }
        }
        tx.execute(
            "UPDATE syncs SET saw_repository = 1 WHERE id = ?1",
            params![sync.id],
        )?;
        Ok(())
    })
}

/// An event of a sync, on its workspace's stream.
pub(crate) fn append_sync_event(
    tx: &Transaction<'_>,
    under: &UnderSync,
    kind: &str,
    payload: &Value,
) -> Result<(), LedgerError> {
    let stream = StreamId::Workspace(under.workspace);
    append_with_payload(tx, under.event, stream, kind, payload, under.now)?;
    Ok(())
}

/// Ends a running sync, with `sync.completed` or `sync.incomplete`. Only a complete sync writes
/// the source's last state, in this transaction (ADR-036, 9).
pub fn end_sync(
    database: &Database,
    under: UnderSync,
    end: SyncEnd,
) -> Result<SyncRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let sync = running(tx, &under)?;
        match end {
            SyncEnd::NotModified => {
                let last = unchanged_since(tx, &sync)?;
                if last.etag.is_none() {
                    return Err(invalid(
                        "this sync had no `etag` to ask with: nothing said the branch is where it \
                         was",
                    ));
                }
                complete(tx, &under, &sync, SyncFound::NotModified, &last, None)?;
            }
            SyncEnd::SameFolder { commit_id, etag } => {
                let state = SyncedState {
                    commit_id,
                    etag,
                    ..unchanged_since(tx, &sync)?
                };
                check_saw_repository(tx, &sync)?;
                complete(tx, &under, &sync, SyncFound::SameFolder, &state, None)?;
            }
            SyncEnd::Changed {
                state,
                skipped,
                other_types,
            } => {
                check_saw_repository(tx, &sync)?;
                let left_out = left_out_of(&skipped, other_types)?;
                let found = SyncFound::Changed;
                complete(tx, &under, &sync, found, &state, Some(&left_out))?;
            }
            SyncEnd::Incomplete { because, detail } => {
                if because == SyncStop::RateLimited {
                    return Err(invalid("a rate limit ends a sync with the time to wait"));
                }
                stop(tx, &under, &sync, because, &detail, None)?;
            }
            SyncEnd::RateLimited { until, detail } => {
                let until = wait_for_the_limit(tx, &sync, until, under.now)?;
                let because = SyncStop::RateLimited;
                stop(tx, &under, &sync, because, &detail, Some(until))?;
            }
        }
        sync_of(tx, under.workspace, &sync.id)?.ok_or_else(|| invalid("the sync is gone"))
    })
}

/// The last state, for a sync that ends by saying nothing changed since: refused when there is
/// none to compare with, or when this sync changed a document.
fn unchanged_since(tx: &Connection, sync: &SyncRecord) -> Result<SyncedState, LedgerError> {
    let last = last_state(tx, sync)?.ok_or_else(|| {
        invalid("the sync before this one was not complete: there is nothing to compare with")
    })?;
    let changed: bool = tx.query_row(
        "SELECT count(*) > 0 FROM sync_changes WHERE sync_id = ?1",
        params![sync.id],
        |row| row.get(0),
    )?;
    if changed {
        return Err(invalid(
            "this sync changed documents: it does not end as unchanged",
        ));
    }
    Ok(last)
}

/// Refuses a sync that has not seen the source's repository (ADR-036, 3).
pub(crate) fn check_saw_repository(tx: &Connection, sync: &SyncRecord) -> Result<(), LedgerError> {
    let saw: bool = tx.query_row(
        "SELECT saw_repository FROM syncs WHERE id = ?1",
        params![sync.id],
        |row| row.get(0),
    )?;
    if saw {
        Ok(())
    } else {
        Err(invalid(
            "this sync has not seen the source's repository yet",
        ))
    }
}

/// An `etag` fit to be sent back: short and of visible characters. Any other is not kept, and the
/// next sync asks without one.
fn plain_etag(etag: Option<&str>) -> Option<&str> {
    etag.filter(|etag| {
        (1..=256).contains(&etag.len()) && etag.bytes().all(|b| b.is_ascii_graphic())
    })
}

/// Closes a sync as complete and writes the source's last state.
fn complete(
    tx: &Transaction<'_>,
    under: &UnderSync,
    sync: &SyncRecord,
    found: SyncFound,
    state: &SyncedState,
    left_out: Option<&LeftOut>,
) -> Result<(), LedgerError> {
    check_git_id("the commit", &state.commit_id)?;
    if let Some(tree) = &state.tree_id {
        check_git_id("the folder's tree", tree)?;
    }
    tx.execute(
        "UPDATE sync_sources SET commit_id = ?2, tree_id = ?3, etag = ?4 WHERE id = ?1",
        params![
            sync.sync_source_id,
            state.commit_id,
            state.tree_id,
            plain_etag(state.etag.as_deref())
        ],
    )?;
    // The service answers again. A wait another source of the account was told of meanwhile stays.
    tx.execute(
        "UPDATE sync_accounts
         SET limits_in_a_row = 0, not_before = CASE WHEN not_before > ?2 THEN not_before END
         WHERE account_id = (SELECT account_id FROM sync_sources WHERE id = ?1)",
        params![sync.sync_source_id, under.now.unix_millis()],
    )?;
    tx.execute(
        "UPDATE syncs SET status = 'COMPLETE', found = ?2, commit_id = ?3, skipped_json = ?4,
                          ended_at = ?5
         WHERE id = ?1",
        params![
            sync.id,
            found.as_str(),
            state.commit_id,
            left_out.map(|left_out| left_out_json(left_out).to_string()),
            under.now.unix_millis()
        ],
    )?;
    let payload = json!({
        "sync_id": sync.id,
        "sync_source_id": sync.sync_source_id,
        "number": sync.number,
        "found": found.as_str(),
        "commit_id": state.commit_id,
        "changes": changes_counted(tx, &sync.id)?,
        "skipped": left_out.map(|left_out| counts_json(&left_out.counts)),
    });
    append_sync_event(tx, under, "sync.completed", &payload)
}

/// How many changes of each kind a sync made.
fn changes_counted(tx: &Connection, sync: &str) -> Result<BTreeMap<String, i64>, LedgerError> {
    let mut statement =
        tx.prepare("SELECT change, count(*) FROM sync_changes WHERE sync_id = ?1 GROUP BY change")?;
    let counts = statement
        .query_map(params![sync], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(counts)
}

/// Closes a sync as incomplete, with the time before which its account sends nothing when a rate
/// limit stopped it.
fn stop(
    tx: &Transaction<'_>,
    under: &UnderSync,
    sync: &SyncRecord,
    because: SyncStop,
    detail: &str,
    not_before: Option<Timestamp>,
) -> Result<(), LedgerError> {
    if because == SyncStop::Account {
        wait_for_a_token(tx, sync)?;
    }
    let detail = cut(detail.trim(), DETAIL_MAX_CHARS);
    tx.execute(
        "UPDATE syncs SET status = 'INCOMPLETE', because = ?2, detail = ?3, ended_at = ?4
         WHERE id = ?1",
        params![
            sync.id,
            because.as_str(),
            (!detail.is_empty()).then_some(detail),
            under.now.unix_millis()
        ],
    )?;
    let payload = json!({
        "sync_id": sync.id,
        "sync_source_id": sync.sync_source_id,
        "number": sync.number,
        "because": because.as_str(),
        "not_before": not_before.map(Timestamp::unix_millis),
        "changes": changes_counted(tx, &sync.id)?,
    });
    append_sync_event(tx, under, "sync.incomplete", &payload)
}

/// The service refused the account of `sync` (ADR-036, 11): none of its sources syncs until the
/// person enters a new token. One entered while this sync ran is not the one refused (T9.5's
/// independent review, finding 5).
fn wait_for_a_token(tx: &Connection, sync: &SyncRecord) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO sync_accounts (account_id, waits_for_token)
         SELECT s.account_id, 1 FROM syncs y JOIN sync_sources s ON s.id = y.sync_source_id
         WHERE y.id = ?1 AND y.new_token = 0
         ON CONFLICT (account_id) DO UPDATE SET waits_for_token = 1",
        params![sync.id],
    )?;
    Ok(())
}

/// The service limited the account of `sync` (ADR-036, 11): the time before which none of its
/// sources sends anything. `named` is the time the service named, if any, cut at one day; one
/// already past names none, since this computer's clock may run ahead. Then it is one minute,
/// doubled for each limit since a sync of the account was last complete, up to an hour.
///
/// While the account already waits, this sync asked before it was told to: the same limit, so it
/// counts once, and the longer wait stays.
fn wait_for_the_limit(
    tx: &Connection,
    sync: &SyncRecord,
    named: Option<Timestamp>,
    now: Timestamp,
) -> Result<Timestamp, LedgerError> {
    let account: String = tx.query_row(
        "SELECT account_id FROM sync_sources WHERE id = ?1",
        params![sync.sync_source_id],
        |row| row.get(0),
    )?;
    let known: Option<(u32, Option<i64>)> = tx
        .query_row(
            "SELECT limits_in_a_row, not_before FROM sync_accounts WHERE account_id = ?1",
            params![account],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (in_a_row, not_before) = known.unwrap_or_default();
    let a_day_on =
        Timestamp::from_unix_millis(now.unix_millis().saturating_add(LONGEST_NAMED_WAIT_MS));
    let named = named
        .filter(|until| *until > now)
        .map(|until| until.min(a_day_on));
    let waiting = not_before
        .map(Timestamp::from_unix_millis)
        .filter(|until| *until > now);
    let (until, in_a_row) = match waiting {
        Some(known) => (named.map_or(known, |named| named.max(known)), in_a_row),
        None => {
            let doubled = || Timestamp::from_unix_millis(now.unix_millis() + wait_after(in_a_row));
            (named.unwrap_or_else(doubled), in_a_row.saturating_add(1))
        }
    };
    tx.execute(
        "INSERT INTO sync_accounts (account_id, not_before, limits_in_a_row) VALUES (?1, ?2, ?3)
         ON CONFLICT (account_id) DO UPDATE
           SET not_before = excluded.not_before, limits_in_a_row = excluded.limits_in_a_row",
        params![account, until.unix_millis(), in_a_row],
    )?;
    Ok(until)
}

/// How long to wait after a rate limit that named no time, when `in_a_row` came before it.
fn wait_after(in_a_row: u32) -> i64 {
    2_i64
        .checked_pow(in_a_row)
        .and_then(|times| times.checked_mul(FIRST_WAIT_MS))
        .map_or(LONGEST_WAIT_MS, |wait| wait.min(LONGEST_WAIT_MS))
}

/// Closes every sync Core left running when it stopped, of every workspace, as incomplete
/// (ADR-036, 2): Core calls it when it starts, before any sync. What such a sync wrote is whole
/// and stays; the next one lists the folder again.
pub fn close_interrupted_syncs<I>(
    database: &Database,
    mut ids: I,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError>
where
    I: IdSource + Send + 'static,
{
    database.writer().transact(move |tx| {
        let open: Vec<(String, String)> = {
            let mut statement = tx.prepare(
                "SELECT id, workspace_id FROM syncs WHERE status = 'RUNNING' ORDER BY started_at, id",
            )?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut closed = Vec::new();
        for (sync, workspace) in open {
            let under = UnderSync {
                workspace: workspace
                    .parse()
                    .map_err(|_| invalid("stored sync record: its workspace"))?,
                sync,
                event: EventId::new(&mut ids),
                now,
            };
            let sync = running(tx, &under)?;
            let because = SyncStop::Interrupted;
            stop(tx, &under, &sync, because, "Delego stopped while it ran", None)?;
            closed.push(sync.id);
        }
        Ok(closed)
    })
}

/// The person entered a new token for an account (ADR-036, 11): when the service had refused the
/// old one, the account's sources may sync again, and a sync that still runs with the old one
/// makes them wait no more. `sync.account_ready`. No sync starts by itself. Answers the sources
/// that waited, by their ids.
pub fn account_has_new_token(
    database: &Database,
    workspace: WorkspaceId,
    account_id: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let account_id = account_id.to_string();
    database.writer().transact(move |tx| {
        let of_account = params![workspace.to_string(), account_id];
        let refused = tx.execute(
            "UPDATE sync_accounts SET waits_for_token = 0
             WHERE account_id = ?2 AND waits_for_token = 1
               AND EXISTS (SELECT 1 FROM accounts WHERE id = ?2 AND workspace_id = ?1)",
            of_account,
        )?;
        let running = ids_with(
            tx,
            "SELECT y.id FROM syncs y JOIN sync_sources s ON s.id = y.sync_source_id
             WHERE s.workspace_id = ?1 AND s.account_id = ?2 AND y.status = 'RUNNING'
               AND y.new_token = 0 ORDER BY y.started_at, y.id",
            of_account,
        )?;
        for sync in &running {
            tx.execute(
                "UPDATE syncs SET new_token = 1 WHERE id = ?1",
                params![sync],
            )?;
        }
        if refused == 0 && running.is_empty() {
            return Ok(Vec::new());
        }
        let waited = if refused == 0 {
            Vec::new()
        } else {
            ids_with(
                tx,
                "SELECT id FROM sync_sources
                 WHERE workspace_id = ?1 AND account_id = ?2 AND removed_at IS NULL
                 ORDER BY name, id",
                of_account,
            )?
        };
        let payload = json!({
            "account_id": account_id,
            "sync_source_ids": waited,
            "running_sync_ids": running,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "sync.account_ready", &payload, now)?;
        Ok(waited)
    })
}

/// The ids `sql` answers.
fn ids_with(tx: &Connection, sql: &str, values: &[&dyn ToSql]) -> Result<Vec<String>, LedgerError> {
    let mut statement = tx.prepare(sql)?;
    let ids = statement
        .query_map(values, |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

// ---------------------------------------------------------------------------------------------
// What a listing left out
// ---------------------------------------------------------------------------------------------

/// Counts every left-out file and names the first ones. Invariant: a repository of ten thousand
/// refused names fills neither the database nor a window.
fn left_out_of(skipped: &[SkippedFile], other_types: usize) -> Result<LeftOut, LedgerError> {
    let mut counts = BTreeMap::new();
    for file in skipped {
        if matches!(
            file.reason,
            RemovalReason::Gone | RemovalReason::SourceRemoved
        ) {
            return Err(invalid("a listed file is left out for what it is"));
        }
        if (file.reason == RemovalReason::NotRead) != file.refusal.is_some() {
            return Err(invalid("a file is not read with the reader's refusal"));
        }
        *counts.entry(file.reason).or_insert(0) += 1;
    }
    let first = skipped
        .iter()
        .take(SYNC_SKIPPED_LISTED)
        .map(|file| SkippedFile {
            path: cut(&file.path, SKIPPED_PATH_MAX_CHARS),
            ..file.clone()
        })
        .collect();
    Ok(LeftOut {
        counts,
        first,
        other_types,
    })
}

fn counts_json(counts: &BTreeMap<RemovalReason, usize>) -> Value {
    Value::Object(
        counts
            .iter()
            .map(|(reason, count)| (reason.as_str().to_string(), json!(count)))
            .collect(),
    )
}

fn left_out_json(left_out: &LeftOut) -> Value {
    let first: Vec<Value> = left_out
        .first
        .iter()
        .map(|file| {
            let mut said = json!({"path": file.path, "reason": file.reason.as_str()});
            if let Some(refusal) = file.refusal {
                said["refusal"] = json!(refusal);
            }
            said
        })
        .collect();
    json!({
        "counts": counts_json(&left_out.counts),
        "first": first,
        "other_types": left_out.other_types,
    })
}

fn left_out_from(text: &str) -> Option<LeftOut> {
    let value: Value = serde_json::from_str(text).ok()?;
    let number = |value: &Value| value.as_u64().and_then(|n| usize::try_from(n).ok());
    let counts = value["counts"]
        .as_object()?
        .iter()
        .map(|(reason, count)| Some((RemovalReason::parse(reason)?, number(count)?)))
        .collect::<Option<_>>()?;
    let first = value["first"]
        .as_array()?
        .iter()
        .map(|file| {
            Some(SkippedFile {
                path: file["path"].as_str()?.to_string(),
                reason: RemovalReason::parse(file["reason"].as_str()?)?,
                refusal: match &file["refusal"] {
                    Value::Null => None,
                    kept => Some(Refusal::deserialize(kept).ok()?),
                },
            })
        })
        .collect::<Option<_>>()?;
    Some(LeftOut {
        counts,
        first,
        other_types: number(&value["other_types"])?,
    })
}
