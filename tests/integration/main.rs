//! Gate Q12, UI recovery (M3 T3.3), with the real desktop window: the desktop is killed while a
//! run waits for an approval and opened again; the window shows the run as Core has it (status,
//! events, pending approval), never a terminal state Core did not record, and keeps following
//! it live.
//!
//! Gate Q8, the approval part with the real window (T3.4): pressing Approve in the WebView opens
//! the native confirmation; cancelled there, nothing is decided; confirmed there, the run goes
//! on.
//!
//! What the window shows is read through Windows UI Automation, the accessibility tree a screen
//! reader reads, from a PowerShell helper. The development build of the desktop loads its pages
//! from `devUrl` (http://localhost:1420), so the test serves the built frontend
//! (`apps/desktop/dist`) there with Vite's preview server, from the project's own `node_modules`.
//! Needs: `target/debug/delego-desktop.exe` (built by `cargo test --workspace` or `cargo build -p
//! delego-desktop`), `npm ci` and `npm run build` in `apps/desktop`. `ci/ui-suite.sh` does all
//! of it and runs these tests N times in a row.
#![cfg(windows)]

#[path = "../../apps/engine/tests/common/mod.rs"]
mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const FRONTEND_PORT: &str = "1420";

/// The window tests run one at a time (Silviu, 9 Nov 2026). A window that opens or closes takes
/// the foreground, and a click posted to a button of a native confirmation that is not the
/// active window can be lost (Microsoft documents this for BM_CLICK): with a third window test
/// beside them, Q8's Cancel was sometimes lost and its confirmation stayed open.
static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Held for a whole window test; a test that failed does not block the others.
fn one_window_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_WINDOW_AT_A_TIME
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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

/// Vite's preview server for `apps/desktop/dist` on the desktop's `devUrl`, once per test
/// process: the tests run in parallel and share it. It is in a kill-on-close job held for the
/// life of the process, so it stops with the test process however that ends.
struct Frontend {
    _job: delego_win::KillOnCloseJob,
    _server: Child,
}

fn frontend() {
    static SERVER: OnceLock<Mutex<Frontend>> = OnceLock::new();
    SERVER.get_or_init(|| Mutex::new(Frontend::serve()));
}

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
        let job = delego_win::KillOnCloseJob::new(false).expect("a job");
        job.assign(&child).expect("the server joins the job");
        listening
            .recv_timeout(Duration::from_secs(30))
            .expect("the preview server listens on 1420 (is another server using it?)");
        Frontend {
            _job: job,
            _server: child,
        }
    }
}

/// The desktop app on `dir`; killed when dropped.
struct Desktop(Child);

impl Desktop {
    /// Each window gets its own WebView2 profile (`WEBVIEW2_USER_DATA_FOLDER`, sources.md):
    /// windows that share one share a browser process, and killing one window (as these tests
    /// do, or a test running in parallel does) could blank the page of another.
    fn open(exe: &Path, dir: &Path) -> Desktop {
        static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = OPENED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Desktop(
            Command::new(exe)
                .arg("--data-dir")
                .arg(dir)
                .env(
                    "WEBVIEW2_USER_DATA_FOLDER",
                    dir.join(format!("webview2-{n}")),
                )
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

    /// Presses the button named `button` in this process's top-level window named `window`
    /// (the main window, or the native confirmation), through UI Automation. False when that
    /// window or button is not there (yet).
    fn press(&self, window: &str, button: &str) -> bool {
        // The WebView's buttons offer UI Automation's Invoke; the task dialog's (class
        // CCPushButton) do not, so they get the click message a mouse click sends (BM_CLICK).
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace DelegoTest -Name Native -MemberDefinition '[DllImport("user32.dll")] public static extern bool PostMessageW(System.IntPtr hWnd, uint msg, System.IntPtr wParam, System.IntPtr lParam);'
$A = [System.Windows.Automation.AutomationElement]
$byProcess = New-Object System.Windows.Automation.PropertyCondition($A::ProcessIdProperty, [int]$env:DELEGO_UI_PID)
$button = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_BUTTON)
$named = New-Object System.Windows.Automation.AndCondition(
  (New-Object System.Windows.Automation.PropertyCondition($A::ControlTypeProperty, [System.Windows.Automation.ControlType]::Window)),
  (New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_WINDOW)))
# The window itself is top-level, or (the native confirmation, owned by the main window) inside it.
$candidates = @()
foreach ($top in @($A::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $byProcess))) {
  if ($top.Current.Name -eq $env:DELEGO_UI_WINDOW) { $candidates += $top }
  $candidates += @($top.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))
}
foreach ($candidate in $candidates) {
  # Only the candidate's own controls: the main window also contains the confirmation.
  foreach ($found in @($candidate.FindAll([System.Windows.Automation.TreeScope]::Descendants, $button))) {
    $owner = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($found)
    while ($owner -and $owner.Current.ControlType -ne [System.Windows.Automation.ControlType]::Window) {
      $owner = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($owner)
    }
    if (-not $owner -or $owner.Current.Name -ne $env:DELEGO_UI_WINDOW) { continue }
    $invoke = $null
    if ($found.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) { $invoke.Invoke(); exit 0 }
    $handle = $found.Current.NativeWindowHandle
    if ($handle -ne 0) { [void][DelegoTest.Native]::PostMessageW([System.IntPtr]$handle, 0x00F5, [System.IntPtr]::Zero, [System.IntPtr]::Zero); exit 0 }
  }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_WINDOW", window)
            .env("DELEGO_UI_BUTTON", button)
            .status()
            .expect("powershell runs")
            .success()
    }

    /// Puts `text` into the main window's field named `field` (UI Automation's Value pattern,
    /// which the page receives as input). It does not take the keyboard focus: a window brought
    /// to the front here would make the other tests' native confirmation inactive, and a click
    /// posted to an inactive dialog can be lost. False when the field is not there (yet).
    fn fill(&self, field: &str, text: &str) -> bool {
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 2 }
$root = $A::FromHandle($process.MainWindowHandle)
$named = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_FIELD)
foreach ($found in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
  $value = $null
  if ($found.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
    $value.SetValue($env:DELEGO_UI_TEXT)
    exit 0
  }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_FIELD", field)
            .env("DELEGO_UI_TEXT", text)
            .status()
            .expect("powershell runs")
            .success()
    }

    /// Selects the tab named `tab` in the main window (UI Automation's SelectionItem pattern).
    /// False when it is not there (yet).
    fn select_tab(&self, tab: &str) -> bool {
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 2 }
$root = $A::FromHandle($process.MainWindowHandle)
$named = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_TAB)
foreach ($found in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
  $item = $null
  if ($found.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$item)) {
    $item.Select()
    exit 0
  }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_TAB", tab)
            .status()
            .expect("powershell runs")
            .success()
    }

    /// In the open file dialog titled `title`, puts `path` in its file-name box and sends the
    /// command its Open button sends (`IDOK`), or its Cancel button's (`IDCANCEL`) when `path`
    /// is `None`. The dialog's controls offer no UI Automation patterns, so this uses the
    /// dialog's own Win32 messages; a posted command does not depend on which window is active.
    /// False when the dialog is not there (yet).
    fn choose_in_file_dialog(&self, title: &str, path: Option<&Path>) -> bool {
        const SCRIPT: &str = r#"
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Dlg {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
  public static IntPtr FileNameEdit(IntPtr dialog) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => {
      var cls = new StringBuilder(64);
      GetClassNameW(h, cls, 64);
      if (cls.ToString() == "Edit") {
        var parent = new StringBuilder(64);
        GetClassNameW(GetParent(h), parent, 64);
        if (parent.ToString() == "ComboBox") { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
$dialog = [Dlg]::FindWindowW('#32770', $env:DELEGO_UI_DIALOG)
if ($dialog -eq [IntPtr]::Zero) { exit 2 }
if (-not $env:DELEGO_UI_PATH) {
  [void][Dlg]::PostMessageW($dialog, 0x0111, [IntPtr]2, [IntPtr]::Zero)
  exit 0
}
$edit = [Dlg]::FileNameEdit($dialog)
if ($edit -eq [IntPtr]::Zero) { exit 2 }
[void][Dlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $env:DELEGO_UI_PATH)
[void][Dlg]::PostMessageW($dialog, 0x0111, [IntPtr]1, [IntPtr]::Zero)
exit 0
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_DIALOG", title)
            .env(
                "DELEGO_UI_PATH",
                path.map(|p| p.as_os_str().to_owned()).unwrap_or_default(),
            )
            .status()
            .expect("powershell runs")
            .success()
    }

    /// Waits until `act` succeeds, for up to 60 s.
    fn when_shown(&self, what: &str, act: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !act() {
            assert!(
                Instant::now() < deadline,
                "never shown: {what}; the main window showed:\n{}",
                self.text()
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Presses `button` in `window` as soon as it is there.
    fn press_when_shown(&self, window: &str, button: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.press(window, button) {
            assert!(
                Instant::now() < deadline,
                "no button {button:?} in a window {window:?}; the main window showed:\n{}",
                self.text()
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
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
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

/// The title of the native confirmation (`delego_client::shell::render_confirmation`).
const CONFIRMATION: &str = "Delego: approve an action";
/// The main window's title (`tauri.conf.json`).
const MAIN_WINDOW: &str = "Delego";

#[test]
fn q08_in_the_real_window_an_approval_completes_only_in_the_native_confirmation() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "q08");
    let _core = Core::start(&dir);
    let run = submit(&dir, &waiting_task());
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let window = Desktop::open(&desktop, &dir);
    window.wait_for(&as_core_has_it(&dir, &run, "WAITING (APPROVAL)", 1));
    window.wait_for(&["Approval needed: fake.write_idempotent to ops@example.test".to_string()]);

    // Approve in the WebView opens the native confirmation; cancelled there, nothing happens.
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.press_when_shown(CONFIRMATION, "Cancel");
    window.wait_for(&[
        "Not decided: the approval was not confirmed in the native window; nothing was decided"
            .to_string(),
    ]);
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    assert_eq!(
        lines[0]["body"]["approvals"].as_array().map(Vec::len),
        Some(1),
        "{lines:?}"
    );
    let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
    assert_eq!(lines[0]["body"]["status"], "WAITING", "{lines:?}");

    // Confirmed in the native window, the approval is recorded and the run goes on.
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.press_when_shown(CONFIRMATION, "Approve");
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    window.wait_for(&as_core_has_it(&dir, &run, "SUCCEEDED", 0));
}

/// A run whose agent asks the person a question before it answers (`delego.ask_user`, T3.6b).
fn asking_task() -> Value {
    json!({
        "goal": "How did revenue develop in Q3?",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "ask_user": true,
            "model_script": [
                {"tool_calls": [{"name": "delego.ask_user", "arguments": {"question": "Which quarter: calendar or fiscal?"}}]},
                {"text": "Thanks: the calendar quarter it is."}
            ]
        }
    })
}

/// T3.6b in the real window: the agent's question is shown in the Control room, the person
/// answers there, Core records the answer and the run goes on to its end.
#[test]
fn t36b_an_agents_question_is_answered_in_the_real_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "answer");
    let _core = Core::start(&dir);
    let run = submit(&dir, &asking_task());
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "USER_INPUT");
    let window = Desktop::open(&desktop, &dir);
    window.wait_for(&[
        "The agent asks you".to_string(),
        "Which quarter: calendar or fiscal?".to_string(),
    ]);

    let deadline = Instant::now() + Duration::from_secs(60);
    while !window.fill("Your answer to the agent", "The calendar quarter.") {
        assert!(
            Instant::now() < deadline,
            "no answer field:\n{}",
            window.text()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    window.press_when_shown(MAIN_WINDOW, "Answer the agent");
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    window.wait_for(&as_core_has_it(&dir, &run, "SUCCEEDED", 0));

    let (code, lines, _) = ctl(&dir, &["run", "watch", &run]);
    assert_eq!(code, Some(0));
    let answers: Vec<Value> = lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|event| event["kind"] == "run.input_provided")
        .collect();
    assert_eq!(answers.len(), 1, "one answer recorded");
    assert_eq!(answers[0]["payload"]["answer"], "The calendar quarter.");
}

/// T3.7 in the real window: a document is added from the file the person chose in the shell's
/// Windows file dialog, with the class they chose; closing the dialog without choosing adds
/// nothing. The WebView never names the path.
#[test]
fn t37_a_document_is_added_from_the_windows_file_dialog() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "document");
    let _core = Core::start(&dir);
    let file = dir.join("to-add").join("meeting-notes.md");
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
    std::fs::write(
        &file,
        "# Meeting notes\n\nThe supplier contract is renewed for one year.\n\nThe Q4 budget review moves to December.",
    )
    .expect("document");
    let window = Desktop::open(&desktop, &dir);
    window.press_when_shown(MAIN_WINDOW, "Library");
    window.when_shown("the Documents tab", || window.select_tab("Documents"));

    // Closed without choosing: nothing is added.
    window.press_when_shown(MAIN_WINDOW, "Add a document…");
    window.when_shown("the file dialog", || {
        window.choose_in_file_dialog("Delego: add a document", None)
    });
    window.wait_for(&["Not added: no file was chosen; nothing was added".to_string()]);
    let (_, lines, _) = ctl(&dir, &["document", "list"]);
    assert_eq!(lines[0]["body"]["documents"], json!([]), "{lines:?}");

    // Chosen: added with the class shown, and listed by its name only.
    window.press_when_shown(MAIN_WINDOW, "Add a document…");
    window.when_shown("the file dialog", || {
        window.choose_in_file_dialog("Delego: add a document", Some(&file))
    });
    window.wait_for(&[
        "Added meeting-notes.md as Internal (INTERNAL): version 1, 3 passages indexed.".to_string(),
    ]);
    let (_, lines, _) = ctl(&dir, &["document", "list"]);
    let documents = lines[0]["body"]["documents"]
        .as_array()
        .expect("documents")
        .clone();
    assert_eq!(documents.len(), 1, "{lines:?}");
    assert_eq!(documents[0]["name"], "meeting-notes.md");
    assert_eq!(documents[0]["data_class"], "INTERNAL");
}
