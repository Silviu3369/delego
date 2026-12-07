//! Failpoints for recovery tests (M1 T1.6, architecture.md §19).
//!
//! A failpoint is a named spot in production code where a test can make the process abort, return
//! an error, or lose a response. They are active only in builds with the `failpoints` feature; in
//! any other build [`hit`] always returns [`Action::Continue`] and compiles to nothing. Release
//! builds never enable the feature (checked by the architecture test, gate Q7).
//!
//! Configuration, read on every hit: `DELEGO_FAILPOINTS="name=abort,other=error,third=drop"`.
//!
//! `abort-once` aborts only the first time the failpoint is hit across processes: the hit is
//! marked by a file `<name>.hit` in the directory named by `DELEGO_FAILPOINTS_STATE`, written
//! and synced before the abort. A supervised process restarted after the crash then passes the
//! same point (recovery tests, gate Q1). Without that directory, `abort-once` does nothing.
//!
//! `wait` holds the step (M7 T7.3): it writes `<name>.reached` in the same directory, then waits
//! while a file `<name>.wait` is there, so a test can act while a step is half done and let it go
//! by deleting that file. Without that directory, `wait` does nothing.

/// The environment variable that configures failpoints.
pub const ENV: &str = "DELEGO_FAILPOINTS";

/// The directory where `abort-once` marks the failpoints already hit.
pub const STATE_ENV: &str = "DELEGO_FAILPOINTS_STATE";

/// What the code at a failpoint must do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Carry on normally.
    Continue,
    /// Behave as if the step failed with an error.
    Error,
    /// Behave as if the response of the step was lost.
    DropResponse,
}

/// Checks failpoint `name`. With `abort` configured, the process aborts here and never returns.
#[cfg(feature = "failpoints")]
pub fn hit(name: &str) -> Action {
    let Ok(config) = std::env::var(ENV) else {
        return Action::Continue;
    };
    for entry in config.split(',') {
        let Some((point, action)) = entry.trim().split_once('=') else {
            continue;
        };
        if point.trim() != name {
            continue;
        }
        return match action.trim() {
            "abort" => std::process::abort(),
            "abort-once" => abort_once(name),
            "wait" => wait_while_held(name),
            "error" => Action::Error,
            "drop" => Action::DropResponse,
            _ => Action::Continue,
        };
    }
    Action::Continue
}

/// Marks `name` as hit and aborts, unless it was hit before.
#[cfg(feature = "failpoints")]
fn abort_once(name: &str) -> Action {
    let Some(dir) = std::env::var_os(STATE_ENV) else {
        return Action::Continue;
    };
    let marker = std::path::Path::new(&dir).join(format!("{name}.hit"));
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)
        .and_then(|file| file.sync_all());
    match created {
        Ok(()) => std::process::abort(),
        // Already hit (or the directory is unusable): carry on.
        Err(_) => Action::Continue,
    }
}

/// Marks `name` as reached and waits while `<name>.wait` exists, looking every 20 ms.
#[cfg(feature = "failpoints")]
fn wait_while_held(name: &str) -> Action {
    let Some(dir) = std::env::var_os(STATE_ENV) else {
        return Action::Continue;
    };
    let dir = std::path::Path::new(&dir);
    let _ = std::fs::write(dir.join(format!("{name}.reached")), b"");
    while dir.join(format!("{name}.wait")).exists() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Action::Continue
}

/// Checks failpoint `name`. Without the `failpoints` feature this is always `Continue`.
#[cfg(not(feature = "failpoints"))]
#[inline(always)]
pub fn hit(_name: &str) -> Action {
    Action::Continue
}
