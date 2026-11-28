//! `artifact.read`: one exact version of a Delego-managed artifact of the run's workspace, a
//! bounded part at a time (R1, local; M6 T6.2, ADR-034 §5).
//!
//! Invariants protected here:
//! - The artifact is named by its id, which names one version; the dispatcher resolves it in the
//!   run's own workspace before any operation exists (`artifact_arguments`), so an id of another
//!   workspace or none at all is refused there, and its SHA-256 is in the action's digest.
//! - An artifact is read only within the run's data class: its class is the class of the run
//!   that wrote it. One above, or one whose class Delego cannot tell, is refused as "an output
//!   you may not read", with nothing of its content. Secret data never.
//! - A run of a plan step reads nothing a step of its own plan run wrote that the step's
//!   coordinator has not yet checked, unless it waits for that coordinator, and afterwards only
//!   the version the step recorded (`delego_ledger::hidden_from_run`, third and fourth
//!   independent reviews, 28 Nov 2026): the board hides such an output's id, and an id passed in
//!   a note or an issue is refused here.
//! - What it answers is a tool result, untrusted data, as any read.

use super::{Builtins, READ_MAX_BYTES, descriptor, hex, off_thread};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_artifacts::store::{Kind, artifact};
use delego_domain::{DataClass, RunId, SideEffectClass, WorkspaceId};
use serde_json::json;

pub struct ArtifactRead {
    builtins: Builtins,
}

impl ArtifactRead {
    pub const ID: &'static str = "artifact.read";

    pub fn new(builtins: Builtins) -> Self {
        ArtifactRead { builtins }
    }
}

fn not_readable() -> ToolFailure {
    ToolFailure::Definite("an output you may not read".to_string())
}

fn not_checked_yet() -> ToolFailure {
    ToolFailure::Definite(
        "an output its coordinator has not checked yet: it may still be sent back".to_string(),
    )
}

/// Whether the run may not read yet what `writer` wrote: an unchecked output of its own plan run.
fn hidden(
    builtins: &Builtins,
    run: RunId,
    workspace: WorkspaceId,
    writer: Option<&str>,
    artifact: &str,
) -> Result<bool, String> {
    let Some(writer) = writer else {
        return Ok(false);
    };
    let reader = builtins
        .database
        .reader()
        .map_err(|error| error.to_string())?;
    delego_ledger::hidden_from_run(&reader, workspace, run, writer, artifact)
        .map_err(|error| error.to_string())
}

/// The data class of the run that wrote an artifact, if Delego can tell it.
fn class_of_writer(builtins: &Builtins, run: Option<&str>) -> Result<Option<DataClass>, String> {
    let Some(run) = run.and_then(|text| text.parse::<RunId>().ok()) else {
        return Ok(None);
    };
    let reader = builtins
        .database
        .reader()
        .map_err(|error| error.to_string())?;
    let record = delego_ledger::run(&reader, run).map_err(|error| error.to_string())?;
    Ok(record.and_then(|record| {
        record.pinned_config["data_class"]
            .as_str()
            .and_then(DataClass::parse)
    }))
}

/// The part of `text` from byte `start`, at most [`READ_MAX_BYTES`], cut at a character
/// boundary; and where the next part starts, if any.
fn part(text: &str, start: usize) -> (&str, Option<usize>) {
    let start = (0..=start.min(text.len()))
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0);
    let mut end = (start + READ_MAX_BYTES).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[start..end], (end < text.len()).then_some(end))
}

impl Tool for ArtifactRead {
    fn descriptor(&self) -> ToolDescriptor {
        let mut descriptor = descriptor(
            Self::ID,
            "read",
            "Reads one exact version of an artifact Delego keeps in this workspace, named by its \
             id (each version has its own id), from byte `start` (0 when left out), at most 16 \
             KiB at a time. Answers its path, version, SHA-256 and that part of its text, and \
             where the next part starts. An artifact above this run's data class is not given.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads one exact version of an artifact Delego keeps in this workspace.",
                "properties": {
                    "artifact_id": {"type": "string", "minLength": 1, "maxLength": 64},
                    "start": {"type": "integer", "minimum": 0, "maximum": 1_000_000_000}
                },
                "required": ["artifact_id"],
                "additionalProperties": false
            }),
        );
        descriptor.artifact_arguments = vec!["artifact_id".to_string()];
        descriptor
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let builtins = self.builtins.clone();
        let run = invocation.run;
        let id = invocation.arguments["artifact_id"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let start = invocation.arguments["start"].as_u64().unwrap_or(0);
        off_thread(
            move || {
                let reader = builtins
                    .database
                    .reader()
                    .map_err(|error| ToolFailure::Definite(error.to_string()))?;
                let record = artifact(&reader, &id)
                    .map_err(|error| ToolFailure::Definite(error.to_string()))?
                    .filter(|record| record.workspace_id == run.workspace.to_string())
                    .ok_or_else(|| ToolFailure::Definite(format!("no artifact `{id}`")))?;
                drop(reader);
                let class = class_of_writer(&builtins, record.run_id.as_deref())
                    .map_err(ToolFailure::Definite)?
                    .ok_or_else(not_readable)?;
                if class > run.data_class.min(DataClass::Confidential) {
                    return Err(not_readable());
                }
                if hidden(
                    &builtins,
                    run.run,
                    run.workspace,
                    record.run_id.as_deref(),
                    &record.id,
                )
                .map_err(ToolFailure::Definite)?
                {
                    return Err(not_checked_yet());
                }
                let bytes = builtins
                    .store
                    .read(Kind::Artifact, &record.sha256)
                    .map_err(|error| ToolFailure::Definite(error.to_string()))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| ToolFailure::Definite("the artifact is not text".to_string()))?;
                let start = usize::try_from(start).unwrap_or(usize::MAX);
                let (read, next) = part(&text, start);
                Ok(json!({
                    "artifact_id": record.id,
                    "path": record.path_id,
                    "version": record.version,
                    "media_type": record.media_type,
                    "sha256": hex(&record.sha256),
                    "data_class": class.as_str(),
                    "start": start.min(text.len()),
                    "text": read,
                    "next": next,
                }))
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::part;

    #[test]
    fn a_part_is_cut_at_a_character_boundary_and_says_where_the_next_starts() {
        let text = "é".repeat(super::READ_MAX_BYTES);
        let (first, next) = part(&text, 0);
        assert!(first.len() <= super::READ_MAX_BYTES);
        let next = next.expect("more");
        assert!(text.is_char_boundary(next));
        let (rest, after) = part(&text, next);
        assert_eq!(first.len() + rest.len(), text.len());
        assert_eq!(after, None);
        assert_eq!(part("short", 99), ("", None));
    }
}
