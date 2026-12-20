//! The event log and its hash chain (architecture.md §9, §15.1; gate Q21).
//!
//! Every state change is committed together with its event, in one transaction: [`Ledger::record`]
//! is the only public way to write, and it takes both. Each event gets the next sequence number
//! of its stream and a hash that covers its fields and the previous event's hash, so a later edit,
//! deletion, insertion or reordering of rows breaks the chain and [`verify_chain`] reports where.
//! The chain is tamper-evident, not tamper-proof: code running as the same user can rewrite it
//! whole (ADR-024).

use delego_domain::chain::{self, ChainFields};
use delego_domain::{EventId, PlanRunId, RunId, Timestamp, WorkspaceId};
use delego_storage::rusqlite::{self, Connection, OptionalExtension, Transaction, params};
use delego_storage::{Database, StorageError};
use std::fmt;

/// Domain-separation tags of the event hash and of a stream's genesis hash (defined with the
/// chain's documents in `delego_domain::chain`, which the bundle verifier shares, M7 T7.10).
pub use delego_domain::chain::{EVENT_HASH_TAG, GENESIS_HASH_TAG};

/// The stream an event belongs to: a run, a plan run, or a workspace for events not tied to
/// either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamId {
    Run(RunId),
    Workspace(WorkspaceId),
    /// One run of a plan (M6 T6.1, ADR-034): its start, each step started and closed, and how it
    /// ended. A step's own work is on its run's stream.
    Plan(PlanRunId),
}

impl StreamId {
    /// The stored form: the UUID of the run, plan run or workspace (all are UUIDv7, so they never
    /// clash).
    pub fn as_text(&self) -> String {
        match self {
            StreamId::Run(id) => id.to_string(),
            StreamId::Workspace(id) => id.to_string(),
            StreamId::Plan(id) => id.to_string(),
        }
    }
}

/// An event to append. The ledger assigns `seq`, `gseq` and the hashes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEvent {
    pub id: EventId,
    pub stream: StreamId,
    /// Lowercase name such as `run.created`: letters, digits, `.` and `_`.
    pub kind: String,
    pub schema_version: u32,
    pub causation_id: Option<EventId>,
    pub correlation_id: Option<EventId>,
    pub payload_ref: Option<String>,
    pub payload_hash: Option<[u8; 32]>,
    pub created_at: Timestamp,
}

/// An event as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    pub gseq: i64,
    pub id: String,
    pub stream_id: String,
    pub seq: i64,
    pub kind: String,
    pub schema_version: i64,
    pub causation_id: Option<String>,
    pub correlation_id: Option<String>,
    pub payload_ref: Option<String>,
    pub payload_hash: Option<Vec<u8>>,
    pub prev_hash: Vec<u8>,
    pub hash: Vec<u8>,
    pub created_at: i64,
}

/// Recording or reading the ledger failed.
#[derive(Debug)]
pub enum LedgerError {
    Storage(StorageError),
    InvalidEvent(String),
    InvalidOperation(String),
    /// The step already has an operation for a different action.
    StepConflict {
        step_key: String,
    },
    UnknownRun,
    UnknownOperation,
    InvalidTransition(delego_domain::TransitionError),
    /// A newer lease exists: this worker no longer owns the run (architecture.md §8.6).
    StaleFence {
        presented: i64,
        current: i64,
    },
    InvalidLease(String),
    /// The lease expired or was taken over; the worker must stop dispatching.
    LeaseLost,
    UnknownApproval,
    /// The approval exists but cannot authorise this dispatch; the reason says why.
    ApprovalUnusable(String),
    /// The grant a decision relied on cannot authorise this dispatch now (revoked, expired or
    /// unknown); the reason says why (M5 T5.15).
    GrantUnusable(String),
    /// No open attempt with this id for the operation.
    UnknownAttempt,
    UnknownProvider,
    /// A provider with this id exists or existed; its endpoint never changes and its id is never
    /// taken again (add another provider).
    ProviderExists,
    /// The provider is pinned by these runs, not yet finished (M5 T5.20).
    ProviderInUse(Vec<String>),
    /// No active account with this id.
    UnknownAccount,
    /// An active account has this name, and so this token name.
    AccountExists,
    /// No active agent with this id (M5 T5.3).
    UnknownAgent,
    /// An agent with this id exists or existed; ids are never taken again.
    AgentExists,
    /// No active tool server with this id (M5 T5.11).
    UnknownToolServer,
    /// An active tool server has this name, and so the tool ids it gives.
    ToolServerExists,
    /// The tool server does not list a tool of this name.
    UnknownTool,
    /// No active source that syncs with this id in the workspace (M9 T9.5).
    UnknownSyncSource,
    /// Another repository answers under the name of the source's (ADR-036, 3).
    AnotherRepository,
    /// The source's folder overlaps that of this other source of the same repository, by its
    /// name (ADR-036, 1).
    SourcesOverlap(String),
    /// The tool is listed now with another digest than the one the review was given for.
    ToolChanged,
}

impl From<StorageError> for LedgerError {
    fn from(error: StorageError) -> Self {
        LedgerError::Storage(error)
    }
}

impl From<rusqlite::Error> for LedgerError {
    fn from(error: rusqlite::Error) -> Self {
        LedgerError::Storage(StorageError::Sqlite(error))
    }
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LedgerError::Storage(error) => write!(f, "{error}"),
            LedgerError::InvalidEvent(reason) => write!(f, "invalid event: {reason}"),
            LedgerError::InvalidOperation(reason) => write!(f, "invalid operation: {reason}"),
            LedgerError::StepConflict { step_key } => {
                write!(
                    f,
                    "step `{step_key}` already has an operation for another action"
                )
            }
            LedgerError::UnknownRun => write!(f, "unknown run"),
            LedgerError::UnknownOperation => write!(f, "unknown operation for this run"),
            LedgerError::InvalidTransition(error) => write!(f, "{error}"),
            LedgerError::StaleFence { presented, current } => write!(
                f,
                "stale fence {presented}: the run's lease has fence {current}"
            ),
            LedgerError::InvalidLease(reason) => write!(f, "invalid lease: {reason}"),
            LedgerError::LeaseLost => write!(f, "the lease expired or was taken over"),
            LedgerError::UnknownApproval => write!(f, "unknown approval"),
            LedgerError::ApprovalUnusable(reason) => write!(f, "approval unusable: {reason}"),
            LedgerError::GrantUnusable(reason) => write!(f, "grant unusable: {reason}"),
            LedgerError::UnknownAttempt => write!(f, "no open attempt with this id"),
            LedgerError::UnknownProvider => write!(f, "unknown provider"),
            LedgerError::ProviderExists => write!(
                f,
                "a provider with this id exists or existed; its endpoint never changes and its id \
                 is never taken again, add another provider"
            ),
            LedgerError::ProviderInUse(runs) => write!(
                f,
                "runs not yet finished use this provider: {}; let them finish or cancel them first",
                runs.join(", ")
            ),
            LedgerError::UnknownAccount => write!(f, "no active account with this id"),
            LedgerError::AccountExists => write!(
                f,
                "an account with this name exists; remove it first or choose another name"
            ),
            LedgerError::UnknownAgent => write!(f, "no active agent with this id"),
            LedgerError::AgentExists => write!(f, "an agent with this id exists or existed"),
            LedgerError::UnknownToolServer => write!(f, "no active tool server with this id"),
            LedgerError::ToolServerExists => write!(
                f,
                "a tool server with this name exists; remove it first or choose another name"
            ),
            LedgerError::UnknownSyncSource => write!(f, "no active source with this id"),
            LedgerError::AnotherRepository => write!(
                f,
                "another repository answers under this name: nothing of it is read"
            ),
            LedgerError::SourcesOverlap(name) => write!(
                f,
                "this folder overlaps `{name}`, another source of the same repository: a file has \
                 one data class and is kept once"
            ),
            LedgerError::UnknownTool => write!(f, "the tool server lists no tool of this name"),
            LedgerError::ToolChanged => write!(
                f,
                "the tool changed since it was listed for this review; refresh the server and review it again"
            ),
        }
    }
}

impl std::error::Error for LedgerError {}

/// The ledger's write side.
pub struct Ledger<'a> {
    database: &'a Database,
}

impl<'a> Ledger<'a> {
    pub fn new(database: &'a Database) -> Self {
        Ledger { database }
    }

    /// Runs `change` and appends `event` in one transaction: both are committed, or neither.
    ///
    /// Invariant: no state change is recorded without its event, and no event without its
    /// change. If `change` fails, or the event cannot be appended, the transaction rolls back.
    pub fn record<T, F>(&self, event: NewEvent, change: F) -> Result<(T, StoredEvent), LedgerError>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T, StorageError> + Send + 'static,
        T: Send + 'static,
    {
        validate(&event)?;
        Ok(self.database.writer().write(move |tx| {
            let value = change(tx)?;
            let stored = append(tx, &event)?;
            Ok((value, stored))
        })?)
    }
}

fn validate(event: &NewEvent) -> Result<(), LedgerError> {
    let kind_ok = !event.kind.is_empty()
        && event
            .kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_');
    if !kind_ok {
        return Err(LedgerError::InvalidEvent(format!("kind `{}`", event.kind)));
    }
    if event.schema_version == 0 {
        return Err(LedgerError::InvalidEvent("schema_version 0".to_string()));
    }
    if event.created_at.unix_millis() < 0 {
        return Err(LedgerError::InvalidEvent(
            "created_at before 1970".to_string(),
        ));
    }
    Ok(())
}

/// Appends inside the caller's transaction (a `BEGIN IMMEDIATE` one, so reading the stream's
/// last event and inserting the next cannot race with another process).
pub(crate) fn append(tx: &Transaction<'_>, event: &NewEvent) -> Result<StoredEvent, StorageError> {
    let stream_id = event.stream.as_text();
    let last: Option<(i64, Vec<u8>)> = tx
        .query_row(
            "SELECT seq, hash FROM events WHERE stream_id = ?1 ORDER BY seq DESC LIMIT 1",
            params![stream_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (seq, prev_hash) = match last {
        Some((seq, hash)) => (seq + 1, hash),
        None => (1, genesis_hash(&stream_id).to_vec()),
    };

    let mut stored = StoredEvent {
        gseq: 0,
        id: event.id.to_string(),
        stream_id,
        seq,
        kind: event.kind.clone(),
        schema_version: i64::from(event.schema_version),
        causation_id: event.causation_id.map(|id| id.to_string()),
        correlation_id: event.correlation_id.map(|id| id.to_string()),
        payload_ref: event.payload_ref.clone(),
        payload_hash: event.payload_hash.map(|h| h.to_vec()),
        prev_hash,
        hash: Vec::new(),
        created_at: event.created_at.unix_millis(),
    };
    stored.hash = event_hash(&stored).to_vec();

    tx.execute(
        "INSERT INTO events (id, stream_id, seq, kind, schema_version, causation_id, correlation_id,
                             payload_ref, payload_hash, prev_hash, hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            stored.id,
            stored.stream_id,
            stored.seq,
            stored.kind,
            stored.schema_version,
            stored.causation_id,
            stored.correlation_id,
            stored.payload_ref,
            stored.payload_hash,
            stored.prev_hash,
            stored.hash,
            stored.created_at
        ],
    )?;
    stored.gseq = tx.last_insert_rowid();
    Ok(stored)
}

/// The fields of `event` its hash covers.
fn chain_fields(event: &StoredEvent) -> ChainFields<'_> {
    ChainFields {
        id: &event.id,
        stream_id: &event.stream_id,
        seq: event.seq,
        kind: &event.kind,
        schema_version: event.schema_version,
        causation_id: event.causation_id.as_deref(),
        correlation_id: event.correlation_id.as_deref(),
        payload_hash: event.payload_hash.as_deref(),
        prev_hash: &event.prev_hash,
        created_at: event.created_at,
    }
}

/// The RFC 8785 document an event's hash covers (`delego_domain::chain::event_document`).
/// `gseq` and `payload_ref` are not covered: `gseq` is checked by order instead, and a payload
/// may move under retention while its `payload_hash` stays.
pub fn event_document(event: &StoredEvent) -> String {
    chain::event_document(&chain_fields(event))
}

pub fn event_hash(event: &StoredEvent) -> [u8; 32] {
    chain::event_hash(&chain_fields(event))
}

/// The `prev_hash` of a stream's first event.
pub fn genesis_hash(stream_id: &str) -> [u8; 32] {
    chain::genesis_hash(stream_id)
}

pub(crate) fn read_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEvent> {
    Ok(StoredEvent {
        gseq: row.get(0)?,
        id: row.get(1)?,
        stream_id: row.get(2)?,
        seq: row.get(3)?,
        kind: row.get(4)?,
        schema_version: row.get(5)?,
        causation_id: row.get(6)?,
        correlation_id: row.get(7)?,
        payload_ref: row.get(8)?,
        payload_hash: row.get(9)?,
        prev_hash: row.get(10)?,
        hash: row.get(11)?,
        created_at: row.get(12)?,
    })
}

pub(crate) const COLUMNS: &str = "gseq, id, stream_id, seq, kind, schema_version, causation_id, correlation_id, payload_ref, payload_hash, prev_hash, hash, created_at";

/// Events with `gseq` greater than `after`, in `gseq` order, at most `limit`. A subscriber that
/// has seen up to `after` asks for what follows (architecture.md §10.4).
pub fn events_after(
    connection: &Connection,
    after: i64,
    limit: u32,
) -> Result<Vec<StoredEvent>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM events WHERE gseq > ?1 ORDER BY gseq LIMIT ?2"
    ))?;
    let events = statement
        .query_map(params![after, limit], read_event)?
        .collect::<Result<_, _>>()?;
    Ok(events)
}

/// Compares a stream with a head kept elsewhere (M7 T7.10: a run bundle exported earlier): the
/// stream must still hold the head's event, with the head's hash. A stream whose newest events
/// were deleted is still a valid chain, only shorter; a head kept outside the database is what
/// reveals it (architecture.md §15.1). `None`: the head is the stream's event at that `seq`.
pub fn head_problem(
    connection: &Connection,
    stream: &StreamId,
    seq: i64,
    hash: &[u8; 32],
) -> Result<Option<String>, LedgerError> {
    let stream_id = stream.as_text();
    let found: Option<Vec<u8>> = connection
        .query_row(
            "SELECT hash FROM events WHERE stream_id = ?1 AND seq = ?2",
            params![stream_id, seq],
            |row| row.get(0),
        )
        .optional()?;
    match found {
        Some(found) if found == hash.as_slice() => Ok(None),
        Some(_) => Ok(Some(format!(
            "event seq {seq} is not the one the head kept elsewhere names: the chain was \
             rewritten at or before it"
        ))),
        None => {
            let last: Option<i64> = connection.query_row(
                "SELECT MAX(seq) FROM events WHERE stream_id = ?1",
                params![stream_id],
                |row| row.get(0),
            )?;
            Ok(Some(format!(
                "the head kept elsewhere is seq {seq}, but the chain ends at seq {}: its newest \
                 events were cut off",
                last.unwrap_or(0)
            )))
        }
    }
}

/// Where a stream's chain is broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    /// The sequence number where the problem shows (the first event that does not fit).
    pub seq: i64,
    pub reason: String,
}

/// The result of checking one stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainCheck {
    pub events: usize,
    pub broken: Option<BrokenLink>,
}

/// Recomputes a stream's chain and reports the first broken link: a gap or repeat in `seq`, a
/// `gseq` that does not increase with `seq`, a `prev_hash` that is not the previous event's hash
/// (or the genesis hash), or a stored hash that does not match the event's fields.
pub fn verify_chain(connection: &Connection, stream: &StreamId) -> Result<ChainCheck, LedgerError> {
    let stream_id = stream.as_text();
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM events WHERE stream_id = ?1 ORDER BY seq"
    ))?;
    let events: Vec<StoredEvent> = statement
        .query_map(params![stream_id], read_event)?
        .collect::<Result<_, _>>()?;

    let mut expected_prev = genesis_hash(&stream_id).to_vec();
    let mut last_gseq = i64::MIN;
    for (index, event) in events.iter().enumerate() {
        let broken = |reason: &str| ChainCheck {
            events: events.len(),
            broken: Some(BrokenLink {
                seq: event.seq,
                reason: reason.to_string(),
            }),
        };
        if event.seq != index as i64 + 1 {
            return Ok(broken("sequence gap: an event is missing or was inserted"));
        }
        if event.gseq <= last_gseq {
            return Ok(broken("global order does not follow the stream order"));
        }
        if event.prev_hash != expected_prev {
            return Ok(broken("prev_hash is not the previous event's hash"));
        }
        if event.hash != event_hash(event).to_vec() {
            return Ok(broken("hash does not match the event's fields"));
        }
        expected_prev = event.hash.clone();
        last_gseq = event.gseq;
    }
    Ok(ChainCheck {
        events: events.len(),
        broken: None,
    })
}
