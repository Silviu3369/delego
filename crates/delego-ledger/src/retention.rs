//! Retention (M7 T7.9; architecture.md §18; Silviu, 7 Dec 2026 at T7.0 and 9 Dec 2026).
//!
//! A run's content is deleted a number of days after the run ends (90 unless the person chose
//! 30, 365 or never), and a plan run's notes as long after the plan run ends. A run's content,
//! on its stream:
//! - what each model call answered, with its sealed provider state, and what each tool returned
//!   (the payloads of `operation.succeeded`); the receipt of an action outside the computer
//!   (class R3) is kept, because it says what Delego did there; so is the receipt of an output's
//!   write (an `artifact.write` operation's, naming an output of the workspace exactly as its row
//!   records it), which holds nothing the output does not keep (M7 T7.10, Silviu, 10 Dec 2026):
//!   it ties the output in a run bundle to the run's chain;
//! - the agent's questions (`run.waiting` for `USER_INPUT`) and the person's answers
//!   (`run.input_provided`).
//!
//! A plan run's notes are its `plan_notes` rows and the payloads of its `plan.note_posted`
//! events. Kept: the run, its events and their other payloads (decisions, approvals, the context
//! manifest's references, its summary), the artifacts it produced and memory the person kept.
//!
//! A plan run's notes also have copies in the pinned configuration of its steps' runs (M6 T6.3);
//! those lose their words with the notes.
//!
//! Invariants protected here:
//! - nothing of a run that has not ended, that ended less than the rule's days ago, or that is a
//!   step or an item of a plan run still going (a plan counts what its steps' runs used) is
//!   deleted, and nothing of a plan run one of whose runs still goes; the condition, and the rule
//!   itself, are checked again inside the deleting transaction, so a rule the person changed
//!   during a sweep is followed;
//! - every deleted payload leaves a tombstone with its hash in the same transaction, and the
//!   event that carried it is never touched, so the stream's chain still verifies;
//! - one run's or one plan run's deletion is one transaction and is recorded in
//!   `content_deleted`: a sweep cut off leaves only whole deletions, and no stream is swept twice;
//! - its lookups read one stream through its index, never the whole events table, so each
//!   transaction stays short however long Delego has run (independent review, finding 4).
//!
//! The words deleted do not stay in the database file: every connection deletes with SQLite's
//! `secure_delete` (`delego-storage`).

use crate::LedgerError;
use crate::dispatch::append_with_payload;
use crate::events::StreamId;
use delego_domain::outputs::{OUTPUT_WRITE_TOOL, written_output};
use delego_domain::{EventId, OperationId, PlanRunId, RunId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// One day, in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// How many days a run's content is kept after the run ends when the person chose nothing.
pub const DEFAULT_RUN_CONTENT_DAYS: u32 = 90;

/// The choices Settings offers; the fourth is "never" (`None`).
pub const RUN_CONTENT_DAYS_CHOICES: [u32; 3] = [30, 90, 365];

/// The kind of the workspace event a change of the rule records.
pub const RETENTION_SET: &str = "retention.set";

/// The kind of the workspace event each sweep records.
pub const RETENTION_SWEPT: &str = "retention.swept";

/// The payload of an operation's latest event of a kind on its run's stream: `?1` the run, `?2`
/// the kind, `?3` the operation. It reads that one stream through its index (`events_by_stream`),
/// never the whole events table, so a deletion's transaction stays short (independent review,
/// finding 4). Public so a test can check how SQLite runs it.
pub const OPERATION_PAYLOAD: &str = "SELECT CAST(p.body AS TEXT) FROM events e
     JOIN payloads p ON p.id = e.payload_ref
     WHERE e.stream_id = ?1 AND e.kind = ?2
       AND json_extract(CAST(p.body AS TEXT), '$.operation_id') = ?3
     ORDER BY e.seq DESC LIMIT 1";

/// The latest event of a kind on a stream, with its payload: `?1` the stream, `?2` the kind.
/// Newest first through the stream's index, with no sort, so Core's scheduler can look every
/// second (independent review, finding 8). Public so a test can check how SQLite runs it.
pub const LAST_SWEEP: &str = "SELECT e.created_at, CAST(p.body AS TEXT) FROM events e
     LEFT JOIN payloads p ON p.id = e.payload_ref
     WHERE e.stream_id = ?1 AND e.kind = ?2
     ORDER BY e.seq DESC LIMIT 1";

fn corrupt(what: &str) -> LedgerError {
    LedgerError::InvalidOperation(format!("{what} is not as Delego stores it"))
}

/// Whether `days` is a rule Settings offers: one of [`RUN_CONTENT_DAYS_CHOICES`], or never.
pub fn check_run_content_days(days: Option<u32>) -> Result<(), String> {
    match days {
        None => Ok(()),
        Some(days) if RUN_CONTENT_DAYS_CHOICES.contains(&days) => Ok(()),
        Some(days) => Err(format!(
            "a run's content is kept 30, 90 or 365 days after the run ends, or always; not {days} days"
        )),
    }
}

/// The workspace's rule: the days a run's content is kept after the run ends, `None` for
/// always. [`DEFAULT_RUN_CONTENT_DAYS`] until the person changes it.
pub fn run_content_days(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Option<u32>, LedgerError> {
    let stored: Option<Option<i64>> = connection
        .query_row(
            "SELECT run_content_days FROM retention_settings WHERE workspace_id = ?1",
            params![workspace.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    match stored {
        None => Ok(Some(DEFAULT_RUN_CONTENT_DAYS)),
        Some(None) => Ok(None),
        Some(Some(days)) => u32::try_from(days)
            .map(Some)
            .map_err(|_| corrupt("the stored retention rule")),
    }
}

/// Sets the workspace's rule and records the change on its stream (`retention.set`), in one
/// transaction. A rule that is not one of the choices is refused and changes nothing.
pub fn set_run_content_days(
    database: &Database,
    workspace: WorkspaceId,
    days: Option<u32>,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    check_run_content_days(days).map_err(LedgerError::InvalidOperation)?;
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO retention_settings (workspace_id, run_content_days, changed_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT (workspace_id) DO UPDATE
             SET run_content_days = excluded.run_content_days, changed_at = excluded.changed_at",
            params![workspace.to_string(), days, now.unix_millis()],
        )?;
        append_with_payload(
            tx,
            event_id,
            StreamId::Workspace(workspace),
            RETENTION_SET,
            &json!({ "run_content_days": days }),
            now,
        )?;
        Ok(())
    })
}

/// The latest moment at which a run that loses its content at `now`, under a rule of `days`,
/// may have ended.
pub fn cutoff(days: u32, now: Timestamp) -> i64 {
    now.unix_millis()
        .saturating_sub(i64::from(days).saturating_mul(DAY_MS))
}

// ---- A run's content ------------------------------------------------------------------------

/// A run `r` whose content may go at the cutoff `?2`: its status is final and the event that
/// ended it is at or before the cutoff, it is no step or item of a plan run still going, and its
/// content was not deleted before.
const RUN_DUE: &str = "r.status IN ('SUCCEEDED', 'FAILED', 'CANCELLED', 'EXPIRED')
     AND EXISTS (SELECT 1 FROM events e WHERE e.stream_id = r.id
                 AND e.kind IN ('run.succeeded', 'run.failed', 'run.cancelled', 'run.expired')
                 AND e.created_at <= ?2)
     AND NOT EXISTS (SELECT 1 FROM plan_run_steps s JOIN plan_runs p ON p.id = s.plan_run_id
                     WHERE s.task_id = r.task_id AND p.ended_at IS NULL)
     AND NOT EXISTS (SELECT 1 FROM plan_run_items i JOIN plan_runs p ON p.id = i.plan_run_id
                     WHERE i.task_id = r.task_id AND p.ended_at IS NULL)
     AND NOT EXISTS (SELECT 1 FROM content_deleted d WHERE d.stream_id = r.id)";

/// The runs of `workspace` whose content is to go at `cutoff`, in the order they were made.
pub fn runs_due(
    connection: &Connection,
    workspace: WorkspaceId,
    cutoff: i64,
) -> Result<Vec<RunId>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT r.id FROM runs r JOIN tasks t ON t.id = r.task_id
         WHERE t.workspace_id = ?1 AND {RUN_DUE} ORDER BY r.rowid"
    ))?;
    let ids: Vec<String> = statement
        .query_map(params![workspace.to_string(), cutoff], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    ids.iter()
        .map(|id| id.parse().map_err(|_| corrupt("a stored run id")))
        .collect()
}

/// Deletes the content of `run` under a rule of `days`, if the run is still due at `cutoff`:
/// one transaction. The number of payloads deleted, or `None` when nothing is deleted now: the
/// run is no longer due, it was swept meanwhile, or the rule is no longer `days`.
pub fn delete_run_content(
    database: &Database,
    workspace: WorkspaceId,
    run: RunId,
    days: u32,
    cutoff: i64,
    now: Timestamp,
) -> Result<Option<u64>, LedgerError> {
    database.writer().transact(move |tx| {
        let due: bool = tx.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM runs r JOIN tasks t ON t.id = r.task_id
                                WHERE r.id = ?3 AND t.workspace_id = ?1 AND {RUN_DUE})"
            ),
            params![workspace.to_string(), cutoff, run.to_string()],
            |r| r.get(0),
        )?;
        if !due || !rule_still_is(tx, workspace, days)? {
            return Ok(None);
        }
        let classes = pinned_classes(tx, run)?;
        let mut deleted = 0_u64;
        for (id, kind, body) in run_content(tx, run)? {
            let kept = if kind == "operation.succeeded" {
                let operation = operation_of(&body)?;
                if is_outside_action(tx, run, operation, &classes)?
                    || names_an_output(tx, workspace, run, operation, &body)?
                {
                    continue;
                }
                usage_of(tx, operation, &body)?
            } else {
                None
            };
            tombstone(tx, &id, kept, days, now)?;
            deleted += 1;
        }
        mark_deleted(tx, &run.to_string(), days, deleted, 0, now)?;
        Ok(Some(deleted))
    })
}

/// Whether the workspace's rule is still `days`, read inside the deleting transaction: a rule
/// the person changed during a sweep is followed at once (independent review, finding 3). Never,
/// or another number of days, deletes nothing now; a shorter rule deletes at the next sweep.
fn rule_still_is(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    days: u32,
) -> Result<bool, LedgerError> {
    Ok(run_content_days(tx, workspace)? == Some(days))
}

/// The payload of `operation`'s latest event of `kind` on `run`'s stream
/// ([`OPERATION_PAYLOAD`]).
fn operation_payload(
    tx: &Transaction<'_>,
    run: RunId,
    operation: OperationId,
    kind: &str,
) -> Result<Option<Value>, LedgerError> {
    let text: Option<String> = tx
        .query_row(
            OPERATION_PAYLOAD,
            params![run.to_string(), kind, operation.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    text.map(|text| serde_json::from_str(&text).map_err(|_| corrupt("a stored payload")))
        .transpose()
}

/// The payloads of `run` that are its content: (payload id, event kind, body), in order.
fn run_content(
    tx: &Transaction<'_>,
    run: RunId,
) -> Result<Vec<(String, String, Value)>, LedgerError> {
    let mut statement = tx.prepare(
        "SELECT p.id, e.kind, CAST(p.body AS TEXT) FROM events e
         JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1
           AND (e.kind IN ('operation.succeeded', 'run.input_provided')
                OR (e.kind = 'run.waiting'
                    AND json_extract(CAST(p.body AS TEXT), '$.reason') = 'USER_INPUT'))
         ORDER BY e.seq",
    )?;
    let rows: Vec<(String, String, String)> = statement
        .query_map(params![run.to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut content = Vec::new();
    for (id, kind, text) in rows {
        let body = serde_json::from_str(&text).map_err(|_| corrupt("a stored payload"))?;
        content.push((id, kind, body));
    }
    Ok(content)
}

/// The class (`R1` … `R3`) of each tool `run` pinned when it was created, by tool id. Empty for
/// a run made before Delego pinned its tools.
fn pinned_classes(
    tx: &Transaction<'_>,
    run: RunId,
) -> Result<BTreeMap<String, String>, LedgerError> {
    let text: String = tx.query_row(
        "SELECT pinned_config_json FROM runs WHERE id = ?1",
        params![run.to_string()],
        |r| r.get(0),
    )?;
    let config: Value =
        serde_json::from_str(&text).map_err(|_| corrupt("a run's pinned configuration"))?;
    let mut classes = BTreeMap::new();
    for pin in config["tool_pins"].as_array().into_iter().flatten() {
        if let (Some(tool), Some(class)) = (pin["tool_id"].as_str(), pin["class"].as_str()) {
            classes.insert(tool.to_string(), class.to_string());
        }
    }
    Ok(classes)
}

fn operation_of(body: &Value) -> Result<OperationId, LedgerError> {
    body["operation_id"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| corrupt("a receipt's operation"))
}

/// Whether `body`, the receipt of `operation`, is an output's write receipt to keep (M7 T7.10,
/// Silviu, 10 Dec 2026): the operation was proposed for the write tool (`OUTPUT_WRITE_TOOL`),
/// and the receipt (`delego_domain::outputs`) names an output of `workspace` with exactly the
/// path, version, media type and SHA-256 its row records. Its size is that of those bytes. Any
/// other receipt is content like any other, whatever its shape: only the write tool's receipts,
/// which mirror the output's row and hold no text, escape retention.
fn names_an_output(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: RunId,
    operation: OperationId,
    body: &Value,
) -> Result<bool, LedgerError> {
    let Some(output) = written_output(body) else {
        return Ok(false);
    };
    let proposed = operation_payload(tx, run, operation, "operation.proposed")?;
    if proposed
        .as_ref()
        .and_then(|proposed| proposed["tool"]["id"].as_str())
        != Some(OUTPUT_WRITE_TOOL)
    {
        return Ok(false);
    }
    let stored: Option<(Vec<u8>, String, i64, String)> = tx
        .query_row(
            "SELECT sha256, path_id, version, media_type FROM artifacts
             WHERE id = ?1 AND workspace_id = ?2",
            params![output.artifact_id, workspace.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    Ok(stored.is_some_and(|(sha256, path, version, media_type)| {
        delego_domain::chain::hex(&sha256) == output.sha256
            && path == output.path
            && version == output.version
            && media_type == output.media_type
    }))
}

/// Whether `operation` was an action outside the computer (class R3), whose receipt is kept
/// (Silviu, 9 Dec 2026). Since M2 T2.16 the dispatcher records the tool and its class with the
/// proposal (`operation.proposed`). For an operation proposed before that, what authorised it
/// tells: an R3 action always needs an approval or a standing grant (`delego-policy`, rule 8);
/// its approval's subject names its class, and a grant names its tool, whose class the run
/// pinned. A tool operation whose class cannot be told is kept: losing an action's receipt is
/// worse than keeping a read's result.
fn is_outside_action(
    tx: &Transaction<'_>,
    run: RunId,
    operation: OperationId,
    classes: &BTreeMap<String, String>,
) -> Result<bool, LedgerError> {
    let kind: String = tx.query_row(
        "SELECT kind FROM operations WHERE id = ?1",
        params![operation.to_string()],
        |r| r.get(0),
    )?;
    if kind == "MODEL" {
        return Ok(false);
    }
    let proposed = operation_payload(tx, run, operation, "operation.proposed")?;
    if let Some(class) = proposed
        .as_ref()
        .and_then(|proposed| proposed["tool"]["class"].as_str())
    {
        return Ok(class == "R3");
    }
    let Some(dispatching) = operation_payload(tx, run, operation, "operation.dispatching")? else {
        return Ok(true);
    };
    let basis = &dispatching["policy"]["basis"];
    match basis["kind"].as_str() {
        Some("CLASS_DEFAULT") => Ok(false),
        Some("APPROVAL") => {
            let asked = operation_payload(tx, run, operation, "operation.awaiting_approval")?;
            let class = asked
                .as_ref()
                .and_then(|asked| asked["subject"]["class"].as_str());
            Ok(class.is_none_or(|class| class == "R3"))
        }
        Some("GRANT") => {
            let grant = basis["grant_id"].as_str().unwrap_or_default();
            let tool: Option<String> = tx
                .query_row(
                    "SELECT tool_id FROM grants WHERE id = ?1",
                    params![grant],
                    |r| r.get(0),
                )
                .optional()?;
            let class = tool.and_then(|tool| classes.get(&tool).cloned());
            Ok(class.is_none_or(|class| class == "R3"))
        }
        _ => Ok(true),
    }
}

/// What a model's answer keeps once deleted: its usage counts, which are not content
/// (`{"usage": …}`); `None` for a tool's result or an answer without usage.
fn usage_of(
    tx: &Transaction<'_>,
    operation: OperationId,
    body: &Value,
) -> Result<Option<Value>, LedgerError> {
    let kind: String = tx.query_row(
        "SELECT kind FROM operations WHERE id = ?1",
        params![operation.to_string()],
        |r| r.get(0),
    )?;
    let usage = &body["receipt"]["usage"];
    if kind != "MODEL" || usage.is_null() {
        return Ok(None);
    }
    Ok(Some(json!({ "usage": usage })))
}

/// Replaces payload `id` with its tombstone: its hash, media type and size, what is kept of it,
/// the rule and the time. The event that carried it is not touched.
fn tombstone(
    tx: &Transaction<'_>,
    id: &str,
    kept: Option<Value>,
    days: u32,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let added = tx.execute(
        "INSERT INTO payload_tombstones (id, sha256, media_type, bytes, kept_json, rule_days,
                                         deleted_at)
         SELECT id, sha256, media_type, length(body), ?2, ?3, ?4 FROM payloads WHERE id = ?1",
        params![
            id,
            kept.map(|kept| kept.to_string()),
            days,
            now.unix_millis()
        ],
    )?;
    let removed = tx.execute("DELETE FROM payloads WHERE id = ?1", params![id])?;
    if added != 1 || removed != 1 {
        return Err(corrupt("a payload to delete"));
    }
    Ok(())
}

/// Records that the content of `stream` was deleted: once, so it is never swept again.
fn mark_deleted(
    tx: &Transaction<'_>,
    stream: &str,
    days: u32,
    payloads: u64,
    notes: u64,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let as_count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    tx.execute(
        "INSERT INTO content_deleted (stream_id, rule_days, payloads, notes, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            stream,
            days,
            as_count(payloads),
            as_count(notes),
            now.unix_millis()
        ],
    )?;
    Ok(())
}

// ---- A plan run's notes ---------------------------------------------------------------------

/// A plan run `p` whose notes may go at the cutoff `?2`: it ended at or before the cutoff,
/// every run of its steps and items has ended too (one stopped with it is cancelled after, and a
/// run that may still read the notes is never changed under it), and its notes were not deleted
/// before.
const PLAN_RUN_DUE: &str = "p.ended_at IS NOT NULL AND p.ended_at <= ?2
     AND NOT EXISTS (SELECT 1 FROM plan_run_tasks s JOIN runs r ON r.task_id = s.task_id
                     WHERE s.plan_run_id = p.id
                       AND r.status NOT IN ('SUCCEEDED', 'FAILED', 'CANCELLED', 'EXPIRED'))
     AND NOT EXISTS (SELECT 1 FROM content_deleted d WHERE d.stream_id = p.id)";

/// The plan runs of `workspace` whose notes are to go at `cutoff`, oldest first.
pub fn plan_runs_due(
    connection: &Connection,
    workspace: WorkspaceId,
    cutoff: i64,
) -> Result<Vec<PlanRunId>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT p.id FROM plan_runs p WHERE p.workspace_id = ?1 AND {PLAN_RUN_DUE}
         ORDER BY p.started_at, p.id"
    ))?;
    let ids: Vec<String> = statement
        .query_map(params![workspace.to_string(), cutoff], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    ids.iter()
        .map(|id| id.parse().map_err(|_| corrupt("a stored plan run id")))
        .collect()
}

/// Deletes the notes of `plan_run` under a rule of `days`, if it is still due at `cutoff`: one
/// transaction. Each note's row goes, leaving a tombstone with the hash of its text; each
/// `plan.note_posted` payload leaves a payload tombstone; the notes' copies pinned in its runs'
/// configurations lose their words. The number of notes deleted, or `None` when nothing is
/// deleted now: the plan run is not due, or the rule is no longer `days`.
pub fn delete_plan_notes(
    database: &Database,
    workspace: WorkspaceId,
    plan_run: PlanRunId,
    days: u32,
    cutoff: i64,
    now: Timestamp,
) -> Result<Option<u64>, LedgerError> {
    database.writer().transact(move |tx| {
        let id = plan_run.to_string();
        let due: bool = tx.query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM plan_runs p
                                WHERE p.id = ?3 AND p.workspace_id = ?1 AND {PLAN_RUN_DUE})"
            ),
            params![workspace.to_string(), cutoff, id],
            |r| r.get(0),
        )?;
        if !due || !rule_still_is(tx, workspace, days)? {
            return Ok(None);
        }
        let texts: Vec<(i64, String)> = {
            let mut statement =
                tx.prepare("SELECT seq, text FROM plan_notes WHERE plan_run_id = ?1 ORDER BY seq")?;
            statement
                .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        for (seq, text) in &texts {
            // The hash of the text, computed here: SQLite has no SHA-256.
            let hash: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            tx.execute(
                "INSERT INTO note_tombstones (plan_run_id, seq, step_key, run_id, kind, data_class,
                                              sha256, created_at, rule_days, deleted_at)
                 SELECT plan_run_id, seq, step_key, run_id, kind, data_class, ?3, created_at, ?4, ?5
                 FROM plan_notes WHERE plan_run_id = ?1 AND seq = ?2",
                params![id, seq, hash.to_vec(), days, now.unix_millis()],
            )?;
            tx.execute(
                "DELETE FROM plan_notes WHERE plan_run_id = ?1 AND seq = ?2",
                params![id, seq],
            )?;
        }
        let posted: Vec<String> = {
            let mut statement = tx.prepare(
                "SELECT p.id FROM events e JOIN payloads p ON p.id = e.payload_ref
                 WHERE e.stream_id = ?1 AND e.kind = 'plan.note_posted' ORDER BY e.seq",
            )?;
            statement
                .query_map(params![id], |r| r.get(0))?
                .collect::<Result<_, _>>()?
        };
        for payload in &posted {
            tombstone(tx, payload, None, days, now)?;
        }
        forget_pinned_notes(tx, &id)?;
        let notes = texts.len() as u64;
        mark_deleted(tx, &id, days, posted.len() as u64, notes, now)?;
        Ok(Some(notes))
    })
}

/// Removes the words of the notes pinned in the configuration of every run of `plan_run`'s
/// steps and items (`plan.notes`, M6 T6.3; independent review, finding 2). Each note keeps its
/// place, step, kind and class. Every such run has ended ([`PLAN_RUN_DUE`]), so none reads them
/// again.
fn forget_pinned_notes(tx: &Transaction<'_>, plan_run: &str) -> Result<(), LedgerError> {
    let runs: Vec<(String, String)> = {
        let mut statement = tx.prepare(
            "SELECT r.id, r.pinned_config_json FROM plan_run_tasks s
             JOIN runs r ON r.task_id = s.task_id
             WHERE s.plan_run_id = ?1 ORDER BY r.rowid",
        )?;
        statement
            .query_map(params![plan_run], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?
    };
    for (run, text) in runs {
        let mut pinned: Value =
            serde_json::from_str(&text).map_err(|_| corrupt("a run's pinned configuration"))?;
        if forget_note_words(&mut pinned) {
            tx.execute(
                "UPDATE runs SET pinned_config_json = ?1 WHERE id = ?2",
                params![pinned.to_string(), run],
            )?;
        }
    }
    Ok(())
}

/// Removes `text` and `passage` from every note in `plan.notes` of a run's pinned
/// configuration; whether any was there.
fn forget_note_words(pinned: &mut Value) -> bool {
    let mut changed = false;
    let notes = pinned
        .pointer_mut("/plan/notes")
        .and_then(Value::as_array_mut);
    for note in notes.into_iter().flatten() {
        if let Some(note) = note.as_object_mut() {
            changed |= note.remove("text").is_some();
            changed |= note.remove("passage").is_some();
        }
    }
    changed
}

// ---- What a page says -----------------------------------------------------------------------

/// That the content of a run or a plan run was deleted: when, under which rule, and how much.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentDeleted {
    pub rule_days: u32,
    pub payloads: u64,
    pub notes: u64,
    pub deleted_at: Timestamp,
}

/// Whether content of `stream` (a run's, or a plan run's notes) was deleted: `None` also for one
/// swept with nothing to delete (all it held was kept, or it held nothing), whose page and check
/// by code stay as they were (independent review, finding 6).
pub fn content_deleted(
    connection: &Connection,
    stream: &StreamId,
) -> Result<Option<ContentDeleted>, LedgerError> {
    let row: Option<(i64, i64, i64, i64)> = connection
        .query_row(
            "SELECT rule_days, payloads, notes, deleted_at FROM content_deleted
             WHERE stream_id = ?1",
            params![stream.as_text()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((days, payloads, notes, at)) = row else {
        return Ok(None);
    };
    if payloads == 0 && notes == 0 {
        return Ok(None);
    }
    let count = |n: i64| u64::try_from(n).map_err(|_| corrupt("a deletion's count"));
    Ok(Some(ContentDeleted {
        rule_days: u32::try_from(days).map_err(|_| corrupt("a deletion's rule"))?,
        payloads: count(payloads)?,
        notes: count(notes)?,
        deleted_at: Timestamp::from_unix_millis(at),
    }))
}

/// Whether note `seq` of `plan_run`, a plan run of `workspace`, was deleted under retention
/// (its tombstone exists).
pub fn note_deleted(
    connection: &Connection,
    workspace: WorkspaceId,
    plan_run: &str,
    seq: i64,
) -> Result<bool, LedgerError> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM note_tombstones t JOIN plan_runs p ON p.id = t.plan_run_id
                        WHERE t.plan_run_id = ?1 AND t.seq = ?2 AND p.workspace_id = ?3)",
        params![plan_run, seq, workspace.to_string()],
        |r| r.get(0),
    )?)
}

// ---- Sweeps ---------------------------------------------------------------------------------

/// What one sweep did: the rule it applied (`None`: always kept), how much it deleted, and how
/// many runs and plan runs it could not delete now (each tried again at the next sweep).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sweep {
    pub run_content_days: Option<u32>,
    pub runs: u64,
    pub payloads: u64,
    pub plan_runs: u64,
    pub notes: u64,
    pub logs: u64,
    pub failed: u64,
}

/// Records a sweep on the workspace's stream (`retention.swept`).
pub fn record_sweep(
    database: &Database,
    workspace: WorkspaceId,
    sweep: &Sweep,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let payload = json!({
        "run_content_days": sweep.run_content_days,
        "runs": sweep.runs,
        "payloads": sweep.payloads,
        "plan_runs": sweep.plan_runs,
        "notes": sweep.notes,
        "logs": sweep.logs,
        "failed": sweep.failed,
    });
    database.writer().transact(move |tx| {
        append_with_payload(
            tx,
            event_id,
            StreamId::Workspace(workspace),
            RETENTION_SWEPT,
            &payload,
            now,
        )?;
        Ok(())
    })
}

/// The workspace's latest sweep: when, and what it did.
pub fn last_sweep(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Option<(Timestamp, Sweep)>, LedgerError> {
    let row: Option<(i64, Option<String>)> = connection
        .query_row(
            LAST_SWEEP,
            params![StreamId::Workspace(workspace).as_text(), RETENTION_SWEPT],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((at, body)) = row else {
        return Ok(None);
    };
    let at = Timestamp::from_unix_millis(at);
    let payload: Value = body
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or_else(|| corrupt("a sweep's record"))?;
    let count = |field: &str| payload[field].as_u64().unwrap_or(0);
    let days = match &payload["run_content_days"] {
        Value::Null => None,
        days => Some(
            days.as_u64()
                .and_then(|days| u32::try_from(days).ok())
                .ok_or_else(|| corrupt("a sweep's rule"))?,
        ),
    };
    Ok(Some((
        at,
        Sweep {
            run_content_days: days,
            runs: count("runs"),
            payloads: count("payloads"),
            plan_runs: count("plan_runs"),
            notes: count("notes"),
            logs: count("logs"),
            failed: count("failed"),
        },
    )))
}
