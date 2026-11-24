//! The tool catalogue (M3 T3.7, ux.md §5): each tool of this build with what it may do, where
//! it comes from, the skills that request it and its use as the record shows it. Read-only:
//! what may call a tool is decided by skills, a run's envelope and the policy, never here.

use crate::approvals::Client;
use delego_domain::{EventId, SystemIds, Timestamp, WorkspaceId};
use delego_protocol::{
    ErrorCode, Message, ToolDisable, ToolDisabled, ToolEnable, ToolEnabled, ToolListing, ToolView,
};
use delego_skills::store;
use delego_skills::validate;
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use delego_tools::ToolDescriptor;
use std::collections::{BTreeMap, BTreeSet};

type Refusal = (ErrorCode, String);

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// How often a tool was called, from the record.
#[derive(Default)]
struct Usage {
    calls: u32,
    allowed: u32,
    asked: u32,
    refused: u32,
}

/// Every tool operation ever proposed, by tool: its `operation.proposed` event names the tool
/// (M2 T2.16), the operation's status says whether the policy let it run or refused it, and an
/// approval record says it waited for the person.
fn usage(reader: &Connection) -> Result<BTreeMap<String, Usage>, Refusal> {
    let mut statement = reader
        .prepare(
            "SELECT json_extract(CAST(p.body AS TEXT), '$.tool.id'), o.status,
                    EXISTS (SELECT 1 FROM approvals a WHERE a.operation_id = o.id)
             FROM events e
             JOIN payloads p ON p.id = e.payload_ref
             JOIN operations o ON o.id = json_extract(CAST(p.body AS TEXT), '$.operation_id')
             WHERE e.kind = 'operation.proposed'
               AND json_extract(CAST(p.body AS TEXT), '$.kind') = 'TOOL'",
        )
        .map_err(internal)?;
    let rows = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(internal)?;
    let mut by_tool: BTreeMap<String, Usage> = BTreeMap::new();
    for row in rows {
        let (tool, status, asked) = row.map_err(internal)?;
        let Some(tool) = tool else {
            continue;
        };
        let usage = by_tool.entry(tool).or_default();
        usage.calls += 1;
        if matches!(
            status.as_str(),
            "DISPATCHING" | "SUCCEEDED" | "FAILED" | "UNKNOWN"
        ) {
            usage.allowed += 1;
        }
        if status == "DENIED" {
            usage.refused += 1;
        }
        if asked == 1 {
            usage.asked += 1;
        }
    }
    Ok(by_tool)
}

/// The skills of validated packages that request each tool, by tool.
fn requested_by(reader: &Connection) -> Result<BTreeMap<String, BTreeSet<String>>, Refusal> {
    let mut by_tool: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for record in store::skills(reader).map_err(internal)? {
        if record.skill_id.is_none() {
            continue;
        }
        let Some(skill) = store::load(reader, &record.digest)
            .ok()
            .and_then(|package| validate(&package).ok())
        else {
            continue;
        };
        for tool in skill.tools {
            by_tool.entry(tool).or_default().insert(skill.id.clone());
        }
    }
    Ok(by_tool)
}

/// The catalogue: this build's tools by id.
pub fn tools(
    reader: &Connection,
    workspace: WorkspaceId,
    descriptors: &BTreeMap<String, ToolDescriptor>,
    builtin: &BTreeSet<String>,
) -> Result<Message, Refusal> {
    let used = usage(reader)?;
    let requested = requested_by(reader)?;
    let disabled = delego_ledger::disabled_tools(reader, workspace)
        .map_err(|error| (ErrorCode::Internal, error.to_string()))?;
    let tools = descriptors
        .values()
        .map(|descriptor| {
            let usage = used.get(&descriptor.id);
            ToolView {
                tool_id: descriptor.id.clone(),
                version: descriptor.version.clone(),
                operation: descriptor.operation.clone(),
                description: descriptor.description.clone(),
                class: format!("{:?}", descriptor.class),
                egress: descriptor.egress,
                idempotent: descriptor.idempotent,
                origin: if builtin.contains(&descriptor.id) {
                    "built-in".to_string()
                } else if descriptor.id.starts_with(delego_tools::mcp::ID_PREFIX) {
                    "tool server".to_string()
                } else {
                    "development".to_string()
                },
                schema: descriptor.schema.clone(),
                requested_by: requested
                    .get(&descriptor.id)
                    .map(|skills| skills.iter().cloned().collect())
                    .unwrap_or_default(),
                calls: usage.map_or(0, |u| u.calls),
                allowed: usage.map_or(0, |u| u.allowed),
                asked: usage.map_or(0, |u| u.asked),
                refused: usage.map_or(0, |u| u.refused),
                disabled: disabled.contains(&descriptor.id),
            }
        })
        .collect();
    Ok(Message::ToolListing(ToolListing { tools }))
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// `tool.disable` (M5 T5.13): a tool of this build, or a tool server's approved tool, runs for no
/// call from now on (the policy's rule 2b), in every task. It narrows: any client may.
pub fn disable(
    database: &Database,
    workspace: WorkspaceId,
    descriptors: &BTreeMap<String, ToolDescriptor>,
    disable: &ToolDisable,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    if !descriptors.contains_key(&disable.tool_id) {
        return Err((
            ErrorCode::NotFound,
            format!("no tool `{}` in the catalogue", disable.tool_id),
        ));
    }
    let by = match client {
        Client::Desktop => "desktop",
        Client::Engine => "ctl",
    };
    let changed =
        delego_ledger::disable_tool(database, workspace, &disable.tool_id, by, event(), now)
            .map_err(|error| (ErrorCode::Internal, error.to_string()))?;
    if !changed {
        return Err((
            ErrorCode::Conflict,
            format!("`{}` is disabled already", disable.tool_id),
        ));
    }
    Ok(Message::ToolDisabled(ToolDisabled {
        tool_id: disable.tool_id.clone(),
    }))
}

/// Whether `tool.enable` may go on: the tool is disabled now. Checked before the native
/// confirmation is asked for.
pub fn check_enable(
    database: &Database,
    workspace: WorkspaceId,
    enable: &ToolEnable,
) -> Result<(), Refusal> {
    let reader = database
        .reader()
        .map_err(|error| (ErrorCode::Internal, error.to_string()))?;
    let disabled = delego_ledger::tool_disabled(&reader, workspace, &enable.tool_id)
        .map_err(|error| (ErrorCode::Internal, error.to_string()))?;
    if !disabled {
        return Err((
            ErrorCode::Conflict,
            format!("`{}` is not disabled", enable.tool_id),
        ));
    }
    Ok(())
}

/// `tool.enable`, after [`check_enable`] and Core's `widening`: the tool may be called again.
pub fn enable(
    database: &Database,
    workspace: WorkspaceId,
    enable: &ToolEnable,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let by = match client {
        Client::Desktop => "desktop (native confirmation)",
        Client::Engine => "ctl (dev-approvals)",
    };
    delego_ledger::enable_tool(database, workspace, &enable.tool_id, by, event(), now)
        .map_err(|error| (ErrorCode::Internal, error.to_string()))?;
    Ok(Message::ToolEnabled(ToolEnabled {
        tool_id: enable.tool_id.clone(),
    }))
}
