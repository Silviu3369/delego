//! Golden tests for the `openai-chat` adapter (M2 T2.4) against every recording in
//! `fixtures/providers/openai-chat/`:
//!
//! - each recorded request is what the adapter builds from the same Delego request, with the
//!   assistant turn of a round trip taken from the adapter's own decoding of the first response
//!   (so the opaque state it sends back is exactly what the provider gave);
//! - each recorded response decodes to the expected events; the streamed ones to the sequences
//!   the M1 scripted double mirrors (`delego-testkit` `scripts::recorded_*`), opaque state
//!   compared by position;
//! - each recorded error maps to its `ModelError`.

use delego_models::adapters::openai_chat::OpenAiChat;
use delego_models::adapters::{AdapterOptions, ProtocolAdapter, WireRequest};
use delego_models::{
    FinishReason, Message, ModelError, ModelRequest, StreamEvent, ToolSpec, Usage, assemble,
};
use delego_testkit::scripts;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/providers/openai-chat")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("{}", path.display()))
}

/// Every recorded scenario directory, across providers.
fn scenarios() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for provider in std::fs::read_dir(root()).expect("fixtures").flatten() {
        for scenario in std::fs::read_dir(provider.path())
            .expect("provider")
            .flatten()
        {
            found.push(scenario.path());
        }
    }
    found.sort();
    found
}

struct Step {
    request: Value,
    status: u16,
    body: Vec<u8>,
}

fn step(dir: &Path, n: u32) -> Option<Step> {
    let request = dir.join(format!("{n}-request.json"));
    if !request.exists() {
        return None;
    }
    let meta = read_json(&dir.join(format!("{n}-response-meta.json")));
    let json = dir.join(format!("{n}-response.json"));
    let sse = dir.join(format!("{n}-response.sse"));
    let body = std::fs::read(if json.exists() { json } else { sse }).expect("response");
    Some(Step {
        request: read_json(&request),
        status: meta["status"].as_u64().expect("status") as u16,
        body,
    })
}

fn options_of(recorded: &Value) -> AdapterOptions {
    AdapterOptions {
        stream: recorded["stream"].as_bool().expect("stream"),
        stream_with_tools: true,
        stream_usage: recorded.get("stream_options").is_some(),
    }
}

/// The Delego request a recorded request stands for. Assistant turns are not read from the
/// recording: they come from decoding the previous response.
fn delego_request(recorded: &Value, previous_turns: &[Message]) -> ModelRequest {
    let mut system = Vec::new();
    let mut messages = Vec::new();
    let mut assistants = previous_turns.iter();
    for message in recorded["messages"].as_array().expect("messages") {
        let text = || message["content"].as_str().expect("content").to_string();
        match message["role"].as_str().expect("role") {
            "system" => system.push(text()),
            "user" => messages.push(Message::User(text())),
            "assistant" => messages.push(assistants.next().expect("decoded turn").clone()),
            "tool" => messages.push(Message::ToolResult {
                call_id: message["tool_call_id"].as_str().expect("id").to_string(),
                content: text(),
            }),
            other => panic!("role {other}"),
        }
    }
    let tools = recorded
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .map(|tool| ToolSpec {
                    name: tool["function"]["name"].as_str().expect("name").to_string(),
                    description: tool["function"]["description"]
                        .as_str()
                        .expect("description")
                        .to_string(),
                    parameters: tool["function"]["parameters"].clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    ModelRequest {
        system,
        messages,
        tools,
        max_output_tokens: recorded["max_tokens"].as_u64().expect("max_tokens") as u32,
    }
}

fn decode(request: &WireRequest, step: &Step) -> Result<Vec<StreamEvent>, ModelError> {
    if !(200..300).contains(&step.status) {
        return Err(OpenAiChat.map_error(step.status, &[], &step.body));
    }
    let mut decoder = OpenAiChat.decoder(request);
    let mut events = Vec::new();
    // Byte by byte for streams, so chunk boundaries never matter.
    if request.stream {
        for byte in &step.body {
            events.extend(decoder.feed(std::slice::from_ref(byte))?);
        }
    } else {
        events.extend(decoder.feed(&step.body)?);
    }
    events.extend(decoder.finish()?);
    assert_eq!(
        decoder.reported_model().as_deref(),
        Some("gemini-3.8-flash")
    );
    Ok(events)
}

/// Opaque state compared by position only.
fn by_position(events: &[StreamEvent]) -> Vec<StreamEvent> {
    events
        .iter()
        .map(|event| match event {
            StreamEvent::OpaqueState(_) => scripts::opaque(),
            other => other.clone(),
        })
        .collect()
}

fn usage(input: u64, output: u64, total: u64) -> StreamEvent {
    StreamEvent::Usage(Usage {
        input_tokens: Some(input),
        output_tokens: Some(output),
        total_tokens: Some(total),
    })
}

fn tool_call(call_id: &str, arguments: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::ToolCallStart {
            call_id: call_id.into(),
            name: "lookup_order".into(),
        },
        StreamEvent::ToolCallArgsDelta {
            call_id: call_id.into(),
            json_fragment: arguments.into(),
        },
        scripts::opaque(),
        StreamEvent::ToolCallEnd {
            call_id: call_id.into(),
        },
    ]
}

/// What each recorded step must decode to.
fn expected(scenario: &str, n: u32, text: &str) -> Result<Vec<StreamEvent>, ModelError> {
    let finished = |reason| StreamEvent::Finished(reason);
    Ok(match (scenario, n) {
        ("stream_text", 1) => scripts::recorded_stream_text(),
        ("stream_tool_call", 1) => scripts::recorded_stream_tool_call(),
        ("text", 1) => vec![
            StreamEvent::TextDelta("pong".into()),
            scripts::opaque(),
            usage(15, 1, 113),
            finished(FinishReason::Stop),
        ],
        ("tool_call", 1) => {
            let mut events = tool_call("call_1882673", r#"{"order_id":"A-1001"}"#);
            events.extend([usage(88, 23, 183), finished(FinishReason::ToolCalls)]);
            events
        }
        ("tool_round_trip", 1) => {
            let mut events = tool_call("call_1495951", r#"{"order_id":"C-3003"}"#);
            events.extend([usage(96, 23, 180), finished(FinishReason::ToolCalls)]);
            events
        }
        ("tool_round_trip", 2) => vec![
            StreamEvent::TextDelta(
                "Order C-3003 has shipped and is estimated to arrive in two days.".into(),
            ),
            scripts::opaque(),
            finished(FinishReason::Stop),
        ],
        // The answer's text is checked below against the requested schema.
        ("structured_output", 1) => vec![
            StreamEvent::TextDelta(text.to_string()),
            scripts::opaque(),
            usage(11, 77, 534),
            finished(FinishReason::Stop),
        ],
        ("invalid_key", 1) => return Err(ModelError::Auth),
        ("error_overloaded_503", 1) => return Err(ModelError::Overloaded),
        other => panic!("no expectation for {other:?}: add one when recording a scenario"),
    })
}

#[test]
fn every_recording_is_built_and_decoded_as_recorded() {
    let scenarios = scenarios();
    assert!(
        scenarios.len() >= 8,
        "recordings missing: {}",
        scenarios.len()
    );
    let mut requests_compared = 0;
    for dir in scenarios {
        let scenario = dir.file_name().expect("name").to_string_lossy().to_string();
        let mut turns: Vec<Message> = Vec::new();
        let mut n = 1;
        while let Some(step) = step(&dir, n) {
            let model = step.request["model"].as_str().expect("model");
            let delego = delego_request(&step.request, &turns);
            let built = OpenAiChat
                .build_request(model, &delego, &options_of(&step.request))
                .unwrap_or_else(|error| panic!("{scenario} {n}: {error:?}"));
            if step.request.get("response_format").is_some() {
                // Structured output is not part of `ModelRequest` yet (T2.7); only the
                // response is checked.
                assert_eq!(scenario, "structured_output");
            } else {
                assert_eq!(built.body, step.request, "{scenario} request {n}");
                requests_compared += 1;
            }

            let decoded = decode(&built, &step);
            let text = decoded
                .as_ref()
                .ok()
                .and_then(|events| assemble(events).ok())
                .map(|response| response.text)
                .unwrap_or_default();
            assert_eq!(
                decoded.as_deref().map(by_position).map_err(Clone::clone),
                expected(&scenario, n, &text),
                "{scenario} response {n}"
            );
            if scenario == "structured_output" {
                let answer: Value = serde_json::from_str(&text).expect("JSON answer");
                for member in ["name", "size", "landmarks", "location"] {
                    assert!(answer.get(member).is_some(), "{member} in {answer}");
                }
            }
            if let Ok(events) = decoded {
                let response = assemble(&events).expect("assembled");
                turns.push(Message::Assistant {
                    text: response.text,
                    tool_calls: response.tool_calls,
                    opaque: response.opaque,
                });
            }
            n += 1;
        }
        assert!(n > 1, "{scenario}: no steps");
    }
    assert!(
        requests_compared >= 8,
        "requests compared: {requests_compared}"
    );
}

#[test]
fn a_recorded_stream_cut_short_is_incomplete() {
    for dir in scenarios() {
        let mut n = 1;
        while let Some(step) = step(&dir, n) {
            n += 1;
            let recorded = &step.request;
            if !recorded["stream"].as_bool().unwrap_or(false) || step.status != 200 {
                continue;
            }
            let model = recorded["model"].as_str().expect("model");
            // A request with no assistant turns is enough to get a stream decoder.
            let delego = delego_request(
                &serde_json::json!({"messages": [], "max_tokens": 1, "stream": true}),
                &[],
            );
            let built = OpenAiChat
                .build_request(model, &delego, &options_of(recorded))
                .expect("request");
            // Everything before the last event: the finish reason or `[DONE]` never arrives
            // whole.
            let body = String::from_utf8(step.body.clone()).expect("utf-8");
            let cut = body.trim_end().rfind("\n\n").expect("more than one event");
            let mut decoder = OpenAiChat.decoder(&built);
            let mut events = decoder.feed(&step.body[..cut + 1]).expect("feed");
            events.extend(decoder.finish().expect("finish"));
            assert_eq!(
                assemble(&events),
                Err(ModelError::Incomplete),
                "{}",
                dir.display()
            );
        }
    }
}
