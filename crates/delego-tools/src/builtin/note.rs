//! `note.post`: a typed note to the run's plan, for the plan's other steps (R2, inside Delego;
//! M6 T6.3, ADR-034 §7).
//!
//! Invariants protected here:
//! - A note is posted for the step whose run the dispatcher names ([`ToolRun`]), never for a step
//!   the arguments name: the ledger finds the step from the run's task, and only the latest run
//!   of a running step of a running plan posts.
//! - A note is data: an observation (with the passage it rests on, if any), a question or a
//!   blocker, at most 1,000 characters. It starts no step, changes no plan and authorises
//!   nothing; the plan's other steps are shown it only as untrusted data.
//! - The same call re-sent after a lost answer is the same note: the operation's idempotency key
//!   is recorded with it.
//!
//! [`ToolRun`]: crate::tool::ToolRun

use super::{Builtins, descriptor, off_thread};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{EventId, SideEffectClass, SystemIds};
use delego_ledger::{LedgerError, NOTE_MAX_CHARS, NewNote, NoteKind, post_note};
use serde_json::{Value, json};

pub struct NotePost {
    builtins: Builtins,
}

impl NotePost {
    pub const ID: &'static str = "note.post";

    pub fn new(builtins: Builtins) -> Self {
        NotePost { builtins }
    }
}

fn kind_of(arguments: &Value) -> Option<NoteKind> {
    match arguments["kind"].as_str()? {
        "observation" => Some(NoteKind::Observation),
        "question" => Some(NoteKind::Question),
        "blocker" => Some(NoteKind::Blocker),
        _ => None,
    }
}

/// The passage an observation rests on, when both its parts are given.
fn passage_of(arguments: &Value) -> Option<Value> {
    let source = arguments["source_id"].as_str()?;
    let passage = arguments["passage"].as_u64()?;
    Some(json!({"source_id": source, "passage": passage}))
}

impl Tool for NotePost {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "post",
            "Posts a short note to this run's plan, for its other steps to see as data: an \
             `observation` (with the `source_id` and `passage` it rests on, if any), a \
             `question` or a `blocker`, at most 1,000 characters. Only a step of a plan posts \
             notes. A note asks nothing of anyone and changes nothing: the other steps read it \
             as information. Answers the note's number in the plan.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Posts a short note to this run's plan, for its other steps to see as data.",
                "properties": {
                    "kind": {"type": "string", "enum": ["observation", "question", "blocker"]},
                    "text": {"type": "string", "minLength": 1, "maxLength": NOTE_MAX_CHARS},
                    "source_id": {"type": "string", "minLength": 1, "maxLength": 64},
                    "passage": {"type": "integer", "minimum": 1, "maximum": 1_000_000}
                },
                "required": ["kind", "text"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let builtins = self.builtins.clone();
        let run = invocation.run;
        let kind = kind_of(invocation.arguments);
        let text = invocation.arguments["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let passage = passage_of(invocation.arguments);
        let key = invocation.idempotency_key.to_string();
        off_thread(
            move || {
                let kind = kind.ok_or_else(|| {
                    ToolFailure::Definite(
                        "a note's kind is observation, question or blocker".into(),
                    )
                })?;
                let note = NewNote {
                    run: run.run,
                    kind,
                    text,
                    passage,
                    data_class: run.data_class.as_str().to_string(),
                    idempotency_key: key,
                };
                let now = builtins.clock.now();
                let posted = post_note(
                    &builtins.database,
                    run.workspace,
                    note,
                    EventId::new(&mut SystemIds),
                    now,
                )
                .map_err(|error| match error {
                    LedgerError::InvalidOperation(reason) => ToolFailure::Definite(reason),
                    other => ToolFailure::Definite(other.to_string()),
                })?;
                Ok(json!({
                    "note": posted.seq,
                    "step": posted.step_key,
                    "kind": kind.as_str().to_lowercase(),
                }))
            },
            ToolFailure::Ambiguous("the note stopped unexpectedly".to_string()),
        )
    }
}
