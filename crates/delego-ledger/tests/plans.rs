//! Plans in the ledger (M6 T6.1; ADR-034). A plan is versioned and a version never changes;
//! only the latest version runs; a version whose steps cannot work together is refused when it
//! is written; each step's task is created once, with its first run, only after the steps it
//! waits for succeeded; at most three steps run at once, and a step that may act outside Delego
//! runs alone; a failed step makes the plan wait, and trying it again is a new run of its task;
//! a stopped or held plan starts no step; every change is an event, the runs' on their plan's own
//! stream.

use delego_domain::{
    Clock, EventId, PlanId, PlanRunId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    LedgerError, Move, NewMove, NewNote, NewRun, NoteKind, PLAN_MOVES_MAX, PLAN_VERSION_MAX_BYTES,
    PlanFields, PlanLimits, PlanRunStatus, PlanStep, StepClose, StepInput, StepOutput, StepStatus,
    StreamId, add_plan, close_step, delay_plan_run, hidden_from_run, hold_plan_run, plan_issues,
    plan_moves, plan_notes, plan_run, plan_runs, plan_versions, post_note, record_move, retry_step,
    rework_step, run_coordinator_again, start_plan_run, start_step, stop_plan_run, update_plan,
    verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const HOUR: i64 = 3_600_000;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn events<const N: usize>() -> [EventId; N] {
    std::array::from_fn(|_| event())
}

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "plans-{name}-{}-{}",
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

fn step(key: &str, waits_for: &[&str], outputs: &[&str]) -> PlanStep {
    PlanStep {
        tools: Vec::new(),
        key: key.to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: format!("Do the {key} part."),
        task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
        waits_for: waits_for.iter().map(|key| key.to_string()).collect(),
        inputs: Vec::new(),
        outputs: outputs.iter().map(|path| path.to_string()).collect(),
        coordinates: Vec::new(),
        fan_out: None,
    }
}

fn input(step: &str, path: &str) -> StepInput {
    StepInput {
        step: step.to_string(),
        path: path.to_string(),
    }
}

fn limits() -> PlanLimits {
    PlanLimits {
        model_calls: 60,
        total_tokens: 400_000,
        rework_rounds: 1,
        deadline_ms: 2 * HOUR,
    }
}

/// Two steps: `read` writes `notes/read.md`, `merge` waits for it and takes it.
fn two_steps() -> PlanFields {
    let mut merge = step("merge", &["read"], &["notes/merged.md"]);
    merge.inputs = vec![input("read", "notes/read.md")];
    PlanFields {
        name: "Read then merge".to_string(),
        steps: vec![step("read", &[], &["notes/read.md"]), merge],
        limits: limits(),
    }
}

fn new_run(workspace: WorkspaceId) -> NewRun {
    NewRun {
        workspace,
        task: TaskId::new(&mut SystemIds),
        run: RunId::new(&mut SystemIds),
        owner: "plan".to_string(),
        goal: "Do the part.".to_string(),
        acceptance: json!({}),
        pinned_config: json!({"agent": {"id": "delego/investigator", "version": 1}}),
        deadline_at: None,
        follows: None,
    }
}

fn output(path: &str) -> StepOutput {
    StepOutput {
        path: path.to_string(),
        artifact_id: format!("artifact-{path}"),
        version: 1,
        sha256: "ab".repeat(32),
        data_class: "INTERNAL".to_string(),
    }
}

fn count(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .expect("raw")
        .query_row(sql, [], |row| row.get(0))
        .expect("count")
}

/// Ends every run of the database as `status`, as the worker would.
fn end_runs(path: &Path, status: &str) {
    Connection::open(path)
        .expect("raw")
        .execute("UPDATE runs SET status = ?1", [status])
        .expect("end runs");
}

fn kinds(path: &Path, stream: &str, prefix: &str) -> Vec<String> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare("SELECT kind FROM events WHERE stream_id = ?1 AND kind LIKE ?2 ORDER BY seq")
        .expect("query");
    statement
        .query_map([stream.to_string(), format!("{prefix}%")], |row| row.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("kinds")
}

fn refused(result: Result<impl std::fmt::Debug, LedgerError>, words: &str) {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            assert!(reason.contains(words), "`{reason}` does not say `{words}`")
        }
        other => panic!("expected a refusal saying `{words}`, got {other:?}"),
    }
}

/// A plan added and run: its id and the plan run's id.
fn running(database: &Database, workspace: WorkspaceId, fields: PlanFields) -> (String, PlanRunId) {
    let id = PlanId::new(&mut SystemIds);
    add_plan(database, workspace, id, fields, event(), NOW).expect("add");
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
    (id.to_string(), run)
}

#[test]
fn a_plan_is_versioned_and_a_version_never_changes() {
    let (database, path, workspace) = workspace("versions");
    let id = PlanId::new(&mut SystemIds);
    let first = add_plan(&database, workspace, id, two_steps(), event(), NOW).expect("add");
    assert_eq!(first.version, 1);
    assert_eq!(first.fields, two_steps());
    let id = id.to_string();
    refused(
        add_plan(
            &database,
            workspace,
            id.parse().unwrap(),
            two_steps(),
            event(),
            NOW,
        ),
        "exists",
    );

    let mut changed = two_steps();
    changed.name = "Read, then merge".to_string();
    let second =
        update_plan(&database, workspace, &id, changed.clone(), event(), NOW).expect("update");
    assert_eq!(second.version, 2);

    let reader = database.reader().expect("reader");
    let versions = plan_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].fields, two_steps(), "version 1 never changes");
    assert_eq!(versions[1].fields, changed);
    assert_eq!(
        kinds(&path, &workspace.to_string(), "plan."),
        ["plan.added", "plan.updated"]
    );

    let other = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, other, "o", event(), NOW).expect("workspace");
    assert!(
        plan_versions(&reader, other, &id)
            .expect("versions")
            .is_empty()
    );
    refused(
        update_plan(&database, other, &id, two_steps(), event(), NOW),
        "no plan",
    );
}

#[test]
fn a_plan_whose_steps_cannot_work_together_is_refused_when_written() {
    let (database, _path, workspace) = workspace("refused");
    let with = |change: &dyn Fn(&mut PlanFields)| {
        let mut fields = two_steps();
        change(&mut fields);
        add_plan(
            &database,
            workspace,
            PlanId::new(&mut SystemIds),
            fields,
            event(),
            NOW,
        )
    };

    refused(with(&|f| f.steps.clear()), "at least one step");
    refused(
        with(&|f| f.steps = (0..13).map(|n| step(&format!("s{n}"), &[], &[])).collect()),
        "at most 12 steps",
    );
    refused(
        with(&|f| f.steps[1].key = "read".to_string()),
        "two steps named `read`",
    );
    refused(
        with(&|f| f.steps[0].key = "Read Me".to_string()),
        "a step's key",
    );
    refused(
        with(&|f| f.steps[1].waits_for = vec!["nobody".to_string()]),
        "no step `nobody`",
    );
    refused(
        with(&|f| f.steps[0].waits_for = vec!["read".to_string()]),
        "waits for itself",
    );
    refused(
        with(&|f| f.steps[0].waits_for = vec!["merge".to_string()]),
        "wait for each other in a cycle",
    );
    refused(
        with(&|f| {
            f.steps[1].waits_for.clear();
        }),
        "takes an output of `read`, which it does not wait for",
    );
    refused(
        with(&|f| f.steps[1].inputs = vec![input("read", "notes/other.md")]),
        "`read` does not own `notes/other.md`",
    );
    refused(
        with(&|f| {
            f.steps[1].waits_for.clear();
            f.steps[1].inputs.clear();
            f.steps[1].outputs = vec!["notes/read.md".to_string()];
        }),
        "`read` and `merge` may run at once and both own `notes/read.md`",
    );
    refused(
        with(&|f| f.steps[0].outputs = vec!["../outside.md".to_string()]),
        "output",
    );
    refused(
        with(&|f| f.steps[0].outputs = vec!["a.md".to_string(), "a.md".to_string()]),
        "owns `a.md` twice",
    );
    refused(with(&|f| f.steps[0].agent_version = 0), "agent's version");
    refused(
        with(&|f| f.steps[0].task = json!({"acceptance": {}})),
        "`config` object",
    );
    refused(with(&|f| f.steps[0].goal = " ".to_string()), "goal");
    refused(with(&|f| f.name = String::new()), "name");
    refused(with(&|f| f.limits.model_calls = 0), "model calls");
    refused(with(&|f| f.limits.total_tokens = 50_000_000), "tokens");
    refused(with(&|f| f.limits.rework_rounds = 9), "rework rounds");
    refused(with(&|f| f.limits.deadline_ms = 30 * 24 * HOUR), "deadline");

    // Two steps one after the other may own the same output: the later writes a new version.
    with(&|f| f.steps[1].outputs = vec!["notes/read.md".to_string()]).expect("ordered owners");
}

#[test]
fn only_the_latest_version_runs_and_a_run_starts_with_every_step_pending() {
    let (database, path, workspace) = workspace("latest");
    let id = PlanId::new(&mut SystemIds);
    add_plan(&database, workspace, id, two_steps(), event(), NOW).expect("add");
    let id = id.to_string();
    update_plan(&database, workspace, &id, two_steps(), event(), NOW).expect("update");
    refused(
        start_plan_run(
            &database,
            workspace,
            &id,
            1,
            "desktop",
            PlanRunId::new(&mut SystemIds),
            event(),
            NOW,
        ),
        "your latest version is 2",
    );
    refused(
        start_plan_run(
            &database,
            workspace,
            "nope",
            1,
            "desktop",
            PlanRunId::new(&mut SystemIds),
            event(),
            NOW,
        ),
        "no plan",
    );

    let run = PlanRunId::new(&mut SystemIds);
    let started =
        start_plan_run(&database, workspace, &id, 2, "desktop", run, event(), NOW).expect("run");
    assert_eq!(started.status, PlanRunStatus::Running);
    assert_eq!(started.approved_by, "desktop");
    assert_eq!(started.deadline_at, NOW.unix_millis() + 2 * HOUR);
    let keys: Vec<_> = started
        .steps
        .iter()
        .map(|s| (s.key.as_str(), s.status))
        .collect();
    assert_eq!(
        keys,
        [
            ("read", StepStatus::Pending),
            ("merge", StepStatus::Pending)
        ]
    );
    assert_eq!(
        kinds(&path, &run.to_string(), "plan."),
        ["plan.run_started"]
    );
    let reader = database.reader().expect("reader");
    assert_eq!(plan_runs(&reader, workspace).expect("runs").len(), 1);
}

#[test]
fn a_steps_task_is_created_once_and_only_after_what_it_waits_for() {
    let (database, path, workspace) = workspace("once");
    let (_, run) = running(&database, workspace, two_steps());

    refused(
        start_step(
            &database,
            workspace,
            run,
            "merge",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "waits for `read`",
    );
    refused(
        start_step(
            &database,
            workspace,
            run,
            "nobody",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "no step `nobody`",
    );
    let first = new_run(workspace);
    let task = first.task.to_string();
    assert!(
        start_step(
            &database,
            workspace,
            run,
            "read",
            false,
            first,
            events(),
            NOW
        )
        .expect("start")
    );
    // A duplicate tick, or Core started again before it saw the first: no second task.
    assert!(
        !start_step(
            &database,
            workspace,
            run,
            "read",
            false,
            new_run(workspace),
            events(),
            NOW
        )
        .expect("again")
    );
    assert_eq!(count(&path, "SELECT COUNT(*) FROM tasks"), 1);
    assert_eq!(count(&path, "SELECT COUNT(*) FROM runs"), 1);

    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run)
        .expect("read")
        .expect("found");
    assert_eq!(record.steps[0].status, StepStatus::Running);
    assert_eq!(record.steps[0].task_id.as_deref(), Some(task.as_str()));
    assert_eq!(record.steps[0].runs.len(), 1);

    let other = WorkspaceId::new(&mut SystemIds);
    refused(
        start_step(
            &database,
            workspace,
            run,
            "merge",
            false,
            new_run(other),
            events(),
            NOW,
        ),
        "its plan's workspace",
    );
    assert!(plan_run(&reader, other, run).expect("read").is_none());
}

#[test]
fn the_plan_succeeds_when_every_step_succeeded_with_what_it_owns() {
    let (database, path, workspace) = workspace("succeeds");
    let (_, run) = running(&database, workspace, two_steps());
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("start");

    refused(
        close_step(
            &database,
            workspace,
            run,
            "read",
            StepClose::Succeeded(vec![]),
            events(),
            NOW,
        ),
        "`notes/read.md`",
    );
    refused(
        close_step(
            &database,
            workspace,
            run,
            "read",
            StepClose::Succeeded(vec![output("notes/read.md"), output("notes/extra.md")]),
            events(),
            NOW,
        ),
        "does not own `notes/extra.md`",
    );
    refused(
        close_step(
            &database,
            workspace,
            run,
            "merge",
            StepClose::Succeeded(vec![output("notes/merged.md")]),
            events(),
            NOW,
        ),
        "not running",
    );
    assert!(
        close_step(
            &database,
            workspace,
            run,
            "read",
            StepClose::Succeeded(vec![output("notes/read.md")]),
            events(),
            NOW
        )
        .expect("close")
    );
    assert!(
        !close_step(
            &database,
            workspace,
            run,
            "read",
            StepClose::Succeeded(vec![output("notes/read.md")]),
            events(),
            NOW
        )
        .expect("twice")
    );

    start_step(
        &database,
        workspace,
        run,
        "merge",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("merge");
    let reader = database.reader().expect("reader");
    assert_eq!(
        plan_run(&reader, workspace, run).unwrap().unwrap().status,
        PlanRunStatus::Running
    );
    close_step(
        &database,
        workspace,
        run,
        "merge",
        StepClose::Succeeded(vec![output("notes/merged.md")]),
        events(),
        NOW,
    )
    .expect("close");

    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Succeeded);
    assert_eq!(record.ended_at, Some(NOW.unix_millis()));
    assert_eq!(record.steps[0].outputs, vec![output("notes/read.md")]);
    assert_eq!(
        kinds(&path, &run.to_string(), "plan."),
        [
            "plan.run_started",
            "plan.step_started",
            "plan.step_closed",
            "plan.step_started",
            "plan.step_closed",
            "plan.succeeded",
        ]
    );
}

#[test]
fn a_failed_step_makes_the_plan_wait_and_trying_it_again_is_a_new_run_of_its_task() {
    let (database, path, workspace) = workspace("failed");
    let (_, run) = running(&database, workspace, two_steps());
    let first = new_run(workspace);
    let task = first.task.to_string();
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("start");
    refused(
        retry_step(
            &database,
            workspace,
            run,
            "read",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "has not failed",
    );

    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Failed("its check did not pass".to_string()),
        events(),
        NOW,
    )
    .expect("fail");
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Waiting);
    assert_eq!(record.steps[0].status, StepStatus::Failed);
    let reason = record.status_reason.expect("reason");
    assert!(
        reason.contains("`read`") && reason.contains("its check did not pass"),
        "{reason}"
    );

    let again = RunId::new(&mut SystemIds);
    assert!(
        retry_step(
            &database,
            workspace,
            run,
            "read",
            again,
            json!({"agent": {"id": "delego/investigator", "version": 1}}),
            events(),
            NOW
        )
        .expect("retry")
    );
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Running);
    assert_eq!(record.steps[0].status, StepStatus::Running);
    assert_eq!(
        record.steps[0].task_id.as_deref(),
        Some(task.as_str()),
        "the same task"
    );
    assert_eq!(record.steps[0].runs.len(), 2);
    assert_eq!(record.steps[0].runs[1], again.to_string());
    assert_eq!(count(&path, "SELECT COUNT(*) FROM tasks"), 1);
    assert!(
        !retry_step(
            &database,
            workspace,
            run,
            "read",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW
        )
        .is_ok_and(|made| made)
    );
}

#[test]
fn a_stopped_or_held_plan_starts_no_step_and_stopping_names_the_runs_to_cancel() {
    let (database, _path, workspace) = workspace("stopped");
    let (_, held) = running(&database, workspace, two_steps());
    assert!(
        hold_plan_run(
            &database,
            workspace,
            held,
            "the plan's model calls are spent",
            event(),
            NOW
        )
        .expect("hold")
    );
    refused(
        start_step(
            &database,
            workspace,
            held,
            "read",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "not running",
    );
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, held).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Waiting);
    assert_eq!(
        record.status_reason.as_deref(),
        Some("the plan's model calls are spent")
    );
    assert_eq!(
        stop_plan_run(
            &database,
            workspace,
            held,
            "desktop",
            "stopped by the person",
            event(),
            NOW
        )
        .expect("stop held"),
        Vec::<String>::new()
    );

    let (_, run) = running(&database, workspace, two_steps());
    let first = new_run(workspace);
    let step_run = first.run.to_string();
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("start");
    let to_cancel = stop_plan_run(
        &database,
        workspace,
        run,
        "desktop",
        "stopped by the person",
        event(),
        NOW,
    )
    .expect("stop");
    assert_eq!(to_cancel, vec![step_run]);
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Stopped);
    assert_eq!(record.steps[0].status, StepStatus::Stopped);
    assert_eq!(record.steps[1].status, StepStatus::Pending);
    refused(
        start_step(
            &database,
            workspace,
            run,
            "merge",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "not running",
    );
    refused(
        stop_plan_run(&database, workspace, run, "desktop", "again", event(), NOW),
        "has ended",
    );
    assert!(
        !close_step(
            &database,
            workspace,
            run,
            "read",
            StepClose::Succeeded(vec![output("notes/read.md")]),
            events(),
            NOW
        )
        .expect("late close")
    );
}

#[test]
fn at_most_three_steps_run_at_once_and_one_that_may_act_outside_runs_alone() {
    let (database, _path, workspace) = workspace("parallel");
    let fields = PlanFields {
        name: "Five at once".to_string(),
        steps: (1..=5).map(|n| step(&format!("s{n}"), &[], &[])).collect(),
        limits: limits(),
    };
    let (_, run) = running(&database, workspace, fields.clone());
    for key in ["s1", "s2", "s3"] {
        assert!(
            start_step(
                &database,
                workspace,
                run,
                key,
                false,
                new_run(workspace),
                events(),
                NOW
            )
            .expect("start")
        );
    }
    refused(
        start_step(
            &database,
            workspace,
            run,
            "s4",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "at most 3 steps",
    );
    close_step(
        &database,
        workspace,
        run,
        "s1",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close");
    refused(
        start_step(
            &database,
            workspace,
            run,
            "s4",
            true,
            new_run(workspace),
            events(),
            NOW,
        ),
        "runs alone",
    );
    assert!(
        start_step(
            &database,
            workspace,
            run,
            "s4",
            false,
            new_run(workspace),
            events(),
            NOW
        )
        .expect("start")
    );

    let (_, alone) = running(&database, workspace, fields);
    assert!(
        start_step(
            &database,
            workspace,
            alone,
            "s1",
            true,
            new_run(workspace),
            events(),
            NOW
        )
        .expect("start")
    );
    refused(
        start_step(
            &database,
            workspace,
            alone,
            "s2",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "runs alone",
    );
    let reader = database.reader().expect("reader");
    assert!(plan_run(&reader, workspace, alone).unwrap().unwrap().steps[0].acts_outside);
}

#[test]
fn a_plan_runs_events_are_a_chain_of_their_own_that_verifies() {
    let (database, _path, workspace) = workspace("chain");
    let (_, run) = running(&database, workspace, two_steps());
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("start");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Failed("no output".to_string()),
        events(),
        NOW,
    )
    .expect("fail");
    stop_plan_run(
        &database,
        workspace,
        run,
        "desktop",
        "stopped",
        event(),
        NOW,
    )
    .expect("stop");
    let reader = database.reader().expect("reader");
    let check = verify_chain(&reader, &StreamId::Plan(run)).expect("verify");
    assert!(check.broken.is_none(), "{:?}", check.broken);
    // Started, a step started, it failed (the plan waits), the plan stopped.
    assert_eq!(check.events, 4);
}

/// Gate Q24 (M6 T6.2): no output is owned by two steps that may run at once, however the plan
/// says it (the same path, or one that differs only in case, as Windows compares file names).
#[test]
fn q24_two_steps_that_may_run_at_once_never_own_one_output() {
    let (database, _path, workspace) = workspace("q24-owners");
    for other in ["notes/read.md", "Notes/Read.md"] {
        let fields = PlanFields {
            name: "Two at once".to_string(),
            steps: vec![
                step("read", &[], &["notes/read.md"]),
                step("again", &[], &[other]),
            ],
            limits: limits(),
        };
        refused(
            add_plan(
                &database,
                workspace,
                PlanId::new(&mut SystemIds),
                fields,
                event(),
                NOW,
            ),
            "may run at once and both own",
        );
    }
    let reader = database.reader().expect("reader");
    assert!(
        delego_ledger::plans(&reader, workspace)
            .expect("plans")
            .is_empty()
    );
}

// ---- Notes (M6 T6.3; ADR-034 §7) ----

fn note(run: RunId, kind: NoteKind, text: &str) -> NewNote {
    NewNote {
        run,
        kind,
        text: text.to_string(),
        passage: None,
        data_class: "INTERNAL".to_string(),
        idempotency_key: format!("delego-op-{}", EventId::new(&mut SystemIds)),
    }
}

#[test]
fn a_note_is_posted_only_by_a_running_steps_own_run_bounded_and_kept_in_order() {
    let (database, path, workspace) = workspace("notes");
    let (_, run) = running(&database, workspace, two_steps());
    let first = new_run(workspace);
    let step_run = first.run;
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("start");

    let posted = post_note(
        &database,
        workspace,
        note(step_run, NoteKind::Observation, "Revenue grew 12%."),
        event(),
        NOW,
    )
    .expect("post");
    assert_eq!((posted.seq, posted.step_key.as_str()), (1, "read"));
    let mut question = note(step_run, NoteKind::Question, "Which quarter?");
    question.passage = Some(json!({"source_id": "s", "passage": 1}));
    post_note(&database, workspace, question, event(), NOW).expect("post");

    // A run that is no plan step's, an unknown run, another workspace: refused.
    let other = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, other, "o", event(), NOW).expect("workspace");
    refused(
        post_note(
            &database,
            workspace,
            note(RunId::new(&mut SystemIds), NoteKind::Blocker, "x"),
            event(),
            NOW,
        ),
        "only a step of a plan",
    );
    refused(
        post_note(
            &database,
            other,
            note(step_run, NoteKind::Blocker, "x"),
            event(),
            NOW,
        ),
        "only a step of a plan",
    );
    // Bounded: empty, too long, control characters.
    for text in ["", &"x".repeat(1_001), "a\u{0007}b"] {
        refused(
            post_note(
                &database,
                workspace,
                note(step_run, NoteKind::Blocker, text),
                event(),
                NOW,
            ),
            "a note",
        );
    }

    let reader = database.reader().expect("reader");
    let notes = plan_notes(&reader, workspace, run).expect("notes");
    let listed: Vec<_> = notes
        .iter()
        .map(|n| (n.seq, n.kind, n.text.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            (1, NoteKind::Observation, "Revenue grew 12%."),
            (2, NoteKind::Question, "Which quarter?")
        ]
    );
    assert_eq!(
        notes[1].passage,
        Some(json!({"source_id": "s", "passage": 1}))
    );
    assert_eq!(notes[0].run_id, step_run.to_string());
    assert_eq!(
        kinds(&path, &run.to_string(), "plan.note"),
        ["plan.note_posted", "plan.note_posted"]
    );

    // Once the step closed, its run posts nothing more; a stopped plan neither.
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![output("notes/read.md")]),
        events(),
        NOW,
    )
    .expect("close");
    refused(
        post_note(
            &database,
            workspace,
            note(step_run, NoteKind::Blocker, "late"),
            event(),
            NOW,
        ),
        "not running",
    );
    assert_eq!(plan_notes(&reader, workspace, run).expect("notes").len(), 2);
}

#[test]
fn a_note_sent_again_with_its_key_is_the_same_note() {
    let (database, path, workspace) = workspace("note-again");
    let (_, run) = running(&database, workspace, two_steps());
    let first = new_run(workspace);
    let step_run = first.run;
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("start");
    let posted = note(step_run, NoteKind::Blocker, "The file is missing.");
    let once = post_note(&database, workspace, posted.clone(), event(), NOW).expect("post");
    let again = post_note(&database, workspace, posted, event(), NOW).expect("again");
    assert_eq!(once, again);
    let reader = database.reader().expect("reader");
    assert_eq!(plan_notes(&reader, workspace, run).expect("notes").len(), 1);
    assert_eq!(
        kinds(&path, &run.to_string(), "plan.note"),
        ["plan.note_posted"]
    );
}

#[test]
fn a_step_posts_at_most_twenty_notes() {
    let (database, _path, workspace) = workspace("note-limit");
    let (_, run) = running(&database, workspace, two_steps());
    let first = new_run(workspace);
    let step_run = first.run;
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("start");
    for n in 0..20 {
        post_note(
            &database,
            workspace,
            note(step_run, NoteKind::Observation, &format!("n{n}")),
            event(),
            NOW,
        )
        .expect("post");
    }
    refused(
        post_note(
            &database,
            workspace,
            note(step_run, NoteKind::Observation, "one more"),
            event(),
            NOW,
        ),
        "at most 20 notes",
    );
}

// ---- The coordinator's moves (M6 T6.4; ADR-034 §8) ----

/// `read`, then `check` coordinating it, then `merge` after both.
fn coordinated(rework_rounds: u32) -> PlanFields {
    let mut check = step("check", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    let mut merge = step("merge", &["read", "check"], &["notes/merged.md"]);
    merge.inputs = vec![input("read", "notes/read.md")];
    let mut limits = limits();
    limits.rework_rounds = rework_rounds;
    PlanFields {
        name: "Read, check, merge".to_string(),
        steps: vec![step("read", &[], &["notes/read.md"]), check, merge],
        limits,
    }
}

fn a_move(run: RunId, action: Move) -> NewMove {
    NewMove {
        run,
        action,
        idempotency_key: format!("delego-op-{}", EventId::new(&mut SystemIds)),
        data_class: "INTERNAL".to_string(),
    }
}

fn status_of(database: &Database, workspace: WorkspaceId, run: PlanRunId, key: &str) -> StepStatus {
    let reader = database.reader().expect("reader");
    plan_run(&reader, workspace, run)
        .expect("read")
        .expect("found")
        .steps
        .into_iter()
        .find(|step| step.key == key)
        .expect("step")
        .status
}

/// The run read succeeded and the coordinator's run started: their runs.
fn read_done_check_started(
    database: &Database,
    path: &Path,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> (RunId, RunId) {
    let read = new_run(workspace);
    let read_run = read.run;
    start_step(database, workspace, run, "read", false, read, events(), NOW).expect("read");
    end_runs(path, "SUCCEEDED");
    close_step(
        database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![output("notes/read.md")]),
        events(),
        NOW,
    )
    .expect("close");
    let check = new_run(workspace);
    let check_run = check.run;
    start_step(
        database,
        workspace,
        run,
        "check",
        false,
        check,
        events(),
        NOW,
    )
    .expect("check");
    (read_run, check_run)
}

#[test]
fn a_coordinator_checks_only_steps_it_waits_for_and_a_step_has_one_coordinator() {
    let (database, _path, workspace) = workspace("coordinates");
    let with = |change: &dyn Fn(&mut PlanFields)| {
        let mut fields = coordinated(1);
        change(&mut fields);
        add_plan(
            &database,
            workspace,
            PlanId::new(&mut SystemIds),
            fields,
            event(),
            NOW,
        )
    };
    refused(
        with(&|f| f.steps[1].coordinates = vec!["nobody".to_string()]),
        "no step `nobody`",
    );
    refused(
        with(&|f| f.steps[1].coordinates = vec!["check".to_string()]),
        "coordinates itself",
    );
    refused(
        with(&|f| f.steps[1].coordinates = vec!["merge".to_string()]),
        "coordinates only steps it waits for",
    );
    refused(
        with(&|f| {
            f.steps[2].coordinates = vec!["read".to_string()];
        }),
        "`read` has two coordinators",
    );
    refused(
        with(&|f| {
            f.steps[2].coordinates = vec!["check".to_string()];
        }),
        "a coordinator is not coordinated",
    );
    // Independent review, 27 Nov 2026 (finding 4): a step that uses a checked step waits for
    // its coordinator too, else it could start on a version the coordinator sends back.
    refused(
        with(&|f| f.steps[2].waits_for = vec!["read".to_string()]),
        "step `merge` uses `read`, which `check` checks: it must wait for `check` too",
    );
    with(&|_| {}).expect("a good one");
}

#[test]
fn q24_a_move_outside_the_coordinators_list_or_the_plans_bounds_is_refused() {
    let (database, path, workspace) = workspace("moves-refused");
    let (_, run) = running(&database, workspace, coordinated(1));
    let (read_run, check_run) = read_done_check_started(&database, &path, workspace, run);
    let rework = |step: &str, issues: &[&str]| Move::Rework {
        step: step.to_string(),
        issues: issues.iter().map(|issue| issue.to_string()).collect(),
    };

    // Only a coordinator's own running run moves.
    refused(
        record_move(
            &database,
            workspace,
            a_move(read_run, rework("read", &["x"])),
            event(),
            NOW,
        ),
        "only a coordinator step moves",
    );
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                RunId::new(&mut SystemIds),
                Move::Stop {
                    reason: "x".to_string(),
                },
            ),
            event(),
            NOW,
        ),
        "only a coordinator step moves",
    );
    // Within its own steps and the plan's bounds.
    refused(
        record_move(
            &database,
            workspace,
            a_move(check_run, rework("merge", &["x"])),
            event(),
            NOW,
        ),
        "does not coordinate `merge`",
    );
    refused(
        record_move(
            &database,
            workspace,
            a_move(check_run, rework("read", &[])),
            event(),
            NOW,
        ),
        "1 to 10 issues",
    );
    let long = "x".repeat(501);
    refused(
        record_move(
            &database,
            workspace,
            a_move(check_run, rework("read", &[long.as_str()])),
            event(),
            NOW,
        ),
        "an issue is 1 to 500 characters",
    );
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::Mark {
                    issue: "read-9-9".to_string(),
                    resolved: true,
                },
            ),
            event(),
            NOW,
        ),
        "no issue `read-9-9`",
    );
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::Next {
                    step: "merge".to_string(),
                },
            ),
            event(),
            NOW,
        ),
        "`merge` is not ready",
    );
    // One rework round is allowed: the first is recorded, a second is refused.
    record_move(
        &database,
        workspace,
        a_move(check_run, rework("read", &["The total is wrong."])),
        event(),
        NOW,
    )
    .expect("first rework");
    assert_eq!(
        status_of(&database, workspace, run, "read"),
        StepStatus::Rework
    );
    refused(
        record_move(
            &database,
            workspace,
            a_move(check_run, rework("read", &["Again."])),
            event(),
            NOW,
        ),
        "has not succeeded",
    );
    let reader = database.reader().expect("reader");
    let issues = plan_issues(&reader, workspace, run).expect("issues");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].id, "read-1-1");
    assert!(!issues[0].resolved);
    assert_eq!(
        issues[0].data_class, "INTERNAL",
        "the coordinator's run's class"
    );
}

#[test]
fn a_rework_sends_the_step_back_and_its_coordinator_runs_again_after_it() {
    let (database, path, workspace) = workspace("rework");
    let (_, run) = running(&database, workspace, coordinated(1));
    let (read_run, check_run) = read_done_check_started(&database, &path, workspace, run);
    let moved = record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec![
                    "The total is wrong.".to_string(),
                    "Cite the table.".to_string(),
                ],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    assert_eq!(
        (moved.kind.as_str(), moved.target.as_deref()),
        ("REWORK", Some("read"))
    );

    // While the coordinator still runs, the step is not started again.
    refused(
        rework_step(
            &database,
            workspace,
            run,
            "read",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "its coordinator still runs",
    );
    // The coordinator's run ends: it waits to run again, it has not succeeded.
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
    assert_eq!(
        status_of(&database, workspace, run, "check"),
        StepStatus::Again
    );
    refused(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "waits for `read`",
    );

    // The reworked step: a new run of its own task.
    let again = RunId::new(&mut SystemIds);
    assert!(
        rework_step(
            &database,
            workspace,
            run,
            "read",
            again,
            json!({"rework": 1}),
            events(),
            NOW
        )
        .expect("rework run")
    );
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.steps[0].status, StepStatus::Running);
    assert_eq!(
        record.steps[0].runs,
        vec![read_run.to_string(), again.to_string()]
    );
    assert_eq!(count(&path, "SELECT COUNT(*) FROM tasks"), 2, "no new task");

    // It succeeds again: the coordinator runs again, and resolves the issue.
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![output("notes/read.md")]),
        events(),
        NOW,
    )
    .expect("close");
    let check_again = RunId::new(&mut SystemIds);
    assert!(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            check_again,
            json!({}),
            events(),
            NOW
        )
        .expect("again")
    );
    assert_eq!(
        status_of(&database, workspace, run, "check"),
        StepStatus::Running
    );
    record_move(
        &database,
        workspace,
        a_move(
            check_again,
            Move::Mark {
                issue: "read-1-1".to_string(),
                resolved: true,
            },
        ),
        event(),
        NOW,
    )
    .expect("mark");
    // The rounds are spent: no third run of `read`.
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_again,
                Move::Rework {
                    step: "read".to_string(),
                    issues: vec!["More.".to_string()],
                },
            ),
            event(),
            NOW,
        ),
        "no rework round left",
    );
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
    assert_eq!(
        status_of(&database, workspace, run, "check"),
        StepStatus::Succeeded
    );
    let issues = plan_issues(&reader, workspace, run).expect("issues");
    assert_eq!(
        issues
            .iter()
            .map(|i| (i.id.as_str(), i.resolved))
            .collect::<Vec<_>>(),
        [("read-1-1", true), ("read-1-2", false)]
    );
    assert_eq!(
        kinds(&path, &run.to_string(), "plan.move"),
        ["plan.moved", "plan.moved"]
    );
}

#[test]
fn a_coordinator_recommends_stopping_and_the_plan_stops_at_once() {
    let (database, path, workspace) = workspace("move-stop");
    let (_, run) = running(&database, workspace, coordinated(1));
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    let moved = record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Stop {
                reason: "The source contradicts itself.".to_string(),
            },
        ),
        event(),
        NOW,
    )
    .expect("stop");
    assert_eq!(moved.to_cancel, vec![check_run.to_string()]);
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Stopped);
    let reason = record.status_reason.expect("reason");
    assert!(reason.contains("coordinator step `check`"), "{reason}");
    assert!(
        !reason.contains("contradicts"),
        "a model's words are not Core's reason: {reason}"
    );
}

#[test]
fn the_step_the_coordinator_chooses_starts_first() {
    let (database, path, workspace) = workspace("move-next");
    let mut fields = coordinated(1);
    // Two steps ready once `read` succeeded: `check` and `side`, which waits for nothing.
    fields.steps.push(step("side", &[], &["notes/side.md"]));
    let (_, run) = running(&database, workspace, fields);
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Next {
                step: "side".to_string(),
            },
        ),
        event(),
        NOW,
    )
    .expect("next");
    // Choosing it again changes nothing, and is refused (sixth independent review, 29 Nov
    // 2026, finding 7).
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::Next {
                    step: "side".to_string(),
                },
            ),
            event(),
            NOW,
        ),
        "already chosen",
    );
    let reader = database.reader().expect("reader");
    assert_eq!(plan_moves(&reader, workspace, run).expect("moves").len(), 1);
    assert_eq!(
        plan_run(&reader, workspace, run)
            .unwrap()
            .unwrap()
            .next_step
            .as_deref(),
        Some("side")
    );
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("side");
    assert_eq!(
        plan_run(&reader, workspace, run)
            .unwrap()
            .unwrap()
            .next_step,
        None,
        "used once"
    );
}

/// The deadline of a run as stored.
fn deadline_of(path: &Path, run: RunId) -> Option<i64> {
    Connection::open(path)
        .expect("raw")
        .query_row(
            "SELECT deadline_at FROM runs WHERE id = ?1",
            [run.to_string()],
            |row| row.get(0),
        )
        .expect("run")
}

/// Independent review, 27 Nov 2026 (finding 3): a run started again (tried again, reworked, a
/// coordinator again) had no deadline, so the plan's deadline did not hold for it.
#[test]
fn every_run_a_step_gets_keeps_the_plans_deadline() {
    let (database, path, workspace) = workspace("deadline");
    let (_, run) = running(&database, workspace, coordinated(1));
    let deadline = NOW.unix_millis() + 2 * HOUR;
    let mut first = new_run(workspace);
    first.deadline_at = Some(Timestamp::from_unix_millis(deadline));
    let read_run = first.run;
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        first,
        events(),
        NOW,
    )
    .expect("read");
    assert_eq!(deadline_of(&path, read_run), Some(deadline));

    // Tried again after it failed.
    end_runs(&path, "FAILED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Failed("its run ended FAILED".to_string()),
        events(),
        NOW,
    )
    .expect("fail");
    let again = RunId::new(&mut SystemIds);
    assert!(
        retry_step(
            &database,
            workspace,
            run,
            "read",
            again,
            json!({}),
            events(),
            NOW
        )
        .expect("retry")
    );
    assert_eq!(deadline_of(&path, again), Some(deadline), "a retry");

    // Sent back by its coordinator, then the coordinator again.
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![output("notes/read.md")]),
        events(),
        NOW,
    )
    .expect("close");
    let check = new_run(workspace);
    let check_run = check.run;
    start_step(
        &database,
        workspace,
        run,
        "check",
        false,
        check,
        events(),
        NOW,
    )
    .expect("check");
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec!["Cite it.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
    let reworked = RunId::new(&mut SystemIds);
    assert!(
        rework_step(
            &database,
            workspace,
            run,
            "read",
            reworked,
            json!({}),
            events(),
            NOW
        )
        .expect("rework run")
    );
    assert_eq!(deadline_of(&path, reworked), Some(deadline), "a rework");
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![output("notes/read.md")]),
        events(),
        NOW,
    )
    .expect("close");
    let coordinator = RunId::new(&mut SystemIds);
    assert!(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            coordinator,
            json!({}),
            events(),
            NOW
        )
        .expect("again")
    );
    assert_eq!(
        deadline_of(&path, coordinator),
        Some(deadline),
        "a coordinator again"
    );
}

/// Independent review, 27 Nov 2026 (finding 5): a step that may act outside Delego ran again
/// beside another running step, because running again checked room as if it acted inside.
#[test]
fn a_step_that_may_act_outside_runs_alone_also_when_it_runs_again() {
    let (database, path, workspace) = workspace("alone-again");
    // `act` may act outside Delego; `check` waits for it and coordinates it; `side` is apart.
    let mut check = step("check", &["act"], &[]);
    check.coordinates = vec!["act".to_string()];
    let fields = PlanFields {
        name: "Act, then check".to_string(),
        steps: vec![step("act", &[], &[]), step("side", &[], &[]), check],
        limits: limits(),
    };
    let (_, run) = running(&database, workspace, fields);
    start_step(
        &database,
        workspace,
        run,
        "act",
        true,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("act alone");
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "act",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close act");
    let check = new_run(workspace);
    let check_run = check.run;
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("side");
    start_step(
        &database,
        workspace,
        run,
        "check",
        false,
        check,
        events(),
        NOW,
    )
    .expect("check");
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "act".to_string(),
                issues: vec!["Again.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    // `check`'s run ends; `side` still runs.
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'SUCCEEDED' WHERE id = ?1",
            [check_run.to_string()],
        )
        .expect("end check");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
    refused(
        rework_step(
            &database,
            workspace,
            run,
            "act",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "runs alone",
    );
}

/// Second independent review, 27 Nov 2026 (minor 1): with two steps failed, trying one again
/// made the plan run RUNNING, so the other could never be tried again.
#[test]
fn trying_one_failed_step_again_leaves_the_plan_waiting_for_the_other() {
    let (database, path, workspace) = workspace("two-failed");
    let fields = PlanFields {
        name: "Two at once".to_string(),
        steps: vec![step("a", &[], &[]), step("b", &[], &[])],
        limits: limits(),
    };
    let (_, run) = running(&database, workspace, fields);
    start_step(
        &database,
        workspace,
        run,
        "a",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("a");
    start_step(
        &database,
        workspace,
        run,
        "b",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("b");
    end_runs(&path, "FAILED");
    close_step(
        &database,
        workspace,
        run,
        "a",
        StepClose::Failed("a broke".to_string()),
        events(),
        NOW,
    )
    .expect("a fails");
    close_step(
        &database,
        workspace,
        run,
        "b",
        StepClose::Failed("b broke".to_string()),
        events(),
        NOW,
    )
    .expect("b fails while the plan waits");

    assert!(
        retry_step(
            &database,
            workspace,
            run,
            "a",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW
        )
        .expect("retry a")
    );
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Waiting, "`b` still failed");
    let reason = record.status_reason.expect("reason");
    assert!(
        reason.contains("`b`") && reason.contains("b broke"),
        "{reason}"
    );

    assert!(
        retry_step(
            &database,
            workspace,
            run,
            "b",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW
        )
        .expect("retry b")
    );
    assert_eq!(
        plan_run(&reader, workspace, run).unwrap().unwrap().status,
        PlanRunStatus::Running
    );
}

/// Second independent review, 27 Nov 2026 (minor 3): the room check of a coordinator run again
/// was untested. A coordinator that may act outside Delego runs alone when it runs again too.
#[test]
fn a_coordinator_that_may_act_outside_runs_alone_when_it_runs_again() {
    let (database, path, workspace) = workspace("coordinator-alone");
    let mut check = step("check", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    let fields = PlanFields {
        name: "Read, check, and a side step".to_string(),
        steps: vec![step("read", &[], &[]), check, step("side", &[], &[])],
        limits: limits(),
    };
    let (_, run) = running(&database, workspace, fields);
    start_step(
        &database,
        workspace,
        run,
        "read",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("read");
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close read");
    let check = new_run(workspace);
    let check_run = check.run;
    // The coordinator's run may act outside Delego: it ran alone.
    start_step(
        &database,
        workspace,
        run,
        "check",
        true,
        check,
        events(),
        NOW,
    )
    .expect("check");
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec!["Again.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
    assert!(
        rework_step(
            &database,
            workspace,
            run,
            "read",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW
        )
        .expect("rework run")
    );
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "read",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close read again");
    // `side` runs now; the coordinator may not run again beside it.
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        new_run(workspace),
        events(),
        NOW,
    )
    .expect("side");
    refused(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "runs alone",
    );
}

/// M6 T6.5: the window reads a plan run's moves as recorded, in the order they were made; a
/// refused move is not one of them, and another workspace reads none.
#[test]
fn a_plan_runs_moves_are_read_as_recorded_in_order_and_only_in_its_workspace() {
    let (database, path, workspace) = workspace("move-read");
    let (_, run) = running(&database, workspace, coordinated(1));
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    let reworked = record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec!["Cite the passage.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::Rework {
                    step: "merge".to_string(),
                    issues: vec!["Do it all again.".to_string()],
                },
            ),
            event(),
            NOW,
        ),
        "coordinate",
    );
    let marked = record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Mark {
                issue: "read-1-1".to_string(),
                resolved: true,
            },
        ),
        event(),
        NOW,
    )
    .expect("mark");

    let reader = database.reader().expect("reader");
    let moves = plan_moves(&reader, workspace, run).expect("moves");
    assert_eq!(moves.len(), 2, "{moves:?}");
    assert_eq!(
        (
            moves[0].seq,
            moves[0].by_step.as_str(),
            moves[0].kind.as_str()
        ),
        (1, "check", "REWORK")
    );
    assert_eq!(moves[0].target.as_deref(), Some("read"));
    assert_eq!(moves[0].detail, reworked.detail);
    assert_eq!(moves[0].detail, json!({"issues": ["read-1-1"]}));
    assert_eq!((moves[1].seq, moves[1].kind.as_str()), (2, "MARK"));
    assert_eq!(moves[1].detail, marked.detail);
    assert_eq!(moves[1].detail, json!({"resolved": true}));

    let elsewhere = WorkspaceId::new(&mut SystemIds);
    assert!(
        plan_moves(&reader, elsewhere, run)
            .expect("moves")
            .is_empty(),
        "another workspace reads none of them"
    );
}

/// Third independent review, 28 Nov 2026 (finding 5): a step that runs while its plan waits
/// (another step failed while it ran, or it was tried again while another still failed) moves
/// and posts notes like any running step: a coordinator whose moves were refused there could end
/// with the work it checks counted as checked.
#[test]
fn a_step_running_while_its_plan_waits_still_moves_and_posts_notes() {
    let (database, path, workspace) = workspace("waiting-moves");
    // `read`, `check` (its coordinator), `merge`, and `side`, which waits for nothing.
    let mut fields = coordinated(1);
    fields.steps.push(step("side", &[], &[]));
    let (_, run) = running(&database, workspace, fields);
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    let side = new_run(workspace);
    let side_run = side.run;
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        side,
        events(),
        NOW,
    )
    .expect("side");
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'FAILED' WHERE id = ?1",
            [side_run.to_string()],
        )
        .expect("side's run fails");
    close_step(
        &database,
        workspace,
        run,
        "side",
        StepClose::Failed("side broke".to_string()),
        events(),
        NOW,
    )
    .expect("side fails");
    {
        let reader = database.reader().expect("reader");
        let record = plan_run(&reader, workspace, run).unwrap().unwrap();
        assert_eq!(record.status, PlanRunStatus::Waiting);
    }

    // `check` still runs: its rework and its note are recorded, as in a running plan.
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec!["Cite the passage.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("a rework while the plan waits");
    assert_eq!(
        status_of(&database, workspace, run, "read"),
        StepStatus::Rework
    );
    post_note(
        &database,
        workspace,
        note(check_run, NoteKind::Observation, "The passage is missing."),
        event(),
        NOW,
    )
    .expect("a note while the plan waits");

    // A step that does not run still moves nothing and posts nothing.
    refused(
        post_note(
            &database,
            workspace,
            note(side_run, NoteKind::Blocker, "I broke."),
            event(),
            NOW,
        ),
        "not running",
    );
    // `check` ends while the plan waits: it is closed as in a running plan, to run again once
    // `read` is redone (fourth independent review, 28 Nov 2026, finding 5a).
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'SUCCEEDED' WHERE id = ?1",
            [check_run.to_string()],
        )
        .expect("check's run ends");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(Vec::new()),
        events(),
        NOW,
    )
    .expect("check closes while the plan waits");
    assert_eq!(
        status_of(&database, workspace, run, "check"),
        StepStatus::Again
    );

    // Nothing starts while it waits: neither the reworked step nor its coordinator again.
    refused(
        rework_step(
            &database,
            workspace,
            run,
            "read",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "is not running",
    );
    refused(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            RunId::new(&mut SystemIds),
            json!({}),
            events(),
            NOW,
        ),
        "is not running",
    );
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Waiting);
    assert_eq!(
        status_of(&database, workspace, run, "read"),
        StepStatus::Rework
    );
}

/// Finding 5a too: a coordinator that recommends stopping while its plan waits stops it, and
/// the runs still going are named for Core to cancel.
#[test]
fn a_stop_move_while_the_plan_waits_stops_it() {
    let (database, path, workspace) = workspace("waiting-stop");
    let mut fields = coordinated(1);
    fields.steps.push(step("side", &[], &[]));
    let (_, run) = running(&database, workspace, fields);
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    let side = new_run(workspace);
    let side_run = side.run;
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        side,
        events(),
        NOW,
    )
    .expect("side");
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'FAILED' WHERE id = ?1",
            [side_run.to_string()],
        )
        .expect("side's run fails");
    close_step(
        &database,
        workspace,
        run,
        "side",
        StepClose::Failed("side broke".to_string()),
        events(),
        NOW,
    )
    .expect("side fails");
    let moved = record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Stop {
                reason: "The source contradicts itself.".to_string(),
            },
        ),
        event(),
        NOW,
    )
    .expect("a stop while the plan waits");
    assert_eq!(moved.to_cancel, vec![check_run.to_string()]);
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Stopped);
}

/// Third independent review, 28 Nov 2026 (finding 4): what a coordinated step wrote is hidden,
/// until its coordinator succeeded, from a step of the same plan run that does not wait for that
/// coordinator; `artifact.read` refuses it, whatever id a note or an issue passed on.
#[test]
fn what_a_coordinated_step_wrote_is_hidden_until_checked_from_a_step_not_waiting_for_its_check() {
    let (database, path, workspace) = workspace("hidden");
    // `read`, `check` (its coordinator), `merge` (waits for both), and `side` (waits for none).
    let mut fields = coordinated(1);
    fields.steps.push(step("side", &[], &[]));
    let (_, run) = running(&database, workspace, fields);
    let (read_run, check_run) = read_done_check_started(&database, &path, workspace, run);
    let side = new_run(workspace);
    let side_run = side.run;
    start_step(
        &database,
        workspace,
        run,
        "side",
        false,
        side,
        events(),
        NOW,
    )
    .expect("side");
    let written_by_read = read_run.to_string();
    // The version `read` recorded when it succeeded (`output("notes/read.md")`).
    let recorded = "artifact-notes/read.md";
    {
        let reader = database.reader().expect("reader");
        let hidden = |by: RunId| {
            hidden_from_run(&reader, workspace, by, &written_by_read, recorded).expect("hidden")
        };
        assert!(hidden(side_run), "`side` does not wait for `check`");
        assert!(!hidden(check_run), "its coordinator reads it");
        assert!(!hidden(read_run), "its own step reads it");
        assert!(
            !hidden(RunId::new(&mut SystemIds)),
            "a run of no plan is decided by the class alone"
        );
        let elsewhere = WorkspaceId::new(&mut SystemIds);
        assert!(
            !hidden_from_run(&reader, elsewhere, side_run, &written_by_read, recorded)
                .expect("hidden"),
            "another workspace learns nothing here"
        );
    }

    // Once its coordinator succeeded, its check is final: every step may read the version it
    // checked, and only that one (fourth independent review, 28 Nov 2026, finding 3): never a
    // version it sent back, nor one written before the last, whatever id a note passed on.
    end_runs(&path, "SUCCEEDED");
    close_step(
        &database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(Vec::new()),
        events(),
        NOW,
    )
    .expect("check succeeds");
    let reader = database.reader().expect("reader");
    let hidden = |by: RunId, artifact: &str| {
        hidden_from_run(&reader, workspace, by, &written_by_read, artifact).expect("hidden")
    };
    assert!(!hidden(side_run, recorded), "the checked version");
    assert!(
        hidden(side_run, "artifact-sent-back"),
        "a version it sent back"
    );
    assert!(
        !hidden(check_run, "artifact-sent-back"),
        "its coordinator reads any"
    );
    assert!(
        !hidden(read_run, "artifact-sent-back"),
        "its own step reads any"
    );
    drop(reader);
    // `merge`, which waits for the coordinator and takes `read`'s output, reads the version
    // `read` recorded, and no other (fifth independent review, 28 Nov 2026, finding 4c).
    let merge = new_run(workspace);
    let merge_run = merge.run;
    start_step(
        &database,
        workspace,
        run,
        "merge",
        false,
        merge,
        events(),
        NOW,
    )
    .expect("merge");
    let reader = database.reader().expect("reader");
    let hidden = |by: RunId, artifact: &str| {
        hidden_from_run(&reader, workspace, by, &written_by_read, artifact).expect("hidden")
    };
    assert!(!hidden(merge_run, recorded), "its input, as recorded");
    assert!(
        hidden(merge_run, "artifact-sent-back"),
        "not a version sent back"
    );
}

/// Fifth independent review, 28 Nov 2026 (finding 2): a move that changes nothing is refused,
/// and a plan run records at most [`PLAN_MOVES_MAX`] moves, so its record (and the window's
/// answer about it) stays bounded whatever a coordinator's model tries.
#[test]
fn a_move_that_changes_nothing_is_refused_and_a_plan_run_holds_a_bounded_number() {
    let (database, path, workspace) = workspace("moves-bounded");
    let (_, run) = running(&database, workspace, coordinated(1));
    let (_, check_run) = read_done_check_started(&database, &path, workspace, run);
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Rework {
                step: "read".to_string(),
                issues: vec!["Cite the passage.".to_string()],
            },
        ),
        event(),
        NOW,
    )
    .expect("rework");
    let mark = |resolved: bool| {
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::Mark {
                    issue: "read-1-1".to_string(),
                    resolved,
                },
            ),
            event(),
            NOW,
        )
    };
    // An open issue marked open changes nothing.
    refused(mark(false), "already open");
    mark(true).expect("resolved");
    refused(mark(true), "already resolved");

    // Toggled again and again, the moves stop at the bound.
    let mut resolved = false;
    loop {
        let reader = database.reader().expect("reader");
        let moves = plan_moves(&reader, workspace, run).expect("moves").len();
        drop(reader);
        if moves >= PLAN_MOVES_MAX {
            refused(mark(resolved), "at most");
            break;
        }
        mark(resolved).expect("a mark that changes the issue");
        resolved = !resolved;
    }
    let reader = database.reader().expect("reader");
    assert_eq!(
        plan_moves(&reader, workspace, run).expect("moves").len(),
        PLAN_MOVES_MAX
    );
    drop(reader);
    // A recommendation to stop is never refused by the bound (sixth independent review, 29 Nov
    // 2026): it ends the plan run, and no move is recorded after it.
    record_move(
        &database,
        workspace,
        a_move(
            check_run,
            Move::Stop {
                reason: "The source contradicts itself.".to_string(),
            },
        ),
        event(),
        NOW,
    )
    .expect("a stop after the bound");
    let reader = database.reader().expect("reader");
    let record = plan_run(&reader, workspace, run).unwrap().unwrap();
    assert_eq!(record.status, PlanRunStatus::Stopped);
    assert_eq!(
        plan_moves(&reader, workspace, run).expect("moves").len(),
        PLAN_MOVES_MAX + 1
    );
}

/// Fifth independent review, 28 Nov 2026 (finding 3): a version written when a step's tools
/// were recorded by id and class only still reads, so one old version breaks no plan of the
/// workspace; its tools have no version, which no tool resolved now has, so Core holds its steps.
#[test]
fn a_version_whose_tools_were_recorded_by_id_and_class_only_still_reads() {
    let (database, path, workspace) = workspace("old-tools");
    let (plan, _) = running(&database, workspace, two_steps());
    let old = json!([{"key": "read", "agent_id": "delego/investigator", "agent_version": 1,
                      "goal": "Do the read part.",
                      "task": {"config": {"data_class": "INTERNAL"}, "acceptance": {}},
                      "waits_for": [], "inputs": [], "outputs": ["notes/read.md"],
                      "tools": [{"tool_id": "workspace.search", "class": "R1"}]}]);
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE plans SET steps_json = ?1 WHERE id = ?2",
            [old.to_string(), plan.clone()],
        )
        .expect("as written by 523583f");
    let reader = database.reader().expect("reader");
    let versions = plan_versions(&reader, workspace, &plan).expect("still reads");
    let tool = &versions[0].fields.steps[0].tools[0];
    assert_eq!(tool.tool_id, "workspace.search");
    assert_eq!(
        tool.version, "",
        "no version: no tool resolved now matches it"
    );
    assert!(!tool.egress);
    assert_eq!(
        delego_ledger::plans(&reader, workspace)
            .expect("every plan")
            .len(),
        1
    );
}

/// Sixth independent review, 29 Nov 2026 (finding B): a plan version is at most
/// [`PLAN_VERSION_MAX_BYTES`] of steps, so a plan's answers stay far below one message's limit
/// whatever its steps say; a plan as people write them is far smaller.
#[test]
fn a_plan_version_is_bounded_in_size() {
    let (database, _path, workspace) = workspace("version-size");
    let mut fields = two_steps();
    let wide = char::from_u32(0x1F600).expect("a four-byte character");
    for step in &mut fields.steps {
        step.task["config"]["notes"] =
            json!(std::iter::repeat_n(wide, PLAN_VERSION_MAX_BYTES / 4).collect::<String>());
    }
    refused(
        add_plan(
            &database,
            workspace,
            PlanId::new(&mut SystemIds),
            fields,
            event(),
            NOW,
        ),
        "at most",
    );
    add_plan(
        &database,
        workspace,
        PlanId::new(&mut SystemIds),
        two_steps(),
        event(),
        NOW,
    )
    .expect("a plan as people write them");
}

/// Eighth independent review, 30 Nov 2026 (finding 2): a RUNNING plan run that cannot go on
/// for now shows why, once, and stays RUNNING; its next step started clears the reason. A plan
/// run that waits for the person is left as it is.
#[test]
fn a_delayed_plan_run_stays_running_shows_why_once_and_clears_when_a_step_starts() {
    let (database, path, workspace) = workspace("delayed");
    let (_, run) = running(&database, workspace, two_steps());
    let reason = "step `read` cannot start now: the provider `remote` is disabled";
    let shown = || {
        let reader = database.reader().expect("reader");
        let record = plan_run(&reader, workspace, run).unwrap().unwrap();
        (record.status, record.status_reason)
    };
    assert!(delay_plan_run(&database, workspace, run, reason, event(), NOW).expect("delay"));
    assert!(
        !delay_plan_run(&database, workspace, run, reason, event(), NOW).expect("again"),
        "already shown"
    );
    assert_eq!(shown(), (PlanRunStatus::Running, Some(reason.to_string())));
    assert_eq!(
        kinds(&path, &run.to_string(), "plan.delayed"),
        ["plan.delayed"]
    );
    assert!(
        start_step(
            &database,
            workspace,
            run,
            "read",
            false,
            new_run(workspace),
            events(),
            NOW,
        )
        .expect("read starts")
    );
    assert_eq!(shown(), (PlanRunStatus::Running, None));
    // A plan run that waits for the person keeps its own reason.
    assert!(hold_plan_run(&database, workspace, run, "held", event(), NOW).expect("hold"));
    assert!(!delay_plan_run(&database, workspace, run, reason, event(), NOW).expect("waiting"));
    assert_eq!(shown(), (PlanRunStatus::Waiting, Some("held".to_string())));
}
