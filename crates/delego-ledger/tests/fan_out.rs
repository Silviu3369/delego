//! Fan-out and merge in the ledger (M6 T6.6; ADR-034 §4). A fan-out step runs the same brief
//! over each item of a list, each item its own task; its outputs name the item with `{n}`, so no
//! two items own one output; only steps whose tools stay up to R2 fan out. Each item's task is
//! created once, with at most 3 runs of a plan at once. A step that waits for a fan-out starts
//! only once every item succeeded, and takes their outputs as exact versions.

use delego_domain::{
    Clock, EventId, PlanId, PlanRunId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    FanOut, ItemAgain, LedgerError, NewRun, PLAN_FAN_OUT_ITEMS_MAX, PlanFields, PlanLimits,
    PlanRunStatus, PlanStep, StepClose, StepInput, StepOutput, StepStatus, StepTool, add_plan,
    check_plan, close_item, item_outputs, plan_run, retry_items, retry_step, start_item,
    start_plan_run, start_step, stop_plan_run,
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
        "fan-out-{name}-{}-{}",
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

fn tool(id: &str, class: &str) -> StepTool {
    StepTool {
        tool_id: id.to_string(),
        version: "1".to_string(),
        class: class.to_string(),
        egress: false,
        connection: None,
        destination: None,
    }
}

fn step(key: &str, waits_for: &[&str], outputs: &[&str]) -> PlanStep {
    PlanStep {
        tools: vec![tool("artifact.write", "R2")],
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

/// `read` over `items` (at most `max`), each writing `notes/read-{n}.md`; `merge` waits for it
/// and takes every item's output.
fn fanned(items: &[&str], max: u32) -> PlanFields {
    let mut read = step("read", &[], &["notes/read-{n}.md"]);
    read.fan_out = Some(FanOut {
        items: items.iter().map(|item| item.to_string()).collect(),
        max_items: max,
    });
    let mut merge = step("merge", &["read"], &["notes/merged.md"]);
    merge.inputs = vec![StepInput {
        step: "read".to_string(),
        path: "notes/read-{n}.md".to_string(),
    }];
    PlanFields {
        name: "Read each, then merge".to_string(),
        steps: vec![read, merge],
        limits: PlanLimits {
            model_calls: 60,
            total_tokens: 400_000,
            rework_rounds: 1,
            deadline_ms: 2 * HOUR,
        },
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

/// Ends every run of the database as `status`, as the worker would.
fn end_runs(path: &Path, status: &str) {
    Connection::open(path)
        .expect("raw")
        .execute("UPDATE runs SET status = ?1", [status])
        .expect("end runs");
}

/// A plan added and run: the plan run's id.
fn running(database: &Database, workspace: WorkspaceId, fields: PlanFields) -> PlanRunId {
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
    run
}

#[test]
fn a_fan_out_step_is_checked_when_written() {
    check_plan(&fanned(&["a.md", "b.md", "c.md"], 5)).expect("a fan-out and its merge");

    let with = |change: &dyn Fn(&mut PlanFields)| {
        let mut fields = fanned(&["a.md", "b.md"], 3);
        change(&mut fields);
        check_plan(&fields)
    };
    refused(
        with(&|fields| fields.steps[0].tools.push(tool("repository.publish", "R3"))),
        "a fan-out step's tools stay up to R2",
    );
    refused(
        with(&|fields| fields.steps[0].outputs = vec!["notes/read.md".to_string()]),
        "names its item with `{n}`",
    );
    refused(
        with(&|fields| fields.steps[1].outputs = vec!["notes/merged-{n}.md".to_string()]),
        "only a fan-out step's outputs name `{n}`",
    );
    refused(
        with(&|fields| {
            fields.steps[0]
                .fan_out
                .as_mut()
                .expect("fan-out")
                .items
                .clear()
        }),
        "has from 1 item",
    );
    refused(
        with(&|fields| {
            let fan_out = fields.steps[0].fan_out.as_mut().expect("fan-out");
            fan_out.items = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        }),
        "more items than its limit",
    );
    refused(
        with(&|fields| {
            fields.steps[0].fan_out.as_mut().expect("fan-out").max_items =
                PLAN_FAN_OUT_ITEMS_MAX as u32 + 1;
        }),
        "at most",
    );
    refused(
        with(&|fields| fields.steps[0].fan_out.as_mut().expect("fan-out").items[0] = String::new()),
        "item",
    );
    refused(
        with(&|fields| {
            fields.steps[0].fan_out.as_mut().expect("fan-out").items[0] = "x".repeat(501)
        }),
        "item",
    );
    refused(
        with(&|fields| {
            let mut first = step("first", &[], &["notes/first.md"]);
            first.fan_out = None;
            fields.steps.insert(0, first);
            fields.steps[1].waits_for = vec!["first".to_string()];
            fields.steps[1].coordinates = vec!["first".to_string()];
        }),
        "a fan-out step coordinates nothing",
    );
    // Another step owning one of its items' outputs, while both may run at once.
    refused(
        with(&|fields| fields.steps.push(step("other", &[], &["notes/read-2.md"]))),
        "may run at once and both own",
    );
    // A fan-out step takes no fan-out's items as its inputs.
    refused(
        with(&|fields| {
            let mut again = step("again", &["read"], &["notes/again-{n}.md"]);
            again.fan_out = Some(FanOut {
                items: vec!["x".into()],
                max_items: 1,
            });
            again.inputs = vec![StepInput {
                step: "read".to_string(),
                path: "notes/read-{n}.md".to_string(),
            }];
            fields.steps.push(again);
        }),
        "a fan-out step takes no fan-out's outputs",
    );
    // A merge that does not wait for the fan-out takes nothing from it.
    refused(
        with(&|fields| fields.steps[1].waits_for.clear()),
        "which it does not wait for",
    );
    // Each item owns its own paths.
    let read = &fanned(&["a"], 2).steps[0];
    assert_eq!(item_outputs(read, 2), vec!["notes/read-2.md".to_string()]);
}

#[test]
fn a_plan_run_starts_with_each_item_pending_and_starts_each_once_at_most_three_at_once() {
    let (database, path, workspace) = workspace("start");
    let run = running(
        &database,
        workspace,
        fanned(&["a.md", "b.md", "c.md", "d.md"], 4),
    );
    let read = |database: &Database| {
        plan_run(&database.reader().expect("reader"), workspace, run)
            .expect("read")
            .expect("plan run")
    };
    let record = read(&database);
    let fan_out = &record.steps[0];
    assert!(fan_out.fan_out);
    assert_eq!(fan_out.items.len(), 4);
    assert!(
        fan_out
            .items
            .iter()
            .all(|item| item.status == StepStatus::Pending && item.added_by == "plan")
    );
    assert_eq!(fan_out.items[1].text, "b.md");

    // A fan-out step has no task of its own: its items start.
    refused(
        start_step(
            &database,
            workspace,
            run,
            "read",
            false,
            new_run(workspace),
            events(),
            NOW,
        ),
        "start its items",
    );
    for item in 1..=3 {
        assert!(
            start_item(
                &database,
                workspace,
                run,
                "read",
                item,
                new_run(workspace),
                events(),
                NOW
            )
            .expect("start")
        );
    }
    // Started before: nothing written.
    assert!(
        !start_item(
            &database,
            workspace,
            run,
            "read",
            1,
            new_run(workspace),
            events(),
            NOW
        )
        .expect("once")
    );
    refused(
        start_item(
            &database,
            workspace,
            run,
            "read",
            4,
            new_run(workspace),
            events(),
            NOW,
        ),
        "at most 3",
    );
    refused(
        start_item(
            &database,
            workspace,
            run,
            "read",
            5,
            new_run(workspace),
            events(),
            NOW,
        ),
        "no item 5",
    );
    assert_eq!(
        count(&path, "SELECT count(*) FROM tasks"),
        3,
        "one task per item started"
    );
    let record = read(&database);
    assert_eq!(record.steps[0].status, StepStatus::Running);
    assert_eq!(
        record.steps[0].runs.len(),
        3,
        "the step lists its items' runs"
    );
    // The merge waits for every item.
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
}

#[test]
fn a_fan_out_succeeds_once_every_item_succeeded_with_each_items_outputs() {
    let (database, path, workspace) = workspace("close");
    let run = running(&database, workspace, fanned(&["a.md", "b.md"], 2));
    for item in 1..=2 {
        start_item(
            &database,
            workspace,
            run,
            "read",
            item,
            new_run(workspace),
            events(),
            NOW,
        )
        .expect("start");
    }
    end_runs(&path, "SUCCEEDED");
    // An item succeeds only with its own output.
    refused(
        close_item(
            &database,
            workspace,
            run,
            "read",
            1,
            StepClose::Succeeded(vec![output("notes/read-2.md")]),
            events(),
            NOW,
        ),
        "does not own `notes/read-2.md`",
    );
    assert!(
        close_item(
            &database,
            workspace,
            run,
            "read",
            2,
            StepClose::Succeeded(vec![output("notes/read-2.md")]),
            events(),
            NOW,
        )
        .expect("item 2")
    );
    let record = plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run");
    assert_eq!(
        record.steps[0].status,
        StepStatus::Running,
        "item 1 still runs"
    );
    assert!(
        close_item(
            &database,
            workspace,
            run,
            "read",
            1,
            StepClose::Succeeded(vec![output("notes/read-1.md")]),
            events(),
            NOW,
        )
        .expect("item 1")
    );
    let record = plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run");
    let fan_out = &record.steps[0];
    assert_eq!(fan_out.status, StepStatus::Succeeded);
    let paths: Vec<&str> = fan_out.outputs.iter().map(|o| o.path.as_str()).collect();
    assert_eq!(
        paths,
        ["notes/read-1.md", "notes/read-2.md"],
        "in item order"
    );
    assert!(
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
        .expect("the merge starts")
    );
}

#[test]
fn a_failed_item_fails_its_fan_out_and_the_plan_waits_and_a_stop_cancels_item_runs() {
    let (database, path, workspace) = workspace("fail");
    let run = running(&database, workspace, fanned(&["a.md", "b.md"], 2));
    for item in 1..=2 {
        start_item(
            &database,
            workspace,
            run,
            "read",
            item,
            new_run(workspace),
            events(),
            NOW,
        )
        .expect("start");
    }
    Connection::open(&path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = 'FAILED' WHERE id = (SELECT id FROM runs ORDER BY rowid LIMIT 1)",
            [],
        )
        .expect("item 1's run failed");
    assert!(
        close_item(
            &database,
            workspace,
            run,
            "read",
            1,
            StepClose::Failed("its check did not pass".to_string()),
            events(),
            NOW,
        )
        .expect("item 1 failed")
    );
    let record = plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run");
    assert_eq!(record.status, PlanRunStatus::Waiting);
    assert_eq!(record.steps[0].status, StepStatus::Failed);
    assert_eq!(record.steps[0].items[0].status, StepStatus::Failed);
    assert!(
        record
            .status_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("item 1")),
        "{:?}",
        record.status_reason
    );
    // Item 2's run has not ended: a stop names it for Core to cancel.
    let to_cancel = stop_plan_run(
        &database,
        workspace,
        run,
        "desktop",
        "stopped",
        event(),
        NOW,
    )
    .expect("stop");
    assert_eq!(to_cancel.len(), 1, "{to_cancel:?}");
    let record = plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run");
    assert_eq!(record.steps[0].items[1].status, StepStatus::Stopped);
}

/// Ends the latest run of item `item`'s task as `status`, as the worker would.
fn end_item_run(path: &Path, item: u32, status: &str) {
    Connection::open(path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = ?2 WHERE rowid = (SELECT MAX(r.rowid) FROM runs r
               JOIN plan_run_items i ON i.task_id = r.task_id WHERE i.item = ?1)",
            delego_storage::rusqlite::params![item, status],
        )
        .expect("end the item's run");
}

fn again(item: u32) -> ItemAgain {
    ItemAgain {
        item,
        run: RunId::new(&mut SystemIds),
        pinned_config: json!({"agent": {"id": "delego/investigator", "version": 1}}),
        event: event(),
    }
}

#[test]
fn only_a_fan_outs_failed_items_are_tried_again_each_with_a_new_run_of_its_own_task() {
    let (database, path, workspace) = workspace("retry");
    let run = running(&database, workspace, fanned(&["a.md", "b.md", "c.md"], 3));
    for item in 1..=3 {
        start_item(
            &database,
            workspace,
            run,
            "read",
            item,
            new_run(workspace),
            events(),
            NOW,
        )
        .expect("start");
    }
    end_item_run(&path, 1, "FAILED");
    end_item_run(&path, 2, "SUCCEEDED");
    let close = |item: u32, close: StepClose| {
        close_item(
            &database,
            workspace,
            run,
            "read",
            item,
            close,
            events(),
            NOW,
        )
        .expect("close")
    };
    assert!(close(
        1,
        StepClose::Failed("its run ended FAILED".to_string())
    ));
    assert!(close(
        2,
        StepClose::Succeeded(vec![output("notes/read-2.md")])
    ));
    // Item 3 is closed as failed while its run is still recorded as running: nothing is tried
    // again until every failed item's run ended.
    assert!(close(
        3,
        StepClose::Failed("its check did not pass".to_string())
    ));
    let retry = |agains: Vec<ItemAgain>| {
        retry_items(&database, workspace, run, "read", agains, event(), NOW)
    };
    assert!(!retry(vec![again(1), again(3)]).expect("not yet"));
    assert_eq!(
        count(&path, "SELECT COUNT(*) FROM runs"),
        3,
        "nothing was written"
    );
    end_item_run(&path, 3, "FAILED");

    refused(
        retry(vec![again(2)]),
        "item 2 of step `read` has not failed",
    );
    refused(retry(vec![again(1)]), "each failed item");
    refused(retry(vec![again(1), again(1), again(3)]), "once");
    refused(
        retry_items(
            &database,
            workspace,
            run,
            "merge",
            vec![again(1)],
            event(),
            NOW,
        ),
        "has not failed",
    );
    // The step has no task of its own to run again.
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
        "fans out",
    );
    assert!(retry(vec![again(3), again(1)]).expect("tried again"));

    let record = plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run");
    assert_eq!(record.status, PlanRunStatus::Running);
    assert_eq!(record.status_reason, None);
    let read = &record.steps[0];
    assert_eq!(read.status, StepStatus::Running);
    assert_eq!(read.reason, None);
    let statuses: Vec<StepStatus> = read.items.iter().map(|item| item.status).collect();
    assert_eq!(
        statuses,
        [
            StepStatus::Running,
            StepStatus::Succeeded,
            StepStatus::Running
        ]
    );
    let runs: Vec<usize> = read.items.iter().map(|item| item.runs.len()).collect();
    assert_eq!(
        runs,
        [2, 1, 2],
        "each failed item a new run of its own task"
    );
    assert_eq!(count(&path, "SELECT COUNT(*) FROM tasks"), 3, "no new task");
    assert_eq!(
        count(
            &path,
            "SELECT COUNT(*) FROM events WHERE kind = 'plan.items_retried'"
        ),
        1
    );
    // A second try is refused: the plan run no longer waits.
    refused(retry(vec![again(1), again(3)]), "has not failed");
}
