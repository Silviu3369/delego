//! Leases and fencing (M1 T1.5): exactly one winner when workers race, takeover of an expired
//! lease with a higher fence, and the old worker's writes rejected.

use delego_domain::{
    Clock, EventId, OperationId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    Ledger, LedgerError, NewEvent, NewOperation, OperationKind, StreamId, claim, propose, release,
    renew,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

const T0: i64 = 1_793_500_000_000;
const LEASE_MS: i64 = 1_000;

fn at(offset_ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(T0 + offset_ms)
}

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        at(0)
    }
}

fn fresh_path(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "leases-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("delego.db")
}

fn event_id() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A QUEUED run without a lease, fence 0, created through the ledger.
fn queued_run(database: &Database) -> RunId {
    let (workspace, task, run) = (
        WorkspaceId::new(&mut SystemIds),
        TaskId::new(&mut SystemIds),
        RunId::new(&mut SystemIds),
    );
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
                created_at: at(0),
            },
            move |tx| {
                tx.execute("INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)", params![w])?;
                tx.execute(
                    "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at) VALUES (?1, ?2, 'o', 'g', '{}', 1)",
                    params![t, w],
                )?;
                tx.execute(
                    "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at) VALUES (?1, ?2, 'QUEUED', 'PREPARING', '{}', 0, 1)",
                    params![r, t],
                )?;
                Ok(())
            },
        )
        .expect("run");
    run
}

fn lease_row(path: &Path, run: RunId) -> (Option<String>, Option<i64>, i64) {
    Connection::open(path)
        .expect("raw")
        .query_row(
            "SELECT lease_owner, lease_expires_at, fence FROM runs WHERE id = ?1",
            params![run.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("row")
}

fn tool_step(step: &str) -> NewOperation {
    NewOperation {
        id: OperationId::new(&mut SystemIds),
        step_key: step.to_string(),
        kind: OperationKind::Tool,
        digest: Some([1; 32]),
        tool: None,
    }
}

#[test]
fn a_free_run_is_claimed_and_its_fence_increases() {
    let path = fresh_path("claim");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    let lease = claim(&database, run, "worker-a", at(0), LEASE_MS, event_id())
        .expect("claim")
        .expect("free run");
    assert_eq!(
        (lease.owner.as_str(), lease.fence, lease.expires_at),
        ("worker-a", 1, at(LEASE_MS))
    );
    assert_eq!(
        lease_row(&path, run),
        (Some("worker-a".into()), Some(T0 + LEASE_MS), 1)
    );
}

#[test]
fn a_held_lease_cannot_be_claimed_by_another_worker() {
    let path = fresh_path("held");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    claim(&database, run, "worker-a", at(0), LEASE_MS, event_id())
        .expect("claim")
        .expect("first");
    assert_eq!(
        claim(
            &database,
            run,
            "worker-b",
            at(LEASE_MS),
            LEASE_MS,
            event_id()
        )
        .expect("claim"),
        None,
        "valid until expires_at inclusive"
    );
    assert_eq!(lease_row(&path, run).2, 1, "fence unchanged");
}

#[test]
fn two_workers_racing_for_a_run_produce_exactly_one_owner() {
    let path = fresh_path("race");
    let setup = Database::open(&path, &FixedClock).expect("open");
    let runs: Vec<RunId> = (0..20).map(|_| queued_run(&setup)).collect();
    drop(setup);
    // Two database handles: two writer threads and two connections, like two worker processes.
    let a = Arc::new(Database::open(&path, &FixedClock).expect("a"));
    let b = Arc::new(Database::open(&path, &FixedClock).expect("b"));
    for run in runs {
        let barrier = Arc::new(Barrier::new(2));
        let racers: Vec<_> = [("worker-a", Arc::clone(&a)), ("worker-b", Arc::clone(&b))]
            .into_iter()
            .map(|(owner, database)| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    claim(&database, run, owner, at(0), LEASE_MS, event_id()).expect("claim")
                })
            })
            .collect();
        let winners: Vec<_> = racers
            .into_iter()
            .filter_map(|racer| racer.join().expect("thread"))
            .collect();
        assert_eq!(winners.len(), 1, "exactly one owner for {run}");
        assert_eq!(lease_row(&path, run).2, 1, "one claim, one fence increase");
    }
}

#[test]
fn an_expired_lease_is_taken_over_and_the_old_workers_writes_fail() {
    let path = fresh_path("takeover");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    let old = claim(&database, run, "worker-a", at(0), LEASE_MS, event_id())
        .expect("claim")
        .expect("a");
    propose(
        &database,
        old.fence(),
        tool_step("before"),
        event_id(),
        at(10),
    )
    .expect("a writes while it owns the run");

    // Worker A stalls past its expiry; worker B takes over with a higher fence.
    let new = claim(
        &database,
        run,
        "worker-b",
        at(LEASE_MS + 1),
        LEASE_MS,
        event_id(),
    )
    .expect("claim")
    .expect("expired lease is free");
    assert_eq!(new.fence, old.fence + 1);

    let stale_write = propose(
        &database,
        old.fence(),
        tool_step("after"),
        event_id(),
        at(LEASE_MS + 2),
    );
    assert!(matches!(
        stale_write,
        Err(LedgerError::StaleFence {
            presented: 1,
            current: 2
        })
    ));
    assert!(matches!(
        renew(&database, &old, at(LEASE_MS + 2), LEASE_MS),
        Err(LedgerError::LeaseLost)
    ));
    assert!(matches!(
        release(&database, &old, at(LEASE_MS + 2), event_id()),
        Err(LedgerError::LeaseLost)
    ));

    propose(
        &database,
        new.fence(),
        tool_step("after"),
        event_id(),
        at(LEASE_MS + 3),
    )
    .expect("b writes");
    assert_eq!(lease_row(&path, run).0, Some("worker-b".to_string()));
}

#[test]
fn renewal_extends_a_held_lease_and_fails_once_it_has_expired() {
    let path = fresh_path("renew");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    let lease = claim(&database, run, "worker-a", at(0), LEASE_MS, event_id())
        .expect("claim")
        .expect("a");
    let renewed = renew(&database, &lease, at(500), LEASE_MS).expect("renew before expiry");
    assert_eq!(renewed.expires_at, at(1_500));
    assert_eq!(renewed.fence, lease.fence, "renewal keeps the fence");
    // Nobody took the run over, but the lease ran out: the worker must claim again.
    assert!(matches!(
        renew(&database, &renewed, at(1_501), LEASE_MS),
        Err(LedgerError::LeaseLost)
    ));
}

#[test]
fn a_released_lease_can_be_claimed_at_once() {
    let path = fresh_path("release");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    let lease = claim(&database, run, "worker-a", at(0), LEASE_MS, event_id())
        .expect("claim")
        .expect("a");
    release(&database, &lease, at(100), event_id()).expect("release");
    assert_eq!(lease_row(&path, run), (None, None, 1));
    let next = claim(&database, run, "worker-b", at(101), LEASE_MS, event_id())
        .expect("claim")
        .expect("free");
    assert_eq!(next.fence, 2);
    let kinds: Vec<String> = {
        let connection = Connection::open(&path).expect("raw");
        let mut statement = connection
            .prepare("SELECT kind FROM events WHERE stream_id = ?1 ORDER BY seq")
            .expect("prepare");
        statement
            .query_map(params![run.to_string()], |r| r.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    };
    assert_eq!(
        kinds,
        [
            "run.created",
            "run.lease_claimed",
            "run.lease_released",
            "run.lease_claimed"
        ]
    );
}

#[test]
fn invalid_claims_are_refused() {
    let path = fresh_path("invalid");
    let database = Database::open(&path, &FixedClock).expect("open");
    let run = queued_run(&database);
    assert!(matches!(
        claim(&database, run, "", at(0), LEASE_MS, event_id()),
        Err(LedgerError::InvalidLease(_))
    ));
    assert!(matches!(
        claim(&database, run, "w", at(0), 0, event_id()),
        Err(LedgerError::InvalidLease(_))
    ));
    assert!(matches!(
        claim(
            &database,
            RunId::new(&mut SystemIds),
            "w",
            at(0),
            LEASE_MS,
            event_id()
        ),
        Err(LedgerError::UnknownRun)
    ));
}
