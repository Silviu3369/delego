//! Family-neutral replies for the fake provider (`dev-fakes` only; the contract suite, Q13).
//!
//! A [`Script`] says what the provider answers (text, a tool call, an error of some class, a
//! stream that breaks off); [`render`] writes it in one protocol family's wire format, shaped
//! like that family's fixtures. The contract suite runs the same scripts against every family
//! without naming any.

use crate::adapters::{anthropic_messages, openai_chat, openai_responses};
use crate::fake_provider::FakeReply;
use serde_json::{Value, json};

/// The model id the rendered replies report.
pub const FAKE_MODEL: &str = "fake-model";

#[derive(Clone, Debug, PartialEq)]
pub enum Script {
    /// A plain answer.
    Text(String),
    /// One call of a tool, by its wire name.
    ToolCall {
        call_id: String,
        wire_name: String,
        arguments: Value,
    },
    /// An HTTP error of one class.
    Error(ErrorClass),
    /// The answer starts as a stream and breaks off before its end.
    CutStream(String),
}

/// The provider failures the contract suite expects every family to map the same way
/// (model-gateway.md §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    Auth,
    RateLimited { retry_after_seconds: u64 },
    Overloaded,
    Timeout,
    ContextTooLong,
    InvalidRequest,
}

/// `script` as `family` would answer it, streamed or whole.
pub fn render(family: &str, script: &Script, stream: bool) -> Result<FakeReply, String> {
    if let Script::Error(class) = script {
        return Ok(error_reply(family, *class));
    }
    let reply = match family {
        openai_chat::FAMILY => chat(script, stream),
        anthropic_messages::FAMILY => messages(script, stream),
        openai_responses::FAMILY => responses(script, stream),
        other => return Err(format!("unknown family `{other}`")),
    };
    Ok(reply)
}

fn sse(events: &[Value], named: bool) -> String {
    events
        .iter()
        .map(|event| match (named, event["type"].as_str()) {
            (true, Some(name)) => format!("event: {name}\ndata: {event}\n\n"),
            _ => format!("data: {event}\n\n"),
        })
        .collect()
}

/// Text split in two pieces, so that every stream has more than one delta.
fn halves(text: &str) -> [String; 2] {
    let middle = text
        .char_indices()
        .map(|(index, _)| index)
        .nth(text.chars().count() / 2)
        .unwrap_or(text.len());
    [text[..middle].to_string(), text[middle..].to_string()]
}

/// A stream cut inside its next event: the start of a JSON line and no blank line after it.
fn cut(mut body: String) -> FakeReply {
    body.push_str("data: {\"type\":");
    FakeReply::sse(body)
}

fn chat(script: &Script, stream: bool) -> FakeReply {
    let chunk = |delta: Value, finish: Option<&str>| {
        json!({"object": "chat.completion.chunk", "model": FAKE_MODEL,
               "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
    };
    match script {
        Script::Text(text) if stream => {
            let [first, second] = halves(text);
            let mut body = sse(
                &[
                    chunk(json!({"role": "assistant", "content": first}), None),
                    chunk(json!({"content": second}), None),
                    chunk(json!({}), Some("stop")),
                ],
                false,
            );
            body.push_str("data: [DONE]\n\n");
            FakeReply::sse(body)
        }
        Script::Text(text) => FakeReply::json(
            200,
            &json!({"object": "chat.completion", "model": FAKE_MODEL,
                    "choices": [{"index": 0, "finish_reason": "stop",
                                 "message": {"role": "assistant", "content": text}}],
                    "usage": {"prompt_tokens": 5, "completion_tokens": 3, "total_tokens": 8}}),
        ),
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } if stream => {
            let [first, second] = halves(&arguments.to_string());
            let fragment =
                |text: &str| json!({"tool_calls": [{"index": 0, "function": {"arguments": text}}]});
            let mut body = sse(
                &[
                    chunk(
                        json!({"role": "assistant", "tool_calls": [{"index": 0, "id": call_id, "type": "function",
                               "function": {"name": wire_name, "arguments": ""}}]}),
                        None,
                    ),
                    chunk(fragment(&first), None),
                    chunk(fragment(&second), None),
                    chunk(json!({}), Some("tool_calls")),
                ],
                false,
            );
            body.push_str("data: [DONE]\n\n");
            FakeReply::sse(body)
        }
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } => FakeReply::json(
            200,
            &json!({"object": "chat.completion", "model": FAKE_MODEL,
                    "choices": [{"index": 0, "finish_reason": "tool_calls",
                                 "message": {"role": "assistant", "tool_calls": [{
                                     "id": call_id, "type": "function",
                                     "function": {"name": wire_name, "arguments": arguments.to_string()}}]}}],
                    "usage": {"prompt_tokens": 5, "completion_tokens": 3, "total_tokens": 8}}),
        ),
        Script::CutStream(text) => cut(sse(
            &[chunk(json!({"role": "assistant", "content": text}), None)],
            false,
        )),
        Script::Error(_) => unreachable!("errors are rendered by error_reply"),
    }
}

fn messages(script: &Script, stream: bool) -> FakeReply {
    let start = json!({"type": "message_start", "message": {"id": "msg_fake", "type": "message",
        "role": "assistant", "content": [], "model": FAKE_MODEL, "stop_reason": null,
        "usage": {"input_tokens": 5, "output_tokens": 1}}});
    let end = |reason: &str| {
        [
            json!({"type": "message_delta", "delta": {"stop_reason": reason}, "usage": {"output_tokens": 3}}),
            json!({"type": "message_stop"}),
        ]
    };
    let whole = |content: Value, reason: &str| {
        FakeReply::json(
            200,
            &json!({"id": "msg_fake", "type": "message", "role": "assistant", "model": FAKE_MODEL,
                    "content": content, "stop_reason": reason,
                    "usage": {"input_tokens": 5, "output_tokens": 3}}),
        )
    };
    match script {
        Script::Text(text) if stream => {
            let [first, second] = halves(text);
            let mut events = vec![
                start,
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                json!({"type": "ping"}),
            ];
            for piece in [first, second] {
                events.push(json!({"type": "content_block_delta", "index": 0,
                                   "delta": {"type": "text_delta", "text": piece}}));
            }
            events.push(json!({"type": "content_block_stop", "index": 0}));
            events.extend(end("end_turn"));
            FakeReply::sse(sse(&events, true))
        }
        Script::Text(text) => whole(json!([{"type": "text", "text": text}]), "end_turn"),
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } if stream => {
            let [first, second] = halves(&arguments.to_string());
            let mut events = vec![
                start,
                json!({"type": "content_block_start", "index": 0, "content_block": {
                    "type": "tool_use", "id": call_id, "name": wire_name, "input": {}}}),
            ];
            for piece in [first, second] {
                events.push(json!({"type": "content_block_delta", "index": 0,
                                   "delta": {"type": "input_json_delta", "partial_json": piece}}));
            }
            events.push(json!({"type": "content_block_stop", "index": 0}));
            events.extend(end("tool_use"));
            FakeReply::sse(sse(&events, true))
        }
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } => whole(
            json!([{"type": "tool_use", "id": call_id, "name": wire_name, "input": arguments}]),
            "tool_use",
        ),
        Script::CutStream(text) => cut(sse(
            &[
                start,
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
                json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}),
            ],
            true,
        )),
        Script::Error(_) => unreachable!("errors are rendered by error_reply"),
    }
}

fn responses(script: &Script, stream: bool) -> FakeReply {
    let response = |status: &str, output: Value| {
        json!({"id": "resp_fake", "object": "response", "status": status, "model": FAKE_MODEL,
               "output": output, "store": false,
               "usage": {"input_tokens": 5, "output_tokens": 3, "total_tokens": 8}})
    };
    let created = json!({"type": "response.created", "response": response("in_progress", json!([])), "sequence_number": 0});
    let message = |text: &str| {
        json!({"type": "message", "id": "msg_fake", "status": "completed", "role": "assistant",
               "content": [{"type": "output_text", "text": text, "annotations": []}]})
    };
    let function_call = |call_id: &str, name: &str, arguments: &str| {
        json!({"type": "function_call", "id": "fc_fake", "call_id": call_id, "name": name,
               "arguments": arguments, "status": "completed"})
    };
    match script {
        Script::Text(text) if stream => {
            let [first, second] = halves(text);
            let mut events = vec![
                created,
                json!({"type": "response.output_item.added", "output_index": 0, "item": {
                    "type": "message", "id": "msg_fake", "status": "in_progress", "role": "assistant", "content": []}}),
                json!({"type": "response.content_part.added", "item_id": "msg_fake", "output_index": 0,
                       "content_index": 0, "part": {"type": "output_text", "text": "", "annotations": []}}),
            ];
            for piece in [first, second] {
                events.push(
                    json!({"type": "response.output_text.delta", "item_id": "msg_fake",
                                   "output_index": 0, "content_index": 0, "delta": piece}),
                );
            }
            events.push(json!({"type": "response.output_item.done", "output_index": 0, "item": message(text)}));
            events.push(json!({"type": "response.completed", "response": response("completed", json!([message(text)]))}));
            FakeReply::sse(sse(&events, true))
        }
        Script::Text(text) => FakeReply::json(200, &response("completed", json!([message(text)]))),
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } if stream => {
            let all = arguments.to_string();
            let [first, second] = halves(&all);
            let mut events = vec![
                created,
                json!({"type": "response.output_item.added", "output_index": 0,
                       "item": function_call(call_id, wire_name, "")}),
            ];
            for piece in [first, second] {
                events.push(
                    json!({"type": "response.function_call_arguments.delta", "item_id": "fc_fake",
                                   "output_index": 0, "delta": piece}),
                );
            }
            let done = function_call(call_id, wire_name, &all);
            events.push(
                json!({"type": "response.output_item.done", "output_index": 0, "item": done}),
            );
            events.push(json!({"type": "response.completed", "response": response("completed", json!([done]))}));
            FakeReply::sse(sse(&events, true))
        }
        Script::ToolCall {
            call_id,
            wire_name,
            arguments,
        } => FakeReply::json(
            200,
            &response(
                "completed",
                json!([function_call(call_id, wire_name, &arguments.to_string())]),
            ),
        ),
        Script::CutStream(text) => cut(sse(
            &[
                created,
                json!({"type": "response.output_item.added", "output_index": 0, "item": {
                    "type": "message", "id": "msg_fake", "status": "in_progress", "role": "assistant", "content": []}}),
                json!({"type": "response.output_text.delta", "item_id": "msg_fake", "output_index": 0,
                       "content_index": 0, "delta": text}),
            ],
            true,
        )),
        Script::Error(_) => unreachable!("errors are rendered by error_reply"),
    }
}

/// An HTTP error as each family documents or was recorded sending it.
fn error_reply(family: &str, class: ErrorClass) -> FakeReply {
    let anthropic = family == anthropic_messages::FAMILY;
    let (status, kind, code) = match class {
        ErrorClass::Auth => (401, "authentication_error", Some("invalid_api_key")),
        ErrorClass::RateLimited { .. } => (429, "rate_limit_error", None),
        ErrorClass::Overloaded if anthropic => (529, "overloaded_error", None),
        ErrorClass::Overloaded => (503, "overloaded_error", None),
        ErrorClass::Timeout => (504, "timeout_error", None),
        ErrorClass::ContextTooLong if anthropic => (413, "request_too_large", None),
        ErrorClass::ContextTooLong => (
            400,
            "invalid_request_error",
            Some("context_length_exceeded"),
        ),
        ErrorClass::InvalidRequest => (400, "invalid_request_error", None),
    };
    let body = if anthropic {
        json!({"type": "error", "error": {"type": kind, "message": "scripted error"}})
    } else {
        json!({"error": {"message": "scripted error", "type": kind, "param": null, "code": code}})
    };
    let mut reply = FakeReply::json(status, &body);
    if let ErrorClass::RateLimited {
        retry_after_seconds,
    } = class
    {
        reply
            .headers
            .push(("retry-after".to_string(), retry_after_seconds.to_string()));
    }
    reply
}
