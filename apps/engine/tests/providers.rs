//! Providers through `ctl` (M2 T2.8), with real processes: Core, its worker and `ctl`, and a fake
//! provider on loopback in this process. A provider is added, tested with one call, its model
//! enabled, and a run pinned to it; a run whose pinned provider is disabled waits with
//! PROVIDER_UNAVAILABLE and never switches to another provider; a model is assigned only if its
//! qualification satisfies what the run requires (gate Q18); and a model call is egress, decided
//! by the workspace data policy on the address actually connected to (gate Q19). Development
//! build only
//! (`dev-approvals`, `dev-fakes`). No protocol family is named here (ADR-027): the first one this
//! build has is used, and the fake provider writes its wire format.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply, ReceivedRequest};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan, Scenario};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, mpsc};

/// A fake provider kept running on its own thread for the rest of the test process.
fn fake_provider(replies: Vec<FakeReply>) -> Arc<FakeProvider> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let provider = Arc::new(
            runtime
                .block_on(FakeProvider::start(replies))
                .expect("start"),
        );
        sender.send(provider).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("provider")
}

fn family() -> &'static str {
    FAMILIES[0]
}

/// Replies streamed, as the gateway asks by default.
fn replies(scripts: &[Script]) -> Vec<FakeReply> {
    scripts
        .iter()
        .map(|script| render(family(), script, true).expect("rendered"))
        .collect()
}

fn tool_call(tool: &str, arguments: Value) -> Script {
    Script::ToolCall {
        call_id: format!("call-{tool}"),
        wire_name: ToolNames::new([tool]).expect("names").to_wire(tool),
        arguments,
    }
}

fn add(dir: &Path, id: &str, provider: &FakeProvider) {
    let base_url = provider.base_url("/v1");
    let (code, lines, stderr) = ctl(
        dir,
        &[
            "provider",
            "add",
            id,
            "--protocol",
            family(),
            "--base-url",
            &base_url,
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "provider.added");
    let (code, lines, stderr) = ctl(dir, &["model", "enable", id, FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["profile_version"], 1);
}

fn task(provider: &str, tools: &[&str], acceptance: Value) -> Value {
    json!({
        "goal": "Read the Q3 report",
        "acceptance": acceptance,
        "config": {
            "system": ["You are a careful assistant."],
            "tools": tools,
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model": {"provider": provider, "model": FAKE_MODEL}
        }
    })
}

fn pinned_config(dir: &Path, run: &str) -> Value {
    let database =
        Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database");
    let text: String = database
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            [run],
            |r| r.get(0),
        )
        .expect("run");
    serde_json::from_str(&text).expect("json")
}

fn sent_strings(request: &ReceivedRequest) -> String {
    request.json().to_string()
}

#[test]
fn a_provider_is_added_tested_enabled_and_pinned_by_a_run_through_ctl() {
    let dir = fresh_dir("engine-providers", "pinned");
    let provider = fake_provider(replies(&[
        Script::Text("pong".to_string()),
        tool_call("fake.read", json!({"path": "q3.txt"})),
        Script::Text("Done: read.".to_string()),
    ]));
    let _core = Core::start(&dir);

    let base_url = provider.base_url("/v1");
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family(),
            "--base-url",
            &base_url,
            "--auth",
            "none",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");

    // One echo call, before the model is enabled.
    let (code, lines, stderr) = ctl(&dir, &["provider", "test", "fake", FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let tested = &lines[0]["body"];
    assert_eq!(tested["ok"], true, "{tested}");
    assert_eq!(tested["answer"], "pong");
    assert_eq!(tested["reported_model"], FAKE_MODEL);
    assert_eq!(tested["locality"], "LOCAL");

    // A task naming a model that is not enabled is refused.
    let file = dir.join("not-enabled.json");
    std::fs::write(&file, task("fake", &["fake.read"], json!({})).to_string()).expect("file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(
        (code, lines[0]["body"]["code"].clone()),
        (Some(1), json!("not_found"))
    );

    let (code, lines, stderr) = ctl(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let (code, lines, _) = ctl(&dir, &["provider", "list"]);
    assert_eq!(code, Some(0));
    let listing = &lines[0]["body"];
    assert_eq!(listing["providers"][0]["provider_id"], "fake");
    assert_eq!(listing["providers"][0]["models"][0]["model_id"], FAKE_MODEL);
    assert!(
        listing["protocols"]
            .as_array()
            .expect("protocols")
            .contains(&json!(family()))
    );

    let run = submit(
        &dir,
        &task(
            "fake",
            &["fake.read"],
            json!({"required_receipts": ["fake.read"]}),
        ),
    );
    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    let pin = &pinned_config(&dir, &run)["model"];
    assert_eq!(pin["provider"], "fake");
    assert_eq!(pin["model"], FAKE_MODEL);
    assert_eq!(pin["protocol"], family());
    assert_eq!(pin["adapter_version"], "1");
    assert_eq!(pin["profile_version"], 1);

    let received = provider.received();
    assert_eq!(received.len(), 3, "the test call and two model calls");
    assert!(
        sent_strings(&received[2]).contains("q3.txt"),
        "the tool result went back"
    );
}

#[test]
fn a_run_whose_pinned_provider_is_disabled_waits_and_never_switches() {
    let dir = fresh_dir("engine-providers", "disabled");
    let pinned = fake_provider(replies(&[
        tool_call(
            "fake.write_idempotent",
            json!({"to": "ops@example.test", "body": "Q3 report"}),
        ),
        Script::Text("Done: sent.".to_string()),
    ]));
    let other = fake_provider(replies(&[Script::Text(
        "I should never be asked.".to_string(),
    )]));
    let _core = Core::start(&dir);
    add(&dir, "pinned", &pinned);
    add(&dir, "other", &other);

    let run = submit(
        &dir,
        &task(
            "pinned",
            &["fake.write_idempotent"],
            json!({"required_receipts": ["fake.write_idempotent"]}),
        ),
    );
    let waiting = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL");

    let (code, lines, stderr) = ctl(&dir, &["provider", "disable", "pinned"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let (code, lines, _) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0));
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("approval")
        .to_string();
    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");

    // The write is done; the next model call finds its provider disabled.
    let unavailable = wait_for_run(&dir, &run, |body| {
        body["waiting_reason"] == "PROVIDER_UNAVAILABLE"
    });
    assert_eq!(unavailable["status"], "WAITING");
    assert_eq!(pinned.received().len(), 1);
    assert!(
        other.received().is_empty(),
        "never switched to another provider"
    );

    // A new task naming the disabled provider is refused.
    let file = dir.join("disabled.json");
    std::fs::write(&file, task("pinned", &["fake.read"], json!({})).to_string()).expect("file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(
        (code, lines[0]["body"]["code"].clone()),
        (Some(1), json!("conflict"))
    );

    let (code, lines, stderr) = ctl(&dir, &["provider", "enable", "pinned"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["requeued_runs"], json!([run.clone()]));
    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    assert_eq!(pinned.received().len(), 2);
    assert!(other.received().is_empty());
}

/// A model answering every qualification call of `plan` as written, except where `instead`
/// says otherwise.
fn qualification_replies(
    plan: &Plan,
    instead: impl Fn(Scenario) -> Option<Script>,
) -> Vec<FakeReply> {
    plan.calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = instead(call.scenario).unwrap_or_else(|| match &call.ideal {
                IdealReply::Text(text) => Script::Text(text.clone()),
                IdealReply::ToolCall { name, arguments } => Script::ToolCall {
                    call_id: format!("call_q_{n}"),
                    wire_name: ToolNames::new([name.as_str()])
                        .expect("names")
                        .to_wire(name),
                    arguments: arguments.clone(),
                },
            });
            render(family(), &answer, call.stream).expect("rendered")
        })
        .collect()
}

fn requiring(provider: &str, requires: &[&str]) -> Value {
    let mut task = task(
        provider,
        &["fake.read"],
        json!({"required_receipts": ["fake.read"]}),
    );
    task["config"]["requires"] = json!(requires);
    task
}

fn submit_refused(dir: &Path, name: &str, task: &Value) -> Value {
    let file = dir.join(format!("{name}.json"));
    std::fs::write(&file, task.to_string()).expect("file");
    let (code, lines, _) = ctl(dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(code, Some(1), "{lines:?}");
    lines[0]["body"].clone()
}

#[test]
fn q18_an_unqualified_or_failing_model_is_refused_and_a_qualified_one_accepted() {
    let dir = fresh_dir("engine-providers", "q18");
    let plan = Plan::full();
    let mut good_replies = qualification_replies(&plan, |_| None);
    good_replies.extend(replies(&[
        tool_call("fake.read", json!({"path": "q3.txt"})),
        Script::Text("Done: read.".to_string()),
    ]));
    let good = fake_provider(good_replies);
    let weak = fake_provider(qualification_replies(&plan, |scenario| {
        (scenario == Scenario::ToolCall).then(|| Script::Text("It is probably fine.".into()))
    }));
    let _core = Core::start(&dir);
    add(&dir, "good", &good);
    add(&dir, "weak", &weak);

    let refused = submit_refused(&dir, "unqualified", &requiring("good", &["tool_calling"]));
    assert_eq!(refused["code"], "refused");
    let reason = refused["message"].as_str().expect("reason");
    assert!(reason.contains("UNTESTED (not qualified)"), "{reason}");
    assert!(reason.contains("ctl model qualify good"), "{reason}");
    let unknown = submit_refused(&dir, "unknown", &requiring("good", &["telepathy"]));
    assert_eq!(unknown["code"], "invalid_body");

    let (code, lines, stderr) = ctl(&dir, &["model", "qualify", "good", FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let qualified = &lines[0]["body"];
    assert_eq!(qualified["profile_version"], 2);
    assert_eq!(
        qualified["report"]["capabilities"]["tool_calling"]["level"],
        "NATIVE"
    );
    assert_eq!(qualified["report"]["model_identity"], FAKE_MODEL);
    let (code, lines, stderr) = ctl(&dir, &["model", "qualify", "weak", FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(
        lines[0]["body"]["report"]["capabilities"]["tool_calling"]["level"],
        "PARTIAL"
    );

    let failing = submit_refused(&dir, "failing", &requiring("weak", &["tool_calling"]));
    assert_eq!(failing["code"], "refused");
    let reason = failing["message"].as_str().expect("reason");
    assert!(
        reason.contains("PARTIAL") && reason.contains("10 of 40"),
        "{reason}"
    );

    let run = submit(
        &dir,
        &requiring("good", &["tool_calling", "structured_output"]),
    );
    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    assert_eq!(pinned_config(&dir, &run)["model"]["profile_version"], 2);
}

#[test]
fn a_model_answering_under_another_identity_drops_to_untested_and_its_runs_wait() {
    let dir = fresh_dir("engine-providers", "identity");
    let plan = Plan::each(1);
    let mut answers = qualification_replies(&plan, |_| None);
    // After qualification, the endpoint serves another model under the same id.
    for mut reply in replies(&[
        tool_call("fake.read", json!({"path": "q3.txt"})),
        Script::Text("Done: read.".to_string()),
    ]) {
        let body = String::from_utf8(reply.body).expect("utf-8");
        reply.body = body
            .replace(FAKE_MODEL, "fake-model-retrained")
            .into_bytes();
        answers.push(reply);
    }
    let drifting = fake_provider(answers);
    let _core = Core::start(&dir);
    add(&dir, "drift", &drifting);
    let (code, lines, stderr) = ctl(
        &dir,
        &["model", "qualify", "drift", FAKE_MODEL, "--runs", "1"],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["report"]["model_identity"], FAKE_MODEL);

    let run = submit(&dir, &task("drift", &["fake.read"], json!({})));
    let waiting = wait_for_run(&dir, &run, |body| {
        body["waiting_reason"] == "PROVIDER_UNAVAILABLE"
    });
    assert_eq!(waiting["status"], "WAITING");
    let (code, lines, _) = ctl(&dir, &["provider", "list"]);
    assert_eq!(code, Some(0));
    let model = &lines[0]["body"]["providers"][0]["models"][0];
    assert_eq!(
        model["profile_version"], 3,
        "qualified at 2, dropped to untested at 3"
    );
}

/// A documentation address (TEST-NET-3): a remote address nothing will ever answer on. Every
/// refusal below happens before a connection is attempted.
const PUBLIC_ADDRESS_URL: &str = "https://203.0.113.5/v1";

fn add_endpoint(dir: &Path, id: &str, base_url: &str, locality: Option<&str>) {
    let mut args = vec![
        "provider",
        "add",
        id,
        "--protocol",
        family(),
        "--base-url",
        base_url,
        "--auth",
        "none",
    ];
    if let Some(locality) = locality {
        args.extend(["--locality", locality]);
    }
    let (code, lines, stderr) = ctl(dir, &args);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let (code, lines, stderr) = ctl(dir, &["model", "enable", id, FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
}

fn classed(provider: &str, data_class: &str) -> Value {
    let mut task = task(provider, &["fake.read"], json!({}));
    task["config"]["data_class"] = json!(data_class);
    task
}

/// The kinds and payloads of a run's events, through `ctl run watch`.
fn run_events(dir: &Path, run: &str) -> Vec<Value> {
    let (code, lines, _) = ctl(dir, &["run", "watch", run]);
    assert_eq!(code, Some(0));
    lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

fn event_of<'a>(events: &'a [Value], kind: &str) -> Option<&'a Value> {
    events.iter().find(|event| event["kind"] == kind)
}

#[test]
fn q19_a_confidential_run_never_reaches_a_remote_provider() {
    let dir = fresh_dir("engine-providers", "q19-confidential");
    let local = fake_provider(replies(&[Script::Text("Done locally.".to_string())]));
    let _core = Core::start(&dir);
    add_endpoint(&dir, "hosted", PUBLIC_ADDRESS_URL, None);
    add_endpoint(&dir, "declared-remote", PUBLIC_ADDRESS_URL, Some("REMOTE"));
    add(&dir, "local", &local);

    // The endpoint may be anywhere: the client is limited to LOCAL and refuses the remote
    // address before connecting.
    let run = submit(&dir, &classed("hosted", "CONFIDENTIAL"));
    let failed = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(
        failed["detail"]["reason"], "model_error_egress_refused",
        "{failed}"
    );
    let events = run_events(&dir, &run);
    let decided = event_of(&events, "model.egress_allowed").expect("decision recorded");
    assert_eq!(
        decided["payload"]["decision"]["localities"],
        json!(["LOCAL"])
    );
    assert_eq!(decided["payload"]["decision"]["data_class"], "CONFIDENTIAL");

    // The endpoint is declared remote: nothing is left, refused before any operation.
    let run = submit(&dir, &classed("declared-remote", "CONFIDENTIAL"));
    let failed = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(
        failed["detail"]["reason"], "model_egress_refused",
        "{failed}"
    );
    let events = run_events(&dir, &run);
    let refused = event_of(&events, "model.egress_refused").expect("refusal recorded");
    assert_eq!(
        refused["payload"]["decision"]["refused"],
        "NoLocalityAllowed"
    );
    assert!(
        event_of(&events, "operation.proposed").is_none(),
        "no model operation"
    );

    // Secret data goes to no model, not even a local one.
    let run = submit(&dir, &classed("local", "SECRET"));
    let failed = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(failed["detail"]["reason"], "model_egress_refused");
    assert!(local.received().is_empty());

    // Confidential data may go to the provider on this machine.
    let run = submit(&dir, &classed("local", "CONFIDENTIAL"));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(local.received().len(), 1);
}

#[test]
fn q19_a_provider_declared_local_that_is_not_is_treated_as_remote() {
    let dir = fresh_dir("engine-providers", "q19-declared-local");
    let _core = Core::start(&dir);
    add_endpoint(&dir, "claims-local", PUBLIC_ADDRESS_URL, Some("LOCAL"));
    // Internal data may go anywhere, but the declaration narrows the client to LOCAL, and the
    // address is checked, not the declaration.
    let run = submit(&dir, &classed("claims-local", "INTERNAL"));
    let failed = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(
        failed["detail"]["reason"], "model_error_egress_refused",
        "{failed}"
    );
    let events = run_events(&dir, &run);
    assert_eq!(
        event_of(&events, "model.egress_allowed").expect("decision")["payload"]["decision"]["localities"],
        json!(["LOCAL"])
    );
}

/// `ctl task brief` on a task: the exit code and the answer's body.
fn brief(dir: &Path, name: &str, task: &Value) -> (Option<i32>, Value) {
    let file = dir.join(format!("brief-{name}.json"));
    std::fs::write(&file, task.to_string()).expect("task file");
    let (code, lines, stderr) = ctl(dir, &["task", "brief", file.to_str().expect("path")]);
    assert!(!lines.is_empty(), "{stderr}");
    (code, lines[0]["body"].clone())
}

/// T3.6b: a brief says where the context of the run's model calls may go, as the worker
/// decides it before each call (Q19's rules), without sending anything.
#[test]
fn a_brief_shows_where_the_runs_data_may_go_and_sends_nothing() {
    let dir = fresh_dir("engine-providers", "brief");
    let local = fake_provider(replies(&[Script::Text("unused".to_string())]));
    let _core = Core::start(&dir);
    add_endpoint(&dir, "declared-remote", PUBLIC_ADDRESS_URL, Some("REMOTE"));
    add(&dir, "local", &local);

    let (code, body) = brief(&dir, "local", &classed("local", "CONFIDENTIAL"));
    assert_eq!(code, Some(0), "{body}");
    assert_eq!(body["model"]["provider_id"], "local");
    assert_eq!(body["model"]["model_id"], FAKE_MODEL);
    assert_eq!(body["model"]["localities"], json!(["LOCAL"]));
    assert_eq!(body["model"]["refused"], Value::Null);
    assert_eq!(body["data_localities"], json!(["LOCAL"]));

    let (code, body) = brief(&dir, "remote", &classed("declared-remote", "CONFIDENTIAL"));
    assert_eq!(code, Some(0), "{body}");
    assert_eq!(body["model"]["declared_locality"], "REMOTE");
    assert_eq!(body["model"]["localities"], json!([]));
    assert_eq!(body["model"]["refused"], "NoLocalityAllowed");

    let (code, body) = brief(&dir, "secret", &classed("local", "SECRET"));
    assert_eq!(code, Some(0), "{body}");
    assert_eq!(body["model"]["refused"], "SecretData");
    assert_eq!(body["data_localities"], json!([]));

    assert!(local.received().is_empty(), "a brief calls no model");
    let (code, lines, _) = ctl(&dir, &["run", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["runs"], json!([]));
}

#[test]
fn the_data_policy_is_shown_and_changed_through_ctl_and_applies_to_the_next_model_call() {
    let dir = fresh_dir("engine-providers", "data-policy");
    let local = fake_provider(replies(&[Script::Text("Done.".to_string())]));
    let _core = Core::start(&dir);
    add(&dir, "local", &local);
    let show = |dir: &Path| {
        let (code, lines, stderr) = ctl(dir, &["data-policy", "show"]);
        assert_eq!(code, Some(0), "{stderr} {lines:?}");
        lines[0]["body"]["policy"].clone()
    };
    assert_eq!(
        show(&dir),
        json!({"PUBLIC": ["LOCAL", "LAN", "REMOTE"], "INTERNAL": ["LOCAL", "LAN", "REMOTE"],
               "CONFIDENTIAL": ["LOCAL"], "SECRET": []}),
        "the defaults of security.md §9"
    );

    // Internal data allowed nowhere: the next model call is refused before anything is sent.
    let (code, lines, stderr) = ctl(&dir, &["data-policy", "set", "INTERNAL"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["policy"]["INTERNAL"], json!([]));
    let run = submit(&dir, &task("local", &[], json!({})));
    let failed = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(
        failed["detail"]["reason"], "model_egress_refused",
        "{failed}"
    );
    assert!(local.received().is_empty(), "nothing reached the provider");

    // Allowed again on this machine: the next run's call goes through.
    let (code, lines, stderr) = ctl(&dir, &["data-policy", "set", "INTERNAL", "LOCAL"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let run = submit(&dir, &task("local", &[], json!({})));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(local.received().len(), 1);

    // Secret data never goes anywhere; unknown names are refused; nothing changed.
    for args in [
        ["data-policy", "set", "SECRET", "LOCAL"].as_slice(),
        ["data-policy", "set", "TOP", "LOCAL"].as_slice(),
        ["data-policy", "set", "PUBLIC", "MOON"].as_slice(),
    ] {
        let (code, lines, _) = ctl(&dir, args);
        assert_eq!(code, Some(1), "{args:?} must be refused: {lines:?}");
    }
    assert_eq!(show(&dir)["SECRET"], json!([]));
    assert_eq!(show(&dir)["INTERNAL"], json!(["LOCAL"]));

    // Each change is an event in the workspace's stream.
    let database =
        Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database");
    let changes: i64 = database
        .query_row(
            "SELECT COUNT(*) FROM events WHERE kind = 'data_policy.set'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(changes, 2);
}

#[test]
fn a_providers_models_are_listed_through_ctl_and_listing_enables_nothing() {
    let dir = fresh_dir("engine-providers", "models");
    let listing = json!({"object": "list", "data": [{"id": FAKE_MODEL, "object": "model"},
                                                    {"id": "other-model", "object": "model"}]});
    let provider = fake_provider(vec![
        FakeReply::json(200, &listing),
        FakeReply::json(401, &json!({"error": {"message": "bad key"}})),
    ]);
    let _core = Core::start(&dir);
    let base_url = provider.base_url("/v1");
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "provider",
            "add",
            "listed",
            "--protocol",
            family(),
            "--base-url",
            &base_url,
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");

    let (code, lines, stderr) = ctl(&dir, &["provider", "models", "listed"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "provider.model_list");
    assert_eq!(
        lines[0]["body"]["models"],
        json!([FAKE_MODEL, "other-model"])
    );
    assert_eq!(provider.received()[0].method, "GET");
    let (_, lines, _) = ctl(&dir, &["provider", "list"]);
    assert_eq!(
        lines[0]["body"]["providers"][0]["models"],
        json!([]),
        "listing enables nothing"
    );

    // A refused key: exit code 1, the reason shown, nothing else.
    let (code, lines, _) = ctl(&dir, &["provider", "models", "listed"]);
    assert_eq!(code, Some(1), "{lines:?}");
    assert_eq!(lines[0]["body"]["error"], "Auth");
    let (code, _, _) = ctl(&dir, &["provider", "models", "missing"]);
    assert_eq!(code, Some(1));
}

/// 7 Nov 2026: a provider's daily quota smaller than a full qualification. The first
/// `ctl model qualify` stops at the quota and keeps what it completed; the next one continues
/// from the run that was cut, repeats no completed run, and only then is a profile recorded.
#[test]
fn a_full_qualification_stopped_by_a_quota_continues_with_the_next_command() {
    let dir = fresh_dir("engine-providers", "resume");
    let plan = Plan::full();
    let all = qualification_replies(&plan, |_| None);
    // Calls 0..44 answered; the quota answers the next call, as often as it is retried (4).
    // Call 44 opened the third tool round trip, so the second day starts again at call 44.
    let mut replies: Vec<FakeReply> = all[..45].to_vec();
    for _ in 0..4 {
        replies.push(FakeReply::json(
            429,
            &json!({"error": {"message": "quota"}}),
        ));
    }
    replies.extend(all[44..].iter().cloned());
    let provider = fake_provider(replies);
    let _core = Core::start(&dir);
    add(&dir, "quota", &provider);

    let (code, lines, _) = ctl(&dir, &["model", "qualify", "quota", FAKE_MODEL]);
    assert_eq!(code, Some(1), "{lines:?}");
    let message = lines[0]["body"]["message"]
        .as_str()
        .expect("message")
        .to_string();
    assert!(message.contains("paused after 44 of 90 calls"), "{message}");
    let (_, listed, _) = ctl(&dir, &["provider", "list"]);
    let model = &listed[0]["body"]["providers"][0]["models"][0];
    assert_eq!(
        model["profile_version"], 1,
        "nothing recorded before the plan is complete"
    );
    // T3.7: the list says the qualification is paused, how far it got and until when the next
    // command continues it (seven days after it began).
    let paused = &model["paused"];
    assert_eq!(paused["calls_done"], 44, "{model}");
    assert_eq!(paused["calls_planned"], 90);
    let started = paused["started_at_ms"].as_i64().expect("started");
    assert_eq!(
        paused["continue_until_ms"].as_i64(),
        Some(started + 7 * 24 * 60 * 60 * 1000)
    );
    assert_eq!(model["qualification"], Value::Null, "not qualified yet");

    let (code, lines, stderr) = ctl(&dir, &["model", "qualify", "quota", FAKE_MODEL]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let qualified = &lines[0]["body"];
    assert_eq!(qualified["profile_version"], 2);
    assert_eq!(
        qualified["report"]["capabilities"]["tool_calling"]["level"],
        "NATIVE"
    );
    assert_eq!(
        qualified["report"]["capabilities"]["tool_calling"]["runs"],
        40
    );
    assert_eq!(
        provider.received().len(),
        45 + 4 + (90 - 44),
        "no completed run made twice"
    );
    let database =
        Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database");
    let kept: i64 = database
        .query_row("SELECT COUNT(*) FROM qualification_progress", [], |r| {
            r.get(0)
        })
        .expect("count");
    assert_eq!(kept, 0, "the completed qualification ended its progress");

    // The list now shows each capability's level from the recorded profile, and no pause.
    let (_, listed, _) = ctl(&dir, &["provider", "list"]);
    let model = &listed[0]["body"]["providers"][0]["models"][0];
    assert_eq!(model["paused"], Value::Null);
    assert_eq!(model["profile_version"], 2);
    let tool_calling = &model["qualification"]["capabilities"]["tool_calling"];
    assert_eq!(tool_calling["level"], "NATIVE", "{model}");
    assert_eq!(
        (
            tool_calling["passed"].as_u64(),
            tool_calling["runs"].as_u64()
        ),
        (Some(40), Some(40))
    );
    assert!(
        model["qualification"]["model_identity"].is_string(),
        "{model}"
    );
}

/// T3.8: one provider's record, read alone (`provider.get`): what the shell reads before it
/// asks the person for that provider's key. The record names the key, never holds it.
#[test]
fn one_providers_record_is_read_through_ctl() {
    let dir = fresh_dir("engine-providers", "show");
    let _core = Core::start(&dir);
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "provider",
            "add",
            "keyed",
            "--protocol",
            family(),
            "--base-url",
            "https://models.example.test/v1",
            "--auth",
            "bearer",
            "--credential",
            "delego/provider/keyed",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");

    let (code, lines, stderr) = ctl(&dir, &["provider", "show", "keyed"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "provider.state");
    let shown = &lines[0]["body"];
    assert_eq!(shown["provider_id"], "keyed");
    assert_eq!(shown["auth"], "bearer");
    assert_eq!(shown["credential_ref"], "delego/provider/keyed");
    assert_eq!(shown["models"], json!([]));

    let (code, lines, _) = ctl(&dir, &["provider", "show", "nowhere"]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "not_found");
}

/// M5 T5.20: a provider is removed through ctl. It is gone for use and for good, and its key is
/// deleted from Credential Manager. A provider that a run not yet finished uses is not removed.
#[test]
fn a_removed_provider_is_gone_for_good_and_its_key_deleted() {
    let dir = fresh_dir("engine-providers", "removed");
    let pinned = fake_provider(replies(&[tool_call(
        "fake.write_idempotent",
        json!({"to": "ops@example.test", "body": "Q3 report"}),
    )]));
    let _core = Core::start(&dir);
    add(&dir, "pinned", &pinned);

    // A run waits for an approval: the provider it pinned cannot be removed.
    let run = submit(
        &dir,
        &task(
            "pinned",
            &["fake.write_idempotent"],
            json!({"required_receipts": ["fake.write_idempotent"]}),
        ),
    );
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let (code, lines, _) = ctl(&dir, &["provider", "remove", "pinned"]);
    assert_eq!(code, Some(1), "{lines:?}");
    assert_eq!(lines[0]["body"]["code"], "conflict");
    let message = lines[0]["body"]["message"].as_str().unwrap_or("");
    assert!(message.contains(&run), "names the run: {message}");
    let (code, _, stderr) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(0), "{stderr}");
    wait_for_run(&dir, &run, |body| body["status"] == "CANCELLED");
    let (code, lines, stderr) = ctl(&dir, &["provider", "remove", "pinned"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["key_deleted"], false, "it had no key");

    // A provider with a key: the key is deleted from this computer.
    let credential = format!("delego/provider/t520-{}", std::process::id());
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "provider",
            "add",
            "keyed",
            "--protocol",
            family(),
            "--base-url",
            "https://models.example.test/v1",
            "--auth",
            "bearer",
            "--credential",
            &credential,
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let _key = common::TestToken::store(&credential, "fake-key-for-a-test");
    {
        // Core deletes the key: a credential change, so one at a time.
        let _lock = common::credential_lock();
        let (code, lines, stderr) = ctl(&dir, &["provider", "remove", "keyed"]);
        assert_eq!(code, Some(0), "{stderr} {lines:?}");
        assert_eq!(lines[0]["kind"], "provider.removed");
        assert_eq!(lines[0]["body"]["key_deleted"], true, "{lines:?}");
        assert!(
            delego_win::credentials::read_credential(&credential)
                .expect("read")
                .is_none()
        );
    }

    // Gone for use and for good; their ids are never taken again.
    let (_, lines, _) = ctl(&dir, &["provider", "list"]);
    assert_eq!(lines[0]["body"]["providers"], json!([]));
    for args in [
        ["provider", "show", "keyed"].as_slice(),
        ["provider", "enable", "pinned"].as_slice(),
        ["model", "enable", "pinned", FAKE_MODEL].as_slice(),
        ["provider", "remove", "pinned"].as_slice(),
    ] {
        let (code, lines, _) = ctl(&dir, args);
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(lines[0]["body"]["code"], "not_found", "{args:?}");
    }
    let (code, lines, _) = ctl(
        &dir,
        &[
            "provider",
            "add",
            "pinned",
            "--protocol",
            family(),
            "--base-url",
            "https://elsewhere.example.test/v1",
            "--auth",
            "none",
        ],
    );
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "conflict");
    let file = dir.join("removed.json");
    std::fs::write(&file, task("pinned", &[], json!({})).to_string()).expect("file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(code, Some(1), "no task pins a removed provider: {lines:?}");
}

/// M5 T5.5 (external audit F5): a model's context window is configured when it is enabled,
/// shown with the provider, and pinned by a run; a window outside 1,000 to 10,000,000 tokens is
/// refused.
#[test]
fn a_models_context_window_is_configured_shown_and_pinned() {
    let dir = fresh_dir("engine-providers", "window");
    let local = fake_provider(replies(&[Script::Text("Done.".to_string())]));
    let _core = Core::start(&dir);
    add(&dir, "local", &local);
    for wrong in ["999", "10000001"] {
        let (code, lines, _) = ctl(
            &dir,
            &[
                "model",
                "enable",
                "local",
                FAKE_MODEL,
                "--context-window",
                wrong,
            ],
        );
        assert_eq!(code, Some(1), "{wrong}: {lines:?}");
        assert_eq!(lines[0]["body"]["code"], "invalid_body");
    }
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "model",
            "enable",
            "local",
            FAKE_MODEL,
            "--context-window",
            "64000",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let (_, shown, _) = ctl(&dir, &["provider", "show", "local"]);
    assert_eq!(shown[0]["body"]["models"][0]["context_window"], 64000);

    let run = submit(&dir, &task("local", &[], json!({})));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(pinned_config(&dir, &run)["model"]["context_window"], 64000);
}

/// One entry of `key list` (M7 T7.4): the provider or account it is, by kind and id.
fn key_status(dir: &Path, kind: &str, id: &str) -> Value {
    let (code, lines, stderr) = ctl(dir, &["key", "list"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "credential.listing", "{lines:?}");
    let credentials = lines[0]["body"]["credentials"]
        .as_array()
        .expect("credentials")
        .clone();
    credentials
        .into_iter()
        .find(|entry| entry["kind"] == kind && entry["id"] == id)
        .unwrap_or_else(|| panic!("no {kind} {id} in the listing"))
}

/// M7 T7.4 (gate Q15): after a restore no key is stored on this computer. `key list` shows
/// which key or token is missing, a run whose provider has no key waits for it, and entering
/// the key goes on with the run (Silviu, 8 Dec 2026). A disabled provider's runs stay waiting.
#[test]
fn q15_a_run_waits_for_its_providers_key_and_goes_on_once_it_is_entered() {
    let dir = fresh_dir("engine-providers", "key-resume");
    let provider = fake_provider(replies(&[
        tool_call("fake.read", json!({"path": "q3.txt"})),
        Script::Text("Done: read.".to_string()),
    ]));
    let _core = Core::start(&dir);
    let credential = format!("delego/provider/t74-{}", std::process::id());
    let base_url = provider.base_url("/v1");
    for args in [
        vec![
            "provider",
            "add",
            "keyed",
            "--protocol",
            family(),
            "--base-url",
            &base_url,
            "--auth",
            "bearer",
            "--credential",
            &credential,
            "--locality",
            "LOCAL",
        ],
        vec!["model", "enable", "keyed", FAKE_MODEL],
    ] {
        let (code, lines, stderr) = ctl(&dir, &args);
        assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    }
    let listed = key_status(&dir, "PROVIDER", "keyed");
    assert_eq!(listed["status"], "MISSING", "{listed}");
    assert_eq!(listed["credential_ref"], credential.as_str());
    // Only the name of the key is listed, never a value.
    assert_eq!(listed.as_object().map(|o| o.len()), Some(5), "{listed}");

    let run = submit(
        &dir,
        &task(
            "keyed",
            &["fake.read"],
            json!({"required_receipts": ["fake.read"]}),
        ),
    );
    let waiting = wait_for_run(&dir, &run, |body| {
        body["waiting_reason"] == "PROVIDER_UNAVAILABLE"
    });
    assert_eq!(waiting["status"], "WAITING");
    assert_eq!(
        waiting["detail"]["detail"]["provider"], "keyed",
        "{waiting}"
    );
    assert_eq!(waiting["detail"]["detail"]["error_class"], "auth");
    assert!(
        provider.received().is_empty(),
        "no call went out without its key"
    );

    // Resuming before the key is entered: the run is queued again, finds no key and waits again.
    let (code, lines, stderr) = ctl(&dir, &["provider", "resume", "keyed"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "provider.resumed");
    assert_eq!(lines[0]["body"]["requeued_runs"], json!([run.clone()]));
    wait_for_run(&dir, &run, |body| {
        body["waiting_reason"] == "PROVIDER_UNAVAILABLE"
    });

    // A disabled provider's runs are not queued again by its key.
    let (code, _, stderr) = ctl(&dir, &["provider", "disable", "keyed"]);
    assert_eq!(code, Some(0), "{stderr}");
    let _key = common::TestToken::store(&credential, "fake-key-for-a-test");
    assert_eq!(key_status(&dir, "PROVIDER", "keyed")["status"], "STORED");
    let (code, lines, stderr) = ctl(&dir, &["provider", "resume", "keyed"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["body"]["requeued_runs"], json!([]));

    // Enabled again, with its key: the run goes on.
    let (code, lines, stderr) = ctl(&dir, &["provider", "enable", "keyed"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    let received = provider.received();
    assert_eq!(received.len(), 2);
    assert_eq!(
        received[0].header("authorization"),
        Some("Bearer fake-key-for-a-test")
    );

    // An unknown provider is refused.
    let (code, lines, _) = ctl(&dir, &["provider", "resume", "nobody"]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "not_found");
}

/// M7 T7.4: an account whose token is not stored on this computer is listed as missing.
#[test]
fn q15_an_account_without_its_token_is_listed_as_missing() {
    let dir = fresh_dir("engine-providers", "key-account");
    let _core = Core::start(&dir);
    let (code, lines, stderr) = ctl(&dir, &["account", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    let connector = lines[0]["body"]["connectors"][0]["connector"]
        .as_str()
        .expect("a connector")
        .to_string();
    let name = format!("t74-account-{}", std::process::id());
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "account",
            "add",
            &name,
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let id = lines[0]["body"]["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let listed = key_status(&dir, "ACCOUNT", &id);
    assert_eq!(listed["status"], "MISSING", "{listed}");
    assert_eq!(listed["name"], name.as_str());
    assert_eq!(listed["credential_ref"], format!("delego/account/{name}"));
}
