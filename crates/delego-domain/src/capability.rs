//! Model capabilities: what workloads, skills and agents may require of a model, by name
//! (model-gateway.md §5.1, ADR-027). A requirement names a capability, never a provider or a
//! model; `delego-models` measures them (qualification) and `delego-skills` checks manifests
//! against this list.

/// A capability qualification measures. The others of model-gateway.md §5.1
/// (`parallel_tool_calls`, `forced_tool_choice`, `image_input`) are not listed until requests
/// can express them, so nothing can require them yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModelCapability {
    Text,
    Streaming,
    ToolCalling,
    StructuredOutput,
}

impl ModelCapability {
    pub const ALL: [ModelCapability; 4] = [
        ModelCapability::Text,
        ModelCapability::Streaming,
        ModelCapability::ToolCalling,
        ModelCapability::StructuredOutput,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ModelCapability::Text => "text",
            ModelCapability::Streaming => "streaming",
            ModelCapability::ToolCalling => "tool_calling",
            ModelCapability::StructuredOutput => "structured_output",
        }
    }

    pub fn parse(name: &str) -> Option<ModelCapability> {
        ModelCapability::ALL
            .into_iter()
            .find(|capability| capability.as_str() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_nothing_else_parses() {
        for capability in ModelCapability::ALL {
            assert_eq!(
                ModelCapability::parse(capability.as_str()),
                Some(capability)
            );
        }
        for other in ["", "Tool_Calling", "tool-calling", "gpt", "vision"] {
            assert_eq!(ModelCapability::parse(other), None, "{other}");
        }
    }
}
