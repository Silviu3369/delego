//! Core, `ctl` and the worker over the real pipe (M1 T1.9): supervision, typed errors, and a
//! run without a model in a build without development features. The Q9 and Q17 gates with real
//! processes are in tests/security/main.rs.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn the_worker_never_outlives_core() {
    let dir = fresh_dir("engine-ipc", "supervision");
    let core = Core::start(&dir);
    let deadline = Instant::now() + Duration::from_secs(30);
    let pid = loop {
        let started = core
            .log()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|event| event["fields"]["message"] == "worker started")
            .and_then(|event| event["fields"]["pid"].as_u64());
        if let Some(pid) = started {
            break pid as u32;
        }
        assert!(Instant::now() < deadline, "no worker started");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        delego_win::process_image_path(pid).is_ok(),
        "the worker runs"
    );
    drop(core);
    let deadline = Instant::now() + Duration::from_secs(10);
    while delego_win::process_image_path(pid).is_ok() {
        assert!(Instant::now() < deadline, "the worker outlived Core");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn without_a_model_provider_a_run_fails_cleanly() {
    let dir = fresh_dir("engine-ipc", "no-model");
    let _core = Core::start(&dir);
    let run = submit(
        &dir,
        &json!({
            "goal": "Say hello",
            "config": {
                "system": [], "tools": [], "max_class": "R0", "data_class": "PUBLIC",
                "budgets": {"model_calls": 2, "tool_calls": 0, "total_tokens": 1000, "max_output_tokens": 100, "model_attempts": 1}
            }
        }),
    );
    let state = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(state["detail"]["reason"], "model_error_unsupported");
    let (code, lines, _) = ctl(&dir, &["events", "verify", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["broken"], serde_json::Value::Null);
}

#[test]
fn bad_tasks_and_unknown_runs_get_typed_errors() {
    let dir = fresh_dir("engine-ipc", "errors");
    let _core = Core::start(&dir);
    let file = dir.join("bad.json");
    std::fs::write(
        &file,
        json!({"goal": "x", "config": {"tools": []}}).to_string(),
    )
    .expect("file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "invalid_body");
    let (code, lines, _) = ctl(
        &dir,
        &["run", "show", "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001"],
    );
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "not_found");
    let (code, lines, _) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["approvals"], json!([]));
}

#[cfg(not(feature = "dev-approvals"))]
#[test]
fn a_build_without_dev_approvals_has_no_approval_decide() {
    // Release builds have the same features as this one: none of the development features
    // (architecture test). So `approval decide` does not exist in them.
    let dir = fresh_dir("engine-ipc", "no-decide");
    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", "x", "approve"]);
    assert_eq!(code, Some(2));
    assert!(lines.is_empty());
    assert!(
        stderr.contains("unrecognized subcommand 'decide'"),
        "{stderr}"
    );
}
