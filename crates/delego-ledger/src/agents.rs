//! Agent definitions (M5 T5.3; ux.md §4.4, architecture.md §7): reusable behaviour, a model
//! choice and an authority envelope, versioned like skills.
//!
//! Invariants protected here:
//! - A version never changes: every change is a new version, and a run pins the one it used.
//! - An agent follows one skill for its whole life; another skill is another agent.
//! - Retiring an agent keeps every version (runs name them) and stops it being listed or
//!   changed; its id is never taken again.
//! - Every change is an event on the workspace stream, in the same transaction.
//!
//! Core checks the rest before it writes a version: the skill is enabled, the tools only narrow
//! the skill's, the limits stay within the skill's, the model is enabled.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{EventId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

const MAX_NAME: usize = 64;
const MAX_ROLE: usize = 120;
const MAX_PURPOSE: usize = 1000;

/// A provider model an agent uses by default; a task may choose another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentModel {
    pub provider: String,
    pub model: String,
}

/// What one version of an agent says.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentFields {
    pub name: String,
    pub role: String,
    pub purpose: String,
    /// `<namespace>/<name>`; never changes for an agent.
    pub skill_id: String,
    /// The tools it may use, a narrowing of the skill's; `None`: all of the skill's.
    pub tools: Option<Vec<String>>,
    /// Its default model; `None`: a task must choose one.
    pub model: Option<AgentModel>,
    /// The limits a task starts with (`model_calls`, `tool_calls`, `total_tokens`,
    /// `max_output_tokens`, `model_attempts`).
    pub budgets: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentRecord {
    pub id: String,
    pub version: i64,
    pub workspace_id: String,
    pub fields: AgentFields,
    pub first_party: bool,
    pub created_at: Timestamp,
    pub retired_at: Option<Timestamp>,
}

const COLUMNS: &str = "id, version, workspace_id, name, role, purpose, skill_id, tools_json, \
                       model_json, budgets_json, first_party, created_at, retired_at";

fn text_field(name: &str, value: &str, max: usize) -> Result<(), LedgerError> {
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(LedgerError::InvalidOperation(format!(
            "an agent's {name}: at most {max} characters, no control characters"
        )));
    }
    Ok(())
}

/// A name of 1 to 64 characters, a role of at most 120 and a purpose of at most 1,000, none with
/// control characters.
fn check_fields(fields: &AgentFields) -> Result<(), LedgerError> {
    if fields.name.trim().is_empty() {
        return Err(LedgerError::InvalidOperation(
            "an agent needs a name".to_string(),
        ));
    }
    text_field("name", &fields.name, MAX_NAME)?;
    text_field("role", &fields.role, MAX_ROLE)?;
    text_field("purpose", &fields.purpose, MAX_PURPOSE)?;
    Ok(())
}

fn model_json(model: &Option<AgentModel>) -> Option<String> {
    model
        .as_ref()
        .map(|m| json!({ "provider": m.provider, "model": m.model }).to_string())
}

fn read_agent(row: &Row<'_>) -> Result<AgentRecord, delego_storage::rusqlite::Error> {
    let bad = |what: &str| {
        delego_storage::rusqlite::Error::InvalidColumnType(
            0,
            what.to_string(),
            delego_storage::rusqlite::types::Type::Text,
        )
    };
    let tools: Option<String> = row.get(7)?;
    let tools = match tools {
        Some(text) => Some(serde_json::from_str(&text).map_err(|_| bad("tools_json"))?),
        None => None,
    };
    let model: Option<String> = row.get(8)?;
    let model = match model {
        Some(text) => {
            let value: Value = serde_json::from_str(&text).map_err(|_| bad("model_json"))?;
            Some(AgentModel {
                provider: value["provider"].as_str().unwrap_or_default().to_string(),
                model: value["model"].as_str().unwrap_or_default().to_string(),
            })
        }
        None => None,
    };
    let budgets: String = row.get(9)?;
    Ok(AgentRecord {
        id: row.get(0)?,
        version: row.get(1)?,
        workspace_id: row.get(2)?,
        fields: AgentFields {
            name: row.get(3)?,
            role: row.get(4)?,
            purpose: row.get(5)?,
            skill_id: row.get(6)?,
            tools,
            model,
            budgets: serde_json::from_str(&budgets).map_err(|_| bad("budgets_json"))?,
        },
        first_party: row.get::<_, i64>(10)? == 1,
        created_at: Timestamp::from_unix_millis(row.get(11)?),
        retired_at: row
            .get::<_, Option<i64>>(12)?
            .map(Timestamp::from_unix_millis),
    })
}

fn latest_in(connection: &Connection, id: &str) -> Result<Option<AgentRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM agents WHERE id = ?1 ORDER BY version DESC LIMIT 1"),
            params![id],
            read_agent,
        )
        .optional()?)
}

/// What the events of a version say: everything but the workspace.
fn payload(record: &AgentRecord) -> Value {
    json!({
        "agent_id": record.id,
        "version": record.version,
        "name": record.fields.name,
        "skill_id": record.fields.skill_id,
        "tools": record.fields.tools,
        "model": record.fields.model.as_ref().map(|m| json!({"provider": m.provider, "model": m.model})),
        "budgets": record.fields.budgets,
        "first_party": record.first_party,
    })
}

fn insert(
    tx: &Connection,
    workspace: WorkspaceId,
    id: &str,
    version: i64,
    fields: &AgentFields,
    first_party: bool,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let tools = match &fields.tools {
        Some(tools) => Some(
            serde_json::to_string(tools)
                .map_err(|e| LedgerError::InvalidOperation(format!("an agent's tools: {e}")))?,
        ),
        None => None,
    };
    tx.execute(
        &format!(
            "INSERT INTO agents ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL)"
        ),
        params![
            id,
            version,
            workspace.to_string(),
            fields.name,
            fields.role,
            fields.purpose,
            fields.skill_id,
            tools,
            model_json(&fields.model),
            fields.budgets.to_string(),
            i64::from(first_party),
            now.unix_millis()
        ],
    )?;
    Ok(())
}

/// Adds an agent as version 1, with the event `agent.added`. Refused when the id was ever used.
pub fn add_agent(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    fields: AgentFields,
    first_party: bool,
    event_id: EventId,
    now: Timestamp,
) -> Result<AgentRecord, LedgerError> {
    check_fields(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        if latest_in(tx, &id)?.is_some() {
            return Err(LedgerError::AgentExists);
        }
        insert(tx, workspace, &id, 1, &fields, first_party, now)?;
        let record = latest_in(tx, &id)?.ok_or(LedgerError::UnknownAgent)?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "agent.added", &payload(&record), now)?;
        Ok(record)
    })
}

/// Writes the next version of an active agent, with the event `agent.updated`. Its skill must
/// stay the same; whether it was first-party stays the same.
pub fn update_agent(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    fields: AgentFields,
    event_id: EventId,
    now: Timestamp,
) -> Result<AgentRecord, LedgerError> {
    check_fields(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = latest_in(tx, &id)?
            .filter(|agent| agent.retired_at.is_none())
            .ok_or(LedgerError::UnknownAgent)?;
        if fields.skill_id != current.fields.skill_id {
            return Err(LedgerError::InvalidOperation(format!(
                "an agent's skill never changes (`{}`): another skill is another agent",
                current.fields.skill_id
            )));
        }
        let version = current.version + 1;
        insert(
            tx,
            workspace,
            &id,
            version,
            &fields,
            current.first_party,
            now,
        )?;
        let record = latest_in(tx, &id)?.ok_or(LedgerError::UnknownAgent)?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "agent.updated",
            &payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// Retires an active agent with the event `agent.retired`: every version stays, marked.
pub fn retire_agent(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<AgentRecord, LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = latest_in(tx, &id)?
            .filter(|agent| agent.retired_at.is_none())
            .ok_or(LedgerError::UnknownAgent)?;
        tx.execute(
            "UPDATE agents SET retired_at = ?2 WHERE id = ?1",
            params![id, now.unix_millis()],
        )?;
        let payload = json!({
            "agent_id": id,
            "version": current.version,
            "name": current.fields.name,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "agent.retired", &payload, now)?;
        latest_in(tx, &id)?.ok_or(LedgerError::UnknownAgent)
    })
}

/// The latest version of every agent that is not retired, by name.
pub fn agents(connection: &Connection) -> Result<Vec<AgentRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM agents a
         WHERE retired_at IS NULL
           AND version = (SELECT MAX(version) FROM agents b WHERE b.id = a.id)
         ORDER BY name, id"
    ))?;
    let rows = statement.query_map([], read_agent)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The latest version of one agent, retired or not.
pub fn agent(connection: &Connection, id: &str) -> Result<Option<AgentRecord>, LedgerError> {
    latest_in(connection, id)
}

/// One version of one agent, as a run pinned it.
pub fn agent_version(
    connection: &Connection,
    id: &str,
    version: i64,
) -> Result<Option<AgentRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM agents WHERE id = ?1 AND version = ?2"),
            params![id, version],
            read_agent,
        )
        .optional()?)
}
