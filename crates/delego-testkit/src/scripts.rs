//! Ready-made model replies.
//!
//! Sequences named `recorded_*` mirror a scenario recorded in `fixtures/providers` (M0 T0.10);
//! `crates/delego-models/tests/recorded_shapes.rs` checks them against the recording. In M2 the
//! adapter's golden tests must decode the same recording into the same sequence. Opaque provider
//! state is compared by position only: its content belongs to the provider and the engine never
//! reads it, so these sequences carry a placeholder.
//!
//! The other sequences are hand-written for shapes no recording shows yet; each says so.

use delego_models::{FinishReason, ProviderEnvelope, StreamEvent, Usage};
use serde_json::json;

fn start(call_id: &str, name: &str) -> StreamEvent {
    StreamEvent::ToolCallStart {
        call_id: call_id.to_string(),
        name: name.to_string(),
    }
}

fn args(call_id: &str, fragment: &str) -> StreamEvent {
    StreamEvent::ToolCallArgsDelta {
        call_id: call_id.to_string(),
        json_fragment: fragment.to_string(),
    }
}

fn end(call_id: &str) -> StreamEvent {
    StreamEvent::ToolCallEnd {
        call_id: call_id.to_string(),
    }
}

/// Placeholder for provider state that must be echoed back unchanged.
pub fn opaque() -> StreamEvent {
    StreamEvent::OpaqueState(ProviderEnvelope(
        json!({ "placeholder": "opaque provider state" }),
    ))
}

/// A plain answer ("I'm done" when the run has nothing left to do).
pub fn text(text: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::TextDelta(text.to_string()),
        StreamEvent::Finished(FinishReason::Stop),
    ]
}

/// One tool call, arguments whole.
pub fn tool_call(call_id: &str, name: &str, arguments: &str) -> Vec<StreamEvent> {
    vec![
        start(call_id, name),
        args(call_id, arguments),
        end(call_id),
        StreamEvent::Finished(FinishReason::ToolCalls),
    ]
}

/// Recorded scenario `stream_text`: two text deltas, then opaque state on the chunk with the
/// finish reason `stop`.
pub fn recorded_stream_text() -> Vec<StreamEvent> {
    vec![
        StreamEvent::TextDelta("One, two, three, four".to_string()),
        StreamEvent::TextDelta(", five.".to_string()),
        opaque(),
        StreamEvent::Finished(FinishReason::Stop),
    ]
}

/// Recorded scenario `stream_tool_call`: the whole call in one chunk with its opaque state, and
/// the finish reason `stop`, not `tool_calls`.
pub fn recorded_stream_tool_call() -> Vec<StreamEvent> {
    vec![
        start("call_1601133", "lookup_order"),
        args("call_1601133", r#"{"order_id":"B-2002"}"#),
        opaque(),
        end("call_1601133"),
        StreamEvent::Finished(FinishReason::Stop),
    ]
}

/// Hand-written: arguments split mid-token across fragments, as streaming protocols allow.
pub fn fragmented_tool_call() -> Vec<StreamEvent> {
    vec![
        start("call_f", "fake.write_idempotent"),
        args("call_f", r#"{"to":"ops@exam"#),
        args("call_f", r#"ple.test","bo"#),
        args("call_f", r#"dy":"hi"}"#),
        end("call_f"),
        StreamEvent::Finished(FinishReason::ToolCalls),
    ]
}

/// Hand-written: text, then two tool calls whose fragments interleave.
pub fn text_and_tool_calls_interleaved() -> Vec<StreamEvent> {
    vec![
        StreamEvent::TextDelta("Checking both. ".to_string()),
        start("call_a", "fake.read"),
        start("call_b", "fake.read"),
        args("call_a", r#"{"path":"#),
        args("call_b", r#"{"path":"b.txt"}"#),
        args("call_a", r#""a.txt"}"#),
        end("call_a"),
        end("call_b"),
        StreamEvent::Finished(FinishReason::ToolCalls),
    ]
}

/// Hand-written: usage reported at the end of the stream.
pub fn usage_at_end() -> Vec<StreamEvent> {
    vec![
        StreamEvent::TextDelta("Done.".to_string()),
        StreamEvent::Usage(Usage {
            input_tokens: Some(15),
            output_tokens: Some(2),
            total_tokens: Some(17),
        }),
        StreamEvent::Finished(FinishReason::Stop),
    ]
}

/// Hand-written: the stream stops without a terminal event.
pub fn no_terminal_event() -> Vec<StreamEvent> {
    vec![StreamEvent::TextDelta("Half an ans".to_string())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_models::{ModelError, assemble};

    #[test]
    fn every_sequence_assembles_as_documented() {
        for (name, events) in [
            ("text", text("ok")),
            ("tool_call", tool_call("c", "fake.read", "{}")),
            ("recorded_stream_text", recorded_stream_text()),
            ("recorded_stream_tool_call", recorded_stream_tool_call()),
            ("fragmented_tool_call", fragmented_tool_call()),
            ("interleaved", text_and_tool_calls_interleaved()),
            ("usage_at_end", usage_at_end()),
        ] {
            assert!(assemble(&events).is_ok(), "{name}");
        }
        assert_eq!(assemble(&no_terminal_event()), Err(ModelError::Incomplete));
    }

    #[test]
    fn fragments_assemble_into_valid_json() {
        let fragmented = assemble(&fragmented_tool_call()).expect("complete");
        let value: serde_json::Value =
            serde_json::from_str(&fragmented.tool_calls[0].arguments).expect("json");
        assert_eq!(value, json!({"to": "ops@example.test", "body": "hi"}));

        let interleaved = assemble(&text_and_tool_calls_interleaved()).expect("complete");
        let paths: Vec<&str> = interleaved
            .tool_calls
            .iter()
            .map(|call| call.arguments.as_str())
            .collect();
        assert_eq!(paths, [r#"{"path":"a.txt"}"#, r#"{"path":"b.txt"}"#]);
        assert_eq!(interleaved.text, "Checking both. ");
    }
}
