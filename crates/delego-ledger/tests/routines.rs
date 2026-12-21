//! Routines in the ledger (M5 T5.9; ADR-019; architecture.md §14). A routine is versioned and a
//! version never changes; at most one version is enabled; each scheduled instant of a version is
//! decided once, and an instant that creates a task creates exactly one, in the same
//! transaction; a retry is a new run of that same task, made once; the scheduler's mark only
//! moves forward; every change is an event on the workspace stream.

use delego_domain::{Clock, EventId, RoutineId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId};
use delego_ledger::{
    Firing, FiringOutcome, LedgerError, NewRun, RoutineFields, RoutineStatus, StreamId,
    add_routine, advance_routine, disable_routine, enable_routine, firings, hold_routine,
    record_firing, retry_firing, routine_busy, routine_versions, schedule_retry, update_routine,
    verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
/// A scheduled instant: Monday 30 Nov 2026, 09:00 in Brussels.
const MONDAY: i64 = 1_796_025_600_000;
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

fn events() -> [EventId; 2] {
    [event(), event()]
}

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "routines-{name}-{}-{}",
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

fn weekly() -> RoutineFields {
    RoutineFields {
        name: "Monday inbox".to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: "What came into the inbox last week?".to_string(),
        task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
        trigger: json!({"every": "week", "on": "monday", "at": "09:00"}),
        time_zone: "Europe/Brussels".to_string(),
        missed: "SKIP".to_string(),
        retries: 1,
        inbox: None,
        tools: Vec::new(),
        sync_source_id: None,
    }
}

fn enabled(database: &Database, workspace: WorkspaceId) -> String {
    let id = RoutineId::new(&mut SystemIds);
    add_routine(database, workspace, id, weekly(), event(), NOW).expect("add");
    let id = id.to_string();
    enable_routine(
        database,
        workspace,
        &id,
        1,
        "desktop",
        MONDAY - DAY,
        None,
        event(),
        NOW,
    )
    .expect("enable");
    id
}

fn on_time(id: &str, version: u32, at: i64) -> Firing {
    Firing {
        routine_id: id.to_string(),
        version,
        scheduled_at: at,
        local_time: "2026-11-30T09:00:00+01:00[Europe/Brussels]".to_string(),
        outcome: FiringOutcome::OnTime,
        reason: None,
        decided_at: at + 1_000,
        inputs: json!([]),
    }
}

fn new_run(workspace: WorkspaceId) -> NewRun {
    NewRun {
        workspace,
        task: TaskId::new(&mut SystemIds),
        run: RunId::new(&mut SystemIds),
        owner: "routine".to_string(),
        goal: weekly().goal,
        acceptance: json!({}),
        pinned_config: json!({"agent": {"id": "delego/investigator", "version": 1}}),
        deadline_at: None,
        follows: None,
    }
}

fn count(path: &Path, sql: &str) -> i64 {
    Connection::open(path)
        .expect("raw")
        .query_row(sql, [], |row| row.get(0))
        .expect("count")
}

fn set_runs(path: &Path, status: &str) {
    Connection::open(path)
        .expect("raw")
        .execute(
            "UPDATE runs SET status = ?1,
                    waiting_reason = CASE WHEN ?1 = 'WAITING' THEN 'USER_INPUT' END",
            params![status],
        )
        .expect("set");
}

fn kinds(path: &Path, workspace: WorkspaceId) -> Vec<String> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare(
            "SELECT kind FROM events WHERE stream_id = ?1 AND kind LIKE 'routine.%' ORDER BY seq",
        )
        .expect("query");
    statement
        .query_map([workspace.to_string()], |row| row.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("kinds")
}

#[test]
fn a_routine_is_versioned_and_a_version_never_changes() {
    let (database, path, workspace) = workspace("versions");
    let id = RoutineId::new(&mut SystemIds);
    let first = add_routine(&database, workspace, id, weekly(), event(), NOW).expect("add");
    assert_eq!((first.version, first.status), (1, RoutineStatus::Draft));
    let id = id.to_string();
    let mut daily = weekly();
    daily.trigger = json!({"every": "day", "at": "07:30"});
    let second =
        update_routine(&database, workspace, &id, daily.clone(), event(), NOW).expect("update");
    assert_eq!((second.version, second.status), (2, RoutineStatus::Draft));

    // Only the latest version can be enabled.
    let older = enable_routine(
        &database,
        workspace,
        &id,
        1,
        "ctl",
        MONDAY,
        None,
        event(),
        NOW,
    );
    assert!(
        matches!(older, Err(LedgerError::InvalidOperation(_))),
        "{older:?}"
    );
    let on = enable_routine(
        &database,
        workspace,
        &id,
        2,
        "ctl",
        MONDAY,
        None,
        event(),
        NOW,
    )
    .expect("enable");
    assert_eq!(on.status, RoutineStatus::Enabled);
    assert_eq!(on.considered_until, Some(MONDAY));
    assert_eq!(on.enabled_by.as_deref(), Some("ctl"));

    let reader = database.reader().expect("reader");
    let versions = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].fields, weekly(), "version 1 kept as it was");
    assert_eq!(versions[0].status, RoutineStatus::Superseded);
    assert_eq!(versions[1].fields, daily);
    assert_eq!(
        kinds(&path, workspace),
        ["routine.added", "routine.updated", "routine.enabled"]
    );
    verify_chain(&reader, &StreamId::Workspace(workspace)).expect("chain");

    // A name, goal or retry count out of bounds is refused.
    for wrong in [
        RoutineFields {
            name: " ".to_string(),
            ..weekly()
        },
        RoutineFields {
            goal: String::new(),
            ..weekly()
        },
        RoutineFields {
            retries: 4,
            ..weekly()
        },
        RoutineFields {
            missed: "CATCH_UP_ALL".to_string(),
            ..weekly()
        },
    ] {
        let refused = add_routine(
            &database,
            workspace,
            RoutineId::new(&mut SystemIds),
            wrong,
            event(),
            NOW,
        );
        assert!(
            matches!(refused, Err(LedgerError::InvalidOperation(_))),
            "{refused:?}"
        );
    }
}

#[test]
fn enabling_a_newer_version_supersedes_the_one_running() {
    let (database, _path, workspace) = workspace("supersede");
    let id = enabled(&database, workspace);
    update_routine(&database, workspace, &id, weekly(), event(), NOW).expect("update");
    let reader = database.reader().expect("reader");
    let versions = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(
        versions.iter().map(|v| v.status).collect::<Vec<_>>(),
        [RoutineStatus::Enabled, RoutineStatus::Draft],
        "an edit does not stop the version running until it is enabled"
    );
    enable_routine(
        &database,
        workspace,
        &id,
        2,
        "ctl",
        MONDAY,
        None,
        event(),
        NOW,
    )
    .expect("enable");
    let versions = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(
        versions.iter().map(|v| v.status).collect::<Vec<_>>(),
        [RoutineStatus::Superseded, RoutineStatus::Enabled]
    );
}

#[test]
fn one_task_per_routine_version_and_scheduled_instant() {
    let (database, path, workspace) = workspace("one-task");
    let id = enabled(&database, workspace);
    let first = new_run(workspace);
    let made = record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(first.clone()),
        events(),
        NOW,
    )
    .expect("fire");
    assert!(made);
    // The same instant again, as a duplicate tick or after a restart: nothing is written.
    let again = record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("again");
    assert!(!again);
    let missed = Firing {
        outcome: FiringOutcome::Missed,
        ..on_time(&id, 1, MONDAY)
    };
    assert!(!record_firing(&database, workspace, missed, None, events(), NOW).expect("missed"));
    assert_eq!(count(&path, "SELECT count(*) FROM tasks"), 1);
    assert_eq!(count(&path, "SELECT count(*) FROM runs"), 1);
    assert_eq!(count(&path, "SELECT count(*) FROM routine_firings"), 1);

    let reader = database.reader().expect("reader");
    let listed = firings(&reader, workspace, &id, 10).expect("firings");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].task_id.as_deref(),
        Some(first.task.to_string().as_str())
    );
    assert_eq!(listed[0].runs, [first.run.to_string()]);
    assert_eq!(listed[0].attempts, 1);
    let owner: String = Connection::open(&path)
        .expect("raw")
        .query_row("SELECT owner FROM tasks", [], |row| row.get(0))
        .expect("owner");
    assert_eq!(owner, "routine");

    // A firing that creates a task needs one; one that does not, none.
    let no_run = record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY + 7 * DAY),
        None,
        events(),
        NOW,
    );
    assert!(
        matches!(no_run, Err(LedgerError::InvalidOperation(_))),
        "{no_run:?}"
    );
    let overlap = Firing {
        outcome: FiringOutcome::Overlap,
        ..on_time(&id, 1, MONDAY + 7 * DAY)
    };
    let with_run = record_firing(
        &database,
        workspace,
        overlap.clone(),
        Some(new_run(workspace)),
        events(),
        NOW,
    );
    assert!(
        matches!(with_run, Err(LedgerError::InvalidOperation(_))),
        "{with_run:?}"
    );
    assert!(record_firing(&database, workspace, overlap, None, events(), NOW).expect("overlap"));
    assert_eq!(count(&path, "SELECT count(*) FROM tasks"), 1);
    assert_eq!(
        kinds(&path, workspace),
        [
            "routine.added",
            "routine.enabled",
            "routine.fired",
            "routine.fired"
        ]
    );
    verify_chain(&reader, &StreamId::Workspace(workspace)).expect("chain");
}

#[test]
fn only_an_enabled_version_fires() {
    let (database, path, workspace) = workspace("enabled-only");
    let id = enabled(&database, workspace);
    disable_routine(&database, workspace, &id, event(), NOW).expect("pause");
    let paused = record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    );
    assert!(
        matches!(paused, Err(LedgerError::InvalidOperation(_))),
        "{paused:?}"
    );

    // Enabled again: the mark starts at that moment, so nothing paused is caught up.
    let again = enable_routine(
        &database,
        workspace,
        &id,
        1,
        "ctl",
        MONDAY + DAY,
        None,
        event(),
        NOW,
    )
    .expect("enable again");
    assert_eq!(again.considered_until, Some(MONDAY + DAY));

    hold_routine(
        &database,
        workspace,
        &id,
        1,
        "the agent changed",
        event(),
        NOW,
    )
    .expect("hold");
    let reader = database.reader().expect("reader");
    let held = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(held[0].status, RoutineStatus::NeedsReview);
    assert_eq!(held[0].status_reason.as_deref(), Some("the agent changed"));
    let refused = record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY + 7 * DAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    );
    assert!(
        matches!(refused, Err(LedgerError::InvalidOperation(_))),
        "{refused:?}"
    );
    assert_eq!(count(&path, "SELECT count(*) FROM tasks"), 0);
    assert_eq!(count(&path, "SELECT count(*) FROM routine_firings"), 0);
    let disabled_twice = disable_routine(&database, workspace, &id, event(), NOW);
    assert!(
        disabled_twice.is_ok(),
        "a version that needs review can be paused: {disabled_twice:?}"
    );
}

#[test]
fn the_scheduler_mark_only_moves_forward() {
    let (database, _path, workspace) = workspace("mark");
    let id = enabled(&database, workspace);
    advance_routine(&database, &id, 1, MONDAY + DAY).expect("advance");
    advance_routine(&database, &id, 1, MONDAY).expect("back");
    let reader = database.reader().expect("reader");
    let versions = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(versions[0].considered_until, Some(MONDAY + DAY));
}

#[test]
fn a_routine_whose_task_has_a_run_not_finished_is_busy() {
    let (database, path, workspace) = workspace("busy");
    let id = enabled(&database, workspace);
    let reader = database.reader().expect("reader");
    assert!(!routine_busy(&reader, &id).expect("busy"));
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("fire");
    assert!(routine_busy(&reader, &id).expect("busy"));
    for status in ["ACTIVE", "WAITING"] {
        set_runs(&path, status);
        assert!(routine_busy(&reader, &id).expect("busy"), "{status}");
    }
    for status in ["SUCCEEDED", "FAILED", "CANCELLED", "EXPIRED"] {
        set_runs(&path, status);
        assert!(!routine_busy(&reader, &id).expect("busy"), "{status}");
    }
}

#[test]
fn a_retry_is_a_new_run_of_the_same_task_made_once() {
    let (database, path, workspace) = workspace("retry");
    let id = enabled(&database, workspace);
    let first = new_run(workspace);
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(first.clone()),
        events(),
        NOW,
    )
    .expect("fire");
    set_runs(&path, "FAILED");
    let due = MONDAY + 15 * 60_000;
    assert!(schedule_retry(&database, &id, 1, MONDAY, 1, due).expect("schedule"));
    assert!(!schedule_retry(&database, &id, 1, MONDAY, 1, due + 1).expect("twice"));

    // Not before it is due, and only for the attempt it was scheduled after.
    let retry = RunId::new(&mut SystemIds);
    assert!(
        !retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            due - 1,
            retry,
            events(),
            NOW
        )
        .expect("early")
    );
    assert!(
        !retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            2,
            due,
            retry,
            events(),
            NOW
        )
        .expect("wrong attempt")
    );
    assert!(
        retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            due,
            retry,
            events(),
            NOW
        )
        .expect("retry")
    );
    let another = RunId::new(&mut SystemIds);
    assert!(
        !retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            due,
            another,
            events(),
            NOW
        )
        .expect("again")
    );

    assert_eq!(count(&path, "SELECT count(*) FROM tasks"), 1);
    assert_eq!(count(&path, "SELECT count(*) FROM runs"), 2);
    let reader = database.reader().expect("reader");
    let listed = firings(&reader, workspace, &id, 10).expect("firings");
    assert_eq!(listed[0].attempts, 2);
    assert_eq!(listed[0].retry_at, None);
    assert_eq!(listed[0].runs, [first.run.to_string(), retry.to_string()]);
    let (task, pinned): (String, String) = Connection::open(&path)
        .expect("raw")
        .query_row(
            "SELECT task_id, pinned_config_json FROM runs WHERE id = ?1",
            [retry.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("retry run");
    assert_eq!(task, first.task.to_string());
    assert_eq!(
        pinned,
        first.pinned_config.to_string(),
        "the same pinned configuration"
    );
    assert!(kinds(&path, workspace).contains(&"routine.retried".to_string()));
}

#[test]
fn a_new_firing_drops_a_retry_still_due() {
    let (database, path, workspace) = workspace("retry-dropped");
    let id = enabled(&database, workspace);
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("fire");
    set_runs(&path, "FAILED");
    assert!(schedule_retry(&database, &id, 1, MONDAY, 1, MONDAY + DAY).expect("schedule"));
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY + 7 * DAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("next week");
    let retry = RunId::new(&mut SystemIds);
    assert!(
        !retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            MONDAY + 8 * DAY,
            retry,
            events(),
            NOW
        )
        .expect("dropped")
    );
    assert_eq!(count(&path, "SELECT count(*) FROM runs"), 2);
}

#[test]
fn a_firing_that_names_inbox_files_makes_them_no_longer_new() {
    let (database, path, workspace) = workspace("inbox");
    let id = RoutineId::new(&mut SystemIds);
    let reads_inbox = RoutineFields {
        inbox: Some("NEW".to_string()),
        ..weekly()
    };
    add_routine(&database, workspace, id, reads_inbox, event(), NOW).expect("add");
    let id = id.to_string();
    // Enabled with what the inbox holds; enabling without it is refused.
    let without = enable_routine(
        &database,
        workspace,
        &id,
        1,
        "ctl",
        MONDAY,
        None,
        event(),
        NOW,
    );
    assert!(
        matches!(without, Err(LedgerError::InvalidOperation(_))),
        "{without:?}"
    );
    let snapshot = json!({"old.md": "h0"});
    let on = enable_routine(
        &database,
        workspace,
        &id,
        1,
        "ctl",
        MONDAY - DAY,
        Some(snapshot),
        event(),
        NOW,
    )
    .expect("enable");
    assert_eq!(on.inbox_seen, Some(json!({"old.md": "h0"})));
    assert_eq!(on.fields.inbox.as_deref(), Some("NEW"));

    let nothing = Firing {
        outcome: FiringOutcome::NothingNew,
        reason: Some("nothing new in the inbox".to_string()),
        ..on_time(&id, 1, MONDAY)
    };
    assert!(record_firing(&database, workspace, nothing, None, events(), NOW).expect("nothing"));
    let named = Firing {
        inputs: json!([{"name": "a.md", "sha256": "h1"}, {"name": "old.md", "sha256": "h2"}]),
        ..on_time(&id, 1, MONDAY + 7 * DAY)
    };
    assert!(
        record_firing(
            &database,
            workspace,
            named,
            Some(new_run(workspace)),
            events(),
            NOW
        )
        .expect("fire")
    );
    let reader = database.reader().expect("reader");
    let versions = routine_versions(&reader, workspace, &id).expect("versions");
    assert_eq!(
        versions[0].inbox_seen,
        Some(json!({"old.md": "h2", "a.md": "h1"})),
        "the named files, at the content named"
    );
    let listed = firings(&reader, workspace, &id, 10).expect("firings");
    assert_eq!(listed[0].firing.inputs[0]["name"], "a.md");
    assert_eq!(listed[1].firing.outcome, FiringOutcome::NothingNew);
    assert_eq!(listed[1].task_id, None);
    assert_eq!(count(&path, "SELECT count(*) FROM tasks"), 1);

    // A version that does not read the inbox never names files.
    let other = enabled(&database, workspace);
    let stray = Firing {
        inputs: json!([{"name": "a.md", "sha256": "h1"}]),
        ..on_time(&other, 1, MONDAY)
    };
    let refused = record_firing(
        &database,
        workspace,
        stray,
        Some(new_run(workspace)),
        events(),
        NOW,
    );
    assert!(
        matches!(refused, Err(LedgerError::InvalidOperation(_))),
        "{refused:?}"
    );
    assert_eq!(
        count(&path, "SELECT count(*) FROM tasks"),
        1,
        "nothing written"
    );
}

/// Fifteenth and sixteenth independent reviews: a retry Core did not make (seen too late, or its
/// task could not be made for long) is given up with its reason and an event, only once it is
/// due; it is never scheduled again, nor made late.
#[test]
fn a_retry_given_up_keeps_its_reason_and_is_never_scheduled_again() {
    let (database, path, workspace) = workspace("retry-given-up");
    let id = enabled(&database, workspace);
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("fire");
    set_runs(&path, "FAILED");
    let due = MONDAY + 15 * 60_000;
    let reason = "its task could not be made: the provider `remote` is disabled";
    let give_up = |attempts: u32, due_by: i64| {
        delego_ledger::give_up_retry(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            attempts,
            due_by,
            reason,
            event(),
            NOW,
        )
        .expect("give up")
    };
    // Nothing to give up before a retry is scheduled.
    assert!(!give_up(1, due));
    assert!(schedule_retry(&database, &id, 1, MONDAY, 1, due).expect("schedule"));
    // Not before it is due, and only for the attempt it was scheduled after.
    assert!(!give_up(1, due - 1), "not due yet");
    assert!(!give_up(2, due), "another attempt");
    assert!(give_up(1, due));
    let (retry_at, kept): (Option<i64>, Option<String>) = Connection::open(&path)
        .expect("raw")
        .query_row(
            "SELECT retry_at, reason FROM routine_firings WHERE routine_id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the firing");
    assert_eq!((retry_at, kept.as_deref()), (None, Some(reason)));
    assert!(kinds(&path, workspace).contains(&"routine.retry_given_up".to_string()));
    // Never scheduled again, so never made.
    assert!(!schedule_retry(&database, &id, 1, MONDAY, 1, due + 1).expect("not again"));
    assert!(
        !retry_firing(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            due + DAY,
            RunId::new(&mut SystemIds),
            events(),
            NOW,
        )
        .expect("not made")
    );
}

/// Seventeenth independent review, 1 Dec 2026 (finding 7): a retry of a version that is no
/// longer enabled (paused, held, replaced) is never given up from the scheduler, nor made.
#[test]
fn a_retry_of_a_version_not_enabled_is_not_given_up() {
    let (database, path, workspace) = workspace("retry-paused");
    let id = enabled(&database, workspace);
    record_firing(
        &database,
        workspace,
        on_time(&id, 1, MONDAY),
        Some(new_run(workspace)),
        events(),
        NOW,
    )
    .expect("fire");
    set_runs(&path, "FAILED");
    let due = MONDAY + 15 * 60_000;
    assert!(schedule_retry(&database, &id, 1, MONDAY, 1, due).expect("schedule"));
    disable_routine(&database, workspace, &id, event(), NOW).expect("pause");
    assert!(
        !delego_ledger::give_up_retry(
            &database,
            workspace,
            &id,
            1,
            MONDAY,
            1,
            due,
            "its retry was given up: not made within an hour of its time",
            event(),
            NOW,
        )
        .expect("not enabled")
    );
    let (retry_at, reason): (Option<i64>, Option<String>) = Connection::open(&path)
        .expect("raw")
        .query_row(
            "SELECT retry_at, reason FROM routine_firings WHERE routine_id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the firing");
    assert_eq!((retry_at, reason), (Some(due), None), "left as it was");
}
