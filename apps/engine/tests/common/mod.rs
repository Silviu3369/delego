//! Starting Core and running `ctl` against it, each test in its own data directory.
#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Every change to a test credential, in every test process, made one at a time.
///
/// Windows Credential Manager can lose or undo changes made at the same time (14 Nov 2026,
/// T4.8): a token one test stored was missing 30 s later while other tests stored and deleted
/// theirs, which failed a recovery test once in 20 runs; in a spike, deletes that had succeeded
/// were undone and one process's credentials stayed missing for 25 s (`ideas.md` I-11). Tests
/// therefore change credentials, themselves or through Core (an account removed), only while
/// holding this: an exclusive lock on one file of the target's temporary directory, released
/// when the guard is dropped or the process ends. Never take it while a [`TestToken`] may be
/// dropped in the same scope: its drop takes it too.
pub struct CredentialLock(std::fs::File);

pub fn credential_lock() -> CredentialLock {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).expect("target tmp dir");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("test-credentials.lock"))
        .expect("the credential lock file");
    file.lock().expect("lock the test credentials");
    CredentialLock(file)
}

impl Drop for CredentialLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Repeats `change` until `name` reads as `expected` (`None`: absent) three times in a row,
/// 50 ms apart, for at most 10 s.
fn settle(name: &str, expected: Option<&str>, change: impl Fn()) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut in_a_row = 0;
    change();
    while in_a_row < 3 {
        std::thread::sleep(Duration::from_millis(50));
        let read = delego_win::credentials::read_credential(name)
            .ok()
            .map(|found| found.map(|credential| credential.secret));
        if read.as_ref().map(Option::as_deref) == Some(expected) {
            in_a_row += 1;
        } else {
            in_a_row = 0;
            assert!(
                Instant::now() < deadline,
                "the test credential {name} did not settle"
            );
            change();
        }
    }
}

/// A fake token a test stores in Windows Credential Manager, deleted when this is dropped, also
/// when the test fails before its end. Its name is unique to the test process. Storing and
/// deleting take the [`credential_lock`] and are confirmed by reading back.
pub struct TestToken(pub String);

impl TestToken {
    pub fn store(name: &str, value: &str) -> TestToken {
        let _lock = credential_lock();
        settle(name, Some(value), || {
            delego_win::credentials::write_credential(name, value).expect("store a test token");
        });
        TestToken(name.to_string())
    }
}

impl Drop for TestToken {
    fn drop(&mut self) {
        let _lock = credential_lock();
        let name = self.0.clone();
        settle(&name, None, || {
            let _ = delego_win::credentials::delete_credential(&name);
        });
    }
}

/// Every file under `dir` (database, its WAL, logs) is searched for `needle` as UTF-8 and UTF-16.
pub fn appears_anywhere(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("dir").flatten() {
                pending.push(entry.path());
            }
        } else if let Ok(bytes) = std::fs::read(&path) {
            let has = |n: &[u8]| bytes.windows(n.len()).any(|w| w == n);
            if has(needle.as_bytes()) || has(&utf16) {
                found.push(path.display().to_string());
            }
        }
    }
    found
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
    wait_for_run_up_to(dir, run, Duration::from_secs(60), done)
}

/// [`wait_for_run`] for up to `timeout`: for a wait that includes a lease expiring.
pub fn wait_for_run_up_to(
    dir: &Path,
    run: &str,
    timeout: Duration,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + timeout;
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

// ---------------------------------------------------------------------------------------------
// Routines (M5 T5.9): the test clock of a development Core and a routine of the Investigator.
// ---------------------------------------------------------------------------------------------

/// One day, in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// An instant written as `2027-03-28T01:30:00Z`, in Unix milliseconds.
pub fn instant(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>()
        .expect("an instant")
        .as_millisecond()
}

/// Sets the routines' test clock of a development Core (the file `dev-clock`, written whole):
/// its scheduler reads it every second.
pub fn set_clock(dir: &Path, ms: i64) {
    let partial = dir.join("dev-clock.partial");
    std::fs::write(&partial, ms.to_string()).expect("the test clock");
    std::fs::rename(&partial, dir.join("dev-clock")).expect("the test clock");
}

/// A routine of the first-party Investigator (read-only) whose task's scripted model answers
/// `script`; `trigger` and `time_zone` as given, missed firings skipped, no retry.
pub fn routine_definition(name: &str, trigger: Value, time_zone: &str, script: Value) -> Value {
    serde_json::json!({
        "name": name,
        "agent_id": "delego/investigator",
        "goal": "What came into the inbox?",
        "config": {
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 3, "tool_calls": 3, "total_tokens": 100000,
                        "max_output_tokens": 1000, "model_attempts": 1},
            "model_script": script
        },
        "trigger": trigger,
        "time_zone": time_zone
    })
}

/// `ctl` with `args`, which must succeed: its answer's body.
pub fn ctl_ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// Adds `definition` as a routine; returns its id.
pub fn add_routine(dir: &Path, definition: &Value) -> String {
    let file = dir.join(format!("routine-{}.json", uuid_like()));
    std::fs::write(&file, definition.to_string()).expect("routine file");
    let added = ctl_ok(dir, &["routine", "add", file.to_str().expect("path")]);
    added["routine"]["routine_id"]
        .as_str()
        .expect("routine id")
        .to_string()
}

/// Adds `definition` as a routine and enables its version 1 (a development build); returns its
/// id. The scheduler considers instants after the test clock's time then.
pub fn add_and_enable_routine(dir: &Path, definition: &Value) -> String {
    let id = add_routine(dir, definition);
    let enabled = ctl_ok(dir, &["routine", "enable", &id, "1"]);
    assert_eq!(enabled["routine"]["status"], "ENABLED", "{enabled}");
    id
}

/// A routine's firings, newest first.
pub fn firings_of(dir: &Path, routine: &str) -> Vec<Value> {
    ctl_ok(dir, &["routine", "show", routine])["firings"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Waits up to 30 s for a routine to have `count` firings; returns them, newest first.
pub fn wait_for_firings(dir: &Path, routine: &str, count: usize) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let firings = firings_of(dir, routine);
        if firings.len() >= count {
            return firings;
        }
        assert!(
            Instant::now() < deadline,
            "routine {routine}: {} firings, not {count}: {firings:?}",
            firings.len()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Lets the scheduler look a few more times (it looks every second).
pub fn let_the_scheduler_look() {
    std::thread::sleep(Duration::from_millis(3_500));
}
