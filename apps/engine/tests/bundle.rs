//! Run bundles through `ctl` (M7 T7.10; gate Q21's bundle part, `q21_bundle_*`): a run's proof
//! exported to a folder the person chose verifies on its own, copied anywhere, with nothing of the
//! data folder; each way of changing it is reported at the first thing that no longer verifies;
//! a bundle exported before a retention sweep still verifies after it, and its head shows the
//! database still holds what it recorded; the head reveals the newest events cut off in the
//! database, which the chain alone cannot see; a plan step's bundle holds its plan run's stream
//! without the notes other steps posted (Silviu, 9 Dec 2026).
//!
//! The bundles are checked with `delego_bundle::verify`, the code `delego-verify.exe` runs; the
//! executable itself is run from a folder with no data folder in `crates/delego-bundle`'s tests.
//! A development build (`dev-approvals`, `dev-fakes`): the scripted model, the fake tools,
//! retention's test clock.
#![cfg(windows)]

mod common;

use common::{Core, DAY_MS, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the planning run writes: a report it is asked for.
const REPORT: &str = "{\"title\":\"Q3\",\"summary\":\"Revenue grew 12%.\"}";

/// A task that writes one artifact and answers.
fn writing_task() -> Value {
    json!({
        "goal": "Write the Q3 summary.",
        "config": {
            "agent": {"id": "delego/planner"},
            "tools": [], "system": [], "max_class": "",
            "data_class": "CONFIDENTIAL",
            "budgets": {"model_calls": 4, "tool_calls": 2, "total_tokens": 100000,
                        "max_output_tokens": 4000, "model_attempts": 1},
            "model_script": [
                {"tool_calls": [{"name": "artifact.write", "arguments": {
                    "path": "plans/proposal.json", "media_type": "application/json",
                    "content": REPORT}}]},
                {"text": "The summary is written: revenue grew 12%."}
            ]
        }
    })
}

fn written_run(dir: &Path) -> String {
    let run = submit(dir, &writing_task());
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    run
}

/// A folder outside the data folder for proofs.
fn proofs(dir: &Path) -> PathBuf {
    let folder = dir.with_file_name(format!(
        "{}-proofs",
        dir.file_name().expect("name").to_string_lossy()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("proofs");
    folder
}

/// `ctl run export <run> <folder>`: the answer and what ctl said before it.
fn export(dir: &Path, run: &str, to: &Path) -> (Value, String) {
    let (code, lines, stderr) = ctl(dir, &["run", "export", run, to.to_str().expect("path")]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "run.exported", "{lines:?}");
    (lines[0]["body"].clone(), stderr)
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

/// A copy of `bundle` under `to`, as on another computer.
fn copy_of(bundle: &Path, to: &Path) -> PathBuf {
    let target = to.join(bundle.file_name().expect("name"));
    let _ = std::fs::remove_dir_all(&target);
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        std::fs::create_dir_all(target.join(&relative)).expect("folder");
        for entry in std::fs::read_dir(bundle.join(&relative)).expect("read") {
            let entry = entry.expect("entry");
            let path = relative.join(entry.file_name());
            if entry.file_type().expect("type").is_dir() {
                pending.push(path);
            } else {
                std::fs::copy(bundle.join(&path), target.join(&path)).expect("copy");
            }
        }
    }
    target
}

fn problem(bundle: &Path) -> String {
    match delego_bundle::verify(bundle) {
        Ok(verified) => panic!("the changed bundle still verifies: {verified:?}"),
        Err(problem) => problem.to_string(),
    }
}

fn event_lines(bundle: &Path) -> Vec<String> {
    std::fs::read_to_string(bundle.join("run").join("events.jsonl"))
        .expect("events")
        .lines()
        .map(str::to_string)
        .collect()
}

fn set_event_lines(bundle: &Path, lines: &[String]) {
    let mut text = lines.join("\n");
    text.push('\n');
    std::fs::write(bundle.join("run").join("events.jsonl"), text).expect("events");
}

/// Every file of `folder`, read as text where it is text.
fn bundle_text(folder: &Path) -> String {
    let mut text = String::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("read") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else {
                text.push_str(&String::from_utf8_lossy(
                    &std::fs::read(&path).expect("file"),
                ));
                text.push('\n');
            }
        }
    }
    text
}

#[test]
fn q21_bundle_an_untouched_bundle_verifies_on_its_own_anywhere() {
    let dir = fresh_dir("engine-bundle", "untouched");
    let _core = Core::start(&dir);
    let run = written_run(&dir);
    let to = proofs(&dir);
    let (exported, said) = export(&dir, &run, &to);
    // Said before anything was written: what it holds, in clear, at which class.
    assert!(
        said.contains("in clear, at its data class CONFIDENTIAL"),
        "{said}"
    );

    let folder = PathBuf::from(exported["folder"].as_str().expect("folder"));
    assert_eq!(
        folder.parent(),
        Some(to.as_path()),
        "written where the person chose"
    );
    assert!(
        folder
            .file_name()
            .expect("name")
            .to_string_lossy()
            .starts_with("delego-proof-"),
        "{exported}"
    );
    assert_eq!(exported["run_id"], json!(run));
    assert_eq!(exported["data_class"], "CONFIDENTIAL");
    assert_eq!(exported["artifacts"], 1);
    let streams = exported["streams"].as_array().expect("streams");
    assert_eq!(streams.len(), 1, "not a plan step: the run's stream only");
    let events: i64 = database(&dir)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1",
            params![run],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(streams[0]["events"], json!(events));
    assert_eq!(streams[0]["head_seq"], json!(events));
    assert_eq!(streams[0]["payloads_deleted"], 0);

    // It verifies where it was written, and copied to another place, with Core stopped and the
    // data folder gone.
    let verified = delego_bundle::verify(&folder).expect("verifies");
    assert_eq!(verified.run_id, run);
    assert_eq!(verified.artifacts, 1);
    drop(_core);
    let elsewhere = fresh_dir("engine-bundle", "untouched-elsewhere");
    let copy = copy_of(&folder, &elsewhere);
    std::fs::remove_dir_all(&dir).expect("the data folder removed");
    assert_eq!(delego_bundle::verify(&copy), Ok(verified));
    // The artifact is the bytes the run wrote.
    let artifact = std::fs::read_dir(copy.join("artifacts"))
        .expect("artifacts")
        .next()
        .expect("one")
        .expect("entry")
        .path();
    assert_eq!(std::fs::read_to_string(artifact).expect("bytes"), REPORT);
}

#[test]
fn q21_bundle_each_change_is_reported_at_its_first_broken_item() {
    let dir = fresh_dir("engine-bundle", "changed");
    let _core = Core::start(&dir);
    let run = written_run(&dir);
    let to = proofs(&dir);
    let (exported, _) = export(&dir, &run, &to);
    let bundle = PathBuf::from(exported["folder"].as_str().expect("folder"));
    let head = exported["streams"][0]["head_seq"].as_i64().expect("head");
    let work = fresh_dir("engine-bundle", "changed-copies");

    // An event changed.
    let copy = copy_of(&bundle, &work.join("changed"));
    let mut lines = event_lines(&copy);
    lines[1] = lines[1].replace("\"created_at\":", "\"created_at\":1");
    set_event_lines(&copy, &lines);
    assert_eq!(
        problem(&copy),
        "the run's stream, event seq 2: its hash does not match its fields; the event was changed"
    );

    // An event deleted.
    let copy = copy_of(&bundle, &work.join("deleted"));
    let mut lines = event_lines(&copy);
    lines.remove(2);
    set_event_lines(&copy, &lines);
    assert!(
        problem(&copy)
            .starts_with("the run's stream: the chain breaks at seq 3, where seq 4 stands"),
        "{}",
        problem(&copy)
    );

    // An event inserted.
    let copy = copy_of(&bundle, &work.join("inserted"));
    let mut lines = event_lines(&copy);
    let again = lines[0].clone();
    lines.insert(1, again);
    set_event_lines(&copy, &lines);
    assert!(
        problem(&copy)
            .starts_with("the run's stream: the chain breaks at seq 2, where seq 1 stands"),
        "{}",
        problem(&copy)
    );

    // Events moved.
    let copy = copy_of(&bundle, &work.join("moved"));
    let mut lines = event_lines(&copy);
    lines.swap(3, 4);
    set_event_lines(&copy, &lines);
    assert!(
        problem(&copy)
            .starts_with("the run's stream: the chain breaks at seq 4, where seq 5 stands"),
        "{}",
        problem(&copy)
    );

    // An artifact changed.
    let copy = copy_of(&bundle, &work.join("artifact"));
    let artifact = std::fs::read_dir(copy.join("artifacts"))
        .expect("artifacts")
        .next()
        .expect("one")
        .expect("entry")
        .path();
    std::fs::write(
        &artifact,
        "{\"title\":\"Q3\",\"summary\":\"Revenue fell.\"}",
    )
    .expect("bytes");
    assert!(
        problem(&copy).starts_with("artifacts/") && problem(&copy).contains(" changed: "),
        "{}",
        problem(&copy)
    );

    // A missing file: a payload the chain carries.
    let copy = copy_of(&bundle, &work.join("missing"));
    let payload = std::fs::read_dir(copy.join("run").join("payloads"))
        .expect("payloads")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .min_by_key(|name| name.trim_end_matches(".json").parse::<i64>().expect("seq"))
        .expect("a payload");
    std::fs::remove_file(copy.join("run").join("payloads").join(&payload)).expect("removed");
    assert!(
        problem(&copy).starts_with(&format!("missing file run/payloads/{payload}")),
        "{}",
        problem(&copy)
    );

    // A manifest head that does not match: the newest event cut off from the bundle.
    let copy = copy_of(&bundle, &work.join("head"));
    let mut lines = event_lines(&copy);
    lines.pop();
    set_event_lines(&copy, &lines);
    let _ = std::fs::remove_file(
        copy.join("run")
            .join("payloads")
            .join(format!("{head}.json")),
    );
    assert!(
        problem(&copy).starts_with(&format!(
            "the run's stream: the manifest's head is seq {head} ("
        )),
        "{}",
        problem(&copy)
    );

    // `events verify --head` refuses a bundle that does not verify before it asks Core anything.
    let (code, _, stderr) = ctl(
        &dir,
        &[
            "events",
            "verify",
            &run,
            "--head",
            copy.to_str().expect("path"),
        ],
    );
    assert_ne!(code, Some(0));
    assert!(stderr.contains("does not verify"), "{stderr}");
}

/// Sets retention's test clock (the file `dev-retention-clock`, written whole).
fn set_retention_clock(dir: &Path, ms: i64) {
    let partial = dir.join("dev-retention-clock.partial");
    std::fs::write(&partial, ms.to_string()).expect("the test clock");
    std::fs::rename(&partial, dir.join("dev-retention-clock")).expect("the test clock");
}

/// Moves retention's clock to `at` and waits for the sweep it makes there.
fn sweep_at(dir: &Path, at: i64) -> Value {
    set_retention_clock(dir, at);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let state = ctl_ok(dir, &["retention", "show"]);
        if state["last_sweep"]["at_ms"] == json!(at) {
            return state["last_sweep"].clone();
        }
        assert!(Instant::now() < deadline, "no sweep at {at}: {state}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn ended_at(dir: &Path, run: &str) -> i64 {
    database(dir)
        .query_row(
            "SELECT created_at FROM events WHERE stream_id = ?1 AND kind = 'run.succeeded'",
            params![run],
            |row| row.get(0),
        )
        .expect("ended")
}

#[test]
fn q21_bundle_exported_before_a_retention_sweep_still_verifies_after_it() {
    let dir = fresh_dir("engine-bundle", "retention");
    let _core = Core::start(&dir);
    let run = written_run(&dir);
    let to = proofs(&dir);
    let (before, _) = export(&dir, &run, &to);
    let old = PathBuf::from(before["folder"].as_str().expect("folder"));
    let old_text = bundle_text(&old);
    assert!(
        old_text.contains("revenue grew 12%"),
        "the model's answer is in it"
    );

    let swept = sweep_at(&dir, ended_at(&dir, &run) + 91 * DAY_MS);
    assert_eq!(swept["runs"], 1, "{swept}");

    // The older bundle keeps everything and still verifies; the database still holds its head.
    assert!(delego_bundle::verify(&old).is_ok());
    assert_eq!(bundle_text(&old), old_text);
    let checked = ctl_ok(
        &dir,
        &[
            "events",
            "verify",
            &run,
            "--head",
            old.to_str().expect("path"),
        ],
    );
    assert_eq!(checked["broken"], Value::Null, "{checked}");
    assert_eq!(checked["head_seq"], before["streams"][0]["head_seq"]);

    // A bundle exported now verifies too, and says which payloads were deleted.
    let (after, _) = export(&dir, &run, &to);
    let new = PathBuf::from(after["folder"].as_str().expect("folder"));
    assert_ne!(new, old);
    let deleted = after["streams"][0]["payloads_deleted"]
        .as_u64()
        .expect("deleted");
    assert!(deleted >= 1, "{after}");
    assert_eq!(
        after["streams"][0]["payloads"].as_u64().expect("payloads") + deleted,
        before["streams"][0]["payloads"].as_u64().expect("payloads")
    );
    assert_eq!(
        after["streams"][0]["head_hash"],
        before["streams"][0]["head_hash"]
    );
    let verified = delego_bundle::verify(&new).expect("verifies");
    assert_eq!(verified.streams[0].deleted, deleted);
    assert!(!bundle_text(&new).contains("revenue grew 12%"));
}

#[test]
fn q21_bundle_a_head_reveals_the_newest_events_cut_off_in_the_database() {
    let dir = fresh_dir("engine-bundle", "cut-off");
    let core = Core::start(&dir);
    let run = written_run(&dir);
    let to = proofs(&dir);
    let (exported, _) = export(&dir, &run, &to);
    let bundle = exported["folder"].as_str().expect("folder").to_string();
    let head = exported["streams"][0]["head_seq"].as_i64().expect("head");
    drop(core);

    // The run's newest event deleted from the database, with its payload: a valid, shorter
    // chain.
    let connection = Connection::open(dir.join("delego.db")).expect("database");
    connection
        .execute(
            "DELETE FROM payloads WHERE id = (SELECT payload_ref FROM events
                                              WHERE stream_id = ?1 AND seq = ?2)",
            params![run, head],
        )
        .expect("payload");
    connection
        .execute(
            "DELETE FROM events WHERE stream_id = ?1 AND seq = ?2",
            params![run, head],
        )
        .expect("event");
    drop(connection);

    let _core = Core::start(&dir);
    let alone = ctl_ok(&dir, &["events", "verify", &run]);
    assert_eq!(
        alone["broken"],
        Value::Null,
        "the chain alone sees nothing: {alone}"
    );
    let (code, lines, stderr) = ctl(&dir, &["events", "verify", &run, "--head", &bundle]);
    assert_eq!(code, Some(1), "{stderr} {lines:?}");
    assert_eq!(
        lines[0]["body"]["broken"],
        json!(format!(
            "the head kept elsewhere is seq {head}, but the chain ends at seq {}: its newest \
             events were cut off",
            head - 1
        ))
    );
}

#[test]
fn an_export_goes_only_into_a_folder_outside_the_data_folder_for_a_run_of_this_workspace() {
    let dir = fresh_dir("engine-bundle", "refused");
    let _core = Core::start(&dir);
    let run = written_run(&dir);
    let refused = |args: &[&str]| {
        let (code, lines, stderr) = ctl(&dir, args);
        assert_eq!(code, Some(1), "{args:?}: {stderr} {lines:?}");
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    };
    let inside = dir.join("inside");
    std::fs::create_dir_all(&inside).expect("folder");
    assert!(
        refused(&["run", "export", &run, inside.to_str().expect("path")])
            .contains("outside Delego's data folder")
    );
    let missing = proofs(&dir).join("not-there");
    assert!(
        refused(&["run", "export", &run, missing.to_str().expect("path")])
            .contains("is not a folder")
    );
    let to = proofs(&dir);
    assert!(
        refused(&[
            "run",
            "export",
            "0190a000-0000-7000-8000-000000000000",
            to.to_str().expect("path")
        ])
        .contains("no run")
    );
    assert_eq!(
        std::fs::read_dir(&to).expect("dir").count(),
        0,
        "nothing written"
    );
    // An export is recorded on the workspace's stream, with where it went.
    export(&dir, &run, &to);
    let recorded: String = database(&dir)
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'run.exported'",
            [],
            |row| row.get(0),
        )
        .expect("recorded");
    let recorded: Value = serde_json::from_str(&recorded).expect("json");
    assert_eq!(recorded["run_id"], json!(run));
    assert!(
        recorded["folder"]
            .as_str()
            .is_some_and(|folder| folder.starts_with(to.to_str().expect("path"))),
        "{recorded}"
    );
}

// ---- A plan step's bundle (Silviu, 9 Dec 2026) ----

fn add_document(dir: &Path) -> String {
    let path = dir.join("q3.md");
    std::fs::write(
        &path,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n",
    )
    .expect("doc");
    ctl_ok(dir, &["document", "add", path.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

/// A copy of the first-party evidence-report skill as `test/noter`, which may also post notes
/// (as `tests/plans.rs`).
fn noter_skill(dir: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/evidence-report");
    let target = dir.join("import").join("noter");
    for path in [
        "SKILL.md",
        "delego.yaml",
        "LICENSE",
        "schemas/output.json",
        "evals/cases.json",
    ] {
        let to = target.join(path);
        std::fs::create_dir_all(to.parent().expect("parent")).expect("dirs");
        let mut text = std::fs::read_to_string(source.join(path)).expect("read");
        if path == "delego.yaml" {
            text = text
                .replace("id: delego/evidence-report", "id: test/noter")
                .replace(
                    "  - artifact.write",
                    "  - artifact.write\n  - artifact.read\n  - note.post",
                );
        }
        if path == "SKILL.md" {
            text = text.replace("name: evidence-report", "name: noter");
        }
        std::fs::write(to, text).expect("write");
    }
    target
}

/// A step's task, scripted to post `note`, search and write its report at `path`.
fn step_config(source: &str, path: &str, note: &str) -> Value {
    let report = json!({
        "title": format!("Q3 revenue ({path})"),
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    json!({
        "data_class": "INTERNAL",
        "budgets": {"model_calls": 6, "tool_calls": 6, "total_tokens": 900000,
                    "max_output_tokens": 2000, "model_attempts": 1},
        "model_script": [
            {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
            {"tool_calls": [{"name": "note.post", "arguments": {"kind": "observation", "text": note}}]},
            {"tool_calls": [{"name": "artifact.write", "arguments": {"path": path,
                "media_type": "application/json", "content": report.to_string()}}]},
            {"text": format!("The report is at {path}.")}
        ]
    })
}

#[test]
fn q21_bundle_a_plan_steps_bundle_holds_its_plan_run_without_another_steps_notes() {
    let dir = fresh_dir("engine-bundle", "plan-step");
    let _core = Core::start(&dir);
    let source = add_document(&dir);
    let folder = noter_skill(&dir);
    let imported =
        ctl_ok(&dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    ctl_ok(
        &dir,
        &[
            "skill",
            "enable",
            imported["digest"].as_str().expect("digest"),
        ],
    );
    let agent =
        ctl_ok(&dir, &["agent", "add", "Noter", "--skill", "test/noter"])["agent"]["agent_id"]
            .as_str()
            .expect("id")
            .to_string();
    let definition = json!({
        "name": "Read then merge",
        "steps": [
            {"key": "read", "agent_id": agent,
             "goal": "How did revenue develop in Q3? Write an evidence report.",
             "config": step_config(&source, "reports/read.json", "Read's own observation"),
             "outputs": ["reports/read.json"]},
            {"key": "merge", "agent_id": agent,
             "goal": "Merge the earlier step's report into one evidence report.",
             "config": step_config(&source, "reports/merged.json", "Merge's own observation"),
             "waits_for": ["read"],
             "inputs": [{"step": "read", "path": "reports/read.json"}],
             "outputs": ["reports/merged.json"]}
        ],
        "limits": {"model_calls": 40, "total_tokens": 1800000, "rework_rounds": 0,
                   "deadline_ms": 3600000}
    });
    let file = dir.join("plan.json");
    std::fs::write(&file, definition.to_string()).expect("plan");
    let plan = ctl_ok(&dir, &["plan", "add", file.to_str().expect("path")])["plan"]["plan_id"]
        .as_str()
        .expect("plan id")
        .to_string();
    let plan_run = ctl_ok(&dir, &["plan", "run", &plan, "1"])["run"]["plan_run_id"]
        .as_str()
        .expect("plan run")
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(120);
    while ctl_ok(&dir, &["plan", "show", &plan])["runs"][0]["status"] != "SUCCEEDED" {
        assert!(Instant::now() < deadline, "the plan run did not succeed");
        std::thread::sleep(Duration::from_millis(200));
    }
    let merge: String = database(&dir)
        .query_row(
            "SELECT r.id FROM plan_run_tasks s JOIN runs r ON r.task_id = s.task_id
             WHERE s.plan_run_id = ?1 AND s.step_key = 'merge'",
            params![plan_run],
            |row| row.get(0),
        )
        .expect("the merge step's run");

    let to = proofs(&dir);
    let (exported, _) = export(&dir, &merge, &to);
    let bundle = PathBuf::from(exported["folder"].as_str().expect("folder"));
    let streams = exported["streams"].as_array().expect("streams");
    assert_eq!(streams.len(), 2, "{exported}");
    assert_eq!(
        (&streams[1]["stream"], &streams[1]["stream_id"]),
        (&json!("PLAN"), &json!(plan_run))
    );
    assert_eq!(streams[1]["payloads_left_out"], 1, "{exported}");
    let verified = delego_bundle::verify(&bundle).expect("verifies");
    assert_eq!(verified.streams[1].left_out, 1);

    // The plan's events are all there; Merge's note is, Read's is not.
    let plan_events: i64 = database(&dir)
        .query_row(
            "SELECT count(*) FROM events WHERE stream_id = ?1",
            params![plan_run],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(streams[1]["events"], json!(plan_events));
    let plan_text = bundle_text(&bundle.join("plan"));
    assert!(plan_text.contains("Merge's own observation"), "{plan_text}");
    assert!(!plan_text.contains("Read's own observation"));
    // The plan's chain still verifies whole in Core, and against the bundle's head.
    let checked = ctl_ok(
        &dir,
        &[
            "events",
            "verify",
            &plan_run,
            "--head",
            bundle.to_str().expect("path"),
        ],
    );
    assert_eq!(checked["broken"], Value::Null, "{checked}");
}
