//! Migrations behind a backup (M7 T7.5, architecture.md §11.1 and §11.4).
//!
//! - **Before Core migrates.** When the database's schema is older than this build's, Core backs
//!   it up first ([`prepare`]): the database as the older build left it, the content it refers
//!   to and a manifest, in `<data folder>\backups`, of the kind `BEFORE_MIGRATION`. If the backup
//!   fails, Core does not migrate and does not start, and says why.
//! - **Handed to the start that migrates.** The backup is named in `migration.json` in the data
//!   folder, written once the backup is complete. A start cut off after the backup, or one whose
//!   migration failed, leaves it there; the next start uses that same backup instead of making
//!   another, as long as it still verifies and the database has not changed since (the same
//!   schema version and the same head of every event stream). So starting again and again never
//!   fills the disk with backups.
//! - **A migration that fails** changes nothing (`delego_storage`: one transaction), and the
//!   backup is kept; Core does not start and names the backup ([`open`]).
//! - **Recorded once migrated** ([`record`]): the backup's row in `backups`, which a database
//!   older than migration 32 does not have yet, and `workspace.migrated` in the workspace's stream
//!   with the backup's id and both versions. Then `migration.json` is removed.
//! - **An older Delego on a newer database** is refused, as always (`NewerSchema`); the reason
//!   names the newest backup made before a migration that this build can open, to restore into
//!   an empty data folder if the person wants to go back.

use crate::backup::{self, BackupKind, Record};
use delego_domain::{Clock, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger as ledger;
use delego_observability::failpoint;
use delego_storage::rusqlite::{Connection, OpenFlags};
use delego_storage::{Database, StorageError};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The backup made before a migration, for the start that migrates; in the data folder.
pub const HANDOVER: &str = "migration.json";

/// Failpoints of a migration (recovery tests, development builds only).
pub mod failpoints {
    /// After the backup before a migration is complete and handed over, before the migration.
    pub const BACKED_UP: &str = "migration.backed_up";
}

/// The backup made before a migration, as `migration.json` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handover {
    pub backup_id: String,
    /// The backup's folder, a full path.
    pub folder: String,
    pub manifest_sha256: String,
    /// The schema version the backup holds: the database's before the migration.
    pub from_version: u32,
    pub made_at_ms: i64,
    pub files: u64,
    pub bytes: u64,
}

impl Handover {
    fn to_json(&self) -> Value {
        json!({
            "backup_id": self.backup_id,
            "folder": self.folder,
            "manifest_sha256": self.manifest_sha256,
            "from_version": self.from_version,
            "made_at_ms": self.made_at_ms,
            "files": self.files,
            "bytes": self.bytes,
        })
    }

    fn from_json(value: &Value) -> Option<Handover> {
        Some(Handover {
            backup_id: value["backup_id"].as_str()?.to_string(),
            folder: value["folder"].as_str()?.to_string(),
            manifest_sha256: value["manifest_sha256"].as_str()?.to_string(),
            from_version: u32::try_from(value["from_version"].as_u64()?).ok()?,
            made_at_ms: value["made_at_ms"].as_i64()?,
            files: value["files"].as_u64()?,
            bytes: value["bytes"].as_u64()?,
        })
    }

    /// The row `backups` keeps for it.
    fn record(&self) -> Record {
        Record {
            id: self.backup_id.clone(),
            kind: BackupKind::BeforeMigration.as_str().to_string(),
            folder: self.folder.clone(),
            in_data_folder: true,
            made_at_ms: self.made_at_ms,
            files: self.files,
            bytes: self.bytes,
            checked_at_ms: Some(self.made_at_ms),
            problems: Some(Vec::new()),
        }
    }
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Before Core opens the database: when it is older than this build, backs it up and hands the
/// backup to this start, or finds the backup an earlier start made of it unchanged. `None`: there
/// is nothing to migrate. Refuses a database from a newer build, naming the backup to go back to.
/// `now_ms` is the backup clock's now.
pub fn prepare(data: &Path, database: &Path, now_ms: i64) -> Result<Option<Handover>, String> {
    let pending = match delego_storage::pending_migrations(database) {
        Ok(None) => return Ok(None),
        Ok(Some(pending)) => pending,
        Err(StorageError::NewerSchema { database, known }) => {
            return Err(newer_words(data, database, known));
        }
        Err(error) => return Err(text(error)),
    };
    if let Some(earlier) = read_handover(data)? {
        if unchanged_since(&earlier, database, pending.from) {
            tracing::info!(backup = %earlier.backup_id, "the backup an earlier start made is used");
            return Ok(Some(earlier));
        }
        // The database changed since that backup: a new one is made. The earlier one stays in
        // its folder, a complete backup of the database as it was then.
        tracing::warn!(backup = %earlier.backup_id, "an earlier backup before a migration is out of date");
    }
    let (record, manifest_sha256) =
        backup::write(database, data, BackupKind::BeforeMigration, None, now_ms).map_err(|error| {
            format!(
                "the backup before migrating the database from version {} to {} failed: {error}. The database was not migrated; Delego starts once a backup can be made (free some disk space, then start it again)",
                pending.from, pending.to
            )
        })?;
    let handover = Handover {
        backup_id: record.id,
        folder: record.folder,
        manifest_sha256,
        from_version: pending.from,
        made_at_ms: record.made_at_ms,
        files: record.files,
        bytes: record.bytes,
    };
    write_handover(data, &handover)?;
    tracing::info!(backup = %handover.backup_id, from = pending.from, to = pending.to, "backed up before migrating");
    if failpoint::hit(failpoints::BACKED_UP) == failpoint::Action::Error {
        return Err("failpoint migration.backed_up".to_string());
    }
    Ok(Some(handover))
}

/// Opens the database, migrating it. A migration that fails changes nothing; the reason names
/// the backup made before it, which is kept.
pub fn open(
    path: &Path,
    clock: &dyn Clock,
    handover: Option<&Handover>,
) -> Result<Database, String> {
    Database::open(path, clock).map_err(|error| match handover {
        Some(handover) => format!(
            "the database was not migrated from version {}: {error}. Nothing in it was changed, and the backup made before the migration is kept: {}",
            handover.from_version, handover.folder
        ),
        None => text(error),
    })
}

/// Once the database is migrated: records the backup made before it, its row and
/// `workspace.migrated`, each once, then removes the handover. Nothing to do without one.
pub fn record(
    data: &Path,
    database: &Database,
    workspace: WorkspaceId,
    now: Timestamp,
) -> Result<(), String> {
    let Some(handover) = read_handover(data)? else {
        return Ok(());
    };
    let reader = database.reader().map_err(text)?;
    let listed: bool = reader
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM backups WHERE id = ?1)",
            [&handover.backup_id],
            |row| row.get(0),
        )
        .map_err(text)?;
    if !listed {
        backup::insert(database, &handover.record(), &handover.manifest_sha256)?;
    }
    let recorded: bool = reader
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'workspace.migrated'
               AND json_extract(CAST(p.body AS TEXT), '$.backup_id') = ?1)",
            [&handover.backup_id],
            |row| row.get(0),
        )
        .map_err(text)?;
    if !recorded {
        let to_version = delego_storage::schema_version(&reader).map_err(text)?;
        let payload = json!({
            "backup_id": handover.backup_id,
            "from_version": handover.from_version,
            "to_version": to_version,
        });
        ledger::record_workspace_event(
            database,
            workspace,
            "workspace.migrated",
            &payload,
            EventId::new(&mut SystemIds),
            now,
        )
        .map_err(text)?;
    }
    drop(reader);
    if let Err(error) = backup::rotate(database, &backup::data_backups(data)?, now.unix_millis()) {
        tracing::warn!(%error, "old backups not removed");
    }
    remove_handover(data)
}

/// Whether the backup an earlier start made still stands for the database: it holds this schema
/// version, it verifies, and every event stream's head is the same as in its manifest.
fn unchanged_since(handover: &Handover, database: &Path, from_version: u32) -> bool {
    if handover.from_version != from_version {
        return false;
    }
    let folder = Path::new(&handover.folder);
    let checked = backup::verify(folder, Some(&handover.manifest_sha256));
    if !checked.problems.is_empty() {
        tracing::warn!(problems = ?checked.problems, "an earlier backup before a migration does not verify");
        return false;
    }
    let Some(listed) = std::fs::read(folder.join(backup::MANIFEST))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .map(|manifest| manifest["streams"].clone())
    else {
        return false;
    };
    match heads_of(database) {
        Ok(heads) => Value::Array(heads) == listed,
        Err(error) => {
            tracing::warn!(%error, "the database's streams could not be read");
            false
        }
    }
}

/// The head of every event stream of the database at `path`, read without changing it.
fn heads_of(path: &Path) -> Result<Vec<Value>, String> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(text)?;
    connection
        .busy_timeout(delego_storage::BUSY_TIMEOUT)
        .map_err(text)?;
    connection
        .pragma_update(None, "query_only", true)
        .map_err(text)?;
    backup::stream_heads(&connection).map_err(text)
}

/// Why Core does not open a database a newer Delego migrated, and the backup to go back to: the
/// newest made before a migration whose database this build can open.
fn newer_words(data: &Path, database: u32, known: u32) -> String {
    let refused = format!(
        "this data folder's database was migrated by a newer Delego (schema version {database}; this build knows {known}), so this Delego does not open it"
    );
    match backup_to_go_back_to(data, known) {
        Some(folder) => format!(
            "{refused}. To go back to this version, restore the backup made before that migration into an empty data folder: {}",
            folder.display()
        ),
        None => format!(
            "{refused}. No backup made before a migration that this version can open was found in {}",
            data.join(backup::FOLDER).display()
        ),
    }
}

/// The newest complete backup in `<data folder>\backups` made before a migration, whose
/// database is at a schema version this build knows.
fn backup_to_go_back_to(data: &Path, known: u32) -> Option<PathBuf> {
    let mut newest: Option<(i64, PathBuf)> = None;
    for entry in std::fs::read_dir(data.join(backup::FOLDER)).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(backup::NAME_PREFIX) {
            continue;
        }
        let Some(manifest) = std::fs::read(entry.path().join(backup::MANIFEST))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            continue;
        };
        let before_migration = manifest["kind"] == BackupKind::BeforeMigration.as_str();
        let openable = manifest["schema_version"]
            .as_u64()
            .is_some_and(|version| version <= u64::from(known));
        let Some(made_at_ms) = manifest["made_at_ms"].as_i64() else {
            continue;
        };
        if before_migration && openable && newest.as_ref().is_none_or(|(at, _)| made_at_ms > *at) {
            newest = Some((made_at_ms, entry.path()));
        }
    }
    newest.map(|(_, folder)| folder)
}

fn read_handover(data: &Path) -> Result<Option<Handover>, String> {
    let bytes = match std::fs::read(data.join(HANDOVER)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{HANDOVER}: {error}")),
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{HANDOVER}: {e}"))?;
    Handover::from_json(&value)
        .map(Some)
        .ok_or_else(|| format!("{HANDOVER}: not a backup Delego handed over"))
}

/// Writes the handover under a temporary name, synced, then renamed over any earlier one.
fn write_handover(data: &Path, handover: &Handover) -> Result<(), String> {
    let path = data.join(HANDOVER);
    let temporary = data.join(format!("{HANDOVER}.tmp"));
    let bytes = serde_json::to_vec_pretty(&handover.to_json()).map_err(text)?;
    let mut file = std::fs::File::create(&temporary).map_err(|e| format!("{HANDOVER}: {e}"))?;
    file.write_all(&bytes)
        .map_err(|e| format!("{HANDOVER}: {e}"))?;
    file.sync_all().map_err(|e| format!("{HANDOVER}: {e}"))?;
    drop(file);
    std::fs::rename(&temporary, path).map_err(|e| format!("{HANDOVER}: {e}"))
}

fn remove_handover(data: &Path) -> Result<(), String> {
    match std::fs::remove_file(data.join(HANDOVER)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{HANDOVER}: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handover_reads_back_as_written() {
        let handover = Handover {
            backup_id: "b".to_string(),
            folder: "C:\\data\\backups\\delego-backup-x".to_string(),
            manifest_sha256: "a".repeat(64),
            from_version: 31,
            made_at_ms: 7,
            files: 3,
            bytes: 4096,
        };
        assert_eq!(Handover::from_json(&handover.to_json()), Some(handover));
        assert_eq!(Handover::from_json(&json!({"backup_id": "b"})), None);
    }

    #[test]
    fn an_older_delego_names_the_newest_backup_before_a_migration_it_can_open() {
        let data = std::env::temp_dir().join(format!("delego-migration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let backups = data.join(backup::FOLDER);
        let made = |name: &str, kind: &str, schema: u32, at: i64| {
            let folder = backups.join(name);
            std::fs::create_dir_all(&folder).expect("folder");
            let manifest = json!({"kind": kind, "schema_version": schema, "made_at_ms": at});
            std::fs::write(folder.join(backup::MANIFEST), manifest.to_string()).expect("manifest");
        };
        made(
            "delego-backup-a-before-migration",
            "BEFORE_MIGRATION",
            31,
            10,
        );
        made(
            "delego-backup-b-before-migration",
            "BEFORE_MIGRATION",
            32,
            20,
        );
        made("delego-backup-c-daily", "DAILY", 32, 30);
        made(
            "delego-backup-d-before-migration",
            "BEFORE_MIGRATION",
            33,
            40,
        );
        made(
            ".partial-delego-backup-e-before-migration",
            "BEFORE_MIGRATION",
            32,
            50,
        );

        let words = newer_words(&data, 34, 32);
        assert!(words.contains("schema version 34"), "{words}");
        assert!(
            words.contains("delego-backup-b-before-migration"),
            "{words}"
        );
        assert_eq!(
            backup_to_go_back_to(&data, 31),
            Some(backups.join("delego-backup-a-before-migration"))
        );
        assert_eq!(backup_to_go_back_to(&data, 30), None);
        assert!(newer_words(&data, 34, 30).contains("No backup made before a migration"));
        let _ = std::fs::remove_dir_all(&data);
    }
}
