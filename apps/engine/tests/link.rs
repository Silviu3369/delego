//! The desktop shell's link to Core (M3 T3.1), against a real Core: it starts Core when none
//! runs and again after Core stopped, keeps working when Core is restarted by someone else
//! (also while that restart is still under way), never stops the Core it started, and refuses
//! a server that is not the engine without starting one.
//!
//! Driven through `ctl link-probe` (development builds only), which runs the same
//! `delego_client::CoreLink` as the shell, from the engine's own directory, so Core accepts it
//! as a client of this installation.
#![cfg(windows)]

mod common;

use common::{Core, ctl, dir_args, engine, fresh_dir, pipe_name};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

/// `ctl link-probe`: one line in (`health`), one JSON line out.
struct Probe {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
}

impl Probe {
    fn start(dir: &Path) -> Probe {
        let mut child = engine()
            .args(["--role", "ctl"])
            .args(dir_args(dir))
            .arg("link-probe")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the probe starts");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Probe {
            child,
            stdin,
            lines,
        }
    }

    fn health(&mut self) -> Value {
        writeln!(self.stdin, "health").expect("the probe reads");
        self.stdin.flush().expect("flush");
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(60))
            .expect("the probe answers");
        serde_json::from_str(&line).expect("one JSON line")
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The Cores a link started left the test's job on purpose; they are stopped here.
struct Started(Vec<u64>);

impl Drop for Started {
    fn drop(&mut self) {
        for pid in &self.0 {
            kill_tree(*pid);
        }
    }
}

fn kill_tree(pid: u64) {
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn wait_until_down(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while ctl(dir, &["health"]).0 == Some(0) {
        assert!(Instant::now() < deadline, "Core did not stop");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn started_pid(answer: &Value) -> Option<u64> {
    answer["started_pid"].as_u64()
}

#[test]
fn the_shell_link_starts_core_when_none_runs_and_again_after_it_stopped() {
    let dir = fresh_dir("engine-link", "starts");
    let mut started = Started(Vec::new());
    let mut probe = Probe::start(&dir);
    assert!(pipe_name(&dir).is_none(), "no Core has run here yet");

    let first = probe.health();
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["kind"], "health.status", "{first}");
    let core = started_pid(&first).expect("the link started Core");
    started.0.push(core);
    assert_eq!(
        ctl(&dir, &["health"]).0,
        Some(0),
        "Core serves other clients"
    );

    kill_tree(core);
    wait_until_down(&dir);
    let second = probe.health();
    assert_eq!(second["ok"], true, "{second}");
    let again = started_pid(&second).expect("the link started Core again");
    started.0.push(again);
    assert_ne!(core, again);

    // Closing the shell never stops Core (architecture.md §5.1).
    drop(probe);
    assert_eq!(ctl(&dir, &["health"]).0, Some(0), "Core outlives the shell");
}

#[test]
fn the_shell_link_keeps_working_when_core_is_restarted_by_someone_else() {
    let dir = fresh_dir("engine-link", "restarted");
    let mut started = Started(Vec::new());
    let core = Core::start(&dir);
    let mut probe = Probe::start(&dir);
    let before = probe.health();
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(
        started_pid(&before),
        None,
        "Core was running: nothing started"
    );

    // A restart that has finished.
    drop(core);
    let core = Core::start(&dir);
    let after = probe.health();
    assert_eq!(after["ok"], true, "{after}");
    assert_eq!(started_pid(&after), None, "it reached the new Core");
    drop(core);

    // A restart still under way when the link asks: the link may start a Core of its own at the
    // same moment; one of the two holds the pipe, the other stops, and the link reaches the one
    // that serves.
    let mut restarting = engine()
        .args(["--role", "core"])
        .args(dir_args(&dir))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("core starts");
    let during = probe.health();
    assert_eq!(during["ok"], true, "{during}");
    if let Some(pid) = started_pid(&during) {
        started.0.push(pid);
    }
    assert_eq!(ctl(&dir, &["health"]).0, Some(0));
    let _ = restarting.kill();
    let _ = restarting.wait();
}

#[test]
fn q17_the_shell_link_refuses_a_server_that_is_not_the_engine_and_starts_no_core() {
    let dir = fresh_dir("engine-link", "impostor");
    let run_dir = dir.join("run");
    std::fs::create_dir_all(&run_dir).expect("run dir");
    let name = format!(r"\\.\pipe\delego-link-impostor-test-{}", std::process::id());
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
    let mut probe = Probe::start(&dir);
    let answer = probe.health();
    assert_eq!(answer["ok"], false, "{answer}");
    let error = answer["error"].as_str().expect("error");
    assert!(error.contains("refusing the server"), "{error}");
    assert!(error.contains("not this delego-engine.exe"), "{error}");
    assert_eq!(
        started_pid(&answer),
        None,
        "a refused server starts no Core"
    );
    assert!(
        !accepting.join().expect("impostor"),
        "the link sent nothing to the impostor"
    );
    assert_eq!(
        std::fs::read_to_string(run_dir.join("pipe-name")).expect("name"),
        name,
        "the pipe name is kept"
    );
}
