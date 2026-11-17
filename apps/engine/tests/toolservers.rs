//! Tool servers through `ctl` (M5 T5.11, step 2; `security.md` §10), with real processes and
//! the fake MCP server: a server added (in a development build, as ADR-012's amendment allows
//! `ctl`), its tools listed for review with the server's own text kept as data, a tool approved
//! for its exact digest with its schema closed, a tool whose schema Delego cannot check
//! refused, a tool refused by the person, a changed tool blocked after a refresh, and the
//! server removed.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir};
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
