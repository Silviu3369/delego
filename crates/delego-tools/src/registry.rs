//! The tools a dispatcher may call, each pinned with its descriptor and schema digest.

use crate::schema::ArgumentSchema;
use crate::tool::{Tool, ToolDescriptor};
use delego_domain::canonical::to_canonical_string;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) struct Registered {
    pub(crate) tool: Arc<dyn Tool>,
    pub(crate) descriptor: ToolDescriptor,
    pub(crate) schema: ArgumentSchema,
    /// SHA-256 of the RFC 8785 form of the schema; part of every action digest.
    pub(crate) schema_digest: [u8; 32],
}

/// The registered tools. The descriptor is read once, at registration, so a tool cannot change
/// its class or schema later.
#[derive(Default)]
pub struct Registry {
    tools: BTreeMap<String, Registered>,
}

/// The longest description a tool may give the model, in characters (M5 T5.18): a few
/// sentences, short enough to travel with every model request of a run.
pub const DESCRIPTION_MAX_CHARS: usize = 1024;

/// The model is told what a tool does by its description alone (M5 T5.18, external audit F7):
/// a tool without one, one too long for every request, or one holding control characters
/// (which could hide text from the person who reads it) is not registered.
pub fn check_description(id: &str, description: &str) -> Result<(), String> {
    if description.trim().is_empty() {
        return Err(format!(
            "tool `{id}` has no description: the model would not be told what it does"
        ));
    }
    if description.chars().count() > DESCRIPTION_MAX_CHARS {
        return Err(format!(
            "tool `{id}`: its description is longer than {DESCRIPTION_MAX_CHARS} characters"
        ));
    }
    if description.chars().any(char::is_control) {
        return Err(format!(
            "tool `{id}`: its description holds a control character"
        ));
    }
    Ok(())
}

impl Registry {
    pub fn new() -> Self {
        Registry::default()
    }

    /// Adds `tool` if its id is new, it says what it does (its description), its schema is
    /// inside the subset and its destination argument, if any, is a text property of the schema.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let descriptor = tool.descriptor();
        let id = descriptor.id.clone();
        if self.tools.contains_key(&id) {
            return Err(format!("tool `{id}` is already registered"));
        }
        check_description(&id, &descriptor.description)?;
        let schema = ArgumentSchema::new(descriptor.schema.clone())
            .map_err(|error| format!("tool `{id}`: {error}"))?;
        if let Some(argument) = &descriptor.destination_argument {
            let kind = &schema.value()["properties"][argument]["type"];
            if kind != "string" {
                return Err(format!(
                    "tool `{id}`: destination argument `{argument}` must be a text property"
                ));
            }
        }
        let canonical =
            to_canonical_string(schema.value()).map_err(|error| format!("tool `{id}`: {error}"))?;
        let schema_digest = Sha256::digest(canonical.as_bytes()).into();
        self.tools.insert(
            id,
            Registered {
                tool,
                descriptor,
                schema,
                schema_digest,
            },
        );
        Ok(())
    }

    pub fn descriptor(&self, id: &str) -> Option<&ToolDescriptor> {
        self.tools.get(id).map(|entry| &entry.descriptor)
    }

    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.tools.keys().map(String::as_str)
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Registered> {
        self.tools.get(id)
    }
}
