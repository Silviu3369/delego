//! The desktop shell's link to Core (M3 T3.1), against a real Core: it starts Core when none
//! runs and again after Core stopped, keeps working when Core is restarted by someone else
//! (also while that restart is still under way), never stops the Core it started, and refuses
//! a server that is not the engine without starting one.
//!
//! Driven through `ctl link-probe` (development builds only), which runs the same
//! `delego_client::CoreLink` and the same command surface (`delego_client::shell`) as the
//! shell, from the engine's own directory, so Core accepts it as a client of this installation.
//! `q08_core_rejects_what_the_shell_forwards_when_it_is_invalid` is the real-Core part of gate
//! Q8: what the shell forwards, Core still checks. The watch test (T3.3) stops Core while the
//! shell watches a run: the watch resumes from the last event it passed on, losing and
//! repeating none.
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
        Probe::start_with(dir, &[])
    }

    /// The same, with `env` set for the probe and so for the Core its link starts.
    fn start_with(dir: &Path, env: &[(&str, &Path)]) -> Probe {
        let mut command = engine();
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command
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
        self.line("health")
    }

    /// One shell command with its arguments, as the WebView would send them.
    fn call(&mut self, command: &str, args: Value) -> Value {
        self.line(&format!("call {command} {args}"))
    }

    /// Starts watching a run; its items come with `next`, then `{"done": ...}` or a rejection.
    fn watch(&mut self, args: Value) {
        writeln!(self.stdin, "watch {args}").expect("the probe reads");
        self.stdin.flush().expect("flush");
    }

    fn line(&mut self, line: &str) -> Value {
        writeln!(self.stdin, "{line}").expect("the probe reads");
        self.stdin.flush().expect("flush");
        self.next()
    }

    fn next(&mut self) -> Value {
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

#[test]
fn q08_core_rejects_what_the_shell_forwards_when_it_is_invalid() {
    let dir = fresh_dir("engine-link", "q08");
    let _core = Core::start(&dir);
    let mut probe = Probe::start(&dir);
    let health = probe.call("health", serde_json::json!({}));
    assert_eq!(health["ok"], true, "{health}");
    assert_eq!(health["answer"]["kind"], "health.status", "{health}");
    // Well-formed for the shell, wrong for Core: Core's typed error reaches the WebView.
    for (command, args, code) in [
        (
            "run_get",
            serde_json::json!({"run_id": "no-such-run"}),
            "not_found",
        ),
        (
            "run_cancel",
            serde_json::json!({"run_id": "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001"}),
            "not_found",
        ),
        (
            "task_submit",
            serde_json::json!({"goal": "x", "config": {"tools": []}}),
            "invalid_body",
        ),
        (
            "provider_set_enabled",
            serde_json::json!({"provider_id": "nobody", "enabled": true}),
            "not_found",
        ),
        (
            "model_qualify",
            serde_json::json!({"provider_id": "nobody", "model_id": "m", "runs": 500}),
            "invalid_body",
        ),
        (
            "skill_enable",
            serde_json::json!({"digest": "sha256:0000"}),
            "not_found",
        ),
        (
            "data_policy_set",
            serde_json::json!({"data_class": "INTERNAL", "localities": ["MARS"]}),
            "invalid_body",
        ),
    ] {
        let answer = probe.call(command, args);
        assert_eq!(answer["ok"], false, "{command}: {answer}");
        assert_eq!(answer["rejection"]["code"], code, "{command}: {answer}");
    }
    // Malformed: the shell rejects it, Core never sees it.
    let answer = probe.call("run_get", serde_json::json!({"run_id": "a\u{0}b"}));
    assert_eq!(answer["rejection"]["code"], "invalid_argument", "{answer}");
    let answer = probe.call(
        "approval_decide",
        serde_json::json!({"approval_id": "x", "decision": "approve"}),
    );
    assert_eq!(answer["rejection"]["code"], "unknown_command", "{answer}");
    assert_eq!(
        probe.health()["started_pid"],
        Value::Null,
        "Core was running: nothing started"
    );
}

/// A task whose run waits for an approval before its write (dev-fakes, as in e2e.rs).
fn waiting_task() -> Value {
    serde_json::json!({
        "goal": "Send the Q3 report to ops",
        "config": {
            "system": ["You are a careful assistant."],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}]},
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: the report was sent."}
            ]
        }
    })
}

fn event_gseqs(item: &Value) -> Vec<i64> {
    item["body"]["events"]
        .as_array()
        .map(|events| events.iter().filter_map(|e| e["gseq"].as_i64()).collect())
        .unwrap_or_default()
}

#[test]
fn the_shell_watch_resumes_after_core_stops_and_loses_or_repeats_no_event() {
    let dir = fresh_dir("engine-link", "watch");
    let mut started = Started(Vec::new());
    let core = Core::start(&dir);
    let run = common::submit(&dir, &waiting_task());
    common::wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let mut probe = Probe::start(&dir);

    let listed = probe.call("run_list", serde_json::json!({}));
    assert_eq!(
        listed["answer"]["body"]["runs"][0]["run_id"],
        run.as_str(),
        "{listed}"
    );
    assert_eq!(
        listed["answer"]["body"]["runs"][0]["status"], "WAITING",
        "{listed}"
    );

    probe.watch(serde_json::json!({"run_id": run, "after_gseq": 0}));
    let replay = probe.next();
    assert_eq!(replay["item"]["kind"], "run.events", "{replay}");
    let mut seen = event_gseqs(&replay["item"]);
    assert!(!seen.is_empty(), "the replay has the run's events so far");

    // Core stops while the shell watches; the link starts it again (as the desktop does).
    drop(core);
    let lost = probe.next();
    assert_eq!(lost["item"]["kind"], "link.lost", "{lost}");
    let resumed = probe.next();
    assert_eq!(resumed["item"]["kind"], "link.resumed", "{resumed}");
    assert_eq!(
        resumed["item"]["body"]["after_gseq"],
        *seen.last().expect("gseq")
    );

    // The run goes on after the approval; the watch passes on what follows, until the end.
    let (_, lines, stderr) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .unwrap_or_else(|| panic!("an approval: {lines:?} {stderr}"))
        .to_string();
    assert_eq!(
        ctl(&dir, &["approval", "decide", &approval, "approve"]).0,
        Some(0)
    );
    let done = loop {
        let line = probe.next();
        if line.get("done").is_some() {
            break line;
        }
        assert_eq!(line["item"]["kind"], "run.events", "{line}");
        seen.extend(event_gseqs(&line["item"]));
    };
    assert_eq!(done["done"]["finished"], true, "{done}");
    assert!(
        seen.windows(2).all(|pair| pair[0] < pair[1]),
        "in order, none twice: {seen:?}"
    );

    // Exactly the run's events: none lost while Core was down.
    let (_, lines, _) = ctl(&dir, &["run", "watch", &run]);
    let all: Vec<i64> = lines.iter().flat_map(event_gseqs).collect();
    assert_eq!(seen, all);
    assert_eq!(done["done"]["after_gseq"], *all.last().expect("events"));

    let health = probe.health();
    started.0.extend(health["started_pid"].as_u64());
    assert!(
        !started.0.is_empty(),
        "the link started Core again: {health}"
    );
}

/// M7 T7.4: the window's first start on a data folder with no workspace. The shell's link is
/// held: a restore chosen there copies the backup into the empty folder with the engine's
/// restore role, and only then starts Core, which serves the restored workspace. Into a folder
/// that holds a workspace nothing is restored, and a backup that does not verify leaves the
/// folder empty, with no Core started.
#[test]
fn q15_the_shells_link_restores_a_backup_into_an_empty_folder_then_starts_core() {
    let from = fresh_dir("engine-link", "restore-from");
    let core = Core::start(&from);
    let input = from.join("input");
    std::fs::create_dir_all(&input).expect("input");
    std::fs::write(
        input.join("notes.md"),
        "# Q3

Revenue grew 12%.
",
    )
    .expect("document");
    let (code, _, stderr) = ctl(
        &from,
        &[
            "document",
            "add",
            input.join("notes.md").to_str().expect("path"),
        ],
    );
    assert_eq!(code, Some(0), "{stderr}");
    let (code, lines, stderr) = ctl(&from, &["backup", "now"]);
    assert_eq!(code, Some(0), "{stderr}");
    let folder = lines[0]["body"]["backup"]["folder"]
        .as_str()
        .expect("folder")
        .to_string();
    drop(core);

    // A changed backup: refused before anything is copied; the link stays held.
    let changed = from.join("changed-copy");
    let copied = std::process::Command::new("robocopy")
        .args([
            folder.as_str(),
            changed.to_str().expect("path"),
            "/E",
            "/NFL",
            "/NDL",
            "/NJH",
            "/NJS",
        ])
        .status()
        .expect("robocopy");
    assert!(
        copied.code().is_some_and(|code| code < 8),
        "copied: {copied:?}"
    );
    let mut bytes = std::fs::read(changed.join("delego.db")).expect("db");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    std::fs::write(changed.join("delego.db"), bytes).expect("changed");

    let into = fresh_dir("engine-link", "restore-into");
    let mut started = Started(Vec::new());
    let mut probe = Probe::start(&into);
    let refused = probe.line(&format!("restore {}", changed.display()));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["rejection"]["code"], "not_restored", "{refused}");
    assert!(
        refused["rejection"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("does not verify")),
        "{refused}"
    );
    assert_eq!(refused["held"], true, "{refused}");
    assert!(
        refused["started_pid"].is_null(),
        "no Core started: {refused}"
    );
    assert!(!into.join("delego.db").exists());

    // The backup as made: restored, then Core started on it.
    let restored = probe.line(&format!("restore {folder}"));
    assert_eq!(restored["ok"], true, "{restored}");
    assert_eq!(
        restored["answer"]["kind"], "workspace.restored",
        "{restored}"
    );
    assert_eq!(
        restored["answer"]["body"]["backup_id"], lines[0]["body"]["backup"]["backup_id"],
        "{restored}"
    );
    assert!(
        !restored.to_string().contains(&folder),
        "the answer names no path: {restored}"
    );
    started
        .0
        .push(started_pid(&restored).expect("the link started Core"));
    let (code, lines, stderr) = ctl(&into, &["document", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        lines[0]["body"]["documents"][0]["name"], "notes.md",
        "{lines:?}"
    );

    // A folder with a workspace: nothing is restored into it.
    let again = probe.line(&format!("restore {folder}"));
    assert_eq!(again["ok"], false, "{again}");
    assert_eq!(again["rejection"]["code"], "not_empty", "{again}");
}

/// M7 T7.5: when the Core the shell started cannot start, the window says why at once: the
/// reason Core gave, not only that it stopped, and without waiting the link's whole patience.
/// Here the database is newer than this build, which Core refuses.
#[test]
fn q16_the_shell_says_why_the_core_it_started_did_not_start() {
    let dir = fresh_dir("engine-link", "why-not");
    drop(Core::start(&dir));
    delego_storage::rusqlite::Connection::open(dir.join("delego.db"))
        .expect("database")
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (9999, '9999_future.sql', 1)",
            [],
        )
        .expect("a newer migration");
    let _started = Started(Vec::new());
    let mut probe = Probe::start(&dir);
    let asked = Instant::now();
    let answer = probe.health();
    assert_eq!(answer["ok"], false, "{answer}");
    let error = answer["error"].as_str().expect("error");
    assert!(error.contains("newer"), "Core's own reason: {error}");
    assert!(error.contains("9999"), "{error}");
    assert!(
        asked.elapsed() < Duration::from_secs(20),
        "said as soon as Core stopped, not after the link's 30 s: {:?}",
        asked.elapsed()
    );
}

/// The same when the link reached Core before Core refused its database: Core holds its pipe
/// before it opens the database (T3.1), so a link can connect, send its request and see the
/// connection close as Core stops. Seen once in `ci/check-all.sh` (11 Dec 2026, T7.14). The
/// window still says Core's reason; the error stays a broken connection, as the request was
/// sent. A failpoint holds Core between its pipe and its database until the link has connected.
#[cfg(feature = "failpoints")]
#[test]
fn q16_the_shell_says_why_when_core_stopped_after_the_link_connected() {
    let dir = fresh_dir("engine-link", "why-not-connected");
    drop(Core::start(&dir));
    delego_storage::rusqlite::Connection::open(dir.join("delego.db"))
        .expect("database")
        .execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (9999, '9999_future.sql', 1)",
            [],
        )
        .expect("a newer migration");
    let points = fresh_dir("engine-link", "why-not-connected-points");
    std::fs::write(points.join("core.pipe_held.wait"), "").expect("hold");
    let _started = Started(Vec::new());
    let mut probe = Probe::start_with(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", Path::new("core.pipe_held=wait")),
            ("DELEGO_FAILPOINTS_STATE", points.as_path()),
        ],
    );
    writeln!(probe.stdin, "health").expect("the probe reads");
    probe.stdin.flush().expect("flush");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !points.join("core.pipe_held.reached").exists() {
        assert!(Instant::now() < deadline, "the link started no Core");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The link tries again at least once a second (`LONGEST_PAUSE`): by now it has connected.
    std::thread::sleep(Duration::from_secs(3));
    std::fs::remove_file(points.join("core.pipe_held.wait")).expect("let it go");
    let answer = probe.next();
    assert_eq!(answer["ok"], false, "{answer}");
    let error = answer["error"].as_str().expect("error");
    assert!(error.contains("newer"), "Core's own reason: {error}");
    assert!(error.contains("9999"), "{error}");
}
