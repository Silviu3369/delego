//! The `anthropic-messages` family: Messages API requests, streamed or whole (model-gateway.md §2).
//!
//! Written from the official documentation (T2.5, `sources.md`): no endpoint speaking this format
//! has been recorded yet, and `fixtures/providers/anthropic-messages/documentation/` holds the
//! documented examples. What this adapter relies on:
//!
//! - **Assistant turns go back exactly as received.** Thinking and redacted-thinking blocks must
//!   return unchanged and in their place among the text and tool-use blocks, or the request is
//!   refused. The whole content array of an answer is therefore kept in one envelope and sent
//!   back as it came, after checking that it still says what Delego recorded (its text and its
//!   tool calls).
//! - Thinking is not the answer: it never becomes text, it only travels in the envelope.
//! - A stream is `message_start`, content blocks (start, deltas, stop), `message_delta` (stop
//!   reason, cumulative usage), `message_stop`. `ping` and unknown event types are skipped;
//!   an `error` event is an error; an unknown block or delta type is `Unsupported`.
//! - Tool results are blocks of a user message, before any text in it.

use super::{
    AdapterOptions, MAX_MODEL_ID, ModelsPage, ModelsRequest, ProtocolAdapter, ResponseDecoder,
    ToolNames, WireRequest, check_options, format_name, render_data,
};
use crate::message::{
    FinishReason, Message, ModelError, ModelRequest, OutputSpec, ProviderEnvelope, StreamEvent,
    ToolCall, Usage,
};
use crate::sse::{SseLimits, SseParser};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const FAMILY: &str = "anthropic-messages";
const PATH: &str = "/v1/messages";
/// The API version header every documented request sends.
const VERSION: &str = "2023-06-01";
/// The longest provider error message kept in an `InvalidRequest`.
const MAX_ERROR_MESSAGE: usize = 300;

#[derive(Clone, Copy, Debug, Default)]
pub struct AnthropicMessages;

impl ProtocolAdapter for AnthropicMessages {
    fn family(&self) -> &'static str {
        FAMILY
    }

    fn version(&self) -> &'static str {
        "1"
    }

    fn build_request(
        &self,
        model: &str,
        request: &ModelRequest,
        options: &AdapterOptions,
    ) -> Result<WireRequest, ModelError> {
        check_options(FAMILY, &request.options)?;
        let names = ToolNames::new(request.tools.iter().map(|tool| tool.name.as_str()))?;
        // Consecutive Delego messages of one role become one message of blocks.
        let mut turns: Vec<(&'static str, Vec<Value>)> = Vec::new();
        for message in &request.messages {
            let (role, blocks) = match message {
                Message::User(text) => ("user", vec![text_block(text)]),
                Message::Data { label, text } => {
                    ("user", vec![text_block(&render_data(label, text))])
                }
                Message::ToolResult { call_id, content } => (
                    "user",
                    vec![
                        json!({"type": "tool_result", "tool_use_id": call_id, "content": content}),
                    ],
                ),
                Message::Assistant {
                    text,
                    tool_calls,
                    opaque,
                } => (
                    "assistant",
                    assistant_content(text, tool_calls, opaque, &names)?,
                ),
            };
            match turns.last_mut() {
                Some((last, existing)) if *last == role => existing.extend(blocks),
                _ => turns.push((role, blocks)),
            }
        }
        let messages: Vec<Value> = turns
            .into_iter()
            .map(|(role, blocks)| json!({"role": role, "content": content_of(role, blocks)}))
            .collect();
        let stream = options.stream && (request.tools.is_empty() || options.stream_with_tools);
        let mut body = Map::new();
        body.insert("model".into(), json!(model));
        body.insert("max_tokens".into(), json!(request.max_output_tokens));
        if !request.system.is_empty() {
            body.insert("system".into(), json!(request.system.join("\n\n")));
        }
        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "name": names.to_wire(&tool.name),
                        "description": tool.description,
                        "input_schema": tool.parameters,
                    })
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
        }
        body.insert("messages".into(), Value::Array(messages));
        // The format has no name and no strictness choice: the schema is always enforced. The
        // name is still checked, so that a bad request fails the same way in every family.
        if let OutputSpec::JsonSchema { name, schema, .. } = &request.output {
            format_name(name)?;
            body.insert(
                "output_config".into(),
                json!({"format": {"type": "json_schema", "schema": schema}}),
            );
        }
        body.insert("stream".into(), json!(stream));
        Ok(WireRequest {
            path: PATH,
            headers: vec![("anthropic-version".to_string(), VERSION.to_string())],
            body: Value::Object(body),
            stream,
            names,
        })
    }

    fn decoder(&self, request: &WireRequest) -> Box<dyn ResponseDecoder> {
        if request.stream {
            Box::new(StreamDecoder {
                parser: SseParser::new(SseLimits::default()),
                names: request.names.clone(),
                blocks: BTreeMap::new(),
                model: None,
                input_tokens: None,
                output_tokens: None,
                stop: None,
                done: false,
            })
        } else {
            Box::new(WholeDecoder {
                body: Vec::new(),
                names: request.names.clone(),
                model: None,
            })
        }
    }

    /// `GET /v1/models`, at most 1,000 a page, the next page from `after_id` (sources.md).
    fn models_request(&self, after: Option<&str>) -> Result<ModelsRequest, ModelError> {
        let mut path = "/v1/models?limit=1000".to_string();
        if let Some(cursor) = after {
            // A cursor goes into the query as it is, so only plain ids are accepted.
            let plain = !cursor.is_empty()
                && cursor.len() <= MAX_MODEL_ID
                && cursor
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !plain {
                return Err(ModelError::InvalidRequest(
                    "the model list's page cursor is not a plain id".to_string(),
                ));
            }
            path.push_str("&after_id=");
            path.push_str(cursor);
        }
        Ok(ModelsRequest {
            path,
            headers: vec![("anthropic-version".to_string(), VERSION.to_string())],
        })
    }

    fn decode_models(&self, body: &[u8]) -> Result<ModelsPage, ModelError> {
        let list: Value = serde_json::from_slice(body)
            .map_err(|_| ModelError::InvalidRequest("the model list is not JSON".to_string()))?;
        let next = match list["has_more"].as_bool() {
            Some(true) => Some(
                list["last_id"]
                    .as_str()
                    .ok_or_else(|| {
                        ModelError::InvalidRequest(
                            "the model list has more but no `last_id`".into(),
                        )
                    })?
                    .to_string(),
            ),
            _ => None,
        };
        Ok(ModelsPage {
            ids: super::model_ids(&list)?,
            next,
        })
    }

    fn map_error(&self, status: u16, headers: &[(String, String)], body: &[u8]) -> ModelError {
        let error = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .filter(|error| error.is_object())
                    .cloned()
            });
        error_from(status, headers, error.as_ref())
    }
}

fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// A user message: tool results first, as the format requires; a lone text block as a plain
/// string, as the documented requests send it. Assistant content always stays an array.
fn content_of(role: &str, blocks: Vec<Value>) -> Value {
    if role != "user" {
        return Value::Array(blocks);
    }
    let (mut ordered, rest): (Vec<Value>, Vec<Value>) = blocks
        .into_iter()
        .partition(|block| block["type"] == "tool_result");
    ordered.extend(rest);
    match ordered.as_slice() {
        [only] if only["type"] == "text" && only.as_object().is_some_and(|o| o.len() == 2) => {
            only["text"].clone()
        }
        _ => Value::Array(ordered),
    }
}

/// The content of an assistant turn. A turn this adapter decoded carries its content as
/// received, which goes back unchanged once it is checked against the turn; a turn without one
/// (written by Delego, never by a provider) is built from its text and tool calls.
fn assistant_content(
    text: &str,
    tool_calls: &[ToolCall],
    opaque: &[ProviderEnvelope],
    names: &ToolNames,
) -> Result<Vec<Value>, ModelError> {
    match opaque {
        [] => {
            let mut blocks = Vec::new();
            if !text.is_empty() {
                blocks.push(text_block(text));
            }
            for call in tool_calls {
                blocks.push(json!({
                    "type": "tool_use",
                    "id": call.call_id,
                    "name": names.to_wire(&call.name),
                    "input": arguments_object(call)?,
                }));
            }
            Ok(blocks)
        }
        [ProviderEnvelope(envelope)] => {
            if envelope.get("family").and_then(Value::as_str) != Some(FAMILY) {
                // Opaque state never crosses segments (§7); one from another family is a bug.
                return Err(ModelError::InvalidRequest(
                    "opaque state from another protocol family".to_string(),
                ));
            }
            let content = envelope
                .get("content")
                .and_then(Value::as_array)
                .ok_or_else(|| ModelError::InvalidRequest("opaque state without content".into()))?;
            check_matches(content, text, tool_calls, names)?;
            Ok(content.clone())
        }
        _ => Err(ModelError::InvalidRequest(
            "more than one opaque state for one assistant turn".to_string(),
        )),
    }
}

fn arguments_object(call: &ToolCall) -> Result<Value, ModelError> {
    match serde_json::from_str::<Value>(&call.arguments) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(ModelError::InvalidRequest(format!(
            "tool call {}: arguments are not a JSON object",
            call.call_id
        ))),
    }
}

/// The content sent back must say exactly what Delego recorded for the turn: the same text
/// and the same tool calls (ids, names, arguments) in the same order.
fn check_matches(
    content: &[Value],
    text: &str,
    tool_calls: &[ToolCall],
    names: &ToolNames,
) -> Result<(), ModelError> {
    let mismatch = || {
        ModelError::InvalidRequest(
            "the assistant turn no longer matches the content the provider sent".to_string(),
        )
    };
    let mut seen_text = String::new();
    let mut calls = tool_calls.iter();
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => seen_text.push_str(block["text"].as_str().unwrap_or("")),
            Some("tool_use") => {
                let call = calls.next().ok_or_else(mismatch)?;
                let name = block["name"].as_str().map(|name| names.from_wire(name));
                if block["id"].as_str() != Some(call.call_id.as_str())
                    || name.as_deref() != Some(call.name.as_str())
                    || Some(&block["input"]) != arguments_object(call).ok().as_ref()
                {
                    return Err(mismatch());
                }
            }
            _ => {}
        }
    }
    if seen_text != text || calls.next().is_some() {
        return Err(mismatch());
    }
    Ok(())
}

fn envelope(content: Vec<Value>) -> StreamEvent {
    StreamEvent::OpaqueState(ProviderEnvelope(
        json!({"family": FAMILY, "content": content}),
    ))
}

fn malformed(what: &str) -> ModelError {
    ModelError::InvalidRequest(format!("malformed {FAMILY} response: {what}"))
}

fn unsupported(what: &str) -> ModelError {
    ModelError::Unsupported(format!("{FAMILY} {what}"))
}

/// `stop_reason` values of the documentation (handling stop reasons).
fn finish_reason(text: &str) -> Result<FinishReason, ModelError> {
    match text {
        "end_turn" | "stop_sequence" => Ok(FinishReason::Stop),
        "tool_use" => Ok(FinishReason::ToolCalls),
        "max_tokens" | "model_context_window_exceeded" => Ok(FinishReason::Length),
        "refusal" => Ok(FinishReason::ContentFilter),
        // `pause_turn` belongs to server tools, which Delego never offers.
        other => Err(unsupported(&format!("stop reason `{other}`"))),
    }
}

fn retry_after_ms(headers: &[(String, String)]) -> Option<u64> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
        .map(|seconds| seconds.saturating_mul(1000))
}

/// model-gateway.md §9 from the documented error types, or from the status when the type is
/// missing or new ("the `type` values will grow over time").
fn error_from(status: u16, headers: &[(String, String)], error: Option<&Value>) -> ModelError {
    let text = |name: &str| {
        error
            .and_then(|error| error.get(name))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let invalid = || {
        let mut shown: String = text("message").chars().take(MAX_ERROR_MESSAGE).collect();
        if shown.is_empty() {
            shown = "no message".to_string();
        }
        ModelError::InvalidRequest(format!("HTTP {status}: {shown}"))
    };
    match text("type") {
        // A billing problem stops the provider like a bad key: no retry helps.
        "authentication_error" | "permission_error" | "billing_error" => ModelError::Auth,
        "rate_limit_error" => ModelError::RateLimited {
            retry_after_ms: retry_after_ms(headers),
        },
        "overloaded_error" | "api_error" => ModelError::Overloaded,
        "timeout_error" => ModelError::Timeout,
        "request_too_large" => ModelError::ContextTooLong,
        "invalid_request_error" | "not_found_error" | "conflict_error" => invalid(),
        _ => match status {
            401..=403 => ModelError::Auth,
            413 => ModelError::ContextTooLong,
            429 => ModelError::RateLimited {
                retry_after_ms: retry_after_ms(headers),
            },
            408 | 504 => ModelError::Timeout,
            500..=599 => ModelError::Overloaded,
            _ => invalid(),
        },
    }
}

fn usage_event(input: Option<u64>, output: Option<u64>) -> Option<StreamEvent> {
    if input.is_none() && output.is_none() {
        return None;
    }
    Some(StreamEvent::Usage(Usage {
        input_tokens: input,
        output_tokens: output,
        // Not reported by this format; the engine adds input and output.
        total_tokens: None,
    }))
}

/// A response asked for with `stream: false`.
struct WholeDecoder {
    body: Vec<u8>,
    names: ToolNames,
    model: Option<String>,
}

impl ResponseDecoder for WholeDecoder {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        self.body.extend_from_slice(bytes);
        Ok(Vec::new())
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelError> {
        let body = std::mem::take(&mut self.body);
        let value: Value =
            serde_json::from_slice(&body).map_err(|_| malformed("body is not JSON"))?;
        if let Some(error) = value.get("error").filter(|error| error.is_object()) {
            return Err(error_from(200, &[], Some(error)));
        }
        self.model = value.get("model").and_then(Value::as_str).map(String::from);
        let content = value
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("no content array"))?;
        let mut events = Vec::new();
        for block in content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = block["text"]
                        .as_str()
                        .ok_or_else(|| malformed("text block"))?;
                    if !text.is_empty() {
                        events.push(StreamEvent::TextDelta(text.to_string()));
                    }
                }
                Some("tool_use") => {
                    let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str())
                    else {
                        return Err(malformed("tool_use block without an id and a name"));
                    };
                    if !block["input"].is_object() {
                        return Err(malformed("tool_use input is not an object"));
                    }
                    events.push(StreamEvent::ToolCallStart {
                        call_id: id.to_string(),
                        name: self.names.from_wire(name),
                    });
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: id.to_string(),
                        json_fragment: block["input"].to_string(),
                    });
                    events.push(StreamEvent::ToolCallEnd {
                        call_id: id.to_string(),
                    });
                }
                Some("thinking") | Some("redacted_thinking") => {}
                other => {
                    return Err(unsupported(&format!(
                        "content block `{}`",
                        other.unwrap_or("without a type")
                    )));
                }
            }
        }
        events.push(envelope(content.clone()));
        let usage = value.get("usage");
        let count = |name: &str| {
            usage
                .and_then(|usage| usage.get(name))
                .and_then(Value::as_u64)
        };
        events.extend(usage_event(count("input_tokens"), count("output_tokens")));
        if let Some(reason) = value.get("stop_reason").and_then(Value::as_str) {
            events.push(StreamEvent::Finished(finish_reason(reason)?));
        }
        Ok(events)
    }

    fn reported_model(&self) -> Option<String> {
        self.model.clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    ToolUse,
    Thinking,
    RedactedThinking,
}

/// One content block of a stream, as it will be sent back.
struct Block {
    kind: Kind,
    value: Value,
    /// Tool input as it arrives: partial JSON, parsed when the block stops.
    partial: String,
    open: bool,
}

/// A response asked for with `stream: true`.
struct StreamDecoder {
    parser: SseParser,
    names: ToolNames,
    blocks: BTreeMap<u64, Block>,
    model: Option<String>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    stop: Option<FinishReason>,
    done: bool,
}

impl StreamDecoder {
    fn open_block(&mut self, index: u64) -> Result<&mut Block, ModelError> {
        self.blocks
            .get_mut(&index)
            .filter(|block| block.open)
            .ok_or_else(|| malformed("event for a content block that is not open"))
    }

    fn event(&mut self, data: &Value, events: &mut Vec<StreamEvent>) -> Result<(), ModelError> {
        let kind = data.get("type").and_then(Value::as_str).unwrap_or("");
        if self.done {
            return Err(malformed("event after message_stop"));
        }
        let index = || {
            data.get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| malformed("content block event without an index"))
        };
        match kind {
            "message_start" => {
                let message = &data["message"];
                self.model = message["model"].as_str().map(String::from);
                self.input_tokens = message["usage"]["input_tokens"].as_u64();
                self.output_tokens = message["usage"]["output_tokens"].as_u64();
            }
            "content_block_start" => self.block_start(index()?, &data["content_block"], events)?,
            "content_block_delta" => self.block_delta(index()?, &data["delta"], events)?,
            "content_block_stop" => self.block_stop(index()?, events)?,
            "message_delta" => {
                if let Some(reason) = data["delta"]["stop_reason"].as_str() {
                    self.stop = Some(finish_reason(reason)?);
                }
                // Cumulative counts: the latest replaces the earlier ones.
                if let Some(output) = data["usage"]["output_tokens"].as_u64() {
                    self.output_tokens = Some(output);
                }
                if let Some(input) = data["usage"]["input_tokens"].as_u64() {
                    self.input_tokens = Some(input);
                }
            }
            "message_stop" => {
                if self.blocks.values().any(|block| block.open) {
                    return Err(malformed("message_stop with a content block still open"));
                }
                self.done = true;
                let content = self
                    .blocks
                    .values()
                    .map(|block| block.value.clone())
                    .collect();
                events.push(envelope(content));
                events.extend(usage_event(self.input_tokens, self.output_tokens));
                if let Some(reason) = self.stop {
                    events.push(StreamEvent::Finished(reason));
                }
            }
            "error" => return Err(error_from(200, &[], data.get("error"))),
            // `ping`, and event types added later: skipped (documented to be handled gracefully).
            _ => {}
        }
        Ok(())
    }

    fn block_start(
        &mut self,
        index: u64,
        block: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        if self.blocks.contains_key(&index) {
            return Err(malformed("a content block started twice"));
        }
        let kind = match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or("");
                if !text.is_empty() {
                    events.push(StreamEvent::TextDelta(text.to_string()));
                }
                Kind::Text
            }
            Some("tool_use") => {
                let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) else {
                    return Err(malformed("tool_use block without an id and a name"));
                };
                events.push(StreamEvent::ToolCallStart {
                    call_id: id.to_string(),
                    name: self.names.from_wire(name),
                });
                Kind::ToolUse
            }
            Some("thinking") => Kind::Thinking,
            Some("redacted_thinking") => Kind::RedactedThinking,
            other => {
                return Err(unsupported(&format!(
                    "content block `{}`",
                    other.unwrap_or("without a type")
                )));
            }
        };
        self.blocks.insert(
            index,
            Block {
                kind,
                value: block.clone(),
                partial: String::new(),
                open: true,
            },
        );
        Ok(())
    }

    fn block_delta(
        &mut self,
        index: u64,
        delta: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        let block = self.open_block(index)?;
        let append = |value: &mut Value, field: &str, more: &str| {
            let mut joined = value[field].as_str().unwrap_or("").to_string();
            joined.push_str(more);
            value[field] = json!(joined);
        };
        let field = |name: &str| {
            delta[name]
                .as_str()
                .ok_or_else(|| malformed("delta without its text"))
        };
        match (delta.get("type").and_then(Value::as_str), block.kind) {
            (Some("text_delta"), Kind::Text) => {
                let text = field("text")?;
                append(&mut block.value, "text", text);
                if !text.is_empty() {
                    events.push(StreamEvent::TextDelta(text.to_string()));
                }
            }
            (Some("input_json_delta"), Kind::ToolUse) => {
                let fragment = field("partial_json")?;
                block.partial.push_str(fragment);
                if !fragment.is_empty() {
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: block.value["id"].as_str().unwrap_or("").to_string(),
                        json_fragment: fragment.to_string(),
                    });
                }
            }
            (Some("thinking_delta"), Kind::Thinking) => {
                append(&mut block.value, "thinking", field("thinking")?);
            }
            (Some("signature_delta"), Kind::Thinking) => {
                block.value["signature"] = json!(field("signature")?);
            }
            (
                Some(
                    kind @ ("text_delta" | "input_json_delta" | "thinking_delta"
                    | "signature_delta"),
                ),
                _,
            ) => {
                return Err(malformed(&format!("`{kind}` for another kind of block")));
            }
            (other, _) => {
                return Err(unsupported(&format!(
                    "delta `{}`",
                    other.unwrap_or("without a type")
                )));
            }
        }
        Ok(())
    }

    fn block_stop(&mut self, index: u64, events: &mut Vec<StreamEvent>) -> Result<(), ModelError> {
        let block = self.open_block(index)?;
        block.open = false;
        if block.kind != Kind::ToolUse {
            return Ok(());
        }
        let call_id = block.value["id"].as_str().unwrap_or("").to_string();
        if block.partial.is_empty() {
            // No input streamed: the input of the start event stands (normally `{}`).
            events.push(StreamEvent::ToolCallArgsDelta {
                call_id: call_id.clone(),
                json_fragment: block.value["input"].to_string(),
            });
        } else {
            let input: Value = serde_json::from_str(&block.partial)
                .map_err(|_| malformed("tool input is not JSON"))?;
            if !input.is_object() {
                return Err(malformed("tool input is not an object"));
            }
            block.value["input"] = input;
        }
        events.push(StreamEvent::ToolCallEnd { call_id });
        Ok(())
    }
}

impl ResponseDecoder for StreamDecoder {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        let sse = self
            .parser
            .feed(bytes)
            .map_err(|error| malformed(&format!("event stream: {error:?}")))?;
        let mut events = Vec::new();
        for event in sse {
            let data: Value =
                serde_json::from_str(&event.data).map_err(|_| malformed("event is not JSON"))?;
            self.event(&data, &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelError> {
        // Without `message_stop` there is no `Finished`: `assemble` reports `Incomplete`.
        let parser = std::mem::replace(&mut self.parser, SseParser::new(SseLimits::default()));
        let _ = parser.finish();
        Ok(Vec::new())
    }

    fn reported_model(&self) -> Option<String> {
        self.model.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{ToolSpec, assemble};

    fn request(messages: Vec<Message>, tools: &[&str]) -> ModelRequest {
        ModelRequest {
            system: vec!["Be brief.".into(), "Use tools.".into()],
            messages,
            tools: tools
                .iter()
                .map(|name| ToolSpec {
                    name: name.to_string(),
                    description: String::new(),
                    parameters: json!({"type": "object"}),
                })
                .collect(),
            max_output_tokens: 100,
            ..Default::default()
        }
    }

    fn whole() -> AdapterOptions {
        AdapterOptions {
            stream: false,
            ..AdapterOptions::default()
        }
    }

    fn decode(wire: &WireRequest, body: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        let mut decoder = AnthropicMessages.decoder(wire);
        let mut events = decoder.feed(body)?;
        events.extend(decoder.finish()?);
        Ok(events)
    }

    fn stream_of(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| {
                format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap_or("")
                )
            })
            .collect()
    }

    #[test]
    fn requests_carry_system_tools_and_the_version_header() {
        let wire = AnthropicMessages
            .build_request(
                "m",
                &request(vec![Message::User("hi".into())], &["fake.read"]),
                &whole(),
            )
            .expect("request");
        assert_eq!(wire.path, "/v1/messages");
        assert_eq!(
            wire.headers,
            [("anthropic-version".to_string(), "2023-06-01".to_string())]
        );
        assert_eq!(wire.body["system"], "Be brief.\n\nUse tools.");
        assert_eq!(wire.body["tools"][0]["name"], "fake_read");
        assert_eq!(
            wire.body["tools"][0]["input_schema"],
            json!({"type": "object"})
        );
        assert_eq!(
            wire.body["messages"],
            json!([{"role": "user", "content": "hi"}])
        );
        assert!(
            wire.body.get("tool_choice").is_none(),
            "auto is the default"
        );
    }

    #[test]
    fn consecutive_user_messages_merge_with_tool_results_first() {
        let calls = vec![ToolCall {
            call_id: "t1".into(),
            name: "fake.read".into(),
            arguments: r#"{"path":"a"}"#.into(),
        }];
        let messages = vec![
            Message::User("go".into()),
            Message::Assistant {
                text: String::new(),
                tool_calls: calls,
                opaque: Vec::new(),
            },
            Message::User("and hurry".into()),
            Message::ToolResult {
                call_id: "t1".into(),
                content: "done".into(),
            },
        ];
        let wire = AnthropicMessages
            .build_request("m", &request(messages, &["fake.read"]), &whole())
            .expect("request");
        let sent = wire.body["messages"].as_array().expect("messages").clone();
        assert_eq!(sent.len(), 3);
        assert_eq!(
            sent[1]["content"],
            json!([{"type": "tool_use", "id": "t1", "name": "fake_read", "input": {"path": "a"}}])
        );
        assert_eq!(
            sent[2]["content"],
            json!([
                {"type": "tool_result", "tool_use_id": "t1", "content": "done"},
                {"type": "text", "text": "and hurry"},
            ])
        );
    }

    #[test]
    fn content_sent_back_must_still_match_the_turn() {
        let names = ToolNames::new(["fake.read"]).expect("names");
        let content = vec![
            json!({"type": "thinking", "thinking": "", "signature": "sig"}),
            json!({"type": "text", "text": "Reading."}),
            json!({"type": "tool_use", "id": "t1", "name": "fake_read", "input": {"path": "a"}}),
        ];
        let StreamEvent::OpaqueState(state) = envelope(content.clone()) else {
            panic!("envelope");
        };
        let call = ToolCall {
            call_id: "t1".into(),
            name: "fake.read".into(),
            arguments: r#"{ "path" : "a" }"#.into(),
        };
        let sent = assistant_content(
            "Reading.",
            std::slice::from_ref(&call),
            std::slice::from_ref(&state),
            &names,
        )
        .expect("unchanged turn");
        assert_eq!(sent, content, "sent back exactly as received");

        let other_text = assistant_content(
            "Changed.",
            std::slice::from_ref(&call),
            std::slice::from_ref(&state),
            &names,
        );
        assert!(other_text.is_err());
        let other_arguments = ToolCall {
            arguments: r#"{"path":"b"}"#.into(),
            ..call.clone()
        };
        assert!(
            assistant_content(
                "Reading.",
                &[other_arguments],
                std::slice::from_ref(&state),
                &names
            )
            .is_err()
        );
        assert!(
            assistant_content("Reading.", &[], std::slice::from_ref(&state), &names).is_err(),
            "a call lost"
        );
        let foreign = ProviderEnvelope(json!({"family": "openai-chat", "content": []}));
        assert!(assistant_content("", &[], &[foreign], &names).is_err());
        assert!(assistant_content("Reading.", &[call], &[state.clone(), state], &names).is_err());
    }

    #[test]
    fn a_tool_call_with_no_streamed_input_gets_its_start_input() {
        let wire = AnthropicMessages
            .build_request(
                "m",
                &request(vec![Message::User("x".into())], &["t"]),
                &AdapterOptions::default(),
            )
            .expect("request");
        let body = stream_of(&[
            json!({"type": "message_start", "message": {"model": "m", "usage": {"input_tokens": 3, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t1", "name": "t", "input": {}}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 9}}),
            json!({"type": "message_stop"}),
        ]);
        let response =
            assemble(&decode(&wire, body.as_bytes()).expect("decoded")).expect("assembled");
        assert_eq!(response.tool_calls[0].arguments, "{}");
        assert_eq!(response.finish, FinishReason::ToolCalls);
        assert_eq!(
            response.usage,
            Some(Usage {
                input_tokens: Some(3),
                output_tokens: Some(9),
                total_tokens: None
            })
        );
    }

    #[test]
    fn unknown_events_are_skipped_and_unknown_content_is_unsupported() {
        let wire = AnthropicMessages
            .build_request(
                "m",
                &request(vec![Message::User("x".into())], &[]),
                &AdapterOptions::default(),
            )
            .expect("request");
        let start = json!({"type": "message_start", "message": {"model": "m"}});
        let text = json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}});
        let stop = [
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
            json!({"type": "message_stop"}),
        ];
        let mut with_new_event = vec![
            start.clone(),
            json!({"type": "brand_new_event", "x": 1}),
            text.clone(),
        ];
        with_new_event.extend(stop.clone());
        assert!(
            assemble(&decode(&wire, stream_of(&with_new_event).as_bytes()).expect("decoded"))
                .is_ok()
        );

        let mut with_new_delta = vec![
            start.clone(),
            text.clone(),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "citations_delta", "citation": {}}}),
        ];
        with_new_delta.extend(stop.clone());
        assert!(matches!(
            decode(&wire, stream_of(&with_new_delta).as_bytes()),
            Err(ModelError::Unsupported(_))
        ));

        let mut with_new_block = vec![
            start.clone(),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "server_tool_use", "id": "s"}}),
        ];
        with_new_block.extend(stop.clone());
        assert!(matches!(
            decode(&wire, stream_of(&with_new_block).as_bytes()),
            Err(ModelError::Unsupported(_))
        ));

        let mut after_stop = vec![start, text];
        after_stop.extend(stop);
        after_stop.push(json!({"type": "message_delta", "delta": {}}));
        assert!(decode(&wire, stream_of(&after_stop).as_bytes()).is_err());
    }

    #[test]
    fn a_stream_without_message_stop_is_incomplete() {
        let wire = AnthropicMessages
            .build_request(
                "m",
                &request(vec![Message::User("x".into())], &[]),
                &AdapterOptions::default(),
            )
            .expect("request");
        let body = stream_of(&[
            json!({"type": "message_start", "message": {"model": "m"}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "par"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
        ]);
        let events = decode(&wire, body.as_bytes()).expect("decoded");
        assert_eq!(assemble(&events), Err(ModelError::Incomplete));
    }

    #[test]
    fn errors_map_by_documented_type_then_by_status() {
        let map =
            |status: u16, body: &str| AnthropicMessages.map_error(status, &[], body.as_bytes());
        let typed =
            |kind: &str| format!(r#"{{"type":"error","error":{{"type":"{kind}","message":"m"}}}}"#);
        assert_eq!(map(401, &typed("authentication_error")), ModelError::Auth);
        assert_eq!(map(402, &typed("billing_error")), ModelError::Auth);
        assert_eq!(map(403, &typed("permission_error")), ModelError::Auth);
        assert_eq!(
            map(413, &typed("request_too_large")),
            ModelError::ContextTooLong
        );
        assert_eq!(map(500, &typed("api_error")), ModelError::Overloaded);
        assert_eq!(map(504, &typed("timeout_error")), ModelError::Timeout);
        assert_eq!(map(529, &typed("overloaded_error")), ModelError::Overloaded);
        assert!(matches!(
            map(400, &typed("invalid_request_error")),
            ModelError::InvalidRequest(_)
        ));
        assert!(matches!(
            map(409, &typed("conflict_error")),
            ModelError::InvalidRequest(_)
        ));
        assert_eq!(
            AnthropicMessages.map_error(
                429,
                &[("retry-after".into(), "4".into())],
                typed("rate_limit_error").as_bytes()
            ),
            ModelError::RateLimited {
                retry_after_ms: Some(4000)
            }
        );
        // A type added later, or no body at all: the status decides.
        assert_eq!(map(529, &typed("brand_new_error")), ModelError::Overloaded);
        assert_eq!(map(401, ""), ModelError::Auth);
        assert!(matches!(map(418, ""), ModelError::InvalidRequest(_)));
    }
}
