//! W2 end to end through `ctl` on the fake repository (M4 T4.4): a report version written by
//! a run is handed over to a task naming `delego/publish-report`, an account and a qualified
//! model; the publication waits for approval (its subject: the account's repository, the
//! account, the artifact's hash), is approved, creates exactly that version once in the fake
//! repository, and passes the W2 check by code. The repository and the path never come from the
//! model: the account gives the one, the operation the other.
//!
//! No service is named here (ADR-027 amendment). The account's token is a fake value under a
//! name unique to this test process, deleted with the account at the end.
#![cfg(windows)]

mod common;

use common::{
    Core, TestToken, appears_anywhere, credential_lock, ctl, fresh_dir, submit, wait_for_run,
};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use delego_tools::connectors::FakeRepository;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, mpsc};

const REPOSITORY: &str = "owner/repository";
const REPORT: &str = r#"{"title":"Q3 revenue","summary":"Revenue grew 12%."}"#;

/// Runs `start` on its own thread's runtime and keeps what it made serving for the rest of the
/// test process.
fn serving<T: Send + Sync + 'static, F: std::future::Future<Output = T> + Send + 'static>(
    start: impl FnOnce() -> F + Send + 'static,
) -> Arc<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let made = Arc::new(runtime.block_on(start()));
        sender.send(made).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("started")
}

/// A model that answers every qualification call as written.
fn qualification(family: &str) -> Vec<FakeReply> {
    Plan::full()
        .calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = match &call.ideal {
                IdealReply::Text(text) => Script::Text(text.clone()),
                IdealReply::ToolCall { name, arguments } => Script::ToolCall {
                    call_id: format!("call_q_{n}"),
                    wire_name: ToolNames::new([name.as_str()])
                        .expect("names")
                        .to_wire(name),
                    arguments: arguments.clone(),
                },
            };
            render(family, &answer, call.stream).expect("rendered")
        })
        .collect()
}

/// The W2 turns of a model following the skill: publish `artifact`, then answer.
fn w2_turns(family: &str, artifact: &str) -> Vec<FakeReply> {
    let names = ToolNames::new(["repository.publish"]).expect("names");
    [
        Script::ToolCall {
            call_id: "call_1".to_string(),
            wire_name: names.to_wire("repository.publish"),
            arguments: json!({"artifact": artifact}),
        },
        Script::Text("Published the report.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// A report artifact written by a run of its own (a scripted model calling `artifact.write`):
/// its id and SHA-256.
fn report(dir: &Path, path: &str, content: &str) -> (String, String) {
    let run = submit(
        dir,
        &json!({
            "goal": "Write the report.",
            "config": {
                "system": [],
                "tools": ["artifact.write"],
                "max_class": "R2",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 3, "tool_calls": 2, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
                "model_script": [
                    {"tool_calls": [{"name": "artifact.write", "arguments": {"path": path, "media_type": "application/json", "content": content}}]},
                    {"text": "Written."}
                ]
            }
        }),
    );
    let done = wait_for_run(dir, &run, |body| {
        ["SUCCEEDED", "FAILED"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let listed = ok(dir, &["artifact", "list"]);
    let id = listed["artifacts"]
        .as_array()
        .expect("artifacts")
        .iter()
        .find(|artifact| artifact["run_id"] == run.as_str())
        .and_then(|artifact| artifact["artifact_id"].as_str())
        .expect("the run's artifact")
        .to_string();
    let content = ok(dir, &["artifact", "show", &id]);
    (id, content["sha256"].as_str().expect("sha256").to_string())
}

/// A W2 setup: Core calling the fake repository, an account with its (fake) token stored, a
/// handed-over report, and a qualified fake model scripted to publish `published` (an artifact
/// id, or `None` for the handed-over one).
struct W2 {
    dir: std::path::PathBuf,
    _core: Core,
    repository: Arc<FakeRepository>,
    account: String,
    /// The name the account was added with.
    account_name: String,
    report: (String, String),
    provider: String,
    /// Kept for the whole test: dropped, the fake model stops answering.
    model: Arc<FakeProvider>,
    /// The account's fake token's value, to look for where it must never be.
    token_value: String,
    /// The account's fake token, deleted at the end even if the test fails.
    token: TestToken,
}

impl W2 {
    fn start(name: &str, publish_other: bool) -> W2 {
        let dir = fresh_dir("engine-w2", name);
        let token = format!("w2-test-token-{}-{name}", std::process::id());
        let repository = {
            let token = token.clone();
            serving(move || async move {
                FakeRepository::start(REPOSITORY, &token)
                    .await
                    .expect("fake repository")
            })
        };
        let core = Core::start_with_env(
            &dir,
            &[("DELEGO_DEV_REPOSITORY_API", &repository.base_url())],
        );
        let report = report(&dir, "reports/q3.json", REPORT);
        let other = report_other(&dir, publish_other);

        // The account, and its token stored as the shell's prompt would store it.
        let connector = ok(&dir, &["account", "list"])["connectors"][0]["connector"]
            .as_str()
            .expect("connector")
            .to_string();
        let account_name = format!("w2-{name}-{}", std::process::id());
        let added = ok(
            &dir,
            &[
                "account",
                "add",
                &account_name,
                "--connector",
                &connector,
                "--destination",
                REPOSITORY,
            ],
        );
        let account = added["account"]["account_id"]
            .as_str()
            .expect("id")
            .to_string();
        let credential = added["account"]["credential_ref"]
            .as_str()
            .expect("token name")
            .to_string();
        let token_value = token.clone();
        let token = TestToken::store(&credential, &token);

        // A qualified model that publishes.
        let family = FAMILIES[0];
        let published = other.as_ref().unwrap_or(&report.0).clone();
        let mut replies = qualification(family);
        replies.extend(w2_turns(family, &published));
        let model: Arc<FakeProvider> =
            serving(move || async move { FakeProvider::start(replies).await.expect("provider") });
        ok(
            &dir,
            &[
                "provider",
                "add",
                "fake",
                "--protocol",
                family,
                "--base-url",
                &model.base_url("/v1"),
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        ok(&dir, &["model", "enable", "fake", FAKE_MODEL]);
        let qualified = ok(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
        assert_eq!(
            qualified["report"]["capabilities"]["tool_calling"]["level"],
            "NATIVE"
        );
        W2 {
            dir,
            _core: core,
            repository,
            account,
            account_name,
            report,
            provider: "fake".to_string(),
            model,
            token_value,
            token,
        }
    }

    fn task(&self) -> Value {
        json!({
            "goal": "Publish the Q3 report.",
            "config": {
                "system": [],
                "tools": [],
                "max_class": "R3",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 4, "tool_calls": 2, "total_tokens": 60000, "max_output_tokens": 2000, "model_attempts": 2},
                "skill": {"id": "delego/publish-report"},
                "model": {"provider": self.provider, "model": FAKE_MODEL},
                "connections": {"repository.publish": {"connection_id": self.account}},
                "handover": {"artifact_id": self.report.0}
            }
        })
    }

    /// The run waits for its one approval; approved through `ctl`, it runs to its end.
    fn approve_and_finish(&self, run: &str) -> (Value, Value) {
        wait_for_run(&self.dir, run, |body| body["waiting_reason"] == "APPROVAL");
        let pending = ok(&self.dir, &["approval", "list"]);
        let approval = pending["approvals"][0].clone();
        let id = approval["approval_id"].as_str().expect("id").to_string();
        ok(&self.dir, &["approval", "decide", &id, "approve"]);
        let done = wait_for_run(&self.dir, run, |body| {
            !["QUEUED", "ACTIVE", "WAITING"].contains(&body["status"].as_str().unwrap_or(""))
        });
        (approval, done)
    }

    fn check(&self, run: &str) -> Vec<String> {
        let (_, lines, stderr) = ctl(&self.dir, &["run", "check", run]);
        assert_eq!(lines[0]["kind"], "run.checked", "{stderr} {lines:?}");
        lines[0]["body"]["problems"]
            .as_array()
            .expect("problems")
            .iter()
            .map(|p| p.as_str().expect("text").to_string())
            .collect()
    }

    /// The account removed: its token is deleted from this computer.
    fn clean_up(&self) {
        // Core deletes the token: a credential change, so one at a time (common::credential_lock).
        let _lock = credential_lock();
        let removed = ok(&self.dir, &["account", "remove", &self.account]);
        assert_eq!(removed["token_deleted"], true, "{removed}");
    }
}

/// A second report, for the case where the model publishes another artifact than the one
/// handed over.
fn report_other(dir: &Path, wanted: bool) -> Option<String> {
    wanted.then(|| report(dir, "reports/other.json", r#"{"title":"Another report"}"#).0)
}

#[test]
fn w2_publishes_the_handed_over_version_once_approved_receipted_and_checked() {
    let w = W2::start("happy", false);
    let run = submit(&w.dir, &w.task());

    // What the run pinned: the account's repository and token name, and the exact version.
    let shown = ok(&w.dir, &["run", "show", &run]);
    let pinned = &shown["pinned"];
    assert_eq!(pinned["skill"]["id"], "delego/publish-report");
    assert_eq!(pinned["tools"], json!(["repository.publish"]));
    assert_eq!(
        pinned["connections"]["repository.publish"]["destination"],
        REPOSITORY
    );
    assert_eq!(pinned["handover"]["artifact_id"], w.report.0.as_str());
    assert_eq!(pinned["handover"]["sha256"], w.report.1.as_str());
    assert_eq!(pinned["handover"]["path"], "reports/q3.json");

    // The approval shows where, with which account, and the exact bytes.
    let (approval, done) = w.approve_and_finish(&run);
    let subject = &approval["subject"];
    assert_eq!(subject["tool"], "repository.publish");
    assert_eq!(subject["destination"], REPOSITORY);
    assert_eq!(subject["connection"], w.account.as_str());
    assert_eq!(subject["artifacts"][0]["sha256"], w.report.1.as_str());
    // M7 T7.2: the account by the name the person gave it, read by the subject's exact id.
    assert_eq!(
        approval["connection_name"],
        json!({"kind": "ACCOUNT", "name": w.account_name, "removed": false})
    );
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // Exactly that version, once, at a path Delego derived from the operation.
    let paths = w.repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(
        paths[0].starts_with("delego/delego-op-") && paths[0].ends_with("/q3.json"),
        "{paths:?}"
    );
    assert_eq!(
        w.repository.file(&paths[0]).as_deref(),
        Some(REPORT.as_bytes())
    );
    let puts = w
        .repository
        .requests()
        .iter()
        .filter(|request| request.method == "PUT")
        .count();
    assert_eq!(puts, 1);

    // The W2 check by code passes, with the event chain.
    assert_eq!(w.check(&run), Vec::<String>::new());
    let verified = ok(&w.dir, &["events", "verify", &run]);
    assert_eq!(verified["broken"], Value::Null, "{verified}");

    // M4 gate: the token went only to the repository, in each request's authorization header;
    // never into a request's body, never to the model, never into the database, its log or a
    // file of the data directory (so neither into an event the pipe carries).
    let token = w.token_value.clone();
    let requests = w.repository.requests();
    assert!(!requests.is_empty());
    for request in &requests {
        assert_eq!(
            request.headers.get("authorization"),
            Some(&format!("Bearer {token}")),
            "{} {}",
            request.method,
            request.path
        );
        assert!(
            !String::from_utf8_lossy(&request.body).contains(&token),
            "the token is in a request's body"
        );
    }
    for request in w.model.received() {
        let seen = format!(
            "{:?} {}",
            request.headers,
            String::from_utf8_lossy(&request.body)
        );
        assert!(!seen.contains(&token), "the token reached the model");
    }
    w.clean_up();
    let W2 {
        dir, _core: core, ..
    } = w;
    drop(core);
    assert_eq!(appears_anywhere(&dir, &token), Vec::<String>::new());
}

#[test]
fn a_w2_run_that_publishes_another_artifact_fails_its_check() {
    let w = W2::start("other", true);
    let run = submit(&w.dir, &w.task());
    let (approval, done) = w.approve_and_finish(&run);
    // The approval showed the other artifact's hash: a person reading it would have said no.
    assert_ne!(
        approval["subject"]["artifacts"][0]["sha256"],
        w.report.1.as_str()
    );
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let problems = w.check(&run);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("published another artifact than the handed-over")),
        "{problems:?}"
    );
    w.clean_up();
}

/// M5 T5.1 (ADR-033): the repository refuses the account's token. The publication waits for the
/// account and says why; nothing is written. The person stores a token that works and tells
/// Delego (`account resume`, as the desktop's "Enter the token..." does); the same publication
/// asks for a new approval and, approved, creates the file once, at the same path.
#[test]
fn a_refused_token_waits_for_the_account_and_a_new_one_publishes_once() {
    let w = W2::start("refused", false);
    let credential = w.token.0.clone();
    // A token the repository refuses, as it refuses an expired or revoked one.
    let _refused = TestToken::store(&credential, "a-token-the-repository-refuses");
    let run = submit(&w.dir, &w.task());

    wait_for_run(&w.dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let first = ok(&w.dir, &["approval", "list"])["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ok(&w.dir, &["approval", "decide", &first, "approve"]);
    let waiting = wait_for_run(&w.dir, &run, |body| {
        body["waiting_reason"] == "CONNECTION_REQUIRED"
    });
    let detail = &waiting["detail"]["detail"];
    assert_eq!(detail["account"], w.account.as_str(), "{waiting}");
    assert!(
        detail["reason"].as_str().unwrap_or("").contains("(401)"),
        "{waiting}"
    );
    assert!(w.repository.paths().is_empty(), "nothing written");

    // Told before a token that works: still waiting, nothing asked again.
    let told = ok(&w.dir, &["account", "resume", &w.account]);
    assert_eq!(told["requeued_runs"], json!([run]), "{told}");
    let waiting = wait_for_run(&w.dir, &run, |body| {
        body["waiting_reason"] == "APPROVAL" || body["waiting_reason"] == "CONNECTION_REQUIRED"
    });
    // A new decision is asked first; approve it and the refused token makes it wait again.
    if waiting["waiting_reason"] == "APPROVAL" {
        let again = ok(&w.dir, &["approval", "list"])["approvals"][0]["approval_id"]
            .as_str()
            .expect("id")
            .to_string();
        assert_ne!(again, first, "a new approval, never the consumed one");
        ok(&w.dir, &["approval", "decide", &again, "approve"]);
        wait_for_run(&w.dir, &run, |body| {
            body["waiting_reason"] == "CONNECTION_REQUIRED"
        });
    }
    assert!(w.repository.paths().is_empty(), "still nothing written");

    // The person stores the token that works, then tells Delego.
    let _works = TestToken::store(&credential, &w.token_value);
    let told = ok(&w.dir, &["account", "resume", &w.account]);
    assert_eq!(told["requeued_runs"], json!([run]), "{told}");
    let (approval, done) = w.approve_and_finish(&run);
    assert_ne!(approval["approval_id"], first.as_str());
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // One file with exactly the handed-over bytes, at the one path of the operation.
    let paths = w.repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(
        w.repository.file(&paths[0]).as_deref(),
        Some(REPORT.as_bytes())
    );
    let puts: Vec<String> = w
        .repository
        .requests()
        .iter()
        .filter(|request| request.method == "PUT")
        .map(|request| request.path.clone())
        .collect();
    assert!(puts.len() >= 2, "{puts:?}");
    assert!(
        puts.iter().all(|path| path == &puts[0]),
        "every attempt goes to the same path: {puts:?}"
    );
    assert_eq!(w.check(&run), Vec::<String>::new());
    let verified = ok(&w.dir, &["events", "verify", &run]);
    assert_eq!(verified["broken"], Value::Null, "{verified}");
    w.clean_up();
}

/// M5 T5.1 (ADR-033): an account removed while a publication waits for it: the run goes on at
/// once and its publication fails, since no token can help any more; nothing is written, and
/// W2's check by code says so (this task has no acceptance of its own, so the run itself ends
/// when the model does).
#[test]
fn a_publication_waiting_for_a_removed_account_fails() {
    let w = W2::start("removed", false);
    let _refused = TestToken::store(&w.token.0, "a-token-the-repository-refuses");
    let run = submit(&w.dir, &w.task());
    wait_for_run(&w.dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let approval = ok(&w.dir, &["approval", "list"])["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ok(&w.dir, &["approval", "decide", &approval, "approve"]);
    wait_for_run(&w.dir, &run, |body| {
        body["waiting_reason"] == "CONNECTION_REQUIRED"
    });
    w.clean_up();
    let done = wait_for_run(&w.dir, &run, |body| {
        !["QUEUED", "ACTIVE", "WAITING"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(
        done["detail"]["effects"]["completed"],
        json!([]),
        "the publication did not happen: {done}"
    );
    assert!(w.repository.paths().is_empty(), "nothing written");
    let problems = w.check(&run);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("publication")),
        "{problems:?}"
    );
    let failed = ok(&w.dir, &["events", "verify", &run]);
    assert_eq!(failed["broken"], Value::Null, "{failed}");
}
