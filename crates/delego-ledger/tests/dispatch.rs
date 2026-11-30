//! Dispatch records (M1 T1.7): decisions, approvals, attempts, receipts, settlement, grants.

use delego_domain::{
    ApprovalId, AttemptId, Clock, ConnectionId, DataClass, EventId, GrantId, OperationId,
    OperationStatus, RunId, RunStatus, SystemIds, TaskId, Timestamp, WaitingReason, WorkspaceId,
};
use delego_ledger::{
    AttemptResult, Fence, Ledger, LedgerError, NewApproval, NewEvent, NewOperation, OperationKind,
    Settlement, StreamId, account_ready, approvals_of, attempts_of, begin_attempt, close,
    close_unapproved, decide_approval, end_attempt, fail_awaiting_account, grants_of, insert_grant,
    last_payload_of, pending_approvals, propose, receipt_of, record_decision, revoke_grant, settle,
    verify_chain, wait,
};
use delego_policy::{
    ApprovalDecision, ApprovalReason, Basis, BoundRule, Decision, DenyReason, Grant,
    POLICY_VERSION, ParamBound,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const LATER: Timestamp = Timestamp::from_unix_millis(1_793_500_060_000);
const DIGEST: [u8; 32] = [7; 32];

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

struct Setup {
    database: Database,
    path: PathBuf,
    workspace: WorkspaceId,
    fence: Fence,
}

fn setup(name: &str) -> Setup {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "dispatch-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    let task = TaskId::new(&mut SystemIds);
    let run = RunId::new(&mut SystemIds);
    let (w, t, r) = (workspace.to_string(), task.to_string(), run.to_string());
    Ledger::new(&database)
        .record(
            NewEvent {
                id: event(),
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
    Setup {
        database,
        path,
        workspace,
        fence: Fence { run, value: 1 },
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn proposed(s: &Setup, step: &str, digest: [u8; 32]) -> OperationId {
    let id = OperationId::new(&mut SystemIds);
    propose(
        &s.database,
        s.fence,
        NewOperation {
            id,
            step_key: step.to_string(),
            kind: OperationKind::Tool,
            digest: Some(digest),
            tool: None,
        },
        event(),
        NOW,
    )
    .expect("propose");
    id
}

fn allow(basis: Basis) -> Decision {
    Decision::Allow {
        basis,
        policy_version: POLICY_VERSION,
    }
}

fn require() -> Decision {
    Decision::RequireApproval {
        reason: ApprovalReason::SideEffect,
        policy_version: POLICY_VERSION,
    }
}

fn deny() -> Decision {
    Decision::Deny {
        reason: DenyReason::UserDenied,
        policy_version: POLICY_VERSION,
    }
}

fn raw(s: &Setup) -> Connection {
    Connection::open(&s.path).expect("raw")
}

fn count(s: &Setup, sql: &str) -> i64 {
    raw(s).query_row(sql, [], |r| r.get(0)).expect("count")
}

fn status(s: &Setup, op: OperationId) -> String {
    raw(s)
        .query_row(
            "SELECT status FROM operations WHERE id = ?1",
            params![op.to_string()],
            |r| r.get(0),
        )
        .expect("status")
}

/// An operation awaiting the approval it returns.
fn awaiting(
    s: &Setup,
    step: &str,
    digest: [u8; 32],
    expires_at: Timestamp,
) -> (OperationId, ApprovalId) {
    let op = proposed(s, step, digest);
    let approval = ApprovalId::new(&mut SystemIds);
    record_decision(
        &s.database,
        s.fence,
        op,
        require(),
        Some(NewApproval {
            id: approval,
            expires_at,
            subject: json!({ "tool": "fake.write", "step": step }),
        }),
        event(),
        NOW,
    )
    .expect("await approval");
    (op, approval)
}

fn approve(s: &Setup, approval: ApprovalId) {
    decide_approval(
        &s.database,
        approval,
        ApprovalDecision::Approved,
        "silviu",
        event(),
        NOW,
    )
    .expect("approve");
}

#[test]
fn decisions_are_recorded_with_their_effect_and_payload() {
    let s = setup("decisions");
    let allowed = proposed(&s, "a", DIGEST);
    let record = record_decision(
        &s.database,
        s.fence,
        allowed,
        allow(Basis::ClassDefault),
        None,
        event(),
        NOW,
    )
    .expect("allow");
    assert_eq!(
        record.status,
        OperationStatus::Proposed,
        "allowed stays PROPOSED until dispatch"
    );

    let denied = proposed(&s, "b", DIGEST);
    let record =
        record_decision(&s.database, s.fence, denied, deny(), None, event(), NOW).expect("deny");
    assert_eq!(record.status, OperationStatus::Denied);
    assert!(
        record_decision(
            &s.database,
            s.fence,
            denied,
            allow(Basis::ClassDefault),
            None,
            event(),
            NOW
        )
        .is_err(),
        "a denied operation takes no further decision"
    );

    let (waiting, approval) = awaiting(&s, "c", DIGEST, LATER);
    assert_eq!(status(&s, waiting), "AWAITING_APPROVAL");
    let records = approvals_of(&raw(&s), waiting).expect("approvals");
    assert_eq!(records.len(), 1);
    assert_eq!(
        (
            records[0].id,
            records[0].digest,
            records[0].policy_version.as_str(),
            records[0].decision,
            records[0].expires_at
        ),
        (approval, DIGEST, POLICY_VERSION, None, LATER)
    );

    // Every operation event carries a payload that names its operation, and the event's hash
    // covers the payload's hash.
    let rows: Vec<(String, Vec<u8>, Vec<u8>, String)> = {
        let connection = raw(&s);
        let mut statement = connection
            .prepare(
                "SELECT e.kind, e.payload_hash, p.sha256, CAST(p.body AS TEXT) FROM events e
                 JOIN payloads p ON p.id = e.payload_ref ORDER BY e.gseq",
            )
            .expect("query");
        statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .expect("rows")
            .map(|row| row.expect("row"))
            .collect()
    };
    let kinds: Vec<&str> = rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "operation.proposed",
            "policy.allowed",
            "operation.proposed",
            "operation.denied",
            "operation.proposed",
            "operation.awaiting_approval"
        ]
    );
    let operations = [allowed, allowed, denied, denied, waiting, waiting];
    for ((kind, event_hash, stored_hash, body), op) in rows.iter().zip(operations) {
        let stored: serde_json::Value = serde_json::from_str(body).expect("json");
        assert_eq!(stored["operation_id"], op.to_string(), "{kind}");
        assert_eq!(event_hash, stored_hash, "{kind}");
        assert_eq!(
            stored_hash.as_slice(),
            Sha256::digest(body.as_bytes()).as_slice(),
            "{kind}"
        );
    }
    assert!(rows[1].3.contains("\"CLASS_DEFAULT\""));
    assert_eq!(
        last_payload_of(&raw(&s), denied, "operation.denied")
            .expect("read")
            .map(|p| p["reason"].clone()),
        Some(json!("USER_DENIED"))
    );
    assert_eq!(
        last_payload_of(&raw(&s), allowed, "operation.denied").expect("read"),
        None
    );
    assert!(
        verify_chain(&raw(&s), &StreamId::Run(s.fence.run))
            .expect("verify")
            .broken
            .is_none()
    );
}

#[test]
fn pending_approvals_are_the_undecided_unexpired_ones_with_what_they_authorise() {
    let s = setup("pending");
    let (waiting, approval) = awaiting(&s, "waiting", DIGEST, LATER);
    let (_, decided) = awaiting(&s, "decided", DIGEST, LATER);
    approve(&s, decided);
    awaiting(
        &s,
        "short",
        DIGEST,
        Timestamp::from_unix_millis(NOW.unix_millis() + 10),
    );
    let later = Timestamp::from_unix_millis(NOW.unix_millis() + 20);
    let (closed, closed_approval) = awaiting(&s, "closed", DIGEST, LATER);
    record_decision(&s.database, s.fence, closed, deny(), None, event(), NOW).expect("deny");
    let pending = pending_approvals(&raw(&s), later).expect("pending");
    assert_eq!(
        pending.len(),
        1,
        "decided, expired and closed ones are not pending"
    );
    assert!(
        matches!(
            decide_approval(
                &s.database,
                closed_approval,
                ApprovalDecision::Approved,
                "silviu",
                event(),
                NOW
            ),
            Err(LedgerError::ApprovalUnusable(_))
        ),
        "an approval of an operation that no longer waits cannot be decided"
    );
    assert_eq!(pending[0].approval_id, approval.to_string());
    assert_eq!(pending[0].operation_id, waiting.to_string());
    assert_eq!(pending[0].run_id, s.fence.run.to_string());
    assert_eq!(pending[0].expires_at, LATER);
    assert_eq!(
        pending[0].subject,
        json!({ "tool": "fake.write", "step": "waiting" })
    );
}

#[test]
fn an_approval_request_needs_its_approval_and_changes_nothing_without_it() {
    let s = setup("no-approval");
    let op = proposed(&s, "a", DIGEST);
    let events = count(&s, "SELECT count(*) FROM events");
    assert!(matches!(
        record_decision(&s.database, s.fence, op, require(), None, event(), NOW),
        Err(LedgerError::InvalidOperation(_))
    ));
    assert_eq!(status(&s, op), "PROPOSED");
    assert_eq!(count(&s, "SELECT count(*) FROM events"), events);
    assert_eq!(count(&s, "SELECT count(*) FROM approvals"), 0);
}

#[test]
fn an_approved_approval_is_consumed_with_the_move_to_dispatching_once() {
    let s = setup("consume");
    let (op, approval) = awaiting(&s, "a", DIGEST, LATER);
    approve(&s, approval);
    let attempt = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::Approval(approval)),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch");
    assert_eq!(attempt.n, 1);
    assert_eq!(status(&s, op), "DISPATCHING");
    let consumed = approvals_of(&raw(&s), op).expect("approvals")[0].consumed_at;
    assert_eq!(consumed, Some(NOW));

    // A consumed approval is never used again, even if the operation were back to waiting
    // (the transition table forbids that; the approval check does not rely on it).
    let open: AttemptId = attempt.id.parse().expect("attempt id");
    end_attempt(
        &s.database,
        s.fence,
        op,
        open,
        AttemptResult::Failed {
            error_class: "rejected".to_string(),
            reason: None,
        },
        event(),
        NOW,
    )
    .expect("fail");
    raw(&s)
        .execute(
            "UPDATE operations SET status = 'AWAITING_APPROVAL' WHERE id = ?1",
            params![op.to_string()],
        )
        .expect("tamper");
    assert!(
        matches!(
            begin_attempt(
                &s.database,
                s.fence,
                op,
                allow(Basis::Approval(approval)),
                AttemptId::new(&mut SystemIds),
                event(),
                NOW
            ),
            Err(LedgerError::ApprovalUnusable(_))
        ),
        "a consumed approval is never used again"
    );
}

#[test]
fn unusable_approvals_are_rejected_and_change_nothing() {
    let s = setup("unusable");

    // Expired.
    let (expired_op, expired) = awaiting(&s, "expired", DIGEST, LATER);
    approve(&s, expired);
    // Not decided.
    let (pending_op, pending) = awaiting(&s, "pending", DIGEST, LATER);
    // Denied by the user.
    let (denied_op, denied) = awaiting(&s, "denied", DIGEST, LATER);
    decide_approval(
        &s.database,
        denied,
        ApprovalDecision::Denied,
        "silviu",
        event(),
        NOW,
    )
    .expect("deny");
    // Approved, but for another operation (an edited action has a new operation and digest).
    let (other_op, other) = awaiting(&s, "other", [9; 32], LATER);
    approve(&s, other);
    let (edited_op, _) = awaiting(&s, "edited", DIGEST, LATER);
    // Approved for another operation with the same digest (the same action in another step).
    let (twin_op, twin) = awaiting(&s, "twin", DIGEST, LATER);
    approve(&s, twin);
    let (same_digest_op, _) = awaiting(&s, "same-digest", DIGEST, LATER);
    // Approved for this operation, but the stored digest no longer matches the operation's.
    let (changed_op, changed) = awaiting(&s, "changed", DIGEST, LATER);
    approve(&s, changed);
    raw(&s)
        .execute(
            "UPDATE approvals SET digest = ?1 WHERE id = ?2",
            params![vec![8u8; 32], changed.to_string()],
        )
        .expect("change digest");
    // Approved under an older policy version.
    let (old_op, old) = awaiting(&s, "old-policy", DIGEST, LATER);
    approve(&s, old);
    raw(&s)
        .execute(
            "UPDATE approvals SET policy_version = 'delego.policy.v0' WHERE id = ?1",
            params![old.to_string()],
        )
        .expect("downgrade");

    let events = count(&s, "SELECT count(*) FROM events");
    for (op, approval, at, why) in [
        (expired_op, expired, LATER, "expired"),
        (pending_op, pending, NOW, "not approved"),
        (denied_op, denied, NOW, "denied"),
        (edited_op, other, NOW, "another action"),
        (same_digest_op, twin, NOW, "another operation, same digest"),
        (changed_op, changed, NOW, "same operation, another digest"),
        (old_op, old, NOW, "policy version"),
    ] {
        let result = begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::Approval(approval)),
            AttemptId::new(&mut SystemIds),
            event(),
            at,
        );
        assert!(
            matches!(result, Err(LedgerError::ApprovalUnusable(_))),
            "{why}: {result:?}"
        );
        assert_eq!(status(&s, op), "AWAITING_APPROVAL", "{why}");
    }
    assert_eq!(status(&s, other_op), "AWAITING_APPROVAL");
    assert_eq!(status(&s, twin_op), "AWAITING_APPROVAL");
    assert_eq!(count(&s, "SELECT count(*) FROM attempts"), 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM approvals WHERE consumed_at IS NOT NULL"
        ),
        0
    );
    assert_eq!(
        count(&s, "SELECT count(*) FROM events"),
        events,
        "nothing recorded"
    );
    assert!(matches!(
        begin_attempt(
            &s.database,
            s.fence,
            pending_op,
            allow(Basis::Approval(ApprovalId::new(&mut SystemIds))),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        ),
        Err(LedgerError::UnknownApproval)
    ));
}

#[test]
fn waiting_operations_dispatch_only_with_their_approval() {
    let s = setup("grant-basis");
    let (op, _) = awaiting(&s, "a", DIGEST, LATER);
    for decision in [
        allow(Basis::ClassDefault),
        allow(Basis::Grant(GrantId::new(&mut SystemIds))),
        deny(),
    ] {
        assert!(
            begin_attempt(
                &s.database,
                s.fence,
                op,
                decision.clone(),
                AttemptId::new(&mut SystemIds),
                event(),
                NOW
            )
            .is_err(),
            "{decision:?}"
        );
    }
    assert_eq!(status(&s, op), "AWAITING_APPROVAL");
    let closed = close_unapproved(&s.database, s.fence, op, "approval_expired", event(), LATER)
        .expect("close");
    assert_eq!(closed.status, OperationStatus::Denied);
}

#[test]
fn approvals_are_decided_once_before_they_expire() {
    let s = setup("decide");
    let (_, approval) = awaiting(&s, "a", DIGEST, LATER);
    assert!(matches!(
        decide_approval(
            &s.database,
            approval,
            ApprovalDecision::Approved,
            "silviu",
            event(),
            LATER
        ),
        Err(LedgerError::ApprovalUnusable(_))
    ));
    approve(&s, approval);
    assert!(matches!(
        decide_approval(
            &s.database,
            approval,
            ApprovalDecision::Denied,
            "silviu",
            event(),
            NOW
        ),
        Err(LedgerError::ApprovalUnusable(_))
    ));
    assert!(matches!(
        decide_approval(
            &s.database,
            ApprovalId::new(&mut SystemIds),
            ApprovalDecision::Approved,
            "silviu",
            event(),
            NOW
        ),
        Err(LedgerError::UnknownApproval)
    ));
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM events WHERE kind = 'approval.decided'"
        ),
        1
    );
    assert!(
        verify_chain(&raw(&s), &StreamId::Run(s.fence.run))
            .expect("verify")
            .broken
            .is_none()
    );
}

#[test]
fn attempts_are_numbered_and_the_receipt_is_committed_with_success() {
    let s = setup("attempts");
    let op = proposed(&s, "a", DIGEST);
    let first = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("first");
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::ClassDefault),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err(),
        "one open attempt at a time"
    );
    let first_id: AttemptId = first.id.parse().expect("id");
    let second_id = AttemptId::new(&mut SystemIds);
    end_attempt(
        &s.database,
        s.fence,
        op,
        first_id,
        AttemptResult::Retry {
            error_class: "overloaded".to_string(),
            next: second_id,
        },
        event(),
        NOW,
    )
    .expect("retry");
    assert_eq!(status(&s, op), "DISPATCHING");
    let open: Vec<(i64, Option<i64>)> = attempts_of(&raw(&s), op)
        .expect("attempts")
        .into_iter()
        .map(|a| (a.n, a.ended_at))
        .collect();
    assert_eq!(
        open,
        [(1, Some(NOW.unix_millis())), (2, None)],
        "the retry closed attempt 1 and opened attempt 2 in one step"
    );
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::ClassDefault),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err(),
        "a DISPATCHING operation already has its open attempt"
    );
    assert!(matches!(
        end_attempt(
            &s.database,
            s.fence,
            op,
            first_id,
            AttemptResult::Failed {
                error_class: "x".to_string(),
                reason: None,
            },
            event(),
            NOW
        ),
        Err(LedgerError::UnknownAttempt)
    ));
    let receipt = json!({ "message_id": "m-1" });
    let record = end_attempt(
        &s.database,
        s.fence,
        op,
        second_id,
        AttemptResult::Succeeded {
            receipt: receipt.clone(),
        },
        event(),
        NOW,
    )
    .expect("success");
    assert_eq!(record.status, OperationStatus::Succeeded);
    assert_eq!(receipt_of(&raw(&s), op).expect("read"), Some(receipt));
    let outcomes: Vec<(i64, Option<String>)> = attempts_of(&raw(&s), op)
        .expect("attempts")
        .into_iter()
        .map(|a| (a.n, a.outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (1, Some("RETRY".to_string())),
            (2, Some("SUCCEEDED".to_string()))
        ]
    );
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::ClassDefault),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err(),
        "a finished operation is never dispatched again"
    );
}

#[test]
fn an_unknown_outcome_waits_and_resending_keeps_it_unknown_until_known() {
    let s = setup("unknown");
    let op = proposed(&s, "a", DIGEST);
    let attempt = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("attempt");
    end_attempt(
        &s.database,
        s.fence,
        op,
        attempt.id.parse().expect("id"),
        AttemptResult::Unknown {
            error_class: "response_lost".to_string(),
        },
        event(),
        NOW,
    )
    .expect("unknown");
    assert_eq!(status(&s, op), "UNKNOWN");

    // A recheck that denies (revoked, budget) stops the re-send; nothing is recorded.
    let attempts = attempts_of(&raw(&s), op).expect("attempts").len();
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            deny(),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err()
    );
    assert_eq!(attempts_of(&raw(&s), op).expect("attempts").len(), attempts);
    assert_eq!(status(&s, op), "UNKNOWN");

    // Re-sending with the same key is a reconciliation step: the status stays UNKNOWN.
    let resend = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("resend");
    assert_eq!(status(&s, op), "UNKNOWN");
    end_attempt(
        &s.database,
        s.fence,
        op,
        resend.id.parse().expect("id"),
        AttemptResult::Unknown {
            error_class: "timeout".to_string(),
        },
        event(),
        NOW,
    )
    .expect("still unknown");
    assert_eq!(status(&s, op), "UNKNOWN");
    let last = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("again");
    end_attempt(
        &s.database,
        s.fence,
        op,
        last.id.parse().expect("id"),
        AttemptResult::Succeeded {
            receipt: json!({"ok": true}),
        },
        event(),
        NOW,
    )
    .expect("known");
    assert_eq!(status(&s, op), "SUCCEEDED");
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM events WHERE kind IN ('operation.dispatching', 'operation.unknown', 'attempt.started', 'attempt.ended', 'operation.succeeded')"
        ),
        6
    );
}

#[test]
fn settlement_ends_only_unknown_operations() {
    let s = setup("settle");
    let unknown = |step: &str| {
        let op = proposed(&s, step, DIGEST);
        let attempt = begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::ClassDefault),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW,
        )
        .expect("attempt");
        end_attempt(
            &s.database,
            s.fence,
            op,
            attempt.id.parse().expect("id"),
            AttemptResult::Unknown {
                error_class: "lost".to_string(),
            },
            event(),
            NOW,
        )
        .expect("unknown");
        op
    };
    let happened = unknown("happened");
    let receipt = json!({ "found": "by query" });
    settle(
        &s.database,
        s.fence,
        happened,
        Settlement::Happened {
            receipt: receipt.clone(),
        },
        event(),
        NOW,
    )
    .expect("settle");
    assert_eq!(status(&s, happened), "SUCCEEDED");
    assert_eq!(receipt_of(&raw(&s), happened).expect("read"), Some(receipt));

    let not = unknown("not");
    settle(
        &s.database,
        s.fence,
        not,
        Settlement::DidNotHappen,
        event(),
        NOW,
    )
    .expect("settle");
    assert_eq!(status(&s, not), "FAILED");

    let fresh = proposed(&s, "fresh", DIGEST);
    assert!(
        settle(
            &s.database,
            s.fence,
            fresh,
            Settlement::DidNotHappen,
            event(),
            NOW
        )
        .is_err()
    );
    assert!(
        settle(
            &s.database,
            s.fence,
            happened,
            Settlement::DidNotHappen,
            event(),
            NOW
        )
        .is_err()
    );
}

#[test]
fn stale_fences_change_nothing() {
    let s = setup("fence");
    let (op, approval) = awaiting(&s, "a", DIGEST, LATER);
    approve(&s, approval);
    let stale = Fence {
        run: s.fence.run,
        value: 0,
    };
    let events = count(&s, "SELECT count(*) FROM events");
    assert!(matches!(
        begin_attempt(
            &s.database,
            stale,
            op,
            allow(Basis::Approval(approval)),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        ),
        Err(LedgerError::StaleFence { .. })
    ));
    assert!(matches!(
        record_decision(&s.database, stale, op, deny(), None, event(), NOW),
        Err(LedgerError::StaleFence { .. })
    ));
    assert!(matches!(
        settle(
            &s.database,
            stale,
            op,
            Settlement::DidNotHappen,
            event(),
            NOW
        ),
        Err(LedgerError::StaleFence { .. })
    ));
    assert!(matches!(
        close_unapproved(&s.database, stale, op, "x", event(), NOW),
        Err(LedgerError::StaleFence { .. })
    ));
    assert_eq!(count(&s, "SELECT count(*) FROM events"), events);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM approvals WHERE consumed_at IS NOT NULL"
        ),
        0
    );
}

#[test]
fn grants_round_trip_and_revocation_is_recorded() {
    let s = setup("grants");
    let grant = Grant {
        id: GrantId::new(&mut SystemIds),
        workspace: s.workspace,
        tool_id: "fake.write_idempotent".to_string(),
        operation: "write".to_string(),
        connection: Some(ConnectionId::new(&mut SystemIds)),
        destination: Some("ops@example.test".to_string()),
        param_bounds: vec![
            ParamBound {
                name: "to".to_string(),
                rule: BoundRule::Equals("ops@example.test".to_string()),
            },
            ParamBound {
                name: "count".to_string(),
                rule: BoundRule::AtMost(3),
            },
        ],
        data_class: DataClass::Internal,
        expires_at: LATER,
        revoked_at: None,
    };
    insert_grant(&s.database, grant.clone(), event(), NOW).expect("insert");
    assert_eq!(
        grants_of(&raw(&s), s.workspace).expect("read"),
        vec![grant.clone()]
    );
    revoke_grant(&s.database, grant.id, event(), LATER).expect("revoke");
    assert_eq!(
        grants_of(&raw(&s), s.workspace).expect("read")[0].revoked_at,
        Some(LATER)
    );
    assert!(
        revoke_grant(&s.database, grant.id, event(), LATER).is_err(),
        "revoked once"
    );
    assert!(
        grants_of(&raw(&s), WorkspaceId::new(&mut SystemIds))
            .expect("read")
            .is_empty()
    );
    let stream = StreamId::Workspace(s.workspace);
    let check = verify_chain(&raw(&s), &stream).expect("verify");
    assert!(check.broken.is_none());
    assert_eq!(check.events, 2);
}

// ADR-033 (M5 T5.1): an operation that waits for its account.

/// An operation dispatched with policy's allowance, and its open attempt.
fn dispatching(s: &Setup, step: &str) -> (OperationId, AttemptId) {
    let op = proposed(s, step, DIGEST);
    let attempt = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch");
    (op, attempt.id.parse().expect("attempt id"))
}

fn account_required() -> AttemptResult {
    AttemptResult::AccountRequired {
        error_class: "account_refused".to_string(),
        reason: Some("the service refused the account's token (401)".to_string()),
    }
}

fn run_status(s: &Setup) -> String {
    raw(s)
        .query_row(
            "SELECT status FROM runs WHERE id = ?1",
            params![s.fence.run.to_string()],
            |r| r.get(0),
        )
        .expect("run status")
}

/// The run waits for a connection, as the engine makes it wait.
fn wait_for_connection(s: &Setup, op: OperationId) {
    wait(
        &s.database,
        s.fence,
        WaitingReason::ConnectionRequired,
        json!({ "operation": op.to_string() }),
        event(),
        NOW,
    )
    .expect("wait");
}

#[test]
fn an_account_failure_closes_the_attempt_and_waits_only_from_dispatching() {
    let s = setup("account-wait");
    let (op, attempt) = dispatching(&s, "a");
    let record = end_attempt(
        &s.database,
        s.fence,
        op,
        attempt,
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    assert_eq!(record.status, OperationStatus::AwaitingAccount);
    let attempts: Vec<(i64, bool, Option<String>, Option<String>)> = attempts_of(&raw(&s), op)
        .expect("attempts")
        .into_iter()
        .map(|a| (a.n, a.ended_at.is_some(), a.outcome, a.error_class))
        .collect();
    assert_eq!(
        attempts,
        [(
            1,
            true,
            Some("ACCOUNT_REQUIRED".to_string()),
            Some("account_refused".to_string())
        )],
        "the attempt is closed: no attempt is open while the operation waits"
    );
    let payload = last_payload_of(&raw(&s), op, "operation.awaiting_account")
        .expect("read")
        .expect("event");
    assert_eq!(payload["error_class"], "account_refused");
    assert_eq!(
        payload["reason"],
        "the service refused the account's token (401)"
    );
    // It is never dispatched again by itself, nor settled.
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::ClassDefault),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err()
    );
    assert!(
        settle(
            &s.database,
            s.fence,
            op,
            Settlement::DidNotHappen,
            event(),
            NOW
        )
        .is_err()
    );
    assert_eq!(status(&s, op), "AWAITING_ACCOUNT");

    // An UNKNOWN operation never waits for its account: its first outcome is not known, so a
    // refusal met while re-sending it leaves it UNKNOWN.
    let (unknown, first) = dispatching(&s, "b");
    end_attempt(
        &s.database,
        s.fence,
        unknown,
        first,
        AttemptResult::Unknown {
            error_class: "timeout".to_string(),
        },
        event(),
        NOW,
    )
    .expect("unknown");
    let resend = begin_attempt(
        &s.database,
        s.fence,
        unknown,
        allow(Basis::ClassDefault),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("re-send");
    assert!(
        end_attempt(
            &s.database,
            s.fence,
            unknown,
            resend.id.parse().expect("id"),
            account_required(),
            event(),
            NOW
        )
        .is_err()
    );
    assert_eq!(status(&s, unknown), "UNKNOWN");
}

#[test]
fn a_new_token_makes_the_waiting_operation_an_intent_again_and_queues_its_run() {
    let s = setup("account-ready");
    let run = s.fence.run;
    let (op, attempt) = dispatching(&s, "a");
    // Dispatching, not waiting: refused.
    assert!(account_ready(&s.database, run, op, event(), event(), NOW).is_err());
    end_attempt(
        &s.database,
        s.fence,
        op,
        attempt,
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    // The run is not waiting for a connection yet: refused, nothing changes.
    assert!(account_ready(&s.database, run, op, event(), event(), NOW).is_err());
    assert_eq!(status(&s, op), "AWAITING_ACCOUNT");
    assert_eq!(run_status(&s), "ACTIVE");

    wait_for_connection(&s, op);
    let record = account_ready(&s.database, run, op, event(), event(), LATER).expect("ready");
    assert_eq!(record.status, OperationStatus::Proposed);
    assert_eq!(run_status(&s), "QUEUED");
    let again = last_payload_of(&raw(&s), op, "operation.proposed")
        .expect("read")
        .expect("event");
    assert_eq!(again["after"], "AWAITING_ACCOUNT");
    assert_eq!(again["kind"], "TOOL");
    // Done once: the second finds nothing waiting.
    assert!(account_ready(&s.database, run, op, event(), event(), LATER).is_err());
    assert!(
        verify_chain(&raw(&s), &StreamId::Run(run))
            .expect("chain")
            .broken
            .is_none()
    );
}

#[test]
fn a_run_waiting_for_something_else_is_not_queued_by_a_token() {
    let s = setup("account-other-wait");
    let (op, attempt) = dispatching(&s, "a");
    end_attempt(
        &s.database,
        s.fence,
        op,
        attempt,
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    wait(
        &s.database,
        s.fence,
        WaitingReason::Approval,
        json!({}),
        event(),
        NOW,
    )
    .expect("wait");
    assert!(account_ready(&s.database, s.fence.run, op, event(), event(), NOW).is_err());
    assert_eq!(status(&s, op), "AWAITING_ACCOUNT");
    assert_eq!(run_status(&s), "WAITING");
}

#[test]
fn the_approval_used_by_the_first_attempt_is_never_used_again() {
    let s = setup("account-approval");
    let (op, first) = awaiting(&s, "a", DIGEST, LATER);
    approve(&s, first);
    let attempt = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::Approval(first)),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch with the approval");
    end_attempt(
        &s.database,
        s.fence,
        op,
        attempt.id.parse().expect("id"),
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    wait_for_connection(&s, op);
    account_ready(&s.database, s.fence.run, op, event(), event(), NOW).expect("ready");

    // From PROPOSED the dispatcher decides again; the consumed approval is not authority.
    assert!(
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::Approval(first)),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW
        )
        .is_err(),
        "a consumed approval is never used twice"
    );
    let second = ApprovalId::new(&mut SystemIds);
    record_decision(
        &s.database,
        s.fence,
        op,
        require(),
        Some(NewApproval {
            id: second,
            expires_at: LATER,
            subject: json!({ "tool": "fake.write", "step": "a" }),
        }),
        event(),
        NOW,
    )
    .expect("a new approval is asked");
    approve(&s, second);
    let again = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(Basis::Approval(second)),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch with the new approval");
    assert_eq!(again.n, 2, "the second attempt of the same operation");
    let approvals: Vec<(String, bool)> = approvals_of(&raw(&s), op)
        .expect("approvals")
        .into_iter()
        .map(|a| (a.id.to_string(), a.consumed_at.is_some()))
        .collect();
    assert_eq!(
        approvals,
        [(first.to_string(), true), (second.to_string(), true)]
    );
}

#[test]
fn a_waiting_operation_fails_when_its_account_is_gone_and_is_cancelled_with_its_run() {
    let s = setup("account-close");
    let (gone, attempt) = dispatching(&s, "a");
    end_attempt(
        &s.database,
        s.fence,
        gone,
        attempt,
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    let record = fail_awaiting_account(
        &s.database,
        s.fence,
        gone,
        "account_unavailable",
        event(),
        NOW,
    )
    .expect("fails");
    assert_eq!(record.status, OperationStatus::Failed);
    let payload = last_payload_of(&raw(&s), gone, "operation.failed")
        .expect("read")
        .expect("event");
    assert_eq!(payload["error_class"], "account_unavailable");
    // Only a waiting operation fails this way.
    let (other, _) = dispatching(&s, "b");
    assert!(
        fail_awaiting_account(
            &s.database,
            s.fence,
            other,
            "account_unavailable",
            event(),
            NOW
        )
        .is_err()
    );

    let (waiting, attempt) = dispatching(&s, "c");
    end_attempt(
        &s.database,
        s.fence,
        waiting,
        attempt,
        account_required(),
        event(),
        NOW,
    )
    .expect("waits");
    let closure = close(&s.database, s.fence, RunStatus::Cancelled, event(), NOW).expect("cancel");
    assert!(closure.cancelled.contains(&waiting.to_string()));
    assert_eq!(status(&s, waiting), "CANCELLED");
}

/// A grant for `fake.read` in the setup's workspace, valid until `expires_at`.
fn read_grant(s: &Setup, expires_at: Timestamp) -> Grant {
    Grant {
        id: GrantId::new(&mut SystemIds),
        workspace: s.workspace,
        tool_id: "fake.read".to_string(),
        operation: "read".to_string(),
        connection: None,
        destination: None,
        param_bounds: Vec::new(),
        data_class: DataClass::Internal,
        expires_at,
        revoked_at: None,
    }
}

/// M5 T5.15 (external audit F9): the dispatcher reads the grants, decides, then opens the
/// attempt. A grant revoked or expired in between is not used, as an approval is not.
#[test]
fn an_attempt_allowed_by_a_grant_starts_only_while_the_grant_holds() {
    let s = setup("grant-recheck");
    let start = |op: OperationId, grant: GrantId| {
        begin_attempt(
            &s.database,
            s.fence,
            op,
            allow(Basis::Grant(grant)),
            AttemptId::new(&mut SystemIds),
            event(),
            NOW,
        )
    };

    let revoked = read_grant(&s, LATER);
    insert_grant(&s.database, revoked.clone(), event(), NOW).expect("insert");
    revoke_grant(&s.database, revoked.id, event(), NOW).expect("revoke");
    let expired = read_grant(&s, NOW);
    insert_grant(&s.database, expired.clone(), event(), NOW).expect("insert");
    let unknown = GrantId::new(&mut SystemIds);
    for (step, grant, why) in [
        ("revoked", revoked.id, "revoked"),
        ("expired", expired.id, "expired"),
        ("unknown", unknown, "no such grant"),
    ] {
        let op = proposed(&s, step, DIGEST);
        let result = start(op, grant);
        assert!(
            matches!(&result, Err(LedgerError::GrantUnusable(reason)) if reason.contains(why)),
            "{step}: {result:?}"
        );
        assert_eq!(status(&s, op), "PROPOSED", "{step}: nothing changed");
    }
    assert_eq!(count(&s, "SELECT count(*) FROM attempts"), 0);

    let valid = read_grant(&s, LATER);
    insert_grant(&s.database, valid.clone(), event(), NOW).expect("insert");
    let op = proposed(&s, "valid", DIGEST);
    start(op, valid.id).expect("a grant that holds");
    assert_eq!(status(&s, op), "DISPATCHING");
}

/// The approvals still waiting, by id.
fn waiting_ids(s: &Setup) -> Vec<String> {
    pending_approvals(&raw(s), NOW)
        .expect("pending")
        .into_iter()
        .map(|pending| pending.approval_id)
        .collect()
}

/// The payload of the latest event of `kind`.
fn latest_payload(s: &Setup, kind: &str) -> serde_json::Value {
    let body: String = raw(s)
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = ?1 ORDER BY e.seq DESC LIMIT 1",
            params![kind],
            |r| r.get(0),
        )
        .expect("its event");
    serde_json::from_str(&body).expect("json")
}

/// Eighth independent review, 30 Nov 2026 (finding 1): refusing a tool, and removing its
/// server, withdraw the approvals still waiting about that tool, and the event says which.
/// Another tool's waiting approval stays until its own server goes, and an approval the
/// person already gave is never touched (the dispatcher refuses its call once the tool
/// changed).
#[test]
fn refusing_a_tool_or_removing_its_server_withdraws_only_its_waiting_approvals() {
    use delego_domain::{Locality, SideEffectClass};
    use delego_ledger::{
        ListedTool, NewToolServer, ReviewDecision, ToolApproval, add_tool_server,
        remove_tool_server, review_tool,
    };
    let s = setup("withdrawn");
    let listed = |name: &str, digest: &str| ListedTool {
        name: name.to_string(),
        description: format!("The {name} tool."),
        input_schema: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
        annotations: json!({"readOnlyHint": true}),
        digest: digest.to_string(),
    };
    let server = add_tool_server(
        &s.database,
        s.workspace,
        NewToolServer {
            id: ConnectionId::new(&mut SystemIds),
            name: "docs".to_string(),
            url: "https://tools.example.test/mcp".to_string(),
            locality: Locality::Remote,
            label: "Example docs".to_string(),
            protocol_version: "2025-06-18".to_string(),
            tools: vec![listed("search", "d1"), listed("lookup", "l1")],
        },
        event(),
        NOW,
    )
    .expect("added")
    .id;
    for (name, digest) in [("search", "d1"), ("lookup", "l1")] {
        review_tool(
            &s.database,
            s.workspace,
            &server,
            name,
            ReviewDecision::Approve(ToolApproval {
                digest: digest.to_string(),
                class: SideEffectClass::R1,
                egress: true,
                schema: json!({"type": "object", "properties": {"query": {"type": "string"}},
                               "additionalProperties": false}),
                description: "Searches the example documentation.".to_string(),
            }),
            event(),
            NOW,
        )
        .expect("approved");
    }
    let asked = |step: &str, digest: [u8; 32], tool: &str| -> ApprovalId {
        let op = proposed(&s, step, digest);
        let approval = ApprovalId::new(&mut SystemIds);
        record_decision(
            &s.database,
            s.fence,
            op,
            require(),
            Some(NewApproval {
                id: approval,
                expires_at: LATER,
                subject: json!({ "tool": tool, "step": step }),
            }),
            event(),
            NOW,
        )
        .expect("asked");
        approval
    };
    let given = asked("given", [1; 32], "mcp.docs.search");
    approve(&s, given);
    let waiting = asked("waiting", [2; 32], "mcp.docs.search");
    let other = asked("other", [3; 32], "mcp.docs.lookup");
    assert_eq!(waiting_ids(&s), [waiting.to_string(), other.to_string()]);
    let given_expiry = || -> i64 {
        raw(&s)
            .query_row(
                "SELECT expires_at FROM approvals WHERE id = ?1 AND decision = 'APPROVED'",
                params![given.to_string()],
                |r| r.get(0),
            )
            .expect("the given approval, as it was")
    };

    // Refused: only its waiting approval leaves the queue.
    review_tool(
        &s.database,
        s.workspace,
        &server,
        "search",
        ReviewDecision::Refuse,
        event(),
        NOW,
    )
    .expect("refused");
    assert_eq!(waiting_ids(&s), [other.to_string()]);
    assert_eq!(
        latest_payload(&s, "tool.reviewed")["approvals_withdrawn"],
        json!([waiting.to_string()])
    );
    assert_eq!(given_expiry(), LATER.unix_millis());

    // Its server removed: the other tool's waiting approval leaves too.
    remove_tool_server(&s.database, s.workspace, &server, event(), NOW).expect("removed");
    assert_eq!(waiting_ids(&s), Vec::<String>::new());
    assert_eq!(
        latest_payload(&s, "tool_server.removed")["approvals_withdrawn"],
        json!([other.to_string()])
    );
    assert_eq!(given_expiry(), LATER.unix_millis());
}
