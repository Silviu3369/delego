//! Jobs: a supervised worker dies with Core's job; Core survives its launcher's job when the
//! job allows breakaway (architecture.md §5.1, §5.2).
//!
//! The test binary runs itself in other roles, chosen by environment variables: a "sleeper"
//! that writes a heartbeat until told to stop, and a "launcher" that starts a sleeper with
//! `spawn_detached` and then waits to be killed.
#![cfg(windows)]

use delego_win::{Detachment, KillOnCloseJob, spawn_detached};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ROLE: &str = "DELEGO_WIN_TEST_ROLE";
const DIR: &str = "DELEGO_WIN_TEST_DIR";

fn me(test: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("test binary"));
    command
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

fn heartbeat(dir: &Path) -> u64 {
    std::fs::metadata(dir.join("heartbeat")).map_or(0, |m| m.len())
}

fn alive(dir: &Path) -> bool {
    let before = heartbeat(dir);
    std::thread::sleep(Duration::from_millis(400));
    heartbeat(dir) > before
}

fn stop(dir: &Path) {
    std::fs::write(dir.join("stop"), b"").expect("stop file");
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("delego-win-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// Role "sleeper": a heartbeat every 50 ms until the stop file appears, at most 30 s.
#[test]
fn role_sleeper() {
    if std::env::var(ROLE).as_deref() != Ok("sleeper") {
        return;
    }
    let dir = PathBuf::from(std::env::var(DIR).expect("dir"));
    let started = Instant::now();
    while !dir.join("stop").exists() && started.elapsed() < Duration::from_secs(30) {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("heartbeat"))
            .expect("heartbeat");
        file.write_all(b".").expect("beat");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Role "launcher": starts a sleeper the way the shell starts Core, reports how, and waits.
#[test]
fn role_launcher() {
    if std::env::var(ROLE).as_deref() != Ok("launcher") {
        return;
    }
    let mut sleeper = me("role_sleeper");
    sleeper.env(ROLE, "sleeper").stdout(Stdio::null());
    let (_child, detachment) = spawn_detached(&mut sleeper).expect("spawn");
    println!("detachment={detachment:?}");
    std::thread::sleep(Duration::from_secs(30));
}

fn start_launcher_in(job: &KillOnCloseJob, dir: &Path) -> (Child, String) {
    let mut launcher = me("role_launcher");
    launcher.env(ROLE, "launcher").env(DIR, dir);
    // The launcher is put in the job right after it starts, before it starts the sleeper (it
    // only does so once it runs its test, well after this call returns).
    let mut child = launcher.spawn().expect("launcher");
    job.assign(&child).expect("assign");
    let mut output = String::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let stdout = child.stdout.as_mut().expect("stdout");
    while !output.contains("detachment=") {
        assert!(
            Instant::now() < deadline,
            "the launcher did not report: {output}"
        );
        let mut byte = [0u8; 1];
        use std::io::Read;
        if stdout.read(&mut byte).expect("read") == 0 {
            break;
        }
        output.push(byte[0] as char);
    }
    while !output.ends_with('\n') {
        let mut byte = [0u8; 1];
        use std::io::Read;
        if stdout.read(&mut byte).expect("read") == 0 {
            break;
        }
        output.push(byte[0] as char);
    }
    // The test harness prints the test name on the same line, before the report.
    let line = output
        .split("detachment=")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .map(|value| format!("detachment={value}"))
        .unwrap_or_default();
    (child, line)
}

fn wait_for_heartbeat(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while heartbeat(dir) == 0 {
        assert!(Instant::now() < deadline, "the sleeper never started");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_supervised_process_dies_when_its_job_closes() {
    let dir = temp_dir("supervised");
    let job = KillOnCloseJob::new(false).expect("job");
    let mut sleeper = me("role_sleeper");
    sleeper
        .env(ROLE, "sleeper")
        .env(DIR, &dir)
        .stdout(Stdio::null());
    let mut child = sleeper.spawn().expect("spawn");
    job.assign(&child).expect("assign");
    wait_for_heartbeat(&dir);
    assert!(alive(&dir));
    drop(job);
    // Killed when the job closed (Windows reports exit code 0 for that), long before the
    // sleeper's own 30 s.
    child.wait().expect("wait");
    assert!(!alive(&dir));
}

#[test]
fn core_leaves_a_launcher_job_that_allows_breakaway_and_survives_it() {
    let dir = temp_dir("breakaway");
    let job = KillOnCloseJob::new(true).expect("job");
    let (mut launcher, line) = start_launcher_in(&job, &dir);
    assert_eq!(line, format!("detachment={:?}", Detachment::Detached));
    wait_for_heartbeat(&dir);
    drop(job);
    launcher.wait().expect("launcher killed");
    assert!(alive(&dir), "Core survived the launcher's job");
    stop(&dir);
}

#[test]
fn core_inside_a_launcher_job_that_forbids_breakaway_says_so() {
    let dir = temp_dir("inside");
    let job = KillOnCloseJob::new(false).expect("job");
    let (mut launcher, line) = start_launcher_in(&job, &dir);
    assert_eq!(
        line,
        format!("detachment={:?}", Detachment::InsideLauncherJob)
    );
    wait_for_heartbeat(&dir);
    drop(job);
    launcher.wait().expect("launcher killed");
    assert!(
        !alive(&dir),
        "inside the job, Core stops with it: hence the notice"
    );
}
