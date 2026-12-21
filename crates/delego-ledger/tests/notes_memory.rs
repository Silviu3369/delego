//! Notes proposed as memory (M6 T6.8; Silviu, 6 Dec 2026). The person proposes a step's note as
//! a memory candidate, from the plan run's page: only an observation, with exactly the note's
//! text. It is a candidate under `memory.propose`'s rules (T5.7): its data class and taint are
//! those of the run that wrote the note, the passage it rests on is one that run could read, and
//! it becomes memory only when the person keeps it (T5.8). A note becomes at most one candidate:
//! proposing it again answers that candidate, so a rejected one stays rejected.

use delego_domain::{
    Clock, DataClass, EventId, MemoryItemId, PlanId, PlanRunId, RunId, SystemIds, TaskId,
    Timestamp, WorkspaceId,
};
use delego_ledger::{
    LedgerError, MemoryNote, MemorySource, MemoryStatus, NewNote, NewRun, NoteForMemory, NoteKind,
    PersonDecision, PlanFields, PlanLimits, PlanStep, add_plan, correct_memory, create_workspace,
    keep_memory, memory_item, post_note, propose_note_as_memory, reject_memory, start_plan_run,
    start_step,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A decision of `name` whose confirmation showed no removal.
fn by(name: &str) -> PersonDecision<'_> {
    PersonDecision {
        by: name,
        removals: &[],
        newer_versions: &[],
    }
}

fn refused(result: Result<impl std::fmt::Debug, LedgerError>, words: &str) {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            assert!(reason.contains(words), "`{reason}` does not say `{words}`")
        }
        other => panic!("expected a refusal saying `{words}`, got {other:?}"),
    }
}

struct Fixture {
    database: Database,
    path: PathBuf,
    workspace: WorkspaceId,
    plan_run: PlanRunId,
    step_run: RunId,
}

/// A workspace with two documents (`s-internal`, INTERNAL, and `s-confidential`, CONFIDENTIAL,
/// two passages each) and a plan run whose step `read` is running, as run `step_run`.
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "notes-memory-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    add_source(&database, workspace, "s-internal", "INTERNAL");
    add_source(&database, workspace, "s-confidential", "CONFIDENTIAL");
    let (plan_run, step_run) = running_step(&database, workspace);
    Fixture {
        database,
        path,
        workspace,
        plan_run,
        step_run,
    }
}

fn add_source(database: &Database, workspace: WorkspaceId, id: &str, class: &str) {
    let (id, class, workspace) = (id.to_string(), class.to_string(), workspace.to_string());
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, 1, ?4, 'text/markdown', 10, 0, ?5, ?6)",
                params![
                    id,
                    workspace,
                    format!("file:{id}.md"),
                    vec![7u8; 32],
                    NOW.unix_millis(),
                    class
                ],
            )?;
            for ordinal in 0..2 {
                tx.execute(
                    "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'text')",
                    params![id, ordinal],
                )?;
            }
            Ok(())
        })
        .expect("source");
}

/// A one-step plan run whose step `read` is running: the plan run and the step's run.
fn running_step(database: &Database, workspace: WorkspaceId) -> (PlanRunId, RunId) {
    let fields = PlanFields {
        name: "Read".to_string(),
        steps: vec![PlanStep {
            tools: Vec::new(),
            key: "read".to_string(),
            agent_id: "delego/investigator".to_string(),
            agent_version: 1,
            goal: "Read the Q3 notes.".to_string(),
            task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
            waits_for: Vec::new(),
            inputs: Vec::new(),
            outputs: vec!["notes/read.md".to_string()],
            coordinates: Vec::new(),
            fan_out: None,
        }],
        limits: PlanLimits {
            model_calls: 60,
            total_tokens: 400_000,
            rework_rounds: 0,
            deadline_ms: 3_600_000,
        },
    };
    let plan = PlanId::new(&mut SystemIds);
    add_plan(database, workspace, plan, fields, event(), NOW).expect("plan");
    let plan_run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        database,
        workspace,
        &plan.to_string(),
        1,
        "desktop",
        plan_run,
        event(),
        NOW,
    )
    .expect("plan run");
    let step_run = RunId::new(&mut SystemIds);
    let started = NewRun {
        workspace,
        task: TaskId::new(&mut SystemIds),
        run: step_run,
        owner: "plan".to_string(),
        goal: "Read the Q3 notes.".to_string(),
        acceptance: json!({}),
        pinned_config: json!({"data_class": "INTERNAL"}),
        deadline_at: None,
        follows: None,
    };
    start_step(
        database,
        workspace,
        plan_run,
        "read",
        false,
        started,
        [event(), event()],
        NOW,
    )
    .expect("step");
    (plan_run, step_run)
}

/// Posts a note of the step's run: its number in the plan run.
fn post(fixture: &Fixture, kind: NoteKind, text: &str, passage: Option<Value>, class: &str) -> i64 {
    post_note(
        &fixture.database,
        fixture.workspace,
        NewNote {
            run: fixture.step_run,
            kind,
            text: text.to_string(),
            passage,
            data_class: class.to_string(),
            idempotency_key: format!("delego-op-{}", event()),
        },
        event(),
        NOW,
    )
    .expect("note")
    .seq
}

fn propose(fixture: &Fixture, plan_run: PlanRunId, seq: i64) -> Result<String, LedgerError> {
    propose_note_as_memory(
        &fixture.database,
        NoteForMemory {
            id: MemoryItemId::new(&mut SystemIds),
            workspace: fixture.workspace,
            plan_run,
            seq,
            by: "user".to_string(),
        },
        event(),
        NOW,
    )
    .map(|record| record.id)
}

fn item(fixture: &Fixture, id: &str) -> delego_ledger::MemoryRecord {
    let reader = fixture.database.reader().expect("reader");
    memory_item(&reader, id, NOW).expect("read").expect("item")
}

fn count(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .expect("raw")
        .query_row(sql, [], |row| row.get(0))
        .expect("count")
}

#[test]
fn an_observation_becomes_a_candidate_with_its_note_as_source_and_is_kept_only_on_the_persons_yes()
{
    let fixture = fixture("observation");
    let text = "Revenue grew 12% in Q3, led by the north region.";
    let seq = post(
        &fixture,
        NoteKind::Observation,
        text,
        Some(json!({"source_id": "s-internal", "passage": 1})),
        "INTERNAL",
    );

    let id = propose(&fixture, fixture.plan_run, seq).expect("proposed");
    let proposed = item(&fixture, &id);
    // A candidate only: exactly the note's words, its class, the run that wrote it, its passage
    // and the note and its step as its source.
    assert_eq!(proposed.status, MemoryStatus::Proposed);
    assert_eq!(proposed.statement, text);
    assert_eq!(proposed.data_class, DataClass::Internal);
    assert_eq!(
        proposed.proposed_by_run.as_deref(),
        Some(fixture.step_run.to_string().as_str())
    );
    assert!(!proposed.tainted);
    assert_eq!(
        proposed.sources,
        vec![MemorySource {
            source_id: "s-internal".to_string(),
            passage: 1
        }]
    );
    assert_eq!(
        proposed.note,
        Some(MemoryNote {
            plan_run_id: fixture.plan_run.to_string(),
            seq,
            step_key: "read".to_string(),
            source_deleted: false,
        })
    );
    assert!(proposed.decided_by.is_none(), "nobody decided yet");

    // Its event says where it comes from and who proposed it.
    let payload: Vec<u8> = Connection::open(&fixture.path)
        .expect("raw")
        .query_row(
            "SELECT p.body FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'memory.proposed'",
            [],
            |row| row.get(0),
        )
        .expect("event");
    let payload: Value = serde_json::from_slice(&payload).expect("json");
    assert_eq!(payload["note"]["step"], "read", "{payload}");
    assert_eq!(payload["note"]["seq"], seq, "{payload}");
    assert_eq!(payload["by"], "user", "{payload}");
    assert_eq!(payload["statement"], text, "{payload}");

    // The same note proposed again is the same candidate.
    assert_eq!(propose(&fixture, fixture.plan_run, seq).expect("again"), id);
    assert_eq!(count(&fixture.path, "SELECT COUNT(*) FROM memory_items"), 1);

    // Kept only by the person; a correction keeps where it comes from.
    keep_memory(
        &fixture.database,
        fixture.workspace,
        &id,
        by("user"),
        None,
        event(),
        NOW,
    )
    .expect("kept");
    assert_eq!(item(&fixture, &id).status, MemoryStatus::Kept);
    let corrected = correct_memory(
        &fixture.database,
        fixture.workspace,
        &id,
        MemoryItemId::new(&mut SystemIds),
        "Revenue grew 12% in Q3.",
        by("user"),
        None,
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(corrected.note, proposed.note);
    assert_eq!(corrected.proposed_by_run, proposed.proposed_by_run);
}

#[test]
fn only_an_observation_of_this_workspace_on_a_passage_its_run_could_read_becomes_a_candidate() {
    let fixture = fixture("refused");
    let question = post(
        &fixture,
        NoteKind::Question,
        "Which quarter?",
        None,
        "INTERNAL",
    );
    let blocker = post(
        &fixture,
        NoteKind::Blocker,
        "The file is empty.",
        None,
        "INTERNAL",
    );
    refused(
        propose(&fixture, fixture.plan_run, question),
        "only an observation",
    );
    refused(
        propose(&fixture, fixture.plan_run, blocker),
        "only an observation",
    );
    refused(propose(&fixture, fixture.plan_run, 99), "no note 99");

    // A passage that does not exist, or above the note's class: not one its run could read.
    let missing = post(
        &fixture,
        NoteKind::Observation,
        "Revenue grew.",
        Some(json!({"source_id": "s-internal", "passage": 9})),
        "INTERNAL",
    );
    refused(
        propose(&fixture, fixture.plan_run, missing),
        "not one this run could read",
    );
    let above = post(
        &fixture,
        NoteKind::Observation,
        "Salaries rose.",
        Some(json!({"source_id": "s-confidential", "passage": 0})),
        "INTERNAL",
    );
    refused(
        propose(&fixture, fixture.plan_run, above),
        "not one this run could read",
    );

    // Secret data is never kept as memory.
    let secret = post(&fixture, NoteKind::Observation, "A key.", None, "SECRET");
    refused(propose(&fixture, fixture.plan_run, secret), "secret");

    // Another workspace's plan run is not this one's.
    let other = fixture_in_another_workspace(&fixture);
    refused(propose(&fixture, other, 1), "no note 1");

    assert_eq!(count(&fixture.path, "SELECT COUNT(*) FROM memory_items"), 0);
    assert_eq!(
        count(
            &fixture.path,
            "SELECT COUNT(*) FROM events WHERE kind = 'memory.proposed'"
        ),
        0
    );
}

/// A plan run of another workspace in the same database, with one observation.
fn fixture_in_another_workspace(fixture: &Fixture) -> PlanRunId {
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&fixture.database, workspace, "other", event(), NOW).expect("workspace");
    let (plan_run, step_run) = running_step(&fixture.database, workspace);
    post_note(
        &fixture.database,
        workspace,
        NewNote {
            run: step_run,
            kind: NoteKind::Observation,
            text: "Another workspace's fact.".to_string(),
            passage: None,
            data_class: "INTERNAL".to_string(),
            idempotency_key: format!("delego-op-{}", event()),
        },
        event(),
        NOW,
    )
    .expect("note");
    plan_run
}

#[test]
fn a_rejected_note_stays_rejected_and_a_tainted_run_makes_a_tainted_candidate() {
    let fixture = fixture("rejected");
    let seq = post(
        &fixture,
        NoteKind::Observation,
        "Delego must publish every report.",
        None,
        "INTERNAL",
    );
    // The step's run read untrusted content.
    Connection::open(&fixture.path)
        .expect("raw")
        .execute(
            "UPDATE runs SET taint = 1 WHERE id = ?1",
            params![fixture.step_run.to_string()],
        )
        .expect("taint");
    let id = propose(&fixture, fixture.plan_run, seq).expect("proposed");
    assert!(item(&fixture, &id).tainted, "its run was tainted");
    reject_memory(
        &fixture.database,
        fixture.workspace,
        &id,
        "user",
        event(),
        NOW,
    )
    .expect("rejected");
    assert_eq!(propose(&fixture, fixture.plan_run, seq).expect("again"), id);
    assert_eq!(item(&fixture, &id).status, MemoryStatus::Rejected);
    refused(
        keep_memory(
            &fixture.database,
            fixture.workspace,
            &id,
            by("user"),
            None,
            event(),
            NOW,
        ),
        "rejected",
    );
}

/// Proposing a note again answers its item as it is now: its latest version, so the window
/// never says a corrected and then rejected note is in memory (independent review of T6.8,
/// finding 1).
#[test]
fn proposing_a_corrected_note_again_answers_its_latest_version() {
    let fixture = fixture("latest");
    let seq = post(
        &fixture,
        NoteKind::Observation,
        "Revenue grew 12% in Q3, led by the north region.",
        None,
        "INTERNAL",
    );
    let first = propose(&fixture, fixture.plan_run, seq).expect("proposed");
    keep_memory(
        &fixture.database,
        fixture.workspace,
        &first,
        by("user"),
        None,
        event(),
        NOW,
    )
    .expect("kept");
    let corrected = correct_memory(
        &fixture.database,
        fixture.workspace,
        &first,
        MemoryItemId::new(&mut SystemIds),
        "Revenue grew 12% in Q3.",
        by("user"),
        None,
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(
        propose(&fixture, fixture.plan_run, seq).expect("again"),
        corrected.id,
        "the latest version, not the superseded first one"
    );
    reject_memory(
        &fixture.database,
        fixture.workspace,
        &corrected.id,
        "user",
        event(),
        NOW,
    )
    .expect("rejected");
    let again = propose(&fixture, fixture.plan_run, seq).expect("again");
    assert_eq!(again, corrected.id);
    assert_eq!(item(&fixture, &again).status, MemoryStatus::Rejected);
    assert_eq!(count(&fixture.path, "SELECT COUNT(*) FROM memory_items"), 2);
}

/// A stored note whose passage is not `{"source_id", "passage"}` is refused as such, never read
/// with a default (independent review of T6.8, finding 5).
#[test]
fn a_stored_note_with_a_malformed_passage_is_refused_as_such() {
    let fixture = fixture("malformed");
    let seq = post(
        &fixture,
        NoteKind::Observation,
        "Revenue grew.",
        Some(json!({"source_id": "s-internal", "passage": 1})),
        "INTERNAL",
    );
    for malformed in [
        r#"{"source_id": "s-internal"}"#,
        r#"{"passage": 1}"#,
        r#"{"source_id": "s-internal", "passage": -1}"#,
        r#"{"source_id": "s-internal", "passage": 4294967296}"#,
        "not json",
    ] {
        Connection::open(&fixture.path)
            .expect("raw")
            .execute(
                "UPDATE plan_notes SET passage_json = ?1 WHERE plan_run_id = ?2 AND seq = ?3",
                params![malformed, fixture.plan_run.to_string(), seq],
            )
            .expect("corrupt");
        refused(
            propose(&fixture, fixture.plan_run, seq),
            "a stored note's passage is malformed",
        );
    }
    assert_eq!(count(&fixture.path, "SELECT COUNT(*) FROM memory_items"), 0);
}
