//! The HTTP gateway (M2 T2.4, T2.5) against the loopback fake provider: every fixture of every
//! family replayed over real HTTP, the credential resolved and sent only in its header, and each
//! failure before or during a response mapped to its `ModelError`.

mod common;

use common::{CHAT, MESSAGES, RESPONSES, delego_request, options_of, scenarios, step};
use delego_domain::Locality;
use delego_models::adapters::openai_chat::OpenAiChat;
use delego_models::adapters::{AdapterOptions, adapter_for};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::gateway::{Auth, CredentialRef, Endpoint, HttpGateway};
use delego_models::{Message, ModelError, ModelRequest, assemble};
use delego_testkit::MemoryCredentials;
use serde_json::json;
use std::sync::Arc;

const CREDENTIAL: &str = "delego/provider/fake";
const KEY: &str = "fake-key-for-the-loopback-provider";
const PREFIX: &str = "/v1beta/openai";

fn gateway_for(
    family: &str,
    auth: Auth,
    base_url: String,
    model: &str,
    options: AdapterOptions,
    rules: EgressRules,
) -> HttpGateway {
    let client =
        HttpClient::new(rules, EgressLimits::default(), Arc::new(SystemLookup)).expect("client");
    HttpGateway::new(
        client,
        adapter_for(family).expect("adapter"),
        Endpoint {
            base_url,
            model: model.to_string(),
            auth,
            options,
        },
        Arc::new(MemoryCredentials::new(&[(CREDENTIAL, KEY)])),
    )
}

fn gateway(
    base_url: String,
    model: &str,
    options: AdapterOptions,
    rules: EgressRules,
) -> HttpGateway {
    let auth = Auth::Bearer(CredentialRef::new(CREDENTIAL));
    gateway_for(CHAT, auth, base_url, model, options, rules)
}

fn hello() -> ModelRequest {
    ModelRequest {
        system: Vec::new(),
        messages: vec![Message::User("hello".into())],
        tools: Vec::new(),
        max_output_tokens: 16,
        ..Default::default()
    }
}

/// How each family is reached in its fixtures: the base URL's path, the path the adapter
/// appends, how the key is sent, and the header that carries it.
fn reached(family: &str) -> (&'static str, &'static str, Auth, &'static str, String) {
    let reference = CredentialRef::new(CREDENTIAL);
    match family {
        CHAT => (
            PREFIX,
            "/chat/completions",
            Auth::Bearer(reference),
            "authorization",
            format!("Bearer {KEY}"),
        ),
        MESSAGES => (
            "",
            "/v1/messages",
            Auth::XApiKey(reference),
            "x-api-key",
            KEY.to_string(),
        ),
        RESPONSES => (
            "/v1",
            "/responses",
            Auth::Bearer(reference),
            "authorization",
            format!("Bearer {KEY}"),
        ),
        other => panic!("family {other}"),
    }
}

#[tokio::test]
async fn every_fixture_replays_through_the_gateway_over_http() {
    for family in [CHAT, MESSAGES, RESPONSES] {
        let adapter = adapter_for(family).expect("adapter");
        let (prefix, path, auth, key_header, key_value) = reached(family);
        for dir in scenarios(family) {
            let scenario = dir.file_name().expect("name").to_string_lossy().to_string();
            let mut turns: Vec<Message> = Vec::new();
            let mut n = 1;
            while let Some(recorded) = step(&dir, n) {
                let provider =
                    FakeProvider::start(vec![FakeReply::recorded(&dir, n).expect("reply")])
                        .await
                        .expect("fake provider");
                let model = recorded.request["model"].as_str().expect("model");
                let gateway = gateway_for(
                    family,
                    auth.clone(),
                    provider.base_url(prefix),
                    model,
                    options_of(&recorded.request),
                    EgressRules::loopback(),
                );
                let request = delego_request(family, &recorded.request, &turns);
                let result = gateway.complete(&request).await;

                let received = provider.received();
                assert_eq!(received.len(), 1, "{scenario} {n}");
                let sent = &received[0];
                assert_eq!(sent.method, "POST");
                assert_eq!(sent.path, format!("{prefix}{path}"));
                assert_eq!(sent.header(key_header), Some(key_value.as_str()));
                let other_header = if key_header == "x-api-key" {
                    "authorization"
                } else {
                    "x-api-key"
                };
                assert_eq!(
                    sent.header(other_header),
                    None,
                    "the key goes in one header only"
                );
                if family == MESSAGES {
                    assert_eq!(sent.header("anthropic-version"), Some("2023-06-01"));
                }
                assert_eq!(sent.json(), recorded.request, "{scenario} request {n}");

                // The same events as the adapter decoding the fixture directly.
                let wire = adapter
                    .build_request(model, &request, &options_of(&recorded.request))
                    .expect("wire");
                let direct = if (200..300).contains(&recorded.status) {
                    let mut decoder = adapter.decoder(&wire);
                    decoder.feed(&recorded.body).and_then(|mut events| {
                        events.extend(decoder.finish()?);
                        Ok(events)
                    })
                } else {
                    Err(adapter.map_error(recorded.status, &[], &recorded.body))
                };
                match (&result, &direct) {
                    (Ok(reply), Ok(events)) => {
                        assert_eq!(&reply.events, events, "{scenario} response {n}");
                        assert_eq!(reply.streamed, wire.stream, "{scenario} {n}");
                        if family == CHAT {
                            assert_eq!(reply.reported_model.as_deref(), Some(model));
                        }
                        assert!(reply.reported_model.as_deref().is_none_or(|m| m == model));
                        assert!(reply.connected.ip().is_loopback());
                        assert_eq!(reply.locality, Locality::Local);
                    }
                    (Err(error), Err(expected)) => assert_eq!(error, expected, "{scenario} {n}"),
                    other => panic!("{scenario} {n}: {other:?}"),
                }
                if let Ok(reply) = result {
                    let response = assemble(&reply.events).expect("assembled");
                    turns.push(Message::Assistant {
                        text: response.text,
                        tool_calls: response.tool_calls,
                        opaque: response.opaque,
                    });
                }
                n += 1;
            }
        }
    }
}

#[tokio::test]
async fn a_missing_credential_fails_before_anything_is_sent() {
    let provider = FakeProvider::start(Vec::new())
        .await
        .expect("fake provider");
    let client = HttpClient::new(
        EgressRules::loopback(),
        EgressLimits::default(),
        Arc::new(SystemLookup),
    )
    .expect("client");
    let gateway = HttpGateway::new(
        client,
        Box::new(OpenAiChat),
        Endpoint {
            base_url: provider.base_url(PREFIX),
            model: "m".to_string(),
            auth: Auth::Bearer(CredentialRef::new("delego/provider/absent")),
            options: AdapterOptions::default(),
        },
        Arc::new(MemoryCredentials::new(&[])),
    );
    assert_eq!(gateway.complete(&hello()).await, Err(ModelError::Auth));
    assert!(provider.received().is_empty());
}

#[tokio::test]
async fn no_credential_is_sent_when_none_is_configured() {
    let reply = json!({"choices": [{"index": 0, "finish_reason": "stop",
        "message": {"role": "assistant", "content": "hi"}}], "model": "m"});
    let provider = FakeProvider::start(vec![FakeReply::json(200, &reply)])
        .await
        .expect("fake provider");
    let client = HttpClient::new(
        EgressRules::loopback(),
        EgressLimits::default(),
        Arc::new(SystemLookup),
    )
    .expect("client");
    let gateway = HttpGateway::new(
        client,
        Box::new(OpenAiChat),
        Endpoint {
            base_url: provider.base_url("/v1"),
            model: "m".to_string(),
            auth: Auth::None,
            options: AdapterOptions::default(),
        },
        Arc::new(MemoryCredentials::new(&[(CREDENTIAL, KEY)])),
    );
    let reply = gateway.complete(&hello()).await.expect("reply");
    assert_eq!(assemble(&reply.events).expect("assembled").text, "hi");
    assert_eq!(provider.received()[0].header("authorization"), None);
}

#[tokio::test]
async fn a_streamed_request_answered_whole_is_decoded_whole_and_reported() {
    let reply = json!({"choices": [{"index": 0, "finish_reason": "stop",
        "message": {"role": "assistant", "content": "whole"}}], "model": "m"});
    let provider = FakeProvider::start(vec![FakeReply::json(200, &reply)])
        .await
        .expect("fake provider");
    let gateway = gateway(
        provider.base_url("/v1"),
        "m",
        AdapterOptions::default(),
        EgressRules::loopback(),
    );
    let reply = gateway.complete(&hello()).await.expect("reply");
    assert_eq!(provider.received()[0].json()["stream"], json!(true));
    assert!(!reply.streamed, "the provider ignored `stream`");
    assert_eq!(assemble(&reply.events).expect("assembled").text, "whole");
}

#[tokio::test]
async fn failures_before_a_response_are_unreachable_or_refused() {
    // A port nothing listens on: the provider just stopped.
    let closed = {
        let provider = FakeProvider::start(Vec::new())
            .await
            .expect("fake provider");
        provider.base_url("/v1")
    };
    let gateway_down = gateway(
        closed,
        "m",
        AdapterOptions::default(),
        EgressRules::loopback(),
    );
    assert!(matches!(
        gateway_down.complete(&hello()).await,
        Err(ModelError::Unreachable(_))
    ));

    // The egress rules allow only remote addresses: loopback is refused before connecting.
    let provider = FakeProvider::start(Vec::new())
        .await
        .expect("fake provider");
    let address = provider.base_url("/v1").replace("http://", "https://");
    let remote_only = gateway(
        address,
        "m",
        AdapterOptions::default(),
        EgressRules::https(&[Locality::Remote]),
    );
    assert!(matches!(
        remote_only.complete(&hello()).await,
        Err(ModelError::Refused(_))
    ));
    assert!(
        provider.received().is_empty(),
        "nothing reached a refused host"
    );
}

#[tokio::test]
async fn provider_errors_keep_their_meaning_over_http() {
    let mut limited = FakeReply::json(429, &json!({"error": {"message": "slow down"}}));
    limited
        .headers
        .push(("retry-after".to_string(), "3".to_string()));
    let provider = FakeProvider::start(vec![
        limited,
        FakeReply::json(500, &json!({"error": {"message": "oops"}})),
    ])
    .await
    .expect("fake provider");
    let gateway = gateway(
        provider.base_url("/v1"),
        "m",
        AdapterOptions::default(),
        EgressRules::loopback(),
    );
    assert_eq!(
        gateway.complete(&hello()).await,
        Err(ModelError::RateLimited {
            retry_after_ms: Some(3000)
        })
    );
    assert_eq!(
        gateway.complete(&hello()).await,
        Err(ModelError::Overloaded)
    );
    // The script ran out: the fake answers 500, which is still a mapped error.
    assert_eq!(
        gateway.complete(&hello()).await,
        Err(ModelError::Overloaded)
    );
}

#[tokio::test]
async fn a_stream_cut_short_over_http_is_incomplete() {
    let chunk = json!({"choices": [{"index": 0, "delta": {"content": "par"}}]});
    let provider = FakeProvider::start(vec![FakeReply::sse(format!("data: {chunk}\n\ndata: {{"))])
        .await
        .expect("fake provider");
    let gateway = gateway(
        provider.base_url("/v1"),
        "m",
        AdapterOptions::default(),
        EgressRules::loopback(),
    );
    let reply = gateway.complete(&hello()).await.expect("events so far");
    assert_eq!(assemble(&reply.events), Err(ModelError::Incomplete));
}

/// `ctl provider models` (M2 follow-up): the list is a `GET` through the same egress rules and
/// credential as a model call, every page read, each id checked; an error status maps like a
/// model call's.
#[tokio::test]
async fn a_providers_models_are_listed_with_get_and_every_page_read() {
    // The documented shapes (sources.md): OpenAI-style `{"object":"list","data":[{"id"}]}`,
    // the Messages list paged with `has_more` and `last_id`.
    let openai_style = json!({"object": "list", "data": [
        {"id": "model-a", "object": "model", "created": 1686935002, "owned_by": "org"},
        {"id": "model-b", "object": "model", "created": 1686935003, "owned_by": "org"}]});
    for family in [CHAT, RESPONSES] {
        let provider = FakeProvider::start(vec![FakeReply::json(200, &openai_style)])
            .await
            .expect("fake provider");
        let gateway = gateway_for(
            family,
            Auth::Bearer(CredentialRef::new(CREDENTIAL)),
            provider.base_url(PREFIX),
            "unused",
            AdapterOptions::default(),
            EgressRules::loopback(),
        );
        assert_eq!(
            gateway.list_models().await.expect("listed"),
            ["model-a", "model-b"],
            "{family}"
        );
        let received = provider.received();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].method, "GET", "{family}");
        assert_eq!(received[0].path, format!("{PREFIX}/models"), "{family}");
        assert_eq!(
            received[0].header("authorization"),
            Some(format!("Bearer {KEY}").as_str())
        );
    }

    let first = json!({"data": [{"type": "model", "id": "model-c", "display_name": "C"}],
                       "has_more": true, "first_id": "model-c", "last_id": "model-c"});
    let second = json!({"data": [{"type": "model", "id": "model-d", "display_name": "D"}],
                        "has_more": false, "first_id": "model-d", "last_id": "model-d"});
    let provider = FakeProvider::start(vec![
        FakeReply::json(200, &first),
        FakeReply::json(200, &second),
    ])
    .await
    .expect("fake provider");
    let gateway = gateway_for(
        MESSAGES,
        Auth::XApiKey(CredentialRef::new(CREDENTIAL)),
        provider.base_url(""),
        "unused",
        AdapterOptions::default(),
        EgressRules::loopback(),
    );
    assert_eq!(
        gateway.list_models().await.expect("listed"),
        ["model-c", "model-d"]
    );
    let received = provider.received();
    assert_eq!(
        received.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        [
            "/v1/models?limit=1000",
            "/v1/models?limit=1000&after_id=model-c"
        ]
    );
    assert_eq!(received[1].header("x-api-key"), Some(KEY));
    assert_eq!(received[1].header("anthropic-version"), Some("2023-06-01"));

    // A refused key is `Auth`, as for a model call; a list of another shape is refused.
    for family in [CHAT, MESSAGES, RESPONSES] {
        let provider = FakeProvider::start(vec![
            FakeReply::json(401, &json!({"error": {"message": "bad key"}})),
            FakeReply::json(200, &json!({"models": ["model-a"]})),
            FakeReply::json(200, &json!({"data": [{"id": ""}]})),
        ])
        .await
        .expect("fake provider");
        let gateway = gateway_for(
            family,
            Auth::Bearer(CredentialRef::new(CREDENTIAL)),
            provider.base_url(PREFIX),
            "unused",
            AdapterOptions::default(),
            EgressRules::loopback(),
        );
        assert_eq!(
            gateway.list_models().await,
            Err(ModelError::Auth),
            "{family}"
        );
        assert!(
            matches!(
                gateway.list_models().await,
                Err(ModelError::InvalidRequest(_))
            ),
            "{family}"
        );
        assert!(
            matches!(
                gateway.list_models().await,
                Err(ModelError::InvalidRequest(_))
            ),
            "{family}"
        );
    }
}

/// M6 T6.9: a responding fake answers each request with what the test's function makes of its
/// body, whatever order the requests arrive in: here, from the route whose marker the body names,
/// and from the default turns when it names none. So several runs at once can share one fake,
/// each getting its own turns.
#[tokio::test]
async fn a_responding_fake_answers_each_request_from_what_its_body_says() {
    let reply = |text: &str| {
        FakeReply::json(
            200,
            &json!({"choices": [{"index": 0, "finish_reason": "stop",
                "message": {"role": "assistant", "content": text}}], "model": "m"}),
        )
    };
    let mut routes = [
        ("north-region", vec![reply("north 1"), reply("north 2")]),
        ("south-region", vec![reply("south 1")]),
    ];
    let mut default = vec![reply("default 1"), reply("default 2")];
    let provider = FakeProvider::start_responding(Box::new(move |body| {
        let text = String::from_utf8_lossy(body);
        let turns = routes
            .iter_mut()
            .find(|(marker, _)| text.contains(marker))
            .map_or(&mut default, |(_, turns)| turns);
        (!turns.is_empty()).then(|| turns.remove(0))
    }))
    .await
    .expect("fake provider");
    let gateway = HttpGateway::new(
        HttpClient::new(
            EgressRules::loopback(),
            EgressLimits::default(),
            Arc::new(SystemLookup),
        )
        .expect("client"),
        Box::new(OpenAiChat),
        Endpoint {
            base_url: provider.base_url("/v1"),
            model: "m".to_string(),
            auth: Auth::None,
            options: AdapterOptions::default(),
        },
        Arc::new(MemoryCredentials::new(&[])),
    );
    let said = |text: &str| ModelRequest {
        messages: vec![Message::User(text.into())],
        ..hello()
    };
    let mut answers = Vec::new();
    for asked in [
        "about the south-region",
        "hello",
        "about the north-region",
        "about the north-region again",
        "hello again",
    ] {
        let answer = gateway.complete(&said(asked)).await.expect("reply");
        answers.push(assemble(&answer.events).expect("assembled").text);
    }
    assert_eq!(
        answers,
        ["south 1", "default 1", "north 1", "north 2", "default 2"]
    );
    // Nothing left to say answers HTTP 500, never another route's turn.
    assert!(gateway.complete(&said("the south-region")).await.is_err());
    assert_eq!(provider.received().len(), 6);
}
