//! Restore through `delego-engine --role restore` (M7 T7.4; gate Q15's part `q15_*`): only into
//! a data folder that holds no database, only from a backup that verifies, never while a Core
//! holds the folder; afterwards Core starts as after a crash, the pending approval and the run in
//! its model call go on, every stream verifies with the manifest's head, and provider state that
//! cannot be opened on this computer is left behind in a new model segment.
//!
//! A development build (`dev-approvals`, `dev-fakes`, `failpoints`): runs on the scripted model;
//! the worker's sealer stands in for another computer's when `dev-sealer` is in the data folder;
//! a failpoint holds a restore half done.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, dir_args, engine, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

fn budgets() -> Value {
    json!({"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2})
}

/// A task that writes with the fake tool, so it waits for an approval; then `then`.
fn write_task(write_turn: Value, then: &[Value]) -> Value {
    let mut script = vec![write_turn];
    script.extend_from_slice(then);
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": script
        }
    })
}

fn write_turn() -> Value {
    json!({"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]})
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

fn database(file: &Path) -> Connection {
    Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("database")
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Adds a document, so the backup has content to copy; its source's path in a backup.
fn add_document(dir: &Path, name: &str, text: &str) -> String {
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    let file = input.join(name);
    std::fs::write(&file, text).expect("document");
    ctl_ok(dir, &["document", "add", file.to_str().expect("path")]);
    let sha256: String = database(&dir.join("delego.db"))
        .query_row(
            "SELECT lower(hex(sha256)) FROM sources ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("source");
    format!("sources/{}/{sha256}", &sha256[..2])
}

/// Makes a backup in the data folder; its folder.
fn backup_now(dir: &Path) -> (Value, PathBuf) {
    let backup = ctl_ok(dir, &["backup", "now"])["backup"].clone();
    assert_eq!(backup["problems"], json!([]), "{backup}");
    let folder = PathBuf::from(backup["folder"].as_str().expect("folder"));
    (backup, folder)
}

fn manifest(folder: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).expect("manifest"))
        .expect("JSON")
}

/// `delego-engine --role restore` into `into` from `from`: the exit code, stdout and stderr.
fn restore_with_env(
    into: &Path,
    from: &Path,
    env: &[(&str, &str)],
) -> (Option<i32>, String, String) {
    let mut command = engine();
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command
        .args(["--role", "restore"])
        .args(dir_args(into))
        .arg("--from")
        .arg(from)
        .output()
        .expect("restore runs");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn restore(into: &Path, from: &Path) -> (Option<i32>, String, String) {
    restore_with_env(into, from, &[])
}

/// What a restore that worked printed: one JSON line.
fn restored(into: &Path, from: &Path) -> Value {
    let (code, stdout, stderr) = restore(into, from);
    assert_eq!(code, Some(0), "{stderr} {stdout}");
    let line = stdout.lines().next().expect("one line");
    serde_json::from_str(line).expect("JSON")
}

/// The entries of `dir`, by name.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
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

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folder");
    for entry in std::fs::read_dir(from).expect("folder").flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copy");
        }
    }
}

fn on_disk(folder: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(folder.to_path_buf(), |at, part| at.join(part))
}

fn flip_last_byte(file: &Path) {
    let mut bytes = std::fs::read(file).expect("read");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    std::fs::write(file, bytes).expect("write");
}

fn sha256_of(file: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(file).expect("read")).to_vec()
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

/// The only approval pending in `dir`.
fn pending_approval(dir: &Path) -> String {
    let approvals = ctl_ok(dir, &["approval", "list"]);
    let list = approvals["approvals"].as_array().expect("approvals");
    assert_eq!(list.len(), 1, "{approvals}");
    list[0]["approval_id"].as_str().expect("id").to_string()
}

fn approve(dir: &Path, approval: &str) {
    let (code, lines, stderr) = ctl(dir, &["approval", "decide", approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
}

fn digest_of(dir: &Path, approval: &str) -> (Option<String>, Vec<u8>) {
    database(&dir.join("delego.db"))
        .query_row(
            "SELECT decision, digest FROM approvals WHERE id = ?1",
            [approval],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("approval")
}

/// The payloads of the events of `kind` in `stream`, oldest first.
fn events_of(dir: &Path, stream: &str, kind: &str) -> Vec<Value> {
    let db = database(&dir.join("delego.db"));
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

fn workspace_of(dir: &Path) -> String {
    database(&dir.join("delego.db"))
        .query_row("SELECT id FROM workspaces LIMIT 1", [], |row| row.get(0))
        .expect("workspace")
}

#[test]
fn q15_a_restore_into_a_folder_that_holds_a_database_is_refused() {
    let dir = fresh_dir("engine-restore", "occupied");
    let core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let (_, folder) = backup_now(&dir);
    drop(core);

    // Into its own data folder: the database there is never overwritten.
    let before = sha256_of(&dir.join("delego.db"));
    let (code, stdout, stderr) = restore(&dir, &folder);
    assert_eq!(code, Some(1), "{stdout}");
    assert!(stderr.contains("already holds a database"), "{stderr}");
    assert_eq!(sha256_of(&dir.join("delego.db")), before);

    // Into a folder whose database is only begun: the same.
    for leftover in ["delego.db", "delego.db-wal", "delego.db-journal"] {
        let other = fresh_dir("engine-restore", &format!("occupied-{leftover}"));
        std::fs::write(other.join(leftover), b"not empty").expect("file");
        let (code, _, stderr) = restore(&other, &folder);
        assert_eq!(code, Some(1), "{leftover}: {stderr}");
        assert!(stderr.contains("already holds a database"), "{stderr}");
        assert_eq!(
            std::fs::read(other.join(leftover)).expect("kept"),
            b"not empty"
        );
        assert!(
            !other.join("sources").exists(),
            "{leftover}: nothing copied"
        );
    }
}

#[test]
fn q15_a_backup_with_one_changed_byte_is_refused_before_anything_is_copied() {
    let dir = fresh_dir("engine-restore", "changed");
    let core = Core::start(&dir);
    let source = add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let (_, folder) = backup_now(&dir);
    drop(core);

    let cases: [(&str, &str); 3] = [
        ("source", source.as_str()),
        ("database", "delego.db"),
        ("manifest", "manifest.json"),
    ];
    for (name, path) in cases {
        let copy = dir.join("copies").join(name);
        copy_folder(&folder, &copy);
        flip_last_byte(&on_disk(&copy, path));
        let into = fresh_dir("engine-restore", &format!("changed-{name}"));
        let (code, stdout, stderr) = restore(&into, &copy);
        assert_eq!(code, Some(1), "{name}: {stdout}");
        assert!(stderr.contains("does not verify"), "{name}: {stderr}");
        // Nothing was copied: no database, no content, no half-written file.
        for entry in names(&into) {
            assert!(
                ["logs", "run"].contains(&entry.as_str()),
                "{name}: {entry} was left in the folder"
            );
        }
    }
    // A manifest that names a file of another folder never reaches a copy.
    let copy = dir.join("copies").join("escape");
    copy_folder(&folder, &copy);
    let mut listed = manifest(&copy);
    listed["files"][0]["path"] = json!("../outside.txt");
    std::fs::write(copy.join("manifest.json"), listed.to_string()).expect("manifest");
    let into = fresh_dir("engine-restore", "changed-escape");
    let (code, _, stderr) = restore(&into, &copy);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(!into.join("delego.db").exists());
}

#[test]
fn q15_after_a_restore_the_pending_approval_and_the_run_in_its_model_call_go_on() {
    let dir = fresh_dir("engine-restore", "from");
    let core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let waiting = submit(
        &dir,
        &write_task(write_turn(), &[json!({"text": "Done: sent."})]),
    );
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let thinking = submit(&dir, &thinking_task(4_000));
    wait_until("the run did not begin its model call", || {
        !events_of(&dir, &thinking, "context.manifest").is_empty()
    });
    let approval = pending_approval(&dir);
    // An earlier backup, so the restored database lists one made in the other folder.
    backup_now(&dir);
    let (backup, folder) = backup_now(&dir);
    drop(core);
    let (_, digest) = digest_of(&dir, &approval);

    let into = fresh_dir("engine-restore", "into");
    let done = restored(&into, &folder);
    assert_eq!(done["backup_id"], backup["backup_id"], "{done}");
    // Every file the backup holds was copied, except its manifest.
    assert_eq!(
        done["files"].as_u64(),
        backup["files"].as_u64().map(|files| files - 1),
        "{done} {backup}"
    );

    // Core starts on the restored folder as after a crash.
    let _core = Core::start(&into);
    assert_eq!(pending_approval(&into), approval, "the same approval");
    assert_eq!(
        digest_of(&into, &approval),
        (None, digest),
        "for its exact digest"
    );
    // The run that was in its model call makes it again and finishes on the scripted model.
    let shown = wait_for_run(&into, &thinking, |body| body["status"] == "SUCCEEDED");
    assert_eq!(shown["status"], "SUCCEEDED");
    approve(&into, &approval);
    wait_for_run(&into, &waiting, |body| body["status"] == "SUCCEEDED");
    let written: Vec<_> = effects(&into)
        .into_iter()
        .filter(|(tool, _)| tool == "fake.write_idempotent")
        .collect();
    assert_eq!(written.len(), 1, "one effect: {written:?}");

    // Core recorded the restore in the workspace's stream, once.
    let recorded = events_of(&into, &workspace_of(&into), "workspace.restored");
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert_eq!(recorded[0]["backup_id"], backup["backup_id"]);
    assert!(!into.join("restored.json").exists(), "handed over to Core");
    // The backups made where the database came from are not this folder's.
    let listing = ctl_ok(&into, &["backup", "list"]);
    for listed in listing["backups"].as_array().expect("backups") {
        assert_eq!(listed["in_data_folder"], false, "{listed}");
    }
}

#[test]
fn q15_after_a_restore_every_stream_verifies_and_its_head_is_the_manifests() {
    let dir = fresh_dir("engine-restore", "streams-from");
    let core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let finished = submit(&dir, &thinking_task(0));
    wait_for_run(&dir, &finished, |body| body["status"] == "SUCCEEDED");
    let waiting = submit(&dir, &write_task(write_turn(), &[json!({"text": "Done."})]));
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let (_, folder) = backup_now(&dir);
    drop(core);
    let heads = manifest(&folder)["streams"].clone();
    let heads = heads.as_array().expect("streams");
    assert!(heads.len() >= 3, "two runs and the workspace: {heads:?}");

    let into = fresh_dir("engine-restore", "streams-into");
    let done = restored(&into, &folder);
    assert_eq!(done["streams"], json!(heads.len()), "{done}");

    let check_heads = |dir: &Path| {
        let db = database(&dir.join("delego.db"));
        for head in heads {
            let stream = head["stream_id"].as_str().expect("stream");
            let hash: String = db
                .query_row(
                    "SELECT lower(hex(hash)) FROM events WHERE stream_id = ?1 AND seq = ?2",
                    delego_storage::rusqlite::params![stream, head["seq"].as_i64()],
                    |row| row.get(0),
                )
                .expect("the manifest's head is in the stream");
            assert_eq!(json!(hash), head["hash"], "{stream}");
        }
    };
    // Before Core starts, the head of every stream is the manifest's.
    check_heads(&into);
    let db = database(&into.join("delego.db"));
    for head in heads {
        let stream = head["stream_id"].as_str().expect("stream");
        let last: i64 = db
            .query_row(
                "SELECT MAX(seq) FROM events WHERE stream_id = ?1",
                [stream],
                |row| row.get(0),
            )
            .expect("seq");
        assert_eq!(json!(last), head["seq"], "{stream}");
    }
    drop(db);

    // After Core started and the work went on, every run's chain verifies and still holds the
    // manifest's head.
    let _core = Core::start(&into);
    approve(&into, &pending_approval(&into));
    wait_for_run(&into, &waiting, |body| body["status"] == "SUCCEEDED");
    for run in [&finished, &waiting] {
        let verified = ctl_ok(&into, &["events", "verify", run]);
        assert_eq!(verified["broken"], Value::Null, "{run}: {verified}");
    }
    check_heads(&into);
}

#[test]
fn q15_a_run_whose_provider_state_does_not_open_after_a_restore_continues_in_a_new_segment() {
    // Without a restore, provider state is sent back as it came: the scripted model checks it.
    let control = fresh_dir("engine-restore", "segment-control");
    {
        let _core = Core::start(&control);
        let opaque = json!([{"signature": "sig-1"}]);
        let mut first = write_turn();
        first["opaque"] = opaque.clone();
        let run = submit(
            &control,
            &write_task(first, &[json!({"text": "Done.", "expects_opaque": opaque})]),
        );
        wait_for_run(&control, &run, |body| body["waiting_reason"] == "APPROVAL");
        approve(&control, &pending_approval(&control));
        wait_for_run(&control, &run, |body| body["status"] == "SUCCEEDED");
    }

    // The state of the first call is sealed here; then the data moves to "another computer".
    let dir = fresh_dir("engine-restore", "segment-from");
    let core = Core::start(&dir);
    let mut first = write_turn();
    first["opaque"] = json!([{"signature": "sig-1"}]);
    let run = submit(
        &dir,
        &write_task(
            first,
            &[
                // The new segment: nothing of the first call's state reaches the model.
                json!({
                    "tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}],
                    "opaque": [{"signature": "sig-2"}],
                    "expects_opaque": []
                }),
                // Its own state is sealed on this computer and sent back as it came.
                json!({"text": "Done.", "expects_opaque": [{"signature": "sig-2"}]}),
            ],
        ),
    );
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (_, folder) = backup_now(&dir);
    drop(core);

    let into = fresh_dir("engine-restore", "segment-into");
    restored(&into, &folder);
    std::fs::write(into.join("dev-sealer"), "another computer").expect("dev sealer");
    let _core = Core::start(&into);
    approve(&into, &pending_approval(&into));
    let shown = wait_for_run(&into, &run, |body| {
        ["SUCCEEDED", "FAILED"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(shown["status"], "SUCCEEDED", "{shown}");

    let segments = events_of(&into, &run, "model.segment_started");
    assert_eq!(segments.len(), 1, "{segments:?}");
    assert_eq!(segments[0]["from_model_step"], 2, "{}", segments[0]);
    assert!(
        segments[0]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("cannot be opened on this computer")),
        "{}",
        segments[0]
    );
    let verified = ctl_ok(&into, &["events", "verify", &run]);
    assert_eq!(verified["broken"], Value::Null);
}

#[test]
fn q15_core_does_not_start_on_a_folder_a_restore_still_copies() {
    let dir = fresh_dir("engine-restore", "held-from");
    let core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let (_, folder) = backup_now(&dir);
    drop(core);

    let into = fresh_dir("engine-restore", "held-into");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    std::fs::write(points.join("restore.copying.wait"), "").expect("hold");
    let mut held = engine();
    let held = held
        .env("DELEGO_FAILPOINTS", "restore.copying=wait")
        .env("DELEGO_FAILPOINTS_STATE", &points)
        .args(["--role", "restore"])
        .args(dir_args(&into))
        .arg("--from")
        .arg(&folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("restore starts");
    wait_until("the restore did not reach its copy", || {
        points.join("restore.copying.reached").exists()
    });

    // A Core started now stops at once: the restore holds the folder's pipe.
    let output = engine()
        .args(["--role", "core"])
        .args(dir_args(&into))
        .output()
        .expect("core runs");
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(!into.join("delego.db").exists(), "Core opened nothing");

    std::fs::remove_file(points.join("restore.copying.wait")).expect("let it go");
    let output = held.wait_with_output().expect("restore ends");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let _core = Core::start(&into);
    ctl_ok(&into, &["document", "list"]);
}

/// ADR-036 (14): a source and its documents are in a backup and come back with it as they were:
/// the source and its last state, each sync and what it did, each version with its content and
/// passages, and the removed mark. Core starts on both folders and leaves them so.
#[test]
fn q27_a_source_and_its_documents_are_backed_up_and_restored() {
    let dir = fresh_dir("engine-restore", "sources-from");
    drop(Core::start(&dir));
    common::synced::a_source_that_synced(&dir, delego_domain::Timestamp::from_unix_millis(1));
    let before = common::synced::all_of_the_sources(&dir);
    // Core's start removes content no row names: every synced version's stays.
    let core = Core::start(&dir);
    let (_, folder) = backup_now(&dir);
    drop(core);
    assert_eq!(common::synced::all_of_the_sources(&dir), before);

    let into = fresh_dir("engine-restore", "sources-into");
    restored(&into, &folder);
    assert_eq!(common::synced::all_of_the_sources(&into), before);
    let core = Core::start(&into);
    let workspace = workspace_of(&into);
    let verified = ctl_ok(&into, &["events", "verify", &workspace]);
    assert_eq!(verified["broken"], Value::Null, "{verified}");
    drop(core);
    assert_eq!(common::synced::all_of_the_sources(&into), before);
}
