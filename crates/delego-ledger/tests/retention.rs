//! Retention in the ledger (M7 T7.9; Silviu, 7 and 9 Dec 2026): what a run's content is and
//! what is kept, the tombstones that keep its events verifiable, when a run or a plan run is
//! swept, and the rule the person sets.

use delego_domain::{
    ApprovalId, AttemptId, Clock, DataClass, EventId, GrantId, MemoryItemId, OperationId, PlanId,
    PlanRunId, RunId, RunStatus, SideEffectClass, SystemIds, TaskId, Timestamp, WaitingReason,
    WorkspaceId,
};
use delego_ledger::retention::{
    ContentDeleted, DEFAULT_RUN_CONTENT_DAYS, LAST_SWEEP, OPERATION_PAYLOAD, Sweep,
    content_deleted, cutoff, delete_plan_notes, delete_run_content, last_sweep, note_deleted,
    plan_runs_due, record_sweep, run_content_days, runs_due, set_run_content_days,
};
use delego_ledger::{
    AttemptResult, Fence, MemoryStatus, NewApproval, NewNote, NewOperation, NewRun, NoteForMemory,
    NoteKind, OperationKind, PersonDecision, PlanFields, PlanLimits, PlanStep, StreamId,
    ToolIdentity, activate, add_plan, begin_attempt, claim, create_workspace, decide_approval,
    end_attempt, finish, insert_grant, keep_memory, memory_item, post_note, propose,
    propose_note_as_memory, provide_input, receipt_of, record_decision, requeue, start_plan_run,
    start_step, stop_plan_run, verify_chain, wait,
};
use delego_policy::{ApprovalDecision, ApprovalReason, Basis, Decision, Grant, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params, params_from_iter};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const DAY: i64 = 86_400_000;

/// The tools the run pinned: a read (R1) and a write outside the computer (R3).
const PINS: &str = r#"{"tool_pins": [
    {"tool_id": "fake.read", "version": "1", "class": "R1", "egress": false},
    {"tool_id": "fake.write", "version": "1", "class": "R3", "egress": true}
]}"#;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn days_after(days: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + days * DAY)
}

struct Setup {
    database: Database,
    path: PathBuf,
    workspace: WorkspaceId,
    run: RunId,
    fence: Fence,
}

fn new_database(name: &str) -> (Database, PathBuf) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "retention-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    (Database::open(&path, &FixedClock).expect("open"), path)
}

/// A workspace with one ACTIVE run, leased by `worker-a`, that pinned [`PINS`].
fn setup(name: &str) -> Setup {
    let (database, path) = new_database(name);
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let (task, run) = (TaskId::new(&mut SystemIds), RunId::new(&mut SystemIds));
    let (w, t, r) = (workspace.to_string(), task.to_string(), run.to_string());
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
                 VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
                params![t, w],
            )?;
            tx.execute(
                "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, fence,
                                   lease_owner, lease_expires_at, created_at)
                 VALUES (?1, ?2, 'ACTIVE', 'ACTING', ?3, 0, 1, 'worker-a', ?4, 1)",
                params![r, t, PINS, NOW.unix_millis() + 30_000],
            )?;
            Ok(())
        })
        .expect("run");
    Setup {
        database,
        path,
        workspace,
        run,
        fence: Fence { run, value: 1 },
    }
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("raw")
}

fn count(path: &Path, sql: &str) -> i64 {
    raw(path).query_row(sql, [], |r| r.get(0)).expect("count")
}

fn allow(basis: Basis) -> Decision {
    Decision::Allow {
        basis,
        policy_version: POLICY_VERSION,
    }
}

fn tool(id: &str, class: SideEffectClass) -> Option<ToolIdentity> {
    Some(ToolIdentity {
        id: id.to_string(),
        version: "1".to_string(),
        class,
    })
}

/// Proposes an operation: a tool operation gets a digest of its own.
fn proposed(s: &Setup, step: &str, kind: OperationKind, tool: Option<ToolIdentity>) -> OperationId {
    let id = OperationId::new(&mut SystemIds);
    let digest = match kind {
        OperationKind::Model => None,
        OperationKind::Tool => Some(Sha256::digest(step.as_bytes()).into()),
    };
    propose(
        &s.database,
        s.fence,
        NewOperation {
            id,
            step_key: step.to_string(),
            kind,
            digest,
            tool,
        },
        event(),
        NOW,
    )
    .expect("propose");
    id
}

/// Dispatches `op` on `basis` and records its receipt.
fn succeed(s: &Setup, op: OperationId, basis: Basis, receipt: Value) {
    let attempt = begin_attempt(
        &s.database,
        s.fence,
        op,
        allow(basis),
        AttemptId::new(&mut SystemIds),
        event(),
        NOW,
    )
    .expect("dispatch");
    end_attempt(
        &s.database,
        s.fence,
        op,
        attempt.id.parse().expect("attempt id"),
        AttemptResult::Succeeded { receipt },
        event(),
        NOW,
    )
    .expect("receipt");
}

/// An operation approved by the person before it was dispatched; `subject` is what the approval
/// screen showed.
fn approved(
    s: &Setup,
    step: &str,
    tool: Option<ToolIdentity>,
    subject: Value,
    receipt: Value,
) -> OperationId {
    let op = proposed(s, step, OperationKind::Tool, tool);
    let approval = ApprovalId::new(&mut SystemIds);
    record_decision(
        &s.database,
        s.fence,
        op,
        Decision::RequireApproval {
            reason: ApprovalReason::SideEffect,
            policy_version: POLICY_VERSION,
        },
        Some(NewApproval {
            id: approval,
            expires_at: days_after(1),
            subject,
        }),
        event(),
        NOW,
    )
    .expect("await approval");
    decide_approval(
        &s.database,
        approval,
        ApprovalDecision::Approved,
        "silviu",
        event(),
        NOW,
    )
    .expect("approve");
    succeed(s, op, Basis::Approval(approval), receipt);
    op
}

/// A standing grant of the workspace for `tool_id`.
fn grant(s: &Setup, tool_id: &str) -> GrantId {
    let id = GrantId::new(&mut SystemIds);
    insert_grant(
        &s.database,
        Grant {
            id,
            workspace: s.workspace,
            tool_id: tool_id.to_string(),
            operation: "any".to_string(),
            connection: None,
            destination: None,
            param_bounds: Vec::new(),
            data_class: DataClass::Internal,
            expires_at: days_after(1),
            revoked_at: None,
        },
        event(),
        NOW,
    )
    .expect("grant");
    id
}

/// The operations of [`ended_run`].
struct Ops {
    model: OperationId,
    read: OperationId,
    write: OperationId,
    granted_write: OperationId,
    granted_read: OperationId,
}

/// Gives the run each kind of content, then ends it at `NOW`: a model's answer, a read's
/// result, an approved write's receipt (R3), a write allowed by a standing grant (R3), a read
/// allowed by one (R1), a wait for a retry, the agent's question and the person's answer.
fn ended_run(s: &mut Setup) -> Ops {
    let model = proposed(s, "m1", OperationKind::Model, None);
    succeed(
        s,
        model,
        Basis::ClassDefault,
        json!({"text": "the secret answer", "usage": {"input_tokens": 10, "output_tokens": 2},
               "opaque_sealed": "00"}),
    );
    let read = proposed(
        s,
        "t1",
        OperationKind::Tool,
        tool("fake.read", SideEffectClass::R1),
    );
    succeed(
        s,
        read,
        Basis::ClassDefault,
        json!({"text": "the document's text"}),
    );
    let write = approved(
        s,
        "t2",
        tool("fake.write", SideEffectClass::R3),
        json!({"tool": "fake.write", "class": "R3"}),
        json!({"commit": "c0ffee", "url": "https://example.test/c0ffee"}),
    );
    let granted = grant(s, "fake.write");
    let granted_write = proposed(
        s,
        "t3",
        OperationKind::Tool,
        tool("fake.write", SideEffectClass::R3),
    );
    succeed(
        s,
        granted_write,
        Basis::Grant(granted),
        json!({"commit": "beef"}),
    );
    let public = grant(s, "fake.read");
    let granted_read = proposed(
        s,
        "t4",
        OperationKind::Tool,
        tool("fake.read", SideEffectClass::R1),
    );
    succeed(
        s,
        granted_read,
        Basis::Grant(public),
        json!({"text": "a public page"}),
    );

    // A wait for a retry is no content; a question and its answer are.
    wait(
        &s.database,
        s.fence,
        WaitingReason::RetryDelay,
        json!({"error_class": "timeout", "retry_after_ms": 1000}),
        event(),
        NOW,
    )
    .expect("wait");
    requeue(&s.database, s.run, event(), NOW).expect("requeue");
    reclaim(s);
    wait(
        &s.database,
        s.fence,
        WaitingReason::UserInput,
        json!({"step_key": "ask", "question": "Which quarter, the secret one?"}),
        event(),
        NOW,
    )
    .expect("ask");
    provide_input(
        &s.database,
        s.run,
        "ask",
        "The secret third quarter",
        event(),
        NOW,
    )
    .expect("answer");
    reclaim(s);
    finish(
        &s.database,
        s.fence,
        RunStatus::Succeeded,
        json!({"checks": "passed", "effects": {"completed": [], "unknown": [], "cancelled": []}}),
        event(),
        NOW,
    )
    .expect("finish");
    Ops {
        model,
        read,
        write,
        granted_write,
        granted_read,
    }
}

/// The worker that still holds the lease takes the queued run up again.
fn reclaim(s: &mut Setup) {
    activate(&s.database, s.fence, event(), NOW).expect("activate");
}

fn receipt(s: &Setup, op: OperationId) -> Option<Value> {
    let reader = s.database.reader().expect("reader");
    receipt_of(&reader, op).expect("receipt")
}

fn due(s: &Setup, days: u32, at: Timestamp) -> Vec<RunId> {
    let reader = s.database.reader().expect("reader");
    runs_due(&reader, s.workspace, cutoff(days, at)).expect("due")
}

fn sweep_run(s: &Setup, days: u32, at: Timestamp) -> Option<u64> {
    delete_run_content(&s.database, s.workspace, s.run, days, cutoff(days, at), at).expect("delete")
}

#[test]
fn a_runs_content_goes_after_the_rule_and_its_record_stays() {
    let mut s = setup("content");
    let ops = ended_run(&mut s);
    let at = days_after(91);
    assert_eq!(due(&s, 90, at), vec![s.run]);

    // A model's answer, a read's result, a public read under a grant, the question and the answer.
    assert_eq!(sweep_run(&s, 90, at), Some(5));
    for gone in [ops.model, ops.read, ops.granted_read] {
        assert_eq!(receipt(&s, gone), None, "a receipt that is content stays");
    }
    assert_eq!(
        count(
            &s.path,
            "SELECT count(*) FROM payloads WHERE CAST(body AS TEXT) LIKE '%secret%'
                OR CAST(body AS TEXT) LIKE '%document''s text%' OR CAST(body AS TEXT) LIKE '%public page%'"
        ),
        0,
        "the content is gone from every payload"
    );
    // What Delego did outside the computer is kept (Silviu, 9 Dec 2026).
    assert_eq!(
        receipt(&s, ops.write),
        Some(json!({"commit": "c0ffee", "url": "https://example.test/c0ffee"}))
    );
    assert_eq!(
        receipt(&s, ops.granted_write),
        Some(json!({"commit": "beef"}))
    );

    // Every event stays, the summary, the approval and the retry's wait with their payloads.
    let run = s.run.to_string();
    for kind in [
        "run.succeeded",
        "operation.awaiting_approval",
        "operation.dispatching",
    ] {
        let kept: i64 = raw(&s.path)
            .query_row(
                "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
                 WHERE e.stream_id = ?1 AND e.kind = ?2",
                params![run, kind],
                |r| r.get(0),
            )
            .expect("count");
        assert!(kept >= 1, "{kind} lost its payload");
    }
    let retry: i64 = raw(&s.path)
        .query_row(
            "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'run.waiting'
               AND json_extract(CAST(p.body AS TEXT), '$.reason') = 'RETRY_DELAY'",
            params![run],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(retry, 1, "a wait for a retry is no content");

    // Each tombstone has the hash its event carries, so the chain still verifies.
    assert_eq!(
        count(
            &s.path,
            "SELECT count(*) FROM payload_tombstones t JOIN events e ON e.payload_ref = t.id
             WHERE t.sha256 = e.payload_hash AND t.rule_days = 90"
        ),
        5
    );
    let reader = s.database.reader().expect("reader");
    let chain = verify_chain(&reader, &StreamId::Run(s.run)).expect("verify");
    assert_eq!(chain.broken, None);
    // A model's usage counts are kept; a read's result keeps nothing.
    let kept = |operation: OperationId| -> Option<Value> {
        let text: Option<String> = raw(&s.path)
            .query_row(
                "SELECT t.kept_json FROM operations o
                 JOIN payload_tombstones t ON t.id = o.receipt_ref WHERE o.id = ?1",
                params![operation.to_string()],
                |r| r.get(0),
            )
            .expect("tombstone");
        text.map(|text| serde_json::from_str(&text).expect("kept"))
    };
    assert_eq!(
        kept(ops.model),
        Some(json!({"usage": {"input_tokens": 10, "output_tokens": 2}}))
    );
    assert_eq!(kept(ops.read), None);
    assert_eq!(
        content_deleted(&reader, &StreamId::Run(s.run)).expect("deleted"),
        Some(ContentDeleted {
            rule_days: 90,
            payloads: 5,
            notes: 0,
            deleted_at: at,
        })
    );

    // Swept once: never again.
    assert_eq!(due(&s, 90, days_after(400)), Vec::<RunId>::new());
    assert_eq!(sweep_run(&s, 30, days_after(400)), None);
}

#[test]
fn a_run_that_ended_less_than_the_rule_ago_keeps_everything() {
    let mut s = setup("recent");
    ended_run(&mut s);
    let payloads = count(&s.path, "SELECT count(*) FROM payloads");
    let at = Timestamp::from_unix_millis(NOW.unix_millis() + 90 * DAY - 1);
    assert_eq!(due(&s, 90, at), Vec::<RunId>::new());
    assert_eq!(sweep_run(&s, 90, at), None);
    assert_eq!(due(&s, 90, days_after(89)), Vec::<RunId>::new());
    assert_eq!(count(&s.path, "SELECT count(*) FROM payloads"), payloads);
    assert_eq!(count(&s.path, "SELECT count(*) FROM payload_tombstones"), 0);
    // Exactly the rule's days after it ended, it goes.
    assert_eq!(due(&s, 90, days_after(90)), vec![s.run]);
    // A shorter rule takes it sooner.
    assert_eq!(due(&s, 30, days_after(31)), vec![s.run]);
}

#[test]
fn a_run_that_has_not_ended_is_never_swept() {
    let s = setup("going");
    let model = proposed(&s, "m1", OperationKind::Model, None);
    succeed(&s, model, Basis::ClassDefault, json!({"text": "half way"}));
    let at = days_after(400);
    assert_eq!(due(&s, 30, at), Vec::<RunId>::new());
    assert_eq!(sweep_run(&s, 30, at), None);
    // Waiting for the person, still not.
    wait(
        &s.database,
        s.fence,
        WaitingReason::UserInput,
        json!({"step_key": "ask", "question": "Which?"}),
        event(),
        NOW,
    )
    .expect("ask");
    assert_eq!(due(&s, 30, at), Vec::<RunId>::new());
    assert_eq!(sweep_run(&s, 30, at), None);
    assert_eq!(count(&s.path, "SELECT count(*) FROM payload_tombstones"), 0);
}

#[test]
fn an_operation_proposed_before_tools_were_recorded_is_told_by_what_authorised_it() {
    let mut s = setup("older");
    // No tool identity with the proposal: an approval's subject or a grant's tool tells.
    let write = approved(
        &s,
        "w",
        None,
        json!({"tool": "fake.write", "class": "R3"}),
        json!({"commit": "old"}),
    );
    let read_grant = grant(&s, "fake.read");
    let read = proposed(&s, "r", OperationKind::Tool, None);
    succeed(
        &s,
        read,
        Basis::Grant(read_grant),
        json!({"text": "a page"}),
    );
    let write_grant = grant(&s, "fake.write");
    let granted = proposed(&s, "g", OperationKind::Tool, None);
    succeed(
        &s,
        granted,
        Basis::Grant(write_grant),
        json!({"commit": "granted"}),
    );
    let plain = proposed(&s, "p", OperationKind::Tool, None);
    succeed(&s, plain, Basis::ClassDefault, json!({"text": "plain"}));
    reclaim_and_finish(&mut s);

    assert_eq!(sweep_run(&s, 90, days_after(91)), Some(2));
    assert_eq!(receipt(&s, write), Some(json!({"commit": "old"})));
    assert_eq!(receipt(&s, granted), Some(json!({"commit": "granted"})));
    assert_eq!(receipt(&s, read), None);
    assert_eq!(receipt(&s, plain), None);
}

/// A deleted payload's words do not stay in the database file's free space (M7 T7.9 review,
/// finding 1): SQLite overwrites what it deletes only with `secure_delete`.
#[test]
fn a_deleted_payloads_words_are_gone_from_the_database_file() {
    let mut s = setup("gone-from-the-file");
    ended_run(&mut s);
    assert_eq!(sweep_run(&s, 90, days_after(91)), Some(5));
    let path = s.path.clone();
    // Every connection closed: the write-ahead log is moved into the file.
    drop(s);
    let mut bytes = std::fs::read(&path).expect("the database file");
    if let Ok(log) = std::fs::read(path.with_extension("db-wal")) {
        bytes.extend(log);
    }
    let holds = |words: &str| bytes.windows(words.len()).any(|w| w == words.as_bytes());
    // The receipt of an action outside the computer is kept: the search finds what stays.
    assert!(holds("c0ffee"), "the kept receipt is in the file");
    for words in [
        "the secret answer",
        "the document's text",
        "a public page",
        "Which quarter, the secret one?",
        "The secret third quarter",
    ] {
        assert!(!holds(words), "`{words}` is still in the database file");
    }
}

/// The rule is read again inside each deletion (M7 T7.9 review, finding 3): a sweep that began
/// under 90 days deletes nothing once the person chose another rule; a shorter one deletes at
/// the next sweep.
#[test]
fn a_rule_changed_during_a_sweep_stops_its_deletions() {
    let mut s = setup("rule-changed");
    ended_run(&mut s);
    let at = days_after(91);
    assert_eq!(due(&s, 90, at), vec![s.run]);
    for later in [None, Some(365), Some(30)] {
        set_run_content_days(&s.database, s.workspace, later, event(), NOW).expect("set");
        assert_eq!(sweep_run(&s, 90, at), None, "the rule is now {later:?}");
    }
    assert_eq!(count(&s.path, "SELECT count(*) FROM payload_tombstones"), 0);
    set_run_content_days(&s.database, s.workspace, Some(90), event(), NOW).expect("set");
    assert_eq!(sweep_run(&s, 90, at), Some(5));
}

/// A run with nothing to delete is swept once and never said to have lost content (M7 T7.9
/// review, finding 6): its page and its check by code stay as they were.
#[test]
fn a_run_with_nothing_to_delete_is_not_said_to_have_lost_any() {
    let mut s = setup("nothing");
    reclaim_and_finish(&mut s);
    let at = days_after(91);
    assert_eq!(due(&s, 90, at), vec![s.run]);
    assert_eq!(sweep_run(&s, 90, at), Some(0));
    assert_eq!(due(&s, 90, at), Vec::<RunId>::new(), "swept once");
    let reader = s.database.reader().expect("reader");
    assert_eq!(
        content_deleted(&reader, &StreamId::Run(s.run)).expect("deleted"),
        None
    );
}

/// M7 T7.10 (Silviu, 10 Dec 2026): the receipt of an output's write holds no content, only what
/// the output itself keeps, and it is what ties the output in a run bundle to the run's chain. It
/// stays when the run's content goes, as long as the operation was the write tool's and its
/// receipt names an output of the workspace exactly as the output's row records it. A receipt of
/// the same shape from another tool, naming no such output, or naming it with another SHA-256,
/// path, version or media type, and an output read back with its text, are content like any
/// other (second independent review, finding 1).
#[test]
fn an_outputs_write_receipt_stays_when_the_runs_content_goes() {
    let mut s = setup("outputs");
    let artifact = "0190a000-0000-7000-8000-0000000000a1";
    let (w, r) = (s.workspace.to_string(), s.run.to_string());
    s.database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO artifacts (id, workspace_id, run_id, version, sha256, media_type,
                                        taint, path_id, created_at)
                 VALUES (?1, ?2, ?3, 1, ?4, 'application/json', 0, 'reports/q3.json', 1)",
                params![artifact, w, r, vec![0xab_u8; 32]],
            )?;
            Ok(())
        })
        .expect("artifact");
    let written = |sha256: String, id: &str| {
        json!({"artifact_id": id, "path": "reports/q3.json", "version": 1,
               "media_type": "application/json", "sha256": sha256, "bytes": 44})
    };
    let write_tool = || tool("artifact.write", SideEffectClass::R2);
    let read_tool = || tool("fake.read", SideEffectClass::R1);
    let write = proposed(&s, "w1", OperationKind::Tool, write_tool());
    succeed(
        &s,
        write,
        Basis::ClassDefault,
        written("ab".repeat(32), artifact),
    );
    let other_hash = proposed(&s, "w2", OperationKind::Tool, write_tool());
    succeed(
        &s,
        other_hash,
        Basis::ClassDefault,
        written("cd".repeat(32), artifact),
    );
    let no_output = proposed(&s, "w3", OperationKind::Tool, write_tool());
    succeed(
        &s,
        no_output,
        Basis::ClassDefault,
        written("ab".repeat(32), "0190a000-0000-7000-8000-0000000000ff"),
    );
    let mut renamed = written("ab".repeat(32), artifact);
    renamed["path"] = json!("reports/q4.json");
    let other_path = proposed(&s, "w4", OperationKind::Tool, write_tool());
    succeed(&s, other_path, Basis::ClassDefault, renamed);
    let mut later = written("ab".repeat(32), artifact);
    later["version"] = json!(2);
    let other_version = proposed(&s, "w5", OperationKind::Tool, write_tool());
    succeed(&s, other_version, Basis::ClassDefault, later);
    let mut html = written("ab".repeat(32), artifact);
    html["media_type"] = json!("text/html");
    let other_type = proposed(&s, "w6", OperationKind::Tool, write_tool());
    succeed(&s, other_type, Basis::ClassDefault, html);
    // Another tool's answer in the very shape of the write's receipt.
    let look_alike = proposed(&s, "r0", OperationKind::Tool, read_tool());
    succeed(
        &s,
        look_alike,
        Basis::ClassDefault,
        written("ab".repeat(32), artifact),
    );
    let read_back = proposed(&s, "r1", OperationKind::Tool, read_tool());
    let mut with_text = written("ab".repeat(32), artifact);
    with_text["text"] = json!("Revenue grew 12% in the secret quarter.");
    succeed(&s, read_back, Basis::ClassDefault, with_text);
    reclaim_and_finish(&mut s);

    let at = days_after(91);
    assert_eq!(sweep_run(&s, 90, at), Some(7));
    assert_eq!(
        receipt(&s, write),
        Some(written("ab".repeat(32), artifact)),
        "the output's write receipt stays"
    );
    for gone in [
        other_hash,
        no_output,
        other_path,
        other_version,
        other_type,
        look_alike,
        read_back,
    ] {
        assert_eq!(receipt(&s, gone), None);
    }
    let reader = s.database.reader().expect("reader");
    assert_eq!(
        verify_chain(&reader, &StreamId::Run(s.run))
            .expect("verify")
            .broken,
        None
    );
}

/// The sweep's lookups read one stream by its index, never the whole events table (M7 T7.9
/// review, findings 4 and 8): a deletion's transaction stays short, and the scheduler's look at
/// the last sweep stays cheap, however long Delego has run.
#[test]
fn the_sweeps_lookups_read_one_stream_by_its_index() {
    let s = setup("query-plans");
    let connection = raw(&s.path);
    for sql in [OPERATION_PAYLOAD, LAST_SWEEP] {
        let mut statement = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("prepare");
        let values: Vec<String> = (0..statement.parameter_count())
            .map(|_| "x".to_string())
            .collect();
        let steps: Vec<String> = statement
            .query_map(params_from_iter(values.iter()), |r| r.get(3))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert!(
            steps
                .iter()
                .any(|step| step.contains("USING INDEX events_by_stream")),
            "{sql}: {steps:?}"
        );
        assert!(
            !steps
                .iter()
                .any(|step| step.starts_with("SCAN e") || step.contains("TEMP B-TREE")),
            "{sql}: {steps:?}"
        );
    }
}

fn reclaim_and_finish(s: &mut Setup) {
    finish(
        &s.database,
        s.fence,
        RunStatus::Succeeded,
        json!({"checks": "passed"}),
        event(),
        NOW,
    )
    .expect("finish");
}

#[test]
fn the_rule_is_90_days_until_the_person_chooses_another_and_only_a_choice() {
    let s = setup("rule");
    let reader = || s.database.reader().expect("reader");
    assert_eq!(
        run_content_days(&reader(), s.workspace).expect("rule"),
        Some(DEFAULT_RUN_CONTENT_DAYS)
    );
    for days in [Some(30), None, Some(365), Some(90)] {
        set_run_content_days(&s.database, s.workspace, days, event(), NOW).expect("set");
        assert_eq!(
            run_content_days(&reader(), s.workspace).expect("rule"),
            days
        );
    }
    for refused in [Some(0), Some(45), Some(91)] {
        assert!(set_run_content_days(&s.database, s.workspace, refused, event(), NOW).is_err());
        assert_eq!(
            run_content_days(&reader(), s.workspace).expect("rule"),
            Some(90)
        );
    }
    // Each change is an event of the workspace, with what was chosen.
    let chosen: Vec<String> = raw(&s.path)
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'retention.set' ORDER BY e.gseq",
        )
        .expect("prepare")
        .query_map([], |r| r.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows");
    assert_eq!(
        chosen,
        [
            r#"{"run_content_days":30}"#,
            r#"{"run_content_days":null}"#,
            r#"{"run_content_days":365}"#,
            r#"{"run_content_days":90}"#
        ]
    );
}

#[test]
fn a_sweep_is_recorded_with_its_rule_and_counts() {
    let s = setup("sweeps");
    let reader = || s.database.reader().expect("reader");
    assert_eq!(last_sweep(&reader(), s.workspace).expect("last"), None);
    let first = Sweep {
        run_content_days: Some(90),
        runs: 2,
        payloads: 7,
        plan_runs: 1,
        notes: 3,
        logs: 4,
        failed: 1,
    };
    record_sweep(&s.database, s.workspace, &first, event(), NOW).expect("record");
    assert_eq!(
        last_sweep(&reader(), s.workspace).expect("last"),
        Some((NOW, first))
    );
    let never = Sweep {
        run_content_days: None,
        logs: 1,
        ..Sweep::default()
    };
    record_sweep(&s.database, s.workspace, &never, event(), days_after(1)).expect("record");
    assert_eq!(
        last_sweep(&reader(), s.workspace).expect("last"),
        Some((days_after(1), never))
    );
}

// ---- A plan run's notes ---------------------------------------------------------------------

/// A workspace with a one-step plan run whose step `read` has its run: the plan run and that run.
fn plan_fixture(name: &str) -> (Database, PathBuf, WorkspaceId, PlanRunId, RunId) {
    let (database, path) = new_database(name);
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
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
    let step_run = RunId::new(&mut SystemIds);
    start_step(
        &database,
        workspace,
        plan_run,
        "read",
        false,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run: step_run,
            owner: "plan".to_string(),
            goal: "Read the Q3 notes.".to_string(),
            acceptance: json!({}),
            pinned_config: json!({"data_class": "INTERNAL"}),
            deadline_at: None,
            follows: None,
        },
        [event(), event()],
        NOW,
    )
    .expect("step");
    (database, path, workspace, plan_run, step_run)
}

#[test]
fn a_plan_runs_notes_and_its_steps_content_go_only_once_it_ended() {
    let (database, path, workspace, plan_run, step_run) = plan_fixture("notes");
    let lease = claim(&database, step_run, "worker-a", NOW, 30_000, event())
        .expect("claim")
        .expect("claimed");
    activate(&database, lease.fence(), event(), NOW).expect("activate");
    let note = post_note(
        &database,
        workspace,
        NewNote {
            run: step_run,
            kind: NoteKind::Observation,
            text: "Revenue grew 12%, a secret".to_string(),
            passage: None,
            data_class: "INTERNAL".to_string(),
            idempotency_key: format!("delego-op-{}", event()),
        },
        event(),
        NOW,
    )
    .expect("note");
    let other = post_note(
        &database,
        workspace,
        NewNote {
            run: step_run,
            kind: NoteKind::Observation,
            text: "Costs fell 3%, also a secret".to_string(),
            passage: None,
            data_class: "INTERNAL".to_string(),
            idempotency_key: format!("delego-op-{}", event()),
        },
        event(),
        NOW,
    )
    .expect("note");
    // A later step's run is given the notes in its pinned configuration (M6 T6.3).
    let pins = json!({"data_class": "INTERNAL", "plan": {"notes": [
        {"seq": note.seq, "step": "read", "kind": "observation",
         "text": "Revenue grew 12%, a secret", "passage": {"source": "q3", "passage": 2},
         "data_class": "INTERNAL"},
        {"seq": other.seq, "step": "read", "kind": "observation",
         "text": "Costs fell 3%, also a secret", "data_class": "INTERNAL"}
    ]}});
    raw(&path)
        .execute(
            "UPDATE runs SET pinned_config_json = ?1 WHERE id = ?2",
            params![pins.to_string(), step_run.to_string()],
        )
        .expect("pins");
    finish(
        &database,
        lease.fence(),
        RunStatus::Succeeded,
        json!({"checks": "passed"}),
        event(),
        NOW,
    )
    .expect("finish");
    // The person keeps the note as memory.
    let kept = propose_note_as_memory(
        &database,
        NoteForMemory {
            id: MemoryItemId::new(&mut SystemIds),
            workspace,
            plan_run,
            seq: note.seq,
            by: "user".to_string(),
        },
        event(),
        NOW,
    )
    .expect("propose");
    let user = PersonDecision {
        by: "user",
        removals: &[],
        newer_versions: &[],
    };
    keep_memory(&database, workspace, &kept.id, user, None, event(), NOW).expect("keep");
    let reader = || database.reader().expect("reader");
    let memory = |at| {
        memory_item(&reader(), &kept.id, at)
            .expect("memory")
            .expect("item")
    };
    assert!(!memory(NOW).note.expect("from a note").source_deleted);
    let at = days_after(91);

    // The plan run still goes: neither its notes nor its step's run are due.
    assert_eq!(
        runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        Vec::<RunId>::new()
    );
    assert_eq!(
        plan_runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        Vec::<PlanRunId>::new()
    );
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("delete"),
        None
    );

    stop_plan_run(
        &database,
        workspace,
        plan_run,
        "silviu",
        "done",
        event(),
        NOW,
    )
    .expect("stop");
    assert_eq!(
        runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        vec![step_run]
    );
    assert_eq!(
        plan_runs_due(&reader(), workspace, cutoff(90, days_after(89))).expect("due"),
        Vec::<PlanRunId>::new(),
        "ended less than the rule ago"
    );
    assert_eq!(
        plan_runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        vec![plan_run]
    );
    // The rule is read again inside the deletion (review, finding 3).
    set_run_content_days(&database, workspace, None, event(), NOW).expect("never");
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("delete"),
        None
    );
    set_run_content_days(&database, workspace, Some(90), event(), NOW).expect("90 days");
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("delete"),
        Some(2)
    );

    // The notes' copies in its steps' runs keep their place and lose their words (review,
    // finding 2).
    assert_eq!(
        count(
            &path,
            "SELECT count(*) FROM runs WHERE instr(pinned_config_json, 'secret') > 0"
        ),
        0
    );
    let pinned: Value = raw(&path)
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            params![step_run.to_string()],
            |r| r.get::<_, String>(0),
        )
        .map(|text| serde_json::from_str(&text).expect("json"))
        .expect("pinned");
    assert_eq!(
        pinned,
        json!({"data_class": "INTERNAL", "plan": {"notes": [
            {"seq": note.seq, "step": "read", "kind": "observation", "data_class": "INTERNAL"},
            {"seq": other.seq, "step": "read", "kind": "observation", "data_class": "INTERNAL"}
        ]}})
    );

    // The note's row is gone; its tombstone keeps its place and the hash of its text.
    assert_eq!(count(&path, "SELECT count(*) FROM plan_notes"), 0);
    assert_eq!(count(&path, "SELECT count(*) FROM note_tombstones"), 2);
    let hash: Vec<u8> = raw(&path)
        .query_row(
            "SELECT sha256 FROM note_tombstones WHERE plan_run_id = ?1 AND seq = ?2
               AND step_key = 'read' AND kind = 'OBSERVATION' AND rule_days = 90",
            params![plan_run.to_string(), note.seq],
            |r| r.get(0),
        )
        .expect("tombstone");
    let expected: [u8; 32] = Sha256::digest("Revenue grew 12%, a secret".as_bytes()).into();
    assert_eq!(hash, expected.to_vec());
    assert!(note_deleted(&reader(), workspace, &plan_run.to_string(), note.seq).expect("deleted"));
    // The note's event keeps no text either; the memory the person kept has its own copy.
    let posted: i64 = raw(&path)
        .query_row(
            "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND CAST(p.body AS TEXT) LIKE '%a secret%'",
            params![plan_run.to_string()],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(posted, 0, "the note's event payload is gone too");
    let chain = verify_chain(&reader(), &StreamId::Plan(plan_run)).expect("verify");
    assert_eq!(chain.broken, None);
    assert_eq!(
        content_deleted(&reader(), &StreamId::Plan(plan_run)).expect("deleted"),
        Some(ContentDeleted {
            rule_days: 90,
            payloads: 2,
            notes: 2,
            deleted_at: at,
        })
    );
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("again"),
        None,
        "swept once"
    );

    // Memory the person kept stays, with its words, and says its source was deleted.
    let memory = memory(at);
    assert_eq!(memory.status, MemoryStatus::Kept);
    assert_eq!(memory.statement, "Revenue grew 12%, a secret");
    assert!(memory.note.expect("from a note").source_deleted);

    // Proposed again, a deleted note answers the fact made from it; one never proposed says it
    // was deleted (review, finding 6).
    let propose = |seq| {
        propose_note_as_memory(
            &database,
            NoteForMemory {
                id: MemoryItemId::new(&mut SystemIds),
                workspace,
                plan_run,
                seq,
                by: "user".to_string(),
            },
            event(),
            at,
        )
    };
    assert_eq!(propose(note.seq).expect("answered").id, kept.id);
    let refused = propose(other.seq).expect_err("deleted");
    assert!(
        refused.to_string().contains(&format!(
            "note {} of plan run `{plan_run}` was deleted under retention",
            other.seq
        )),
        "{refused}"
    );
}

/// A plan run stopped while its step's run still runs (Core cancels that run after) keeps its
/// notes until the run ended (M7 T7.9 review, finding 2): a run that may still read them is
/// never changed under it.
#[test]
fn a_plan_run_stopped_while_a_step_still_runs_keeps_its_notes_until_that_run_ends() {
    let (database, _path, workspace, plan_run, step_run) = plan_fixture("still-running");
    let lease = claim(&database, step_run, "worker-a", NOW, 30_000, event())
        .expect("claim")
        .expect("claimed");
    activate(&database, lease.fence(), event(), NOW).expect("activate");
    post_note(
        &database,
        workspace,
        NewNote {
            run: step_run,
            kind: NoteKind::Observation,
            text: "Still read".to_string(),
            passage: None,
            data_class: "INTERNAL".to_string(),
            idempotency_key: format!("delego-op-{}", event()),
        },
        event(),
        NOW,
    )
    .expect("note");
    let to_cancel = stop_plan_run(
        &database,
        workspace,
        plan_run,
        "silviu",
        "done",
        event(),
        NOW,
    )
    .expect("stop");
    assert_eq!(to_cancel, vec![step_run.to_string()]);
    let at = days_after(91);
    let reader = || database.reader().expect("reader");
    assert_eq!(
        plan_runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        Vec::<PlanRunId>::new()
    );
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("delete"),
        None
    );
    finish(
        &database,
        lease.fence(),
        RunStatus::Succeeded,
        json!({"checks": "passed"}),
        event(),
        NOW,
    )
    .expect("finish");
    assert_eq!(
        plan_runs_due(&reader(), workspace, cutoff(90, at)).expect("due"),
        vec![plan_run]
    );
    assert_eq!(
        delete_plan_notes(&database, workspace, plan_run, 90, cutoff(90, at), at).expect("delete"),
        Some(1)
    );
}
