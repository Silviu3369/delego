//! Curated memory through Core (M5 T5.7; ADR-017; architecture.md §13.2).
//!
//! - A model proposes (`memory.propose`, in the worker); the person keeps, rejects or corrects
//!   here. Keeping and correcting reach later model calls, so until M5 T5.8 decides the
//!   window's confirmation only `ctl` in development builds may do them (Silviu, 21 Nov 2026).
//!   Rejecting narrows and is open to every client.
//! - When Core creates a run it pins the kept items that hold now and that the run could read
//!   ([`delego_memory::for_run`]); a task never names them.

use crate::approvals::Client;
use delego_domain::{DataClass, EventId, MemoryItemId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{self as ledger, LedgerError, MemoryRecord, MemoryStatus};
use delego_protocol::{
    ErrorCode, MemoryCorrect, MemoryCorrected, MemoryItemView, MemoryKeep, MemoryKept,
    MemoryListing, MemoryReject, MemoryRejected, Message,
};
use delego_runtime::{MemoryPin, RunConfig};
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

/// Who may keep or correct an item now, and as whom it is recorded.
fn keeper(client: Client) -> Result<&'static str, Refusal> {
    match client {
        Client::Engine if cfg!(feature = "dev-approvals") => Ok("ctl (dev-approvals)"),
        Client::Engine => Err((
            ErrorCode::Refused,
            "keeping memory through ctl is for development builds until the window offers it \
             (M5 T5.8)"
                .to_string(),
        )),
        Client::Desktop => Err((
            ErrorCode::Refused,
            "keeping memory from the window arrives with M5 T5.8".to_string(),
        )),
    }
}

fn decider(client: Client) -> &'static str {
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
    let by = keeper(client)?;
    let record = ledger::keep_memory(
        database,
        workspace,
        &keep.memory_item_id,
        by,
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

pub fn correct(
    database: &Database,
    workspace: WorkspaceId,
    correct: &MemoryCorrect,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let by = keeper(client)?;
    let record = ledger::correct_memory(
        database,
        workspace,
        &correct.memory_item_id,
        MemoryItemId::new(&mut SystemIds),
        &correct.statement,
        by,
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
        })
        .collect();
    Ok(())
}
