//! Storage tests (M1 T1.1): migrations (fresh, re-run, newer version, changed history),
//! connection settings, schema constraints, the writer, and reads while writing.

use delego_domain::{
    Clock, IdSource, OperationStatus, Phase, RunStatus, SystemIds, Timestamp, WaitingReason,
};
use delego_storage::rusqlite::{Connection, params};
use delego_storage::{
    Database, MIGRATIONS, Pending, StorageError, data_version, pending_migrations, schema_version,
    snapshot,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct FixedClock(i64);

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0)
    }
}

const NOW: FixedClock = FixedClock(1_793_500_000_000);

fn fresh_path(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "storage-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("delego.db")
}

fn id() -> String {
    SystemIds.next_uuid().to_string()
}

fn table_names(connection: &Connection) -> Vec<String> {
    let mut statement = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("prepare");
    statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

/// A workspace, a task and a run in the given status, ready for rows that need them.
fn seed_run(connection: &Connection, status: &str, waiting_reason: Option<&str>) -> String {
    let workspace = id();
    let task = id();
    let run = id();
    connection
        .execute(
            "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)",
            params![workspace],
        )
        .expect("workspace");
    connection
        .execute(
            "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at) VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
            params![task, workspace],
        )
        .expect("task");
    connection
        .execute(
            "INSERT INTO runs (id, task_id, status, waiting_reason, phase, pinned_config_json, taint, created_at)
             VALUES (?1, ?2, ?3, ?4, 'PREPARING', '{}', 0, 1)",
            params![run, task, status, waiting_reason],
        )
        .expect("run");
    run
}

#[test]
fn fresh_database_gets_every_migration_and_the_expected_tables() {
    let path = fresh_path("fresh");
    let database = Database::open(&path, &NOW).expect("open");
    let reader = database.reader().expect("reader");
    assert_eq!(
        schema_version(&reader).expect("version"),
        MIGRATIONS.len() as u32
    );
    let applied: (String, i64) = reader
        .query_row(
            "SELECT name, applied_at FROM schema_migrations WHERE version = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("history row");
    assert_eq!(applied, ("0001_initial.sql".to_string(), NOW.0));
    assert_eq!(
        table_names(&reader),
        [
            "accounts",
            "agents",
            "approvals",
            "artifacts",
            "attempts",
            // Backups Core made (M7 T7.3).
            "backups",
            // Streams whose content was deleted under retention (M7 T7.9).
            "content_deleted",
            "data_policies",
            // Tools disabled in the catalogue (M5 T5.13).
            "disabled_tools",
            "document_removals",
            // The entity layer (M8 T8.4, ADR-035): entities, their names, the relations between
            // them and the rows or passages each version rests on, merges, knowledge schemas.
            "entities",
            "entity_merges",
            "entity_names",
            // The person's looks at relations whose document has a newer version (M8 T8.7).
            "entity_relation_looks",
            "entity_relation_sources",
            "entity_relations",
            "events",
            "grants",
            "knowledge_schemas",
            // Curated memory (M5 T5.7).
            "memory_items",
            // A run's proposals that two entities are one, and their passages (M8 T8.6).
            "merge_proposal_sources",
            "merge_proposals",
            "model_profiles",
            // Deleted notes' tombstones (M7 T7.9).
            "note_tombstones",
            "operations",
            "passages",
            // FTS5: the index and its shadow tables (T2.13).
            "passages_fts",
            "passages_fts_config",
            "passages_fts_data",
            "passages_fts_docsize",
            "passages_fts_idx",
            // Deleted payloads' tombstones (M7 T7.9).
            "payload_tombstones",
            "payloads",
            // Plans, their runs and their runs' steps (M6 T6.1), and their notes (T6.3).
            // The coordinator's moves and issues (M6 T6.4).
            "plan_issues",
            "plan_moves",
            "plan_notes",
            // A coordinator's proposed changes (M6 T6.7).
            "plan_proposals",
            // A fan-out step's items (M6 T6.6).
            "plan_run_items",
            "plan_run_steps",
            "plan_runs",
            "plans",
            "providers",
            "qualification_progress",
            // The relationship view's records and how far they are read (M7 T7.13).
            "relations",
            "relations_progress",
            "removals_seen",
            "request_log",
            // The retention rule (M7 T7.9).
            "retention_settings",
            // Routines and their firings (M5 T5.9).
            "routine_firings",
            "routines",
            "runs",
            "schema_migrations",
            // Tool servers and their tools' reviews (M5 T5.11).
            "server_tools",
            "skill_files",
            "skills",
            "sources",
            "sync_accounts",
            "sync_changes",
            "sync_sources",
            "synced_files",
            "syncs",
            "task_links",
            "tasks",
            "tool_servers",
            "watchlists",
            "workspaces"
        ]
    );
}

#[test]
fn connections_use_wal_full_sync_foreign_keys_and_a_busy_timeout() {
    let path = fresh_path("pragmas");
    let database = Database::open(&path, &NOW).expect("open");
    let reader = database.reader().expect("reader");
    let mode: String = reader
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .expect("mode");
    let synchronous: i64 = reader
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .expect("sync");
    let foreign_keys: i64 = reader
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .expect("fk");
    let timeout: i64 = reader
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .expect("timeout");
    assert_eq!(mode, "wal");
    assert_eq!(synchronous, 2, "2 = FULL");
    assert_eq!(foreign_keys, 1);
    assert_eq!(timeout, 5_000);
}

#[test]
fn opening_again_applies_nothing_twice() {
    let path = fresh_path("rerun");
    drop(Database::open(&path, &NOW).expect("first open"));
    let database = Database::open(&path, &FixedClock(NOW.0 + 1)).expect("second open");
    let rows: i64 = database
        .reader()
        .expect("reader")
        .query_row("SELECT count(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("count");
    assert_eq!(rows, MIGRATIONS.len() as i64);
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let path = fresh_path("newer");
    drop(Database::open(&path, &NOW).expect("open"));
    Connection::open(&path)
        .expect("raw")
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (99, '0099_future.sql', 1)",
            [],
        )
        .expect("insert");
    match Database::open(&path, &NOW) {
        Err(StorageError::NewerSchema {
            database: 99,
            known,
        }) => {
            assert_eq!(known, MIGRATIONS.len() as u32)
        }
        Err(other) => panic!("expected NewerSchema, got {other}"),
        Ok(_) => panic!("expected NewerSchema, the database opened"),
    }
}

#[test]
fn a_changed_migration_history_is_refused() {
    let path = fresh_path("mismatch");
    drop(Database::open(&path, &NOW).expect("open"));
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE schema_migrations SET name = 'other.sql' WHERE version = 1",
            [],
        )
        .expect("update");
    assert!(matches!(
        Database::open(&path, &NOW),
        Err(StorageError::MigrationMismatch { version: 1, .. })
    ));
}

#[test]
fn every_migration_file_is_embedded_in_order() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .expect("migrations dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .filter(|name| name.ends_with(".sql"))
        .collect();
    files.sort();
    let embedded: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
    assert_eq!(files, embedded);
    for (index, migration) in MIGRATIONS.iter().enumerate() {
        assert_eq!(migration.version as usize, index + 1);
        assert!(
            migration
                .name
                .starts_with(&format!("{:04}_", migration.version))
        );
    }
}

#[test]
fn the_bundled_sqlite_has_fts5() {
    let connection = Connection::open_in_memory().expect("memory");
    connection
        .execute_batch(
            "CREATE VIRTUAL TABLE t USING fts5(body); INSERT INTO t VALUES ('durable ledger');",
        )
        .expect("fts5 available");
    let hits: i64 = connection
        .query_row("SELECT count(*) FROM t WHERE t MATCH 'ledger'", [], |r| {
            r.get(0)
        })
        .expect("match");
    assert_eq!(hits, 1);
}

#[test]
fn status_columns_accept_exactly_the_domain_names() {
    let path = fresh_path("names");
    drop(Database::open(&path, &NOW).expect("open"));
    let connection = Connection::open(&path).expect("raw");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("fk");

    for status in RunStatus::ALL {
        let reason = (status == RunStatus::Waiting).then_some(WaitingReason::Approval.as_str());
        seed_run(&connection, status.as_str(), reason);
    }
    for reason in WaitingReason::ALL {
        seed_run(&connection, "WAITING", Some(reason.as_str()));
    }
    let run = seed_run(&connection, "ACTIVE", None);
    for phase in Phase::ALL {
        connection
            .execute(
                "UPDATE runs SET phase = ?1 WHERE id = ?2",
                params![phase.as_str(), run],
            )
            .expect("phase accepted");
    }
    for (n, status) in OperationStatus::ALL.into_iter().enumerate() {
        connection
            .execute(
                "INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, created_at)
                 VALUES (?1, ?2, ?3, 'TOOL', ?4, ?5, 'k', 1)",
                params![id(), run, format!("step-{n}"), vec![0u8; 32], status.as_str()],
            )
            .expect("operation status accepted");
    }
    assert!(
        seed_run_result(&connection, "RUNNING", None).is_err(),
        "unknown run status"
    );
}

fn seed_run_result(
    connection: &Connection,
    status: &str,
    reason: Option<&str>,
) -> std::thread::Result<String> {
    let connection: &Connection = connection;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        seed_run(connection, status, reason)
    }))
}

#[test]
fn schema_constraints_reject_inconsistent_rows() {
    let path = fresh_path("constraints");
    drop(Database::open(&path, &NOW).expect("open"));
    let connection = Connection::open(&path).expect("raw");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("fk");
    let run = seed_run(&connection, "ACTIVE", None);

    let bad = [
        // a waiting run without a reason, and a reason on a run that is not waiting
        format!("UPDATE runs SET status = 'WAITING' WHERE id = '{run}'"),
        format!("UPDATE runs SET waiting_reason = 'APPROVAL' WHERE id = '{run}'"),
        // half a lease
        format!("UPDATE runs SET lease_owner = 'w1' WHERE id = '{run}'"),
        // wrong type in a STRICT table
        format!("UPDATE runs SET taint = 'yes' WHERE id = '{run}'"),
        // a task in a workspace that does not exist
        "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at) VALUES ('t', 'missing', 'o', 'g', '{}', 1)".to_string(),
        // a tool operation without a digest, and a digest of the wrong length
        format!("INSERT INTO operations (id, run_id, step_key, kind, status, idempotency_key, created_at) VALUES ('o1', '{run}', 's1', 'TOOL', 'PROPOSED', 'k', 1)"),
        format!("INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, created_at) VALUES ('o2', '{run}', 's2', 'TOOL', x'00', 'PROPOSED', 'k', 1)"),
        // an approval consumed without being approved
        "INSERT INTO approvals (id, operation_id, digest, policy_version, created_at, expires_at, consumed_at) VALUES ('a', 'o', zeroblob(32), 'p1', 1, 2, 3)".to_string(),
    ];
    for statement in bad {
        assert!(
            connection.execute_batch(&statement).is_err(),
            "accepted: {statement}"
        );
    }

    // The same step of a run cannot get a second operation.
    let insert = format!(
        "INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, created_at) VALUES (?1, '{run}', 'same-step', 'TOOL', zeroblob(32), 'PROPOSED', 'k', 1)"
    );
    connection
        .execute(&insert, params![id()])
        .expect("first operation for the step");
    assert!(
        connection.execute(&insert, params![id()]).is_err(),
        "second operation for the same step"
    );
}

#[test]
fn writer_commits_on_ok_and_rolls_back_on_err() {
    let path = fresh_path("writer");
    let database = Database::open(&path, &NOW).expect("open");
    let kept = id();
    let dropped = id();

    let kept_for_write = kept.clone();
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'kept', 1)",
                params![kept_for_write],
            )?;
            Ok(())
        })
        .expect("commit");

    let dropped_for_write = dropped.clone();
    let result: Result<(), StorageError> = database.writer().write(move |tx| {
        tx.execute(
            "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'dropped', 1)",
            params![dropped_for_write],
        )?;
        Err(StorageError::WriterStopped) // any error: the work fails after its insert
    });
    assert!(result.is_err());

    let reader = database.reader().expect("reader");
    let count = |workspace: &str| -> i64 {
        reader
            .query_row(
                "SELECT count(*) FROM workspaces WHERE id = ?1",
                params![workspace],
                |r| r.get(0),
            )
            .expect("count")
    };
    assert_eq!(count(&kept), 1);
    assert_eq!(count(&dropped), 0, "rolled back");
}

#[test]
fn readers_cannot_write() {
    let path = fresh_path("readonly");
    let database = Database::open(&path, &NOW).expect("open");
    let reader = database.reader().expect("reader");
    assert!(
        reader
            .execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES ('x', 'x', 1)",
                []
            )
            .is_err()
    );
}

#[test]
fn a_reader_keeps_its_snapshot_while_the_writer_commits() {
    let path = fresh_path("snapshot");
    let database = Database::open(&path, &NOW).expect("open");
    let reader = database.reader().expect("reader");
    reader.execute_batch("BEGIN").expect("begin read");
    let before: i64 = reader
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");

    database
        .writer()
        .write(|tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES ('w-new', 'n', 1)",
                [],
            )?;
            Ok(())
        })
        .expect("write while a read transaction is open");

    let during: i64 = reader
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    reader.execute_batch("COMMIT").expect("end read");
    let after: i64 = reader
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    assert_eq!((before, during, after), (0, 0, 1));
}

#[test]
fn readers_read_continuously_while_the_writer_writes() {
    let path = fresh_path("concurrent");
    let database = Database::open(&path, &NOW).expect("open");
    const WRITES: i64 = 200;

    let reader_path = path.clone();
    let reading = std::thread::spawn(move || {
        let reader = Connection::open(&reader_path).expect("reader");
        reader
            .busy_timeout(delego_storage::BUSY_TIMEOUT)
            .expect("timeout");
        let mut last = 0;
        let mut reads = 0;
        while last < WRITES {
            let count: i64 = reader
                .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
                .expect("read never fails");
            assert!(count >= last, "count went backwards: {count} < {last}");
            last = count;
            reads += 1;
        }
        reads
    });

    for n in 0..WRITES {
        let workspace = id();
        database
            .writer()
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'c', ?2)",
                    params![workspace, n],
                )?;
                Ok(())
            })
            .expect("write");
    }
    let reads = reading.join().expect("reader thread");
    assert!(reads > 0);
}

#[test]
fn data_version_changes_only_after_another_connection_commits() {
    let path = fresh_path("data-version");
    let database = Database::open(&path, &NOW).expect("open");
    let watcher = database.reader().expect("watcher");
    let first = data_version(&watcher).expect("v1");
    assert_eq!(
        data_version(&watcher).expect("v2"),
        first,
        "no commit, no change"
    );
    database
        .writer()
        .write(|tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES ('dv', 'dv', 1)",
                [],
            )?;
            Ok(())
        })
        .expect("write");
    let after = data_version(&watcher).expect("v3");
    assert_ne!(
        after, first,
        "the writer's commit is visible to the watcher"
    );
    assert_eq!(data_version(&watcher).expect("v4"), after);
}

/// M5 T5.1 (ADR-033): migration 12 rebuilds `operations` so its status may be
/// AWAITING_ACCOUNT. A database of version 11 holding an operation with its attempt and its
/// approval keeps all three unchanged; every foreign key still holds and is still enforced; the
/// table keeps its index and its one-operation-per-step rule.
#[test]
fn migration_12_keeps_every_operation_attempt_and_approval() {
    let path = fresh_path("migration-12");
    let (run, operation) = {
        let connection = Connection::open(&path).expect("raw");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");
        connection
            .execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL) STRICT;",
            )
            .expect("history");
        for migration in MIGRATIONS.iter().filter(|m| m.version <= 11) {
            connection
                .execute_batch(migration.sql)
                .expect(migration.name);
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 1)",
                    params![migration.version, migration.name],
                )
                .expect("record");
        }
        assert_eq!(schema_version(&connection).expect("version"), 11);
        let run = seed_run(&connection, "ACTIVE", None);
        let operation = id();
        connection
            .execute(
                "INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, receipt_ref, created_at)
                 VALUES (?1, ?2, 'tool-1-0', 'TOOL', ?3, 'DISPATCHING', ?4, NULL, 7)",
                params![operation, run, vec![9u8; 32], format!("delego-op-{operation}")],
            )
            .expect("operation");
        connection
            .execute(
                "INSERT INTO attempts (id, operation_id, n, started_at, ended_at, outcome, error_class)
                 VALUES (?1, ?2, 1, 8, NULL, NULL, NULL)",
                params![id(), operation],
            )
            .expect("attempt");
        connection
            .execute(
                "INSERT INTO approvals (id, operation_id, digest, policy_version, decision, approver, created_at, expires_at, decided_at, consumed_at)
                 VALUES (?1, ?2, ?3, 'delego.policy.v1', 'APPROVED', 'desktop', 5, 99, 6, 8)",
                params![id(), operation, vec![9u8; 32]],
            )
            .expect("approval");
        (run, operation)
    };

    drop(Database::open(&path, &NOW).expect("upgrade"));

    let connection = Connection::open(&path).expect("raw");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("foreign keys");
    assert_eq!(
        schema_version(&connection).expect("version"),
        MIGRATIONS.last().expect("migrations").version
    );
    let kept: (String, String, Vec<u8>, String, String, i64) = connection
        .query_row(
            "SELECT run_id, step_key, digest, status, idempotency_key, created_at FROM operations WHERE id = ?1",
            params![operation],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .expect("the operation is kept");
    assert_eq!(
        kept,
        (
            run.clone(),
            "tool-1-0".to_string(),
            vec![9u8; 32],
            "DISPATCHING".to_string(),
            format!("delego-op-{operation}"),
            7
        )
    );
    let count = |sql: &str| -> i64 { connection.query_row(sql, [], |r| r.get(0)).expect(sql) };
    assert_eq!(count("SELECT count(*) FROM attempts"), 1);
    assert_eq!(count("SELECT count(*) FROM approvals"), 1);
    let broken: i64 = connection
        .prepare("PRAGMA foreign_key_check")
        .expect("check")
        .query_map([], |_| Ok(()))
        .expect("rows")
        .count() as i64;
    assert_eq!(broken, 0, "every foreign key holds");
    assert_eq!(
        count(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'operations_by_run'"
        ),
        1
    );

    // The new status is accepted; an unknown one is still refused.
    connection
        .execute(
            "UPDATE operations SET status = 'AWAITING_ACCOUNT' WHERE id = ?1",
            params![operation],
        )
        .expect("AWAITING_ACCOUNT");
    assert!(
        connection
            .execute(
                "UPDATE operations SET status = 'LOST' WHERE id = ?1",
                params![operation],
            )
            .is_err()
    );
    // One operation per step, and foreign keys from attempts and approvals, still enforced.
    assert!(
        connection
            .execute(
                "INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, created_at)
                 VALUES (?1, ?2, 'tool-1-0', 'TOOL', ?3, 'PROPOSED', 'k', 9)",
                params![id(), run, vec![1u8; 32]],
            )
            .is_err(),
        "a second operation for the same step"
    );
    assert!(
        connection
            .execute(
                "INSERT INTO attempts (id, operation_id, n, started_at) VALUES (?1, ?2, 1, 1)",
                params![id(), id()],
            )
            .is_err(),
        "an attempt of no operation"
    );
}

/// M7 T7.3: a backup's copy of the database is the database at one instant, made while the
/// writer goes on; opened to be read, it leaves nothing beside it, so a backup folder holds only
/// what its manifest lists.
#[test]
fn a_snapshot_is_the_database_at_one_instant_and_reading_it_leaves_nothing_beside_it() {
    let path = fresh_path("snapshot-into");
    let database = std::sync::Arc::new(Database::open(&path, &NOW).expect("open"));
    let writing = {
        let database = database.clone();
        std::thread::spawn(move || {
            for n in 0..200 {
                database
                    .writer()
                    .write(move |tx| {
                        tx.execute(
                            "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', ?2)",
                            params![format!("w-{n}"), n],
                        )?;
                        Ok(())
                    })
                    .expect("write");
            }
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(20));
    let folder = path.parent().expect("dir").join("copy");
    std::fs::create_dir_all(&folder).expect("copy dir");
    let copy = folder.join("delego.db");
    database
        .snapshot_into(&copy)
        .expect("snapshot while writing");
    writing.join().expect("writer thread");

    let read = delego_storage::open_snapshot(&copy).expect("open the copy");
    assert_eq!(
        schema_version(&read).expect("version"),
        MIGRATIONS.last().expect("one").version
    );
    // One instant: the rows are 0..n, with no gap.
    let (count, largest): (i64, Option<i64>) = read
        .query_row(
            "SELECT count(*), max(created_at) FROM workspaces",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("count");
    assert_eq!(largest.map_or(0, |n| n + 1), count);
    assert!(
        read.execute("DELETE FROM workspaces", []).is_err(),
        "read only"
    );
    drop(read);
    let beside: Vec<String> = std::fs::read_dir(&folder)
        .expect("list")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(beside, ["delego.db"]);
    // A copy never replaces a file.
    assert!(database.snapshot_into(&copy).is_err());
}

/// A database built from the migration files up to `version`, as the build that knew no more
/// left it (WAL, as every Delego database).
fn database_at(path: &Path, version: u32) {
    let connection = Connection::open(path).expect("raw");
    let mode: String = connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        .expect("wal");
    assert_eq!(mode, "wal");
    connection
        .execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL) STRICT;",
        )
        .expect("history");
    for migration in MIGRATIONS.iter().filter(|m| m.version <= version) {
        connection
            .execute_batch(migration.sql)
            .expect(migration.name);
        connection
            .execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 1)",
                params![migration.version, migration.name],
            )
            .expect("record");
    }
}

fn known() -> u32 {
    MIGRATIONS.last().expect("one").version
}

/// M7 T7.5: before Core migrates, it learns whether it will, without changing anything, so it
/// backs the database up first. A missing or empty database has nothing to back up.
#[test]
fn a_database_older_than_the_build_says_which_migrations_are_pending_and_changes_nothing() {
    let path = fresh_path("pending");
    assert!(matches!(pending_migrations(&path), Ok(None)));
    assert!(!path.exists(), "nothing created");

    database_at(&path, 31);
    let pending = pending_migrations(&path).expect("read").expect("pending");
    assert_eq!(
        pending,
        Pending {
            from: 31,
            to: known()
        }
    );
    let still = schema_version(&Connection::open(&path).expect("raw")).expect("version");
    assert_eq!(still, 31, "nothing migrated");

    drop(Database::open(&path, &NOW).expect("open"));
    assert!(matches!(pending_migrations(&path), Ok(None)));

    let empty = fresh_path("pending-empty");
    std::fs::write(&empty, b"").expect("empty file");
    assert!(matches!(pending_migrations(&empty), Ok(None)));
}

/// What `Database::open` refuses, the check refuses first: a newer database, a changed history.
#[test]
fn pending_migrations_refuse_a_newer_or_a_changed_database() {
    let newer = fresh_path("pending-newer");
    drop(Database::open(&newer, &NOW).expect("open"));
    Connection::open(&newer)
        .expect("raw")
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (99, '0099_future.sql', 1)",
            [],
        )
        .expect("insert");
    match pending_migrations(&newer) {
        Err(StorageError::NewerSchema {
            database: 99,
            known: at,
        }) => assert_eq!(at, known()),
        other => panic!("expected NewerSchema, got {other:?}"),
    }

    let changed = fresh_path("pending-changed");
    database_at(&changed, 31);
    Connection::open(&changed)
        .expect("raw")
        .execute(
            "UPDATE schema_migrations SET name = 'other.sql' WHERE version = 3",
            [],
        )
        .expect("update");
    assert!(matches!(
        pending_migrations(&changed),
        Err(StorageError::MigrationMismatch { version: 3, .. })
    ));
}

/// M7 T7.5: the backup before a migration copies the database as the older build left it.
#[test]
fn a_snapshot_of_a_database_file_copies_it_as_it_is_without_migrating_it() {
    let path = fresh_path("snapshot-file");
    database_at(&path, 31);
    Connection::open(&path)
        .expect("raw")
        .execute(
            "INSERT INTO workspaces (id, name, created_at) VALUES ('w', 'Default', 1)",
            [],
        )
        .expect("a row");
    let copy = path.parent().expect("dir").join("copy.db");
    snapshot(&path, &copy).expect("snapshot");

    let read = delego_storage::open_snapshot(&copy).expect("open the copy");
    assert_eq!(schema_version(&read).expect("version"), 31);
    let names: i64 = read
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    assert_eq!(names, 1);
    let still = schema_version(&Connection::open(&path).expect("raw")).expect("version");
    assert_eq!(still, 31, "the database itself is not migrated");
    assert!(
        snapshot(&path, &copy).is_err(),
        "a copy never replaces a file"
    );
}
