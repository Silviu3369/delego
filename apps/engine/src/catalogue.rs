//! The tool catalogue (M3 T3.7, ux.md §5): each tool of this build with what it may do, where
//! it comes from, the skills that request it and its use as the record shows it. Read-only:
//! what may call a tool is decided by skills, a run's envelope and the policy, never here.

use delego_protocol::{ErrorCode, Message, ToolListing, ToolView};
use delego_skills::store;
use delego_skills::validate;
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
    descriptors: &BTreeMap<String, ToolDescriptor>,
    builtin: &BTreeSet<String>,
) -> Result<Message, Refusal> {
    let used = usage(reader)?;
    let requested = requested_by(reader)?;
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
            }
        })
        .collect();
    Ok(Message::ToolListing(ToolListing { tools }))
}
