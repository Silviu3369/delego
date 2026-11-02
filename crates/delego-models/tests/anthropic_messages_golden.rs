//! Golden tests for the `anthropic-messages` adapter (M2 T2.5) against the fixtures in
//! `fixtures/providers/anthropic-messages/`. No endpoint has been recorded for this family yet:
//! the fixtures are the official documentation's examples (each scenario's `meta.json` says
//! which pages, and what was added where a page shows only part of a response).
//!
//! - each fixture request is what the adapter builds from the same Delego request, the
//!   assistant turn of a round trip taken from the adapter's own decoding of the previous
//!   response, so the content sent back (thinking blocks included) is exactly what came;
//! - each response decodes to the events written out below, opaque state by position;
//! - each error maps to its `ModelError`.

mod common;

use common::{MESSAGES, Step, delego_request, options_of, scenarios, step};
use delego_models::adapters::anthropic_messages::AnthropicMessages;
use delego_models::adapters::{ProtocolAdapter, WireRequest};
use delego_models::{
    FinishReason, Message, ModelError, ProviderEnvelope, StreamEvent, Usage, assemble,
};
use delego_testkit::scripts;
use serde_json::{Value, json};

fn decode(request: &WireRequest, step: &Step) -> Result<Vec<StreamEvent>, ModelError> {
    if !(200..300).contains(&step.status) {
        return Err(AnthropicMessages.map_error(step.status, &[], &step.body));
    }
    let mut decoder = AnthropicMessages.decoder(request);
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
    let model = request.body["model"].as_str();
    let reported = decoder.reported_model();
    assert!(
        reported.is_none() || reported.as_deref() == model,
        "{reported:?}"
    );
    Ok(events)
}

fn by_position(events: &[StreamEvent]) -> Vec<StreamEvent> {
    events
        .iter()
        .map(|event| match event {
            StreamEvent::OpaqueState(_) => scripts::opaque(),
            other => other.clone(),
        })
        .collect()
}

fn text(text: &str) -> StreamEvent {
    StreamEvent::TextDelta(text.to_string())
}

fn usage(input: u64, output: u64) -> StreamEvent {
    StreamEvent::Usage(Usage {
        input_tokens: Some(input),
        output_tokens: Some(output),
        total_tokens: None,
    })
}

fn tool_call(call_id: &str, fragments: &[&str]) -> Vec<StreamEvent> {
    let mut events = vec![StreamEvent::ToolCallStart {
        call_id: call_id.into(),
        name: "get_weather".into(),
    }];
    for fragment in fragments {
        events.push(StreamEvent::ToolCallArgsDelta {
            call_id: call_id.into(),
            json_fragment: fragment.to_string(),
        });
    }
    events.push(StreamEvent::ToolCallEnd {
        call_id: call_id.into(),
    });
    events
}

fn finished(reason: FinishReason) -> StreamEvent {
    StreamEvent::Finished(reason)
}

fn expected(scenario: &str, n: u32) -> Result<Vec<StreamEvent>, ModelError> {
    Ok(match (scenario, n) {
        ("stream_text", 1) => vec![
            text("Hello"),
            text("!"),
            scripts::opaque(),
            usage(25, 15),
            finished(FinishReason::Stop),
        ],
        ("stream_tool_call", 1) => {
            let mut events: Vec<StreamEvent> = [
                "Okay",
                ",",
                " let",
                "'s",
                " check",
                " the",
                " weather",
                " for",
                " San",
                " Francisco",
                ",",
                " CA",
                ":",
            ]
            .into_iter()
            .map(text)
            .collect();
            events.extend(tool_call(
                "toolu_01T1x1fJ34qAmk2tNTrN7Up6",
                &["{\"location\":", " \"San", " Francisc", "o,", " CA\"}"],
            ));
            events.extend([
                scripts::opaque(),
                usage(472, 89),
                finished(FinishReason::ToolCalls),
            ]);
            events
        }
        // Thinking is not the answer: only the text is.
        ("stream_thinking", 1) => vec![
            text("The greatest common divisor of 1071 and 462 is **21**."),
            scripts::opaque(),
            finished(FinishReason::Stop),
        ],
        ("tool_round_trip", 1) => {
            let mut events = vec![text(
                "I'll check the current weather in San Francisco for you.",
            )];
            events.extend(tool_call(
                "toolu_01A09q90qw90lq917835lq9",
                &[r#"{"location":"San Francisco, CA","unit":"celsius"}"#],
            ));
            events.extend([scripts::opaque(), finished(FinishReason::ToolCalls)]);
            events
        }
        ("tool_round_trip", 2) => vec![
            text("Here's the answer to your question..."),
            scripts::opaque(),
            usage(100, 50),
            finished(FinishReason::Stop),
        ],
        ("thinking_tool_round_trip", 1) => {
            let mut events = tool_call(
                "toolu_01CswdEQBMshySk6Y9DFKrfq",
                &[r#"{"location":"Paris"}"#],
            );
            events.extend([scripts::opaque(), finished(FinishReason::ToolCalls)]);
            events
        }
        ("thinking_tool_round_trip", 2) => vec![
            text("Currently in Paris, the temperature is 88\u{b0}F (31\u{b0}C)"),
            scripts::opaque(),
            finished(FinishReason::Stop),
        ],
        ("error_in_stream", 1) | ("error_overloaded_529", 1) => return Err(ModelError::Overloaded),
        ("structured_output", 1) => vec![
            text(
                "{
  \"name\": \"John Smith\",
  \"email\": \"john@example.com\",
  \"plan_interest\": \"Enterprise\",
  \"demo_requested\": true
}",
            ),
            scripts::opaque(),
            finished(FinishReason::Stop),
        ],
        ("invalid_key", 1) => return Err(ModelError::Auth),
        ("error_not_found_404", 1) => {
            return Err(ModelError::InvalidRequest(
                "HTTP 404: The requested resource could not be found.".to_string(),
            ));
        }
        other => panic!("no expectation for {other:?}: add one with the fixture"),
    })
}

#[test]
fn every_fixture_is_built_and_decoded_as_documented() {
    let scenarios = scenarios(MESSAGES);
    assert!(
        scenarios.len() >= 10,
        "fixtures missing: {}",
        scenarios.len()
    );
    let mut requests_compared = 0;
    for dir in scenarios {
        let scenario = dir.file_name().expect("name").to_string_lossy().to_string();
        let mut turns: Vec<Message> = Vec::new();
        let mut n = 1;
        while let Some(step) = step(&dir, n) {
            let model = step.request["model"].as_str().expect("model");
            let delego = delego_request(MESSAGES, &step.request, &turns);
            let built = AnthropicMessages
                .build_request(model, &delego, &options_of(&step.request))
                .unwrap_or_else(|error| panic!("{scenario} {n}: {error:?}"));
            assert_eq!(built.body, step.request, "{scenario} request {n}");
            requests_compared += 1;

            let decoded = decode(&built, &step);
            assert_eq!(
                decoded.as_deref().map(by_position).map_err(Clone::clone),
                expected(&scenario, n),
                "{scenario} response {n}"
            );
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
        requests_compared >= 12,
        "requests compared: {requests_compared}"
    );
}

/// The streamed thinking block is kept whole: its text joined from the deltas and its
/// signature, in its place before the text block.
#[test]
fn a_streamed_thinking_block_is_kept_whole_for_the_next_turn() {
    let dir = scenarios(MESSAGES)
        .into_iter()
        .find(|dir| dir.ends_with("stream_thinking"))
        .expect("fixture");
    let step = step(&dir, 1).expect("step");
    let delego = delego_request(MESSAGES, &step.request, &[]);
    let model = step.request["model"].as_str().expect("model");
    let built = AnthropicMessages
        .build_request(model, &delego, &options_of(&step.request))
        .expect("request");
    let events = decode(&built, &step).expect("decoded");
    let opaque: Vec<&ProviderEnvelope> = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::OpaqueState(envelope) => Some(envelope),
            _ => None,
        })
        .collect();
    let [ProviderEnvelope(state)] = opaque.as_slice() else {
        panic!("one envelope: {opaque:?}");
    };
    let thinking = "I need to find the GCD of 1071 and 462 using the Euclidean algorithm.\n\n\
        1071 = 2 \u{d7} 462 + 147\n462 = 3 \u{d7} 147 + 21\n147 = 7 \u{d7} 21 + 0\n\
        The remainder is 0, so GCD(1071, 462) = 21.";
    assert_eq!(
        state["content"],
        json!([
            {"type": "thinking", "thinking": thinking,
             "signature": "EqQBCgIYAhIM1gbcDa9GJwZA2b3hGgxBdjrkzLoky3dl1pkiMOYds..."},
            {"type": "text", "text": "The greatest common divisor of 1071 and 462 is **21**."},
        ])
    );
    assert_eq!(state["family"], Value::from("anthropic-messages"));
}

#[test]
fn a_documented_stream_cut_short_is_incomplete() {
    for dir in scenarios(MESSAGES) {
        let Some(step) = step(&dir, 1) else { continue };
        if !step.request["stream"].as_bool().unwrap_or(false) || dir.ends_with("error_in_stream") {
            continue;
        }
        let delego = delego_request(MESSAGES, &step.request, &[]);
        let built = AnthropicMessages
            .build_request("m", &delego, &options_of(&step.request))
            .expect("request");
        // Everything before `message_stop`.
        let body = String::from_utf8(step.body.clone()).expect("utf-8");
        let cut = body.find("event: message_stop").expect("message_stop");
        let mut decoder = AnthropicMessages.decoder(&built);
        let mut events = decoder.feed(&step.body[..cut]).expect("feed");
        events.extend(decoder.finish().expect("finish"));
        assert_eq!(
            assemble(&events),
            Err(ModelError::Incomplete),
            "{}",
            dir.display()
        );
    }
}
