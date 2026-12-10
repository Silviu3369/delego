//! Diagnostics through `ctl` (M7 T7.11): what Settings → Engine shows and "Save diagnostics…"
//! writes. The diagnostics hold facts and error kinds, never a credential, a document's text, a
//! model's answer, a raw log line or a folder's path; "Check the database" reports a database
//! corrupted on purpose.
//!
//! A development build (`dev-approvals`, `dev-fakes`): the scripted model and the fake tools.
#![cfg(windows)]

mod common;

use common::{Core, TestToken, appears_anywhere, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_observability::daily;
use delego_storage::rusqlite::Connection;
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn budgets() -> Value {
    json!({"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2})
}

/// A task that writes outside the computer through `account`, with its token, once approved.
fn sending_task(account: &str) -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "connections": {"fake.write_idempotent": {"connection_id": account}},
            "model_script": [
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: the report was sent."}
            ]
        }
    })
}

/// A task whose model answers once, with `answer`.
fn answering_task(answer: &str) -> Value {
    json!({
        "goal": "Think it over",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": [{"text": answer}]
        }
    })
}

/// An account added through ctl (M4 T4.2), under a name unique to this test process: its id and
/// its token's name.
fn test_account(dir: &Path) -> (String, String) {
    let (_, lines, _) = ctl(dir, &["account", "list"]);
    let connector = lines[0]["body"]["connectors"][0]["connector"]
        .as_str()
        .expect("a connector")
        .to_string();
    let name = format!("diagnostics-{}", std::process::id());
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

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("ms")
}

/// Appends `lines` to today's log of `role`, as the logging writes them (one JSON object a line).
fn append_log(dir: &Path, role: &str, lines: &[Value]) {
    let path = dir
        .join("logs")
        .join(daily::file_name(role, daily::day_of(now_ms())));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("log file");
    for line in lines {
        writeln!(file, "{line}").expect("log line");
    }
}

/// A log line as `tracing_subscriber`'s JSON format writes it.
fn log_line(level: &str, target: &str, fields: Value) -> Value {
    let at = jiff::Timestamp::now().to_string();
    json!({"timestamp": at, "level": level, "fields": fields, "target": target})
}

/// `ctl diagnostics`: its answer's body.
fn diagnostics(dir: &Path, args: &[&str]) -> Value {
    let mut all = vec!["diagnostics"];
    all.extend_from_slice(args);
    let (code, lines, stderr) = ctl(dir, &all);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "diagnostics.state", "{lines:?}");
    lines[0]["body"].clone()
}

/// The error kind counted for `source` and `message`, if any.
fn kind<'a>(state: &'a Value, source: &str, message: Option<&str>) -> Option<&'a Value> {
    state["logs"]["errors"]
        .as_array()
        .expect("errors")
        .iter()
        .find(|kind| kind["source"] == source && kind["message"].as_str() == message)
}

#[test]
fn t711_the_diagnostics_hold_no_credential_document_model_answer_or_path() {
    let dir = fresh_dir("engine-diagnostics", "nothing-secret");
    let pid = std::process::id();
    let token_text = format!("diagnostics-token-{pid}-do-not-show");
    let document_text = format!("diagnostics-document-{pid}-merger-terms");
    let answer_text = format!("diagnostics-answer-{pid}-the-margin-is-41");
    let core = Core::start(&dir);

    // A confidential document.
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    let file = input.join("terms.md");
    std::fs::write(&file, format!("# Terms\n\n{document_text}\n")).expect("document");
    ctl_ok(
        &dir,
        &[
            "document",
            "add",
            file.to_str().expect("path"),
            "--class",
            "CONFIDENTIAL",
        ],
    );
    std::fs::remove_dir_all(&input).expect("the document's own copy");

    // A test credential, used by a run: the dispatcher reads it before its call.
    let (account, name) = test_account(&dir);
    let token = TestToken::store(&name, &token_text);
    let sending = submit(&dir, &sending_task(&account));
    wait_for_run(&dir, &sending, |body| body["waiting_reason"] == "APPROVAL");
    let approval = ctl_ok(&dir, &["approval", "list"])["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl_ok(&dir, &["approval", "decide", &approval, "approve"]);
    wait_for_run(&dir, &sending, |body| body["status"] == "SUCCEEDED");

    // A model's answer.
    let answering = submit(&dir, &answering_task(&answer_text));
    wait_for_run(&dir, &answering, |body| body["status"] == "SUCCEEDED");
    assert!(
        !appears_anywhere(&dir, &document_text).is_empty()
            && !appears_anywhere(&dir, &answer_text).is_empty(),
        "the data folder holds the document and the answer, so their absence below means something"
    );

    // Log lines that carry what must not be shown: in a field of one of Delego's own messages,
    // in another library's message, and in a message Delego never writes.
    append_log(
        &dir,
        "worker",
        &[
            log_line(
                "WARN",
                "delego_engine::worker",
                json!({"message": "run not driven", "error": answer_text}),
            ),
            log_line(
                "WARN",
                "delego_engine::worker",
                json!({"message": "run not driven", "error": token_text}),
            ),
            log_line(
                "ERROR",
                "hyper_util::client",
                json!({"message": format!("connection closed: {document_text}")}),
            ),
            log_line(
                "ERROR",
                "delego_engine::core",
                json!({"message": format!("unexpected {token_text}")}),
            ),
            log_line(
                "INFO",
                "delego_engine::core",
                json!({"message": "worker started"}),
            ),
        ],
    );

    let saved = dir.with_file_name(format!("diagnostics-{pid}.json"));
    let _ = std::fs::remove_file(&saved);
    let state = diagnostics(&dir, &["--to", saved.to_str().expect("path")]);
    drop(core);
    drop(token);

    // The file holds the facts...
    let file: Value = serde_json::from_slice(&std::fs::read(&saved).expect("the diagnostics file"))
        .expect("JSON");
    assert_eq!(file["format"], "delego-diagnostics/1");
    assert_eq!(file["diagnostics"], state);
    assert_eq!(state["core"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(state["core"]["started_at_ms"].as_i64().expect("since") > 0);
    assert_eq!(state["worker"]["connected"], true, "{state}");
    assert_eq!(state["worker"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(
        state["database"]["schema_version"]
            .as_u64()
            .expect("schema")
            > 30
    );
    assert!(state["database"]["bytes"].as_u64().expect("size") > 0);
    assert_eq!(state["content_store"]["damaged"], json!([]));
    assert!(state["logs"]["files"].as_u64().expect("files") >= 2);
    // ...and error kinds with their counts, never what a line carried.
    let driven = kind(&state, "delego", Some("run not driven")).expect("run not driven");
    assert_eq!(driven["count"], 2, "{state}");
    assert_eq!(driven["role"], "worker");
    assert_eq!(driven["level"], "WARN");
    let library = kind(&state, "hyper_util", None).expect("another library's error");
    assert_eq!(library["count"], 1);
    let unknown = kind(&state, "delego", None).expect("a message Delego never writes");
    assert_eq!(unknown["count"], 1);
    assert!(
        kind(&state, "delego", Some("worker started")).is_none(),
        "information is not an error"
    );

    // None of them, and no folder's path.
    let only = dir.with_file_name(format!("diagnostics-only-{pid}"));
    let _ = std::fs::remove_dir_all(&only);
    std::fs::create_dir_all(&only).expect("folder");
    std::fs::copy(&saved, only.join("diagnostics.json")).expect("copy");
    for needle in [
        token_text.as_str(),
        document_text.as_str(),
        answer_text.as_str(),
        dir.to_str().expect("path"),
        &dir.to_str().expect("path").replace('\\', "\\\\"),
        &name,
    ] {
        assert_eq!(
            appears_anywhere(&only, needle),
            Vec::<String>::new(),
            "{needle}"
        );
    }
    let text = std::fs::read_to_string(&saved).expect("text");
    assert!(
        !text.contains("users\\\\") && !text.contains("Users\\\\"),
        "{text}"
    );
}

/// The content store's files whose bytes are missing or changed, as reconciliation found them
/// when Core started, by kind and the start of their SHA-256.
#[test]
fn t711_the_diagnostics_name_a_stored_file_missing_since_core_started() {
    let dir = fresh_dir("engine-diagnostics", "damaged");
    let core = Core::start(&dir);
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    let file = input.join("notes.md");
    std::fs::write(&file, "# Notes\n\nNothing secret.\n").expect("document");
    ctl_ok(&dir, &["document", "add", file.to_str().expect("path")]);
    assert_eq!(
        diagnostics(&dir, &[])["content_store"]["damaged"],
        json!([])
    );
    drop(core);

    let sha256: String = Connection::open(dir.join("delego.db"))
        .expect("database")
        .query_row(
            "SELECT lower(hex(sha256)) FROM sources ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("source");
    std::fs::remove_file(dir.join("sources").join(&sha256[..2]).join(&sha256))
        .expect("the stored bytes");
    let _core = Core::start(&dir);
    let state = diagnostics(&dir, &[]);
    assert_eq!(
        state["content_store"]["damaged"],
        json!([{"kind": "sources", "sha256_start": sha256[..12]}]),
        "{state}"
    );
}

/// `ctl database check`: `PRAGMA integrity_check`, on request; exit 0 when it finds nothing,
/// 1 when it finds a problem.
fn check(dir: &Path, code: i32) -> Value {
    let (exit, lines, stderr) = ctl(dir, &["database", "check"]);
    assert_eq!(exit, Some(code), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "database.checked", "{lines:?}");
    lines[0]["body"].clone()
}

#[test]
fn t711_check_the_database_reports_a_database_corrupted_on_purpose() {
    let dir = fresh_dir("engine-diagnostics", "corrupted");
    let core = Core::start(&dir);
    ctl_ok(&dir, &["backup", "now"]);
    ctl_ok(&dir, &["backup", "now"]);
    let sound = check(&dir, 0);
    assert_eq!(
        (sound["ok"].clone(), sound["problems"].clone()),
        (json!(true), json!([]))
    );
    assert_eq!(diagnostics(&dir, &[])["database"]["last_check"], sound);
    drop(core);

    // The backups' index no longer matches its table: its definition names another column, and
    // its entries are still the times.
    let database = Connection::open(dir.join("delego.db")).expect("database");
    database
        .pragma_update(None, "writable_schema", true)
        .expect("writable schema");
    let changed = database
        .execute(
            "UPDATE sqlite_schema SET sql = 'CREATE INDEX backups_by_time ON backups (kind)'
             WHERE name = 'backups_by_time'",
            [],
        )
        .expect("the index's definition");
    assert_eq!(changed, 1);
    drop(database);

    let _core = Core::start(&dir);
    let corrupted = check(&dir, 1);
    assert_eq!(corrupted["ok"], false, "{corrupted}");
    let problems = corrupted["problems"].as_array().expect("problems");
    assert!(
        !problems.is_empty()
            && problems.iter().all(|problem| problem
                .as_str()
                .is_some_and(|text| text.contains("backups_by_time"))),
        "{corrupted}"
    );
    assert_eq!(diagnostics(&dir, &[])["database"]["last_check"], corrupted);
}

/// The worker's process, by its command line naming `dir`: stopped as a crash would stop it.
fn kill_worker(dir: &Path) {
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process -Filter \"Name='delego-engine.exe'\" | \
             Where-Object { $_.CommandLine -and $_.CommandLine.Contains('--role worker') -and \
             $_.CommandLine.Contains($env:DELEGO_TEST_DIR) } | \
             ForEach-Object { Stop-Process -Id $_.ProcessId -Force; $_.ProcessId }",
        ])
        .env("DELEGO_TEST_DIR", dir)
        .output()
        .expect("powershell runs");
    let stopped = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stopped.lines().count(), 1, "one worker stopped: {stopped}");
}

/// The diagnostics' worker once `wanted` holds of it, within 60 s.
fn worker_once(dir: &Path, wanted: impl Fn(&Value) -> bool) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let worker = diagnostics(dir, &[])["worker"].clone();
        if wanted(&worker) {
            return worker;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the worker never became as wanted: {worker}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn t711_a_worker_that_stopped_is_started_again_and_the_diagnostics_say_since_when() {
    let dir = fresh_dir("diagnostics", "worker");
    let _core = Core::start(&dir);
    let first = worker_once(&dir, |worker| worker["connected"] == true);
    assert_eq!(first["starts"], 1, "{first}");
    assert_eq!(first["version"], env!("CARGO_PKG_VERSION"));

    kill_worker(&dir);
    let again = worker_once(&dir, |worker| {
        worker["starts"] == 2 && worker["connected"] == true
    });
    assert!(
        again["since_ms"].as_i64() > first["since_ms"].as_i64(),
        "{first} {again}"
    );
    assert_eq!(again["version"], env!("CARGO_PKG_VERSION"));
}
