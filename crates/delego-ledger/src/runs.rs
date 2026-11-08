//! Run lifecycle records (architecture.md §8.1, §8.8): creation, status changes, cancellation,
//! taint and user input.
//!
//! Invariants protected here:
//! - Status changes follow the run transition table of `delego-domain`, each with its event.
//! - Writes by the worker present the run's fence. The user's acts (asking to cancel, giving
//!   input, an authorised continuation) are not fenced: they do not come from a worker.
//! - Cancellation is a durable flag first; the run is closed later, by its worker or, when no
//!   worker holds it, by whoever claims it. Closing cancels exactly the operations that were
//!   never dispatched and lists the others; completed effects are not undone (§8.8).
//! - Taint only rises.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::operations::{Fence, OperationRecord, check_fence, read_operation};
use delego_domain::{
    EventId, OperationStatus, RunId, RunStatus, TaskId, Timestamp, WaitingReason, WorkspaceId,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// A run to create, with its task.
#[derive(Clone, Debug, PartialEq)]
pub struct NewRun {
    pub workspace: WorkspaceId,
    pub task: TaskId,
    pub run: RunId,
    pub owner: String,
    pub goal: String,
    pub acceptance: Value,
    /// Everything pinned at run start (§8.2), as the run engine defines it.
    pub pinned_config: Value,
    pub deadline_at: Option<Timestamp>,
}

/// A run as stored, with its task.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    pub id: String,
    pub workspace_id: String,
    pub goal: String,
    pub acceptance: Value,
    pub status: RunStatus,
    pub waiting_reason: Option<WaitingReason>,
    pub pinned_config: Value,
    pub tainted: bool,
    pub cancel_requested: bool,
    pub deadline_at: Option<Timestamp>,
    pub fence: i64,
}

/// What closing a run found: operations cancelled now, and those it could not cancel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Closure {
    pub cancelled: Vec<String>,
    pub succeeded: Vec<String>,
    pub unknown: Vec<String>,
    pub failed_or_denied: Vec<String>,
}

fn run_status(tx: &Transaction<'_>, run: RunId) -> Result<RunStatus, LedgerError> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM runs WHERE id = ?1",
            params![run.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    let status = status.ok_or(LedgerError::UnknownRun)?;
    RunStatus::parse(&status)
        .ok_or_else(|| LedgerError::InvalidOperation("stored run status".to_string()))
}

fn set_run_status(
    tx: &Transaction<'_>,
    run: RunId,
    to: RunStatus,
    waiting: Option<WaitingReason>,
) -> Result<RunStatus, LedgerError> {
    let from = run_status(tx, run)?;
    from.check_transition(to)
        .map_err(LedgerError::InvalidTransition)?;
    tx.execute(
        "UPDATE runs SET status = ?1, waiting_reason = ?2 WHERE id = ?3",
        params![
            to.as_str(),
            waiting.map(WaitingReason::as_str),
            run.to_string()
        ],
    )?;
    Ok(from)
}

fn run_event_kind(status: RunStatus) -> String {
    format!("run.{}", status.as_str().to_ascii_lowercase())
}

/// Creates a workspace, with its event `workspace.created`.
pub fn create_workspace(
    database: &Database,
    workspace: WorkspaceId,
    name: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let name = name.to_string();
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO workspaces (id, name, created_at) VALUES (?1, ?2, ?3)",
            params![workspace.to_string(), name, now.unix_millis()],
        )?;
        let payload = json!({ "workspace_id": workspace.to_string(), "name": name });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "workspace.created", &payload, now)?;
        Ok(())
    })
}

/// Creates the task and its run in QUEUED, with the event `run.created`.
pub fn create_run(
    database: &Database,
    new: NewRun,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                new.task.to_string(),
                new.workspace.to_string(),
                new.owner,
                new.goal,
                new.acceptance.to_string(),
                now.unix_millis()
            ],
        )?;
        tx.execute(
            "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, deadline_at, created_at)
             VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4, ?5)",
            params![
                new.run.to_string(),
                new.task.to_string(),
                new.pinned_config.to_string(),
                new.deadline_at.map(|t| t.unix_millis()),
                now.unix_millis()
            ],
        )?;
        let payload = json!({ "task_id": new.task.to_string(), "workspace_id": new.workspace.to_string() });
        append_with_payload(tx, event_id, StreamId::Run(new.run), "run.created", &payload, now)?;
        Ok(())
    })
}

/// QUEUED → ACTIVE for the worker that holds the lease. A run already ACTIVE (its previous
/// worker stopped) stays ACTIVE and nothing is recorded.
pub fn activate(
    database: &Database,
    fence: Fence,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        if run_status(tx, fence.run)? == RunStatus::Active {
            return Ok(());
        }
        set_run_status(tx, fence.run, RunStatus::Active, None)?;
        tx.execute(
            "UPDATE runs SET phase = 'ACTING' WHERE id = ?1",
            params![fence.run.to_string()],
        )?;
        let kind = run_event_kind(RunStatus::Active);
        append_with_payload(
            tx,
            event_id,
            StreamId::Run(fence.run),
            &kind,
            &json!({}),
            now,
        )?;
        Ok(())
    })
}

/// ACTIVE → WAITING for `reason`; `detail` says what the run waits for.
pub fn wait(
    database: &Database,
    fence: Fence,
    reason: WaitingReason,
    detail: Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        set_run_status(tx, fence.run, RunStatus::Waiting, Some(reason))?;
        let payload = json!({ "reason": reason.as_str(), "detail": detail });
        let kind = run_event_kind(RunStatus::Waiting);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(())
    })
}

/// WAITING → QUEUED: the authorised continuation (an approval was decided, an outcome was
/// reconciled, a retry delay passed). Not fenced: no worker holds a waiting run.
pub fn requeue(
    database: &Database,
    run: RunId,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        let from = set_run_status(tx, run, RunStatus::Queued, None)?;
        let payload = json!({ "from": from.as_str() });
        append_with_payload(
            tx,
            event_id,
            StreamId::Run(run),
            "run.requeued",
            &payload,
            now,
        )?;
        Ok(())
    })
}

/// ACTIVE → SUCCEEDED or FAILED. Only code reaches SUCCEEDED (completion checks, §8.9).
pub fn finish(
    database: &Database,
    fence: Fence,
    to: RunStatus,
    detail: Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    if !matches!(to, RunStatus::Succeeded | RunStatus::Failed) {
        return Err(LedgerError::InvalidOperation(format!(
            "a run finishes as SUCCEEDED or FAILED, not {}",
            to.as_str()
        )));
    }
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        set_run_status(tx, fence.run, to, None)?;
        let kind = run_event_kind(to);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &detail, now)?;
        Ok(())
    })
}

/// The user asks to cancel: a durable flag, recorded once (§8.8). The run's worker, or whoever
/// claims it next, closes it. Not fenced.
pub fn request_cancel(
    database: &Database,
    run: RunId,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        let status = run_status(tx, run)?;
        if status.is_terminal() {
            return Err(LedgerError::InvalidOperation(format!(
                "the run is already {}",
                status.as_str()
            )));
        }
        let changed = tx.execute(
            "UPDATE runs SET cancel_requested = 1 WHERE id = ?1 AND cancel_requested = 0",
            params![run.to_string()],
        )?;
        if changed > 0 {
            append_with_payload(
                tx,
                event_id,
                StreamId::Run(run),
                "run.cancel_requested",
                &json!({}),
                now,
            )?;
        }
        Ok(())
    })
}

/// Closes the fenced run as CANCELLED or EXPIRED: its never-dispatched operations become
/// CANCELLED; the others are listed, not changed. One event, `run.cancelled` or `run.expired`,
/// carries the lists.
pub fn close(
    database: &Database,
    fence: Fence,
    to: RunStatus,
    event_id: EventId,
    now: Timestamp,
) -> Result<Closure, LedgerError> {
    if !matches!(to, RunStatus::Cancelled | RunStatus::Expired) {
        return Err(LedgerError::InvalidOperation(format!(
            "a run closes as CANCELLED or EXPIRED, not {}",
            to.as_str()
        )));
    }
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        set_run_status(tx, fence.run, to, None)?;
        let mut closure = Closure::default();
        for operation in operations_in(tx, fence.run)? {
            match operation.status {
                OperationStatus::Proposed | OperationStatus::AwaitingApproval => {
                    operation
                        .status
                        .check_transition(OperationStatus::Cancelled)
                        .map_err(LedgerError::InvalidTransition)?;
                    tx.execute(
                        "UPDATE operations SET status = 'CANCELLED' WHERE id = ?1",
                        params![operation.id],
                    )?;
                    closure.cancelled.push(operation.id);
                }
                OperationStatus::Succeeded => closure.succeeded.push(operation.id),
                OperationStatus::Unknown | OperationStatus::Dispatching => {
                    closure.unknown.push(operation.id);
                }
                OperationStatus::Failed | OperationStatus::Denied => {
                    closure.failed_or_denied.push(operation.id);
                }
                OperationStatus::Cancelled => closure.cancelled.push(operation.id),
            }
        }
        let payload = json!({
            "cancelled_operations": closure.cancelled,
            "succeeded_operations": closure.succeeded,
            "unknown_operations": closure.unknown,
            "failed_or_denied_operations": closure.failed_or_denied,
        });
        let kind = run_event_kind(to);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(closure)
    })
}

/// Marks the run tainted (monotonic). Returns whether it changed; only a change is recorded.
pub fn taint(
    database: &Database,
    fence: Fence,
    source: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let source = source.to_string();
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        let changed = tx.execute(
            "UPDATE runs SET taint = 1 WHERE id = ?1 AND taint = 0",
            params![fence.run.to_string()],
        )?;
        if changed > 0 {
            let payload = json!({ "source": source });
            append_with_payload(
                tx,
                event_id,
                StreamId::Run(fence.run),
                "run.tainted",
                &payload,
                now,
            )?;
        }
        Ok(changed > 0)
    })
}

/// A fenced run event with a payload, for records that change no state (context manifests).
pub fn record_run_event(
    database: &Database,
    fence: Fence,
    kind: &str,
    payload: Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let kind = kind.to_string();
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(())
    })
}

/// The user's answer to the question of step `step_key`; the run, WAITING(USER_INPUT), is
/// queued again in the same transaction. Not fenced.
pub fn provide_input(
    database: &Database,
    run: RunId,
    step_key: &str,
    answer: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let (step_key, answer) = (step_key.to_string(), answer.to_string());
    database.writer().transact(move |tx| {
        let waiting: Option<String> = tx
            .query_row(
                "SELECT waiting_reason FROM runs WHERE id = ?1",
                params![run.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(LedgerError::UnknownRun)?;
        if waiting.as_deref() != Some(WaitingReason::UserInput.as_str()) {
            return Err(LedgerError::InvalidOperation(
                "the run is not waiting for input".to_string(),
            ));
        }
        set_run_status(tx, run, RunStatus::Queued, None)?;
        let payload = json!({ "step_key": step_key, "answer": answer });
        append_with_payload(
            tx,
            event_id,
            StreamId::Run(run),
            "run.input_provided",
            &payload,
            now,
        )?;
        Ok(())
    })
}

// --- Reads. ---

/// The run with its task.
pub fn run(connection: &Connection, run: RunId) -> Result<Option<RunRecord>, LedgerError> {
    type Row = (
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        i64,
        i64,
        Option<i64>,
        i64,
    );
    let row: Option<Row> = connection
        .query_row(
            "SELECT r.id, t.workspace_id, t.goal, t.acceptance_json, r.status, r.waiting_reason,
                    r.pinned_config_json, r.taint, r.cancel_requested, r.deadline_at, r.fence
             FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
            params![run.to_string()],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            },
        )
        .optional()?;
    let Some((
        id,
        workspace_id,
        goal,
        acceptance,
        status,
        waiting,
        pinned,
        taint,
        cancel,
        deadline,
        fence,
    )) = row
    else {
        return Ok(None);
    };
    let corrupt = |what: &str| LedgerError::InvalidOperation(format!("stored run {what}"));
    Ok(Some(RunRecord {
        id,
        workspace_id,
        goal,
        acceptance: serde_json::from_str(&acceptance).map_err(|_| corrupt("acceptance"))?,
        status: RunStatus::parse(&status).ok_or_else(|| corrupt("status"))?,
        waiting_reason: waiting
            .map(|reason| WaitingReason::parse(&reason).ok_or_else(|| corrupt("waiting reason")))
            .transpose()?,
        pinned_config: serde_json::from_str(&pinned).map_err(|_| corrupt("configuration"))?,
        tainted: taint == 1,
        cancel_requested: cancel == 1,
        deadline_at: deadline.map(Timestamp::from_unix_millis),
        fence,
    }))
}

fn operations_in(connection: &Connection, run: RunId) -> Result<Vec<OperationRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT id, run_id, step_key, kind, digest, status, idempotency_key, receipt_ref, created_at
         FROM operations WHERE run_id = ?1 ORDER BY created_at, id",
    )?;
    let rows = statement.query_map(params![run.to_string()], read_operation)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The run's operations, oldest first.
pub fn operations_of(
    connection: &Connection,
    run: RunId,
) -> Result<Vec<OperationRecord>, LedgerError> {
    operations_in(connection, run)
}

/// The answer the user gave for step `step_key`, if any.
pub fn input_for(
    connection: &Connection,
    run: RunId,
    step_key: &str,
) -> Result<Option<String>, LedgerError> {
    let body: Option<String> = connection
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'run.input_provided'
               AND json_extract(CAST(p.body AS TEXT), '$.step_key') = ?2
             ORDER BY e.gseq DESC LIMIT 1",
            params![run.to_string(), step_key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|payload| payload["answer"].as_str().map(str::to_string)))
}

/// Runs a worker should drive now: queued, active (their worker may have stopped; the lease
/// decides), or not finished with a cancel request.
pub fn runnable_runs(connection: &Connection) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT id FROM runs
         WHERE status IN ('QUEUED', 'ACTIVE')
            OR (cancel_requested = 1 AND status = 'WAITING')
         ORDER BY created_at, id",
    )?;
    let rows = statement.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// One run as a list shows it (M3 T3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSummaryRecord {
    pub id: String,
    pub goal: String,
    pub status: RunStatus,
    pub waiting_reason: Option<WaitingReason>,
    pub cancel_requested: bool,
    pub created_at: Timestamp,
}

/// Every unfinished run, however old, and the `finished` most recent finished runs, newest
/// first: what a window that opens shows (M3 T3.3). Unfinished runs are never left out, so a
/// reopened window always finds the runs still going.
pub fn recent_runs(
    connection: &Connection,
    finished: u32,
) -> Result<Vec<RunSummaryRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT r.id, t.goal, r.status, r.waiting_reason, r.cancel_requested, r.created_at
         FROM runs r JOIN tasks t ON t.id = r.task_id
         WHERE r.status IN ('QUEUED', 'ACTIVE', 'WAITING')
            OR r.id IN (SELECT id FROM runs
                        WHERE status IN ('SUCCEEDED', 'FAILED', 'CANCELLED', 'EXPIRED')
                        ORDER BY created_at DESC, id DESC LIMIT ?1)
         ORDER BY r.created_at DESC, r.id DESC",
    )?;
    type Row = (String, String, String, Option<String>, i64, i64);
    let rows = statement.query_map(params![finished], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        ))
    })?;
    let corrupt = |what: &str| LedgerError::InvalidOperation(format!("stored run {what}"));
    let mut runs = Vec::new();
    for row in rows {
        let (id, goal, status, waiting, cancel, created): Row = row?;
        runs.push(RunSummaryRecord {
            id,
            goal,
            status: RunStatus::parse(&status).ok_or_else(|| corrupt("status"))?,
            waiting_reason: waiting
                .map(|reason| {
                    WaitingReason::parse(&reason).ok_or_else(|| corrupt("waiting reason"))
                })
                .transpose()?,
            cancel_requested: cancel == 1,
            created_at: Timestamp::from_unix_millis(created),
        });
    }
    Ok(runs)
}

/// Runs waiting for `reason`.
pub fn runs_waiting(
    connection: &Connection,
    reason: WaitingReason,
) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT id FROM runs WHERE status = 'WAITING' AND waiting_reason = ?1 ORDER BY created_at, id",
    )?;
    let rows = statement.query_map(params![reason.as_str()], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The latest event of `stream` whose kind is one of `kinds`: (kind, created_at, payload).
pub fn last_stream_event(
    connection: &Connection,
    stream: &StreamId,
    kinds: &[&str],
) -> Result<Option<(String, Timestamp, Option<Value>)>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT e.kind, e.created_at, CAST(p.body AS TEXT) FROM events e
         LEFT JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1 ORDER BY e.gseq DESC",
    )?;
    let mut rows = statement.query(params![stream.as_text()])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        if kinds.contains(&kind.as_str()) {
            let created_at: i64 = row.get(1)?;
            let body: Option<String> = row.get(2)?;
            let payload = body.and_then(|text| serde_json::from_str(&text).ok());
            return Ok(Some((
                kind,
                Timestamp::from_unix_millis(created_at),
                payload,
            )));
        }
    }
    Ok(None)
}

/// One event as clients see it: its place, kind and payload (if still stored).
#[derive(Clone, Debug, PartialEq)]
pub struct EventWithPayload {
    pub gseq: i64,
    pub seq: i64,
    pub kind: String,
    pub payload: Option<Value>,
}

/// The events of `stream` after global sequence `after_gseq`, oldest first.
pub fn stream_events(
    connection: &Connection,
    stream: &StreamId,
    after_gseq: i64,
) -> Result<Vec<EventWithPayload>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT e.gseq, e.seq, e.kind, CAST(p.body AS TEXT) FROM events e
         LEFT JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1 AND e.gseq > ?2 ORDER BY e.gseq",
    )?;
    let rows = statement.query_map(params![stream.as_text(), after_gseq], |r| {
        let body: Option<String> = r.get(3)?;
        Ok(EventWithPayload {
            gseq: r.get(0)?,
            seq: r.get(1)?,
            kind: r.get(2)?,
            payload: body.and_then(|text| serde_json::from_str(&text).ok()),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What Core needs to know about one approval.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalState {
    pub run_id: String,
    /// The action digest the approval binds to, lowercase hexadecimal. Set once when the
    /// approval is created and never changed.
    pub digest: String,
    pub decision: Option<String>,
    pub expires_at: Timestamp,
}

/// The run an approval belongs to, its decision if one was made, and its expiry.
pub fn approval_state(
    connection: &Connection,
    approval: delego_domain::ApprovalId,
) -> Result<Option<ApprovalState>, LedgerError> {
    Ok(connection
        .query_row(
            "SELECT o.run_id, a.decision, a.expires_at, a.digest FROM approvals a
             JOIN operations o ON o.id = a.operation_id WHERE a.id = ?1",
            params![approval.to_string()],
            |r| {
                Ok(ApprovalState {
                    run_id: r.get(0)?,
                    digest: crate::digest::hex_lower(&r.get::<_, Vec<u8>>(3)?),
                    decision: r.get(1)?,
                    expires_at: Timestamp::from_unix_millis(r.get(2)?),
                })
            },
        )
        .optional()?)
}

/// The oldest workspace, if any.
pub fn first_workspace(connection: &Connection) -> Result<Option<String>, LedgerError> {
    Ok(connection
        .query_row(
            "SELECT id FROM workspaces ORDER BY created_at, id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
}
