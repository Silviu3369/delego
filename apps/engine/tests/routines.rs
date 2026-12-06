//! Routines through ctl (M5 T5.9; architecture.md §14), with Core's test clock. What gate Q14
//! (tests/recovery) does not cover: a definition is checked when it is written; read-only only
//! in M5 (an agent whose tools go above R2 cannot be enabled, refused with the reason); a
//! routine whose agent changed is held until it is written and enabled again; a paused routine
//! fires nothing and catches nothing up. A development build (`dev-approvals`, `dev-fakes`).
#![cfg(windows)]

mod common;

use common::{
    Core, add_and_enable_routine, add_routine, ctl, ctl_ok, firings_of, fresh_dir, instant,
    let_the_scheduler_look, routine_definition, set_clock, wait_for_firings, wait_for_run,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn refused(dir: &Path, args: &[&str]) -> (String, String) {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(
        code,
        Some(1),
        "{args:?} should be refused: {stderr} {lines:?}"
    );
    (
        lines[0]["body"]["code"].as_str().unwrap_or("").to_string(),
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or("")
            .to_string(),
    )
}

fn routine_file(dir: &Path, name: &str, definition: &Value) -> PathBuf {
    let file = dir.join(format!("{name}.json"));
    std::fs::write(&file, definition.to_string()).expect("routine file");
    file
}

fn daily_nine() -> Value {
    json!({"every": "day", "at": "09:00"})
}

fn answered() -> Value {
    json!([{"text": "Nothing new."}])
}

fn of_agent(agent: &str) -> Value {
    let mut definition = routine_definition("Daily", daily_nine(), "Europe/Brussels", answered());
    definition["agent_id"] = json!(agent);
    definition
}

/// A copy of the first-party evidence-report skill as `test/writer`, which also asks for a
/// development tool that writes outside Delego (R3).
fn writer_skill(dir: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/evidence-report");
    let target = dir.join("import").join("writer");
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
                .replace("id: delego/evidence-report", "id: test/writer")
                .replace(
                    "  - artifact.write",
                    "  - artifact.write\n  - fake.write_nonidempotent",
                );
        }
        if path == "SKILL.md" {
            text = text.replace("name: evidence-report", "name: writer");
        }
        std::fs::write(to, text).expect("write");
    }
    target
}

#[test]
fn a_definition_is_checked_when_it_is_written() {
    let dir = fresh_dir("engine-routines", "checked");
    let _core = Core::start(&dir);
    let base = routine_definition("Daily", daily_nine(), "Europe/Brussels", answered());
    let mut wrong: Vec<(&str, Value)> = Vec::new();
    let mut with = |what: &'static str, field: &str, value: Value| {
        let mut definition = base.clone();
        definition[field] = value;
        wrong.push((what, definition));
    };
    with(
        "an hour of 24",
        "trigger",
        json!({"every": "day", "at": "24:00"}),
    );
    with(
        "an hourly trigger",
        "trigger",
        json!({"every": "hour", "at": "09:00"}),
    );
    with(
        "a Windows zone name",
        "time_zone",
        json!("W. Europe Standard Time"),
    );
    with("a catch-up of everything", "missed", json!("ALL"));
    with("four retries", "retries", json!(4));
    with(
        "an agent in the config",
        "config",
        json!({"agent": {"id": "delego/investigator"}}),
    );
    with(
        "tools in the config",
        "config",
        json!({"tools": ["fake.write_nonidempotent"]}),
    );
    with("no such agent", "agent_id", json!("delego/nobody"));
    with("an empty goal", "goal", json!(" "));
    for (what, definition) in wrong {
        let file = routine_file(&dir, "wrong", &definition);
        let (code, message) = refused(&dir, &["routine", "add", file.to_str().expect("path")]);
        assert!(
            ["invalid_body", "not_found"].contains(&code.as_str()),
            "{what}: {code} {message}"
        );
    }
    assert!(
        ctl_ok(&dir, &["routine", "list"])["routines"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "nothing written"
    );

    // A good one is a draft, with the agent's version and its time zone as the database names
    // it, and no next firing until it is enabled.
    let id = add_routine(&dir, &base);
    let shown = ctl_ok(&dir, &["routine", "show", &id]);
    let version = &shown["versions"][0];
    assert_eq!(version["status"], "DRAFT", "{shown}");
    assert_eq!(version["agent_version"], 1);
    assert_eq!(version["missed"], "SKIP");
    assert_eq!(version["overlap"], "SKIP");
    assert_eq!(version["next_firing_ms"], Value::Null);
    let (code, _) = refused(&dir, &["routine", "enable", &id, "2"]);
    assert_eq!(code, "conflict", "only the latest version");
    let (code, _) = refused(
        &dir,
        &["routine", "show", "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4000"],
    );
    assert_eq!(code, "not_found");
}

#[test]
fn a_routine_whose_agent_may_act_beyond_r2_cannot_be_enabled() {
    let dir = fresh_dir("engine-routines", "read-only");
    let _core = Core::start(&dir);
    let folder = writer_skill(&dir);
    let imported =
        ctl_ok(&dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    assert_eq!(imported["status"], "VALIDATED", "{imported}");
    ctl_ok(
        &dir,
        &[
            "skill",
            "enable",
            imported["digest"].as_str().expect("digest"),
        ],
    );
    let agent =
        ctl_ok(&dir, &["agent", "add", "Writer", "--skill", "test/writer"])["agent"].clone();
    assert_eq!(agent["max_class"], "R3", "{agent}");
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();

    // Written as a draft: a task of this agent is a task Core accepts.
    let routine = add_routine(&dir, &of_agent(&agent_id));
    let (code, message) = refused(&dir, &["routine", "enable", &routine, "1"]);
    assert_eq!(code, "refused", "{message}");
    assert!(message.contains("read-only only in M5"), "{message}");
    assert!(message.contains("fake.write_nonidempotent"), "{message}");
    assert!(message.contains("R3"), "{message}");
    let shown = ctl_ok(&dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "DRAFT");

    // The first-party Investigator reads and writes Delego's own artifacts only: enabled.
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let investigator = add_and_enable_routine(&dir, &of_agent("delego/investigator"));
    let shown = ctl_ok(&dir, &["routine", "show", &investigator]);
    assert_eq!(shown["versions"][0]["enabled_by"], "ctl (dev-approvals)");
    assert_eq!(
        shown["versions"][0]["next_firing_ms"],
        instant("2027-01-11T08:00:00Z")
    );
}

#[test]
fn a_routine_is_held_when_its_agent_changes_until_it_is_written_and_enabled_again() {
    let dir = fresh_dir("engine-routines", "agent-changed");
    let _core = Core::start(&dir);
    let agent = ctl_ok(
        &dir,
        &[
            "agent",
            "add",
            "Searcher",
            "--skill",
            "delego/evidence-report",
            "--tools",
            "workspace.search",
        ],
    )["agent"]
        .clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let definition = of_agent(&agent_id);
    let routine = add_and_enable_routine(&dir, &definition);

    // The person lets the agent read sources too: a new version the routine was not enabled
    // with.
    let updated = ctl_ok(
        &dir,
        &[
            "agent",
            "update",
            &agent_id,
            "--tools",
            "workspace.search,source.read",
        ],
    );
    assert_eq!(updated["agent"]["version"], 2);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "REFUSED", "{firings:?}");
    assert!(firings[0]["task_id"].is_null());
    let reason = firings[0]["reason"].as_str().unwrap_or("");
    assert!(reason.contains("changed"), "{reason}");
    let shown = ctl_ok(&dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "NEEDS_REVIEW", "{shown}");
    assert_eq!(shown["versions"][0]["status_reason"], reason);

    // Held: the next day fires nothing.
    set_clock(&dir, instant("2027-01-12T08:00:01Z"));
    let_the_scheduler_look();
    assert_eq!(firings_of(&dir, &routine).len(), 1);

    // Written again (the agent's version 2) and enabled: it fires from then on.
    let file = routine_file(&dir, "again", &definition);
    let again = ctl_ok(
        &dir,
        &["routine", "update", &routine, file.to_str().expect("path")],
    );
    assert_eq!(again["routine"]["version"], 2);
    assert_eq!(again["routine"]["agent_version"], 2);
    ctl_ok(&dir, &["routine", "enable", &routine, "2"]);
    set_clock(&dir, instant("2027-01-13T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["version"], 2);
    let run = firings[0]["runs"][0].as_str().expect("run").to_string();
    let end = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(end["pinned"]["agent"]["version"], 2, "{end}");
    let versions = ctl_ok(&dir, &["routine", "show", &routine])["versions"].clone();
    assert_eq!(versions[0]["status"], "SUPERSEDED");
    assert_eq!(versions[1]["status"], "ENABLED");
}

#[test]
fn a_paused_routine_fires_nothing_and_catches_nothing_up() {
    let dir = fresh_dir("engine-routines", "paused");
    let _core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = routine_definition("Daily", daily_nine(), "Europe/Brussels", answered());
    definition["missed"] = json!("LATEST_ONCE");
    let routine = add_and_enable_routine(&dir, &definition);
    let paused = ctl_ok(&dir, &["routine", "disable", &routine]);
    assert_eq!(paused["routine"]["status"], "PAUSED");
    assert_eq!(paused["routine"]["next_firing_ms"], Value::Null);
    let (code, _) = refused(&dir, &["routine", "disable", &routine]);
    assert_eq!(code, "invalid_body", "not enabled");

    set_clock(&dir, instant("2027-01-12T12:00:00Z"));
    let_the_scheduler_look();
    assert!(firings_of(&dir, &routine).is_empty());

    // Enabled again: only the instants after that moment, even with a catch-up declared.
    ctl_ok(&dir, &["routine", "enable", &routine, "1"]);
    let_the_scheduler_look();
    assert!(firings_of(&dir, &routine).is_empty());
    set_clock(&dir, instant("2027-01-13T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(
        firings[0]["scheduled_at_ms"],
        instant("2027-01-13T08:00:00Z")
    );
}

#[test]
fn a_routine_that_reads_the_inbox_names_only_new_files_and_creates_no_task_when_none_is() {
    let dir = fresh_dir("engine-routines", "inbox");
    let _core = Core::start(&dir);
    let inbox = dir.join("inbox");
    std::fs::write(inbox.join("old.md"), "Already there when it was enabled.").expect("old");
    std::fs::write(inbox.join("photo.png"), "not a text file").expect("png");
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = routine_definition("Inbox", daily_nine(), "Europe/Brussels", answered());
    definition["inbox"] = json!("NEW");
    let routine = add_and_enable_routine(&dir, &definition);
    assert_eq!(
        ctl_ok(&dir, &["routine", "show", &routine])["versions"][0]["inbox"],
        "NEW"
    );

    // What the inbox held when it was enabled is not new: no task, no model call.
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "NOTHING_NEW", "{firings:?}");
    assert!(firings[0]["task_id"].is_null());

    // A new file is named in the task's goal, and only it.
    std::fs::write(inbox.join("new.md"), "Came in on Monday.").expect("new");
    set_clock(&dir, instant("2027-01-12T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 2);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["inputs"], json!(["new.md"]));
    let run = firings[0]["runs"][0].as_str().expect("run").to_string();
    let end = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    let goal = end["goal"].as_str().unwrap_or("");
    assert!(goal.starts_with("What came into the inbox?"), "{goal}");
    assert!(goal.contains("[\"new.md\"]"), "{goal}");
    assert!(
        !goal.contains("old.md") && !goal.contains("photo.png"),
        "{goal}"
    );

    // Named once: the next day nothing is new again.
    set_clock(&dir, instant("2027-01-13T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 3);
    assert_eq!(firings[0]["outcome"], "NOTHING_NEW", "{firings:?}");

    // A file whose content changed is new again.
    std::fs::write(inbox.join("old.md"), "Changed since.").expect("changed");
    set_clock(&dir, instant("2027-01-14T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 4);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["inputs"], json!(["old.md"]));
    let run = firings[0]["runs"][0].as_str().expect("run").to_string();
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
}

/// A copy of the first-party evidence-report skill as `test/scout` at `version`, with the
/// tools in `extra` as well.
fn scout_skill(dir: &Path, version: &str, extra: &[&str]) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/evidence-report");
    // The folder carries the skill's name.
    let target = dir.join("import").join(version).join("scout");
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
            let mut tools = "  - artifact.write".to_string();
            for tool in extra {
                tools.push_str(&format!("\n  - {tool}"));
            }
            // The manifest's version line, whatever version the bundled skill is at.
            let bundled = text
                .lines()
                .find(|line| line.starts_with("version: "))
                .expect("a version line")
                .to_string();
            text = text
                .replace("id: delego/evidence-report", "id: test/scout")
                .replace(&bundled, &format!("version: {version}"))
                .replace("  - artifact.write", &tools);
        }
        if path == "SKILL.md" {
            text = text.replace("name: evidence-report", "name: scout");
        }
        std::fs::write(to, text).expect("write");
    }
    target
}

fn import_and_enable(dir: &Path, folder: &Path) {
    let imported =
        ctl_ok(dir, &["skill", "import", folder.to_str().expect("path")])["skill"].clone();
    assert_eq!(imported["status"], "VALIDATED", "{imported}");
    ctl_ok(
        dir,
        &[
            "skill",
            "enable",
            imported["digest"].as_str().expect("digest"),
        ],
    );
}

/// Fourth independent review, 28 Nov 2026 (finding 6): a routine runs with the tools its
/// version recorded, which its native confirmation showed. Another version of its agent's
/// skill, enabled since, changes the agent's tools without changing its version: the next
/// firing creates no task and holds the routine, and that version cannot be enabled again
/// until it is written again.
#[test]
fn a_routine_whose_tools_changed_since_it_was_written_is_held() {
    let dir = fresh_dir("engine-routines", "tools-changed");
    let _core = Core::start(&dir);
    import_and_enable(&dir, &scout_skill(&dir, "1.0.0", &[]));
    let agent = ctl_ok(&dir, &["agent", "add", "Scout", "--skill", "test/scout"])["agent"].clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let definition = of_agent(&agent_id);
    let routine = add_and_enable_routine(&dir, &definition);
    let written = ctl_ok(&dir, &["routine", "show", &routine])["versions"][0].clone();
    let tools: Vec<&str> = written["tools"]
        .as_array()
        .expect("the tools it was written with")
        .iter()
        .filter_map(|tool| tool["tool_id"].as_str())
        .collect();
    assert!(tools.contains(&"artifact.write"), "{written}");
    assert!(!tools.contains(&"fake.read"), "{written}");

    // Another version of the agent's skill adds a tool: the agent keeps its version.
    import_and_enable(&dir, &scout_skill(&dir, "1.1.0", &["fake.read"]));
    let shown = ctl_ok(&dir, &["agent", "show", &agent_id]);
    assert_eq!(shown["version"], agent["version"], "{shown}");

    // The next firing creates no task and holds the routine.
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "REFUSED", "{firings:?}");
    assert!(firings[0]["task_id"].is_null());
    let reason = firings[0]["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("the tools of this routine's task changed since it was written"),
        "{reason}"
    );
    let shown = ctl_ok(&dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "NEEDS_REVIEW", "{shown}");

    // That version cannot be enabled again; written again, it records the tools of now.
    let (code, message) = refused(&dir, &["routine", "enable", &routine, "1"]);
    assert_eq!(code, "conflict", "{message}");
    assert!(
        message.contains("changed since it was written"),
        "{message}"
    );
    let file = routine_file(&dir, "again", &definition);
    let again = ctl_ok(
        &dir,
        &["routine", "update", &routine, file.to_str().expect("path")],
    );
    assert!(
        again["routine"]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .any(|tool| tool["tool_id"] == "fake.read"),
        "{again}"
    );
    ctl_ok(&dir, &["routine", "enable", &routine, "2"]);
}

/// Migration 0023: a version written before Delego recorded a routine's tools has none
/// recorded, so its next firing is held (it fails closed) until the person writes it again.
#[test]
fn a_routine_written_before_its_tools_were_recorded_is_held_at_its_next_firing() {
    let dir = fresh_dir("engine-routines", "tools-unrecorded");
    let _core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(&dir, &of_agent("delego/investigator"));
    delego_storage::rusqlite::Connection::open(dir.join("delego.db"))
        .expect("raw")
        .execute("UPDATE routines SET tools_json = NULL", [])
        .expect("as before migration 0023");
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "REFUSED", "{firings:?}");
    assert!(firings[0]["task_id"].is_null());
    let reason = firings[0]["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("the tools of this routine's task changed since it was written"),
        "{reason}"
    );
    let shown = ctl_ok(&dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "NEEDS_REVIEW", "{shown}");
    // Nor can it be enabled again until it is written again (fifth independent review, 4b).
    let (code, message) = refused(&dir, &["routine", "enable", &routine, "1"]);
    assert_eq!(code, "conflict", "{message}");
    assert!(
        message.contains("changed since it was written"),
        "{message}"
    );
}

/// Fifth independent review, 28 Nov 2026 (finding 1): a routine's failed task is not tried again
/// with tools its version did not record: the routine is held instead.
#[test]
fn a_routines_failed_task_is_not_tried_again_once_its_tools_changed() {
    let dir = fresh_dir("engine-routines", "retry-tools-changed");
    let _core = Core::start(&dir);
    import_and_enable(&dir, &scout_skill(&dir, "1.0.0", &[]));
    let agent = ctl_ok(&dir, &["agent", "add", "Scout", "--skill", "test/scout"])["agent"].clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = of_agent(&agent_id);
    // The task needs a search it never makes: its run fails its completion checks.
    definition["acceptance"] = json!({"required_receipts": ["workspace.search"]});
    definition["retries"] = json!(1);
    let routine = add_and_enable_routine(&dir, &definition);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    let run = firings[0]["runs"][0].as_str().expect("run").to_string();
    wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while firings_of(&dir, &routine)[0]["retry_at_ms"].is_null() {
        assert!(std::time::Instant::now() < deadline, "no retry set");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // Another version of the agent's skill, then the retry's time comes.
    import_and_enable(&dir, &scout_skill(&dir, "1.1.0", &["fake.read"]));
    set_clock(&dir, instant("2027-01-11T08:15:02Z"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let shown = loop {
        let shown = ctl_ok(&dir, &["routine", "show", &routine]);
        if shown["versions"][0]["status"] == "NEEDS_REVIEW" {
            break shown;
        }
        assert!(std::time::Instant::now() < deadline, "not held: {shown}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    let reason = shown["versions"][0]["status_reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("the tools of this routine's task changed since it was written"),
        "{reason}"
    );
    assert_eq!(
        firings_of(&dir, &routine)[0]["runs"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "not tried again"
    );
}

/// Thirteenth independent review, 30 Nov 2026 (finding 2): a store that cannot be read when a
/// routine is due decides nothing. Its firing is neither refused nor held (before, an agent
/// record that could not be read held the routine, which then needed the native confirmation
/// to be enabled again); the next look decides it again, and once the store reads again the
/// routine fires as written.
#[test]
fn a_store_that_cannot_be_read_when_a_routine_is_due_decides_nothing() {
    use delego_storage::rusqlite::Connection;
    let dir = fresh_dir("engine-routines", "store-unreadable");
    let _core = Core::start(&dir);
    import_and_enable(&dir, &scout_skill(&dir, "1.0.0", &[]));
    let agent = ctl_ok(&dir, &["agent", "add", "Scout", "--skill", "test/scout"])["agent"].clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(&dir, &of_agent(&agent_id));
    let raw = || {
        let db = Connection::open(dir.join("delego.db")).expect("db");
        db.busy_timeout(std::time::Duration::from_secs(10))
            .expect("busy timeout");
        db
    };
    let status = || -> String {
        raw()
            .query_row(
                "SELECT status FROM routines WHERE id = ?1 AND version = 1",
                [routine.as_str()],
                |row| row.get(0),
            )
            .expect("its status")
    };
    let firings = || -> i64 {
        raw()
            .query_row(
                "SELECT count(*) FROM routine_firings WHERE routine_id = ?1",
                [routine.as_str()],
                |row| row.get(0),
            )
            .expect("its firings")
    };

    // The store cannot read the agents when the routine is due.
    raw()
        .execute("ALTER TABLE agents RENAME TO agents_unreadable", [])
        .expect("break the store");
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let_the_scheduler_look();
    assert_eq!(status(), "ENABLED", "not held");
    assert_eq!(firings(), 0, "nothing decided");
    let log = std::fs::read_to_string(dir.join("logs").join("core.log")).unwrap_or_default();
    assert!(
        log.contains("no such table: agents"),
        "the scheduler looked and met the unreadable store"
    );

    // The store reads again: the routine fires as written.
    raw()
        .execute("ALTER TABLE agents_unreadable RENAME TO agents", [])
        .expect("mend the store");
    let decided = wait_for_firings(&dir, &routine, 1);
    assert_ne!(decided[0]["outcome"], "REFUSED", "{decided:?}");
    assert!(!decided[0]["task_id"].is_null(), "{decided:?}");
    assert_eq!(status(), "ENABLED");
}

/// A routine of a Scout agent, enabled at 07:00 UTC and due at 08:00 UTC, with `missed` as its
/// policy (`SKIP` or `LATEST_ONCE`) and `table` made unreadable just before it is due: its Core
/// (kept alive), its directory and its id.
fn due_with_unreadable(name: &str, missed: &str, table: &str) -> (Core, PathBuf, String) {
    use delego_storage::rusqlite::Connection;
    let dir = fresh_dir("engine-routines", name);
    let core = Core::start(&dir);
    import_and_enable(&dir, &scout_skill(&dir, "1.0.0", &[]));
    let agent = ctl_ok(&dir, &["agent", "add", "Scout", "--skill", "test/scout"])["agent"].clone();
    let agent_id = agent["agent_id"].as_str().expect("id").to_string();
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = of_agent(&agent_id);
    definition["missed"] = json!(missed);
    let routine = add_and_enable_routine(&dir, &definition);
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    db.execute(
        &format!("ALTER TABLE {table} RENAME TO {table}_unreadable"),
        [],
    )
    .expect("break the store");
    (core, dir, routine)
}

/// The routine's status (its version 1) and its firings, read from the store directly.
fn status_and_firings(dir: &Path, routine: &str) -> (String, Vec<(String, String)>) {
    use delego_storage::rusqlite::Connection;
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    let status: String = db
        .query_row(
            "SELECT status FROM routines WHERE id = ?1 AND version = 1",
            [routine],
            |row| row.get(0),
        )
        .expect("its status");
    let mut statement = db
        .prepare(
            "SELECT outcome, COALESCE(reason, '') FROM routine_firings WHERE routine_id = ?1
             ORDER BY scheduled_at",
        )
        .expect("query");
    let firings = statement
        .query_map([routine], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("firings");
    (status, firings)
}

/// Sets the routine clock to `at`, waits until the scheduler looked at that clock and met
/// `error` (its warning names the clock), and checks that nothing of the routine was decided.
fn still_undecided_at(dir: &Path, routine: &str, at: &str, error: &str) {
    let clock = instant(at);
    set_clock(dir, clock);
    let looked = format!("\"clock\":{clock},");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let log = std::fs::read_to_string(dir.join("logs").join("core.log")).unwrap_or_default();
        if log
            .lines()
            .any(|line| line.contains(&looked) && line.contains(error))
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the scheduler never looked at {at} and met {error}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(
        status_and_firings(dir, routine),
        ("ENABLED".to_string(), Vec::new()),
        "decided again at {at} while it may pass"
    );
}

/// Waits up to 30 s for the routine's first firing, read from the store directly.
fn first_firing(dir: &Path, routine: &str) -> (String, Vec<(String, String)>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (status, firings) = status_and_firings(dir, routine);
        if !firings.is_empty() {
            return (status, firings);
        }
        assert!(std::time::Instant::now() < deadline, "never decided");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Seventeenth and eighteenth independent reviews: an on-time firing whose task meets an internal
/// error (here the skills cannot be read) is decided again through its whole on-time window, here
/// first looked at seven minutes after its time; then it is missed with that error, and the
/// routine stays enabled. It also reaches the task's branch of the look, as the agent is read
/// without its skill.
#[test]
fn a_firing_whose_task_meets_an_internal_error_waits_through_its_window_then_is_missed_with_it() {
    let (_core, dir, routine) = due_with_unreadable("internal-make", "SKIP", "skills");
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:07:00Z",
        "no such table: skills",
    );
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:09:00Z",
        "no such table: skills",
    );
    set_clock(&dir, instant("2027-01-11T08:10:01Z"));
    let (status, firings) = first_firing(&dir, &routine);
    assert_eq!(status, "ENABLED");
    assert_eq!(firings.len(), 1, "{firings:?}");
    assert_eq!(firings[0].0, "MISSED", "{firings:?}");
    assert!(
        firings[0]
            .1
            .starts_with("it could not be decided while it was due: ")
            && firings[0].1.contains("no such table: skills"),
        "its own reason: {firings:?}"
    );
}

/// Seventeenth independent review: under `LATEST_ONCE`, a firing whose agent cannot be read is
/// decided again through its on-time window, then late for five minutes from its first late
/// error; then it is refused with that error and the routine held.
#[test]
fn a_late_firing_whose_agent_cannot_be_read_for_long_holds_the_routine_with_the_reason() {
    let (_core, dir, routine) = due_with_unreadable("internal-agent", "LATEST_ONCE", "agents");
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:00:01Z",
        "no such table: agents",
    );
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:10:01Z",
        "no such table: agents",
    );
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:14:30Z",
        "no such table: agents",
    );
    set_clock(&dir, instant("2027-01-11T08:15:02Z"));
    // The firing is recorded, then the routine held, in two steps: wait for the hold.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let firings = loop {
        let (status, firings) = status_and_firings(&dir, &routine);
        if status == "NEEDS_REVIEW" {
            break firings;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never held: {status} {firings:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    assert_eq!(firings[0].0, "REFUSED", "{firings:?}");
    assert!(
        firings[0].1.contains("no such table: agents"),
        "its own reason: {firings:?}"
    );
}

/// Eighteenth independent review, 5 Dec 2026 (finding 4): under SKIP, a firing whose agent cannot
/// be read through its whole on-time window is missed with that error, and the routine is held,
/// as a late firing's would be.
#[test]
fn a_firing_whose_agent_cannot_be_read_through_its_window_is_missed_and_holds_the_routine() {
    let (_core, dir, routine) = due_with_unreadable("internal-agent-skip", "SKIP", "agents");
    still_undecided_at(
        &dir,
        &routine,
        "2027-01-11T08:00:01Z",
        "no such table: agents",
    );
    set_clock(&dir, instant("2027-01-11T08:10:01Z"));
    // The firing is recorded, then the routine held, in two steps: wait for the hold.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let firings = loop {
        let (status, firings) = status_and_firings(&dir, &routine);
        if status == "NEEDS_REVIEW" {
            break firings;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "never held: {status} {firings:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    assert_eq!(firings[0].0, "MISSED", "{firings:?}");
    assert!(
        firings[0]
            .1
            .starts_with("it could not be decided while it was due: ")
            && firings[0].1.contains("no such table: agents"),
        "its own reason: {firings:?}"
    );
}

/// An inbox routine of the Investigator with `missed` as its policy, enabled at 07:00 UTC and due
/// at 08:00 UTC, whose inbox folder is then replaced by a file, so it cannot be listed: its Core,
/// directory and id.
fn inbox_unreadable(name: &str, missed: &str) -> (Core, PathBuf, String) {
    let dir = fresh_dir("engine-routines", name);
    let core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = routine_definition("Inbox", daily_nine(), "Europe/Brussels", answered());
    definition["inbox"] = json!("NEW");
    definition["missed"] = json!(missed);
    let routine = add_and_enable_routine(&dir, &definition);
    let inbox = dir.join("inbox");
    std::fs::remove_dir_all(&inbox).expect("the inbox folder");
    std::fs::write(&inbox, "not a folder").expect("a file in its place");
    (core, dir, routine)
}

/// Fifteenth and seventeenth independent reviews: every error that may pass meets the same
/// waits, whatever its source; here the inbox cannot be listed. Under `LATEST_ONCE` nothing is
/// recorded through the on-time window, nor for five minutes late; then the firing is refused
/// with that error.
#[test]
fn an_inbox_that_cannot_be_listed_waits_then_refuses_the_late_firing_with_it() {
    let (_core, dir, routine) = inbox_unreadable("inbox-unreadable", "LATEST_ONCE");
    still_undecided_at(&dir, &routine, "2027-01-11T08:00:01Z", "the inbox:");
    still_undecided_at(&dir, &routine, "2027-01-11T08:10:01Z", "the inbox:");
    set_clock(&dir, instant("2027-01-11T08:15:02Z"));
    let (status, firings) = first_firing(&dir, &routine);
    assert_eq!(status, "ENABLED");
    assert_eq!(firings.len(), 1, "{firings:?}");
    assert_eq!(firings[0].0, "REFUSED", "{firings:?}");
    assert!(firings[0].1.starts_with("the inbox:"), "{firings:?}");
}

/// Fifteenth independent review (finding 2): a firing decided again for an error, then missed
/// (the computer slept past its on-time window), is recorded with that error, never as "Delego
/// was not running".
#[test]
fn a_firing_decided_again_then_missed_says_why_not_that_delego_was_off() {
    let (_core, dir, routine) = inbox_unreadable("inbox-then-missed", "SKIP");
    still_undecided_at(&dir, &routine, "2027-01-11T08:00:01Z", "the inbox:");
    set_clock(&dir, instant("2027-01-11T08:30:01Z"));
    let (_, firings) = first_firing(&dir, &routine);
    assert_eq!(firings[0].0, "MISSED", "{firings:?}");
    assert!(
        firings[0]
            .1
            .starts_with("it could not be decided while it was due: the inbox:"),
        "{firings:?}"
    );
}

/// Fifteenth independent review (finding 1): a routine that uses no tool server's tool does not
/// wait for the tool servers' record: it fires on time while that record cannot be read.
#[test]
fn a_routine_without_tool_server_tools_fires_while_their_record_cannot_be_read() {
    use delego_storage::rusqlite::Connection;
    let dir = fresh_dir("engine-routines", "tool-servers-unreadable");
    let _core = Core::start(&dir);
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let routine = add_and_enable_routine(&dir, &of_agent("delego/investigator"));
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    db.execute(
        "ALTER TABLE tool_servers RENAME TO tool_servers_unreadable",
        [],
    )
    .expect("break the store");
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let (status, firings) = first_firing(&dir, &routine);
    assert_eq!(status, "ENABLED");
    assert_eq!(firings[0].0, "ON_TIME", "{firings:?}");
}

/// A routine of `agent` whose task fails its completion checks, with one retry declared, enabled
/// at 07:00 UTC; its first firing at 08:00 UTC has failed and its retry is set (for 08:15:01
/// UTC). Its Core, directory and id.
fn failed_with_a_retry_set(name: &str, agent: Option<&str>) -> (Core, PathBuf, String) {
    let dir = fresh_dir("engine-routines", name);
    let core = Core::start(&dir);
    let agent_id = match agent {
        Some(agent) => {
            import_and_enable(&dir, &scout_skill(&dir, "1.0.0", &[]));
            let added = ctl_ok(&dir, &["agent", "add", agent, "--skill", "test/scout"]);
            added["agent"]["agent_id"].as_str().expect("id").to_string()
        }
        None => "delego/investigator".to_string(),
    };
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    let mut definition = of_agent(&agent_id);
    // The task needs a search it never makes: its run fails its completion checks.
    definition["acceptance"] = json!({"required_receipts": ["workspace.search"]});
    definition["retries"] = json!(1);
    let routine = add_and_enable_routine(&dir, &definition);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firings = wait_for_firings(&dir, &routine, 1);
    let run = firings[0]["runs"][0].as_str().expect("run").to_string();
    wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while firings_of(&dir, &routine)[0]["retry_at_ms"].is_null() {
        assert!(std::time::Instant::now() < deadline, "no retry set");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(
        firings_of(&dir, &routine)[0]["retry_at_ms"],
        instant("2027-01-11T08:15:01Z")
    );
    (core, dir, routine)
}

/// The firing that created a task.
fn with_its_task(dir: &Path, routine: &str) -> Value {
    firings_of(dir, routine)
        .into_iter()
        .find(|firing| !firing["task_id"].is_null())
        .expect("the firing with its task")
}

/// Waits up to 30 s for the firing that created a task to keep a reason (its retry given up);
/// returns it.
fn given_up(dir: &Path, routine: &str) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let firing = with_its_task(dir, routine);
        if firing["reason"].is_string() {
            return firing;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "not given up: {firing}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Breaks the store: `table` cannot be read.
fn unreadable(dir: &Path, table: &str) {
    use delego_storage::rusqlite::Connection;
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    db.execute(
        &format!("ALTER TABLE {table} RENAME TO {table}_unreadable"),
        [],
    )
    .expect("break the store");
}

/// Mends what [`unreadable`] broke.
fn readable(dir: &Path, table: &str) {
    use delego_storage::rusqlite::Connection;
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.busy_timeout(std::time::Duration::from_secs(10))
        .expect("busy timeout");
    db.execute(
        &format!("ALTER TABLE {table}_unreadable RENAME TO {table}"),
        [],
    )
    .expect("mend the store");
}

/// Sixteenth and seventeenth independent reviews: a retry first seen long after its time (here
/// two days: Delego was not running) is given up, never made late for a firing long past.
#[test]
fn a_retry_first_seen_long_after_its_time_is_given_up_not_made() {
    let (_core, dir, routine) = failed_with_a_retry_set("retry-late", None);
    set_clock(&dir, instant("2027-01-13T09:00:00Z"));
    let firing = given_up(&dir, &routine);
    assert_eq!(firing["runs"].as_array().map(Vec::len), Some(1), "not made");
    assert_eq!(firing["retry_at_ms"], Value::Null);
    assert_eq!(
        firing["reason"],
        "its retry was given up: not made within an hour of its time"
    );
}

/// Seventeenth independent review (finding 1): a retry seen on time whose task cannot be made is
/// never made more than an hour after its time, even when the cause has passed by then (here the
/// test clock jumps three hours, as a sleeping computer would): it is given up with the error it
/// met.
#[test]
fn a_retry_is_never_made_more_than_an_hour_after_its_time() {
    let (_core, dir, routine) = failed_with_a_retry_set("retry-error-then-late", None);
    unreadable(&dir, "skills");
    set_clock(&dir, instant("2027-01-11T08:15:01Z"));
    let_the_scheduler_look();
    set_clock(&dir, instant("2027-01-11T08:45:01Z"));
    let_the_scheduler_look();
    let waiting = with_its_task(&dir, &routine);
    assert!(waiting["reason"].is_null(), "within its hour: {waiting}");
    assert_eq!(
        waiting["runs"].as_array().map(Vec::len),
        Some(1),
        "not made"
    );
    // Past the hour: given up. The store is mended only once it was, as a look that read the
    // clock within the hour may still be running and would rightly make the retry then.
    set_clock(&dir, instant("2027-01-11T11:15:01Z"));
    given_up(&dir, &routine);
    readable(&dir, "skills");
    let_the_scheduler_look();
    let firing = with_its_task(&dir, &routine);
    assert_eq!(
        firing["runs"].as_array().map(Vec::len),
        Some(1),
        "never made, even once the store reads again"
    );
    let reason = firing["reason"].as_str().unwrap_or("");
    assert!(
        reason.starts_with(
            "its retry was given up: not made within an hour of its time; the last error it met:"
        ) && reason.contains("no such table: skills"),
        "{reason}"
    );
}

/// Sixteenth independent review (finding 5): on the retry path, another version of the routine's
/// agent holds the routine at once, as a firing would; the retry is not made.
#[test]
fn a_retry_whose_agent_changed_holds_the_routine_at_once() {
    let (_core, dir, routine) = failed_with_a_retry_set("retry-agent-changed", Some("Scout"));
    let agents = ctl_ok(&dir, &["agent", "list"]);
    let agent_id = agents["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .find(|agent| agent["name"] == "Scout")
        .and_then(|agent| agent["agent_id"].as_str())
        .expect("the Scout")
        .to_string();
    let updated = ctl_ok(
        &dir,
        &[
            "agent",
            "update",
            &agent_id,
            "--tools",
            "workspace.search,source.read",
        ],
    );
    assert_eq!(updated["agent"]["version"], 2);
    set_clock(&dir, instant("2027-01-11T08:15:01Z"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let shown = loop {
        let shown = ctl_ok(&dir, &["routine", "show", &routine]);
        if shown["versions"][0]["status"] == "NEEDS_REVIEW" {
            break shown;
        }
        assert!(std::time::Instant::now() < deadline, "not held: {shown}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    let reason = shown["versions"][0]["status_reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("changed since this routine was written (version 1, now 2)"),
        "{reason}"
    );
    assert_eq!(
        with_its_task(&dir, &routine)["runs"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "not tried again"
    );
}
