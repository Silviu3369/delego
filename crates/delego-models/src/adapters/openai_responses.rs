//! The `openai-responses` family: Responses API requests, streamed or whole, always stateless
//! (`store: false`; model-gateway.md §7).
//!
//! Written from the official documentation (T2.6, `sources.md`): no endpoint speaking this format
//! has been recorded yet, and `fixtures/providers/openai-responses/documentation/` holds the
//! specification's examples. What this adapter relies on:
//!
//! - **Output items go back unchanged.** Without stored state, every reasoning item (with its
//!   `encrypted_content`, populated by default) and every function call must be sent back in the
//!   next request's `input`; dropping them is a documented migration error. The output items of
//!   an answer are kept in one envelope and replayed as they came, after checking that they still
//!   say what Delego recorded (its text and its tool calls).
//! - When streaming, the item of `response.output_item.done` is the one to reuse (the
//!   `encrypted_content` of `response.output_item.added` may be incomplete). Deltas may be
//!   omitted (the specification's own example skips some), so the done item is authoritative:
//!   text or arguments it has beyond the deltas are emitted then.
//! - A stream ends with `response.completed`, `response.incomplete` or `response.failed`; an
//!   `error` event is an error; unknown event types are skipped; unknown item or content types
//!   are `Unsupported`. A refusal is `ContentFiltered`.
//! - Function tools carry `strict: false`: Delego schemas may have optional members, which strict
//!   mode refuses (model-gateway.md §2.1, `schema_dialect`).

use super::openai_chat::error_from;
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
use std::collections::BTreeMap;

pub const FAMILY: &str = "openai-responses";
const PATH: &str = "/responses";
/// The longest provider error message kept in an `InvalidRequest`.
const MAX_ERROR_MESSAGE: usize = 300;

#[derive(Clone, Copy, Debug, Default)]
pub struct OpenAiResponses;

impl ProtocolAdapter for OpenAiResponses {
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
        let mut input = Vec::new();
        for message in &request.messages {
            match message {
                Message::User(text) => input.push(json!({"role": "user", "content": text})),
                Message::Data { label, text } => {
                    input.push(json!({"role": "user", "content": render_data(label, text)}))
                }
                Message::ToolResult { call_id, content } => input.push(
                    json!({"type": "function_call_output", "call_id": call_id, "output": content}),
                ),
                Message::Assistant {
                    text,
                    tool_calls,
                    opaque,
                } => input.extend(assistant_items(text, tool_calls, opaque, &names)?),
            }
        }
        // A lone user text goes as a plain string, as the documented requests send it.
        let input = match input.as_slice() {
            [only] if only["role"] == "user" && only.as_object().is_some_and(|o| o.len() == 2) => {
                only["content"].clone()
            }
            _ => Value::Array(input),
        };
        let stream = options.stream && (request.tools.is_empty() || options.stream_with_tools);
        let mut body = Map::new();
        body.insert("model".into(), json!(model));
        if !request.system.is_empty() {
            body.insert("instructions".into(), json!(request.system.join("\n\n")));
        }
        body.insert("input".into(), input);
        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "name": names.to_wire(&tool.name),
                        "description": tool.description,
                        "parameters": tool.parameters,
                        "strict": false,
                    })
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
                "text".into(),
                json!({"format": {
                    "type": "json_schema", "name": format_name(name)?, "schema": schema,
                    "strict": strict,
                }}),
            );
        }
        body.insert("max_output_tokens".into(), json!(request.max_output_tokens));
        // Stateless: nothing of the conversation is kept by the provider (local-first).
        body.insert("store".into(), json!(false));
        body.insert("stream".into(), json!(stream));
        Ok(WireRequest {
            path: PATH,
            headers: Vec::new(),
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
                items: BTreeMap::new(),
                model: None,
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
            .and_then(|value| {
                value
                    .get("error")
                    .filter(|error| error.is_object())
                    .cloned()
            });
        error_from(status, headers, error.as_ref())
    }
}

/// Arguments as a JSON value for comparison; empty arguments count as `{}`.
fn arguments_value(arguments: &str) -> Value {
    if arguments.trim().is_empty() {
        return json!({});
    }
    serde_json::from_str(arguments).unwrap_or_else(|_| Value::String(arguments.to_string()))
}

/// The input items of an assistant turn. A turn this adapter decoded carries its output items,
/// which go back unchanged once checked against the turn; a turn without them (written by
/// Delego, never by a provider) is built from its text and tool calls.
fn assistant_items(
    text: &str,
    tool_calls: &[ToolCall],
    opaque: &[ProviderEnvelope],
    names: &ToolNames,
) -> Result<Vec<Value>, ModelError> {
    match opaque {
        [] => {
            let mut items = Vec::new();
            if !text.is_empty() {
                items.push(json!({"role": "assistant", "content": text}));
            }
            for call in tool_calls {
                items.push(json!({
                    "type": "function_call",
                    "call_id": call.call_id,
                    "name": names.to_wire(&call.name),
                    "arguments": call.arguments,
                }));
            }
            Ok(items)
        }
        [ProviderEnvelope(envelope)] => {
            if envelope.get("family").and_then(Value::as_str) != Some(FAMILY) {
                // Opaque state never crosses segments (§7); one from another family is a bug.
                return Err(ModelError::InvalidRequest(
                    "opaque state from another protocol family".to_string(),
                ));
            }
            let output = envelope
                .get("output")
                .and_then(Value::as_array)
                .ok_or_else(|| ModelError::InvalidRequest("opaque state without output".into()))?;
            check_matches(output, text, tool_calls, names)?;
            Ok(output.clone())
        }
        _ => Err(ModelError::InvalidRequest(
            "more than one opaque state for one assistant turn".to_string(),
        )),
    }
}

/// The text of a message item's output text parts.
fn message_text(item: &Value) -> String {
    item["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|part| part["type"] == "output_text")
                .filter_map(|part| part["text"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// The items sent back must say exactly what Delego recorded for the turn: the same text and
/// the same tool calls (ids, names, arguments) in the same order.
fn check_matches(
    output: &[Value],
    text: &str,
    tool_calls: &[ToolCall],
    names: &ToolNames,
) -> Result<(), ModelError> {
    let mismatch = || {
        ModelError::InvalidRequest(
            "the assistant turn no longer matches the output the provider sent".to_string(),
        )
    };
    let mut seen_text = String::new();
    let mut calls = tool_calls.iter();
    for item in output {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => seen_text.push_str(&message_text(item)),
            Some("function_call") => {
                let call = calls.next().ok_or_else(mismatch)?;
                let name = item["name"].as_str().map(|name| names.from_wire(name));
                let arguments = arguments_value(item["arguments"].as_str().unwrap_or(""));
                if item["call_id"].as_str() != Some(call.call_id.as_str())
                    || name.as_deref() != Some(call.name.as_str())
                    || arguments != arguments_value(&call.arguments)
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

fn malformed(what: &str) -> ModelError {
    ModelError::InvalidRequest(format!("malformed {FAMILY} response: {what}"))
}

fn unsupported(what: &str) -> ModelError {
    ModelError::Unsupported(format!("{FAMILY} {what}"))
}

/// A failed response or an `error` event, by its documented code (`ResponseErrorCode`).
fn failure(error: &Value) -> ModelError {
    let code = error.get("code").and_then(Value::as_str).unwrap_or("");
    let message = error.get("message").and_then(Value::as_str).unwrap_or("");
    match code {
        "server_error" => ModelError::Overloaded,
        "rate_limit_exceeded" => ModelError::RateLimited {
            retry_after_ms: None,
        },
        "bio_policy" | "misalignment_policy_violation" | "image_content_policy_violation" => {
            ModelError::ContentFiltered
        }
        _ => {
            let shown: String = message.chars().take(MAX_ERROR_MESSAGE).collect();
            ModelError::InvalidRequest(format!("{FAMILY} error {code}: {shown}"))
        }
    }
}

/// The text, tool-call and refusal content of one finished output item, as events.
fn item_events(
    item: &Value,
    names: &ToolNames,
    events: &mut Vec<StreamEvent>,
) -> Result<(), ModelError> {
    match item.get("type").and_then(Value::as_str) {
        Some("message") => {
            for part in item["content"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                match part.get("type").and_then(Value::as_str) {
                    Some("output_text") => {
                        let text = part["text"].as_str().unwrap_or("");
                        if !text.is_empty() {
                            events.push(StreamEvent::TextDelta(text.to_string()));
                        }
                    }
                    Some("refusal") => return Err(ModelError::ContentFiltered),
                    other => {
                        return Err(unsupported(&format!(
                            "content part `{}`",
                            other.unwrap_or("without a type")
                        )));
                    }
                }
            }
        }
        Some("function_call") => {
            let (Some(call_id), Some(name)) = (item["call_id"].as_str(), item["name"].as_str())
            else {
                return Err(malformed("function_call without a call_id and a name"));
            };
            let arguments = item["arguments"].as_str().unwrap_or("");
            events.push(StreamEvent::ToolCallStart {
                call_id: call_id.to_string(),
                name: names.from_wire(name),
            });
            events.push(StreamEvent::ToolCallArgsDelta {
                call_id: call_id.to_string(),
                json_fragment: if arguments.is_empty() {
                    "{}"
                } else {
                    arguments
                }
                .to_string(),
            });
            events.push(StreamEvent::ToolCallEnd {
                call_id: call_id.to_string(),
            });
        }
        Some("reasoning") => {}
        other => {
            return Err(unsupported(&format!(
                "output item `{}`",
                other.unwrap_or("without a type")
            )));
        }
    }
    Ok(())
}

/// The end of a response: its output items kept, its usage, its finish reason.
fn terminal_events(response: &Value, output: Vec<Value>) -> Result<Vec<StreamEvent>, ModelError> {
    let status = response.get("status").and_then(Value::as_str).unwrap_or("");
    if status == "failed" {
        return Err(failure(&response["error"]));
    }
    let calls = output.iter().any(|item| item["type"] == "function_call");
    let mut events = vec![StreamEvent::OpaqueState(ProviderEnvelope(
        json!({"family": FAMILY, "output": output}),
    ))];
    let usage = &response["usage"];
    if usage.is_object() {
        events.push(StreamEvent::Usage(Usage {
            input_tokens: usage["input_tokens"].as_u64(),
            output_tokens: usage["output_tokens"].as_u64(),
            total_tokens: usage["total_tokens"].as_u64(),
        }));
    }
    let finish = match status {
        "completed" if calls => Some(FinishReason::ToolCalls),
        "completed" => Some(FinishReason::Stop),
        "incomplete" => match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => Some(FinishReason::Length),
            Some("content_filter") => Some(FinishReason::ContentFilter),
            other => {
                return Err(unsupported(&format!(
                    "incomplete reason `{}`",
                    other.unwrap_or("none")
                )));
            }
        },
        // Any other status is not an end: without `Finished`, `assemble` says `Incomplete`.
        _ => None,
    };
    events.extend(finish.map(StreamEvent::Finished));
    Ok(events)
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
        let response: Value =
            serde_json::from_slice(&body).map_err(|_| malformed("body is not JSON"))?;
        self.model = response
            .get("model")
            .and_then(Value::as_str)
            .map(String::from);
        let output = response
            .get("output")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("no output array"))?
            .clone();
        let mut events = Vec::new();
        if response["status"] != "failed" {
            for item in &output {
                item_events(item, &self.names, &mut events)?;
            }
        }
        events.extend(terminal_events(&response, output)?);
        Ok(events)
    }

    fn reported_model(&self) -> Option<String> {
        self.model.clone()
    }
}

/// One output item of a stream while it arrives.
struct StreamItem {
    kind: String,
    call_id: String,
    /// Text or arguments received so far.
    received: String,
    /// The item of `response.output_item.done`.
    done: Option<Value>,
}

/// A response asked for with `stream: true`.
struct StreamDecoder {
    parser: SseParser,
    names: ToolNames,
    items: BTreeMap<u64, StreamItem>,
    model: Option<String>,
    done: bool,
}

impl StreamDecoder {
    fn open_item(&mut self, data: &Value, kind: &str) -> Result<&mut StreamItem, ModelError> {
        let index = data["output_index"]
            .as_u64()
            .ok_or_else(|| malformed("event without an output_index"))?;
        self.items
            .get_mut(&index)
            .filter(|item| item.done.is_none() && item.kind == kind)
            .ok_or_else(|| {
                malformed(&format!(
                    "event for an output item that is not an open {kind}"
                ))
            })
    }

    fn event(&mut self, data: &Value, events: &mut Vec<StreamEvent>) -> Result<(), ModelError> {
        let kind = data.get("type").and_then(Value::as_str).unwrap_or("");
        if self.done {
            return Err(malformed("event after the end of the response"));
        }
        match kind {
            "response.created" | "response.in_progress" | "response.queued" => {
                if let Some(model) = data["response"]["model"].as_str() {
                    self.model = Some(model.to_string());
                }
            }
            "response.output_item.added" => self.item_added(data, events)?,
            "response.content_part.added" => match data["part"]["type"].as_str() {
                Some("output_text") => {}
                Some("refusal") => return Err(ModelError::ContentFiltered),
                other => {
                    return Err(unsupported(&format!(
                        "content part `{}`",
                        other.unwrap_or("without a type")
                    )));
                }
            },
            "response.output_text.delta" => {
                let delta = data["delta"].as_str().unwrap_or("");
                self.open_item(data, "message")?.received.push_str(delta);
                if !delta.is_empty() {
                    events.push(StreamEvent::TextDelta(delta.to_string()));
                }
            }
            "response.refusal.delta" => return Err(ModelError::ContentFiltered),
            "response.function_call_arguments.delta" => {
                let delta = data["delta"].as_str().unwrap_or("");
                let item = self.open_item(data, "function_call")?;
                item.received.push_str(delta);
                if !delta.is_empty() {
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: item.call_id.clone(),
                        json_fragment: delta.to_string(),
                    });
                }
            }
            "response.output_item.done" => self.item_done(data, events)?,
            "response.completed" | "response.incomplete" | "response.failed" => {
                self.done = true;
                let response = &data["response"];
                if let Some(model) = response["model"].as_str() {
                    self.model = Some(model.to_string());
                }
                if response["status"] == "failed" {
                    return Err(failure(&response["error"]));
                }
                if self.items.values().any(|item| item.done.is_none()) {
                    return Err(malformed(
                        "the response ended with an output item still open",
                    ));
                }
                let output: Vec<Value> = if self.items.is_empty() {
                    // No item events: the final response is all there is.
                    let output = response["output"].as_array().cloned().unwrap_or_default();
                    for item in &output {
                        item_events(item, &self.names, events)?;
                    }
                    output
                } else {
                    self.items
                        .values()
                        .filter_map(|item| item.done.clone())
                        .collect()
                };
                events.extend(terminal_events(response, output)?);
            }
            "error" => return Err(failure(data)),
            // Done events of parts, text and arguments (the item's done event carries them),
            // reasoning summaries, annotations, and event types added later: skipped.
            _ => {}
        }
        Ok(())
    }

    fn item_added(
        &mut self,
        data: &Value,
        events: &mut Vec<StreamEvent>,
    ) -> Result<(), ModelError> {
        let index = data["output_index"]
            .as_u64()
            .ok_or_else(|| malformed("event without an output_index"))?;
        if self.items.contains_key(&index) {
            return Err(malformed("an output item added twice"));
        }
        let item = &data["item"];
        let kind = item["type"].as_str().unwrap_or("").to_string();
        let mut call_id = String::new();
        let mut received = String::new();
        match kind.as_str() {
            "message" | "reasoning" => {}
            "function_call" => {
                let (Some(id), Some(name)) = (item["call_id"].as_str(), item["name"].as_str())
                else {
                    return Err(malformed("function_call without a call_id and a name"));
                };
                call_id = id.to_string();
                events.push(StreamEvent::ToolCallStart {
                    call_id: call_id.clone(),
                    name: self.names.from_wire(name),
                });
                received = item["arguments"].as_str().unwrap_or("").to_string();
                if !received.is_empty() {
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: call_id.clone(),
                        json_fragment: received.clone(),
                    });
                }
            }
            other => {
                return Err(unsupported(&format!(
                    "output item `{}`",
                    if other.is_empty() {
                        "without a type"
                    } else {
                        other
                    }
                )));
            }
        }
        self.items.insert(
            index,
            StreamItem {
                kind,
                call_id,
                received,
                done: None,
            },
        );
        Ok(())
    }

    /// The finished item is authoritative: what it has beyond the deltas is emitted now, and it
    /// is the one kept for the next turn.
    fn item_done(&mut self, data: &Value, events: &mut Vec<StreamEvent>) -> Result<(), ModelError> {
        let item = data["item"].clone();
        let kind = item["type"].as_str().unwrap_or("").to_string();
        let open = self.open_item(data, &kind)?;
        let full = match kind.as_str() {
            "message" => {
                if item["content"]
                    .as_array()
                    .is_some_and(|parts| parts.iter().any(|part| part["type"] == "refusal"))
                {
                    return Err(ModelError::ContentFiltered);
                }
                message_text(&item)
            }
            "function_call" => item["arguments"].as_str().unwrap_or("").to_string(),
            _ => String::new(),
        };
        let rest = full
            .strip_prefix(open.received.as_str())
            .ok_or_else(|| malformed("the finished item contradicts its deltas"))?
            .to_string();
        let call_id = open.call_id.clone();
        let nothing_received = open.received.is_empty();
        open.done = Some(item);
        match kind.as_str() {
            "message" if !rest.is_empty() => events.push(StreamEvent::TextDelta(rest)),
            "function_call" => {
                if !rest.is_empty() || nothing_received {
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: call_id.clone(),
                        json_fragment: if rest.is_empty() {
                            "{}".to_string()
                        } else {
                            rest
                        },
                    });
                }
                events.push(StreamEvent::ToolCallEnd { call_id });
            }
            _ => {}
        }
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
        // Without a terminal event there is no `Finished`: `assemble` reports `Incomplete`.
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
            system: vec!["Be brief.".into()],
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

    fn decode(wire: &WireRequest, body: &[u8]) -> Result<Vec<StreamEvent>, ModelError> {
        let mut decoder = OpenAiResponses.decoder(wire);
        let mut events = decoder.feed(body)?;
        events.extend(decoder.finish()?);
        Ok(events)
    }

    fn stream_of(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect()
    }

    fn streaming(tools: &[&str]) -> WireRequest {
        OpenAiResponses
            .build_request(
                "m",
                &request(vec![Message::User("x".into())], tools),
                &AdapterOptions::default(),
            )
            .expect("request")
    }

    #[test]
    fn requests_are_stateless_with_non_strict_tools() {
        let wire = streaming(&["fake.read"]);
        assert_eq!(wire.path, "/responses");
        assert_eq!(wire.body["store"], false);
        assert_eq!(wire.body["instructions"], "Be brief.");
        assert_eq!(wire.body["input"], "x", "a lone user text is a string");
        assert_eq!(
            wire.body["tools"][0],
            json!({"type": "function", "name": "fake_read", "description": "",
                   "parameters": {"type": "object"}, "strict": false})
        );
        assert_eq!(wire.body["max_output_tokens"], 100);
    }

    #[test]
    fn structured_output_goes_in_the_text_format() {
        let mut structured = request(vec![Message::User("x".into())], &[]);
        structured.output = OutputSpec::JsonSchema {
            name: "city".into(),
            schema: json!({"type": "object"}),
            strict: true,
        };
        let wire = OpenAiResponses
            .build_request("m", &structured, &AdapterOptions::default())
            .expect("request");
        assert_eq!(
            wire.body["text"],
            json!({"format": {"type": "json_schema", "name": "city",
                              "schema": {"type": "object"}, "strict": true}})
        );
    }

    #[test]
    fn output_items_go_back_unchanged_and_checked() {
        let names = ToolNames::new(["fake.read"]).expect("names");
        let output = vec![
            json!({"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "enc"}),
            json!({"type": "function_call", "id": "fc_1", "call_id": "c1", "name": "fake_read",
                   "arguments": "{\"path\":\"a\"}", "status": "completed"}),
        ];
        let state = ProviderEnvelope(json!({"family": FAMILY, "output": output}));
        let call = ToolCall {
            call_id: "c1".into(),
            name: "fake.read".into(),
            arguments: "{ \"path\": \"a\" }".into(),
        };
        let sent = assistant_items(
            "",
            std::slice::from_ref(&call),
            std::slice::from_ref(&state),
            &names,
        )
        .expect("unchanged turn");
        assert_eq!(sent, output);
        let changed = ToolCall {
            arguments: "{\"path\":\"b\"}".into(),
            ..call.clone()
        };
        assert!(assistant_items("", &[changed], std::slice::from_ref(&state), &names).is_err());
        assert!(
            assistant_items(
                "added",
                std::slice::from_ref(&call),
                std::slice::from_ref(&state),
                &names
            )
            .is_err()
        );
        let foreign = ProviderEnvelope(json!({"family": "openai-chat", "output": []}));
        assert!(assistant_items("", &[], &[foreign], &names).is_err());

        let built = assistant_items("Reading.", &[call], &[], &names).expect("built");
        assert_eq!(
            built[0],
            json!({"role": "assistant", "content": "Reading."})
        );
        assert_eq!(built[1]["name"], "fake_read");
    }

    #[test]
    fn the_finished_item_completes_what_the_deltas_missed() {
        let wire = streaming(&["t"]);
        let body = stream_of(&[
            json!({"type": "response.output_item.added", "output_index": 0,
                   "item": {"type": "function_call", "id": "fc", "call_id": "c", "name": "t", "arguments": ""}}),
            json!({"type": "response.function_call_arguments.delta", "output_index": 0, "delta": "{\"a\":"}),
            json!({"type": "response.output_item.done", "output_index": 0,
                   "item": {"type": "function_call", "id": "fc", "call_id": "c", "name": "t", "arguments": "{\"a\":1}"}}),
            json!({"type": "response.completed", "response": {"status": "completed", "output": []}}),
        ]);
        let response =
            assemble(&decode(&wire, body.as_bytes()).expect("decoded")).expect("assembled");
        assert_eq!(response.tool_calls[0].arguments, "{\"a\":1}");
        assert_eq!(response.finish, FinishReason::ToolCalls);

        let contradicting = stream_of(&[
            json!({"type": "response.output_item.added", "output_index": 0,
                   "item": {"type": "message", "id": "m", "role": "assistant", "content": []}}),
            json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": "Hello"}),
            json!({"type": "response.output_item.done", "output_index": 0,
                   "item": {"type": "message", "id": "m", "role": "assistant",
                            "content": [{"type": "output_text", "text": "Goodbye"}]}}),
        ]);
        assert!(decode(&wire, contradicting.as_bytes()).is_err());
    }

    #[test]
    fn a_stream_without_a_terminal_event_is_incomplete() {
        let wire = streaming(&[]);
        let body = stream_of(&[
            json!({"type": "response.output_item.added", "output_index": 0,
                   "item": {"type": "message", "id": "m", "role": "assistant", "content": []}}),
            json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": "par"}),
        ]);
        assert_eq!(
            assemble(&decode(&wire, body.as_bytes()).expect("decoded")),
            Err(ModelError::Incomplete)
        );
    }

    #[test]
    fn unknown_events_are_skipped_and_unknown_content_is_unsupported() {
        let wire = streaming(&[]);
        let end = json!({"type": "response.completed", "response": {"status": "completed", "output": []}});
        let skipped = stream_of(&[json!({"type": "response.brand_new_event"}), end.clone()]);
        assert!(assemble(&decode(&wire, skipped.as_bytes()).expect("decoded")).is_ok());
        let new_item = stream_of(&[
            json!({"type": "response.output_item.added", "output_index": 0,
            "item": {"type": "web_search_call", "id": "ws"}}),
            end,
        ]);
        assert!(matches!(
            decode(&wire, new_item.as_bytes()),
            Err(ModelError::Unsupported(_))
        ));
        let refusal = stream_of(&[
            json!({"type": "response.refusal.delta", "output_index": 0, "delta": "No."}),
        ]);
        assert_eq!(
            decode(&wire, refusal.as_bytes()),
            Err(ModelError::ContentFiltered)
        );
    }

    #[test]
    fn failures_map_by_their_documented_code() {
        assert_eq!(
            failure(&json!({"code": "server_error", "message": "m"})),
            ModelError::Overloaded
        );
        assert_eq!(
            failure(&json!({"code": "rate_limit_exceeded", "message": "m"})),
            ModelError::RateLimited {
                retry_after_ms: None
            }
        );
        assert_eq!(
            failure(&json!({"code": "bio_policy", "message": "m"})),
            ModelError::ContentFiltered
        );
        assert!(matches!(
            failure(&json!({"code": "invalid_prompt", "message": "m"})),
            ModelError::InvalidRequest(_)
        ));
        assert!(matches!(
            failure(&json!({"code": null, "message": "m"})),
            ModelError::InvalidRequest(_)
        ));
    }

    #[test]
    fn a_whole_failed_response_is_an_error_not_an_answer() {
        let wire = OpenAiResponses
            .build_request(
                "m",
                &request(vec![Message::User("x".into())], &[]),
                &AdapterOptions {
                    stream: false,
                    ..AdapterOptions::default()
                },
            )
            .expect("request");
        let failed = json!({"model": "m", "status": "failed", "output": [],
            "error": {"code": "server_error", "message": "The model failed to generate a response."}});
        assert_eq!(
            decode(&wire, failed.to_string().as_bytes()),
            Err(ModelError::Overloaded)
        );
    }
}
