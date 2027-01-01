//! The worker drives several runs at once (M5 T5.19, external audit F3), with real processes:
//! Core, its supervised worker and `ctl`, on scripted models whose turns may take their time
//! (`delay_ms`). Development build only (`dev-approvals`, `dev-fakes`).
//!
//! - A run in a long model call delays neither another run nor the closing of a cancelled one.
//! - At most four runs are driven at once.
//! - A run is held by one driver at a time: its lease claims and releases alternate, and no two
//!   runs' drivers are counted twice (both read from the event record, in its global order).
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

fn task(goal: &str, script: Value, tools: Value) -> Value {
    json!({
        "goal": goal,
        "config": {
            "system": [],
            "tools": tools,
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": script
        }
    })
}

/// A run whose one model call takes `ms` milliseconds.
fn slow(goal: &str, ms: u64) -> Value {
    task(
        goal,
        json!([{"text": "Done, slowly.", "delay_ms": ms}]),
        json!([]),
    )
}

fn quick(goal: &str) -> Value {
    task(goal, json!([{"text": "Done."}]), json!([]))
}

/// A run that waits for an approval to write.
fn asking(goal: &str) -> Value {
    task(
        goal,
        json!([
            {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "report"}}]},
            {"text": "Done."}
        ]),
        json!(["fake.write_idempotent"]),
    )
}

fn status(dir: &Path, run: &str) -> String {
    let (code, lines, stderr) = ctl(dir, &["run", "show", run]);
    assert_eq!(code, Some(0), "{stderr}");
    lines[0]["body"]["status"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

/// Whether `run` has begun a model call: its context manifest is recorded just before.
fn in_model_call(dir: &Path, run: &str) -> bool {
    database(dir)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1 AND kind = 'context.manifest'",
            [run],
            |row| row.get::<_, i64>(0),
        )
        .expect("count")
        > 0
}

/// Every lease claim and release of the runs, in the record's global order.
fn lease_events(dir: &Path) -> Vec<(String, String)> {
    let db = database(dir);
    let mut statement = db
        .prepare(
            "SELECT stream_id, kind FROM events
             WHERE kind IN ('run.lease_claimed', 'run.lease_released') ORDER BY gseq",
        )
        .expect("query");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("events")
}

/// The lease events once as many are releases as claims, for up to five seconds: the worker
/// records a run's end and then, in its own transaction, releases its lease, so a run is seen to
/// have ended a moment before.
fn lease_events_at_rest(dir: &Path) -> Vec<(String, String)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let events = lease_events(dir);
        let claimed = |(_, kind): &&(String, String)| kind == "run.lease_claimed";
        let at_rest = events.iter().filter(claimed).count() * 2 == events.len();
        if at_rest || Instant::now() >= deadline {
            return events;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Checks that each run was held by one driver at a time (with no crash, every claim is
/// released before the next), and returns the most runs held at once.
fn one_holder_at_a_time(dir: &Path) -> usize {
    let mut held: BTreeMap<String, bool> = BTreeMap::new();
    let (mut now, mut most) = (0usize, 0usize);
    for (run, kind) in lease_events_at_rest(dir) {
        let holder = held.entry(run.clone()).or_insert(false);
        match kind.as_str() {
            "run.lease_claimed" => {
                assert!(!*holder, "{run} was claimed while it was held");
                *holder = true;
                now += 1;
                most = most.max(now);
            }
            _ => {
                assert!(*holder, "{run} was released while it was not held");
                *holder = false;
                now -= 1;
            }
        }
    }
    assert_eq!(now, 0, "every lease was released");
    most
}

#[test]
fn a_run_in_a_long_model_call_delays_neither_another_run_nor_a_cancellation() {
    let dir = fresh_dir("engine-concurrency", "long-call");
    let _core = Core::start(&dir);
    let long = submit(&dir, &slow("Think for a long time", 12_000));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !in_model_call(&dir, &long) {
        assert!(
            Instant::now() < deadline,
            "the long run never began its call"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // Another run finishes while the long one is still in its call.
    let other = submit(&dir, &quick("Answer at once"));
    wait_for_run(&dir, &other, |body| body["status"] == "SUCCEEDED");
    assert_eq!(
        status(&dir, &long),
        "ACTIVE",
        "the long run is still in its call"
    );

    // A run waiting for an approval is cancelled, and closed, meanwhile.
    let waiting = submit(&dir, &asking("Send the report"));
    wait_for_run(&dir, &waiting, |body| body["status"] == "WAITING");
    let (code, _, stderr) = ctl(&dir, &["run", "cancel", &waiting]);
    assert_eq!(code, Some(0), "{stderr}");
    wait_for_run(&dir, &waiting, |body| body["status"] == "CANCELLED");
    assert_eq!(status(&dir, &long), "ACTIVE", "and still in its call");

    let done = wait_for_run(&dir, &long, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["status"], "SUCCEEDED");
    assert!(
        one_holder_at_a_time(&dir) >= 2,
        "two runs were held at once"
    );
}

#[test]
fn at_most_four_runs_are_driven_at_once() {
    let dir = fresh_dir("engine-concurrency", "four");
    let _core = Core::start(&dir);
    let started = Instant::now();
    let runs: Vec<String> = (0..6)
        .map(|n| submit(&dir, &slow(&format!("Slow task {n}"), 3_000)))
        .collect();
    for run in &runs {
        wait_for_run(&dir, run, |body| body["status"] == "SUCCEEDED");
    }
    // One after another, six such runs take at least 18 seconds.
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "the runs were driven one after another: {:?}",
        started.elapsed()
    );
    assert_eq!(one_holder_at_a_time(&dir), 4, "at most four at once");
}

/// Ninth independent review, 30 Nov 2026 (finding 2): a run whose every drive fails (here the
/// store cannot read the artifact its call names) is driven again after pauses that grow, never
/// at once: a few lease claims in several seconds, not hundreds. Once the store reads again,
/// the run goes on to its end.
#[test]
fn a_run_whose_drives_keep_failing_is_driven_again_after_growing_pauses() {
    let dir = fresh_dir("engine-concurrency", "backoff");
    let _core = Core::start(&dir);
    let writable = || {
        let db = Connection::open(dir.join("delego.db")).expect("database");
        db.busy_timeout(Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    writable()
        .execute("ALTER TABLE artifacts RENAME TO artifacts_unreadable", [])
        .expect("break the store");
    let run = submit(
        &dir,
        &task(
            "Read an earlier part",
            json!([
                {"tool_calls": [{"name": "artifact.read", "arguments": {"artifact_id": "01a00000-0000-7000-8000-000000000000"}}]},
                {"text": "Done."}
            ]),
            json!(["artifact.read"]),
        ),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !common::role_log(&dir, "worker").contains("no such table: artifacts") {
        assert!(
            Instant::now() < deadline,
            "the worker never met the unreadable store"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(6));
    let claims = lease_events(&dir)
        .iter()
        .filter(|(stream, kind)| stream == &run && kind == "run.lease_claimed")
        .count();
    assert!(
        (1..=6).contains(&claims),
        "{claims} drives in about six seconds"
    );

    writable()
        .execute("ALTER TABLE artifacts_unreadable RENAME TO artifacts", [])
        .expect("mend the store");
    let ended = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(ended["status"], "SUCCEEDED");
}

/// Tenth independent review, 30 Nov 2026 (finding 2): a run whose work has failed four times in
/// a row (its next drive 8 s away) is closed within seconds when its cancellation is asked for:
/// closing never waits out the pause of its failed work.
#[test]
fn a_cancelled_run_whose_work_keeps_failing_closes_at_once() {
    let dir = fresh_dir("engine-concurrency", "backoff-cancel");
    let _core = Core::start(&dir);
    let writable = || {
        let db = Connection::open(dir.join("delego.db")).expect("database");
        db.busy_timeout(Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    writable()
        .execute("ALTER TABLE artifacts RENAME TO artifacts_unreadable", [])
        .expect("break the store");
    let run = submit(
        &dir,
        &task(
            "Read an earlier part",
            json!([
                {"tool_calls": [{"name": "artifact.read", "arguments": {"artifact_id": "01a00000-0000-7000-8000-000000000000"}}]},
                {"text": "Done."}
            ]),
            json!(["artifact.read"]),
        ),
    );
    let claims = || {
        lease_events(&dir)
            .iter()
            .filter(|(stream, kind)| stream == &run && kind == "run.lease_claimed")
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while claims() < 4 {
        assert!(Instant::now() < deadline, "four failed drives");
        std::thread::sleep(Duration::from_millis(100));
    }

    let (code, _, stderr) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(0), "{stderr}");
    let asked = Instant::now();
    let deadline = asked + Duration::from_secs(5);
    while status(&dir, &run) != "CANCELLED" {
        assert!(
            Instant::now() < deadline,
            "not closed within 5 s of its cancellation"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    writable()
        .execute("ALTER TABLE artifacts_unreadable RENAME TO artifacts", [])
        .expect("mend the store");
}
