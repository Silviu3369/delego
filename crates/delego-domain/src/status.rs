//! Run and operation statuses and their allowed transitions (architecture.md §8.1, §8.3).
//!
//! Status drives recovery. Phase is display only and has no transitions. The transition tables
//! below are the single definition in code; architecture.md §8.1 and §8.3.1 describe the same
//! tables in prose.

use std::fmt;

/// Run status. Drives recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunStatus {
    Queued,
    Active,
    Waiting,
    Succeeded,
    Failed,
    Cancelled,
    Expired,
}

impl RunStatus {
    /// Every status, once.
    pub const ALL: [RunStatus; 7] = [
        RunStatus::Queued,
        RunStatus::Active,
        RunStatus::Waiting,
        RunStatus::Succeeded,
        RunStatus::Failed,
        RunStatus::Cancelled,
        RunStatus::Expired,
    ];

    /// The name stored in the database and shown in the audit trail.
    pub const fn as_str(self) -> &'static str {
        match self {
            RunStatus::Queued => "QUEUED",
            RunStatus::Active => "ACTIVE",
            RunStatus::Waiting => "WAITING",
            RunStatus::Succeeded => "SUCCEEDED",
            RunStatus::Failed => "FAILED",
            RunStatus::Cancelled => "CANCELLED",
            RunStatus::Expired => "EXPIRED",
        }
    }

    /// The value with this stored name, if any.
    pub fn parse(name: &str) -> Option<RunStatus> {
        RunStatus::ALL
            .into_iter()
            .find(|value| value.as_str() == name)
    }

    /// A terminal run never changes status again.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled | RunStatus::Expired
        )
    }

    /// Whether a run may move from `self` to `to`.
    ///
    /// Invariant: terminal statuses have no outgoing transitions, and only code reaches
    /// `Succeeded` (completion checks, never a model saying "done").
    pub const fn check_transition(self, to: RunStatus) -> Result<(), TransitionError> {
        use RunStatus::*;
        let allowed = match (self, to) {
            // A worker claims the run's lease.
            (Queued, Active) => true,
            // Needs approval, user input, a retry delay or reconciliation.
            (Active, Waiting) => true,
            // Safe retry: give the lease back.
            (Active, Queued) => true,
            // Completion checks passed in code.
            (Active, Succeeded) => true,
            // Fatal error.
            (Active, Failed) => true,
            // Authorised continuation after waiting.
            (Waiting, Queued) => true,
            // Any non-terminal status can be cancelled or reach its deadline.
            (Queued | Active | Waiting, Cancelled) => true,
            (Queued | Active | Waiting, Expired) => true,
            _ => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(TransitionError::Run { from: self, to })
        }
    }
}

/// Why a run is waiting. Meaningful only while the run is `Waiting`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WaitingReason {
    Approval,
    UserInput,
    RetryDelay,
    Reconciliation,
    MissingCapability,
    ProviderUnavailable,
    ConnectionRequired,
}

impl WaitingReason {
    /// Every value, once.
    pub const ALL: [WaitingReason; 7] = [
        WaitingReason::Approval,
        WaitingReason::UserInput,
        WaitingReason::RetryDelay,
        WaitingReason::Reconciliation,
        WaitingReason::MissingCapability,
        WaitingReason::ProviderUnavailable,
        WaitingReason::ConnectionRequired,
    ];

    /// The name stored in the database and shown in the audit trail.
    pub const fn as_str(self) -> &'static str {
        match self {
            WaitingReason::Approval => "APPROVAL",
            WaitingReason::UserInput => "USER_INPUT",
            WaitingReason::RetryDelay => "RETRY_DELAY",
            WaitingReason::Reconciliation => "RECONCILIATION",
            WaitingReason::MissingCapability => "MISSING_CAPABILITY",
            WaitingReason::ProviderUnavailable => "PROVIDER_UNAVAILABLE",
            WaitingReason::ConnectionRequired => "CONNECTION_REQUIRED",
        }
    }

    /// The value with this stored name, if any.
    pub fn parse(name: &str) -> Option<WaitingReason> {
        WaitingReason::ALL
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// What a run is doing, for display only. Never drives recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Preparing,
    Retrieving,
    Planning,
    Acting,
    Verifying,
    Finalising,
}

impl Phase {
    /// Every value, once.
    pub const ALL: [Phase; 6] = [
        Phase::Preparing,
        Phase::Retrieving,
        Phase::Planning,
        Phase::Acting,
        Phase::Verifying,
        Phase::Finalising,
    ];

    /// The name stored in the database and shown in the audit trail.
    pub const fn as_str(self) -> &'static str {
        match self {
            Phase::Preparing => "PREPARING",
            Phase::Retrieving => "RETRIEVING",
            Phase::Planning => "PLANNING",
            Phase::Acting => "ACTING",
            Phase::Verifying => "VERIFYING",
            Phase::Finalising => "FINALISING",
        }
    }

    /// The value with this stored name, if any.
    pub fn parse(name: &str) -> Option<Phase> {
        Phase::ALL.into_iter().find(|value| value.as_str() == name)
    }
}

/// Operation status (architecture.md §8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperationStatus {
    Proposed,
    Denied,
    AwaitingApproval,
    Dispatching,
    Succeeded,
    Failed,
    /// The outcome of a dispatched operation is ambiguous; only reconciliation resolves it.
    Unknown,
    /// Closed before dispatch because its run was cancelled. Distinct from `Denied`, so the
    /// audit trail never shows a cancellation as a refusal.
    Cancelled,
    /// The attempt ended with "nothing happened, the account must be fixed" (the token is not
    /// stored, or the service refused it before writing anything); no attempt is open. It waits
    /// for the person's new token (ADR-033).
    AwaitingAccount,
}

impl OperationStatus {
    /// Every status, once.
    pub const ALL: [OperationStatus; 9] = [
        OperationStatus::Proposed,
        OperationStatus::Denied,
        OperationStatus::AwaitingApproval,
        OperationStatus::Dispatching,
        OperationStatus::Succeeded,
        OperationStatus::Failed,
        OperationStatus::Unknown,
        OperationStatus::Cancelled,
        OperationStatus::AwaitingAccount,
    ];

    /// The name stored in the database and shown in the audit trail.
    pub const fn as_str(self) -> &'static str {
        match self {
            OperationStatus::Proposed => "PROPOSED",
            OperationStatus::Denied => "DENIED",
            OperationStatus::AwaitingApproval => "AWAITING_APPROVAL",
            OperationStatus::Dispatching => "DISPATCHING",
            OperationStatus::Succeeded => "SUCCEEDED",
            OperationStatus::Failed => "FAILED",
            OperationStatus::Unknown => "UNKNOWN",
            OperationStatus::Cancelled => "CANCELLED",
            OperationStatus::AwaitingAccount => "AWAITING_ACCOUNT",
        }
    }

    /// The value with this stored name, if any.
    pub fn parse(name: &str) -> Option<OperationStatus> {
        OperationStatus::ALL
            .into_iter()
            .find(|value| value.as_str() == name)
    }

    /// A terminal operation never changes status again.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            OperationStatus::Denied
                | OperationStatus::Succeeded
                | OperationStatus::Failed
                | OperationStatus::Cancelled
        )
    }

    /// Whether an operation may move from `self` to `to`.
    ///
    /// Invariants: nothing reaches `Dispatching` except from `Proposed` (policy allowed it) or
    /// `AwaitingApproval` (an approval was consumed); `Unknown` never goes back to
    /// `Dispatching` (no blind retry after an ambiguous side effect: re-sending with the same
    /// idempotency key is a reconciliation step that stays in `Unknown` until the outcome is
    /// established); only operations without an effect can be cancelled (never dispatched, or
    /// waiting for their account); an operation waiting for its account goes back only to
    /// `Proposed`, so its authority is decided again and a consumed approval is never reused
    /// (ADR-033).
    pub const fn check_transition(self, to: OperationStatus) -> Result<(), TransitionError> {
        use OperationStatus::*;
        let allowed = match (self, to) {
            // Policy decided: deny, require approval, or allow.
            (Proposed, Denied) => true,
            (Proposed, AwaitingApproval) => true,
            (Proposed, Dispatching) => true,
            // The approval is consumed atomically with this transition.
            (AwaitingApproval, Dispatching) => true,
            // The user denied, the approval expired, or authority was revoked first.
            (AwaitingApproval, Denied) => true,
            // A receipt was committed, a definite failure was classified, or the outcome is
            // ambiguous.
            (Dispatching, Succeeded) => true,
            (Dispatching, Failed) => true,
            (Dispatching, Unknown) => true,
            // Reconciliation established the outcome; how it was established stays in the
            // events and attempts.
            (Unknown, Succeeded) => true,
            (Unknown, Failed) => true,
            // The run was cancelled before this operation was dispatched.
            (Proposed, Cancelled) => true,
            (AwaitingApproval, Cancelled) => true,
            // ADR-033: nothing happened and the account must be fixed; the attempt is closed.
            (Dispatching, AwaitingAccount) => true,
            // The person entered a new token: the intent stands, its authority is decided again.
            (AwaitingAccount, Proposed) => true,
            // The account was removed or changed meanwhile.
            (AwaitingAccount, Failed) => true,
            // The run was cancelled while the operation waited for its account.
            (AwaitingAccount, Cancelled) => true,
            _ => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(TransitionError::Operation { from: self, to })
        }
    }
}

/// A status change that the transition table does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionError {
    Run {
        from: RunStatus,
        to: RunStatus,
    },
    Operation {
        from: OperationStatus,
        to: OperationStatus,
    },
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransitionError::Run { from, to } => {
                write!(f, "run status cannot change from {from:?} to {to:?}")
            }
            TransitionError::Operation { from, to } => {
                write!(f, "operation status cannot change from {from:?} to {to:?}")
            }
        }
    }
}

impl std::error::Error for TransitionError {}

#[cfg(test)]
mod tests {
    use super::*;

    // The expected tables are written out independently of the `match` above. The tests below
    // check every (from, to) pair: everything listed must be allowed, everything else must be
    // rejected with the right error. The forbidden set is generated, not hand-picked.

    const RUN_ALLOWED: &[(RunStatus, RunStatus)] = {
        use RunStatus::*;
        &[
            (Queued, Active),
            (Active, Waiting),
            (Active, Queued),
            (Active, Succeeded),
            (Active, Failed),
            (Waiting, Queued),
            (Queued, Cancelled),
            (Active, Cancelled),
            (Waiting, Cancelled),
            (Queued, Expired),
            (Active, Expired),
            (Waiting, Expired),
        ]
    };

    const OPERATION_ALLOWED: &[(OperationStatus, OperationStatus)] = {
        use OperationStatus::*;
        &[
            (Proposed, Denied),
            (Proposed, AwaitingApproval),
            (Proposed, Dispatching),
            (AwaitingApproval, Dispatching),
            (AwaitingApproval, Denied),
            (Dispatching, Succeeded),
            (Dispatching, Failed),
            (Dispatching, Unknown),
            // Decided 1 Nov 2026: reconciliation ends in the established outcome.
            (Unknown, Succeeded),
            (Unknown, Failed),
            // Decided 1 Nov 2026: cancelling a run closes undispatched operations.
            (Proposed, Cancelled),
            (AwaitingApproval, Cancelled),
            // ADR-033 (14 Nov 2026): an operation whose account must be fixed waits; a new
            // token makes it an intent again, to be authorised again; it can fail or be
            // cancelled meanwhile.
            (Dispatching, AwaitingAccount),
            (AwaitingAccount, Proposed),
            (AwaitingAccount, Failed),
            (AwaitingAccount, Cancelled),
        ]
    };

    /// Position of a run status in `ALL`. The exhaustive `match` makes a new variant a compile
    /// error here until it is added, and the test below then demands it in `ALL` as well.
    fn run_ordinal(status: RunStatus) -> usize {
        match status {
            RunStatus::Queued => 0,
            RunStatus::Active => 1,
            RunStatus::Waiting => 2,
            RunStatus::Succeeded => 3,
            RunStatus::Failed => 4,
            RunStatus::Cancelled => 5,
            RunStatus::Expired => 6,
        }
    }

    fn operation_ordinal(status: OperationStatus) -> usize {
        match status {
            OperationStatus::Proposed => 0,
            OperationStatus::Denied => 1,
            OperationStatus::AwaitingApproval => 2,
            OperationStatus::Dispatching => 3,
            OperationStatus::Succeeded => 4,
            OperationStatus::Failed => 5,
            OperationStatus::Unknown => 6,
            OperationStatus::Cancelled => 7,
            OperationStatus::AwaitingAccount => 8,
        }
    }

    #[test]
    fn all_lists_every_run_status_once_in_order() {
        for (index, status) in RunStatus::ALL.iter().enumerate() {
            assert_eq!(run_ordinal(*status), index);
        }
    }

    #[test]
    fn all_lists_every_operation_status_once_in_order() {
        for (index, status) in OperationStatus::ALL.iter().enumerate() {
            assert_eq!(operation_ordinal(*status), index);
        }
    }

    #[test]
    fn run_transitions_are_exactly_the_table() {
        let mut allowed = 0;
        let mut forbidden = 0;
        for from in RunStatus::ALL {
            for to in RunStatus::ALL {
                let result = from.check_transition(to);
                if RUN_ALLOWED.contains(&(from, to)) {
                    assert_eq!(result, Ok(()), "{from:?} -> {to:?} must be allowed");
                    allowed += 1;
                } else {
                    assert_eq!(
                        result,
                        Err(TransitionError::Run { from, to }),
                        "{from:?} -> {to:?} must be rejected"
                    );
                    forbidden += 1;
                }
            }
        }
        assert_eq!(allowed, RUN_ALLOWED.len(), "the table lists a pair twice");
        assert_eq!(allowed + forbidden, 49);
    }

    #[test]
    fn operation_transitions_are_exactly_the_table() {
        let mut allowed = 0;
        let mut forbidden = 0;
        for from in OperationStatus::ALL {
            for to in OperationStatus::ALL {
                let result = from.check_transition(to);
                if OPERATION_ALLOWED.contains(&(from, to)) {
                    assert_eq!(result, Ok(()), "{from:?} -> {to:?} must be allowed");
                    allowed += 1;
                } else {
                    assert_eq!(
                        result,
                        Err(TransitionError::Operation { from, to }),
                        "{from:?} -> {to:?} must be rejected"
                    );
                    forbidden += 1;
                }
            }
        }
        assert_eq!(
            allowed,
            OPERATION_ALLOWED.len(),
            "the table lists a pair twice"
        );
        assert_eq!(allowed + forbidden, 81);
    }

    #[test]
    fn terminal_statuses_have_no_way_out() {
        for from in RunStatus::ALL.into_iter().filter(|s| s.is_terminal()) {
            for to in RunStatus::ALL {
                assert!(from.check_transition(to).is_err(), "{from:?} -> {to:?}");
            }
        }
        for from in OperationStatus::ALL.into_iter().filter(|s| s.is_terminal()) {
            for to in OperationStatus::ALL {
                assert!(from.check_transition(to).is_err(), "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn non_terminal_statuses_can_always_move_on() {
        for from in RunStatus::ALL.into_iter().filter(|s| !s.is_terminal()) {
            assert!(
                RunStatus::ALL
                    .iter()
                    .any(|to| from.check_transition(*to).is_ok())
            );
        }
        for from in OperationStatus::ALL
            .into_iter()
            .filter(|s| !s.is_terminal())
        {
            assert!(
                OperationStatus::ALL
                    .iter()
                    .any(|to| from.check_transition(*to).is_ok())
            );
        }
    }

    #[test]
    fn dispatch_is_reached_only_through_policy_or_a_consumed_approval() {
        use OperationStatus::*;
        let sources: Vec<OperationStatus> = OperationStatus::ALL
            .into_iter()
            .filter(|from| from.check_transition(Dispatching).is_ok())
            .collect();
        assert_eq!(sources, vec![Proposed, AwaitingApproval]);
    }

    #[test]
    fn unknown_outcome_is_never_retried_blindly() {
        use OperationStatus::*;
        let targets: Vec<OperationStatus> = OperationStatus::ALL
            .into_iter()
            .filter(|to| Unknown.check_transition(*to).is_ok())
            .collect();
        // Never back to Dispatching: re-sending with the same idempotency key is a
        // reconciliation step, not a new dispatch (decided 1 Nov 2026).
        assert_eq!(targets, vec![Succeeded, Failed]);
    }

    #[test]
    fn only_undispatched_operations_can_be_cancelled() {
        use OperationStatus::*;
        let sources: Vec<OperationStatus> = OperationStatus::ALL
            .into_iter()
            .filter(|from| from.check_transition(Cancelled).is_ok())
            .collect();
        // ADR-033: an operation waiting for its account has no effect and no open attempt.
        assert_eq!(sources, vec![Proposed, AwaitingApproval, AwaitingAccount]);
    }

    #[test]
    fn awaiting_account_comes_only_from_dispatching_and_ends_only_in_a_new_decision() {
        use OperationStatus::*;
        let into: Vec<OperationStatus> = OperationStatus::ALL
            .into_iter()
            .filter(|from| from.check_transition(AwaitingAccount).is_ok())
            .collect();
        assert_eq!(into, vec![Dispatching]);
        let out: Vec<OperationStatus> = OperationStatus::ALL
            .into_iter()
            .filter(|to| AwaitingAccount.check_transition(*to).is_ok())
            .collect();
        // Never straight back to Dispatching: the policy decides again from Proposed, so the
        // approval consumed by the first attempt is never used twice (ADR-033).
        assert_eq!(out, vec![Proposed, Failed, Cancelled]);
        assert!(!AwaitingAccount.is_terminal());
        assert!(Unknown.check_transition(AwaitingAccount).is_err());
    }

    #[test]
    fn only_an_active_run_can_succeed() {
        let sources: Vec<RunStatus> = RunStatus::ALL
            .into_iter()
            .filter(|from| from.check_transition(RunStatus::Succeeded).is_ok())
            .collect();
        assert_eq!(sources, vec![RunStatus::Active]);
    }

    #[test]
    fn stored_names_round_trip_and_are_unique() {
        fn check<T: Copy + PartialEq + std::fmt::Debug>(
            all: &[T],
            as_str: fn(T) -> &'static str,
            parse: fn(&str) -> Option<T>,
        ) {
            let mut seen = std::collections::BTreeSet::new();
            for value in all {
                let name = as_str(*value);
                assert!(
                    name.chars().all(|c| c.is_ascii_uppercase() || c == '_'),
                    "{name}"
                );
                assert!(seen.insert(name), "duplicate name {name}");
                assert_eq!(parse(name), Some(*value));
            }
            assert_eq!(parse("queued"), None);
            assert_eq!(parse(""), None);
        }
        check(&RunStatus::ALL, RunStatus::as_str, RunStatus::parse);
        check(
            &OperationStatus::ALL,
            OperationStatus::as_str,
            OperationStatus::parse,
        );
        check(
            &WaitingReason::ALL,
            WaitingReason::as_str,
            WaitingReason::parse,
        );
        check(&Phase::ALL, Phase::as_str, Phase::parse);
    }

    #[test]
    fn transition_errors_explain_themselves() {
        let error = RunStatus::Succeeded
            .check_transition(RunStatus::Active)
            .expect_err("terminal");
        assert_eq!(
            error.to_string(),
            "run status cannot change from Succeeded to Active"
        );
    }
}
