//! Operations: one durable record per step of a run that talks to a model or a tool
//! (architecture.md §8.3–§8.6).
//!
//! Invariants protected here:
//! - One operation per (run, step): asking again for the same step returns the same operation,
//!   so a replay after a crash never creates a second one (and so never dispatches twice).
//! - The idempotency key is derived from the operation id, so every attempt of the operation
//!   sends the same key.
//! - Status changes follow the transition table of `delego-domain`.
//! - Every write presents the run's fence and is rejected if a newer lease exists (T1.5): a
//!   worker whose lease was taken over cannot change anything.
//! - Every change is committed together with its event.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{EventId, OperationId, OperationStatus, RunId, Timestamp};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;

/// The proof a worker holds that it owns a run: the fence value of its lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    pub run: RunId,
    pub value: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Model,
    Tool,
}

impl OperationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            OperationKind::Model => "MODEL",
            OperationKind::Tool => "TOOL",
        }
    }
}

/// An operation as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationRecord {
    pub id: String,
    pub run_id: String,
    pub step_key: String,
    pub kind: String,
    pub digest: Option<Vec<u8>>,
    pub status: OperationStatus,
    pub idempotency_key: String,
    pub receipt_ref: Option<String>,
    pub created_at: i64,
}

/// The operation a step wants: its id (used only if the step has none yet), kind and digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOperation {
    pub id: OperationId,
    pub step_key: String,
    pub kind: OperationKind,
    /// The action digest; required for tool operations.
    pub digest: Option<[u8; 32]>,
    /// Which tool, for the audit trail: recorded in `operation.proposed` (M2 T2.16), so a run's
    /// events say which tools it used and at which side-effect class.
    pub tool: Option<ToolIdentity>,
}

/// A tool as the audit trail names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolIdentity {
    pub id: String,
    pub version: String,
    pub class: delego_domain::SideEffectClass,
}

/// What [`propose`] found or made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub operation: OperationRecord,
    /// False when the step already had its operation (a replay).
    pub created: bool,
}

/// The idempotency key every attempt of the operation sends, where the target supports one.
pub fn idempotency_key(operation: OperationId) -> String {
    format!("delego-op-{operation}")
}

/// The operation of step `step_key` of the fenced run, created in PROPOSED the first time.
///
/// A replay of the same step returns the existing operation and records nothing. A replay that
/// proposes a different action for the same step (another kind or digest) is refused: a step has
/// exactly one action.
pub fn propose(
    database: &Database,
    fence: Fence,
    wanted: NewOperation,
    event_id: EventId,
    now: Timestamp,
) -> Result<Proposal, LedgerError> {
    if wanted.kind == OperationKind::Tool && wanted.digest.is_none() {
        return Err(LedgerError::InvalidOperation(
            "a tool operation needs its action digest".to_string(),
        ));
    }
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        let NewOperation {
            id: new_id,
            step_key,
            kind,
            digest,
            tool,
        } = wanted;
        if let Some(existing) = find_by_step(tx, fence.run, &step_key)? {
            if existing.kind != kind.as_str() || existing.digest != digest.map(|d| d.to_vec()) {
                return Err(LedgerError::StepConflict { step_key });
            }
            return Ok(Proposal {
                operation: existing,
                created: false,
            });
        }
        let record = OperationRecord {
            id: new_id.to_string(),
            run_id: fence.run.to_string(),
            step_key,
            kind: kind.as_str().to_string(),
            digest: digest.map(|d| d.to_vec()),
            status: OperationStatus::Proposed,
            idempotency_key: idempotency_key(new_id),
            receipt_ref: None,
            created_at: now.unix_millis(),
        };
        tx.execute(
            "INSERT INTO operations (id, run_id, step_key, kind, digest, status, idempotency_key, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                record.id,
                record.run_id,
                record.step_key,
                record.kind,
                record.digest,
                record.status.as_str(),
                record.idempotency_key,
                record.created_at
            ],
        )?;
        let mut payload = json!({
            "operation_id": record.id,
            "step_key": record.step_key,
            "kind": record.kind
        });
        if let Some(tool) = tool {
            payload["tool"] = json!({
                "id": tool.id,
                "version": tool.version,
                "class": format!("{:?}", tool.class),
            });
        }
        let run = StreamId::Run(fence.run);
        append_with_payload(tx, event_id, run, "operation.proposed", &payload, now)?;
        Ok(Proposal {
            operation: record,
            created: true,
        })
    })
}

/// Moves an operation of the fenced run to `to`, if the transition table allows it, and records
/// the event. A forbidden transition, an operation of another run or a stale fence changes
/// nothing.
pub fn transition(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    to: OperationStatus,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        check_fence(tx, fence)?;
        let mut record = find_by_id(tx, operation)?.ok_or(LedgerError::UnknownOperation)?;
        if record.run_id != fence.run.to_string() {
            return Err(LedgerError::UnknownOperation);
        }
        record
            .status
            .check_transition(to)
            .map_err(LedgerError::InvalidTransition)?;
        tx.execute(
            "UPDATE operations SET status = ?1 WHERE id = ?2",
            params![to.as_str(), record.id],
        )?;
        record.status = to;
        let kind = format!("operation.{}", to.as_str().to_ascii_lowercase());
        let payload = json!({ "operation_id": record.id });
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(record)
    })
}

/// The run must exist and its stored fence must equal the presented one.
pub(crate) fn check_fence(tx: &Transaction<'_>, fence: Fence) -> Result<(), LedgerError> {
    let stored: Option<i64> = tx
        .query_row(
            "SELECT fence FROM runs WHERE id = ?1",
            params![fence.run.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    match stored {
        None => Err(LedgerError::UnknownRun),
        Some(current) if current == fence.value => Ok(()),
        Some(current) => Err(LedgerError::StaleFence {
            presented: fence.value,
            current,
        }),
    }
}

const COLUMNS: &str =
    "id, run_id, step_key, kind, digest, status, idempotency_key, receipt_ref, created_at";

pub(crate) fn read_operation(
    row: &delego_storage::rusqlite::Row<'_>,
) -> delego_storage::rusqlite::Result<OperationRecord> {
    let status: String = row.get(5)?;
    Ok(OperationRecord {
        id: row.get(0)?,
        run_id: row.get(1)?,
        step_key: row.get(2)?,
        kind: row.get(3)?,
        digest: row.get(4)?,
        // The CHECK constraint only admits domain names, so parsing cannot fail on a valid row.
        status: OperationStatus::parse(&status).unwrap_or(OperationStatus::Unknown),
        idempotency_key: row.get(6)?,
        receipt_ref: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn find_by_step(
    tx: &Transaction<'_>,
    run: RunId,
    step_key: &str,
) -> Result<Option<OperationRecord>, LedgerError> {
    Ok(tx
        .query_row(
            &format!("SELECT {COLUMNS} FROM operations WHERE run_id = ?1 AND step_key = ?2"),
            params![run.to_string(), step_key],
            read_operation,
        )
        .optional()?)
}

pub(crate) fn find_by_id(
    connection: &Connection,
    id: OperationId,
) -> Result<Option<OperationRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM operations WHERE id = ?1"),
            params![id.to_string()],
            read_operation,
        )
        .optional()?)
}
