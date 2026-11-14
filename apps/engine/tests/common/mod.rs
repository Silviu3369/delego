//! Starting Core and running `ctl` against it, each test in its own data directory.
#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// A fake token a test stores in Windows Credential Manager, deleted when this is dropped, also
/// when the test fails before its end, so no test token is left on the computer (found on
/// 14 Nov 2026: six were left by tests that failed). Its name is unique to the test process.
pub struct TestToken(pub String);

impl TestToken {
    pub fn store(name: &str, value: &str) -> TestToken {
        delego_win::credentials::write_credential(name, value).expect("store a test token");
        TestToken(name.to_string())
    }
}

impl Drop for TestToken {
    fn drop(&mut self) {
        let _ = delego_win::credentials::delete_credential(&self.0);
    }
}

pub fn engine() -> Command {
    Command::new(env!("CARGO_BIN_EXE_delego-engine"))
}

pub fn fresh_dir(group: &str, name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(group)
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

pub fn dir_args(dir: &Path) -> [String; 4] {
    [
        "--data-dir".to_string(),
        dir.to_string_lossy().into_owned(),
        "--log-dir".to_string(),
        dir.join("logs").to_string_lossy().into_owned(),
    ]
}

pub fn pipe_name(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("run").join("pipe-name"))
        .ok()
        .map(|text| text.trim().to_string())
}

/// `ctl` with `args`: the exit code, every stdout line as JSON, and stderr.
pub fn ctl(dir: &Path, args: &[&str]) -> (Option<i32>, Vec<Value>, String) {
    let output: Output = engine()
        .args(["--role", "ctl"])
        .args(dir_args(dir))
        .args(args)
        .output()
        .expect("ctl runs");
    let lines = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("ctl prints JSON lines"))
        .collect();
    (
        output.status.code(),
        lines,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A running Core; killed when dropped (its job then stops the worker).
pub struct Core {
    pub child: Child,
    pub dir: PathBuf,
}

impl Core {
    pub fn start(dir: &Path) -> Core {
        Core::start_with_env(dir, &[])
    }

    /// Starts Core with extra environment variables; its worker inherits them (failpoints).
    pub fn start_with_env(dir: &Path, env: &[(&str, &str)]) -> Core {
        let mut command = engine();
        for (name, value) in env {
            command.env(name, value);
        }
        let child = command
            .args(["--role", "core"])
            .args(dir_args(dir))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("core starts");
        let core = Core {
            child,
            dir: dir.to_path_buf(),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if pipe_name(dir).is_some() && ctl(dir, &["health"]).0 == Some(0) {
                return core;
            }
            assert!(Instant::now() < deadline, "Core did not become healthy");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("logs").join("core.log")).unwrap_or_default()
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Polls `run show` until `done` holds for its body, for up to 30 s.
pub fn wait_for_run(dir: &Path, run: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (code, lines, stderr) = ctl(dir, &["run", "show", run]);
        assert_eq!(code, Some(0), "{stderr} {lines:?}");
        let body = lines[0]["body"].clone();
        if done(&body) {
            return body;
        }
        assert!(Instant::now() < deadline, "run did not get there: {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Writes a task file and submits it; returns the run id.
pub fn submit(dir: &Path, task: &Value) -> String {
    let file = dir.join(format!("task-{}.json", uuid_like()));
    std::fs::write(&file, task.to_string()).expect("task file");
    let (code, lines, stderr) = ctl(dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "task.submitted", "{lines:?}");
    lines[0]["body"]["run_id"]
        .as_str()
        .expect("run id")
        .to_string()
}

fn uuid_like() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}
