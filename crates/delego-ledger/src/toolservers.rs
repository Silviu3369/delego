//! Tool servers and the person's review of their tools (M5 T5.11; `security.md` §10).
//!
//! Invariants protected here:
//! - A tool server is a connection the person adds, under a plain name of their choice: one
//!   active server per name, so one tool id (`mcp.<server>.<tool>`) per tool.
//! - Everything a server says (its label, its tools' text, schemas and annotations) is stored
//!   as data and decides nothing.
//! - A tool is approved only for the digest it is listed with at that moment, and is usable
//!   only while its server is active and lists it with exactly that digest. A tool listed with
//!   another digest is CHANGED, one no longer listed is GONE: both unusable until reviewed
//!   again. These statuses are derived when read, never stored, so no write can forget them.
//! - A refused tool stays refused; only the person's review changes a decision.
//! - Removing a server keeps its record and stops every tool of it.
//! - Every change is an event on the workspace stream, in the same transaction.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{ConnectionId, EventId, Locality, SideEffectClass, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_SERVER_NAME: usize = 16;
const MAX_TOOL_NAME: usize = 40;

/// A tool as the server lists it, with its digest (`delego_mcp::tool_digest`).
#[derive(Clone, Debug, PartialEq)]
pub struct ListedTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
    pub digest: String,
}

/// A tool server as the person adds it; Core has discovered it and checked its address.
#[derive(Clone, Debug, PartialEq)]
pub struct NewToolServer {
    pub id: ConnectionId,
    pub name: String,
    pub url: String,
    pub locality: Locality,
    /// The server's self-reported name.
    pub label: String,
    pub protocol_version: String,
    pub tools: Vec<ListedTool>,
}

/// What an approval fixes.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolApproval {
    /// The digest of the tool as listed when the person approved it.
    pub digest: String,
    /// R1, R2 or R3: from the review, never from the server's annotations.
    pub class: SideEffectClass,
    /// Whether a call sends data off the machine.
    pub egress: bool,
    /// The closed schema Delego validates arguments with.
    pub schema: Value,
    /// What the model is told the tool does.
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReviewDecision {
    Approve(ToolApproval),
    Refuse,
}

/// A tool's status as read now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Unreviewed,
    /// Usable: approved, and listed with the digest it was approved for.
    Approved,
    Refused,
    /// Approved, but listed now with another digest.
    Changed,
    /// No longer listed by its server.
    Gone,
}

impl ToolStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            ToolStatus::Unreviewed => "UNREVIEWED",
            ToolStatus::Approved => "APPROVED",
            ToolStatus::Refused => "REFUSED",
            ToolStatus::Changed => "CHANGED",
            ToolStatus::Gone => "GONE",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerToolRecord {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
    pub digest: String,
    pub listed_at: Timestamp,
    pub status: ToolStatus,
    /// The approval, while the person's decision is to approve (also when CHANGED or GONE).
    pub approval: Option<ToolApproval>,
    pub reviewed_at: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolServerRecord {
    /// A `ConnectionId`.
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub url: String,
    pub locality: Locality,
    pub label: String,
    pub protocol_version: String,
    pub created_at: Timestamp,
    pub checked_at: Option<Timestamp>,
    pub removed_at: Option<Timestamp>,
    /// By name.
    pub tools: Vec<ServerToolRecord>,
}

/// Tool server names: lowercase letters, digits and `-`, 1 to 16 characters.
pub fn check_tool_server_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_SERVER_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "tool server name `{name}`: lowercase letters, digits and `-`, 1 to {MAX_SERVER_NAME} characters"
        ))
    }
}

/// Tool names usable in a tool id: letters, digits, `_` and `-`, 1 to 40 characters, so the id
/// fits the 64 characters a model's tool name may have, and two tools never share a name on
/// the wire.
pub fn check_tool_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_TOOL_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "the tool name `{name}` cannot be used: letters, digits, `_` and `-`, 1 to {MAX_TOOL_NAME} characters"
        ))
    }
}

/// The Delego tool id of a server's tool.
pub fn mcp_tool_id(server: &str, tool: &str) -> String {
    format!("mcp.{server}.{tool}")
}

fn class_name(class: SideEffectClass) -> &'static str {
    match class {
        SideEffectClass::R0 => "R0",
        SideEffectClass::R1 => "R1",
        SideEffectClass::R2 => "R2",
        SideEffectClass::R3 => "R3",
        SideEffectClass::R4 => "R4",
    }
}

fn class_parse(name: &str) -> Option<SideEffectClass> {
    match name {
        "R1" => Some(SideEffectClass::R1),
        "R2" => Some(SideEffectClass::R2),
        "R3" => Some(SideEffectClass::R3),
        _ => None,
    }
}

fn json_column(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

const SERVER_COLUMNS: &str = "id, workspace_id, name, url, locality, label, protocol_version, \
                              created_at, checked_at, removed_at";
const TOOL_COLUMNS: &str = "name, description, input_schema_json, annotations_json, digest, \
                            listed, listed_at, decision, approved_digest, class, egress, \
                            approved_schema_json, approved_description, reviewed_at";

fn read_server(row: &Row<'_>) -> Result<ToolServerRecord, delego_storage::rusqlite::Error> {
    let locality: String = row.get(4)?;
    Ok(ToolServerRecord {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        name: row.get(2)?,
        url: row.get(3)?,
        locality: Locality::parse(&locality).unwrap_or(Locality::Remote),
        label: row.get(5)?,
        protocol_version: row.get(6)?,
        created_at: Timestamp::from_unix_millis(row.get(7)?),
        checked_at: row
            .get::<_, Option<i64>>(8)?
            .map(Timestamp::from_unix_millis),
        removed_at: row
            .get::<_, Option<i64>>(9)?
            .map(Timestamp::from_unix_millis),
        tools: Vec::new(),
    })
}

fn read_tool(row: &Row<'_>) -> Result<ServerToolRecord, delego_storage::rusqlite::Error> {
    let digest: String = row.get(4)?;
    let listed: i64 = row.get(5)?;
    let decision: String = row.get(7)?;
    let approved_digest: Option<String> = row.get(8)?;
    let class: Option<String> = row.get(9)?;
    let approval = match (decision.as_str(), approved_digest, class) {
        ("APPROVED", Some(approved_digest), Some(class)) => Some(ToolApproval {
            digest: approved_digest,
            class: class_parse(&class).unwrap_or(SideEffectClass::R3),
            egress: row.get::<_, Option<i64>>(10)?.unwrap_or(1) == 1,
            schema: json_column(&row.get::<_, Option<String>>(11)?.unwrap_or_default()),
            description: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        }),
        _ => None,
    };
    // The status, derived: a tool not listed is gone; an approval holds only for its digest.
    let status = if listed == 0 {
        ToolStatus::Gone
    } else {
        match (decision.as_str(), &approval) {
            ("APPROVED", Some(approved)) if approved.digest == digest => ToolStatus::Approved,
            ("APPROVED", _) => ToolStatus::Changed,
            ("REFUSED", _) => ToolStatus::Refused,
            _ => ToolStatus::Unreviewed,
        }
    };
    Ok(ServerToolRecord {
        name: row.get(0)?,
        description: row.get(1)?,
        input_schema: json_column(&row.get::<_, String>(2)?),
        annotations: json_column(&row.get::<_, String>(3)?),
        digest,
        listed_at: Timestamp::from_unix_millis(row.get(6)?),
        status,
        approval,
        reviewed_at: row
            .get::<_, Option<i64>>(13)?
            .map(Timestamp::from_unix_millis),
    })
}

fn server_in(connection: &Connection, id: &str) -> Result<Option<ToolServerRecord>, LedgerError> {
    let Some(mut server) = connection
        .query_row(
            &format!("SELECT {SERVER_COLUMNS} FROM tool_servers WHERE id = ?1"),
            params![id],
            read_server,
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut statement = connection.prepare(&format!(
        "SELECT {TOOL_COLUMNS} FROM server_tools WHERE server_id = ?1 ORDER BY name"
    ))?;
    server.tools = statement
        .query_map(params![id], read_tool)?
        .collect::<Result<_, _>>()?;
    Ok(Some(server))
}

fn active_server(connection: &Connection, id: &str) -> Result<ToolServerRecord, LedgerError> {
    server_in(connection, id)?
        .filter(|server| server.removed_at.is_none())
        .ok_or(LedgerError::UnknownToolServer)
}

fn insert_tool(
    tx: &Connection,
    server_id: &str,
    tool: &ListedTool,
    now: Timestamp,
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO server_tools (server_id, name, description, input_schema_json,
                                   annotations_json, digest, listed, listed_at, decision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, 'UNREVIEWED')",
        params![
            server_id,
            tool.name,
            tool.description,
            tool.input_schema.to_string(),
            tool.annotations.to_string(),
            tool.digest,
            now.unix_millis()
        ],
    )?;
    Ok(())
}

fn names_and_digests(tools: &[ListedTool]) -> Value {
    let by_name: BTreeMap<&str, &str> = tools
        .iter()
        .map(|tool| (tool.name.as_str(), tool.digest.as_str()))
        .collect();
    Value::Array(
        by_name
            .into_iter()
            .map(|(name, digest)| json!({"name": name, "digest": digest}))
            .collect(),
    )
}

/// Adds a tool server with its tools unreviewed, with the event `tool_server.added`. Refused
/// when its name is not plain, an active server holds it, or a tool name appears twice.
pub fn add_tool_server(
    database: &Database,
    workspace: WorkspaceId,
    new: NewToolServer,
    event_id: EventId,
    now: Timestamp,
) -> Result<ToolServerRecord, LedgerError> {
    check_tool_server_name(&new.name).map_err(LedgerError::InvalidOperation)?;
    let mut seen = std::collections::BTreeSet::new();
    if let Some(twice) = new
        .tools
        .iter()
        .find(|tool| !seen.insert(tool.name.as_str()))
    {
        return Err(LedgerError::InvalidOperation(format!(
            "the tool server lists `{}` twice",
            twice.name
        )));
    }
    database.writer().transact(move |tx| {
        let taken: Option<String> = tx
            .query_row(
                "SELECT id FROM tool_servers WHERE name = ?1 AND removed_at IS NULL",
                params![new.name],
                |row| row.get(0),
            )
            .optional()?;
        if taken.is_some() {
            return Err(LedgerError::ToolServerExists);
        }
        let id = new.id.to_string();
        tx.execute(
            "INSERT INTO tool_servers (id, workspace_id, name, url, locality, label,
                                       protocol_version, created_at, checked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                id,
                workspace.to_string(),
                new.name,
                new.url,
                new.locality.as_str(),
                new.label,
                new.protocol_version,
                now.unix_millis()
            ],
        )?;
        for tool in &new.tools {
            insert_tool(tx, &id, tool, now)?;
        }
        let payload = json!({
            "server_id": id,
            "name": new.name,
            "url": new.url,
            "locality": new.locality.as_str(),
            "label": new.label,
            "protocol_version": new.protocol_version,
            "tools": names_and_digests(&new.tools),
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool_server.added", &payload, now)?;
        server_in(tx, &id)?.ok_or(LedgerError::UnknownToolServer)
    })
}

/// Records what an active server lists now, with the event `tool_server.refreshed`: a new
/// tool is unreviewed; a listed tool keeps its decision and takes the text, schema and digest
/// listed now (so an approved tool with another digest reads as CHANGED); a tool no longer
/// listed reads as GONE.
#[allow(clippy::too_many_arguments)]
pub fn refresh_tool_server(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    protocol_version: &str,
    label: &str,
    listed: Vec<ListedTool>,
    event_id: EventId,
    now: Timestamp,
) -> Result<ToolServerRecord, LedgerError> {
    let id = id.to_string();
    let protocol_version = protocol_version.to_string();
    let label = label.to_string();
    database.writer().transact(move |tx| {
        let before = active_server(tx, &id)?;
        let known: BTreeMap<String, String> = before
            .tools
            .iter()
            .map(|tool| (tool.name.clone(), tool.digest.clone()))
            .collect();
        let (mut changed, mut new) = (Vec::new(), Vec::new());
        for tool in &listed {
            match known.get(&tool.name) {
                None => {
                    insert_tool(tx, &id, tool, now)?;
                    new.push(tool.name.clone());
                }
                Some(digest) => {
                    if *digest != tool.digest {
                        changed.push(tool.name.clone());
                    }
                    tx.execute(
                        "UPDATE server_tools SET description = ?3, input_schema_json = ?4,
                                annotations_json = ?5, digest = ?6, listed = 1, listed_at = ?7
                         WHERE server_id = ?1 AND name = ?2",
                        params![
                            id,
                            tool.name,
                            tool.description,
                            tool.input_schema.to_string(),
                            tool.annotations.to_string(),
                            tool.digest,
                            now.unix_millis()
                        ],
                    )?;
                }
            }
        }
        let gone: Vec<String> = before
            .tools
            .iter()
            .filter(|tool| tool.status != ToolStatus::Gone)
            .filter(|tool| listed.iter().all(|now| now.name != tool.name))
            .map(|tool| tool.name.clone())
            .collect();
        for name in &gone {
            tx.execute(
                "UPDATE server_tools SET listed = 0 WHERE server_id = ?1 AND name = ?2",
                params![id, name],
            )?;
        }
        tx.execute(
            "UPDATE tool_servers SET checked_at = ?2, protocol_version = ?3, label = ?4
             WHERE id = ?1",
            params![id, now.unix_millis(), protocol_version, label],
        )?;
        let payload = json!({
            "server_id": id,
            "protocol_version": protocol_version,
            "tools": names_and_digests(&listed),
            "changed": changed,
            "gone": gone,
            "new": new,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool_server.refreshed", &payload, now)?;
        server_in(tx, &id)?.ok_or(LedgerError::UnknownToolServer)
    })
}

/// Ends in `tx` every active grant on the tool server `server_id` (its connection id, unique
/// across workspaces), of one tool (`tool_id`) or of all its tools, and returns their ids,
/// oldest first. Invariant (sixth independent review,
/// 29 Nov 2026): a grant was made for a tool as it was reviewed, so it never covers that tool
/// approved again as another (another digest, class or egress), refused, or a tool of a removed
/// server. The event of the review or the removal names the grants it ended.
fn end_grants(
    tx: &Transaction<'_>,
    server_id: &str,
    tool_id: Option<&str>,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let ids: Vec<String> = {
        let mut statement = tx.prepare(
            "SELECT id FROM grants
             WHERE connection_id = ?1 AND (?2 IS NULL OR tool_id = ?2) AND revoked_at IS NULL
             ORDER BY created_at, id",
        )?;
        statement
            .query_map(params![server_id, tool_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    tx.execute(
        "UPDATE grants SET revoked_at = ?3
         WHERE connection_id = ?1 AND (?2 IS NULL OR tool_id = ?2) AND revoked_at IS NULL",
        params![server_id, tool_id, now.unix_millis()],
    )?;
    Ok(ids)
}

/// Withdraws in `tx` the approvals already waiting for the person about the tools `tool_ids`,
/// and returns their ids. An approval asks about a tool as it was reviewed then; once the tool
/// is approved again as another, refused, or its server removed, these are not asked again
/// (seventh independent review, 30 Nov 2026): each expires now, its run is driven again, and
/// the call is then refused for its changed tool. Only the approvals that exist now are
/// withdrawn: a drive that began before the review can still ask about the tool as it was, and
/// a refresh that finds the tool changed withdraws nothing. Such an approval can still be
/// given for that one action, which its run then refuses; Core never makes a standing
/// permission from it, as it checks the tool as it is now (`grants::same_tool_now`; eighth
/// independent review).
fn withdraw_approvals(
    tx: &Transaction<'_>,
    tool_ids: &[String],
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let mut withdrawn = Vec::new();
    for tool_id in tool_ids {
        let ids: Vec<String> = {
            let mut statement = tx.prepare(
                "SELECT a.id FROM approvals a
                 JOIN operations o ON o.id = a.operation_id
                 JOIN events e ON e.kind = 'operation.awaiting_approval'
                 JOIN payloads p ON p.id = e.payload_ref
                 WHERE a.decision IS NULL AND a.expires_at > ?2
                   AND o.status = 'AWAITING_APPROVAL'
                   AND json_extract(CAST(p.body AS TEXT), '$.approval_id') = a.id
                   AND json_extract(CAST(p.body AS TEXT), '$.subject.tool') = ?1
                 ORDER BY a.created_at, a.id",
            )?;
            statement
                .query_map(params![tool_id, now.unix_millis()], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        for id in &ids {
            tx.execute(
                "UPDATE approvals SET expires_at = ?2 WHERE id = ?1 AND decision IS NULL",
                params![id, now.unix_millis()],
            )?;
        }
        withdrawn.extend(ids);
    }
    Ok(withdrawn)
}

/// Records the person's review of one tool of an active server, with the event
/// `tool.reviewed`. An approval holds only for the digest the tool is listed with now, for a
/// tool whose name can be a tool id, and for class R1 to R3.
pub fn review_tool(
    database: &Database,
    workspace: WorkspaceId,
    server_id: &str,
    tool: &str,
    decision: ReviewDecision,
    event_id: EventId,
    now: Timestamp,
) -> Result<ToolServerRecord, LedgerError> {
    let server_id = server_id.to_string();
    let tool = tool.to_string();
    database.writer().transact(move |tx| {
        let server = active_server(tx, &server_id)?;
        let current = server
            .tools
            .iter()
            .find(|listed| listed.name == tool && listed.status != ToolStatus::Gone)
            .ok_or(LedgerError::UnknownTool)?;
        let payload = match &decision {
            ReviewDecision::Approve(approval) => {
                check_tool_name(&tool).map_err(LedgerError::InvalidOperation)?;
                if approval.digest != current.digest {
                    return Err(LedgerError::ToolChanged);
                }
                if !matches!(
                    approval.class,
                    SideEffectClass::R1 | SideEffectClass::R2 | SideEffectClass::R3
                ) {
                    return Err(LedgerError::InvalidOperation(format!(
                        "a tool server's tool is R1, R2 or R3, not {}",
                        class_name(approval.class)
                    )));
                }
                // Approved again as the same tool keeps its grants; as another, they end.
                let same = current.approval.as_ref().is_some_and(|before| {
                    before.digest == approval.digest
                        && before.class == approval.class
                        && before.egress == approval.egress
                });
                let (ended, withdrawn) = if same {
                    (Vec::new(), Vec::new())
                } else {
                    let tool_id = mcp_tool_id(&server.name, &tool);
                    (
                        end_grants(tx, &server_id, Some(&tool_id), now)?,
                        withdraw_approvals(tx, &[tool_id], now)?,
                    )
                };
                tx.execute(
                    "UPDATE server_tools SET decision = 'APPROVED', approved_digest = ?3,
                            class = ?4, egress = ?5, approved_schema_json = ?6,
                            approved_description = ?7, reviewed_at = ?8
                     WHERE server_id = ?1 AND name = ?2",
                    params![
                        server_id,
                        tool,
                        approval.digest,
                        class_name(approval.class),
                        i64::from(approval.egress),
                        approval.schema.to_string(),
                        approval.description,
                        now.unix_millis()
                    ],
                )?;
                json!({
                    "server_id": server_id,
                    "tool": tool,
                    "decision": "APPROVE",
                    "digest": approval.digest,
                    "class": class_name(approval.class),
                    "egress": approval.egress,
                    "grants_revoked": ended,
                    "approvals_withdrawn": withdrawn,
                })
            }
            ReviewDecision::Refuse => {
                let tool_id = mcp_tool_id(&server.name, &tool);
                let ended = end_grants(tx, &server_id, Some(&tool_id), now)?;
                let withdrawn = withdraw_approvals(tx, &[tool_id], now)?;
                tx.execute(
                    "UPDATE server_tools SET decision = 'REFUSED', approved_digest = NULL,
                            class = NULL, egress = NULL, approved_schema_json = NULL,
                            approved_description = NULL, reviewed_at = ?3
                     WHERE server_id = ?1 AND name = ?2",
                    params![server_id, tool, now.unix_millis()],
                )?;
                json!({
                    "server_id": server_id,
                    "tool": tool,
                    "decision": "REFUSE",
                    "digest": current.digest,
                    "grants_revoked": ended,
                    "approvals_withdrawn": withdrawn,
                })
            }
        };
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool.reviewed", &payload, now)?;
        server_in(tx, &server_id)?.ok_or(LedgerError::UnknownToolServer)
    })
}

/// Removes an active tool server with the event `tool_server.removed`; its record stays.
pub fn remove_tool_server(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<ToolServerRecord, LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = active_server(tx, &id)?;
        tx.execute(
            "UPDATE tool_servers SET removed_at = ?2 WHERE id = ?1",
            params![id, now.unix_millis()],
        )?;
        let ended = end_grants(tx, &id, None, now)?;
        let tool_ids: Vec<String> = current
            .tools
            .iter()
            .map(|tool| mcp_tool_id(&current.name, &tool.name))
            .collect();
        let withdrawn = withdraw_approvals(tx, &tool_ids, now)?;
        let payload = json!({"server_id": id, "name": current.name, "grants_revoked": ended,
                             "approvals_withdrawn": withdrawn});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool_server.removed", &payload, now)?;
        server_in(tx, &id)?.ok_or(LedgerError::UnknownToolServer)
    })
}

/// The active tool servers, by name, with their tools.
pub fn tool_servers(connection: &Connection) -> Result<Vec<ToolServerRecord>, LedgerError> {
    let ids: Vec<String> = {
        let mut statement = connection
            .prepare("SELECT id FROM tool_servers WHERE removed_at IS NULL ORDER BY name")?;
        statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    let mut servers = Vec::new();
    for id in ids {
        if let Some(server) = server_in(connection, &id)? {
            servers.push(server);
        }
    }
    Ok(servers)
}

/// One tool server by id, active or removed.
pub fn tool_server(
    connection: &Connection,
    id: &str,
) -> Result<Option<ToolServerRecord>, LedgerError> {
    server_in(connection, id)
}

/// Every usable tool: APPROVED, of an active server, by server and tool name.
pub fn approved_tools(
    connection: &Connection,
) -> Result<Vec<(ToolServerRecord, ServerToolRecord)>, LedgerError> {
    let mut usable = Vec::new();
    for server in tool_servers(connection)? {
        let tools = server.tools.clone();
        for tool in tools {
            if tool.status == ToolStatus::Approved {
                usable.push((server.clone(), tool));
            }
        }
    }
    Ok(usable)
}
