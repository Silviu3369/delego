//! Display preferences of a workspace (M3 T3.6b): the watchlist. A preference grants nothing
//! and decides nothing; it says only what the person pinned to keep in view. It is therefore not
//! an event on the workspace's chain: the stored value is the latest one, replaced as a whole.

use crate::LedgerError;
use delego_domain::{Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// The most items a watchlist holds.
pub const WATCHLIST_MAX: usize = 50;

/// The kinds of object a watchlist may name (ux.md §2.10).
pub const WATCH_KINDS: [&str; 7] = [
    "run", "artifact", "skill", "document", "model", "provider", "agent",
];

/// One pinned object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchItem {
    pub kind: String,
    pub id: String,
}

/// Whether `items` may be stored: at most [`WATCHLIST_MAX`] items, each of a kind of
/// [`WATCH_KINDS`], with an id of 1 to 256 printable ASCII characters without spaces, and no
/// item twice.
pub fn check_watchlist(items: &[WatchItem]) -> Result<(), String> {
    if items.len() > WATCHLIST_MAX {
        return Err(format!("a watchlist holds at most {WATCHLIST_MAX} items"));
    }
    for (index, item) in items.iter().enumerate() {
        if !WATCH_KINDS.contains(&item.kind.as_str()) {
            return Err(format!(
                "item {index}: the kind must be one of {}",
                WATCH_KINDS.join(", ")
            ));
        }
        let plain = !item.id.is_empty()
            && item.id.len() <= 256
            && item.id.bytes().all(|b| b.is_ascii_graphic());
        if !plain {
            return Err(format!(
                "item {index}: the id must be 1 to 256 printable ASCII characters, no spaces"
            ));
        }
        if items[..index].contains(item) {
            return Err(format!("item {index}: pinned twice"));
        }
    }
    Ok(())
}

/// The workspace's watchlist, in its order; empty when nothing was pinned.
pub fn watchlist(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<WatchItem>, LedgerError> {
    let stored: Option<String> = connection
        .query_row(
            "SELECT items_json FROM watchlists WHERE workspace_id = ?1",
            params![workspace.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(text) = stored else {
        return Ok(Vec::new());
    };
    let corrupt = || LedgerError::InvalidOperation("stored watchlist".to_string());
    let value: Value = serde_json::from_str(&text).map_err(|_| corrupt())?;
    let mut items = Vec::new();
    for entry in value.as_array().ok_or_else(corrupt)? {
        let text = |field: &str| {
            entry[field]
                .as_str()
                .map(str::to_string)
                .ok_or_else(corrupt)
        };
        items.push(WatchItem {
            kind: text("kind")?,
            id: text("id")?,
        });
    }
    Ok(items)
}

/// Replaces the workspace's watchlist. Refused, changing nothing, when [`check_watchlist`]
/// refuses the items.
pub fn set_watchlist(
    database: &Database,
    workspace: WorkspaceId,
    items: Vec<WatchItem>,
    now: Timestamp,
) -> Result<(), LedgerError> {
    check_watchlist(&items).map_err(LedgerError::InvalidOperation)?;
    let stored: Vec<Value> = items
        .iter()
        .map(|item| json!({ "kind": item.kind, "id": item.id }))
        .collect();
    let text = Value::Array(stored).to_string();
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO watchlists (workspace_id, items_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (workspace_id) DO UPDATE SET items_json = ?2, updated_at = ?3",
            params![workspace.to_string(), text, now.unix_millis()],
        )?;
        Ok(())
    })
}
