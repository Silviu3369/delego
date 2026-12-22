//! Curated memory through Core (M5 T5.7; ADR-017; architecture.md §13.2).
//!
//! - A model proposes (`memory.propose`, in the worker); the person keeps, rejects or corrects
//!   here. Keeping and correcting reach later model calls as the person's statement, so the
//!   desktop's native confirmation completes them, and `ctl` does them only in development
//!   builds (M5 T5.8; Silviu, 21 Nov 2026): Core's `widening`, as for a provider. Each is
//!   checked first ([`check_keep`], [`check_correct`]), so the person confirms only a change
//!   Core will make. Rejecting narrows and is open to every client.
//! - When Core creates a run it pins the kept items that hold now and that the run could read
//!   ([`delego_memory::for_run`]); a task never names them.

use crate::approvals::Client;
use delego_domain::{DataClass, EventId, MemoryItemId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::check_memory_statement;
use delego_ledger::{self as ledger, LedgerError, MemoryRecord, MemoryStatus};
use delego_protocol::{
    ErrorCode, MemoryCorrect, MemoryCorrected, MemoryItemView, MemoryKeep, MemoryKept,
    MemoryListing, MemoryNoteProposed, MemoryNoteView, MemoryProposeNote, MemoryReject,
    MemoryRejected, Message,
};
use delego_runtime::{MemoryNotePin, MemoryPin, RunConfig};
use delego_storage::Database;
use serde_json::{Value, json};

pub type Refusal = (ErrorCode, String);

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        other => internal(other),
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A memory item version as clients see it.
pub fn view(record: &MemoryRecord) -> MemoryItemView {
    MemoryItemView {
        memory_item_id: record.id.clone(),
        memory_id: record.memory_id.clone(),
        version: record.version,
        statement: record.statement.clone(),
        sources: Value::Array(
            record
                .sources
                .iter()
                .map(|source| json!({"source_id": source.source_id, "passage": source.passage}))
                .collect(),
        ),
        data_class: record.data_class.as_str().to_string(),
        proposed_by_run: record.proposed_by_run.clone(),
        tainted: record.tainted,
        status: record.status.as_str().to_string(),
        decided_by: record.decided_by.clone(),
        decided_at_ms: record.decided_at.map(Timestamp::unix_millis),
        expires_at_ms: record.expires_at.map(Timestamp::unix_millis),
        supersedes: record.supersedes.clone(),
        created_at_ms: record.created_at.unix_millis(),
        note: record.note.as_ref().map(|note| MemoryNoteView {
            plan_run_id: note.plan_run_id.clone(),
            seq: note.seq,
            step: note.step_key.clone(),
            source_deleted: note.source_deleted,
        }),
        newer_versions: record.newer_versions.clone(),
        removals: record
            .removals
            .iter()
            .map(crate::knowledge::removal_view)
            .collect(),
    }
}

/// Every version of every item of the workspace.
pub fn list(
    database: &Database,
    workspace: WorkspaceId,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let items = ledger::memory_items(&reader, workspace, now).map_err(refusal)?;
    Ok(Message::MemoryListing(MemoryListing {
        items: items.iter().map(view).collect(),
    }))
}

/// As whom a decision completed in the native confirmation is recorded (a keep, a correction);
/// Core's `widening` let it through first. What needs no confirmation is [`decider`]'s.
pub(crate) fn keeper(client: Client) -> &'static str {
    match client {
        Client::Engine => "ctl (dev-approvals)",
        Client::Desktop => "desktop (native confirmation)",
    }
}

/// The latest version `id` of an item of `workspace`, if the person may still decide on it.
fn decidable(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    now: Timestamp,
) -> Result<MemoryRecord, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let record = ledger::memory_items(&reader, workspace, now)
        .map_err(refusal)?
        .into_iter()
        .find(|record| record.id == id)
        .ok_or_else(|| (ErrorCode::NotFound, format!("no memory item `{id}`")))?;
    match record.status {
        MemoryStatus::Superseded => Err((
            ErrorCode::Conflict,
            "this version was corrected: decide on its latest version".to_string(),
        )),
        MemoryStatus::Rejected => Err((ErrorCode::Conflict, "this item was rejected".to_string())),
        _ => Ok(record),
    }
}

fn check_expiry(expires_at_ms: Option<i64>, now: Timestamp) -> Result<(), Refusal> {
    match expires_at_ms {
        Some(at) if at <= now.unix_millis() => Err((
            ErrorCode::InvalidBody,
            "an expiry is in the future".to_string(),
        )),
        _ => Ok(()),
    }
}

/// That a decision on `record` names exactly the newer versions and removals it needs a look for
/// now (M9 T9.8). Invariant (T9.5's independent review, finding 2): the confirmation shows what
/// the decision will cover, and the decision covers only what it names, so a document changed or
/// removed since the window read the item refuses it.
fn check_marks(
    record: &MemoryRecord,
    newer_versions: &[String],
    removals: &[String],
) -> Result<(), Refusal> {
    let mut needed_newer = record.newer_versions.clone();
    let mut needed_removals: Vec<String> = record
        .removals
        .iter()
        .map(|removal| removal.removal_id.clone())
        .collect();
    let (mut newer, mut gone) = (newer_versions.to_vec(), removals.to_vec());
    for list in [
        &mut needed_newer,
        &mut needed_removals,
        &mut newer,
        &mut gone,
    ] {
        list.sort();
    }
    if newer != needed_newer || gone != needed_removals {
        return Err((
            ErrorCode::Conflict,
            "the documents this item rests on changed since the window read it: look again"
                .to_string(),
        ));
    }
    Ok(())
}

/// What keeping needs, checked before the confirmation is asked for.
pub fn check_keep(
    database: &Database,
    workspace: WorkspaceId,
    keep: &MemoryKeep,
    now: Timestamp,
) -> Result<(), Refusal> {
    check_expiry(keep.expires_at_ms, now)?;
    let record = decidable(database, workspace, &keep.memory_item_id, now)?;
    check_marks(&record, &keep.newer_versions, &keep.removals)
}

/// What a correction needs, checked before the confirmation is asked for.
pub fn check_correct(
    database: &Database,
    workspace: WorkspaceId,
    correct: &MemoryCorrect,
    now: Timestamp,
) -> Result<(), Refusal> {
    check_memory_statement(&correct.statement)
        .map_err(|reason| (ErrorCode::InvalidBody, reason))?;
    check_expiry(correct.expires_at_ms, now)?;
    let record = decidable(database, workspace, &correct.memory_item_id, now)?;
    check_marks(&record, &correct.newer_versions, &correct.removals)
}

/// As whom a decision that needs no native confirmation is recorded (a rejection, an undo, a
/// removal). The record never claims a confirmation that did not happen (M9 T9.10, found live).
pub(crate) fn decider(client: Client) -> &'static str {
    match client {
        Client::Engine => "ctl",
        Client::Desktop => "desktop",
    }
}

pub fn keep(
    database: &Database,
    workspace: WorkspaceId,
    keep: &MemoryKeep,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let by = keeper(client);
    let record = ledger::keep_memory(
        database,
        workspace,
        &keep.memory_item_id,
        // It covers the newer versions and removals its confirmation showed (M9 T9.8).
        ledger::PersonDecision {
            by,
            removals: &keep.removals,
            newer_versions: &keep.newer_versions,
        },
        keep.expires_at_ms.map(Timestamp::from_unix_millis),
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::MemoryKept(MemoryKept {
        item: view(&record),
    }))
}

pub fn reject(
    database: &Database,
    workspace: WorkspaceId,
    reject: &MemoryReject,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::reject_memory(
        database,
        workspace,
        &reject.memory_item_id,
        decider(client),
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::MemoryRejected(MemoryRejected {
        item: view(&record),
    }))
}

/// The person proposes a plan step's note as a memory candidate (M6 T6.8; Silviu, 6 Dec 2026):
/// only an observation, with exactly its text. It only proposes, so any client may send it; the
/// item is kept only through `memory.keep`, in the desktop's native confirmation.
pub fn propose_note(
    database: &Database,
    workspace: WorkspaceId,
    propose: &MemoryProposeNote,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let plan_run = propose.plan_run_id.parse().map_err(|_| {
        (
            ErrorCode::NotFound,
            format!("no plan run `{}`", propose.plan_run_id),
        )
    })?;
    let record = ledger::propose_note_as_memory(
        database,
        ledger::NoteForMemory {
            id: MemoryItemId::new(&mut SystemIds),
            workspace,
            plan_run,
            seq: propose.seq,
            by: decider(client).to_string(),
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::MemoryNoteProposed(MemoryNoteProposed {
        item: view(&record),
    }))
}

pub fn correct(
    database: &Database,
    workspace: WorkspaceId,
    correct: &MemoryCorrect,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let by = keeper(client);
    let record = ledger::correct_memory(
        database,
        workspace,
        &correct.memory_item_id,
        MemoryItemId::new(&mut SystemIds),
        &correct.statement,
        // It covers the newer versions and removals its confirmation showed (M9 T9.8).
        ledger::PersonDecision {
            by,
            removals: &correct.removals,
            newer_versions: &correct.newer_versions,
        },
        correct.expires_at_ms.map(Timestamp::from_unix_millis),
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::MemoryCorrected(MemoryCorrected {
        item: view(&record),
    }))
}

/// Pins the memory a new run is told: every item the person kept that holds now (not expired,
/// not waiting for review) and that the run could read, newest kept first. A task never names
/// memory: Core pins it.
pub fn pin_memory(
    database: &Database,
    workspace: WorkspaceId,
    now: Timestamp,
    config: &mut RunConfig,
) -> Result<(), Refusal> {
    if !config.memory.is_empty() {
        return Err((
            ErrorCode::InvalidBody,
            "a task never names memory: Core pins what the person kept".to_string(),
        ));
    }
    let class = DataClass::parse(&config.data_class).ok_or_else(|| {
        (
            ErrorCode::InvalidBody,
            format!("unknown data class `{}`", config.data_class),
        )
    })?;
    let reader = database.reader().map_err(internal)?;
    let kept: Vec<delego_memory::Kept> = ledger::memory_items(&reader, workspace, now)
        .map_err(refusal)?
        .into_iter()
        .filter(|record| record.status == MemoryStatus::Kept)
        .filter_map(|record| {
            Some(delego_memory::Kept {
                kept_at: record.decided_at?,
                id: record.id,
                memory_id: record.memory_id,
                version: record.version,
                statement: record.statement,
                data_class: record.data_class,
                proposed_by_run: record.proposed_by_run,
                origin_tainted: record.tainted,
                from_note: record.note.map(|note| delego_memory::FromNote {
                    plan_run_id: note.plan_run_id,
                    seq: note.seq,
                    step: note.step_key,
                }),
            })
        })
        .collect();
    config.memory = delego_memory::for_run(kept, class)
        .into_iter()
        .map(|item| MemoryPin {
            id: item.id,
            memory_id: item.memory_id,
            version: item.version,
            statement: item.statement,
            data_class: item.data_class.as_str().to_string(),
            kept_at_ms: item.kept_at.unix_millis(),
            proposed_by_run: item.proposed_by_run,
            origin_tainted: item.origin_tainted,
            from_note: item.from_note.map(|note| MemoryNotePin {
                plan_run_id: note.plan_run_id,
                seq: note.seq,
                step: note.step,
            }),
        })
        .collect();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_ledger::{DocumentRemoved, RemovalReason};

    fn item(newer: &[&str], removals: &[&str]) -> MemoryRecord {
        MemoryRecord {
            id: "m1".to_string(),
            memory_id: "mem-1".to_string(),
            version: 1,
            statement: "FreightDesk runs on HFX-APP01.".to_string(),
            sources: Vec::new(),
            data_class: DataClass::Internal,
            proposed_by_run: None,
            tainted: false,
            status: MemoryStatus::Review,
            decided_by: Some("desktop".to_string()),
            decided_at: Some(Timestamp::from_unix_millis(1)),
            expires_at: None,
            supersedes: None,
            created_at: Timestamp::from_unix_millis(1),
            note: None,
            removals: removals
                .iter()
                .map(|id| DocumentRemoved {
                    removal_id: (*id).to_string(),
                    source_id: "notes-v1".to_string(),
                    reason: RemovalReason::Gone,
                    removed_at: Timestamp::from_unix_millis(2),
                })
                .collect(),
            newer_versions: newer.iter().map(|id| (*id).to_string()).collect(),
        }
    }

    fn names(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_string()).collect()
    }

    /// M9 T9.8: keeping or correcting an item names exactly the newer versions and the removals
    /// it needs a look for now, in any order; one more, one fewer or another is refused as a
    /// conflict, so the person looks again.
    #[test]
    fn q27_a_memory_decision_names_exactly_its_newer_versions_and_removals() {
        let record = item(&["v3", "v2"], &["r2", "r1"]);
        assert!(check_marks(&record, &names(&["v2", "v3"]), &names(&["r1", "r2"])).is_ok());
        for (newer, removals) in [
            (vec![], vec!["r1", "r2"]),
            (vec!["v2"], vec!["r1", "r2"]),
            (vec!["v2", "v3", "v4"], vec!["r1", "r2"]),
            (vec!["v2", "v3"], vec![]),
            (vec!["v2", "v3"], vec!["r1"]),
            (vec!["v2", "v3"], vec!["r1", "r3"]),
        ] {
            let refused = check_marks(&record, &names(&newer), &names(&removals))
                .expect_err("not those it needs");
            assert_eq!(refused.0, ErrorCode::Conflict, "{newer:?} {removals:?}");
        }
        assert!(check_marks(&item(&[], &[]), &[], &[]).is_ok());
    }
}
