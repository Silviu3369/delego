//! Agent definitions (M5 T5.3; ux.md §4.4): versioned like skills. A change is a new version and a
//! version never changes; an agent's skill is fixed; retiring keeps every version and stops new
//! tasks; every change is an event on the workspace stream.

use delego_domain::{Clock, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    AgentFields, AgentModel, LedgerError, StreamId, add_agent, agent, agent_version, agents,
    create_workspace, retire_agent, update_agent, verify_chain,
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
        "agents-{name}-{}-{}",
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

fn investigator() -> AgentFields {
    AgentFields {
        name: "Investigator".to_string(),
        role: "Evidence reports".to_string(),
        purpose: "Answers a question from your documents, with a citation for every claim."
            .to_string(),
        skill_id: "delego/evidence-report".to_string(),
        tools: None,
        model: None,
        budgets: json!({"model_calls": 16, "tool_calls": 24, "total_tokens": 400000, "max_output_tokens": 8000, "model_attempts": 2}),
    }
}

fn workspace_kinds(path: &Path, workspace: WorkspaceId) -> Vec<(String, Value)> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare(
            "SELECT e.kind, p.body FROM events e LEFT JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind LIKE 'agent.%' ORDER BY e.seq",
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
fn an_agent_is_added_as_version_one_and_recorded_as_an_event() {
    let (database, path, workspace) = workspace("add");
    let record = add_agent(
        &database,
        workspace,
        "delego/investigator",
        investigator(),
        true,
        event(),
        NOW,
    )
    .expect("added");
    assert_eq!(record.id, "delego/investigator");
    assert_eq!(record.version, 1);
    assert!(record.first_party);
    assert_eq!(record.fields, investigator());
    assert!(record.retired_at.is_none());
    let reader = database.reader().expect("reader");
    assert_eq!(agents(&reader).expect("list"), vec![record.clone()]);
    assert_eq!(
        agent(&reader, "delego/investigator").expect("get"),
        Some(record)
    );
    // An id is added once.
    assert!(matches!(
        add_agent(
            &database,
            workspace,
            "delego/investigator",
            investigator(),
            true,
            event(),
            NOW
        ),
        Err(LedgerError::AgentExists)
    ));
    let events = workspace_kinds(&path, workspace);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "agent.added");
    assert_eq!(events[0].1["agent_id"], "delego/investigator");
    assert_eq!(events[0].1["version"], 1);
}

#[test]
fn a_change_is_a_new_version_and_an_old_version_never_changes() {
    let (database, path, workspace) = workspace("update");
    add_agent(
        &database,
        workspace,
        "delego/investigator",
        investigator(),
        true,
        event(),
        NOW,
    )
    .expect("added");
    let mut changed = investigator();
    changed.tools = Some(vec![
        "workspace.search".to_string(),
        "source.read".to_string(),
    ]);
    changed.model = Some(AgentModel {
        provider: "local".to_string(),
        model: "small-model".to_string(),
    });
    let second = update_agent(
        &database,
        workspace,
        "delego/investigator",
        changed.clone(),
        event(),
        LATER,
    )
    .expect("updated");
    assert_eq!(second.version, 2);
    assert_eq!(second.fields, changed);
    assert!(second.first_party, "it stays the first-party agent");
    let reader = database.reader().expect("reader");
    let first = agent_version(&reader, "delego/investigator", 1)
        .expect("read")
        .expect("version 1");
    assert_eq!(first.fields, investigator(), "version 1 is unchanged");
    assert_eq!(
        agent(&reader, "delego/investigator")
            .expect("get")
            .map(|a| a.version),
        Some(2)
    );
    assert_eq!(
        agents(&reader).expect("list").len(),
        1,
        "one agent, its latest version"
    );

    // An agent's skill never changes: another skill is another agent.
    let mut other_skill = changed;
    other_skill.skill_id = "delego/publish-report".to_string();
    assert!(matches!(
        update_agent(
            &database,
            workspace,
            "delego/investigator",
            other_skill,
            event(),
            LATER
        ),
        Err(LedgerError::InvalidOperation(_))
    ));
    assert!(matches!(
        update_agent(
            &database,
            workspace,
            "nobody",
            investigator(),
            event(),
            LATER
        ),
        Err(LedgerError::UnknownAgent)
    ));
    let kinds: Vec<String> = workspace_kinds(&path, workspace)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, ["agent.added", "agent.updated"]);
}

#[test]
fn a_retired_agent_keeps_its_versions_and_is_not_listed() {
    let (database, path, workspace) = workspace("retire");
    add_agent(
        &database,
        workspace,
        "a-1",
        investigator(),
        false,
        event(),
        NOW,
    )
    .expect("added");
    let retired = retire_agent(&database, workspace, "a-1", event(), LATER).expect("retired");
    assert_eq!(retired.retired_at, Some(LATER));
    let reader = database.reader().expect("reader");
    assert!(agents(&reader).expect("list").is_empty());
    assert!(
        agent_version(&reader, "a-1", 1).expect("read").is_some(),
        "runs that pinned it still find it"
    );
    // Retired: no new version, not retired twice; its id is not taken again.
    assert!(matches!(
        update_agent(&database, workspace, "a-1", investigator(), event(), LATER),
        Err(LedgerError::UnknownAgent)
    ));
    assert!(matches!(
        retire_agent(&database, workspace, "a-1", event(), LATER),
        Err(LedgerError::UnknownAgent)
    ));
    assert!(matches!(
        add_agent(
            &database,
            workspace,
            "a-1",
            investigator(),
            false,
            event(),
            LATER
        ),
        Err(LedgerError::AgentExists)
    ));
    let kinds: Vec<String> = workspace_kinds(&path, workspace)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, ["agent.added", "agent.retired"]);
    let raw = Connection::open(&path).expect("raw");
    assert!(
        verify_chain(&raw, &StreamId::Workspace(workspace))
            .expect("chain")
            .broken
            .is_none()
    );
}

#[test]
fn a_definition_needs_a_plain_name_and_bounded_texts() {
    let (database, _path, workspace) = workspace("names");
    for (name, role, purpose) in [
        ("", "r", "p"),
        ("a\nname", "r", "p"),
        (&"n".repeat(65) as &str, "r", "p"),
        ("Fine", &"r".repeat(121) as &str, "p"),
        ("Fine", "r", &"p".repeat(1001) as &str),
    ] {
        let mut fields = investigator();
        fields.name = name.to_string();
        fields.role = role.to_string();
        fields.purpose = purpose.to_string();
        assert!(
            matches!(
                add_agent(
                    &database,
                    workspace,
                    &format!("a-{}", name.len()),
                    fields,
                    false,
                    event(),
                    NOW
                ),
                Err(LedgerError::InvalidOperation(_))
            ),
            "{name:?}"
        );
    }
}
