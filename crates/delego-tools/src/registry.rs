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

impl Registry {
    pub fn new() -> Self {
        Registry::default()
    }

    /// Adds `tool` if its id is new, its schema is inside the subset and its destination
    /// argument, if any, is a text property of the schema.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), String> {
        let descriptor = tool.descriptor();
        let id = descriptor.id.clone();
        if self.tools.contains_key(&id) {
            return Err(format!("tool `{id}` is already registered"));
        }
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
