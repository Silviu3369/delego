//! The `recorded_*` sequences of `delego-testkit` carry what the recordings in `fixtures/providers`
//! say: the same text deltas, tool calls, number of opaque states and finish reason (M1 T1.6).
//! It reads the recordings only as far as needed for that; decoding them is the M2 adapter's
//! job, and its golden tests must then produce these sequences exactly.

use delego_models::{FinishReason, StreamEvent};
use delego_testkit::scripts;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
struct Shape {
    text: Vec<String>,
    /// (call id, name, arguments)
    calls: Vec<(String, String, String)>,
    opaque: usize,
    finish: Option<String>,
}

fn recorded(scenario: &str) -> Shape {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/providers/openai-chat/gemini")
        .join(scenario)
        .join("1-response.sse");
    let sse = std::fs::read_to_string(&path).expect("recording");
    let mut shape = Shape::default();
    for data in sse.lines().filter_map(|line| line.strip_prefix("data: ")) {
        if data == "[DONE]" {
            continue;
        }
        let chunk: Value = serde_json::from_str(data).expect("chunk");
        let choice = &chunk["choices"][0];
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str() {
            shape.text.push(text.to_string());
        }
        if delta.get("extra_content").is_some() {
            shape.opaque += 1;
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            shape.calls.push((
                call["id"].as_str().expect("id").to_string(),
                call["function"]["name"].as_str().expect("name").to_string(),
                call["function"]["arguments"]
                    .as_str()
                    .expect("arguments")
                    .to_string(),
            ));
            if call.get("extra_content").is_some() {
                shape.opaque += 1;
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            shape.finish = Some(reason.to_string());
        }
    }
    shape
}

fn scripted(events: &[StreamEvent]) -> Shape {
    let mut shape = Shape::default();
    for event in events {
        match event {
            StreamEvent::TextDelta(text) => shape.text.push(text.clone()),
            StreamEvent::ToolCallStart { call_id, name } => {
                shape
                    .calls
                    .push((call_id.clone(), name.clone(), String::new()));
            }
            StreamEvent::ToolCallArgsDelta {
                call_id,
                json_fragment,
            } => {
                let call = shape
                    .calls
                    .iter_mut()
                    .find(|(id, _, _)| id == call_id)
                    .expect("started");
                call.2.push_str(json_fragment);
            }
            StreamEvent::OpaqueState(_) => shape.opaque += 1,
            StreamEvent::Finished(reason) => {
                shape.finish = Some(
                    match reason {
                        FinishReason::Stop => "stop",
                        FinishReason::ToolCalls => "tool_calls",
                        FinishReason::Length => "length",
                        FinishReason::ContentFilter => "content_filter",
                    }
                    .to_string(),
                );
            }
            StreamEvent::ToolCallEnd { .. } | StreamEvent::Usage(_) => {}
        }
    }
    shape
}

#[test]
fn recorded_stream_text_matches_its_recording() {
    assert_eq!(
        scripted(&scripts::recorded_stream_text()),
        recorded("stream_text")
    );
}

#[test]
fn recorded_stream_tool_call_matches_its_recording() {
    assert_eq!(
        scripted(&scripts::recorded_stream_tool_call()),
        recorded("stream_tool_call")
    );
}
