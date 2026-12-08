//! Backups (M7 T7.3, architecture.md §11.4): the database at one instant, the content that copy
//! refers to, and a manifest of every file, made while work goes on.
//!
//! - **What a backup holds.** `delego.db`: the database copied by SQLite's `VACUUM INTO`, one
//!   consistent snapshot (`Database::snapshot_into`). The artifacts and sources that copy's rows
//!   refer to, under the same names as in the data folder (`artifacts/<aa>/<sha256>`,
//!   `sources/<aa>/<sha256>`); skill packages are rows of the database, so the copy holds them.
//!   `manifest.json`: each file's SHA-256 and size, the schema version, Delego's version, when
//!   the backup was made and the head of every event stream.
//! - **What it never holds.** Keys and tokens are in Windows Credential Manager, never in the data
//!   folder (security.md §3); a backup reads only the data folder. The inbox folder is the
//!   person's own files: what a run read from it is a source, and is in the backup.
//! - **Made while work goes on.** Content files never change once written, so they are copied
//!   after the database, while the backup holds the content store against deletion
//!   (`ContentStore::hold_for_copy`): start-up reconciliation and retention (T7.9) wait, so no file
//!   the copy refers to is deleted before it is copied. A backup is written under a temporary name
//!   (`.partial-…`) and renamed only after its manifest, written last, is on disk: a backup cut
//!   off by a crash never looks complete.
//! - **Kept.** Automatic and requested backups go in `<data folder>\backups`, the newest 7 kept;
//!   those made before an update or a migration the newest 3. A backup written to a folder the
//!   person chose is never removed by Delego.
//! - **Checked.** `verify` reads every file the manifest lists, and reports a file that is
//!   missing, changed or added, and a manifest that changed since Delego wrote it.

use delego_artifacts::store::{ContentStore, Kind, referenced};
use delego_observability::failpoint;
use delego_protocol::{
    BackupFailure, BackupListing, BackupMade, BackupVerified, BackupView, ErrorCode, Message,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a manifest says it is.
pub const FORMAT: &str = "delego-backup/1";
/// The manifest's file name in a backup folder; written last.
pub const MANIFEST: &str = "manifest.json";
/// The database copy's file name in a backup folder.
pub const DATABASE: &str = "delego.db";
/// Where automatic and requested backups go, in the data folder.
pub const FOLDER: &str = "backups";
/// The start of a complete backup folder's name.
pub const NAME_PREFIX: &str = "delego-backup-";
/// The start of a backup folder's name until its manifest is written.
pub const PARTIAL_PREFIX: &str = ".partial-";
/// How many automatic and requested backups are kept (Silviu, 7 Dec 2026, T7.0).
pub const KEPT_REGULAR: usize = 7;
/// How many backups made before an update or a migration are kept.
pub const KEPT_BEFORE_CHANGE: usize = 3;
/// How old the newest automatic backup may be before the next is due.
pub const DAY_MS: i64 = 86_400_000;
/// At most this many problems are reported; the rest are counted.
const MAX_PROBLEMS: usize = 20;
/// How long after a failed automatic backup the next is tried.
const RETRY_AFTER: Duration = Duration::from_secs(3600);

/// The content a backup copies after the database.
const CONTENT: [Kind; 2] = [Kind::Artifact, Kind::Source];

/// Failpoints of a backup (recovery tests, development builds only).
pub mod failpoints {
    /// After the database is copied, before the content is: a test holds a backup here.
    pub const COPYING: &str = "backup.copying";
    /// After every file is copied, before the manifest is written.
    pub const BEFORE_MANIFEST: &str = "backup.before_manifest";
}

/// Why a backup was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupKind {
    /// The newest automatic backup was more than a day old.
    Daily,
    /// The person asked for it.
    Requested,
    /// Before an update (T7.8).
    #[cfg_attr(not(test), allow(dead_code))]
    BeforeUpdate,
    /// Before a migration (T7.5, `crate::migration`).
    BeforeMigration,
}

impl BackupKind {
    /// As the `backups` table and the protocol name it.
    pub const fn as_str(self) -> &'static str {
        match self {
            BackupKind::Daily => "DAILY",
            BackupKind::Requested => "REQUESTED",
            BackupKind::BeforeUpdate => "BEFORE_UPDATE",
            BackupKind::BeforeMigration => "BEFORE_MIGRATION",
        }
    }

    /// As a backup folder's name says it.
    const fn slug(self) -> &'static str {
        match self {
            BackupKind::Daily => "daily",
            BackupKind::Requested => "requested",
            BackupKind::BeforeUpdate => "before-update",
            BackupKind::BeforeMigration => "before-migration",
        }
    }

    /// Whether it counts with the automatic backups (7 kept) rather than with those made before
    /// a change (3 kept).
    fn regular(kind: &str) -> bool {
        kind == BackupKind::Daily.as_str() || kind == BackupKind::Requested.as_str()
    }
}

/// One file of a backup, as its manifest lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its path in the backup folder, with `/`.
    pub path: String,
    /// SHA-256, lowercase hex.
    pub sha256: String,
    pub bytes: u64,
}

/// A backup, as its row records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub kind: String,
    pub folder: String,
    pub in_data_folder: bool,
    pub made_at_ms: i64,
    pub files: u64,
    pub bytes: u64,
    pub checked_at_ms: Option<i64>,
    /// What differs from its manifest when last checked; empty: it verifies.
    pub problems: Option<Vec<String>>,
}

/// A backup folder checked against its manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// What differs; empty: it verifies.
    pub problems: Vec<String>,
    /// The files it holds, its manifest included, as listed.
    pub files: u64,
    /// Their size, as listed.
    pub bytes: u64,
    /// The manifest's own SHA-256, when it could be read.
    pub manifest_sha256: Option<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// A backup folder's name: when (UTC), why, and the start of its id.
fn name_of(kind: BackupKind, id: &str, made_at_ms: i64) -> String {
    let stamp = jiff::Timestamp::from_millisecond(made_at_ms)
        .map(|at| at.strftime("%Y%m%dT%H%M%SZ").to_string())
        .unwrap_or_else(|_| made_at_ms.to_string());
    format!("{NAME_PREFIX}{stamp}-{}-{}", kind.slug(), &id[..8])
}

/// Where a backup goes: `<data folder>\backups`, or the folder the person chose, which must be an
/// existing folder outside the data folder (a backup in the data folder is made by "Back up now"
/// and kept as those are).
fn parent_of(data: &Path, to: Option<&Path>) -> Result<(PathBuf, bool), String> {
    let Some(chosen) = to else {
        let root = data_backups(data)?;
        std::fs::create_dir_all(&root).map_err(text)?;
        return Ok((root, true));
    };
    if !chosen.is_absolute() {
        return Err(format!("`{}` is not a full path", chosen.display()));
    }
    if !std::fs::metadata(chosen).is_ok_and(|meta| meta.is_dir()) {
        return Err(format!("`{}` is not a folder", chosen.display()));
    }
    let inside = std::fs::canonicalize(chosen)
        .and_then(|folder| Ok(folder.starts_with(std::fs::canonicalize(data)?)))
        .map_err(text)?;
    if inside {
        return Err(
            "choose a folder outside Delego's data folder; \"Back up now\" makes a backup in it"
                .to_string(),
        );
    }
    Ok((chosen.to_path_buf(), false))
}

/// Removes what backups cut off by a crash left in `<data folder>\backups`: folders named
/// `.partial-…`, which hold no manifest.
fn remove_partials(root: &Path) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let partial = entry
            .file_name()
            .to_string_lossy()
            .starts_with(PARTIAL_PREFIX);
        if partial && let Err(error) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!(%error, "a cut-off backup was not removed");
        }
    }
}

/// Makes a backup (see the module's notes) and records it; then, for one in the data folder,
/// removes the oldest beyond those kept. `made_at_ms` is the backup clock's now.
pub fn make(
    database: &Database,
    data: &Path,
    kind: BackupKind,
    to: Option<&Path>,
    made_at_ms: i64,
) -> Result<Record, String> {
    let (record, manifest_sha256) = write(database.path(), data, kind, to, made_at_ms)?;
    insert(database, &record, &manifest_sha256)?;
    if record.in_data_folder
        && let Err(error) = rotate(database, &data_backups(data)?, made_at_ms)
    {
        tracing::warn!(%error, "old backups not removed");
    }
    Ok(record)
}

/// `<data folder>\backups`, as a full path.
pub(crate) fn data_backups(data: &Path) -> Result<PathBuf, String> {
    std::path::absolute(data.join(FOLDER)).map_err(text)
}

/// Writes a backup of the database file at `source` and checks it, but records nothing: its
/// record and its manifest's SHA-256. Before a migration (M7 T7.5) the database is not opened
/// yet, and may not have the `backups` table; `crate::migration` records it once it is migrated.
pub(crate) fn write(
    source: &Path,
    data: &Path,
    kind: BackupKind,
    to: Option<&Path>,
    made_at_ms: i64,
) -> Result<(Record, String), String> {
    let (parent, in_data_folder) = parent_of(data, to)?;
    if in_data_folder {
        remove_partials(&parent);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let name = name_of(kind, &id, made_at_ms);
    let folder = parent.join(&name);
    let partial = parent.join(format!("{PARTIAL_PREFIX}{name}"));
    if folder.exists() {
        return Err(format!("`{}` already exists", folder.display()));
    }
    std::fs::create_dir(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let manifest_sha256 = match write_into(source, data, &partial, kind, &id, made_at_ms) {
        Ok(sha256) => sha256,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(error);
        }
    };
    // The folder looks complete only from here: its manifest is on disk.
    std::fs::rename(&partial, &folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let checked = verify(&folder, Some(&manifest_sha256));
    let record = Record {
        id,
        kind: kind.as_str().to_string(),
        folder: folder.to_string_lossy().into_owned(),
        in_data_folder,
        made_at_ms,
        files: checked.files,
        bytes: checked.bytes,
        checked_at_ms: Some(made_at_ms),
        problems: Some(checked.problems),
    };
    Ok((record, manifest_sha256))
}

/// Writes a backup into `partial`: the database file at `source`, the content its copy refers
/// to, the manifest last. Returns the manifest's SHA-256.
fn write_into(
    source: &Path,
    data: &Path,
    partial: &Path,
    kind: BackupKind,
    id: &str,
    made_at_ms: i64,
) -> Result<String, String> {
    // Held until every content file is copied: nothing that deletes content runs meanwhile.
    let _hold = ContentStore::new(data).hold_for_copy().map_err(text)?;
    let copy = partial.join(DATABASE);
    delego_storage::snapshot(source, &copy).map_err(text)?;
    let (schema_version, streams, wanted) = {
        let connection = delego_storage::open_snapshot(&copy).map_err(text)?;
        let version = delego_storage::schema_version(&connection).map_err(text)?;
        let streams = stream_heads(&connection).map_err(text)?;
        let mut wanted = Vec::new();
        for kind in CONTENT {
            for sha256 in referenced(&connection, kind).map_err(text)? {
                wanted.push((kind, sha256));
            }
        }
        (version, streams, wanted)
    };
    let mut files = vec![hash_and_sync(&copy, DATABASE)?];
    if failpoint::hit(failpoints::COPYING) == failpoint::Action::Error {
        return Err("failpoint backup.copying".to_string());
    }
    for (kind, sha256) in wanted {
        let path = content_path(kind, &sha256);
        let source = data.join(kind.folder()).join(&sha256[..2]).join(&sha256);
        let target = partial.join(kind.folder()).join(&sha256[..2]).join(&sha256);
        let entry = copy_hashed(&source, &target, &path)?;
        if entry.sha256 != sha256 {
            return Err(format!(
                "the stored bytes of {path} have changed; no backup is made of them"
            ));
        }
        files.push(entry);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if failpoint::hit(failpoints::BEFORE_MANIFEST) == failpoint::Action::Error {
        return Err("failpoint backup.before_manifest".to_string());
    }
    let manifest = json!({
        "format": FORMAT,
        "backup_id": id,
        "kind": kind.as_str(),
        "made_at_ms": made_at_ms,
        "delego_version": env!("CARGO_PKG_VERSION"),
        "schema_version": schema_version,
        "streams": streams,
        "files": files.iter().map(|entry| json!({
            "path": entry.path, "sha256": entry.sha256, "bytes": entry.bytes
        })).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(text)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(partial.join(MANIFEST))
        .map_err(text)?;
    file.write_all(&bytes).map_err(text)?;
    file.sync_all().map_err(text)?;
    Ok(hex(&Sha256::digest(&bytes)))
}

/// A content file's path in a backup, as its manifest lists it.
fn content_path(kind: Kind, sha256: &str) -> String {
    format!("{}/{}/{sha256}", kind.folder(), &sha256[..2])
}

/// The head of every event stream: its last sequence number and hash.
pub(crate) fn stream_heads(
    connection: &Connection,
) -> Result<Vec<Value>, delego_storage::rusqlite::Error> {
    // SQLite gives the bare column `hash` from the row that has the MAX (sqlite.org/lang_select.html,
    // "Bare columns in an aggregate query").
    let mut statement = connection.prepare(
        "SELECT stream_id, MAX(seq), hash FROM events GROUP BY stream_id ORDER BY stream_id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(json!({
            "stream_id": row.get::<_, String>(0)?,
            "seq": row.get::<_, i64>(1)?,
            "hash": hex(&row.get::<_, Vec<u8>>(2)?),
        }))
    })?;
    rows.collect()
}

/// Syncs a file written in the backup and lists it.
fn hash_and_sync(file: &Path, path: &str) -> Result<Entry, String> {
    let mut handle = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(file)
        .map_err(|e| format!("{path}: {e}"))?;
    handle.sync_all().map_err(|e| format!("{path}: {e}"))?;
    let (sha256, bytes) = hash_reader(&mut handle).map_err(|e| format!("{path}: {e}"))?;
    Ok(Entry {
        path: path.to_string(),
        sha256,
        bytes,
    })
}

/// Copies `source` to the new file `target`, hashing what it copies, and syncs it.
pub(crate) fn copy_hashed(source: &Path, target: &Path, path: &str) -> Result<Entry, String> {
    let fail = |error: std::io::Error| format!("{path}: {error}");
    let mut from = std::fs::File::open(source).map_err(fail)?;
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(fail)?;
    }
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(fail)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let read = from.read(&mut buffer).map_err(fail)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        to.write_all(&buffer[..read]).map_err(fail)?;
        bytes += read as u64;
    }
    to.sync_all().map_err(fail)?;
    Ok(Entry {
        path: path.to_string(),
        sha256: hex(&hasher.finalize()),
        bytes,
    })
}

fn hash_reader(reader: &mut impl Read) -> std::io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok((hex(&hasher.finalize()), bytes));
        }
        hasher.update(&buffer[..read]);
        bytes += read as u64;
    }
}

pub(crate) fn hash_file(path: &Path) -> std::io::Result<(String, u64)> {
    hash_reader(&mut std::fs::File::open(path)?)
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `path` names a file a backup holds: the database, or a content file under its own
/// hash. Nothing else, so a manifest cannot name a file outside its folder (no `..`, no drive, no
/// separator of another kind).
fn is_backup_path(path: &str) -> bool {
    if path == DATABASE {
        return true;
    }
    let parts: Vec<&str> = path.split('/').collect();
    let [folder, prefix, name] = parts.as_slice() else {
        return false;
    };
    CONTENT.iter().any(|kind| kind.folder() == *folder)
        && is_hex(name, 64)
        && name.starts_with(prefix)
        && prefix.len() == 2
}

/// The files a manifest lists, or why it cannot be read.
fn listed(manifest: &[u8]) -> Result<Vec<Entry>, String> {
    let value: Value = serde_json::from_slice(manifest).map_err(text)?;
    if value["format"] != FORMAT {
        return Err(format!("not a manifest of `{FORMAT}`"));
    }
    let files = value["files"].as_array().ok_or("it lists no files")?;
    let mut entries = Vec::new();
    for file in files {
        let (Some(path), Some(sha256), Some(bytes)) = (
            file["path"].as_str(),
            file["sha256"].as_str(),
            file["bytes"].as_u64(),
        ) else {
            return Err("a file is listed without its path, SHA-256 or size".to_string());
        };
        entries.push(Entry {
            path: path.to_string(),
            sha256: sha256.to_string(),
            bytes,
        });
    }
    Ok(entries)
}

/// Every file under `folder` (not following links), as paths with `/`; anything that is neither
/// a file nor a folder is listed too.
fn found_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            match std::fs::symlink_metadata(entry.path()) {
                Ok(meta) if meta.is_dir() => pending.push((entry.path(), path)),
                _ => found.push(path),
            }
        }
    }
    found.sort();
    found
}

/// Checks a backup folder against its manifest: every file it lists is there with its size and
/// SHA-256, a content file's hash is its name, and nothing else is in the folder. `expected` is
/// the manifest's SHA-256 Delego recorded when it made the backup, when the backup is one of its
/// own: a manifest changed since is reported too.
pub fn verify(folder: &Path, expected: Option<&str>) -> Checked {
    let mut problems = Vec::new();
    let manifest = match std::fs::read(folder.join(MANIFEST)) {
        Ok(bytes) => bytes,
        Err(_) => {
            return Checked {
                problems: vec![format!("missing: {MANIFEST} (not a complete backup)")],
                files: 0,
                bytes: 0,
                manifest_sha256: None,
            };
        }
    };
    let manifest_sha256 = hex(&Sha256::digest(&manifest));
    if expected.is_some_and(|expected| expected != manifest_sha256) {
        problems.push(format!("changed: {MANIFEST}"));
    }
    let entries = match listed(&manifest) {
        Ok(entries) => entries,
        Err(reason) => {
            problems.push(format!("unreadable: {MANIFEST} ({reason})"));
            return Checked {
                problems,
                files: 1,
                bytes: manifest.len() as u64,
                manifest_sha256: Some(manifest_sha256),
            };
        }
    };
    let mut seen = BTreeSet::new();
    let (mut files, mut bytes) = (1u64, manifest.len() as u64);
    for entry in &entries {
        if !is_backup_path(&entry.path) {
            problems.push(format!("not a file a backup holds: {:?}", entry.path));
            continue;
        }
        if !seen.insert(entry.path.clone()) {
            problems.push(format!("listed twice: {}", entry.path));
            continue;
        }
        files += 1;
        bytes += entry.bytes;
        let named = entry.path.rsplit('/').next().unwrap_or_default();
        if entry.path != DATABASE && named != entry.sha256 {
            problems.push(format!("changed: {}", entry.path));
            continue;
        }
        let on_disk = entry
            .path
            .split('/')
            .fold(folder.to_path_buf(), |path, part| path.join(part));
        match hash_file(&on_disk) {
            Err(_) => problems.push(format!("missing: {}", entry.path)),
            Ok((sha256, size)) if sha256 != entry.sha256 || size != entry.bytes => {
                problems.push(format!("changed: {}", entry.path));
            }
            Ok(_) => {}
        }
    }
    if !seen.contains(DATABASE) {
        problems.push(format!("missing: {DATABASE}"));
    }
    for path in found_in(folder) {
        if path != MANIFEST && !seen.contains(&path) {
            problems.push(format!("added: {path}"));
        }
    }
    if problems.len() > MAX_PROBLEMS {
        let more = problems.len() - MAX_PROBLEMS;
        problems.truncate(MAX_PROBLEMS);
        problems.push(format!("… and {more} more"));
    }
    Checked {
        problems,
        files,
        bytes,
        manifest_sha256: Some(manifest_sha256),
    }
}

pub(crate) fn insert(
    database: &Database,
    record: &Record,
    manifest_sha256: &str,
) -> Result<(), String> {
    let problems = serde_json::to_string(&record.problems).map_err(text)?;
    let (record, manifest_sha256) = (record.clone(), manifest_sha256.to_string());
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO backups (id, kind, folder, in_data_folder, made_at, files, bytes,
                     manifest_sha256, checked_at, problems_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    record.id,
                    record.kind,
                    record.folder,
                    record.in_data_folder,
                    record.made_at_ms,
                    i64::try_from(record.files).unwrap_or(i64::MAX),
                    i64::try_from(record.bytes).unwrap_or(i64::MAX),
                    manifest_sha256,
                    record.checked_at_ms,
                    problems,
                ],
            )?;
            Ok(())
        })
        .map_err(text)
}

/// Removes the backups in the data folder beyond the newest 7 automatic or requested ones and the
/// newest 3 made before a change. Only a folder of Delego's own naming, directly in `root`
/// (`<data folder>\backups`), is removed; its row stays, marked removed.
pub(crate) fn rotate(database: &Database, root: &Path, now_ms: i64) -> Result<(), String> {
    let rows: Vec<(String, String, String)> = {
        let reader = database.reader().map_err(text)?;
        let mut statement = reader
            .prepare(
                "SELECT id, kind, folder FROM backups WHERE in_data_folder = 1 AND removed_at IS NULL
                 ORDER BY made_at DESC, rowid DESC",
            )
            .map_err(text)?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(text)?
            .collect::<Result<_, _>>()
            .map_err(text)?
    };
    let (mut regular, mut before_change) = (0usize, 0usize);
    for (id, kind, folder) in rows {
        let beyond = if BackupKind::regular(&kind) {
            regular += 1;
            regular > KEPT_REGULAR
        } else {
            before_change += 1;
            before_change > KEPT_BEFORE_CHANGE
        };
        if !beyond {
            continue;
        }
        let path = PathBuf::from(&folder);
        let ours = path.parent() == Some(root)
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(NAME_PREFIX));
        if !ours {
            tracing::warn!(%folder, "a backup outside Delego's backups folder is not removed");
            continue;
        }
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, %folder, "an old backup was not removed");
                continue;
            }
        }
        database
            .writer()
            .write(move |tx| {
                tx.execute(
                    "UPDATE backups SET removed_at = ?2 WHERE id = ?1",
                    params![id, now_ms],
                )?;
                Ok(())
            })
            .map_err(text)?;
    }
    Ok(())
}

/// After a restore (M7 T7.4): the backups the restored database lists as in the data folder, but
/// whose folder is not directly in this data folder's `backups`, are marked as outside it. They
/// were the old folder's: rotation never removes them, and the window does not call them Delego's
/// own.
pub fn moved_here(database: &Database, data: &Path) -> Result<(), String> {
    let root = std::path::absolute(data.join(FOLDER)).map_err(text)?;
    let elsewhere: Vec<String> = {
        let reader = database.reader().map_err(text)?;
        let mut statement = reader
            .prepare("SELECT id, folder FROM backups WHERE in_data_folder = 1")
            .map_err(text)?;
        let rows: Vec<(String, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(text)?
            .collect::<Result<_, _>>()
            .map_err(text)?;
        rows.into_iter()
            .filter(|(_, folder)| Path::new(folder).parent() != Some(root.as_path()))
            .map(|(id, _)| id)
            .collect()
    };
    if elsewhere.is_empty() {
        return Ok(());
    }
    database
        .writer()
        .write(move |tx| {
            for id in &elsewhere {
                tx.execute(
                    "UPDATE backups SET in_data_folder = 0 WHERE id = ?1",
                    params![id],
                )?;
            }
            Ok(())
        })
        .map_err(text)
}

/// Whether the daily backup is due at `now_ms`: the newest automatic backup, or, before the first,
/// the workspace, is more than a day old.
pub fn daily_due(database: &Database, now_ms: i64) -> Result<bool, String> {
    let reader = database.reader().map_err(text)?;
    let since: Option<i64> = reader
        .query_row(
            "SELECT COALESCE((SELECT MAX(made_at) FROM backups WHERE kind = 'DAILY'),
                             (SELECT MIN(created_at) FROM workspaces))",
            [],
            |row| row.get(0),
        )
        .map_err(text)?;
    Ok(since.is_some_and(|since| now_ms - since > DAY_MS))
}

fn record_from(
    row: &delego_storage::rusqlite::Row<'_>,
) -> delego_storage::rusqlite::Result<Record> {
    let problems: Option<String> = row.get(8)?;
    Ok(Record {
        id: row.get(0)?,
        kind: row.get(1)?,
        folder: row.get(2)?,
        in_data_folder: row.get(3)?,
        made_at_ms: row.get(4)?,
        files: u64::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
        bytes: u64::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
        checked_at_ms: row.get(7)?,
        problems: problems.and_then(|text| serde_json::from_str(&text).ok()),
    })
}

const COLUMNS: &str =
    "id, kind, folder, in_data_folder, made_at, files, bytes, checked_at, problems_json";

/// The backups not removed, newest first, at most 50.
pub fn list(database: &Database) -> Result<Vec<Record>, String> {
    let reader = database.reader().map_err(text)?;
    let mut statement = reader
        .prepare(&format!(
            "SELECT {COLUMNS} FROM backups WHERE removed_at IS NULL
             ORDER BY made_at DESC, rowid DESC LIMIT 50"
        ))
        .map_err(text)?;
    statement
        .query_map([], record_from)
        .map_err(text)?
        .collect::<Result<_, _>>()
        .map_err(text)
}

/// One backup by its id, with its manifest's recorded SHA-256.
fn by_id(database: &Database, id: &str) -> Result<Option<(Record, String)>, String> {
    let reader = database.reader().map_err(text)?;
    let mut statement = reader
        .prepare(&format!(
            "SELECT {COLUMNS}, manifest_sha256 FROM backups WHERE id = ?1 AND removed_at IS NULL"
        ))
        .map_err(text)?;
    let mut rows = statement
        .query_map([id], |row| {
            Ok((record_from(row)?, row.get::<_, String>(9)?))
        })
        .map_err(text)?;
    rows.next().transpose().map_err(text)
}

/// The backup whose folder is `folder`, when it is one of Delego's own.
fn by_folder(database: &Database, folder: &Path) -> Result<Option<(Record, String)>, String> {
    let wanted = std::fs::canonicalize(folder).ok();
    for record in list(database)? {
        if wanted.is_some() && std::fs::canonicalize(&record.folder).ok() == wanted {
            return by_id(database, &record.id);
        }
    }
    Ok(None)
}

fn record_check(
    database: &Database,
    id: &str,
    checked: &Checked,
    now_ms: i64,
) -> Result<(), String> {
    let (id, problems) = (
        id.to_string(),
        serde_json::to_string(&checked.problems).map_err(text)?,
    );
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "UPDATE backups SET checked_at = ?2, problems_json = ?3 WHERE id = ?1",
                params![id, now_ms, problems],
            )?;
            Ok(())
        })
        .map_err(text)
}

/// What a check found, and the backup it was, when Delego made it.
pub struct Verified {
    pub checked: Checked,
    pub backup: Option<Record>,
}

/// A last automatic backup that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub at_ms: i64,
    pub reason: String,
}

/// Core's backups: one at a time, the daily one in the background.
pub struct Backups {
    database: Arc<Database>,
    data: PathBuf,
    /// Held while a backup is made: one at a time.
    making: Mutex<()>,
    /// Whether the daily backup is being made.
    daily: AtomicBool,
    /// The last automatic backup that failed, and when to try again.
    failed: Mutex<Option<(Failure, Instant)>>,
}

impl Backups {
    pub fn new(database: Arc<Database>, data: PathBuf) -> Backups {
        Backups {
            database,
            data,
            making: Mutex::new(()),
            daily: AtomicBool::new(false),
            failed: Mutex::new(None),
        }
    }

    /// The backup clock's now (`clock::backup_now`).
    fn now(&self) -> i64 {
        crate::clock::backup_now(&self.data)
    }

    /// Makes a backup, after any other being made.
    pub fn make(&self, kind: BackupKind, to: Option<&Path>) -> Result<Record, String> {
        let _one = self
            .making
            .lock()
            .map_err(|_| "an earlier backup stopped".to_string())?;
        make(&self.database, &self.data, kind, to, self.now())
    }

    /// The backups, newest first, and the last automatic one that failed.
    pub fn list(&self) -> Result<(Vec<Record>, Option<Failure>), String> {
        let failed = self
            .failed
            .lock()
            .map_err(|_| "backups".to_string())?
            .as_ref()
            .map(|(failure, _)| failure.clone());
        Ok((list(&self.database)?, failed))
    }

    /// Checks a backup Delego made, by its id, and records what was found.
    pub fn verify_backup(&self, id: &str) -> Result<Option<Verified>, String> {
        let Some((record, manifest_sha256)) = by_id(&self.database, id)? else {
            return Ok(None);
        };
        Ok(Some(self.checked(record, &manifest_sha256)))
    }

    /// Checks a backup folder; when it is one Delego made, records what was found.
    pub fn verify_folder(&self, folder: &Path) -> Result<Verified, String> {
        if let Some((record, manifest_sha256)) = by_folder(&self.database, folder)? {
            return Ok(self.checked(record, &manifest_sha256));
        }
        Ok(Verified {
            checked: verify(folder, None),
            backup: None,
        })
    }

    fn checked(&self, mut record: Record, manifest_sha256: &str) -> Verified {
        let checked = verify(Path::new(&record.folder), Some(manifest_sha256));
        let now = self.now();
        match record_check(&self.database, &record.id, &checked, now) {
            Ok(()) => {
                record.checked_at_ms = Some(now);
                record.problems = Some(checked.problems.clone());
            }
            Err(error) => tracing::warn!(%error, "a backup's check was not recorded"),
        }
        Verified {
            checked,
            backup: Some(record),
        }
    }

    /// Called every second by Core's scheduler: starts the daily backup in the background when it
    /// is due, none is being made, and no failed one is waiting to be tried again.
    pub fn tick(self: &Arc<Self>) {
        if self.daily.load(Ordering::SeqCst) {
            return;
        }
        let waiting = self
            .failed
            .lock()
            .map(|failed| {
                failed
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() < RETRY_AFTER)
            })
            .unwrap_or(true);
        if waiting {
            return;
        }
        match daily_due(&self.database, self.now()) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::warn!(%error, "backups");
                return;
            }
        }
        self.daily.store(true, Ordering::SeqCst);
        let backups = self.clone();
        tokio::task::spawn_blocking(move || {
            match backups.make(BackupKind::Daily, None) {
                Ok(record) => {
                    tracing::info!(folder = %record.folder, "daily backup made");
                    if let Ok(mut failed) = backups.failed.lock() {
                        *failed = None;
                    }
                }
                Err(reason) => {
                    tracing::error!(%reason, "the daily backup failed");
                    if let Ok(mut failed) = backups.failed.lock() {
                        let at_ms = backups.now();
                        *failed = Some((Failure { at_ms, reason }, Instant::now()));
                    }
                }
            }
            backups.daily.store(false, Ordering::SeqCst);
        });
    }
}

/// A refused request: the code and the reason.
type Refusal = (ErrorCode, String);

/// A backup as the protocol shows it.
fn view(record: &Record) -> BackupView {
    BackupView {
        backup_id: record.id.clone(),
        kind: record.kind.clone(),
        in_data_folder: record.in_data_folder,
        folder: record.folder.clone(),
        made_at_ms: record.made_at_ms,
        files: record.files,
        bytes: record.bytes,
        checked_at_ms: record.checked_at_ms,
        problems: record.problems.clone(),
    }
}

/// `backup.list`.
pub fn listing(backups: &Backups) -> Result<Message, Refusal> {
    let (records, failed) = backups.list().map_err(|e| (ErrorCode::Internal, e))?;
    Ok(Message::BackupListing(BackupListing {
        backups: records.iter().map(view).collect(),
        last_failure: failed.map(|failure| BackupFailure {
            at_ms: failure.at_ms,
            reason: failure.reason,
        }),
    }))
}

/// `backup.make` and `backup.verify`, on a blocking thread (Core's `backup_request`).
pub fn answer(backups: &Backups, message: &Message) -> Result<Message, Refusal> {
    let internal = |error: String| (ErrorCode::Internal, error);
    match message {
        Message::BackupMake(make) => {
            let to = make.to.as_deref().map(Path::new);
            if let Some(to) = to {
                // Checked before anything is written: a folder the request names wrongly is its
                // fault, not Core's.
                parent_of(&backups.data, Some(to)).map_err(|e| (ErrorCode::InvalidBody, e))?;
            }
            let record = backups.make(BackupKind::Requested, to).map_err(internal)?;
            Ok(Message::BackupMade(BackupMade {
                backup: view(&record),
            }))
        }
        Message::BackupVerify(verify) => {
            let verified = match (&verify.backup_id, &verify.folder) {
                (Some(id), None) => backups
                    .verify_backup(id)
                    .map_err(internal)?
                    .ok_or((ErrorCode::NotFound, format!("no backup `{id}`")))?,
                (None, Some(folder)) => {
                    let folder = Path::new(folder);
                    if !folder.is_absolute() || !folder.is_dir() {
                        return Err((
                            ErrorCode::NotFound,
                            format!("no folder `{}`", folder.display()),
                        ));
                    }
                    backups.verify_folder(folder).map_err(internal)?
                }
                _ => {
                    return Err((
                        ErrorCode::InvalidBody,
                        "name a backup by its id or by its folder, one of them".to_string(),
                    ));
                }
            };
            Ok(Message::BackupVerified(BackupVerified {
                ok: verified.checked.problems.is_empty(),
                problems: verified.checked.problems,
                files: verified.checked.files,
                bytes: verified.checked.bytes,
                backup: verified.backup.as_ref().map(view),
            }))
        }
        other => Err((
            ErrorCode::InvalidBody,
            format!("`{}` is not a backup request", other.kind()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::{Clock, Timestamp};

    struct Fixed;
    impl Clock for Fixed {
        fn now(&self) -> Timestamp {
            Timestamp::from_unix_millis(1_000)
        }
    }

    fn fresh(name: &str) -> (PathBuf, Database) {
        let dir = std::env::temp_dir()
            .join("delego-backup-unit")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let database = Database::open(&dir.join("delego.db"), &Fixed).expect("database");
        (dir, database)
    }

    fn folders(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(root)
            .expect("backups")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn q15_only_the_newest_three_backups_made_before_a_change_are_kept_apart_from_the_seven() {
        let (dir, database) = fresh("rotation");
        let mut regular = Vec::new();
        for day in 0..9 {
            let kind = if day % 2 == 0 {
                BackupKind::Daily
            } else {
                BackupKind::Requested
            };
            regular.push(make(&database, &dir, kind, None, 1_000 + day * DAY_MS).expect("backup"));
        }
        let mut before = Vec::new();
        for (n, kind) in [
            BackupKind::BeforeMigration,
            BackupKind::BeforeUpdate,
            BackupKind::BeforeMigration,
            BackupKind::BeforeUpdate,
            BackupKind::BeforeMigration,
        ]
        .into_iter()
        .enumerate()
        {
            let at = 10 * DAY_MS + n as i64 * 1_000;
            before.push(make(&database, &dir, kind, None, at).expect("backup"));
        }
        let kept: Vec<String> = list(&database)
            .expect("list")
            .into_iter()
            .map(|record| record.id)
            .collect();
        let expected: Vec<String> = before[2..]
            .iter()
            .rev()
            .chain(regular[2..].iter().rev())
            .map(|record| record.id.clone())
            .collect();
        assert_eq!(kept, expected);
        let on_disk = folders(&dir.join(FOLDER));
        assert_eq!(on_disk.len(), 10, "{on_disk:?}");
        for record in regular[..2].iter().chain(&before[..2]) {
            assert!(!Path::new(&record.folder).exists(), "{}", record.folder);
        }
    }

    #[test]
    fn q15_a_backup_lists_every_file_and_verifies_and_a_change_is_reported() {
        let (dir, database) = fresh("verify");
        let record = make(&database, &dir, BackupKind::Requested, None, 5_000).expect("backup");
        assert_eq!(record.problems, Some(Vec::new()));
        let folder = PathBuf::from(&record.folder);
        assert!(folder.join(MANIFEST).exists() && folder.join(DATABASE).exists());
        assert_eq!(verify(&folder, None).problems, Vec::<String>::new());

        // A manifest that names a file outside its folder is refused, never read.
        let manifest = std::fs::read_to_string(folder.join(MANIFEST)).expect("manifest");
        let mut value: Value = serde_json::from_str(&manifest).expect("JSON");
        value["files"]
            .as_array_mut()
            .expect("files")
            .push(json!({"path": "../delego.db", "sha256": "00", "bytes": 1}));
        std::fs::write(folder.join(MANIFEST), value.to_string()).expect("write");
        let checked = verify(&folder, None);
        assert_eq!(
            checked.problems,
            vec!["not a file a backup holds: \"../delego.db\"".to_string()]
        );
        // The recorded manifest's hash finds the change too.
        let (_, recorded) = by_id(&database, &record.id).expect("row").expect("found");
        assert!(
            verify(&folder, Some(&recorded))
                .problems
                .contains(&"changed: manifest.json".to_string())
        );
    }

    #[test]
    fn only_a_backups_own_paths_are_files_it_holds() {
        let hash = "ab".to_string() + &"0".repeat(62);
        assert!(is_backup_path("delego.db"));
        assert!(is_backup_path(&format!("artifacts/ab/{hash}")));
        assert!(is_backup_path(&format!("sources/ab/{hash}")));
        for path in [
            format!("artifacts/cd/{hash}"),
            format!("other/ab/{hash}"),
            format!("artifacts/ab/{}", hash.to_uppercase()),
            format!("artifacts\\ab\\{hash}"),
            format!("artifacts/ab/../{hash}"),
            "C:/delego.db".to_string(),
            "/delego.db".to_string(),
            "manifest.json".to_string(),
            String::new(),
        ] {
            assert!(!is_backup_path(&path), "{path}");
        }
    }

    #[test]
    fn a_chosen_folder_must_be_outside_the_data_folder() {
        let (dir, _database) = fresh("chosen");
        let inside = dir.join("mine");
        std::fs::create_dir_all(&inside).expect("dir");
        assert!(parent_of(&dir, Some(&inside)).is_err());
        assert!(parent_of(&dir, Some(Path::new("relative"))).is_err());
        let outside = dir.with_file_name(format!("chosen-out-{}", std::process::id()));
        std::fs::create_dir_all(&outside).expect("dir");
        assert_eq!(
            parent_of(&dir, Some(&outside)).expect("outside"),
            (outside.clone(), false)
        );
        let _ = std::fs::remove_dir_all(&outside);
    }
}
