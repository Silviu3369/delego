//! Provider contract suite (quality gate Q13, M2 T2.7): the same scenarios against the fake
//! provider of every protocol family, through the real gateway and adapters over loopback HTTP.
//! Every family must give the same Delego result: text, tool calls, a tool round trip with its
//! provider state, structured output, every error class, failures before a response, cut
//! streams; and an option a family does not support fails before anything is sent, never
//! dropped. Families come from `delego_models::adapters::FAMILIES`: this file names none
//! (ADR-027), and the fake provider writes each family's wire format from a neutral script.

use delego_models::adapters::{AdapterOptions, FAMILIES, ToolNames, adapter_for};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use delego_models::fake_provider::{FakeProvider, FakeReply, ReceivedRequest};
use delego_models::fake_scripts::{ErrorClass, FAKE_MODEL, Script, render};
use delego_models::gateway::{Auth, CredentialRef, Endpoint, HttpGateway, ModelReply};
use delego_models::{
    AssembledResponse, FinishReason, Message, ModelError, ModelRequest, OutputSpec, StreamEvent,
    ToolSpec, assemble,
};
use delego_testkit::MemoryCredentials;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

const CREDENTIAL: &str = "delego/provider/contract";
const KEY: &str = "fake-key-for-the-contract-suite";
const TOOL: &str = "fake.read";

fn gateway(family: &str, base_url: String, stream: bool, rules: EgressRules) -> HttpGateway {
    let client =
        HttpClient::new(rules, EgressLimits::default(), Arc::new(SystemLookup)).expect("client");
    HttpGateway::new(
        client,
        adapter_for(family).expect("adapter"),
        Endpoint {
            base_url,
            model: FAKE_MODEL.to_string(),
            auth: Auth::Bearer(CredentialRef::new(CREDENTIAL)),
            options: AdapterOptions {
                stream,
                ..AdapterOptions::default()
            },
        },
        Arc::new(MemoryCredentials::new(&[(CREDENTIAL, KEY)])),
    )
}

/// One model call of `family` against a fake provider answering `replies` in order.
async fn call(
    family: &str,
    stream: bool,
    request: &ModelRequest,
    replies: Vec<FakeReply>,
) -> (Result<ModelReply, ModelError>, Vec<ReceivedRequest>) {
    let provider = FakeProvider::start(replies).await.expect("fake provider");
    let gateway = gateway(
        family,
        provider.base_url("/v1"),
        stream,
        EgressRules::loopback(),
    );
    let result = gateway.complete(request).await;
    (result, provider.received())
}

fn reply(family: &str, script: &Script, stream: bool) -> FakeReply {
    render(family, script, stream).expect("rendered")
}

fn ask(text: &str) -> ModelRequest {
    ModelRequest {
        system: vec!["You are a test.".to_string()],
        messages: vec![Message::User(text.to_string())],
        tools: vec![ToolSpec {
            name: TOOL.to_string(),
            description: "Read a file.".to_string(),
            parameters: json!({"type": "object", "properties": {"path": {"type": "string"}},
                               "required": ["path"], "additionalProperties": false}),
        }],
        max_output_tokens: 64,
        ..Default::default()
    }
}

fn wire_name(tool: &str) -> String {
    ToolNames::new([tool]).expect("names").to_wire(tool)
}

fn assembled(family: &str, result: &Result<ModelReply, ModelError>) -> AssembledResponse {
    let reply = result
        .as_ref()
        .unwrap_or_else(|error| panic!("{family}: {error:?}"));
    assemble(&reply.events).unwrap_or_else(|error| panic!("{family}: {error:?}"))
}

/// Every string inside a JSON value.
fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => into.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, into)),
        Value::Object(members) => members.values().for_each(|member| strings(member, into)),
        _ => {}
    }
}

/// Whether `needle` appears anywhere inside `haystack`.
fn contains_value(haystack: &Value, needle: &Value) -> bool {
    haystack == needle
        || match haystack {
            Value::Array(items) => items.iter().any(|item| contains_value(item, needle)),
            Value::Object(members) => members
                .values()
                .any(|member| contains_value(member, needle)),
            _ => false,
        }
}

#[tokio::test]
async fn q13_text_comes_back_the_same_from_every_family() {
    for family in FAMILIES {
        for stream in [false, true] {
            let script = Script::Text("pong, from the contract".to_string());
            let (result, received) = call(
                family,
                stream,
                &ask("ping"),
                vec![reply(family, &script, stream)],
            )
            .await;
            let response = assembled(family, &result);
            assert_eq!(
                response.text, "pong, from the contract",
                "{family} stream={stream}"
            );
            assert_eq!(response.finish, FinishReason::Stop, "{family}");
            assert!(response.tool_calls.is_empty(), "{family}");
            let reply = result.expect("reply");
            assert_eq!(reply.streamed, stream, "{family}");
            assert_eq!(
                reply.reported_model.as_deref(),
                Some(FAKE_MODEL),
                "{family}"
            );
            assert_eq!(received.len(), 1, "{family}");
            assert_eq!(
                received[0].header("authorization"),
                Some(format!("Bearer {KEY}").as_str()),
                "{family}"
            );
            let mut sent = Vec::new();
            strings(&received[0].json(), &mut sent);
            assert!(
                sent.iter().any(|text| text == "ping"),
                "{family}: the question was sent"
            );
        }
    }
}

#[tokio::test]
async fn q13_tool_calls_come_back_the_same_from_every_family() {
    let arguments = json!({"path": "q3.txt"});
    for family in FAMILIES {
        for stream in [false, true] {
            let script = Script::ToolCall {
                call_id: "call_contract_1".to_string(),
                wire_name: wire_name(TOOL),
                arguments: arguments.clone(),
            };
            let (result, received) = call(
                family,
                stream,
                &ask("read it"),
                vec![reply(family, &script, stream)],
            )
            .await;
            let response = assembled(family, &result);
            assert_eq!(response.tool_calls.len(), 1, "{family} stream={stream}");
            let call = &response.tool_calls[0];
            assert_eq!(call.call_id, "call_contract_1", "{family}");
            assert_eq!(
                call.name, TOOL,
                "{family}: the wire name maps back to the Delego id"
            );
            let parsed: Value = serde_json::from_str(&call.arguments).expect("JSON arguments");
            assert_eq!(parsed, arguments, "{family} stream={stream}");
            assert_eq!(response.finish, FinishReason::ToolCalls, "{family}");
            let mut sent = Vec::new();
            strings(&received[0].json(), &mut sent);
            assert!(
                sent.contains(&wire_name(TOOL)),
                "{family}: the tool was offered"
            );
            assert!(
                !sent.iter().any(|text| text == TOOL),
                "{family}: ids never go on the wire"
            );
        }
    }
}

#[tokio::test]
async fn q13_a_tool_round_trip_sends_back_the_call_its_state_and_its_result() {
    for family in FAMILIES {
        for stream in [false, true] {
            let first = Script::ToolCall {
                call_id: "call_contract_2".to_string(),
                wire_name: wire_name(TOOL),
                arguments: json!({"path": "q3.txt"}),
            };
            let (result, _) = call(
                family,
                stream,
                &ask("read it"),
                vec![reply(family, &first, stream)],
            )
            .await;
            let response = assembled(family, &result);
            let opaque: Vec<Value> = result
                .expect("reply")
                .events
                .into_iter()
                .filter_map(|event| match event {
                    StreamEvent::OpaqueState(envelope) => Some(envelope.0),
                    _ => None,
                })
                .collect();

            let mut second = ask("read it");
            second.messages.push(Message::Assistant {
                text: response.text,
                tool_calls: response.tool_calls,
                opaque: response.opaque,
            });
            second.messages.push(Message::ToolResult {
                call_id: "call_contract_2".to_string(),
                content: "Q3 revenue: 1.2M".to_string(),
            });
            let answer = Script::Text("Revenue was 1.2M.".to_string());
            let (result, received) = call(
                family,
                stream,
                &second,
                vec![reply(family, &answer, stream)],
            )
            .await;
            assert_eq!(
                assembled(family, &result).text,
                "Revenue was 1.2M.",
                "{family}"
            );
            let mut sent = Vec::new();
            strings(&received[0].json(), &mut sent);
            for expected in ["call_contract_2", "Q3 revenue: 1.2M"] {
                assert!(
                    sent.iter().any(|text| text == expected),
                    "{family}: {expected}"
                );
            }
            let mut kept = Vec::new();
            opaque
                .iter()
                .for_each(|envelope| strings(envelope, &mut kept));
            for text in kept.iter().filter(|text| text.as_str() != family) {
                assert!(
                    sent.contains(text),
                    "{family}: opaque state `{text}` not sent back"
                );
            }
        }
    }
}

#[tokio::test]
async fn q13_structured_output_is_requested_and_returned_by_every_family() {
    let schema = json!({"type": "object", "properties": {"city": {"type": "string"},
                        "size": {"type": "string", "enum": ["small", "large"]}},
                        "required": ["city", "size"], "additionalProperties": false});
    for family in FAMILIES {
        let mut request = ask("Describe a city.");
        request.tools.clear();
        request.output = OutputSpec::JsonSchema {
            name: "city".to_string(),
            schema: schema.clone(),
            strict: true,
        };
        let script = Script::Text(r#"{"city":"Ghent","size":"small"}"#.to_string());
        let (result, received) =
            call(family, false, &request, vec![reply(family, &script, false)]).await;
        let answer: Value = serde_json::from_str(&assembled(family, &result).text).expect("JSON");
        assert_eq!(answer["city"], "Ghent", "{family}");
        assert!(
            contains_value(&received[0].json(), &schema),
            "{family}: the schema was sent"
        );

        let mut bad_name = request.clone();
        bad_name.output = OutputSpec::JsonSchema {
            name: "a name with spaces".to_string(),
            schema: schema.clone(),
            strict: true,
        };
        let (result, received) = call(family, false, &bad_name, Vec::new()).await;
        assert!(
            matches!(result, Err(ModelError::InvalidRequest(_))),
            "{family}: {result:?}"
        );
        assert!(received.is_empty(), "{family}: refused before sending");
    }
}

#[tokio::test]
async fn q13_every_error_class_maps_the_same_way_in_every_family() {
    let classes = [
        (ErrorClass::Auth, ModelError::Auth),
        (
            ErrorClass::RateLimited {
                retry_after_seconds: 3,
            },
            ModelError::RateLimited {
                retry_after_ms: Some(3000),
            },
        ),
        (ErrorClass::Overloaded, ModelError::Overloaded),
        (ErrorClass::Timeout, ModelError::Timeout),
        (ErrorClass::ContextTooLong, ModelError::ContextTooLong),
    ];
    for family in FAMILIES {
        for (class, expected) in &classes {
            let (result, _) = call(
                family,
                false,
                &ask("x"),
                vec![reply(family, &Script::Error(*class), false)],
            )
            .await;
            assert_eq!(result.err().as_ref(), Some(expected), "{family} {class:?}");
        }
        let (result, _) = call(
            family,
            false,
            &ask("x"),
            vec![reply(
                family,
                &Script::Error(ErrorClass::InvalidRequest),
                false,
            )],
        )
        .await;
        assert!(
            matches!(result, Err(ModelError::InvalidRequest(_))),
            "{family}: {result:?}"
        );
    }
}

#[tokio::test]
async fn q13_failures_before_a_response_are_the_same_in_every_family() {
    for family in FAMILIES {
        // Nothing listens: the provider just stopped.
        let closed = {
            let provider = FakeProvider::start(Vec::new())
                .await
                .expect("fake provider");
            provider.base_url("/v1")
        };
        let down = gateway(family, closed, false, EgressRules::loopback());
        assert!(
            matches!(
                down.complete(&ask("x")).await,
                Err(ModelError::Unreachable(_))
            ),
            "{family}"
        );

        // The egress rules allow only remote addresses: loopback is refused before connecting.
        let provider = FakeProvider::start(Vec::new())
            .await
            .expect("fake provider");
        let https = provider.base_url("/v1").replace("http://", "https://");
        let remote_only = gateway(
            family,
            https,
            false,
            EgressRules::https(&[delego_domain::Locality::Remote]),
        );
        assert!(
            matches!(
                remote_only.complete(&ask("x")).await,
                Err(ModelError::Refused(_))
            ),
            "{family}"
        );

        // No credential stored: refused before anything is sent.
        let client = HttpClient::new(
            EgressRules::loopback(),
            EgressLimits::default(),
            Arc::new(SystemLookup),
        )
        .expect("client");
        let no_key = HttpGateway::new(
            client,
            adapter_for(family).expect("adapter"),
            Endpoint {
                base_url: provider.base_url("/v1"),
                model: FAKE_MODEL.to_string(),
                auth: Auth::Bearer(CredentialRef::new("delego/provider/absent")),
                options: AdapterOptions::default(),
            },
            Arc::new(MemoryCredentials::new(&[])),
        );
        assert_eq!(
            no_key.complete(&ask("x")).await,
            Err(ModelError::Auth),
            "{family}"
        );
        assert!(
            provider.received().is_empty(),
            "{family}: nothing reached the provider"
        );
    }
}

#[tokio::test]
async fn q13_a_stream_that_breaks_off_is_incomplete_in_every_family() {
    for family in FAMILIES {
        let script = Script::CutStream("half an ans".to_string());
        let (result, _) = call(family, true, &ask("x"), vec![reply(family, &script, true)]).await;
        let events = result
            .unwrap_or_else(|error| panic!("{family}: {error:?}"))
            .events;
        assert_eq!(assemble(&events), Err(ModelError::Incomplete), "{family}");
    }
}

#[tokio::test]
async fn q13_unsupported_options_fail_explicitly_before_anything_is_sent() {
    for family in FAMILIES {
        let own = format!("{family}.not_an_option");
        let other = FAMILIES
            .iter()
            .find(|candidate| **candidate != family)
            .map(|candidate| format!("{candidate}.temperature"))
            .expect("another family");
        for option in [own, other] {
            let mut request = ask("x");
            request.options = BTreeMap::from([(option.clone(), json!(true))]);
            let (result, received) = call(
                family,
                false,
                &request,
                vec![reply(family, &Script::Text("ignored".to_string()), false)],
            )
            .await;
            assert!(
                matches!(&result, Err(ModelError::Unsupported(reason)) if reason.contains(&option)),
                "{family} {option}: {result:?}"
            );
            assert!(received.is_empty(), "{family}: nothing was sent");
        }
    }
}

/// The tools of the W1 skill (`evidence-report`), as the run offers them.
fn w1_tools() -> Vec<ToolSpec> {
    [
        "workspace.search",
        "source.read",
        "inbox.read",
        "artifact.write",
    ]
    .into_iter()
    .map(|name| ToolSpec {
        name: name.to_string(),
        description: format!("The built-in tool {name}."),
        parameters: json!({"type": "object", "properties": {"x": {"type": "string"}},
                               "additionalProperties": false}),
    })
    .collect()
}

/// Q20 contract check (M2 T2.16): the W1 conversation, the skill's procedure, its four tools, a
/// search and its result, a report written as JSON text and the final answer, is carried the
/// same by every family. The report text comes back byte for byte, whatever quotes, line breaks
/// and non-ASCII characters it holds; tool names come back as the run named them.
#[tokio::test]
async fn q20_the_w1_conversation_is_carried_the_same_by_every_family() {
    let names = ToolNames::new([
        "workspace.search",
        "source.read",
        "inbox.read",
        "artifact.write",
    ])
    .expect("names");
    let report = json!({
        "title": "Q3 \"revenue\" — résumé",
        "question": "How did revenue develop?\nAnd costs?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12%.", "citations": [{"source_id": "src_1", "passage": 1}]}],
        "gaps": []
    })
    .to_string();
    for family in FAMILIES {
        for stream in [false, true] {
            let mut request = ModelRequest {
                system: vec!["# Evidence report\n\nCite every claim.".to_string()],
                messages: vec![Message::User("How did revenue develop in Q3?".to_string())],
                tools: w1_tools(),
                max_output_tokens: 2000,
                ..Default::default()
            };
            let turns = [
                (
                    "call_w1_1",
                    "workspace.search",
                    json!({"query": "revenue third quarter"}),
                    r#"{"passages":[{"source_id":"src_1","passage":1,"text":"Revenue grew 12%."}]}"#,
                ),
                (
                    "call_w1_2",
                    "artifact.write",
                    json!({"path": "reports/q3.json", "media_type": "application/json", "content": report}),
                    r#"{"artifact_id":"art_1","version":1}"#,
                ),
            ];
            for (call_id, tool, arguments, result) in turns {
                let script = Script::ToolCall {
                    call_id: call_id.to_string(),
                    wire_name: names.to_wire(tool),
                    arguments: arguments.clone(),
                };
                let (reply_result, received) = call(
                    family,
                    stream,
                    &request,
                    vec![reply(family, &script, stream)],
                )
                .await;
                let response = assembled(family, &reply_result);
                assert_eq!(response.tool_calls.len(), 1, "{family}");
                let made = &response.tool_calls[0];
                assert_eq!(made.name, tool, "{family}: the run's own tool name");
                let sent_arguments: Value =
                    serde_json::from_str(&made.arguments).expect("arguments are JSON");
                assert_eq!(sent_arguments, arguments, "{family}: arguments unchanged");
                let mut sent = Vec::new();
                strings(&received[0].json(), &mut sent);
                assert!(
                    sent.iter().any(|text| text.contains("# Evidence report")),
                    "{family}: the skill's procedure was sent"
                );
                for tool in [
                    "workspace.search",
                    "source.read",
                    "inbox.read",
                    "artifact.write",
                ] {
                    let wire = names.to_wire(tool);
                    assert!(sent.contains(&wire), "{family}: tool `{wire}` offered");
                }
                request.messages.push(Message::Assistant {
                    text: response.text,
                    tool_calls: response.tool_calls,
                    opaque: response.opaque,
                });
                request.messages.push(Message::ToolResult {
                    call_id: call_id.to_string(),
                    content: result.to_string(),
                });
            }
            let written = request.messages.iter().find_map(|message| match message {
                Message::Assistant { tool_calls, .. } => tool_calls
                    .iter()
                    .find(|call| call.name == "artifact.write")
                    .map(|call| serde_json::from_str::<Value>(&call.arguments).expect("json")),
                _ => None,
            });
            assert_eq!(
                written.as_ref().and_then(|args| args["content"].as_str()),
                Some(report.as_str()),
                "{family}: the report text byte for byte"
            );
            let answer = Script::Text("The report is at reports/q3.json.".to_string());
            let (result, received) = call(
                family,
                stream,
                &request,
                vec![reply(family, &answer, stream)],
            )
            .await;
            assert_eq!(
                assembled(family, &result).text,
                "The report is at reports/q3.json.",
                "{family}"
            );
            let mut sent = Vec::new();
            strings(&received[0].json(), &mut sent);
            for expected in [
                "call_w1_1",
                "call_w1_2",
                r#"{"artifact_id":"art_1","version":1}"#,
            ] {
                assert!(
                    sent.iter().any(|text| text.contains(expected)),
                    "{family}: {expected}"
                );
            }
        }
    }
}
