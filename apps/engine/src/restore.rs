//! Restore (M7 T7.4, architecture.md §11.4): a backup copied into an empty data folder, after
//! which Core starts as after a crash.
//!
//! - **Only into an empty data folder.** A folder that holds a database (`delego.db` or one of
//!   SQLite's files beside it) is refused: a restore never replaces work, and never merges two
//!   histories.
//! - **Only while no Core holds the folder.** The restore takes the folder's pipe first, as Core
//!   does (T3.1): a Core started meanwhile stops at once, and a restore is refused while Core runs.
//! - **Nothing copied from a backup that does not verify.** Every file the manifest lists is
//!   checked against its SHA-256 and size before the first byte is copied (`backup::verify`).
//! - **Copied, then checked again.** Each content file is copied under a temporary name, checked
//!   against its hash, then renamed; a file already in the folder must have the same bytes. The
//!   database is copied to `delego.db.restoring`, its schema version and the head of every event
//!   stream compared with the manifest's and every chain verified, and only then renamed to
//!   `delego.db`: a restore cut off leaves no database, so the folder is still empty for Core.
//! - **Handed to Core.** `restored.json`, written before the rename, tells the next Core that this
//!   folder was restored: it records `workspace.restored` once, with the time up to which provider
//!   state was sealed on the computer the backup came from (a run whose state does not open here
//!   goes on in a new model segment, model-gateway.md §7), and marks the backups the restored
//!   database lists from the old folder as outside this one.
//! - **What it never restores.** Keys and tokens are never in a backup (security.md §3): they are
//!   entered again on this computer, and the window lists which are missing.

use crate::backup;
use crate::paths::{Paths, create_or_read_pipe_name};
use delego_domain::{PlanRunId, RunId, WorkspaceId};
use delego_ledger::{self as ledger, StreamId};
use delego_observability::failpoint;
use delego_storage::rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The database while it is copied and checked; renamed to `delego.db` last.
pub const STAGED: &str = "delego.db.restoring";
/// What a restore leaves for the next Core: written before the database is renamed.
pub const HANDOVER: &str = "restored.json";
/// SQLite's files: one of them in the folder means it holds a database.
const DATABASE_FILES: [&str; 4] = [
    "delego.db",
    "delego.db-wal",
    "delego.db-shm",
    "delego.db-journal",
];
/// A content file while it is copied, before it is checked.
const COPYING_SUFFIX: &str = ".restoring";

/// Failpoints of a restore (recovery tests, development builds only).
pub mod failpoints {
    /// After the backup verified, before anything is copied: a test holds a restore here.
    pub const COPYING: &str = "restore.copying";
}

/// A restore that finished, as `delego-engine --role restore` prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    pub backup_id: String,
    pub kind: String,
    pub made_at_ms: i64,
    /// The files copied, the database included.
    pub files: u64,
    pub bytes: u64,
    /// The event streams verified, each with the head the manifest names.
    pub streams: u64,
    pub schema_version: u32,
    /// Provider state sealed up to this time was sealed on the computer the backup came from.
    pub sealed_before_ms: i64,
}

impl Restored {
    pub fn to_json(&self) -> Value {
        json!({
            "backup_id": self.backup_id,
            "kind": self.kind,
            "made_at_ms": self.made_at_ms,
            "files": self.files,
            "bytes": self.bytes,
            "streams": self.streams,
            "schema_version": self.schema_version,
            "sealed_before_ms": self.sealed_before_ms,
        })
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Restores the backup in `from` into the data folder of `paths` (see the module's notes).
pub async fn run(paths: &Paths, from: &Path) -> Result<Restored, String> {
    std::fs::create_dir_all(&paths.data).map_err(|e| format!("data folder: {e}"))?;
    // The pipe first, as Core takes it: while this process holds it, no Core opens the folder.
    let own_sid = delego_win::current_user_sid().map_err(|e| format!("user: {e}"))?;
    let name = create_or_read_pipe_name(paths, &own_sid).map_err(|e| format!("pipe name: {e}"))?;
    let held = match delego_win::create_pipe_server(&name, true) {
        Ok(server) => server,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(
                "Delego is running on this data folder (or another restore is): close it first"
                    .to_string(),
            );
        }
        Err(error) => return Err(format!("pipe: {error}")),
    };
    let restored = restore_held(&paths.data, from);
    drop(held);
    restored
}

/// The restore itself, while the folder's pipe is held.
fn restore_held(data: &Path, from: &Path) -> Result<Restored, String> {
    for file in DATABASE_FILES {
        if data.join(file).exists() {
            return Err(format!(
                "`{}` already holds a database ({file}): a backup is restored only into an empty \
                 data folder",
                data.display()
            ));
        }
    }
    // A restore cut off before its rename left these; nothing reads them.
    remove_if_there(&data.join(STAGED))?;
    remove_if_there(&data.join(HANDOVER))?;

    let checked = backup::verify(from, None);
    if !checked.problems.is_empty() {
        return Err(format!(
            "the backup in `{}` does not verify, so nothing was copied: {}",
            from.display(),
            checked.problems.join("; ")
        ));
    }
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(from.join(backup::MANIFEST)).map_err(|e| format!("manifest: {e}"))?,
    )
    .map_err(|e| format!("manifest: {e}"))?;
    let read = Manifest::read(&manifest)?;
    let known = delego_storage::MIGRATIONS.last().map_or(0, |m| m.version);
    if read.schema_version > known {
        return Err(format!(
            "the backup was made by a newer Delego (schema version {}; this one knows up to {known}): \
             restore it with that version or a newer one",
            read.schema_version
        ));
    }
    if failpoint::hit(failpoints::COPYING) == failpoint::Action::Error {
        return Err("failpoint restore.copying".to_string());
    }

    let mut bytes = 0u64;
    for (path, sha256) in &read.files {
        if path == backup::DATABASE {
            continue;
        }
        bytes += copy_content(from, data, path, sha256)?;
    }
    let staged = data.join(STAGED);
    let entry = backup::copy_hashed(&from.join(backup::DATABASE), &staged, backup::DATABASE)?;
    let database_sha256 = read
        .files
        .iter()
        .find(|(path, _)| path == backup::DATABASE)
        .map(|(_, sha256)| sha256.as_str());
    if Some(entry.sha256.as_str()) != database_sha256 {
        let _ = std::fs::remove_file(&staged);
        return Err("the database changed while it was copied; nothing was restored".to_string());
    }
    bytes += entry.bytes;
    let sealed_before_ms = match check_database(&staged, &read) {
        Ok(sealed_before_ms) => sealed_before_ms,
        Err(error) => {
            let _ = std::fs::remove_file(&staged);
            return Err(error);
        }
    };

    let handover = json!({
        "restore_id": uuid::Uuid::new_v4().to_string(),
        "backup_id": read.backup_id,
        "made_at_ms": read.made_at_ms,
        "sealed_before_ms": sealed_before_ms,
        "from": from.to_string_lossy(),
    });
    write_new(&data.join(HANDOVER), &handover)?;
    // From here the folder holds a database: the restore is done.
    std::fs::rename(&staged, data.join(backup::DATABASE)).map_err(|e| format!("database: {e}"))?;
    Ok(Restored {
        backup_id: read.backup_id,
        kind: read.kind,
        made_at_ms: read.made_at_ms,
        files: read.files.len() as u64,
        bytes,
        streams: read.streams.len() as u64,
        schema_version: read.schema_version,
        sealed_before_ms,
    })
}

/// What a verified manifest says.
struct Manifest {
    backup_id: String,
    kind: String,
    made_at_ms: i64,
    schema_version: u32,
    /// Each stream's id, last sequence number and hash (hex).
    streams: Vec<(String, i64, String)>,
    /// Each file's path and SHA-256.
    files: Vec<(String, String)>,
}

impl Manifest {
    fn read(value: &Value) -> Result<Manifest, String> {
        let missing = |field: &str| format!("manifest: no {field}");
        let schema_version = value["schema_version"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| missing("schema_version"))?;
        let mut streams = Vec::new();
        for stream in value["streams"]
            .as_array()
            .ok_or_else(|| missing("streams"))?
        {
            let (Some(id), Some(seq), Some(hash)) = (
                stream["stream_id"].as_str(),
                stream["seq"].as_i64(),
                stream["hash"].as_str(),
            ) else {
                return Err(missing("stream head"));
            };
            streams.push((id.to_string(), seq, hash.to_string()));
        }
        let mut files = Vec::new();
        for file in value["files"].as_array().ok_or_else(|| missing("files"))? {
            let (Some(path), Some(sha256)) = (file["path"].as_str(), file["sha256"].as_str())
            else {
                return Err(missing("file"));
            };
            files.push((path.to_string(), sha256.to_string()));
        }
        Ok(Manifest {
            backup_id: value["backup_id"]
                .as_str()
                .ok_or_else(|| missing("backup_id"))?
                .to_string(),
            kind: value["kind"]
                .as_str()
                .ok_or_else(|| missing("kind"))?
                .to_string(),
            made_at_ms: value["made_at_ms"]
                .as_i64()
                .ok_or_else(|| missing("made_at_ms"))?,
            schema_version,
            streams,
            files,
        })
    }
}

fn remove_if_there(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Where a backup's path (`artifacts/<aa>/<sha256>`) is in `root`. `backup::verify` admits only
/// such paths, so none leaves `root`.
fn under(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_path_buf(), |at, part| at.join(part))
}

/// Copies one content file into the data folder, under a temporary name until its hash is
/// checked. A file already there must have the same bytes. Returns its size.
fn copy_content(from: &Path, data: &Path, path: &str, sha256: &str) -> Result<u64, String> {
    let target = under(data, path);
    if target.exists() {
        let (found, size) = backup::hash_file(&target).map_err(|e| format!("{path}: {e}"))?;
        if found != sha256 {
            return Err(format!(
                "`{}` is already in the data folder with other bytes; nothing more was copied",
                target.display()
            ));
        }
        return Ok(size);
    }
    let copying = PathBuf::from(format!("{}{COPYING_SUFFIX}", target.display()));
    remove_if_there(&copying)?;
    let entry = backup::copy_hashed(&under(from, path), &copying, path)?;
    if entry.sha256 != sha256 {
        let _ = std::fs::remove_file(&copying);
        return Err(format!(
            "{path} changed while it was copied; nothing more was copied"
        ));
    }
    std::fs::rename(&copying, &target).map_err(|e| format!("{path}: {e}"))?;
    Ok(entry.bytes)
}

/// Checks the copied database against the manifest: its schema version, the head of every event
/// stream, and every chain. Returns the time up to which its provider state was sealed: the last
/// operation it records (the backup's time if it records none).
fn check_database(staged: &Path, manifest: &Manifest) -> Result<i64, String> {
    let connection = delego_storage::open_snapshot(staged).map_err(text)?;
    let version = delego_storage::schema_version(&connection).map_err(text)?;
    if version != manifest.schema_version {
        return Err(format!(
            "the database's schema version is {version}, its manifest says {}",
            manifest.schema_version
        ));
    }
    let heads = backup::stream_heads(&connection).map_err(text)?;
    let found: Vec<(String, i64, String)> = heads
        .iter()
        .map(|head| {
            (
                head["stream_id"].as_str().unwrap_or_default().to_string(),
                head["seq"].as_i64().unwrap_or_default(),
                head["hash"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    if found != manifest.streams {
        return Err(
            "the database's event streams do not end where its manifest says they do".to_string(),
        );
    }
    for (id, _, _) in &found {
        let stream = stream_of(&connection, id)?;
        let check = ledger::verify_chain(&connection, &stream).map_err(text)?;
        if let Some(link) = check.broken {
            return Err(format!(
                "the event stream {id} is broken at seq {}: {}",
                link.seq, link.reason
            ));
        }
    }
    let last_operation: Option<i64> = connection
        .query_row("SELECT MAX(created_at) FROM operations", [], |r| r.get(0))
        .map_err(text)?;
    Ok(last_operation.unwrap_or(manifest.made_at_ms))
}

/// What a stream id names: a workspace, a plan run or a run.
fn stream_of(connection: &Connection, id: &str) -> Result<StreamId, String> {
    let unreadable = || format!("the event stream id `{id}` is not one Delego writes");
    let is_in = |table: &str| -> Result<bool, String> {
        connection
            .query_row(
                &format!("SELECT 1 FROM {table} WHERE id = ?1"),
                [id],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
            .map_err(text)
    };
    if is_in("workspaces")? {
        return Ok(StreamId::Workspace(
            id.parse::<WorkspaceId>().map_err(|_| unreadable())?,
        ));
    }
    if is_in("plan_runs")? {
        return Ok(StreamId::Plan(
            id.parse::<PlanRunId>().map_err(|_| unreadable())?,
        ));
    }
    Ok(StreamId::Run(
        id.parse::<RunId>().map_err(|_| unreadable())?,
    ))
}

/// Writes `value` to `path` under a temporary name, synced, then renamed.
fn write_new(path: &Path, value: &Value) -> Result<(), String> {
    let temporary = PathBuf::from(format!("{}.tmp", path.display()));
    let bytes = serde_json::to_vec_pretty(value).map_err(text)?;
    let mut file = std::fs::File::create(&temporary).map_err(|e| format!("{HANDOVER}: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("{HANDOVER}: {e}"))?;
    file.sync_all().map_err(|e| format!("{HANDOVER}: {e}"))?;
    drop(file);
    std::fs::rename(&temporary, path).map_err(|e| format!("{HANDOVER}: {e}"))
}

/// What Core does with a restore's handover when it starts (`database_existed`: the database was
/// there before Core opened it). Without a database, a handover is a cut-off restore's: removed
/// with its staged copy. Otherwise `workspace.restored` is recorded once for it, the backups the
/// restored database lists from another folder are marked as outside this one, and the handover
/// is removed. A failure stops Core's start: the handover stays for the next one.
pub fn hand_over(
    data: &Path,
    database_existed: bool,
    database: &delego_storage::Database,
    workspace: WorkspaceId,
    now: delego_domain::Timestamp,
) -> Result<(), String> {
    let handover = data.join(HANDOVER);
    if !database_existed {
        remove_if_there(&data.join(STAGED))?;
        return remove_if_there(&handover);
    }
    let bytes = match std::fs::read(&handover) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{HANDOVER}: {error}")),
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{HANDOVER}: {e}"))?;
    let restore_id = value["restore_id"]
        .as_str()
        .ok_or_else(|| format!("{HANDOVER}: no restore_id"))?
        .to_string();
    let recorded: bool = database
        .reader()
        .map_err(text)?
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'workspace.restored'
               AND json_extract(CAST(p.body AS TEXT), '$.restore_id') = ?1)",
            [&restore_id],
            |r| r.get(0),
        )
        .map_err(text)?;
    if !recorded {
        let payload = json!({
            "restore_id": restore_id,
            "backup_id": value["backup_id"],
            "made_at_ms": value["made_at_ms"],
            "sealed_before_ms": value["sealed_before_ms"],
        });
        ledger::record_workspace_event(
            database,
            workspace,
            "workspace.restored",
            &payload,
            delego_domain::EventId::new(&mut delego_domain::SystemIds),
            now,
        )
        .map_err(text)?;
    }
    backup::moved_here(database, data)?;
    remove_if_there(&handover)
}
