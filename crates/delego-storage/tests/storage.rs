//! Storage tests (M1 T1.1): migrations (fresh, re-run, newer version, changed history),
//! connection settings, schema constraints, the writer, and reads while writing.

use delego_domain::{
    Clock, IdSource, OperationStatus, Phase, RunStatus, SystemIds, Timestamp, WaitingReason,
};
use delego_storage::rusqlite::types::ValueRef;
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
            // The column maps a table keeps (M9 T9.8).
            "import_maps",
            "knowledge_schemas",
            // Curated memory (M5 T5.7).
            "memory_items",
            // The newer versions a decision on a memory item was shown (M9 T9.8).
            "memory_versions_seen",
            // A run's proposals that two entities are one, and their passages (M8 T8.6).
            "merge_proposal_sources",
            "merge_proposals",
            "model_profiles",
            // The documents a run said state no relation (M9 T9.12).
            "no_relations_found",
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
            // What a reader answered of a PDF, Word or Excel file (M10 T10.7).
            "readings",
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

/// M9 T9.7 (its independent review, finding 7): migration 39 rebuilds `routines` and
/// `routine_firings` to let a version sync a source. Every routine version and firing a person
/// already has is carried over as it was, with its indexes and foreign keys; a version that syncs
/// is held to its rules by the database too.
#[test]
fn migration_39_keeps_every_routine_and_firing() {
    let path = fresh_path("migration-39");
    database_at(&path, 38);
    const ROUTINE: &str = "id, version, workspace_id, name, agent_id, agent_version, goal, task_json, \
         trigger_json, time_zone, overlap, missed, retries, inbox, status, status_reason, \
         enabled_by, enabled_at, considered_until, inbox_seen_json, created_at, tools_json";
    const FIRING: &str = "routine_id, version, scheduled_at, local_time, outcome, reason, \
         inputs_json, task_id, attempts, retry_at, decided_at";
    let (workspace, before) = {
        let connection = Connection::open(&path).expect("raw");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");
        let workspace = id();
        connection
            .execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)",
                params![workspace],
            )
            .expect("workspace");
        let tasks: Vec<String> = (0..2).map(|_| id()).collect();
        for task in &tasks {
            connection
                .execute(
                    "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
                     VALUES (?1, ?2, 'routine', 'g', '{}', 1)",
                    params![task, workspace],
                )
                .expect("task");
        }
        let (daily, weekly) = (id(), id());
        let version = |routine: &str,
                       n: i64,
                       status: &str,
                       inbox: Option<&str>,
                       tools: Option<&str>| {
            let enabled = status != "DRAFT";
            connection
                .execute(
                    &format!(
                        "INSERT INTO routines ({ROUTINE}) VALUES (?1, ?2, ?3, 'Daily', 'agent', 1, 'g',
                         '{{\"config\":{{}}}}', '{{\"every\":\"day\",\"at\":\"09:00\"}}',
                         'Europe/Brussels', 'SKIP', 'LATEST_ONCE', 1, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
                         3, ?11)"
                    ),
                    params![
                        routine,
                        n,
                        workspace,
                        inbox,
                        status,
                        (status == "NEEDS_REVIEW").then_some("its agent changed"),
                        enabled.then_some("silviu"),
                        enabled.then_some(2_i64),
                        enabled.then_some(4_i64),
                        inbox.map(|_| "{\"a.md\":\"00\"}"),
                        tools,
                    ],
                )
                .expect(status);
        };
        version(&daily, 1, "SUPERSEDED", None, None);
        version(
            &daily,
            2,
            "ENABLED",
            Some("NEW"),
            Some("[\"workspace.search\"]"),
        );
        version(&weekly, 1, "NEEDS_REVIEW", None, Some("[]"));
        version(&weekly, 2, "DRAFT", None, Some("[]"));
        let firing = |at: i64,
                      outcome: &str,
                      task: Option<&String>,
                      attempts: i64,
                      retry: Option<i64>| {
            connection
                .execute(
                    &format!(
                        "INSERT INTO routine_firings ({FIRING}) VALUES (?1, 2, ?2,
                         '2027-01-11T09:00:00+01:00[Europe/Brussels]', ?3, ?4, '[]', ?5, ?6, ?7, ?2)"
                    ),
                    params![
                        daily,
                        at,
                        outcome,
                        task.is_none().then_some("a reason"),
                        task,
                        attempts,
                        retry
                    ],
                )
                .expect(outcome);
        };
        firing(10, "ON_TIME", Some(&tasks[0]), 2, Some(99));
        firing(11, "LATE", Some(&tasks[1]), 1, None);
        for (at, outcome) in [
            (12, "MISSED"),
            (13, "OVERLAP"),
            (14, "REFUSED"),
            (15, "NOTHING_NEW"),
        ] {
            firing(at, outcome, None, 0, None);
        }
        (workspace, as_built(&connection, ROUTINE, FIRING))
    };

    drop(Database::open(&path, &NOW).expect("upgrade"));

    let connection = Connection::open(&path).expect("raw");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("foreign keys");
    assert_eq!(schema_version(&connection).expect("version"), known());
    let after = as_built(&connection, ROUTINE, FIRING);
    assert_eq!(
        after.rows, before.rows,
        "every version and firing as it was"
    );
    assert_eq!(after.indexes, before.indexes, "the same indexes");
    let mut keys = before.keys.clone();
    keys.push("routine_firings: sync_id -> syncs(id)".to_string());
    keys.push("routines: sync_source_id -> sync_sources(id)".to_string());
    keys.sort();
    assert_eq!(after.keys, keys, "the same foreign keys, and the sync ones");
    let count = |sql: &str| -> i64 { connection.query_row(sql, [], |r| r.get(0)).expect(sql) };
    assert_eq!(
        count("SELECT count(*) FROM routines WHERE sync_source_id IS NOT NULL"),
        0
    );
    assert_eq!(
        count("SELECT count(*) FROM routine_firings WHERE sync_id IS NOT NULL"),
        0
    );
    let broken = connection
        .prepare("PRAGMA foreign_key_check")
        .expect("check")
        .query_map([], |_| Ok(()))
        .expect("rows")
        .count();
    assert_eq!(broken, 0, "every foreign key holds");

    // A version that syncs: no agent, goal, task, retries, inbox or tools, not even NULL ones.
    let (account, source) = (id(), id());
    connection
        .execute(
            "INSERT INTO accounts (id, workspace_id, name, connector, destination, credential_ref, created_at)
             VALUES (?1, ?2, 'a', 'repository', 'owner/name', 'delego/account/a', 1)",
            params![account, workspace],
        )
        .expect("account");
    connection
        .execute(
            "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder, data_class, added_by, added_at)
             VALUES (?1, ?2, 'Company', ?3, 'main', 'docs', 'INTERNAL', 'silviu', 1)",
            params![source, workspace, account],
        )
        .expect("source");
    let sync_version = |tools: Option<&str>, retries: i64| {
        connection.execute(
            "INSERT INTO routines (id, version, workspace_id, name, trigger_json, time_zone, overlap,
             missed, retries, status, created_at, tools_json, sync_source_id)
             VALUES (?1, 1, ?2, 'Sync', '{}', 'Europe/Brussels', 'SKIP', 'SKIP', ?3, 'DRAFT', 1, ?4, ?5)",
            params![id(), workspace, retries, tools, source],
        )
    };
    sync_version(Some("[]"), 0).expect("a version that syncs");
    assert!(sync_version(None, 0).is_err(), "tools not recorded");
    assert!(
        sync_version(Some("[\"workspace.search\"]"), 0).is_err(),
        "a tool"
    );
    assert!(sync_version(Some("[]"), 1).is_err(), "a retry");
}

/// The rows, indexes and foreign keys of `routines` and `routine_firings`, in a stable order.
struct RoutinesAsBuilt {
    rows: Vec<String>,
    indexes: Vec<String>,
    keys: Vec<String>,
}

fn as_built(connection: &Connection, routine: &str, firing: &str) -> RoutinesAsBuilt {
    let rows_of = |sql: &str| -> Vec<String> {
        let mut statement = connection.prepare(sql).expect(sql);
        let columns = statement.column_count();
        statement
            .query_map([], |row| {
                let values: Vec<String> = (0..columns)
                    .map(|i| match row.get_ref(i).expect("value") {
                        ValueRef::Text(text) => format!("{:?}", String::from_utf8_lossy(text)),
                        other => format!("{other:?}"),
                    })
                    .collect();
                Ok(values.join(" | "))
            })
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("rows")
    };
    let mut rows = rows_of(&format!(
        "SELECT {routine} FROM routines ORDER BY id, version"
    ));
    rows.extend(rows_of(&format!(
        "SELECT {firing} FROM routine_firings ORDER BY scheduled_at"
    )));
    let indexes = rows_of(
        "SELECT tbl_name, name, sql FROM sqlite_master
         WHERE type = 'index' AND sql IS NOT NULL AND tbl_name IN ('routines', 'routine_firings')
         ORDER BY name",
    );
    let mut keys = Vec::new();
    for table in ["routines", "routine_firings"] {
        let mut statement = connection
            .prepare(&format!("PRAGMA foreign_key_list({table})"))
            .expect("keys");
        let found: Vec<(String, String, String)> = statement
            .query_map([], |row| Ok((row.get(2)?, row.get(3)?, row.get(4)?)))
            .expect("keys")
            .collect::<Result<_, _>>()
            .expect("keys");
        for (to, from, column) in found {
            keys.push(format!("{table}: {from} -> {to}({column})"));
        }
    }
    keys.sort();
    RoutinesAsBuilt {
        rows,
        indexes,
        keys,
    }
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

/// M9 T9.8: migration 40 records, for each decision made under the time rule, the newest version
/// of each of its documents added by then as seen by that decision, so nothing a person already
/// decided starts to need a look. A version added after the decision is not recorded, and a
/// SOURCE relation (still read by time) and an item still proposed record nothing.
#[test]
fn migration_40_keeps_what_each_earlier_decision_saw() {
    let path = fresh_path("migration-40");
    database_at(&path, 39);
    let workspace = id();
    let (relation_seen, relation_later, source_relation) = (id(), id(), id());
    let (memory_seen, memory_later, memory_proposed) = (id(), id(), id());
    {
        let connection = Connection::open(&path).expect("raw");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");
        connection
            .execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)",
                params![workspace],
            )
            .expect("workspace");
        let digest = "d".repeat(64);
        connection
            .execute(
                "INSERT INTO knowledge_schemas (workspace_id, digest, name, version, content,
                                                added_at)
                 VALUES (?1, ?2, 's', 1, '{}', 1)",
                params![workspace, digest],
            )
            .expect("schema");
        for (entity, name) in [("a", "freightdesk"), ("b", "hfx-app01")] {
            connection
                .execute(
                    "INSERT INTO entities (id, workspace_id, kind, normalized_name, schema_digest,
                                           created_at)
                     VALUES (?1, ?2, 'K', ?3, ?4, 1)",
                    params![entity, workspace, name, digest],
                )
                .expect(entity);
        }
        // notes.md, versions 1 to 3, added at 10, 100 and 300; table.csv, version 1 and 2.
        for (source, origin, version, at) in [
            ("n1", "file:notes.md", 1, 10),
            ("n2", "file:notes.md", 2, 100),
            ("n3", "file:notes.md", 3, 300),
            ("t1", "file:table.csv", 1, 10),
            ("t2", "file:table.csv", 2, 100),
        ] {
            connection
                .execute(
                    "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type,
                                          size, taint, fetched_at, data_class)
                     VALUES (?1, ?2, ?3, ?4, zeroblob(32), 'text/plain', 1, 0, ?5, 'INTERNAL')",
                    params![source, workspace, origin, version, at],
                )
                .expect(source);
        }
        let relation = |id: &str, tier: &str, decided_at: i64, source: &str| {
            connection
                .execute(
                    "INSERT INTO entity_relations (id, relation_id, version, workspace_id, kind,
                       from_entity, to_entity, tier, status, data_class, schema_digest,
                       tainted, by_person, decided_by, decided_at, created_at)
                     VALUES (?1, ?1, 1, ?2, 'RUNS_ON', 'a', 'b', ?3, 'CURRENT', 'INTERNAL', ?4,
                             0, 0, 'silviu', ?5, 5)",
                    params![id, workspace, tier, digest, decided_at],
                )
                .expect(id);
            connection
                .execute(
                    "INSERT INTO entity_relation_sources (relation_version, source_id, passage)
                     VALUES (?1, ?2, 1)",
                    params![id, source],
                )
                .expect("its source");
        };
        relation(&relation_seen, "CONFIRMED", 200, "n1");
        relation(&relation_later, "CONFIRMED", 50, "n1");
        relation(&source_relation, "SOURCE", 200, "t1");
        let item = |id: &str, status: &str, decided_at: Option<i64>| {
            connection
                .execute(
                    "INSERT INTO memory_items (id, memory_id, version, workspace_id, statement,
                       sources_json, data_class, tainted, status, decided_by, decided_at,
                       created_at)
                     VALUES (?1, ?1, 1, ?2, 's',
                             '[{\"source_id\":\"n1\",\"passage\":1},{\"source_id\":\"t1\",\"passage\":0}]',
                             'INTERNAL', 0, ?3, ?4, ?5, 5)",
                    params![id, workspace, status, decided_at.map(|_| "silviu"), decided_at],
                )
                .expect(id);
        };
        item(&memory_seen, "KEPT", Some(200));
        item(&memory_later, "KEPT", Some(50));
        item(&memory_proposed, "PROPOSED", None);
    }

    drop(Database::open(&path, &NOW).expect("upgrade"));

    let connection = Connection::open(&path).expect("raw");
    assert_eq!(schema_version(&connection).expect("version"), known());
    let rows = |sql: &str| -> Vec<(String, String, String, String, i64)> {
        let mut statement = connection.prepare(sql).expect(sql);
        statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .expect(sql)
            .collect::<Result<_, _>>()
            .expect(sql)
    };
    let looks = rows(
        "SELECT relation_id, origin, source_id, looked_by, looked_at FROM entity_relation_looks
         ORDER BY relation_id, origin",
    );
    assert_eq!(
        looks,
        [(
            relation_seen.clone(),
            "file:notes.md".to_string(),
            "n2".to_string(),
            "silviu".to_string(),
            200
        )],
        "only the decision that was made after version 2 saw it, and never version 3"
    );
    let mut seen = rows(
        "SELECT memory_id, origin, source_id, seen_by, seen_at FROM memory_versions_seen
         ORDER BY memory_id, origin",
    );
    seen.sort();
    assert_eq!(
        seen,
        [
            (
                memory_seen.clone(),
                "file:notes.md".to_string(),
                "n2".to_string(),
                "silviu".to_string(),
                200
            ),
            (
                memory_seen.clone(),
                "file:table.csv".to_string(),
                "t2".to_string(),
                "silviu".to_string(),
                200
            ),
        ]
    );
    let maps: i64 = connection
        .query_row("SELECT count(*) FROM import_maps", [], |row| row.get(0))
        .expect("maps");
    assert_eq!(maps, 0, "no map is kept for an import made before");
}
