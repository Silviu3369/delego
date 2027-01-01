//! `workspace.search`: scoped full-text search (R1, local).

use super::{
    Builtins, descriptor, file_receipt, marks_words, off_thread, origin_for_model, scope_of,
    text_argument,
};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::SideEffectClass;
use delego_retrieval::search;
use serde_json::{Value, json};

/// The most estimated tokens of passages one search returns.
pub const SEARCH_BUDGET_TOKENS: u64 = 4_000;
/// Hits considered when no limit is given.
const DEFAULT_LIMIT: u64 = 8;

pub struct WorkspaceSearch {
    builtins: Builtins,
}

impl WorkspaceSearch {
    pub const ID: &'static str = "workspace.search";

    pub fn new(builtins: Builtins) -> Self {
        WorkspaceSearch { builtins }
    }
}

impl Tool for WorkspaceSearch {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "search",
            "Searches the workspace's documents and added files for passages containing the \
             given words. Answers at most `limit` passages (8 when it is not given, 20 at most), \
             each with its source id, passage number, data class and text, and its place when \
             it was read from a PDF, Word or Excel file; a source's id is how more of it is read.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Searches the workspace documents and added files for passages matching words.",
                "properties": {
                    "query": {"type": "string", "minLength": 1, "maxLength": 500},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 20}
                },
                "required": ["query"],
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
        let query = text_argument(invocation.arguments, "query");
        let limit = invocation.arguments["limit"]
            .as_u64()
            .unwrap_or(DEFAULT_LIMIT);
        off_thread(
            move || {
                let query = query?;
                let reader = database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                let passages = search(
                    &reader,
                    &scope,
                    &query,
                    limit as usize,
                    SEARCH_BUDGET_TOKENS,
                )
                .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                let passages: Vec<Value> = passages
                    .into_iter()
                    .map(|passage| {
                        let mut hit = json!({
                            "source_id": passage.source_id,
                            "origin": origin_for_model(&reader, scope.workspace, &passage.origin),
                            "version": passage.version,
                            "passage": passage.ordinal,
                            "data_class": passage.data_class.as_str(),
                            "text": passage.text,
                        });
                        if let Some(place) = &passage.place {
                            hit["place"] = place.words().into();
                        }
                        if !passage.marks.is_empty() {
                            hit["marks"] = marks_words(&passage.marks).into();
                        }
                        if let Some(file) = &passage.file {
                            hit["file"] = file_receipt(file, true);
                        }
                        hit
                    })
                    .collect();
                Ok(json!({ "passages": passages }))
            },
            ToolFailure::Definite("the search stopped unexpectedly".to_string()),
        )
    }
}
