//! Tools disabled in the catalogue (M5 T5.13; ux.md §5.4).
//!
//! Invariants protected here:
//! - A tool is disabled per workspace by one row; enabling it again removes the row. The
//!   dispatcher gives it to the policy: a disabled tool runs for no call (the policy's rule 2b).
//! - Every change is an event on the workspace stream, in the same transaction; a change that
//!   changes nothing (disabling twice, enabling one not disabled) records nothing.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{EventId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::json;
use std::collections::BTreeSet;

/// Disables `tool` in `workspace` for `by`, with the event `tool.disabled`. Returns whether it
/// was enabled until now.
pub fn disable_tool(
    database: &Database,
    workspace: WorkspaceId,
    tool: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let tool = tool.to_string();
    let by = by.to_string();
    database.writer().transact(move |tx| {
        let added = tx.execute(
            "INSERT INTO disabled_tools (workspace_id, tool_id, disabled_by, disabled_at)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![workspace.to_string(), tool, by, now.unix_millis()],
        )?;
        if added == 0 {
            return Ok(false);
        }
        let body = json!({"tool_id": tool, "by": by});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool.disabled", &body, now)?;
        Ok(true)
    })
}

/// Enables `tool` again in `workspace` for `by`, with the event `tool.enabled`. Returns whether
/// it was disabled until now.
pub fn enable_tool(
    database: &Database,
    workspace: WorkspaceId,
    tool: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let tool = tool.to_string();
    let by = by.to_string();
    database.writer().transact(move |tx| {
        let removed = tx.execute(
            "DELETE FROM disabled_tools WHERE workspace_id = ?1 AND tool_id = ?2",
            params![workspace.to_string(), tool],
        )?;
        if removed == 0 {
            return Ok(false);
        }
        let body = json!({"tool_id": tool, "by": by});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "tool.enabled", &body, now)?;
        Ok(true)
    })
}

/// Whether `tool` is disabled in `workspace`.
pub fn tool_disabled(
    connection: &Connection,
    workspace: WorkspaceId,
    tool: &str,
) -> Result<bool, LedgerError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM disabled_tools WHERE workspace_id = ?1 AND tool_id = ?2)",
        params![workspace.to_string(), tool],
        |row| row.get(0),
    )?)
}

/// The tools disabled in `workspace`.
pub fn disabled_tools(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<BTreeSet<String>, LedgerError> {
    let mut statement =
        connection.prepare("SELECT tool_id FROM disabled_tools WHERE workspace_id = ?1")?;
    let rows = statement.query_map(params![workspace.to_string()], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
