//! Tools disabled in the catalogue, through ctl (M5 T5.13; ux.md §5.4): a disabled tool is
//! refused for every new call, also in a task already running, with the reason recorded; the
//! catalogue shows it; enabled again, it runs. A development build (`dev-approvals`,
//! `dev-fakes`): `ctl tool enable` exists only there.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::Path;

/// A task whose model first takes `delay_ms`, then reads with `fake.read`.
fn reading_task(delay_ms: u64) -> Value {
    json!({
        "goal": "Read q3.txt",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": ["fake.read"],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
            "model_script": [
                {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}], "delay_ms": delay_ms},
                {"text": "Done."}
            ]
        }
    })
}

fn disabled(dir: &Path, tool: &str) -> bool {
    ctl_ok(dir, &["tool", "list"])["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|listed| listed["tool_id"] == tool)
        .map(|listed| listed["disabled"] == true)
        .expect("listed")
}

/// What the policy decided for the run's operations, from its events: a refusal is
/// `operation.denied`, an allowed call `operation.dispatching` with its decision.
fn decisions(dir: &Path, run: &str) -> Vec<String> {
    let db = Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("db");
    let mut statement = db
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind IN ('operation.denied', 'operation.dispatching')
             ORDER BY e.seq",
        )
        .expect("query");
    statement
        .query_map(params![run], |row| row.get::<_, String>(0))
        .expect("rows")
        .map(|text| text.expect("text"))
        .collect()
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(
        code,
        Some(1),
        "{args:?} should be refused: {stderr} {lines:?}"
    );
    lines[0]["body"]["code"].as_str().unwrap_or("").to_string()
}

#[test]
fn a_disabled_tool_is_refused_for_every_new_call_even_in_a_task_already_running() {
    let dir = fresh_dir("engine-catalogue", "disabled");
    let _core = Core::start(&dir);
    assert!(!disabled(&dir, "fake.read"));

    // A task already running when the tool is disabled: its call is refused, with the reason.
    let running = submit(&dir, &reading_task(4_000));
    wait_for_run(&dir, &running, |body| body["status"] == "ACTIVE");
    let answer = ctl_ok(&dir, &["tool", "disable", "fake.read"]);
    assert_eq!(answer["tool_id"], "fake.read");
    assert!(disabled(&dir, "fake.read"));
    assert_eq!(refused(&dir, &["tool", "disable", "fake.read"]), "conflict");
    assert_eq!(
        refused(&dir, &["tool", "disable", "no.such_tool"]),
        "not_found"
    );
    wait_for_run(&dir, &running, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    let decided = decisions(&dir, &running);
    assert!(
        decided.iter().any(|text| text.contains("TOOL_DISABLED")),
        "{decided:?}"
    );

    // A brief shows it refused.
    let brief_file = dir.join("brief.json");
    std::fs::write(&brief_file, reading_task(0).to_string()).expect("brief");
    let brief = ctl_ok(&dir, &["task", "brief", brief_file.to_str().expect("path")]);
    assert!(brief.to_string().contains("TOOL_DISABLED"), "{brief}");

    // Enabled again (development builds only through ctl): a new task's call runs.
    assert_eq!(
        refused(&dir, &["tool", "enable", "fake.write_idempotent"]),
        "conflict"
    );
    ctl_ok(&dir, &["tool", "enable", "fake.read"]);
    assert!(!disabled(&dir, "fake.read"));
    let again = submit(&dir, &reading_task(0));
    let done = wait_for_run(&dir, &again, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let decided = decisions(&dir, &again);
    assert!(
        decided.iter().all(|text| !text.contains("TOOL_DISABLED")),
        "{decided:?}"
    );
}
