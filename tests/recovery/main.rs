//! Recovery gates with real processes (M1 T1.10): Q1 (the worker killed at each boundary of
//! architecture.md §8.5) and Q2 (approval durability). Core, its supervised worker and `ctl`
//! run as separate processes; the worker is killed by a failpoint (`abort-once`) and Core starts
//! a new one. A development build (`dev-approvals`, `dev-fakes`, `failpoints`); see the
//! `[[test]]` entries of apps/engine/Cargo.toml.
//!
//! Loop it: `bash ci/recovery-suite.sh 20`.
#![cfg(windows)]

#[path = "../../apps/engine/tests/common/mod.rs"]
mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

const IDEMPOTENT: &str = "fake.write_idempotent";
const QUERYABLE: &str = "fake.write_nonidempotent";

fn task(tool: &str, script: Value, ttl_ms: Option<u64>) -> Value {
    let mut config = json!({
        "system": [],
        "tools": ["fake.read", IDEMPOTENT, QUERYABLE],
        "max_class": "R3",
        "data_class": "INTERNAL",
        "budgets": {"model_calls": 6, "tool_calls": 6, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
        "model_script": script
    });
    if let Some(ttl) = ttl_ms {
        config["approval_ttl_ms"] = json!(ttl);
    }
    json!({
        "goal": "Send the report",
        "acceptance": {"required_receipts": [tool]},
        "config": config
    })
}

fn write(tool: &str, to: &str) -> Value {
    json!({"tool_calls": [{"name": tool, "arguments": {"to": to, "body": "report"}}]})
}

fn done() -> Value {
    json!({"text": "Done."})
}

/// Effects per (tool, idempotency key), from the fake tools' durable log.
fn effects(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("dev-effects.log"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(tool, key)| (tool.to_string(), key.to_string()))
        .collect()
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

fn unfinished_operations(dir: &Path) -> i64 {
    database(dir)
        .query_row(
            "SELECT count(*) FROM operations WHERE status NOT IN ('SUCCEEDED', 'FAILED', 'DENIED', 'CANCELLED')",
            [],
            |r| r.get(0),
        )
        .expect("count")
}

fn pending_approvals(dir: &Path) -> Vec<Value> {
    let (code, lines, stderr) = ctl(dir, &["approval", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    lines[0]["body"]["approvals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn decide(dir: &Path, approval: &str, answer: &str) -> (Option<i32>, Value) {
    let (code, lines, stderr) = ctl(dir, &["approval", "decide", approval, answer]);
    assert!(!lines.is_empty(), "{stderr}");
    (code, lines[0].clone())
}

/// Drives a run to its end: approves whatever it asks for, waits through restarts and
/// reconciliation. Returns the final `run.state` body.
fn approve_until_finished(dir: &Path, run: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let (code, lines, stderr) = ctl(dir, &["run", "show", run]);
        assert_eq!(code, Some(0), "{stderr}");
        let body = lines[0]["body"].clone();
        match body["status"].as_str() {
            Some("SUCCEEDED" | "FAILED" | "CANCELLED" | "EXPIRED") => return body,
            Some("WAITING") if body["waiting_reason"] == "APPROVAL" => {
                for approval in pending_approvals(dir) {
                    if approval["run_id"] == run {
                        decide(
                            dir,
                            approval["approval_id"].as_str().expect("id"),
                            "approve",
                        );
                    }
                }
            }
            _ => {}
        }
        assert!(Instant::now() < deadline, "the run did not finish: {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// One Q1 case: kill the worker once at `failpoint` while it writes with `tool`, let Core start
/// a new worker, and check the outcome.
fn q01_case(name: &str, failpoint: &str, tool: &str, expect_success: bool) {
    let dir = fresh_dir("recovery-q01", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let _core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", &spec),
            ("DELEGO_FAILPOINTS_STATE", &state_text),
        ],
    );
    let run = submit(
        &dir,
        &task(tool, json!([write(tool, "ops@example.test"), done()]), None),
    );
    let end = approve_until_finished(&dir, &run);

    assert!(
        state.join(format!("{failpoint}.hit")).exists(),
        "{name}: the worker was never killed at {failpoint}"
    );
    // No confirmed effect is executed twice.
    let all = effects(&dir);
    let mut keys: Vec<&String> = all.iter().map(|(_, key)| key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(
        keys.len(),
        all.len(),
        "{name}: an effect happened twice: {all:?}"
    );
    // Every operation ends in a defined state.
    assert_eq!(unfinished_operations(&dir), 0, "{name}");
    if expect_success {
        assert_eq!(end["status"], "SUCCEEDED", "{name}: {end}");
        assert_eq!(all.len(), 1, "{name}: exactly one effect: {all:?}");
    } else {
        assert_eq!(end["status"], "FAILED", "{name}: {end}");
        assert!(all.is_empty(), "{name}: {all:?}");
    }
    let (code, lines, _) = ctl(&dir, &["events", "verify", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["broken"], Value::Null, "{name}");
}

#[test]
fn q01_killed_before_intent_commit() {
    q01_case(
        "before-intent-idempotent",
        "dispatch.before_intent",
        IDEMPOTENT,
        true,
    );
    q01_case(
        "before-intent-queryable",
        "dispatch.before_intent",
        QUERYABLE,
        true,
    );
}

#[test]
fn q01_killed_after_intent_commit() {
    q01_case(
        "after-intent-idempotent",
        "dispatch.after_intent",
        IDEMPOTENT,
        true,
    );
    q01_case(
        "after-intent-queryable",
        "dispatch.after_intent",
        QUERYABLE,
        true,
    );
}

#[test]
fn q01_killed_just_before_dispatch() {
    // The attempt was opened, the tool never called: unknown, then resolved without guessing.
    // Re-sent with the same key: it happens once.
    q01_case(
        "before-invoke-idempotent",
        "dispatch.before_invoke",
        IDEMPOTENT,
        true,
    );
    // Asked: it did not happen, so the operation fails and the run cannot succeed.
    q01_case(
        "before-invoke-queryable",
        "dispatch.before_invoke",
        QUERYABLE,
        false,
    );
}

#[test]
fn q01_killed_just_after_dispatch_before_receipt_commit() {
    // The effect happened, its response was never recorded.
    q01_case(
        "after-invoke-idempotent",
        "dispatch.after_invoke",
        IDEMPOTENT,
        true,
    );
    q01_case(
        "after-invoke-queryable",
        "dispatch.after_invoke",
        QUERYABLE,
        true,
    );
    // The same, killed inside the tool right after its effect.
    q01_case(
        "after-effect-queryable",
        "fake.write_nonidempotent.after_effect",
        QUERYABLE,
        true,
    );
}

#[test]
fn q01_killed_after_receipt_commit() {
    q01_case(
        "after-receipt-idempotent",
        "dispatch.after_receipt",
        IDEMPOTENT,
        true,
    );
    q01_case(
        "after-receipt-queryable",
        "dispatch.after_receipt",
        QUERYABLE,
        true,
    );
}

#[test]
fn q01_killed_around_a_model_call() {
    q01_case(
        "before-model-call",
        "engine.before_model_call",
        IDEMPOTENT,
        true,
    );
    q01_case(
        "after-model-call",
        "engine.after_model_call",
        IDEMPOTENT,
        true,
    );
}

#[test]
fn q02_a_pending_approval_survives_restarting_core_and_worker_and_works_once() {
    let dir = fresh_dir("recovery-q02", "restart");
    let core = Core::start(&dir);
    let run = submit(
        &dir,
        &task(
            IDEMPOTENT,
            json!([write(IDEMPOTENT, "ops@example.test"), done()]),
            None,
        ),
    );
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let before = pending_approvals(&dir);
    assert_eq!(before.len(), 1);
    drop(core); // Core and, through its job, the worker.

    let _core = Core::start(&dir);
    let after = pending_approvals(&dir);
    assert_eq!(
        after, before,
        "the same approval, with the same subject, after the restart"
    );
    let approval = after[0]["approval_id"].as_str().expect("id").to_string();
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(0), "{answer}");
    let end = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(end["detail"]["checks"], "passed");
    assert_eq!(effects(&dir).len(), 1);

    // Consumed: it cannot be used again.
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(1));
    assert_eq!(answer["body"]["code"], "conflict");
    assert_eq!(effects(&dir).len(), 1);
}

#[test]
fn q02_an_expired_approval_is_rejected() {
    let dir = fresh_dir("recovery-q02", "expired");
    let _core = Core::start(&dir);
    let run = submit(
        &dir,
        &task(
            IDEMPOTENT,
            json!([write(IDEMPOTENT, "ops@example.test"), done()]),
            Some(1_500),
        ),
    );
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let approval = pending_approvals(&dir)[0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    std::thread::sleep(Duration::from_millis(2_500));
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(1), "{answer}");
    assert_eq!(answer["body"]["code"], "conflict");
    // Core requeues the run; the operation closes as denied and the run cannot succeed.
    let end = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(end["detail"]["reason"], "completion_checks_failed");
    assert!(effects(&dir).is_empty());
    let denied: String = database(&dir)
        .query_row(
            "SELECT status FROM operations WHERE kind = 'TOOL'",
            [],
            |r| r.get(0),
        )
        .expect("operation");
    assert_eq!(denied, "DENIED");
}

#[test]
fn q02_an_edited_proposal_needs_its_own_approval() {
    let dir = fresh_dir("recovery-q02", "edited");
    let _core = Core::start(&dir);
    let script = json!([
        write(IDEMPOTENT, "ops@example.test"),
        write(IDEMPOTENT, "board@example.test"),
        done()
    ]);
    let run = submit(&dir, &task(IDEMPOTENT, script, None));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let first = pending_approvals(&dir).remove(0);
    let (code, _) = decide(&dir, first["approval_id"].as_str().expect("id"), "deny");
    assert_eq!(code, Some(0));

    // The model edits the action: a new proposal, a new digest, a new approval.
    let deadline = Instant::now() + Duration::from_secs(60);
    let second = loop {
        if let Some(approval) = pending_approvals(&dir).into_iter().next() {
            break approval;
        }
        assert!(Instant::now() < deadline, "no second approval");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_ne!(second["subject"]["digest"], first["subject"]["digest"]);
    assert_eq!(second["subject"]["destination"], "board@example.test");
    let (code, answer) = decide(&dir, first["approval_id"].as_str().expect("id"), "approve");
    assert_eq!(
        code,
        Some(1),
        "the first approval cannot be revived: {answer}"
    );
    let (code, _) = decide(&dir, second["approval_id"].as_str().expect("id"), "approve");
    assert_eq!(code, Some(0));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(
        effects(&dir).len(),
        1,
        "only the approved, edited action ran"
    );
}
