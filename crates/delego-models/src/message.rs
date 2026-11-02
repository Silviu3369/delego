//! The Delego message model (model-gateway.md §3). Provider wire types never appear here.

use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;

/// One message of the conversation sent to a model.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    User(String),
    /// Untrusted content, always passed as labelled data, never as instructions.
    Data {
        label: String,
        text: String,
    },
    /// A previous model turn, sent back with any opaque state the provider requires.
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
        opaque: Vec<ProviderEnvelope>,
    },
    ToolResult {
        call_id: String,
        content: String,
    },
}

/// A tool the model may call. The side-effect class is never sent to the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    pub parameters: Value,
}

/// A tool call as the model proposed it. The arguments stay raw text until the dispatcher
/// validates them; invalid JSON is the dispatcher's typed error, never "best effort".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelRequest {
    pub system: Vec<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_output_tokens: u32,
    pub output: OutputSpec,
    /// Provider options, named `<family>.<option>` and checked by the adapter: an option the
    /// adapter does not support is `Unsupported`, never dropped (model-gateway.md §1).
    pub options: BTreeMap<String, Value>,
}

/// What the answer must be (model-gateway.md §3).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OutputSpec {
    #[default]
    Text,
    /// JSON matching `schema`. `name` names the format where a wire format asks for one
    /// (letters, digits, `_`, `-`, at most 64); `strict` asks for guaranteed adherence where a
    /// format offers the choice.
    JsonSchema {
        name: String,
        schema: Value,
        strict: bool,
    },
}

/// Provider state that must be sent back unchanged on the next turn (for example reasoning items
/// or thought signatures). Never shown as an explanation.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderEnvelope(pub Value);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishReason {
    Stop,
    ToolCalls,
    Length,
    ContentFilter,
}

/// Token counts as the provider reported them; `None` when it did not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

/// One decoded stream event (model-gateway.md §3). Errors are returned as `Err`, not as events.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    ToolCallStart {
        call_id: String,
        name: String,
    },
    ToolCallArgsDelta {
        call_id: String,
        json_fragment: String,
    },
    ToolCallEnd {
        call_id: String,
    },
    OpaqueState(ProviderEnvelope),
    Usage(Usage),
    Finished(FinishReason),
}

/// Why a model call failed (model-gateway.md §9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    Auth,
    RateLimited {
        retry_after_ms: Option<u64>,
    },
    Overloaded,
    Timeout,
    ContextTooLong,
    InvalidRequest(String),
    ContentFiltered,
    /// The stream ended without a terminal event, or a tool call was left open.
    Incomplete,
    Unsupported(String),
    /// No response: the connection failed or broke before the response began (refused,
    /// reset, TLS handshake). The reason never contains a credential.
    Unreachable(String),
    /// The egress rules refused the destination (security.md §9); nothing was sent there.
    Refused(String),
}

impl ModelError {
    /// Whether a bounded retry of the same call may succeed (model-gateway.md §9).
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            ModelError::RateLimited { .. }
                | ModelError::Overloaded
                | ModelError::Timeout
                | ModelError::Incomplete
                | ModelError::Unreachable(_)
        )
    }
}

/// The only path from a run to a model (architecture.md §5.6).
pub trait ModelGateway: Send + Sync {
    fn call(
        &self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<Vec<StreamEvent>, ModelError>> + Send;

    /// Whether the model can be called now. A provider the user disabled, or a model no longer
    /// enabled, is unavailable: the run waits (`PROVIDER_UNAVAILABLE`) and never switches to
    /// another provider or model (model-gateway.md §6).
    fn availability(&self) -> Result<(), String> {
        Ok(())
    }

    /// What the data policy decided about sending the run's context to this model (security.md
    /// §3 rule 4, §9), recorded by the engine before every model call. `None` for a model that
    /// is not a provider endpoint (scripts in development builds).
    fn egress(&self) -> Option<EgressRecord> {
        None
    }
}

/// An egress decision as recorded: whether the call may go, and on what it rests (the data
/// class, the localities policy and endpoint allow, the provider).
#[derive(Clone, Debug, PartialEq)]
pub struct EgressRecord {
    pub allowed: bool,
    pub detail: Value,
}

/// A whole model turn, assembled from its stream.
#[derive(Clone, Debug, PartialEq)]
pub struct AssembledResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub opaque: Vec<ProviderEnvelope>,
    pub usage: Option<Usage>,
    pub finish: FinishReason,
}

/// Assembles a stream into one response.
///
/// - Tool calls are recognised from their events, never from the finish reason: one provider
///   ends a streamed tool call with `stop` (recorded, model-gateway.md §2.1).
/// - A stream without a terminal event, or with a tool call that never ends, is `Incomplete`.
/// - Argument fragments are concatenated in arrival order; the JSON is checked by the dispatcher.
pub fn assemble(events: &[StreamEvent]) -> Result<AssembledResponse, ModelError> {
    let mut text = String::new();
    let mut calls: Vec<(ToolCall, bool)> = Vec::new(); // (call, ended)
    let mut opaque = Vec::new();
    let mut usage = None;
    let mut finish = None;

    for event in events {
        if finish.is_some() {
            return Err(ModelError::InvalidRequest(
                "event after the terminal event".to_string(),
            ));
        }
        match event {
            StreamEvent::TextDelta(delta) => text.push_str(delta),
            StreamEvent::ToolCallStart { call_id, name } => {
                if calls.iter().any(|(call, _)| &call.call_id == call_id) {
                    return Err(ModelError::InvalidRequest(format!(
                        "tool call {call_id} started twice"
                    )));
                }
                calls.push((
                    ToolCall {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        arguments: String::new(),
                    },
                    false,
                ));
            }
            StreamEvent::ToolCallArgsDelta {
                call_id,
                json_fragment,
            } => {
                match calls
                    .iter_mut()
                    .find(|(call, ended)| &call.call_id == call_id && !ended)
                {
                    Some((call, _)) => call.arguments.push_str(json_fragment),
                    None => {
                        return Err(ModelError::InvalidRequest(format!(
                            "arguments for unknown or closed tool call {call_id}"
                        )));
                    }
                }
            }
            StreamEvent::ToolCallEnd { call_id } => {
                match calls
                    .iter_mut()
                    .find(|(call, ended)| &call.call_id == call_id && !ended)
                {
                    Some((_, ended)) => *ended = true,
                    None => {
                        return Err(ModelError::InvalidRequest(format!(
                            "end of unknown or closed tool call {call_id}"
                        )));
                    }
                }
            }
            StreamEvent::OpaqueState(envelope) => opaque.push(envelope.clone()),
            StreamEvent::Usage(reported) => usage = Some(*reported),
            StreamEvent::Finished(reason) => finish = Some(*reason),
        }
    }

    let finish = finish.ok_or(ModelError::Incomplete)?;
    if calls.iter().any(|(_, ended)| !ended) {
        return Err(ModelError::Incomplete);
    }
    Ok(AssembledResponse {
        text,
        tool_calls: calls.into_iter().map(|(call, _)| call).collect(),
        opaque,
        usage,
        finish,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn start(id: &str, name: &str) -> StreamEvent {
        StreamEvent::ToolCallStart {
            call_id: id.into(),
            name: name.into(),
        }
    }
    fn args(id: &str, fragment: &str) -> StreamEvent {
        StreamEvent::ToolCallArgsDelta {
            call_id: id.into(),
            json_fragment: fragment.into(),
        }
    }
    fn end(id: &str) -> StreamEvent {
        StreamEvent::ToolCallEnd { call_id: id.into() }
    }

    #[test]
    fn text_deltas_are_joined() {
        let response = assemble(&[
            StreamEvent::TextDelta("One, ".into()),
            StreamEvent::TextDelta("two.".into()),
            StreamEvent::Finished(FinishReason::Stop),
        ])
        .expect("complete");
        assert_eq!(
            (response.text.as_str(), response.finish),
            ("One, two.", FinishReason::Stop)
        );
        assert!(response.tool_calls.is_empty());
    }

    #[test]
    fn argument_fragments_are_joined_per_call_in_order() {
        let response = assemble(&[
            start("a", "lookup_order"),
            start("b", "lookup_order"),
            args("a", "{\"order_"),
            args("b", "{\"order_id\":\"B\"}"),
            args("a", "id\":\"A\"}"),
            end("b"),
            end("a"),
            StreamEvent::Finished(FinishReason::ToolCalls),
        ])
        .expect("complete");
        let calls: Vec<(&str, &str)> = response
            .tool_calls
            .iter()
            .map(|c| (c.call_id.as_str(), c.arguments.as_str()))
            .collect();
        assert_eq!(
            calls,
            [("a", "{\"order_id\":\"A\"}"), ("b", "{\"order_id\":\"B\"}")]
        );
    }

    #[test]
    fn a_tool_call_ending_with_stop_is_still_a_tool_call() {
        // Shape recorded from a real provider: the whole call in one chunk, opaque state, `stop`.
        let response = assemble(&[
            start("call_1", "lookup_order"),
            args("call_1", "{\"order_id\":\"B-2002\"}"),
            end("call_1"),
            StreamEvent::OpaqueState(ProviderEnvelope(json!({"signature": "opaque"}))),
            StreamEvent::Finished(FinishReason::Stop),
        ])
        .expect("complete");
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.finish, FinishReason::Stop);
        assert_eq!(response.opaque.len(), 1);
    }

    #[test]
    fn incomplete_streams_are_errors_never_success() {
        assert_eq!(
            assemble(&[StreamEvent::TextDelta("cut".into())]),
            Err(ModelError::Incomplete)
        );
        assert_eq!(assemble(&[]), Err(ModelError::Incomplete));
        assert_eq!(
            assemble(&[
                start("a", "t"),
                args("a", "{}"),
                StreamEvent::Finished(FinishReason::ToolCalls)
            ]),
            Err(ModelError::Incomplete),
            "a tool call that never ended"
        );
    }

    #[test]
    fn malformed_streams_are_rejected() {
        assert!(
            assemble(&[
                args("ghost", "{}"),
                StreamEvent::Finished(FinishReason::Stop)
            ])
            .is_err()
        );
        assert!(assemble(&[start("a", "t"), start("a", "t")]).is_err());
        assert!(
            assemble(&[
                StreamEvent::Finished(FinishReason::Stop),
                StreamEvent::TextDelta("late".into())
            ])
            .is_err()
        );
        assert!(
            assemble(&[
                start("a", "t"),
                end("a"),
                end("a"),
                StreamEvent::Finished(FinishReason::Stop)
            ])
            .is_err()
        );
    }

    #[test]
    fn usage_is_kept_when_reported() {
        let reported = Usage {
            input_tokens: Some(15),
            output_tokens: Some(1),
            total_tokens: Some(125),
        };
        let response = assemble(&[
            StreamEvent::Usage(reported),
            StreamEvent::Finished(FinishReason::Stop),
        ])
        .expect("complete");
        assert_eq!(response.usage, Some(reported));
    }

    #[test]
    fn retryable_errors_are_exactly_the_documented_ones() {
        assert!(ModelError::Overloaded.is_retryable());
        assert!(
            ModelError::RateLimited {
                retry_after_ms: Some(1)
            }
            .is_retryable()
        );
        assert!(ModelError::Timeout.is_retryable());
        assert!(ModelError::Incomplete.is_retryable());
        assert!(ModelError::Unreachable("reset".into()).is_retryable());
        for error in [
            ModelError::Refused("x".into()),
            ModelError::Auth,
            ModelError::ContextTooLong,
            ModelError::ContentFiltered,
            ModelError::InvalidRequest("x".into()),
            ModelError::Unsupported("x".into()),
        ] {
            assert!(!error.is_retryable(), "{error:?}");
        }
    }
}
