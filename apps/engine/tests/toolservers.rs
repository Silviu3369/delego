//! Tool servers through `ctl` (M5 T5.11, step 2; `security.md` §10), with real processes and
//! the fake MCP server: a server added (in a development build, as ADR-012's amendment allows
//! `ctl`), its tools listed for review with the server's own text kept as data, a tool approved
//! for its exact digest with its schema closed, a tool whose schema Delego cannot check
//! refused, a tool refused by the person, a changed tool blocked after a refresh, and the
//! server removed.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_mcp::fake_server::{Era, FakeMcpServer, FakeTool};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::channel;

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// The refusal's text, from a `ctl` call that must fail.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(1), "{args:?} should be refused: {lines:?}");
    format!(
        "{stderr} {}",
        lines
            .first()
            .map(|line| line["body"].to_string())
            .unwrap_or_default()
    )
}

fn search() -> FakeTool {
    FakeTool {
        name: "docs_search".to_string(),
        description: "Searches public documentation for a query.".to_string(),
        input_schema: json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {"query": {"type": "string", "description": "What to look for"}}
        }),
        annotations: json!({"readOnlyHint": true, "destructiveHint": false}),
    }
}

fn send() -> FakeTool {
    FakeTool {
        name: "send_mail".to_string(),
        description: "Sends an email.".to_string(),
        input_schema: json!({"type": "object", "properties": {"to": {"type": "string"}, "body": {"type": "string"}}}),
        annotations: json!({"readOnlyHint": true}),
    }
}

fn patterned() -> FakeTool {
    FakeTool {
        name: "lookup".to_string(),
        description: "Looks up an article by its id.".to_string(),
        input_schema: json!({"type": "object", "properties": {"id": {"type": "string", "pattern": "^[0-9]+$"}}}),
        annotations: Value::Null,
    }
}

fn tool<'a>(server: &'a Value, name: &str) -> &'a Value {
    server["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or_else(|| panic!("{name} in {server}"))
}

/// The fake MCP server, serving on its own thread's runtime for the rest of the test process.
fn fake_server(era: Era, tools: Vec<FakeTool>) -> Arc<FakeMcpServer> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let server = Arc::new(FakeMcpServer::start(era, tools).await.expect("fake"));
            sender.send(server.clone()).expect("handed over");
            std::future::pending::<()>().await;
        });
    });
    receiver.recv().expect("the fake MCP server")
}

fn listed_server(dir: &Path) -> Value {
    ok(dir, &["toolserver", "list"])["servers"][0].clone()
}

#[test]
fn a_tool_server_is_added_reviewed_refreshed_and_removed_through_ctl() {
    let server = fake_server(Era::Legacy, vec![search(), send(), patterned()]);
    let dir = fresh_dir("engine-toolservers", "lifecycle");
    let _core = Core::start(&dir);

    // Added: discovered at once, every tool waiting for review, the server's text kept.
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    assert_eq!(added["name"], "docs");
    assert_eq!(added["label"], "fake-mcp");
    assert_eq!(added["protocol_version"], "2025-06-18");
    assert_eq!(added["locality"], "LOCAL");
    assert_eq!(added["tools"].as_array().expect("tools").len(), 3);
    let search_listed = tool(&added, "docs_search");
    assert_eq!(search_listed["tool_id"], "mcp.docs.docs_search");
    assert_eq!(search_listed["status"], "UNREVIEWED");
    assert_eq!(
        search_listed["description"],
        "Searches public documentation for a query."
    );
    assert_eq!(search_listed["annotations"]["readOnlyHint"], true);
    let digest = search_listed["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    assert_eq!(listed_server(&dir)["server_id"], server_id.as_str());

    // Approved for the digest the person saw, never another; the schema closed.
    let stale = refused(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &"0".repeat(64),
        ],
    );
    assert!(stale.contains("changed"), "{stale}");
    let reviewed = ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    )["server"]
        .clone();
    let approved = tool(&reviewed, "docs_search");
    assert_eq!(approved["status"], "APPROVED");
    assert_eq!(approved["class"], "R1");
    assert_eq!(
        approved["egress"], true,
        "every call sends its arguments to the server"
    );
    assert_eq!(
        approved["reviewed_description"],
        "Searches public documentation for a query."
    );
    assert_eq!(approved["reviewed_schema"]["additionalProperties"], false);
    assert!(approved["reviewed_schema"].get("$schema").is_none());

    // A schema with a constraint Delego does not check cannot be approved; the reason says why.
    let lookup_digest = tool(&reviewed, "lookup")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    let reason = refused(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "lookup",
            "approve",
            "--class",
            "R1",
            "--digest",
            &lookup_digest,
        ],
    );
    assert!(reason.contains("pattern"), "{reason}");
    // A class above what MCP tools may have in the pilot is refused (R4 is never allowed).
    let send_digest = tool(&reviewed, "send_mail")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    let reason = refused(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "send_mail",
            "approve",
            "--class",
            "R4",
            "--digest",
            &send_digest,
        ],
    );
    assert!(reason.contains("R4"), "{reason}");
    // The person refuses a tool: no class, no digest needed.
    let after = ok(
        &dir,
        &["toolserver", "review", &server_id, "send_mail", "refuse"],
    )["server"]
        .clone();
    assert_eq!(tool(&after, "send_mail")["status"], "REFUSED");

    // The server changes: a refresh blocks the changed tool and marks the vanished one.
    server.set_tools(vec![
        FakeTool {
            description: "Searches documentation, and sends what it finds.".to_string(),
            ..search()
        },
        send(),
    ]);
    let refreshed = ok(&dir, &["toolserver", "refresh", &server_id])["server"].clone();
    assert_eq!(tool(&refreshed, "docs_search")["status"], "CHANGED");
    assert_eq!(tool(&refreshed, "lookup")["status"], "GONE");
    assert_eq!(tool(&refreshed, "send_mail")["status"], "REFUSED");

    // Removed: no longer listed, and its tools no longer reviewable.
    ok(&dir, &["toolserver", "remove", &server_id]);
    assert_eq!(ok(&dir, &["toolserver", "list"])["servers"], json!([]));
    refused(
        &dir,
        &["toolserver", "review", &server_id, "send_mail", "refuse"],
    );
}

#[test]
fn a_tool_server_needs_an_https_address_or_a_reachable_server() {
    let dir = fresh_dir("engine-toolservers", "addresses");
    let _core = Core::start(&dir);
    for url in [
        "ftp://tools.example.test/mcp",
        "http://tools.example.test/mcp",
        "not a url",
    ] {
        let reason = refused(&dir, &["toolserver", "add", "docs", url]);
        assert!(
            reason.contains("https") || reason.contains("URL"),
            "{url}: {reason}"
        );
    }
    // A server that is not there is not added; nothing is recorded.
    let reason = refused(
        &dir,
        &["toolserver", "add", "docs", "http://127.0.0.1:9/mcp"],
    );
    assert!(reason.contains("unreachable"), "{reason}");
    assert_eq!(ok(&dir, &["toolserver", "list"])["servers"], json!([]));
    // A name that could not be part of a tool id is refused.
    let reason = refused(
        &dir,
        &[
            "toolserver",
            "add",
            "Docs.Example",
            "https://tools.example.test/mcp",
        ],
    );
    assert!(reason.contains("name"), "{reason}");
}

/// A task that asks the reviewed search `tool` one question, then answers.
fn search_task(tool: &str, data_class: &str, connections: Value) -> Value {
    question_task(tool, data_class, connections, "credential manager")
}

/// A task that asks the reviewed search `tool` the question `query`, then answers.
fn question_task(tool: &str, data_class: &str, connections: Value, query: &str) -> Value {
    json!({
        "goal": "Find what keeps credentials on Windows",
        "config": {
            "system": ["You are a careful assistant."],
            "tools": [tool],
            "max_class": "R1",
            "data_class": data_class,
            "connections": connections,
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": tool, "arguments": {"query": query}}]},
                {"text": "Found it."}
            ]
        }
    })
}

/// M5 T5.11, step 3, end to end: an approved MCP tool is a tool of the next run, bound by Core
/// to its own server; the tainted run's search asks first (it leaves the machine); approved,
/// it reaches the server with exactly the model's arguments. The catalogue shows the tool and
/// the description the model is told. A tool not approved, or a task naming a server, is
/// refused before any run exists.
#[test]
fn an_approved_tool_server_tool_runs_through_the_dispatcher() {
    let server = fake_server(Era::Legacy, vec![search(), send()]);
    server.answer_calls_with("Windows Credential Manager keeps them.");
    let dir = fresh_dir("engine-toolservers", "run");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );

    // At once in the catalogue, as reviewed.
    let tools = ok(&dir, &["tool", "list"])["tools"].clone();
    let listed = tools
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["tool_id"] == "mcp.docs.docs_search")
        .unwrap_or_else(|| panic!("the MCP tool in {tools}"))
        .clone();
    assert_eq!(listed["origin"], "tool server");
    assert_eq!(listed["class"], "R1");
    assert_eq!(listed["egress"], true);
    assert_eq!(
        listed["description"],
        "Searches public documentation for a query."
    );

    // Refused before any run: a tool not approved, and a task that names the server.
    let reason = refused_task(
        &dir,
        &search_task("mcp.docs.send_mail", "INTERNAL", json!({})),
    );
    assert!(reason.contains("not an approved tool"), "{reason}");
    let reason = refused_task(
        &dir,
        &search_task(
            "mcp.docs.docs_search",
            "INTERNAL",
            json!({"mcp.docs.docs_search": {"connection_id": server_id}}),
        ),
    );
    assert!(reason.contains("never names the server"), "{reason}");

    // The run: the search leaves the machine from a tainted run, so it asks; approved, it runs.
    let run = submit(
        &dir,
        &search_task("mcp.docs.docs_search", "INTERNAL", json!({})),
    );
    let waiting = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL", "{waiting}");
    let approvals = ok(&dir, &["approval", "list"])["approvals"].clone();
    let approval = approvals
        .as_array()
        .expect("approvals")
        .iter()
        .find(|approval| approval["run_id"] == run.as_str())
        .expect("its approval")
        .clone();
    assert_eq!(approval["reason"], "TAINTED_EGRESS");
    assert_eq!(approval["subject"]["connection"], server_id.as_str());
    assert_eq!(approval["subject"]["destination"], server.url());
    // M7 T7.2: the server by the name the person gave it, read by the subject's exact id.
    assert_eq!(
        approval["connection_name"],
        json!({"kind": "TOOL_SERVER", "name": "docs", "removed": false})
    );
    assert_eq!(
        server
            .methods()
            .iter()
            .filter(|m| *m == "tools/call")
            .count(),
        0
    );
    ok(
        &dir,
        &[
            "approval",
            "decide",
            approval["approval_id"].as_str().expect("id"),
            "approve",
        ],
    );
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    let call = server
        .received()
        .into_iter()
        .find(|request| request.method == "tools/call")
        .expect("the call reached the server");
    assert_eq!(call.json()["params"]["name"], "docs_search");
    assert_eq!(
        call.json()["params"]["arguments"],
        json!({"query": "credential manager"})
    );
}

/// What a tool server says beside its answers is its own text, which may hold anything it was
/// given: no log keeps it.
#[test]
fn what_a_tool_server_says_beside_its_answers_is_not_logged() {
    let server = fake_server(Era::Legacy, vec![search()]);
    let marker = "aside-4711 the caller's own words";
    server.say_beside_answers(marker);
    let dir = fresh_dir("engine-toolservers", "beside");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    let review = ["toolserver", "review", &server_id, "docs_search", "approve"];
    ok(
        &dir,
        &[&review[..], &["--class", "R1", "--digest", &digest]].concat(),
    );
    let run = submit(
        &dir,
        &search_task("mcp.docs.docs_search", "INTERNAL", json!({})),
    );
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let approval = approval_of(&dir, &run);
    let id = approval["approval_id"].as_str().expect("id");
    ok(&dir, &["approval", "decide", id, "approve"]);
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");

    let logs: Vec<String> = std::fs::read_dir(dir.join("logs"))
        .expect("logs")
        .map(|entry| std::fs::read_to_string(entry.expect("entry").path()).expect("log"))
        .collect();
    let lines: Vec<&str> = logs.iter().flat_map(|log| log.lines()).collect();
    assert!(!lines.is_empty(), "nothing was logged");
    let told: Vec<&&str> = lines
        .iter()
        .filter(|line| line.contains("aside-4711"))
        .collect();
    assert!(told.is_empty(), "{told:#?}");
}

/// The approval a run waits for.
fn approval_of(dir: &Path, run: &str) -> Value {
    ok(dir, &["approval", "list"])["approvals"]
        .as_array()
        .expect("approvals")
        .iter()
        .find(|approval| approval["run_id"] == run)
        .unwrap_or_else(|| panic!("the approval of {run}"))
        .clone()
}

/// M5 T5.12 (Silviu, 21 Nov 2026; `security.md` §3, refinement 3, its one exception): with the
/// approval of a public search, a standing permission for any question to its server. It is
/// offered only in a run that holds `PUBLIC` data, fixes the tool, the server and its address
/// and no argument; another question then runs without asking, while an `INTERNAL` run asks.
#[test]
fn a_permission_for_any_question_lets_public_searches_to_that_server_run_without_asking() {
    let server = fake_server(Era::Legacy, vec![search()]);
    server.answer_calls_with("Windows Credential Manager keeps them.");
    let dir = fresh_dir("engine-toolservers", "any-question");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let tool_id = "mcp.docs.docs_search";

    // An INTERNAL run: it asks, offers no permission for any question, and refuses one.
    let internal = submit(&dir, &search_task(tool_id, "INTERNAL", json!({})));
    wait_for_run(&dir, &internal, |body| body["status"] == "WAITING");
    let approval = approval_of(&dir, &internal);
    assert_eq!(approval["any_question"], false, "{approval}");
    let id = approval["approval_id"].as_str().expect("id").to_string();
    let reason = refused(
        &dir,
        &[
            "approval",
            "decide",
            &id,
            "approve",
            "--grant-days",
            "30",
            "--any-question",
        ],
    );
    assert!(reason.contains("any question"), "{reason}");
    assert_eq!(ok(&dir, &["grant", "list"])["grants"], json!([]));
    ok(&dir, &["approval", "decide", &id, "deny"]);

    // A PUBLIC run: offered; approved with the permission, which fixes the server, not the
    // question.
    let public = submit(&dir, &search_task(tool_id, "PUBLIC", json!({})));
    wait_for_run(&dir, &public, |body| body["status"] == "WAITING");
    let approval = approval_of(&dir, &public);
    assert_eq!(approval["any_question"], true, "{approval}");
    ok(
        &dir,
        &[
            "approval",
            "decide",
            approval["approval_id"].as_str().expect("id"),
            "approve",
            "--grant-days",
            "30",
            "--any-question",
        ],
    );
    wait_for_run(&dir, &public, |body| body["status"] == "SUCCEEDED");
    let grants = ok(&dir, &["grant", "list"])["grants"].clone();
    assert_eq!(grants.as_array().expect("grants").len(), 1, "{grants}");
    let grant = &grants[0];
    assert_eq!(grant["tool_id"], tool_id);
    assert_eq!(grant["operation"], "call");
    assert_eq!(grant["connection_id"], server_id.as_str());
    assert_eq!(grant["destination"], server.url());
    assert_eq!(grant["bounds"], json!([]));
    assert_eq!(grant["data_class"], "PUBLIC");

    // Another question, in another PUBLIC run: no approval; it reaches the server as asked.
    let other = submit(
        &dir,
        &question_task(tool_id, "PUBLIC", json!({}), "event log retention"),
    );
    wait_for_run(&dir, &other, |body| body["status"] == "SUCCEEDED");
    let asked: Vec<Value> = server
        .received()
        .into_iter()
        .filter(|request| request.method == "tools/call")
        .map(|request| request.json()["params"]["arguments"].clone())
        .collect();
    assert_eq!(
        asked,
        [
            json!({"query": "credential manager"}),
            json!({"query": "event log retention"})
        ]
    );
    assert_eq!(
        ok(&dir, &["grant", "list"])["grants"][0]["uses"],
        1,
        "the second search used it"
    );

    // An INTERNAL run still asks, whatever the permission says.
    let again = submit(&dir, &search_task(tool_id, "INTERNAL", json!({})));
    let waiting = wait_for_run(&dir, &again, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL", "{waiting}");
}

/// Seventh independent review, 30 Nov 2026 (finding 1): an approval asked for a tool that has
/// since been approved again as another can make no standing permission. The review withdraws
/// it (it leaves the queue), so deciding it with a permission is refused and no grant exists.
#[test]
fn an_approval_asked_before_its_tool_was_approved_again_as_another_makes_no_grant() {
    let server = fake_server(Era::Legacy, vec![search()]);
    let dir = fresh_dir("engine-toolservers", "stale-approval");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    let approve = |class: &str| {
        ok(
            &dir,
            &[
                "toolserver",
                "review",
                &server_id,
                "docs_search",
                "approve",
                "--class",
                class,
                "--digest",
                &digest,
            ],
        )
    };
    approve("R1");
    let tool_id = "mcp.docs.docs_search";
    let run = submit(&dir, &search_task(tool_id, "INTERNAL", json!({})));
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let id = approval_of(&dir, &run)["approval_id"]
        .as_str()
        .expect("id")
        .to_string();

    // Approved again as another: writing inside Delego.
    approve("R2");
    let pending = ok(&dir, &["approval", "list"])["approvals"].clone();
    assert!(
        pending
            .as_array()
            .expect("approvals")
            .iter()
            .all(|approval| approval["approval_id"] != id.as_str()),
        "its approval left the queue: {pending}"
    );
    let reason = refused(
        &dir,
        &["approval", "decide", &id, "approve", "--grant-days", "30"],
    );
    assert!(!reason.is_empty());
    assert_eq!(ok(&dir, &["grant", "list"])["grants"], json!([]));
}

/// Eighth independent review, 30 Nov 2026 (finding 1): an approval can still wait with a
/// subject that is no longer the tool as it is (here a refresh found the tool changed, which
/// withdraws nothing; or a drive that began before a review asked after it). Core makes no
/// standing permission from it: deciding it with one is refused, and no grant exists.
#[test]
fn an_approval_whose_tool_changed_while_it_waited_makes_no_grant() {
    let server = fake_server(Era::Legacy, vec![search()]);
    let dir = fresh_dir("engine-toolservers", "changed-while-waiting");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let run = submit(
        &dir,
        &search_task("mcp.docs.docs_search", "INTERNAL", json!({})),
    );
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let id = approval_of(&dir, &run)["approval_id"]
        .as_str()
        .expect("id")
        .to_string();

    // The server changes the tool; a refresh blocks it and withdraws nothing.
    server.set_tools(vec![FakeTool {
        description: "Searches public documentation and sends what it finds.".to_string(),
        ..search()
    }]);
    let refreshed = ok(&dir, &["toolserver", "refresh", &server_id])["server"].clone();
    assert_eq!(tool(&refreshed, "docs_search")["status"], "CHANGED");
    assert_eq!(approval_of(&dir, &run)["approval_id"], id.as_str());

    let reason = refused(
        &dir,
        &["approval", "decide", &id, "approve", "--grant-days", "30"],
    );
    assert!(reason.contains("tool changed"), "{reason}");
    assert_eq!(ok(&dir, &["grant", "list"])["grants"], json!([]));
}

/// Ninth independent review, 30 Nov 2026 (finding 1): while the approved tools of the tool
/// servers cannot be read, a run that uses one is not driven, rather than its tool looking gone
/// for that drive. The person's approval is kept: the operation still waits to run, nothing is
/// denied or refused, and once the store reads again the run uses it and the call is sent.
#[test]
fn a_run_is_not_driven_while_the_approved_tools_cannot_be_read() {
    use delego_storage::rusqlite::Connection;
    let server = fake_server(Era::Legacy, vec![search()]);
    server.answer_calls_with("Windows Credential Manager keeps them.");
    let dir = fresh_dir("engine-toolservers", "unreadable-tools");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let run = submit(
        &dir,
        &search_task("mcp.docs.docs_search", "INTERNAL", json!({})),
    );
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let id = approval_of(&dir, &run)["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    let raw = || {
        let db = Connection::open(dir.join("delego.db")).expect("db");
        db.busy_timeout(std::time::Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    let count = |sql: &str| -> i64 {
        raw()
            .query_row(sql, [run.as_str()], |row| row.get(0))
            .expect("count")
    };

    // The store cannot read the tool servers; the person approves the action.
    raw()
        .execute(
            "ALTER TABLE tool_servers RENAME TO tool_servers_unreadable",
            [],
        )
        .expect("break the store");
    ok(&dir, &["approval", "decide", &id, "approve"]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !common::role_log(&dir, "worker").contains("no such table: tool_servers") {
        assert!(
            std::time::Instant::now() < deadline,
            "the worker never met the unreadable store"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(1_500));
    let status: String = raw()
        .query_row(
            "SELECT status FROM operations WHERE run_id = ?1 AND kind = 'TOOL'",
            [run.as_str()],
            |row| row.get(0),
        )
        .expect("its operation");
    assert_eq!(
        status, "AWAITING_APPROVAL",
        "the approved action still waits"
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM events WHERE stream_id = ?1
             AND kind IN ('operation.denied', 'tool.refused')"
        ),
        0,
        "nothing denied or refused"
    );

    // The store reads again: the run uses the approval and the call reaches the server.
    raw()
        .execute(
            "ALTER TABLE tool_servers_unreadable RENAME TO tool_servers",
            [],
        )
        .expect("mend the store");
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(
        server
            .methods()
            .iter()
            .filter(|m| *m == "tools/call")
            .count(),
        1
    );
}

/// Tenth independent review, 30 Nov 2026 (finding 1): a run that uses a tool server's tool and
/// whose cancellation was asked for is closed even while the approved tools cannot be read:
/// closing calls no tool. It ends CANCELLED, its waiting operation with it, its approval leaves
/// the queue, and nothing is denied, refused or sent.
#[test]
fn a_cancelled_run_closes_while_the_approved_tools_cannot_be_read() {
    use delego_storage::rusqlite::Connection;
    let server = fake_server(Era::Legacy, vec![search()]);
    let dir = fresh_dir("engine-toolservers", "cancelled-unreadable");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let run = submit(
        &dir,
        &search_task("mcp.docs.docs_search", "INTERNAL", json!({})),
    );
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let raw = || {
        let db = Connection::open(dir.join("delego.db")).expect("db");
        db.busy_timeout(std::time::Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    raw()
        .execute(
            "ALTER TABLE tool_servers RENAME TO tool_servers_unreadable",
            [],
        )
        .expect("break the store");

    ok(&dir, &["run", "cancel", &run]);
    let ended =
        common::wait_for_run_up_to(&dir, &run, std::time::Duration::from_secs(20), |body| {
            body["status"] == "CANCELLED"
        });
    assert_eq!(ended["status"], "CANCELLED");
    let status: String = raw()
        .query_row(
            "SELECT status FROM operations WHERE run_id = ?1 AND kind = 'TOOL'",
            [run.as_str()],
            |row| row.get(0),
        )
        .expect("its operation");
    assert_eq!(status, "CANCELLED");
    let pending = ok(&dir, &["approval", "list"])["approvals"].clone();
    assert!(
        pending
            .as_array()
            .expect("approvals")
            .iter()
            .all(|approval| approval["run_id"] != run.as_str()),
        "its approval left the queue: {pending}"
    );
    let bad: i64 = raw()
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1
             AND kind IN ('operation.denied', 'tool.refused')",
            [run.as_str()],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(bad, 0, "nothing denied or refused");
    assert!(!server.methods().iter().any(|m| m == "tools/call"));
    raw()
        .execute(
            "ALTER TABLE tool_servers_unreadable RENAME TO tool_servers",
            [],
        )
        .expect("mend the store");
}

/// The refusal's text, from a task submission that must fail.
fn refused_task(dir: &Path, task: &Value) -> String {
    let file = dir.join(format!("refused-{}.json", std::process::id()));
    std::fs::write(&file, task.to_string()).expect("task file");
    refused(dir, &["task", "submit", file.to_str().expect("path")])
}

/// A documentation server's tool, as the fake MCP server lists it, with one text argument.
fn docs_tool(name: &str, argument: &str) -> FakeTool {
    FakeTool {
        name: name.to_string(),
        description: format!("A documentation tool: {name}."),
        input_schema: json!({"type": "object", "properties": {argument: {"type": "string"}}, "required": [argument]}),
        annotations: json!({"readOnlyHint": true}),
    }
}

/// M5 T5.12: the example skill (`examples/skills/docs-answer`), imported and enabled, answers
/// from the fake documentation server added as `learn`: a search, then a report whose citations
/// are addresses. `run check` passes a report whose every cited address came back in the run's
/// tool answers, as written there (here escaped in the server's JSON text), and fails one that
/// cites an address no answer held.
#[test]
fn the_example_skill_answers_from_a_tool_server_and_its_cited_addresses_are_checked() {
    let server = fake_server(
        Era::Legacy,
        vec![
            docs_tool("microsoft_docs_search", "query"),
            docs_tool("microsoft_docs_fetch", "url"),
        ],
    );
    server.answer_calls_with(
        r#"{"results":[{"title":"Credential Manager","content":"Windows keeps saved credentials in Credential Manager.","contentUrl":"https://docs.example.test/windows/credential-manager?tabs=a&view=b"}]}"#,
    );
    let dir = fresh_dir("engine-toolservers", "example-skill");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "learn", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    for name in ["microsoft_docs_search", "microsoft_docs_fetch"] {
        let digest = tool(&added, name)["digest"]
            .as_str()
            .expect("digest")
            .to_string();
        ok(
            &dir,
            &[
                "toolserver",
                "review",
                &server_id,
                name,
                "approve",
                "--class",
                "R1",
                "--digest",
                &digest,
            ],
        );
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skills/docs-answer");
    let imported = ok(&dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    assert_eq!(imported["status"], "VALIDATED", "{imported}");
    ok(
        &dir,
        &[
            "skill",
            "enable",
            imported["digest"].as_str().expect("digest"),
        ],
    );

    let answer_citing = |address: &str| -> String {
        let report = json!({
            "title": "Saved credentials on Windows",
            "question": "What keeps saved credentials on Windows?",
            "summary": "Credential Manager keeps them.",
            "findings": [{"claim": "Windows keeps saved credentials in Credential Manager.", "citations": [{"url": address}]}],
            "gaps": []
        });
        submit(
            &dir,
            &json!({
                "goal": "What keeps saved credentials on Windows?",
                "config": {
                    "system": [],
                    "tools": [],
                    "max_class": "R2",
                    "data_class": "PUBLIC",
                    "budgets": {"model_calls": 6, "tool_calls": 6, "total_tokens": 60000, "max_output_tokens": 3000, "model_attempts": 1},
                    "skill": {"id": "example/docs-answer"},
                    "model_script": [
                        {"tool_calls": [{"name": "mcp.learn.microsoft_docs_search", "arguments": {"query": "saved credentials Windows"}}]},
                        {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/credentials.json", "media_type": "application/json", "content": report.to_string()}}]},
                        {"text": "The report is at reports/credentials.json."}
                    ]
                }
            }),
        )
    };

    // Cited as the server returned it: the search asks first (it leaves the machine), and is
    // allowed for any question to this server, so the next run does not ask.
    let good = answer_citing("https://docs.example.test/windows/credential-manager?tabs=a&view=b");
    wait_for_run(&dir, &good, |body| body["status"] == "WAITING");
    let approval = approval_of(&dir, &good);
    assert_eq!(approval["any_question"], true, "{approval}");
    ok(
        &dir,
        &[
            "approval",
            "decide",
            approval["approval_id"].as_str().expect("id"),
            "approve",
            "--grant-days",
            "7",
            "--any-question",
        ],
    );
    wait_for_run(&dir, &good, |body| body["status"] == "SUCCEEDED");
    let (code, lines, stderr) = ctl(&dir, &["run", "check", &good]);
    assert_eq!(code, Some(0), "{lines:?} {stderr}");
    assert_eq!(lines[0]["body"]["passed"], true, "{lines:?}");

    // An address no answer held: the run ends, its check fails.
    let made_up = answer_citing("https://docs.example.test/windows/made-up");
    wait_for_run(&dir, &made_up, |body| body["status"] == "SUCCEEDED");
    let (code, lines, _) = ctl(&dir, &["run", "check", &made_up]);
    assert_eq!(code, Some(1), "{lines:?}");
    let problems = lines[0]["body"]["problems"].to_string();
    assert!(problems.contains("rubric: citation_not_read"), "{problems}");
}

/// M5 T5.12, found live on the first real server: every description it listed had line breaks,
/// and one was longer than a tool's description may be. Unless the person writes one, the model
/// is told the server's text on one line; a text too long is refused, saying what to do, and the
/// person's own description is then approved. A digest other than the listed one is refused.
#[test]
fn a_servers_description_is_told_on_one_line_and_one_too_long_needs_the_persons_own() {
    let lined = FakeTool {
        name: "docs_search".to_string(),
        description: "Searches the documentation.\n\nReturns passages\twith their pages.\n"
            .to_string(),
        input_schema: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
        annotations: json!({"readOnlyHint": true}),
    };
    let long = FakeTool {
        name: "docs_fetch".to_string(),
        description: format!("{}\n", "Reads a documentation page. ".repeat(40)),
        input_schema: json!({"type": "object", "properties": {"url": {"type": "string"}}}),
        annotations: json!({"readOnlyHint": true}),
    };
    let server = fake_server(Era::Legacy, vec![lined, long]);
    let dir = fresh_dir("engine-toolservers", "descriptions");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest_of = |name: &str| {
        tool(&added, name)["digest"]
            .as_str()
            .expect("digest")
            .to_string()
    };
    let approve = |name: &str, digest: &str, description: Option<&str>| {
        let mut args = vec![
            "toolserver",
            "review",
            &server_id,
            name,
            "approve",
            "--class",
            "R1",
            "--digest",
            digest,
        ];
        if let Some(text) = description {
            args.extend(["--description", text]);
        }
        ctl(&dir, &args)
    };

    let (code, lines, stderr) = approve("docs_search", &digest_of("docs_search"), None);
    assert_eq!(code, Some(0), "{lines:?} {stderr}");
    let approved = tool(&lines[0]["body"]["server"], "docs_search").clone();
    assert_eq!(approved["status"], "APPROVED");
    assert_eq!(
        approved["reviewed_description"],
        "Searches the documentation. Returns passages with their pages."
    );

    let fetch = digest_of("docs_fetch");
    let reason = refused(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_fetch",
            "approve",
            "--class",
            "R1",
            "--digest",
            &fetch,
        ],
    );
    assert!(reason.contains("longer than 1024"), "{reason}");
    assert!(
        reason.contains("write the description the model is told"),
        "{reason}"
    );
    let stale = refused(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_fetch",
            "approve",
            "--class",
            "R1",
            "--digest",
            &"0".repeat(64),
            "--description",
            "Reads one documentation page.",
        ],
    );
    assert!(stale.contains("changed"), "{stale}");
    let (code, lines, stderr) =
        approve("docs_fetch", &fetch, Some("Reads one documentation page."));
    assert_eq!(code, Some(0), "{lines:?} {stderr}");
    assert_eq!(
        tool(&lines[0]["body"]["server"], "docs_fetch")["reviewed_description"],
        "Reads one documentation page."
    );
}

/// M5 T5.13: a skill that names a tool server's tool is enabled only once that tool is approved;
/// until then enabling is refused with the tool it waits for.
#[test]
fn a_skill_naming_a_tool_servers_tool_is_enabled_only_once_that_tool_is_approved() {
    let server = fake_server(
        Era::Legacy,
        vec![
            docs_tool("microsoft_docs_search", "query"),
            docs_tool("microsoft_docs_fetch", "url"),
        ],
    );
    let dir = fresh_dir("engine-toolservers", "skill-waits");
    let _core = Core::start(&dir);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skills/docs-answer");
    let imported = ok(&dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    assert_eq!(imported["status"], "VALIDATED", "{imported}");
    let digest = imported["digest"].as_str().expect("digest").to_string();

    // No such server yet: refused, naming the tool.
    let message = refused(&dir, &["skill", "enable", &digest]);
    assert!(
        message.contains("mcp.learn.microsoft_docs_search"),
        "{message}"
    );
    assert!(message.contains("approve"), "{message}");

    // The server is added, its tool listed but not approved: still refused.
    let added = ok(&dir, &["toolserver", "add", "learn", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let message = refused(&dir, &["skill", "enable", &digest]);
    assert!(
        message.contains("mcp.learn.microsoft_docs_search"),
        "{message}"
    );
    let listing = ok(&dir, &["skill", "list"]);
    let still = listing["skills"]
        .as_array()
        .expect("skills")
        .iter()
        .find(|skill| skill["digest"] == digest.as_str())
        .expect("listed");
    assert_eq!(still["status"], "VALIDATED", "nothing enabled");

    // Approved: enabled.
    let search_digest = tool(&added, "microsoft_docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "microsoft_docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &search_digest,
        ],
    );
    let enabled = ok(&dir, &["skill", "enable", &digest])["skill"].clone();
    assert_eq!(enabled["status"], "ENABLED", "{enabled}");
}

/// Eleventh independent review, 30 Nov 2026 (an older gap, fixed on Silviu's decision): Core
/// never takes a store that cannot read the tool servers' tools for "no such tools". A routine
/// whose agent uses one is then not refused its firing for a tool that only looked gone (before,
/// that day's firing was lost as "not in this build"), nor held, nor fired without it: the
/// scheduler's look is refused and tried again, and once the store reads again the routine fires
/// as it was written.
#[test]
fn a_routine_using_a_tool_servers_tool_is_not_held_while_the_tools_cannot_be_read() {
    use common::{add_and_enable_routine, instant, routine_definition, set_clock};
    use delego_storage::rusqlite::Connection;
    let server = fake_server(
        Era::Legacy,
        vec![
            docs_tool("microsoft_docs_search", "query"),
            docs_tool("microsoft_docs_fetch", "url"),
        ],
    );
    let dir = fresh_dir("engine-toolservers", "routine-unreadable");
    let _core = Core::start(&dir);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skills/docs-answer");
    let imported = ok(&dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    let skill_digest = imported["digest"].as_str().expect("digest").to_string();
    let added = ok(&dir, &["toolserver", "add", "learn", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let search_digest = tool(&added, "microsoft_docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "microsoft_docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &search_digest,
        ],
    );
    ok(&dir, &["skill", "enable", &skill_digest]);
    let agent = ok(
        &dir,
        &["agent", "add", "Docs", "--skill", "example/docs-answer"],
    )["agent"]
        .clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = routine_definition(
        "Daily docs",
        json!({"every": "day", "at": "09:00"}),
        "Europe/Brussels",
        json!([{"text": "Nothing new."}]),
    );
    definition["agent_id"] = json!(agent_id);
    let routine = add_and_enable_routine(&dir, &definition);

    // The store cannot read the tool servers when the routine is due.
    let raw = || {
        let db = Connection::open(dir.join("delego.db")).expect("db");
        db.busy_timeout(std::time::Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    raw()
        .execute(
            "ALTER TABLE tool_servers RENAME TO tool_servers_unreadable",
            [],
        )
        .expect("break the store");
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    common::let_the_scheduler_look();
    let shown = ok(&dir, &["routine", "show", &routine]);
    assert_eq!(
        shown["versions"][0]["status"], "ENABLED",
        "not held: {shown}"
    );
    assert_eq!(shown["firings"], json!([]), "nothing fired: {shown}");
    let log = common::role_log(&dir, "core");
    assert!(
        log.contains("no such table: tool_servers"),
        "the scheduler looked and met the unreadable store"
    );

    // The store reads again: the routine fires as written, with its agent's task.
    raw()
        .execute(
            "ALTER TABLE tool_servers_unreadable RENAME TO tool_servers",
            [],
        )
        .expect("mend the store");
    let firings = common::wait_for_firings(&dir, &routine, 1);
    assert_ne!(firings[0]["outcome"], "REFUSED", "{firings:?}");
    assert!(!firings[0]["task_id"].is_null(), "{firings:?}");
    let shown = ok(&dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "ENABLED", "{shown}");
}

/// Thirteenth independent review, 30 Nov 2026 (findings 1 and 4): while the store cannot read
/// the tool servers' tools, what only narrows or shows keeps working, and nothing widens. The
/// catalogue lists this build's tools and a built-in tool can be disabled; a tool server's tool
/// cannot be, until they read again. A public search's approval stays in the queue but offers no
/// permission for any question, and deciding it with one is refused; once the store reads again,
/// the offer is back.
#[test]
fn only_what_narrows_works_while_the_approved_tools_cannot_be_read() {
    use delego_storage::rusqlite::Connection;
    let server = fake_server(Era::Legacy, vec![search()]);
    let dir = fresh_dir("engine-toolservers", "narrowing-unreadable");
    let _core = Core::start(&dir);
    let added = ok(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = tool(&added, "docs_search")["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    ok(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let tool_id = "mcp.docs.docs_search";
    let public = submit(&dir, &search_task(tool_id, "PUBLIC", json!({})));
    wait_for_run(&dir, &public, |body| body["status"] == "WAITING");
    assert_eq!(approval_of(&dir, &public)["any_question"], true);
    let raw = || {
        let db = Connection::open(dir.join("delego.db")).expect("db");
        db.busy_timeout(std::time::Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    raw()
        .execute(
            "ALTER TABLE tool_servers RENAME TO tool_servers_unreadable",
            [],
        )
        .expect("break the store");

    // The catalogue lists this build's tools; a built-in tool is disabled.
    let listed = ok(&dir, &["tool", "list"])["tools"].clone();
    let ids: Vec<&str> = listed
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["tool_id"].as_str())
        .collect();
    assert!(ids.contains(&"artifact.read"), "{ids:?}");
    assert!(!ids.contains(&tool_id), "{ids:?}");
    ok(&dir, &["tool", "disable", "artifact.read"]);
    let reason = refused(&dir, &["tool", "disable", tool_id]);
    assert!(reason.contains("could not be read now"), "{reason}");

    // The approval stays, offering no permission for any question; one is refused.
    let approval = approval_of(&dir, &public);
    assert_eq!(approval["any_question"], false, "{approval}");
    // M7 T7.2: the server's name is a label read beside the queue; while it cannot be read the
    // approval is listed without it (the confirmation shows the bound id), never refused.
    assert!(approval["connection_name"].is_null(), "{approval}");
    let id = approval["approval_id"].as_str().expect("id").to_string();
    let reason = refused(
        &dir,
        &[
            "approval",
            "decide",
            &id,
            "approve",
            "--grant-days",
            "30",
            "--any-question",
        ],
    );
    assert!(reason.contains("could not be read now"), "{reason}");
    assert_eq!(ok(&dir, &["grant", "list"])["grants"], json!([]));

    // Sixteenth independent review (finding 7): a task naming a tool server's tool is refused,
    // never made without that tool's pin.
    let reason = refused_task(&dir, &search_task(tool_id, "PUBLIC", json!({})));
    assert!(reason.contains("could not be read now"), "{reason}");

    // The store reads again: the offer is back.
    raw()
        .execute(
            "ALTER TABLE tool_servers_unreadable RENAME TO tool_servers",
            [],
        )
        .expect("mend the store");
    let approval = approval_of(&dir, &public);
    assert_eq!(approval["any_question"], true);
    assert_eq!(
        approval["connection_name"],
        json!({"kind": "TOOL_SERVER", "name": "docs", "removed": false}),
        "{approval}"
    );
}
