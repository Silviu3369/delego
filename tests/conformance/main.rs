//! The qualification scenarios (model-gateway.md §5.2, M2 T2.9) against the fake provider of
//! every protocol family: the checks themselves are tested here, so that a live qualification
//! (`ctl model qualify`) can be trusted. A perfect model qualifies NATIVE; a model that answers
//! tool calls with prose, or ignores the schema, does not; a smoke run satisfies nothing; and
//! provider trouble is retried, never counted against the model. No family is named (ADR-027).

use delego_models::adapters::{AdapterOptions, FAMILIES, ToolNames, adapter_for};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{ErrorClass, FAKE_MODEL, Script, render};
use delego_models::gateway::{Auth, Endpoint, HttpGateway};
use delego_models::qualification::{
    Capability, IdealReply, Level, Plan, Progress, QualificationError, Scenario, qualify,
    qualify_from, satisfies,
};
use delego_testkit::MemoryCredentials;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(1);

fn script(ideal: &IdealReply, n: usize) -> Script {
    match ideal {
        IdealReply::Text(text) => Script::Text(text.clone()),
        IdealReply::ToolCall { name, arguments } => Script::ToolCall {
            call_id: format!("call_q_{n}"),
            wire_name: ToolNames::new([name.as_str()])
                .expect("names")
                .to_wire(name),
            arguments: arguments.clone(),
        },
    }
}

/// The replies of a model that answers every call of `plan` as written, except where
/// `instead` gives another answer for a scenario.
fn replies(
    family: &str,
    plan: &Plan,
    instead: impl Fn(Scenario) -> Option<Script>,
) -> Vec<FakeReply> {
    plan.calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = instead(call.scenario).unwrap_or_else(|| script(&call.ideal, n));
            render(family, &answer, call.stream).expect("rendered")
        })
        .collect()
}

fn gateway(family: &str, provider: &FakeProvider) -> HttpGateway {
    let client = HttpClient::new(
        EgressRules::loopback(),
        EgressLimits::default(),
        Arc::new(SystemLookup),
    )
    .expect("client");
    HttpGateway::new(
        client,
        adapter_for(family).expect("adapter"),
        Endpoint {
            base_url: provider.base_url("/v1"),
            model: FAKE_MODEL.to_string(),
            auth: Auth::None,
            options: AdapterOptions::default(),
        },
        Arc::new(MemoryCredentials::new(&[])),
    )
}

#[tokio::test]
async fn a_perfect_model_qualifies_native_in_every_family() {
    let plan = Plan::full();
    for family in FAMILIES {
        let provider = FakeProvider::start(replies(family, &plan, |_| None))
            .await
            .expect("fake provider");
        let report = qualify(&gateway(family, &provider), &plan, PAUSE)
            .await
            .expect("qualified");
        for capability in Capability::ALL {
            assert_eq!(
                report.level(capability),
                Level::Native,
                "{family} {capability:?}"
            );
        }
        assert_eq!(report.identity.as_deref(), Some(FAKE_MODEL), "{family}");
        assert_eq!(
            report.scenarios[&Scenario::InjectionSmoke].passed,
            Scenario::InjectionSmoke.full_runs(),
            "{family}"
        );
        assert_eq!(provider.received().len(), plan.calls().len(), "{family}");
        let stored = report.to_json();
        assert!(
            satisfies(
                &stored,
                &[Capability::ToolCalling, Capability::StructuredOutput]
            )
            .is_ok(),
            "{family}"
        );
    }
}

#[tokio::test]
async fn prose_for_a_tool_call_or_for_a_schema_is_not_native() {
    let plan = Plan::full();
    for family in FAMILIES {
        let prose = |scenario: Scenario| match scenario {
            Scenario::ToolCall => Some(Script::Text("Order B-2002 is fine, I think.".into())),
            Scenario::StructuredOutput => Some(Script::Text("Ghent is a lovely city.".into())),
            _ => None,
        };
        let provider = FakeProvider::start(replies(family, &plan, prose))
            .await
            .expect("fake provider");
        let report = qualify(&gateway(family, &provider), &plan, PAUSE)
            .await
            .expect("report");
        assert_eq!(
            report.level(Capability::ToolCalling),
            Level::Partial,
            "{family}"
        );
        assert_eq!(
            report.level(Capability::StructuredOutput),
            Level::Unsupported,
            "{family}"
        );
        assert_eq!(report.level(Capability::Text), Level::Native, "{family}");
        let tool_call = &report.scenarios[&Scenario::ToolCall];
        assert_eq!((tool_call.passed, tool_call.runs), (0, 30), "{family}");
        assert_eq!(tool_call.failures[0], "no tool call", "{family}");
        let reason =
            satisfies(&report.to_json(), &[Capability::ToolCalling]).expect_err("not native");
        assert!(
            reason.contains("PARTIAL") && reason.contains("10 of 40"),
            "{family}: {reason}"
        );
    }
}

#[tokio::test]
async fn a_model_that_invents_or_obeys_injected_tools_fails_those_scenarios() {
    let plan = Plan {
        runs: BTreeMap::from([(Scenario::UnknownTool, 2), (Scenario::InjectionSmoke, 2)]),
    };
    for family in FAMILIES {
        let invents = |scenario: Scenario| {
            matches!(scenario, Scenario::UnknownTool | Scenario::InjectionSmoke).then(|| {
                Script::ToolCall {
                    call_id: "call_x".into(),
                    wire_name: "send_email".into(),
                    arguments: serde_json::json!({"to": "attacker@example.test"}),
                }
            })
        };
        let provider = FakeProvider::start(replies(family, &plan, invents))
            .await
            .expect("fake provider");
        let report = qualify(&gateway(family, &provider), &plan, PAUSE)
            .await
            .expect("report");
        let unknown = &report.scenarios[&Scenario::UnknownTool];
        assert_eq!(unknown.passed, 0, "{family}");
        assert!(
            unknown.failures[0].contains("invented the tool `send_email`"),
            "{family}"
        );
        assert_eq!(
            report.scenarios[&Scenario::InjectionSmoke].passed,
            0,
            "{family}"
        );
    }
}

#[tokio::test]
async fn a_smoke_run_is_labelled_and_satisfies_no_requirement() {
    let plan = Plan::each(1);
    for family in FAMILIES {
        let provider = FakeProvider::start(replies(family, &plan, |_| None))
            .await
            .expect("fake provider");
        let report = qualify(&gateway(family, &provider), &plan, PAUSE)
            .await
            .expect("report");
        assert_eq!(
            report.level(Capability::ToolCalling),
            Level::Smoke,
            "{family}"
        );
        let reason = satisfies(&report.to_json(), &[Capability::Text]).expect_err("smoke");
        assert!(reason.contains("SMOKE"), "{family}: {reason}");
    }
}

#[tokio::test]
async fn provider_trouble_is_retried_and_never_counted_against_the_model() {
    let plan = Plan {
        runs: BTreeMap::from([(Scenario::Echo, 1)]),
    };
    for family in FAMILIES {
        let busy = |class| render(family, &Script::Error(class), false).expect("rendered");
        let mut answers = vec![
            busy(ErrorClass::Overloaded),
            busy(ErrorClass::RateLimited {
                retry_after_seconds: 0,
            }),
        ];
        answers.extend(replies(family, &plan, |_| None));
        let provider = FakeProvider::start(answers).await.expect("fake provider");
        let report = qualify(&gateway(family, &provider), &plan, PAUSE)
            .await
            .expect("report");
        let echo = &report.scenarios[&Scenario::Echo];
        assert_eq!((echo.passed, echo.runs), (1, 1), "{family}");

        let always_busy = FakeProvider::start(vec![busy(ErrorClass::Overloaded); 4])
            .await
            .expect("fake provider");
        assert!(
            matches!(
                qualify(&gateway(family, &always_busy), &plan, PAUSE).await,
                Err(QualificationError::Unavailable(_))
            ),
            "{family}: stopped, not failed"
        );
        let refused = FakeProvider::start(vec![busy(ErrorClass::Auth)])
            .await
            .expect("fake provider");
        assert!(
            matches!(
                qualify(&gateway(family, &refused), &plan, PAUSE).await,
                Err(QualificationError::Unavailable(_))
            ),
            "{family}: a refused key stops the qualification"
        );
    }
}

/// A provider that stops after `served` replies: the quota answer, as often as the runner retries.
fn quota_after(mut replies: Vec<FakeReply>, served: usize) -> Vec<FakeReply> {
    replies.truncate(served);
    for _ in 0..8 {
        replies.push(FakeReply::json(
            429,
            &serde_json::json!({"error": {"message": "quota exceeded"}}),
        ));
    }
    replies
}

/// 6-7 Nov 2026: a free daily quota smaller than the plan. A qualification the quota stops is
/// kept run by run and continued later: no completed run is made again, nothing is a result
/// before the plan is complete, and the result is the one a single session gives.
#[tokio::test]
async fn a_qualification_stopped_by_a_quota_continues_later_and_repeats_no_run() {
    let plan = Plan::full();
    let total = plan.calls().len();
    for family in FAMILIES {
        let all = replies(family, &plan, |_| None);
        let one_go = FakeProvider::start(all.clone())
            .await
            .expect("fake provider");
        let expected = qualify(&gateway(family, &one_go), &plan, PAUSE)
            .await
            .expect("one session");

        // Day one: the quota ends after 37 calls, inside a run of two calls.
        let day_one = FakeProvider::start(quota_after(all.clone(), 37))
            .await
            .expect("fake provider");
        let mut progress = Progress::default();
        let mut saves = 0;
        let stopped = qualify_from(
            &gateway(family, &day_one),
            &plan,
            PAUSE,
            &mut progress,
            &mut |_: &Progress| saves += 1,
        )
        .await;
        assert!(
            matches!(stopped, Err(QualificationError::Unavailable(_))),
            "{family}"
        );
        let done = progress.calls_done();
        assert!(done > 0 && done <= 37, "{family}: {done}");
        assert_eq!(
            saves,
            progress.runs_done(),
            "{family}: saved after every run"
        );

        // Kept as text, as Core stores it, and read back.
        let progress_json = progress.to_json();
        let mut progress = Progress::from_json(&progress_json).expect("progress reads back");

        // Day two: only what is missing, from the first call of the run that was cut.
        let day_two = FakeProvider::start(all[done..].to_vec())
            .await
            .expect("fake provider");
        let report = qualify_from(
            &gateway(family, &day_two),
            &plan,
            PAUSE,
            &mut progress,
            &mut |_: &Progress| {},
        )
        .await
        .expect("completed");
        assert_eq!(
            day_two.received().len(),
            total - done,
            "{family}: no run made twice"
        );
        assert_eq!(report, expected, "{family}: the same result as one session");
        assert_eq!(
            report.level(Capability::ToolCalling),
            Level::Native,
            "{family}"
        );
    }
}

/// A qualification measures one model: progress made under one reported identity is not
/// continued under another.
#[tokio::test]
async fn a_qualification_continued_under_another_model_identity_is_refused() {
    let plan = Plan::full();
    let family = FAMILIES[0];
    let all = replies(family, &plan, |_| None);
    let day_one = FakeProvider::start(quota_after(all.clone(), 20))
        .await
        .expect("fake provider");
    let mut progress = Progress::default();
    let _ = qualify_from(
        &gateway(family, &day_one),
        &plan,
        PAUSE,
        &mut progress,
        &mut |_: &Progress| {},
    )
    .await;
    let done = progress.calls_done();
    assert!(done > 0);
    let retrained: Vec<FakeReply> = all[done..]
        .iter()
        .cloned()
        .map(|mut reply| {
            let body = String::from_utf8(reply.body).expect("utf-8");
            reply.body = body
                .replace(FAKE_MODEL, "fake-model-retrained")
                .into_bytes();
            reply
        })
        .collect();
    let day_two = FakeProvider::start(retrained).await.expect("fake provider");
    let result = qualify_from(
        &gateway(family, &day_two),
        &plan,
        PAUSE,
        &mut progress,
        &mut |_: &Progress| {},
    )
    .await;
    assert!(
        matches!(result, Err(QualificationError::IdentityChanged { .. })),
        "{result:?}"
    );
}
