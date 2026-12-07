//! Backups through `ctl` (M7 T7.3; gate Q15's part `q15_*`): made while work goes on, checked
//! against their manifest, holding no secret, never deleted from under a backup that still
//! copies, never complete-looking when cut off, and only the newest kept.
//!
//! A development build (`dev-approvals`, `dev-fakes`, `failpoints`): runs on the scripted model,
//! the backups' test clock (`dev-backup-clock`) and failpoints that hold or cut off a backup.
#![cfg(windows)]

mod common;

use common::{Core, TestToken, appears_anywhere, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DAY_MS: i64 = 86_400_000;

/// A task that writes with the fake tool, so it waits for an approval.
fn write_task() -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: the report was sent."}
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
            "budgets": {"model_calls": 3, "tool_calls": 1, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 3},
            "model_script": [{"text": "Thought it over.", "delay_ms": delay_ms}]
        }
    })
}

fn database(file: &Path) -> Connection {
    Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("database")
}

/// Whether `run` has begun a model call: its context manifest is recorded just before.
fn in_model_call(dir: &Path, run: &str) -> bool {
    database(&dir.join("delego.db"))
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1 AND kind = 'context.manifest'",
            [run],
            |row| row.get::<_, i64>(0),
        )
        .expect("count")
        > 0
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

fn backup_now(dir: &Path, args: &[&str]) -> Value {
    let mut all = vec!["backup", "now"];
    all.extend_from_slice(args);
    ctl_ok(dir, &all)["backup"].clone()
}

fn verify(dir: &Path, folder: &Path) -> (Option<i32>, Value) {
    let (code, lines, stderr) = ctl(dir, &["backup", "verify", folder.to_str().expect("path")]);
    assert!(!lines.is_empty(), "{stderr}");
    (code, lines[0]["body"].clone())
}

fn listed(dir: &Path) -> Value {
    ctl_ok(dir, &["backup", "list"])
}

fn manifest(folder: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).expect("manifest"))
        .expect("JSON")
}

/// The folders in `parent`, by name.
fn names(parent: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(parent)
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

#[test]
fn q15_a_backup_made_with_a_run_in_its_model_call_and_an_approval_pending_holds_both() {
    let dir = fresh_dir("engine-backup", "in-flight");
    let _core = Core::start(&dir);
    let source = add_document(&dir, "notes.md", "# Q3\n\nRevenue grew 12%.\n");
    let waiting = submit(&dir, &write_task());
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let thinking = submit(&dir, &thinking_task(30_000));
    wait_until("the run did not begin its model call", || {
        in_model_call(&dir, &thinking)
    });
    let approvals = ctl_ok(&dir, &["approval", "list"]);
    let approval = approvals["approvals"][0]["approval_id"]
        .as_str()
        .expect("an approval")
        .to_string();

    let backup = backup_now(&dir, &[]);
    assert_eq!(
        (
            &backup["kind"],
            &backup["in_data_folder"],
            &backup["problems"]
        ),
        (&json!("REQUESTED"), &json!(true), &json!([])),
        "{backup}"
    );
    let folder = PathBuf::from(backup["folder"].as_str().expect("folder"));
    assert_eq!(folder.parent(), Some(dir.join("backups").as_path()));

    // The copy holds the pending approval, for the same digest, and the run in its call.
    let copy = database(&folder.join("delego.db"));
    let live = database(&dir.join("delego.db"));
    let digest = |db: &Connection| -> (Option<String>, Vec<u8>) {
        db.query_row(
            "SELECT decision, digest FROM approvals WHERE id = ?1",
            [&approval],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("approval")
    };
    let (decision, copied_digest) = digest(&copy);
    assert_eq!(decision, None, "still pending in the backup");
    assert_eq!(copied_digest, digest(&live).1);
    let status = |run: &str| -> (String, Option<String>) {
        copy.query_row(
            "SELECT status, waiting_reason FROM runs WHERE id = ?1",
            [run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("run")
    };
    assert_eq!(
        status(&waiting),
        ("WAITING".into(), Some("APPROVAL".into()))
    );
    assert_eq!(status(&thinking).0, "ACTIVE");
    let manifests: i64 = copy
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1 AND kind = 'context.manifest'",
            [&thinking],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(manifests, 1);

    // Its manifest lists every file and every stream's head as the copy has them.
    let manifest = manifest(&folder);
    assert_eq!(manifest["format"], "delego-backup/1");
    assert_eq!(manifest["kind"], "REQUESTED");
    assert_eq!(manifest["backup_id"], backup["backup_id"]);
    let paths: Vec<&str> = manifest["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["path"].as_str().expect("path"))
        .collect();
    assert!(
        paths.contains(&"delego.db") && paths.contains(&source.as_str()),
        "{paths:?}"
    );
    let version: i64 = copy
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .expect("version");
    assert_eq!(manifest["schema_version"], json!(version));
    for run in [&waiting, &thinking] {
        let (seq, hash): (i64, String) = copy
            .query_row(
                "SELECT seq, lower(hex(hash)) FROM events WHERE stream_id = ?1 ORDER BY seq DESC LIMIT 1",
                [run],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("head");
        let head = manifest["streams"]
            .as_array()
            .expect("streams")
            .iter()
            .find(|stream| stream["stream_id"] == json!(run))
            .expect("the run's stream")
            .clone();
        assert_eq!(head, json!({"stream_id": run, "seq": seq, "hash": hash}));
    }
    // Reading the copy leaves nothing beside it, and it verifies.
    drop(copy);
    let (code, verified) = verify(&dir, &folder);
    assert_eq!(code, Some(0), "{verified}");
    assert_eq!(verified["ok"], true);
    assert_eq!(verified["backup"]["backup_id"], backup["backup_id"]);
    assert_eq!(listed(&dir)["backups"][0]["problems"], json!([]));

    // The work went on: the approval is still for its run, which then finishes.
    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");
}

#[test]
fn q15_a_changed_missing_or_added_file_is_reported_by_backup_verify() {
    let dir = fresh_dir("engine-backup", "verify");
    let _core = Core::start(&dir);
    let source = add_document(
        &dir,
        "notes.md",
        "# Notes\n\nThe meeting moved to Tuesday.\n",
    );
    let backup = backup_now(&dir, &[]);
    let folder = PathBuf::from(backup["folder"].as_str().expect("folder"));
    assert_eq!(verify(&dir, &folder).0, Some(0));

    let copies = dir.join("copies");
    let changed = |name: &str, change: &dyn Fn(&Path)| -> (Option<i32>, Value) {
        let copy = copies.join(name);
        copy_folder(&folder, &copy);
        change(&copy);
        verify(&dir, &copy)
    };
    let flip = |file: PathBuf| {
        let mut bytes = std::fs::read(&file).expect("read");
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        std::fs::write(&file, bytes).expect("write");
    };
    /// What a case does to its copy of the backup.
    type Change<'a> = Box<dyn Fn(&Path) + 'a>;
    let cases: Vec<(&str, Change<'_>, Vec<String>)> = vec![
        (
            "changed",
            Box::new(|copy: &Path| flip(on_disk(copy, &source))),
            vec![format!("changed: {source}")],
        ),
        (
            "database",
            Box::new(|copy: &Path| flip(copy.join("delego.db"))),
            vec!["changed: delego.db".to_string()],
        ),
        (
            "missing",
            Box::new(|copy: &Path| std::fs::remove_file(on_disk(copy, &source)).expect("rm")),
            vec![format!("missing: {source}")],
        ),
        (
            "added",
            Box::new(|copy: &Path| std::fs::write(copy.join("extra.txt"), "x").expect("add")),
            vec!["added: extra.txt".to_string()],
        ),
        (
            "manifest",
            Box::new(|copy: &Path| std::fs::remove_file(copy.join("manifest.json")).expect("rm")),
            vec!["missing: manifest.json (not a complete backup)".to_string()],
        ),
    ];
    for (name, change, expected) in cases {
        let (code, verified) = changed(name, change.as_ref());
        assert_eq!(code, Some(1), "{name}: {verified}");
        assert_eq!(verified["ok"], false, "{name}");
        assert_eq!(verified["problems"], json!(expected), "{name}");
        assert_eq!(
            verified.get("backup"),
            None,
            "{name}: not one of Delego's own"
        );
    }

    // A backup of Delego's own whose manifest changed: found by the manifest's recorded hash,
    // and recorded, so Settings shows it.
    let path = folder.join("manifest.json");
    let mut text = std::fs::read(&path).expect("manifest");
    text.push(b'\n');
    std::fs::write(&path, text).expect("write");
    let (code, verified) = verify(&dir, &folder);
    assert_eq!(code, Some(1));
    assert_eq!(verified["problems"], json!(["changed: manifest.json"]));
    assert_eq!(
        listed(&dir)["backups"][0]["problems"],
        json!(["changed: manifest.json"])
    );
}

/// An account added through ctl (M4 T4.2), under a name unique to this test process; its id
/// and its token's name.
fn test_account(dir: &Path) -> (String, String) {
    let (_, lines, _) = ctl(dir, &["account", "list"]);
    let connector = lines[0]["body"]["connectors"][0]["connector"]
        .as_str()
        .expect("a connector")
        .to_string();
    let name = format!("backup-secret-{}", std::process::id());
    let added = ctl_ok(
        dir,
        &[
            "account",
            "add",
            &name,
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let account = &added["account"];
    (
        account["account_id"].as_str().expect("id").to_string(),
        account["credential_ref"]
            .as_str()
            .expect("token name")
            .to_string(),
    )
}

#[test]
fn q15_a_backup_holds_no_secret() {
    let dir = fresh_dir("engine-backup", "secret");
    let outside = fresh_dir("engine-backup", "secret-outside");
    let secret = format!("backup-secret-{}-do-not-store", std::process::id());
    let core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Notes\n\nNothing secret here.\n");
    let (account, name) = test_account(&dir);
    let token = TestToken::store(&name, &secret);
    // The token is used: the dispatcher resolves it before the call.
    let mut task = write_task();
    task["config"]["connections"] = json!({"fake.write_idempotent": {"connection_id": account}});
    let run = submit(&dir, &task);
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let approval = ctl_ok(&dir, &["approval", "list"])["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl_ok(&dir, &["approval", "decide", &approval, "approve"]);
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");

    let inside = backup_now(&dir, &[]);
    let chosen = backup_now(&dir, &["--to", outside.to_str().expect("path")]);
    assert_eq!(chosen["in_data_folder"], false);
    drop(core);
    drop(token);
    for backup in [&inside, &chosen] {
        let folder = PathBuf::from(backup["folder"].as_str().expect("folder"));
        assert!(folder.join("manifest.json").exists());
        assert_eq!(appears_anywhere(&folder, &secret), Vec::<String>::new());
    }
}

struct TestClock;
impl delego_domain::Clock for TestClock {
    fn now(&self) -> delego_domain::Timestamp {
        delego_domain::Timestamp::from_unix_millis(1)
    }
}

#[test]
fn q15_reconciliation_does_not_delete_a_file_a_running_backup_still_copies() {
    let dir = fresh_dir("engine-backup", "held");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    std::fs::write(points.join("backup.copying.wait"), "").expect("hold");
    let core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "backup.copying=wait"),
            ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
        ],
    );
    let source = add_document(&dir, "notes.md", "# Notes\n\nKeep this.\n");
    let file = on_disk(&dir, &source);

    // The backup copies the database, then waits before the content.
    let making = {
        let dir = dir.clone();
        std::thread::spawn(move || ctl(&dir, &["backup", "now"]))
    };
    wait_until("the backup did not reach its copy", || {
        points.join("backup.copying.reached").exists()
    });
    // Meanwhile the live database stops referring to the file (as a removal or retention
    // would), so start-up reconciliation would delete it as an orphan.
    let live = Connection::open(dir.join("delego.db")).expect("database");
    live.busy_timeout(Duration::from_secs(5)).expect("timeout");
    live.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM passages; DELETE FROM sources;")
        .expect("the source no longer referred to");
    drop(live);
    let reconciling = {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let database =
                delego_storage::Database::open(&dir.join("delego.db"), &TestClock).expect("db");
            delego_artifacts::store::reconcile(
                &delego_artifacts::store::ContentStore::new(&dir),
                &database,
            )
            .expect("reconcile")
        })
    };
    std::thread::sleep(Duration::from_millis(700));
    assert!(file.exists(), "deleted while the backup still copies it");
    assert!(!reconciling.is_finished(), "reconciliation did not wait");

    std::fs::remove_file(points.join("backup.copying.wait")).expect("let it go");
    let (code, lines, stderr) = making.join().expect("ctl");
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let folder = PathBuf::from(
        lines[0]["body"]["backup"]["folder"]
            .as_str()
            .expect("folder"),
    );
    assert!(
        on_disk(&folder, &source).exists(),
        "the backup holds the file"
    );
    assert_eq!(verify(&dir, &folder).1["ok"], true);
    let found = reconciling.join().expect("thread");
    assert_eq!(found.orphans_removed, 1);
    assert!(!file.exists(), "removed once the backup ended");
    drop(core);
}

#[test]
fn q15_a_backup_cut_off_before_its_manifest_leaves_no_complete_looking_folder() {
    let dir = fresh_dir("engine-backup", "cut-off");
    let outside = fresh_dir("engine-backup", "cut-off-outside");
    let cut_off = [("DELEGO_FAILPOINTS", "backup.before_manifest=abort")];
    {
        let mut core = Core::start_with_env(&dir, &cut_off);
        add_document(&dir, "notes.md", "# Notes\n\nCut off.\n");
        let (code, _, _) = ctl(&dir, &["backup", "now"]);
        assert_ne!(code, Some(0));
        core.child.wait().expect("Core stopped");
    }
    {
        let mut core = Core::start_with_env(&dir, &cut_off);
        let (code, _, _) = ctl(
            &dir,
            &["backup", "now", "--to", outside.to_str().expect("path")],
        );
        assert_ne!(code, Some(0));
        core.child.wait().expect("Core stopped");
    }
    for parent in [dir.join("backups"), outside.clone()] {
        let found = names(&parent);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(".partial-delego-backup-"), "{found:?}");
        assert!(!parent.join(&found[0]).join("manifest.json").exists());
    }

    let _core = Core::start(&dir);
    assert_eq!(listed(&dir)["backups"], json!([]), "no backup was recorded");
    let partial = outside.join(&names(&outside)[0]);
    let (code, verified) = verify(&dir, &partial);
    assert_eq!(code, Some(1));
    assert_eq!(
        verified["problems"],
        json!(["missing: manifest.json (not a complete backup)"])
    );
    // The next backup removes what the cut-off one left in the data folder, and verifies.
    let backup = backup_now(&dir, &[]);
    let found = names(&dir.join("backups"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("delego-backup-"), "{found:?}");
    assert_eq!(backup["problems"], json!([]));
}

fn set_backup_clock(dir: &Path, ms: i64) {
    std::fs::write(dir.join("dev-backup-clock"), ms.to_string()).expect("clock");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64
}

#[test]
fn q15_a_daily_backup_is_made_when_the_newest_is_a_day_old_and_only_seven_are_kept() {
    let dir = fresh_dir("engine-backup", "daily");
    let _core = Core::start(&dir);
    add_document(&dir, "notes.md", "# Notes\n\nEvery day.\n");
    // Before a day has passed since the workspace was made: none.
    let start = now_ms();
    set_backup_clock(&dir, start + DAY_MS / 2);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(listed(&dir)["backups"], json!([]));

    let mut made = Vec::new();
    for day in 1..=9 {
        let at = start + day * (DAY_MS + 60_000);
        set_backup_clock(&dir, at);
        wait_until("the daily backup was not made", || {
            listed(&dir)["backups"][0]["made_at_ms"] == json!(at)
        });
        let newest = listed(&dir)["backups"][0].clone();
        assert_eq!(newest["kind"], "DAILY");
        made.push(newest);
        if day == 4 {
            // A requested backup counts with the automatic ones, but does not put off the daily.
            let requested = backup_now(&dir, &[]);
            assert_eq!(requested["kind"], "REQUESTED");
            made.push(requested);
        }
        // Not due again within the day.
        set_backup_clock(&dir, at + DAY_MS / 2);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(listed(&dir)["backups"][0]["made_at_ms"], json!(at));
    }
    let kept: Vec<Value> = listed(&dir)["backups"]
        .as_array()
        .expect("backups")
        .iter()
        .map(|backup| backup["backup_id"].clone())
        .collect();
    let newest: Vec<Value> = made
        .iter()
        .rev()
        .take(7)
        .map(|backup| backup["backup_id"].clone())
        .collect();
    assert_eq!(kept, newest);
    let on_disk = names(&dir.join("backups"));
    assert_eq!(on_disk.len(), 7, "{on_disk:?}");
    for removed in &made[..made.len() - 7] {
        assert!(!Path::new(removed["folder"].as_str().expect("folder")).exists());
    }
}
