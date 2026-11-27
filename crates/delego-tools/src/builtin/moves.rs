//! The coordinator's moves as built-in tools (R2, inside Delego; M6 T6.4, ADR-034 §8):
//! `plan.rework`, `plan.mark`, `plan.stop` and `plan.next`.
//!
//! Invariants protected here:
//! - A tool passes the move to the ledger with the run the dispatcher names ([`ToolRun`]), never a
//!   step the arguments name. The ledger checks the move against the plan and applies it in one
//!   transaction (`delego_ledger::record_move`): only the latest run of a running coordinator
//!   step moves, and only within its own steps and the plan's bounds. A move refused there is a
//!   definite failure, with the ledger's reason, which the model gets back.
//! - These tools decide nothing themselves and reach nothing outside Delego: a stop asks Core to
//!   stop the plan (Core cancels its runs), a rework records issues and sends a step back.
//! - The same call re-sent after a lost answer is the same move: the operation's idempotency key
//!   is recorded with it.
//!
//! [`ToolRun`]: crate::tool::ToolRun

use super::{Builtins, descriptor, off_thread};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{EventId, SideEffectClass, SystemIds};
use delego_ledger::{ISSUE_MAX_CHARS, LedgerError, Move, NewMove, REWORK_ISSUES_MAX, record_move};
use serde_json::{Value, json};

/// Records `action` for the run of `invocation`, off the async threads.
fn moved<'a>(
    builtins: &Builtins,
    invocation: &ToolInvocation<'a>,
    action: Option<Move>,
) -> BoxFuture<'static, Result<ToolOutcome, ToolFailure>> {
    let builtins = builtins.clone();
    let run = invocation.run;
    let key = invocation.idempotency_key.to_string();
    off_thread(
        move || {
            let action =
                action.ok_or_else(|| ToolFailure::Definite("the move's arguments".to_string()))?;
            let now = builtins.clock.now();
            let record = record_move(
                &builtins.database,
                run.workspace,
                NewMove {
                    run: run.run,
                    action,
                    idempotency_key: key,
                    data_class: run.data_class.as_str().to_string(),
                },
                EventId::new(&mut SystemIds),
                now,
            )
            .map_err(|error| match error {
                LedgerError::InvalidOperation(reason) => ToolFailure::Definite(reason),
                other => ToolFailure::Definite(other.to_string()),
            })?;
            Ok(json!({
                "move": record.seq,
                "kind": record.kind.to_lowercase(),
                "target": record.target,
                "detail": record.detail,
            }))
        },
        ToolFailure::Ambiguous("the move stopped unexpectedly".to_string()),
    )
}

fn text(arguments: &Value, name: &str) -> Option<String> {
    arguments[name].as_str().map(str::to_string)
}

/// `plan.rework`: send a step this coordinator checks back, with the issues found.
pub struct PlanRework {
    builtins: Builtins,
}

impl PlanRework {
    pub const ID: &'static str = "plan.rework";

    pub fn new(builtins: Builtins) -> Self {
        PlanRework { builtins }
    }
}

impl Tool for PlanRework {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "rework",
            "As this plan's coordinator, sends a step you check back to be done again, with the \
             issues you found (1 to 10, each at most 500 characters), within the rounds the plan \
             allows. The step runs again after your run ends, and you run again after it. Only a \
             step you coordinate that succeeded can be sent back. Answers the move's number.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Sends a step this coordinator checks back, with the issues found.",
                "properties": {
                    "step": {"type": "string", "minLength": 1, "maxLength": 40},
                    "issues": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": REWORK_ISSUES_MAX,
                        "items": {"type": "string", "minLength": 1, "maxLength": ISSUE_MAX_CHARS}
                    }
                },
                "required": ["step", "issues"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let issues: Option<Vec<String>> = invocation.arguments["issues"].as_array().map(|issues| {
            issues
                .iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .collect()
        });
        let action = match (text(invocation.arguments, "step"), issues) {
            (Some(step), Some(issues)) => Some(Move::Rework { step, issues }),
            _ => None,
        };
        moved(&self.builtins, &invocation, action)
    }
}

/// `plan.mark`: mark an issue this coordinator found resolved, or open again.
pub struct PlanMark {
    builtins: Builtins,
}

impl PlanMark {
    pub const ID: &'static str = "plan.mark";

    pub fn new(builtins: Builtins) -> Self {
        PlanMark { builtins }
    }
}

impl Tool for PlanMark {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "mark",
            "As this plan's coordinator, marks an issue you found on a step you check (by its id, \
             as the work board lists it) resolved, or open again. Answers the move's number.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Marks an issue this coordinator found resolved or open.",
                "properties": {
                    "issue": {"type": "string", "minLength": 1, "maxLength": 128},
                    "resolved": {"type": "boolean"}
                },
                "required": ["issue", "resolved"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let action = match (
            text(invocation.arguments, "issue"),
            invocation.arguments["resolved"].as_bool(),
        ) {
            (Some(issue), Some(resolved)) => Some(Move::Mark { issue, resolved }),
            _ => None,
        };
        moved(&self.builtins, &invocation, action)
    }
}

/// `plan.stop`: recommend stopping the plan; it stops at once.
pub struct PlanStop {
    builtins: Builtins,
}

impl PlanStop {
    pub const ID: &'static str = "plan.stop";

    pub fn new(builtins: Builtins) -> Self {
        PlanStop { builtins }
    }
}

impl Tool for PlanStop {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "stop",
            "As this plan's coordinator, recommends stopping the plan, with your reason (at most \
             1,000 characters): Delego stops it at once and tells the person. Use it only when \
             the work cannot be made right within the plan. Answers the move's number.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Recommends stopping the plan; it stops at once.",
                "properties": {
                    "reason": {"type": "string", "minLength": 1, "maxLength": 1000}
                },
                "required": ["reason"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let action = text(invocation.arguments, "reason").map(|reason| Move::Stop { reason });
        moved(&self.builtins, &invocation, action)
    }
}

/// `plan.next`: choose which ready step starts next.
pub struct PlanNext {
    builtins: Builtins,
}

impl PlanNext {
    pub const ID: &'static str = "plan.next";

    pub fn new(builtins: Builtins) -> Self {
        PlanNext { builtins }
    }
}

impl Tool for PlanNext {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "next",
            "As this plan's coordinator, chooses which step starts next among those ready to \
             start (every step they wait for succeeded), by its key as the work board lists it. \
             Answers the move's number.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Chooses which ready step of the plan starts next.",
                "properties": {
                    "step": {"type": "string", "minLength": 1, "maxLength": 40}
                },
                "required": ["step"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let action = text(invocation.arguments, "step").map(|step| Move::Next { step });
        moved(&self.builtins, &invocation, action)
    }
}
