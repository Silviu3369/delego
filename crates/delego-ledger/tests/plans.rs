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
    LedgerError, NewNote, NewRun, NoteKind, PlanFields, PlanLimits, PlanRunStatus, PlanStep,
    StepClose, StepInput, StepOutput, StepStatus, StreamId, add_plan, close_step, hold_plan_run,
    plan_notes, plan_run, plan_runs, plan_versions, post_note, retry_step, start_plan_run,
    start_step, stop_plan_run, update_plan, verify_chain,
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
        key: key.to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: format!("Do the {key} part."),
        task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
        waits_for: waits_for.iter().map(|key| key.to_string()).collect(),
        inputs: Vec::new(),
        outputs: outputs.iter().map(|path| path.to_string()).collect(),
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
        "only the latest version",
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
