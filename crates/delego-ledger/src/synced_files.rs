//! The files a sync keeps, removes and brings back (M9 T9.5; ADR-036, 5, 7 and 9).
//!
//! Invariants protected here:
//! - Only a running sync of an active source, which has seen the source's repository, writes a
//!   file; nothing here reads the network or a file.
//! - A file's version, passages, blob id and event are one transaction, after its content is
//!   stored. So is each removal. A sync cut off leaves no half file.
//! - Every synced document is untrusted and has its source's data class.
//! - A name that is no plain path in the folder makes no document: the path rules, no `\`, which
//!   they read as `/`, and no character that hides text or breaks its line.
//! - A document is removed while one of its removals has not returned. Each removal has an id of
//!   its own, so the person's look at one never covers a later one. Nothing is deleted: its
//!   versions stay.
//! - The same bytes again make nothing new: no version, no change, no event.
//! - A file the reader refused is kept with its refusal and the reader's version: that reader does
//!   not read it again, another does (M10 T10.7; ADR-037, 9). `NOT_READ` never stands without the
//!   refusal.

use crate::events::LedgerError;
use crate::knowledge::invalid;
use crate::sync_sources::{
    SyncRecord, SyncSourceRecord, UnderSync, append_sync_event, check_git_id, check_saw_repository,
    running, sync_source,
};
use delego_domain::document::Way;
use delego_domain::reading::{Refusal, Why};
use delego_domain::text::is_invisible;
use delego_domain::{DocumentRemovalId, IdSource, SourceId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::documents::{
    NewPassage, NewReading, NewVersion, is_removed, record_passages, record_version,
};
use delego_storage::paths::check_logical_path;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Why a file of a source is not kept, and so why its document is removed (ADR-036, 5, 7 and 13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RemovalReason {
    /// Not in a whole listing any more.
    Gone,
    TooLarge,
    NotUtf8,
    Link,
    Submodule,
    RefusedName,
    /// One of two paths that differ only in case.
    SameButCase,
    /// The person removed the source from Delego.
    SourceRemoved,
    /// The reader refused it. Its refusal is kept beside, wherever this reason is.
    NotRead,
}

impl RemovalReason {
    const ALL: [RemovalReason; 9] = [
        RemovalReason::Gone,
        RemovalReason::TooLarge,
        RemovalReason::NotUtf8,
        RemovalReason::Link,
        RemovalReason::Submodule,
        RemovalReason::RefusedName,
        RemovalReason::SameButCase,
        RemovalReason::SourceRemoved,
        RemovalReason::NotRead,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RemovalReason::Gone => "GONE",
            RemovalReason::TooLarge => "TOO_LARGE",
            RemovalReason::NotUtf8 => "NOT_UTF8",
            RemovalReason::Link => "LINK",
            RemovalReason::Submodule => "SUBMODULE",
            RemovalReason::RefusedName => "REFUSED_NAME",
            RemovalReason::SameButCase => "SAME_BUT_CASE",
            RemovalReason::SourceRemoved => "SOURCE_REMOVED",
            RemovalReason::NotRead => "NOT_READ",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == text)
    }
}

/// What a sync did to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileChange {
    /// A document's first version.
    New,
    /// A later version.
    Version,
    /// A removed document is there again.
    Back,
    Removed,
}

impl FileChange {
    pub fn as_str(self) -> &'static str {
        match self {
            FileChange::New => "NEW",
            FileChange::Version => "VERSION",
            FileChange::Back => "BACK",
            FileChange::Removed => "REMOVED",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            FileChange::New,
            FileChange::Version,
            FileChange::Back,
            FileChange::Removed,
        ]
        .into_iter()
        .find(|change| change.as_str() == text)
    }
}

/// A file a sync read: its bytes checked against the listing and stored, its text split, or what
/// the reader answered of it.
#[derive(Clone, Debug)]
pub struct SyncedFile {
    /// In the source's folder, with `/`.
    pub path: String,
    /// The id the listing named, which the bytes gave.
    pub blob_id: String,
    /// The id it gets if it is a new version.
    pub version_id: SourceId,
    pub sha256: [u8; 32],
    pub size: u64,
    pub media_type: String,
    /// For a PDF, Word or Excel file, its content in the store.
    pub reading: Option<NewReading>,
    pub passages: Vec<NewPassage>,
}

/// Why the bytes of a file are not kept, once read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefusedBytes {
    /// No text. They stay that.
    NotUtf8,
    /// A reader refused them.
    NotRead(RefusedBy),
}

/// What a reader refused, and which one: another version of it may read the same bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedBy {
    pub refusal: Refusal,
    /// The reader's version.
    pub reader: String,
}

impl RefusedBytes {
    pub(crate) fn reason(&self) -> RemovalReason {
        match self {
            RefusedBytes::NotUtf8 => RemovalReason::NotUtf8,
            RefusedBytes::NotRead(_) => RemovalReason::NotRead,
        }
    }

    pub(crate) fn by(&self) -> Option<&RefusedBy> {
        match self {
            RefusedBytes::NotUtf8 => None,
            RefusedBytes::NotRead(by) => Some(by),
        }
    }
}

/// Who reads now: what it refused before is not read again, except what follows.
#[derive(Clone, Copy, Debug)]
pub struct ReadingNow<'a> {
    /// The version of the reader.
    pub reader: &'a str,
    /// The person started this sync. A file on which the reader itself failed, perhaps because
    /// the computer was busy, is then read again; a routine would do so at each firing.
    pub person: bool,
}

/// What keeping a file did: the document's latest version, and the changes, none when it held
/// the same bytes already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFile {
    pub source_id: String,
    pub version: u32,
    pub changes: Vec<FileChange>,
}

/// A file of a source whose bytes were read: what Core compares a listing with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedFileRecord {
    pub path: String,
    /// Its document's latest version holds these bytes; `None` when it never was text.
    pub blob_id: Option<String>,
    /// The bytes last read and refused.
    pub refused_blob_id: Option<String>,
    /// What refused them; `None` when they are no text.
    pub refused_by: Option<RefusedBy>,
    /// Its document's latest version, if there is one.
    pub source_id: Option<String>,
    /// Why the document is removed now; `None` when it is not.
    pub removed: Option<RemovalReason>,
}

impl SyncedFileRecord {
    /// Whether the bytes `blob_id` were refused and need no reading now: text that is none stays
    /// so, a file is asked of a reader that has not refused it.
    pub fn refused(&self, blob_id: &str, now: ReadingNow<'_>) -> bool {
        self.refused_blob_id.as_deref() == Some(blob_id) && !self.to_read_again(now)
    }

    /// Whether the bytes last refused are worth another reading now.
    pub fn to_read_again(&self, now: ReadingNow<'_>) -> bool {
        self.refused_by.as_ref().is_some_and(|by| {
            by.reader != now.reader || (now.person && by.refusal.why == Why::ReaderFailed)
        })
    }

    /// Why the bytes last refused were.
    pub fn refused_bytes(&self) -> RefusedBytes {
        match &self.refused_by {
            None => RefusedBytes::NotUtf8,
            Some(by) => RefusedBytes::NotRead(by.clone()),
        }
    }
}

/// One change of one sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncChangeRecord {
    pub path: String,
    pub change: FileChange,
    /// The document's latest version then.
    pub source_id: String,
    pub version: u32,
    /// The removal it made or ended.
    pub removal_id: Option<String>,
    pub reason: Option<RemovalReason>,
    /// With the reason `NotRead`: what the reader said.
    pub refusal: Option<Refusal>,
}

/// The origin of the document kept for `path` of source `source` (ADR-036, 7).
pub fn synced_origin(source: &str, path: &str) -> String {
    format!("sync:{source}/{path}")
}

/// Whether a name of the repository that holds `c` shows something else than it is (ADR-036, 5):
/// a control character, one that shows nothing, a line or paragraph separator, or the blank
/// Braille pattern. A space of another width shows as a space, and is kept.
pub(crate) fn hides_text(c: char) -> bool {
    c.is_control() || is_invisible(c) || matches!(c, '\u{2028}' | '\u{2029}' | '\u{2800}')
}

/// Whether `path` may name a synced document (ADR-036, 5): the path rules, with no `\` and no
/// character that shows nothing, also a line or paragraph separator and the blank Braille
/// pattern. The reason is a refusal's words, without the name.
pub fn check_synced_path(path: &str) -> Result<(), String> {
    if path.contains('\\') {
        return Err("it holds `\\`, which Windows reads as `/`".to_string());
    }
    if path.chars().any(hides_text) {
        return Err("it holds a character that hides text".to_string());
    }
    check_logical_path(path)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The sync and the source a write is for. Invariant: every write of a file goes through here.
/// A removal checks no name: a document kept under a name a later build refuses is still removed.
fn writing(
    tx: &Connection,
    under: &UnderSync,
) -> Result<(SyncRecord, SyncSourceRecord), LedgerError> {
    let sync = running(tx, under)?;
    check_saw_repository(tx, &sync)?;
    let source = sync_source(tx, under.workspace, &sync.sync_source_id)?
        .filter(|source| source.removed_at.is_none())
        .ok_or(LedgerError::UnknownSyncSource)?;
    Ok((sync, source))
}

/// Refuses a file whose name is not kept (ADR-036, 5).
fn check_kept_name(path: &str) -> Result<(), LedgerError> {
    check_synced_path(path)
        .map_err(|reason| invalid(format!("this file's name is not kept: {reason}")))
}

/// The removal of the document `origin` not yet returned, if it is removed now.
fn removal_now(
    tx: &Connection,
    workspace: WorkspaceId,
    origin: &str,
) -> Result<Option<String>, LedgerError> {
    Ok(tx
        .query_row(
            "SELECT id FROM document_removals
             WHERE workspace_id = ?1 AND origin = ?2 AND returned_at IS NULL",
            params![workspace.to_string(), origin],
            |row| row.get(0),
        )
        .optional()?)
}

/// The latest version of the document `origin`: its id and number.
fn latest_version(
    tx: &Connection,
    workspace: WorkspaceId,
    origin: &str,
) -> Result<Option<(String, u32)>, LedgerError> {
    Ok(tx
        .query_row(
            "SELECT id, version FROM sources WHERE workspace_id = ?1 AND origin = ?2
             ORDER BY version DESC LIMIT 1",
            params![workspace.to_string(), origin],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Marks the document `origin` removed. The caller has checked that it is not: a second mark of a
/// document removed now fails on the table's index.
fn mark_removed(
    tx: &Connection,
    workspace: WorkspaceId,
    source: &str,
    origin: &str,
    (reason, refusal): (RemovalReason, Option<Refusal>),
    (removal, now): (DocumentRemovalId, Timestamp),
) -> Result<String, LedgerError> {
    let id = removal.to_string();
    tx.execute(
        "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                        removed_at, refusal_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            workspace.to_string(),
            origin,
            source,
            reason.as_str(),
            now.unix_millis(),
            refusal.as_ref().map(refusal_json).transpose()?
        ],
    )?;
    Ok(id)
}

fn refusal_json(refusal: &Refusal) -> Result<String, LedgerError> {
    serde_json::to_string(refusal).map_err(|_| invalid("a refusal that cannot be written"))
}

fn refusal_of(kept: Option<String>) -> Result<Option<Refusal>, LedgerError> {
    kept.map(|kept| {
        serde_json::from_str(&kept).map_err(|_| invalid("stored sync record: a refusal"))
    })
    .transpose()
}

/// Ends the removal of the document `origin`, if it is removed: it is the same document again.
/// Answers that removal's id.
fn bring_back(
    tx: &Connection,
    under: &UnderSync,
    origin: &str,
) -> Result<Option<String>, LedgerError> {
    let Some(removal) = removal_now(tx, under.workspace, origin)? else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE document_removals SET returned_at = ?2 WHERE id = ?1",
        params![removal, under.now.unix_millis()],
    )?;
    Ok(Some(removal))
}

fn record_change(
    tx: &Connection,
    sync: &SyncRecord,
    path: &str,
    change: FileChange,
    source_id: &str,
    removal: Option<&str>,
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO sync_changes (sync_id, path, change, source_id, removal_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![sync.id, path, change.as_str(), source_id, removal],
    )?;
    Ok(())
}

/// Keeps a file a running sync read (ADR-036, 5, 7 and 9): a new version of its document unless
/// the latest one holds the same bytes, with its passages, and the document back if it was
/// removed. One transaction with `sync.document_kept`, or nothing at all when nothing changed.
pub fn keep_synced_file(
    database: &Database,
    under: UnderSync,
    file: SyncedFile,
) -> Result<KeptFile, LedgerError> {
    check_git_id("the file", &file.blob_id)?;
    check_kept_name(&file.path)?;
    database.writer().transact(move |tx| {
        let (sync, source) = writing(tx, &under)?;
        let origin = synced_origin(&source.id, &file.path);
        let stored = record_version(
            tx,
            &NewVersion {
                id: file.version_id,
                workspace: under.workspace,
                origin: origin.clone(),
                sha256: file.sha256,
                size: file.size,
                media_type: file.media_type.clone(),
                way: Way::Synced,
                data_class: source.data_class,
                added_at: under.now,
                reading: file.reading.clone(),
            },
        )?;
        keep_blob(tx, &source.id, &file)?;
        let mut changes = Vec::new();
        let returned = bring_back(tx, &under, &origin)?;
        if let Some(removal) = &returned {
            changes.push(FileChange::Back);
            let change = FileChange::Back;
            record_change(tx, &sync, &file.path, change, &stored.id, Some(removal))?;
        }
        if stored.made {
            record_passages(tx, &stored.id, &file.passages)?;
            let change = match stored.version {
                1 => FileChange::New,
                _ => FileChange::Version,
            };
            changes.push(change);
            record_change(tx, &sync, &file.path, change, &stored.id, None)?;
        }
        if !changes.is_empty() {
            let said: Vec<&str> = changes.iter().map(|change| change.as_str()).collect();
            let mut payload = json!({
                "sync_id": sync.id,
                "sync_source_id": source.id,
                "path": file.path,
                "source_id": stored.id,
                "version": stored.version,
                "sha256": hex(&file.sha256),
                "size": file.size,
                "data_class": source.data_class.as_str(),
                "changes": said,
                // The removal it ends, when its document was removed.
                "removal_id": returned,
            });
            if let Some(reading) = &file.reading {
                payload["reading"] = json!({
                    "format": reading.format.as_str(),
                    "reader": reading.reader,
                    "sha256": hex(&reading.sha256),
                });
            }
            append_sync_event(tx, &under, "sync.document_kept", &payload)?;
        }
        Ok(KeptFile {
            source_id: stored.id,
            version: stored.version,
            changes,
        })
    })
}

/// Remembers the bytes the document of a file holds. Invariant: the same bytes are never both
/// kept and refused, as when another reader read what one refused.
fn keep_blob(tx: &Connection, source: &str, file: &SyncedFile) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO synced_files (sync_source_id, path, blob_id) VALUES (?1, ?2, ?3)
         ON CONFLICT (sync_source_id, path) DO UPDATE SET blob_id = excluded.blob_id",
        params![source, file.path, file.blob_id],
    )?;
    tx.execute(
        "UPDATE synced_files
         SET refused_blob_id = NULL, refusal_json = NULL, refused_reader = NULL
         WHERE sync_source_id = ?1 AND path = ?2 AND refused_blob_id = ?3",
        params![source, file.path, file.blob_id],
    )?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The blob id of the bytes the document of `path` of `source` holds, if it has one.
fn kept_blob(tx: &Connection, source: &str, path: &str) -> Result<Option<String>, LedgerError> {
    let found: Option<Option<String>> = tx
        .query_row(
            "SELECT blob_id FROM synced_files WHERE sync_source_id = ?1 AND path = ?2",
            params![source, path],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.flatten())
}

/// Remembers the bytes of `path` refused last, and by what. Answers whether that is new.
fn refuse_blob(
    tx: &Connection,
    source: &str,
    (path, blob_id): (&str, &str),
    by: Option<&RefusedBy>,
) -> Result<bool, LedgerError> {
    let refusal = by.map(|by| refusal_json(&by.refusal)).transpose()?;
    let reader = by.map(|by| by.reader.as_str());
    let same: bool = tx.query_row(
        "SELECT count(*) > 0 FROM synced_files
         WHERE sync_source_id = ?1 AND path = ?2 AND refused_blob_id = ?3
           AND refusal_json IS ?4 AND refused_reader IS ?5",
        params![source, path, blob_id, refusal, reader],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO synced_files (sync_source_id, path, refused_blob_id, refusal_json,
                                   refused_reader)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (sync_source_id, path)
           DO UPDATE SET refused_blob_id = excluded.refused_blob_id,
                         refusal_json = excluded.refusal_json,
                         refused_reader = excluded.refused_reader",
        params![source, path, blob_id, refusal, reader],
    )?;
    Ok(!same)
}

/// A removed file is there again with the bytes its document's latest version holds: the same
/// document, with nothing read (ADR-036, 7). `sync.document_back`.
pub fn bring_back_synced_file(
    database: &Database,
    under: UnderSync,
    path: &str,
    blob_id: &str,
) -> Result<(), LedgerError> {
    check_kept_name(path)?;
    let (path, blob_id) = (path.to_string(), blob_id.to_string());
    database.writer().transact(move |tx| {
        let (sync, source) = writing(tx, &under)?;
        let origin = synced_origin(&source.id, &path);
        let Some(removal) = bring_back(tx, &under, &origin)? else {
            return Err(invalid("this file's document is not removed"));
        };
        if kept_blob(tx, &source.id, &path)? != Some(blob_id) {
            return Err(invalid(
                "this file is not as it was when its document was removed: read it first",
            ));
        }
        let (source_id, version) = latest_version(tx, under.workspace, &origin)?
            .ok_or_else(|| invalid("the document is gone"))?;
        let change = FileChange::Back;
        record_change(tx, &sync, &path, change, &source_id, Some(&removal))?;
        let payload = json!({
            "sync_id": sync.id,
            "sync_source_id": source.id,
            "path": path,
            "source_id": source_id,
            "version": version,
            "removal_id": removal,
        });
        append_sync_event(tx, &under, "sync.document_back", &payload)
    })
}

/// Removes the document of `path`, with `sync.document_removed`. The caller has checked that it
/// is there and not removed.
fn remove_document(
    tx: &Transaction<'_>,
    under: &UnderSync,
    (sync, source): (&SyncRecord, &SyncSourceRecord),
    path: &str,
    (reason, refusal): (RemovalReason, Option<Refusal>),
    removal: DocumentRemovalId,
) -> Result<String, LedgerError> {
    let origin = synced_origin(&source.id, path);
    let (source_id, version) = latest_version(tx, under.workspace, &origin)?
        .ok_or_else(|| invalid("this file has no document"))?;
    let at = (removal, under.now);
    let why = (reason, refusal);
    let removal = mark_removed(tx, under.workspace, &source.id, &origin, why, at)?;
    let change = FileChange::Removed;
    record_change(tx, sync, path, change, &source_id, Some(&removal))?;
    let mut payload = json!({
        "sync_id": sync.id,
        "sync_source_id": source.id,
        "path": path,
        "source_id": source_id,
        "version": version,
        "removal_id": removal,
        "reason": reason.as_str(),
    });
    if let Some(refusal) = refusal {
        payload["refusal"] = json!(refusal);
    }
    append_sync_event(tx, under, "sync.document_removed", &payload)?;
    Ok(removal)
}

/// A kept file is gone, or would be skipped now (ADR-036, 5 and 7): its document is marked
/// removed, with the reason. Its versions stay. Answers the removal's id.
pub fn remove_synced_file(
    database: &Database,
    under: UnderSync,
    path: &str,
    reason: RemovalReason,
    removal: DocumentRemovalId,
) -> Result<String, LedgerError> {
    if reason == RemovalReason::SourceRemoved {
        return Err(invalid("only removing the source gives this reason"));
    }
    if reason == RemovalReason::NotRead {
        return Err(invalid("only a reader's refusal gives this reason"));
    }
    let path = path.to_string();
    database.writer().transact(move |tx| {
        let (sync, source) = writing(tx, &under)?;
        let origin = synced_origin(&source.id, &path);
        if removal_now(tx, under.workspace, &origin)?.is_some() {
            return Err(invalid("this file's document is already removed"));
        }
        let why = (reason, None);
        remove_document(tx, &under, (&sync, &source), &path, why, removal)
    })
}

/// A file was read and is no text (ADR-036, 3 and 5), or the reader refused it (ADR-037, 9). Its
/// blob id is kept, so it is not read again while it stays the same. A document it had is removed,
/// with the reason: an old version is never left looking current. Again with the same bytes and
/// the same refusal, nothing is written.
pub fn refuse_synced_file(
    database: &Database,
    under: UnderSync,
    path: &str,
    (blob_id, why): (&str, RefusedBytes),
    removal: DocumentRemovalId,
) -> Result<(), LedgerError> {
    check_git_id("the file", blob_id)?;
    check_kept_name(path)?;
    let (path, blob_id) = (path.to_string(), blob_id.to_string());
    database.writer().transact(move |tx| {
        let (sync, source) = writing(tx, &under)?;
        let kept = kept_blob(tx, &source.id, &path)?;
        let new = refuse_blob(tx, &source.id, (&path, &blob_id), why.by())?;
        let origin = synced_origin(&source.id, &path);
        if kept.is_some() && removal_now(tx, under.workspace, &origin)?.is_none() {
            let why = (why.reason(), why.by().map(|by| by.refusal));
            remove_document(tx, &under, (&sync, &source), &path, why, removal)?;
        } else if new {
            let mut payload = json!({
                "sync_id": sync.id,
                "sync_source_id": source.id,
                "path": path,
                "blob_id": blob_id,
                "reason": why.reason().as_str(),
            });
            if let Some(by) = why.by() {
                payload["refusal"] = json!(by.refusal);
                payload["reader"] = by.reader.as_str().into();
            }
            append_sync_event(tx, &under, "sync.file_refused", &payload)?;
        }
        Ok(())
    })
}

/// A whole listing names other bytes at `path` than `blob_id`, refused before, or no such file:
/// they are forgotten, and no others. So what stays remembered as refused is what the folder
/// holds, and only that makes another reader look at a folder that did not change. Nothing the
/// person sees changes; the change is an event all the same, as every change is (ADR-036).
pub fn forget_refused_bytes(
    database: &Database,
    under: UnderSync,
    path: &str,
    blob_id: &str,
) -> Result<(), LedgerError> {
    let (path, blob_id) = (path.to_string(), blob_id.to_string());
    database.writer().transact(move |tx| {
        let (sync, source) = writing(tx, &under)?;
        // A file that never was kept has nothing else to remember.
        let whole = tx.execute(
            "DELETE FROM synced_files
             WHERE sync_source_id = ?1 AND path = ?2 AND refused_blob_id = ?3 AND blob_id IS NULL",
            params![source.id, path, blob_id],
        )?;
        let beside = tx.execute(
            "UPDATE synced_files
             SET refused_blob_id = NULL, refusal_json = NULL, refused_reader = NULL
             WHERE sync_source_id = ?1 AND path = ?2 AND refused_blob_id = ?3",
            params![source.id, path, blob_id],
        )?;
        if whole + beside > 0 {
            let payload = json!({
                "sync_id": sync.id,
                "sync_source_id": source.id,
                "path": path,
                "blob_id": blob_id,
            });
            append_sync_event(tx, &under, "sync.refused_bytes_forgotten", &payload)?;
        }
        Ok(())
    })
}

/// The person removed the source (ADR-036, 13): marks each of its documents not yet removed as
/// removed, with the reason `SOURCE_REMOVED`. Answers each one's latest version and its removal.
pub(crate) fn mark_source_removed<I: IdSource>(
    tx: &Connection,
    workspace: WorkspaceId,
    source: &str,
    ids: &mut I,
    now: Timestamp,
) -> Result<Vec<(String, String)>, LedgerError> {
    let mut removed = Vec::new();
    for file in synced_files(tx, workspace, source)? {
        // A file that never was text has no document to remove.
        let (Some(source_id), None) = (file.source_id, file.removed) else {
            continue;
        };
        let origin = synced_origin(source, &file.path);
        let at = (DocumentRemovalId::new(ids), now);
        let why = (RemovalReason::SourceRemoved, None);
        let removal = mark_removed(tx, workspace, source, &origin, why, at)?;
        removed.push((source_id, removal));
    }
    Ok(removed)
}

fn reason_of(text: Option<String>) -> Result<Option<RemovalReason>, LedgerError> {
    text.map(|text| {
        RemovalReason::parse(&text).ok_or_else(|| invalid("stored sync record: a reason"))
    })
    .transpose()
}

/// The files of source `source` of `workspace` whose bytes were read, by path: what Core compares
/// a listing with. Nothing for another workspace's source.
pub fn synced_files(
    connection: &Connection,
    workspace: WorkspaceId,
    source: &str,
) -> Result<Vec<SyncedFileRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT f.path, f.blob_id, f.refused_blob_id,
                (SELECT s.id FROM sources s
                 WHERE s.workspace_id = ss.workspace_id
                   AND s.origin = 'sync:' || f.sync_source_id || '/' || f.path
                 ORDER BY s.version DESC LIMIT 1),
                (SELECT d.reason FROM document_removals d
                 WHERE d.workspace_id = ss.workspace_id
                   AND d.origin = 'sync:' || f.sync_source_id || '/' || f.path
                   AND d.returned_at IS NULL),
                f.refusal_json, f.refused_reader
         FROM synced_files f JOIN sync_sources ss ON ss.id = f.sync_source_id
         WHERE f.sync_source_id = ?1 AND ss.workspace_id = ?2 ORDER BY f.path",
    )?;
    let rows = statement
        .query_map(params![source, workspace.to_string()], |row| {
            let file = SyncedFileRecord {
                path: row.get(0)?,
                blob_id: row.get(1)?,
                refused_blob_id: row.get(2)?,
                refused_by: None,
                source_id: row.get(3)?,
                removed: None,
            };
            let reason: Option<String> = row.get(4)?;
            let refusal: Option<String> = row.get(5)?;
            let reader: Option<String> = row.get(6)?;
            Ok((file, reason, refusal, reader))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(file, reason, refusal, reader)| {
            let refused_by = refusal_of(refusal)?
                .zip(reader)
                .map(|(refusal, reader)| RefusedBy { refusal, reader });
            Ok(SyncedFileRecord {
                removed: reason_of(reason)?,
                refused_by,
                ..file
            })
        })
        .collect()
}

/// What sync `sync` of `workspace` changed, by path. Nothing for another workspace's sync.
pub fn sync_changes(
    connection: &Connection,
    workspace: WorkspaceId,
    sync: &str,
) -> Result<Vec<SyncChangeRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT c.path, c.change, c.source_id, s.version, c.removal_id, d.reason, d.refusal_json
         FROM sync_changes c
         JOIN syncs y ON y.id = c.sync_id
         JOIN sources s ON s.id = c.source_id
         LEFT JOIN document_removals d ON d.id = c.removal_id
         WHERE c.sync_id = ?1 AND y.workspace_id = ?2 ORDER BY c.path, c.change",
    )?;
    let rows = statement
        .query_map(params![sync, workspace.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u32>(3)?,
                row.get::<_, Option<String>>(4)?,
                (
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(path, change, source_id, version, removal_id, why)| {
            Ok(SyncChangeRecord {
                path,
                change: FileChange::parse(&change)
                    .ok_or_else(|| invalid("stored sync record: a change"))?,
                source_id,
                version,
                removal_id,
                reason: reason_of(why.0)?,
                refusal: refusal_of(why.1)?,
            })
        })
        .collect()
}

/// Each document sync `sync` removed, with the first document it made that holds the same
/// content (ADR-036, 7; Silviu): probably one renamed. A hint to the person that changes
/// nothing, because two files may hold the same content. Each removed document once, so many
/// files of one content never make a list of pairs.
pub fn same_content_in_sync(
    connection: &Connection,
    workspace: WorkspaceId,
    sync: &str,
) -> Result<Vec<(String, String)>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT gone.path, MIN(made.path)
         FROM sync_changes gone
         JOIN syncs y ON y.id = gone.sync_id
         JOIN sources old ON old.id = gone.source_id
         JOIN sync_changes made ON made.sync_id = gone.sync_id AND made.change = 'NEW'
         JOIN sources new ON new.id = made.source_id AND new.sha256 = old.sha256
         WHERE gone.sync_id = ?1 AND gone.change = 'REMOVED' AND y.workspace_id = ?2
         GROUP BY gone.path ORDER BY gone.path",
    )?;
    let pairs = statement
        .query_map(params![sync, workspace.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<_, _>>()?;
    Ok(pairs)
}

// ---------------------------------------------------------------------------------------------
// What rests on a removed document (ADR-036, 8)
// ---------------------------------------------------------------------------------------------

/// A document, removed now, that a relation or a memory item rests on, whose removal the person
/// has not seen for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentRemoved {
    /// A `DocumentRemovalId`: the person's look is at this one.
    pub removal_id: String,
    /// The newest version of the document it rests on.
    pub source_id: String,
    pub reason: RemovalReason,
    pub removed_at: Timestamp,
}

/// A decision of the person on what rests on documents: who makes it, and the removals its
/// confirmation showed (ADR-036, 8). Invariant (T9.5's independent review, finding 2): it covers
/// those and no other, so a document removed while the confirmation was open still needs a look.
/// One shown that has returned since needs none.
#[derive(Clone, Copy, Debug)]
pub struct PersonDecision<'a> {
    pub by: &'a str,
    /// The ids of the removals shown ([`DocumentRemoved::removal_id`]).
    pub removals: &'a [String],
    /// The newer versions of documents shown, each a document's newest version (a source id),
    /// as the item's `newer_versions` named them (M9 T9.8): the decision covers those and no
    /// other, compared by version, never by time.
    pub newer_versions: &'a [String],
}

/// What the person decides on, as `removals_seen` names it: by its id across its versions, which
/// all rest on the same documents.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RestingOn<'a> {
    Relation(&'a str),
    Memory(&'a str),
}

impl<'a> RestingOn<'a> {
    fn columns(self) -> (&'static str, &'a str) {
        match self {
            RestingOn::Relation(id) => ("RELATION", id),
            RestingOn::Memory(id) => ("MEMORY", id),
        }
    }
}

/// The removals, not returned, of the documents `item` rests on (`sources`, document versions)
/// that no decision of the person on `item` covers, by the documents' origins. Invariant: a
/// removal is seen because a decision recorded it, never because of its time, so a clock that
/// went back hides none.
pub(crate) fn removals_to_see<'s>(
    connection: &Connection,
    item: RestingOn<'_>,
    sources: impl Iterator<Item = &'s str>,
) -> Result<Vec<DocumentRemoved>, LedgerError> {
    let (kind, id) = item.columns();
    // Prepared once per connection: a chain of impact reads thousands of relations (T8.8).
    let mut statement = connection.prepare_cached(
        "SELECT d.origin, used.version, d.id, d.reason, d.removed_at
         FROM sources used JOIN document_removals d
           ON d.workspace_id = used.workspace_id AND d.origin = used.origin
          AND d.returned_at IS NULL
         WHERE used.id = ?1 AND NOT EXISTS (
           SELECT 1 FROM removals_seen seen
           WHERE seen.removal_id = d.id AND seen.item_kind = ?2 AND seen.item_id = ?3)",
    )?;
    let mut found: BTreeMap<String, (i64, DocumentRemoved)> = BTreeMap::new();
    for source_id in sources.collect::<BTreeSet<_>>() {
        let removed = statement
            .query_row(params![source_id, kind, id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .optional()?;
        let Some((origin, version, removal_id, reason, removed_at)) = removed else {
            continue;
        };
        if found
            .get(&origin)
            .is_some_and(|(known, _)| *known >= version)
        {
            continue;
        }
        let removal = DocumentRemoved {
            removal_id,
            source_id: source_id.to_string(),
            reason: RemovalReason::parse(&reason)
                .ok_or_else(|| invalid("stored sync record: a reason"))?,
            removed_at: Timestamp::from_unix_millis(removed_at),
        };
        found.insert(origin, (version, removal));
    }
    Ok(found.into_values().map(|(_, removal)| removal).collect())
}

/// Records that the person's decision on `item` covers those of `to_see` (its
/// [`removals_to_see`]) that its confirmation showed. Answers their ids.
pub(crate) fn see_removals(
    tx: &Connection,
    workspace: WorkspaceId,
    item: RestingOn<'_>,
    to_see: &[DocumentRemoved],
    decision: PersonDecision<'_>,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let (kind, id) = item.columns();
    let mut covered = Vec::new();
    for removal in to_see {
        if !decision.removals.contains(&removal.removal_id) {
            continue;
        }
        tx.execute(
            "INSERT INTO removals_seen (removal_id, item_kind, item_id, workspace_id, seen_by,
                                        seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                removal.removal_id,
                kind,
                id,
                workspace.to_string(),
                decision.by,
                now.unix_millis()
            ],
        )?;
        covered.push(removal.removal_id.clone());
    }
    Ok(covered)
}

/// Refuses a document version whose document is removed now (ADR-036, 7): nothing new rests on
/// it.
pub(crate) fn check_not_removed(tx: &Connection, source_id: &str) -> Result<(), LedgerError> {
    if is_removed(tx, source_id)? {
        return Err(invalid(format!(
            "`{source_id}` was removed from its source: nothing new rests on it"
        )));
    }
    Ok(())
}
