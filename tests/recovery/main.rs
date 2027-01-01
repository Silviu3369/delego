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
//! Since M5 T5.9 also gate Q14 (routines) and since M6 T6.1 gate Q23 (plans): Core aborted as it
//! records a routine's firing or a plan step's start, or killed while a step's run is in its
//! model call. Since M7 T7.3 a backup made during the suite (q15_*): Core aborted before the
//! backup's manifest, with a run in its model call and an approval pending. Since M7 T7.5 a
//! migration behind a backup (q16_*): Core aborted after the backup it makes before migrating,
//! before it migrates. Since M7 T7.8 an update to a newer build (q16_*): Core stopped for an
//! update with a run waiting for its approval and a run whose effect was cut off, then started
//! as the newer version.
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

// ---------------------------------------------------------------------------------------------
// Gate Q14 (M5 T5.9): routine reliability, with Core's test clock (`dev-clock`). Duplicate
// ticks, a Core restart around a firing, missed firings, overlap, daylight-saving time forward
// and backward, and retries: the behaviour the routine declares, one task per
// (routine version, scheduled instant), every time.
// ---------------------------------------------------------------------------------------------

use common::{
    add_and_enable_routine, ctl_ok, firings_of, instant, let_the_scheduler_look,
    routine_definition, set_clock, wait_for_firings,
};

/// Every day at 09:00 in Brussels.
fn daily_nine() -> Value {
    json!({"every": "day", "at": "09:00"})
}

fn answered() -> Value {
    json!([{"text": "Nothing new."}])
}

/// Tasks created by routines, as the ledger holds them.
fn routine_tasks(dir: &Path) -> i64 {
    database(dir)
        .query_row(
            "SELECT count(*) FROM tasks WHERE owner = 'routine'",
            [],
            |row| row.get(0),
        )
        .expect("count")
}

/// For each (routine, version, instant) decided, one firing; for each routine task, exactly
/// one firing.
fn one_task_per_key(dir: &Path) {
    let duplicates: i64 = database(dir)
        .query_row(
            "SELECT count(*) FROM (SELECT routine_id, version, scheduled_at FROM routine_firings
                                   GROUP BY 1, 2, 3 HAVING count(*) > 1)",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(duplicates, 0, "an instant decided twice");
    let untracked: i64 = database(dir)
        .query_row(
            "SELECT count(*) FROM tasks t WHERE t.owner = 'routine'
             AND (SELECT count(*) FROM routine_firings f WHERE f.task_id = t.id) <> 1",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(untracked, 0, "a routine task without exactly one firing");
}

fn outcomes(firings: &[Value]) -> Vec<String> {
    firings
        .iter()
        .map(|firing| firing["outcome"].as_str().unwrap_or("").to_string())
        .collect()
}

fn first_run(firing: &Value) -> String {
    firing["runs"][0].as_str().expect("a run").to_string()
}

fn succeeded(dir: &Path, run: &str) -> Value {
    wait_for_run(dir, run, |body| body["status"] == "SUCCEEDED")
}

#[test]
fn q14_a_firing_creates_one_task_and_duplicate_ticks_create_no_other() {
    let dir = fresh_dir("recovery-q14", "duplicate-ticks");
    let _core = Core::start(&dir);
    // Monday 11 Jan 2027, 08:00 in Brussels.
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(
        &dir,
        &routine_definition("Daily", daily_nine(), "Europe/Brussels", answered()),
    );
    let shown = ctl_ok(&dir, &["routine", "show", &routine]);
    assert_eq!(
        shown["versions"][0]["next_firing_local"],
        "2027-01-11T09:00:00+01:00[Europe/Brussels]"
    );
    let_the_scheduler_look();
    assert!(
        firings_of(&dir, &routine).is_empty(),
        "nothing before 09:00"
    );

    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(outcomes(&firings), ["ON_TIME"], "{firings:?}");
    assert_eq!(
        firings[0]["scheduled_at_ms"],
        instant("2027-01-11T08:00:00Z")
    );
    let end = succeeded(&dir, &first_run(&firings[0]));
    assert_eq!(end["pinned"]["agent"]["id"], "delego/investigator", "{end}");

    // The clock goes back past the instant and forward again, and the scheduler looks many
    // times: the instant was decided once.
    set_clock(&dir, instant("2027-01-11T07:59:59Z"));
    let_the_scheduler_look();
    set_clock(&dir, instant("2027-01-11T08:00:02Z"));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &routine).len(), 1);
    assert_eq!(routine_tasks(&dir), 1);

    // The next day's instant is another key: one more task.
    set_clock(&dir, instant("2027-01-12T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(outcomes(&firings), ["ON_TIME", "ON_TIME"], "{firings:?}");
    succeeded(&dir, &first_run(&firings[0]));
    assert_eq!(routine_tasks(&dir), 2);
    one_task_per_key(&dir);
}

/// Core aborted once at `failpoint` as it decides a firing, then started again: exactly one
/// task for the instant, which runs.
fn q14_restart_case(name: &str, failpoint: &str) {
    let dir = fresh_dir("recovery-q14", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let env = [
        ("DELEGO_FAILPOINTS", spec.as_str()),
        ("DELEGO_FAILPOINTS_STATE", state_text.as_str()),
    ];
    let mut core = Core::start_with_env(&dir, &env);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(
        &dir,
        &routine_definition("Daily", daily_nine(), "Europe/Brussels", answered()),
    );
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.child.try_wait().expect("wait").is_none() {
        assert!(
            Instant::now() < deadline,
            "{name}: Core never reached {failpoint}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join(format!("{failpoint}.hit")).exists(), "{name}");
    drop(core);

    let _core = Core::start_with_env(&dir, &env);
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(outcomes(&firings), ["ON_TIME"], "{name}: {firings:?}");
    succeeded(&dir, &first_run(&firings[0]));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &routine).len(), 1, "{name}");
    assert_eq!(routine_tasks(&dir), 1, "{name}");
    one_task_per_key(&dir);
}

#[test]
fn q14_core_killed_before_a_firing_is_recorded_creates_one_task_after_its_restart() {
    q14_restart_case("before-firing", "routine.before_firing");
}

#[test]
fn q14_core_killed_after_a_firing_is_recorded_creates_no_second_task() {
    q14_restart_case("after-firing", "routine.after_firing");
}

#[test]
fn q14_missed_firings_are_recorded_and_only_a_declared_catch_up_runs_once() {
    let dir = fresh_dir("recovery-q14", "missed");
    let core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let skip = add_and_enable_routine(
        &dir,
        &routine_definition("Skips", daily_nine(), "Europe/Brussels", answered()),
    );
    let mut definition =
        routine_definition("Catches up", daily_nine(), "Europe/Brussels", answered());
    definition["missed"] = json!("LATEST_ONCE");
    let catch_up = add_and_enable_routine(&dir, &definition);

    // The PC is off from Monday 08:00 to Thursday 13:00 in Brussels: four firings missed.
    drop(core);
    set_clock(&dir, instant("2027-01-14T12:00:00Z"));
    let _core = Core::start(&dir);
    let skipped = wait_for_firings(&dir, &skip, 4);
    assert_eq!(outcomes(&skipped), ["MISSED"; 4], "{skipped:?}");
    assert!(
        skipped[0]["reason"]
            .as_str()
            .unwrap_or("")
            .contains("not running"),
        "{skipped:?}"
    );
    assert!(skipped.iter().all(|firing| firing["task_id"].is_null()));
    let caught = wait_for_firings(&dir, &catch_up, 4);
    assert_eq!(
        outcomes(&caught),
        ["LATE", "MISSED", "MISSED", "MISSED"],
        "only the latest runs, once: {caught:?}"
    );
    assert_eq!(
        caught[0]["scheduled_at_ms"],
        instant("2027-01-14T08:00:00Z")
    );
    succeeded(&dir, &first_run(&caught[0]));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &skip).len(), 4);
    assert_eq!(firings_of(&dir, &catch_up).len(), 4);
    assert_eq!(routine_tasks(&dir), 1);
    one_task_per_key(&dir);
}

/// Independent review of T10.7 (finding 7): the inbox may hold many files of 16 MiB, and Core
/// reads each to know whether it is new. It answers everyone meanwhile, whether a routine is
/// enabled or comes due; the firing is then decided once, with what was read.
#[test]
fn q14_core_answers_while_it_reads_the_inbox_for_a_routine() {
    let dir = fresh_dir("recovery-q14", "inbox-read");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let _core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "inbox.reading=wait"),
            ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
        ],
    );
    let (held, reached) = (
        points.join("inbox.reading.wait"),
        points.join("inbox.reading.reached"),
    );
    // While the inbox is being read, Core answers in time; then it is read to its end.
    let answered_meanwhile = |what: &str, meanwhile: &dyn Fn()| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !reached.exists() {
            assert!(Instant::now() < deadline, "{what}: the inbox was not read");
            std::thread::sleep(Duration::from_millis(20));
        }
        let asked = {
            let dir = dir.clone();
            std::thread::spawn(move || ctl(&dir, &["health"]).0)
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !asked.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let answered = asked.is_finished();
        meanwhile();
        std::fs::remove_file(&held).expect("released");
        assert_eq!(asked.join().expect("asked"), Some(0), "{what}");
        std::fs::remove_file(&reached).expect("reached");
        answered
    };
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    std::fs::write(dir.join("inbox").join("old.md"), "There before.").expect("old");
    let mut definition = routine_definition("Inbox", daily_nine(), "Europe/Brussels", answered());
    definition["inbox"] = json!("NEW");
    let routine = common::add_routine(&dir, &definition);

    std::fs::write(&held, b"").expect("held");
    let enabling = {
        let (dir, routine) = (dir.clone(), routine.clone());
        std::thread::spawn(move || ctl(&dir, &["routine", "enable", &routine, "1"]))
    };
    let at_enabling = answered_meanwhile("enabling", &|| ());
    let (code, _, stderr) = enabling.join().expect("enabling");
    assert_eq!(code, Some(0), "{stderr}");

    std::fs::write(dir.join("inbox").join("new.md"), "Came in.").expect("new");
    std::fs::write(&held, b"").expect("held");
    // Its ten minutes end while the inbox is read: it was found due in time, and is decided so.
    set_clock(&dir, instant("2027-01-11T08:09:59Z"));
    let at_firing = answered_meanwhile("firing", &|| {
        set_clock(&dir, instant("2027-01-11T08:10:01Z"));
    });
    let firings = wait_for_firings(&dir, &routine, 1);
    let_the_scheduler_look();
    assert!(
        at_enabling,
        "Core answered nobody while it enabled the routine"
    );
    assert!(at_firing, "Core answered nobody while the routine came due");
    assert_eq!(firings_of(&dir, &routine).len(), 1);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["inputs"], json!(["new.md"]));

    // The computer slept while the inbox was read, the next day: eight hours late is not on time,
    // and this routine skips what it missed.
    std::fs::write(dir.join("inbox").join("late.md"), "Came in.").expect("late");
    std::fs::write(&held, b"").expect("held");
    set_clock(&dir, instant("2027-01-12T08:00:01Z"));
    answered_meanwhile("asleep", &|| {
        set_clock(&dir, instant("2027-01-12T16:00:01Z"));
    });
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(outcomes(&firings), ["MISSED", "ON_TIME"], "{firings:?}");
}

#[test]
fn q14_a_firing_while_the_previous_task_runs_creates_none() {
    let dir = fresh_dir("recovery-q14", "overlap");
    let _core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    // The task takes 12 s, longer than the next day's instant needs to come due.
    let slow = json!([{"text": "Nothing new.", "delay_ms": 12_000}]);
    let routine = add_and_enable_routine(
        &dir,
        &routine_definition("Slow", daily_nine(), "Europe/Brussels", slow),
    );
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    let run = first_run(&firings[0]);
    wait_for_run(&dir, &run, |body| body["status"] == "ACTIVE");

    set_clock(&dir, instant("2027-01-12T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(outcomes(&firings), ["OVERLAP", "ON_TIME"], "{firings:?}");
    assert!(firings[0]["task_id"].is_null());
    succeeded(&dir, &run);

    // Once it ended, the next instant creates its task.
    set_clock(&dir, instant("2027-01-13T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 3);
    assert_eq!(
        outcomes(&firings),
        ["ON_TIME", "OVERLAP", "ON_TIME"],
        "{firings:?}"
    );
    succeeded(&dir, &first_run(&firings[0]));
    assert_eq!(routine_tasks(&dir), 2);
    one_task_per_key(&dir);
}

#[test]
fn q14_a_time_in_the_spring_forward_gap_fires_once_after_the_gap() {
    let dir = fresh_dir("recovery-q14", "dst-forward");
    let _core = Core::start(&dir);
    // 28 Mar 2027 in Brussels: 02:00 becomes 03:00, so 02:30 does not exist.
    set_clock(&dir, instant("2027-03-27T12:00:00Z"));
    let routine = add_and_enable_routine(
        &dir,
        &routine_definition(
            "Night",
            json!({"every": "day", "at": "02:30"}),
            "Europe/Brussels",
            answered(),
        ),
    );
    // 01:30 in Brussels, before the change: nothing yet.
    set_clock(&dir, instant("2027-03-28T00:30:01Z"));
    let_the_scheduler_look();
    assert!(firings_of(&dir, &routine).is_empty());

    set_clock(&dir, instant("2027-03-28T01:30:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(outcomes(&firings), ["ON_TIME"], "{firings:?}");
    assert_eq!(
        firings[0]["local_time"],
        "2027-03-28T03:30:00+02:00[Europe/Brussels]"
    );
    succeeded(&dir, &first_run(&firings[0]));
    set_clock(&dir, instant("2027-03-28T20:00:00Z"));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &routine).len(), 1, "once that day");

    // The next day at 02:30 summer time.
    set_clock(&dir, instant("2027-03-29T00:30:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(
        firings[0]["local_time"],
        "2027-03-29T02:30:00+02:00[Europe/Brussels]"
    );
    succeeded(&dir, &first_run(&firings[0]));
    assert_eq!(routine_tasks(&dir), 2);
    one_task_per_key(&dir);
}

#[test]
fn q14_a_time_repeated_by_the_fall_back_fold_fires_once_at_the_earlier() {
    let dir = fresh_dir("recovery-q14", "dst-backward");
    let _core = Core::start(&dir);
    // 31 Oct 2027 in Brussels: 03:00 becomes 02:00, so 02:30 occurs twice.
    set_clock(&dir, instant("2027-10-30T12:00:00Z"));
    let routine = add_and_enable_routine(
        &dir,
        &routine_definition(
            "Night",
            json!({"every": "day", "at": "02:30"}),
            "Europe/Brussels",
            answered(),
        ),
    );
    set_clock(&dir, instant("2027-10-31T00:30:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(outcomes(&firings), ["ON_TIME"], "{firings:?}");
    assert_eq!(
        firings[0]["local_time"],
        "2027-10-31T02:30:00+02:00[Europe/Brussels]"
    );
    succeeded(&dir, &first_run(&firings[0]));

    // The second 02:30, in winter time: no firing.
    set_clock(&dir, instant("2027-10-31T01:30:01Z"));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &routine).len(), 1, "once that day");

    set_clock(&dir, instant("2027-11-01T01:30:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(
        firings[0]["local_time"],
        "2027-11-01T02:30:00+01:00[Europe/Brussels]"
    );
    succeeded(&dir, &first_run(&firings[0]));
    assert_eq!(routine_tasks(&dir), 2);
    one_task_per_key(&dir);
}

#[test]
fn q14_a_failed_task_is_tried_again_as_declared_in_the_same_task() {
    let dir = fresh_dir("recovery-q14", "retry");
    let _core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = routine_definition("Retried", daily_nine(), "Europe/Brussels", answered());
    // The task needs a search it never makes: every run fails its completion checks.
    definition["acceptance"] = json!({"required_receipts": ["workspace.search"]});
    definition["retries"] = json!(1);
    let routine = add_and_enable_routine(&dir, &definition);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    wait_for_run(&dir, &first_run(&firings[0]), |body| {
        body["status"] == "FAILED"
    });

    // The retry is set for 15 minutes later, by the routine clock.
    let deadline = Instant::now() + Duration::from_secs(30);
    let retry_at = loop {
        let firing = firings_of(&dir, &routine)[0].clone();
        if let Some(at) = firing["retry_at_ms"].as_i64() {
            break at;
        }
        assert!(Instant::now() < deadline, "no retry set: {firing}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(retry_at, instant("2027-01-11T08:15:01Z"));
    let_the_scheduler_look();
    let runs = |firing: &Value| firing["runs"].as_array().map(Vec::len);
    assert_eq!(runs(&firings_of(&dir, &routine)[0]), Some(1));

    set_clock(&dir, retry_at);
    let deadline = Instant::now() + Duration::from_secs(30);
    let retried = loop {
        let firing = firings_of(&dir, &routine)[0].clone();
        if runs(&firing) == Some(2) {
            break firing;
        }
        assert!(Instant::now() < deadline, "not retried: {firing}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(retried["attempts"], 2);
    let second = retried["runs"][1].as_str().expect("run").to_string();
    wait_for_run(&dir, &second, |body| body["status"] == "FAILED");

    // One retry declared: no third run, however late it gets that day.
    set_clock(&dir, instant("2027-01-11T12:00:00Z"));
    let_the_scheduler_look();
    let firings = firings_of(&dir, &routine);
    assert_eq!(firings.len(), 1);
    assert_eq!(runs(&firings[0]), Some(2), "{firings:?}");
    assert_eq!(firings[0]["retry_at_ms"], Value::Null);
    assert_eq!(routine_tasks(&dir), 1);
    one_task_per_key(&dir);
}

// ---------------------------------------------------------------------------------------------
// Gate Q23 (M6 T6.1; ADR-034): plan recovery. Core aborted just before and just after it records
// a step's start, which creates the step's task; Core killed while a step's run is in a model
// call. Each step's task is created exactly once, the plan resumes from its record, and no step
// starts twice or out of order.
// ---------------------------------------------------------------------------------------------

/// A step's task on the Investigator, scripted to search and write its report at `path`; its
/// first model call takes `delay_ms`.
fn q23_step_config(source: &str, path: &str, delay_ms: u64) -> Value {
    let report = json!({
        "title": format!("Q3 revenue ({path})"),
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    json!({
        "data_class": "INTERNAL",
        "budgets": {"model_calls": 6, "tool_calls": 5, "total_tokens": 400000,
                    "max_output_tokens": 2000, "model_attempts": 3},
        "model_script": [
            {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}],
             "delay_ms": delay_ms},
            {"tool_calls": [{"name": "artifact.write", "arguments": {"path": path,
                "media_type": "application/json", "content": report.to_string()}}]},
            {"text": format!("The report is at {path}.")}
        ]
    })
}

/// Two steps, `read` then `merge`, which takes what `read` wrote.
fn q23_plan(source: &str, delay_ms: u64) -> Value {
    json!({
        "name": "Read then merge",
        "steps": [
            {"key": "read", "agent_id": "delego/investigator",
             "goal": "How did revenue develop in Q3? Write an evidence report.",
             "config": q23_step_config(source, "reports/read.json", delay_ms),
             "outputs": ["reports/read.json"]},
            {"key": "merge", "agent_id": "delego/investigator",
             "goal": "Merge the earlier step's report into one evidence report.",
             "config": q23_step_config(source, "reports/merged.json", 0),
             "waits_for": ["read"],
             "inputs": [{"step": "read", "path": "reports/read.json"}],
             "outputs": ["reports/merged.json"]}
        ],
        "limits": {"model_calls": 12, "total_tokens": 800000, "rework_rounds": 0,
                   "deadline_ms": 3600000}
    })
}

/// A document to cite, and the plan added; returns the plan's id.
fn q23_add(dir: &Path, delay_ms: u64) -> String {
    let document = dir.join("q3.md");
    std::fs::write(
        &document,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n",
    )
    .expect("document");
    let source = ctl_ok(dir, &["document", "add", document.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string();
    let file = dir.join("plan.json");
    std::fs::write(&file, q23_plan(&source, delay_ms).to_string()).expect("plan file");
    ctl_ok(dir, &["plan", "add", file.to_str().expect("path")])["plan"]["plan_id"]
        .as_str()
        .expect("plan id")
        .to_string()
}

/// `plan show` until the plan's latest run satisfies `done`, for up to two minutes (a lease
/// left by a killed worker expires first).
fn q23_wait(dir: &Path, plan: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let latest = ctl_ok(dir, &["plan", "show", plan])["runs"][0].clone();
        if done(&latest) {
            return latest;
        }
        assert!(
            Instant::now() < deadline,
            "the plan run did not get there: {latest}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Each step of every plan run has at most one task, and each plan task belongs to exactly one
/// step; a step's runs are all of its own task.
fn q23_one_task_per_step(dir: &Path) {
    let database = database(dir);
    let count = |sql: &str| -> i64 {
        database
            .query_row(sql, [], |row| row.get(0))
            .expect("count")
    };
    assert_eq!(
        count(
            "SELECT count(*) FROM tasks t WHERE t.owner = 'plan'
             AND (SELECT count(*) FROM plan_run_steps s WHERE s.task_id = t.id) <> 1"
        ),
        0,
        "a plan task without exactly one step"
    );
    assert_eq!(
        count("SELECT count(*) FROM tasks WHERE owner = 'plan'"),
        count("SELECT count(*) FROM plan_run_steps WHERE task_id IS NOT NULL"),
        "a step with a task the ledger does not hold"
    );
}

/// Core aborted once at `failpoint` as it starts the first step, then started again: the plan
/// goes on and succeeds, each step with exactly one task and one run.
fn q23_restart_case(name: &str, failpoint: &str) {
    let dir = fresh_dir("recovery-q23", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let env = [
        ("DELEGO_FAILPOINTS", spec.as_str()),
        ("DELEGO_FAILPOINTS_STATE", state_text.as_str()),
    ];
    let mut core = Core::start_with_env(&dir, &env);
    let plan = q23_add(&dir, 0);
    ctl_ok(&dir, &["plan", "run", &plan, "1"]);
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.child.try_wait().expect("wait").is_none() {
        assert!(
            Instant::now() < deadline,
            "{name}: Core never reached {failpoint}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join(format!("{failpoint}.hit")).exists(), "{name}");
    drop(core);

    let _core = Core::start_with_env(&dir, &env);
    let done = q23_wait(&dir, &plan, |run| run["status"] == "SUCCEEDED");
    for step in done["steps"].as_array().expect("steps") {
        assert_eq!(step["status"], "SUCCEEDED", "{name}: {done}");
        assert_eq!(
            step["runs"].as_array().map(Vec::len),
            Some(1),
            "{name}: {done}"
        );
    }
    let tasks: i64 = database(&dir)
        .query_row(
            "SELECT count(*) FROM tasks WHERE owner = 'plan'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(tasks, 2, "{name}: one task per step");
    q23_one_task_per_step(&dir);
    let verified = ctl_ok(
        &dir,
        &[
            "events",
            "verify",
            done["plan_run_id"].as_str().expect("id"),
        ],
    );
    assert!(verified["broken"].is_null(), "{name}: {verified}");
}

#[test]
fn q23_core_killed_before_a_step_starts_creates_its_task_once_after_its_restart() {
    q23_restart_case("before-step", "plan.before_step");
}

#[test]
fn q23_core_killed_after_a_step_started_creates_no_second_task() {
    q23_restart_case("after-step", "plan.after_step");
}

#[test]
fn q23_core_killed_while_a_step_runs_resumes_the_plan_in_order() {
    let dir = fresh_dir("recovery-q23", "while-a-step-runs");
    let core = Core::start(&dir);
    // `read`'s first model call takes 6 s: Core and its worker are killed during it.
    let plan = q23_add(&dir, 6_000);
    ctl_ok(&dir, &["plan", "run", &plan, "1"]);
    let running = q23_wait(&dir, &plan, |run| run["steps"][0]["runs"][0].is_string());
    let read_run = running["steps"][0]["runs"][0]
        .as_str()
        .expect("run")
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &read_run) {
        assert!(
            Instant::now() < deadline,
            "the step's run never began its model call"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let shown = ctl_ok(&dir, &["plan", "show", &plan])["runs"][0].clone();
    assert_eq!(
        shown["steps"][1]["status"], "PENDING",
        "`merge` waits for `read`: {shown}"
    );
    drop(core);

    let _core = Core::start(&dir);
    let done = q23_wait(&dir, &plan, |run| run["status"] == "SUCCEEDED");
    let read = &done["steps"][0];
    let merge = &done["steps"][1];
    assert_eq!(
        read["runs"],
        json!([read_run]),
        "the same run recovered: {done}"
    );
    assert_eq!(merge["runs"].as_array().map(Vec::len), Some(1), "{done}");
    // `merge` started only after `read` succeeded, and with what `read` recorded.
    let merge_run = merge["runs"][0].as_str().expect("run");
    let (pinned, merge_created): (String, i64) = database(&dir)
        .query_row(
            "SELECT pinned_config_json, created_at FROM runs WHERE id = ?1",
            [merge_run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("merge run");
    let pinned: Value = serde_json::from_str(&pinned).expect("json");
    assert_eq!(
        pinned["plan"]["inputs"][0]["artifact_id"],
        read["outputs"][0]["artifact_id"]
    );
    let read_closed: i64 = database(&dir)
        .query_row(
            "SELECT ended_at FROM plan_run_steps WHERE step_key = 'read'",
            [],
            |row| row.get(0),
        )
        .expect("read closed");
    assert!(
        merge_created >= read_closed,
        "`merge` began before `read` closed"
    );
    q23_one_task_per_step(&dir);
}

// ---------------------------------------------------------------------------------------------
// Gate Q23 with a fan-out in flight (M6 T6.6): Core aborted just before and just after it records
// an item's start, which creates the item's task; Core killed while items run in their model
// calls. Each item's task is created exactly once, at most three items run at once, and the
// merge starts only once every item succeeded, with each item's output.
// ---------------------------------------------------------------------------------------------

/// `read` over three quarters (each item writing `reports/read-{n}.json`, its first model call
/// taking `delay_ms`), then `merge`, which takes every item's report.
fn q23_fan_out_plan(source: &str, delay_ms: u64) -> Value {
    json!({
        "name": "Read each quarter, then merge",
        "steps": [
            {"key": "read", "agent_id": "delego/investigator",
             "goal": "How did revenue develop in the quarter your item names? Write an evidence report.",
             "config": q23_step_config(source, "reports/read-{n}.json", delay_ms),
             "outputs": ["reports/read-{n}.json"],
             "fan_out": {"items": ["the first quarter", "the second quarter", "the third quarter"],
                         "max_items": 3}},
            {"key": "merge", "agent_id": "delego/investigator",
             "goal": "Merge the earlier step's reports into one evidence report.",
             "config": q23_step_config(source, "reports/merged.json", 0),
             "waits_for": ["read"],
             "inputs": [{"step": "read", "path": "reports/read-{n}.json"}],
             "outputs": ["reports/merged.json"]}
        ],
        "limits": {"model_calls": 30, "total_tokens": 2000000, "rework_rounds": 0,
                   "deadline_ms": 3600000}
    })
}

/// A document to cite, and the fan-out plan added; returns the plan's id.
fn q23_fan_out_add(dir: &Path, delay_ms: u64) -> String {
    let document = dir.join("q3.md");
    std::fs::write(
        &document,
        "# Revenue by quarter\n\nRevenue grew 12% in the third quarter.\n",
    )
    .expect("document");
    let source = ctl_ok(dir, &["document", "add", document.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string();
    let file = dir.join("plan.json");
    std::fs::write(&file, q23_fan_out_plan(&source, delay_ms).to_string()).expect("plan file");
    ctl_ok(dir, &["plan", "add", file.to_str().expect("path")])["plan"]["plan_id"]
        .as_str()
        .expect("plan id")
        .to_string()
}

/// Every plan task belongs to exactly one step or item (`plan_run_tasks`), never more than three
/// items ran at once, and the plan's own chain verifies.
fn q23_one_task_per_item(dir: &Path, done: &Value) {
    let database = database(dir);
    let count = |sql: &str| -> i64 {
        database
            .query_row(sql, [], |row| row.get(0))
            .expect("count")
    };
    assert_eq!(
        count(
            "SELECT count(*) FROM tasks t WHERE t.owner = 'plan'
             AND (SELECT count(*) FROM plan_run_tasks v WHERE v.task_id = t.id) <> 1"
        ),
        0,
        "a plan task without exactly one step or item"
    );
    assert_eq!(
        count("SELECT count(*) FROM tasks WHERE owner = 'plan'"),
        3 + 1,
        "a task per item and one for the merge"
    );
    let most_at_once = count(
        "SELECT COALESCE(MAX(n), 0) FROM (
           SELECT (SELECT COUNT(*) FROM plan_run_items o
                   WHERE o.started_at <= i.started_at
                     AND (o.ended_at IS NULL OR o.ended_at > i.started_at)) AS n
           FROM plan_run_items i WHERE i.started_at IS NOT NULL)",
    );
    assert!(
        most_at_once <= 3,
        "at most three items at once: {most_at_once}"
    );
    let verified = ctl_ok(
        dir,
        &[
            "events",
            "verify",
            done["plan_run_id"].as_str().expect("id"),
        ],
    );
    assert!(verified["broken"].is_null(), "{verified}");
}

/// Each item succeeded with exactly one run, and the merge took each one's output.
fn q23_fan_out_done(dir: &Path, done: &Value, name: &str) {
    let items = done["steps"][0]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(items.len(), 3, "{name}: {done}");
    for item in &items {
        assert_eq!(item["status"], "SUCCEEDED", "{name}: {done}");
        assert_eq!(
            item["runs"].as_array().map(Vec::len),
            Some(1),
            "{name}: {done}"
        );
    }
    let merge = &done["steps"][1];
    assert_eq!(
        merge["runs"].as_array().map(Vec::len),
        Some(1),
        "{name}: {done}"
    );
    let merge_run = merge["runs"][0].as_str().expect("run");
    let pinned: String = database(dir)
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            [merge_run],
            |row| row.get(0),
        )
        .expect("merge run");
    let pinned: Value = serde_json::from_str(&pinned).expect("json");
    let given: Vec<Value> = pinned["plan"]["inputs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let recorded: Vec<Value> = items
        .iter()
        .map(|item| item["outputs"][0]["artifact_id"].clone())
        .collect();
    assert_eq!(
        given
            .iter()
            .map(|input| input["artifact_id"].clone())
            .collect::<Vec<_>>(),
        recorded,
        "{name}: each item's output, in item order"
    );
}

/// Core aborted once at `failpoint` as it starts the first item, then started again: the plan
/// goes on and succeeds, each item with exactly one task and one run.
fn q23_fan_out_restart_case(name: &str, failpoint: &str) {
    let dir = fresh_dir("recovery-q23", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let env = [
        ("DELEGO_FAILPOINTS", spec.as_str()),
        ("DELEGO_FAILPOINTS_STATE", state_text.as_str()),
    ];
    let mut core = Core::start_with_env(&dir, &env);
    let plan = q23_fan_out_add(&dir, 0);
    ctl_ok(&dir, &["plan", "run", &plan, "1"]);
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.child.try_wait().expect("wait").is_none() {
        assert!(
            Instant::now() < deadline,
            "{name}: Core never reached {failpoint}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join(format!("{failpoint}.hit")).exists(), "{name}");
    drop(core);

    let _core = Core::start_with_env(&dir, &env);
    let done = q23_wait(&dir, &plan, |run| run["status"] == "SUCCEEDED");
    q23_fan_out_done(&dir, &done, name);
    q23_one_task_per_item(&dir, &done);
}

#[test]
fn q23_core_killed_before_an_item_starts_creates_its_task_once_after_its_restart() {
    q23_fan_out_restart_case("before-item", "plan.before_item");
}

#[test]
fn q23_core_killed_after_an_item_started_creates_no_second_task() {
    q23_fan_out_restart_case("after-item", "plan.after_item");
}

#[test]
fn q23_core_killed_while_a_fan_outs_items_run_resumes_them_and_merges_once() {
    let dir = fresh_dir("recovery-q23", "while-items-run");
    let core = Core::start(&dir);
    // Each item's first model call takes 6 s: Core and its worker are killed while items are in
    // theirs.
    let plan = q23_fan_out_add(&dir, 6_000);
    ctl_ok(&dir, &["plan", "run", &plan, "1"]);
    let running = q23_wait(&dir, &plan, |run| {
        run["steps"][0]["items"][1]["runs"][0].is_string()
    });
    let second = running["steps"][0]["items"][1]["runs"][0]
        .as_str()
        .expect("run")
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &second) {
        assert!(
            Instant::now() < deadline,
            "item 2's run never began its model call"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let shown = ctl_ok(&dir, &["plan", "show", &plan])["runs"][0].clone();
    assert_eq!(
        shown["steps"][1]["status"], "PENDING",
        "`merge` waits for every item: {shown}"
    );
    let started: Vec<Value> = shown["steps"][0]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|item| item["runs"].clone())
        .collect();
    drop(core);

    let _core = Core::start(&dir);
    let done = q23_wait(&dir, &plan, |run| run["status"] == "SUCCEEDED");
    // The runs that had started are the ones that finished: recovered, never made again.
    for (item, before) in done["steps"][0]["items"]
        .as_array()
        .expect("items")
        .iter()
        .zip(&started)
    {
        if before.as_array().is_some_and(|runs| !runs.is_empty()) {
            assert_eq!(&item["runs"], before, "the same run recovered: {done}");
        }
    }
    q23_fan_out_done(&dir, &done, "while-items-run");
    q23_one_task_per_item(&dir, &done);
    // `merge` started only after the last item closed.
    let (merge_created, last_item): (i64, i64) = database(&dir)
        .query_row(
            "SELECT (SELECT r.created_at FROM runs r JOIN plan_run_steps s ON s.task_id = r.task_id
                     WHERE s.step_key = 'merge'),
                    (SELECT MAX(ended_at) FROM plan_run_items)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("times");
    assert!(
        merge_created >= last_item,
        "`merge` began before every item closed"
    );
}

// ---------------------------------------------------------------------------------------------
// M7 T7.3: a backup made during the recovery suite (gate Q15's part). Core aborts as the backup
// would write its manifest, with a run in its model call and an approval pending; after its
// restart the work recovers and the next backup is complete.
// ---------------------------------------------------------------------------------------------

#[test]
fn q15_core_killed_during_a_backup_leaves_no_complete_backup_and_the_work_recovers() {
    let dir = fresh_dir("recovery-q15", "backup");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "backup.before_manifest=abort-once"),
            ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
        ],
    );
    let waiting = submit(
        &dir,
        &task(
            IDEMPOTENT,
            json!([write(IDEMPOTENT, "ops@example.test"), done()]),
            None,
        ),
    );
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let thinking = submit(&dir, &beside());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &thinking) {
        assert!(
            Instant::now() < deadline,
            "the run never began its model call"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = pending_approvals(&dir);
    assert_eq!(before.len(), 1);

    let (code, _, _) = ctl(&dir, &["backup", "now"]);
    assert_ne!(code, Some(0), "Core aborted before the manifest");
    drop(core); // its job stops the worker too
    let left: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .expect("backups")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with(".partial-"), "{left:?}");
    assert!(
        !dir.join("backups")
            .join(&left[0])
            .join("manifest.json")
            .exists()
    );

    let _core = Core::start(&dir);
    assert_eq!(
        pending_approvals(&dir),
        before,
        "the same approval, still pending"
    );
    wait_for_run_up_to(&dir, &thinking, Duration::from_secs(90), |body| {
        body["status"] == "SUCCEEDED"
    });
    let approval = before[0]["approval_id"].as_str().expect("id").to_string();
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(0), "{answer}");
    wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");
    assert_eq!(effects(&dir).len(), 1);

    let (code, lines, stderr) = ctl(&dir, &["backup", "now"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let backup = &lines[0]["body"]["backup"];
    assert_eq!(backup["problems"], json!([]), "{backup}");
    let left: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .expect("backups")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with("delego-backup-"), "{left:?}");
}

// ---------------------------------------------------------------------------------------------
// M7 T7.5: a migration behind a backup (gate Q16's part). Core aborts after the backup it makes
// before migrating a database M6 left, before it migrates; the next start migrates behind that
// same backup, records it once, and the work goes on.
// ---------------------------------------------------------------------------------------------

/// The before-migration backups in `<dir>\backups`, by name (any other entry fails the test).
fn q16_backups(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("backups"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for name in &names {
        assert!(
            name.starts_with("delego-backup-") && name.contains("-before-migration-"),
            "{names:?}"
        );
    }
    names
}

/// The SQL SQLite records for `names` in a database built from the migration files 1 to
/// `version`: what a rebuilt table is made again from, word for word (as in
/// `apps/engine/tests/migration.rs`).
fn sql_as_built(version: u32, names: &[&str]) -> Vec<String> {
    let connection = Connection::open_in_memory().expect("in memory");
    for migration in delego_storage::MIGRATIONS
        .iter()
        .filter(|m| m.version <= version)
    {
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
                    [name],
                    |row| row.get(0),
                )
                .expect(name)
        })
        .collect()
}

#[test]
fn q16_core_killed_after_its_backup_before_migrating_migrates_behind_that_backup_next_time() {
    let dir = fresh_dir("recovery-q16", "migration");
    let core = Core::start(&dir);
    let waiting = submit(
        &dir,
        &task(
            IDEMPOTENT,
            json!([write(IDEMPOTENT, "ops@example.test"), done()]),
            None,
        ),
    );
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let before = pending_approvals(&dir);
    assert_eq!(before.len(), 1);
    drop(core);
    // The database as M6's last build left it: migration 42 changed the sources and their
    // passages for files that are read (M10 T10.7), none here, migration 41 added one table (M9 T9.12), empty
    // here, migration 40 two tables, empty here, and
    // recorded the newer versions earlier decisions saw, none here (M9 T9.8), migration 39
    // rebuilt the routines' two tables
    // (M9 T9.7), made again as migration 38 left them (empty here), migration 38 only added the
    // sources' six tables (M9 T9.5), empty here, migration 37 only the looks' table (M8
    // T8.7), empty here, migration 36 only the merge proposals' two
    // tables (M8 T8.6), empty here, migration 35 only the entity layer's six
    // tables (M8 T8.4), empty here, migration 34 only the relations' two tables (M7 T7.13),
    // migration 33 retention's four (M7 T7.9), empty here, and migration 32
    // only the `backups` table (apps/engine/tests/migration.rs checks this against the migration
    // files).
    let known = delego_storage::MIGRATIONS.last().expect("one").version;
    assert_eq!(
        known, 42,
        "this test undoes migrations 42, 41, 40, 39, 38, 37, 36, 35, 34, 33 and 32; extend it for the next one"
    );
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
             DELETE FROM schema_migrations WHERE version = 38;
             DROP TABLE entity_relation_looks;
             DELETE FROM schema_migrations WHERE version = 37;
             DROP TABLE merge_proposal_sources; DROP TABLE merge_proposals;
             DELETE FROM schema_migrations WHERE version = 36;
             DROP TABLE entity_merges; DROP TABLE entity_relation_sources;
             DROP TABLE entity_relations; DROP TABLE entity_names; DROP TABLE entities;
             DROP TABLE knowledge_schemas;
             DELETE FROM schema_migrations WHERE version = 35;
             DROP TABLE relations; DROP TABLE relations_progress;
             DELETE FROM schema_migrations WHERE version = 34;
             DROP TABLE retention_settings; DROP TABLE content_deleted;
             DROP TABLE note_tombstones; DROP TABLE payload_tombstones;
             DELETE FROM schema_migrations WHERE version = 33;
             DROP TABLE backups; DELETE FROM schema_migrations WHERE version = 32;",
        )
        .expect("migrations 38, 37, 36, 35, 34, 33 and 32 undone");
    drop(connection);

    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let status = common::engine()
        .env("DELEGO_FAILPOINTS", "migration.backed_up=abort-once")
        .env("DELEGO_FAILPOINTS_STATE", &points)
        .args(["--role", "core"])
        .args(common::dir_args(&dir))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("core runs");
    assert!(!status.success(), "Core aborted after its backup: {status}");
    let made = q16_backups(&dir);
    assert_eq!(made.len(), 1, "{made:?}");
    let version = |dir: &Path| delego_storage::schema_version(&database(dir)).expect("version");
    assert_eq!(version(&dir), 31, "not migrated");
    assert!(
        dir.join("migration.json").exists(),
        "the backup is handed to the next start"
    );

    let _core = Core::start(&dir);
    assert_eq!(version(&dir), known, "migrated");
    assert_eq!(
        q16_backups(&dir),
        made,
        "behind that same backup, no second one"
    );
    assert!(!dir.join("migration.json").exists());
    let (code, lines, stderr) = ctl(&dir, &["backup", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    let listed = lines[0]["body"]["backups"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["kind"], "BEFORE_MIGRATION");
    let recorded: i64 = database(&dir)
        .query_row(
            "SELECT count(*) FROM events WHERE kind = 'workspace.migrated'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(recorded, 1, "recorded once");

    assert_eq!(
        pending_approvals(&dir),
        before,
        "the same approval, still pending"
    );
    let approval = before[0]["approval_id"].as_str().expect("id").to_string();
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(0), "{answer}");
    wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");
    assert_eq!(effects(&dir).len(), 1);
}

// ---------------------------------------------------------------------------------------------
// Q16 (M7 T7.8): an update from a file, with work in flight, to a newer build. Core stops for
// it while the worker holds a write right after its effect and another run is in its model
// call; the newer build reconciles the cut-off write once, never again, finishes the run in its
// call, and the run that waited for its approval still waits for the same digest.
// ---------------------------------------------------------------------------------------------

/// The version this build runs, and the next patch version, which the newer build plays.
fn q16_versions() -> (String, String) {
    let running = env!("CARGO_PKG_VERSION").to_string();
    let (major_minor, patch) = running.rsplit_once('.').expect("MAJOR.MINOR.PATCH");
    let newer = format!("{major_minor}.{}", patch.parse::<u64>().expect("patch") + 1);
    (running, newer)
}

/// The package of Delego `version` signed with the test key; its installer is a stand-in.
fn q16_package(dir: &Path, version: &str) -> std::path::PathBuf {
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    let out = input.join(format!("Delego_{version}.delego-package"));
    let installer = format!("MZ a stand-in for the installer of Delego {version}\n").repeat(512);
    delego_package::build_package_from(
        &out,
        &delego_package::Version::parse(version).expect("version"),
        installer.as_bytes(),
        &delego_package::test_key::key_pair(),
    )
    .expect("the package is built");
    out
}

#[test]
fn q16_an_update_to_a_newer_build_loses_no_run_or_approval_and_reconciles_a_cut_off_effect() {
    let dir = fresh_dir("recovery-q16", "update");
    let (running, newer) = q16_versions();
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let held = format!("{QUERYABLE}.after_effect");
    std::fs::write(points.join(format!("{held}.wait")), b"").expect("held");
    let spec = format!("{held}=wait");
    let points_text = points.to_string_lossy().into_owned();
    let mut core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", &spec),
            ("DELEGO_FAILPOINTS_STATE", &points_text),
        ],
    );

    // A run waiting for its approval.
    let waiting = submit(
        &dir,
        &task(
            IDEMPOTENT,
            json!([write(IDEMPOTENT, "ops@example.test"), done()]),
            None,
        ),
    );
    wait_for_run(&dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let before = pending_approvals(&dir);
    assert_eq!(before.len(), 1);
    // A run in its model call.
    let thinking = submit(&dir, &beside());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &thinking) {
        assert!(Instant::now() < deadline, "the run never began its call");
        std::thread::sleep(Duration::from_millis(50));
    }
    // A run whose write made its effect and is held there, before its answer is recorded.
    let cut = submit(
        &dir,
        &task(
            QUERYABLE,
            json!([write(QUERYABLE, "audit@example.test"), done()]),
            None,
        ),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !points.join(format!("{held}.reached")).exists() {
        for approval in pending_approvals(&dir) {
            if approval["run_id"] == cut.as_str() {
                decide(
                    &dir,
                    approval["approval_id"].as_str().expect("id"),
                    "approve",
                );
            }
        }
        assert!(Instant::now() < deadline, "the write never made its effect");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(effects(&dir).len(), 1, "the write's effect, once");

    // The update, through the shell: Core records it, backs up, stops its worker and stops.
    let outcome = common::shell_update(&dir, &q16_package(&dir, &newer), true);
    assert_eq!(outcome["ok"], true, "{outcome}");
    assert_eq!(
        core.wait_exit(Duration::from_secs(30)),
        Some(0),
        "Core stops by itself"
    );
    drop(core);
    common::released_within(&dir.join("delego.db"), Duration::from_secs(5));
    std::fs::remove_file(points.join(format!("{held}.wait"))).expect("let go");

    // The newer build starts (the installer's part is T7.14's clean-machine job).
    std::fs::write(dir.join("dev-version"), &newer).expect("the newer build");
    let _core = Core::start(&dir);
    let (code, lines, stderr) = ctl(&dir, &["update", "show"]);
    assert_eq!(code, Some(0), "{stderr}");
    let state = &lines[0]["body"];
    assert_eq!(state["running_version"], newer.as_str(), "{state}");
    assert_eq!(state["last"]["outcome"], "INSTALLED", "{state}");
    assert_eq!(state["last"]["from_version"], running.as_str(), "{state}");
    assert_eq!(state["last"]["to_version"], newer.as_str(), "{state}");

    // The cut-off write is reconciled, not made again; the run in its call finishes.
    let end = approve_until_finished(&dir, &cut);
    assert_eq!(end["status"], "SUCCEEDED", "{end}");
    let thought = wait_for_run(&dir, &thinking, |body| body["status"] == "SUCCEEDED");
    assert_eq!(thought["status"], "SUCCEEDED");
    assert!(
        claims(&dir, &thinking) >= 2,
        "it was in flight when Core stopped"
    );
    // The approval still waits, for the same digest, and works once.
    assert_eq!(
        pending_approvals(&dir),
        before,
        "the same approval, still pending"
    );
    let approval = before[0]["approval_id"].as_str().expect("id").to_string();
    let (code, answer) = decide(&dir, &approval, "approve");
    assert_eq!(code, Some(0), "{answer}");
    wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");

    let all = effects(&dir);
    assert_eq!(
        all.iter().filter(|(tool, _)| tool == QUERYABLE).count(),
        1,
        "the cut-off write happened once: {all:?}"
    );
    assert_eq!(
        all.iter().filter(|(tool, _)| tool == IDEMPOTENT).count(),
        1,
        "{all:?}"
    );
    assert_eq!(unfinished_operations(&dir), 0);
    for run in [&waiting, &thinking, &cut] {
        let (code, lines, _) = ctl(&dir, &["events", "verify", run]);
        assert_eq!(code, Some(0));
        assert_eq!(lines[0]["body"]["broken"], Value::Null, "{run}");
    }
}

// ---------------------------------------------------------------------------------------------
// M9 T9.7, gate Q27: Core killed during a sync. What it wrote is whole; the sync is closed as
// interrupted when Core starts again, and the next one completes it, reading nothing twice.
// ---------------------------------------------------------------------------------------------

use delego_tools::connectors::FakeChange;

/// A company's folder of three text files, and one outside it.
fn sync_company() -> Vec<FakeChange> {
    let write = |path: &str, bytes: &[u8]| FakeChange::Write {
        path: path.to_string(),
        mode: "100644".to_string(),
        bytes: bytes.to_vec(),
    };
    vec![
        write("docs/policy.md", b"Every invoice is approved by finance.\n"),
        write("docs/suppliers.csv", b"supplier,country\nAcme,BE\n"),
        write("docs/notes/meeting.txt", b"Met the supplier on Monday.\n"),
        write("outside/private.md", b"Not in the folder.\n"),
    ]
}

/// `source show` once sync `number` of `source` has ended.
fn wait_for_source_sync(dir: &Path, source: &str, number: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let shown = ok(dir, &["source", "show", source]);
        let ended = shown["syncs"]
            .as_array()
            .expect("syncs")
            .iter()
            .any(|sync| sync["number"] == number && sync["status"] != "RUNNING");
        if ended {
            return shown;
        }
        assert!(
            Instant::now() < deadline,
            "sync {number} never ended: {shown}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn source_blob_requests(repository: &FakeRepository) -> usize {
    repository
        .requests()
        .iter()
        .filter(|request| request.path.contains("/git/blobs/"))
        .count()
}

/// Core aborted at `failpoint` during a source's first sync, then started again: the first sync
/// is closed as interrupted, a second one completes the folder, each file one version, and no
/// staging file is left. `kept_before`: how many files the first sync kept before it was cut.
fn killed_during_sync_case(name: &str, failpoint: &str, kept_before: i64) {
    let dir = fresh_dir("recovery-q27", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let token = format!("q27-token-{}-{name}", std::process::id());
    let repository = fake_repository(&token);
    repository.commit(&sync_company());
    let api = repository.base_url();
    let env = [
        ("DELEGO_DEV_REPOSITORY_API", api.as_str()),
        ("DELEGO_FAILPOINTS", spec.as_str()),
        ("DELEGO_FAILPOINTS_STATE", state_text.as_str()),
    ];
    let mut core = Core::start_with_env(&dir, &env);
    let connector = ok(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let account_name = format!("q27-{name}-{}", std::process::id());
    let added = ok(
        &dir,
        &[
            "account",
            "add",
            &account_name,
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
    let credential = added["account"]["credential_ref"].as_str().expect("ref");
    let _token = TestToken::store(credential, &token);
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "source",
            "add",
            "Company",
            "--account",
            &account,
            "--folder",
            "docs",
            "--class",
            "INTERNAL",
        ],
    );
    // Core may be cut off before it answers: the source is read from the list after its restart.
    let _ = (code, lines, stderr);
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.child.try_wait().expect("wait").is_none() {
        assert!(
            Instant::now() < deadline,
            "{name}: Core never reached {failpoint}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join(format!("{failpoint}.hit")).exists(), "{name}");
    drop(core);
    let read_before = source_blob_requests(&repository);

    let _core = Core::start_with_env(&dir, &env);
    let listed = ok(&dir, &["source", "list"]);
    let source = listed["sources"][0]["sync_source_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: {listed}"))
        .to_string();
    let shown = ok(&dir, &["source", "show", &source]);
    assert_eq!(shown["syncs"][0]["status"], "INCOMPLETE", "{name}: {shown}");
    assert_eq!(
        shown["syncs"][0]["because"], "INTERRUPTED",
        "{name}: {shown}"
    );
    assert_eq!(shown["documents"], kept_before, "{name}: {shown}");

    let started = ok(&dir, &["source", "sync", &source]);
    assert_eq!(started["sync"]["number"], 2, "{name}: {started}");
    let shown = wait_for_source_sync(&dir, &source, 2);
    assert_eq!(shown["syncs"][0]["status"], "COMPLETE", "{name}: {shown}");
    assert_eq!(shown["syncs"][0]["found"], "CHANGED", "{name}: {shown}");
    assert_eq!(shown["documents"], 3, "{name}: {shown}");
    let made = shown["changes"].as_array().expect("changes").len();
    assert_eq!(made as i64, 3 - kept_before, "{name}: {shown}");
    // A file kept before Core stopped is not read again.
    assert_eq!(
        source_blob_requests(&repository) - read_before,
        usize::try_from(3 - kept_before).expect("count"),
        "{name}"
    );
    // Each document has one version, and no staging file is left.
    let versions: i64 = database(&dir)
        .query_row(
            "SELECT count(*) FROM sources WHERE origin LIKE 'sync:%'",
            [],
            |row| row.get(0),
        )
        .expect("versions");
    assert_eq!(versions, 3, "{name}");
    let staging = dir.join("staging");
    let left = std::fs::read_dir(&staging)
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(left, 0, "{name}: staging files left");
    // Every stored file of a document is one a row refers to: none half written, none orphaned.
    let referenced: i64 = database(&dir)
        .query_row("SELECT count(DISTINCT sha256) FROM sources", [], |row| {
            row.get(0)
        })
        .expect("referenced");
    let stored = std::fs::read_dir(dir.join("sources"))
        .expect("the documents' folder")
        .flatten()
        .flat_map(|folder| std::fs::read_dir(folder.path()).expect("a hash folder"))
        .count();
    assert_eq!(
        stored as i64, referenced,
        "{name}: stored files and rows differ"
    );
}

#[test]
fn q27_core_killed_as_a_file_is_stored_leaves_no_half_file_and_the_next_sync_completes() {
    killed_during_sync_case("stored", "sync.file_stored", 0);
}

#[test]
fn q27_core_killed_after_a_file_is_kept_resumes_with_the_next_sync_reading_it_not_again() {
    killed_during_sync_case("kept", "sync.file_kept", 1);
}

/// Gate Q14 for a routine that syncs a source (M9 T9.7; ADR-036, 10): Core cut off just before,
/// or just after, it records a firing. Before: the firing is decided again after the restart and
/// syncs once. After: the firing and its sync were recorded together; the sync is closed as
/// interrupted at the restart, nothing is read for it, and that instant never begins another;
/// the next day's firing syncs and completes what it left. One sync per firing, always.
fn q14_sync_routine_case(name: &str, failpoint: &str) {
    let dir = fresh_dir("recovery-q14-sync", name);
    let state = dir.join("failpoints");
    std::fs::create_dir_all(&state).expect("state dir");
    let spec = format!("{failpoint}=abort-once");
    let state_text = state.to_string_lossy().into_owned();
    let token = format!("q14-sync-token-{}-{name}", std::process::id());
    let repository = fake_repository(&token);
    repository.commit(&sync_company());
    let api = repository.base_url();
    let env = [
        ("DELEGO_DEV_REPOSITORY_API", api.as_str()),
        ("DELEGO_FAILPOINTS", spec.as_str()),
        ("DELEGO_FAILPOINTS_STATE", state_text.as_str()),
    ];
    let mut core = Core::start_with_env(&dir, &env);
    let connector = ok(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let account_name = format!("q14-sync-{name}-{}", std::process::id());
    let added = ok(
        &dir,
        &[
            "account",
            "add",
            &account_name,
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
    let credential = added["account"]["credential_ref"].as_str().expect("ref");
    let _token = TestToken::store(credential, &token);
    let added = ok(
        &dir,
        &[
            "source",
            "add",
            "Company",
            "--account",
            &account,
            "--folder",
            "docs",
            "--class",
            "INTERNAL",
        ],
    );
    let source = added["source"]["sync_source_id"]
        .as_str()
        .expect("source")
        .to_string();
    let shown = wait_for_source_sync(&dir, &source, 1);
    assert_eq!(shown["syncs"][0]["status"], "COMPLETE", "{name}: {shown}");
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(
        &dir,
        &json!({
            "name": "Company each morning",
            "trigger": daily_nine(),
            "time_zone": "Europe/Brussels",
            "sync_source_id": source,
        }),
    );
    repository.commit(&[FakeChange::Write {
        path: "docs/policy.md".to_string(),
        mode: "100644".to_string(),
        bytes: b"Every invoice is approved by finance and the owner.\n".to_vec(),
    }]);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let deadline = Instant::now() + Duration::from_secs(30);
    while core.child.try_wait().expect("wait").is_none() {
        assert!(
            Instant::now() < deadline,
            "{name}: Core never reached {failpoint}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join(format!("{failpoint}.hit")).exists(), "{name}");
    drop(core);
    let read_before = source_blob_requests(&repository);

    let _core = Core::start_with_env(&dir, &env);
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(outcomes(&firings), ["ON_TIME"], "{name}: {firings:?}");
    let first = firings[0]["sync_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{name}: no sync: {firings:?}"))
        .to_string();
    let shown = wait_for_source_sync(&dir, &source, 2);
    let sync = &shown["syncs"][0];
    assert_eq!(sync["sync_id"], json!(first), "{name}: {shown}");
    assert_eq!(sync["started_by"], "ROUTINE", "{name}: {shown}");
    if failpoint == "routine.after_firing" {
        // Recorded with its firing, never run: closed at the restart, nothing read for it.
        assert_eq!(sync["status"], "INCOMPLETE", "{name}: {shown}");
        assert_eq!(sync["because"], "INTERRUPTED", "{name}: {shown}");
        assert_eq!(source_blob_requests(&repository), read_before, "{name}");
        let_the_scheduler_look();
        assert_eq!(firings_of(&dir, &routine).len(), 1, "{name}");
        set_clock(&dir, instant("2027-01-12T08:00:01Z"));
        let firings = wait_for_firings(&dir, &routine, 2);
        assert_eq!(outcomes(&firings), ["ON_TIME", "ON_TIME"], "{name}");
        wait_for_source_sync(&dir, &source, 3);
    }
    let shown = ok(&dir, &["source", "show", &source]);
    let sync = &shown["syncs"][0];
    assert_eq!(sync["status"], "COMPLETE", "{name}: {shown}");
    assert_eq!(sync["found"], "CHANGED", "{name}: {shown}");
    assert_eq!(shown["changes"][0]["path"], "policy.md", "{name}: {shown}");
    assert_eq!(shown["changes"][0]["change"], "VERSION", "{name}: {shown}");
    assert_eq!(source_blob_requests(&repository) - read_before, 1, "{name}");
    let_the_scheduler_look();
    // One sync per firing that ran, and none for an instant decided before.
    let per_firing: (i64, i64) = database(&dir)
        .query_row(
            "SELECT (SELECT count(*) FROM syncs WHERE started_by = 'ROUTINE'),
                    (SELECT count(*) FROM routine_firings WHERE sync_id IS NOT NULL)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("counts");
    let expected = if failpoint == "routine.after_firing" {
        2
    } else {
        1
    };
    assert_eq!(per_firing, (expected, expected), "{name}");
    assert_eq!(routine_tasks(&dir), 0, "{name}");
}

#[test]
fn q14_core_killed_before_a_sync_firing_is_recorded_syncs_once_after_its_restart() {
    q14_sync_routine_case("before-firing", "routine.before_firing");
}

#[test]
fn q14_core_killed_after_a_sync_firing_is_recorded_begins_no_second_sync() {
    q14_sync_routine_case("after-firing", "routine.after_firing");
}
