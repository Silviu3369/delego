//! Curated memory (M5 T5.7; ADR-017; architecture.md §13.2).
//!
//! Invariants:
//! - A model only proposes: [`propose_memory`] records an item as PROPOSED. Nothing becomes
//!   memory without the person's yes ([`keep_memory`], [`correct_memory`]), recorded with who
//!   decided and when.
//! - A correction supersedes, never overwrites: it is a new version of the same item, and the
//!   old version keeps its text with the status SUPERSEDED. Only the latest version is kept,
//!   corrected or rejected.
//! - A candidate from a tainted run is marked tainted, read from the run's own record.
//! - Every passage an item rests on is one the proposing run could read: a passage of its workspace, of a
//!   data class at most the run's. Secret data is never kept.
//! - EXPIRED and REVIEW are derived when an item is read, never stored: a kept item past its
//!   expiry, and a kept item citing a document that has a newer version, added after the item
//!   was last decided. Keeping it again after a look clears the review.
//! - Every change is an event on the workspace stream, in the same transaction.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{DataClass, EventId, MemoryItemId, RunId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// The longest statement a memory item may hold, in characters.
pub const MEMORY_STATEMENT_MAX_CHARS: usize = 1000;

/// The most passages one item may rest on.
pub const MEMORY_SOURCES_MAX: usize = 10;

/// An item's status as read. PROPOSED, KEPT, REJECTED and SUPERSEDED are stored; EXPIRED and
/// REVIEW are derived from a kept item when it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryStatus {
    Proposed,
    Kept,
    Rejected,
    Superseded,
    Expired,
    Review,
}

impl MemoryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryStatus::Proposed => "PROPOSED",
            MemoryStatus::Kept => "KEPT",
            MemoryStatus::Rejected => "REJECTED",
            MemoryStatus::Superseded => "SUPERSEDED",
            MemoryStatus::Expired => "EXPIRED",
            MemoryStatus::Review => "REVIEW",
        }
    }
}

/// One passage an item rests on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemorySource {
    pub source_id: String,
    pub passage: u32,
}

/// A model's proposal, from the run that makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryProposal {
    pub id: MemoryItemId,
    pub workspace: WorkspaceId,
    pub run: RunId,
    pub statement: String,
    pub sources: Vec<MemorySource>,
    /// The run's data class: what the statement may hold.
    pub data_class: DataClass,
    /// The proposing operation's idempotency key: the same proposal sent again is one item.
    pub key: String,
}

/// One version of a memory item, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRecord {
    pub id: String,
    pub memory_id: String,
    pub version: u32,
    pub statement: String,
    pub sources: Vec<MemorySource>,
    pub data_class: DataClass,
    pub proposed_by_run: Option<String>,
    pub tainted: bool,
    pub status: MemoryStatus,
    pub decided_by: Option<String>,
    pub decided_at: Option<Timestamp>,
    pub expires_at: Option<Timestamp>,
    pub supersedes: Option<String>,
    pub created_at: Timestamp,
}

fn invalid(reason: impl Into<String>) -> LedgerError {
    LedgerError::InvalidOperation(reason.into())
}

/// A statement a memory item may hold: 1 to [`MEMORY_STATEMENT_MAX_CHARS`] characters, not
/// blank, no control character but a line break (none could hide text from the person).
pub fn check_memory_statement(statement: &str) -> Result<(), String> {
    if statement.trim().is_empty() {
        return Err("a memory item states something: its statement is empty".to_string());
    }
    if statement.chars().count() > MEMORY_STATEMENT_MAX_CHARS {
        return Err(format!(
            "a memory item's statement is at most {MEMORY_STATEMENT_MAX_CHARS} characters"
        ));
    }
    if statement.chars().any(|c| c.is_control() && c != '\n') {
        return Err("a memory item's statement holds no control characters".to_string());
    }
    Ok(())
}

fn sources_json(sources: &[MemorySource]) -> Value {
    Value::Array(
        sources
            .iter()
            .map(|source| json!({"source_id": source.source_id, "passage": source.passage}))
            .collect(),
    )
}

/// Checks that the run could read every passage an item rests on: of its workspace, of a data class at
/// most `class`, and existing.
fn check_sources(
    tx: &Connection,
    workspace: WorkspaceId,
    class: DataClass,
    sources: &[MemorySource],
) -> Result<(), LedgerError> {
    if sources.len() > MEMORY_SOURCES_MAX {
        return Err(invalid(format!(
            "a memory item rests on at most {MEMORY_SOURCES_MAX} passages"
        )));
    }
    for source in sources {
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT workspace_id, data_class FROM sources WHERE id = ?1",
                params![source.source_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let readable = found.is_some_and(|(owner, source_class)| {
            owner == workspace.to_string()
                && DataClass::parse(&source_class).is_some_and(|source_class| source_class <= class)
        });
        let exists: bool = tx.query_row(
            "SELECT count(*) > 0 FROM passages WHERE source_id = ?1 AND ordinal = ?2",
            params![source.source_id, source.passage],
            |row| row.get(0),
        )?;
        if !readable || !exists {
            return Err(invalid(format!(
                "passage {} of `{}` is not one this run could read",
                source.passage, source.source_id
            )));
        }
    }
    Ok(())
}

/// Records a model's proposal as PROPOSED, with `memory.proposed`. The same operation's
/// proposal sent again answers the item it made.
pub fn propose_memory(
    database: &Database,
    proposal: MemoryProposal,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    check_memory_statement(&proposal.statement).map_err(invalid)?;
    if proposal.data_class == DataClass::Secret {
        return Err(invalid("secret data is never kept as memory"));
    }
    database.writer().transact(move |tx| {
        let earlier: Option<String> = tx
            .query_row(
                "SELECT id FROM memory_items WHERE proposal_key = ?1",
                params![proposal.key],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = earlier {
            return read(tx, &id, now)?.ok_or_else(|| invalid("the earlier proposal is gone"));
        }
        let run: Option<(String, i64)> = tx
            .query_row(
                "SELECT t.workspace_id, r.taint FROM runs r JOIN tasks t ON t.id = r.task_id
                 WHERE r.id = ?1",
                params![proposal.run.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((run_workspace, taint)) = run else {
            return Err(invalid("no such run"));
        };
        if run_workspace != proposal.workspace.to_string() {
            return Err(invalid("the run belongs to another workspace"));
        }
        check_sources(
            tx,
            proposal.workspace,
            proposal.data_class,
            &proposal.sources,
        )?;
        let id = proposal.id.to_string();
        let sources = sources_json(&proposal.sources);
        tx.execute(
            "INSERT INTO memory_items (id, memory_id, version, workspace_id, statement,
                                       sources_json, data_class, proposed_by_run, proposal_key,
                                       tainted, status, created_at)
             VALUES (?1, ?1, 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'PROPOSED', ?9)",
            params![
                id,
                proposal.workspace.to_string(),
                proposal.statement,
                sources.to_string(),
                proposal.data_class.as_str(),
                proposal.run.to_string(),
                proposal.key,
                taint,
                now.unix_millis()
            ],
        )?;
        let payload = json!({
            "memory_item_id": id,
            "memory_id": id,
            "version": 1,
            "run": proposal.run.to_string(),
            "tainted": taint == 1,
            "data_class": proposal.data_class.as_str(),
            "sources": sources,
            "statement": proposal.statement,
        });
        let stream = StreamId::Workspace(proposal.workspace);
        append_with_payload(tx, event_id, stream, "memory.proposed", &payload, now)?;
        read(tx, &id, now)?.ok_or_else(|| invalid("the proposal is gone"))
    })
}

/// The stored status of the latest version `id` of an item of `workspace`, or an error.
fn decidable(tx: &Connection, workspace: WorkspaceId, id: &str) -> Result<String, LedgerError> {
    let found: Option<(String, String)> = tx
        .query_row(
            "SELECT workspace_id, status FROM memory_items WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match found {
        Some((owner, status)) if owner == workspace.to_string() => match status.as_str() {
            "PROPOSED" | "KEPT" => Ok(status),
            "SUPERSEDED" => Err(invalid(
                "this version was corrected: decide on its latest version",
            )),
            _ => Err(invalid("this item was rejected")),
        },
        _ => Err(invalid(format!("no memory item `{id}`"))),
    }
}

fn check_expiry(expires_at: Option<Timestamp>, now: Timestamp) -> Result<(), LedgerError> {
    match expires_at {
        Some(at) if at <= now => Err(invalid("an expiry is in the future")),
        _ => Ok(()),
    }
}

/// The person keeps an item, proposed or kept (to look at it again after a review, or to set
/// its expiry), with `memory.kept`.
pub fn keep_memory(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    decided_by: &str,
    expires_at: Option<Timestamp>,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    check_expiry(expires_at, now)?;
    let (id, decided_by) = (id.to_string(), decided_by.to_string());
    database.writer().transact(move |tx| {
        decidable(tx, workspace, &id)?;
        tx.execute(
            "UPDATE memory_items SET status = 'KEPT', decided_by = ?2, decided_at = ?3,
                    expires_at = ?4
             WHERE id = ?1",
            params![
                id,
                decided_by,
                now.unix_millis(),
                expires_at.map(Timestamp::unix_millis)
            ],
        )?;
        let record = read(tx, &id, now)?.ok_or_else(|| invalid("the item is gone"))?;
        let payload = json!({
            "memory_item_id": id,
            "memory_id": record.memory_id,
            "by": decided_by,
            "expires_at_ms": expires_at.map(Timestamp::unix_millis),
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "memory.kept", &payload, now)?;
        Ok(record)
    })
}

/// The person rejects an item, proposed or kept, with `memory.rejected`. It narrows what later
/// runs are told.
pub fn reject_memory(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    decided_by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    let (id, decided_by) = (id.to_string(), decided_by.to_string());
    database.writer().transact(move |tx| {
        decidable(tx, workspace, &id)?;
        tx.execute(
            "UPDATE memory_items SET status = 'REJECTED', decided_by = ?2, decided_at = ?3
             WHERE id = ?1",
            params![id, decided_by, now.unix_millis()],
        )?;
        let record = read(tx, &id, now)?.ok_or_else(|| invalid("the item is gone"))?;
        let payload = json!({
            "memory_item_id": id,
            "memory_id": record.memory_id,
            "by": decided_by,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "memory.rejected", &payload, now)?;
        Ok(record)
    })
}

/// The person corrects an item, proposed or kept: a new version with `statement`, kept, and
/// the old version SUPERSEDED, with `memory.corrected`. The sources, data class, proposing run
/// and taint stay those of the item.
#[allow(clippy::too_many_arguments)]
pub fn correct_memory(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    new_id: MemoryItemId,
    statement: &str,
    decided_by: &str,
    expires_at: Option<Timestamp>,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    check_memory_statement(statement).map_err(invalid)?;
    check_expiry(expires_at, now)?;
    let (id, statement, decided_by) = (
        id.to_string(),
        statement.to_string(),
        decided_by.to_string(),
    );
    database.writer().transact(move |tx| {
        decidable(tx, workspace, &id)?;
        let old = read(tx, &id, now)?.ok_or_else(|| invalid("the item is gone"))?;
        let new = new_id.to_string();
        // One statement: a version still proposed gets the person's decision on it as it is
        // superseded (a decided version always has its decision on record; found in the window,
        // M5 T5.8).
        tx.execute(
            "UPDATE memory_items SET status = 'SUPERSEDED',
                    decided_by = COALESCE(decided_by, ?2),
                    decided_at = COALESCE(decided_at, ?3)
             WHERE id = ?1",
            params![id, decided_by, now.unix_millis()],
        )?;
        tx.execute(
            "INSERT INTO memory_items (id, memory_id, version, workspace_id, statement,
                                       sources_json, data_class, proposed_by_run, tainted,
                                       status, decided_by, decided_at, expires_at, supersedes,
                                       created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'KEPT', ?10, ?11, ?12, ?13, ?11)",
            params![
                new,
                old.memory_id,
                old.version + 1,
                workspace.to_string(),
                statement,
                sources_json(&old.sources).to_string(),
                old.data_class.as_str(),
                old.proposed_by_run,
                i64::from(old.tainted),
                decided_by,
                now.unix_millis(),
                expires_at.map(Timestamp::unix_millis),
                id
            ],
        )?;
        let payload = json!({
            "memory_item_id": new,
            "memory_id": old.memory_id,
            "version": old.version + 1,
            "supersedes": id,
            "by": decided_by,
            "statement": statement,
            "expires_at_ms": expires_at.map(Timestamp::unix_millis),
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "memory.corrected", &payload, now)?;
        read(tx, &new, now)?.ok_or_else(|| invalid("the correction is gone"))
    })
}

/// Every version of every memory item of `workspace`, item by item, with its status as of
/// `now`.
pub fn memory_items(
    connection: &Connection,
    workspace: WorkspaceId,
    now: Timestamp,
) -> Result<Vec<MemoryRecord>, LedgerError> {
    let ids: Vec<String> = {
        let mut statement = connection.prepare(
            "SELECT id FROM memory_items WHERE workspace_id = ?1 ORDER BY created_at, memory_id, version",
        )?;
        statement
            .query_map(params![workspace.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    let mut items = Vec::new();
    for id in ids {
        items.extend(read(connection, &id, now)?);
    }
    Ok(items)
}

/// One version of a memory item, with its status as of `now`.
pub fn memory_item(
    connection: &Connection,
    id: &str,
    now: Timestamp,
) -> Result<Option<MemoryRecord>, LedgerError> {
    read(connection, id, now)
}

struct Row {
    id: String,
    memory_id: String,
    version: i64,
    statement: String,
    sources: String,
    data_class: String,
    run: Option<String>,
    tainted: i64,
    status: String,
    decided_by: Option<String>,
    decided_at: Option<i64>,
    expires_at: Option<i64>,
    supersedes: Option<String>,
    created_at: i64,
}

fn corrupt(what: &str) -> LedgerError {
    LedgerError::InvalidOperation(format!("stored memory item: {what}"))
}

fn read(
    connection: &Connection,
    id: &str,
    now: Timestamp,
) -> Result<Option<MemoryRecord>, LedgerError> {
    let row = connection
        .query_row(
            "SELECT id, memory_id, version, statement, sources_json, data_class,
                    proposed_by_run, tainted, status, decided_by, decided_at, expires_at,
                    supersedes, created_at, workspace_id
             FROM memory_items WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    Row {
                        id: row.get(0)?,
                        memory_id: row.get(1)?,
                        version: row.get(2)?,
                        statement: row.get(3)?,
                        sources: row.get(4)?,
                        data_class: row.get(5)?,
                        run: row.get(6)?,
                        tainted: row.get(7)?,
                        status: row.get(8)?,
                        decided_by: row.get(9)?,
                        decided_at: row.get(10)?,
                        expires_at: row.get(11)?,
                        supersedes: row.get(12)?,
                        created_at: row.get(13)?,
                    },
                    row.get::<_, String>(14)?,
                ))
            },
        )
        .optional()?;
    let Some((row, workspace)) = row else {
        return Ok(None);
    };
    let sources: Vec<MemorySource> = serde_json::from_str::<Value>(&row.sources)
        .map_err(|_| corrupt("sources"))?
        .as_array()
        .ok_or_else(|| corrupt("sources"))?
        .iter()
        .map(|source| {
            Some(MemorySource {
                source_id: source["source_id"].as_str()?.to_string(),
                passage: u32::try_from(source["passage"].as_u64()?).ok()?,
            })
        })
        .collect::<Option<_>>()
        .ok_or_else(|| corrupt("a source"))?;
    let stored = match row.status.as_str() {
        "PROPOSED" => MemoryStatus::Proposed,
        "KEPT" => MemoryStatus::Kept,
        "REJECTED" => MemoryStatus::Rejected,
        "SUPERSEDED" => MemoryStatus::Superseded,
        _ => return Err(corrupt("status")),
    };
    let decided_at = row.decided_at.map(Timestamp::from_unix_millis);
    let expires_at = row.expires_at.map(Timestamp::from_unix_millis);
    let status = match stored {
        MemoryStatus::Kept if expires_at.is_some_and(|at| at <= now) => MemoryStatus::Expired,
        MemoryStatus::Kept
            if rests_on_a_newer_document(connection, &workspace, &sources, decided_at)? =>
        {
            MemoryStatus::Review
        }
        other => other,
    };
    Ok(Some(MemoryRecord {
        id: row.id,
        memory_id: row.memory_id,
        version: u32::try_from(row.version).map_err(|_| corrupt("version"))?,
        statement: row.statement,
        sources,
        data_class: DataClass::parse(&row.data_class).ok_or_else(|| corrupt("data class"))?,
        proposed_by_run: row.run,
        tainted: row.tainted == 1,
        status,
        decided_by: row.decided_by,
        decided_at,
        expires_at,
        supersedes: row.supersedes,
        created_at: Timestamp::from_unix_millis(row.created_at),
    }))
}

/// Whether a document a kept item rests on has a newer version, added after the item was last
/// decided: the item then needs the person's look again (architecture.md §13.2: a source's
/// deletion, and here its replacement, sends the items derived from it back for review).
fn rests_on_a_newer_document(
    connection: &Connection,
    workspace: &str,
    sources: &[MemorySource],
    decided_at: Option<Timestamp>,
) -> Result<bool, LedgerError> {
    let since = decided_at.map_or(i64::MIN, Timestamp::unix_millis);
    for source in sources {
        let newer: bool = connection.query_row(
            "SELECT count(*) > 0 FROM sources used
             JOIN sources later ON later.workspace_id = used.workspace_id
                               AND later.origin = used.origin
                               AND later.version > used.version
             WHERE used.id = ?1 AND used.workspace_id = ?2 AND later.fetched_at > ?3",
            params![source.source_id, workspace, since],
            |row| row.get(0),
        )?;
        if newer {
            return Ok(true);
        }
    }
    Ok(false)
}
