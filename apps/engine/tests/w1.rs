//! W1 end to end through `ctl` on the fake server of every protocol family (M2 T2.16; the W1
//! scenario of Q20). For each family: a document is added, a fake provider speaking that
//! family is added, its model qualified through `ctl model qualify` (the skill requires
//! `tool_calling`), and a task naming `delego/evidence-report` and the model runs to the end.
//! The acceptance is checked by code: one immutable JSON report whose citations resolve to
//! passages the run read (the skill's rubric), a context manifest for every model call, no
//! tool operation above R2 and none outside the skill, and the run's event chain intact. No
//! family is named here (ADR-027): every family of `FAMILIES` runs the same scenario.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{ErrorClass, FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, mpsc};

const SKILL_TOOLS: [&str; 4] = [
    "workspace.search",
    "source.read",
    "inbox.read",
    "artifact.write",
];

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

/// The W1 turns of a model following the skill: search, write the report, answer.
fn w1(family: &str, source: &str) -> Vec<FakeReply> {
    let names = ToolNames::new(SKILL_TOOLS).expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12% in the third quarter.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": ["The document does not split revenue by region."]
    });
    [
        call(
            "call_1",
            "workspace.search",
            json!({"query": "revenue third quarter"}),
        ),
        call(
            "call_2",
            "artifact.write",
            json!({"path": "reports/q3.json", "media_type": "application/json",
                   "content": report.to_string()}),
        ),
        Script::Text("The report is at reports/q3.json.".to_string()),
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

/// The W1 acceptance, checked by code through `ctl run check` (`delego_skills::acceptance`): one
/// content-addressed JSON report whose citations resolve to passages the run read, a context
/// manifest with the skill for every model call, no tool above R2 or outside the skill, and an
/// intact event chain.
fn w1_acceptance(dir: &Path, run: &str) -> Vec<String> {
    let (code, lines, stderr) = ctl(dir, &["run", "check", run]);
    assert_eq!(lines[0]["kind"], "run.checked", "{stderr} {lines:?}");
    let body = &lines[0]["body"];
    assert_eq!(code, Some(if body["passed"] == true { 0 } else { 1 }));
    body["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p.as_str().expect("text").to_string())
        .collect()
}

#[test]
fn q20_w1_runs_end_to_end_through_ctl_on_every_protocol_family() {
    for (n, family) in FAMILIES.iter().enumerate() {
        let dir = fresh_dir("engine-w1", &format!("family-{n}"));
        let _core = Core::start(&dir);
        let q3 = dir.join("q3.md");
        std::fs::write(
            &q3,
            "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
        )
        .expect("doc");
        let source = ok(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
            .as_str()
            .expect("id")
            .to_string();

        let mut replies = qualification(family);
        replies.extend(w1(family, &source));
        let provider = fake_provider(replies);
        let id = format!("fake-{n}");
        ok(
            &dir,
            &[
                "provider",
                "add",
                &id,
                "--protocol",
                family,
                "--base-url",
                &provider.base_url("/v1"),
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        ok(&dir, &["model", "enable", &id, FAKE_MODEL]);
        let qualified = ok(&dir, &["model", "qualify", &id, FAKE_MODEL]);
        assert_eq!(
            qualified["report"]["capabilities"]["tool_calling"]["level"], "NATIVE",
            "{family}"
        );

        let task = json!({
            "goal": "How did revenue develop in Q3? Write an evidence report.",
            "acceptance": {},
            "config": {
                "system": [],
                "tools": [],
                "max_class": "R2",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 16, "tool_calls": 24, "total_tokens": 400000, "max_output_tokens": 8000, "model_attempts": 2},
                "skill": {"id": "delego/evidence-report"},
                "model": {"provider": id, "model": FAKE_MODEL}
            }
        });
        let run = submit(&dir, &task);
        let done = wait_for_run(&dir, &run, |body| {
            !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
        });
        assert_eq!(done["status"], "SUCCEEDED", "{family}: {done}");
        assert_eq!(w1_acceptance(&dir, &run), Vec::<String>::new(), "{family}");

        // What reached the provider: the skill's procedure and the skill's tools, nothing else.
        let requests = provider.received();
        let last = requests.last().expect("a request").json().to_string();
        assert!(
            last.contains("Evidence report"),
            "{family}: the procedure was sent"
        );
        assert!(!last.contains("mail.send"));
    }
}

/// A model call the provider refuses once (rate limited) is retried after the wait it asks for:
/// the retry builds the context again and records a second manifest for the same model
/// operation. The acceptance check asks for a manifest for every model call, never for exactly
/// one: a W1 run with a retried call passes it (found live on 13 Nov 2026, M2's second family).
#[test]
fn a_w1_run_whose_model_call_was_retried_passes_its_check() {
    let family = FAMILIES[0];
    let dir = fresh_dir("engine-w1", "retried");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results

Revenue grew 12% in the third quarter.

Costs rose 4%.",
    )
    .expect("doc");
    let source = ok(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("id")
        .to_string();

    let mut turns = w1(family, &source).into_iter();
    let mut replies = qualification(family);
    replies.push(turns.next().expect("search"));
    replies.push(
        render(
            family,
            &Script::Error(ErrorClass::RateLimited {
                retry_after_seconds: 1,
            }),
            true,
        )
        .expect("rendered"),
    );
    replies.extend(turns);
    let provider = fake_provider(replies);
    ok(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    ok(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    ok(&dir, &["model", "qualify", "fake", FAKE_MODEL]);

    let task = json!({
        "goal": "How did revenue develop in Q3? Write an evidence report.",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 16, "tool_calls": 24, "total_tokens": 400000, "max_output_tokens": 8000, "model_attempts": 2},
            "skill": {"id": "delego/evidence-report"},
            "model": {"provider": "fake", "model": FAKE_MODEL}
        }
    });
    let run = submit(&dir, &task);
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE", "WAITING"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // The retry happened: one model operation with two manifests.
    let (_, lines, _) = ctl(&dir, &["run", "watch", &run]);
    let events: Vec<Value> = lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let manifests = events
        .iter()
        .filter(|event| event["kind"] == "context.manifest")
        .count();
    let model_calls = events
        .iter()
        .filter(|event| {
            event["kind"] == "operation.proposed" && event["payload"]["kind"] == "MODEL"
        })
        .count();
    assert_eq!(
        (model_calls, manifests),
        (3, 4),
        "a retried call has two manifests"
    );
    assert_eq!(w1_acceptance(&dir, &run), Vec::<String>::new());

    // Still required: a manifest for every call, and only for calls of this run. The first
    // call's only manifest, rewritten to name a call that does not exist, fails both.
    let first = events
        .iter()
        .find(|event| event["kind"] == "context.manifest")
        .expect("a manifest");
    let call = first["payload"]["operation_id"]
        .as_str()
        .expect("named call")
        .to_string();
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("timeout");
    let (id, body): (String, String) = db
        .query_row(
            "SELECT p.id, CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'context.manifest' ORDER BY e.seq LIMIT 1",
            params![run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the first manifest");
    db.execute(
        "UPDATE payloads SET body = CAST(?1 AS BLOB) WHERE id = ?2",
        params![body.replace(&call, "no-such-call"), id],
    )
    .expect("rewritten");
    let problems = w1_acceptance(&dir, &run);
    assert!(
        problems.contains(&format!("the model call {call} has no context manifest")),
        "{problems:?}"
    );
    assert!(
        problems.contains(
            &"a context manifest names no model call of this run: `no-such-call`".to_string()
        ),
        "{problems:?}"
    );
}
