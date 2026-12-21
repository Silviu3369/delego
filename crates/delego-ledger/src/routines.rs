//! Routines and their firings (M5 T5.9; ADR-019; architecture.md §14).
//!
//! Invariants protected here:
//! - A version never changes: a change is a new version. Only a version's status changes, and
//!   only the latest version can be enabled. At most one version of a routine is ENABLED
//!   (a unique index); enabling one supersedes every other version.
//! - Each scheduled instant of a version is decided once: a firing is unique by
//!   (routine, version, instant), and a second decision of the same instant writes nothing.
//! - A firing that creates a task (ON_TIME, LATE) creates it, with its first run, in the same
//!   transaction as the firing; one that does not (MISSED, OVERLAP, REFUSED) creates none.
//! - Only an ENABLED version fires, checked in the transaction that records the firing, so a
//!   routine paused or held in between never creates a task.
//! - A retry is a new run of the firing's own task, with the same pinned configuration, made
//!   only after its last run FAILED, only once per attempt, and never once a later firing of
//!   the routine created a task.
//! - The scheduler's mark (`considered_until`) only moves forward.
//! - A version either creates an agent's task or syncs a source instead (M9 T9.7; ADR-036,
//!   10), never both and never neither: one that syncs names no agent, goal or task, tries
//!   nothing again, reads no inbox and uses no tool, and its source is an active one of the
//!   workspace when it is written and when it is enabled. A firing of it that runs begins the
//!   sync, its row committed with the firing in the same transaction; it is an overlap while a
//!   sync of the source runs, and refused while the source cannot sync, so it sends nothing.
//!   Such a firing creates no task, and a firing of an agent's version begins no sync.
//! - For a version that reads the inbox's new files (M5 T5.10), what is no longer new
//!   (`inbox_seen`) is taken when it is enabled and extended, in the transaction that records a
//!   firing, by the files that firing named: a file is named once per content.
//! - Every change of a routine and every firing is an event on the workspace stream, in the
//!   same transaction.
//!
//! Core decides the rest before it writes: the trigger and time zone parse, the agent is the
//! version the person saw, the agent's tools stay read-only (M5), the task would be accepted.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::plans::StepTool;
use crate::runs::{NewRun, insert_run};
use crate::sync_sources::{NotBegun, SyncStart, SyncStartedBy, active_source, begin_in, may_begin};
use delego_domain::{EventId, RoutineId, RunId, SyncId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde_json::{Value, json};

/// The longest routine name, in characters.
pub const ROUTINE_NAME_MAX_CHARS: usize = 80;

/// The longest goal a routine's task may have, in characters.
pub const ROUTINE_GOAL_MAX_CHARS: usize = 4000;

/// The most times a failed task of a firing is tried again (Silviu, 21 Nov 2026).
pub const ROUTINE_RETRIES_MAX: u32 = 3;

/// The most firings one listing returns.
pub const FIRINGS_LISTED_MAX: u32 = 500;

/// A routine version's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineStatus {
    /// Written, never enabled.
    Draft,
    /// The person enabled it: the scheduler fires it.
    Enabled,
    /// The person paused it.
    Paused,
    /// Stopped by Core: its agent changed after it was enabled (Silviu, 21 Nov 2026).
    NeedsReview,
    /// Another version of the routine was enabled.
    Superseded,
}

impl RoutineStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RoutineStatus::Draft => "DRAFT",
            RoutineStatus::Enabled => "ENABLED",
            RoutineStatus::Paused => "PAUSED",
            RoutineStatus::NeedsReview => "NEEDS_REVIEW",
            RoutineStatus::Superseded => "SUPERSEDED",
        }
    }

    fn parse(text: &str) -> Option<RoutineStatus> {
        [
            RoutineStatus::Draft,
            RoutineStatus::Enabled,
            RoutineStatus::Paused,
            RoutineStatus::NeedsReview,
            RoutineStatus::Superseded,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

/// What one version of a routine says.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineFields {
    pub name: String,
    /// The agent whose task each firing creates; empty for a version that syncs a source.
    pub agent_id: String,
    /// The agent's version the person saw when this version was written; 0 for one that syncs.
    pub agent_version: u32,
    /// The goal of each firing's task; empty for a version that syncs.
    pub goal: String,
    /// `{"config": {...}, "acceptance": ...}`: the person's choices for each firing's task, as
    /// Core accepted them; `null` for a version that syncs.
    pub task: Value,
    /// `{"every": "day"|"week", "on"?, "at": "HH:MM"}`, parsed by Core.
    pub trigger: Value,
    /// An IANA time zone name.
    pub time_zone: String,
    /// `SKIP` or `LATEST_ONCE`.
    pub missed: String,
    /// How many times a failed task is tried again, 0 to [`ROUTINE_RETRIES_MAX`].
    pub retries: u32,
    /// `NEW`: each firing names the inbox files new or changed since the version was enabled
    /// or last named files, and creates no task when there is none (M5 T5.10).
    pub inbox: Option<String>,
    /// The tools its task resolved to when this version was written (migration 0023; fourth
    /// independent review, 28 Nov 2026): what its native confirmation shows, and all a firing
    /// may use. Empty for a version written before Delego recorded them: Core then holds it.
    pub tools: Vec<StepTool>,
    /// The source each firing syncs instead of creating a task (M9 T9.7; ADR-036, 10), a
    /// `SyncSourceId`; `None` for a version that creates an agent's task.
    pub sync_source_id: Option<String>,
}

/// One version of a routine, as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutineRecord {
    pub id: String,
    pub version: u32,
    pub workspace_id: String,
    pub fields: RoutineFields,
    pub status: RoutineStatus,
    pub status_reason: Option<String>,
    pub enabled_by: Option<String>,
    pub enabled_at: Option<Timestamp>,
    /// Every scheduled instant up to this one (UTC milliseconds) was decided.
    pub considered_until: Option<i64>,
    pub created_at: Timestamp,
    /// For `inbox` = `NEW`: `{file name: SHA-256}` of the inbox files no longer new.
    pub inbox_seen: Option<Value>,
}

/// What became of one scheduled instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FiringOutcome {
    /// Seen in time: its task was created.
    OnTime,
    /// Seen late, and the routine runs its latest missed firing once: its task was created.
    Late,
    /// Not seen in time (the PC was off or asleep), or an earlier one of several: no task.
    Missed,
    /// The routine's previous task was still running: no task (no overlap).
    Overlap,
    /// Core would not create the task; the reason says why.
    Refused,
    /// The routine reads the inbox's new files and none had come: no task (M5 T5.10).
    NothingNew,
}

impl FiringOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            FiringOutcome::OnTime => "ON_TIME",
            FiringOutcome::Late => "LATE",
            FiringOutcome::Missed => "MISSED",
            FiringOutcome::Overlap => "OVERLAP",
            FiringOutcome::Refused => "REFUSED",
            FiringOutcome::NothingNew => "NOTHING_NEW",
        }
    }

    fn parse(text: &str) -> Option<FiringOutcome> {
        [
            FiringOutcome::OnTime,
            FiringOutcome::Late,
            FiringOutcome::Missed,
            FiringOutcome::Overlap,
            FiringOutcome::Refused,
            FiringOutcome::NothingNew,
        ]
        .into_iter()
        .find(|outcome| outcome.as_str() == text)
    }

    /// Whether this outcome creates a task.
    pub fn creates_task(self) -> bool {
        matches!(self, FiringOutcome::OnTime | FiringOutcome::Late)
    }
}

/// One decision about one scheduled instant of one version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Firing {
    pub routine_id: String,
    pub version: u32,
    /// The instant, UTC milliseconds.
    pub scheduled_at: i64,
    /// The instant in the routine's zone, RFC 9557.
    pub local_time: String,
    pub outcome: FiringOutcome,
    pub reason: Option<String>,
    /// When the scheduler decided it, by its clock.
    pub decided_at: i64,
    /// The inbox files it named, `[{"name", "sha256"}]` (M5 T5.10); empty otherwise.
    pub inputs: Value,
}

/// A firing as read, with its task's runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiringRecord {
    pub firing: Firing,
    pub task_id: Option<String>,
    /// The task's runs, oldest first.
    pub runs: Vec<String>,
    /// The status of the latest of them.
    pub latest_run_status: Option<String>,
    /// How many runs were created for the task.
    pub attempts: u32,
    /// When the next retry is due.
    pub retry_at: Option<i64>,
    /// The sync it began, for a version that syncs a source (M9 T9.7).
    pub sync_id: Option<String>,
}

/// What a firing that runs of a version that syncs a source became (M9 T9.7).
#[derive(Debug)]
pub enum SyncFiring {
    /// This instant of this version was decided before: nothing was written.
    Decided,
    /// The sync began, recorded with the firing in one transaction: Core now reads. Boxed:
    /// the source and its last state are much larger than the other outcomes.
    Began(Box<SyncStart>),
    /// A sync of the source was running: recorded as `OVERLAP`, and no sync began.
    Overlap,
    /// The sync could not begin: recorded as `REFUSED` with `reason`, and nothing is sent.
    /// `for_good` when the source or its account was removed: the version never syncs again.
    Refused { reason: String, for_good: bool },
}

fn invalid(reason: impl Into<String>) -> LedgerError {
    LedgerError::InvalidOperation(reason.into())
}

fn text_field(what: &str, value: &str, max: usize, lines: bool) -> Result<(), LedgerError> {
    if value.trim().is_empty() {
        return Err(invalid(format!("a routine needs a {what}")));
    }
    let controls = value
        .chars()
        .any(|c| c.is_control() && !(lines && c == '\n'));
    if value.chars().count() > max || controls {
        return Err(invalid(format!(
            "a routine's {what}: at most {max} characters, no control characters"
        )));
    }
    Ok(())
}

fn check_fields(fields: &RoutineFields) -> Result<(), LedgerError> {
    text_field("name", &fields.name, ROUTINE_NAME_MAX_CHARS, false)?;
    text_field("time zone", &fields.time_zone, 64, false)?;
    match &fields.sync_source_id {
        Some(source) => check_sync(fields, source)?,
        None => check_task(fields)?,
    }
    if !["SKIP", "LATEST_ONCE"].contains(&fields.missed.as_str()) {
        return Err(invalid(
            "a routine's missed firings are `SKIP` (the default) or `LATEST_ONCE`",
        ));
    }
    if fields.retries > ROUTINE_RETRIES_MAX {
        return Err(invalid(format!(
            "a routine tries a failed task again at most {ROUTINE_RETRIES_MAX} times"
        )));
    }
    if !fields.trigger.is_object() {
        return Err(invalid("a routine's trigger is an object"));
    }
    if fields.inbox.as_deref().is_some_and(|inbox| inbox != "NEW") {
        return Err(invalid("a routine's `inbox` is `NEW` or nothing"));
    }
    Ok(())
}

/// A version that creates an agent's task names the agent, its version, the goal and the task.
fn check_task(fields: &RoutineFields) -> Result<(), LedgerError> {
    text_field("goal", &fields.goal, ROUTINE_GOAL_MAX_CHARS, true)?;
    text_field("agent", &fields.agent_id, 128, false)?;
    if fields.agent_version == 0 {
        return Err(invalid("a routine names its agent's version, from 1"));
    }
    if !fields.task.get("config").is_some_and(Value::is_object) {
        return Err(invalid("a routine's task has a `config` object"));
    }
    Ok(())
}

/// A version that syncs a source names nothing of a task (ADR-036, 10): no agent, goal or task,
/// no retry (Delego tries no sync again by itself), no inbox and no tool.
fn check_sync(fields: &RoutineFields, source: &str) -> Result<(), LedgerError> {
    text_field("source", source, 128, false)?;
    let nothing_of_a_task = fields.agent_id.is_empty()
        && fields.agent_version == 0
        && fields.goal.is_empty()
        && fields.task.is_null()
        && fields.retries == 0
        && fields.inbox.is_none()
        && fields.tools.is_empty();
    if !nothing_of_a_task {
        return Err(invalid(
            "a routine that syncs a source names no agent, goal or task, tries nothing again, \
             reads no inbox and uses no tool",
        ));
    }
    Ok(())
}

const COLUMNS: &str = "id, version, workspace_id, name, agent_id, agent_version, goal, task_json, \
                       trigger_json, time_zone, missed, retries, status, status_reason, \
                       enabled_by, enabled_at, considered_until, created_at, inbox, \
                       inbox_seen_json, tools_json, sync_source_id";

fn bad(what: &str) -> delego_storage::rusqlite::Error {
    delego_storage::rusqlite::Error::InvalidColumnType(
        0,
        what.to_string(),
        delego_storage::rusqlite::types::Type::Text,
    )
}

fn read_routine(row: &Row<'_>) -> Result<RoutineRecord, delego_storage::rusqlite::Error> {
    // A version that syncs a source holds no agent, goal or task (migration 0039): read as
    // empty, which `check_sync` requires of it.
    let json = |index: usize, what: &str| -> Result<Value, delego_storage::rusqlite::Error> {
        match row.get::<_, Option<String>>(index)? {
            Some(text) => serde_json::from_str(&text).map_err(|_| bad(what)),
            None => Ok(Value::Null),
        }
    };
    let status: String = row.get(12)?;
    Ok(RoutineRecord {
        id: row.get(0)?,
        version: row.get(1)?,
        workspace_id: row.get(2)?,
        fields: RoutineFields {
            name: row.get(3)?,
            agent_id: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            agent_version: row.get::<_, Option<u32>>(5)?.unwrap_or_default(),
            goal: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            task: json(7, "task_json")?,
            trigger: json(8, "trigger_json")?,
            time_zone: row.get(9)?,
            missed: row.get(10)?,
            retries: row.get(11)?,
            inbox: row.get(18)?,
            tools: match row.get::<_, Option<String>>(20)? {
                Some(text) => serde_json::from_str(&text).map_err(|_| bad("tools_json"))?,
                None => Vec::new(),
            },
            sync_source_id: row.get(21)?,
        },
        status: RoutineStatus::parse(&status).ok_or_else(|| bad("status"))?,
        status_reason: row.get(13)?,
        enabled_by: row.get(14)?,
        enabled_at: row
            .get::<_, Option<i64>>(15)?
            .map(Timestamp::from_unix_millis),
        considered_until: row.get(16)?,
        created_at: Timestamp::from_unix_millis(row.get(17)?),
        inbox_seen: match row.get::<_, Option<String>>(19)? {
            Some(text) => Some(serde_json::from_str(&text).map_err(|_| bad("inbox_seen_json"))?),
            None => None,
        },
    })
}

fn version_in(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
) -> Result<Option<RoutineRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM routines WHERE id = ?1 AND version = ?2 AND workspace_id = ?3"
            ),
            params![id, version, workspace.to_string()],
            read_routine,
        )
        .optional()?)
}

fn latest_in(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<RoutineRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM routines WHERE id = ?1 AND workspace_id = ?2
                 ORDER BY version DESC LIMIT 1"
            ),
            params![id, workspace.to_string()],
            read_routine,
        )
        .optional()?)
}

fn unknown(id: &str) -> LedgerError {
    invalid(format!("no routine `{id}`"))
}

/// What the events of a version say.
fn payload(record: &RoutineRecord) -> Value {
    json!({
        "routine_id": record.id,
        "version": record.version,
        "name": record.fields.name,
        "agent_id": record.fields.agent_id,
        "agent_version": record.fields.agent_version,
        "goal": record.fields.goal,
        "task": record.fields.task,
        "trigger": record.fields.trigger,
        "time_zone": record.fields.time_zone,
        "overlap": "SKIP",
        "missed": record.fields.missed,
        "retries": record.fields.retries,
        "inbox": record.fields.inbox,
        "tools": record.fields.tools,
        "sync_source_id": record.fields.sync_source_id,
    })
}

fn insert(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    fields: &RoutineFields,
    now: Timestamp,
) -> Result<(), LedgerError> {
    // A version that syncs names an active source of this workspace, and stores none of a task.
    let syncs = match &fields.sync_source_id {
        Some(source) => Some(active_source(tx, workspace, source)?.id),
        None => None,
    };
    let task = |value: String| syncs.is_none().then_some(value);
    tx.execute(
        "INSERT INTO routines (id, version, workspace_id, name, agent_id, agent_version, goal,
                               task_json, trigger_json, time_zone, overlap, missed, retries,
                               inbox, status, created_at, tools_json, sync_source_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'SKIP', ?11, ?12, ?13, 'DRAFT', ?14,
                 ?15, ?16)",
        params![
            id,
            version,
            workspace.to_string(),
            fields.name,
            task(fields.agent_id.clone()),
            syncs.is_none().then_some(fields.agent_version),
            task(fields.goal.clone()),
            task(fields.task.to_string()),
            fields.trigger.to_string(),
            fields.time_zone,
            fields.missed,
            fields.retries,
            fields.inbox,
            now.unix_millis(),
            serde_json::to_string(&fields.tools).map_err(|_| invalid("a routine's tools"))?,
            syncs
        ],
    )?;
    Ok(())
}

/// Adds a routine as version 1, a draft, with the event `routine.added`.
pub fn add_routine(
    database: &Database,
    workspace: WorkspaceId,
    id: RoutineId,
    fields: RoutineFields,
    event_id: EventId,
    now: Timestamp,
) -> Result<RoutineRecord, LedgerError> {
    check_fields(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM routines WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if taken {
            return Err(invalid(format!("a routine `{id}` exists")));
        }
        insert(tx, workspace, &id, 1, &fields, now)?;
        let record = latest_in(tx, workspace, &id)?.ok_or_else(|| unknown(&id))?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "routine.added",
            &payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// Writes the next version of a routine, a draft, with the event `routine.updated`. The version
/// running goes on until the new one is enabled.
pub fn update_routine(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    fields: RoutineFields,
    event_id: EventId,
    now: Timestamp,
) -> Result<RoutineRecord, LedgerError> {
    check_fields(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = latest_in(tx, workspace, &id)?.ok_or_else(|| unknown(&id))?;
        insert(tx, workspace, &id, current.version + 1, &fields, now)?;
        let record = latest_in(tx, workspace, &id)?.ok_or_else(|| unknown(&id))?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "routine.updated",
            &payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// Enables the latest version of a routine for `by`, with the event `routine.enabled`; every
/// other version is superseded. The scheduler considers instants after `from` (its clock now):
/// nothing before is caught up. For a version that reads the inbox's new files, `inbox_seen` is
/// what is in the inbox now (`{name: sha256}`): none of it is new.
#[allow(clippy::too_many_arguments)]
pub fn enable_routine(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    by: &str,
    from: i64,
    inbox_seen: Option<Value>,
    event_id: EventId,
    now: Timestamp,
) -> Result<RoutineRecord, LedgerError> {
    let id = id.to_string();
    let by = by.to_string();
    database.writer().transact(move |tx| {
        let latest = latest_in(tx, workspace, &id)?.ok_or_else(|| unknown(&id))?;
        if latest.version != version {
            return Err(invalid(format!(
                "only the latest version of a routine can be enabled: version {}",
                latest.version
            )));
        }
        tx.execute(
            "UPDATE routines SET status = 'SUPERSEDED'
             WHERE id = ?1 AND version <> ?2 AND status <> 'SUPERSEDED'",
            params![id, version],
        )?;
        if latest.fields.inbox.is_some() != inbox_seen.is_some() {
            return Err(invalid(
                "a version that reads the inbox's new files is enabled with what the inbox holds",
            ));
        }
        // A version that syncs is enabled only while its source may sync (ADR-036, 10 and 12).
        if let Some(source) = &latest.fields.sync_source_id
            && active_source(tx, workspace, source)?.account_removed
        {
            return Err(invalid(
                "this routine's source no longer syncs: its account was removed",
            ));
        }
        tx.execute(
            "UPDATE routines SET status = 'ENABLED', status_reason = NULL, enabled_by = ?3,
                                 enabled_at = ?4, considered_until = ?5, inbox_seen_json = ?6
             WHERE id = ?1 AND version = ?2",
            params![
                id,
                version,
                by,
                now.unix_millis(),
                from,
                inbox_seen.as_ref().map(Value::to_string)
            ],
        )?;
        let record = version_in(tx, workspace, &id, version)?.ok_or_else(|| unknown(&id))?;
        let mut body = payload(&record);
        body["by"] = json!(by);
        body["considered_from"] = json!(from);
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "routine.enabled", &body, now)?;
        Ok(record)
    })
}

/// Pauses the routine's enabled version (or the one that needs review), with the event
/// `routine.disabled`. Narrowing: any client may.
pub fn disable_routine(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<RoutineRecord, LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let running: Option<u32> = tx
            .query_row(
                "SELECT version FROM routines
                 WHERE id = ?1 AND workspace_id = ?2 AND status IN ('ENABLED', 'NEEDS_REVIEW')",
                params![id, workspace.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let version = running.ok_or_else(|| invalid(format!("routine `{id}` is not enabled")))?;
        tx.execute(
            "UPDATE routines SET status = 'PAUSED' WHERE id = ?1 AND version = ?2",
            params![id, version],
        )?;
        let record = version_in(tx, workspace, &id, version)?.ok_or_else(|| unknown(&id))?;
        let body = json!({"routine_id": id, "version": version});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "routine.disabled", &body, now)?;
        Ok(record)
    })
}

/// Stops an enabled version until the person enables the routine again, with the event
/// `routine.held` and its reason: its agent changed since the person saw it.
pub fn hold_routine(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let id = id.to_string();
    let reason = reason.to_string();
    database.writer().transact(move |tx| {
        let held = tx.execute(
            "UPDATE routines SET status = 'NEEDS_REVIEW', status_reason = ?4
             WHERE id = ?1 AND version = ?2 AND workspace_id = ?3 AND status = 'ENABLED'",
            params![id, version, workspace.to_string(), reason],
        )?;
        if held == 0 {
            return Err(invalid(format!(
                "routine `{id}` version {version} is not enabled"
            )));
        }
        let body = json!({"routine_id": id, "version": version, "reason": reason});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "routine.held", &body, now)?;
        Ok(())
    })
}

/// Moves the scheduler's mark of an enabled version to `until`, never back.
pub fn advance_routine(
    database: &Database,
    id: &str,
    version: u32,
    until: i64,
) -> Result<(), LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        tx.execute(
            "UPDATE routines SET considered_until = MAX(considered_until, ?3)
             WHERE id = ?1 AND version = ?2 AND status = 'ENABLED'",
            params![id, version, until],
        )?;
        Ok(())
    })
}

/// Every version of one routine of the workspace, oldest first; none for an unknown id.
pub fn routine_versions(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Vec<RoutineRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM routines WHERE id = ?1 AND workspace_id = ?2 ORDER BY version"
    ))?;
    let rows = statement.query_map(params![id, workspace.to_string()], read_routine)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every version of every routine of the workspace, by routine and version.
pub fn routines(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<RoutineRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM routines WHERE workspace_id = ?1 ORDER BY id, version"
    ))?;
    let rows = statement.query_map(params![workspace.to_string()], read_routine)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The enabled version of every routine of the workspace.
pub fn enabled_routines(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<RoutineRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM routines WHERE workspace_id = ?1 AND status = 'ENABLED'
         ORDER BY id"
    ))?;
    let rows = statement.query_map(params![workspace.to_string()], read_routine)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Records the decision about one scheduled instant, with the event `routine.fired`. A firing
/// that creates a task creates `run` (its task and first run) in the same transaction, and
/// drops any retry of an earlier firing still due. Returns `false`, writing nothing, when this
/// instant of this version was decided before.
pub fn record_firing(
    database: &Database,
    workspace: WorkspaceId,
    firing: Firing,
    run: Option<NewRun>,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    if firing.outcome.creates_task() != run.is_some() {
        return Err(invalid(format!(
            "a firing {} {} a task",
            firing.outcome.as_str(),
            if firing.outcome.creates_task() {
                "creates"
            } else {
                "creates no"
            }
        )));
    }
    if run.as_ref().is_some_and(|run| run.workspace != workspace) {
        return Err(invalid(
            "a firing creates its task in its routine's workspace",
        ));
    }
    let [run_event, fired_event] = events;
    database.writer().transact(move |tx| {
        let syncs = enabled_version(tx, workspace, &firing)?;
        if syncs.is_some() && run.is_some() {
            return Err(invalid(
                "a firing of a routine that syncs a source creates no task",
            ));
        }
        if decided(tx, &firing)? {
            return Ok(false);
        }
        let (task, attempts) = match &run {
            Some(run) => {
                tx.execute(
                    "UPDATE routine_firings SET retry_at = NULL
                     WHERE routine_id = ?1 AND retry_at IS NOT NULL",
                    params![firing.routine_id],
                )?;
                insert_run(tx, run, run_event, now)?;
                mark_seen(tx, &firing)?;
                (Some(run.task.to_string()), 1)
            }
            None => (None, 0),
        };
        tx.execute(
            "INSERT INTO routine_firings (routine_id, version, scheduled_at, local_time, outcome,
                                          reason, inputs_json, task_id, attempts, decided_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                firing.routine_id,
                firing.version,
                firing.scheduled_at,
                firing.local_time,
                firing.outcome.as_str(),
                firing.reason,
                firing.inputs.to_string(),
                task,
                attempts,
                firing.decided_at
            ],
        )?;
        let body = json!({
            "routine_id": firing.routine_id,
            "version": firing.version,
            "scheduled_at": firing.scheduled_at,
            "local_time": firing.local_time,
            "outcome": firing.outcome.as_str(),
            "reason": firing.reason,
            "inputs": firing.inputs,
            "task_id": task,
            "run_id": run.as_ref().map(|run| run.run.to_string()),
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, fired_event, stream, "routine.fired", &body, now)?;
        Ok(true)
    })
}

/// The source the firing's version syncs, `None` for an agent's version. Only an ENABLED version
/// of the workspace fires, checked in the transaction that records the firing.
fn enabled_version(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    firing: &Firing,
) -> Result<Option<String>, LedgerError> {
    let found: Option<Option<String>> = tx
        .query_row(
            "SELECT sync_source_id FROM routines WHERE id = ?1 AND version = ?2
             AND workspace_id = ?3 AND status = 'ENABLED'",
            params![firing.routine_id, firing.version, workspace.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    found.ok_or_else(|| {
        invalid(format!(
            "routine `{}` version {} is not enabled",
            firing.routine_id, firing.version
        ))
    })
}

/// Whether this instant of this version was decided already.
fn decided(tx: &Transaction<'_>, firing: &Firing) -> Result<bool, LedgerError> {
    Ok(tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM routine_firings
                        WHERE routine_id = ?1 AND version = ?2 AND scheduled_at = ?3)",
        params![firing.routine_id, firing.version, firing.scheduled_at],
        |row| row.get(0),
    )?)
}

/// Records a firing that runs (ON_TIME or LATE) of a version that syncs a source, with the event
/// `routine.fired` (M9 T9.7; ADR-036, 10): its sync begins in the same transaction, as
/// `begin_sync` would begin it, with `sync`. While a sync of the source runs the firing is an
/// `OVERLAP`; while the source cannot sync (its account waits or the service asked to wait, or
/// it or its account was removed) it is `REFUSED` with the reason. Neither sends anything, and
/// neither is tried again. A firing that does not run (MISSED) is recorded with
/// [`record_firing`], as for any version.
pub fn record_sync_firing(
    database: &Database,
    workspace: WorkspaceId,
    firing: Firing,
    sync: SyncId,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<SyncFiring, LedgerError> {
    if !firing.outcome.creates_task() {
        return Err(invalid(
            "only a firing on time or late begins a sync; record the others as any firing",
        ));
    }
    let [sync_event, fired_event] = events;
    database.writer().transact(move |tx| {
        let source = enabled_version(tx, workspace, &firing)?
            .ok_or_else(|| invalid("this routine creates tasks: its firing begins no sync"))?;
        if decided(tx, &firing)? {
            return Ok(SyncFiring::Decided);
        }
        let (outcome, reason, began) = match may_begin(tx, workspace, &source, now)? {
            Ok(record) => {
                let start = begin_in(
                    tx,
                    workspace,
                    record,
                    sync,
                    SyncStartedBy::Routine,
                    sync_event,
                    now,
                )?;
                (firing.outcome, None, SyncFiring::Began(Box::new(start)))
            }
            Err(NotBegun::Running) => {
                let reason = "a sync of this source was already running".to_string();
                (FiringOutcome::Overlap, Some(reason), SyncFiring::Overlap)
            }
            Err(not_begun) => {
                let for_good = matches!(not_begun, NotBegun::Unknown | NotBegun::AccountRemoved);
                let reason = match not_begun {
                    NotBegun::Unknown => "its source was removed: it no longer syncs".to_string(),
                    other => other.into_error().to_string(),
                };
                let refused = SyncFiring::Refused {
                    reason: reason.clone(),
                    for_good,
                };
                (FiringOutcome::Refused, Some(reason), refused)
            }
        };
        let sync_id = match &began {
            SyncFiring::Began(start) => Some(start.sync.id.clone()),
            _ => None,
        };
        tx.execute(
            "INSERT INTO routine_firings (routine_id, version, scheduled_at, local_time, outcome,
                                          reason, inputs_json, attempts, decided_at, sync_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', 0, ?7, ?8)",
            params![
                firing.routine_id,
                firing.version,
                firing.scheduled_at,
                firing.local_time,
                outcome.as_str(),
                reason,
                firing.decided_at,
                sync_id
            ],
        )?;
        let body = json!({
            "routine_id": firing.routine_id,
            "version": firing.version,
            "scheduled_at": firing.scheduled_at,
            "local_time": firing.local_time,
            "outcome": outcome.as_str(),
            "reason": reason,
            "inputs": [],
            "task_id": null,
            "run_id": null,
            "sync_id": sync_id,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, fired_event, stream, "routine.fired", &body, now)?;
        Ok(began)
    })
}

/// Adds the inbox files a firing named to what its version no longer finds new.
fn mark_seen(tx: &Transaction<'_>, firing: &Firing) -> Result<(), LedgerError> {
    let Some(named) = firing.inputs.as_array().filter(|named| !named.is_empty()) else {
        return Ok(());
    };
    let seen: Option<String> = tx.query_row(
        "SELECT inbox_seen_json FROM routines WHERE id = ?1 AND version = ?2",
        params![firing.routine_id, firing.version],
        |row| row.get(0),
    )?;
    let mut seen: serde_json::Map<String, Value> = match seen {
        Some(text) => serde_json::from_str(&text)
            .map_err(|_| invalid("a routine's inbox_seen_json is not an object"))?,
        None => {
            return Err(invalid(
                "a firing named inbox files its version does not read",
            ));
        }
    };
    for file in named {
        let (Some(name), Some(hash)) = (file["name"].as_str(), file["sha256"].as_str()) else {
            return Err(invalid("a named inbox file has a `name` and a `sha256`"));
        };
        seen.insert(name.to_string(), json!(hash));
    }
    tx.execute(
        "UPDATE routines SET inbox_seen_json = ?3 WHERE id = ?1 AND version = ?2",
        params![
            firing.routine_id,
            firing.version,
            Value::Object(seen).to_string()
        ],
    )?;
    Ok(())
}

fn runs_of(connection: &Connection, task: &str) -> Result<Vec<(String, String)>, LedgerError> {
    let mut statement =
        connection.prepare("SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid")?;
    let rows = statement.query_map(params![task], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The latest firings of a routine of the workspace (every version), newest first, at most
/// `limit` (and [`FIRINGS_LISTED_MAX`]).
pub fn firings(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    limit: u32,
) -> Result<Vec<FiringRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT f.routine_id, f.version, f.scheduled_at, f.local_time, f.outcome, f.reason,
                f.decided_at, f.task_id, f.attempts, f.retry_at, f.inputs_json, f.sync_id
         FROM routine_firings f JOIN routines r ON r.id = f.routine_id AND r.version = f.version
         WHERE f.routine_id = ?1 AND r.workspace_id = ?2
         ORDER BY f.scheduled_at DESC, f.version DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(
        params![id, workspace.to_string(), limit.min(FIRINGS_LISTED_MAX)],
        |row| {
            let outcome: String = row.get(4)?;
            Ok((
                Firing {
                    routine_id: row.get(0)?,
                    version: row.get(1)?,
                    scheduled_at: row.get(2)?,
                    local_time: row.get(3)?,
                    outcome: FiringOutcome::parse(&outcome).ok_or_else(|| bad("outcome"))?,
                    reason: row.get(5)?,
                    decided_at: row.get(6)?,
                    inputs: serde_json::from_str(&row.get::<_, String>(10)?)
                        .map_err(|_| bad("inputs_json"))?,
                },
                row.get::<_, Option<String>>(7)?,
                row.get::<_, u32>(8)?,
                row.get::<_, Option<i64>>(9)?,
                row.get::<_, Option<String>>(11)?,
            ))
        },
    )?;
    let mut found = Vec::new();
    for row in rows {
        let (firing, task_id, attempts, retry_at, sync_id) = row?;
        let runs = match &task_id {
            Some(task) => runs_of(connection, task)?,
            None => Vec::new(),
        };
        found.push(FiringRecord {
            firing,
            latest_run_status: runs.last().map(|(_, status)| status.clone()),
            runs: runs.into_iter().map(|(id, _)| id).collect(),
            task_id,
            attempts,
            retry_at,
            sync_id,
        });
    }
    Ok(found)
}

/// Whether a task a firing of this routine (any version) created has a run not finished: a new
/// firing then does not overlap it.
pub fn routine_busy(connection: &Connection, id: &str) -> Result<bool, LedgerError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM routine_firings f JOIN runs r ON r.task_id = f.task_id
                        WHERE f.routine_id = ?1 AND r.status IN ('QUEUED', 'ACTIVE', 'WAITING'))",
        params![id],
        |row| row.get(0),
    )?)
}

/// Sets when a firing's task is tried again: only after its latest run FAILED, after exactly
/// `attempts` runs, when no retry is due yet and no later firing of the routine created a task.
/// Returns whether it was set.
pub fn schedule_retry(
    database: &Database,
    id: &str,
    version: u32,
    scheduled_at: i64,
    attempts: u32,
    retry_at: i64,
) -> Result<bool, LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        // A firing that created a task has a reason only once its retry was given up
        // (`give_up_retry`): it is never scheduled again.
        let set = tx.execute(
            "UPDATE routine_firings SET retry_at = ?5
             WHERE routine_id = ?1 AND version = ?2 AND scheduled_at = ?3 AND attempts = ?4
               AND retry_at IS NULL AND task_id IS NOT NULL AND reason IS NULL
               AND (SELECT status FROM runs WHERE task_id = routine_firings.task_id
                    ORDER BY rowid DESC LIMIT 1) = 'FAILED'
               AND NOT EXISTS (SELECT 1 FROM routine_firings later
                               WHERE later.routine_id = ?1 AND later.task_id IS NOT NULL
                                 AND later.scheduled_at > ?3)",
            params![id, version, scheduled_at, attempts, retry_at],
        )?;
        Ok(set == 1)
    })
}

/// Gives up the retry of a firing that Core did not make (fifteenth to eighteenth independent
/// reviews): past its hour, or once its routine came due again. The retry is no longer due, the
/// firing keeps `reason`, and the event `routine.retry_given_up` says so on the workspace stream.
/// Only while the retry is due by `due_by` (the routine clock), after exactly `attempts` runs,
/// the version still enabled. Invariant: a given-up retry is never scheduled again nor made
/// (`schedule_retry` needs no reason; `retry_firing` needs `retry_at`). When a retry is given up
/// is the scheduler's rule (`routines::RETRY_WINDOW_MS`, its firing's period), not this
/// function's. Returns whether it was given up.
#[allow(clippy::too_many_arguments)]
pub fn give_up_retry(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    scheduled_at: i64,
    attempts: u32,
    due_by: i64,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let id = id.to_string();
    let reason = reason.to_string();
    database.writer().transact(move |tx| {
        let set = tx.execute(
            "UPDATE routine_firings SET retry_at = NULL, reason = ?5
             WHERE routine_id = ?1 AND version = ?2 AND scheduled_at = ?3 AND attempts = ?4
               AND retry_at IS NOT NULL AND retry_at <= ?7
               AND EXISTS (SELECT 1 FROM routines r WHERE r.id = ?1 AND r.version = ?2
                           AND r.workspace_id = ?6 AND r.status = 'ENABLED')",
            params![
                id,
                version,
                scheduled_at,
                attempts,
                reason,
                workspace.to_string(),
                due_by
            ],
        )?;
        if set != 1 {
            return Ok(false);
        }
        let body = json!({
            "routine_id": id,
            "version": version,
            "scheduled_at": scheduled_at,
            "attempts": attempts,
            "reason": reason,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "routine.retry_given_up", &body, now)?;
        Ok(true)
    })
}

/// Tries a firing's task again: `run`, a new run of the same task with the same pinned
/// configuration as its last, with the events `run.created` and `routine.retried`. Only when
/// the retry is due by `due_by`, after exactly `attempts` runs, the last FAILED, the version
/// still enabled and no later firing of the routine created a task. Returns whether it was
/// made.
#[allow(clippy::too_many_arguments)]
pub fn retry_firing(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    scheduled_at: i64,
    attempts: u32,
    due_by: i64,
    run: RunId,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let id = id.to_string();
    let [run_event, retried_event] = events;
    database.writer().transact(move |tx| {
        let found: Option<(Option<String>, u32, Option<i64>)> = tx
            .query_row(
                "SELECT f.task_id, f.attempts, f.retry_at FROM routine_firings f
                 JOIN routines r ON r.id = f.routine_id AND r.version = f.version
                 WHERE f.routine_id = ?1 AND f.version = ?2 AND f.scheduled_at = ?3
                   AND r.workspace_id = ?4 AND r.status = 'ENABLED'",
                params![id, version, scheduled_at, workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((Some(task), stored_attempts, Some(retry_at))) = found else {
            return Ok(false);
        };
        if stored_attempts != attempts || retry_at > due_by {
            return Ok(false);
        }
        let later: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM routine_firings WHERE routine_id = ?1
                            AND task_id IS NOT NULL AND scheduled_at > ?2)",
            params![id, scheduled_at],
            |row| row.get(0),
        )?;
        let last: Option<(String, String, String)> = tx
            .query_row(
                "SELECT id, status, pinned_config_json FROM runs WHERE task_id = ?1
                 ORDER BY rowid DESC LIMIT 1",
                params![task],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((previous, status, pinned)) = last else {
            return Ok(false);
        };
        if later || status != "FAILED" {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at)
             VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4)",
            params![run.to_string(), task, pinned, now.unix_millis()],
        )?;
        let created = json!({
            "task_id": task,
            "workspace_id": workspace.to_string(),
            "retry_of": previous,
        });
        append_with_payload(
            tx,
            run_event,
            StreamId::Run(run),
            "run.created",
            &created,
            now,
        )?;
        tx.execute(
            "UPDATE routine_firings SET attempts = attempts + 1, retry_at = NULL
             WHERE routine_id = ?1 AND version = ?2 AND scheduled_at = ?3",
            params![id, version, scheduled_at],
        )?;
        let body = json!({
            "routine_id": id,
            "version": version,
            "scheduled_at": scheduled_at,
            "task_id": task,
            "run_id": run.to_string(),
            "attempt": attempts + 1,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, retried_event, stream, "routine.retried", &body, now)?;
        Ok(true)
    })
}
