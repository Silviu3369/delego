//! Fan-out and merge in the ledger (M6 T6.6; ADR-034 §4). A fan-out step runs the same brief
//! over each item of a list, each item its own task; its outputs name the item with `{n}`, so no
//! two items own one output; only steps whose tools stay up to R2 fan out. Each item's task is
//! created once, with at most 3 runs of a plan at once. A step that waits for a fan-out starts
//! only once every item succeeded, and takes their outputs as exact versions.

use delego_domain::{
    Clock, ConnectionId, DataClass, DocumentRemovalId, EventId, PlanId, PlanRunId, RunId, SourceId,
    SyncId, SyncSourceId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    FanOut, ITEMS_OF_THE_PLAN, ItemAgain, LedgerError, Move, NewAccount, NewMove, NewRun,
    NewSyncSource, PLAN_FAN_OUT_ITEMS_MAX, PLAN_FAN_OUT_OUTPUTS_MAX, PLAN_ISSUES_MAX, PlanFields,
    PlanLimits, PlanRunRecord, PlanRunStart, PlanRunStatus, PlanStep, RemovalReason, StepClose,
    StepInput, StepOutput, StepStatus, StepTool, StreamId, SyncEnd, SyncStartedBy, SyncStop,
    SyncedFile, UnderSync, add_account, add_plan, add_sync_source, begin_sync, check_plan,
    close_item, close_step, end_sync, item_outputs, keep_synced_file, plan_issues, plan_run,
    record_move, record_repository, remove_synced_file, retry_items, retry_step, rework_item,
    run_coordinator_again, start_item, start_plan_run, start_plan_run_with, start_step,
    stop_plan_run, stream_events,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};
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
        from_sync: false,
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
                from_sync: false,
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

// ---- The coordinator and a fan-out (M6 T6.6; ADR-034 §8) ----

/// `read` fans out over two items (at most 3); `check` coordinates it; `merge` waits for both.
fn checked_fan_out(rework_rounds: u32) -> PlanFields {
    let mut fields = fanned(&["a.md", "b.md"], 3);
    let mut check = step("check", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    fields.steps[1].waits_for = vec!["read".to_string(), "check".to_string()];
    fields.steps.insert(1, check);
    fields.limits.rework_rounds = rework_rounds;
    fields
}

/// A run whose pinned configuration names its data class, as Core pins every run's.
fn run_of_class(workspace: WorkspaceId, class: &str) -> NewRun {
    let mut run = new_run(workspace);
    run.pinned_config["data_class"] = json!(class);
    run
}

fn a_move(run: RunId, action: Move, class: &str) -> NewMove {
    NewMove {
        run,
        action,
        idempotency_key: format!("delego-op-{}", event()),
        data_class: class.to_string(),
    }
}

/// Both items of `read` ran and succeeded, and `check` started: its run.
fn items_done_check_started(
    database: &Database,
    path: &Path,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> RunId {
    for item in 1..=2 {
        start_item(
            database,
            workspace,
            run,
            "read",
            item,
            run_of_class(workspace, "INTERNAL"),
            events(),
            NOW,
        )
        .expect("start");
    }
    end_runs(path, "SUCCEEDED");
    for item in 1..=2 {
        close_item(
            database,
            workspace,
            run,
            "read",
            item,
            StepClose::Succeeded(vec![output(&format!("notes/read-{item}.md"))]),
            events(),
            NOW,
        )
        .expect("close");
    }
    let check = run_of_class(workspace, "INTERNAL");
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
    check_run
}

fn record_of(database: &Database, workspace: WorkspaceId, run: PlanRunId) -> PlanRunRecord {
    plan_run(&database.reader().expect("reader"), workspace, run)
        .expect("read")
        .expect("run")
}

/// The coordinator's run ends: it waits to run again after the work it sent back.
fn end_check(database: &Database, path: &Path, workspace: WorkspaceId, run: PlanRunId) {
    end_runs(path, "SUCCEEDED");
    close_step(
        database,
        workspace,
        run,
        "check",
        StepClose::Succeeded(vec![]),
        events(),
        NOW,
    )
    .expect("close check");
}

#[test]
fn a_coordinator_sends_back_one_item_and_only_that_item_runs_again_within_its_own_rounds() {
    let (database, path, workspace) = workspace("rework-item");
    let run = running(&database, workspace, checked_fan_out(1));
    let check_run = items_done_check_started(&database, &path, workspace, run);
    let moved = |action: Move| {
        record_move(
            &database,
            workspace,
            a_move(check_run, action, "INTERNAL"),
            event(),
            NOW,
        )
    };
    let issues = vec!["Cite the passage for the total.".to_string()];
    // A fan-out is sent back item by item, and only an item it has.
    refused(
        moved(Move::Rework {
            step: "read".to_string(),
            issues: issues.clone(),
        }),
        "send back the item",
    );
    refused(
        moved(Move::ReworkItem {
            step: "read".to_string(),
            item: 3,
            issues: issues.clone(),
        }),
        "has no item 3",
    );
    let record = moved(Move::ReworkItem {
        step: "read".to_string(),
        item: 2,
        issues: issues.clone(),
    })
    .expect("rework item 2");
    assert_eq!(record.kind, "REWORK");
    assert_eq!(record.detail["item"], 2);
    assert_eq!(record.detail["issues"], json!(["read.2-1-1"]));
    let issues_recorded =
        plan_issues(&database.reader().expect("reader"), workspace, run).expect("issues");
    assert_eq!(issues_recorded[0].item, Some(2));
    let shown = record_of(&database, workspace, run);
    assert_eq!(shown.steps[0].status, StepStatus::Rework);
    assert_eq!(shown.steps[0].items[0].status, StepStatus::Succeeded);
    assert_eq!(shown.steps[0].items[1].status, StepStatus::Rework);

    // Not while its coordinator runs; then only the item sent back, as a new run of its task.
    let again = || RunId::new(&mut SystemIds);
    let rework = |item: u32, run_id: RunId| {
        rework_item(
            &database,
            workspace,
            run,
            "read",
            item,
            run_id,
            json!({"data_class": "INTERNAL"}),
            events(),
            NOW,
        )
    };
    refused(rework(2, again()), "its coordinator still runs");
    end_check(&database, &path, workspace, run);
    refused(rework(1, again()), "was not sent back");
    assert!(rework(2, again()).expect("item 2 again"));
    let shown = record_of(&database, workspace, run);
    assert_eq!(shown.steps[0].status, StepStatus::Running);
    assert_eq!(shown.steps[0].items[1].status, StepStatus::Running);
    let runs: Vec<usize> = shown.steps[0]
        .items
        .iter()
        .map(|item| item.runs.len())
        .collect();
    assert_eq!(runs, [1, 2], "only item 2 runs again");
    assert_eq!(count(&path, "SELECT COUNT(*) FROM tasks"), 3, "no new task");

    // It succeeds again: the step succeeds, the coordinator runs again; item 2 has no round
    // left, item 1 its own.
    end_runs(&path, "SUCCEEDED");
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
        .expect("close")
    );
    assert_eq!(
        record_of(&database, workspace, run).steps[0].status,
        StepStatus::Succeeded
    );
    let check_again = RunId::new(&mut SystemIds);
    assert!(
        run_coordinator_again(
            &database,
            workspace,
            run,
            "check",
            check_again,
            json!({"data_class": "INTERNAL"}),
            events(),
            NOW,
        )
        .expect("again")
    );
    let moved_again = |action: Move| {
        record_move(
            &database,
            workspace,
            a_move(check_again, action, "INTERNAL"),
            event(),
            NOW,
        )
    };
    refused(
        moved_again(Move::ReworkItem {
            step: "read".to_string(),
            item: 2,
            issues: issues.clone(),
        }),
        "no rework round left for item 2",
    );
    let record = moved_again(Move::ReworkItem {
        step: "read".to_string(),
        item: 1,
        issues,
    })
    .expect("item 1 has its own round");
    assert_eq!(record.detail["issues"], json!(["read.1-1-1"]));
}

#[test]
fn q24_a_coordinator_adds_an_item_within_the_limit_never_above_its_items_class() {
    let (database, path, workspace) = workspace("add-item");
    let run = running(&database, workspace, checked_fan_out(1));
    let check_run = items_done_check_started(&database, &path, workspace, run);
    let added = |text: &str, class: &str| {
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::AddItem {
                    step: "read".to_string(),
                    text: text.to_string(),
                },
                class,
            ),
            event(),
            NOW,
        )
    };
    // Its text reaches an INTERNAL run: a CONFIDENTIAL coordinator adds nothing.
    refused(added("The June notes", "CONFIDENTIAL"), "above");
    refused(added("Two\nlines", "INTERNAL"), "no control characters");
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                check_run,
                Move::AddItem {
                    step: "merge".to_string(),
                    text: "x".to_string(),
                },
                "INTERNAL",
            ),
            event(),
            NOW,
        ),
        "does not coordinate",
    );
    let record = added("The June notes", "INTERNAL").expect("added");
    assert_eq!(
        (record.kind.as_str(), record.target.as_deref()),
        ("ADD_ITEM", Some("read"))
    );
    assert_eq!(record.detail["item"], 3);
    // Its limit is three.
    refused(added("The July notes", "INTERNAL"), "limit of 3 items");

    let shown = record_of(&database, workspace, run);
    assert_eq!(shown.steps[0].status, StepStatus::Rework);
    let third = &shown.steps[0].items[2];
    assert_eq!(
        (third.item, third.text.as_str(), third.added_by.as_str()),
        (3, "The June notes", "check")
    );
    assert_eq!(third.status, StepStatus::Pending);

    // It starts once its coordinator's run ended, as its own task; the step runs, then succeeds
    // with every item's output in item order, and the coordinator runs again.
    let start = || {
        start_item(
            &database,
            workspace,
            run,
            "read",
            3,
            run_of_class(workspace, "INTERNAL"),
            events(),
            NOW,
        )
    };
    refused(start(), "its coordinator still runs");
    end_check(&database, &path, workspace, run);
    assert_eq!(
        status_of(&database, workspace, run, "check"),
        StepStatus::Again
    );
    assert!(start().expect("item 3"));
    assert_eq!(
        record_of(&database, workspace, run).steps[0].status,
        StepStatus::Running
    );
    assert_eq!(
        count(&path, "SELECT COUNT(*) FROM tasks"),
        4,
        "one task more"
    );
    end_runs(&path, "SUCCEEDED");
    assert!(
        close_item(
            &database,
            workspace,
            run,
            "read",
            3,
            StepClose::Succeeded(vec![output("notes/read-3.md")]),
            events(),
            NOW,
        )
        .expect("close")
    );
    let shown = record_of(&database, workspace, run);
    assert_eq!(shown.steps[0].status, StepStatus::Succeeded);
    let paths: Vec<&str> = shown.steps[0]
        .outputs
        .iter()
        .map(|output| output.path.as_str())
        .collect();
    assert_eq!(
        paths,
        ["notes/read-1.md", "notes/read-2.md", "notes/read-3.md"]
    );
}

fn status_of(database: &Database, workspace: WorkspaceId, run: PlanRunId, key: &str) -> StepStatus {
    record_of(database, workspace, run)
        .steps
        .into_iter()
        .find(|step| step.key == key)
        .expect("step")
        .status
}

/// Independent review of T6.6 (finding 1): two outputs of one fan-out step gave two items, or one
/// item twice, the same path (`notes/{n}.md` and `notes/1{n}.md`: items 1 and 11 both own
/// `notes/11.md`). Every item's paths are compared, without case.
#[test]
fn q24_no_two_items_of_a_fan_out_own_one_output() {
    let with_outputs = |outputs: &[&str], max: u32| {
        let mut fields = fanned(&["a.md"], max);
        fields.steps[0].outputs = outputs.iter().map(|path| path.to_string()).collect();
        fields.steps[1].inputs = Vec::new();
        check_plan(&fields)
    };
    refused(
        with_outputs(&["notes/{n}.md", "notes/1{n}.md"], 12),
        "notes/11.md",
    );
    refused(
        with_outputs(&["notes/{n}1.md", "notes/1{n}.md"], 1),
        "notes/11.md",
    );
    refused(
        with_outputs(&["notes/{n}.md", "NOTES/1{n}.MD"], 11),
        "notes/11.md",
    );
    // With fewer items, the same outputs never meet.
    with_outputs(&["notes/{n}.md", "notes/1{n}.md"], 8).expect("items 1 to 8 own distinct paths");
    // And the items of all a plan's fan-outs own at most 16 outputs together, so one run's
    // record stays bounded.
    let bound = format!("at most {PLAN_FAN_OUT_OUTPUTS_MAX} outputs");
    refused(
        with_outputs(&["a/{n}.md", "b/{n}.md", "c/{n}.md"], 6),
        &bound,
    );
    with_outputs(&["a/{n}.md", "b/{n}.md"], 8).expect("16 outputs");
    let mut two = fanned(&["a.md"], 12);
    let mut other = two.steps[0].clone();
    other.key = "other".to_string();
    other.outputs = vec!["other/{n}.md".to_string()];
    other.fan_out = Some(FanOut {
        items: vec!["b.md".to_string()],
        max_items: 4,
        from_sync: false,
    });
    two.steps[1].inputs = Vec::new();
    two.steps.push(other);
    check_plan(&two).expect("12 and 4 outputs");
    two.steps[2].fan_out = Some(FanOut {
        items: vec!["b.md".to_string()],
        max_items: 5,
        from_sync: false,
    });
    refused(check_plan(&two), &bound);
}

/// M8 T8.9 (Silviu, 13 Dec 2026): a fan-out whose runs write no file (their work is what they
/// record, such as proposals for the person) owns no output. No step can take an output from
/// it, and each of its items counts as one output in the plan's bound, so one plan run's record
/// stays as bounded as before.
#[test]
fn a_fan_out_whose_runs_write_nothing_owns_no_output_and_each_item_counts_in_the_bound() {
    let mut fields = fanned(&["a.md", "b.md", "c.md"], 12);
    fields.steps[0].outputs = Vec::new();
    fields.steps.truncate(1);
    check_plan(&fields).expect("a fan-out that owns no output");
    assert_eq!(item_outputs(&fields.steps[0], 3), Vec::<String>::new());

    // A later step takes nothing from it: it owns nothing to take.
    let mut taking = fanned(&["a.md"], 2);
    taking.steps[0].outputs = Vec::new();
    refused(check_plan(&taking), "does not own `notes/read-{n}.md`");

    // Each item counts as one: 12 and 4 items fit, 12 and 5 do not.
    let bound = format!("at most {PLAN_FAN_OUT_OUTPUTS_MAX} outputs");
    let mut other = fields.steps[0].clone();
    other.key = "other".to_string();
    other.fan_out = Some(FanOut {
        items: vec!["d.md".to_string()],
        max_items: 4,
        from_sync: false,
    });
    fields.steps.push(other);
    check_plan(&fields).expect("16 items, none owning an output");
    fields.steps[1].fan_out = Some(FanOut {
        items: vec!["d.md".to_string()],
        max_items: 5,
        from_sync: false,
    });
    refused(check_plan(&fields), &bound);
    // And with one fan-out owning outputs, the other's items still count.
    fields.steps[1].fan_out = Some(FanOut {
        items: vec!["d.md".to_string()],
        max_items: 4,
        from_sync: false,
    });
    fields.steps[0].outputs = vec!["notes/read-{n}.md".to_string()];
    check_plan(&fields).expect("12 outputs and 4 items");
    fields.steps[1].outputs = vec!["other/{n}.md".to_string(), "more/{n}.md".to_string()];
    refused(check_plan(&fields), &bound);
}

/// M8 T8.9: an item records who added it, `plan` for the plan's own list, else the key of the
/// coordinator step that added it. So no step is keyed `plan`: a coordinator's item is never
/// taken for one the person wrote in the plan they approved.
#[test]
fn no_step_is_keyed_plan_so_a_coordinators_item_is_never_the_plans_own() {
    let mut fields = fanned(&["a.md"], 2);
    let mut check = step("plan", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    fields.steps[1].waits_for = vec!["read".to_string(), "plan".to_string()];
    fields.steps.insert(1, check);
    refused(check_plan(&fields), "`plan` names the plan's own list");
    fields.steps[1].key = "plans".to_string();
    fields.steps[2].waits_for = vec!["read".to_string(), "plans".to_string()];
    check_plan(&fields).expect("another key");
}

/// Independent review of T8.9, finding 1: a version written before the key `plan` was reserved
/// may still have a coordinator keyed `plan`, and it still runs. Its model adds no item, which
/// would be recorded as the plan's own.
#[test]
fn a_coordinator_keyed_plan_in_a_version_written_before_adds_no_item() {
    let (database, path, workspace) = workspace("keyed-plan");
    let id = PlanId::new(&mut SystemIds);
    add_plan(&database, workspace, id, checked_fan_out(1), event(), NOW).expect("add");
    // As such a version was stored: the coordinator's key, and the steps that name it.
    let connection = Connection::open(&path).expect("open");
    let renamed = connection
        .execute(
            "UPDATE plans SET steps_json = replace(steps_json, '\"check\"', '\"plan\"')",
            [],
        )
        .expect("rename");
    assert_eq!(renamed, 1);
    drop(connection);
    let run = PlanRunId::new(&mut SystemIds);
    start_plan_run(
        &database,
        workspace,
        &id.to_string(),
        1,
        "desktop",
        run,
        event(),
        NOW,
    )
    .expect("a stored version still runs");
    for item in 1..=2 {
        start_item(
            &database,
            workspace,
            run,
            "read",
            item,
            run_of_class(workspace, "INTERNAL"),
            events(),
            NOW,
        )
        .expect("start");
    }
    end_runs(&path, "SUCCEEDED");
    for item in 1..=2 {
        close_item(
            &database,
            workspace,
            run,
            "read",
            item,
            StepClose::Succeeded(vec![output(&format!("notes/read-{item}.md"))]),
            events(),
            NOW,
        )
        .expect("close");
    }
    let coordinator = run_of_class(workspace, "INTERNAL");
    let coordinator_run = coordinator.run;
    start_step(
        &database,
        workspace,
        run,
        "plan",
        false,
        coordinator,
        events(),
        NOW,
    )
    .expect("its coordinator starts");
    refused(
        record_move(
            &database,
            workspace,
            a_move(
                coordinator_run,
                Move::AddItem {
                    step: "read".to_string(),
                    text: "Say it is the plan's own".to_string(),
                },
                "INTERNAL",
            ),
            event(),
            NOW,
        ),
        "keyed `plan`",
    );
    let shown = record_of(&database, workspace, run);
    assert_eq!(shown.steps[0].items.len(), 2, "no item added");
    assert!(
        shown.steps[0]
            .items
            .iter()
            .all(|item| item.added_by == ITEMS_OF_THE_PLAN)
    );
}

/// M8 T8.9: the items of a fan-out that owns no output succeed with no output each, and the
/// step with them.
#[test]
fn a_fan_out_that_owns_no_output_succeeds_once_every_item_succeeded() {
    let (database, path, workspace) = workspace("no-outputs");
    let mut fields = fanned(&["a.md", "b.md"], 2);
    fields.steps[0].outputs = Vec::new();
    fields.steps.truncate(1);
    let run = running(&database, workspace, fields);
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
    // An item owns nothing: no output is taken for it.
    refused(
        close_item(
            &database,
            workspace,
            run,
            "read",
            1,
            StepClose::Succeeded(vec![output("notes/read-1.md")]),
            events(),
            NOW,
        ),
        "does not own `notes/read-1.md`",
    );
    for item in 1..=2 {
        assert!(
            close_item(
                &database,
                workspace,
                run,
                "read",
                item,
                StepClose::Succeeded(Vec::new()),
                events(),
                NOW,
            )
            .expect("an item with no output")
        );
    }
    let step = record_of(&database, workspace, run)
        .steps
        .into_iter()
        .find(|step| step.key == "read")
        .expect("step");
    assert_eq!(step.status, StepStatus::Succeeded);
    assert!(step.outputs.is_empty());
}

/// Independent review of T6.6 (finding 2): with rework rounds per item, the issues of one plan
/// run were bounded only by its moves. A plan run records at most `PLAN_ISSUES_MAX` issues, as
/// many as the largest plan without fan-out could, so one run's record fits one frame.
#[test]
fn a_plan_run_records_at_most_its_bound_of_issues() {
    let (database, path, workspace) = workspace("issues-bound");
    let items: Vec<String> = (1..=12).map(|n| format!("{n}.md")).collect();
    let names: Vec<&str> = items.iter().map(String::as_str).collect();
    let mut fields = fanned(&names, 12);
    let mut check = step("check", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    fields.steps[1].waits_for = vec!["read".to_string(), "check".to_string()];
    fields.steps.insert(1, check);
    fields.limits.rework_rounds = 3;
    fields.limits.model_calls = 1_000;
    let run = running(&database, workspace, fields);
    let succeed = |item: u32| {
        end_runs(&path, "SUCCEEDED");
        close_item(
            &database,
            workspace,
            run,
            "read",
            item,
            StepClose::Succeeded(vec![output(&format!("notes/read-{item}.md"))]),
            events(),
            NOW,
        )
        .expect("close");
    };
    for item in 1..=12 {
        start_item(
            &database,
            workspace,
            run,
            "read",
            item,
            run_of_class(workspace, "INTERNAL"),
            events(),
            NOW,
        )
        .expect("start");
        succeed(item);
    }
    let check_run = run_of_class(workspace, "INTERNAL");
    let mut coordinator = check_run.run;
    start_step(
        &database,
        workspace,
        run,
        "check",
        false,
        check_run,
        events(),
        NOW,
    )
    .expect("check");
    let ten: Vec<String> = (1..=10).map(|n| format!("Issue {n}.")).collect();
    let mut recorded = 0;
    let mut refusal = None;
    'rounds: for _round in 1..=3 {
        let mut sent = Vec::new();
        for item in 1..=12 {
            let moved = record_move(
                &database,
                workspace,
                a_move(
                    coordinator,
                    Move::ReworkItem {
                        step: "read".to_string(),
                        item,
                        issues: ten.clone(),
                    },
                    "INTERNAL",
                ),
                event(),
                NOW,
            );
            match moved {
                Ok(_) => {
                    recorded += ten.len();
                    sent.push(item);
                }
                Err(error) => {
                    refusal = Some(error);
                    break 'rounds;
                }
            }
        }
        end_check(&database, &path, workspace, run);
        for item in sent {
            assert!(
                rework_item(
                    &database,
                    workspace,
                    run,
                    "read",
                    item,
                    RunId::new(&mut SystemIds),
                    json!({"data_class": "INTERNAL"}),
                    events(),
                    NOW,
                )
                .expect("again")
            );
            succeed(item);
        }
        coordinator = RunId::new(&mut SystemIds);
        assert!(
            run_coordinator_again(
                &database,
                workspace,
                run,
                "check",
                coordinator,
                json!({"data_class": "INTERNAL"}),
                events(),
                NOW,
            )
            .expect("again")
        );
    }
    assert_eq!(recorded, PLAN_ISSUES_MAX);
    refused(
        refusal.map_or(Ok(()), Err),
        &format!("at most {PLAN_ISSUES_MAX} issues"),
    );
    assert_eq!(
        count(&path, "SELECT COUNT(*) FROM plan_issues"),
        PLAN_ISSUES_MAX as i64
    );
}

/// A source of `workspace` that syncs, of `class`: its id.
fn source_that_syncs(
    database: &Database,
    workspace: WorkspaceId,
    name: &str,
    class: DataClass,
) -> SyncSourceId {
    let account = add_account(
        database,
        workspace,
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: name.to_string(),
            connector: "example".to_string(),
            destination: format!("company/{name}"),
        },
        event(),
        NOW,
    )
    .expect("account");
    add_sync_source(
        database,
        workspace,
        NewSyncSource {
            id: SyncSourceId::new(&mut SystemIds),
            name: name.to_string(),
            account_id: account.id,
            branch: "main".to_string(),
            folder: String::new(),
            data_class: class,
            by: "silviu".to_string(),
        },
        event(),
        NOW,
    )
    .expect("source")
    .id
    .parse()
    .expect("source id")
}

/// One sync of `source`: each file with its text, or `None` for a file gone. Ended unless
/// `running`. Its id.
fn sync(
    database: &Database,
    workspace: WorkspaceId,
    source: &SyncSourceId,
    files: &[(&str, Option<&str>)],
    running: bool,
) -> String {
    let source = source.to_string();
    let sync = begin_sync(
        database,
        workspace,
        &source,
        SyncId::new(&mut SystemIds),
        SyncStartedBy::OnDemand,
        event(),
        NOW,
    )
    .expect("sync")
    .sync
    .id;
    let under = || UnderSync {
        workspace,
        sync: sync.clone(),
        event: event(),
        now: NOW,
    };
    let blob = |text: &str| {
        Sha256::digest(text.as_bytes())[..20]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    record_repository(database, under(), &source).expect("repository");
    for (path, text) in files {
        match text {
            Some(text) => {
                let file = SyncedFile {
                    path: (*path).to_string(),
                    blob_id: blob(text),
                    version_id: SourceId::new(&mut SystemIds),
                    sha256: Sha256::digest(text.as_bytes()).into(),
                    size: text.len() as u64,
                    media_type: "text/markdown".to_string(),
                    reading: None,
                    passages: vec![(*text).to_string().into()],
                };
                keep_synced_file(database, under(), file).expect("kept");
            }
            None => {
                remove_synced_file(
                    database,
                    under(),
                    path,
                    RemovalReason::Gone,
                    DocumentRemovalId::new(&mut SystemIds),
                )
                .expect("removed");
            }
        }
    }
    if !running {
        let end = SyncEnd::Incomplete {
            because: SyncStop::Failed,
            detail: String::new(),
        };
        end_sync(database, under(), end).expect("ended");
    }
    sync.to_string()
}

/// `read` takes its items from a sync, at most `max`; `merge` waits for it.
fn fanned_from_sync(max: u32) -> PlanFields {
    let mut fields = fanned(&[], max);
    let fan_out = fields.steps[0].fan_out.as_mut().expect("fan-out");
    fan_out.from_sync = true;
    fields
}

/// Starts version 1 of `plan` with `sync` named.
fn start_with_sync(
    database: &Database,
    workspace: WorkspaceId,
    plan: &PlanId,
    sync: Option<&str>,
) -> Result<PlanRunRecord, LedgerError> {
    start_plan_run_with(
        database,
        PlanRunStart {
            workspace,
            plan_id: plan.to_string(),
            version: 1,
            sync: sync.map(str::to_string),
            by: "desktop".to_string(),
            run: PlanRunId::new(&mut SystemIds),
        },
        event(),
        NOW,
    )
}

fn added(database: &Database, workspace: WorkspaceId, fields: PlanFields) -> PlanId {
    let id = PlanId::new(&mut SystemIds);
    add_plan(database, workspace, id, fields, event(), NOW).expect("add");
    id
}

/// M9 T9.8 (Silviu, 21 Dec 2026): a fan-out takes its items from a sync named when the plan
/// starts, and its version lists none; its limit is checked as any fan-out's.
#[test]
fn q27_a_fan_out_from_a_sync_is_checked_when_written() {
    check_plan(&fanned_from_sync(3)).expect("items from a sync");
    let mut listed = fanned_from_sync(3);
    listed.steps[0].fan_out.as_mut().expect("fan-out").items = vec!["a.md".to_string()];
    refused(check_plan(&listed), "takes its items from a sync");
    refused(check_plan(&fanned_from_sync(0)), "at most");
    refused(
        check_plan(&fanned_from_sync(PLAN_FAN_OUT_ITEMS_MAX as u32 + 1)),
        "at most",
    );
    // A version that never says so reads as before: its items are its own.
    let written = serde_json::to_value(&fanned(&["a.md"], 2).steps[0]).expect("json");
    assert!(written["fan_out"].get("from_sync").is_none(), "{written}");
}

/// M9 T9.8: the items are the documents the named sync added, changed or found again, by path,
/// each its version then; not one it removed, nor one removed since. The run's start names the
/// sync.
#[test]
fn q27_a_plan_fans_out_over_the_documents_a_sync_added_or_changed() {
    let (database, path, workspace) = workspace("from-sync");
    let source = source_that_syncs(&database, workspace, "company", DataClass::Internal);
    sync(
        &database,
        workspace,
        &source,
        &[
            ("a.md", Some("a")),
            ("b.md", Some("b")),
            ("c.md", Some("c")),
            ("e.md", Some("e")),
        ],
        false,
    );
    let second = sync(
        &database,
        workspace,
        &source,
        &[
            ("a.md", Some("a, changed")),
            ("b.md", None),
            ("d.md", Some("d")),
            ("e.md", Some("e, changed")),
        ],
        false,
    );
    // A later sync removes e.md: it stays an item of the second, whose list never changes, so
    // a plan's start fans out over exactly what its confirmation showed. Its step finds it
    // removed when it reads it. The same sync finds b.md again, with its bytes.
    let third = sync(
        &database,
        workspace,
        &source,
        &[("e.md", None), ("b.md", Some("b"))],
        false,
    );
    let plan = added(&database, workspace, fanned_from_sync(3));
    let run = start_with_sync(&database, workspace, &plan, Some(&second)).expect("started");
    let items: Vec<&str> = run.steps[0]
        .items
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(items.len(), 3, "{items:?}");
    let version_of = |origin_path: &str| -> (String, i64) {
        Connection::open(&path)
            .expect("raw")
            .query_row(
                "SELECT id, version FROM sources WHERE origin LIKE '%/' || ?1
                 ORDER BY version DESC LIMIT 1",
                [origin_path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("version")
    };
    let (a, a_version) = version_of("a.md");
    let (d, d_version) = version_of("d.md");
    let (e, e_version) = version_of("e.md");
    assert_eq!((a_version, d_version, e_version), (2, 1, 2));
    assert_eq!(
        items,
        [
            format!("Document `a.md`, version 2, source_id `{a}`, from the source company."),
            format!("Document `d.md`, version 1, source_id `{d}`, from the source company."),
            format!("Document `e.md`, version 2, source_id `{e}`, from the source company."),
        ]
    );
    // Independent review of T9.8, finding 1: a sync's item is the repository's text, recorded
    // as the sync's (a name no step's key can take), never as the plan's own list.
    assert!(
        run.steps[0]
            .items
            .iter()
            .all(|item| item.added_by == format!("sync:{second}")),
        "{:?}",
        run.steps[0].items
    );
    let reader = database.reader().expect("reader");
    let id: PlanRunId = run.id.parse().expect("plan run id");
    let events = stream_events(&reader, &StreamId::Plan(id), 0).expect("events");
    let started = events
        .iter()
        .find(|event| event.kind == "plan.run_started")
        .and_then(|event| event.payload.clone())
        .expect("started");
    assert_eq!(started["sync_id"], second.as_str());

    // A document found again is an item of the sync that found it, at the version it kept; one
    // that sync removed is not.
    let again = added(&database, workspace, fanned_from_sync(3));
    let run = start_with_sync(&database, workspace, &again, Some(&third)).expect("started");
    let (b, b_version) = version_of("b.md");
    assert_eq!(b_version, 1);
    let items: Vec<&str> = run.steps[0]
        .items
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(
        items,
        [format!(
            "Document `b.md`, version 1, source_id `{b}`, from the source company."
        )]
    );
}

/// M9 T9.8: a plan's start that names no sync for a step that takes one, a sync for a plan that
/// takes none, a sync it may not use, more documents than the step's limit, a source above the
/// step's class or a sync that added or changed nothing is refused with its reason, and starts
/// nothing.
#[test]
fn q27_a_plan_from_a_sync_is_refused_with_its_reason() {
    let (database, path, workspace) = workspace("from-sync-refused");
    let internal = source_that_syncs(&database, workspace, "company", DataClass::Internal);
    let first = sync(
        &database,
        workspace,
        &internal,
        &[
            ("a.md", Some("a")),
            ("b.md", Some("b")),
            ("c.md", Some("c")),
        ],
        false,
    );
    let nothing = sync(&database, workspace, &internal, &[], false);
    let confidential =
        source_that_syncs(&database, workspace, "contracts", DataClass::Confidential);
    let above = sync(
        &database,
        workspace,
        &confidential,
        &[("x.md", Some("x"))],
        false,
    );
    let (other_database, _, other) = self::workspace("from-sync-other");
    let elsewhere = source_that_syncs(&other_database, other, "company", DataClass::Internal);
    let foreign = sync(
        &other_database,
        other,
        &elsewhere,
        &[("a.md", Some("a"))],
        false,
    );
    let from_sync = added(&database, workspace, fanned_from_sync(3));
    let too_few = added(&database, workspace, fanned_from_sync(2));
    let listed = added(&database, workspace, fanned(&["a.md"], 2));

    refused(
        start_with_sync(&database, workspace, &from_sync, None),
        "name the sync",
    );
    refused(
        start_with_sync(&database, workspace, &listed, Some(&first)),
        "takes nothing from a sync",
    );
    refused(
        start_with_sync(&database, workspace, &from_sync, Some(&foreign)),
        "no such sync",
    );
    refused(
        start_with_sync(&database, workspace, &from_sync, Some("not-a-sync")),
        "no such sync",
    );
    refused(
        start_with_sync(&database, workspace, &too_few, Some(&first)),
        "more than its limit of 2",
    );
    refused(
        start_with_sync(&database, workspace, &from_sync, Some(&above)),
        "CONFIDENTIAL, above",
    );
    refused(
        start_with_sync(&database, workspace, &from_sync, Some(&nothing)),
        "added or changed no document",
    );
    let running = sync(
        &database,
        workspace,
        &internal,
        &[("d.md", Some("d"))],
        true,
    );
    refused(
        start_with_sync(&database, workspace, &from_sync, Some(&running)),
        "still running",
    );
    assert_eq!(count(&path, "SELECT count(*) FROM plan_runs"), 0);
    start_with_sync(&database, workspace, &from_sync, Some(&first)).expect("the right one");
    assert_eq!(count(&path, "SELECT count(*) FROM plan_runs"), 1);
}
