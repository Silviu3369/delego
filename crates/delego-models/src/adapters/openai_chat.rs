//! The `openai-chat` family: Chat Completions requests, streamed or whole (model-gateway.md §2).
//!
//! Shapes come from the recordings in `fixtures/providers/openai-chat/` and the notes in
//! model-gateway.md §2.1. What the recordings showed and this adapter relies on:
//!
//! - Opaque state (`extra_content`) arrives on the assistant message and on each tool call, and
//!   in streams on the final delta. It is kept in an envelope that says where it came from and
//!   sent back in the same place.
//! - Streamed tool calls may arrive whole in one chunk, without `index`, and the stream may end
//!   with `finish_reason: "stop"`: calls are recognised from content, never from the reason.
//! - Error bodies may be an object or an array of objects; an invalid key may come as HTTP 400.
//!
//! Content this adapter does not know is `Unsupported`, never dropped (§2.1).

use super::{
    AdapterOptions, ModelsPage, ModelsRequest, ProtocolAdapter, ResponseDecoder, ToolNames,
    WireRequest, check_options, format_name, render_data,
};
use crate::message::{
    FinishReason, Message, ModelError, ModelRequest, OutputSpec, ProviderEnvelope, StreamEvent,
    ToolCall, Usage,
};
use crate::sse::{SseLimits, SseParser};
use serde_json::{Map, Value, json};

pub const FAMILY: &str = "openai-chat";
const PATH: &str = "/chat/completions";
/// The longest provider error message kept in an `InvalidRequest`.
const MAX_ERROR_MESSAGE: usize = 300;

/// Delta and message members this adapter understands; any other member that carries a value is
/// `Unsupported`.
const KNOWN_CONTENT: [&str; 4] = ["role", "content", "tool_calls", "extra_content"];

#[derive(Clone, Copy, Debug, Default)]
pub struct OpenAiChat;

impl ProtocolAdapter for OpenAiChat {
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
        let mut messages = Vec::new();
        if !request.system.is_empty() {
            // One system message: some providers accept `system` only as the first message.
            messages.push(json!({"role": "system", "content": request.system.join("\n\n")}));
        }
        for message in &request.messages {
            messages.push(match message {
                Message::User(text) => json!({"role": "user", "content": text}),
                Message::Data { label, text } => {
                    json!({"role": "user", "content": render_data(label, text)})
                }
                Message::Assistant {
                    text,
                    tool_calls,
                    opaque,
                } => assistant_message(text, tool_calls, opaque, &names)?,
                Message::ToolResult { call_id, content } => {
                    json!({"role": "tool", "tool_call_id": call_id, "content": content})
                }
            });
        }
        let stream = options.stream && (request.tools.is_empty() || options.stream_with_tools);
        let mut body = Map::new();
        body.insert("model".into(), json!(model));
        body.insert("messages".into(), Value::Array(messages));
        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    json!({"type": "function", "function": {
                        "name": names.to_wire(&tool.name),
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }})
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
            body.insert("tool_choice".into(), json!("auto"));
        }
        if let OutputSpec::JsonSchema {
            name,
            schema,
            strict,
        } = &request.output
        {
            body.insert(
                "response_format".into(),
                json!({"type": "json_schema", "json_schema": {
                    "name": format_name(name)?, "strict": strict, "schema": schema,
                }}),
            );
        }
        body.insert("max_tokens".into(), json!(request.max_output_tokens));
        body.insert("stream".into(), json!(stream));
        if stream && options.stream_usage {
            body.insert("stream_options".into(), json!({"include_usage": true}));
        }
        Ok(WireRequest {
            path: PATH,
            headers: Vec::new(),
            body: Value::Object(body),
            stream,
            names,
        })
    }

    fn decoder(&self, request: &WireRequest) -> Box<dyn ResponseDecoder> {
        let state = DecodeState {
            names: request.names.clone(),
            calls: Vec::new(),
            message_opaque: false,
            finish: None,
            model: None,
        };
        if request.stream {
            Box::new(StreamDecoder {
                parser: SseParser::new(SseLimits::default()),
                state,
                done: false,
            })
        } else {
            Box::new(WholeDecoder {
                body: Vec::new(),
                state,
            })
        }
    }

    fn models_request(&self, _after: Option<&str>) -> Result<ModelsRequest, ModelError> {
        Ok(ModelsRequest {
            path: "/models".to_string(),
            headers: Vec::new(),
        })
    }

    fn decode_models(&self, body: &[u8]) -> Result<ModelsPage, ModelError> {
        super::openai_style_models(body)
    }

    fn map_error(&self, status: u16, headers: &[(String, String)], body: &[u8]) -> ModelError {
        let error = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|value| error_object(&value).cloned());
        error_from(status, headers, error.as_ref())
    }
}

/// An assistant turn sent back as the provider produced it, opaque state in its place.
fn assistant_message(
    text: &str,
    tool_calls: &[ToolCall],
    opaque: &[ProviderEnvelope],
    names: &ToolNames,
) -> Result<Value, ModelError> {
    let mut calls: Vec<Map<String, Value>> = tool_calls
        .iter()
        .map(|call| {
            let mut wire = Map::new();
            wire.insert("id".into(), json!(call.call_id));
            wire.insert("type".into(), json!("function"));
            wire.insert(
                "function".into(),
                json!({"name": names.to_wire(&call.name), "arguments": call.arguments}),
            );
            wire
        })
        .collect();
    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    if !text.is_empty() {
        message.insert("content".into(), json!(text));
    }
    for ProviderEnvelope(envelope) in opaque {
        if envelope.get("family").and_then(Value::as_str) != Some(FAMILY) {
            // Opaque state never crosses segments (§7); one from another family is a bug.
            return Err(ModelError::InvalidRequest(
                "opaque state from another protocol family".to_string(),
            ));
        }
        let extra = envelope
            .get("extra_content")
            .cloned()
            .ok_or_else(|| ModelError::InvalidRequest("opaque state without content".into()))?;
        let target = match envelope.get("tool_call_id").and_then(Value::as_str) {
            Some(id) => calls
                .iter_mut()
                .find(|call| call.get("id").and_then(Value::as_str) == Some(id))
                .ok_or_else(|| {
                    ModelError::InvalidRequest(format!("opaque state for unknown tool call {id}"))
                })?,
            None => &mut message,
        };
        if target.insert("extra_content".into(), extra).is_some() {
            return Err(ModelError::InvalidRequest(
                "two opaque states for one place".to_string(),
            ));
        }
    }
    if !calls.is_empty() {
        message.insert(
            "tool_calls".into(),
            Value::Array(calls.into_iter().map(Value::Object).collect()),
        );
    }
    Ok(Value::Object(message))
}

fn envelope(tool_call_id: Option<&str>, extra: &Value) -> ProviderEnvelope {
    let mut value = Map::new();
    value.insert("family".into(), json!(FAMILY));
    if let Some(id) = tool_call_id {
        value.insert("tool_call_id".into(), json!(id));
    }
    value.insert("extra_content".into(), extra.clone());
    ProviderEnvelope(Value::Object(value))
}

fn malformed(what: &str) -> ModelError {
    ModelError::InvalidRequest(format!("malformed {FAMILY} response: {what}"))
}

/// Whether a member is absent in substance: providers send `null` or `[]` for unused members.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(members) => members.is_empty(),
        _ => false,
    }
}

fn check_known_members(content: &Map<String, Value>) -> Result<(), ModelError> {
    for (name, value) in content {
        if !KNOWN_CONTENT.contains(&name.as_str()) && !is_empty(value) {
            return Err(ModelError::Unsupported(format!(
                "{FAMILY} content member `{name}`"
            )));
        }
    }
    Ok(())
}

fn finish_reason(text: &str) -> Result<FinishReason, ModelError> {
    match text {
        "stop" => Ok(FinishReason::Stop),
        "tool_calls" => Ok(FinishReason::ToolCalls),
        "length" => Ok(FinishReason::Length),
        "content_filter" => Ok(FinishReason::ContentFilter),
        other => Err(ModelError::Unsupported(format!(
            "{FAMILY} finish reason `{other}`"
        ))),
    }
}

fn usage(value: &Value) -> Option<Usage> {
    let usage = value.get("usage").filter(|usage| usage.is_object())?;
    let count = |name: &str| usage.get(name).and_then(Value::as_u64);
    Some(Usage {
        input_tokens: count("prompt_tokens"),
        output_tokens: count("completion_tokens"),
        total_tokens: count("total_tokens"),
    })
}

/// The error object of a body: `{"error": {...}}` or `[{"error": {...}}]` (recorded).
fn error_object(value: &Value) -> Option<&Value> {
    let holder = match value {
        Value::Array(items) => items.first()?,
        other => other,
    };
    holder.get("error").filter(|error| error.is_object())
}

fn retry_after_ms(headers: &[(String, String)]) -> Option<u64> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
        .map(|seconds| seconds.saturating_mul(1000))
}

/// model-gateway.md §9. The status decides, except where a recording showed a provider using a
/// status for something else (an invalid key as HTTP 400). Shared with `openai-responses`, whose
/// HTTP errors have the same body (`ErrorResponse` in the specification).
pub(super) fn error_from(
    status: u16,
    headers: &[(String, String)],
    error: Option<&Value>,
) -> ModelError {
    let text = |name: &str| {
        error
            .and_then(|error| error.get(name))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let message = text("message");
    let code = text("code");
    if status == 401 || status == 403 || code == "invalid_api_key" {
        return ModelError::Auth;
    }
    if status == 400 && message.to_ascii_lowercase().contains("api key") {
        return ModelError::Auth;
    }
    if code == "context_length_exceeded" || status == 413 {
        return ModelError::ContextTooLong;
    }
    match status {
        429 => ModelError::RateLimited {
            retry_after_ms: retry_after_ms(headers),
        },
        408 | 504 => ModelError::Timeout,
        500..=599 => ModelError::Overloaded,
        _ => {
            let mut shown: String = message.chars().take(MAX_ERROR_MESSAGE).collect();
            if shown.is_empty() {
                shown = "no message".to_string();
            }
            ModelError::InvalidRequest(format!("HTTP {status}: {shown}"))
        }
    }
}

/// One tool call seen so far in this response.
struct SeenCall {
    index: Option<u64>,
    call_id: String,
    opaque: bool,
    ended: bool,
}

/// What both decoders track: tool calls in order of appearance, opaque state per place, the
/// finish reason and the reported model.
struct DecodeState {
    names: ToolNames,
    calls: Vec<SeenCall>,
    message_opaque: bool,
    finish: Option<FinishReason>,
    model: Option<String>,
}

impl DecodeState {
    fn note_model(&mut self, value: &Value) {
        if self.model.is_none()
            && let Some(model) = value.get("model").and_then(Value::as_str)
        {
            self.model = Some(model.to_string());
        }
    }

    /// The only choice: Delego never asks for more than one.
    fn single_choice<'a>(&self, value: &'a Value) -> Result<Option<&'a Value>, ModelError> {
        let choices = match value.get("choices") {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::Array(choices)) => choices,
            Some(_) => return Err(malformed("`choices` is not an array")),
        };
        match choices.as_slice() {
            [] => Ok(None),
            [choice] if choice.get("index").and_then(Value::as_u64).unwrap_or(0) == 0 => {
                Ok(Some(choice))
            }
            _ => Err(ModelError::Unsupported(format!(
                "{FAMILY} response with more than one choice"
            ))),
        }
    }

    /// Text, tool calls and opaque state of one delta or message, in that order.
    fn content(
        &mut self,
        content: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        let members = content
            .as_object()
            .ok_or_else(|| malformed("delta or message is not an object"))?;
        check_known_members(members)?;
        match members.get("content") {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => {
                if !text.is_empty() {
                    events.push(StreamEvent::TextDelta(text.clone()));
                }
            }
            Some(_) => {
                return Err(ModelError::Unsupported(format!(
                    "{FAMILY} content that is not text"
                )));
            }
        }
        match members.get("tool_calls") {
            None | Some(Value::Null) => {}
            Some(Value::Array(calls)) => {
                for call in calls {
                    self.tool_call_fragment(call, events)?;
                }
            }
            Some(_) => return Err(malformed("`tool_calls` is not an array")),
        }
        if let Some(extra) = members
            .get("extra_content")
            .filter(|value| !value.is_null())
        {
            if self.message_opaque {
                return Err(ModelError::Unsupported(format!(
                    "{FAMILY} message with two opaque states"
                )));
            }
            self.message_opaque = true;
            events.push(StreamEvent::OpaqueState(envelope(None, extra)));
        }
        Ok(())
    }

    /// One tool call, or one fragment of one: a new call needs an id and a name; later
    /// fragments are matched by `index`, or by `id` when there is no index (recorded).
    fn tool_call_fragment(
        &mut self,
        call: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        let index = call.get("index").and_then(Value::as_u64);
        let id = call
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty());
        if let Some(kind) = call.get("type").and_then(Value::as_str)
            && kind != "function"
        {
            return Err(ModelError::Unsupported(format!(
                "{FAMILY} tool call of type `{kind}`"
            )));
        }
        let function = call.get("function").filter(|value| !value.is_null());
        let name = function
            .and_then(|function| function.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty());
        let arguments = match function.and_then(|function| function.get("arguments")) {
            None | Some(Value::Null) => "",
            Some(Value::String(arguments)) => arguments.as_str(),
            Some(_) => return Err(malformed("tool call arguments are not a string")),
        };
        let existing = self.calls.iter().position(|seen| match index {
            Some(index) => seen.index == Some(index),
            None => id.is_some_and(|id| seen.call_id == id),
        });
        let position = match existing {
            Some(position) => {
                let seen = &self.calls[position];
                if seen.ended {
                    return Err(malformed("fragment of a tool call that already ended"));
                }
                if id.is_some_and(|id| id != seen.call_id) {
                    return Err(malformed("a tool call fragment changed its id"));
                }
                position
            }
            None => {
                if self.finish.is_some() {
                    return Err(malformed("tool call after the finish reason"));
                }
                let (Some(id), Some(name)) = (id, name) else {
                    return Err(malformed("a new tool call without an id and a name"));
                };
                if self.calls.iter().any(|seen| seen.call_id == id) {
                    return Err(malformed("two tool calls with one id"));
                }
                self.calls.push(SeenCall {
                    index,
                    call_id: id.to_string(),
                    opaque: false,
                    ended: false,
                });
                events.push(StreamEvent::ToolCallStart {
                    call_id: id.to_string(),
                    name: self.names.from_wire(name),
                });
                self.calls.len() - 1
            }
        };
        let call_id = self.calls[position].call_id.clone();
        if !arguments.is_empty() {
            events.push(StreamEvent::ToolCallArgsDelta {
                call_id: call_id.clone(),
                json_fragment: arguments.to_string(),
            });
        }
        if let Some(extra) = call.get("extra_content").filter(|value| !value.is_null()) {
            if self.calls[position].opaque {
                return Err(ModelError::Unsupported(format!(
                    "{FAMILY} tool call with two opaque states"
                )));
            }
            self.calls[position].opaque = true;
            events.push(StreamEvent::OpaqueState(envelope(Some(&call_id), extra)));
        }
        Ok(())
    }

    /// The finish reason ends every open tool call; `Finished` itself comes at the end of the
    /// response, after any usage.
    fn finish_reason(
        &mut self,
        choice: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) else {
            return Ok(());
        };
        if self.finish.is_some() {
            return Err(malformed("two finish reasons"));
        }
        self.finish = Some(finish_reason(reason)?);
        for call in self.calls.iter_mut().filter(|call| !call.ended) {
            call.ended = true;
            events.push(StreamEvent::ToolCallEnd {
                call_id: call.call_id.clone(),
            });
        }
        Ok(())
    }

    /// One whole response object, or one stream chunk.
    fn object(
        &mut self,
        value: &Value,
        content_member: &str,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        if let Some(error) = error_object(value) {
            let status = error
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|code| u16::try_from(code).ok())
                .unwrap_or(500);
            return Err(error_from(status, &[], Some(error)));
        }
        self.note_model(value);
        if let Some(choice) = self.single_choice(value)? {
            if let Some(content) = choice.get(content_member).filter(|value| !value.is_null()) {
                self.content(content, events)?;
            }
            self.finish_reason(choice, events)?;
        }
        if let Some(usage) = usage(value) {
            events.push(StreamEvent::Usage(usage));
        }
        Ok(())
    }
}

/// A response asked for with `stream: false`.
struct WholeDecoder {
    body: Vec<u8>,
    state: DecodeState,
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
        let mut events = Vec::new();
        self.state.object(&value, "message", &mut events)?;
        if let Some(reason) = self.state.finish {
            events.push(StreamEvent::Finished(reason));
        }
        Ok(events)
    }

    fn reported_model(&self) -> Option<String> {
        self.state.model.clone()
    }
}

/// A response asked for with `stream: true`: server-sent events, `data: [DONE]` at the end.
struct StreamDecoder {
    parser: SseParser,
    state: DecodeState,
    done: bool,
}

impl ResponseDecoder for StreamDecoder {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        let sse = self
            .parser
            .feed(bytes)
            .map_err(|error| malformed(&format!("event stream: {error:?}")))?;
        let mut events = Vec::new();
        for event in sse {
            if self.done {
                return Err(malformed("data after [DONE]"));
            }
            if event.data == "[DONE]" {
                self.done = true;
                if let Some(reason) = self.state.finish {
                    events.push(StreamEvent::Finished(reason));
                }
                continue;
            }
            let chunk: Value =
                serde_json::from_str(&event.data).map_err(|_| malformed("chunk is not JSON"))?;
            self.state.object(&chunk, "delta", &mut events)?;
        }
        Ok(events)
    }

    fn finish(&mut self) -> Result<Vec<StreamEvent>, ModelError> {
        let parser = std::mem::replace(&mut self.parser, SseParser::new(SseLimits::default()));
        let end = parser.finish();
        // A body that ended cleanly after the finish reason is complete even without `[DONE]`;
        // one cut off in the middle of an event never is.
        if !self.done
            && !end.cut_off
            && let Some(reason) = self.state.finish
        {
            return Ok(vec![StreamEvent::Finished(reason)]);
        }
        Ok(Vec::new())
    }

    fn reported_model(&self) -> Option<String> {
        self.state.model.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{ToolSpec, assemble};

    fn decode(request: &WireRequest, body: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        let mut decoder = OpenAiChat.decoder(request);
        let mut events = decoder.feed(body)?;
        events.extend(decoder.finish()?);
        Ok(events)
    }

    fn request_with_tools(tools: &[&str]) -> ModelRequest {
        ModelRequest {
            system: Vec::new(),
            messages: vec![Message::User("hi".into())],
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

    fn wire(stream: bool, tools: &[&str]) -> WireRequest {
        let options = AdapterOptions {
            stream,
            stream_with_tools: true,
            stream_usage: false,
        };
        OpenAiChat
            .build_request("m", &request_with_tools(tools), &options)
            .expect("request")
    }

    #[test]
    fn tool_names_are_mapped_both_ways() {
        let request = wire(false, &["fake.read"]);
        assert_eq!(request.body["tools"][0]["function"]["name"], "fake_read");
        let body = json!({"choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
            "role": "assistant",
            "tool_calls": [{"id": "c1", "type": "function",
                "function": {"name": "fake_read", "arguments": "{}"}}]}}]});
        let events = decode(&request, body.to_string().as_bytes()).expect("decoded");
        let response = assemble(&events).expect("assembled");
        assert_eq!(response.tool_calls[0].name, "fake.read");
        let echoed =
            assistant_message("", &response.tool_calls, &[], &request.names).expect("echo");
        assert_eq!(echoed["tool_calls"][0]["function"]["name"], "fake_read");
    }

    #[test]
    fn indexed_fragments_are_joined_and_ended_at_the_finish_reason() {
        let request = wire(true, &["lookup"]);
        let chunks = [
            json!({"choices": [{"index": 0, "delta": {"role": "assistant", "tool_calls": [
                {"index": 0, "id": "a", "type": "function", "function": {"name": "lookup", "arguments": ""}},
                {"index": 1, "id": "b", "type": "function", "function": {"name": "lookup", "arguments": "{\"x\":"}}]}}]}),
            json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                {"index": 0, "function": {"arguments": "{}"}},
                {"index": 1, "function": {"arguments": "1}"}}]}}]}),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}}),
        ];
        let mut body = String::new();
        for chunk in &chunks {
            body.push_str(&format!("data: {chunk}\n\n"));
        }
        body.push_str("data: [DONE]\n\n");
        let events = decode(&request, body.as_bytes()).expect("decoded");
        let response = assemble(&events).expect("assembled: usage after the reason is fine");
        let arguments: Vec<&str> = response
            .tool_calls
            .iter()
            .map(|call| call.arguments.as_str())
            .collect();
        assert_eq!(arguments, ["{}", "{\"x\":1}"]);
        assert_eq!(response.finish, FinishReason::ToolCalls);
        assert_eq!(response.usage.and_then(|usage| usage.total_tokens), Some(7));
    }

    #[test]
    fn a_stream_without_a_finish_reason_or_cut_off_is_incomplete() {
        let request = wire(true, &[]);
        let text = json!({"choices": [{"index": 0, "delta": {"content": "par"}}]});
        let no_reason = format!("data: {text}\n\ndata: [DONE]\n\n");
        let events = decode(&request, no_reason.as_bytes()).expect("decoded");
        assert_eq!(assemble(&events), Err(ModelError::Incomplete));

        let reason = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
        let cut = format!("data: {text}\n\ndata: {reason}");
        let events = decode(&request, cut.as_bytes()).expect("decoded");
        assert_eq!(
            assemble(&events),
            Err(ModelError::Incomplete),
            "cut mid-event"
        );

        let clean_without_done = format!("data: {text}\n\ndata: {reason}\n\n");
        let events = decode(&request, clean_without_done.as_bytes()).expect("decoded");
        assert!(assemble(&events).is_ok(), "ended cleanly after the reason");

        // The reason arrived, but the stream broke inside the next event (usage, say).
        let cut_after_reason = format!("data: {text}\n\ndata: {reason}\n\ndata: {{\"usa");
        let events = decode(&request, cut_after_reason.as_bytes()).expect("decoded");
        assert_eq!(
            assemble(&events),
            Err(ModelError::Incomplete),
            "cut after the reason"
        );
    }

    #[test]
    fn unknown_content_is_unsupported_and_unknown_metadata_is_ignored() {
        let request = wire(false, &[]);
        let reasoning = json!({"choices": [{"index": 0, "finish_reason": "stop",
            "message": {"role": "assistant", "content": "x", "reasoning_content": "hidden"}}]});
        assert!(matches!(
            decode(&request, reasoning.to_string().as_bytes()),
            Err(ModelError::Unsupported(_))
        ));
        let empty_members = json!({"id": "r", "system_fingerprint": "fp", "choices": [{"index": 0,
            "logprobs": null, "finish_reason": "stop",
            "message": {"role": "assistant", "content": "x", "refusal": null, "annotations": []}}]});
        let events = decode(&request, empty_members.to_string().as_bytes()).expect("decoded");
        assert_eq!(assemble(&events).expect("assembled").text, "x");
        let two_choices = json!({"choices": [
            {"index": 0, "finish_reason": "stop", "message": {"content": "a"}},
            {"index": 1, "finish_reason": "stop", "message": {"content": "b"}}]});
        assert!(matches!(
            decode(&request, two_choices.to_string().as_bytes()),
            Err(ModelError::Unsupported(_))
        ));
        let odd_reason = json!({"choices": [{"index": 0, "finish_reason": "function_call",
            "message": {"content": "a"}}]});
        assert!(matches!(
            decode(&request, odd_reason.to_string().as_bytes()),
            Err(ModelError::Unsupported(_))
        ));
    }

    #[test]
    fn malformed_streams_are_errors() {
        let request = wire(true, &["t"]);
        let after_done = "data: [DONE]\n\ndata: {}\n\n";
        assert!(decode(&request, after_done.as_bytes()).is_err());
        assert!(decode(&request, b"data: not json\n\n").is_err());
        let nameless = json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0}]}}]});
        assert!(decode(&request, format!("data: {nameless}\n\n").as_bytes()).is_err());
        let late_call = [
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
            json!({"choices": [{"index": 0, "delta": {"tool_calls": [
                {"id": "z", "function": {"name": "t", "arguments": "{}"}}]}}]}),
        ];
        let body: String = late_call.iter().map(|c| format!("data: {c}\n\n")).collect();
        assert!(decode(&request, body.as_bytes()).is_err());
    }

    #[test]
    fn an_error_inside_a_stream_is_mapped() {
        let request = wire(true, &[]);
        let error = json!({"error": {"code": 503, "message": "busy", "status": "UNAVAILABLE"}});
        assert_eq!(
            decode(&request, format!("data: {error}\n\n").as_bytes()),
            Err(ModelError::Overloaded)
        );
    }

    #[test]
    fn statuses_map_to_the_documented_errors() {
        let map = |status: u16, headers: &[(String, String)], body: &str| {
            OpenAiChat.map_error(status, headers, body.as_bytes())
        };
        assert_eq!(map(401, &[], ""), ModelError::Auth);
        assert_eq!(map(403, &[], "{}"), ModelError::Auth);
        assert_eq!(
            map(
                400,
                &[],
                r#"{"error":{"message":"bad","code":"invalid_api_key"}}"#
            ),
            ModelError::Auth
        );
        assert_eq!(
            map(429, &[("Retry-After".into(), "7".into())], ""),
            ModelError::RateLimited {
                retry_after_ms: Some(7000)
            }
        );
        assert_eq!(
            map(
                429,
                &[("retry-after".into(), "Wed, 21 Oct 2026 07:28:00 GMT".into())],
                ""
            ),
            ModelError::RateLimited {
                retry_after_ms: None
            }
        );
        assert_eq!(map(500, &[], "oops"), ModelError::Overloaded);
        assert_eq!(map(504, &[], ""), ModelError::Timeout);
        assert_eq!(
            map(
                400,
                &[],
                r#"{"error":{"message":"too long","code":"context_length_exceeded"}}"#
            ),
            ModelError::ContextTooLong
        );
        let long = format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(1000));
        match map(422, &[], &long) {
            ModelError::InvalidRequest(text) => assert!(text.len() < 320, "{}", text.len()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn opaque_state_is_sent_back_in_its_place() {
        let names = ToolNames::new(["t"]).expect("names");
        let calls = [ToolCall {
            call_id: "c1".into(),
            name: "t".into(),
            arguments: "{}".into(),
        }];
        let message = envelope(None, &json!({"sig": "m"}));
        let call = envelope(Some("c1"), &json!({"sig": "c"}));
        let echoed = assistant_message("hello", &calls, &[call.clone(), message.clone()], &names)
            .expect("echo");
        assert_eq!(echoed["extra_content"], json!({"sig": "m"}));
        assert_eq!(
            echoed["tool_calls"][0]["extra_content"],
            json!({"sig": "c"})
        );
        assert_eq!(echoed["content"], "hello");

        let foreign = ProviderEnvelope(json!({"family": "other", "extra_content": {}}));
        assert!(assistant_message("", &calls, &[foreign], &names).is_err());
        let orphan = envelope(Some("nope"), &json!({}));
        assert!(assistant_message("", &calls, &[orphan], &names).is_err());
        assert!(assistant_message("", &calls, &[message.clone(), message], &names).is_err());
    }

    #[test]
    fn streaming_with_tools_follows_the_options() {
        let mut options = AdapterOptions {
            stream_usage: true,
            ..AdapterOptions::default()
        };
        let request = request_with_tools(&["t"]);
        let built = OpenAiChat
            .build_request("m", &request, &options)
            .expect("request");
        assert!(built.stream);
        assert_eq!(built.body["stream_options"], json!({"include_usage": true}));
        options.stream_with_tools = false;
        let built = OpenAiChat
            .build_request("m", &request, &options)
            .expect("request");
        assert!(
            !built.stream,
            "tools without streaming for providers that refuse both"
        );
        assert!(built.body.get("stream_options").is_none());
    }
}
