//! Migrations behind a backup (M7 T7.5; gate Q16's scripted part `q16_*`): before Core migrates a
//! database an older build left, it backs it up and records which backup that was; a migration
//! that fails changes nothing and keeps the backup; a backup that fails stops the start with the
//! reason; an older Delego refused a newer database names the backup to go back to.
//!
//! The older database is the one M6's last build (migration 31) leaves: a test makes it from a
//! database the current build wrote, by undoing migrations 35, 34, 33 and 32, which only added
//! tables (the entity layer's six, M8 T8.4, the relations' two, M7 T7.13, retention's four, M7
//! T7.9, and `backups`), and checks it against a database built from the migration files 1 to 31.
//!
//! A development build (`dev-approvals`, `dev-fakes`, `failpoints`): the scripted model and the
//! fake tools; a failpoint stands in for a full disk.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, dir_args, engine, fresh_dir, submit, wait_for_run};
use delego_storage::MIGRATIONS;
use delego_storage::rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// M6's last migration.
const M6: u32 = 31;

fn known() -> u32 {
    MIGRATIONS.last().expect("one").version
}

fn budgets() -> Value {
    json!({"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2})
}

/// A task that writes with the fake tool, so it waits for an approval, then says it is done.
fn write_task() -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": [
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: sent."}
            ]
        }
    })
}

/// A task whose one model call takes `delay_ms`.
fn thinking_task(delay_ms: u64) -> Value {
    json!({
        "goal": "Think it over",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": [{"text": "Thought it over.", "delay_ms": delay_ms}]
        }
    })
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

fn version_of(connection: &Connection) -> u32 {
    delego_storage::schema_version(connection).expect("version")
}

/// The schema SQLite records, without the migration history's own table.
fn schema_of(connection: &Connection) -> Vec<(String, String, Option<String>)> {
    let mut statement = connection
        .prepare(
            "SELECT type, name, sql FROM sqlite_master
             WHERE name NOT LIKE 'sqlite_%' AND name <> 'schema_migrations'
             ORDER BY type, name",
        )
        .expect("schema");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("rows")
        .map(|row| row.expect("row"))
        .collect()
}

fn history_of(connection: &Connection) -> Vec<(u32, String)> {
    let mut statement = connection
        .prepare("SELECT version, name FROM schema_migrations ORDER BY version")
        .expect("history");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("rows")
        .map(|row| row.expect("row"))
        .collect()
}

/// A database built from the migration files 1 to `version`, beside `dir`.
fn built_from_files(dir: &Path, version: u32) -> Connection {
    let name = dir.file_name().expect("name").to_string_lossy();
    let path = fresh_dir("engine-migration", &format!("{name}-files")).join("delego.db");
    let connection = Connection::open(&path).expect("raw");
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
    connection
}

/// The SQL SQLite records for `names` in a database built from the migration files 1 to
/// `version`: what a rebuilt table is made again from, word for word.
fn sql_as_built(version: u32, names: &[&str]) -> Vec<String> {
    let connection = Connection::open_in_memory().expect("in memory");
    for migration in MIGRATIONS.iter().filter(|m| m.version <= version) {
        connection
            .execute_batch(migration.sql)
            .expect(migration.name);
    }
    names
        .iter()
        .map(|name| {
            connection
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE name = ?1",
                    params![name],
                    |row| row.get(0),
                )
                .expect(name)
        })
        .collect()
}

/// Makes the stopped Core's database the one M6's last build left: migration 42 changed the
/// sources and their passages for files that are read (M10 T10.7), none here, migration 41 added
/// one table, empty until a run says a document states no relation (M9 T9.12), migration 40 two
/// tables, empty until a person's decision or an import, and recorded the newer versions earlier
/// decisions saw, none in the test's Core (M9 T9.8), migration 39 rebuilt the
/// routines' two tables (M9 T9.7), made again here as migration 38 left them, from the same SQL
/// (the test's Core wrote no routine), migration 38 added only the
/// sources' six tables (M9 T9.5), empty until the person adds a source, migration 37 only the
/// looks' table (M8 T8.7), empty until the person looks at a relation, migration 36 only the
/// merge proposals' two tables (M8 T8.6), empty until a run proposes, migration 35 only the
/// entity layer's six tables (M8 T8.4), empty until the person imports or a run proposes,
/// migration 34 only the relations' two tables (M7 T7.13; read again from the events once it runs again), migration 33
/// only retention's four (M7 T7.9), empty in a workspace less than a day old, and migration 32
/// only the `backups` table (and its index), so dropping them and their history rows undoes them
/// exactly. Checked against a database built from the migration files 1 to 31.
fn as_m6_left_it(dir: &Path) {
    assert_eq!(
        known(),
        42,
        "this test undoes migrations 42, 41, 40, 39, 38, 37, 36, 35, 34, 33 and 32; extend it for the next one"
    );
    // The stopped Core's worker ends with Core's job, a moment after Core itself; while it still
    // holds the database, closing the connection below would leave the write-ahead log behind.
    released(&dir.join("delego.db"));
    {
        let connection = Connection::open(dir.join("delego.db")).expect("database");
        // Migration 42 (M10 T10.7) gave each version the way it came, each passage its place, and the
        // search the whole words; the test's Core was given no PDF, Word or Excel file. What it
        // changed of the sources' tables goes with them, below.
        let read: i64 = connection
            .query_row("SELECT count(*) FROM readings", [], |row| row.get(0))
            .expect("readings");
        assert_eq!(read, 0, "nothing to carry back");
        connection
            .execute_batch(&format!(
                "DROP INDEX sources_by_content; ALTER TABLE sources DROP COLUMN way;
                 DROP TABLE readings; DROP TABLE passages_fts;
                 ALTER TABLE passages DROP COLUMN place_json;
                 ALTER TABLE passages DROP COLUMN marks;
                 ALTER TABLE passages DROP COLUMN whole_words;
                 {};
                 INSERT INTO passages_fts (passages_fts) VALUES ('rebuild');
                 DELETE FROM schema_migrations WHERE version = 42;",
                sql_as_built(41, &["passages_fts"])[0]
            ))
            .expect("migration 42 undone");
        // Migration 41 (M9 T9.12) added one table, empty until a run says a document states no
        // relation.
        let said: i64 = connection
            .query_row("SELECT count(*) FROM no_relations_found", [], |row| {
                row.get(0)
            })
            .expect("no_relations_found");
        assert_eq!(said, 0, "nothing to carry back");
        connection
            .execute_batch(
                "DROP TABLE no_relations_found;
                 DELETE FROM schema_migrations WHERE version = 41;",
            )
            .expect("migration 41 undone");
        // Migration 40 (M9 T9.8) added two tables and recorded what earlier decisions saw: the
        // test's Core decided nothing, so they and the looks are empty.
        for table in [
            "import_maps",
            "memory_versions_seen",
            "entity_relation_looks",
        ] {
            let rows: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect(table);
            assert_eq!(rows, 0, "{table}: nothing to carry back");
        }
        connection
            .execute_batch(
                "DROP TABLE import_maps; DROP TABLE memory_versions_seen;
                 DELETE FROM schema_migrations WHERE version = 40;",
            )
            .expect("migration 40 undone");
        for table in ["routines", "routine_firings"] {
            let rows: i64 = connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect(table);
            assert_eq!(rows, 0, "{table}: nothing to carry back");
        }
        let mut undo = String::from("DROP TABLE routine_firings; DROP TABLE routines;");
        for sql in sql_as_built(
            38,
            &[
                "routines",
                "routines_one_enabled",
                "routines_by_workspace",
                "routine_firings",
            ],
        ) {
            undo.push_str(&sql);
            undo.push(';');
        }
        undo.push_str("DELETE FROM schema_migrations WHERE version = 39;");
        connection
            .execute_batch(&undo)
            .expect("migration 39 undone");
        connection
            .execute_batch(
                "DROP TABLE removals_seen; DROP TABLE sync_changes; DROP TABLE document_removals;
                 DROP TABLE synced_files; DROP TABLE syncs; DROP TABLE sync_accounts;
                 DROP TABLE sync_sources;
                 DELETE FROM schema_migrations WHERE version = 38;",
            )
            .expect("migration 38 undone");
        connection
            .execute_batch(
                "DROP TABLE entity_relation_looks;
                 DELETE FROM schema_migrations WHERE version = 37;",
            )
            .expect("migration 37 undone");
        connection
            .execute_batch(
                "DROP TABLE merge_proposal_sources; DROP TABLE merge_proposals;
                 DELETE FROM schema_migrations WHERE version = 36;",
            )
            .expect("migration 36 undone");
        connection
            .execute_batch(
                "DROP TABLE entity_merges; DROP TABLE entity_relation_sources;
                 DROP TABLE entity_relations; DROP TABLE entity_names; DROP TABLE entities;
                 DROP TABLE knowledge_schemas;
                 DELETE FROM schema_migrations WHERE version = 35;",
            )
            .expect("migration 35 undone");
        connection
            .execute_batch(
                "DROP TABLE relations; DROP TABLE relations_progress;
                 DELETE FROM schema_migrations WHERE version = 34;",
            )
            .expect("migration 34 undone");
        connection
            .execute_batch(
                "DROP TABLE retention_settings; DROP TABLE content_deleted;
                 DROP TABLE note_tombstones; DROP TABLE payload_tombstones;
                 DELETE FROM schema_migrations WHERE version = 33;",
            )
            .expect("migration 33 undone");
        connection
            .execute_batch("DROP TABLE backups; DELETE FROM schema_migrations WHERE version = 32;")
            .expect("migration 32 undone");
    }
    let left = database(dir);
    let built = built_from_files(dir, M6);
    assert_eq!(version_of(&left), M6);
    assert_eq!(schema_of(&left), schema_of(&built), "the schema M6 left");
    assert_eq!(history_of(&left), history_of(&built));
    drop(left);
    assert!(
        std::fs::metadata(dir.join("delego.db-wal")).map_or(true, |wal| wal.len() == 0),
        "nothing waits in the write-ahead log"
    );
}

/// Waits until no process holds `path` open: it opens only with no sharing at all. Panics after
/// 30 s.
fn released(path: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
        {
            Ok(_) => return,
            Err(error) => assert!(
                Instant::now() < deadline,
                "{} is still held: {error}",
                path.display()
            ),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A Core that does work, then is stopped: a document, a run waiting for its approval.
struct Worked {
    waiting: String,
    approval: String,
    digest: Vec<u8>,
}

fn work_then_stop(dir: &Path) -> Worked {
    let core = Core::start(dir);
    add_document(dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let waiting = submit(dir, &write_task());
    wait_for_run(dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let approval = pending_approval(dir);
    drop(core);
    let (decision, digest) = digest_of(dir, &approval);
    assert_eq!(decision, None);
    Worked {
        waiting,
        approval,
        digest,
    }
}

fn add_document(dir: &Path, name: &str, text: &str) {
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    let file = input.join(name);
    std::fs::write(&file, text).expect("document");
    ctl_ok(dir, &["document", "add", file.to_str().expect("path")]);
}

fn pending_approval(dir: &Path) -> String {
    let approvals = ctl_ok(dir, &["approval", "list"]);
    let list = approvals["approvals"].as_array().expect("approvals");
    assert_eq!(list.len(), 1, "{approvals}");
    list[0]["approval_id"].as_str().expect("id").to_string()
}

fn digest_of(dir: &Path, approval: &str) -> (Option<String>, Vec<u8>) {
    database(dir)
        .query_row(
            "SELECT decision, digest FROM approvals WHERE id = ?1",
            [approval],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("approval")
}

fn approve(dir: &Path, approval: &str) {
    let (code, lines, stderr) = ctl(dir, &["approval", "decide", approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
}

/// The fake tools' effects in `dir`: (tool, idempotency key).
fn effects(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("dev-effects.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(tool, key)| (tool.to_string(), key.to_string()))
        .collect()
}

fn workspace_of(dir: &Path) -> String {
    database(dir)
        .query_row("SELECT id FROM workspaces LIMIT 1", [], |row| row.get(0))
        .expect("workspace")
}

/// The payloads of the events of `kind` in `stream`, oldest first.
fn events_of(dir: &Path, stream: &str, kind: &str) -> Vec<Value> {
    let db = database(dir);
    let mut statement = db
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e LEFT JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = ?2 ORDER BY e.seq",
        )
        .expect("query");
    statement
        .query_map([stream, kind], |row| row.get::<_, Option<String>>(0))
        .expect("rows")
        .map(|body| {
            body.expect("row").map_or(Value::Null, |text| {
                serde_json::from_str(&text).expect("JSON")
            })
        })
        .collect()
}

/// The entries of `<dir>\backups`, by name.
fn backup_entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The one backup made before a migration, in `<dir>\backups`.
fn the_backup_before_migrating(dir: &Path) -> PathBuf {
    let entries = backup_entries(dir);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(
        entries[0].starts_with("delego-backup-") && entries[0].contains("-before-migration-"),
        "{entries:?}"
    );
    dir.join("backups").join(&entries[0])
}

fn manifest(folder: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).expect("manifest"))
        .expect("JSON")
}

/// Every file the manifest lists has its size and SHA-256, and no other file is there.
fn assert_verifies(folder: &Path) {
    let manifest = manifest(folder);
    let mut listed = vec!["manifest.json".to_string()];
    for entry in manifest["files"].as_array().expect("files") {
        let path = entry["path"].as_str().expect("path");
        let file = path
            .split('/')
            .fold(folder.to_path_buf(), |at, part| at.join(part));
        let bytes = std::fs::read(&file).expect("listed file");
        assert_eq!(Some(bytes.len() as u64), entry["bytes"].as_u64(), "{path}");
        let sha256: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(Some(sha256.as_str()), entry["sha256"].as_str(), "{path}");
        listed.push(path.to_string());
    }
    let mut found = Vec::new();
    files_under(folder, folder, &mut found);
    listed.sort();
    found.sort();
    assert_eq!(found, listed, "no file added");
}

fn files_under(root: &Path, at: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(at).expect("folder").flatten() {
        if entry.path().is_dir() {
            files_under(root, &entry.path(), found);
        } else {
            let relative = entry
                .path()
                .strip_prefix(root)
                .expect("inside")
                .to_path_buf();
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn sha256_of(file: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(file).expect("read")).to_vec()
}

/// Starts Core and waits for it to stop by itself, as it does when it cannot start: its exit
/// code and what it said on stderr. Panics if it is still running after a minute.
fn core_that_stops(dir: &Path, env: &[(&str, &str)]) -> (Option<i32>, String) {
    let mut command = engine();
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .args(["--role", "core"])
        .args(dir_args(dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("core starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            let output = child.wait_with_output().expect("output");
            return (
                status.code(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            );
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("Core did not stop by itself");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn q16_a_database_at_m6s_last_migration_is_backed_up_then_migrated() {
    let dir = fresh_dir("engine-migration", "backed-up");
    work_then_stop(&dir);
    as_m6_left_it(&dir);
    let heads_before: Vec<(String, i64)> = {
        let db = database(&dir);
        let mut statement = db
            .prepare("SELECT stream_id, MAX(seq) FROM events GROUP BY stream_id ORDER BY stream_id")
            .expect("heads");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("rows")
            .map(|row| row.expect("row"))
            .collect()
    };

    let core = Core::start(&dir);
    assert_eq!(version_of(&database(&dir)), known(), "migrated");

    // The backup holds the database as M6 left it, and verifies.
    let folder = the_backup_before_migrating(&dir);
    assert_verifies(&folder);
    let manifest = manifest(&folder);
    assert_eq!(manifest["kind"], "BEFORE_MIGRATION", "{manifest}");
    assert_eq!(manifest["schema_version"], M6, "{manifest}");
    let copy = delego_storage::open_snapshot(&folder.join("delego.db")).expect("the copy");
    assert_eq!(version_of(&copy), M6);
    let heads: Vec<(String, i64)> = manifest["streams"]
        .as_array()
        .expect("streams")
        .iter()
        .map(|stream| {
            (
                stream["stream_id"].as_str().expect("id").to_string(),
                stream["seq"].as_i64().expect("seq"),
            )
        })
        .collect();
    assert_eq!(heads, heads_before, "every history as it was");
    assert!(
        manifest["files"]
            .as_array()
            .expect("files")
            .iter()
            .any(|entry| entry["path"]
                .as_str()
                .is_some_and(|p| p.starts_with("sources/"))),
        "the document is in it: {manifest}"
    );

    // Core recorded which backup that was: its row, and the migration in the workspace's stream.
    let backup_id = manifest["backup_id"].as_str().expect("id").to_string();
    let listing = ctl_ok(&dir, &["backup", "list"]);
    let backups = listing["backups"].as_array().expect("backups");
    assert_eq!(backups.len(), 1, "{listing}");
    assert_eq!(backups[0]["backup_id"], backup_id.as_str());
    assert_eq!(backups[0]["kind"], "BEFORE_MIGRATION");
    assert_eq!(backups[0]["problems"], json!([]), "{listing}");
    let migrated = events_of(&dir, &workspace_of(&dir), "workspace.migrated");
    assert_eq!(migrated.len(), 1, "{migrated:?}");
    assert_eq!(migrated[0]["backup_id"], backup_id.as_str());
    assert_eq!(migrated[0]["from_version"], M6);
    assert_eq!(migrated[0]["to_version"], known());
    assert!(!dir.join("migration.json").exists(), "handed over");

    // Another start migrates nothing and backs up nothing more.
    drop(core);
    let _core = Core::start(&dir);
    assert_eq!(backup_entries(&dir).len(), 1);
    assert_eq!(
        events_of(&dir, &workspace_of(&dir), "workspace.migrated").len(),
        1
    );
}

#[test]
fn q16_runs_and_pending_approvals_are_unchanged_and_each_approval_still_matches_its_digest() {
    let dir = fresh_dir("engine-migration", "unchanged");
    let core = Core::start(&dir);
    let waiting = submit(&dir, &write_task());
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let thinking = submit(&dir, &thinking_task(4_000));
    let deadline = Instant::now() + Duration::from_secs(60);
    while events_of(&dir, &thinking, "context.manifest").is_empty() {
        assert!(
            Instant::now() < deadline,
            "the run did not begin its model call"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let approval = pending_approval(&dir);
    let runs_before = ctl_ok(&dir, &["run", "list"]);
    drop(core);
    let (_, digest) = digest_of(&dir, &approval);
    as_m6_left_it(&dir);

    let _core = Core::start(&dir);
    assert_eq!(version_of(&database(&dir)), known(), "migrated");
    // Every run is still there, as it was; the pending approval is pending for its digest.
    let runs_after = ctl_ok(&dir, &["run", "list"]);
    let ids = |listing: &Value| -> Vec<String> {
        let mut ids: Vec<String> = listing["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .map(|run| run["run_id"].as_str().expect("id").to_string())
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&runs_after), ids(&runs_before));
    assert_eq!(pending_approval(&dir), approval, "the same approval");
    assert_eq!(
        digest_of(&dir, &approval),
        (None, digest),
        "for its exact digest"
    );

    // The run in its model call makes it again; the approval, given now, runs the one effect.
    wait_for_run(&dir, &thinking, |body| body["status"] == "SUCCEEDED");
    approve(&dir, &approval);
    wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");
    let written: Vec<_> = effects(&dir)
        .into_iter()
        .filter(|(tool, _)| tool == "fake.write_idempotent")
        .collect();
    assert_eq!(written.len(), 1, "one effect: {written:?}");
    for run in [&waiting, &thinking] {
        let verified = ctl_ok(&dir, &["events", "verify", run]);
        assert_eq!(verified["broken"], Value::Null, "{verified}");
    }
}

#[test]
fn q16_a_migration_made_to_fail_leaves_the_database_and_its_backup_unchanged() {
    let dir = fresh_dir("engine-migration", "fails");
    let worked = work_then_stop(&dir);
    as_m6_left_it(&dir);
    // Migration 32 creates the table `backups`; one already there makes it fail.
    Connection::open(dir.join("delego.db"))
        .expect("database")
        .execute_batch("CREATE TABLE backups (left_over INTEGER);")
        .expect("in the way");
    let before = sha256_of(&dir.join("delego.db"));

    let (code, stderr) = core_that_stops(&dir, &[]);
    assert_eq!(code, Some(1), "{stderr}");
    let folder = the_backup_before_migrating(&dir);
    let name = folder
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    assert!(stderr.contains("not migrated"), "{stderr}");
    assert!(stderr.contains(&name), "names the backup it kept: {stderr}");
    assert_eq!(
        sha256_of(&dir.join("delego.db")),
        before,
        "the database as it was"
    );
    assert_eq!(version_of(&database(&dir)), M6);
    assert_verifies(&folder);
    let manifest = manifest(&folder);
    assert_eq!(manifest["schema_version"], M6);

    // Tried again, it fails the same way and keeps that same backup: no second one.
    let (code, stderr) = core_that_stops(&dir, &[]);
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(the_backup_before_migrating(&dir), folder);
    assert_verifies(&folder);
    assert_eq!(sha256_of(&dir.join("delego.db")), before);

    // Once what was in the way is gone, the migration goes ahead behind that backup.
    Connection::open(dir.join("delego.db"))
        .expect("database")
        .execute_batch("DROP TABLE backups;")
        .expect("out of the way");
    let _core = Core::start(&dir);
    assert_eq!(version_of(&database(&dir)), known());
    assert_eq!(the_backup_before_migrating(&dir), folder);
    let listing = ctl_ok(&dir, &["backup", "list"]);
    let backups = listing["backups"].as_array().expect("backups");
    assert_eq!(backups.len(), 1, "{listing}");
    assert_eq!(backups[0]["backup_id"], manifest["backup_id"]);
    assert_eq!(pending_approval(&dir), worked.approval);
    assert_eq!(digest_of(&dir, &worked.approval), (None, worked.digest));
    approve(&dir, &worked.approval);
    wait_for_run(&dir, &worked.waiting, |body| body["status"] == "SUCCEEDED");
}

#[test]
fn q16_a_full_disk_at_the_backup_stops_the_start_with_the_reason() {
    let dir = fresh_dir("engine-migration", "full-disk");
    let worked = work_then_stop(&dir);
    as_m6_left_it(&dir);
    let before = sha256_of(&dir.join("delego.db"));

    // A full disk, as the backup copies: the failpoint fails it there.
    let (code, stderr) = core_that_stops(&dir, &[("DELEGO_FAILPOINTS", "backup.copying=error")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("backup"), "{stderr}");
    assert!(
        stderr.contains("failpoint backup.copying"),
        "says why: {stderr}"
    );
    assert!(stderr.contains("not migrated"), "{stderr}");
    assert_eq!(version_of(&database(&dir)), M6, "nothing migrated");
    assert_eq!(sha256_of(&dir.join("delego.db")), before);
    assert_eq!(
        backup_entries(&dir),
        Vec::<String>::new(),
        "no backup, not even a partial one"
    );
    assert!(!dir.join("migration.json").exists());

    // With room again, Core backs up, migrates and starts.
    let _core = Core::start(&dir);
    assert_eq!(version_of(&database(&dir)), known());
    the_backup_before_migrating(&dir);
    assert_eq!(pending_approval(&dir), worked.approval);
}

#[test]
fn q16_an_older_delego_refused_a_newer_database_names_the_backup_made_before_the_migration() {
    let dir = fresh_dir("engine-migration", "older");
    work_then_stop(&dir);
    as_m6_left_it(&dir);
    drop(Core::start(&dir));
    let folder = the_backup_before_migrating(&dir);
    let name = folder
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    // A newer build migrated it further: this build is now the older Delego.
    released(&dir.join("delego.db"));
    Connection::open(dir.join("delego.db"))
        .expect("database")
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, '0099_future.sql', 1)",
            [known() + 1],
        )
        .expect("a newer migration");

    let (code, stderr) = core_that_stops(&dir, &[]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("newer"), "{stderr}");
    assert!(
        stderr.contains(&name),
        "names the backup to go back to: {stderr}"
    );
    assert!(stderr.contains("restore"), "{stderr}");
    assert_eq!(backup_entries(&dir).len(), 1, "no backup made");
}
