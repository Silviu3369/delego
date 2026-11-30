//! Run lifecycle records (M1 T1.8): creation, status changes, cancellation, taint, user input.

use delego_domain::{
    Clock, EventId, OperationId, OperationStatus, Phase, RunId, RunStatus, SystemIds, TaskId,
    Timestamp, WaitingReason, WorkspaceId,
};
use delego_ledger::{
    Fence, LedgerError, NewApproval, NewOperation, NewRun, OperationKind, StreamId, activate,
    claim, close, create_run, create_workspace, finish, follow_ups, follows, input_for,
    last_stream_event, operations_of, propose, provide_input, recent_runs, record_decision,
    request_cancel, requeue, run, runs_to_close, taint, verify_chain, wait,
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
            follows: None,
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

    let reader = || database.reader().expect("reader");
    assert!(
        runs_to_close(&reader()).expect("list").is_empty(),
        "nothing asked yet"
    );
    request_cancel(&database, fence.run, event(), NOW).expect("request");
    request_cancel(&database, fence.run, event(), NOW).expect("asking twice is fine");
    // M5 T5.19: a run to close is listed until it has ended.
    assert_eq!(
        runs_to_close(&reader()).expect("list"),
        [fence.run.to_string()]
    );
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
    assert!(runs_to_close(&reader()).expect("list").is_empty(), "closed");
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

/// M3 T3.6b: an answer is recorded only for the question the run is waiting for. An answer for
/// another step is refused, records nothing and leaves the run waiting.
#[test]
fn user_input_for_another_question_is_refused_and_records_nothing() {
    let (database, _, fence) = claimed_run("input-step");
    activate(&database, fence, event(), NOW).expect("activate");
    wait(
        &database,
        fence,
        WaitingReason::UserInput,
        json!({"step_key": "t-2-0", "question": "Which quarter?"}),
        event(),
        NOW,
    )
    .expect("wait");
    assert!(provide_input(&database, fence.run, "t-1-0", "Q3", event(), NOW).is_err());
    assert_eq!(
        status(&database, fence.run),
        (RunStatus::Waiting, Some(WaitingReason::UserInput))
    );
    let reader = database.reader().expect("reader");
    assert_eq!(input_for(&reader, fence.run, "t-1-0").expect("read"), None);
    drop(reader);
    provide_input(&database, fence.run, "t-2-0", "Q3", event(), NOW).expect("input");
    assert_eq!(status(&database, fence.run), (RunStatus::Queued, None));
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
            follows: None,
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

/// A new task of `workspace` that follows up `follows` (T3.6b): the result of creating it.
fn follow_up(
    database: &Database,
    workspace: WorkspaceId,
    follows: RunId,
    at: Timestamp,
) -> (RunId, Result<(), LedgerError>) {
    let id = RunId::new(&mut SystemIds);
    let created = create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run: id,
            owner: "silviu".to_string(),
            goal: "Why is the margin lower?".to_string(),
            acceptance: json!({}),
            pinned_config: json!({}),
            deadline_at: None,
            follows: Some(follows),
        },
        event(),
        at,
    );
    (id, created)
}

#[test]
fn a_follow_up_is_linked_to_the_run_it_follows_and_only_to_one_of_its_workspace() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("runs-follow-up-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let at = |i: i64| Timestamp::from_unix_millis(NOW.unix_millis() + i);
    let first = run_at(&database, workspace, "Write the Q3 report", at(1)).run;

    let (second, created) = follow_up(&database, workspace, first, at(2));
    created.expect("follow-up");
    let (third, created) = follow_up(&database, workspace, first, at(3));
    created.expect("second follow-up");
    let reader = database.reader().expect("reader");
    assert_eq!(
        follows(&reader, second).expect("read"),
        Some(first.to_string())
    );
    assert_eq!(follows(&reader, first).expect("read"), None);
    assert_eq!(
        follow_ups(&reader, first).expect("read"),
        vec![second.to_string(), third.to_string()],
        "in the order they were created"
    );
    let listed = recent_runs(&reader, 20).expect("list");
    let shown = listed
        .iter()
        .find(|r| r.id == second.to_string())
        .expect("listed");
    assert_eq!(shown.follows, Some(first.to_string()));
    let created = last_stream_event(&reader, &StreamId::Run(second), &["run.created"])
        .expect("read")
        .and_then(|(_, _, payload)| payload)
        .expect("payload");
    assert_eq!(created["follows"], first.to_string(), "in the run's record");
    drop(reader);

    // Only a run that exists, in the same workspace, can be followed; a refused follow-up
    // creates nothing.
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, other, "other", event(), NOW).expect("workspace");
    let foreign = run_at(&database, other, "elsewhere", at(4)).run;
    for target in [RunId::new(&mut SystemIds), foreign] {
        let (refused, created) = follow_up(&database, workspace, target, at(5));
        assert!(
            matches!(created, Err(LedgerError::UnknownRun)),
            "{created:?}"
        );
        let reader = database.reader().expect("reader");
        assert_eq!(run(&reader, refused).expect("read"), None);
    }
}

/// T3.6b: what the Control room shows of a run in progress comes from Core's records: its
/// phase, its latest event and when, the steps so far by kind, and the limits it was given.
#[test]
fn a_listed_run_says_its_phase_its_last_activity_and_its_steps_so_far() {
    let (database, _, fence) = claimed_run("activity");
    let at = |i: i64| Timestamp::from_unix_millis(NOW.unix_millis() + i);
    let listed = |database: &Database| {
        recent_runs(&database.reader().expect("reader"), 20)
            .expect("list")
            .into_iter()
            .find(|r| r.id == fence.run.to_string())
            .expect("listed")
    };
    let fresh = listed(&database);
    assert_eq!(fresh.phase, Phase::Preparing);
    assert_eq!((fresh.model_calls, fresh.tool_calls), (0, 0));
    assert_eq!(fresh.model_call_limit, Some(3));
    assert_eq!(
        fresh.tool_call_limit, None,
        "the run was given no tool limit"
    );
    assert_eq!(fresh.skill_id, None);

    activate(&database, fence, event(), at(5)).expect("activate");
    for (step, kind, i) in [
        ("model-1", OperationKind::Model, 6),
        ("tool-1-0", OperationKind::Tool, 7),
        ("tool-1-1", OperationKind::Tool, 8),
    ] {
        propose(
            &database,
            fence,
            NewOperation {
                id: OperationId::new(&mut SystemIds),
                step_key: step.to_string(),
                kind,
                digest: Some([1; 32]),
                tool: None,
            },
            event(),
            at(i),
        )
        .expect("propose");
    }
    // Another worker takes the run after the first lease expired: plumbing, not activity.
    claim(
        &database,
        fence.run,
        "worker-b",
        at(30_001),
        30_000,
        event(),
    )
    .expect("claim")
    .expect("the first lease expired");
    let working = listed(&database);
    assert_eq!(working.phase, Phase::Acting);
    assert_eq!(
        working.last_event_kind.as_deref(),
        Some("operation.proposed")
    );
    assert_eq!(working.last_activity_at, Some(at(8)));
    assert_eq!((working.model_calls, working.tool_calls), (1, 2));
}

/// Eleventh to fourteenth independent reviews, 30 Nov 2026: a run's cancellation is never
/// withdrawn, by any kind of write: an UPDATE to 0, an UPDATE OR REPLACE to NULL (stored as the
/// default, 0), an INSERT OR REPLACE or REPLACE INTO of the same run (the new row takes the
/// default), a DELETE (then a new INSERT), or another run taking its id or its rowid. The worker
/// closes a cancelled run with tools it may not have read (the engine closes such a run before
/// any step), which is safe only while the flag stays set.
#[test]
fn a_cancellation_once_asked_for_is_never_withdrawn() {
    let (database, path, fence) = claimed_run("cancel-final");
    request_cancel(&database, fence.run, event(), NOW).expect("request");
    let columns = "id, task_id, status, phase, pinned_config_json, taint, created_at";
    for write in [
        "UPDATE runs SET cancel_requested = 0 WHERE id = ?1".to_string(),
        "UPDATE OR REPLACE runs SET cancel_requested = NULL WHERE id = ?1".to_string(),
        format!("INSERT OR REPLACE INTO runs ({columns}) SELECT {columns} FROM runs WHERE id = ?1"),
        format!("REPLACE INTO runs ({columns}) SELECT {columns} FROM runs WHERE id = ?1"),
        "DELETE FROM runs WHERE id = ?1".to_string(),
    ] {
        let cleared = Connection::open(&path)
            .expect("raw")
            .execute(&write, [fence.run.to_string()]);
        let error = cleared.expect_err(&write).to_string();
        assert!(error.contains("never withdrawn"), "{write}: {error}");
        let record = run(&database.reader().expect("reader"), fence.run)
            .expect("read")
            .expect("run");
        assert!(record.cancel_requested, "{write}");
    }
    // Thirteenth review: another run given the cancelled run's id would replace it, and the
    // cancelled run cannot be moved to another id either (migration 0026).
    let raw = Connection::open(&path).expect("raw");
    raw.execute(
        &format!(
            "INSERT INTO runs ({columns}) SELECT 'another-run', task_id, status, phase,
             pinned_config_json, taint, created_at FROM runs WHERE id = ?1"
        ),
        [fence.run.to_string()],
    )
    .expect("another run of the same task");
    // Fourteenth review: nor by its rowid, which is unique too (migration 0027).
    let by_rowid = format!(
        "INSERT OR REPLACE INTO runs (rowid, {columns}) SELECT rowid, 'fresh-run', task_id,
         status, phase, pinned_config_json, taint, created_at FROM runs WHERE id = ?1"
    );
    for (write, refusal) in [
        (
            "UPDATE OR REPLACE runs SET id = ?1 WHERE id = 'another-run'",
            "never changes",
        ),
        (
            "UPDATE runs SET id = 'moved' WHERE id = ?1",
            "never changes",
        ),
        (
            "UPDATE OR REPLACE runs SET rowid = (SELECT rowid FROM runs WHERE id = ?1)
             WHERE id = 'another-run'",
            "rowid never changes",
        ),
        (by_rowid.as_str(), "never withdrawn"),
    ] {
        let error = raw
            .execute(write, [fence.run.to_string()])
            .expect_err(write)
            .to_string();
        assert!(error.contains(refusal), "{write}: {error}");
        let record = run(&database.reader().expect("reader"), fence.run)
            .expect("read")
            .expect("run");
        assert!(record.cancel_requested, "{write}");
    }
    // A run whose cancellation was not asked for is written as before.
    let (other, other_path, other_fence) = claimed_run("cancel-not-asked");
    Connection::open(&other_path)
        .expect("raw")
        .execute(
            &format!(
                "INSERT OR REPLACE INTO runs ({columns}) SELECT {columns} FROM runs WHERE id = ?1"
            ),
            [other_fence.run.to_string()],
        )
        .expect("a run not cancelled is replaced");
    assert!(
        run(&other.reader().expect("reader"), other_fence.run)
            .expect("read")
            .is_some()
    );
}
