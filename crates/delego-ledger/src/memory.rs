//! Curated memory (M5 T5.7; ADR-017; architecture.md §13.2).
//!
//! Invariants:
//! - A model only proposes: [`propose_memory`] records an item as PROPOSED. Nothing becomes
//!   memory without the person's yes ([`keep_memory`], [`correct_memory`]), recorded with who
//!   decided and when.
//! - A correction supersedes, never overwrites: it is a new version of the same item, and the
//!   old version keeps its text with the status SUPERSEDED. Only the latest version is kept,
//!   corrected or rejected.
//! - A candidate from a tainted run is marked tainted, read from the run's own record; so is one
//!   resting on a passage of a document Delego cannot vouch for, synced or added through the
//!   inbox, whatever run makes it (ADR-036, 8; independent review of T9.8, finding 4).
//! - Every passage an item rests on is one the proposing run could read: a passage of its workspace, of a
//!   data class at most the run's. Secret data is never kept.
//! - EXPIRED and REVIEW are derived when an item is read, never stored: a kept item past its
//!   expiry, and a kept item citing a document that has a newer version, or that is removed,
//!   which no decision of the person on the item covers (ADR-036, 8). A decision covers the
//!   newer versions and removals its confirmation showed, compared by version, never by time
//!   (M9 T9.8). Keeping it again after a look clears the review.
//! - Every change is an event on the workspace stream, in the same transaction.
//! - A step's note becomes a candidate only by the person's act ([`propose_note_as_memory`], M6
//!   T6.8): only an observation, with exactly its text, its class, the run that wrote it and that
//!   run's taint, resting on a passage that run could read. A note becomes at most one candidate.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::synced_files::{
    DocumentRemoved, PersonDecision, RestingOn, check_not_removed, removals_to_see, see_removals,
};
use delego_domain::{DataClass, EventId, MemoryItemId, PlanRunId, RunId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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

/// The note a memory item comes from (M6 T6.8): its plan run, its number there and its step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryNote {
    pub plan_run_id: String,
    pub seq: i64,
    pub step_key: String,
    /// Whether the note itself was deleted under retention (M7 T7.9): the item keeps its words,
    /// and says so.
    pub source_deleted: bool,
}

/// The person's act of proposing a step's note as memory (M6 T6.8; Silviu, 6 Dec 2026).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteForMemory {
    /// The candidate's id, if the note has none yet.
    pub id: MemoryItemId,
    pub workspace: WorkspaceId,
    pub plan_run: PlanRunId,
    /// The note's number in its plan run.
    pub seq: i64,
    /// Who proposed it: the person.
    pub by: String,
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
    /// The note it comes from, if the person proposed a step's note (M6 T6.8).
    pub note: Option<MemoryNote>,
    /// Each document it rests on that is removed now and the person has not seen removed, by the
    /// document's origin (M9 T9.5).
    pub removals: Vec<DocumentRemoved>,
    /// For each document it rests on, not removed now, that has a version newer than the one it
    /// cites and than any the person was shown on deciding it: that newest version (a source
    /// id), by the document's origin (M9 T9.8). Only for a proposed or kept item.
    pub newer_versions: Vec<String>,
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
/// Answers whether any of the passages is of a tainted document (`sources.taint`).
fn check_sources(
    tx: &Connection,
    workspace: WorkspaceId,
    class: DataClass,
    sources: &[MemorySource],
) -> Result<bool, LedgerError> {
    if sources.len() > MEMORY_SOURCES_MAX {
        return Err(invalid(format!(
            "a memory item rests on at most {MEMORY_SOURCES_MAX} passages"
        )));
    }
    let mut tainted = false;
    for source in sources {
        let found: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT workspace_id, data_class, taint FROM sources WHERE id = ?1",
                params![source.source_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        tainted |= found.as_ref().is_some_and(|(_, _, taint)| *taint == 1);
        let readable = found.is_some_and(|(owner, source_class, _)| {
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
        check_not_removed(tx, &source.source_id)?;
    }
    Ok(tainted)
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
        let Some((run_workspace, run_taint)) = run else {
            return Err(invalid("no such run"));
        };
        if run_workspace != proposal.workspace.to_string() {
            return Err(invalid("the run belongs to another workspace"));
        }
        let passages_tainted = check_sources(
            tx,
            proposal.workspace,
            proposal.data_class,
            &proposal.sources,
        )?;
        let taint = i64::from(run_taint == 1 || passages_tainted);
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

fn note_json(note: &MemoryNote) -> Value {
    json!({"plan_run_id": note.plan_run_id, "seq": note.seq, "step_key": note.step_key})
}

/// A step's note as stored in `plan_notes` (M6 T6.8): named fields, so no two columns can be
/// swapped silently.
struct StoredNote {
    step_key: String,
    /// The run that wrote it.
    run: String,
    kind: String,
    text: String,
    passage_json: Option<String>,
    data_class: String,
}

/// Note `seq` of plan run `plan_run`, if that plan run is `workspace`'s. Another workspace's plan
/// run reads as having no such note, so its existence is not revealed.
fn stored_note(
    tx: &Connection,
    workspace: WorkspaceId,
    plan_run: &str,
    seq: i64,
) -> Result<Option<StoredNote>, LedgerError> {
    let note = tx
        .query_row(
            "SELECT n.step_key, n.run_id, n.kind, n.text, n.passage_json, n.data_class
             FROM plan_notes n JOIN plan_runs p ON p.id = n.plan_run_id
             WHERE n.plan_run_id = ?1 AND n.seq = ?2 AND p.workspace_id = ?3",
            params![plan_run, seq, workspace.to_string()],
            |row| {
                Ok(StoredNote {
                    step_key: row.get(0)?,
                    run: row.get(1)?,
                    kind: row.get(2)?,
                    text: row.get(3)?,
                    passage_json: row.get(4)?,
                    data_class: row.get(5)?,
                })
            },
        )
        .optional()?;
    Ok(note)
}

/// The passage a stored note rests on, as a memory source: none, or exactly one
/// `{"source_id", "passage"}`. Anything else is refused here, never read with a default.
fn note_sources(passage_json: Option<&str>) -> Result<Vec<MemorySource>, LedgerError> {
    let Some(passage_json) = passage_json else {
        return Ok(Vec::new());
    };
    let malformed = || invalid("a stored note's passage is malformed");
    let passage: Value = serde_json::from_str(passage_json).map_err(|_| malformed())?;
    let source_id = passage["source_id"].as_str().ok_or_else(malformed)?;
    let ordinal = passage["passage"].as_u64().ok_or_else(malformed)?;
    let ordinal = u32::try_from(ordinal).map_err(|_| malformed())?;
    Ok(vec![MemorySource {
        source_id: source_id.to_string(),
        passage: ordinal,
    }])
}

/// The latest version of the item first proposed with `key`, if any: an item as it is now, so
/// a note proposed again never answers a version the person has since corrected.
fn latest_version_for_key(tx: &Connection, key: &str) -> Result<Option<String>, LedgerError> {
    let id = tx
        .query_row(
            "SELECT id FROM memory_items
             WHERE memory_id = (SELECT memory_id FROM memory_items WHERE proposal_key = ?1)
             ORDER BY version DESC LIMIT 1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id)
}

/// The person proposes a step's note as a memory candidate (M6 T6.8; Silviu, 6 Dec 2026): it is
/// recorded as PROPOSED, with `memory.proposed`, and becomes memory only when the person keeps
/// it. Invariants: only an observation of a plan run of `workspace`; exactly its text; the note's
/// data class, never SECRET; the run that wrote it as the proposing run, with that run's taint;
/// the passage it rests on, if any, one that run could read. A note becomes at most one
/// candidate: proposing it again answers that item's latest version as it is, so a rejected one
/// stays rejected.
pub fn propose_note_as_memory(
    database: &Database,
    proposal: NoteForMemory,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    database.writer().transact(move |tx| {
        let plan_run = proposal.plan_run.to_string();
        let seq = proposal.seq;
        let key = format!("note:{plan_run}:{seq}");
        let Some(note) = stored_note(tx, proposal.workspace, &plan_run, seq)? else {
            // A note deleted under retention (M7 T7.9; independent review, finding 6): the
            // candidate made from it, if any, is answered as for any note; otherwise the refusal
            // says the note was deleted.
            if crate::retention::note_deleted(tx, proposal.workspace, &plan_run, seq)? {
                if let Some(id) = latest_version_for_key(tx, &key)? {
                    return read(tx, &id, now)?
                        .ok_or_else(|| invalid("the earlier proposal is gone"));
                }
                return Err(invalid(format!(
                    "note {seq} of plan run `{plan_run}` was deleted under retention"
                )));
            }
            return Err(invalid(format!("plan run `{plan_run}` has no note {seq}")));
        };
        // A note becomes at most one candidate, checked before anything else about it.
        if let Some(id) = latest_version_for_key(tx, &key)? {
            return read(tx, &id, now)?.ok_or_else(|| invalid("the earlier proposal is gone"));
        }
        if note.kind != "OBSERVATION" {
            return Err(invalid(
                "only an observation becomes memory: a question or a blocker is not a fact to \
                 remember",
            ));
        }
        check_memory_statement(&note.text).map_err(invalid)?;
        let class =
            DataClass::parse(&note.data_class).ok_or_else(|| invalid("a stored note's class"))?;
        if class == DataClass::Secret {
            return Err(invalid("secret data is never kept as memory"));
        }
        let sources = note_sources(note.passage_json.as_deref())?;
        let passages_tainted = check_sources(tx, proposal.workspace, class, &sources)?;
        let run_taint: i64 = tx.query_row(
            "SELECT taint FROM runs WHERE id = ?1",
            params![note.run],
            |row| row.get(0),
        )?;
        let taint = i64::from(run_taint == 1 || passages_tainted);
        let origin = MemoryNote {
            plan_run_id: plan_run.clone(),
            seq,
            step_key: note.step_key,
            source_deleted: false,
        };
        let id = proposal.id.to_string();
        let sources = sources_json(&sources);
        tx.execute(
            "INSERT INTO memory_items (id, memory_id, version, workspace_id, statement,
                                       sources_json, data_class, proposed_by_run, proposal_key,
                                       tainted, status, created_at, note_json)
             VALUES (?1, ?1, 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'PROPOSED', ?9, ?10)",
            params![
                id,
                proposal.workspace.to_string(),
                note.text,
                sources.to_string(),
                class.as_str(),
                note.run,
                key,
                taint,
                now.unix_millis(),
                note_json(&origin).to_string()
            ],
        )?;
        let payload = json!({
            "memory_item_id": id,
            "memory_id": id,
            "version": 1,
            "run": note.run,
            "tainted": taint == 1,
            "data_class": class.as_str(),
            "sources": sources,
            "statement": note.text,
            "note": {"plan_run_id": origin.plan_run_id, "seq": origin.seq, "step": origin.step_key},
            "by": proposal.by,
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
/// its expiry), with `memory.kept`. A document of its removed unseen by `decision` leaves it in
/// REVIEW.
pub fn keep_memory(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    decision: PersonDecision<'_>,
    expires_at: Option<Timestamp>,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    check_expiry(expires_at, now)?;
    let (id, decided_by) = (id.to_string(), decision.by.to_string());
    let removals = decision.removals.to_vec();
    let newer_versions = decision.newer_versions.to_vec();
    database.writer().transact(move |tx| {
        decidable(tx, workspace, &id)?;
        let item = read(tx, &id, now)?.ok_or_else(|| invalid("the item is gone"))?;
        let decision = PersonDecision {
            by: &decided_by,
            removals: &removals,
            newer_versions: &newer_versions,
        };
        let seen = RestingOn::Memory(&item.memory_id);
        let seen = see_removals(tx, workspace, seen, &item.removals, decision, now)?;
        let memory_id = &item.memory_id;
        let newest = &item.newer_versions;
        let shown = see_newer_versions(tx, workspace, memory_id, newest, decision, now)?;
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
            "removals": seen,
            "newer_versions": shown,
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
    decision: PersonDecision<'_>,
    expires_at: Option<Timestamp>,
    event_id: EventId,
    now: Timestamp,
) -> Result<MemoryRecord, LedgerError> {
    check_memory_statement(statement).map_err(invalid)?;
    check_expiry(expires_at, now)?;
    let (id, statement, decided_by) = (
        id.to_string(),
        statement.to_string(),
        decision.by.to_string(),
    );
    let removals = decision.removals.to_vec();
    let newer_versions = decision.newer_versions.to_vec();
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
                                       created_at, note_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'KEPT', ?10, ?11, ?12, ?13, ?11, ?14)",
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
                id,
                old.note.as_ref().map(|note| note_json(note).to_string())
            ],
        )?;
        let decision = PersonDecision {
            by: &decided_by,
            removals: &removals,
            newer_versions: &newer_versions,
        };
        let seen = RestingOn::Memory(&old.memory_id);
        let seen = see_removals(tx, workspace, seen, &old.removals, decision, now)?;
        let memory_id = &old.memory_id;
        let newest = &old.newer_versions;
        let shown = see_newer_versions(tx, workspace, memory_id, newest, decision, now)?;
        let payload = json!({
            "memory_item_id": new,
            "memory_id": old.memory_id,
            "version": old.version + 1,
            "supersedes": id,
            "by": decided_by,
            "statement": statement,
            "expires_at_ms": expires_at.map(Timestamp::unix_millis),
            "removals": seen,
            "newer_versions": shown,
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
    note: Option<String>,
    /// Whether the note it comes from was deleted under retention (M7 T7.9).
    note_deleted: bool,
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
                    supersedes, created_at, workspace_id, note_json,
                    EXISTS (SELECT 1 FROM note_tombstones t
                            WHERE t.plan_run_id = json_extract(note_json, '$.plan_run_id')
                              AND t.seq = json_extract(note_json, '$.seq'))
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
                        note: row.get(15)?,
                        note_deleted: row.get(16)?,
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
    let note = match &row.note {
        None => None,
        Some(text) => {
            let note: Value = serde_json::from_str(text).map_err(|_| corrupt("note"))?;
            Some(MemoryNote {
                plan_run_id: note["plan_run_id"]
                    .as_str()
                    .ok_or_else(|| corrupt("note"))?
                    .to_string(),
                seq: note["seq"].as_i64().ok_or_else(|| corrupt("note"))?,
                step_key: note["step_key"]
                    .as_str()
                    .ok_or_else(|| corrupt("note"))?
                    .to_string(),
                source_deleted: row.note_deleted,
            })
        }
    };
    let (removals, newer_versions) = match stored {
        MemoryStatus::Proposed | MemoryStatus::Kept => {
            let item = RestingOn::Memory(&row.memory_id);
            (
                removals_to_see(connection, item, versions_of(&sources))?,
                newer_documents(connection, &workspace, &row.memory_id, &sources)?,
            )
        }
        _ => (Vec::new(), Vec::new()),
    };
    let decided_at = row.decided_at.map(Timestamp::from_unix_millis);
    let expires_at = row.expires_at.map(Timestamp::from_unix_millis);
    let status = match stored {
        MemoryStatus::Kept if expires_at.is_some_and(|at| at <= now) => MemoryStatus::Expired,
        MemoryStatus::Kept if !removals.is_empty() => MemoryStatus::Review,
        MemoryStatus::Kept if !newer_versions.is_empty() => MemoryStatus::Review,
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
        note,
        removals,
        newer_versions,
    }))
}

/// The document versions an item rests on.
fn versions_of(sources: &[MemorySource]) -> impl Iterator<Item = &str> {
    sources.iter().map(|source| source.source_id.as_str())
}

/// For each document the item `memory_id` cites (`sources`), not removed now: its newest version,
/// when newer than the newest version of it the item cites and than the newest one the person was
/// shown on deciding the item (`memory_versions_seen`). By the documents' origins. Invariant (M9
/// T9.8): compared by version, never by time, so a version a sync added while the confirmation
/// was open, or that a removal hid, still counts, and a clock that went back hides none.
fn newer_documents(
    connection: &Connection,
    workspace: &str,
    memory_id: &str,
    sources: &[MemorySource],
) -> Result<Vec<String>, LedgerError> {
    // Prepared once per connection: Memory lists every item.
    let mut statement = connection.prepare_cached(
        "SELECT used.origin, used.version, (
           SELECT newest.id FROM sources newest
           WHERE newest.workspace_id = used.workspace_id AND newest.origin = used.origin
             AND newest.version > used.version
             AND newest.version > COALESCE((
               SELECT MAX(seen_version.version) FROM memory_versions_seen seen
               JOIN sources seen_version ON seen_version.id = seen.source_id
               WHERE seen.memory_id = ?2 AND seen.origin = used.origin), 0)
           ORDER BY newest.version DESC LIMIT 1)
         FROM sources used
         WHERE used.id = ?1 AND used.workspace_id = ?3 AND NOT EXISTS (
           SELECT 1 FROM document_removals gone
           WHERE gone.workspace_id = used.workspace_id AND gone.origin = used.origin
             AND gone.returned_at IS NULL)",
    )?;
    // Each document once, by the newest version of it the item cites.
    let mut found: BTreeMap<String, (i64, Option<String>)> = BTreeMap::new();
    for source in sources {
        let row = statement
            .query_row(params![source.source_id, memory_id, workspace], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .optional()?;
        let Some((origin, version, newest)) = row else {
            continue;
        };
        if found
            .get(&origin)
            .is_some_and(|(known, _)| *known >= version)
        {
            continue;
        }
        found.insert(origin, (version, newest));
    }
    Ok(found
        .into_values()
        .filter_map(|(_, newest)| newest)
        .collect())
}

/// Records that the person's decision on memory item `memory_id` covers those of `newest` (its
/// `newer_versions`) that its confirmation showed (`decision.newer_versions`). Answers them.
fn see_newer_versions(
    tx: &Connection,
    workspace: WorkspaceId,
    memory_id: &str,
    newest: &[String],
    decision: PersonDecision<'_>,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let mut covered = Vec::new();
    for source_id in newest {
        if !decision.newer_versions.contains(source_id) {
            continue;
        }
        tx.execute(
            "INSERT INTO memory_versions_seen
               (memory_id, workspace_id, origin, source_id, seen_by, seen_at)
             SELECT ?1, ?2, origin, id, ?4, ?5 FROM sources WHERE id = ?3",
            params![
                memory_id,
                workspace.to_string(),
                source_id,
                decision.by,
                now.unix_millis()
            ],
        )?;
        covered.push(source_id.clone());
    }
    Ok(covered)
}
