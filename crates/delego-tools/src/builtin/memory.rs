//! `memory.propose`: a fact proposed for the person to keep (R2, local; M5 T5.7, ADR-017).
//!
//! A model only proposes. The candidate is recorded as PROPOSED, with the run that proposed it,
//! that run's taint and data class, and the passages it rests on; it reaches later runs only if
//! the person keeps it. The same call re-sent after a lost answer is the same proposal: the
//! operation's idempotency key is recorded with it.

use super::{Builtins, descriptor, off_thread};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{MemoryItemId, SideEffectClass, SystemIds};
use delego_ledger::{
    LedgerError, MEMORY_SOURCES_MAX, MEMORY_STATEMENT_MAX_CHARS, MemoryProposal, MemorySource,
    propose_memory,
};
use serde_json::{Value, json};

pub struct MemoryPropose {
    builtins: Builtins,
}

impl MemoryPropose {
    pub const ID: &'static str = "memory.propose";

    pub fn new(builtins: Builtins) -> Self {
        MemoryPropose { builtins }
    }
}

/// The cited passages, as the schema shaped them.
fn sources_of(arguments: &Value) -> Vec<MemorySource> {
    arguments["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|source| {
            Some(MemorySource {
                source_id: source["source_id"].as_str()?.to_string(),
                passage: u32::try_from(source["passage"].as_u64()?).ok()?,
            })
        })
        .collect()
}

impl Tool for MemoryPropose {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "propose",
            "Proposes one fact worth remembering for later tasks: its exact statement and the \
             passages it rests on (`source_id` and `passage`, as a search or read returned \
             them), or none when the fact comes from the person's own words. Nothing is \
             remembered unless the person keeps it. Answers the proposal's id.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Proposes one fact for the person to keep in Delego's memory.",
                "properties": {
                    "statement": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": MEMORY_STATEMENT_MAX_CHARS
                    },
                    "sources": {
                        "type": "array",
                        "maxItems": MEMORY_SOURCES_MAX,
                        "items": {
                            "type": "object",
                            "properties": {
                                "source_id": {"type": "string", "minLength": 1, "maxLength": 100},
                                "passage": {"type": "integer", "minimum": 0, "maximum": 1_000_000}
                            },
                            "required": ["source_id", "passage"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["statement"],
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
        let statement = invocation.arguments["statement"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let sources = sources_of(invocation.arguments);
        let key = invocation.idempotency_key.to_string();
        off_thread(
            move || {
                let proposal = MemoryProposal {
                    id: MemoryItemId::new(&mut SystemIds),
                    workspace: run.workspace,
                    run: run.run,
                    statement,
                    sources,
                    data_class: run.data_class,
                    key,
                };
                let now = builtins.clock.now();
                let record = propose_memory(
                    &builtins.database,
                    proposal,
                    delego_domain::EventId::new(&mut SystemIds),
                    now,
                )
                .map_err(|error| match error {
                    // Refused before anything was recorded: the model may correct the call.
                    LedgerError::InvalidOperation(reason) => ToolFailure::Definite(reason),
                    // May have been written: re-sending with the same key finds out.
                    other => ToolFailure::Ambiguous(other.to_string()),
                })?;
                Ok(json!({
                    "memory_item_id": record.id,
                    "status": record.status.as_str(),
                    "note": "proposed: it is remembered only if the person keeps it",
                }))
            },
            ToolFailure::Ambiguous("the proposal stopped unexpectedly".to_string()),
        )
    }
}
