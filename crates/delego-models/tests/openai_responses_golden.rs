//! Golden tests for the `openai-responses` adapter (M2 T2.6) against the fixtures in
//! `fixtures/providers/openai-responses/`. No endpoint has been recorded for this family yet:
//! the fixtures are the official specification's examples (each scenario's `meta.json` says
//! which, and what was composed where the specification has no whole exchange).
//!
//! - each fixture request is what the adapter builds from the same Delego request, the
//!   assistant turn of a round trip taken from the adapter's own decoding of the previous
//!   response, so the output items sent back (the reasoning item included) are exactly what came;
//! - each response decodes to the events written out below, opaque state by position;
//! - each error maps to its `ModelError`.

mod common;

use common::{RESPONSES, Step, delego_request, options_of, scenarios, step};
use delego_models::adapters::openai_responses::OpenAiResponses;
use delego_models::adapters::{ProtocolAdapter, WireRequest};
use delego_models::{FinishReason, Message, ModelError, StreamEvent, Usage, assemble};
use delego_testkit::scripts;

fn decode(request: &WireRequest, step: &Step) -> Result<Vec<StreamEvent>, ModelError> {
    if !(200..300).contains(&step.status) {
        return Err(OpenAiResponses.map_error(step.status, &[], &step.body));
    }
    let mut decoder = OpenAiResponses.decoder(request);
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
        request.body["model"].as_str()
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

fn usage(input: u64, output: u64, total: u64) -> StreamEvent {
    StreamEvent::Usage(Usage {
        input_tokens: Some(input),
        output_tokens: Some(output),
        total_tokens: Some(total),
    })
}

fn tool_call(call_id: &str, fragments: &[&str]) -> Vec<StreamEvent> {
    let mut events = vec![StreamEvent::ToolCallStart {
        call_id: call_id.into(),
        name: "get_current_weather".into(),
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

const BOSTON: &str = r#"{"location":"Boston, MA","unit":"celsius"}"#;

fn expected(scenario: &str, n: u32) -> Result<Vec<StreamEvent>, ModelError> {
    Ok(match (scenario, n) {
        // The specification's example omits deltas: the finished item supplies the rest.
        ("stream_text", 1) => vec![
            text("Hi"),
            text(" there! How can I assist you today?"),
            scripts::opaque(),
            usage(37, 11, 48),
            finished(FinishReason::Stop),
        ],
        ("tool_call", 1) | ("reasoning_tool_round_trip", 1) => {
            let mut events = tool_call("call_unLAR8MvFNptuiZK6K6HCy5k", &[BOSTON]);
            events.extend([
                scripts::opaque(),
                usage(291, 23, 314),
                finished(FinishReason::ToolCalls),
            ]);
            events
        }
        ("reasoning_tool_round_trip", 2) => vec![
            text("It is 22 degrees Celsius in Boston today."),
            scripts::opaque(),
            usage(340, 12, 352),
            finished(FinishReason::Stop),
        ],
        ("stream_tool_call", 1) => {
            let mut events = tool_call(
                "call_123",
                &["{\"location\":", "\"Boston, MA\",", "\"unit\":\"celsius\"}"],
            );
            events.extend([
                scripts::opaque(),
                usage(291, 23, 314),
                finished(FinishReason::ToolCalls),
            ]);
            events
        }
        ("incomplete_in_stream", 1) => vec![scripts::opaque(), finished(FinishReason::Length)],
        ("failed_in_stream", 1) | ("error_server_500", 1) => return Err(ModelError::Overloaded),
        ("error_in_stream", 1) => {
            return Err(ModelError::InvalidRequest(
                "openai-responses error ERR_SOMETHING: Something went wrong".to_string(),
            ));
        }
        ("invalid_key", 1) => return Err(ModelError::Auth),
        other => panic!("no expectation for {other:?}: add one with the fixture"),
    })
}

#[test]
fn every_fixture_is_built_and_decoded_as_documented() {
    let scenarios = scenarios(RESPONSES);
    assert!(
        scenarios.len() >= 9,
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
            let delego = delego_request(RESPONSES, &step.request, &turns);
            let built = OpenAiResponses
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
        requests_compared >= 10,
        "requests compared: {requests_compared}"
    );
}

#[test]
fn a_documented_stream_cut_short_is_incomplete() {
    for dir in scenarios(RESPONSES) {
        let Some(step) = step(&dir, 1) else { continue };
        let body = String::from_utf8(step.body.clone()).expect("utf-8");
        let Some(cut) = body.find("event: response.completed") else {
            continue;
        };
        let delego = delego_request(RESPONSES, &step.request, &[]);
        let model = step.request["model"].as_str().expect("model");
        let built = OpenAiResponses
            .build_request(model, &delego, &options_of(&step.request))
            .expect("request");
        let mut decoder = OpenAiResponses.decoder(&built);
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
