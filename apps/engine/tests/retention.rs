//! Retention through `ctl` (M7 T7.9): a run's content is deleted the rule's days after the run
//! ends, its record, summary and artifacts and the receipt of an action outside the computer
//! kept, and its event chain still verifies; a run that has not ended is never swept; a sweep
//! waits for a backup that still copies; "never" deletes nothing; a sweep cut off leaves only
//! whole deletions and the next one finishes; logs go after 30 days; a run whose events the
//! relations have not read keeps its content, and the logs still go (M7 T7.13).
//!
//! A development build (`dev-approvals`, `dev-fakes`, `failpoints`): the scripted model, the fake
//! tools, retention's test clock (`dev-retention-clock`) and failpoints.
#![cfg(windows)]

mod common;

use common::{Core, DAY_MS, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_observability::daily;
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn budgets() -> Value {
    json!({"model_calls": 6, "tool_calls": 6, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2})
}

/// A task that reads, asks the person a question, writes outside the computer once approved,
/// and answers.
fn full_task() -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "ask_user": true,
            "budgets": budgets(),
            "model_script": [
                {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}]},
                {"tool_calls": [{"name": "delego.ask_user", "arguments": {"question": "Which quarter, the hidden one?"}}]},
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: the report was sent."}
            ]
        }
    })
}

/// A task whose model answers once.
fn short_task(answer: &str) -> Value {
    json!({
        "goal": "Think it over",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": [{"text": answer}]
        }
    })
}

/// A task that asks the person and is never answered.
fn asking_task() -> Value {
    json!({
        "goal": "Ask and wait",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "ask_user": true,
            "budgets": budgets(),
            "model_script": [
                {"tool_calls": [{"name": "delego.ask_user", "arguments": {"question": "Which secret quarter?"}}]},
                {"text": "Done."}
            ]
        }
    })
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

fn count(dir: &Path, sql: &str, run: &str) -> i64 {
    database(dir)
        .query_row(sql, [run], |row| row.get(0))
        .expect("count")
}

/// The payloads of `run`'s events still stored.
fn payloads_of(dir: &Path, run: &str) -> i64 {
    count(
        dir,
        "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1",
        run,
    )
}

/// When `run` ended: its `run.succeeded` event.
fn ended_at(dir: &Path, run: &str) -> i64 {
    count(
        dir,
        "SELECT created_at FROM events WHERE stream_id = ?1 AND kind = 'run.succeeded'",
        run,
    )
}

fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .expect("ms")
}

/// Sets retention's test clock (the file `dev-retention-clock`, written whole): Core's scheduler
/// reads it every second.
fn set_retention_clock(dir: &Path, ms: i64) {
    let partial = dir.join("dev-retention-clock.partial");
    std::fs::write(&partial, ms.to_string()).expect("the test clock");
    std::fs::rename(&partial, dir.join("dev-retention-clock")).expect("the test clock");
}

fn retention(dir: &Path) -> Value {
    ctl_ok(dir, &["retention", "show"])
}

/// Moves retention's clock to `at` and waits for the sweep it makes there.
fn sweep_at(dir: &Path, at: i64) -> Value {
    set_retention_clock(dir, at);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let state = retention(dir);
        if state["last_sweep"]["at_ms"] == json!(at) {
            return state["last_sweep"].clone();
        }
        assert!(Instant::now() < deadline, "no sweep at {at}: {state}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn approve_the_pending(dir: &Path) {
    let approvals = ctl_ok(dir, &["approval", "list"]);
    let approval = approvals["approvals"][0]["approval_id"]
        .as_str()
        .expect("an approval")
        .to_string();
    let (code, lines, stderr) = ctl(dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
}

/// Runs [`full_task`] to its end: answers its question and approves its write.
fn finished_full_run(dir: &Path) -> String {
    let run = submit(dir, &full_task());
    let waiting = wait_for_run(dir, &run, |body| body["waiting_reason"] == "USER_INPUT");
    let step = waiting["detail"]["detail"]["step_key"]
        .as_str()
        .expect("step key")
        .to_string();
    let (code, lines, stderr) = ctl(
        dir,
        &["run", "answer", &run, &step, "The hidden third quarter"],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    wait_for_run(dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    approve_the_pending(dir);
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    run
}

fn finished_short_run(dir: &Path, answer: &str) -> String {
    let run = submit(dir, &short_task(answer));
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    run
}

fn verifies(dir: &Path, stream: &str) {
    let (code, lines, stderr) = ctl(dir, &["events", "verify", stream]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
}

/// Whether `text` is in any payload of `run`.
fn in_payloads(dir: &Path, run: &str, text: &str) -> bool {
    database(dir)
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM events e JOIN payloads p ON p.id = e.payload_ref
                            WHERE e.stream_id = ?1 AND instr(CAST(p.body AS TEXT), ?2) > 0)",
            [run, text],
            |row| row.get(0),
        )
        .expect("search")
}

#[test]
fn t79_a_runs_content_goes_91_days_after_it_ended_and_stays_at_89() {
    let dir = fresh_dir("engine-retention", "content");
    let _core = Core::start(&dir);
    let state = retention(&dir);
    assert_eq!(state["run_content"], "DAYS_90");
    assert_eq!(
        state["choices"],
        json!(["DAYS_30", "DAYS_90", "DAYS_365", "NEVER"])
    );
    assert_eq!(state["logs_days"], 30);
    assert!(state.get("last_sweep").is_none(), "{state}");

    let run = finished_full_run(&dir);
    let end = ended_at(&dir, &run);
    let stored = payloads_of(&dir, &run);
    let artifacts = ctl_ok(&dir, &["artifact", "list"]);
    assert!(in_payloads(&dir, &run, "Which quarter, the hidden one?"));
    assert!(in_payloads(&dir, &run, "The hidden third quarter"));
    assert!(in_payloads(&dir, &run, "Done: the report was sent."));

    // 89 days after it ended: everything kept.
    let swept = sweep_at(&dir, end + 89 * DAY_MS);
    assert_eq!(
        (swept["runs"].clone(), swept["payloads"].clone()),
        (json!(0), json!(0))
    );
    assert_eq!(payloads_of(&dir, &run), stored);
    let shown = wait_for_run(&dir, &run, |_| true);
    assert!(shown.get("content_deleted").is_none(), "{shown}");

    // 91 days after: its content goes, its record stays.
    let swept = sweep_at(&dir, end + 91 * DAY_MS);
    assert_eq!(swept["run_content"], "DAYS_90");
    assert_eq!(swept["runs"], 1, "{swept}");
    for gone in [
        "Which quarter, the hidden one?",
        "The hidden third quarter",
        "Done: the report was sent.",
    ] {
        assert!(!in_payloads(&dir, &run, gone), "{gone} is still stored");
    }
    let shown = wait_for_run(&dir, &run, |_| true);
    assert_eq!(shown["status"], "SUCCEEDED");
    assert_eq!(shown["content_deleted"]["rule_days"], 90);
    assert_eq!(shown["content_deleted"]["deleted_at_ms"], end + 91 * DAY_MS);
    // The summary (how it ended) stays.
    assert!(shown["detail"]["effects"].is_object(), "{shown}");
    // The receipt of the write outside the computer stays (Silviu, 9 Dec 2026).
    let write_receipt = count(
        &dir,
        "SELECT count(*) FROM operations o JOIN payloads p ON p.id = o.receipt_ref
         WHERE o.run_id = ?1 AND o.kind = 'TOOL' AND o.step_key IN
               (SELECT json_extract(CAST(pp.body AS TEXT), '$.step_key') FROM events e
                JOIN payloads pp ON pp.id = e.payload_ref
                WHERE e.stream_id = o.run_id AND e.kind = 'operation.proposed'
                  AND json_extract(CAST(pp.body AS TEXT), '$.tool.id') = 'fake.write_idempotent')",
        &run,
    );
    assert_eq!(write_receipt, 1, "the write's receipt is kept");
    // Every event stays, and its chain verifies.
    assert_eq!(
        payloads_of(&dir, &run),
        stored - swept["payloads"].as_i64().expect("count")
    );
    verifies(&dir, &run);
    assert_eq!(ctl_ok(&dir, &["artifact", "list"]), artifacts);
    // Its check by code cannot be run again on what is gone, and says why.
    let (code, lines, _) = ctl(&dir, &["run", "check", &run]);
    assert_eq!(code, Some(1));
    let reason = lines[0]["body"]["message"].as_str().unwrap_or_default();
    assert!(reason.contains("deleted under retention"), "{lines:?}");
}

#[test]
fn t79_a_run_that_has_not_ended_is_never_swept() {
    let dir = fresh_dir("engine-retention", "waiting");
    let _core = Core::start(&dir);
    let run = submit(&dir, &asking_task());
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "USER_INPUT");
    let stored = payloads_of(&dir, &run);
    let swept = sweep_at(&dir, now_ms() + 400 * DAY_MS);
    assert_eq!(swept["runs"], 0, "{swept}");
    assert_eq!(payloads_of(&dir, &run), stored);
    assert!(in_payloads(&dir, &run, "Which secret quarter?"));
    let shown = wait_for_run(&dir, &run, |_| true);
    assert_eq!(shown["waiting_reason"], "USER_INPUT");
    assert!(shown.get("content_deleted").is_none(), "{shown}");
}

#[test]
fn t79_never_deletes_nothing_and_the_rule_is_one_of_four() {
    let dir = fresh_dir("engine-retention", "never");
    let _core = Core::start(&dir);
    for refused in ["45", "0", "forever", "-30"] {
        let (code, _, _) = ctl(&dir, &["retention", "set", refused]);
        assert_ne!(code, Some(0), "{refused} was accepted");
    }
    assert_eq!(retention(&dir)["run_content"], "DAYS_90");
    let set = ctl_ok(&dir, &["retention", "set", "never"]);
    assert_eq!(set["run_content"], "NEVER");
    assert_eq!(retention(&dir)["run_content"], "NEVER");

    let run = finished_short_run(&dir, "A secret answer, kept for ever.");
    let stored = payloads_of(&dir, &run);
    let end = ended_at(&dir, &run);
    let swept = sweep_at(&dir, end + 400 * DAY_MS);
    assert_eq!(swept["run_content"], "NEVER");
    assert_eq!(swept["runs"], 0, "{swept}");
    assert_eq!(payloads_of(&dir, &run), stored);

    // A rule chosen later takes it at the next sweep.
    assert_eq!(
        ctl_ok(&dir, &["retention", "set", "365"])["run_content"],
        "DAYS_365"
    );
    let swept = sweep_at(&dir, end + 402 * DAY_MS);
    assert_eq!(swept["run_content"], "DAYS_365");
    assert_eq!(swept["runs"], 1, "{swept}");
    assert!(!in_payloads(&dir, &run, "A secret answer"));
    let shown = wait_for_run(&dir, &run, |_| true);
    assert_eq!(shown["content_deleted"]["rule_days"], 365);
    verifies(&dir, &run);
}

#[test]
fn t79_a_sweep_waits_for_a_backup_that_still_copies() {
    let dir = fresh_dir("engine-retention", "backup");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    std::fs::write(points.join("backup.copying.wait"), "").expect("hold");
    let _core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "backup.copying=wait"),
            ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
        ],
    );
    let run = finished_short_run(&dir, "Copied before it went.");
    let stored = payloads_of(&dir, &run);
    let end = ended_at(&dir, &run);

    // A backup copies the database, then waits before the content.
    let making = {
        let dir = dir.clone();
        std::thread::spawn(move || ctl(&dir, &["backup", "now"]))
    };
    wait_until("the backup did not reach its copy", || {
        points.join("backup.copying.reached").exists()
    });
    set_retention_clock(&dir, end + 91 * DAY_MS);
    std::thread::sleep(Duration::from_millis(3_000));
    assert!(
        retention(&dir).get("last_sweep").is_none(),
        "swept while a backup copies"
    );
    assert_eq!(
        payloads_of(&dir, &run),
        stored,
        "deleted while a backup copies"
    );

    std::fs::remove_file(points.join("backup.copying.wait")).expect("let it go");
    let (code, lines, stderr) = making.join().expect("ctl");
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let swept = sweep_at(&dir, end + 91 * DAY_MS);
    assert_eq!(swept["runs"], 1, "{swept}");
    assert!(!in_payloads(&dir, &run, "Copied before it went."));
    // The backup still holds it, until that backup is replaced (Settings says so).
    let folder = PathBuf::from(
        lines[0]["body"]["backup"]["folder"]
            .as_str()
            .expect("folder"),
    );
    let copy =
        Connection::open_with_flags(folder.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("the backup's database");
    let kept: bool = copy
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM payloads WHERE instr(CAST(body AS TEXT), ?1) > 0)",
            ["Copied before it went."],
            |row| row.get(0),
        )
        .expect("search");
    assert!(kept, "the backup holds the payload");
}

#[test]
fn t79_a_sweep_cut_off_leaves_whole_deletions_and_the_next_finishes() {
    let dir = fresh_dir("engine-retention", "cut-off");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let env = [
        ("DELEGO_FAILPOINTS", "retention.deleted=abort-once"),
        ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
    ];
    let (first, second, end) = {
        let mut core = Core::start_with_env(&dir, &env);
        let first = finished_short_run(&dir, "The first secret.");
        let second = finished_short_run(&dir, "The second secret.");
        let end = ended_at(&dir, &second);
        set_retention_clock(&dir, end + 91 * DAY_MS);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(status) = core.child.try_wait().expect("Core") {
                assert!(!status.success(), "Core was not cut off");
                break;
            }
            assert!(Instant::now() < deadline, "the sweep was never cut off");
            std::thread::sleep(Duration::from_millis(100));
        }
        (first, second, end)
    };
    // One run's content went whole, the other's is all there; no sweep was recorded.
    let deleted: Vec<bool> = [&first, &second]
        .iter()
        .map(|run| {
            count(
                &dir,
                "SELECT EXISTS (SELECT 1 FROM content_deleted WHERE stream_id = ?1)",
                run,
            ) == 1
        })
        .collect();
    assert_eq!(deleted, [true, false]);
    assert!(!in_payloads(&dir, &first, "The first secret."));
    assert!(in_payloads(&dir, &second, "The second secret."));
    assert_eq!(
        count(
            &dir,
            "SELECT count(*) FROM events WHERE kind = 'retention.swept' AND ?1 = ?1",
            "x"
        ),
        0
    );

    // The next sweep, after Core starts again, finishes.
    let _core = Core::start_with_env(&dir, &env);
    let swept = sweep_at(&dir, end + 92 * DAY_MS);
    assert_eq!(swept["runs"], 1, "{swept}");
    assert!(!in_payloads(&dir, &second, "The second secret."));
    for run in [&first, &second] {
        verifies(&dir, run);
        let shown = wait_for_run(&dir, run, |_| true);
        assert_eq!(shown["content_deleted"]["rule_days"], 90);
    }
}

#[test]
fn t79_logs_go_30_days_after_their_day() {
    let dir = fresh_dir("engine-retention", "logs");
    let _core = Core::start(&dir);
    let logs = dir.join("logs");
    let today = daily::day_of(now_ms());
    let write = |name: String| {
        std::fs::write(logs.join(&name), "{}\n").expect("log");
        name
    };
    let old = write(daily::file_name("core", today - 15));
    let recent = write(daily::file_name("worker", today - 5));
    let yesterday = write(daily::file_name("ctl", today - 1));
    let other = write("notes.log".to_string());
    let starting = write("core-start.log".to_string());
    let todays = daily::file_name("core", today);
    assert!(logs.join(&todays).exists(), "Core logs to today's file");

    // 20 days ahead: only a log more than 30 days old goes.
    let swept = sweep_at(&dir, now_ms() + 20 * DAY_MS);
    assert_eq!(swept["logs"], 1, "{swept}");
    assert!(!logs.join(&old).exists());
    for kept in [&recent, &yesterday, &other, &starting, &todays] {
        assert!(logs.join(kept).exists(), "{kept} was deleted");
    }

    // 91 days ahead: a log of today or yesterday by the computer's clock still stays.
    let swept = sweep_at(&dir, now_ms() + 91 * DAY_MS);
    assert_eq!(swept["logs"], 1, "{swept}");
    assert!(!logs.join(&recent).exists());
    for kept in [&yesterday, &other, &starting, &todays] {
        assert!(logs.join(kept).exists(), "{kept} was deleted");
    }
}

/// A run whose deletion fails now is skipped, not the whole sweep (M7 T7.9 review, finding 7):
/// the sweep goes on with the other runs and the logs, records how many it could not delete,
/// and the next sweep tries them again.
#[test]
fn t79_a_run_that_cannot_be_deleted_now_stops_nothing_else_and_is_tried_again() {
    let dir = fresh_dir("engine-retention", "failed");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let env = [
        ("DELEGO_FAILPOINTS", "retention.deleting=error"),
        ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
    ];
    let (first, second, end) = {
        let _core = Core::start_with_env(&dir, &env);
        let first = finished_short_run(&dir, "The first secret.");
        let second = finished_short_run(&dir, "The second secret.");
        let end = ended_at(&dir, &second);
        let old = daily::file_name("worker", daily::day_of(now_ms()) - 5);
        std::fs::write(dir.join("logs").join(&old), "{}\n").expect("log");
        let swept = sweep_at(&dir, end + 91 * DAY_MS);
        // Both runs were tried: the first failure stopped nothing.
        assert_eq!(swept["failed"], 2, "{swept}");
        assert_eq!(swept["runs"], 0, "{swept}");
        assert_eq!(swept["logs"], 1, "{swept}");
        assert!(!dir.join("logs").join(&old).exists());
        assert!(in_payloads(&dir, &first, "The first secret."));
        assert!(in_payloads(&dir, &second, "The second secret."));
        (first, second, end)
    };

    // The next sweep, a day later, deletes them.
    let _core = Core::start(&dir);
    let swept = sweep_at(&dir, end + 93 * DAY_MS);
    assert_eq!(
        (&swept["runs"], &swept["failed"]),
        (&json!(2), &json!(0)),
        "{swept}"
    );
    assert!(!in_payloads(&dir, &first, "The first secret."));
    assert!(!in_payloads(&dir, &second, "The second secret."));
}

/// A sweep deletes a run's content only once its events are read into the relations (M7 T7.13):
/// while the projection fails, the run keeps its content and is counted as not deleted now, and
/// the logs still go; once the projection reads again, the next sweep deletes it and the run's
/// relations are still there (T7.13's independent review, finding 3).
#[test]
fn t713_a_sweep_holds_back_a_run_the_relations_have_not_read_and_the_logs_still_go() {
    let dir = fresh_dir("engine-retention", "relations");
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let env = [
        ("DELEGO_FAILPOINTS", "relations.projecting=error"),
        ("DELEGO_FAILPOINTS_STATE", points.to_str().expect("path")),
    ];
    let (run, end) = {
        let _core = Core::start_with_env(&dir, &env);
        let run = finished_full_run(&dir);
        let end = ended_at(&dir, &run);
        let old = daily::file_name("worker", daily::day_of(now_ms()) - 5);
        std::fs::write(dir.join("logs").join(&old), "{}\n").expect("log");
        let swept = sweep_at(&dir, end + 91 * DAY_MS);
        assert_eq!(
            (&swept["runs"], &swept["failed"], &swept["logs"]),
            (&json!(0), &json!(1), &json!(1)),
            "{swept}"
        );
        assert!(!dir.join("logs").join(&old).exists());
        assert!(in_payloads(&dir, &run, "The hidden third quarter"));
        (run, end)
    };

    // The projection reads again: the next sweep deletes the run's content.
    let _core = Core::start(&dir);
    let swept = sweep_at(&dir, end + 93 * DAY_MS);
    assert_eq!(
        (&swept["runs"], &swept["failed"]),
        (&json!(1), &json!(0)),
        "{swept}"
    );
    assert!(!in_payloads(&dir, &run, "The hidden third quarter"));
    // The tools it called are still related to it.
    let related = ctl_ok(&dir, &["relations", "show", "run", &run]);
    let called: Vec<&str> = related["related"]
        .as_array()
        .expect("related")
        .iter()
        .filter(|item| item["relation"] == "CALLED_TOOL")
        .filter_map(|item| item["to"]["id"].as_str())
        .collect();
    assert_eq!(called.len(), 2, "{related}");
    assert!(called.contains(&"fake.read"), "{related}");
}

/// A planning run that proposed a plan, through the scripted model (as `tests/proposals.rs`).
fn planner_run(dir: &Path) -> String {
    let proposal = json!({
        "name": "Q3",
        "steps": [{"key": "read", "agent": "delego/investigator", "goal": "Read the Q3 notes.",
                   "data_class": "INTERNAL", "outputs": ["notes/read.md"]}],
        "limits": {"model_calls": 10, "total_tokens": 100000, "rework_rounds": 0,
                   "deadline_ms": 3600000}
    });
    let task = json!({
        "goal": "Plan how to read the Q3 notes.",
        "config": {
            "agent": {"id": "delego/planner"},
            "tools": [], "system": [], "max_class": "",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 4, "tool_calls": 2, "total_tokens": 100000,
                        "max_output_tokens": 4000, "model_attempts": 1},
            "model_script": [
                {"tool_calls": [{"name": "artifact.write", "arguments": {
                    "path": "plans/proposal.json", "media_type": "application/json",
                    "content": proposal.to_string()}}]},
                {"text": "The plan is proposed."}
            ]
        }
    });
    let run = submit(dir, &task);
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    run
}

/// What needs a run's deleted content says it was deleted, not that a check failed (M7 T7.9
/// review, finding 6): saving a planning run's proposal, and enabling a skill written in Agent
/// Studio whose only passed trial was swept.
#[test]
fn t79_what_needs_a_deleted_runs_content_says_it_was_deleted() {
    let dir = fresh_dir("engine-retention", "needs-content");
    let _core = Core::start(&dir);
    let planner = planner_run(&dir);

    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n",
    )
    .expect("doc");
    let source = ctl_ok(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("id")
        .to_string();
    let written = dir.join("write.json");
    std::fs::write(
        &written,
        json!({
            "template": "delego/evidence-report",
            "name": "supplier-notes",
            "description": "Reports what the suppliers' notes say.",
            "procedure": "1. Search the documents.\n2. Write the report with citations.",
            "tools": ["workspace.search", "source.read", "artifact.write"]
        })
        .to_string(),
    )
    .expect("file");
    let digest =
        ctl_ok(&dir, &["skill", "write", written.to_str().expect("path")])["skill"]["digest"]
            .as_str()
            .expect("digest")
            .to_string();
    let report = json!({
        "title": "Q3 revenue",
        "question": "What do the documents say about Q3 revenue?",
        "summary": "Revenue grew 12% in the third quarter.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    let trial = dir.join("trial.json");
    std::fs::write(
        &trial,
        json!({
            "digest": digest,
            "goal": "What do the documents say about Q3 revenue? Write an evidence report.",
            "data_class": "INTERNAL",
            "model_script": [
                {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue"}}]},
                {"tool_calls": [{"name": "artifact.write", "arguments": {
                    "path": "reports/q3.json", "media_type": "application/json",
                    "content": report.to_string()}}]},
                {"text": "The report is written."}
            ]
        })
        .to_string(),
    )
    .expect("file");
    let trial_run = ctl_ok(&dir, &["skill", "trial", trial.to_str().expect("path")])["run_id"]
        .as_str()
        .expect("run")
        .to_string();
    wait_for_run(&dir, &trial_run, |body| body["status"] == "SUCCEEDED");

    let end = ended_at(&dir, &trial_run).max(ended_at(&dir, &planner));
    let swept = sweep_at(&dir, end + 91 * DAY_MS);
    assert_eq!(swept["runs"], 2, "{swept}");

    let script = dir.join("step-script.json");
    std::fs::write(&script, json!([{"text": "Done."}]).to_string()).expect("script");
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "plan",
            "propose",
            &planner,
            "--model-script",
            script.to_str().expect("path"),
        ],
    );
    assert_eq!(code, Some(1), "{stderr} {lines:?}");
    let message = lines[0]["body"]["message"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(message.contains("deleted under retention"), "{message}");

    let (code, lines, stderr) = ctl(&dir, &["skill", "enable", &digest]);
    assert_eq!(code, Some(1), "{stderr} {lines:?}");
    let message = lines[0]["body"]["message"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(message.contains("deleted under retention"), "{message}");
    assert!(message.contains(&trial_run), "{message}");
}

/// ADR-036 (14): retention deletes what old runs held, and nothing of a source: not its
/// documents, also the replaced and the removed ones, nor what each sync did. A report, a
/// relation or a memory item still shows what it rested on.
#[test]
fn q27_a_sweep_leaves_the_sources_and_their_documents() {
    let dir = fresh_dir("engine-retention", "sources");
    drop(Core::start(&dir));
    common::synced::a_source_that_synced(&dir, delego_domain::Timestamp::from_unix_millis(1));
    let before = common::synced::all_of_the_sources(&dir);
    let core = Core::start(&dir);
    let run = finished_short_run(&dir, "An old answer");
    let swept = sweep_at(&dir, ended_at(&dir, &run) + 400 * DAY_MS);
    assert_eq!(swept["runs"], 1, "{swept}");
    assert!(!in_payloads(&dir, &run, "An old answer"));
    assert_eq!(common::synced::all_of_the_sources(&dir), before);
    drop(core);
}
