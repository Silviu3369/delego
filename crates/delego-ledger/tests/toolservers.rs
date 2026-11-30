//! Tool servers and their tools' reviews (M5 T5.11, step 2; `security.md` §10): a server is a
//! connection the person adds; each tool it lists waits for the person's review; a tool is
//! usable only while the server lists it with the digest it was approved for; every change is
//! an event on the workspace stream.

use delego_domain::{
    Clock, ConnectionId, EventId, Locality, SideEffectClass, SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{
    LedgerError, ListedTool, NewToolServer, ReviewDecision, StreamId, ToolApproval, ToolStatus,
    add_tool_server, approved_tools, create_workspace, refresh_tool_server, remove_tool_server,
    review_tool, tool_server, tool_servers, verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const LATER: Timestamp = Timestamp::from_unix_millis(1_793_500_060_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "toolservers-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    (database, path, workspace)
}

fn listed(name: &str, digest: &str) -> ListedTool {
    ListedTool {
        name: name.to_string(),
        description: format!("The {name} tool."),
        input_schema: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
        annotations: json!({"readOnlyHint": true}),
        digest: digest.to_string(),
    }
}

fn server(name: &str, tools: Vec<ListedTool>) -> NewToolServer {
    NewToolServer {
        id: ConnectionId::new(&mut SystemIds),
        name: name.to_string(),
        url: "https://tools.example.test/mcp".to_string(),
        locality: Locality::Remote,
        label: "Example docs".to_string(),
        protocol_version: "2025-06-18".to_string(),
        tools,
    }
}

fn approval(digest: &str) -> ToolApproval {
    ToolApproval {
        digest: digest.to_string(),
        class: SideEffectClass::R1,
        egress: true,
        schema: json!({"type": "object", "properties": {"query": {"type": "string"}}, "additionalProperties": false}),
        description: "Searches the example documentation.".to_string(),
    }
}

fn status_of(database: &Database, id: &str, tool: &str) -> ToolStatus {
    let reader = database.reader().expect("reader");
    tool_server(&reader, id)
        .expect("read")
        .expect("server")
        .tools
        .into_iter()
        .find(|listed| listed.name == tool)
        .expect("tool")
        .status
}

fn usable(database: &Database) -> Vec<String> {
    let reader = database.reader().expect("reader");
    approved_tools(&reader)
        .expect("approved")
        .into_iter()
        .map(|(server, tool)| format!("{}/{}", server.name, tool.name))
        .collect()
}

/// The workspace stream's events: kind and payload.
fn workspace_events(path: &Path, workspace: WorkspaceId) -> Vec<(String, Value)> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare(
            "SELECT e.kind, p.body FROM events e LEFT JOIN payloads p ON p.id = e.id
             WHERE e.stream_id = ?1 ORDER BY e.seq",
        )
        .expect("query");
    statement
        .query_map([workspace.to_string()], |r| {
            let body: Option<Vec<u8>> = r.get(1)?;
            Ok((
                r.get::<_, String>(0)?,
                body.map(|bytes| serde_json::from_slice(&bytes).expect("json"))
                    .unwrap_or(Value::Null),
            ))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("events")
}

#[test]
fn a_tool_server_is_added_with_its_tools_unreviewed_and_an_event() {
    let (database, path, workspace) = workspace("add");
    let added = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1"), listed("fetch", "f1")]),
        event(),
        NOW,
    )
    .expect("added");
    assert_eq!(added.name, "docs");
    assert_eq!(added.label, "Example docs");
    assert_eq!(added.locality, Locality::Remote);
    assert_eq!(added.tools.len(), 2);
    assert!(
        added
            .tools
            .iter()
            .all(|tool| tool.status == ToolStatus::Unreviewed && tool.approval.is_none())
    );
    assert!(
        usable(&database).is_empty(),
        "nothing is usable before a review"
    );
    let events = workspace_events(&path, workspace);
    let (kind, payload) = events.last().expect("event");
    assert_eq!(kind, "tool_server.added");
    assert_eq!(payload["name"], "docs");
    assert_eq!(payload["url"], "https://tools.example.test/mcp");
    assert_eq!(
        payload["tools"],
        json!([{"name": "fetch", "digest": "f1"}, {"name": "search", "digest": "d1"}])
    );
    verify_chain(
        &database.reader().expect("reader"),
        &StreamId::Workspace(workspace),
    )
    .expect("chain");
}

#[test]
fn a_tool_is_approved_only_for_the_digest_it_is_listed_with() {
    let (database, path, workspace) = workspace("approve");
    let id = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1")]),
        event(),
        NOW,
    )
    .expect("added")
    .id;
    // A review of another version than the one listed now is refused, and changes nothing.
    let stale = review_tool(
        &database,
        workspace,
        &id,
        "search",
        ReviewDecision::Approve(approval("d0")),
        event(),
        LATER,
    );
    assert!(matches!(stale, Err(LedgerError::ToolChanged)), "{stale:?}");
    assert_eq!(status_of(&database, &id, "search"), ToolStatus::Unreviewed);

    let reviewed = review_tool(
        &database,
        workspace,
        &id,
        "search",
        ReviewDecision::Approve(approval("d1")),
        event(),
        LATER,
    )
    .expect("approved");
    let tool = &reviewed.tools[0];
    assert_eq!(tool.status, ToolStatus::Approved);
    let approved = tool.approval.as_ref().expect("approval");
    assert_eq!(approved.class, SideEffectClass::R1);
    assert!(approved.egress);
    assert_eq!(approved.description, "Searches the example documentation.");
    assert_eq!(approved.schema["additionalProperties"], false);
    assert_eq!(tool.reviewed_at, Some(LATER));
    assert_eq!(usable(&database), ["docs/search"]);
    let (kind, payload) = workspace_events(&path, workspace).pop().expect("event");
    assert_eq!(kind, "tool.reviewed");
    assert_eq!(payload["decision"], "APPROVE");
    assert_eq!(payload["digest"], "d1");
    assert_eq!(payload["class"], "R1");

    // A tool of an unknown server, or a tool the server does not list, is not reviewed.
    let unknown_server = review_tool(
        &database,
        workspace,
        "no-such-server",
        "search",
        ReviewDecision::Approve(approval("d1")),
        event(),
        LATER,
    );
    assert!(
        matches!(unknown_server, Err(LedgerError::UnknownToolServer)),
        "{unknown_server:?}"
    );
    let unknown_tool = review_tool(
        &database,
        workspace,
        &id,
        "nothing",
        ReviewDecision::Approve(approval("d1")),
        event(),
        LATER,
    );
    assert!(
        matches!(unknown_tool, Err(LedgerError::UnknownTool)),
        "{unknown_tool:?}"
    );
}

#[test]
fn a_refresh_blocks_a_changed_tool_marks_a_vanished_one_and_lists_a_new_one_unreviewed() {
    let (database, path, workspace) = workspace("refresh");
    let id = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1"), listed("fetch", "f1")]),
        event(),
        NOW,
    )
    .expect("added")
    .id;
    for (tool, digest) in [("search", "d1"), ("fetch", "f1")] {
        review_tool(
            &database,
            workspace,
            &id,
            tool,
            ReviewDecision::Approve(approval(digest)),
            event(),
            NOW,
        )
        .expect("approved");
    }
    assert_eq!(usable(&database), ["docs/fetch", "docs/search"]);

    // search changed, fetch is gone, code is new.
    let refreshed = refresh_tool_server(
        &database,
        workspace,
        &id,
        "2025-06-18",
        "Example docs",
        vec![listed("search", "d2"), listed("code", "c1")],
        event(),
        LATER,
    )
    .expect("refreshed");
    assert_eq!(refreshed.checked_at, Some(LATER));
    assert_eq!(status_of(&database, &id, "search"), ToolStatus::Changed);
    assert_eq!(status_of(&database, &id, "fetch"), ToolStatus::Gone);
    assert_eq!(status_of(&database, &id, "code"), ToolStatus::Unreviewed);
    assert!(
        usable(&database).is_empty(),
        "nothing changed or gone is usable"
    );
    let (kind, payload) = workspace_events(&path, workspace).pop().expect("event");
    assert_eq!(kind, "tool_server.refreshed");
    assert_eq!(payload["changed"], json!(["search"]));
    assert_eq!(payload["gone"], json!(["fetch"]));
    assert_eq!(payload["new"], json!(["code"]));

    // The approved version back, as it was: usable again, for that digest only.
    refresh_tool_server(
        &database,
        workspace,
        &id,
        "2025-06-18",
        "Example docs",
        vec![
            listed("search", "d1"),
            listed("fetch", "f1"),
            listed("code", "c1"),
        ],
        event(),
        LATER,
    )
    .expect("refreshed");
    assert_eq!(usable(&database), ["docs/fetch", "docs/search"]);

    // A changed tool reviewed again for its new version.
    refresh_tool_server(
        &database,
        workspace,
        &id,
        "2025-06-18",
        "Example docs",
        vec![listed("search", "d2")],
        event(),
        LATER,
    )
    .expect("refreshed");
    review_tool(
        &database,
        workspace,
        &id,
        "search",
        ReviewDecision::Approve(approval("d2")),
        event(),
        LATER,
    )
    .expect("approved again");
    assert_eq!(usable(&database), ["docs/search"]);
}

#[test]
fn a_refused_tool_stays_refused_and_a_removed_server_keeps_its_record() {
    let (database, path, workspace) = workspace("remove");
    let id = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1"), listed("send", "s1")]),
        event(),
        NOW,
    )
    .expect("added")
    .id;
    review_tool(
        &database,
        workspace,
        &id,
        "send",
        ReviewDecision::Refuse,
        event(),
        NOW,
    )
    .expect("refused");
    review_tool(
        &database,
        workspace,
        &id,
        "search",
        ReviewDecision::Approve(approval("d1")),
        event(),
        NOW,
    )
    .expect("approved");
    refresh_tool_server(
        &database,
        workspace,
        &id,
        "2025-06-18",
        "Example docs",
        vec![listed("search", "d1"), listed("send", "s1")],
        event(),
        LATER,
    )
    .expect("refreshed");
    assert_eq!(status_of(&database, &id, "send"), ToolStatus::Refused);
    assert_eq!(usable(&database), ["docs/search"]);

    let removed = remove_tool_server(&database, workspace, &id, event(), LATER).expect("removed");
    assert_eq!(removed.removed_at, Some(LATER));
    assert!(
        usable(&database).is_empty(),
        "a removed server's tools are not usable"
    );
    let reader = database.reader().expect("reader");
    assert!(
        tool_servers(&reader).expect("list").is_empty(),
        "only active servers are listed"
    );
    assert!(
        tool_server(&reader, &id).expect("read").is_some(),
        "its record stays"
    );
    drop(reader);
    assert!(matches!(
        remove_tool_server(&database, workspace, &id, event(), LATER),
        Err(LedgerError::UnknownToolServer)
    ));
    assert!(matches!(
        review_tool(
            &database,
            workspace,
            &id,
            "search",
            ReviewDecision::Approve(approval("d1")),
            event(),
            LATER
        ),
        Err(LedgerError::UnknownToolServer)
    ));
    assert_eq!(
        workspace_events(&path, workspace).pop().expect("event").0,
        "tool_server.removed"
    );
    // Its name can be used again by a new server.
    add_tool_server(&database, workspace, server("docs", vec![]), event(), LATER)
        .expect("name free again");
}

#[test]
fn names_are_plain_and_unique_among_active_servers() {
    let (database, _path, workspace) = workspace("names");
    add_tool_server(&database, workspace, server("docs", vec![]), event(), NOW).expect("added");
    assert!(matches!(
        add_tool_server(&database, workspace, server("docs", vec![]), event(), NOW),
        Err(LedgerError::ToolServerExists)
    ));
    for name in ["", "Docs", "docs.example", "docs/x", "a b", &"x".repeat(17)] {
        assert!(
            matches!(
                add_tool_server(&database, workspace, server(name, vec![]), event(), NOW),
                Err(LedgerError::InvalidOperation(_))
            ),
            "name {name:?}"
        );
    }
    // A tool whose name could not be part of a tool id is listed, and cannot be approved.
    let odd = ["has space", "dots.in.name", &"t".repeat(41)];
    let id = add_tool_server(
        &database,
        workspace,
        server("other", odd.iter().map(|name| listed(name, "x1")).collect()),
        event(),
        NOW,
    )
    .expect("listed")
    .id;
    for name in odd {
        assert!(
            matches!(
                review_tool(
                    &database,
                    workspace,
                    &id,
                    name,
                    ReviewDecision::Approve(approval("x1")),
                    event(),
                    NOW
                ),
                Err(LedgerError::InvalidOperation(_))
            ),
            "tool {name:?}"
        );
        assert_eq!(status_of(&database, &id, name), ToolStatus::Unreviewed);
    }
}

/// Sixth independent review, 29 Nov 2026 (finding A): a standing permission was made for a
/// tool as it was reviewed. Approving it again as another (another digest, class or egress),
/// refusing it, or removing its server withdraws its grants, and the review says which;
/// approving it again as the same keeps them.
#[test]
fn a_tools_grants_end_when_it_is_approved_again_as_another_refused_or_its_server_removed() {
    let (database, path, workspace) = workspace("grants");
    let id = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1")]),
        event(),
        NOW,
    )
    .expect("added")
    .id;
    let review = |decision: ReviewDecision| {
        review_tool(
            &database,
            workspace,
            &id,
            "search",
            decision,
            event(),
            LATER,
        )
        .expect("review")
    };
    review(ReviewDecision::Approve(approval("d1")));
    let grant = || {
        let grant = delego_domain::GrantId::new(&mut SystemIds);
        delego_ledger::insert_grant(
            &database,
            delego_policy::Grant {
                id: grant,
                workspace,
                tool_id: "mcp.docs.search".to_string(),
                operation: "call".to_string(),
                connection: Some(id.parse().expect("server id")),
                destination: Some("https://tools.example.test/mcp".to_string()),
                param_bounds: Vec::new(),
                data_class: delego_domain::DataClass::Public,
                expires_at: Timestamp::from_unix_millis(LATER.unix_millis() + 3_600_000),
                revoked_at: None,
            },
            event(),
            NOW,
        )
        .expect("grant");
        grant
    };
    let active = || -> i64 {
        Connection::open(&path)
            .expect("raw")
            .query_row(
                "SELECT count(*) FROM grants WHERE revoked_at IS NULL",
                [],
                |row| row.get(0),
            )
            .expect("count")
    };
    let last_review = || {
        workspace_events(&path, workspace)
            .into_iter()
            .rev()
            .find(|(kind, _)| kind == "tool.reviewed" || kind == "tool_server.removed")
            .expect("an event")
            .1
    };

    // Approved again as the same: its grant holds.
    let first = grant();
    review(ReviewDecision::Approve(approval("d1")));
    assert_eq!(active(), 1);
    // Approved again as acting outside Delego: its grant ends, and the review says so.
    review(ReviewDecision::Approve(ToolApproval {
        class: SideEffectClass::R3,
        ..approval("d1")
    }));
    assert_eq!(active(), 0);
    assert_eq!(last_review()["grants_revoked"], json!([first.to_string()]));
    // Refused: its grant ends.
    grant();
    review(ReviewDecision::Refuse);
    assert_eq!(active(), 0);
    // Its server removed: its grant ends.
    review(ReviewDecision::Approve(approval("d1")));
    let last = grant();
    remove_tool_server(&database, workspace, &id, event(), LATER).expect("removed");
    assert_eq!(active(), 0);
    assert_eq!(last_review()["grants_revoked"], json!([last.to_string()]));
}

/// Seventh independent review, 30 Nov 2026 (finding 6): a tool's re-review ends only that
/// tool's grants on its server, and a server's removal only that server's; every other grant
/// stays.
#[test]
fn ending_a_tools_grants_keeps_every_other_tools_and_servers() {
    let (database, path, workspace) = workspace("grants-scope");
    let docs = add_tool_server(
        &database,
        workspace,
        server("docs", vec![listed("search", "d1"), listed("lookup", "l1")]),
        event(),
        NOW,
    )
    .expect("docs")
    .id;
    let notes = add_tool_server(
        &database,
        workspace,
        server("notes", vec![listed("search", "n1")]),
        event(),
        NOW,
    )
    .expect("notes")
    .id;
    for (id, tool, digest) in [
        (&docs, "search", "d1"),
        (&docs, "lookup", "l1"),
        (&notes, "search", "n1"),
    ] {
        review_tool(
            &database,
            workspace,
            id,
            tool,
            ReviewDecision::Approve(approval(digest)),
            event(),
            LATER,
        )
        .expect("approved");
    }
    let grant = |server: &str, tool_id: &str| {
        delego_ledger::insert_grant(
            &database,
            delego_policy::Grant {
                id: delego_domain::GrantId::new(&mut SystemIds),
                workspace,
                tool_id: tool_id.to_string(),
                operation: "call".to_string(),
                connection: Some(server.parse().expect("server id")),
                destination: Some("https://tools.example.test/mcp".to_string()),
                param_bounds: Vec::new(),
                data_class: delego_domain::DataClass::Public,
                expires_at: Timestamp::from_unix_millis(LATER.unix_millis() + 3_600_000),
                revoked_at: None,
            },
            event(),
            NOW,
        )
        .expect("grant");
    };
    grant(&docs, "mcp.docs.search");
    grant(&docs, "mcp.docs.lookup");
    grant(&notes, "mcp.notes.search");
    let active = |tool_id: &str| -> i64 {
        Connection::open(&path)
            .expect("raw")
            .query_row(
                "SELECT count(*) FROM grants WHERE tool_id = ?1 AND revoked_at IS NULL",
                [tool_id],
                |row| row.get(0),
            )
            .expect("count")
    };
    review_tool(
        &database,
        workspace,
        &docs,
        "search",
        ReviewDecision::Approve(ToolApproval {
            class: SideEffectClass::R2,
            ..approval("d1")
        }),
        event(),
        LATER,
    )
    .expect("approved again as another");
    assert_eq!(
        (
            active("mcp.docs.search"),
            active("mcp.docs.lookup"),
            active("mcp.notes.search")
        ),
        (0, 1, 1)
    );
    remove_tool_server(&database, workspace, &docs, event(), LATER).expect("removed");
    assert_eq!(
        (active("mcp.docs.lookup"), active("mcp.notes.search")),
        (0, 1),
        "only the removed server's grants end"
    );
}
