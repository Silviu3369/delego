//! Core and the reader of PDF, Word and Excel files (gate Q30, ADR-037).
#![cfg(windows)]

mod common;

use common::{Core, ctl_ok, fresh_dir};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A container as a Delego that was ended during a reading leaves it: made under a reader's name
/// by a program that has ended since. PowerShell is that program, since only `delego-win` may
/// call Windows itself. While the `Child` lives, Windows gives its id to no other program, for
/// which the container would look to be in use.
fn left_behind() -> (Child, PathBuf) {
    let script = r#"
$ErrorActionPreference = 'Stop'
$name = 'delego.reader.' + $PID + '.' + [guid]::NewGuid().ToString('N')
$call = '[DllImport("userenv.dll", CharSet = CharSet.Unicode)] public static extern int CreateAppContainerProfile(string name, string display, string about, IntPtr capabilities, uint count, out IntPtr sid);'
Add-Type -Namespace Test -Name Userenv -MemberDefinition $call
$sid = [IntPtr]::Zero
$result = [Test.Userenv]::CreateAppContainerProfile($name, $name, $name, [IntPtr]::Zero, 0, [ref]$sid)
if ($result -ne 0) { throw "0x{0:X8}" -f $result }
$name
"#;
    let mut program = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("PowerShell");
    let mut name = String::new();
    BufReader::new(program.stdout.take().expect("its output"))
        .read_line(&mut name)
        .expect("a line");
    let name = name.trim();
    let ended = program.wait().expect("ended");
    assert!(
        ended.success() && name.starts_with("delego.reader."),
        "{name}: {ended}"
    );
    let local = std::env::var_os("LOCALAPPDATA").expect("the person's folder");
    let folder = PathBuf::from(local).join("Packages").join(name);
    (program, folder)
}

#[test]
fn q30_core_deletes_a_container_left_behind_when_it_starts() {
    let (ended, folder) = left_behind();
    assert!(folder.is_dir(), "Windows makes a folder with a container");
    let dir = fresh_dir("reader", "left_behind");
    let core = Core::start(&dir);
    ctl_ok(&dir, &["health"]);
    // Core answers without waiting for it.
    let started = Instant::now();
    while folder.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "still there: {}",
            core.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(ended);
}
