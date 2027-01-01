//! Versioned SQL migrations from `migrations/` (architecture.md §11.1).

use crate::StorageError;
use delego_domain::Timestamp;
use rusqlite::{Connection, TransactionBehavior, params};

/// One numbered migration file, embedded in the binary.
#[derive(Clone, Copy, Debug)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Every migration this build knows, in order. A test checks that this list and the files in
/// `migrations/` are the same.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "0001_initial.sql",
        sql: include_str!("../../../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "0002_payloads.sql",
        sql: include_str!("../../../migrations/0002_payloads.sql"),
    },
    Migration {
        version: 3,
        name: "0003_providers.sql",
        sql: include_str!("../../../migrations/0003_providers.sql"),
    },
    Migration {
        version: 4,
        name: "0004_data_policies.sql",
        sql: include_str!("../../../migrations/0004_data_policies.sql"),
    },
    Migration {
        version: 5,
        name: "0005_sources.sql",
        sql: include_str!("../../../migrations/0005_sources.sql"),
    },
    Migration {
        version: 6,
        name: "0006_retrieval.sql",
        sql: include_str!("../../../migrations/0006_retrieval.sql"),
    },
    Migration {
        version: 7,
        name: "0007_skills.sql",
        sql: include_str!("../../../migrations/0007_skills.sql"),
    },
    Migration {
        version: 8,
        name: "0008_qualification_progress.sql",
        sql: include_str!("../../../migrations/0008_qualification_progress.sql"),
    },
    Migration {
        version: 9,
        name: "0009_task_links.sql",
        sql: include_str!("../../../migrations/0009_task_links.sql"),
    },
    Migration {
        version: 10,
        name: "0010_watchlists.sql",
        sql: include_str!("../../../migrations/0010_watchlists.sql"),
    },
    Migration {
        version: 11,
        name: "0011_accounts.sql",
        sql: include_str!("../../../migrations/0011_accounts.sql"),
    },
    Migration {
        version: 12,
        name: "0012_awaiting_account.sql",
        sql: include_str!("../../../migrations/0012_awaiting_account.sql"),
    },
    Migration {
        version: 13,
        name: "0013_agents.sql",
        sql: include_str!("../../../migrations/0013_agents.sql"),
    },
    Migration {
        version: 14,
        name: "0014_provider_removal.sql",
        sql: include_str!("../../../migrations/0014_provider_removal.sql"),
    },
    Migration {
        version: 15,
        name: "0015_context_window.sql",
        sql: include_str!("../../../migrations/0015_context_window.sql"),
    },
    Migration {
        version: 16,
        name: "0016_tool_servers.sql",
        sql: include_str!("../../../migrations/0016_tool_servers.sql"),
    },
    Migration {
        version: 17,
        name: "0017_memory_items.sql",
        sql: include_str!("../../../migrations/0017_memory_items.sql"),
    },
    Migration {
        version: 18,
        name: "0018_routines.sql",
        sql: include_str!("../../../migrations/0018_routines.sql"),
    },
    Migration {
        version: 19,
        name: "0019_disabled_tools.sql",
        sql: include_str!("../../../migrations/0019_disabled_tools.sql"),
    },
    Migration {
        version: 20,
        name: "0020_plans.sql",
        sql: include_str!("../../../migrations/0020_plans.sql"),
    },
    Migration {
        version: 21,
        name: "0021_plan_notes.sql",
        sql: include_str!("../../../migrations/0021_plan_notes.sql"),
    },
    Migration {
        version: 22,
        name: "0022_plan_moves.sql",
        sql: include_str!("../../../migrations/0022_plan_moves.sql"),
    },
    Migration {
        version: 23,
        name: "0023_routine_tools.sql",
        sql: include_str!("../../../migrations/0023_routine_tools.sql"),
    },
    Migration {
        version: 24,
        name: "0024_cancel_is_final.sql",
        sql: include_str!("../../../migrations/0024_cancel_is_final.sql"),
    },
    Migration {
        version: 25,
        name: "0025_cancel_is_final_for_every_write.sql",
        sql: include_str!("../../../migrations/0025_cancel_is_final_for_every_write.sql"),
    },
    Migration {
        version: 26,
        name: "0026_run_id_is_final.sql",
        sql: include_str!("../../../migrations/0026_run_id_is_final.sql"),
    },
    Migration {
        version: 27,
        name: "0027_run_rowid_is_final.sql",
        sql: include_str!("../../../migrations/0027_run_rowid_is_final.sql"),
    },
    Migration {
        version: 28,
        name: "0028_fan_out.sql",
        sql: include_str!("../../../migrations/0028_fan_out.sql"),
    },
    Migration {
        version: 29,
        name: "0029_plan_origin.sql",
        sql: include_str!("../../../migrations/0029_plan_origin.sql"),
    },
    Migration {
        version: 30,
        name: "0030_plan_proposals.sql",
        sql: include_str!("../../../migrations/0030_plan_proposals.sql"),
    },
    Migration {
        version: 31,
        name: "0031_memory_from_notes.sql",
        sql: include_str!("../../../migrations/0031_memory_from_notes.sql"),
    },
    Migration {
        version: 32,
        name: "0032_backups.sql",
        sql: include_str!("../../../migrations/0032_backups.sql"),
    },
    Migration {
        version: 33,
        name: "0033_retention.sql",
        sql: include_str!("../../../migrations/0033_retention.sql"),
    },
    Migration {
        version: 34,
        name: "0034_relations.sql",
        sql: include_str!("../../../migrations/0034_relations.sql"),
    },
    Migration {
        version: 35,
        name: "0035_knowledge.sql",
        sql: include_str!("../../../migrations/0035_knowledge.sql"),
    },
    Migration {
        version: 36,
        name: "0036_merge_proposals.sql",
        sql: include_str!("../../../migrations/0036_merge_proposals.sql"),
    },
    Migration {
        version: 37,
        name: "0037_relation_looks.sql",
        sql: include_str!("../../../migrations/0037_relation_looks.sql"),
    },
    Migration {
        version: 38,
        name: "0038_sync_sources.sql",
        sql: include_str!("../../../migrations/0038_sync_sources.sql"),
    },
    Migration {
        version: 39,
        name: "0039_sync_routines.sql",
        sql: include_str!("../../../migrations/0039_sync_routines.sql"),
    },
    Migration {
        version: 40,
        name: "0040_decisions_shown.sql",
        sql: include_str!("../../../migrations/0040_decisions_shown.sql"),
    },
    Migration {
        version: 41,
        name: "0041_no_relations_found.sql",
        sql: include_str!("../../../migrations/0041_no_relations_found.sql"),
    },
    Migration {
        version: 42,
        name: "0042_documents_read.sql",
        sql: include_str!("../../../migrations/0042_documents_read.sql"),
    },
];

const CREATE_HISTORY: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (
    version     INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    applied_at  INTEGER NOT NULL
) STRICT;";

/// The highest migration version recorded in the database (0 for a new database). Reads only.
pub fn schema_version(connection: &Connection) -> Result<u32, StorageError> {
    let has_history: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations')",
        [],
        |row| row.get(0),
    )?;
    if !has_history {
        return Ok(0);
    }
    Ok(connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?)
}

/// Applies every pending migration in one transaction, or none.
///
/// Refuses a database whose recorded version is newer than this build knows, and a database
/// whose recorded history names a different file for a version this build knows.
///
/// Foreign keys are off while the migrations run and on again afterwards, whatever happened:
/// SQLite's documented way to rebuild a table that other tables reference (migration 12). The
/// pragma has no effect inside a transaction, so it is set around it. Invariant: before the
/// commit, `PRAGMA foreign_key_check` must find nothing, so no migration leaves a reference
/// broken; otherwise nothing is applied.
pub(crate) fn migrate(connection: &mut Connection, now: Timestamp) -> Result<(), StorageError> {
    connection.pragma_update(None, "foreign_keys", false)?;
    let result = migrate_in_transaction(connection, now);
    let restored = connection.pragma_update(None, "foreign_keys", true);
    result?;
    restored?;
    Ok(())
}

/// The highest version this build knows.
fn known() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

/// The database's recorded version, once its history is checked: refused if it is newer than
/// this build knows, or if it names another file for a version this build knows. Reads only.
fn checked_version(connection: &Connection) -> Result<u32, StorageError> {
    let current = schema_version(connection)?;
    if current == 0 {
        return Ok(0);
    }
    let known = known();
    if current > known {
        return Err(StorageError::NewerSchema {
            database: current,
            known,
        });
    }
    let mut recorded = connection.prepare("SELECT version, name FROM schema_migrations")?;
    let history: Vec<(u32, String)> = recorded
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    drop(recorded);
    for (version, name) in history {
        let expected = MIGRATIONS.iter().find(|m| m.version == version);
        if expected.map(|m| m.name) != Some(name.as_str()) {
            return Err(StorageError::MigrationMismatch {
                version,
                recorded: name,
                expected: expected.map_or("<none>", |m| m.name).to_string(),
            });
        }
    }
    Ok(current)
}

/// The migrations opening a database would apply (M7 T7.5): from the version it records to the
/// last this build knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub from: u32,
    pub to: u32,
}

/// Whether opening the database at `path` would migrate it, found without changing anything:
/// Core backs an older database up before it migrates it (M7 T7.5). `None` when there is no
/// database, an empty one, or one already at this build's version. Refuses what
/// [`crate::Database::open`] refuses, a newer database and a changed history, before anything
/// is written.
///
/// The file is opened read-write at the file level, with no journal mode set and `query_only`
/// on: a read-only open of a WAL database may need to create its shared-memory file anyway
/// (sqlite.org/wal.html, "Read-Only Databases"), and setting WAL, as Delego's own connections
/// do, would change a database still in rollback-journal mode, as a restored one is.
pub fn pending_migrations(path: &std::path::Path) -> Result<Option<Pending>, StorageError> {
    if !path.exists() {
        return Ok(None);
    }
    let connection = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(crate::BUSY_TIMEOUT)?;
    connection.pragma_update(None, "query_only", true)?;
    let from = checked_version(&connection)?;
    let to = known();
    if from == 0 || from == to {
        return Ok(None);
    }
    Ok(Some(Pending { from, to }))
}

fn migrate_in_transaction(connection: &mut Connection, now: Timestamp) -> Result<(), StorageError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch(CREATE_HISTORY)?;
    let current = checked_version(&transaction)?;

    for migration in MIGRATIONS.iter().filter(|m| m.version > current) {
        transaction.execute_batch(migration.sql)?;
        transaction.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            params![migration.version, migration.name, now.unix_millis()],
        )?;
    }
    let broken = transaction
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |_| Ok(()))?
        .count();
    if broken > 0 {
        return Err(StorageError::BrokenForeignKeys { rows: broken });
    }
    transaction.commit()?;
    Ok(())
}
