//! Gate Q12, UI recovery (M3 T3.3), with the real desktop window: the desktop is killed while a
//! run waits for an approval and opened again; the window shows the run as Core has it (status,
//! events, pending approval), never a terminal state Core did not record, and keeps following
//! it live.
//!
//! What the window shows is read through Windows UI Automation, the accessibility tree a screen
//! reader reads, from a PowerShell helper. The development build of the desktop loads its pages
//! from `devUrl` (http://localhost:1420), so the test serves the built frontend
//! (`apps/desktop/dist`) there with Vite's preview server, from the project's own `node_modules`.
//! Needs: `target/debug/delego-desktop.exe` (built by `cargo test --workspace` or `cargo build -p
//! delego-desktop`), `npm ci` and `npm run build` in `apps/desktop`. `ci/ui-suite.sh` does all
//! of it and runs this test N times in a row.
#![cfg(windows)]

#[path = "../../apps/engine/tests/common/mod.rs"]
mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const FRONTEND_PORT: &str = "1420";

/// The repository root: two levels above the engine's manifest. Not `canonicalize`, which gives
/// a verbatim `\\?\` path on Windows, from which Node does not resolve modules.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the repository")
        .to_path_buf()
}

/// The development desktop beside the engine this test runs, so each accepts the other.
fn desktop_exe() -> PathBuf {
    let exe = Path::new(env!("CARGO_BIN_EXE_delego-engine")).with_file_name("delego-desktop.exe");
    assert!(
        exe.exists(),
        "{} is missing: build it with `cargo build -p delego-desktop` (ci/ui-suite.sh does)",
        exe.display()
    );
    exe
}

/// Vite's preview server for `apps/desktop/dist` on the desktop's `devUrl`; stopped when dropped.
struct Frontend(Child);

impl Frontend {
    fn serve() -> Frontend {
        let desktop = repository().join("apps").join("desktop");
        let vite = desktop
            .join("node_modules")
            .join("vite")
            .join("bin")
            .join("vite.js");
        assert!(
            vite.exists() && desktop.join("dist").join("index.html").exists(),
            "run `npm ci` and `npm run build` in apps/desktop first (ci/ui-suite.sh does)"
        );
        let mut child = Command::new("node")
            .arg(&vite)
            .args(["preview", "--port", FRONTEND_PORT, "--strictPort"])
            .current_dir(&desktop)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("node runs (the desktop's Node version, README)");
        let stdout = child.stdout.take().expect("stdout");
        let (ready, listening) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.contains(FRONTEND_PORT) {
                    let _ = ready.send(());
                }
            }
        });
        listening
            .recv_timeout(Duration::from_secs(30))
            .expect("the preview server listens on 1420 (is another server using it?)");
        Frontend(child)
    }
}

impl Drop for Frontend {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The desktop app on `dir`; killed when dropped.
struct Desktop(Child);

impl Desktop {
    fn open(exe: &Path, dir: &Path) -> Desktop {
        Desktop(
            Command::new(exe)
                .arg("--data-dir")
                .arg(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("the desktop starts"),
        )
    }

    /// Every name in the window's accessibility tree, one per line.
    fn text(&self) -> String {
        const SCRIPT: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 0 }
$root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
$all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($element in $all) { $name = $element.Current.Name; if ($name) { [Console]::Out.WriteLine($name) } }
"#;
        let output = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .output()
            .expect("powershell runs");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Waits until the window shows every line of `expected`; returns what it showed.
    fn wait_for(&self, expected: &[String]) -> String {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            let text = self.text();
            let lines: Vec<&str> = text.lines().map(str::trim).collect();
            if expected.iter().all(|want| lines.contains(&want.as_str())) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "the window never showed {expected:?}; it showed:\n{text}"
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Kills the process the way a crash or Task Manager does: no chance to clean up.
    fn kill(mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A task whose run waits for an approval before its write (dev-fakes, as in e2e.rs).
fn waiting_task() -> Value {
    json!({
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

/// How many events Core has recorded for the run.
fn events_of(dir: &Path, run: &str) -> u64 {
    let (code, lines, stderr) = ctl(dir, &["events", "verify", run]);
    assert_eq!(code, Some(0), "{stderr}");
    lines[0]["body"]["events"].as_u64().expect("events")
}

/// What the window must show for `run` as Core has it now.
fn as_core_has_it(dir: &Path, run: &str, status: &str, approvals: usize) -> Vec<String> {
    vec![
        format!("Run {run}"),
        format!("Status: {status}"),
        format!("Events: {}", events_of(dir, run)),
        format!("Pending approvals: {approvals}"),
    ]
}

const TERMINAL: [&str; 4] = [
    "Status: SUCCEEDED",
    "Status: FAILED",
    "Status: CANCELLED",
    "Status: EXPIRED",
];

#[test]
fn q12_a_desktop_killed_during_a_run_and_opened_again_shows_the_run_as_core_has_it() {
    let desktop = desktop_exe();
    let _frontend = Frontend::serve();
    let dir = fresh_dir("ui", "q12");
    let _core = Core::start(&dir);
    let run = submit(&dir, &waiting_task());
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let waiting = as_core_has_it(&dir, &run, "WAITING (APPROVAL)", 1);

    let window = Desktop::open(&desktop, &dir);
    window.wait_for(&waiting);
    window.kill();

    // Without a window the run is exactly where it was: still waiting, nothing recorded.
    let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
    assert_eq!(lines[0]["body"]["status"], "WAITING", "{lines:?}");
    assert_eq!(as_core_has_it(&dir, &run, "WAITING (APPROVAL)", 1), waiting);

    // Opened again, the window rebuilds the run from Core alone.
    let window = Desktop::open(&desktop, &dir);
    let shown = window.wait_for(&waiting);
    for terminal in TERMINAL {
        assert!(
            !shown.lines().any(|line| line.trim() == terminal),
            "a terminal state Core did not record: {terminal}\n{shown}"
        );
    }

    // And follows it live: the approval decided elsewhere, the run ends, the window shows it.
    let (_, lines, stderr) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .unwrap_or_else(|| panic!("an approval: {lines:?} {stderr}"))
        .to_string();
    assert_eq!(
        ctl(&dir, &["approval", "decide", &approval, "approve"]).0,
        Some(0)
    );
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    window.wait_for(&as_core_has_it(&dir, &run, "SUCCEEDED", 0));
}
