//! Failpoints for recovery tests (M1 T1.6, architecture.md §19).
//!
//! A failpoint is a named spot in production code where a test can make the process abort, return
//! an error, or lose a response. They are active only in builds with the `failpoints` feature; in
//! any other build [`hit`] always returns [`Action::Continue`] and compiles to nothing. Release
//! builds never enable the feature (checked by the architecture test, gate Q7).
//!
//! Configuration, read on every hit: `DELEGO_FAILPOINTS="name=abort,other=error,third=drop"`.

/// The environment variable that configures failpoints.
pub const ENV: &str = "DELEGO_FAILPOINTS";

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
            "error" => Action::Error,
            "drop" => Action::DropResponse,
            _ => Action::Continue,
        };
    }
    Action::Continue
}

/// Checks failpoint `name`. Without the `failpoints` feature this is always `Continue`.
#[cfg(not(feature = "failpoints"))]
#[inline(always)]
pub fn hit(_name: &str) -> Action {
    Action::Continue
}
