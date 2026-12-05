//! Plans proposed by an agent (M6 T6.7; ADR-034 §1, §8; Silviu, 5 Dec 2026). A planning agent's
//! run proposes a plan from the person's goal before it reads any untrusted data: the ledger
//! saves its proposal as a draft only from a run of the workspace that succeeded and could read
//! nothing (its only tool writes the proposal; no memory, no hand-over, no plan step), once per
//! run, and the version records who proposed it. A version the person writes is theirs.

use delego_domain::{
    Clock, EventId, PlanId, PlanRunId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    LedgerError, Move, NewMove, NewRun, PlanFields, PlanLimits, PlanOrigin, PlanRunStatus,
    PlanStep, StepClose, StepOutput, StepTool, add_plan, add_proposed_plan, close_step, create_run,
    pending_proposals, plan_proposals, plan_run, plan_versions, record_move, refuse_proposal,
    save_proposal, start_plan_run, start_step,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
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

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "proposals-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    (database, path, workspace)
}

fn fields() -> PlanFields {
    PlanFields {
        name: "Read, then check".to_string(),
        steps: vec![PlanStep {
            key: "read".to_string(),
            agent_id: "delego/investigator".to_string(),
            agent_version: 1,
            goal: "How did revenue develop?".to_string(),
            task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
            waits_for: Vec::new(),
            inputs: Vec::new(),
            outputs: vec!["reports/read.json".to_string()],
            coordinates: Vec::new(),
            tools: vec![StepTool {
                tool_id: "artifact.write".to_string(),
                version: "1".to_string(),
                class: "R2".to_string(),
                egress: false,
                connection: None,
                destination: None,
            }],
            fan_out: None,
        }],
        limits: PlanLimits {
            model_calls: 20,
            total_tokens: 200_000,
            rework_rounds: 1,
            deadline_ms: 3_600_000,
        },
    }
}

/// A planning run's configuration as Core pins it: its only tool writes the proposal.
fn planning() -> Value {
    json!({
        "data_class": "INTERNAL",
        "tools": ["artifact.write"],
        "skill": {"id": "delego/plan-proposal"},
        "agent": {"id": "delego/planner", "version": 1}
    })
}

/// A run of its own task with `pinned`, ended as `status`.
fn run_with(
    database: &Database,
    path: &Path,
    workspace: WorkspaceId,
    pinned: Value,
    status: &str,
) -> RunId {
    let run = RunId::new(&mut SystemIds);
    create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run,
            owner: "desktop".to_string(),
            goal: "Compare the offers and check the comparison.".to_string(),
            acceptance: json!({}),
            pinned_config: pinned,
            deadline_at: None,
            follows: None,
        },
        event(),
        NOW,
    )
    .expect("run");
    Connection::open(path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = ?2 WHERE id = ?1",
            [run.to_string(), status.to_string()],
        )
        .expect("status");
    run
}

fn refused(result: Result<impl std::fmt::Debug, LedgerError>, words: &str) {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            assert!(reason.contains(words), "`{reason}` does not say `{words}`")
        }
        other => panic!("expected a refusal saying `{words}`, got {other:?}"),
    }
}

fn count(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .expect("raw")
        .query_row(sql, [], |row| row.get(0))
        .expect("count")
}

#[test]
fn a_planning_runs_proposal_is_saved_once_as_a_draft_with_who_proposed_it() {
    let (database, path, workspace) = workspace("saved");
    let run = run_with(&database, &path, workspace, planning(), "SUCCEEDED");
    let id = PlanId::new(&mut SystemIds);
    let record =
        add_proposed_plan(&database, workspace, id, fields(), run, event(), NOW).expect("saved");
    assert_eq!(record.version, 1);
    assert_eq!(
        record.origin,
        PlanOrigin::Planner {
            run_id: run.to_string()
        }
    );
    let versions = plan_versions(
        &database.reader().expect("reader"),
        workspace,
        &id.to_string(),
    )
    .expect("versions");
    assert_eq!(versions[0].origin, record.origin, "as stored");
    assert_eq!(
        count(&path, "SELECT COUNT(*) FROM plan_runs"),
        0,
        "nothing runs"
    );
    let added: String = Connection::open(&path)
        .expect("raw")
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'plan.added'",
            [],
            |row| row.get(0),
        )
        .expect("event");
    assert!(
        added.contains(&run.to_string()),
        "the event names the run: {added}"
    );

    // Once per run.
    refused(
        add_proposed_plan(
            &database,
            workspace,
            PlanId::new(&mut SystemIds),
            fields(),
            run,
            event(),
            NOW,
        ),
        "already saved",
    );
    // A plan the person writes is theirs.
    let theirs = add_plan(
        &database,
        workspace,
        PlanId::new(&mut SystemIds),
        fields(),
        event(),
        NOW,
    )
    .expect("written");
    assert_eq!(theirs.origin, PlanOrigin::Person);
}

#[test]
fn a_proposal_is_refused_from_a_run_that_could_read_or_has_not_succeeded() {
    let (database, path, workspace) = workspace("refused");
    let propose = |run: RunId| {
        add_proposed_plan(
            &database,
            workspace,
            PlanId::new(&mut SystemIds),
            fields(),
            run,
            event(),
            NOW,
        )
    };
    let with = |change: &dyn Fn(&mut Value), status: &str| {
        let mut pinned = planning();
        change(&mut pinned);
        run_with(&database, &path, workspace, pinned, status)
    };
    refused(
        propose(with(
            &|p| p["tools"] = json!(["workspace.search", "artifact.write"]),
            "SUCCEEDED",
        )),
        "could read",
    );
    refused(
        propose(with(&|p| p["memory"] = json!([{"id": "m1"}]), "SUCCEEDED")),
        "could read",
    );
    refused(
        propose(with(
            &|p| p["handover"] = json!({"artifact_id": "a1"}),
            "SUCCEEDED",
        )),
        "could read",
    );
    refused(
        propose(with(
            &|p| p["plan"] = json!({"plan_run_id": "x", "step": "read"}),
            "SUCCEEDED",
        )),
        "could read",
    );
    refused(propose(with(&|_| {}, "ACTIVE")), "has not succeeded");
    refused(propose(with(&|_| {}, "FAILED")), "has not succeeded");
    refused(propose(RunId::new(&mut SystemIds)), "no run");

    // Another workspace's run proposes nothing here.
    let other = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, other, "other", event(), NOW).expect("workspace");
    let theirs = run_with(&database, &path, other, planning(), "SUCCEEDED");
    refused(propose(theirs), "no run");

    // A plan step's run is not a planning run, whatever it pinned.
    let id = PlanId::new(&mut SystemIds);
    add_plan(&database, workspace, id, fields(), event(), NOW).expect("plan");
    let plan_run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        &database,
        workspace,
        &id.to_string(),
        1,
        "desktop",
        plan_run,
        event(),
        NOW,
    )
    .expect("run");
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
            goal: "How did revenue develop?".to_string(),
            acceptance: json!({}),
            pinned_config: planning(),
            deadline_at: None,
            follows: None,
        },
        [event(), event()],
        NOW,
    )
    .expect("step");
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'SUCCEEDED' WHERE id = ?1",
            [step_run.to_string()],
        )
        .expect("status");
    refused(propose(step_run), "a plan step");
    assert_eq!(
        count(&path, "SELECT COUNT(*) FROM plans"),
        1,
        "only the person's"
    );
}

// ---- A coordinator's proposed change (M6 T6.7; Silviu, 5 Dec 2026: a new version) ----

/// `read`, then `check`, which coordinates it.
fn coordinated() -> PlanFields {
    let mut fields = fields();
    let mut check = fields.steps[0].clone();
    check.key = "check".to_string();
    check.agent_id = "delego/coordinator".to_string();
    check.outputs = Vec::new();
    check.waits_for = vec!["read".to_string()];
    check.coordinates = vec!["read".to_string()];
    fields.steps.push(check);
    fields
}

/// A plan of `coordinated` running, `read` succeeded and `check` started: the plan run, the plan
/// and the two runs.
fn checking(
    database: &Database,
    path: &Path,
    workspace: WorkspaceId,
) -> (PlanRunId, PlanId, RunId, RunId) {
    let id = PlanId::new(&mut SystemIds);
    add_plan(database, workspace, id, coordinated(), event(), NOW).expect("plan");
    let run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        database,
        workspace,
        &id.to_string(),
        1,
        "desktop",
        run,
        event(),
        NOW,
    )
    .expect("run");
    let step = |key: &str| {
        let new = NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run: RunId::new(&mut SystemIds),
            owner: "plan".to_string(),
            goal: format!("Do {key}."),
            acceptance: json!({}),
            pinned_config: json!({"data_class": "INTERNAL"}),
            deadline_at: None,
            follows: None,
        };
        let id = new.run;
        start_step(
            database,
            workspace,
            run,
            key,
            false,
            new,
            [event(), event()],
            NOW,
        )
        .expect("step");
        id
    };
    let read = step("read");
    Connection::open(path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'SUCCEEDED' WHERE id = ?1",
            [read.to_string()],
        )
        .expect("status");
    close_step(
        database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![StepOutput {
            path: "reports/read.json".to_string(),
            artifact_id: "a1".to_string(),
            version: 1,
            sha256: "ab".repeat(32),
            data_class: "INTERNAL".to_string(),
        }]),
        [event(), event()],
        NOW,
    )
    .expect("close");
    let check = step("check");
    (run, id, read, check)
}

fn propose_change(run: RunId, plan: &str) -> NewMove {
    NewMove {
        run,
        action: Move::ProposeChange {
            plan: plan.to_string(),
        },
        idempotency_key: format!("delego-op-{}", event()),
        data_class: "INTERNAL".to_string(),
    }
}

#[test]
fn a_coordinators_proposed_change_becomes_the_next_version_or_is_refused_and_never_changes_its_run()
{
    let (database, path, workspace) = workspace("change");
    let (run, id, read, check) = checking(&database, &path, workspace);
    // Skip the check: the classic change a hostile output asks for.
    let only_read = json!({"name": "Read, unchecked", "steps": [{"key": "read",
        "agent_id": "delego/investigator", "goal": "Read."}],
        "limits": {"model_calls": 20, "total_tokens": 200000, "rework_rounds": 0,
                   "deadline_ms": 3600000}})
    .to_string();
    let moved = |run_id: RunId, plan: &str| {
        record_move(
            &database,
            workspace,
            propose_change(run_id, plan),
            event(),
            NOW,
        )
    };
    refused(moved(check, "[1, 2]"), "a JSON object");
    refused(moved(read, &only_read), "only a coordinator step moves");
    let record = moved(check, &only_read).expect("proposed");
    assert_eq!(record.kind, "PROPOSE");
    assert_eq!(record.detail, json!({"proposal": 1}));

    let reader = database.reader().expect("reader");
    let pending = pending_proposals(&reader, workspace).expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(
        (pending[0].by_step.as_str(), pending[0].status.as_str()),
        ("check", "PENDING")
    );
    assert_eq!(pending[0].run_id, check.to_string());
    drop(reader);

    // Core checked it: the plan's next version, a draft that says who proposed it.
    let mut checked = fields();
    checked.name = "Read, unchecked".to_string();
    let saved = save_proposal(
        &database,
        workspace,
        run,
        1,
        checked.clone(),
        [event(), event()],
        NOW,
    )
    .expect("saved");
    assert_eq!(saved.version, 2);
    assert_eq!(
        saved.origin,
        PlanOrigin::Coordinator {
            plan_run_id: run.to_string(),
            step: "check".to_string(),
            run_id: check.to_string(),
        }
    );
    refused(
        save_proposal(
            &database,
            workspace,
            run,
            1,
            checked,
            [event(), event()],
            NOW,
        ),
        "already saved",
    );
    // The run in progress goes on with the version the person approved.
    let reader = database.reader().expect("reader");
    let shown = plan_run(&reader, workspace, run)
        .expect("read")
        .expect("run");
    assert_eq!(shown.version, 1);
    assert_eq!(shown.status, PlanRunStatus::Running);
    assert_eq!(
        plan_versions(&reader, workspace, &id.to_string())
            .expect("versions")
            .len(),
        2
    );
    drop(reader);

    // At most three proposals per plan run; one Core refuses is recorded with its reason.
    moved(check, &only_read).expect("second");
    moved(check, &only_read).expect("third");
    refused(moved(check, &only_read), "at most 3 changes");
    refuse_proposal(
        &database,
        workspace,
        run,
        2,
        "no active agent `delego/nobody`",
        event(),
        NOW,
    )
    .expect("refused");
    refused(
        refuse_proposal(&database, workspace, run, 2, "again", event(), NOW),
        "already refused",
    );
    let reader = database.reader().expect("reader");
    let all = plan_proposals(&reader, workspace, run).expect("proposals");
    let statuses: Vec<&str> = all.iter().map(|p| p.status.as_str()).collect();
    assert_eq!(statuses, ["SAVED", "REFUSED", "PENDING"]);
    assert_eq!(all[0].version, Some(2));
    assert_eq!(
        all[1].reason.as_deref(),
        Some("no active agent `delego/nobody`")
    );
    // Another workspace sees none of them.
    let other = WorkspaceId::new(&mut SystemIds);
    assert!(
        plan_proposals(&reader, other, run)
            .expect("none")
            .is_empty()
    );
    assert!(pending_proposals(&reader, other).expect("none").is_empty());
}
