//! Run bundles (M7 T7.10; architecture.md §15.1; gate Q21): "Export proof…" on a task's page and
//! `ctl run export <id> <folder>`.
//!
//! - **What a bundle holds.** What `delego_ledger::run_export` reads in one read transaction: the
//!   run's events and payloads, its plan run's when it was a step (without the notes other tasks
//!   posted and the moves they made, Silviu, 9 and 10 Dec 2026), each payload deleted under
//!   retention listed with its tombstone, and the outputs its write receipts name.
//!   `delego_bundle` writes the folder and checks it whole before naming it, with the same code
//!   `delego-verify.exe` runs.
//! - **Where.** A new folder, `delego-proof-<UTC time>-<the run id's first 8>`, inside a folder the
//!   person chose: a full path to an existing folder outside the data folder. Delego never
//!   removes it, and it holds the run's content in clear, at the run's data class: the window
//!   says so before the person chooses the folder, and `ctl` before it sends the request.
//! - **Held.** The content store is held for a copy while the bundle is read and written, so
//!   retention (T7.9) and start-up reconciliation wait and no artifact goes meanwhile.
//! - **Recorded.** `run.exported` on the workspace's stream: which run, which bundle, its heads
//!   and its folder. The run's own stream is not touched: its head stays the bundle's. A bundle
//!   that cannot be recorded is removed and the export refused (independent review, finding 8):
//!   no proof of a run exists that Delego's record does not name.
//! - **No path in an answer's error.** The window never sees a path (ADR-012), and a refusal
//!   reaches it as text: Core's refusals name no folder, and `delego_bundle::write` names files
//!   only within the bundle (independent review, finding 4). The folder chosen is logged.

use delego_artifacts::store::{ContentStore, Kind};
use delego_bundle::{Absence, Artifact, Content, Event, Stream, StreamFolder, Verified};
use delego_domain::{EventId, RunId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{self as ledger, Absent, ExportedStream, StoredEvent, StreamId};
use delego_protocol::{BundleStreamView, ErrorCode, Message, RunExport, RunExported};
use delego_storage::Database;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Refusal = (ErrorCode, String);

/// The start of a bundle folder's name.
pub const NAME_PREFIX: &str = "delego-proof-";

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// The folder a bundle goes in: a full path to an existing folder outside the data folder. Its
/// refusals name no path; the path is logged.
fn chosen_folder(data: &Path, to: &str) -> Result<PathBuf, Refusal> {
    let chosen = PathBuf::from(to);
    if !chosen.is_absolute() {
        tracing::info!(to, "an export's folder is not a full path");
        return Err((
            ErrorCode::InvalidBody,
            "to: the folder for the proof is not a full path".to_string(),
        ));
    }
    if !std::fs::metadata(&chosen).is_ok_and(|meta| meta.is_dir()) {
        tracing::info!(to, "an export's folder is not a folder");
        return Err((
            ErrorCode::InvalidBody,
            "to: the folder chosen for the proof is not a folder".to_string(),
        ));
    }
    let inside = std::fs::canonicalize(&chosen)
        .and_then(|folder| Ok(folder.starts_with(std::fs::canonicalize(data)?)))
        .map_err(internal)?;
    if inside {
        return Err((
            ErrorCode::Refused,
            "choose a folder outside Delego's data folder for the proof".to_string(),
        ));
    }
    Ok(chosen)
}

fn hash32(bytes: &[u8], what: &str) -> Result<[u8; 32], Refusal> {
    bytes
        .try_into()
        .map_err(|_| internal(format!("a stored {what} is not 32 bytes")))
}

fn event_of(stored: &StoredEvent) -> Result<Event, Refusal> {
    Ok(Event {
        gseq: stored.gseq,
        id: stored.id.clone(),
        stream_id: stored.stream_id.clone(),
        seq: stored.seq,
        kind: stored.kind.clone(),
        schema_version: stored.schema_version,
        causation_id: stored.causation_id.clone(),
        correlation_id: stored.correlation_id.clone(),
        payload_hash: stored
            .payload_hash
            .as_deref()
            .map(|hash| hash32(hash, "payload hash"))
            .transpose()?,
        prev_hash: hash32(&stored.prev_hash, "prev_hash")?,
        hash: hash32(&stored.hash, "event hash")?,
        created_at: stored.created_at,
    })
}

fn stream_of(folder: StreamFolder, exported: &ExportedStream) -> Result<Stream, Refusal> {
    Ok(Stream {
        folder,
        stream_id: exported.stream.as_text(),
        events: exported
            .events
            .iter()
            .map(event_of)
            .collect::<Result<_, _>>()?,
        payloads: exported.payloads.iter().cloned().collect(),
        absent: exported
            .absent
            .iter()
            .map(|(seq, absent)| {
                let absence = match absent {
                    Absent::Deleted {
                        deleted_at,
                        rule_days,
                    } => Absence::Deleted {
                        deleted_at_ms: *deleted_at,
                        rule_days: *rule_days,
                    },
                    Absent::LeftOut { reason } => Absence::LeftOut {
                        reason: reason.to_string(),
                    },
                };
                (*seq, absence)
            })
            .collect::<BTreeMap<_, _>>(),
    })
}

/// A bundle folder's name: when (UTC) and the run.
fn name_of(run: &str, at_ms: i64) -> String {
    let stamp = jiff::Timestamp::from_millisecond(at_ms)
        .map(|at| at.strftime("%Y%m%dT%H%M%SZ").to_string())
        .unwrap_or_else(|_| at_ms.to_string());
    format!("{NAME_PREFIX}{stamp}-{}", &run[..8.min(run.len())])
}

fn view(folder: &Path, verified: &Verified) -> RunExported {
    RunExported {
        bundle_id: verified.bundle_id.clone(),
        run_id: verified.run_id.clone(),
        folder: folder.to_string_lossy().into_owned(),
        data_class: verified.data_class.clone(),
        exported_at_ms: verified.exported_at_ms,
        streams: verified
            .streams
            .iter()
            .map(|stream| BundleStreamView {
                stream: match stream.folder {
                    StreamFolder::Run => "RUN",
                    StreamFolder::Plan => "PLAN",
                }
                .to_string(),
                stream_id: stream.stream_id.clone(),
                events: stream.events,
                head_seq: stream.head_seq,
                head_hash: stream.head_hash.clone(),
                payloads: stream.payloads,
                payloads_deleted: stream.deleted,
                payloads_left_out: stream.left_out,
            })
            .collect(),
        artifacts: verified.artifacts,
    }
}

/// `run.export`: writes the run's bundle into a new folder inside `export.to` (see the module's
/// notes) and answers with what it holds.
pub fn export(
    database: &Database,
    workspace: WorkspaceId,
    data: &Path,
    export: &RunExport,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let run: RunId = export.run_id.parse().map_err(|_| {
        (
            ErrorCode::InvalidBody,
            format!("run_id: `{}` is not a run id", export.run_id),
        )
    })?;
    let parent = chosen_folder(data, &export.to)?;
    let store = ContentStore::new(data);
    // Held until the bundle is written: nothing that deletes content runs meanwhile.
    let _hold = store.hold_for_copy().map_err(internal)?;
    let reader = database.reader().map_err(internal)?;
    let Some(record) = ledger::run_export(&reader, workspace, run).map_err(|error| {
        internal(format!(
            "the run's record cannot be exported: {error:?}; no proof was written"
        ))
    })?
    else {
        return Err((
            ErrorCode::NotFound,
            format!("no run `{}` in this workspace", export.run_id),
        ));
    };
    drop(reader);

    let mut streams = vec![stream_of(StreamFolder::Run, &record.run)?];
    if let Some(plan) = &record.plan {
        streams.push(stream_of(StreamFolder::Plan, plan)?);
    }
    let artifacts = record
        .artifacts
        .iter()
        .map(|artifact| {
            let sha256 = hash32(&artifact.sha256, "artifact hash")?;
            Ok(Artifact {
                artifact_id: artifact.id.clone(),
                version: artifact.version,
                path: artifact.path_id.clone(),
                media_type: artifact.media_type.clone(),
                sha256,
                source: store.path_of(Kind::Artifact, &sha256),
            })
        })
        .collect::<Result<_, Refusal>>()?;
    let content = Content {
        bundle_id: uuid::Uuid::new_v4().to_string(),
        exported_at_ms: now.unix_millis(),
        delego_version: env!("CARGO_PKG_VERSION").to_string(),
        run_id: record.run_id.clone(),
        run_status: record.status.clone(),
        data_class: record.data_class.clone(),
        streams,
        artifacts,
    };
    let name = name_of(&record.run_id, now.unix_millis());
    let (folder, verified) = delego_bundle::write(&parent, &name, &content).map_err(|error| {
        let code = if error.ends_with("already exists") {
            ErrorCode::Conflict
        } else {
            ErrorCode::Internal
        };
        (code, format!("{error}; no proof was written"))
    })?;

    let heads: Vec<_> = verified
        .streams
        .iter()
        .map(|stream| {
            json!({"stream_id": stream.stream_id, "seq": stream.head_seq,
                   "hash": stream.head_hash})
        })
        .collect();
    tracing::info!(folder = %folder.display(), "a run's proof was written");
    let recorded = ledger::record_workspace_event(
        database,
        workspace,
        "run.exported",
        &json!({
            "run_id": verified.run_id,
            "bundle_id": verified.bundle_id,
            "folder": folder.to_string_lossy(),
            "data_class": verified.data_class,
            "heads": heads,
            "artifacts": verified.artifacts,
        }),
        EventId::new(&mut SystemIds),
        now,
    );
    kept_if_recorded(&folder, recorded)?;
    tracing::info!(run = %verified.run_id, bundle = %verified.bundle_id, "run exported");
    Ok(Message::RunExported(view(&folder, &verified)))
}

/// Keeps the bundle written in `folder` only when its export was recorded; otherwise removes it
/// and refuses (independent review, finding 8).
fn kept_if_recorded<T, E: std::fmt::Debug>(
    folder: &Path,
    recorded: Result<T, E>,
) -> Result<(), Refusal> {
    let Err(error) = recorded else {
        return Ok(());
    };
    tracing::warn!(
        ?error,
        "a run's proof was written but could not be recorded; it is removed"
    );
    let removed = std::fs::remove_dir_all(folder);
    if let Err(error) = &removed {
        tracing::warn!(?error, folder = %folder.display(), "the unrecorded proof could not be removed");
    }
    Err(internal(
        "the proof was written but Delego could not record it, so it was removed; no proof was \
         written",
    ))
}

/// What `events verify` adds when it is given a head kept elsewhere: the stream must still hold
/// the head's event with the head's hash.
pub fn head_problem(
    database: &Database,
    stream: &StreamId,
    seq: i64,
    hash: &str,
) -> Result<Option<String>, Refusal> {
    let Some(hash) = delego_bundle::parse_hash(hash) else {
        return Err((
            ErrorCode::InvalidBody,
            "head.hash: not 64 lowercase hexadecimal digits".to_string(),
        ));
    };
    if seq < 1 {
        return Err((ErrorCode::InvalidBody, "head.seq: at least 1".to_string()));
    }
    let reader = database.reader().map_err(internal)?;
    ledger::head_problem(&reader, stream, seq, &hash)
        .map_err(|error| internal(format!("{error:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent review, finding 8: a bundle whose export could not be recorded is removed.
    #[test]
    fn a_proof_that_cannot_be_recorded_is_removed() {
        let dir =
            std::env::temp_dir().join(format!("delego-proof-unrecorded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).expect("bundle");
        std::fs::write(dir.join("manifest.json"), b"{}").expect("manifest");
        assert_eq!(kept_if_recorded(&dir, Ok::<_, String>(())), Ok(()));
        assert!(
            dir.join("manifest.json").exists(),
            "a recorded proof is kept"
        );
        let (code, words) =
            kept_if_recorded(&dir, Err::<(), _>("the database is locked")).expect_err("refused");
        assert_eq!(code, ErrorCode::Internal);
        assert!(words.contains("so it was removed"), "{words}");
        assert!(!dir.exists(), "an unrecorded proof is removed");
    }

    /// Independent review, finding 4: a refusal of the folder names no path.
    #[test]
    fn a_refused_folder_is_not_named_in_the_refusal() {
        let data = std::env::temp_dir();
        for to in [
            r"relative\Proofs",
            r"C:\Users\someone\no-such-folder-for-a-proof",
        ] {
            let (_, words) = chosen_folder(&data, to).expect_err("refused");
            assert!(
                !words.contains("Proofs") && !words.contains("someone"),
                "{words}"
            );
        }
    }
}
