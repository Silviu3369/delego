//! Core, `ctl` and the worker over the real pipe (M1 T1.9): who may talk to whom (Q9, Q17),
//! supervision, and a run without a model in a build without development features.
#![cfg(windows)]

mod common;

use common::{Core, ctl, dir_args, engine, fresh_dir, pipe_name, submit, wait_for_run};
use delego_protocol::{Envelope, HealthGet, Message, encode_frame};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

#[test]
fn q09_the_genuine_ctl_is_served() {
    let dir = fresh_dir("engine-ipc", "served");
    let _core = Core::start(&dir);
    let (code, lines, stderr) = ctl(&dir, &["health"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(lines[0]["kind"], "health.status");
    assert_eq!(lines[0]["body"]["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn q09_a_client_from_another_executable_is_rejected() {
    let dir = fresh_dir("engine-ipc", "foreign-client");
    let core = Core::start(&dir);
    let name = pipe_name(&dir).expect("pipe name");
    // This test binary is the user's own process, but not a Delego executable.
    let mut client = ClientOptions::new()
        .open(&name)
        .expect("the DACL lets the user open it");
    let id = uuid::Uuid::now_v7();
    let frame = encode_frame(&Envelope {
        id,
        corr: id,
        message: Message::HealthGet(HealthGet {}),
    })
    .expect("frame");
    let _ = client.write_all(&frame).await;
    let mut buffer = [0u8; 64];
    let read = tokio::time::timeout(Duration::from_secs(10), client.read(&mut buffer)).await;
    match read {
        Ok(Ok(0)) | Ok(Err(_)) => {}
        Ok(Ok(n)) => panic!("Core answered an unverified client with {n} bytes"),
        Err(_) => panic!("Core neither answered nor closed the connection"),
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !core.log().contains("client rejected") {
        assert!(Instant::now() < deadline, "the rejection is not logged");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn q17_core_refuses_to_start_on_a_squatted_name() {
    let dir = fresh_dir("engine-ipc", "squatted");
    let run_dir = dir.join("run");
    std::fs::create_dir_all(&run_dir).expect("run dir");
    let name = format!(r"\\.\pipe\delego-squat-test-{}", std::process::id());
    std::fs::write(run_dir.join("pipe-name"), &name).expect("name");
    // The squatter: a process that created the name before Core.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let _squatter =
        runtime.block_on(async { delego_win::create_pipe_server(&name, false).expect("squat") });
    let output = engine()
        .args(["--role", "core"])
        .args(dir_args(&dir))
        .output()
        .expect("core runs");
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already taken"), "{stderr}");
}

#[test]
fn q17_ctl_refuses_a_server_that_is_not_the_engine() {
    let dir = fresh_dir("engine-ipc", "foreign-server");
    let run_dir = dir.join("run");
    std::fs::create_dir_all(&run_dir).expect("run dir");
    let name = format!(r"\\.\pipe\delego-impostor-test-{}", std::process::id());
    std::fs::write(run_dir.join("pipe-name"), &name).expect("name");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let impostor =
        runtime.block_on(async { delego_win::create_pipe_server(&name, true).expect("serve") });
    // The impostor accepts in the background and would answer anything it is sent.
    let accepting = std::thread::spawn(move || {
        runtime.block_on(async move {
            let mut impostor = impostor;
            let _ = impostor.connect().await;
            let mut buffer = [0u8; 4096];
            let received =
                tokio::time::timeout(Duration::from_secs(5), impostor.read(&mut buffer)).await;
            matches!(received, Ok(Ok(n)) if n > 0)
        })
    });
    let (code, lines, stderr) = ctl(&dir, &["health"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(lines.is_empty());
    assert!(stderr.contains("refusing the server"), "{stderr}");
    assert!(stderr.contains("not this delego-engine.exe"), "{stderr}");
    assert!(
        !accepting.join().expect("impostor"),
        "ctl sent nothing to the impostor"
    );
}

#[test]
fn q17_the_pipe_name_cannot_be_derived_from_the_user_sid_alone() {
    let sid = delego_win::current_user_sid().expect("sid");
    let mut names = Vec::new();
    for name in ["name-a", "name-b"] {
        let dir = fresh_dir("engine-ipc", name);
        let core = Core::start(&dir);
        let pipe = pipe_name(&dir).expect("name");
        let prefix = format!(r"\\.\pipe\delego-{sid}-");
        let random = pipe
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("{pipe}"));
        assert_eq!(random.len(), 64);
        assert!(random.bytes().all(|b| b.is_ascii_hexdigit()));
        drop(core);
        // The name is kept: Core uses the same one next time.
        let again = Core::start(&dir);
        assert_eq!(pipe_name(&dir).as_deref(), Some(pipe.as_str()));
        drop(again);
        names.push(pipe);
    }
    assert_ne!(names[0], names[1]);
}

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
