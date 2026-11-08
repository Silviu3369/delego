//! Run lifecycle records (M1 T1.8): creation, status changes, cancellation, taint, user input.

use delego_domain::{
    Clock, EventId, OperationId, OperationStatus, RunId, RunStatus, SystemIds, TaskId, Timestamp,
    WaitingReason, WorkspaceId,
};
use delego_ledger::{
    Fence, LedgerError, NewApproval, NewOperation, NewRun, OperationKind, StreamId, activate,
    claim, close, create_run, create_workspace, finish, input_for, operations_of, propose,
    provide_input, recent_runs, record_decision, request_cancel, requeue, run, taint, verify_chain,
    wait,
};
use delego_policy::{ApprovalReason, Decision, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A new QUEUED run, claimed: the database, its path and the fence of the claim.
fn claimed_run(name: &str) -> (Database, PathBuf, Fence) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "runs-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let id = RunId::new(&mut SystemIds);
    create_run(
        &database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run: id,
            owner: "silviu".to_string(),
            goal: "Send the report".to_string(),
            acceptance: json!({"required_receipts": ["fake.write_idempotent"]}),
            pinned_config: json!({"budgets": {"model_calls": 3}}),
            deadline_at: Some(Timestamp::from_unix_millis(NOW.unix_millis() + 60_000)),
        },
        event(),
        NOW,
    )
    .expect("run");
    let lease = claim(&database, id, "worker-a", NOW, 30_000, event())
        .expect("claim")
        .expect("free");
    (database, path, lease.fence())
}

fn status(database: &Database, id: RunId) -> (RunStatus, Option<WaitingReason>) {
    let record = run(&database.reader().expect("reader"), id)
        .expect("read")
        .expect("exists");
    (record.status, record.waiting_reason)
}

#[test]
fn a_run_is_created_queued_with_its_task_and_configuration() {
    let (database, _, fence) = claimed_run("create");
    let record = run(&database.reader().expect("reader"), fence.run)
        .expect("read")
        .expect("exists");
    assert_eq!(record.status, RunStatus::Queued);
    assert_eq!(record.goal, "Send the report");
    assert_eq!(
        record.acceptance["required_receipts"][0],
        "fake.write_idempotent"
    );
    assert_eq!(record.pinned_config["budgets"]["model_calls"], 3);
    assert!(!record.tainted && !record.cancel_requested);
    assert_eq!(record.fence, fence.value);
    assert!(
        run(
            &database.reader().expect("reader"),
            RunId::new(&mut SystemIds)
        )
        .expect("read")
        .is_none()
    );
}

#[test]
fn statuses_follow_the_table_and_are_recorded() {
    let (database, path, fence) = claimed_run("statuses");
    activate(&database, fence, event(), NOW).expect("activate");
    activate(&database, fence, event(), NOW).expect("already active is fine");
    wait(
        &database,
        fence,
        WaitingReason::Approval,
        json!({"approval": "a"}),
        event(),
        NOW,
    )
    .expect("wait");
    assert_eq!(
        status(&database, fence.run),
        (RunStatus::Waiting, Some(WaitingReason::Approval))
    );
    assert!(
        finish(
            &database,
            fence,
            RunStatus::Succeeded,
            json!({}),
            event(),
            NOW
        )
        .is_err(),
        "a waiting run cannot succeed"
    );
    requeue(&database, fence.run, event(), NOW).expect("requeue");
    assert_eq!(status(&database, fence.run), (RunStatus::Queued, None));
    activate(&database, fence, event(), NOW).expect("activate again");
    finish(
        &database,
        fence,
        RunStatus::Succeeded,
        json!({"checks": "passed"}),
        event(),
        NOW,
    )
    .expect("finish");
    assert!(
        finish(&database, fence, RunStatus::Failed, json!({}), event(), NOW).is_err(),
        "terminal"
    );
    assert!(
        finish(
            &database,
            fence,
            RunStatus::Cancelled,
            json!({}),
            event(),
            NOW
        )
        .is_err()
    );
    let raw = Connection::open(&path).expect("raw");
    assert!(
        verify_chain(&raw, &StreamId::Run(fence.run))
            .expect("verify")
            .broken
            .is_none()
    );
}

#[test]
fn worker_writes_need_the_current_fence() {
    let (database, _, fence) = claimed_run("fence");
    let stale = Fence {
        run: fence.run,
        value: fence.value - 1,
    };
    for result in [
        activate(&database, stale, event(), NOW),
        wait(
            &database,
            stale,
            WaitingReason::Approval,
            json!({}),
            event(),
            NOW,
        ),
        finish(&database, stale, RunStatus::Failed, json!({}), event(), NOW),
        close(&database, stale, RunStatus::Cancelled, event(), NOW).map(|_| ()),
        taint(&database, stale, "tool", event(), NOW).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(LedgerError::StaleFence { .. })),
            "{result:?}"
        );
    }
    assert_eq!(status(&database, fence.run).0, RunStatus::Queued);
}

#[test]
fn cancellation_is_a_flag_first_and_closing_cancels_only_undispatched_operations() {
    let (database, _, fence) = claimed_run("cancel");
    activate(&database, fence, event(), NOW).expect("activate");
    let waiting = OperationId::new(&mut SystemIds);
    let fresh = OperationId::new(&mut SystemIds);
    for (id, step) in [(waiting, "tool-1-0"), (fresh, "tool-1-1")] {
        propose(
            &database,
            fence,
            NewOperation {
                id,
                step_key: step.to_string(),
                kind: OperationKind::Tool,
                digest: Some([1; 32]),
                tool: None,
            },
            event(),
            NOW,
        )
        .expect("propose");
    }
    record_decision(
        &database,
        fence,
        waiting,
        Decision::RequireApproval {
            reason: ApprovalReason::SideEffect,
            policy_version: POLICY_VERSION,
        },
        Some(NewApproval {
            id: delego_domain::ApprovalId::new(&mut SystemIds),
            expires_at: Timestamp::from_unix_millis(NOW.unix_millis() + 1_000),
            subject: json!({}),
        }),
        event(),
        NOW,
    )
    .expect("await");

    request_cancel(&database, fence.run, event(), NOW).expect("request");
    request_cancel(&database, fence.run, event(), NOW).expect("asking twice is fine");
    let record = run(&database.reader().expect("reader"), fence.run)
        .expect("read")
        .expect("run");
    assert!(record.cancel_requested);
    assert_eq!(
        record.status,
        RunStatus::Active,
        "the flag comes first; the status follows"
    );

    let closure = close(&database, fence, RunStatus::Cancelled, event(), NOW).expect("close");
    let mut cancelled = closure.cancelled.clone();
    cancelled.sort();
    let mut expected = vec![waiting.to_string(), fresh.to_string()];
    expected.sort();
    assert_eq!(cancelled, expected);
    let statuses: Vec<OperationStatus> =
        operations_of(&database.reader().expect("reader"), fence.run)
            .expect("operations")
            .into_iter()
            .map(|op| op.status)
            .collect();
    assert_eq!(
        statuses,
        [OperationStatus::Cancelled, OperationStatus::Cancelled]
    );
    assert_eq!(status(&database, fence.run).0, RunStatus::Cancelled);
    assert!(
        request_cancel(&database, fence.run, event(), NOW).is_err(),
        "already terminal"
    );
    assert!(close(&database, fence, RunStatus::Succeeded, event(), NOW).is_err());
}

#[test]
fn taint_only_rises_and_is_recorded_once() {
    let (database, path, fence) = claimed_run("taint");
    assert!(taint(&database, fence, "model_response", event(), NOW).expect("taint"));
    assert!(!taint(&database, fence, "tool_output", event(), NOW).expect("again"));
    assert!(
        run(&database.reader().expect("reader"), fence.run)
            .expect("read")
            .expect("run")
            .tainted
    );
    let raw = Connection::open(&path).expect("raw");
    let recorded: i64 = raw
        .query_row(
            "SELECT count(*) FROM events WHERE kind = 'run.tainted'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(recorded, 1);
}

#[test]
fn user_input_is_accepted_only_while_the_run_waits_for_it() {
    let (database, _, fence) = claimed_run("input");
    activate(&database, fence, event(), NOW).expect("activate");
    assert!(provide_input(&database, fence.run, "ask-1", "yes", event(), NOW).is_err());
    wait(
        &database,
        fence,
        WaitingReason::UserInput,
        json!({"step_key": "ask-1"}),
        event(),
        NOW,
    )
    .expect("wait");
    provide_input(
        &database,
        fence.run,
        "ask-1",
        "Use the Q3 numbers",
        event(),
        NOW,
    )
    .expect("input");
    assert_eq!(status(&database, fence.run), (RunStatus::Queued, None));
    let reader = database.reader().expect("reader");
    assert_eq!(
        input_for(&reader, fence.run, "ask-1")
            .expect("read")
            .as_deref(),
        Some("Use the Q3 numbers")
    );
    assert_eq!(input_for(&reader, fence.run, "ask-2").expect("read"), None);
}

/// A run created at `at` in `database`, claimed: its fence.
fn run_at(database: &Database, workspace: WorkspaceId, goal: &str, at: Timestamp) -> Fence {
    let id = RunId::new(&mut SystemIds);
    create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run: id,
            owner: "silviu".to_string(),
            goal: goal.to_string(),
            acceptance: json!({}),
            pinned_config: json!({}),
            deadline_at: None,
        },
        event(),
        at,
    )
    .expect("run");
    claim(database, id, "worker-a", at, 30_000, event())
        .expect("claim")
        .expect("free")
        .fence()
}

#[test]
fn the_run_list_has_every_unfinished_run_and_only_the_latest_finished_ones() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runs-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let at = |i: i64| Timestamp::from_unix_millis(NOW.unix_millis() + i);
    // The oldest runs are unfinished: a list never loses them, however many runs finish later.
    let queued = run_at(&database, workspace, "queued", at(1));
    let waiting = run_at(&database, workspace, "waiting", at(2));
    activate(&database, waiting, event(), at(2)).expect("activate");
    wait(
        &database,
        waiting,
        WaitingReason::Approval,
        json!({}),
        event(),
        at(2),
    )
    .expect("wait");
    let mut finished = Vec::new();
    for i in 0..25 {
        let fence = run_at(&database, workspace, &format!("finished {i}"), at(10 + i));
        activate(&database, fence, event(), at(10 + i)).expect("activate");
        finish(
            &database,
            fence,
            RunStatus::Succeeded,
            json!({}),
            event(),
            at(10 + i),
        )
        .expect("finish");
        finished.push(fence.run.to_string());
    }
    let listed = recent_runs(&database.reader().expect("reader"), 20).expect("list");
    let ids: Vec<&str> = listed.iter().map(|r| r.id.as_str()).collect();
    let mut expected: Vec<String> = finished[5..].iter().rev().cloned().collect();
    expected.push(waiting.run.to_string());
    expected.push(queued.run.to_string());
    assert_eq!(
        ids, expected,
        "newest first; the 5 oldest finished runs are left out"
    );
    let shown = listed
        .iter()
        .find(|r| r.id == waiting.run.to_string())
        .expect("waiting");
    assert_eq!(shown.goal, "waiting");
    assert_eq!(shown.status, RunStatus::Waiting);
    assert_eq!(shown.waiting_reason, Some(WaitingReason::Approval));
    assert!(!shown.cancel_requested);
    assert_eq!(shown.created_at, at(2));
}
