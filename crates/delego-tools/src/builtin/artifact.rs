//! `artifact.write`: a version of a Delego-managed artifact (R2, local).
//!
//! The run's workspace and taint come from the dispatcher; the path is the destination and goes
//! through the path rules. Writing the bytes the path already holds records no new version, so
//! a call re-sent with the same idempotency key after a lost answer has no second effect.

use super::{Builtins, descriptor, hex, off_thread, text_argument};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_artifacts::store::{NewArtifact, StoreError, create_artifact_unless_unchanged};
use delego_domain::{ArtifactId, SideEffectClass, SystemIds};
use serde_json::json;

/// The longest artifact text, in characters (the schema enforces it before any record).
pub const ARTIFACT_MAX_CHARS: u64 = 1_000_000;

pub struct ArtifactWrite {
    builtins: Builtins,
}

impl ArtifactWrite {
    pub const ID: &'static str = "artifact.write";

    pub fn new(builtins: Builtins) -> Self {
        ArtifactWrite { builtins }
    }
}

fn failed(error: StoreError) -> ToolFailure {
    match error {
        // Refused before anything was recorded.
        StoreError::Path(reason) => ToolFailure::Definite(format!("refused path: {reason}")),
        StoreError::TooLarge(_) => ToolFailure::Definite("too large".to_string()),
        StoreError::InvalidMediaType(media) => {
            ToolFailure::Definite(format!("media type `{media}`"))
        }
        // The row may or may not have been written: re-sending finds out.
        other => ToolFailure::Ambiguous(other.to_string()),
    }
}

impl Tool for ArtifactWrite {
    fn descriptor(&self) -> ToolDescriptor {
        let mut descriptor = descriptor(
            Self::ID,
            "write",
            "Writes a new version of an artifact that Delego keeps: a document or data this run \
             produces, under `path`, with its media type and its whole content. Writing the same \
             bytes again makes no new version. Answers the artifact's id, version and SHA-256; \
             other tools name the artifact by that id.",
            SideEffectClass::R2,
            Some("path"),
            json!({
                "type": "object",
                "description": "Writes a new version of an artifact kept by Delego: a document or data the run produces.",
                "properties": {
                    "path": {"type": "string", "minLength": 1, "maxLength": 1024},
                    "media_type": {
                        "type": "string",
                        "enum": ["text/markdown", "text/plain", "text/csv", "application/json"]
                    },
                    "content": {"type": "string", "maxLength": ARTIFACT_MAX_CHARS}
                },
                "required": ["path", "media_type", "content"],
                "additionalProperties": false
            }),
        );
        // M6 T6.2: a plan step writes only the paths it owns.
        descriptor.artifact_path_argument = Some("path".to_string());
        descriptor
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let builtins = self.builtins.clone();
        let run = invocation.run;
        let path = text_argument(invocation.arguments, "path");
        let media_type = text_argument(invocation.arguments, "media_type");
        let content = text_argument(invocation.arguments, "content");
        off_thread(
            move || {
                let new = NewArtifact {
                    id: ArtifactId::new(&mut SystemIds),
                    workspace: run.workspace,
                    run: Some(run.run),
                    path_id: path?,
                    media_type: media_type?,
                    taint: run.tainted,
                };
                let content = content?;
                let now = builtins.clock.now();
                let record = create_artifact_unless_unchanged(
                    &builtins.store,
                    &builtins.database,
                    new,
                    content.as_bytes(),
                    now,
                )
                .map_err(failed)?;
                Ok(json!({
                    "artifact_id": record.id,
                    "path": record.path_id,
                    "version": record.version,
                    "media_type": record.media_type,
                    "sha256": hex(&record.sha256),
                    "bytes": content.len(),
                }))
            },
            ToolFailure::Ambiguous("the write stopped unexpectedly".to_string()),
        )
    }
}
