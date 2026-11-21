//! Recovery gates with real processes (M1 T1.10): Q1 (the worker killed at each boundary of
//! architecture.md §8.5) and Q2 (approval durability). Core, its supervised worker and `ctl`
//! run as separate processes; the worker is killed by a failpoint (`abort-once`) and Core starts
//! a new one. A development build (`dev-approvals`, `dev-fakes`, `failpoints`); see the
//! `[[test]]` entries of apps/engine/Cargo.toml.
//!
//! Since M5 T5.19 the worker drives several runs at once, and every Q1 case kills it with two
//! runs in flight: a second run is in a long model call when the case's run reaches the
//! failpoint, and both must recover. The failpoint is armed only once that second run is in its
//! call, so it is the case's run that reaches it.
//!
//! Loop it: `bash ci/recovery-suite.sh 20`.
#![cfg(windows)]

#[path = "../../apps/engine/tests/common/mod.rs"]
mod common;

use common::{Core, TestToken, ctl, fresh_dir, submit, wait_for_run, wait_for_run_up_to};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

const IDEMPOTENT: &str = "fake.write_idempotent";
/// How long the second run's model call takes: longer than the case's run needs to reach its
/// failpoint.
const BESIDE_MS: u64 = 4_000;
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

/// A run beside the case's run: one model call of [`BESIDE_MS`], no tool.
fn beside() -> Value {
    json!({
        "goal": "Think it over",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 3, "tool_calls": 1, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 3},
            "model_script": [{"text": "Thought it over.", "delay_ms": BESIDE_MS}]
        }
    })
}

/// Whether `run` has begun a model call: its context manifest is recorded just before.
fn in_model_call(dir: &Path, run: &str) -> bool {
    database(dir)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1 AND kind = 'context.manifest'",
            [run],
            |row| row.get::<_, i64>(0),
        )
        .expect("count")
        > 0
}

/// How many times `run` was claimed: by each worker that drove it.
fn claims(dir: &Path, run: &str) -> i64 {
    database(dir)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1 AND kind = 'run.lease_claimed'",
            [run],
            |row| row.get(0),
        )
        .expect("count")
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

/// One Q1 case: kill the worker once at `failpoint` while it writes with `tool`, with a second
/// run in a long model call beside it (M5 T5.19), let Core start a new worker, and check the
/// outcome of both.
fn q01_case(name: &str, failpoint: &str, tool: &str, expect_success: bool) {
    let dir = fresh_dir("recovery-q01", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    // `abort-once` passes a failpoint already marked as hit: it stays disarmed until the
    // second run is in its call.
    let marker = state.join(format!("{failpoint}.hit"));
    std::fs::write(&marker, b"").expect("disarmed");
    let _core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", &spec),
            ("DELEGO_FAILPOINTS_STATE", &state_text),
        ],
    );
    let second = submit(&dir, &beside());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &second) {
        assert!(
            Instant::now() < deadline,
            "{name}: the second run never began its call"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // Past the model call's failpoint, into its call.
    std::thread::sleep(Duration::from_millis(200));
    std::fs::remove_file(&marker).expect("armed");
    let run = submit(
        &dir,
        &task(tool, json!([write(tool, "ops@example.test"), done()]), None),
    );
    let end = approve_until_finished(&dir, &run);
    // Both ended before anything is counted: the second run may still be in its call.
    let beside_end = approve_until_finished(&dir, &second);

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

    // The second run was in flight when the worker died (claimed by it and by its successor),
    // and recovered too.
    assert_eq!(beside_end["status"], "SUCCEEDED", "{name}: {beside_end}");
    assert!(
        claims(&dir, &second) >= 2,
        "{name}: the second run was not in flight when the worker died"
    );
    let (code, lines, _) = ctl(&dir, &["events", "verify", &second]);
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

// --- W2 with the repository connector (M4 T4.4): the worker killed at each boundary of Q1, and a
// response lost after the write (Q3), against the fake repository in this process. Never a
// second write; every operation ends in a defined state.

use delego_tools::connectors::{FakeRepository, RepositoryFault};
use std::sync::{Arc, mpsc};

const PUBLISH: &str = "repository.publish";
const REPORT: &[u8] = br#"{"title":"Q3"}"#;

/// The fake repository, serving on its own thread's runtime for the rest of the test.
fn fake_repository(token: &str) -> Arc<FakeRepository> {
    let (sender, receiver) = mpsc::channel();
    let token = token.to_string();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let repository = runtime
            .block_on(FakeRepository::start("owner/repository", &token))
            .expect("fake repository");
        sender.send(Arc::new(repository)).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("started")
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// Before any failpoint is armed: a report artifact, and an account with its (fake) token. The
/// artifact's id, the account's id and its token's name.
fn w2_prepare(
    dir: &Path,
    repository: &FakeRepository,
    token: &str,
    name: &str,
) -> (String, String, TestToken) {
    let api = repository.base_url();
    let _core = Core::start_with_env(dir, &[("DELEGO_DEV_REPOSITORY_API", &api)]);
    let content = String::from_utf8(REPORT.to_vec()).expect("text");
    let run = submit(
        dir,
        &json!({
            "goal": "Write the report.",
            "config": {
                "system": [],
                "tools": ["artifact.write"],
                "max_class": "R2",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 3, "tool_calls": 2, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
                "model_script": [
                    {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json", "media_type": "application/json", "content": content}}]},
                    {"text": "Written."}
                ]
            }
        }),
    );
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    let artifact = ok(dir, &["artifact", "list"])["artifacts"][0]["artifact_id"]
        .as_str()
        .expect("artifact")
        .to_string();
    let connector = ok(dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let added = ok(
        dir,
        &[
            "account",
            "add",
            &format!("recovery-{name}-{}", std::process::id()),
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let account = added["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("token name")
        .to_string();
    (artifact, account, TestToken::store(&credential, token))
}

/// One W2 recovery case: the worker killed once at `failpoint` (if any), or the fake repository
/// given `fault` (if any), while the run publishes; then the outcome.
fn w2_case(
    name: &str,
    failpoint: Option<&str>,
    fault: Option<RepositoryFault>,
    expect_published: bool,
) {
    let dir = fresh_dir("recovery-w2", name);
    let token = format!("recovery-token-{}-{name}", std::process::id());
    let repository = fake_repository(&token);
    let (artifact, account, _token) = w2_prepare(&dir, &repository, &token, name);

    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let state_text = state.to_string_lossy().into_owned();
    let api = repository.base_url();
    let spec = failpoint.map(|point| format!("{point}=abort-once"));
    let mut env = vec![("DELEGO_DEV_REPOSITORY_API", api.as_str())];
    if let Some(spec) = &spec {
        env.push(("DELEGO_FAILPOINTS", spec));
        env.push(("DELEGO_FAILPOINTS_STATE", &state_text));
    }
    let _core = Core::start_with_env(&dir, &env);
    if let Some(fault) = fault {
        repository.inject(fault);
    }
    let run = submit(
        &dir,
        &json!({
            "goal": "Publish the report.",
            "acceptance": {"required_receipts": [PUBLISH]},
            "config": {
                "system": [],
                "tools": [PUBLISH],
                "max_class": "R3",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 4, "tool_calls": 3, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
                "connections": {PUBLISH: {"connection_id": account}},
                "model_script": [
                    {"tool_calls": [{"name": PUBLISH, "arguments": {"artifact": artifact}}]},
                    done()
                ]
            }
        }),
    );
    let end = approve_until_finished(&dir, &run);

    if let Some(point) = failpoint {
        assert!(
            state.join(format!("{point}.hit")).exists(),
            "{name}: the worker was never killed at {point}"
        );
    }
    // Never a second write: at most one create, and the fake never overwrites.
    let paths = repository.paths();
    let creates = repository
        .requests()
        .iter()
        .filter(|request| request.method == "PUT")
        .count();
    assert!(creates <= 1, "{name}: {creates} creates");
    // Every operation ends in a defined state.
    assert_eq!(unfinished_operations(&dir), 0, "{name}");
    if expect_published {
        assert_eq!(end["status"], "SUCCEEDED", "{name}: {end}");
        assert_eq!(paths.len(), 1, "{name}: exactly one file: {paths:?}");
        assert_eq!(
            repository.file(&paths[0]).as_deref(),
            Some(REPORT),
            "{name}"
        );
    } else {
        assert_eq!(end["status"], "FAILED", "{name}: {end}");
        assert!(paths.is_empty(), "{name}: {paths:?}");
    }
    let verified = ok(&dir, &["events", "verify", &run]);
    assert_eq!(verified["broken"], Value::Null, "{name}");
}

#[test]
fn q01_w2_killed_before_and_after_intent_commit_publishes_once() {
    w2_case("before-intent", Some("dispatch.before_intent"), None, true);
    w2_case("after-intent", Some("dispatch.after_intent"), None, true);
}

#[test]
fn q01_w2_killed_just_before_the_call_is_reconciled_as_not_published() {
    // The attempt was opened, the connector never called: reconciliation reads the path, finds
    // nothing in a repository it can see, and the operation fails without a write.
    w2_case("before-invoke", Some("dispatch.before_invoke"), None, false);
}

#[test]
fn q01_w2_killed_after_the_write_is_reconciled_by_reading_the_path() {
    // The file was created, its answer never recorded: reconciliation finds the same bytes.
    w2_case("after-invoke", Some("dispatch.after_invoke"), None, true);
    w2_case("after-receipt", Some("dispatch.after_receipt"), None, true);
}

#[test]
fn q03_w2_a_response_lost_after_the_write_is_reconciled_never_written_twice() {
    w2_case(
        "lost-response",
        None,
        Some(RepositoryFault::DropAfterWrite),
        true,
    );
}
/// M5 T5.1 (ADR-033), gate Q1 for the new transitions, with real processes:
/// 1. the worker is killed just after a refused token made the publication wait for its account,
///    before the run recorded its wait; the worker Core starts again finds the operation waiting
///    and makes the run wait for the account;
/// 2. Core and its worker are stopped and started again while the run waits: it still waits,
///    and nothing was written;
/// 3. a token that works and `account resume` lead to a new approval, and one file is created,
///    at the operation's one path.
#[test]
fn q01_w2_killed_around_the_wait_for_the_account_publishes_once_after_a_new_token() {
    let name = "account-wait";
    let dir = fresh_dir("recovery-w2", name);
    let token = format!("recovery-token-{}-{name}", std::process::id());
    let repository = fake_repository(&token);
    let (artifact, account, stored) = w2_prepare(&dir, &repository, &token, name);
    // A token the repository refuses, as it refuses an expired one.
    let refused = TestToken::store(&stored.0, "a-token-the-repository-refuses");

    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let state_text = state.to_string_lossy().into_owned();
    let api = repository.base_url();
    let run = {
        let _core = Core::start_with_env(
            &dir,
            &[
                ("DELEGO_DEV_REPOSITORY_API", api.as_str()),
                (
                    "DELEGO_FAILPOINTS",
                    "dispatch.after_account_wait=abort-once",
                ),
                ("DELEGO_FAILPOINTS_STATE", &state_text),
            ],
        );
        let run = submit(
            &dir,
            &json!({
                "goal": "Publish the report.",
                "acceptance": {"required_receipts": [PUBLISH]},
                "config": {
                    "system": [],
                    "tools": [PUBLISH],
                    "max_class": "R3",
                    "data_class": "INTERNAL",
                    "budgets": {"model_calls": 4, "tool_calls": 3, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
                    "connections": {PUBLISH: {"connection_id": account}},
                    "model_script": [
                        {"tool_calls": [{"name": PUBLISH, "arguments": {"artifact": artifact}}]},
                        done()
                    ]
                }
            }),
        );
        wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
        let first = pending_approvals(&dir)[0]["approval_id"]
            .as_str()
            .expect("id")
            .to_string();
        decide(&dir, &first, "approve");
        // The worker dies at the failpoint; the next one waits for the lease, then for the
        // account.
        let waiting = wait_for_run_up_to(&dir, &run, Duration::from_secs(90), |body| {
            body["waiting_reason"] == "CONNECTION_REQUIRED"
        });
        assert!(
            state.join("dispatch.after_account_wait.hit").exists(),
            "the worker was never killed at the failpoint"
        );
        assert_eq!(waiting["detail"]["detail"]["account"], account.as_str());
        run
    };

    // Core and its worker stopped and started again: the run still waits, nothing written.
    let _core = Core::start_with_env(&dir, &[("DELEGO_DEV_REPOSITORY_API", api.as_str())]);
    let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
    assert_eq!(lines[0]["body"]["waiting_reason"], "CONNECTION_REQUIRED");
    assert!(repository.paths().is_empty(), "nothing written");

    // The token that works, and Delego told: a new approval, then one file.
    drop(refused);
    let _works = TestToken::store(&stored.0, &token);
    let resumed = ok(&dir, &["account", "resume", &account]);
    assert_eq!(resumed["requeued_runs"], json!([run]), "{resumed}");
    let end = approve_until_finished(&dir, &run);
    assert_eq!(end["status"], "SUCCEEDED", "{end}");
    let paths = repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(repository.file(&paths[0]).as_deref(), Some(REPORT));
    let puts: Vec<String> = repository
        .requests()
        .iter()
        .filter(|request| request.method == "PUT")
        .map(|request| request.path.clone())
        .collect();
    assert_eq!(puts.len(), 2, "refused once, created once: {puts:?}");
    assert_eq!(puts[0], puts[1], "both attempts at the same path");
    assert_eq!(unfinished_operations(&dir), 0);
    let verified = ok(&dir, &["events", "verify", &run]);
    assert_eq!(verified["broken"], Value::Null);
    drop(stored);
}
