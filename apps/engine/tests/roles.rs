//! Each role starts, logs its version and exits with code 0 (M0 T0.7). Logs go to a directory
//! under the test target dir, never to the user's real log directory.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn engine() -> Command {
    Command::new(env!("CARGO_BIN_EXE_delego-engine"))
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("engine-roles")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn run(args: &[&str]) -> Output {
    engine().args(args).output().expect("engine runs")
}

#[test]
fn each_role_starts_logs_its_version_and_exits_with_code_0() {
    for role in ["core", "worker", "ctl"] {
        let dir = fresh_dir(role);
        let output = run(&[
            "--role",
            role,
            "--log-dir",
            dir.to_str().expect("UTF-8 path"),
        ]);
        assert_eq!(output.status.code(), Some(0), "{role}: {output:?}");
        assert!(output.stdout.is_empty(), "{role} printed to stdout");

        let log = std::fs::read_to_string(dir.join(format!("{role}.log"))).expect("log file");
        let events: Vec<serde_json::Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect();
        let messages: Vec<&str> = events
            .iter()
            .map(|e| e["fields"]["message"].as_str().expect("message"))
            .collect();
        assert_eq!(messages, ["starting", "stopping"], "{role}");
        for event in &events {
            assert_eq!(event["level"], "INFO");
            assert_eq!(event["fields"]["role"], role);
            assert_eq!(event["fields"]["version"], env!("CARGO_PKG_VERSION"));
        }
    }
}

#[test]
fn logs_append_across_runs() {
    let dir = fresh_dir("append");
    let dir_arg = dir.to_str().expect("UTF-8 path");
    for _ in 0..2 {
        assert_eq!(
            run(&["--role", "core", "--log-dir", dir_arg]).status.code(),
            Some(0)
        );
    }
    let log = std::fs::read_to_string(dir.join("core.log")).expect("log file");
    assert_eq!(log.lines().count(), 4);
}

#[test]
fn unknown_or_missing_role_is_rejected() {
    let dir = fresh_dir("rejected");
    let dir_arg = dir.to_str().expect("UTF-8 path");
    let unknown = run(&["--role", "admin", "--log-dir", dir_arg]);
    assert_ne!(unknown.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&unknown.stderr);
    assert!(
        stderr.contains("core") && stderr.contains("worker") && stderr.contains("ctl"),
        "{stderr}"
    );
    assert_ne!(run(&["--log-dir", dir_arg]).status.code(), Some(0));
    assert!(!dir.exists(), "a rejected start must not create logs");
}

#[test]
fn without_localappdata_or_log_dir_the_engine_refuses_to_guess() {
    let output = engine()
        .args(["--role", "core"])
        .env_remove("LOCALAPPDATA")
        .output()
        .expect("engine runs");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--log-dir"));
}

#[test]
fn version_flag_prints_the_package_version() {
    let output = run(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("delego-engine {}", env!("CARGO_PKG_VERSION"))
    );
}
