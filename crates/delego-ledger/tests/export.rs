//! What a run bundle holds from the ledger (M7 T7.10; Silviu, 9 Dec 2026): the run's own stream
//! with its payloads, each deleted one listed with its tombstone; its plan run's stream when it
//! was a step, without the notes another task posted; the artifacts it produced; nothing of
//! another workspace; and no bundle at all when a payload of the chain was lost.

use delego_domain::{
    Clock, EventId, PlanId, PlanRunId, RunId, RunStatus, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::export::ANOTHER_TASKS_NOTE;
use delego_ledger::retention::{cutoff, delete_plan_notes, delete_run_content};
use delego_ledger::{
    Absent, NewNote, NewRun, NoteKind, PlanFields, PlanLimits, PlanStep, StreamId, activate,
    add_plan, claim, create_workspace, finish, post_note, run_export, start_plan_run, start_step,
    stop_plan_run, verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const DAY: i64 = 86_400_000;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn new_database(name: &str) -> (Database, PathBuf) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "export-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    (Database::open(&path, &FixedClock).expect("open"), path)
}

fn step(key: &str) -> PlanStep {
    PlanStep {
        tools: Vec::new(),
        key: key.to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: format!("Step {key}."),
        task: json!({"config": {"data_class": "CONFIDENTIAL"}, "acceptance": {}}),
        waits_for: Vec::new(),
        inputs: Vec::new(),
        outputs: vec![format!("notes/{key}.md")],
        coordinates: Vec::new(),
        fan_out: None,
    }
}

struct Plan {
    database: Database,
    path: PathBuf,
    workspace: WorkspaceId,
    plan_run: PlanRunId,
    read: RunId,
    merge: RunId,
}

/// A plan run of two steps, `read` and `merge`, each of whose runs posted a note and ended.
fn plan() -> Plan {
    let (database, path) = new_database("plan");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let plan = PlanId::new(&mut SystemIds);
    let fields = PlanFields {
        name: "Read and merge".to_string(),
        steps: vec![step("read"), step("merge")],
        limits: PlanLimits {
            model_calls: 60,
            total_tokens: 400_000,
            rework_rounds: 0,
            deadline_ms: 3_600_000,
        },
    };
    add_plan(&database, workspace, plan, fields, event(), NOW).expect("plan");
    let plan_run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        &database,
        workspace,
        &plan.to_string(),
        1,
        "desktop",
        plan_run,
        event(),
        NOW,
    )
    .expect("plan run");
    let mut runs = Vec::new();
    for (key, note) in [
        ("read", "Read's observation"),
        ("merge", "Merge's observation"),
    ] {
        let run = RunId::new(&mut SystemIds);
        start_step(
            &database,
            workspace,
            plan_run,
            key,
            false,
            NewRun {
                workspace,
                task: TaskId::new(&mut SystemIds),
                run,
                owner: "plan".to_string(),
                goal: format!("Step {key}."),
                acceptance: json!({}),
                pinned_config: json!({"data_class": "CONFIDENTIAL"}),
                deadline_at: None,
                follows: None,
            },
            [event(), event()],
            NOW,
        )
        .expect("step");
        let lease = claim(&database, run, "worker-a", NOW, 30_000, event())
            .expect("claim")
            .expect("claimed");
        activate(&database, lease.fence(), event(), NOW).expect("activate");
        post_note(
            &database,
            workspace,
            NewNote {
                run,
                kind: NoteKind::Observation,
                text: note.to_string(),
                passage: None,
                data_class: "CONFIDENTIAL".to_string(),
                idempotency_key: format!("delego-op-{}", event()),
            },
            event(),
            NOW,
        )
        .expect("note");
        finish(
            &database,
            lease.fence(),
            RunStatus::Succeeded,
            json!({"checks": "passed"}),
            event(),
            NOW,
        )
        .expect("finish");
        runs.push(run);
    }
    Plan {
        database,
        path,
        workspace,
        plan_run,
        read: runs[0],
        merge: runs[1],
    }
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("raw")
}

fn body_text(payloads: &[(i64, Vec<u8>)]) -> String {
    payloads
        .iter()
        .map(|(_, body)| String::from_utf8_lossy(body).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_steps_export_holds_its_stream_and_its_plans_without_another_tasks_notes() {
    let p = plan();
    let artifact_hash: [u8; 32] = Sha256::digest(b"the merged notes").into();
    raw(&p.path)
        .execute(
            "INSERT INTO artifacts (id, workspace_id, run_id, version, sha256, media_type, taint,
                                    path_id, created_at)
             VALUES ('a1', ?1, ?2, 1, ?3, 'text/markdown', 0, 'notes/merge.md', 1)",
            params![
                p.workspace.to_string(),
                p.merge.to_string(),
                artifact_hash.to_vec()
            ],
        )
        .expect("artifact");
    let reader = p.database.reader().expect("reader");
    let export = run_export(&reader, p.workspace, p.merge)
        .expect("export")
        .expect("the run");
    assert_eq!(
        (export.status.as_str(), export.data_class.as_str()),
        ("SUCCEEDED", "CONFIDENTIAL")
    );

    // The run's own stream: every event; every payload, as stored; none absent.
    let own = &export.run;
    assert_eq!(own.stream, StreamId::Run(p.merge));
    let stored: i64 = raw(&p.path)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1",
            params![p.merge.to_string()],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(own.events.len() as i64, stored);
    assert!(own.absent.is_empty());
    for (seq, body) in &own.payloads {
        let event = &own.events[(*seq - 1) as usize];
        let hash: [u8; 32] = Sha256::digest(body).into();
        assert_eq!(event.payload_hash.as_deref(), Some(hash.as_slice()));
    }
    assert_eq!(
        own.payloads.len(),
        own.events
            .iter()
            .filter(|event| event.payload_hash.is_some())
            .count()
    );

    // The plan run's stream: its events and structure; Merge's note, not Read's.
    let plan = export.plan.as_ref().expect("a plan step");
    assert_eq!(plan.stream, StreamId::Plan(p.plan_run));
    let notes: Vec<i64> = plan
        .events
        .iter()
        .filter(|event| event.kind == "plan.note_posted")
        .map(|event| event.seq)
        .collect();
    assert_eq!(notes.len(), 2);
    let text = body_text(&plan.payloads);
    assert!(text.contains("Merge's observation"), "{text}");
    assert!(!text.contains("Read's observation"), "{text}");
    // `plan.step_started` names the run it started.
    assert!(
        text.contains(&format!("\"run_id\":\"{}\"", p.merge)),
        "{text}"
    );
    let left_out: Vec<&(i64, Absent)> = plan
        .absent
        .iter()
        .filter(|(_, why)| {
            *why == Absent::LeftOut {
                reason: ANOTHER_TASKS_NOTE,
            }
        })
        .collect();
    assert_eq!(left_out.len(), 1);
    assert!(notes.contains(&left_out[0].0));

    // Read's own export holds its note, and Merge's is left out of it.
    let other = run_export(&reader, p.workspace, p.read)
        .expect("export")
        .expect("the run");
    let text = body_text(&other.plan.expect("a plan step").payloads);
    assert!(text.contains("Read's observation") && !text.contains("Merge's observation"));

    // An output recorded as Merge's whose write its chain does not record (a write cut off
    // before its receipt) is not in its bundle, which proves only what the chain records
    // (independent review, finding 1). The outputs a run's receipts name are:
    // `a_steps_export_names_every_output_it_wrote_and_leaves_out_another_tasks_moves`.
    assert!(export.artifacts.is_empty(), "{:?}", export.artifacts);
    assert!(other.artifacts.is_empty());
}

#[test]
fn a_payload_deleted_under_retention_is_listed_with_its_tombstone() {
    let p = plan();
    stop_plan_run(
        &p.database,
        p.workspace,
        p.plan_run,
        "silviu",
        "done",
        event(),
        NOW,
    )
    .expect("stop");
    let at = Timestamp::from_unix_millis(NOW.unix_millis() + 91 * DAY);
    delete_run_content(&p.database, p.workspace, p.merge, 90, cutoff(90, at), at).expect("delete");
    delete_plan_notes(&p.database, p.workspace, p.plan_run, 90, cutoff(90, at), at)
        .expect("delete");
    let reader = p.database.reader().expect("reader");
    let export = run_export(&reader, p.workspace, p.merge)
        .expect("export")
        .expect("the run");
    // The notes were deleted: both are listed as deleted, whoever posted them.
    let plan = export.plan.expect("a plan step");
    let deleted: Vec<&(i64, Absent)> = plan
        .absent
        .iter()
        .filter(|(_, why)| {
            *why == Absent::Deleted {
                deleted_at: at.unix_millis(),
                rule_days: 90,
            }
        })
        .collect();
    assert_eq!(deleted.len(), 2, "{:?}", plan.absent);
    assert!(!body_text(&plan.payloads).contains("observation"));
    // Every payload of the chain is either exported or listed as absent.
    for stream in [&export.run, &plan] {
        let carried = stream
            .events
            .iter()
            .filter(|event| event.payload_hash.is_some())
            .count();
        assert_eq!(stream.payloads.len() + stream.absent.len(), carried);
    }
    assert_eq!(
        verify_chain(&reader, &StreamId::Plan(p.plan_run))
            .expect("verify")
            .broken,
        None
    );
}

#[test]
fn a_run_of_another_workspace_is_not_exported() {
    let p = plan();
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&p.database, other, "other", event(), NOW).expect("workspace");
    let reader = p.database.reader().expect("reader");
    assert_eq!(run_export(&reader, other, p.merge).expect("export"), None);
    assert_eq!(
        run_export(&reader, p.workspace, RunId::new(&mut SystemIds)).expect("export"),
        None
    );
}

#[test]
fn a_payload_lost_without_a_tombstone_makes_no_export() {
    let p = plan();
    let lost: String = raw(&p.path)
        .query_row(
            "SELECT payload_ref FROM events WHERE stream_id = ?1 AND payload_ref IS NOT NULL
             ORDER BY seq LIMIT 1",
            params![p.merge.to_string()],
            |row| row.get(0),
        )
        .expect("a payload");
    raw(&p.path)
        .execute("DELETE FROM payloads WHERE id = ?1", params![lost])
        .expect("lost");
    let reader = p.database.reader().expect("reader");
    let error = run_export(&reader, p.workspace, p.merge).expect_err("refused");
    assert!(
        format!("{error:?}").contains("is missing and was not deleted under retention"),
        "{error:?}"
    );
}

/// The run's data class is what it was given, read from its pinned configuration.
#[test]
fn the_exported_data_class_is_the_runs_own() {
    let p = plan();
    let pinned: Value = serde_json::from_str(
        &raw(&p.path)
            .query_row(
                "SELECT pinned_config_json FROM runs WHERE id = ?1",
                params![p.read.to_string()],
                |row| row.get::<_, String>(0),
            )
            .expect("pinned"),
    )
    .expect("json");
    let reader = p.database.reader().expect("reader");
    let export = run_export(&reader, p.workspace, p.read)
        .expect("export")
        .expect("the run");
    assert_eq!(pinned["data_class"], json!(export.data_class));
}

/// M7 T7.10 review (findings 1 and 3; Silviu, 10 Dec 2026). A plan of `read` and `check`, which
/// coordinates `read`. Read writes an output whose bytes the output's latest version, an earlier
/// run's, already holds: the store answers with that version, so the receipt names an output
/// recorded as another run's. Check's coordinator stops the plan with its model's words.
#[test]
fn a_steps_export_names_every_output_it_wrote_and_leaves_out_another_tasks_moves() {
    use delego_domain::{AttemptId, OperationId, SideEffectClass};
    use delego_ledger::export::ANOTHER_TASKS_MOVE;
    use delego_ledger::{
        AttemptResult, Move, NewMove, NewOperation, OperationKind, StepClose, StepOutput,
        ToolIdentity, begin_attempt, close_step, end_attempt, propose, record_move,
    };
    use delego_policy::{Basis, Decision, POLICY_VERSION};

    let (database, path) = new_database("moves");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let mut check = step("check");
    check.waits_for = vec!["read".to_string()];
    check.coordinates = vec!["read".to_string()];
    check.outputs = Vec::new();
    let fields = PlanFields {
        name: "Read and check".to_string(),
        steps: vec![step("read"), check],
        limits: PlanLimits {
            model_calls: 60,
            total_tokens: 400_000,
            rework_rounds: 0,
            deadline_ms: 3_600_000,
        },
    };
    let plan = PlanId::new(&mut SystemIds);
    add_plan(&database, workspace, plan, fields, event(), NOW).expect("plan");
    let plan_run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        &database,
        workspace,
        &plan.to_string(),
        1,
        "desktop",
        plan_run,
        event(),
        NOW,
    )
    .expect("plan run");
    let started = |key: &str| {
        let run = RunId::new(&mut SystemIds);
        start_step(
            &database,
            workspace,
            plan_run,
            key,
            false,
            NewRun {
                workspace,
                task: TaskId::new(&mut SystemIds),
                run,
                owner: "plan".to_string(),
                goal: format!("Step {key}."),
                acceptance: json!({}),
                pinned_config: json!({"data_class": "CONFIDENTIAL"}),
                deadline_at: None,
                follows: None,
            },
            [event(), event()],
            NOW,
        )
        .expect("step");
        let lease = claim(&database, run, "worker-a", NOW, 30_000, event())
            .expect("claim")
            .expect("claimed");
        activate(&database, lease.fence(), event(), NOW).expect("activate");
        (run, lease.fence())
    };

    // The earlier run's version of notes/read.md, which Read's write answers with.
    let sha256: [u8; 32] = Sha256::digest(b"the read notes").into();
    raw(&path)
        .execute(
            "INSERT INTO artifacts (id, workspace_id, run_id, version, sha256, media_type, taint,
                                    path_id, created_at)
             VALUES ('a0', ?1, NULL, 1, ?2, 'text/markdown', 0, 'notes/read.md', 1)",
            params![workspace.to_string(), sha256.to_vec()],
        )
        .expect("artifact");
    let (read, fence) = started("read");
    let operation = OperationId::new(&mut SystemIds);
    propose(
        &database,
        fence,
        NewOperation {
            id: operation,
            step_key: "w1".to_string(),
            kind: OperationKind::Tool,
            digest: Some(Sha256::digest(b"w1").into()),
            tool: Some(ToolIdentity {
                id: "artifact.write".to_string(),
                version: "1".to_string(),
                class: SideEffectClass::R1,
            }),
        },
        event(),
        NOW,
    )
    .expect("propose");
    let attempt = begin_attempt(
        &database,
        fence,
        operation,
        Decision::Allow {
            basis: Basis::ClassDefault,
            policy_version: POLICY_VERSION,
        },
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch");
    let hex: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
    end_attempt(
        &database,
        fence,
        operation,
        attempt.id.parse().expect("attempt id"),
        AttemptResult::Succeeded {
            receipt: json!({"artifact_id": "a0", "path": "notes/read.md", "version": 1,
                            "media_type": "text/markdown", "sha256": hex, "bytes": 14}),
        },
        event(),
        NOW,
    )
    .expect("receipt");
    finish(
        &database,
        fence,
        RunStatus::Succeeded,
        json!({}),
        event(),
        NOW,
    )
    .expect("finish");
    close_step(
        &database,
        workspace,
        plan_run,
        "read",
        StepClose::Succeeded(vec![StepOutput {
            path: "notes/read.md".to_string(),
            artifact_id: "a0".to_string(),
            version: 1,
            sha256: hex.clone(),
            data_class: "CONFIDENTIAL".to_string(),
        }]),
        [event(), event()],
        NOW,
    )
    .expect("close");

    let (check, fence) = started("check");
    record_move(
        &database,
        workspace,
        NewMove {
            run: check,
            action: Move::Stop {
                reason: "Check's model: the secret reason".to_string(),
            },
            idempotency_key: format!("delego-op-{}", event()),
            data_class: "CONFIDENTIAL".to_string(),
        },
        event(),
        NOW,
    )
    .expect("move");
    finish(
        &database,
        fence,
        RunStatus::Succeeded,
        json!({}),
        event(),
        NOW,
    )
    .expect("finish");

    let reader = database.reader().expect("reader");
    let export = run_export(&reader, workspace, read)
        .expect("export")
        .expect("the run");
    // The output its receipt names is in its bundle, though recorded as the earlier run's.
    assert_eq!(
        export
            .artifacts
            .iter()
            .map(|artifact| (artifact.id.as_str(), artifact.sha256.clone()))
            .collect::<Vec<_>>(),
        vec![("a0", sha256.to_vec())]
    );
    // Check's move is left out of Read's bundle, with its reason.
    let plan = export.plan.as_ref().expect("a plan step");
    let moved: Vec<i64> = plan
        .events
        .iter()
        .filter(|event| event.kind == "plan.moved")
        .map(|event| event.seq)
        .collect();
    assert_eq!(moved.len(), 1);
    assert!(plan.absent.contains(&(
        moved[0],
        Absent::LeftOut {
            reason: ANOTHER_TASKS_MOVE
        }
    )));
    assert!(!body_text(&plan.payloads).contains("secret reason"));
    // Check's own bundle holds its move.
    let own = run_export(&reader, workspace, check)
        .expect("export")
        .expect("the run");
    let text = body_text(&own.plan.expect("a plan step").payloads);
    assert!(text.contains("secret reason"), "{text}");

    // An output a receipt names that the workspace no longer holds: no bundle.
    raw(&path)
        .execute("DELETE FROM artifacts WHERE id = 'a0'", [])
        .expect("gone");
    let error = run_export(&reader, workspace, read).expect_err("refused");
    assert!(
        format!("{error:?}").contains("which the workspace does not hold"),
        "{error:?}"
    );
}
