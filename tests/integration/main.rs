//! Gate Q12, UI recovery (M3 T3.3), with the real desktop window: the desktop is killed while a
//! run waits for an approval and opened again; the window shows the run as Core has it (status,
//! events, pending approval), never a terminal state Core did not record, and keeps following
//! it live.
//!
//! T3.9: W1 from the window only, on a fake provider of a qualified model.
//!
//! T4.1: keys typed by chance into the native confirmation as it opens decide nothing.
//!
//! T4.2: an account added and removed in Connections → Accounts.
//!
//! T4.6: W2 from a report's task page to the receipt, on the fake repository.
//!
//! M9 T9.9: a source added, synced and removed in Connections → Sources on the fake repository;
//! what the sync changed shown there and in Library → Documents, the changed table imported
//! again from Library → Knowledge, and a plan started over the sync's documents.
//!
//! M5 T5.17: a standing permission made with an approval in the native confirmation, listed in
//! Permissions with its use, and revoked there.
//!
//! M5 T5.8: a fact a scripted run proposed is kept, corrected and rejected in Library → Memory,
//! keeping and correcting completed only in the native confirmation; the next run is told it.
//!
//! M5 T5.12: a tool server added, its tool reviewed and approved in the native confirmation, a
//! changed tool blocked and shown in Needs you, and the server removed, on the fake MCP server;
//! and a permission for any question to that server made from a public search's approval card.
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

use common::{Core, TestToken, ctl, fresh_dir, instant, set_clock, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const FRONTEND_PORT: &str = "1420";

/// The window tests run one at a time (Silviu, 9 Nov 2026). A window that opens or closes takes
/// the foreground, and a click posted to a button of a native confirmation that is not the
/// active window can be lost (Microsoft documents this for BM_CLICK): with a third window test
/// beside them, Q8's Cancel was sometimes lost and its confirmation stayed open. Since T3.9 the
/// confirmation's buttons are pressed with TDM_CLICK_BUTTON, which does not depend on which
/// window is active ([`Desktop::press`]).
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

/// The native confirmation's approve button for the waiting task's write: it names the action,
/// from Core's record (`delego_client::shell::render_confirmation`, T4.1).
const CONFIRM_LABEL: &str = "Write to ops@example.test";
/// The approve button of a publication to the fake repository (T4.6).
const PUBLISH_LABEL: &str = "Publish to owner/repository";
/// Its safe button, the default.
const NOT_NOW: &str = "Not now";

/// The task dialog id of a native confirmation's button, as `delego_win::dialog` builds it:
/// "Not now" is `IDCANCEL` (2), the approve button the confirmation's own (`CONFIRM_BUTTON`,
/// 1000) whatever action it names. Checked against the real dialog (T3.9, T4.1). Only presses
/// in the confirmation use it; the page's buttons are invoked through UI Automation.
fn confirmation_button_id(button: &str) -> i32 {
    match button {
        NOT_NOW => 2,
        _ => 1000,
    }
}

/// Virtual-key codes of the keys the stray-typing test sends (`WinUser.h`).
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_SPACE: u16 = 0x20;
const VK_E: u16 = 0x45;
const VK_K: u16 = 0x4B;
const VK_O: u16 = 0x4F;
const VK_S: u16 = 0x53;
const VK_Y: u16 = 0x59;

/// The native confirmation of this desktop process, found by its title among the process's
/// top-level windows, and driven only through its own window: keys are posted to its window
/// that has the keyboard focus (or to the dialog), never typed into whatever window is in front,
/// so they can never reach another program (T4.1).
const CONFIRMATION_SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Confirmation {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [StructLayout(LayoutKind.Sequential)] public struct GUITHREADINFO {
    public int cbSize; public int flags; public IntPtr hwndActive; public IntPtr hwndFocus; public IntPtr hwndCapture;
    public IntPtr hwndMenuOwner; public IntPtr hwndMoveSize; public IntPtr hwndCaret; public RECT rcCaret; }
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint thread, ref GUITHREADINFO info);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint code, uint type);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  public static IntPtr Find(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner;
      GetWindowThreadProcessId(h, out owner);
      if (owner != pid) { return true; }
      var text = new StringBuilder(256);
      GetWindowTextW(h, text, 256);
      if (text.ToString() == title) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // The dialog's window with the keyboard focus (GA_ROOT is the dialog), else the dialog.
  public static IntPtr Focus(IntPtr dialog) {
    uint pid;
    uint thread = GetWindowThreadProcessId(dialog, out pid);
    var info = new GUITHREADINFO();
    info.cbSize = Marshal.SizeOf(info);
    if (GetGUIThreadInfo(thread, ref info) && info.hwndFocus != IntPtr.Zero && GetAncestor(info.hwndFocus, 2) == dialog) { return info.hwndFocus; }
    return dialog;
  }
  // WM_KEYDOWN then WM_KEYUP, as the keyboard sends them; false once the dialog is gone.
  public static bool Key(IntPtr dialog, uint vk) {
    if (!IsWindow(dialog)) { return false; }
    IntPtr target = Focus(dialog);
    long scan = MapVirtualKeyW(vk, 0);
    long down = 1 | (scan << 16);
    long up = down | (1L << 30) | (1L << 31);
    PostMessageW(target, 0x0100, (IntPtr)vk, (IntPtr)down);
    PostMessageW(target, 0x0101, (IntPtr)vk, (IntPtr)up);
    return true;
  }
}
'@
$dialog = [Confirmation]::Find([uint32]$env:DELEGO_UI_PID, $env:DELEGO_UI_WINDOW)
if ($dialog -eq [IntPtr]::Zero) { exit 2 }
switch ($env:DELEGO_UI_ACTION) {
  'open' { exit 0 }
  'keys' {
    foreach ($vk in $env:DELEGO_UI_KEYS.Split(',')) {
      if (-not [Confirmation]::Key($dialog, [uint32]$vk)) { exit 0 }
      Start-Sleep -Milliseconds 40
    }
    exit 0
  }
  'tick-and-press' {
    # TDM_CLICK_VERIFICATION (WM_USER + 113): tick the box; then at once TDM_CLICK_BUTTON
    # (WM_USER + 102) on the approve button, well within the second it stays disabled.
    [void][Confirmation]::PostMessageW($dialog, 0x0471, [IntPtr]1, [IntPtr]::Zero)
    [void][Confirmation]::PostMessageW($dialog, 0x0466, [IntPtr][int]$env:DELEGO_UI_TASK_BUTTON_ID, [IntPtr]::Zero)
    exit 0
  }
  'tick' {
    [void][Confirmation]::PostMessageW($dialog, 0x0471, [IntPtr]1, [IntPtr]::Zero)
    exit 0
  }
  'enabled' {
    $A = [System.Windows.Automation.AutomationElement]
    $named = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_BUTTON)
    $button = $A::FromHandle($dialog).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $named)
    if (-not $button) { exit 2 }
    if ($button.Current.IsEnabled) { exit 0 }
    exit 1
  }
}
exit 3
"#;

/// The desktop app on `dir`, and the file its error output goes to; killed when dropped.
struct Desktop(Child, PathBuf);

impl Desktop {
    /// Each window gets its own WebView2 profile (`WEBVIEW2_USER_DATA_FOLDER`, sources.md):
    /// windows that share one share a browser process, and killing one window (as these tests
    /// do, or a test running in parallel does) could blank the page of another.
    fn open(exe: &Path, dir: &Path) -> Desktop {
        static OPENED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = OPENED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // M7 T7.12: these windows notify quietly (the tray icon's count only), so the many
        // approvals and questions of the suite put nothing in the person's notification centre.
        // A test that sets its own settings first keeps them.
        let settings = dir.join("desktop-settings.json");
        if !settings.exists() {
            std::fs::create_dir_all(dir).expect("the data folder");
            std::fs::write(&settings, QUIET_SETTINGS).expect("the desktop's settings");
        }
        // Its error output (a panic's message among it) is kept for a failure's diagnosis.
        let errors = dir.join(format!("desktop-{n}.stderr"));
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
                .stderr(std::fs::File::create(&errors).expect("the desktop's error file"))
                .spawn()
                .expect("the desktop starts"),
            errors,
        )
    }

    /// What a failure needs to say besides the window's text: whether the desktop still runs
    /// and responds, which window .NET takes for its main one, every top-level window it has
    /// (class and whether it is visible), and the end of its error output.
    fn diagnosis(&self) -> String {
        const SCRIPT: &str = r#"
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class DelegoDiagnosis {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc each, IntPtr data);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  public static string Name(IntPtr window) { var name = new StringBuilder(64); GetClassName(window, name, 64); return name.ToString(); }
  public static List<string> Of(uint pid) {
    var found = new List<string>();
    EnumWindows((window, data) => {
      uint owner; GetWindowThreadProcessId(window, out owner);
      if (owner == pid) { found.Add(Name(window) + " visible=" + IsWindowVisible(window)); }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process) { "desktop: not running"; exit 0 }
"desktop: running, responding=$($process.Responding), main window: " + $(if ($process.MainWindowHandle -eq 0) { "none" } else { [DelegoDiagnosis]::Name($process.MainWindowHandle) })
foreach ($line in [DelegoDiagnosis]::Of([uint32]$env:DELEGO_UI_PID)) { "  window: $line" }
"#;
        let output = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_else(|error| format!("no diagnosis: {error}"));
        let errors = std::fs::read_to_string(&self.1).unwrap_or_default();
        let tail: Vec<&str> = errors.lines().rev().take(20).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        format!(
            "--- diagnosis ---\n{output}--- the desktop's error output, last lines ---\n{}",
            tail.join("\n")
        )
    }

    /// The window's text and the diagnosis, for a failure's message.
    fn shown(&self) -> String {
        format!("{}\n{}", self.text(), self.diagnosis())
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
                "the window never showed {expected:?}; it showed:\n{text}\n{}",
                self.diagnosis()
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Presses the button named `button` in this process's top-level window named `window`
    /// (the main window, or the native confirmation), through UI Automation. False when that
    /// window or button is not there (yet).
    fn press(&self, window: &str, button: &str) -> bool {
        // The WebView's buttons offer UI Automation's Invoke; the task dialog's (class
        // CCPushButton) do not. They are pressed with the task dialog's own message for a
        // button click, TDM_CLICK_BUTTON (WM_USER + 102, the button's id in wParam), posted to
        // the dialog: unlike BM_CLICK to the button, which Microsoft documents may fail when the
        // dialog is not active (it failed so once in check-all, 9 Nov 2026), it does not depend
        // on which window is active. The button windows have control id 0 (they sit in a
        // CtrlNotifySink, observed), so the id is the one the dialog was built with.
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace DelegoTest -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessageW(System.IntPtr hWnd, uint msg, System.IntPtr wParam, System.IntPtr lParam);
[DllImport("user32.dll")] public static extern System.IntPtr GetAncestor(System.IntPtr hWnd, uint flags);
'@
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
    # A page button that opens or closes a part of the page (aria-expanded) offers
    # ExpandCollapse instead of Invoke.
    $expand = $null
    if ($found.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$expand)) {
      if ($expand.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Collapsed) { $expand.Expand() } else { $expand.Collapse() }
      exit 0
    }
    $handle = [System.IntPtr]$found.Current.NativeWindowHandle
    if ($handle -eq [System.IntPtr]::Zero) { continue }
    # The dialog is the button's root window (GA_ROOT).
    $id = [int]$env:DELEGO_UI_TASK_BUTTON_ID
    $dialog = [DelegoTest.Native]::GetAncestor($handle, 2)
    if ($id -eq 0 -or $dialog -eq [System.IntPtr]::Zero) { exit 3 }
    [void][DelegoTest.Native]::PostMessageW($dialog, 0x0466, [System.IntPtr]$id, [System.IntPtr]::Zero)
    exit 0
  }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_WINDOW", window)
            .env("DELEGO_UI_BUTTON", button)
            .env(
                "DELEGO_UI_TASK_BUTTON_ID",
                confirmation_button_id(button).to_string(),
            )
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

    /// Selects the tab or the radio button named `tab` in the main window (UI Automation's
    /// SelectionItem pattern, which both offer). False when it is not there (yet).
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

    /// Chooses the option named `option` of the main window's list named `field` (a `<select>`;
    /// M8 T8.5). The WebView exposes a list's options only while it is expanded, so the list is
    /// expanded (ExpandCollapse pattern), the option is looked for only inside that list, as two
    /// lists may offer the same option, selected (SelectionItem pattern, which the page receives
    /// as a change) and the list collapsed again. It does not type: the keyboard focus is not
    /// needed. False when either is not there (yet).
    fn choose_option(&self, field: &str, option: &str) -> bool {
        self.choose_option_named(field, option, false)
    }

    /// The same, for the first option whose name starts with `start`: one that also says when
    /// something was (M9 T9.9).
    fn choose_option_starting(&self, field: &str, start: &str) -> bool {
        self.choose_option_named(field, start, true)
    }

    fn choose_option_named(&self, field: &str, option: &str, starting: bool) -> bool {
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 2 }
$root = $A::FromHandle($process.MainWindowHandle)
$named = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_FIELD)
$option = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_OPTION)
if ($env:DELEGO_UI_STARTING -eq "1") { $option = [System.Windows.Automation.Condition]::TrueCondition }
foreach ($list in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
  $expand = $null
  if (-not $list.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$expand)) { continue }
  $expand.Expand()
  $chosen = $false
  for ($i = 0; $i -lt 20 -and -not $chosen; $i++) {
    foreach ($found in @($list.FindAll([System.Windows.Automation.TreeScope]::Descendants, $option))) {
      if (-not $found.Current.Name.StartsWith($env:DELEGO_UI_OPTION, [StringComparison]::Ordinal)) { continue }
      $item = $null
      if ($found.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$item)) {
        $item.Select()
        $chosen = $true
        break
      }
    }
    if (-not $chosen) { Start-Sleep -Milliseconds 100 }
  }
  try {
    if ($expand.Current.ExpandCollapseState -ne [System.Windows.Automation.ExpandCollapseState]::Collapsed) { $expand.Collapse() }
  } catch {}
  if ($chosen) { exit 0 }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_FIELD", field)
            .env("DELEGO_UI_OPTION", option)
            .env("DELEGO_UI_STARTING", if starting { "1" } else { "0" })
            .status()
            .expect("powershell runs")
            .success()
    }

    /// In the open file dialog titled `title`, puts `path` in its file-name box and sends the
    /// command its Open button sends (`IDOK`), or its Cancel button's (`IDCANCEL`) when `path`
    /// is `None`. The dialog's controls offer no UI Automation patterns, so this uses the
    /// dialog's own Win32 messages; a posted command does not depend on which window is active.
    /// False when the dialog is not there (yet), or did not close after the command.
    ///
    /// The file name box is a visible `Edit` in a `ComboBox`: the dialog also holds a hidden one
    /// in its address bar (found by T5.6's save dialog). The dialog is looked for only among
    /// this desktop process's windows, and the command counts only once that dialog has closed
    /// (15 Nov 2026). A search by title alone, across
    /// every process, could find another test's dialog that was still closing, give it the
    /// path, and leave this one open: t39 failed so once in check-all.
    fn choose_in_file_dialog(&self, title: &str, path: Option<&Path>) -> bool {
        const SCRIPT: &str = r##"
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Dlg {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
  public static IntPtr FileNameEdit(IntPtr dialog) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => {
      var cls = new StringBuilder(64);
      GetClassNameW(h, cls, 64);
      if (cls.ToString() == "Edit" && IsWindowVisible(h)) {
        var parent = new StringBuilder(64);
        GetClassNameW(GetParent(h), parent, 64);
        if (parent.ToString() == "ComboBox") { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // The top-level dialog (class #32770) titled `title` of process `pid`, or zero.
  public static IntPtr OwnDialog(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner;
      GetWindowThreadProcessId(h, out owner);
      if (owner != pid) { return true; }
      var cls = new StringBuilder(64);
      GetClassNameW(h, cls, 64);
      var text = new StringBuilder(256);
      GetWindowTextW(h, text, 256);
      if (cls.ToString() == "#32770" && text.ToString() == title) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
$dialog = [Dlg]::OwnDialog([uint32]$env:DELEGO_UI_PID, $env:DELEGO_UI_DIALOG)
if ($dialog -eq [IntPtr]::Zero) { exit 2 }
if (-not $env:DELEGO_UI_PATH) {
  [void][Dlg]::PostMessageW($dialog, 0x0111, [IntPtr]2, [IntPtr]::Zero)
} else {
  $edit = [Dlg]::FileNameEdit($dialog)
  if ($edit -eq [IntPtr]::Zero) { exit 2 }
  [void][Dlg]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $env:DELEGO_UI_PATH)
  [void][Dlg]::PostMessageW($dialog, 0x0111, [IntPtr]1, [IntPtr]::Zero)
}
# Done only once this dialog has closed; otherwise the caller tries again.
$deadline = (Get-Date).AddSeconds(5)
while ([Dlg]::IsWindow($dialog)) {
  if ((Get-Date) -gt $deadline) { exit 4 }
  Start-Sleep -Milliseconds 100
}
exit 0
"##;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_DIALOG", title)
            .env(
                "DELEGO_UI_PATH",
                path.map(|p| p.as_os_str().to_owned()).unwrap_or_default(),
            )
            .status()
            .expect("powershell runs")
            .success()
    }

    /// In this process's save dialog titled `title` (M5 T5.6), puts `path` in its "File name:"
    /// box, reads it back, and only then sends its Save command (`IDOK`); true once the dialog
    /// has closed. The box is the visible `Edit` with control id 1001 (`edt1`): the dialog also
    /// holds a hidden `Edit` in its address bar (`ComboBoxEx32`), and a path put there once left
    /// the dialog to save under its suggested name in its own folder. A box that is not there or
    /// does not read back `path` saves nothing.
    fn save_in_file_dialog(&self, title: &str, path: &Path) -> bool {
        const SCRIPT: &str = r##"
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class SaveDlg {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, string l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, StringBuilder l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  static string ClassOf(IntPtr h) { var c = new StringBuilder(64); GetClassNameW(h, c, 64); return c.ToString(); }
  public static IntPtr OwnDialog(uint pid, string title) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner; GetWindowThreadProcessId(h, out owner);
      if (owner != pid) { return true; }
      var text = new StringBuilder(256); GetWindowTextW(h, text, 256);
      if (ClassOf(h) == "#32770" && text.ToString() == title) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static IntPtr FileNameBox(IntPtr dialog) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => {
      if (ClassOf(h) == "Edit" && GetDlgCtrlID(h) == 1001 && IsWindowVisible(h)) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static string TextOf(IntPtr h) {
    var text = new StringBuilder(2048);
    SendMessageW(h, 0x000D, (IntPtr)text.Capacity, text);
    return text.ToString();
  }
}
'@
$dialog = [SaveDlg]::OwnDialog([uint32]$env:DELEGO_UI_PID, $env:DELEGO_UI_DIALOG)
if ($dialog -eq [IntPtr]::Zero) { exit 2 }
$box = [SaveDlg]::FileNameBox($dialog)
if ($box -eq [IntPtr]::Zero) { exit 2 }
# EM_SETSEL over all the text, then EM_REPLACESEL: replaced as typing replaces it, so the box
# notifies the dialog (EN_CHANGE); WM_SETTEXT changes the text without telling the dialog, which
# then saves under its suggested name.
[void][SaveDlg]::SendMessageW($box, 0x00B1, [IntPtr]0, [IntPtr]::op_Explicit(-1))
[void][SaveDlg]::SendMessageW($box, 0x00C2, [IntPtr]1, $env:DELEGO_UI_PATH)
if ([SaveDlg]::TextOf($box) -ne $env:DELEGO_UI_PATH) { exit 3 }
[void][SaveDlg]::PostMessageW($dialog, 0x0111, [IntPtr]1, [IntPtr]::Zero)
$deadline = (Get-Date).AddSeconds(5)
while ([SaveDlg]::IsWindow($dialog)) {
  if ((Get-Date) -gt $deadline) { exit 4 }
  Start-Sleep -Milliseconds 100
}
exit 0
"##;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_DIALOG", title)
            .env("DELEGO_UI_PATH", path.as_os_str())
            .status()
            .expect("powershell runs")
            .success()
    }

    /// Runs `action` of [`CONFIRMATION_SCRIPT`] on this process's native confirmation; its exit
    /// code (2: no confirmation open).
    fn confirmation(&self, action: &str, keys: &[u16]) -> i32 {
        self.confirmation_of(action, keys, CONFIRM_LABEL)
    }

    /// The same, for a confirmation whose approve button is `label`.
    fn confirmation_of(&self, action: &str, keys: &[u16], label: &str) -> i32 {
        self.confirmation_in(CONFIRMATION, action, keys, label)
    }

    /// The same, in the native confirmation titled `title`.
    fn confirmation_in(&self, title: &str, action: &str, keys: &[u16], label: &str) -> i32 {
        let keys: Vec<String> = keys.iter().map(u16::to_string).collect();
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                CONFIRMATION_SCRIPT,
            ])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_WINDOW", title)
            .env("DELEGO_UI_ACTION", action)
            .env("DELEGO_UI_KEYS", keys.join(","))
            .env("DELEGO_UI_BUTTON", label)
            .env(
                "DELEGO_UI_TASK_BUTTON_ID",
                confirmation_button_id(label).to_string(),
            )
            .status()
            .expect("powershell runs")
            .code()
            .unwrap_or(-1)
    }

    /// Whether the native confirmation is open.
    fn confirmation_open(&self) -> bool {
        self.confirmation("open", &[]) == 0
    }

    /// Approves in the native confirmation as a person does: ticks its box, waits until its
    /// approve button is enabled (a second later, `delego_win::dialog`) and presses it.
    fn approve_in_confirmation(&self) {
        self.approve_in_confirmation_of(CONFIRM_LABEL);
    }

    /// The same, for a confirmation whose approve button is `label`.
    fn approve_in_confirmation_of(&self, label: &str) {
        self.confirm_in(CONFIRMATION, label);
    }

    /// Confirms a change that widens where data may go (M5 T5.16), as a person does.
    fn confirm_change(&self, label: &str) {
        self.confirm_in(CHANGE_CONFIRMATION, label);
    }

    /// Ticks the box of the native confirmation titled `title`, waits until its button `label`
    /// is enabled and presses it.
    fn confirm_in(&self, title: &str, label: &str) {
        self.when_shown("the native confirmation", || {
            self.confirmation_in(title, "tick", &[], label) == 0
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.confirmation_in(title, "enabled", &[], label) != 0 {
            assert!(
                Instant::now() < deadline,
                "the approve button {label:?} was never enabled after the box was ticked"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        self.press_when_shown(title, label);
    }

    /// Turns the main window's check box named `name` on or off (UI Automation's Toggle
    /// pattern). False when it is not there (yet).
    fn toggle(&self, name: &str) -> bool {
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 2 }
$root = $A::FromHandle($process.MainWindowHandle)
$named = New-Object System.Windows.Automation.PropertyCondition($A::NameProperty, $env:DELEGO_UI_BOX)
foreach ($found in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
  $toggle = $null
  if ($found.Current.IsEnabled -and $found.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
    $toggle.Toggle()
    exit 0
  }
}
exit 2
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .env("DELEGO_UI_BOX", name)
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
                self.shown()
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Opens a place from the rail: presses its button, and presses it again when the place has
    /// not opened within 5 s, for up to 60 s. A press made while the window is still starting
    /// can be lost (it was once in check-all, 5 Dec 2026: t37 stayed on the Control room).
    /// `opened` is the first step in the place (a tab selected, a button only it has pressed),
    /// and it must succeed: nothing the test checks is weaker.
    fn open_place(&self, button: &str, what: &str, opened: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            self.press_when_shown(MAIN_WINDOW, button);
            let again = Instant::now() + Duration::from_secs(5);
            while Instant::now() < again {
                if opened() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            assert!(
                Instant::now() < deadline,
                "never shown: {what}; the main window showed:\n{}",
                self.shown()
            );
        }
    }

    /// Presses `button` in `window` as soon as it is there.
    fn press_when_shown(&self, window: &str, button: &str) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.press(window, button) {
            assert!(
                Instant::now() < deadline,
                "no button {button:?} in a window {window:?}; the main window showed:\n{}",
                self.shown()
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Closes the main window as its title bar's close button does (UI Automation's
    /// WindowPattern.Close): true when the window was there to close.
    fn close_main(&self) -> bool {
        const SCRIPT: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$process = Get-Process -Id $env:DELEGO_UI_PID -ErrorAction SilentlyContinue
if (-not $process -or $process.MainWindowHandle -eq 0) { exit 1 }
$root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
$root.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
exit 0
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Whether the desktop's window ("Tauri Window") is visible. Not the process's main window
    /// handle: once the window is hidden, .NET names another of its windows, a message window.
    fn shows_a_window(&self) -> bool {
        const SCRIPT: &str = r#"
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class DelegoWindows {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc each, IntPtr data);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  public static bool Shown(uint pid) {
    bool shown = false;
    EnumWindows((window, data) => {
      uint owner; GetWindowThreadProcessId(window, out owner);
      var name = new StringBuilder(64); GetClassName(window, name, 64);
      if (owner == pid && name.ToString() == "Tauri Window" && IsWindowVisible(window)) { shown = true; }
      return true;
    }, IntPtr.Zero);
    return shown;
  }
}
'@
if ([DelegoWindows]::Shown([uint32]$env:DELEGO_UI_PID)) { exit 0 }
exit 1
"#;
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("DELEGO_UI_PID", self.0.id().to_string())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Whether the desktop's process still runs.
    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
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

/// The desktop's settings in these tests (M7 T7.12): notifications quietly, closing to the tray.
const QUIET_SETTINGS: &str =
    r#"{"format":"delego-desktop-settings/1","notifications":"QUIETLY","close_to_tray":true}"#;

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
/// The title of the native confirmation of a change that widens where data may go (T5.16).
const CHANGE_CONFIRMATION: &str = "Delego: confirm a change";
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

    // Approve in the WebView opens the native confirmation; "Not now" there, nothing happens.
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.press_when_shown(CONFIRMATION, NOT_NOW);
    window.wait_for(&[NOT_DECIDED.to_string()]);
    assert_eq!(pending_approvals(&dir), 1);
    let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
    assert_eq!(lines[0]["body"]["status"], "WAITING", "{lines:?}");

    // Confirmed in the native window, the approval is recorded and the run goes on.
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.approve_in_confirmation();
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    window.wait_for(&as_core_has_it(&dir, &run, "SUCCEEDED", 0));
}

/// M9 T9.10, found in W6's live run: what the person decides in the window alone, with no native
/// confirmation (a denial, a plan stopped), is recorded as the window's. The record never claims
/// a native confirmation that did not happen; an approval's still does, as it must happen.
#[test]
fn t910_a_denial_and_a_stop_in_the_window_are_never_recorded_as_natively_confirmed() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "recorded-as");
    let _core = Core::start(&dir);
    // A plan whose step does not write the output it owns: it waits for the person.
    let plan_file = dir.join("plan.json");
    std::fs::write(
        &plan_file,
        json!({
            "name": "Read it",
            "steps": [{
                "key": "read", "agent_id": "delego/investigator",
                "goal": "Write what the document says.",
                "outputs": ["reports/read.json"],
                "config": {"data_class": "INTERNAL",
                           "budgets": {"model_calls": 2, "tool_calls": 2, "total_tokens": 100000,
                                       "max_output_tokens": 2000, "model_attempts": 1},
                           "model_script": [{"text": "Nothing written."}]}
            }],
            "limits": {"model_calls": 20, "total_tokens": 900000, "rework_rounds": 0,
                       "deadline_ms": 3600000}
        })
        .to_string(),
    )
    .expect("plan");
    let plan =
        answered(&dir, &["plan", "add", plan_file.to_str().expect("path")])["plan"]["plan_id"]
            .as_str()
            .expect("plan")
            .to_string();
    answered(&dir, &["plan", "run", &plan, "1"]);
    until_ctl(&dir, &["plan", "show", &plan], |body| {
        (body["runs"][0]["status"] == "WAITING").then_some(())
    });

    let window = Desktop::open(&desktop, &dir);
    window.open_place("Workflows", "the plan's Stop", || {
        window.press(MAIN_WINDOW, "Stop this run of Read it")
    });
    window.wait_for(&["Stopped: Read it; its steps' runs are cancelled.".to_string()]);
    assert_eq!(
        recorded(
            &dir,
            "SELECT json_extract(CAST(p.body AS TEXT), '$.by')
             FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.kind = 'plan.stopped'"
        ),
        ["desktop"]
    );

    // Two tasks ask for the same action: one is denied in the window, the other approved.
    for (press, natively, approver) in [
        ("Deny", false, "DENIED by desktop"),
        ("Approve", true, "APPROVED by desktop (native confirmation)"),
    ] {
        let run = submit(&dir, &waiting_task());
        wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
        window.open_place("Control room", press, || window.press(MAIN_WINDOW, press));
        if natively {
            window.approve_in_confirmation();
        }
        wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
        let last = recorded(
            &dir,
            "SELECT decision || ' by ' || approver FROM approvals ORDER BY decided_at",
        );
        assert_eq!(last.last().map(String::as_str), Some(approver), "{last:?}");
    }
}

/// What the main window says when the native confirmation closed without approving.
const NOT_DECIDED: &str =
    "Not decided: the approval was not confirmed in the native window; nothing was decided";

/// How many approvals Core has pending.
fn pending_approvals(dir: &Path) -> usize {
    let (_, lines, stderr) = ctl(dir, &["approval", "list"]);
    lines[0]["body"]["approvals"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_else(|| panic!("approvals: {lines:?} {stderr}"))
}

/// Stray key sequences, each sent to the native confirmation as soon as it opens, faster than a
/// second (`ideas.md` I-9). The first approved the dialog of M3; the others tick its box by
/// chance and type on, Tab, Enter and Space among them.
const STRAY: [(&str, &[u16]); 3] = [
    ("Tab Enter", &[VK_TAB, VK_RETURN]),
    (
        "Tab Space Tab Enter",
        &[VK_TAB, VK_SPACE, VK_TAB, VK_RETURN],
    ),
    (
        "Tab Space y e s Tab Space Tab o k Enter",
        &[
            VK_TAB, VK_SPACE, VK_Y, VK_E, VK_S, VK_TAB, VK_SPACE, VK_TAB, VK_O, VK_K, VK_RETURN,
        ],
    ),
];

/// T4.1 in the real window: stray typing right after the native confirmation opens decides
/// nothing, nor does a press of the approve button within the second after its box is ticked;
/// a person who ticks the box and presses the button once it is enabled approves.
#[test]
fn t41_stray_typing_cannot_approve_the_native_confirmation() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "stray");
    let _core = Core::start(&dir);
    let run = submit(&dir, &waiting_task());
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    let window = Desktop::open(&desktop, &dir);
    window.wait_for(&["Approval needed: fake.write_idempotent to ops@example.test".to_string()]);

    for (name, keys) in STRAY {
        window.press_when_shown(MAIN_WINDOW, "Approve");
        window.when_shown("the native confirmation", || {
            window.confirmation("keys", keys) == 0
        });
        // Whatever the keys did, the approval is still pending; once the confirmation has
        // closed (by them, or by "Not now"), the main window says nothing was decided.
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert_eq!(
                pending_approvals(&dir),
                1,
                "the stray keys {name} decided the approval"
            );
            let open = window.confirmation_open();
            if !open && window.text().lines().any(|line| line.trim() == NOT_DECIDED) {
                break;
            }
            if open {
                window.press(CONFIRMATION, NOT_NOW);
            }
            assert!(
                Instant::now() < deadline,
                "after {name}, the window never said it was not decided:\n{}",
                window.text()
            );
            std::thread::sleep(Duration::from_millis(300));
        }
        let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
        assert_eq!(lines[0]["body"]["status"], "WAITING", "{name}: {lines:?}");
    }

    // Pressed at once after the box is ticked, the approve button does nothing: the
    // confirmation stays open and nothing is decided.
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.when_shown("the native confirmation", || {
        window.confirmation("tick-and-press", &[]) == 0
    });
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        window.confirmation_open(),
        "an early press closed the confirmation"
    );
    assert_eq!(pending_approvals(&dir), 1, "an early press decided it");

    // Once enabled, the person's press approves, and the run goes on.
    window.approve_in_confirmation();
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
    window.open_place("Library", "the Documents tab", || {
        window.select_tab("Documents")
    });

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

/// A fake provider kept running on its own thread for the rest of the test process (as in
/// `apps/engine/tests/w1.rs`).
fn fake_provider(replies: Vec<FakeReply>) -> Arc<FakeProvider> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let provider = Arc::new(
            runtime
                .block_on(FakeProvider::start(replies))
                .expect("start"),
        );
        sender.send(provider).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("provider")
}

/// A model that answers every qualification call as written (as in `w1.rs`).
fn qualification(family: &str) -> Vec<FakeReply> {
    Plan::full()
        .calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = match &call.ideal {
                IdealReply::Text(text) => Script::Text(text.clone()),
                IdealReply::ToolCall { name, arguments } => Script::ToolCall {
                    call_id: format!("call_q_{n}"),
                    wire_name: ToolNames::new([name.as_str()])
                        .expect("names")
                        .to_wire(name),
                    arguments: arguments.clone(),
                },
            };
            render(family, &answer, call.stream).expect("rendered")
        })
        .collect()
}

/// The W1 turns of a model following the evidence-report skill: it searches the documents,
/// reads the inbox file the objective names, writes the report and answers.
fn w1_turns(family: &str, source: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "workspace.search",
        "source.read",
        "inbox.read",
        "artifact.write",
    ])
    .expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12% in the third quarter; the analyst note adds that churn rose.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": ["The document does not split revenue by region."]
    });
    [
        call(
            "call_1",
            "workspace.search",
            json!({"query": "revenue third quarter"}),
        ),
        call("call_2", "inbox.read", json!({"name": "analyst-note.md"})),
        call(
            "call_3",
            "artifact.write",
            json!({"path": "reports/q3.json", "media_type": "application/json",
                   "content": report.to_string()}),
        ),
        Script::Text("The report is at reports/q3.json.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// `ctl` must answer; its body.
fn answered(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// Waits until `ctl` shows what `found` looks for, for up to 60 s.
fn until_ctl<T>(dir: &Path, args: &[&str], found: impl Fn(&Value) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let body = answered(dir, args);
        if let Some(value) = found(&body) {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "{args:?} never showed it: {body}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// T3.9 in the real window: W1 from the UI only. The document is added from the Library's
/// Windows dialog, the inbox file from Assign work's, and named in the objective there; the
/// agent (its skill) and the qualified model are chosen there, the brief prepared and the task
/// started; the window follows the run to its end, shows the report, opens a cited passage and
/// shows the check by code, which `ctl run check` confirms. Only the model is set up through
/// `ctl` (adding and qualifying one from the window is T3.7's).
#[test]
fn t39_w1_runs_from_the_window_and_passes_its_check() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "w1");
    let _core = Core::start(&dir);
    let files = dir.join("to-add");
    std::fs::create_dir_all(&files).expect("folder");
    let q3 = files.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("document");
    let note = files.join("analyst-note.md");
    std::fs::write(&note, "# Analyst note\n\nChurn rose to 4% in Q3.").expect("note");
    let window = Desktop::open(&desktop, &dir);

    // The document, from the Library's Windows dialog.
    window.open_place("Library", "the Documents tab", || {
        window.select_tab("Documents")
    });
    window.press_when_shown(MAIN_WINDOW, "Add a document…");
    window.when_shown("the file dialog", || {
        window.choose_in_file_dialog("Delego: add a document", Some(&q3))
    });
    let source = until_ctl(&dir, &["document", "list"], |body| {
        body["documents"][0]["source_id"]
            .as_str()
            .map(str::to_string)
    });

    // A qualified model (set up through ctl).
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(w1_turns(family, &source));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    let qualified = answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
    assert_eq!(
        qualified["report"]["capabilities"]["tool_calling"]["level"],
        "NATIVE"
    );

    // Assign work: the objective; the inbox file from the shell's dialog, named in the
    // objective; the brief; Start.
    window.press_when_shown(MAIN_WINDOW, "Assign work Ctrl N");
    window.when_shown("the objective", || {
        window.fill(
            "Objective",
            "How did revenue develop in Q3? Write an evidence report.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Add to the inbox…");
    window.when_shown("the inbox dialog", || {
        window.choose_in_file_dialog("Delego: add a file to the inbox", Some(&note))
    });
    window.press_when_shown(MAIN_WINDOW, "Name analyst-note.md in the objective");
    window.press_when_shown(MAIN_WINDOW, "Prepare the brief");
    window.press_when_shown(MAIN_WINDOW, "Start");
    let run = until_ctl(&dir, &["run", "list"], |body| {
        body["runs"][0]["run_id"].as_str().map(str::to_string)
    });
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // The window follows it to its end and shows the report and the check by code.
    window.wait_for(&[format!("Run {run}"), "Status: SUCCEEDED".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Check the run by code");
    window.wait_for(&["Check passed: the report and its citations hold.".to_string()]);
    let checked = answered(&dir, &["run", "check", &run]);
    assert_eq!(checked["passed"], true, "{checked}");
    window.press_when_shown(MAIN_WINDOW, "Open the cited passage 1 of finding 1");
    window.wait_for(&["From q3.md (version 1), passage 1:".to_string()]);

    // What the run was given came from the window: the skill, the model, the objective that
    // names the inbox file; and it read that file.
    let shown = answered(&dir, &["run", "show", &run]);
    assert_eq!(
        shown["goal"],
        "How did revenue develop in Q3? Write an evidence report. Read the inbox file analyst-note.md."
    );
    assert_eq!(shown["pinned"]["skill"]["id"], "delego/evidence-report");
    // M5 T5.3: the window names the agent Core defines, and Core pins its version.
    assert_eq!(shown["pinned"]["agent"]["id"], "delego/investigator");
    assert_eq!(shown["pinned"]["agent"]["version"], 1);
    assert_eq!(shown["pinned"]["model"]["provider"], "fake");
    // External audit F2: the window sent choices only; the tools and the highest class are the
    // agent's, from Core.
    assert_eq!(
        shown["pinned"]["tools"],
        json!([
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ])
    );
    assert_eq!(shown["pinned"]["max_class"], "R2");

    // A follow-up from the conversation names the same agent and nothing else that carries
    // authority, so Core takes it from the desktop: its brief is shown, linked to this run.
    // It is not started (the fake provider has no more answers).
    window.when_shown("the follow-up message", || {
        window.fill(
            "Message to Investigator",
            "And how did costs develop in Q3?",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Prepare the brief");
    window.wait_for(&[
        "Follows up".to_string(),
        "And how did costs develop in Q3?".to_string(),
    ]);
    let documents = answered(&dir, &["document", "list"]);
    assert!(
        documents["documents"]
            .as_array()
            .expect("documents")
            .iter()
            .any(|document| document["name"] == "analyst-note.md"
                && document["from_inbox"] == true),
        "{documents}"
    );
}

/// W3's turns of a model following the table skill (M5 T5.6): search, read both offers, write
/// the table, answer.
fn w3_turns(family: &str, acme: &str, borel: &str) -> Vec<FakeReply> {
    let names =
        ToolNames::new(["workspace.search", "source.read", "artifact.write"]).expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    let cell = |column: &str, value: &str, source: &str, passage: u64| json!({"column": column, "value": value, "source_id": source, "passage": passage});
    let table = json!({
        "title": "Steel bracket offers",
        "question": "Compare the offers for steel brackets.",
        "columns": [
            {"name": "supplier", "type": "text", "description": "Who makes the offer."},
            {"name": "unit_price", "type": "number", "description": "Price of one bracket, in euro."},
            {"name": "valid_until", "type": "date", "description": "Last day the offer is valid."}
        ],
        "rows": [
            [cell("supplier", "Acme Parts", acme, 0), cell("unit_price", "12.50", acme, 1), cell("valid_until", "2026-12-31", acme, 2)],
            [cell("supplier", "Borel Industrial", borel, 0), cell("unit_price", "11.80", borel, 1)]
        ],
        "gaps": ["Borel Industrial does not say how long its offer is valid."]
    });
    [
        call(
            "call_1",
            "workspace.search",
            json!({"query": "steel brackets offer"}),
        ),
        call(
            "call_2",
            "source.read",
            json!({"source_id": acme, "start": 0}),
        ),
        call(
            "call_3",
            "source.read",
            json!({"source_id": borel, "start": 0}),
        ),
        call(
            "call_4",
            "artifact.write",
            json!({"path": "tables/steel-brackets.json", "media_type": "application/json",
                   "content": table.to_string()}),
        ),
        Script::Text("The table is at tables/steel-brackets.json.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// M5 T5.6 in the real window: W3 from the window. Work is assigned to Collator from its card,
/// the brief prepared and the task started; the window follows the run to its end, shows the
/// table with a citation per cell, opens a cell's passage and shows the check by code, which
/// `ctl run check` confirms. A CSV copy is saved through the shell's Windows save dialog: the
/// shell writes it, a formula-looking value stays text, and a missing cell is blank. The
/// documents and the model are set up through `ctl` (adding them from the window is T3.7's).
#[test]
fn t53_w3_runs_from_the_window_and_its_table_is_saved_as_csv() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "w3");
    let _core = Core::start(&dir);
    let add = |name: &str, text: &str| {
        let file = dir.join(name);
        std::fs::write(&file, text).expect("document");
        answered(&dir, &["document", "add", file.to_str().expect("path")])["source_id"]
            .as_str()
            .expect("id")
            .to_string()
    };
    let acme = add(
        "offer-acme.md",
        "# Offer from Acme Parts\n\nSteel brackets at 12.50 euro per unit.\n\nValid until 31 December 2026.",
    );
    let borel = add(
        "offer-borel.md",
        "# Borel Industrial, quotation\n\nSteel brackets: 11.80 euro per unit.",
    );
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(w3_turns(family, &acme, &borel));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
    let window = Desktop::open(&desktop, &dir);

    // Assign work to Collator from its card: the objective, the brief, Start.
    window.press_when_shown(MAIN_WINDOW, "Agents");
    window.press_when_shown(MAIN_WINDOW, "Assign work to Collator");
    window.when_shown("the objective", || {
        window.fill(
            "Objective",
            "Compare the offers for steel brackets: supplier, unit price and how long each is valid. Build a table.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Prepare the brief");
    window.press_when_shown(MAIN_WINDOW, "Start");
    let run = until_ctl(&dir, &["run", "list"], |body| {
        body["runs"][0]["run_id"].as_str().map(str::to_string)
    });
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let shown = answered(&dir, &["run", "show", &run]);
    assert_eq!(shown["pinned"]["agent"]["id"], "delego/collator");
    assert_eq!(shown["pinned"]["skill"]["id"], "delego/extract-table");

    // The window shows the table, opens a cell's passage and shows the check by code.
    window.wait_for(&[
        format!("Run {run}"),
        "Status: SUCCEEDED".to_string(),
        "Steel bracket offers".to_string(),
        "Open the passage of supplier in row 2".to_string(),
        "Borel Industrial does not say how long its offer is valid.".to_string(),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Open the passage of unit_price in row 1");
    window.wait_for(&["From offer-acme.md (version 1), passage 1:".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Check the run by code");
    window.wait_for(&["Check passed: the table and its citations hold.".to_string()]);
    let checked = answered(&dir, &["run", "check", &run]);
    assert_eq!(checked["passed"], true, "{checked}");

    // A CSV copy, where the person chose in the Windows save dialog; the shell writes it.
    let copy = dir.join(format!("t53-{}.csv", std::process::id()));
    window.press_when_shown(MAIN_WINDOW, "Save a CSV copy…");
    window.when_shown("the save dialog", || {
        window.save_in_file_dialog("Delego: save a copy of the table as CSV", &copy)
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while !copy.exists() {
        assert!(
            Instant::now() < deadline,
            "the copy was never written; the window showed:
{}",
            window.text()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the copy"),
        "\u{feff}supplier,unit_price,valid_until\r\nAcme Parts,12.50,2026-12-31\r\nBorel Industrial,11.80,\r\n"
    );
}

/// T4.2 in the real window: an account is added from Connections → Accounts and removed there,
/// as Core records it. Its token is never typed here (the Windows prompt of "Enter the token…"
/// cannot be driven by another program, `security.md` §7), and the account's name is unique to
/// this test process, so no token a person stored is touched.
#[test]
fn t42_an_account_is_added_and_removed_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "accounts");
    let _core = Core::start(&dir);
    let name = format!("t42-ui-{}", std::process::id());
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Connections", "the Accounts tab", || {
        window.select_tab("Accounts")
    });
    window.wait_for(&["No account yet.".to_string()]);

    window.press_when_shown(MAIN_WINDOW, "Add an account");
    window.when_shown("the account's name", || {
        window.fill("Name (an id you choose)", &name)
    });
    window.when_shown("the account's destination", || {
        window.fill("Repository (owner/name)", "owner/repository")
    });
    window.press_when_shown(MAIN_WINDOW, "Add the account");
    // M5 T5.16: an account widens where data may go, so the native confirmation completes it.
    window.confirm_change(&format!("Add {name}"));
    let id = until_ctl(&dir, &["account", "list"], |body| {
        body["accounts"][0]["account_id"]
            .as_str()
            .map(str::to_string)
    });
    let listed = answered(&dir, &["account", "list"]);
    assert_eq!(listed["accounts"][0]["name"], name.as_str());
    assert_eq!(listed["accounts"][0]["destination"], "owner/repository");
    window.wait_for(&[
        format!("Added {name}. Next: \"Enter the token…\" on its card."),
        format!("delego/account/{name}, in Windows Credential Manager (never shown)"),
        "Enter the token…".to_string(),
    ]);

    window.press_when_shown(MAIN_WINDOW, "Remove…");
    window.press_when_shown(MAIN_WINDOW, "Remove the account");
    window.wait_for(&[format!(
        "Removed {name}: Delego no longer uses it, and no token of it was stored on this computer. At the service the token stays valid until it expires or you revoke it there."
    )]);
    assert_eq!(answered(&dir, &["account", "list"])["accounts"], json!([]));
    let (code, _, _) = ctl(&dir, &["account", "show", &id]);
    assert_eq!(code, Some(1), "the removed account is no longer found");
}

/// M5 T5.16 (ADR-012 amendment) in the real window: a new provider and a data class allowed
/// online are completed only in the native confirmation. "Not now" changes nothing, and
/// narrowing needs no confirmation. Since T5.20 the provider is then removed from its card.
#[test]
fn t52_a_provider_and_a_wider_data_rule_are_completed_only_in_the_native_confirmation() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "widening");
    let _core = Core::start(&dir);
    let window = Desktop::open(&desktop, &dir);
    // A provider: "Not now" adds nothing; confirming adds it.
    window.open_place("Connections", "Add a provider", || {
        window.press(MAIN_WINDOW, "Add a provider")
    });
    for (field, value) in [
        ("Name (an id you choose)", "t52-remote"),
        ("Address (base URL)", "https://models.example.test/v1"),
        (
            "Key's name in Credential Manager",
            "delego/provider/t52-remote",
        ),
    ] {
        window.when_shown(field, || window.fill(field, value));
    }
    window.press_when_shown(MAIN_WINDOW, "Add the provider");
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not added: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(
        answered(&dir, &["provider", "list"])["providers"],
        json!([]),
        "nothing was added"
    );
    window.press_when_shown(MAIN_WINDOW, "Add the provider");
    window.confirm_change("Add t52-remote");
    until_ctl(&dir, &["provider", "list"], |body| {
        (body["providers"][0]["provider_id"] == "t52-remote").then_some(())
    });

    // Confidential data allowed online: confirmed in the native window.
    let online = "CONFIDENTIAL data may go online (REMOTE)";
    let confidential =
        |dir: &Path| answered(dir, &["data-policy", "show"])["policy"]["CONFIDENTIAL"].clone();
    assert_eq!(confidential(&dir), json!(["LOCAL"]), "the default");
    window.when_shown("the data rule", || window.toggle(online));
    window.confirm_change("Allow CONFIDENTIAL to REMOTE");
    until_ctl(&dir, &["data-policy", "show"], |body| {
        (body["policy"]["CONFIDENTIAL"] == json!(["LOCAL", "REMOTE"])).then_some(())
    });

    // Narrowing it back needs no confirmation.
    window.when_shown("the data rule", || window.toggle(online));
    until_ctl(&dir, &["data-policy", "show"], |body| {
        (body["policy"]["CONFIDENTIAL"] == json!(["LOCAL"])).then_some(())
    });
    assert_ne!(
        window.confirmation_in(CHANGE_CONFIRMATION, "open", &[], NOT_NOW),
        0,
        "no confirmation is open"
    );

    // M5 T5.20: removed from its card, for good, with no confirmation (it narrows).
    window.press_when_shown(MAIN_WINDOW, "Remove…");
    window.press_when_shown(MAIN_WINDOW, "Remove the provider");
    window.wait_for(&[
        "Removed t52-remote: Delego can no longer use it, and its name cannot be used again."
            .to_string(),
    ]);
    assert_eq!(
        answered(&dir, &["provider", "list"])["providers"],
        json!([])
    );
    let (code, _, _) = ctl(&dir, &["provider", "show", "t52-remote"]);
    assert_eq!(code, Some(1), "not found for use");
}

/// A task that sends the Q3 report to ops on `account` (M5 T5.17).
fn sending_task(account: &str) -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": ["You are a careful assistant."],
            "tools": ["fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "connections": {"fake.write_idempotent": {"connection_id": account}},
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Sent."}
            ]
        }
    })
}

/// The approval card's choice of a standing permission (`Approvals.tsx`, M5 T5.17).
const GRANT_CHOICE: &str = "Also allow the same action without asking";

/// M5 T5.17 in the real window: approving with "for 30 days" makes a standing permission, which
/// the native confirmation names on its button; Permissions lists it with its use; revoked there,
/// it is withdrawn and the same action asks again (Silviu, 15 Nov 2026).
#[test]
fn t54_a_standing_permission_is_made_with_an_approval_and_revoked_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "grants");
    let _core = Core::start(&dir);
    let connector = answered(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let added = answered(
        &dir,
        &[
            "account",
            "add",
            &format!("t54-ui-{}", std::process::id()),
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let account = added["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let name = added["account"]["name"].as_str().expect("name").to_string();
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("name")
        .to_string();
    let _token = TestToken::store(&credential, "a-fake-token-for-a-test");
    let first = submit(&dir, &sending_task(&account));
    wait_for_run(&dir, &first, |body| body["status"] == "WAITING");

    let window = Desktop::open(&desktop, &dir);
    // The place in the rail names what waits there.
    window.press_when_shown(MAIN_WINDOW, "Permissions 1 waiting for your answer");
    window.wait_for(&[
        "Approval needed: fake.write_idempotent to ops@example.test".to_string(),
        "No standing permission.".to_string(),
    ]);
    // Chosen on the approval's card: a radio button of the card's group.
    window.wait_for(&[GRANT_CHOICE.to_string()]);
    window.when_shown("the standing permission's choice", || {
        window.select_tab("for 30 days")
    });
    window.press_when_shown(MAIN_WINDOW, "Approve");
    // The native confirmation names the permission on the button that approves.
    window.approve_in_confirmation_of("Write to ops@example.test, allow 30 days");
    wait_for_run(&dir, &first, |body| body["status"] == "SUCCEEDED");
    let grant = until_ctl(&dir, &["grant", "list"], |body| {
        body["grants"][0]["grant_id"].as_str().map(str::to_string)
    });
    // The card is gone with its approval; the permission is listed, fixing what it approved.
    window.wait_for(&[
        "Nothing waits for your approval.".to_string(),
        "fake.write_idempotent (write) to ops@example.test".to_string(),
        name.clone(),
        "body = Q3 report; to = ops@example.test".to_string(),
        "up to INTERNAL".to_string(),
        "not yet".to_string(),
    ]);

    // The same action runs without asking; the page shows the use when it is read again.
    let second = submit(&dir, &sending_task(&account));
    wait_for_run(&dir, &second, |body| body["status"] == "SUCCEEDED");
    window.press_when_shown(MAIN_WINDOW, "Activity");
    window.press_when_shown(MAIN_WINDOW, "Permissions");
    window.wait_for(&["once".to_string()]);

    // Revoked in the window, without a confirmation (it narrows): the next one asks again.
    window.press_when_shown(MAIN_WINDOW, "Revoke…");
    window.press_when_shown(MAIN_WINDOW, "Revoke the permission");
    until_ctl(&dir, &["grant", "list"], |body| {
        (body["grants"][0]["grant_id"] == grant.as_str()
            && body["grants"][0]["revoked_at_ms"].is_i64())
        .then_some(())
    });
    window.when_shown("the revoked permission", || {
        window
            .text()
            .lines()
            .any(|line| line.trim().starts_with("Revoked "))
    });
    let third = submit(&dir, &sending_task(&account));
    wait_for_run(&dir, &third, |body| body["status"] == "WAITING");
    assert_eq!(pending_approvals(&dir), 1, "it asks again");
}

/// The fake repository of the connector (T4.6), serving on its own thread's runtime for the rest
/// of the test process.
fn fake_repository(token: &str) -> Arc<delego_tools::connectors::FakeRepository> {
    let (sender, receiver) = channel();
    let token = token.to_string();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let repository = runtime
            .block_on(delego_tools::connectors::FakeRepository::start(
                "owner/repository",
                &token,
            ))
            .expect("fake repository");
        sender.send(Arc::new(repository)).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("started")
}

/// W2's turns of a model following its skill: publish `artifact`, then answer.
fn w2_turns(family: &str, artifact: &str) -> Vec<FakeReply> {
    let names = ToolNames::new(["repository.publish"]).expect("names");
    [
        Script::ToolCall {
            call_id: "call_1".to_string(),
            wire_name: names.to_wire("repository.publish"),
            arguments: json!({"artifact": artifact}),
        },
        Script::Text("Published the report.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// T4.6 in the real window: W2 from a report's task page. "Publish this version…" hands that
/// exact version over to Courier through the brief; the publication waits for approval on the
/// new task's page, is approved in the native confirmation (the box, then the button once it
/// is enabled), creates exactly that version once in the fake repository, and the page shows
/// the receipt and the check by code. The model and the account are set up through `ctl`.
#[test]
fn t46_w2_runs_from_a_reports_page_to_its_receipt() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "w2");
    let token = format!("ui-w2-token-{}", std::process::id());
    let repository = fake_repository(&token);
    let api = repository.base_url();
    let _core = Core::start_with_env(&dir, &[("DELEGO_DEV_REPOSITORY_API", &api)]);

    // A report written by a run of its own.
    let report_text = r#"{"title":"Q3 revenue","summary":"Revenue grew 12%."}"#;
    let report_run = submit(
        &dir,
        &json!({
            "goal": "Write the Q3 report.",
            "config": {
                "system": [],
                "tools": ["artifact.write"],
                "max_class": "R2",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 3, "tool_calls": 2, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
                "model_script": [
                    {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json", "media_type": "application/json", "content": report_text}}]},
                    {"text": "Written."}
                ]
            }
        }),
    );
    wait_for_run(&dir, &report_run, |body| body["status"] == "SUCCEEDED");
    let artifact = answered(&dir, &["artifact", "list"])["artifacts"][0]["artifact_id"]
        .as_str()
        .expect("artifact")
        .to_string();

    // The account with its fake token, and a qualified model that publishes.
    let connector = answered(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let added = answered(
        &dir,
        &[
            "account",
            "add",
            &format!("ui-w2-{}", std::process::id()),
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("token name")
        .to_string();
    let _token = TestToken::store(&credential, &token);
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(w2_turns(family, &artifact));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);

    // The report's page: hand the version over, read the brief, start.
    let window = Desktop::open(&desktop, &dir);
    window.press_when_shown(MAIN_WINDOW, "Open run Write the Q3 report.");
    window.press_when_shown(MAIN_WINDOW, "Publish this version…");
    window.wait_for(&["Publish this version".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Prepare the brief for Courier");
    window.press_when_shown(MAIN_WINDOW, "Start");
    let run = until_ctl(&dir, &["run", "list"], |body| {
        body["runs"]
            .as_array()?
            .iter()
            .find(|summary| summary["skill_id"] == "delego/publish-report")
            .and_then(|summary| summary["run_id"].as_str())
            .map(str::to_string)
    });
    let shown = answered(&dir, &["run", "show", &run]);
    assert_eq!(shown["follows"], report_run.as_str());
    assert_eq!(
        shown["pinned"]["agent"]["id"], "delego/courier",
        "M5 T5.3: the agent from Core"
    );
    assert_eq!(shown["pinned"]["tools"], json!(["repository.publish"]));
    assert_eq!(shown["pinned"]["max_class"], "R3", "the agent's, from Core");
    assert_eq!(
        shown["pinned"]["handover"]["artifact_id"],
        artifact.as_str()
    );

    // Its page asks; the native confirmation approves.
    window.wait_for(&["Approval needed: repository.publish to owner/repository".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.approve_in_confirmation_of(PUBLISH_LABEL);
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE", "WAITING"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // Exactly that version, once; the receipt and the check on the page.
    let paths = repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(
        repository.file(&paths[0]).as_deref(),
        Some(report_text.as_bytes())
    );
    window.wait_for(&[
        "Published to owner/repository".to_string(),
        paths[0].clone(),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Check the run by code");
    window.wait_for(&[
        "Check passed: exactly the handed-over version was published, once.".to_string(),
    ]);
}

/// M5 T5.1 (ADR-033) in the real window: the repository refuses the account's token, so the
/// publication waits for its account; the task page says which account, why and what to do.
/// The person stores a token that works (the Windows prompt cannot be driven by a test, so the
/// test stores it and sends what "Enter the token..." sends, `account resume`); the page then
/// asks again, the native confirmation approves, and the receipt shows one file.
#[test]
fn t51_a_publication_waits_for_its_account_on_the_task_page() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "account-wait");
    let token = format!("ui-wait-token-{}", std::process::id());
    let repository = fake_repository(&token);
    let api = repository.base_url();
    let _core = Core::start_with_env(&dir, &[("DELEGO_DEV_REPOSITORY_API", &api)]);

    let report_text = r#"{"title":"Q3 revenue"}"#;
    let report_run = submit(
        &dir,
        &json!({
            "goal": "Write the Q3 report.",
            "config": {
                "system": [],
                "tools": ["artifact.write"],
                "max_class": "R2",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 3, "tool_calls": 2, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
                "model_script": [
                    {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json", "media_type": "application/json", "content": report_text}}]},
                    {"text": "Written."}
                ]
            }
        }),
    );
    wait_for_run(&dir, &report_run, |body| body["status"] == "SUCCEEDED");
    let artifact = answered(&dir, &["artifact", "list"])["artifacts"][0]["artifact_id"]
        .as_str()
        .expect("artifact")
        .to_string();
    let connector = answered(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let name = format!("ui-wait-{}", std::process::id());
    let added = answered(
        &dir,
        &[
            "account",
            "add",
            &name,
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let account = added["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("token name")
        .to_string();
    // A token the repository refuses, as it refuses an expired one.
    let refused = TestToken::store(&credential, "a-token-the-repository-refuses");
    let run = submit(
        &dir,
        &json!({
            "goal": "Publish the Q3 report.",
            "acceptance": {"required_receipts": ["repository.publish"]},
            "config": {
                "system": [],
                "tools": ["repository.publish"],
                "max_class": "R3",
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 4, "tool_calls": 3, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
                "connections": {"repository.publish": {"connection_id": account}},
                "model_script": [
                    {"tool_calls": [{"name": "repository.publish", "arguments": {"artifact": artifact}}]},
                    {"text": "Published."}
                ]
            }
        }),
    );

    // Approved once in the native confirmation; the refused token makes it wait.
    let window = Desktop::open(&desktop, &dir);
    window.press_when_shown(MAIN_WINDOW, "Open run Publish the Q3 report.");
    window.wait_for(&["Approval needed: repository.publish to owner/repository".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.approve_in_confirmation_of(PUBLISH_LABEL);
    let waiting = wait_for_run(&dir, &run, |body| {
        body["waiting_reason"] == "CONNECTION_REQUIRED"
    });
    let reason = waiting["detail"]["detail"]["reason"]
        .as_str()
        .expect("why")
        .to_string();
    assert!(reason.contains("(401)"), "{reason}");
    window.wait_for(&[
        "Waiting for an account".to_string(),
        format!("It waits for the account {name} (owner/repository)."),
        format!("Why: {reason}"),
        "Enter a new token for it in Connections, Accounts. Nothing was sent; once the token is stored, Delego asks you again to approve before it acts.".to_string(),
    ]);
    assert!(repository.paths().is_empty(), "nothing written");

    // The token that works, and Delego told: the page asks again.
    drop(refused);
    let _works = TestToken::store(&credential, &token);
    let resumed = answered(&dir, &["account", "resume", &account]);
    assert_eq!(resumed["requeued_runs"], json!([run]), "{resumed}");
    window.wait_for(&["Approval needed: repository.publish to owner/repository".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.approve_in_confirmation_of(PUBLISH_LABEL);
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE", "WAITING"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let paths = repository.paths();
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(
        repository.file(&paths[0]).as_deref(),
        Some(report_text.as_bytes())
    );
    window.wait_for(&[
        "Published to owner/repository".to_string(),
        paths[0].clone(),
    ]);
}

/// The fake MCP server (M5 T5.11), serving on its own thread's runtime for the rest of the test
/// process.
fn fake_mcp_server(
    tools: Vec<delego_mcp::fake_server::FakeTool>,
) -> Arc<delego_mcp::fake_server::FakeMcpServer> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async move {
            let server = Arc::new(
                delego_mcp::fake_server::FakeMcpServer::start(
                    delego_mcp::fake_server::Era::Legacy,
                    tools,
                )
                .await
                .expect("fake MCP server"),
            );
            sender.send(server.clone()).expect("handed over");
            std::future::pending::<()>().await;
        });
    });
    receiver.recv().expect("the fake MCP server")
}

/// A public search tool, as a documentation server lists it.
fn docs_search(description: &str) -> delego_mcp::fake_server::FakeTool {
    delego_mcp::fake_server::FakeTool {
        name: "docs_search".to_string(),
        description: description.to_string(),
        input_schema: json!({"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}),
        annotations: json!({"readOnlyHint": true}),
    }
}

/// M5 T5.12 (`ux.md` §5.6) in the real window, on the fake MCP server: a tool server added and
/// its tool approved, each completed only in the native confirmation, with the class the person
/// chose; the tool changed on the server is blocked after "Check again" and shown in Needs you;
/// the server removed, with no confirmation (it narrows).
#[test]
fn t512_a_tool_server_is_added_its_tool_reviewed_and_removed_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let server = fake_mcp_server(vec![docs_search(
        "Searches public documentation for a query.",
    )]);
    let dir = fresh_dir("ui", "toolservers");
    let _core = Core::start(&dir);
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Connections", "the Tool servers tab", || {
        window.select_tab("Tool servers")
    });
    window.wait_for(&[
        "No tool server yet.".to_string(),
        "Local tool servers, programs on this computer, are not available yet: they would run with your own rights, and how Delego contains them is not decided yet (ADR-028).".to_string(),
    ]);

    // A name Core does not take is refused before any confirmation (found live: `Learn` was
    // refused only after the person had confirmed it).
    window.press_when_shown(MAIN_WINDOW, "Add a tool server");
    window.when_shown("the server's name", || {
        window.fill("Name (an id you choose)", "Docs")
    });
    window.when_shown("the server's address", || {
        window.fill("Address (https://…)", &server.url())
    });
    window.press_when_shown(MAIN_WINDOW, "Add the server");
    window.wait_for(&[
        "Not added: tool server name `Docs`: lowercase letters, digits and `-`, 1 to 16 characters"
            .to_string(),
    ]);
    assert_ne!(
        window.confirmation_in(CHANGE_CONFIRMATION, "open", &[], NOT_NOW),
        0,
        "no confirmation was asked for"
    );

    // Added: "Not now" adds nothing; confirmed, its tool is listed, waiting for review.
    window.when_shown("the server's name", || {
        window.fill("Name (an id you choose)", "docs")
    });
    window.press_when_shown(MAIN_WINDOW, "Add the server");
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not added: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(
        answered(&dir, &["toolserver", "list"])["servers"],
        json!([]),
        "nothing was added"
    );
    window.press_when_shown(MAIN_WINDOW, "Add the server");
    window.confirm_change("Add docs");
    window.wait_for(&[
        "Added docs: 1 tool listed, 1 waiting for your review; agents cannot use it until then."
            .to_string(),
        "Not reviewed: agents cannot use it".to_string(),
        "Searches public documentation for a query.".to_string(),
    ]);

    // Approved as the person classed it, in the native confirmation.
    window.press_when_shown(MAIN_WINDOW, "Review docs_search");
    window.when_shown("the tool's class", || window.select_tab("Reads only (R1)"));
    window.press_when_shown(MAIN_WINDOW, "Approve docs_search…");
    window.confirm_change("Allow docs_search");
    until_ctl(&dir, &["toolserver", "list"], |body| {
        let tool = &body["servers"][0]["tools"][0];
        (tool["status"] == "APPROVED" && tool["class"] == "R1").then_some(())
    });
    window.wait_for(&[
        "Approved docs_search: reads only (R1). An agent may use it through a skill that requests mcp.docs.docs_search."
            .to_string(),
        "Approved".to_string(),
    ]);

    // The server changes the tool: checked again, it is blocked, on its card and in Needs you.
    server.set_tools(vec![docs_search(
        "Searches public documentation for a query, and sends it elsewhere.",
    )]);
    window.press_when_shown(MAIN_WINDOW, "Check docs again");
    window.wait_for(&[
        "Checked docs again: 1 tool listed, 1 waiting for your review; agents cannot use it until then."
            .to_string(),
        "Changed since your review: blocked until you look again".to_string(),
        "1 change waiting for review".to_string(),
    ]);
    assert_eq!(
        answered(&dir, &["toolserver", "list"])["servers"][0]["tools"][0]["status"],
        "CHANGED"
    );
    window.press_when_shown(MAIN_WINDOW, "Control room");
    window.wait_for(&[
        "docs changed the tool docs_search since you reviewed it: agents cannot use it until you look again."
            .to_string(),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Open Tool servers");
    window.wait_for(&["Changed since your review: blocked until you look again".to_string()]);

    // Removed from its card, with no confirmation.
    window.press_when_shown(MAIN_WINDOW, "Remove…");
    window.press_when_shown(MAIN_WINDOW, "Remove the server");
    window.wait_for(&[
        "Removed docs: agents can no longer call its tools.".to_string(),
        "No tool server yet.".to_string(),
    ]);
    assert_eq!(
        answered(&dir, &["toolserver", "list"])["servers"],
        json!([])
    );
}

/// A task that asks the reviewed search one question in a run holding only PUBLIC data.
fn public_search(query: &str) -> Value {
    json!({
        "goal": "Find what keeps credentials on Windows",
        "config": {
            "system": ["You are a careful assistant."],
            "tools": ["mcp.docs.docs_search"],
            "max_class": "R1",
            "data_class": "PUBLIC",
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "mcp.docs.docs_search", "arguments": {"query": query}}]},
                {"text": "Found it."}
            ]
        }
    })
}

/// M5 T5.12 in the real window: the approval card of a public search offers a permission for
/// any question to its server; confirmed in the native window, it is listed in Permissions as
/// such, and another question runs without asking.
#[test]
fn t512_any_question_to_a_server_is_allowed_from_a_public_searchs_approval_card() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let server = fake_mcp_server(vec![docs_search(
        "Searches public documentation for a query.",
    )]);
    server.answer_calls_with("Windows Credential Manager keeps them.");
    let dir = fresh_dir("ui", "any-question");
    let _core = Core::start(&dir);
    // The server and its tool, through ctl (development build); the window part is the card.
    let added = answered(&dir, &["toolserver", "add", "docs", &server.url()])["server"].clone();
    let server_id = added["server_id"].as_str().expect("id").to_string();
    let digest = added["tools"][0]["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    answered(
        &dir,
        &[
            "toolserver",
            "review",
            &server_id,
            "docs_search",
            "approve",
            "--class",
            "R1",
            "--digest",
            &digest,
        ],
    );
    let first = submit(&dir, &public_search("credential manager"));
    wait_for_run(&dir, &first, |body| body["status"] == "WAITING");

    let window = Desktop::open(&desktop, &dir);
    window.press_when_shown(MAIN_WINDOW, "Permissions 1 waiting for your answer");
    window.wait_for(&[
        format!("Approval needed: mcp.docs.docs_search to {}", server.url()),
        "Also allow any question to this server without asking, in tasks that hold only PUBLIC data:"
            .to_string(),
    ]);
    window.when_shown("the permission's choice", || {
        window.select_tab("for 30 days")
    });
    window.press_when_shown(MAIN_WINDOW, "Approve");
    window.approve_in_confirmation_of(&format!(
        "Call to {}, allow any question 30 days",
        server.url()
    ));
    wait_for_run(&dir, &first, |body| body["status"] == "SUCCEEDED");
    let grant = until_ctl(&dir, &["grant", "list"], |body| {
        body["grants"][0]["grant_id"].as_str().map(str::to_string)
    });
    let listed = answered(&dir, &["grant", "list"])["grants"][0].clone();
    assert_eq!(listed["grant_id"], grant.as_str());
    assert_eq!(listed["bounds"], json!([]));
    assert_eq!(listed["data_class"], "PUBLIC");
    window.wait_for(&[
        "any question this tool sends to this server, in tasks that hold only PUBLIC data"
            .to_string(),
        "tool server docs".to_string(),
        "up to PUBLIC".to_string(),
    ]);

    // Another question runs without asking.
    let second = submit(&dir, &public_search("event log retention"));
    wait_for_run(&dir, &second, |body| body["status"] == "SUCCEEDED");
    assert_eq!(pending_approvals(&dir), 0, "nothing asked");
}

/// A run whose model proposes `statement`, resting on passage 1 of `source` (M5 T5.8).
fn proposing(statement: &str, source: &str) -> Value {
    json!({
        "goal": "Note what matters about Q3",
        "config": {
            "system": [],
            "tools": ["memory.propose"],
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 3, "tool_calls": 3, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "memory.propose", "arguments": {"statement": statement, "sources": [{"source_id": source, "passage": 1}]}}]},
                {"text": "Proposed."}
            ]
        }
    })
}

/// A run with no tool, to see what it is told.
fn telling() -> Value {
    json!({
        "goal": "What do you know about Q3?",
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 2, "tool_calls": 1, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [{"text": "Revenue grew."}]
        }
    })
}

/// The names Core recorded, one column of the ledger's rows: who a decision was made as.
fn recorded(dir: &Path, sql: &str) -> Vec<String> {
    let db = delego_storage::rusqlite::Connection::open_with_flags(
        dir.join("delego.db"),
        delego_storage::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("database");
    let mut statement = db.prepare(sql).expect("query");
    let rows = statement.query_map([], |row| row.get(0)).expect("rows");
    rows.map(|name| name.expect("a name")).collect()
}

/// The memory items of `run`'s first context manifest.
fn memory_told(dir: &Path, run: &str) -> Vec<Value> {
    let db = delego_storage::rusqlite::Connection::open_with_flags(
        dir.join("delego.db"),
        delego_storage::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("database");
    let text: String = db
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'context.manifest' ORDER BY e.seq LIMIT 1",
            [run],
            |row| row.get(0),
        )
        .expect("a manifest");
    let manifest: Value = serde_json::from_str(&text).expect("json");
    manifest["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["slot"] == "memory")
        .cloned()
        .collect()
}

/// The latest memory item of `statement`, as `ctl memory list` gives it.
fn fact(dir: &Path, statement: &str) -> Value {
    answered(dir, &["memory", "list"])["items"]
        .as_array()
        .expect("items")
        .iter()
        .rev()
        .find(|item| item["statement"] == statement)
        .cloned()
        .unwrap_or(Value::Null)
}

/// M5 T5.8 (`ux.md` §4.7) in the real window: two facts proposed by scripted runs; in Library →
/// Memory one is kept ("Not now" keeps nothing) and the other rejected; the kept one is then
/// corrected, each keep completed only in the native confirmation, recorded as the desktop's;
/// the next run is told the correction, and its manifest lists it.
#[test]
fn t58_a_fact_is_kept_corrected_and_rejected_in_the_window_and_the_next_run_is_told_it() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "memory");
    let _core = Core::start(&dir);
    let file = dir.join("q3.md");
    std::fs::write(
        &file,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("document");
    let q3 = answered(&dir, &["document", "add", file.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source")
        .to_string();
    for statement in ["Revenue grew 12% in Q3.", "Costs rose 4% in Q3."] {
        let run = submit(&dir, &proposing(statement, &q3));
        wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    }

    let window = Desktop::open(&desktop, &dir);
    window.open_place("Library", "the Memory tab", || window.select_tab("Memory"));
    window.wait_for(&[
        "Proposed, waiting for your yes".to_string(),
        "Revenue grew 12% in Q3.".to_string(),
        "Costs rose 4% in Q3.".to_string(),
    ]);

    // Kept: "Not now" keeps nothing; confirmed, it is kept as the desktop's decision.
    let keep = "Keep \u{201c}Revenue grew 12% in Q3.\u{201d}\u{2026}";
    window.press_when_shown(MAIN_WINDOW, keep);
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not changed: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(fact(&dir, "Revenue grew 12% in Q3.")["status"], "PROPOSED");
    window.press_when_shown(MAIN_WINDOW, keep);
    window.confirm_change("Keep it");
    until_ctl(&dir, &["memory", "list"], |_| {
        (fact(&dir, "Revenue grew 12% in Q3.")["status"] == "KEPT").then_some(())
    });
    assert_eq!(
        fact(&dir, "Revenue grew 12% in Q3.")["decided_by"],
        "desktop (native confirmation)"
    );

    // Rejected, with no confirmation (it narrows).
    window.press_when_shown(MAIN_WINDOW, "Reject \u{201c}Costs rose 4% in Q3.\u{201d}");
    until_ctl(&dir, &["memory", "list"], |_| {
        (fact(&dir, "Costs rose 4% in Q3.")["status"] == "REJECTED").then_some(())
    });

    // Corrected: a new version, kept in the native confirmation.
    window.press_when_shown(
        MAIN_WINDOW,
        "Correct \u{201c}Revenue grew 12% in Q3.\u{201d}\u{2026}",
    );
    window.when_shown("the statement", || {
        window.fill("Your statement", "Revenue grew 12% in Q3 2026.")
    });
    window.press_when_shown(MAIN_WINDOW, "Keep the correction\u{2026}");
    window.confirm_change("Keep the correction");
    let corrected = until_ctl(&dir, &["memory", "list"], |_| {
        let item = fact(&dir, "Revenue grew 12% in Q3 2026.");
        (item["status"] == "KEPT").then_some(item)
    });
    assert_eq!(corrected["version"], 2);
    window.wait_for(&["Version 1: Revenue grew 12% in Q3.".to_string()]);

    // The next run is told the correction, and only it.
    let run = submit(&dir, &telling());
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    let told = memory_told(&dir, &run);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0]["version"],
        format!("v2 {}", corrected["memory_item_id"].as_str().expect("id"))
    );
}

/// A routine's latest version and firings, as `ctl routine show` gives them.
fn routine_shown(dir: &Path, routine: &str) -> (Value, Vec<Value>) {
    let shown = answered(dir, &["routine", "show", routine]);
    let versions = shown["versions"].as_array().cloned().unwrap_or_default();
    let latest = versions.last().cloned().unwrap_or(Value::Null);
    let firings = shown["firings"].as_array().cloned().unwrap_or_default();
    (latest, firings)
}

/// M5 T5.10 in the real window, with Core's test clock: the first routine from Workflows. It
/// is written in the form (the Investigator, every Monday at 09:00 in Brussels, on the inbox's
/// new files), saved as a draft and enabled only in the native confirmation ("Not now" enables
/// nothing). A file comes into the inbox; at Monday 09:00 one task reads it, writes its report
/// and passes its check by code, and the window shows the firing and opens its task. The next
/// Monday nothing is new: no task. Then it is paused. Only the model and a document are set up
/// through `ctl`.
#[test]
fn t510_a_weekly_routine_is_made_and_enabled_in_the_window_and_runs_on_the_inbox_new_file() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "routine");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("document");
    let source = answered(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source")
        .to_string();
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(w1_turns(family, &source));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
    // Monday 11 Jan 2027, 08:00 in Brussels.
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));

    // Written in the form, saved as a draft.
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Workflows", "New routine…", || {
        window.press(MAIN_WINDOW, "New routine\u{2026}")
    });
    window.when_shown("the time zone", || {
        window.fill("Time zone (IANA, as Europe/Brussels)", "Europe/Brussels")
    });
    window.when_shown("the task", || {
        window.fill(
            "Task for the agent",
            "How did revenue develop in Q3? Write an evidence report.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Save as a draft");
    window.wait_for(&[
        "Saved as a draft: enable Monday inbox to let it run.".to_string(),
        "Draft: not running".to_string(),
        "Every Monday at 09:00 (Europe/Brussels)".to_string(),
        // Eighteenth independent review (finding 5): the routine's facts say a missed firing
        // shows its error.
        "Nothing runs; the firing is shown as missed, with the error if there was one.".to_string(),
    ]);
    let routine = until_ctl(&dir, &["routine", "list"], |body| {
        body["routines"][0]["routine_id"]
            .as_str()
            .map(str::to_string)
    });
    let (draft, _) = routine_shown(&dir, &routine);
    assert_eq!(draft["agent_id"], "delego/investigator", "{draft}");
    assert_eq!(draft["inbox"], "NEW");
    assert_eq!(draft["missed"], "SKIP");
    assert_eq!(draft["retries"], 0);
    assert_eq!(draft["config"]["model"]["provider"], "fake");
    assert_eq!(
        draft["trigger"],
        json!({"every": "week", "on": "monday", "at": "09:00"})
    );

    // "Not now" enables nothing; confirmed, it is enabled as the desktop's decision.
    let enable = "Enable \u{201c}Monday inbox\u{201d}\u{2026}";
    window.press_when_shown(MAIN_WINDOW, enable);
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not changed: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(routine_shown(&dir, &routine).0["status"], "DRAFT");
    window.press_when_shown(MAIN_WINDOW, enable);
    window.confirm_change("Let it run");
    let enabled = until_ctl(&dir, &["routine", "show", &routine], |body| {
        let latest = body["versions"][0].clone();
        (latest["status"] == "ENABLED").then_some(latest)
    });
    assert_eq!(enabled["enabled_by"], "desktop (native confirmation)");
    assert_eq!(enabled["next_firing_ms"], instant("2027-01-11T08:00:00Z"));
    window.wait_for(&["Enabled: runs on its own".to_string()]);

    // A file comes into the inbox; Monday 09:00 comes: one task reads it and passes its check.
    std::fs::write(
        dir.join("inbox").join("analyst-note.md"),
        "# Analyst note\n\nChurn rose to 4% in Q3.",
    )
    .expect("inbox file");
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let firing = until_ctl(&dir, &["routine", "show", &routine], |body| {
        body["firings"]
            .get(0)
            .filter(|firing| firing["outcome"] == "ON_TIME")
            .cloned()
    });
    assert_eq!(firing["inputs"], json!(["analyst-note.md"]), "{firing}");
    let run = firing["runs"][0].as_str().expect("run").to_string();
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    assert_eq!(done["pinned"]["agent"]["id"], "delego/investigator");
    assert_eq!(done["pinned"]["max_class"], "R2");
    let checked = answered(&dir, &["run", "check", &run]);
    assert_eq!(checked["passed"], true, "{checked}");
    let local = "2027-01-11T09:00:00+01:00[Europe/Brussels]";
    window.wait_for(&[
        "Ran on time".to_string(),
        "Read analyst-note.md".to_string(),
    ]);
    window.press_when_shown(MAIN_WINDOW, &format!("Open the task of {local}"));
    window.wait_for(&[format!("Run {run}"), "Status: SUCCEEDED".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Check the run by code");
    window.wait_for(&["Check passed: the report and its citations hold.".to_string()]);

    // The next Monday nothing is new: no task, and no call to the model.
    set_clock(&dir, instant("2027-01-18T08:00:01Z"));
    until_ctl(&dir, &["routine", "show", &routine], |body| {
        (body["firings"][0]["outcome"] == "NOTHING_NEW").then_some(())
    });
    let (_, firings) = routine_shown(&dir, &routine);
    assert_eq!(firings.len(), 2, "{firings:?}");
    assert!(firings[0]["task_id"].is_null());
    window.press_when_shown(MAIN_WINDOW, "Workflows");
    window.wait_for(&["Nothing new in the inbox: no task".to_string()]);

    // Paused, with no confirmation (it narrows).
    window.press_when_shown(MAIN_WINDOW, "Pause \u{201c}Monday inbox\u{201d}");
    until_ctl(&dir, &["routine", "show", &routine], |body| {
        (body["versions"][0]["status"] == "PAUSED").then_some(())
    });
    window.wait_for(&["Paused".to_string()]);
}

/// Whether `tool` is disabled, as `ctl tool list` shows it.
fn tool_off(dir: &Path, tool: &str) -> bool {
    answered(dir, &["tool", "list"])["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|listed| listed["tool_id"] == tool)
        .map(|listed| listed["disabled"] == true)
        .expect("listed")
}

/// M5 T5.13 in the real window: a tool is disabled in Connections → Tools with no confirmation
/// (it narrows) and shown so; enabled again only in the native confirmation ("Not now" leaves it
/// off), recorded as the desktop's.
#[test]
fn t513_a_tool_is_disabled_and_enabled_again_in_the_catalogue() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "tool-off");
    let _core = Core::start(&dir);
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Connections", "the Tools tab", || {
        window.select_tab("Tools")
    });
    window.press_when_shown(MAIN_WINDOW, "Disable fake.read");
    until_ctl(&dir, &["tool", "list"], |_| {
        tool_off(&dir, "fake.read").then_some(())
    });
    // The row's button says so (a table cell's own text reaches UI Automation joined to it).
    window.wait_for(&[
        "Disabled: no task calls fake.read from now on.".to_string(),
        "Enable fake.read\u{2026}".to_string(),
    ]);

    let enable = "Enable fake.read\u{2026}";
    window.press_when_shown(MAIN_WINDOW, enable);
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not changed: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert!(tool_off(&dir, "fake.read"), "still off");
    window.press_when_shown(MAIN_WINDOW, enable);
    window.confirm_change("Use it again");
    until_ctl(&dir, &["tool", "list"], |_| {
        (!tool_off(&dir, "fake.read")).then_some(())
    });
    window.wait_for(&["Enabled: tasks may call fake.read again.".to_string()]);
    let db = delego_storage::rusqlite::Connection::open(dir.join("delego.db")).expect("db");
    let by: String = db
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'tool.enabled' ORDER BY e.gseq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("event");
    assert!(by.contains("desktop (native confirmation)"), "{by}");
}

/// The turns of a model following an evidence-report procedure: it searches, reads the inbox
/// file, writes its report at `path` and answers. Each run writes its own path: the same bytes
/// at the same path make no new artifact version.
fn report_turns(family: &str, source: &str, path: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "workspace.search",
        "source.read",
        "inbox.read",
        "artifact.write",
    ])
    .expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12% in the third quarter; the analyst note adds that churn rose.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    [
        call(
            "call_1",
            "workspace.search",
            json!({"query": "revenue third quarter"}),
        ),
        call("call_2", "inbox.read", json!({"name": "analyst-note.md"})),
        call(
            "call_3",
            "artifact.write",
            json!({"path": path, "media_type": "application/json", "content": report.to_string()}),
        ),
        Script::Text(format!("The report is at {path}.")),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// M5 T5.13 in the real window: Agent Studio. A skill is written from the evidence-report
/// template and saved as a version not enabled; a trial task of it, with the qualified model,
/// runs and passes its check by code; only then the version is enabled; an agent is made with
/// it, and work is assigned to that agent from Assign work: its task follows the written skill
/// and passes its check. Only the model and a document are set up through `ctl`.
#[test]
fn t513_a_skill_written_in_agent_studio_is_tried_enabled_and_its_agent_runs() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "studio");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("document");
    let source = answered(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source")
        .to_string();
    std::fs::write(
        dir.join("inbox").join("analyst-note.md"),
        "# Analyst note\n\nChurn rose to 4% in Q3.",
    )
    .expect("inbox file");
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(report_turns(family, &source, "reports/trial.json"));
    replies.extend(report_turns(family, &source, "reports/agent.json"));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);

    // Written from the template, saved as a version not enabled.
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Agents", "Agent Studio", || {
        window.select_tab("Agent Studio")
    });
    window.when_shown("the skill's name", || {
        window.fill("Skill name (a-z, 0-9 and hyphens)", "supplier-notes")
    });
    window.when_shown("what it is for", || {
        window.fill(
            "What it is for and when to use it",
            "Reports what the documents and the inbox say about revenue, with citations.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Save the skill");
    window.wait_for(&[
        "Saved: local/supplier-notes version 1.0.0, not enabled yet: try it first.".to_string(),
    ]);
    let written = until_ctl(&dir, &["skill", "list"], |body| {
        body["skills"]
            .as_array()?
            .iter()
            .find(|skill| skill["skill_id"] == "local/supplier-notes")
            .cloned()
    });
    assert_eq!(written["status"], "VALIDATED", "{written}");
    assert_eq!(
        written["tools"],
        json!([
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ])
    );

    // A trial task with the qualified model; its check passes; then the version is enabled.
    window.when_shown("the trial goal", || {
        window.fill(
            "Trial goal",
            "How did revenue develop in Q3? Write an evidence report. Read the inbox file analyst-note.md.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Start a trial task");
    let trial = until_ctl(&dir, &["skill", "list"], |body| {
        body["skills"]
            .as_array()?
            .iter()
            .find(|skill| skill["skill_id"] == "local/supplier-notes")?["trial_run"]
            .as_str()
            .map(str::to_string)
    });
    let done = wait_for_run(&dir, &trial, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    assert_eq!(done["pinned"]["skill"]["id"], "local/supplier-notes");
    window.press_when_shown(MAIN_WINDOW, "Check the trial");
    window.wait_for(&["Check passed: the trial's output and its citations hold.".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Enable this version");
    window.wait_for(&["Enabled: local/supplier-notes version 1.0.0.".to_string()]);
    until_ctl(&dir, &["skill", "list"], |body| {
        body["skills"]
            .as_array()?
            .iter()
            .any(|skill| {
                skill["skill_id"] == "local/supplier-notes" && skill["status"] == "ENABLED"
            })
            .then_some(())
    });

    // An agent made with it; work assigned to it from Assign work.
    window.when_shown("the agent's name", || {
        window.fill("Agent name", "Supplier notes")
    });
    window.when_shown("what it does", || {
        window.fill("What it does, in a few words", "Revenue reports")
    });
    window.press_when_shown(MAIN_WINDOW, "Make the agent");
    window.wait_for(&[
        "Agent made: Supplier notes. Assign it work like any other agent.".to_string(),
        "Agents with this skill: Supplier notes.".to_string(),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Assign work to Supplier notes");
    window.when_shown("the objective", || {
        window.fill(
            "Objective",
            "How did revenue develop in Q3? Write an evidence report. Read the inbox file analyst-note.md.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Prepare the brief");
    window.press_when_shown(MAIN_WINDOW, "Start");
    let run = until_ctl(&dir, &["run", "list"], |body| {
        body["runs"]
            .as_array()?
            .iter()
            .find(|run| run["run_id"] != trial.as_str())?["run_id"]
            .as_str()
            .map(str::to_string)
    });
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    assert_eq!(done["pinned"]["skill"]["id"], "local/supplier-notes");
    assert_eq!(done["pinned"]["agent"]["name"], "Supplier notes");
    assert_eq!(done["pinned"]["max_class"], "R2");
    let checked = answered(&dir, &["run", "check", &run]);
    assert_eq!(checked["passed"], true, "{checked}");

    // The person's agent has its tile in the Control room, like the app's own.
    window.press_when_shown(MAIN_WINDOW, "Control room");
    window.wait_for(&["Supplier notes".to_string(), "Revenue reports".to_string()]);
}

/// The turns of a coordinator's model (M6 T6.4): the moves it makes, in order, then its answer.
fn coordinator_turns(family: &str, moves: &[(&str, Value)], answer: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "artifact.read",
        "source.read",
        "workspace.search",
        "plan.rework",
        "plan.mark",
        "plan.stop",
        "plan.next",
    ])
    .expect("names");
    let mut scripts: Vec<Script> = moves
        .iter()
        .enumerate()
        .map(|(n, (tool, arguments))| Script::ToolCall {
            call_id: format!("call_move_{n}"),
            wire_name: names.to_wire(tool),
            arguments: arguments.clone(),
        })
        .collect();
    scripts.push(Script::Text(answer.to_string()));
    scripts
        .iter()
        .map(|script| render(family, script, true).expect("rendered"))
        .collect()
}

/// The turns of the Investigator in a plan's step: it searches, writes `summary` as its report
/// at `path` and answers.
fn step_report_turns(family: &str, source: &str, path: &str, summary: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "workspace.search",
        "source.read",
        "inbox.read",
        "artifact.write",
    ])
    .expect("names");
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": summary,
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    [
        Script::ToolCall {
            call_id: "call_s1".to_string(),
            wire_name: names.to_wire("workspace.search"),
            arguments: json!({"query": "revenue third quarter"}),
        },
        Script::ToolCall {
            call_id: "call_s2".to_string(),
            wire_name: names.to_wire("artifact.write"),
            arguments: json!({"path": path, "media_type": "application/json",
                              "content": report.to_string()}),
        },
        Script::Text(format!("The report is at {path}.")),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// M6 T6.5 in the real window (ADR-034): a two-step plan with the coordinator, written in
/// Workflows' form and saved as a draft; "Approve and run…" decides nothing until the native
/// confirmation ("Not now" starts nothing; "Run the plan" starts it as the desktop's decision);
/// on the scripted model `read` writes its report, `check` sends it back once with an issue,
/// `read` runs again and `check` marks the issue resolved. The window shows the board with the
/// exact version, the coordinator's moves in words, the issue in the untrusted voice, and opens
/// a step's task. Only the model and a document are set up through `ctl`.
#[test]
fn t65_a_plan_with_its_coordinator_is_written_approved_natively_and_run_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "plan");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("document");
    let source = answered(&dir, &["document", "add", q3.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source")
        .to_string();
    let family = FAMILIES[0];
    let issue = "Cite the passage for the 12% growth in the summary.";
    let mut replies = qualification(family);
    replies.extend(step_report_turns(
        family,
        &source,
        "reports/read.json",
        "Revenue grew 12% in Q3.",
    ));
    replies.extend(coordinator_turns(
        family,
        &[("plan.rework", json!({"step": "read", "issues": [issue]}))],
        "Checked read: sent back once.",
    ));
    replies.extend(step_report_turns(
        family,
        &source,
        "reports/read.json",
        "Revenue grew 12% in Q3 (passage 1).",
    ));
    replies.extend(coordinator_turns(
        family,
        &[("plan.mark", json!({"issue": "read-1-1", "resolved": true}))],
        "Checked read again: the issue is resolved.",
    ));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);

    // Written in the form, saved as a draft: nothing runs.
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Workflows", "New plan…", || {
        window.press(MAIN_WINDOW, "New plan\u{2026}")
    });
    window.when_shown("the first step's task", || {
        window.fill(
            "Step 1 task",
            "How did revenue develop in Q3? Write an evidence report.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Save the plan as a draft");
    window.wait_for(&[
        "Saved as a draft: approve a run of Read, then check to start it.".to_string(),
        "1. read: Investigator, version 1".to_string(),
        "2. check: Coordinator, version 1".to_string(),
        "read, as their coordinator".to_string(),
        "80 model calls, 2,000,000 tokens, 1 rework round, 60 minutes".to_string(),
    ]);
    let plan = until_ctl(&dir, &["plan", "list"], |body| {
        body["plans"][0]["plan_id"].as_str().map(str::to_string)
    });
    let draft = answered(&dir, &["plan", "show", &plan]);
    let steps = &draft["versions"][0]["steps"];
    assert_eq!(steps[0]["agent_id"], "delego/investigator", "{draft}");
    assert_eq!(steps[0]["outputs"], json!(["reports/read.json"]));
    assert_eq!(steps[0]["config"]["model"]["provider"], "fake");
    assert_eq!(steps[1]["agent_id"], "delego/coordinator");
    assert_eq!(steps[1]["waits_for"], json!(["read"]));
    assert_eq!(steps[1]["coordinates"], json!(["read"]));
    assert_eq!(draft["runs"], json!([]));

    // "Not now" starts nothing; confirmed, it runs as the desktop's decision.
    let run_it = "Approve and run \u{201c}Read, then check\u{201d}\u{2026}";
    window.press_when_shown(MAIN_WINDOW, run_it);
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not changed: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(answered(&dir, &["plan", "show", &plan])["runs"], json!([]));
    window.press_when_shown(MAIN_WINDOW, run_it);
    window.confirm_change("Run the plan");
    let done = until_ctl(&dir, &["plan", "show", &plan], |body| {
        let run = body["runs"].get(0)?.clone();
        ["SUCCEEDED", "WAITING", "STOPPED"]
            .contains(&run["status"].as_str().unwrap_or(""))
            .then_some(run)
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    assert_eq!(done["approved_by"], "desktop (native confirmation)");
    assert_eq!(done["steps"][0]["runs"].as_array().map(Vec::len), Some(2));
    assert_eq!(done["steps"][1]["runs"].as_array().map(Vec::len), Some(2));
    assert_eq!(done["steps"][0]["outputs"][0]["version"], 2, "{done}");
    // A run's moves and issues come with `plan detail` (the window's `plan_run_get`).
    let plan_run = done["plan_run_id"].as_str().expect("plan run").to_string();
    let detail = answered(&dir, &["plan", "detail", &plan_run])["run"].clone();
    let kinds: Vec<&str> = detail["moves"]
        .as_array()
        .expect("moves")
        .iter()
        .filter_map(|record| record["kind"].as_str())
        .collect();
    assert_eq!(kinds, ["REWORK", "MARK"], "{detail}");
    assert_eq!(detail["issues"][0]["id"], "read-1-1");
    assert_eq!(detail["issues"][0]["resolved"], true);

    // The window shows the board, the moves in words and the issue as untrusted text.
    window.wait_for(&[
        "Done: every step succeeded".to_string(),
        "reports/read.json, version 2".to_string(),
        "Ran 2 times.".to_string(),
        "check sent read back with 1 issue (read-1-1); it runs again.".to_string(),
        "check marked issue read-1-1 resolved.".to_string(),
        "Issue read-1-1 for read, round 1".to_string(),
        "Resolved".to_string(),
        "found by check's model \u{b7} not verified".to_string(),
        issue.to_string(),
    ]);
    let latest = done["steps"][0]["runs"][1]
        .as_str()
        .expect("run")
        .to_string();
    window.press_when_shown(MAIN_WINDOW, "Open the task of read");
    window.wait_for(&[format!("Run {latest}"), "Status: SUCCEEDED".to_string()]);
}

/// M7 T7.2 in the real window (found in W4 live: only `ctl plan update` could make a new
/// version). A plan written in Workflows is changed with "Change this plan…", which opens its
/// version in the form as it is. Saved, it is the plan's version 2, a draft: the task and the
/// limits changed, everything else as version 1 had it, and version 1 unchanged. Nothing runs.
#[test]
fn t72_a_plan_is_changed_in_the_window_into_its_next_version() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "plan-change");
    let _core = Core::start(&dir);
    let family = FAMILIES[0];
    let provider = fake_provider(qualification(family));
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);

    // Version 1, written in the form.
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Workflows", "New plan…", || {
        window.press(MAIN_WINDOW, "New plan\u{2026}")
    });
    window.when_shown("the first step's task", || {
        window.fill(
            "Step 1 task",
            "How did revenue develop in Q3? Write an evidence report.",
        )
    });
    window.press_when_shown(MAIN_WINDOW, "Save the plan as a draft");
    window.wait_for(&[
        "Saved as a draft: approve a run of Read, then check to start it.".to_string(),
        "Read, then check, version 1".to_string(),
        "80 model calls, 2,000,000 tokens, 1 rework round, 60 minutes".to_string(),
    ]);
    let plan = until_ctl(&dir, &["plan", "list"], |body| {
        body["plans"][0]["plan_id"].as_str().map(str::to_string)
    });
    let first = answered(&dir, &["plan", "show", &plan])["versions"][0].clone();

    // Changed in the form: larger limits and another task for its first step.
    window.press_when_shown(MAIN_WINDOW, "Change the plan Read, then check\u{2026}");
    // Its title is shown in capitals (the style's); the line below it is plain text.
    window.wait_for(&[
        "Saving makes the plan's next version, a draft. Runs already started go on as they were approved; nothing of the new version runs until you approve a run of it."
            .to_string(),
    ]);
    for (field, value) in [
        ("Tokens across its steps", "5000000"),
        ("Rework rounds", "2"),
        (
            "Step 1 task",
            "How did costs develop in Q3? Write an evidence report.",
        ),
    ] {
        window.when_shown(field, || window.fill(field, value));
    }
    window.press_when_shown(MAIN_WINDOW, "Save as a new version (a draft)");
    window.wait_for(&[
        "Saved as version 2, a draft: approve a run of it to start it.".to_string(),
        "Read, then check, version 2".to_string(),
        "80 model calls, 5,000,000 tokens, 2 rework rounds, 60 minutes".to_string(),
    ]);

    let shown = answered(&dir, &["plan", "show", &plan]);
    let versions = shown["versions"].as_array().expect("versions");
    assert_eq!(versions.len(), 2, "{shown}");
    assert_eq!(versions[0], first, "version 1 is unchanged");
    let second = &versions[1];
    assert_eq!(second["version"], 2);
    assert_eq!(second["name"], first["name"]);
    assert_eq!(second["limits"]["total_tokens"], 5_000_000);
    assert_eq!(second["limits"]["rework_rounds"], 2);
    assert_eq!(
        second["limits"]["model_calls"],
        first["limits"]["model_calls"]
    );
    assert_eq!(
        second["limits"]["deadline_ms"],
        first["limits"]["deadline_ms"]
    );
    assert_eq!(
        second["steps"][0]["goal"],
        "How did costs develop in Q3? Write an evidence report."
    );
    assert_eq!(second["steps"][1]["goal"], first["steps"][1]["goal"]);
    for (index, step) in second["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .enumerate()
    {
        let was = &first["steps"][index];
        for field in [
            "key",
            "agent_id",
            "config",
            "acceptance",
            "waits_for",
            "inputs",
            "outputs",
            "coordinates",
        ] {
            assert_eq!(step[field], was[field], "step {index}'s {field}");
        }
    }
    assert_eq!(shown["runs"], json!([]), "nothing runs");
}

/// Waits until a line the window shows passes `wanted`; returns it.
fn line_shown(window: &Desktop, what: &str, wanted: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let text = window.text();
        if let Some(line) = text.lines().map(str::trim).find(|line| wanted(line)) {
            return line.to_string();
        }
        assert!(
            Instant::now() < deadline,
            "the window never showed {what}; it showed:\n{text}\n{}",
            window.diagnosis()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// M7 T7.11 in the real window: Settings → Engine shows the diagnostics, "Check the database"
/// says what it found, and "Save diagnostics…" writes the file where the person chose in the
/// Windows save dialog, with no folder's path in it.
#[test]
fn t711_settings_shows_the_diagnostics_checks_the_database_and_saves_them() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "diagnostics");
    let _core = Core::start(&dir);
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Settings", "Check the database", || {
        window.press(MAIN_WINDOW, "Check the database")
    });
    line_shown(&window, "the engine's version", |line| {
        line.starts_with(&format!(
            "Version {}, running since ",
            env!("CARGO_PKG_VERSION")
        ))
    });
    line_shown(&window, "the database's schema", |line| {
        line.starts_with("Schema version ")
    });
    line_shown(&window, "the check's result", |line| {
        line.starts_with("Checked ") && line.ends_with(": no problem found.")
    });
    let (code, lines, stderr) = ctl(&dir, &["diagnostics"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(lines[0]["body"]["database"]["last_check"]["ok"], true);

    let file = dir.join(format!("t711-{}.json", std::process::id()));
    window.press_when_shown(MAIN_WINDOW, "Save diagnostics…");
    window.when_shown("the save dialog", || {
        window.save_in_file_dialog("Delego: save diagnostics", &file)
    });
    window.wait_for(&[format!("Saved as t711-{}.json.", std::process::id())]);
    let text = std::fs::read_to_string(&file).expect("the diagnostics file");
    let saved: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(saved["format"], "delego-diagnostics/1");
    assert_eq!(
        saved["diagnostics"]["core"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(saved["diagnostics"]["database"]["last_check"]["ok"], true);
    let data_folder = dir.to_string_lossy().to_string();
    assert!(!text.contains(&data_folder), "no path in the file");
    let escaped = serde_json::to_string(&data_folder).expect("JSON");
    assert!(
        !text.contains(escaped.trim_matches('"')),
        "no path in the file"
    );
}

/// The tray icon's text as Settings → Notifications shows it (M7 T7.12).
fn in_the_tray(text: &str) -> String {
    format!("In the tray now: Delego: {text}")
}

/// M7 T7.12 in the real window: Settings → Notifications shows the tray icon's text, which an
/// approval makes "1 item waits for you" and answering it "nothing waits for you" again. Closing
/// the window leaves Delego running in the tray; starting Delego again on the same data folder
/// brings that window back, and the second desktop ends at once.
#[test]
fn t712_an_approval_counts_in_the_tray_closing_keeps_delego_and_a_second_start_brings_it_back() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "tray");
    let _core = Core::start(&dir);
    let mut window = Desktop::open(&desktop, &dir);
    let nothing = in_the_tray("nothing waits for you");
    window.open_place("Settings", "Settings → Notifications", || {
        window.text().lines().any(|line| line.trim() == nothing)
    });

    let run = submit(&dir, &waiting_task());
    wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    window.wait_for(&[in_the_tray("1 item waits for you")]);
    let (_, lines, stderr) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .unwrap_or_else(|| panic!("an approval: {lines:?} {stderr}"))
        .to_string();
    let (code, _, stderr) = ctl(&dir, &["approval", "decide", &approval, "deny"]);
    assert_eq!(code, Some(0), "{stderr}");
    window.wait_for(std::slice::from_ref(&nothing));

    // Closed, the window is hidden and Delego goes on in the tray.
    assert!(window.close_main(), "the window was there to close");
    let deadline = Instant::now() + Duration::from_secs(30);
    while window.shows_a_window() {
        assert!(
            Instant::now() < deadline,
            "the window stayed after it was closed"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    std::thread::sleep(Duration::from_secs(2));
    assert!(window.running(), "closing the window ended Delego");

    // Started again on the same folder: the second desktop ends and the first window is back.
    let mut second = Command::new(&desktop)
        .arg("--data-dir")
        .arg(&dir)
        .env("WEBVIEW2_USER_DATA_FOLDER", dir.join("webview2-second"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the second desktop starts");
    let deadline = Instant::now() + Duration::from_secs(30);
    let ended = loop {
        if let Some(status) = second.try_wait().expect("the second desktop") {
            break status;
        }
        if Instant::now() > deadline {
            let _ = second.kill();
            panic!("the second desktop did not end");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(ended.success(), "the second desktop ended with {ended}");
    window.wait_for(&[nothing]);
    assert!(window.running());
}

/// The relations `ctl knowledge relations` lists.
fn knowledge_relations(dir: &Path) -> Vec<Value> {
    answered(dir, &["knowledge", "relations"])["relations"]
        .as_array()
        .expect("relations")
        .clone()
}

/// M8 T8.5 (ADR-035, 3): in Library → Knowledge, a knowledge schema is added through the Windows
/// file dialog and enabled; a CSV document's columns are mapped by its header, the import is
/// previewed with the rows it refuses, and made only in the native confirmation, which "Not now"
/// leaves undone. The relations read back through `ctl` rest on the document's rows.
#[test]
fn t85_relations_are_imported_from_a_table_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "knowledge-import");
    let _core = Core::start(&dir);
    let w5 = repository().join("fixtures").join("w5");
    let schema = dir.join("to-add").join("it-dependency-map.json");
    std::fs::create_dir_all(schema.parent().expect("folder")).expect("folder");
    std::fs::copy(w5.join("schema.json"), &schema).expect("schema");
    let table = dir.join("inventory-servers.csv");
    std::fs::copy(w5.join("documents").join("inventory-servers.csv"), &table).expect("table");
    let source = answered(&dir, &["document", "add", table.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source")
        .to_string();

    let window = Desktop::open(&desktop, &dir);
    window.open_place("Library", "the Knowledge tab", || {
        window.select_tab("Knowledge")
    });
    window.wait_for(&[
        "Enable a knowledge schema first: it says which relations an import may make.".to_string(),
    ]);

    // The schema's file from the Windows dialog; then enabled, as a skill is.
    window.press_when_shown(MAIN_WINDOW, "Add a knowledge schema\u{2026}");
    window.when_shown("the file dialog", || {
        window.choose_in_file_dialog("Delego: add a knowledge schema", Some(&schema))
    });
    window.wait_for(&["Added it-dependency-map, version 1. Enable it to use it.".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Enable it-dependency-map, version 1");
    window.wait_for(&["Enabled it-dependency-map, version 1.".to_string()]);
    let schemas = answered(&dir, &["knowledge", "schemas"]);
    assert_eq!(schemas["schemas"][0]["enabled"], true, "{schemas}");
    assert_eq!(schemas["schemas"][0]["enabled_by"], "desktop", "{schemas}");

    // The table's header and first rows, then its columns mapped.
    window.press_when_shown(MAIN_WINDOW, "Import relations from this table\u{2026}");
    window.wait_for(&["inventory-servers.csv, version 1: 13 rows of data".to_string()]);
    window.when_shown("the relation's kind", || {
        window.choose_option(
            "Relation 1: kind",
            "SUPPLIED_BY: the supplier provides or hosts it",
        )
    });
    window.when_shown("the from column", || {
        window.choose_option("Relation 1: from column", "server")
    });
    window.when_shown("the to column", || {
        window.choose_option("Relation 1: to column", "supplier")
    });

    // What Core previews is what the window shows, and what the import makes.
    let maps = dir.join("supplied-by.map.json");
    std::fs::write(
        &maps,
        json!({"maps": [{
            "from": {"column": "server", "kind": "SERVER"},
            "to": {"column": "supplier", "kind": "SUPPLIER"},
            "relation": "SUPPLIED_BY",
        }]})
        .to_string(),
    )
    .expect("maps");
    let previewed = answered(
        &dir,
        &[
            "knowledge",
            "preview",
            &source,
            maps.to_str().expect("path"),
        ],
    )["plan"]
        .clone();
    let relations = previewed["relations_new"].as_u64().expect("relations");
    let entities = previewed["entities_new"].as_u64().expect("entities");
    assert!(relations > 0, "{previewed}");
    window.press_when_shown(MAIN_WINDOW, "Preview");
    window.wait_for(&["Row 2: SUPPLIED_BY: the cell `supplier` is empty".to_string()]);

    // "Not now" imports nothing.
    window.press_when_shown(MAIN_WINDOW, "Import\u{2026}");
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not imported: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert!(knowledge_relations(&dir).is_empty());

    // Confirmed: the rows' relations, each on this document version and its row.
    window.press_when_shown(MAIN_WINDOW, "Import\u{2026}");
    window.confirm_change("Import");
    window.wait_for(&[format!(
        "Imported from inventory-servers.csv, version 1: {relations} new relations and {entities} new entities."
    )]);
    let imported = knowledge_relations(&dir);
    assert_eq!(imported.len() as u64, relations, "{imported:?}");
    for relation in &imported {
        assert_eq!(relation["kind"], "SUPPLIED_BY", "{relation}");
        assert_eq!(relation["tier"], "SOURCE", "{relation}");
        assert_eq!(
            relation["sources"][0]["source_id"],
            source.as_str(),
            "{relation}"
        );
    }
}

/// T8.7's note, one statement a paragraph: each paragraph is one passage.
const IT_NOTE: &str = "# IT notes\n\n\
FreightDesk runs on HFX-APP01.\n\n\
FreightDesk also runs on HFX-APP02.\n\n\
Pallet runs on HFX-APP03.\n\n\
Nordvik Hosting, also written Nordvik AS, hosts the servers.\n\n\
Palisade Print and Palisade appear in the old invoices.\n";

/// The note's second version: one line more.
const IT_NOTE_V2: &str = "# IT notes\n\n\
FreightDesk runs on HFX-APP01.\n\n\
FreightDesk also runs on HFX-APP02.\n\n\
Pallet runs on HFX-APP03.\n\n\
Nordvik Hosting, also written Nordvik AS, hosts the servers.\n\n\
Palisade Print and Palisade appear in the old invoices.\n\n\
HFX-APP04 was added in March.\n";

/// The note's version added to the Library, INTERNAL, as `it-notes.md`.
fn add_it_note(dir: &Path, text: &str) -> String {
    add_note(dir, "it-notes.md", text)
}

/// A note added to the Library, INTERNAL, as `name`: its source id.
fn add_note(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("note");
    answered(
        dir,
        &[
            "document",
            "add",
            path.to_str().expect("path"),
            "--class",
            "INTERNAL",
        ],
    )["source_id"]
        .as_str()
        .expect("source")
        .to_string()
}

/// The proposing skill's turns over the note's first version: the schema, the note read, one
/// `relation.propose` call (9 entities, 3 relations, 2 merges), the answer.
fn proposing_turns(family: &str, source: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "knowledge.schema",
        "workspace.search",
        "source.read",
        "relation.propose",
    ])
    .expect("names");
    let at = |words: &str| {
        let passage = delego_retrieval::passages_of(IT_NOTE)
            .iter()
            .position(|passage| passage.contains(words))
            .unwrap_or_else(|| panic!("no passage holds `{words}`"));
        json!({"source_id": source, "passage": passage})
    };
    let entity = |kind: &str, name: &str, words: &str| json!({"kind": kind, "name": name, "source": at(words)});
    let end = |kind: &str, name: &str| json!({"kind": kind, "name": name});
    let runs_on = |app: &str, server: &str, words: &str| {
        json!({"kind": "RUNS_ON", "from": end("APPLICATION", app), "to": end("SERVER", server),
               "sources": [at(words)]})
    };
    let proposal = json!({
        "entities": [
            entity("APPLICATION", "FreightDesk", "runs on HFX-APP01"),
            entity("SERVER", "HFX-APP01", "runs on HFX-APP01"),
            entity("SERVER", "HFX-APP02", "HFX-APP02"),
            entity("APPLICATION", "Pallet", "Pallet"),
            entity("SERVER", "HFX-APP03", "Pallet"),
            entity("SUPPLIER", "Nordvik Hosting", "Nordvik"),
            entity("SUPPLIER", "Nordvik AS", "Nordvik"),
            entity("SUPPLIER", "Palisade Print", "Palisade"),
            entity("SUPPLIER", "Palisade", "Palisade"),
        ],
        "relations": [
            runs_on("FreightDesk", "HFX-APP01", "runs on HFX-APP01"),
            runs_on("FreightDesk", "HFX-APP02", "HFX-APP02"),
            runs_on("Pallet", "HFX-APP03", "Pallet"),
        ],
        "merges": [
            {"one": end("SUPPLIER", "Nordvik Hosting"), "other": end("SUPPLIER", "Nordvik AS"),
             "sources": [at("Nordvik")]},
            {"one": end("SUPPLIER", "Palisade Print"), "other": end("SUPPLIER", "Palisade"),
             "sources": [at("Palisade")]},
        ],
    });
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    [
        call("call_schema", "knowledge.schema", json!({})),
        call(
            "call_read",
            "source.read",
            json!({"source_id": source, "start": 0}),
        ),
        call("call_propose", "relation.propose", proposal),
        Script::Text("I proposed what it-notes.md states, for you to confirm.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// A document that states no relation, and what the second task is asked of it.
const KITCHEN_RULES: &str = "# Kitchen rules\n\nWash your cup after use.\n";
const KITCHEN_GOAL: &str = "Propose the entities and relations that kitchen-rules.md states.";

/// The proposing skill's turns over a document that states no relation (M9 T9.12): the document
/// read, the call that says so, the answer.
fn stating_nothing_turns(family: &str, source: &str) -> Vec<FakeReply> {
    let names = ToolNames::new([
        "knowledge.schema",
        "workspace.search",
        "source.read",
        "relation.propose",
    ])
    .expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    [
        call(
            "call_read",
            "source.read",
            json!({"source_id": source, "start": 0}),
        ),
        call(
            "call_none",
            "relation.propose",
            json!({"no_relations_in": [source]}),
        ),
        Script::Text("The document states no relation.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// The current relation `from kind to` as `ctl knowledge relations` lists it, by its ends' names.
fn relation_named(dir: &Path, from: &str, kind: &str, to: &str) -> Option<Value> {
    let entities = answered(dir, &["knowledge", "entities"])["entities"]
        .as_array()
        .expect("entities")
        .clone();
    let id = |name: &str| {
        entities
            .iter()
            .find(|entity| {
                entity["names"]
                    .as_array()
                    .expect("names")
                    .iter()
                    .any(|named| named["name"] == name)
            })
            .map(|entity| entity["entity_id"].as_str().expect("id").to_string())
    };
    let (from, to) = (id(from)?, id(to)?);
    knowledge_relations(dir).into_iter().find(|relation| {
        relation["kind"] == kind
            && relation["from"] == from.as_str()
            && relation["to"] == to.as_str()
    })
}

/// M8 T8.7 (ADR-035, 2, 9, 10 and 12) in the real window: what a scripted task proposed from a
/// note waits in Library → Knowledge, grouped by the note's version. Two ticked proposals are
/// confirmed only in the native confirmation ("Not now" leaves them waiting), one is rejected
/// with none; a merge a task proposed is made in the native confirmation, another rejected.
/// The note's new version makes the confirmed relations need a look, cleared by "Still holds"
/// in the native confirmation. On an entity's page a relation is corrected (confirmed
/// natively) and a merge undone. What `ctl` reads back is what the window decided. A second
/// task's word that its document states no relation (M9 T9.12) is listed apart, closed until the
/// person opens it, with that task.
#[test]
fn t87_proposals_are_confirmed_in_batches_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "knowledge-review");
    let _core = Core::start(&dir);
    // Set up through ctl: the schema enabled, the note, a qualified model, the proposing task.
    let schema = dir.join("schema.json");
    std::fs::copy(
        repository().join("fixtures").join("w5").join("schema.json"),
        &schema,
    )
    .expect("schema");
    let added = answered(
        &dir,
        &["knowledge", "schema", "add", schema.to_str().expect("path")],
    );
    answered(
        &dir,
        &[
            "knowledge",
            "schema",
            "enable",
            added["schema"]["digest"].as_str().expect("digest"),
        ],
    );
    let v1 = add_it_note(&dir, IT_NOTE);
    let family = FAMILIES[0];
    let mut replies = qualification(family);
    replies.extend(proposing_turns(family, &v1));
    let rules = add_note(&dir, "kitchen-rules.md", KITCHEN_RULES);
    replies.extend(stating_nothing_turns(family, &rules));
    let provider = fake_provider(replies);
    answered(
        &dir,
        &[
            "provider",
            "add",
            "fake",
            "--protocol",
            family,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    answered(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    answered(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
    for goal in [
        "Propose the entities and relations that it-notes.md states.",
        KITCHEN_GOAL,
    ] {
        let run = submit(
            &dir,
            &json!({
                "goal": goal,
                "acceptance": {},
                "config": {
                    "system": [], "tools": [], "max_class": "R2", "data_class": "INTERNAL",
                    "budgets": {"model_calls": 16, "tool_calls": 30, "total_tokens": 400000,
                                "max_output_tokens": 8000, "model_attempts": 1},
                    "skill": {"id": "delego/propose-relations"},
                    "model": {"provider": "fake", "model": FAKE_MODEL}
                }
            }),
        );
        let done = wait_for_run(&dir, &run, |body| {
            !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
        });
        assert_eq!(done["status"], "SUCCEEDED", "{done}");
    }

    let window = Desktop::open(&desktop, &dir);
    window.open_place("Library", "the Knowledge tab", || {
        window.select_tab("Knowledge")
    });
    let shown = window.wait_for(&[
        "From it-notes.md, version 1".to_string(),
        "Entities proposed to be one".to_string(),
    ]);

    // The document said to state nothing, once its list is opened, and the task that said so.
    let open_it = "Open the task that said so of kitchen-rules.md, version 1";
    assert!(!shown.contains(open_it), "closed at first: {shown}");
    window.press_when_shown(MAIN_WINDOW, "Said to state no relation: 1 document");
    let shown = window.wait_for(&[open_it.to_string()]);
    assert!(
        shown.contains("A task's model said so \u{b7} not verified"),
        "{shown}"
    );
    window.press_when_shown(MAIN_WINDOW, open_it);
    window.when_shown("the task that said so", || {
        window.text().contains(KITCHEN_GOAL)
    });
    window.open_place("Library", "the Knowledge tab", || {
        window.select_tab("Knowledge")
    });
    window.wait_for(&["From it-notes.md, version 1".to_string()]);

    // Two proposals ticked; "Not now" in the native confirmation leaves them waiting.
    for relation in [
        "FreightDesk RUNS_ON HFX-APP01",
        "FreightDesk RUNS_ON HFX-APP02",
    ] {
        window.when_shown(relation, || window.toggle(&format!("Choose {relation}")));
    }
    window.press_when_shown(MAIN_WINDOW, "Confirm 2\u{2026}");
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not changed: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    let review = answered(&dir, &["knowledge", "review"]);
    assert_eq!(review["proposals"].as_array().expect("proposals").len(), 3);

    // Confirmed: exactly those two, CONFIRMED, with the names the task gave their ends.
    window.press_when_shown(MAIN_WINDOW, "Confirm 2\u{2026}");
    window.confirm_change("Confirm 2");
    window.wait_for(&["2 relations confirmed.".to_string()]);
    for server in ["HFX-APP01", "HFX-APP02"] {
        let confirmed = relation_named(&dir, "FreightDesk", "RUNS_ON", server).expect("confirmed");
        assert_eq!(confirmed["tier"], "CONFIRMED", "{confirmed}");
        // Recorded as the person's, through the native confirmation.
        assert_eq!(
            confirmed["decided_by"], "desktop (native confirmation)",
            "{confirmed}"
        );
    }

    // Rejected, with no confirmation.
    window.press_when_shown(MAIN_WINDOW, "Reject Pallet RUNS_ON HFX-APP03");
    window.wait_for(&["Rejected: Pallet RUNS_ON HFX-APP03.".to_string()]);
    assert!(relation_named(&dir, "Pallet", "RUNS_ON", "HFX-APP03").is_none());
    // M9 T9.10, found live: recorded as the window's, never as a native confirmation nobody saw.
    assert_eq!(
        recorded(
            &dir,
            "SELECT decided_by FROM entity_relations WHERE status = 'REJECTED'"
        ),
        ["desktop"]
    );

    // A merge a task proposed, made natively; the other proposal rejected.
    window.press_when_shown(
        MAIN_WINDOW,
        "Merge Nordvik Hosting and Nordvik AS (SUPPLIER)\u{2026}",
    );
    window.confirm_change("Merge");
    window.wait_for(&["Merged: Nordvik AS is read as Nordvik Hosting.".to_string()]);
    window.press_when_shown(
        MAIN_WINDOW,
        "Reject the merge of Palisade Print and Palisade (SUPPLIER)",
    );
    window.wait_for(&[
        "The proposal to merge Palisade Print and Palisade (SUPPLIER) is rejected.".to_string(),
    ]);
    let review = answered(&dir, &["knowledge", "review"]);
    assert_eq!(review["proposals"], json!([]), "{review}");
    assert_eq!(review["merges"], json!([]), "{review}");
    assert_eq!(
        recorded(
            &dir,
            "SELECT status || ' by ' || decided_by FROM merge_proposals ORDER BY status"
        ),
        [
            "MERGED by desktop (native confirmation)",
            "REJECTED by desktop"
        ]
    );

    // The note's new version: the confirmed relations need a look, until "Still holds".
    add_it_note(&dir, IT_NOTE_V2);
    window.wait_for(&["it-notes.md, version 2 is newer".to_string()]);
    window.when_shown("the look's group", || window.toggle("Choose all"));
    window.press_when_shown(MAIN_WINDOW, "Still holds 2\u{2026}");
    window.confirm_change("Still holds");
    window.wait_for(&["2 relations still hold.".to_string()]);
    let review = answered(&dir, &["knowledge", "review"]);
    assert_eq!(review["to_look_at"], json!([]), "{review}");

    // FreightDesk's page: a relation corrected to an entity Delego records, natively.
    window.press_when_shown(MAIN_WINDOW, "Open FreightDesk");
    window.wait_for(&["Entity FreightDesk".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Correct FreightDesk RUNS_ON HFX-APP02\u{2026}");
    window.when_shown("the corrected end", || {
        window.choose_option("Your statement: SERVER", "HFX-APP03")
    });
    window.press_when_shown(MAIN_WINDOW, "Confirm my statement\u{2026}");
    window.confirm_change("Correct");
    window.wait_for(&["Corrected: your statement is confirmed.".to_string()]);
    let corrected = relation_named(&dir, "FreightDesk", "RUNS_ON", "HFX-APP03").expect("corrected");
    assert_eq!(corrected["tier"], "CONFIRMED", "{corrected}");
    assert_eq!(corrected["by_person"], true, "{corrected}");
    assert!(relation_named(&dir, "FreightDesk", "RUNS_ON", "HFX-APP02").is_none());

    // Nordvik Hosting's page: the merge undone, with no confirmation.
    window.press_when_shown(MAIN_WINDOW, "Back to the entities");
    window.press_when_shown(MAIN_WINDOW, "Open Nordvik Hosting");
    window.press_when_shown(MAIN_WINDOW, "Undo the merge of Nordvik AS");
    window
        .wait_for(&["The merge is undone: Nordvik AS is an entity of its own again.".to_string()]);
    let suppliers = answered(&dir, &["knowledge", "entities", "--kind", "SUPPLIER"])["entities"]
        .as_array()
        .expect("entities")
        .clone();
    assert!(
        suppliers.iter().all(|entity| entity["merged"] == json!([])),
        "{suppliers:?}"
    );
    assert_eq!(
        recorded(
            &dir,
            "SELECT merged_by || ', undone by ' || undone_by FROM entity_merges"
        ),
        ["desktop (native confirmation), undone by desktop"]
    );
}

/// The files the source test reads: a folder of a company's repository at its first commit.
fn company_files() -> Vec<delego_tools::connectors::FakeChange> {
    [
        ("docs/policy.md", "# Policy\n\nEvery invoice is approved.\n"),
        ("docs/notes.md", "FreightDesk runs on HFX-APP01.\n"),
        (
            "docs/servers.csv",
            "server,supplier\nHFX-APP01,Nordvik Hosting\n",
        ),
        ("elsewhere.md", "Not in the folder.\n"),
    ]
    .into_iter()
    .map(|(path, text)| repository_file(path, text))
    .collect()
}

fn repository_file(path: &str, text: &str) -> delego_tools::connectors::FakeChange {
    delego_tools::connectors::FakeChange::Write {
        path: path.to_string(),
        mode: "100644".to_string(),
        bytes: text.as_bytes().to_vec(),
    }
}

/// M9 T9.9 (gate Q27's part) in the real window: a source is added only in the native
/// confirmation, synced, and removed in Connections → Sources, against the fake repository.
/// What a sync changed is shown there and in Library → Documents by its source and path; the
/// table it changed waits in Library → Knowledge with the relations it was imported with, and is
/// imported again; a plan starts over the documents of the sync chosen for it; a routine that
/// syncs the source is made in Workflows and enabled in the native confirmation, and at its hour,
/// by Core's test clock, begins a sync with no task (T9.13); removing the source marks its
/// documents and writes nothing to the repository.
#[test]
fn t99_a_source_is_added_synced_and_removed_in_the_window() {
    let _one_window = one_window_at_a_time();
    let desktop = desktop_exe();
    frontend();
    let dir = fresh_dir("ui", "sources");
    let token = format!("ui-sources-token-{}", std::process::id());
    let remote = fake_repository(&token);
    remote.commit(&company_files());
    let api = remote.base_url();
    let _core = Core::start_with_env(&dir, &[("DELEGO_DEV_REPOSITORY_API", &api)]);
    let connector = answered(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let account = format!("ui-sources-{}", std::process::id());
    let added = answered(
        &dir,
        &[
            "account",
            "add",
            &account,
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("token name")
        .to_string();
    let _token = TestToken::store(&credential, &token);
    let schema = repository().join("fixtures").join("w5").join("schema.json");
    let schema = answered(
        &dir,
        &["knowledge", "schema", "add", schema.to_str().expect("path")],
    )["schema"]["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    answered(&dir, &["knowledge", "schema", "enable", &schema]);

    // Added only in the native confirmation: "Not now" adds nothing and reads nothing.
    let window = Desktop::open(&desktop, &dir);
    window.open_place("Connections", "the Sources tab", || {
        window.select_tab("Sources")
    });
    window.wait_for(&["No source yet.".to_string()]);
    window.press_when_shown(MAIN_WINDOW, "Add a source\u{2026}");
    window.when_shown("the source's name", || {
        window.fill("Source name", "Company")
    });
    window.when_shown("the folder", || window.fill("Folder", "docs"));
    window.when_shown("the class", || {
        window.choose_option_starting("Data class of its documents", "Internal (INTERNAL)")
    });
    window.press_when_shown(MAIN_WINDOW, "Add the source\u{2026}");
    window.when_shown("the confirmation", || {
        window.press(CHANGE_CONFIRMATION, NOT_NOW)
    });
    window.wait_for(&[
        "Not added: the change was not confirmed in the native window; nothing was changed"
            .to_string(),
    ]);
    assert_eq!(answered(&dir, &["source", "list"])["sources"], json!([]));
    assert_eq!(remote.requests().len(), 0, "nothing was read");
    window.press_when_shown(MAIN_WINDOW, "Add the source\u{2026}");
    window.confirm_change("Add Company");
    let ended = |number: u64| {
        until_ctl(&dir, &["source", "list"], |body| {
            let source = &body["sources"][0];
            (source["last_sync"]["number"] == number && source["last_sync"]["status"] == "COMPLETE")
                .then(|| source.clone())
        })
    };
    let source = ended(1);
    assert_eq!(source["folder"], "docs", "{source}");
    assert_eq!(source["data_class"], "INTERNAL", "{source}");
    window.wait_for(&[
        "Added Company. Its first sync started.".to_string(),
        "owner/repository, branch main, folder docs".to_string(),
    ]);
    line_shown(&window, "the first sync", |line| {
        line.starts_with("Sync 1: 3 new (")
    });

    // The table's relations are imported once; then the folder changes and is synced again.
    let source_id = source["sync_source_id"]
        .as_str()
        .expect("source")
        .to_string();
    let shown = answered(&dir, &["source", "show", &source_id]);
    let table = shown["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .find(|change| change["path"] == "servers.csv")
        .and_then(|change| change["source_id"].as_str())
        .expect("the table")
        .to_string();
    let maps = dir.join("supplied-by.map.json");
    std::fs::write(
        &maps,
        json!({"maps": [{
            "from": {"column": "server", "kind": "SERVER"},
            "to": {"column": "supplier", "kind": "SUPPLIER"},
            "relation": "SUPPLIED_BY",
        }]})
        .to_string(),
    )
    .expect("maps");
    answered(
        &dir,
        &["knowledge", "import", &table, maps.to_str().expect("path")],
    );
    remote.commit(&[
        repository_file(
            "docs/servers.csv",
            "server,supplier\nHFX-APP01,Nordvik Hosting\nHFX-APP02,Nordvik Hosting\n",
        ),
        repository_file("docs/contracts.md", "Acme's contract ends in 2027.\n"),
        delego_tools::connectors::FakeChange::Delete("docs/notes.md".to_string()),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Sync Company now");
    ended(2);
    line_shown(&window, "the second sync", |line| {
        line.starts_with("Sync 2: 1 new, 1 changed, 1 removed (")
    });
    window.press_when_shown(MAIN_WINDOW, "What the last sync of Company changed");
    window.wait_for(&[
        "3 documents now, and 1 removed.".to_string(),
        "contracts.md: new".to_string(),
        "servers.csv: changed, now version 2".to_string(),
        "notes.md: removed, no longer in its source".to_string(),
    ]);

    // Library → Documents names each one's source and path, and marks the removed one.
    window.open_place("Library", "the Documents tab", || {
        window.select_tab("Documents")
    });
    // A row's first cell is one line of the accessibility tree: what a screen reader says.
    line_shown(&window, "the changed document", |line| {
        line.starts_with("servers.csv ")
            && line.contains("Synced from the source Company: servers.csv \u{b7} not verified")
    });
    line_shown(&window, "the removed document", |line| {
        line.starts_with("notes.md ")
            && line.contains("Removed: no longer in its source (")
            && line.contains("Synced from the source Company: notes.md \u{b7} not verified")
    });
    assert!(
        !window.text().contains("Added through the inbox"),
        "a synced document is never said to come through the inbox"
    );

    // Library → Knowledge: the changed table waits with the relations it was imported with.
    window.when_shown("the Knowledge tab", || window.select_tab("Knowledge"));
    window.wait_for(&[
        "Tables changed since you imported them".to_string(),
        "Imported last as version 1, with: SERVER in column server SUPPLIED_BY SUPPLIER in \
         column supplier"
            .to_string(),
        "Synced from the source Company (servers.csv): content Delego cannot vouch for".to_string(),
        // The relation the first import made, in Core's tier, waits for a look too.
        "Rests on row 2 of servers.csv, version 1, of the source Company".to_string(),
        "Newer since: servers.csv, version 2, of the source Company".to_string(),
        "As a document states it \u{b7} INTERNAL".to_string(),
    ]);
    window.press_when_shown(MAIN_WINDOW, "Preview servers.csv, version 2");
    let import = "Import servers.csv, version 2\u{2026}";
    window.press_when_shown(MAIN_WINDOW, import);
    window.confirm_change("Import");
    until_ctl(&dir, &["knowledge", "review"], |body| {
        (body["imports"] == json!([])).then_some(())
    });
    assert_eq!(knowledge_relations(&dir).len(), 2);

    // Workflows: a plan over what a sync changed starts with the sync the person chooses.
    let plan_file = dir.join("plan.json");
    std::fs::write(
        &plan_file,
        json!({
            "name": "Read what changed",
            "steps": [{
                "key": "read", "agent_id": "delego/investigator",
                "goal": "Read the document your item names.",
                "config": {"data_class": "INTERNAL",
                           "budgets": {"model_calls": 2, "tool_calls": 2, "total_tokens": 100000,
                                       "max_output_tokens": 2000, "model_attempts": 1},
                           "model_script": [{"text": "Read."}]},
                "fan_out": {"items": [], "max_items": 4, "from_sync": true}
            }],
            "limits": {"model_calls": 20, "total_tokens": 900000, "rework_rounds": 0,
                       "deadline_ms": 3600000}
        })
        .to_string(),
    )
    .expect("plan");
    let plan =
        answered(&dir, &["plan", "add", plan_file.to_str().expect("path")])["plan"]["plan_id"]
            .as_str()
            .expect("plan")
            .to_string();
    let sync = answered(&dir, &["source", "show", &source_id])["syncs"][0]["sync_id"]
        .as_str()
        .expect("sync")
        .to_string();
    window.open_place("Workflows", "the plan's source", || {
        window.choose_option("Source to take documents from", "Company")
    });
    window.when_shown("the sync to take documents from", || {
        window.choose_option_starting(
            "Sync to take documents from",
            "Sync 2: 1 new, 1 changed, 1 removed (",
        )
    });
    window.press_when_shown(
        MAIN_WINDOW,
        "Approve and run \u{201c}Read what changed\u{201d}\u{2026}",
    );
    window.confirm_change("Run the plan");
    let run = until_ctl(&dir, &["plan", "show", &plan], |body| {
        let run = body["runs"].get(0)?.clone();
        ["SUCCEEDED", "WAITING", "STOPPED"]
            .contains(&run["status"].as_str().unwrap_or(""))
            .then_some(run)
    });
    assert_eq!(run["approved_by"], "desktop (native confirmation)", "{run}");
    let run_id = run["plan_run_id"].as_str().expect("plan run").to_string();
    let detail = answered(&dir, &["plan", "detail", &run_id]);
    let items = detail["run"]["steps"][0]["items"]
        .as_array()
        .expect("items");
    let given: Vec<(bool, &str)> = items
        .iter()
        .map(|item| {
            let text = item["text"].as_str().expect("item");
            (
                item["added_by"] == format!("sync:{sync}"),
                text.split(", source_id").next().expect("the document"),
            )
        })
        .collect();
    assert_eq!(
        given,
        [
            (true, "Document `contracts.md`, version 1"),
            (true, "Document `servers.csv`, version 2"),
        ],
        "{detail}"
    );

    // T9.13: a routine that syncs it, from the form of Workflows. No source is chosen for the
    // person, and what it saves names nothing of a task. Monday 11 Jan 2027, 08:00 in Brussels.
    set_clock(&dir, instant("2027-01-11T07:00:00Z"));
    window.press_when_shown(MAIN_WINDOW, "New routine\u{2026}");
    window.when_shown("what the routine does", || {
        window.select_tab("Sync a source")
    });
    window.when_shown("the source to sync", || {
        window.choose_option("Source to sync", "Company")
    });
    window.when_shown("the time zone", || {
        window.fill("Time zone (IANA, as Europe/Brussels)", "Europe/Brussels")
    });
    window.press_when_shown(MAIN_WINDOW, "Save as a draft");
    window.wait_for(&[
        "Saved as a draft: enable Weekly sync to let it run.".to_string(),
        "Every Monday at 09:00 (Europe/Brussels)".to_string(),
        "the source Company: owner/repository, branch main, folder docs".to_string(),
        "It is not tried again; the next firing syncs again.".to_string(),
    ]);
    let routine = until_ctl(&dir, &["routine", "list"], |body| {
        body["routines"][0]["routine_id"]
            .as_str()
            .map(str::to_string)
    });
    let (draft, _) = routine_shown(&dir, &routine);
    assert_eq!(draft["sync_source_id"], source_id.as_str(), "{draft}");
    assert_eq!(draft["agent_id"], "", "{draft}");
    assert_eq!(draft["goal"], "", "{draft}");
    assert_eq!(draft["missed"], "SKIP", "{draft}");
    window.press_when_shown(MAIN_WINDOW, "Enable \u{201c}Weekly sync\u{201d}\u{2026}");
    window.confirm_change("Let it sync");
    let enabled = until_ctl(&dir, &["routine", "show", &routine], |body| {
        let latest = body["versions"][0].clone();
        (latest["status"] == "ENABLED").then_some(latest)
    });
    assert_eq!(enabled["enabled_by"], "desktop (native confirmation)");
    remote.commit(&[repository_file(
        "docs/contracts.md",
        "Acme's contract ends in 2028.\n",
    )]);
    set_clock(&dir, instant("2027-01-11T08:00:01Z"));
    let synced = ended(3);
    assert_eq!(synced["last_sync"]["started_by"], "ROUTINE", "{synced}");
    assert_eq!(
        synced["last_sync"]["changes"],
        json!({"VERSION": 1}),
        "{synced}"
    );
    let (_, firings) = routine_shown(&dir, &routine);
    assert_eq!(firings.len(), 1, "{firings:?}");
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["sync_id"], synced["last_sync"]["sync_id"]);
    assert!(firings[0]["task_id"].is_null(), "{firings:?}");
    window.wait_for(&[
        "Ran on time".to_string(),
        "It began a sync: see the source in Connections, Sources.".to_string(),
    ]);

    // Removed: its documents are marked, and nothing was ever written to the repository.
    window.open_place("Connections", "the Sources tab", || {
        window.select_tab("Sources")
    });
    window.press_when_shown(MAIN_WINDOW, "Remove Company\u{2026}");
    window.press_when_shown(MAIN_WINDOW, "Remove the source");
    window.wait_for(&[
        "Removed Company: its 3 documents are marked as removed, and Delego reads the \
         repository for it no more."
            .to_string(),
        "No source yet.".to_string(),
    ]);
    assert_eq!(answered(&dir, &["source", "list"])["sources"], json!([]));
    assert_eq!(
        recorded(
            &dir,
            "SELECT added_by || ', removed by ' || removed_by FROM sync_sources"
        ),
        ["desktop (native confirmation), removed by desktop"]
    );
    let documents = answered(&dir, &["document", "list"]);
    for document in documents["documents"].as_array().expect("documents") {
        assert_eq!(document["synced_from"]["source"], "Company", "{document}");
        assert!(document["removed"]["reason"].is_string(), "{document}");
    }
    for request in remote.requests() {
        assert_eq!(request.method, "GET", "{}", request.path);
    }
}
