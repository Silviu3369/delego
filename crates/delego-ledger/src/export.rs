//! What a run bundle holds (M7 T7.10; architecture.md §15.1; gate Q21), read from the ledger.
//!
//! - **One instant.** Everything is read in one read transaction, so the events, the payloads and
//!   the tombstones agree: a retention sweep that commits meanwhile is either wholly before the
//!   read or wholly after it (T7.9's deletions are one transaction per run).
//! - **The run's own stream:** every event, and every payload still stored. A payload deleted
//!   under retention is listed with its tombstone (when, under which rule); its hash stays in the
//!   chain.
//! - **Its plan run's stream, when the run was a plan step** (Silviu, 9 Dec 2026): every event,
//!   and every payload except the notes another task of the plan posted and the moves another
//!   task made (Silviu, 10 Dec 2026: a coordinator's move may hold its model's words), which are
//!   not this run's content and may be of another data class. Those are listed as left out.
//! - **The outputs the run wrote:** those its write receipts name (`delego_domain::outputs`),
//!   with their ids, versions, paths, media types and SHA-256. The bundle's verifier ties each
//!   output to the receipt that names it, and requires every output a receipt names, so the list
//!   is the chain's, not the database's (independent review, finding 1). A write of bytes the
//!   output's latest version already holds is answered with that version, which may be another
//!   run's (`create_artifact_unless_unchanged`): the run still wrote it. An output recorded as
//!   the run's whose write the chain does not record (a write cut off before its receipt) is not
//!   in the bundle, which proves only what the chain records.
//! - **Nothing else.** No other run's stream, no workspace event, no source document: a bundle is
//!   one run's proof at its own data class.
//!
//! A payload of the chain that is neither stored nor tombstoned means the database lost it: no
//! bundle is made, since it could not verify.

use crate::events::{COLUMNS, LedgerError, StoredEvent, StreamId, read_event};
use delego_domain::outputs::written_output;
use delego_domain::{PlanRunId, RunId, WorkspaceId};
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

/// Why a payload of the chain is not exported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Absent {
    /// Deleted under retention (M7 T7.9).
    Deleted { deleted_at: i64, rule_days: i64 },
    /// Another task's part of the plan run: a note it posted or a move it made.
    LeftOut { reason: &'static str },
}

/// Why a note is left out of a plan step's bundle.
pub const ANOTHER_TASKS_NOTE: &str = "a note another task of the plan posted";
/// Why a move is left out of a plan step's bundle.
pub const ANOTHER_TASKS_MOVE: &str = "a move another task of the plan made";

/// One stream as a bundle holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedStream {
    pub stream: StreamId,
    /// In `seq` order.
    pub events: Vec<StoredEvent>,
    /// The stored payloads exported, by their event's `seq`.
    pub payloads: Vec<(i64, Vec<u8>)>,
    /// The payloads of the chain not exported, by their event's `seq`.
    pub absent: Vec<(i64, Absent)>,
}

/// An output the run wrote, as a write receipt of its stream names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedArtifact {
    pub id: String,
    pub version: i64,
    pub sha256: Vec<u8>,
    pub media_type: String,
    pub path_id: String,
}

/// Everything a run's bundle holds from the ledger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunExport {
    pub run_id: String,
    pub status: String,
    /// The data class the run was given (its pinned configuration's `data_class`).
    pub data_class: String,
    pub run: ExportedStream,
    pub plan: Option<ExportedStream>,
    pub artifacts: Vec<ExportedArtifact>,
}

const PLAN_OF_RUN: &str = "SELECT DISTINCT s.plan_run_id FROM plan_run_tasks s
                           JOIN runs r ON r.task_id = s.task_id
                           JOIN plan_runs p ON p.id = s.plan_run_id
                           WHERE r.id = ?1 AND p.workspace_id = ?2";

/// `run`'s bundle content, or `None` when the workspace has no such run. See the module's notes.
pub fn run_export(
    connection: &Connection,
    workspace: WorkspaceId,
    run: RunId,
) -> Result<Option<RunExport>, LedgerError> {
    // Dropped at the end without a commit: a read transaction, one snapshot for every query.
    let tx = connection.unchecked_transaction()?;
    let run_text = run.to_string();
    let row: Option<(String, String)> = tx
        .query_row(
            "SELECT r.status, r.pinned_config_json FROM runs r JOIN tasks t ON t.id = r.task_id
             WHERE r.id = ?1 AND t.workspace_id = ?2",
            params![run_text, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((status, pinned)) = row else {
        return Ok(None);
    };
    let data_class = serde_json::from_str::<Value>(&pinned)
        .ok()
        .and_then(|config| config["data_class"].as_str().map(str::to_string))
        .ok_or_else(|| {
            LedgerError::InvalidEvent(format!("run {run_text} has no pinned data class"))
        })?;

    let own = stream_of(&tx, StreamId::Run(run), None)?;
    let plan_runs: Vec<String> = tx
        .prepare(PLAN_OF_RUN)?
        .query_map(params![run_text, workspace.to_string()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let plan = match plan_runs.as_slice() {
        [] => None,
        [plan_run] => {
            let id: PlanRunId = plan_run
                .parse()
                .map_err(|_| LedgerError::InvalidEvent(format!("plan run id `{plan_run}`")))?;
            Some(stream_of(&tx, StreamId::Plan(id), Some(&run_text))?)
        }
        _ => {
            return Err(LedgerError::InvalidEvent(format!(
                "run {run_text} is a task of {} plan runs",
                plan_runs.len()
            )));
        }
    };

    let mut artifacts = Vec::new();
    for id in written_by(&own) {
        let artifact = tx
            .query_row(
                &format!(
                    "SELECT {ARTIFACT_COLUMNS} FROM artifacts WHERE id = ?1 AND workspace_id = ?2"
                ),
                params![id, workspace.to_string()],
                read_artifact,
            )
            .optional()?
            .ok_or_else(|| {
                LedgerError::InvalidEvent(format!(
                    "run {run_text} wrote output {id}, which the workspace does not hold"
                ))
            })?;
        artifacts.push(artifact);
    }

    Ok(Some(RunExport {
        run_id: run_text,
        status,
        data_class,
        run: own,
        plan,
        artifacts,
    }))
}

const ARTIFACT_COLUMNS: &str = "id, version, sha256, media_type, path_id";

fn read_artifact(row: &Row<'_>) -> delego_storage::rusqlite::Result<ExportedArtifact> {
    Ok(ExportedArtifact {
        id: row.get(0)?,
        version: row.get(1)?,
        sha256: row.get(2)?,
        media_type: row.get(3)?,
        path_id: row.get(4)?,
    })
}

/// The outputs the run's own write receipts name, in the order it wrote them.
fn written_by(stream: &ExportedStream) -> Vec<String> {
    let mut ids = Vec::new();
    for (seq, body) in &stream.payloads {
        let is_receipt = stream
            .events
            .get((*seq - 1) as usize)
            .is_some_and(|event| event.kind == "operation.succeeded");
        let output = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|payload| written_output(&payload));
        if let (true, Some(output)) = (is_receipt, output)
            && !ids.contains(&output.artifact_id)
        {
            ids.push(output.artifact_id);
        }
    }
    ids
}

/// A stream's events and what becomes of each payload. `for_run` is set for a plan run's
/// stream: the notes any other run posted and the moves any other run made are left out.
fn stream_of(
    connection: &Connection,
    stream: StreamId,
    for_run: Option<&str>,
) -> Result<ExportedStream, LedgerError> {
    let stream_id = stream.as_text();
    let events: Vec<StoredEvent> = connection
        .prepare(&format!(
            "SELECT {COLUMNS} FROM events WHERE stream_id = ?1 ORDER BY seq"
        ))?
        .query_map(params![stream_id], read_event)?
        .collect::<Result<_, _>>()?;
    let mut exported = ExportedStream {
        stream,
        events: Vec::new(),
        payloads: Vec::new(),
        absent: Vec::new(),
    };
    for event in &events {
        if event.payload_hash.is_none() {
            continue;
        }
        let reference = event.payload_ref.as_deref().unwrap_or(&event.id);
        let body: Option<Vec<u8>> = connection
            .query_row(
                "SELECT body FROM payloads WHERE id = ?1",
                params![reference],
                |row| row.get(0),
            )
            .optional()?;
        let left_out = match (&body, for_run) {
            (Some(body), Some(run)) => another_tasks(&event.kind, body, run),
            _ => None,
        };
        match body {
            Some(_) if left_out.is_some() => {
                let reason = left_out.unwrap_or(ANOTHER_TASKS_NOTE);
                exported
                    .absent
                    .push((event.seq, Absent::LeftOut { reason }));
            }
            Some(body) => exported.payloads.push((event.seq, body)),
            None => {
                let tombstone: Option<(i64, i64)> = connection
                    .query_row(
                        "SELECT deleted_at, rule_days FROM payload_tombstones WHERE id = ?1",
                        params![reference],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let Some((deleted_at, rule_days)) = tombstone else {
                    return Err(LedgerError::InvalidEvent(format!(
                        "the payload of event seq {} of stream {stream_id} is missing and was not \
                         deleted under retention",
                        event.seq
                    )));
                };
                exported.absent.push((
                    event.seq,
                    Absent::Deleted {
                        deleted_at,
                        rule_days,
                    },
                ));
            }
        }
    }
    exported.events = events;
    Ok(exported)
}

/// Why a plan run's event is left out of `run`'s bundle, if it is: a note another run posted, or
/// a move another run made. One whose payload does not say which run is left out too: only the
/// run's own notes and moves are exported.
fn another_tasks(kind: &str, body: &[u8], run: &str) -> Option<&'static str> {
    let reason = match kind {
        "plan.note_posted" => ANOTHER_TASKS_NOTE,
        "plan.moved" => ANOTHER_TASKS_MOVE,
        _ => return None,
    };
    let by = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|payload| payload["run_id"].as_str().map(str::to_string));
    (by.as_deref() != Some(run)).then_some(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_tasks_notes_and_moves_are_left_out_and_the_runs_own_kept() {
        let note = br#"{"run_id": "r1", "kind": "OBSERVATION", "text": "seen"}"#;
        let moved = br#"{"run_id": "r1", "kind": "ADD_ITEM", "detail": {"text": "an item"}}"#;
        assert_eq!(another_tasks("plan.note_posted", note, "r1"), None);
        assert_eq!(another_tasks("plan.moved", moved, "r1"), None);
        assert_eq!(
            another_tasks("plan.note_posted", note, "r2"),
            Some(ANOTHER_TASKS_NOTE)
        );
        assert_eq!(
            another_tasks("plan.moved", moved, "r2"),
            Some(ANOTHER_TASKS_MOVE)
        );
        assert_eq!(
            another_tasks("plan.moved", b"not json", "r1"),
            Some(ANOTHER_TASKS_MOVE)
        );
        assert_eq!(another_tasks("plan.step_started", moved, "r2"), None);
    }
}
