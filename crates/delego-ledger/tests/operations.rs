//! Operations (M1 T1.4): one operation per step, replay returns it, idempotency key from the
//! operation id, transitions by the domain table, stale fences rejected.

use delego_domain::{
    Clock, EventId, OperationId, OperationStatus, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    Fence, Ledger, LedgerError, NewEvent, NewOperation, OperationKind, StreamId, idempotency_key,
    propose, transition,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn fresh_database(name: &str) -> (Database, PathBuf) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "operations-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    (Database::open(&path, &FixedClock).expect("open"), path)
}

fn event_id() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A workspace, task and ACTIVE run created through the ledger (with their events); fence 1.
fn active_run(database: &Database) -> Fence {
    let workspace = WorkspaceId::new(&mut SystemIds);
    let task = TaskId::new(&mut SystemIds);
    let run = RunId::new(&mut SystemIds);
    let (w, t, r) = (workspace.to_string(), task.to_string(), run.to_string());
    Ledger::new(database)
        .record(
            NewEvent {
                id: event_id(),
                stream: StreamId::Run(run),
                kind: "run.created".to_string(),
                schema_version: 1,
                causation_id: None,
                correlation_id: None,
                payload_ref: None,
                payload_hash: None,
                created_at: NOW,
            },
            move |tx| {
                tx.execute("INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)", params![w])?;
                tx.execute(
                    "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at) VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
                    params![t, w],
                )?;
                tx.execute(
                    "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, fence, lease_owner, lease_expires_at, created_at)
                     VALUES (?1, ?2, 'ACTIVE', 'ACTING', '{}', 0, 1, 'worker-a', ?3, 1)",
                    params![r, t, NOW.unix_millis() + 30_000],
                )?;
                Ok(())
            },
        )
        .expect("run created");
    Fence { run, value: 1 }
}

fn tool(step: &str, digest: [u8; 32]) -> NewOperation {
    NewOperation {
        id: OperationId::new(&mut SystemIds),
        step_key: step.to_string(),
        kind: OperationKind::Tool,
        digest: Some(digest),
        tool: None,
    }
}

fn count(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .expect("raw")
        .query_row(sql, [], |r| r.get(0))
        .expect("count")
}

#[test]
fn proposing_a_step_creates_one_proposed_operation_with_its_event() {
    let (database, path) = fresh_database("propose");
    let fence = active_run(&database);
    let wanted = tool("send-report", [1; 32]);
    let id = wanted.id;
    let proposal = propose(&database, fence, wanted, event_id(), NOW).expect("propose");
    assert!(proposal.created);
    assert_eq!(proposal.operation.id, id.to_string());
    assert_eq!(proposal.operation.status, OperationStatus::Proposed);
    assert_eq!(proposal.operation.idempotency_key, idempotency_key(id));
    assert_eq!(count(&path, "SELECT count(*) FROM operations"), 1);
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM events WHERE kind = 'operation.proposed'"
        ),
        1
    );
}

#[test]
fn replaying_a_step_returns_the_existing_operation_and_records_nothing() {
    let (database, path) = fresh_database("replay");
    let fence = active_run(&database);
    let first = propose(
        &database,
        fence,
        tool("send-report", [1; 32]),
        event_id(),
        NOW,
    )
    .expect("first");
    // After a crash the worker asks again for the same step, with a fresh id it would use.
    let again = propose(
        &database,
        fence,
        tool("send-report", [1; 32]),
        event_id(),
        NOW,
    )
    .expect("replay");
    assert!(!again.created);
    assert_eq!(
        again.operation, first.operation,
        "same id, same idempotency key"
    );
    assert_eq!(count(&path, "SELECT count(*) FROM operations"), 1);
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM events WHERE kind = 'operation.proposed'"
        ),
        1
    );
}

#[test]
fn a_replay_with_another_action_for_the_same_step_is_refused() {
    let (database, _) = fresh_database("conflict");
    let fence = active_run(&database);
    propose(
        &database,
        fence,
        tool("send-report", [1; 32]),
        event_id(),
        NOW,
    )
    .expect("first");
    let other_digest = propose(
        &database,
        fence,
        tool("send-report", [2; 32]),
        event_id(),
        NOW,
    );
    assert!(matches!(
        other_digest,
        Err(LedgerError::StepConflict { .. })
    ));
    let model = NewOperation {
        id: OperationId::new(&mut SystemIds),
        step_key: "send-report".into(),
        kind: OperationKind::Model,
        digest: None,
        tool: None,
    };
    assert!(matches!(
        propose(&database, fence, model, event_id(), NOW),
        Err(LedgerError::StepConflict { .. })
    ));
}

#[test]
fn a_tool_operation_without_a_digest_is_refused() {
    let (database, _) = fresh_database("nodigest");
    let fence = active_run(&database);
    let wanted = NewOperation {
        id: OperationId::new(&mut SystemIds),
        step_key: "s".into(),
        kind: OperationKind::Tool,
        digest: None,
        tool: None,
    };
    assert!(matches!(
        propose(&database, fence, wanted, event_id(), NOW),
        Err(LedgerError::InvalidOperation(_))
    ));
}

#[test]
fn idempotency_keys_are_derived_from_the_operation_id() {
    let a = OperationId::new(&mut SystemIds);
    let b = OperationId::new(&mut SystemIds);
    assert_eq!(idempotency_key(a), idempotency_key(a));
    assert_ne!(idempotency_key(a), idempotency_key(b));
    assert!(idempotency_key(a).contains(&a.to_string()));
}

#[test]
fn transitions_follow_the_domain_table_and_record_events() {
    let (database, path) = fresh_database("transitions");
    let fence = active_run(&database);
    let wanted = tool("send-report", [1; 32]);
    let id = wanted.id;
    propose(&database, fence, wanted, event_id(), NOW).expect("propose");
    for to in [
        OperationStatus::AwaitingApproval,
        OperationStatus::Dispatching,
        OperationStatus::Succeeded,
    ] {
        let record =
            transition(&database, fence, id, to, event_id(), NOW).expect("allowed transition");
        assert_eq!(record.status, to);
    }
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM events WHERE kind LIKE 'operation.%'"
        ),
        4
    );
    let bad = transition(
        &database,
        fence,
        id,
        OperationStatus::Dispatching,
        event_id(),
        NOW,
    );
    assert!(
        matches!(bad, Err(LedgerError::InvalidTransition(_))),
        "a terminal operation stays terminal"
    );
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM events WHERE kind LIKE 'operation.%'"
        ),
        4,
        "no event for a refused change"
    );
}

#[test]
fn an_operation_of_another_run_cannot_be_moved() {
    let (database, _) = fresh_database("otherrun");
    let fence_a = active_run(&database);
    let fence_b = active_run(&database);
    let wanted = tool("s", [1; 32]);
    let id = wanted.id;
    propose(&database, fence_a, wanted, event_id(), NOW).expect("propose");
    assert!(matches!(
        transition(
            &database,
            fence_b,
            id,
            OperationStatus::Denied,
            event_id(),
            NOW
        ),
        Err(LedgerError::UnknownOperation)
    ));
}

#[test]
fn writes_with_a_stale_fence_are_rejected_and_change_nothing() {
    let (database, path) = fresh_database("stale");
    let fence = active_run(&database);
    let wanted = tool("send-report", [1; 32]);
    let id = wanted.id;
    propose(&database, fence, wanted, event_id(), NOW).expect("propose");
    // Another worker took the lease over: the stored fence moved on.
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET fence = 2 WHERE id = ?1",
            params![fence.run.to_string()],
        )
        .expect("takeover");
    let events_before = count(&path, "SELECT count(*) FROM events");

    let moved = transition(
        &database,
        fence,
        id,
        OperationStatus::Dispatching,
        event_id(),
        NOW,
    );
    assert!(matches!(
        moved,
        Err(LedgerError::StaleFence {
            presented: 1,
            current: 2
        })
    ));
    let proposed = propose(
        &database,
        fence,
        tool("another-step", [3; 32]),
        event_id(),
        NOW,
    );
    assert!(matches!(proposed, Err(LedgerError::StaleFence { .. })));

    assert_eq!(count(&path, "SELECT count(*) FROM operations"), 1);
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM operations WHERE status = 'PROPOSED'"
        ),
        1
    );
    assert_eq!(count(&path, "SELECT count(*) FROM events"), events_before);
}

#[test]
fn writes_for_an_unknown_run_are_rejected() {
    let (database, _) = fresh_database("unknownrun");
    let fence = Fence {
        run: RunId::new(&mut SystemIds),
        value: 1,
    };
    assert!(matches!(
        propose(&database, fence, tool("s", [1; 32]), event_id(), NOW),
        Err(LedgerError::UnknownRun)
    ));
}
