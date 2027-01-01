//! `source.read`: one source of the run's scope, a bounded part at a time (R1, local).

use super::{
    Builtins, READ_MAX_BYTES, descriptor, file_receipt, marks_words, off_thread, origin_for_model,
    scope_of, text_argument,
};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::{SideEffectClass, WorkspaceId};
use delego_retrieval::{PlacedPassages, SourceText, passages_of, read_source};
use delego_storage::documents::kept_reading;
use delego_storage::rusqlite::{Connection, params};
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
/// end when `next` is null), so a report can be checked against what was read (T2.15). Of a
/// file that was read it names, beside the text and never in it, where the passages stand, how
/// a person sees them there, and the file (M10 T10.7).
pub(super) fn source_receipt(
    reader: &Connection,
    workspace: WorkspaceId,
    text: SourceText,
    start: u32,
) -> Value {
    let mut receipt = json!({
        "source_id": text.source_id,
        "origin": origin_for_model(reader, workspace, &text.origin),
        "version": text.version,
        "data_class": text.data_class.as_str(),
        "start": start,
        "text": text.text,
        "next": text.next,
    });
    if let Some(file) = &text.file {
        receipt["file"] = file_receipt(file, start == 0);
        receipt["places"] = text.places.iter().map(placed).collect();
    }
    receipt
}

fn placed(passages: &PlacedPassages) -> Value {
    let mut said = json!({
        "first": passages.first,
        "last": passages.last,
        "place": passages.place.words(),
    });
    if !passages.marks.is_empty() {
        said["marks"] = marks_words(&passages.marks).into();
    }
    said
}

/// Whether document version `source_id` is really empty: its stored bytes are text that holds no
/// passage. A version may have no passage stored for another reason: its file was not text, or
/// Core stopped before they were (independent review of T9.12, finding 1). A file that was read
/// is empty when it has none: they are written with its reading, in one transaction.
fn is_blank(
    reader: &Connection,
    store: &ContentStore,
    source_id: &str,
) -> Result<bool, ToolFailure> {
    let transient = |error: String| ToolFailure::Transient(error);
    let reading = kept_reading(reader, source_id).map_err(|error| transient(error.to_string()))?;
    if reading.is_some() {
        return Ok(true);
    }
    let sha256: [u8; 32] = reader
        .query_row(
            "SELECT sha256 FROM sources WHERE id = ?1",
            params![source_id],
            |row| row.get(0),
        )
        .map_err(|error| transient(error.to_string()))?;
    let bytes = store
        .read(Kind::Source, &sha256)
        .map_err(|error| transient(error.to_string()))?;
    Ok(std::str::from_utf8(&bytes).is_ok_and(|text| passages_of(text).is_empty()))
}

impl Tool for SourceRead {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "read",
            "Reads one source by the source id a search or a read answered, a bounded part at \
             a time, from passage `start` (0 when it is not given). Answers the text with its \
             data class, and `next`: the passage to read on from, or null once the source has \
             ended. Of a PDF, Word or Excel file it also answers `places`: where the passages \
             from `first` to `last` stand in it, with `marks` when a person does not see them \
             as other text; and `file`, with what in it was not read.",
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
        let (database, store) = (self.builtins.database.clone(), self.builtins.store.clone());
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
                let read = read_source(&reader, &scope, &source_id, start, READ_MAX_BYTES)
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?
                    .ok_or_else(|| {
                        ToolFailure::Definite("no such source in this run's scope".to_string())
                    })?;
                // An answer that a document is empty is what a run may say it states no relation
                // on (M9 T9.12): it is given only of one that is.
                if start == 0 && read.text.is_empty() && !is_blank(&reader, &store, &source_id)? {
                    return Err(ToolFailure::Definite(
                        "the text of this document is not stored, so it cannot be read: the \
                         person can add the document again"
                            .to_string(),
                    ));
                }
                Ok(source_receipt(&reader, scope.workspace, read, start))
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}
