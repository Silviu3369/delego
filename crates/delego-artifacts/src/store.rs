//! The content store (architecture.md §11.3, M2 T2.12): artifacts (outputs) and sources (inputs)
//! are kept by SHA-256 under `artifacts\<aa>\<hash>` and `sources\<aa>\<hash>`; and, since M10
//! T10.7, what a reader answered of a source under `readings\<aa>\<hash>` (ADR-037, 9).
//!
//! Invariant: the database never refers to incomplete bytes. Every write goes
//! `staging → hash → validate → atomic rename → database row`: the bytes are written and flushed
//! in `staging\`, hashed as they are written, checked, moved into place with one rename (which
//! replaces nothing but an identical file), and only then is the row written. A crash before the
//! row leaves at most a staging file or an unreferenced content file; [`reconcile`] removes both
//! at start-up, before anything else writes.

use crate::paths::{LogicalPath, PathError, check_logical_path, resolve_under};
use delego_domain::document::Way;
use delego_domain::{ArtifactId, DataClass, RunId, SourceId, Timestamp, WorkspaceId};
use delego_storage::documents::{
    NewPassage, NewReading, NewVersion, StoredVersion, record_passages, record_version,
};
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use delego_storage::{Database, StorageError};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The largest artifact or source the store takes.
pub const MAX_CONTENT_BYTES: usize = 64 * 1024 * 1024;

/// What the store keeps, each in its own folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Artifact,
    Source,
    /// What the reader answered of a source, byte for byte.
    Reading,
}

impl Kind {
    /// Everything the store keeps: a backup copies each, and [`reconcile`] checks each.
    pub const ALL: [Kind; 3] = [Kind::Artifact, Kind::Source, Kind::Reading];

    /// The folder of the data directory it is kept in.
    pub const fn folder(self) -> &'static str {
        match self {
            Kind::Artifact => "artifacts",
            Kind::Source => "sources",
            Kind::Reading => "readings",
        }
    }

    /// The table whose rows refer to it, by `sha256`.
    const fn table(self) -> &'static str {
        self.folder()
    }
}

/// The steps of a write, for crash tests: the hook runs after each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Staged,
    Hashed,
    Validated,
    Renamed,
    Recorded,
}

type Hook = Arc<dyn Fn(Step) + Send + Sync>;

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Storage(StorageError),
    Path(PathError),
    /// Above this many bytes, the most that is taken there.
    TooLarge(u64),
    InvalidMediaType(String),
    /// A stored value is not what the schema promises.
    Corrupt(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io(error) => write!(f, "{error}"),
            StoreError::Storage(error) => write!(f, "{error}"),
            StoreError::Path(error) => write!(f, "path: {error}"),
            StoreError::TooLarge(most) => write!(f, "larger than {most} bytes"),
            StoreError::InvalidMediaType(media) => write!(f, "media type `{media}`"),
            StoreError::Corrupt(what) => write!(f, "corrupt: {what}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        StoreError::Io(error)
    }
}

impl From<StorageError> for StoreError {
    fn from(error: StorageError) -> Self {
        StoreError::Storage(error)
    }
}

impl From<delego_storage::rusqlite::Error> for StoreError {
    fn from(error: delego_storage::rusqlite::Error) -> Self {
        StoreError::Storage(StorageError::Sqlite(error))
    }
}

/// Bytes in place, by their hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub sha256: [u8; 32],
    pub size: u64,
}

impl Content {
    pub fn hex(&self) -> String {
        hex(&self.sha256)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `type/subtype`, letters, digits and `+-.` only, at most 127 characters.
fn check_media_type(media: &str) -> Result<(), StoreError> {
    let valid = media.len() <= 127
        && media.split_once('/').is_some_and(|(kind, sub)| {
            let part = |text: &str| {
                !text.is_empty()
                    && text
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            };
            part(kind) && part(sub)
        });
    if valid {
        Ok(())
    } else {
        Err(StoreError::InvalidMediaType(media.to_string()))
    }
}

pub struct ContentStore {
    root: PathBuf,
    hook: Option<Hook>,
}

/// The file in the data directory whose lock [`ContentHold`] takes.
pub const CONTENT_LOCK: &str = "content.lock";

/// A hold on the content store ([`ContentStore::hold_for_copy`], [`ContentStore::hold_for_delete`]):
/// a lock on one file, released when this is dropped or the process ends.
pub struct ContentHold(std::fs::File);

impl Drop for ContentHold {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl ContentStore {
    /// The store under the data directory `root`.
    pub fn new(root: impl Into<PathBuf>) -> ContentStore {
        ContentStore {
            root: root.into(),
            hook: None,
        }
    }

    /// For crash tests: `hook` runs after every step of every write.
    pub fn with_hook(mut self, hook: impl Fn(Step) + Send + Sync + 'static) -> ContentStore {
        self.hook = Some(Arc::new(hook));
        self
    }

    fn reached(&self, step: Step) {
        if let Some(hook) = &self.hook {
            hook(step);
        }
    }

    fn staging(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// The file whose lock keeps content from being deleted while a backup copies it (M7 T7.3).
    fn lock_file(&self) -> Result<std::fs::File, StoreError> {
        std::fs::create_dir_all(&self.root)?;
        Ok(std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(CONTENT_LOCK))?)
    }

    /// Holds the content store for a backup's copy (M7 T7.3): until the hold is dropped, nothing
    /// that deletes content ([`reconcile`]; retention, T7.9) runs, in this process or another.
    /// Several copies may hold it at once. Waits while content is being deleted.
    pub fn hold_for_copy(&self) -> Result<ContentHold, StoreError> {
        let file = self.lock_file()?;
        file.lock_shared()?;
        Ok(ContentHold(file))
    }

    /// Holds the content store to delete from it: waits until no backup copies it, and keeps any
    /// from starting until the hold is dropped.
    pub fn hold_for_delete(&self) -> Result<ContentHold, StoreError> {
        let file = self.lock_file()?;
        file.lock()?;
        Ok(ContentHold(file))
    }

    /// Where the bytes with this hash are kept.
    pub fn path_of(&self, kind: Kind, sha256: &[u8; 32]) -> PathBuf {
        let name = hex(sha256);
        self.root.join(kind.folder()).join(&name[..2]).join(name)
    }

    /// The bytes with this hash, read back and checked: changed bytes are an error, never
    /// returned (T3.6, the report a window shows).
    pub fn read(&self, kind: Kind, sha256: &[u8; 32]) -> Result<Vec<u8>, StoreError> {
        let bytes = std::fs::read(self.path_of(kind, sha256))?;
        let found: [u8; 32] = Sha256::digest(&bytes).into();
        if &found != sha256 {
            return Err(StoreError::Corrupt(format!(
                "the bytes stored for {} have changed",
                hex(sha256)
            )));
        }
        Ok(bytes)
    }

    /// Stores `bytes` the way every write does (`staging → hash → validate → atomic rename`)
    /// and answers their hash, without a row: the caller records one that refers to them (M9
    /// T9.7: a synced file, kept by the ledger after this). Bytes no row refers to are removed
    /// when Core starts again ([`reconcile`]), so a write cut off leaves no half file behind.
    pub fn store(&self, kind: Kind, bytes: &[u8], media_type: &str) -> Result<Content, StoreError> {
        self.put(kind, bytes, media_type)
    }

    /// `staging → hash → validate → atomic rename`, without the row: the caller writes it.
    fn put(&self, kind: Kind, bytes: &[u8], media_type: &str) -> Result<Content, StoreError> {
        if bytes.len() > MAX_CONTENT_BYTES {
            return Err(StoreError::TooLarge(MAX_CONTENT_BYTES as u64));
        }
        std::fs::create_dir_all(self.staging())?;
        let staged = self
            .staging()
            .join(format!("{}.part", uuid::Uuid::now_v7()));
        let mut file = std::fs::File::create_new(&staged)?;
        let mut hasher = Sha256::new();
        for chunk in bytes.chunks(64 * 1024) {
            file.write_all(chunk)?;
            hasher.update(chunk);
        }
        file.sync_all()?;
        drop(file);
        self.reached(Step::Staged);
        let sha256: [u8; 32] = hasher.finalize().into();
        self.reached(Step::Hashed);
        if let Err(error) = check_media_type(media_type) {
            let _ = std::fs::remove_file(&staged);
            return Err(error);
        }
        self.reached(Step::Validated);
        let target = self.path_of(kind, &sha256);
        std::fs::create_dir_all(target.parent().expect("a hash directory"))?;
        if target.exists() {
            // The same bytes are already in place: nothing to move.
            std::fs::remove_file(&staged)?;
        } else {
            std::fs::rename(&staged, &target)?;
        }
        self.reached(Step::Renamed);
        Ok(Content {
            sha256,
            size: bytes.len() as u64,
        })
    }
}

/// A new artifact version, as a tool or the engine produces it.
#[derive(Clone, Debug)]
pub struct NewArtifact {
    pub id: ArtifactId,
    pub workspace: WorkspaceId,
    pub run: Option<RunId>,
    /// Its logical name, checked by the path rules.
    pub path_id: String,
    pub media_type: String,
    pub taint: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactRecord {
    pub id: String,
    pub workspace_id: String,
    pub run_id: Option<String>,
    pub version: u32,
    pub sha256: [u8; 32],
    pub media_type: String,
    pub taint: bool,
    pub path_id: String,
}

fn sha256_of(blob: Vec<u8>) -> Result<[u8; 32], StoreError> {
    blob.try_into()
        .map_err(|_| StoreError::Corrupt("sha256 is not 32 bytes".into()))
}

/// Stores the bytes, then writes the artifact row with the next version of its `path_id`.
pub fn create_artifact(
    store: &ContentStore,
    database: &Database,
    new: NewArtifact,
    bytes: &[u8],
    now: Timestamp,
) -> Result<ArtifactRecord, StoreError> {
    record_artifact(store, database, new, bytes, now, false)
}

/// Like [`create_artifact`], except that when the latest version of the `path_id` already holds
/// these bytes (same media type and taint), that version is returned and nothing new is
/// recorded. The check and the insert are one transaction, so writing the same artifact twice,
/// even concurrently (a call re-sent after a timeout), leaves one version: the tool that uses it
/// can honour idempotency keys.
pub fn create_artifact_unless_unchanged(
    store: &ContentStore,
    database: &Database,
    new: NewArtifact,
    bytes: &[u8],
    now: Timestamp,
) -> Result<ArtifactRecord, StoreError> {
    record_artifact(store, database, new, bytes, now, true)
}

fn record_artifact(
    store: &ContentStore,
    database: &Database,
    new: NewArtifact,
    bytes: &[u8],
    now: Timestamp,
    reuse_unchanged: bool,
) -> Result<ArtifactRecord, StoreError> {
    let path = check_logical_path(&new.path_id).map_err(StoreError::Path)?;
    let content = store.put(Kind::Artifact, bytes, &new.media_type)?;
    let (id, path_id) = (new.id.to_string(), path.as_str().to_string());
    let record = database.writer().transact(move |tx| {
        if reuse_unchanged {
            let latest: Option<String> = tx
                .query_row(
                    "SELECT id FROM artifacts WHERE workspace_id = ?1 AND path_id = ?2
                     ORDER BY version DESC LIMIT 1",
                    params![new.workspace.to_string(), path_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(latest) = latest
                && let Some(found) = artifact(tx, &latest)?
                && found.sha256 == content.sha256
                && found.media_type == new.media_type
                && found.taint == new.taint
            {
                return Ok(found);
            }
        }
        let version: u32 = tx.query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM artifacts WHERE workspace_id = ?1 AND path_id = ?2",
            params![new.workspace.to_string(), path_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO artifacts (id, workspace_id, run_id, version, sha256, media_type, taint,
                                    path_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                new.workspace.to_string(),
                new.run.map(|run| run.to_string()),
                version,
                content.sha256.to_vec(),
                new.media_type,
                i64::from(new.taint),
                path_id,
                now.unix_millis()
            ],
        )?;
        Ok::<_, StoreError>(ArtifactRecord {
            id,
            workspace_id: new.workspace.to_string(),
            run_id: new.run.map(|run| run.to_string()),
            version,
            sha256: content.sha256,
            media_type: new.media_type,
            taint: new.taint,
            path_id,
        })
    })?;
    store.reached(Step::Recorded);
    Ok(record)
}

pub fn artifact(connection: &Connection, id: &str) -> Result<Option<ArtifactRecord>, StoreError> {
    let row = connection
        .query_row(
            "SELECT id, workspace_id, run_id, version, sha256, media_type, taint, path_id
             FROM artifacts WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, u32>(3)?,
                    row.get::<_, Vec<u8>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )
        .optional()?;
    row.map(
        |(id, workspace_id, run_id, version, sha, media_type, taint, path_id)| {
            Ok(ArtifactRecord {
                id,
                workspace_id,
                run_id,
                version,
                sha256: sha256_of(sha)?,
                media_type,
                taint: taint == 1,
                path_id,
            })
        },
    )
    .transpose()
}

/// A source version: a workspace document or another input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRecord {
    pub id: String,
    pub origin: String,
    pub version: u32,
    pub sha256: [u8; 32],
    pub media_type: String,
    pub size: u64,
    pub taint: bool,
    /// What it holds, so retrieval keeps it from runs that may not read it (T2.13).
    pub data_class: DataClass,
}

/// A source as it is read: a workspace document or another input.
#[derive(Clone, Debug)]
pub struct NewSource {
    pub workspace: WorkspaceId,
    /// Where it came from: `file:<path the user chose>`, later `url:<address>`.
    pub origin: String,
    pub media_type: String,
    /// How it came, from which follows whether it is untrusted.
    pub way: Way,
    pub data_class: DataClass,
}

/// Stores the bytes of a text; a new version only if they differ from the latest one of its
/// origin.
pub fn ingest_source(
    store: &ContentStore,
    database: &Database,
    new: NewSource,
    bytes: &[u8],
    now: Timestamp,
) -> Result<SourceRecord, StoreError> {
    ingest(store, database, new, bytes, None, now)
}

/// Stores the bytes of a file that was read, whose reading is in the store already: like
/// [`ingest_source`], with the reading and its passages in the transaction that makes the
/// version.
pub fn ingest_read_source(
    store: &ContentStore,
    database: &Database,
    new: NewSource,
    bytes: &[u8],
    (reading, passages): (NewReading, Vec<NewPassage>),
    now: Timestamp,
) -> Result<SourceRecord, StoreError> {
    ingest(store, database, new, bytes, Some((reading, passages)), now)
}

fn ingest(
    store: &ContentStore,
    database: &Database,
    new: NewSource,
    bytes: &[u8],
    read: Option<(NewReading, Vec<NewPassage>)>,
    now: Timestamp,
) -> Result<SourceRecord, StoreError> {
    let content = store.put(Kind::Source, bytes, &new.media_type)?;
    let (reading, passages) = read.map_or((None, None), |(r, p)| (Some(r), Some(p)));
    let version = NewVersion {
        id: SourceId::new(&mut delego_domain::SystemIds),
        workspace: new.workspace,
        origin: new.origin,
        sha256: content.sha256,
        size: content.size,
        media_type: new.media_type,
        way: new.way,
        data_class: new.data_class,
        added_at: now,
        reading,
    };
    let record = database.writer().transact(move |tx| {
        let stored = record_version(tx, &version)?;
        if let Some(passages) = &passages {
            record_passages(tx, &stored.id, passages)?;
        }
        source_record(stored, version.origin, version.sha256)
    })?;
    store.reached(Step::Recorded);
    Ok(record)
}

/// A version as it stands in the database, whose bytes have this hash.
pub fn source_record(
    stored: StoredVersion,
    origin: String,
    sha256: [u8; 32],
) -> Result<SourceRecord, StoreError> {
    let data_class = DataClass::parse(&stored.data_class)
        .ok_or_else(|| StoreError::Corrupt(format!("data class `{}`", stored.data_class)))?;
    Ok(SourceRecord {
        id: stored.id,
        origin,
        version: stored.version,
        sha256,
        media_type: stored.media_type,
        size: u64::try_from(stored.size).unwrap_or(0),
        taint: stored.taint,
        data_class,
    })
}

/// A file as it was found in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundFile {
    /// Where it is: the origin of the document it makes.
    pub origin: String,
    pub bytes: Vec<u8>,
}

/// The bytes of a file the person chose, or put in a folder: `name` inside `folder`, checked by
/// the path rules, with no reparse point on the way to it, and at most `most` bytes.
pub fn find_file(folder: &Path, name: &str, most: u64) -> Result<FoundFile, StoreError> {
    let path: LogicalPath = check_logical_path(name).map_err(StoreError::Path)?;
    let full = resolve_under(folder, &path)?.map_err(StoreError::Path)?;
    let not_a_file = || StoreError::Io(std::io::Error::other("not a regular file"));
    // Windows opens no folder here, and says only that access is denied.
    if full.is_dir() {
        return Err(not_a_file());
    }
    let mut file = std::fs::File::open(&full)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(not_a_file());
    }
    if metadata.len() > most {
        return Err(StoreError::TooLarge(most));
    }
    let mut bytes = Vec::new();
    // One byte more than it may have: it may have grown since its size was read.
    Read::take(&mut file, most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(StoreError::TooLarge(most));
    }
    Ok(FoundFile {
        origin: format!("file:{}", full.display()),
        bytes,
    })
}

/// What [`reconcile`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// Staging files of writes that never finished.
    pub staging_removed: usize,
    /// Content files no row refers to (a write stopped between the rename and the row).
    pub orphans_removed: usize,
    /// Rows whose bytes are missing or changed: reported, never repaired silently.
    pub damaged: Vec<String>,
}

/// The hashes (lowercase hex) of the content of `kind` the database's rows refer to; a backup
/// copies these files (M7 T7.3). The backup before a migration copies a database of an earlier
/// Delego, which may not know this kind yet.
pub fn referenced(connection: &Connection, kind: Kind) -> Result<BTreeSet<String>, StoreError> {
    let known: bool = connection.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        params![kind.table()],
        |row| row.get(0),
    )?;
    if !known {
        return Ok(BTreeSet::new());
    }
    let mut statement =
        connection.prepare(&format!("SELECT DISTINCT sha256 FROM {}", kind.table()))?;
    let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    let mut hashes = BTreeSet::new();
    for row in rows {
        hashes.insert(hex(&row?));
    }
    Ok(hashes)
}

/// At start-up, before anything writes: removes unfinished staging files and content no row
/// refers to, and checks that every row's bytes are in place and unchanged. It deletes only while
/// it holds the store for deleting (M7 T7.3): a file a backup's copy of the database refers to is
/// never deleted while that backup copies it.
pub fn reconcile(store: &ContentStore, database: &Database) -> Result<Reconciled, StoreError> {
    let _hold = store.hold_for_delete()?;
    let mut found = Reconciled::default();
    if let Ok(entries) = std::fs::read_dir(store.staging()) {
        for entry in entries.flatten() {
            std::fs::remove_file(entry.path())?;
            found.staging_removed += 1;
        }
    }
    let reader = database.reader()?;
    for kind in Kind::ALL {
        let wanted = referenced(&reader, kind)?;
        let folder = store.root.join(kind.folder());
        let mut present = BTreeSet::new();
        for prefix in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            for file in std::fs::read_dir(prefix.path())?.flatten() {
                let name = file.file_name().to_string_lossy().to_string();
                if wanted.contains(&name) {
                    present.insert(name);
                } else {
                    std::fs::remove_file(file.path())?;
                    found.orphans_removed += 1;
                }
            }
        }
        for hash in wanted {
            let path = store.root.join(kind.folder()).join(&hash[..2]).join(&hash);
            let intact = present.contains(&hash)
                && std::fs::read(&path).is_ok_and(|bytes| hex(&Sha256::digest(&bytes)) == hash);
            if !intact {
                found.damaged.push(format!("{}/{hash}", kind.folder()));
            }
        }
    }
    Ok(found)
}
