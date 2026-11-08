//! The T1.8 happy path (read → write with approval → done) driven entirely through `ctl`, with
//! real processes: Core, its supervised worker and `ctl`. Development build only
//! (`dev-approvals`, `dev-fakes`; see `[[test]]` in Cargo.toml).
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use serde_json::{Value, json};

fn effects(dir: &std::path::Path, tool: &str) -> usize {
    std::fs::read_to_string(dir.join("dev-effects.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.split('\t').next() == Some(tool))
        .count()
}

fn task(script: Value, acceptance: Value) -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": acceptance,
        "config": {
            "system": ["You are a careful assistant."],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": script
        }
    })
}

fn happy_script() -> Value {
    json!([
        {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}]},
        {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
        {"text": "Done: the report was sent."}
    ])
}

#[test]
fn the_happy_path_runs_entirely_through_ctl() {
    let dir = fresh_dir("engine-e2e", "happy");
    let _core = Core::start(&dir);
    let run = submit(
        &dir,
        &task(
            happy_script(),
            json!({"required_receipts": ["fake.write_idempotent"]}),
        ),
    );

    let waiting = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL");
    assert_eq!(
        (
            effects(&dir, "fake.read"),
            effects(&dir, "fake.write_idempotent")
        ),
        (1, 0)
    );

    let (code, lines, stderr) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    let approvals = lines[0]["body"]["approvals"]
        .as_array()
        .expect("list")
        .clone();
    assert_eq!(approvals.len(), 1);
    // Why it needs approval, as the policy decided it (T3.6).
    assert_eq!(approvals[0]["reason"], "SIDE_EFFECT");
    assert_eq!(approvals[0]["digest"].as_str().map(str::len), Some(64));
    let subject = &approvals[0]["subject"];
    assert_eq!(subject["tool"], "fake.write_idempotent");
    assert_eq!(subject["destination"], "ops@example.test");
    assert_eq!(
        subject["arguments"],
        json!({"to": "ops@example.test", "body": "Q3 report"})
    );
    assert_eq!(approvals[0]["run_id"], run.as_str());
    let approval = approvals[0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();

    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "approval.decided");

    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    assert_eq!(
        (
            effects(&dir, "fake.read"),
            effects(&dir, "fake.write_idempotent")
        ),
        (1, 1)
    );

    let (code, lines, _) = ctl(&dir, &["events", "verify", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["broken"], Value::Null);

    let (code, lines, _) = ctl(&dir, &["run", "watch", &run]);
    assert_eq!(code, Some(0));
    let last = lines.last().expect("events");
    assert_eq!(last["body"]["finished"], true);
    let kinds: Vec<String> = lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|event| event["kind"].as_str().map(str::to_string))
        .collect();
    for kind in [
        "run.created",
        "operation.awaiting_approval",
        "approval.decided",
        "operation.succeeded",
        "run.succeeded",
    ] {
        assert!(kinds.iter().any(|k| k == kind), "{kind} in {kinds:?}");
    }

    // Repeating a decision with a new request is refused; nothing runs twice.
    let (code, lines, _) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "conflict");
    assert_eq!(effects(&dir, "fake.write_idempotent"), 1);
}

#[test]
fn a_waiting_run_is_cancelled_through_ctl() {
    let dir = fresh_dir("engine-e2e", "cancel");
    let _core = Core::start(&dir);
    let run = submit(&dir, &task(happy_script(), json!({})));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (code, lines, _) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["kind"], "run.cancel_requested");
    let cancelled = wait_for_run(&dir, &run, |body| body["status"] == "CANCELLED");
    assert_eq!(
        cancelled["detail"]["cancelled_operations"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let (code, lines, _) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        lines[0]["body"]["approvals"],
        json!([]),
        "the cancelled approval is not offered"
    );
    assert_eq!(effects(&dir, "fake.write_idempotent"), 0);
    let (code, lines, _) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(1), "a finished run cannot be cancelled");
    assert_eq!(lines[0]["body"]["code"], "conflict");
}

/// Every file under `dir` (database, its WAL, logs) is searched for `needle` as UTF-8 and UTF-16.
fn appears_anywhere(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("dir").flatten() {
                pending.push(entry.path());
            }
        } else if let Ok(bytes) = std::fs::read(&path) {
            let has = |n: &[u8]| bytes.windows(n.len()).any(|w| w == n);
            if has(needle.as_bytes()) || has(&utf16) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

fn write_task_with_credential(credential: &str) -> Value {
    let mut task = task(
        happy_script(),
        json!({"required_receipts": ["fake.write_idempotent"]}),
    );
    task["config"]["connections"] = json!({
        "fake.write_idempotent": {
            "connection_id": uuid::Uuid::now_v7().to_string(),
            "credential": credential
        }
    });
    task
}

#[test]
fn the_worker_resolves_the_account_credential_and_it_is_stored_nowhere() {
    let dir = fresh_dir("engine-e2e", "credential");
    let name = format!("delego/test/e2e-{}", std::process::id());
    let secret = format!("e2e-secret-{}-do-not-store", std::process::id());
    delego_win::credentials::write_credential(&name, &secret).expect("store the test key");
    let core = Core::start(&dir);
    let run = submit(&dir, &write_task_with_credential(&name));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl(&dir, &["approval", "decide", &approval, "approve"]);
    // Succeeding needs the credential: the dispatcher resolves it before the call.
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    drop(core);
    delego_win::credentials::delete_credential(&name).expect("clean up");
    assert_eq!(appears_anywhere(&dir, &secret), Vec::<String>::new());
}

#[test]
fn a_missing_account_credential_fails_the_call_before_it_is_made() {
    let dir = fresh_dir("engine-e2e", "no-credential");
    let _core = Core::start(&dir);
    let run = submit(
        &dir,
        &write_task_with_credential("delego/test/does-not-exist"),
    );
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl(&dir, &["approval", "decide", &approval, "approve"]);
    let end = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(end["detail"]["reason"], "completion_checks_failed");
    assert_eq!(effects(&dir, "fake.write_idempotent"), 0);
}
