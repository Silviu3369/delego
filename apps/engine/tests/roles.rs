//! The roles of `delego-engine` (M0 T0.7, updated at T1.9 when the roles gained behaviour):
//! logging, role selection and refusing to guess paths. Logs go under the test target dir,
//! never to the user's real log directory.

mod common;

use common::{Core, ctl, dir_args, engine, fresh_dir};

fn log_messages(path: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect()
}

#[test]
fn each_role_logs_its_start_with_its_version() {
    let dir = fresh_dir("engine-roles", "start");
    let core = Core::start(&dir);
    // The worker started by Core logs too.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while log_messages(&dir.join("logs").join("worker.log")).is_empty() {
        assert!(std::time::Instant::now() < deadline, "no worker log");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(core);
    for role in ["core", "worker", "ctl"] {
        let events = log_messages(&dir.join("logs").join(format!("{role}.log")));
        let start = events
            .iter()
            .find(|e| e["fields"]["message"] == "starting")
            .unwrap_or_else(|| panic!("{role} logged no start: {events:?}"));
        assert_eq!(start["level"], "INFO");
        assert_eq!(start["fields"]["role"], role);
        assert_eq!(start["fields"]["version"], env!("CARGO_PKG_VERSION"));
    }
}

#[test]
fn ctl_without_core_says_so_and_logs_append_across_runs() {
    let dir = fresh_dir("engine-roles", "no-core");
    for _ in 0..2 {
        let (code, lines, stderr) = ctl(&dir, &["health"]);
        assert_eq!(code, Some(2));
        assert!(lines.is_empty());
        assert!(stderr.contains("Core is not running"), "{stderr}");
    }
    let events = log_messages(&dir.join("logs").join("ctl.log"));
    let messages: Vec<&str> = events
        .iter()
        .filter_map(|e| e["fields"]["message"].as_str())
        .collect();
    assert_eq!(messages, ["starting", "stopping", "starting", "stopping"]);
}

#[test]
fn a_second_core_on_the_same_data_directory_says_core_runs_and_touches_nothing() {
    let dir = fresh_dir("engine-roles", "second-core");
    let _core = Core::start(&dir);
    // A write of the running Core still under way, as a starting Core's reconcile removes it.
    let staging = dir.join("staging");
    std::fs::create_dir_all(&staging).expect("staging");
    let unfinished = staging.join("in-progress");
    std::fs::write(&unfinished, b"bytes being written").expect("file");
    let output = engine()
        .args(["--role", "core"])
        .args(dir_args(&dir))
        .output()
        .expect("a second core runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(4), "{stderr}");
    assert!(stderr.contains("already running"), "{stderr}");
    assert!(
        unfinished.exists(),
        "the second Core removed a write of the first"
    );
    assert_eq!(
        ctl(&dir, &["health"]).0,
        Some(0),
        "the first Core still serves"
    );
}

#[test]
fn a_worker_without_core_stops() {
    let dir = fresh_dir("engine-roles", "lonely-worker");
    let output = engine()
        .args(["--role", "worker"])
        .args(dir_args(&dir))
        .output()
        .expect("worker runs");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Core is not running"));
}

#[test]
fn unknown_or_missing_role_and_misplaced_commands_are_rejected() {
    let dir = fresh_dir("engine-roles", "rejected");
    let args = dir_args(&dir);
    let unknown = engine()
        .args(["--role", "admin"])
        .args(&args)
        .output()
        .expect("runs");
    assert_ne!(unknown.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        stderr.contains("core") && stderr.contains("worker") && stderr.contains("ctl"),
        "{stderr}"
    );
    assert_ne!(
        engine().args(&args).output().expect("runs").status.code(),
        Some(0)
    );
    assert!(
        !dir.join("logs").exists(),
        "a rejected start must not create logs"
    );
    let misplaced = engine()
        .args(["--role", "core"])
        .args(&args)
        .arg("health")
        .output()
        .expect("runs");
    assert_eq!(misplaced.status.code(), Some(2));
    let bare = engine()
        .args(["--role", "ctl"])
        .args(&args)
        .output()
        .expect("runs");
    assert_eq!(bare.status.code(), Some(2));
}

#[test]
fn without_localappdata_or_data_dir_the_engine_refuses_to_guess() {
    let output = engine()
        .args(["--role", "ctl", "health"])
        .env_remove("LOCALAPPDATA")
        .output()
        .expect("engine runs");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--data-dir"));
}

#[test]
fn version_flag_prints_the_package_version() {
    let output = engine().arg("--version").output().expect("runs");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("delego-engine {}", env!("CARGO_PKG_VERSION"))
    );
}
