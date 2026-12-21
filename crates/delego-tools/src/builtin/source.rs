//! `source.read`: one source of the run's scope, a bounded part at a time (R1, local).

use super::{
    Builtins, READ_MAX_BYTES, descriptor, off_thread, origin_for_model, scope_of, text_argument,
};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{SideEffectClass, WorkspaceId};
use delego_retrieval::{SourceText, read_source};
use delego_storage::rusqlite::Connection;
use serde_json::{Value, json};

pub struct SourceRead {
    builtins: Builtins,
}

impl SourceRead {
    pub const ID: &'static str = "source.read";

    pub fn new(builtins: Builtins) -> Self {
        SourceRead { builtins }
    }
}

/// A source's text as a receipt: passages from `start` up to, not including, `next` (to the
/// end when `next` is null), so a report can be checked against what was read (T2.15).
pub(super) fn source_receipt(
    reader: &Connection,
    workspace: WorkspaceId,
    text: SourceText,
    start: u32,
) -> Value {
    json!({
        "source_id": text.source_id,
        "origin": origin_for_model(reader, workspace, &text.origin),
        "version": text.version,
        "data_class": text.data_class.as_str(),
        "start": start,
        "text": text.text,
        "next": text.next,
    })
}

impl Tool for SourceRead {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "read",
            "Reads one source by the source id a search or a read answered, a bounded part at \
             a time, from passage `start` (0 when it is not given). Answers the text with its \
             data class, and `next`: the passage to read on from, or null once the source has \
             ended.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads a source found by workspace.search, from passage `start` on; `next` in the answer continues it.",
                "properties": {
                    "source_id": {"type": "string", "minLength": 1, "maxLength": 100},
                    "start": {"type": "integer", "minimum": 0, "maximum": 1000000}
                },
                "required": ["source_id"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let database = self.builtins.database.clone();
        let scope = scope_of(invocation.run);
        let source_id = text_argument(invocation.arguments, "source_id");
        let start = invocation.arguments["start"].as_u64().unwrap_or(0);
        off_thread(
            move || {
                let source_id = source_id?;
                let start = u32::try_from(start)
                    .map_err(|_| ToolFailure::Definite("start out of range".to_string()))?;
                let reader = database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                // Unknown and forbidden look the same: the model learns nothing it may not read.
                match read_source(&reader, &scope, &source_id, start, READ_MAX_BYTES)
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?
                {
                    Some(text) => Ok(source_receipt(&reader, scope.workspace, text, start)),
                    None => Err(ToolFailure::Definite(
                        "no such source in this run's scope".to_string(),
                    )),
                }
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}
