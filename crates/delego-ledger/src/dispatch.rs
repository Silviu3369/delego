//! Ledger records of the dispatch protocol (architecture.md §8.3 steps 4–13, §8.5): policy
//! decisions, approvals, attempts, receipts and grants.
//!
//! Invariants protected here:
//! - Every write by a worker presents the run's fence; a stale fence changes nothing.
//! - Every change is committed with its event; a decision or receipt is the event's payload, so
//!   the event's hash covers it.
//! - An approval is consumed in the same transaction as the operation's move to DISPATCHING, and
//!   only if it is approved, unconsumed, unexpired, for this operation's digest and for this
//!   policy version (ADR-012). Consumed once, never again.
//! - An operation waiting for approval is dispatched only by consuming an approval.
//! - A DISPATCHING operation always has exactly one open attempt: a retry ends one attempt and
//!   opens the next in the same transaction. So after a crash an open attempt means the outcome
//!   is unknown, and there is no in-between state.
//! - The receipt is committed with the operation's terminal status; a replay reads it back
//!   instead of dispatching again.

use crate::events::{self, LedgerError, NewEvent, StreamId};
use crate::operations::{Fence, OperationRecord, check_fence, find_by_id};
use crate::runs::set_run_status;
use delego_domain::{
    ApprovalId, AttemptId, ConnectionId, DataClass, EventId, GrantId, OperationId, OperationStatus,
    RunId, RunStatus, Timestamp, WaitingReason, WorkspaceId,
};
use delego_policy::{
    ApprovalDecision, ApprovalReason, ApprovalRecord, Basis, BoundRule, Decision, DenyReason,
    Grant, POLICY_VERSION, ParamBound,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const JSON: &str = "application/json";

/// A pending approval to create when policy asks for one.
#[derive(Clone, Debug, PartialEq)]
pub struct NewApproval {
    pub id: ApprovalId,
    pub expires_at: Timestamp,
    /// Exactly what the user is asked to authorise (architecture.md §8.3 step 7): tool,
    /// operation, class, destination, account, canonical arguments, action digest. Stored with
    /// the request, so the approval screen shows what the digest covers.
    pub subject: Value,
}

/// An approval waiting for the user's decision.
#[derive(Clone, Debug, PartialEq)]
pub struct PendingApproval {
    pub approval_id: String,
    /// Why the policy asked for it (`SIDE_EFFECT`, `TAINTED_EGRESS`), from the decision.
    pub reason: Option<String>,
    /// The action digest the approval binds to, lowercase hexadecimal.
    pub digest: String,
    pub run_id: String,
    pub operation_id: String,
    pub expires_at: Timestamp,
    pub subject: Value,
}

/// An attempt as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptRecord {
    pub id: String,
    pub operation_id: String,
    pub n: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub outcome: Option<String>,
    pub error_class: Option<String>,
}

/// How one attempt ended.
#[derive(Clone, Debug, PartialEq)]
pub enum AttemptResult {
    /// The effect happened; the operation succeeds with this receipt.
    Succeeded { receipt: Value },
    /// The effect certainly did not happen and will not; the operation fails. `reason` is the
    /// tool's own words, if it gave any: recorded with the failure and shown to the model
    /// (M2 T2.14 follow-up), so it must never hold a secret.
    Failed {
        error_class: String,
        reason: Option<String>,
    },
    /// The effect did not happen; attempt `next` opens in the same transaction and the status
    /// stays DISPATCHING. Only for a DISPATCHING operation.
    Retry {
        error_class: String,
        next: AttemptId,
    },
    /// The effect may or may not have happened; the operation becomes (or stays) UNKNOWN.
    Unknown { error_class: String },
    /// The effect certainly did not happen and the account must be fixed (its token is not
    /// stored, or the service refused it before writing anything): the operation waits for its
    /// account, with no attempt open (ADR-033). Only for a DISPATCHING operation: an UNKNOWN
    /// one never waits for its account, since its first outcome is not known. `reason` is the
    /// tool's own words, never a secret.
    AccountRequired {
        error_class: String,
        reason: Option<String>,
    },
}

/// What a reconciliation query established for an UNKNOWN operation.
#[derive(Clone, Debug, PartialEq)]
pub enum Settlement {
    Happened { receipt: Value },
    DidNotHappen,
}

fn basis_json(basis: Basis) -> Value {
    match basis {
        Basis::ClassDefault => json!({ "kind": "CLASS_DEFAULT" }),
        Basis::Grant(id) => json!({ "kind": "GRANT", "grant_id": id.to_string() }),
        Basis::Approval(id) => json!({ "kind": "APPROVAL", "approval_id": id.to_string() }),
    }
}

fn deny_reason_name(reason: DenyReason) -> &'static str {
    match reason {
        DenyReason::DestructiveAction => "DESTRUCTIVE_ACTION",
        DenyReason::OutsideWorkspace => "OUTSIDE_WORKSPACE",
        DenyReason::OutsideEnvelope => "OUTSIDE_ENVELOPE",
        DenyReason::BudgetExhausted => "BUDGET_EXHAUSTED",
        DenyReason::SecretData => "SECRET_DATA",
        DenyReason::Revoked => "REVOKED",
        DenyReason::UserDenied => "USER_DENIED",
        DenyReason::ToolDisabled => "TOOL_DISABLED",
        DenyReason::ToolChanged => "TOOL_CHANGED",
    }
}

fn approval_reason_name(reason: ApprovalReason) -> &'static str {
    match reason {
        ApprovalReason::SideEffect => "SIDE_EFFECT",
        ApprovalReason::TaintedEgress => "TAINTED_EGRESS",
    }
}

/// The decision as it is stored in its event's payload.
pub fn decision_json(decision: &Decision) -> Value {
    match decision {
        Decision::Allow {
            basis,
            policy_version,
        } => {
            json!({ "decision": "ALLOW", "basis": basis_json(*basis), "policy_version": policy_version })
        }
        Decision::RequireApproval {
            reason,
            policy_version,
        } => json!({
            "decision": "REQUIRE_APPROVAL",
            "reason": approval_reason_name(*reason),
            "policy_version": policy_version
        }),
        Decision::Deny {
            reason,
            policy_version,
        } => json!({
            "decision": "DENY",
            "reason": deny_reason_name(*reason),
            "policy_version": policy_version
        }),
    }
}

/// `payload` with the id of the operation it is about, so every operation event names its
/// operation.
fn for_operation(operation_id: &str, mut payload: Value) -> Value {
    if let Value::Object(members) = &mut payload {
        members.insert(
            "operation_id".to_string(),
            Value::String(operation_id.to_string()),
        );
    }
    payload
}

/// Appends `kind` to `stream` with `payload` as its payload, inside the caller's transaction.
pub(crate) fn append_with_payload(
    tx: &Transaction<'_>,
    id: EventId,
    stream: StreamId,
    kind: &str,
    payload: &Value,
    now: Timestamp,
) -> Result<String, LedgerError> {
    let body = payload.to_string().into_bytes();
    let hash: [u8; 32] = Sha256::digest(&body).into();
    let event_id = id.to_string();
    events::append(
        tx,
        &NewEvent {
            id,
            stream,
            kind: kind.to_string(),
            schema_version: 1,
            causation_id: None,
            correlation_id: None,
            payload_ref: Some(event_id.clone()),
            payload_hash: Some(hash),
            created_at: now,
        },
    )?;
    tx.execute(
        "INSERT INTO payloads (id, sha256, media_type, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![event_id, hash.to_vec(), JSON, body, now.unix_millis()],
    )?;
    Ok(event_id)
}

/// Records one event with `payload` in the workspace's own stream, for changes that belong to
/// no run: a document added, a skill imported or enabled (M2 T2.16). The change itself is
/// already committed; the event says what it was.
pub fn record_workspace_event(
    database: &Database,
    workspace: delego_domain::WorkspaceId,
    kind: &str,
    payload: &Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let (kind, payload) = (kind.to_string(), payload.clone());
    database
        .writer()
        .transact(move |tx| append_workspace_event(tx, workspace, &kind, &payload, event_id, now))
}

/// [`record_workspace_event`] inside the caller's transaction: the change and its event are both
/// committed, or neither.
pub fn append_workspace_event(
    tx: &Transaction<'_>,
    workspace: delego_domain::WorkspaceId,
    kind: &str,
    payload: &Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let stream = StreamId::Workspace(workspace);
    append_with_payload(tx, event_id, stream, kind, payload, now)?;
    Ok(())
}

/// The fenced run's operation, or `UnknownOperation`.
fn owned_operation(
    tx: &Transaction<'_>,
    fence: Fence,
    operation: OperationId,
) -> Result<OperationRecord, LedgerError> {
    check_fence(tx, fence)?;
    let record = find_by_id(tx, operation)?.ok_or(LedgerError::UnknownOperation)?;
    if record.run_id != fence.run.to_string() {
        return Err(LedgerError::UnknownOperation);
    }
    Ok(record)
}

fn set_status(
    tx: &Transaction<'_>,
    record: &mut OperationRecord,
    to: OperationStatus,
) -> Result<(), LedgerError> {
    record
        .status
        .check_transition(to)
        .map_err(LedgerError::InvalidTransition)?;
    tx.execute(
        "UPDATE operations SET status = ?1 WHERE id = ?2",
        params![to.as_str(), record.id],
    )?;
    record.status = to;
    Ok(())
}

fn status_event_kind(status: OperationStatus) -> String {
    format!("operation.{}", status.as_str().to_ascii_lowercase())
}

/// Records a policy decision taken before dispatch (step 5) and its effect on a PROPOSED
/// operation, in one transaction with one event whose payload is the decision:
///
/// - Allow: the operation stays PROPOSED; event `policy.allowed`.
/// - RequireApproval: AWAITING_APPROVAL, and the pending `approval` is created against the
///   operation's digest; event `operation.awaiting_approval`.
/// - Deny: DENIED; event `operation.denied`. Also accepted for an operation awaiting approval
///   (step 9: revoked, denied by the user).
pub fn record_decision(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    decision: Decision,
    approval: Option<NewApproval>,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        let mut payload = decision_json(&decision);
        let kind = match (&decision, record.status) {
            (Decision::Allow { .. }, OperationStatus::Proposed) => "policy.allowed".to_string(),
            (Decision::RequireApproval { policy_version, .. }, OperationStatus::Proposed) => {
                let approval = approval.ok_or_else(|| {
                    LedgerError::InvalidOperation(
                        "an approval request needs an approval id and expiry".to_string(),
                    )
                })?;
                tx.execute(
                    "INSERT INTO approvals (id, operation_id, digest, policy_version, created_at, expires_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        approval.id.to_string(),
                        record.id,
                        record.digest,
                        policy_version,
                        now.unix_millis(),
                        approval.expires_at.unix_millis()
                    ],
                )?;
                set_status(tx, &mut record, OperationStatus::AwaitingApproval)?;
                payload["approval_id"] = Value::String(approval.id.to_string());
                payload["subject"] = approval.subject;
                status_event_kind(OperationStatus::AwaitingApproval)
            }
            (
                Decision::Deny { .. },
                OperationStatus::Proposed | OperationStatus::AwaitingApproval,
            ) => {
                set_status(tx, &mut record, OperationStatus::Denied)?;
                status_event_kind(OperationStatus::Denied)
            }
            (_, status) => {
                return Err(LedgerError::InvalidOperation(format!(
                    "decision {} cannot be recorded for an operation in {}",
                    payload["decision"],
                    status.as_str()
                )));
            }
        };
        let payload = for_operation(&record.id, payload);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(record)
    })
}

/// Closes an operation awaiting approval whose approval can no longer be used (expired, or
/// never given before the deadline): DENIED, with `reason` in the event payload.
pub fn close_unapproved(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    let payload = json!({ "decision": "DENY", "reason": reason, "policy_version": POLICY_VERSION });
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        if record.status != OperationStatus::AwaitingApproval {
            return Err(LedgerError::InvalidOperation(format!(
                "operation is {}, not awaiting approval",
                record.status.as_str()
            )));
        }
        set_status(tx, &mut record, OperationStatus::Denied)?;
        let kind = status_event_kind(OperationStatus::Denied);
        let payload = for_operation(&record.id, payload);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(record)
    })
}

/// Closes an operation still PROPOSED or AWAITING_APPROVAL whose call is refused when checked
/// again (its tool changed or is gone, its arguments no longer fit): DENIED with the reason
/// TOOL_CHANGED, and `shown`, the refusal itself, in the event payload. Invariant (eighth
/// independent review, 30 Nov 2026): what it was proposed or waited for can no longer run as
/// it was checked, so it never runs; the record says why. `shown` is the dispatcher's
/// refusal as it was formatted, and may hold names the model chose (an argument's key): a
/// reader that ever shows it treats it as untrusted text (ninth independent review).
pub fn deny_refused(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    shown: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    let mut payload = decision_json(&Decision::Deny {
        reason: DenyReason::ToolChanged,
        policy_version: POLICY_VERSION,
    });
    payload["shown"] = Value::String(shown.to_string());
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        if !matches!(
            record.status,
            OperationStatus::Proposed | OperationStatus::AwaitingApproval
        ) {
            return Err(LedgerError::InvalidOperation(format!(
                "operation is {}, not proposed or awaiting approval",
                record.status.as_str()
            )));
        }
        set_status(tx, &mut record, OperationStatus::Denied)?;
        let kind = status_event_kind(OperationStatus::Denied);
        let payload = for_operation(&record.id, payload);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(record)
    })
}

/// Consumes the approval `id` of `record` inside the transaction, or explains why it cannot be.
fn consume_approval(
    tx: &Transaction<'_>,
    record: &OperationRecord,
    id: ApprovalId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    type Row = (String, Vec<u8>, String, Option<String>, i64, Option<i64>);
    let row: Option<Row> = tx
        .query_row(
            "SELECT operation_id, digest, policy_version, decision, expires_at, consumed_at
             FROM approvals WHERE id = ?1",
            params![id.to_string()],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    let (operation_id, digest, policy_version, decision, expires_at, consumed_at) =
        row.ok_or(LedgerError::UnknownApproval)?;
    let unusable = |reason: &str| Err(LedgerError::ApprovalUnusable(reason.to_string()));
    if operation_id != record.id || Some(digest) != record.digest {
        return unusable("the approval is for another action");
    }
    if policy_version != POLICY_VERSION {
        return unusable("the approval was given under another policy version");
    }
    if decision.as_deref() != Some("APPROVED") {
        return unusable("the approval is not approved");
    }
    if consumed_at.is_some() {
        return unusable("the approval was already used");
    }
    if expires_at <= now.unix_millis() {
        return unusable("the approval expired");
    }
    tx.execute(
        "UPDATE approvals SET consumed_at = ?1 WHERE id = ?2 AND consumed_at IS NULL",
        params![now.unix_millis(), id.to_string()],
    )?;
    Ok(())
}

/// Checks, inside the transaction, that the grant `id` a decision relied on still holds: it
/// exists, is not revoked and has not expired (M5 T5.15, external audit F9). The dispatcher
/// read the grants and decided a moment before; a grant revoked or expired in between must
/// not authorise the attempt, as an approval used or expired in between does not.
fn check_grant(tx: &Transaction<'_>, id: GrantId, now: Timestamp) -> Result<(), LedgerError> {
    let row: Option<(i64, Option<i64>)> = tx
        .query_row(
            "SELECT expires_at, revoked_at FROM grants WHERE id = ?1",
            params![id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let unusable = |reason: &str| Err(LedgerError::GrantUnusable(reason.to_string()));
    let Some((expires_at, revoked_at)) = row else {
        return unusable("no such grant");
    };
    if revoked_at.is_some() {
        return unusable("the grant was revoked");
    }
    if expires_at <= now.unix_millis() {
        return unusable("the grant expired");
    }
    Ok(())
}

/// Opens an attempt of the operation (steps 9–10). `decision` is the policy recheck made
/// immediately before.
///
/// - From PROPOSED or AWAITING_APPROVAL the decision must be Allow and the operation moves to
///   DISPATCHING; from AWAITING_APPROVAL only by consuming an approval. If the basis is an
///   approval, it is consumed here, in the same transaction; if it is a grant, the grant must
///   still hold ([`check_grant`]).
/// - From UNKNOWN (re-sending with the same idempotency key, a reconciliation step) the status
///   does not change. The authority is the one used when the operation was first dispatched, so
///   the recheck only must not deny.
/// - A DISPATCHING operation already has its open attempt; retries go through
///   [`AttemptResult::Retry`].
pub fn begin_attempt(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    decision: Decision,
    attempt: AttemptId,
    event_id: EventId,
    now: Timestamp,
) -> Result<AttemptRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        let refuse = |reason: String| Err(LedgerError::InvalidOperation(reason));
        let kind = match (record.status, &decision) {
            (_, Decision::Deny { .. }) => {
                return refuse("a denied action is not dispatched".to_string());
            }
            (
                OperationStatus::Proposed | OperationStatus::AwaitingApproval,
                Decision::Allow { basis, .. },
            ) => {
                if let Basis::Approval(id) = basis {
                    consume_approval(tx, &record, *id, now)?;
                } else if record.status == OperationStatus::AwaitingApproval {
                    return refuse(
                        "an operation awaiting approval is dispatched only with its approval"
                            .to_string(),
                    );
                }
                if let Basis::Grant(id) = basis {
                    check_grant(tx, *id, now)?;
                }
                set_status(tx, &mut record, OperationStatus::Dispatching)?;
                status_event_kind(OperationStatus::Dispatching)
            }
            (OperationStatus::Unknown, _) => "attempt.started".to_string(),
            (status, _) => {
                return refuse(format!(
                    "an operation in {} cannot start an attempt with this decision",
                    status.as_str()
                ));
            }
        };
        let open: i64 = tx.query_row(
            "SELECT count(*) FROM attempts WHERE operation_id = ?1 AND ended_at IS NULL",
            params![record.id],
            |r| r.get(0),
        )?;
        if open > 0 {
            return refuse("the previous attempt has not ended".to_string());
        }
        let stored = open_attempt(tx, &record.id, attempt, now)?;
        let payload = json!({ "attempt": stored.n, "policy": decision_json(&decision) });
        let payload = for_operation(&record.id, payload);
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(stored)
    })
}

fn open_attempt(
    tx: &Transaction<'_>,
    operation_id: &str,
    attempt: AttemptId,
    now: Timestamp,
) -> Result<AttemptRecord, LedgerError> {
    let n: i64 = tx.query_row(
        "SELECT COALESCE(MAX(n), 0) + 1 FROM attempts WHERE operation_id = ?1",
        params![operation_id],
        |r| r.get(0),
    )?;
    let stored = AttemptRecord {
        id: attempt.to_string(),
        operation_id: operation_id.to_string(),
        n,
        started_at: now.unix_millis(),
        ended_at: None,
        outcome: None,
        error_class: None,
    };
    tx.execute(
        "INSERT INTO attempts (id, operation_id, n, started_at) VALUES (?1, ?2, ?3, ?4)",
        params![stored.id, stored.operation_id, stored.n, stored.started_at],
    )?;
    Ok(stored)
}

/// Ends the open attempt `attempt` and applies its result to the operation (step 13). A
/// receipt becomes the payload of the `operation.succeeded` event and the operation's
/// `receipt_ref`.
pub fn end_attempt(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    attempt: AttemptId,
    result: AttemptResult,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        if matches!(result, AttemptResult::Retry { .. })
            && record.status != OperationStatus::Dispatching
        {
            return Err(LedgerError::InvalidOperation(format!(
                "only a DISPATCHING operation is retried, not {}",
                record.status.as_str()
            )));
        }
        // Invariant (ADR-033): only a DISPATCHING operation waits for its account. An UNKNOWN
        // one keeps its unknown outcome; a refusal met while re-sending it proves nothing about
        // the first attempt.
        if matches!(result, AttemptResult::AccountRequired { .. })
            && record.status != OperationStatus::Dispatching
        {
            return Err(LedgerError::InvalidOperation(format!(
                "only a DISPATCHING operation waits for its account, not {}",
                record.status.as_str()
            )));
        }
        let changed = tx.execute(
            "UPDATE attempts SET ended_at = ?1, outcome = ?2, error_class = ?3
             WHERE id = ?4 AND operation_id = ?5 AND ended_at IS NULL",
            params![
                now.unix_millis(),
                match &result {
                    AttemptResult::Succeeded { .. } => "SUCCEEDED",
                    AttemptResult::Failed { .. } => "FAILED",
                    AttemptResult::Retry { .. } => "RETRY",
                    AttemptResult::Unknown { .. } => "UNKNOWN",
                    AttemptResult::AccountRequired { .. } => "ACCOUNT_REQUIRED",
                },
                match &result {
                    AttemptResult::Succeeded { .. } => None,
                    AttemptResult::Failed { error_class, .. }
                    | AttemptResult::Retry { error_class, .. }
                    | AttemptResult::Unknown { error_class }
                    | AttemptResult::AccountRequired { error_class, .. } => {
                        Some(error_class.clone())
                    }
                },
                attempt.to_string(),
                record.id
            ],
        )?;
        if changed == 0 {
            return Err(LedgerError::UnknownAttempt);
        }
        let run = StreamId::Run(fence.run);
        match result {
            AttemptResult::Succeeded { receipt } => {
                set_status(tx, &mut record, OperationStatus::Succeeded)?;
                let kind = status_event_kind(OperationStatus::Succeeded);
                let payload = for_operation(&record.id, json!({ "receipt": receipt }));
                let payload_id = append_with_payload(tx, event_id, run, &kind, &payload, now)?;
                tx.execute(
                    "UPDATE operations SET receipt_ref = ?1 WHERE id = ?2",
                    params![payload_id, record.id],
                )?;
                record.receipt_ref = Some(payload_id);
            }
            AttemptResult::Failed {
                error_class,
                reason,
            } => {
                set_status(tx, &mut record, OperationStatus::Failed)?;
                let kind = status_event_kind(OperationStatus::Failed);
                let mut payload = json!({ "error_class": error_class });
                if let Some(reason) = reason {
                    payload["reason"] = Value::String(reason);
                }
                let payload = for_operation(&record.id, payload);
                append_with_payload(tx, event_id, run, &kind, &payload, now)?;
            }
            AttemptResult::Retry { error_class, next } => {
                let next = open_attempt(tx, &record.id, next, now)?;
                let payload = json!({ "error_class": error_class, "next_attempt": next.n });
                let payload = for_operation(&record.id, payload);
                append_with_payload(tx, event_id, run, "attempt.retried", &payload, now)?;
            }
            AttemptResult::Unknown { error_class } => {
                let kind = if record.status == OperationStatus::Unknown {
                    "attempt.ended".to_string()
                } else {
                    set_status(tx, &mut record, OperationStatus::Unknown)?;
                    status_event_kind(OperationStatus::Unknown)
                };
                let payload = json!({ "error_class": error_class });
                let payload = for_operation(&record.id, payload);
                append_with_payload(tx, event_id, run, &kind, &payload, now)?;
            }
            AttemptResult::AccountRequired {
                error_class,
                reason,
            } => {
                set_status(tx, &mut record, OperationStatus::AwaitingAccount)?;
                let kind = status_event_kind(OperationStatus::AwaitingAccount);
                let mut payload = json!({ "error_class": error_class });
                if let Some(reason) = reason {
                    payload["reason"] = Value::String(reason);
                }
                let payload = for_operation(&record.id, payload);
                append_with_payload(tx, event_id, run, &kind, &payload, now)?;
            }
        }
        Ok(record)
    })
}

/// AWAITING_ACCOUNT → PROPOSED, and the run WAITING → QUEUED, in one transaction: the person
/// entered a new token for the account (ADR-033). Only for an operation of `run` that waits for
/// its account while `run` waits with `CONNECTION_REQUIRED`; nothing else moves it back, so a
/// worker that finds it waiting leaves it waiting. From PROPOSED the dispatcher decides its
/// authority again: the approval consumed by the first attempt is never used again. The event
/// `operation.proposed` is repeated with the first one's payload and `after`. Not fenced: no
/// worker holds a waiting run.
pub fn account_ready(
    database: &Database,
    run: RunId,
    operation: OperationId,
    operation_event: EventId,
    run_event: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let mut record = find_by_id(tx, operation)?.ok_or(LedgerError::UnknownOperation)?;
        if record.run_id != run.to_string() {
            return Err(LedgerError::UnknownOperation);
        }
        if record.status != OperationStatus::AwaitingAccount {
            return Err(LedgerError::InvalidOperation(format!(
                "the operation does not wait for its account: it is {}",
                record.status.as_str()
            )));
        }
        let (status, waiting): (String, Option<String>) = tx.query_row(
            "SELECT status, waiting_reason FROM runs WHERE id = ?1",
            params![run.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if status != RunStatus::Waiting.as_str()
            || waiting.as_deref() != Some(WaitingReason::ConnectionRequired.as_str())
        {
            return Err(LedgerError::InvalidOperation(format!(
                "the run does not wait for a connection: it is {status}"
            )));
        }
        set_status(tx, &mut record, OperationStatus::Proposed)?;
        let mut payload =
            last_payload_of(tx, operation, "operation.proposed")?.unwrap_or_else(|| json!({}));
        payload["after"] = Value::String(OperationStatus::AwaitingAccount.as_str().to_string());
        let payload = for_operation(&record.id, payload);
        let stream = StreamId::Run(run);
        let kind = status_event_kind(OperationStatus::Proposed);
        append_with_payload(tx, operation_event, stream, &kind, &payload, now)?;
        let from = set_run_status(tx, run, RunStatus::Queued, None)?;
        let payload = json!({
            "from": from.as_str(),
            "reason": WaitingReason::ConnectionRequired.as_str(),
        });
        append_with_payload(tx, run_event, stream, "run.requeued", &payload, now)?;
        Ok(record)
    })
}

/// AWAITING_ACCOUNT → FAILED: the account the operation waited for was removed or changed, so a
/// new token can no longer help (ADR-033). Fenced, like every write of a worker.
pub fn fail_awaiting_account(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    error_class: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    let error_class = error_class.to_string();
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        if record.status != OperationStatus::AwaitingAccount {
            return Err(LedgerError::InvalidOperation(format!(
                "the operation does not wait for its account: it is {}",
                record.status.as_str()
            )));
        }
        set_status(tx, &mut record, OperationStatus::Failed)?;
        let kind = status_event_kind(OperationStatus::Failed);
        let payload = for_operation(&record.id, json!({ "error_class": error_class }));
        append_with_payload(tx, event_id, StreamId::Run(fence.run), &kind, &payload, now)?;
        Ok(record)
    })
}

/// Ends an UNKNOWN operation with what a reconciliation query established: SUCCEEDED with the
/// receipt, or FAILED.
pub fn settle(
    database: &Database,
    fence: Fence,
    operation: OperationId,
    settlement: Settlement,
    event_id: EventId,
    now: Timestamp,
) -> Result<OperationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let mut record = owned_operation(tx, fence, operation)?;
        if record.status != OperationStatus::Unknown {
            return Err(LedgerError::InvalidOperation(format!(
                "only an UNKNOWN operation is settled, not {}",
                record.status.as_str()
            )));
        }
        let run = StreamId::Run(fence.run);
        match settlement {
            Settlement::Happened { receipt } => {
                set_status(tx, &mut record, OperationStatus::Succeeded)?;
                let kind = status_event_kind(OperationStatus::Succeeded);
                let payload = for_operation(&record.id, json!({ "receipt": receipt }));
                let payload_id = append_with_payload(tx, event_id, run, &kind, &payload, now)?;
                tx.execute(
                    "UPDATE operations SET receipt_ref = ?1 WHERE id = ?2",
                    params![payload_id, record.id],
                )?;
                record.receipt_ref = Some(payload_id);
            }
            Settlement::DidNotHappen => {
                set_status(tx, &mut record, OperationStatus::Failed)?;
                let kind = status_event_kind(OperationStatus::Failed);
                let payload = json!({ "error_class": "reconciled_did_not_happen" });
                let payload = for_operation(&record.id, payload);
                append_with_payload(tx, event_id, run, &kind, &payload, now)?;
            }
        }
        Ok(record)
    })
}

/// The user's decision on a pending approval (step 8). Not fenced: it is the user's act, not a
/// worker's. Only a pending, unexpired approval of an operation that still waits for it can be
/// decided, once.
pub fn decide_approval(
    database: &Database,
    approval: ApprovalId,
    decision: ApprovalDecision,
    approver: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let approver = approver.to_string();
    database.writer().transact(move |tx| {
        let row: Option<(String, Option<String>, i64, String)> = tx
            .query_row(
                "SELECT o.run_id, a.decision, a.expires_at, o.status
                 FROM approvals a JOIN operations o ON o.id = a.operation_id WHERE a.id = ?1",
                params![approval.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let (run_id, existing, expires_at, status) = row.ok_or(LedgerError::UnknownApproval)?;
        if status != OperationStatus::AwaitingApproval.as_str() {
            return Err(LedgerError::ApprovalUnusable(format!(
                "the operation is {status}, no longer waiting for this approval"
            )));
        }
        if existing.is_some() {
            return Err(LedgerError::ApprovalUnusable(
                "the approval was already decided".to_string(),
            ));
        }
        if expires_at <= now.unix_millis() {
            return Err(LedgerError::ApprovalUnusable(
                "the approval expired".to_string(),
            ));
        }
        let name = match decision {
            ApprovalDecision::Approved => "APPROVED",
            ApprovalDecision::Denied => "DENIED",
        };
        tx.execute(
            "UPDATE approvals SET decision = ?1, approver = ?2, decided_at = ?3 WHERE id = ?4",
            params![name, approver, now.unix_millis(), approval.to_string()],
        )?;
        let run = run_id
            .parse::<RunId>()
            .map_err(|_| LedgerError::InvalidOperation("stored run id".to_string()))?;
        let payload =
            json!({ "approval_id": approval.to_string(), "decision": name, "approver": approver });
        append_with_payload(
            tx,
            event_id,
            StreamId::Run(run),
            "approval.decided",
            &payload,
            now,
        )?;
        Ok(())
    })
}

fn bounds_json(bounds: &[ParamBound]) -> Value {
    Value::Array(
        bounds
            .iter()
            .map(|bound| match &bound.rule {
                BoundRule::Equals(text) => json!({ "name": bound.name, "equals": text }),
                BoundRule::AtMost(limit) => json!({ "name": bound.name, "at_most": limit }),
            })
            .collect(),
    )
}

fn parse_bounds(text: &str) -> Option<Vec<ParamBound>> {
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .as_array()?
        .iter()
        .map(|bound| {
            let name = bound.get("name")?.as_str()?.to_string();
            let rule = match (bound.get("equals"), bound.get("at_most")) {
                (Some(Value::String(text)), None) => BoundRule::Equals(text.clone()),
                (None, Some(limit)) => BoundRule::AtMost(limit.as_i64()?),
                _ => return None,
            };
            Some(ParamBound { name, rule })
        })
        .collect()
}

fn data_class_name(class: DataClass) -> &'static str {
    match class {
        DataClass::Public => "PUBLIC",
        DataClass::Internal => "INTERNAL",
        DataClass::Confidential => "CONFIDENTIAL",
        DataClass::Secret => "SECRET",
    }
}

fn parse_data_class(name: &str) -> Option<DataClass> {
    [
        DataClass::Public,
        DataClass::Internal,
        DataClass::Confidential,
        DataClass::Secret,
    ]
    .into_iter()
    .find(|class| data_class_name(*class) == name)
}

/// Stores a standing grant (security.md §5.1) with its workspace event `grant.created`.
pub fn insert_grant(
    database: &Database,
    grant: Grant,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        let bounds = bounds_json(&grant.param_bounds).to_string();
        tx.execute(
            "INSERT INTO grants (id, workspace_id, tool_id, operation, connection_id, destination,
                                 param_bounds_json, data_class, created_at, expires_at, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                grant.id.to_string(),
                grant.workspace.to_string(),
                grant.tool_id,
                grant.operation,
                grant.connection.map(|id| id.to_string()),
                grant.destination,
                bounds,
                data_class_name(grant.data_class),
                now.unix_millis(),
                grant.expires_at.unix_millis(),
                grant.revoked_at.map(|t| t.unix_millis())
            ],
        )?;
        let payload = json!({ "grant_id": grant.id.to_string(), "tool_id": grant.tool_id });
        let stream = StreamId::Workspace(grant.workspace);
        append_with_payload(tx, event_id, stream, "grant.created", &payload, now)?;
        Ok(())
    })
}

/// Revokes a grant from `now` on, with its workspace event `grant.revoked`.
pub fn revoke_grant(
    database: &Database,
    grant: GrantId,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    database.writer().transact(move |tx| {
        let workspace: Option<String> = tx
            .query_row(
                "SELECT workspace_id FROM grants WHERE id = ?1 AND revoked_at IS NULL",
                params![grant.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        let workspace = workspace
            .ok_or_else(|| LedgerError::InvalidOperation("no such active grant".to_string()))?
            .parse::<WorkspaceId>()
            .map_err(|_| LedgerError::InvalidOperation("stored workspace id".to_string()))?;
        tx.execute(
            "UPDATE grants SET revoked_at = ?1 WHERE id = ?2",
            params![now.unix_millis(), grant.to_string()],
        )?;
        let payload = json!({ "grant_id": grant.to_string() });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "grant.revoked", &payload, now)?;
        Ok(())
    })
}

// --- Reads, on any connection. ---

/// The operation with this id, of any run.
pub fn operation(
    connection: &Connection,
    id: OperationId,
) -> Result<Option<OperationRecord>, LedgerError> {
    find_by_id(connection, id)
}

/// Every approval record of the operation, as policy reads them.
pub fn approvals_of(
    connection: &Connection,
    operation: OperationId,
) -> Result<Vec<ApprovalRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT id, digest, policy_version, decision, expires_at, consumed_at
         FROM approvals WHERE operation_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map(params![operation.to_string()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Vec<u8>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Option<i64>>(5)?,
        ))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (id, digest, policy_version, decision, expires_at, consumed_at) = row?;
        let corrupt = || LedgerError::InvalidOperation("stored approval".to_string());
        records.push(ApprovalRecord {
            id: id.parse().map_err(|_| corrupt())?,
            digest: digest.try_into().map_err(|_| corrupt())?,
            policy_version,
            decision: match decision.as_deref() {
                None => None,
                Some("APPROVED") => Some(ApprovalDecision::Approved),
                Some("DENIED") => Some(ApprovalDecision::Denied),
                Some(_) => return Err(corrupt()),
            },
            expires_at: Timestamp::from_unix_millis(expires_at),
            consumed_at: consumed_at.map(Timestamp::from_unix_millis),
        });
    }
    Ok(records)
}

/// Every grant of the workspace, expired and revoked ones included (policy needs revoked ones:
/// a revocation that covers the action denies it).
/// A grant as the person sees it (M5 T5.17): the policy's grant, when it was created, and how
/// many dispatches it allowed (the `operation.dispatching` events whose decision names it).
#[derive(Clone, Debug, PartialEq)]
pub struct GrantRecord {
    pub grant: Grant,
    pub created_at: Timestamp,
    pub uses: u32,
}

/// Every grant of the workspace, with its creation time and uses.
pub fn grant_records(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<GrantRecord>, LedgerError> {
    let mut records = Vec::new();
    for grant in grants_of(connection, workspace)? {
        let id = grant.id.to_string();
        let created_at: i64 = connection.query_row(
            "SELECT created_at FROM grants WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        let uses: i64 = connection.query_row(
            "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'operation.dispatching'
               AND json_extract(CAST(p.body AS TEXT), '$.policy.basis.grant_id') = ?1",
            params![id],
            |r| r.get(0),
        )?;
        records.push(GrantRecord {
            grant,
            created_at: Timestamp::from_unix_millis(created_at),
            uses: u32::try_from(uses).unwrap_or(u32::MAX),
        });
    }
    Ok(records)
}

pub fn grants_of(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<Grant>, LedgerError> {
    type Row = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        String,
        i64,
        Option<i64>,
    );
    let mut statement = connection.prepare(
        "SELECT id, tool_id, operation, connection_id, destination, param_bounds_json, data_class,
                expires_at, revoked_at
         FROM grants WHERE workspace_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map(params![workspace.to_string()], |r| {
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
        ))
    })?;
    let mut grants = Vec::new();
    for row in rows {
        let (id, tool_id, op, connection_id, destination, bounds, class, expires_at, revoked_at): Row =
            row?;
        let corrupt = || LedgerError::InvalidOperation(format!("stored grant {id}"));
        grants.push(Grant {
            id: id.parse().map_err(|_| corrupt())?,
            workspace,
            tool_id,
            operation: op,
            connection: connection_id
                .map(|text| text.parse::<ConnectionId>())
                .transpose()
                .map_err(|_| corrupt())?,
            destination,
            param_bounds: parse_bounds(&bounds).ok_or_else(corrupt)?,
            data_class: parse_data_class(&class).ok_or_else(corrupt)?,
            expires_at: Timestamp::from_unix_millis(expires_at),
            revoked_at: revoked_at.map(Timestamp::from_unix_millis),
        });
    }
    Ok(grants)
}

/// The attempts of the operation, in order.
pub fn attempts_of(
    connection: &Connection,
    operation: OperationId,
) -> Result<Vec<AttemptRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT id, operation_id, n, started_at, ended_at, outcome, error_class
         FROM attempts WHERE operation_id = ?1 ORDER BY n",
    )?;
    let rows = statement.query_map(params![operation.to_string()], |r| {
        Ok(AttemptRecord {
            id: r.get(0)?,
            operation_id: r.get(1)?,
            n: r.get(2)?,
            started_at: r.get(3)?,
            ended_at: r.get(4)?,
            outcome: r.get(5)?,
            error_class: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Approvals not decided yet, not expired at `now`, whose operation still waits for them
/// (not cancelled or denied meanwhile), oldest first, with their subject.
pub fn pending_approvals(
    connection: &Connection,
    now: Timestamp,
) -> Result<Vec<PendingApproval>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT a.id, o.run_id, o.id, a.expires_at, a.digest FROM approvals a
         JOIN operations o ON o.id = a.operation_id
         WHERE a.decision IS NULL AND a.expires_at > ?1 AND o.status = 'AWAITING_APPROVAL'
         ORDER BY a.created_at, a.id",
    )?;
    let rows = statement.query_map(params![now.unix_millis()], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, Vec<u8>>(4)?,
        ))
    })?;
    let mut pending = Vec::new();
    for row in rows {
        let (approval_id, run_id, operation_id, expires_at, digest) = row?;
        let operation: OperationId = operation_id
            .parse()
            .map_err(|_| LedgerError::InvalidOperation("stored operation id".to_string()))?;
        let decided = last_payload_of(connection, operation, "operation.awaiting_approval")?;
        let reason = decided
            .as_ref()
            .and_then(|payload| payload["reason"].as_str())
            .map(str::to_string);
        let subject = decided
            .map(|mut payload| payload["subject"].take())
            .unwrap_or(Value::Null);
        pending.push(PendingApproval {
            approval_id,
            reason,
            digest: crate::digest::hex_lower(&digest),
            run_id,
            operation_id,
            expires_at: Timestamp::from_unix_millis(expires_at),
            subject,
        });
    }
    Ok(pending)
}

/// The JSON payload with this id, if it is still stored.
pub fn payload(connection: &Connection, id: &str) -> Result<Option<Value>, LedgerError> {
    let body: Option<Vec<u8>> = connection
        .query_row(
            "SELECT body FROM payloads WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    body.map(|bytes| {
        serde_json::from_slice(&bytes)
            .map_err(|_| LedgerError::InvalidOperation(format!("stored payload {id}")))
    })
    .transpose()
}

/// The receipt of a SUCCEEDED operation.
pub fn receipt_of(
    connection: &Connection,
    operation: OperationId,
) -> Result<Option<Value>, LedgerError> {
    match find_by_id(connection, operation)?.and_then(|record| record.receipt_ref) {
        Some(reference) => {
            Ok(payload(connection, &reference)?.map(|mut stored| stored["receipt"].take()))
        }
        None => Ok(None),
    }
}

/// The payload of the operation's latest event of `kind` (for example the decision of
/// `operation.denied`), if it is still stored.
pub fn last_payload_of(
    connection: &Connection,
    operation: OperationId,
    kind: &str,
) -> Result<Option<Value>, LedgerError> {
    let id: Option<String> = connection
        .query_row(
            "SELECT e.id FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = ?1 AND json_extract(CAST(p.body AS TEXT), '$.operation_id') = ?2
             ORDER BY e.gseq DESC LIMIT 1",
            params![kind, operation.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => payload(connection, &id),
        None => Ok(None),
    }
}
