//! W4 end to end through `ctl` on the fake repository and the fake server of every protocol
//! family (M6 T6.9). For each family: a fictional company's three regional notes are added to the
//! Library, a fake provider speaking that family is added and its model qualified, an account of
//! the fake repository is added with a fake token, and a plan of four steps runs:
//!
//! - `read` fans out over the three regions, one Investigator task per document, each writing
//!   its own evidence report;
//! - `check`, the Coordinator, reads each report against its brief and sends item 2 back once
//!   with an issue; item 2 runs again, and on its second run the Coordinator marks the issue
//!   resolved;
//! - `merge`, the Editor, reads every report it is given whole, reads again every passage it
//!   cites, and writes one report;
//! - `publish`, the Courier, is given the merged report as its exact version and publishes it
//!   to the account's repository once the person approves, alone: no other step runs then.
//!
//! The model is one fake shared by every run: it answers each request from the turns of the run
//! the request belongs to, found by a marker only that run's requests hold (its step's task, or
//! its item), and names the ids Delego gave the run from the request itself (the board, the
//! input lines). Every run's check by code passes (`ctl run check`), the repository holds one file
//! equal to the merged report, and the event chains are intact. No family or service is named here
//! (ADR-027). The account's token is a fake value under a name unique to this test process,
//! deleted with the account at the end. A development build (`dev-approvals`, `dev-fakes`).
#![cfg(windows)]

mod common;

use common::{Core, TestToken, credential_lock, ctl, ctl_ok, fresh_dir, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use delego_storage::rusqlite::{Connection, OpenFlags};
use delego_tools::connectors::FakeRepository;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const REPOSITORY: &str = "owner/repository";

/// A fictional company's regional notes (synthetic data only): passage 1 its sales, passage 2
/// an event of the quarter.
const REGIONS: [(&str, &str, &str); 3] = [
    (
        "north",
        "north.md",
        "# North region, Q3 2026\n\nNorthwind Tools sold 4,200 units in the north region in the third quarter, up 8% on the second.\n\nThe Oslo trade fair on 14 September brought 37 new dealer contacts.",
    ),
    (
        "south",
        "south.md",
        "# South region, Q3 2026\n\nNorthwind Tools sold 3,100 units in the south region in the third quarter, down 3% on the second.\n\nA warehouse move in Lyon delayed deliveries by two weeks in August.",
    ),
    (
        "east",
        "east.md",
        "# East region, Q3 2026\n\nNorthwind Tools sold 2,600 units in the east region in the third quarter, level with the second.\n\nA new distributor in Warsaw signed on 2 September.",
    ),
];

/// The claims of a region's notes, by passage.
fn claims(region: &str) -> [&'static str; 2] {
    match region {
        "north" => [
            "Northwind Tools sold 4,200 units in the north region, up 8% on the second quarter.",
            "The Oslo trade fair on 14 September brought 37 new dealer contacts.",
        ],
        "south" => [
            "Northwind Tools sold 3,100 units in the south region, down 3% on the second quarter.",
            "A warehouse move in Lyon delayed deliveries by two weeks in August.",
        ],
        _ => [
            "Northwind Tools sold 2,600 units in the east region, level with the second quarter.",
            "A new distributor in Warsaw signed on 2 September.",
        ],
    }
}

/// Each step's task: the marker by which the fake tells its runs' requests apart.
const READ_GOAL: &str =
    "Write an evidence report on the region your item names, from its document.";
const CHECK_GOAL: &str = "Check each regional report against its brief and its sources.";
const MERGE_GOAL: &str = "Merge the regional reports into one report on the third quarter of 2026.";
const PUBLISH_GOAL: &str = "Publish the merged regional report.";
/// An item's text, which only its own runs are given (as data).
fn item_text(region: &str, document: &str) -> String {
    format!("The {region} region, from document {document}")
}

/// The issue the Coordinator finds in item 2's first report.
const ISSUE: &str = "The report leaves out the warehouse move in passage 2 of its document.";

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
fn qualification(family: &str) -> VecDeque<FakeReply> {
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

/// One turn of a run: what the model answers, made from the request's body when it comes.
type Turn = Box<dyn FnOnce(&str) -> Script + Send>;

/// The turns of the runs whose requests hold `marker`, in order.
struct Route {
    marker: String,
    turns: VecDeque<Turn>,
}

static CALLS: AtomicUsize = AtomicUsize::new(0);

fn call(tool: &str, arguments: Value) -> Script {
    Script::ToolCall {
        call_id: format!("call_w4_{}", CALLS.fetch_add(1, Ordering::SeqCst)),
        wire_name: ToolNames::new([tool]).expect("names").to_wire(tool),
        arguments,
    }
}

fn fixed(script: Script) -> Turn {
    Box::new(move |_| script)
}

/// The id after `before` in a request, up to its closing backtick: an id Delego wrote into the
/// run's instructions (`artifact \`<id>\``).
fn id_after(body: &str, before: &str) -> String {
    let at = body
        .find(before)
        .unwrap_or_else(|| panic!("`{before}` is not in the request"));
    let rest = &body[at + before.len()..];
    let start = rest.find("artifact `").expect("an artifact id") + "artifact `".len();
    let end = rest[start..].find('`').expect("its end");
    rest[start..start + end].to_string()
}

/// The artifact the work board says `path` holds now.
fn on_board(body: &str, path: &str) -> String {
    id_after(body, &format!("owns `{path}`: version"))
}

/// The artifact an input line gives the step as `path`.
fn given(body: &str, path: &str) -> String {
    id_after(body, &format!("the output `{path}` of its step"))
}

fn report(title: &str, question: &str, findings: Vec<Value>, gaps: Vec<&str>) -> String {
    json!({"title": title, "question": question, "summary": "Sales and the quarter's events, by region.",
           "findings": findings, "gaps": gaps})
    .to_string()
}

fn finding(claim: &str, source: &str, passage: u64) -> Value {
    json!({"claim": claim, "citations": [{"source_id": source, "passage": passage}]})
}

/// An Investigator run on item `n`: it reads its region's document and writes its report, with
/// the passages `passages` (item 2's first report leaves out passage 2).
fn item_turns(n: usize, region: &'static str, source: &str, passages: &[u64]) -> Vec<Turn> {
    let path = format!("reports/read-{n}.json");
    let findings: Vec<Value> = passages
        .iter()
        .map(|&p| finding(claims(region)[p as usize - 1], source, p))
        .collect();
    let content = report(
        &format!("The {region} region, Q3 2026"),
        &format!("What happened in the {region} region in the third quarter of 2026?"),
        findings,
        vec![],
    );
    vec![
        fixed(call(
            "source.read",
            json!({"source_id": source, "start": 0}),
        )),
        fixed(call(
            "artifact.write",
            json!({"path": path, "media_type": "application/json", "content": content}),
        )),
        fixed(Script::Text(format!("The report is at {path}."))),
    ]
}

/// The Coordinator's two runs: it reads the three reports and sends item 2 back once; then it
/// reads item 2's new version and marks the issue resolved.
fn check_turns() -> Vec<Turn> {
    let read = |n: usize| -> Turn {
        Box::new(move |body: &str| {
            let id = on_board(body, &format!("reports/read-{n}.json"));
            call("artifact.read", json!({"artifact_id": id}))
        })
    };
    vec![
        read(1),
        read(2),
        read(3),
        fixed(call(
            "plan.rework",
            json!({"step": "read", "item": 2, "issues": [ISSUE]}),
        )),
        fixed(Script::Text(
            "Checked `read`: item 2 sent back, items 1 and 3 accepted.".to_string(),
        )),
        read(2),
        fixed(call(
            "plan.mark",
            json!({"issue": "read.2-1-1", "resolved": true}),
        )),
        fixed(Script::Text(
            "Item 2 now covers its document; the issue is resolved.".to_string(),
        )),
    ]
}

/// The Editor's run: it reads every report it is given, reads again each passage it cites, and
/// writes one report.
fn merge_turns(sources: &[String]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = (1..=3)
        .map(|n| -> Turn {
            Box::new(move |body: &str| {
                let id = given(body, &format!("reports/read-{n}.json"));
                call("artifact.read", json!({"artifact_id": id}))
            })
        })
        .collect();
    for source in sources {
        turns.push(fixed(call(
            "source.read",
            json!({"source_id": source, "start": 1}),
        )));
    }
    let mut findings = Vec::new();
    for ((region, _, _), source) in REGIONS.iter().zip(sources) {
        for passage in [1, 2] {
            findings.push(finding(
                claims(region)[passage as usize - 1],
                source,
                passage,
            ));
        }
    }
    let content = report(
        "Northwind Tools, Q3 2026, by region",
        "What happened in Northwind Tools' regions in the third quarter of 2026?",
        findings,
        vec!["The notes do not compare the regions' revenue."],
    );
    turns.push(fixed(call(
        "artifact.write",
        json!({"path": "reports/merged.json", "media_type": "application/json", "content": content}),
    )));
    turns.push(fixed(Script::Text(
        "Merged 3 reports into reports/merged.json.".to_string(),
    )));
    turns
}

/// The Courier's run: it publishes the version it is given.
fn publish_turns() -> Vec<Turn> {
    vec![
        Box::new(|body: &str| {
            let id = given(body, "reports/merged.json");
            call("repository.publish", json!({"artifact": id}))
        }),
        fixed(Script::Text("Published the merged report.".to_string())),
    ]
}

/// The fake model every run shares: a request goes to the first route whose marker it holds
/// (the steps' tasks before the items, which only item runs are given), else to the
/// qualification's turns.
fn model(
    family: &'static str,
    qualification: VecDeque<FakeReply>,
    routes: Vec<Route>,
) -> (Arc<FakeProvider>, Arc<Mutex<Vec<Route>>>) {
    let routes = Arc::new(Mutex::new(routes));
    let shared = routes.clone();
    let mut qualification = qualification;
    let provider = serving(move || async move {
        FakeProvider::start_responding(Box::new(move |body| {
            let body = String::from_utf8_lossy(body).to_string();
            let mut routes = shared.lock().expect("routes");
            match routes.iter_mut().find(|route| body.contains(&route.marker)) {
                Some(route) => {
                    let turn = route.turns.pop_front()?;
                    Some(render(family, &turn(&body), true).expect("rendered"))
                }
                None => qualification.pop_front(),
            }
        }))
        .await
        .expect("provider")
    });
    (provider, routes)
}

fn file(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(format!("{name}.json"));
    std::fs::write(&path, value.to_string()).expect("file");
    path
}

fn add_document(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("document");
    ctl_ok(dir, &["document", "add", path.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

fn budgets(model_calls: u32, tool_calls: u32) -> Value {
    json!({"model_calls": model_calls, "tool_calls": tool_calls, "total_tokens": 400000,
           "max_output_tokens": 8000, "model_attempts": 1})
}

/// The W4 plan, as the person writes it: every step on the qualified fake model, the
/// publication on the account the person chose.
fn w4_plan(provider: &str, account: &str) -> Value {
    let model = json!({"provider": provider, "model": FAKE_MODEL});
    let items: Vec<String> = REGIONS
        .iter()
        .map(|(region, document, _)| item_text(region, document))
        .collect();
    json!({
        "name": "Regional notes, merged and published",
        "steps": [
            {"key": "read", "agent_id": "delego/investigator", "goal": READ_GOAL,
             "config": {"data_class": "INTERNAL", "model": model, "budgets": budgets(5, 5)},
             "outputs": ["reports/read-{n}.json"],
             "fan_out": {"items": items, "max_items": 3}},
            {"key": "check", "agent_id": "delego/coordinator", "goal": CHECK_GOAL,
             "config": {"data_class": "INTERNAL", "model": model, "budgets": budgets(8, 8)},
             "waits_for": ["read"], "coordinates": ["read"]},
            {"key": "merge", "agent_id": "delego/editor", "goal": MERGE_GOAL,
             "config": {"data_class": "INTERNAL", "model": model, "budgets": budgets(10, 10)},
             "waits_for": ["read", "check"],
             "inputs": [{"step": "read", "path": "reports/read-{n}.json"}],
             "outputs": ["reports/merged.json"]},
            {"key": "publish", "agent_id": "delego/courier", "goal": PUBLISH_GOAL,
             "config": {"data_class": "INTERNAL", "model": model, "budgets": budgets(4, 2),
                        "connections": {"repository.publish": {"connection_id": account}}},
             "waits_for": ["merge"],
             "inputs": [{"step": "merge", "path": "reports/merged.json"}]}
        ],
        "limits": {"model_calls": 60, "total_tokens": 4000000, "rework_rounds": 1,
                   "deadline_ms": 3600000}
    })
}

/// `plan show <id>` until its latest run satisfies `done`.
fn wait_for_plan(dir: &Path, plan: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let latest = ctl_ok(dir, &["plan", "show", plan])["runs"][0].clone();
        if done(&latest) {
            return latest;
        }
        assert!(
            Instant::now() < deadline,
            "the plan run did not get there: {latest}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

/// The configuration a run pinned, as Core recorded it.
fn pinned(dir: &Path, run: &str) -> Value {
    let text: String = database(dir)
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            [run],
            |row| row.get(0),
        )
        .expect("run");
    serde_json::from_str(&text).expect("json")
}

fn number(dir: &Path, sql: &str) -> i64 {
    database(dir)
        .query_row(sql, [], |row| row.get(0))
        .expect("a number")
}

fn runs_of(value: &Value) -> Vec<String> {
    value["runs"]
        .as_array()
        .map(|runs| {
            runs.iter()
                .filter_map(|run| run.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// What `ctl run check` finds wrong with a run; empty when it passes.
fn check(dir: &Path, run: &str) -> Vec<String> {
    let (_, lines, stderr) = ctl(dir, &["run", "check", run]);
    assert_eq!(lines[0]["kind"], "run.checked", "{stderr} {lines:?}");
    lines[0]["body"]["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p.as_str().expect("text").to_string())
        .collect()
}

#[test]
fn w4_runs_end_to_end_through_ctl_on_every_protocol_family() {
    for (n, family) in FAMILIES.iter().enumerate() {
        w4_on(n, family);
    }
}

fn w4_on(n: usize, family: &'static str) {
    let dir = fresh_dir("engine-w4", &format!("family-{n}"));
    let token = format!("w4-test-token-{}-{n}", std::process::id());
    let repository = {
        let token = token.clone();
        serving(move || async move {
            FakeRepository::start(REPOSITORY, &token)
                .await
                .expect("fake repository")
        })
    };
    let _core = Core::start_with_env(
        &dir,
        &[("DELEGO_DEV_REPOSITORY_API", &repository.base_url())],
    );
    let sources: Vec<String> = REGIONS
        .iter()
        .map(|(_, document, text)| add_document(&dir, document, text))
        .collect();

    // The account the publication uses, its fake token stored as the shell's prompt would.
    let connector = ctl_ok(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let added = ctl_ok(
        &dir,
        &[
            "account",
            "add",
            &format!("w4-{n}-{}", std::process::id()),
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
    let _token = TestToken::store(&credential, &token);

    // One fake model for every run, qualified first.
    let mut routes = vec![
        Route {
            marker: PUBLISH_GOAL.to_string(),
            turns: publish_turns().into(),
        },
        Route {
            marker: MERGE_GOAL.to_string(),
            turns: merge_turns(&sources).into(),
        },
        Route {
            marker: CHECK_GOAL.to_string(),
            turns: check_turns().into(),
        },
    ];
    for (i, ((region, document, _), source)) in REGIONS.iter().zip(&sources).enumerate() {
        let item = i + 1;
        let mut turns = if item == 2 {
            item_turns(item, region, source, &[1])
        } else {
            item_turns(item, region, source, &[1, 2])
        };
        if item == 2 {
            // Sent back once: its second run reads again and covers both passages.
            turns.extend(item_turns(item, region, source, &[1, 2]));
        }
        routes.push(Route {
            marker: item_text(region, document),
            turns: turns.into(),
        });
    }
    let (provider, routes) = model(family, qualification(family), routes);
    let id = format!("fake-{n}");
    ctl_ok(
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
    ctl_ok(&dir, &["model", "enable", &id, FAKE_MODEL]);
    ctl_ok(&dir, &["model", "qualify", &id, FAKE_MODEL]);

    // The plan, written and run by the person.
    let path = file(&dir, "w4", &w4_plan(&id, &account));
    let plan = ctl_ok(&dir, &["plan", "add", path.to_str().expect("path")])["plan"]["plan_id"]
        .as_str()
        .expect("plan id")
        .to_string();
    let plan_run = ctl_ok(&dir, &["plan", "run", &plan, "1"])["run"]["plan_run_id"]
        .as_str()
        .expect("plan run")
        .to_string();

    // The publication waits for the person's approval; approving the plan approved nothing.
    let publishing = wait_for_plan(&dir, &plan, |run| !runs_of(&run["steps"][3]).is_empty());
    let courier = runs_of(&publishing["steps"][3])[0].clone();
    wait_for_run(&dir, &courier, |body| body["waiting_reason"] == "APPROVAL");
    let approval = ctl_ok(&dir, &["approval", "list"])["approvals"][0].clone();
    // The Courier is given the merged report as its one input, its exact version.
    let courier_pin = pinned(&dir, &courier);
    let handed = courier_pin["plan"]["inputs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(handed.len(), 1, "{courier_pin}");
    assert_eq!(handed[0]["path"], "reports/merged.json");
    assert_eq!(courier_pin["tools"], json!(["repository.publish"]));
    assert_eq!(
        courier_pin["connections"]["repository.publish"]["destination"],
        REPOSITORY
    );
    assert_eq!(
        courier_pin["connections"]["repository.publish"]["connection_id"],
        account.as_str()
    );
    let merged = handed[0]["artifact_id"]
        .as_str()
        .expect("the merged report")
        .to_string();
    let shown = ctl_ok(&dir, &["artifact", "show", &merged]);
    assert_eq!(shown["sha256"], handed[0]["sha256"]);
    let subject = &approval["subject"];
    assert_eq!(subject["tool"], "repository.publish", "{approval}");
    assert_eq!(subject["destination"], REPOSITORY);
    assert_eq!(subject["connection"], account.as_str());
    assert_eq!(subject["artifacts"][0]["sha256"], shown["sha256"]);
    assert!(
        repository.paths().is_empty(),
        "nothing published before the approval"
    );
    let approval_id = approval["approval_id"].as_str().expect("id").to_string();
    ctl_ok(&dir, &["approval", "decide", &approval_id, "approve"]);
    let done = wait_for_plan(&dir, &plan, |run| {
        ["SUCCEEDED", "FAILED", "STOPPED", "HELD"].contains(&run["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{family}: {done}");

    // Each item once, item 2 twice; every route's turns played, none left.
    let items = done["steps"][0]["items"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let item_runs: Vec<usize> = items.iter().map(|item| runs_of(item).len()).collect();
    assert_eq!(item_runs, [1, 2, 1], "{done}");
    for route in routes.lock().expect("routes").iter() {
        assert!(
            route.turns.is_empty(),
            "{family}: turns left for `{}`",
            route.marker
        );
    }

    // Every run of every step passes its check by code, with its event chain intact.
    let mut all_runs: Vec<String> = items.iter().flat_map(runs_of).collect();
    for step in done["steps"].as_array().expect("steps").iter().skip(1) {
        all_runs.extend(runs_of(step));
    }
    assert_eq!(all_runs.len(), 4 + 2 + 1 + 1, "{done}");
    for run in &all_runs {
        assert_eq!(
            check(&dir, run),
            Vec::<String>::new(),
            "{family}: run {run}"
        );
        let verified = ctl_ok(&dir, &["events", "verify", run]);
        assert!(verified["broken"].is_null(), "{verified}");
    }
    let verified = ctl_ok(&dir, &["events", "verify", &plan_run]);
    assert!(verified["broken"].is_null(), "{verified}");

    // The merge read every report it was given, the reworked one as its second version.
    let merge_run = runs_of(&done["steps"][2])[0].clone();
    let merge_pin = pinned(&dir, &merge_run);
    let inputs = merge_pin["plan"]["inputs"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let versions: Vec<(String, u64)> = inputs
        .iter()
        .map(|input| {
            (
                input["path"].as_str().unwrap_or("").to_string(),
                input["version"].as_u64().unwrap_or(0),
            )
        })
        .collect();
    assert_eq!(
        versions,
        [
            ("reports/read-1.json".to_string(), 1),
            ("reports/read-2.json".to_string(), 2),
            ("reports/read-3.json".to_string(), 1)
        ]
    );

    // Exactly the merged report, once, in the account's repository.
    let paths = repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(paths[0].ends_with("/merged.json"), "{paths:?}");
    assert_eq!(
        repository.file(&paths[0]).as_deref(),
        shown["text"].as_str().map(str::as_bytes)
    );

    // The publication ran alone, after every other step ended; at most three items at once.
    assert_eq!(
        number(
            &dir,
            "SELECT COUNT(*) FROM plan_run_steps p, plan_run_steps o
             WHERE p.step_key = 'publish' AND o.step_key <> 'publish'
               AND (o.ended_at IS NULL OR o.ended_at > p.started_at)"
        ),
        0
    );
    assert_eq!(
        number(
            &dir,
            "SELECT COUNT(*) FROM plan_run_items i, plan_run_steps p
             WHERE p.step_key = 'publish' AND (i.ended_at IS NULL OR i.ended_at > p.started_at)"
        ),
        0
    );
    assert!(
        number(
            &dir,
            "SELECT COALESCE(MAX(n), 0) FROM (
               SELECT (SELECT COUNT(*) FROM plan_run_items o
                       WHERE o.started_at <= i.started_at
                         AND (o.ended_at IS NULL OR o.ended_at > i.started_at)) AS n
               FROM plan_run_items i WHERE i.started_at IS NOT NULL)"
        ) <= 3
    );

    // The token went only to the repository; never to the model.
    for request in provider.received() {
        let seen = format!(
            "{:?} {}",
            request.headers,
            String::from_utf8_lossy(&request.body)
        );
        assert!(!seen.contains(&token), "the token reached the model");
    }
    // Core deletes the token with the account: a credential change, so one at a time.
    let _lock = credential_lock();
    let removed = ctl_ok(&dir, &["account", "remove", &account]);
    assert_eq!(removed["token_deleted"], true, "{removed}");
}
