//! Which runs the worker drives now (M5 T5.19, external audit F3; Silviu, 21 Nov 2026).
//!
//! The worker drives several runs at once, each as its own task, so a run in a long model or
//! tool call no longer holds up the others. Two lanes:
//! - **runs:** at most [`RUNS_AT_ONCE`] runs doing their work (model and tool calls);
//! - **checks:** reconciling a run whose outcome is unknown, and closing a run whose
//!   cancellation was asked for. Neither calls a model, so they never wait behind the runs, and
//!   have room of their own, [`CHECKS_AT_ONCE`].
//!
//! Invariant: a run is driven by at most one task of this worker at a time, whatever its lane.
//! Between workers, the run's lease does the same (`delego_ledger::claim` takes only a free or
//! expired lease); this keeps a worker from even asking for a lease it already holds.
//!
//! A run whose drive failed waits before it is driven again ([`Backoff`]).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Runs driven at once, in the runs lane.
pub const RUNS_AT_ONCE: usize = 4;

/// Reconciliations and closings of cancelled runs at once, in the checks lane.
pub const CHECKS_AT_ONCE: usize = 4;

/// Where a run is driven.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// The run's own work: its model and tool calls.
    Runs,
    /// Reconciliation, or closing a run whose cancellation was asked for.
    Checks,
}

impl Lane {
    fn room(self) -> usize {
        match self {
            Lane::Runs => RUNS_AT_ONCE,
            Lane::Checks => CHECKS_AT_ONCE,
        }
    }
}

/// The runs this worker drives now, each with its lane.
#[derive(Debug, Default)]
pub struct Lanes {
    driving: BTreeMap<String, Lane>,
}

impl Lanes {
    /// Takes `run` into `lane`: true only if no task drives it now and the lane has room. The
    /// caller then drives it and calls [`Lanes::finish`] when done.
    pub fn start(&mut self, run: &str, lane: Lane) -> bool {
        if self.driving.contains_key(run) {
            return false;
        }
        let used = self
            .driving
            .values()
            .filter(|driven| **driven == lane)
            .count();
        if used >= lane.room() {
            return false;
        }
        self.driving.insert(run.to_string(), lane);
        true
    }

    /// `run` is no longer driven.
    pub fn finish(&mut self, run: &str) {
        self.driving.remove(run);
    }

    /// How many runs `lane` drives now.
    #[cfg(test)]
    fn in_lane(&self, lane: Lane) -> usize {
        self.driving
            .values()
            .filter(|driven| **driven == lane)
            .count()
    }
}

/// The pause before a run whose drive failed is driven again; it doubles at each failure in a
/// row, up to [`BACKOFF_MAX`].
pub const BACKOFF_FIRST: Duration = Duration::from_secs(1);

/// The longest pause before a run whose drives keep failing is driven again.
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Why a run is driven. Each has its own pause after it failed (tenth independent review,
/// 30 Nov 2026): closing a cancelled run never waits out the pause its failed work built up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    /// The run's own work: its model and tool calls.
    Work,
    /// Reconciling an outcome that is unknown.
    Reconcile,
    /// Closing a run whose cancellation was asked for.
    Close,
}

impl Purpose {
    /// Where a drive for this purpose goes: a run's work in the runs lane; reconciling and
    /// closing, which call no model, in the checks lane (eleventh independent review: the
    /// purpose is given, and the lane follows from it).
    pub fn lane(self) -> Lane {
        match self {
            Purpose::Work => Lane::Runs,
            Purpose::Reconcile | Purpose::Close => Lane::Checks,
        }
    }
}

/// When a run whose drive failed may be driven again for the same purpose (ninth independent
/// review, 30 Nov 2026). Invariant: a drive that fails (the store cannot be read, its tools
/// cannot be read) is tried again after a pause that doubles at each failure in a row, from
/// [`BACKOFF_FIRST`] to [`BACKOFF_MAX`], never at once: a cause that does not pass costs a
/// bounded number of drives, and so of lease events and log lines, a minute. A drive that ends
/// well forgets its failures. Another purpose has its own pause, so a run whose work keeps
/// failing is closed at once when its cancellation is asked for.
#[derive(Debug, Default)]
pub struct Backoff {
    /// For each run and purpose whose last drive failed: its failures in a row, and when it may
    /// be driven again.
    failed: BTreeMap<(String, Purpose), (u32, Instant)>,
}

impl Backoff {
    /// Whether `run` may be driven for `purpose` at `now`.
    pub fn allows(&self, run: &str, purpose: Purpose, now: Instant) -> bool {
        self.failed
            .get(&(run.to_string(), purpose))
            .is_none_or(|(_, next)| now >= *next)
    }

    /// `run`'s drive for `purpose` ended at `now`, `well` or not.
    pub fn ended(&mut self, run: &str, purpose: Purpose, well: bool, now: Instant) {
        // A run not driven for long after its pause is no longer to be driven (it ended).
        self.failed
            .retain(|_, (_, next)| now.saturating_duration_since(*next) < BACKOFF_MAX * 10);
        let key = (run.to_string(), purpose);
        if well {
            self.failed.remove(&key);
            return;
        }
        let failures = self
            .failed
            .get(&key)
            .map_or(0, |(failures, _)| *failures)
            .saturating_add(1);
        self.failed.insert(key, (failures, now + pause(failures)));
    }
}

/// The pause after `failures` drives of a run failed in a row.
fn pause(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    BACKOFF_FIRST
        .saturating_mul(1u32 << doublings)
        .min(BACKOFF_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ninth independent review, 30 Nov 2026 (finding 2): a run whose drive keeps failing is
    /// driven at most six times in its first minute and once a minute after that, looked at
    /// every second; a drive that ends well forgets the failures.
    #[test]
    fn a_run_whose_drive_keeps_failing_is_driven_again_after_pauses_that_grow_to_a_minute() {
        let start = Instant::now();
        let mut backoff = Backoff::default();
        let mut drives = Vec::new();
        for second in 0..300u64 {
            let now = start + Duration::from_secs(second);
            if backoff.allows("r1", Purpose::Work, now) {
                drives.push(second);
                backoff.ended("r1", Purpose::Work, false, now);
            }
        }
        assert_eq!(drives[..6], [0, 1, 3, 7, 15, 31]);
        assert_eq!(drives[6..], [63, 123, 183, 243]);
        // Another run is not held by r1's failures.
        assert!(backoff.allows("r2", Purpose::Work, start));
        // A drive that ends well: driven again at the next look.
        let later = start + Duration::from_secs(303);
        assert!(backoff.allows("r1", Purpose::Work, later));
        backoff.ended("r1", Purpose::Work, true, later);
        assert!(backoff.allows("r1", Purpose::Work, later));
        backoff.ended("r1", Purpose::Work, false, later);
        assert!(!backoff.allows("r1", Purpose::Work, later));
        assert!(
            backoff.allows("r1", Purpose::Work, later + BACKOFF_FIRST),
            "counted afresh"
        );
    }

    #[test]
    fn work_goes_in_the_runs_lane_and_reconciling_and_closing_in_the_checks_lane() {
        assert_eq!(Purpose::Work.lane(), Lane::Runs);
        assert_eq!(Purpose::Reconcile.lane(), Lane::Checks);
        assert_eq!(Purpose::Close.lane(), Lane::Checks);
    }

    /// Tenth independent review, 30 Nov 2026 (finding 2): a run whose work keeps failing is
    /// closed at once when its cancellation is asked for, and reconciled when due; a close that
    /// fails waits its own pause.
    #[test]
    fn closing_or_reconciling_a_run_never_waits_out_its_failed_works_pause() {
        let start = Instant::now();
        let mut backoff = Backoff::default();
        for second in [0u64, 1, 3, 7] {
            let at = start + Duration::from_secs(second);
            backoff.ended("r1", Purpose::Work, false, at);
        }
        let now = start + Duration::from_secs(8);
        assert!(!backoff.allows("r1", Purpose::Work, now), "a pause of 8 s");
        assert!(backoff.allows("r1", Purpose::Close, now));
        assert!(backoff.allows("r1", Purpose::Reconcile, now));
        backoff.ended("r1", Purpose::Close, false, now);
        assert!(!backoff.allows("r1", Purpose::Close, now));
        assert!(backoff.allows("r1", Purpose::Close, now + BACKOFF_FIRST));
    }

    #[test]
    fn a_run_driven_now_is_never_started_again_in_either_lane() {
        let mut lanes = Lanes::default();
        assert!(lanes.start("r1", Lane::Runs));
        assert!(!lanes.start("r1", Lane::Runs));
        assert!(!lanes.start("r1", Lane::Checks));
        lanes.finish("r1");
        assert!(lanes.start("r1", Lane::Checks));
        assert!(!lanes.start("r1", Lane::Runs));
    }

    #[test]
    fn at_most_four_runs_at_once_and_a_finished_one_makes_room() {
        let mut lanes = Lanes::default();
        for n in 0..RUNS_AT_ONCE {
            assert!(lanes.start(&format!("r{n}"), Lane::Runs), "r{n}");
        }
        assert!(!lanes.start("r-next", Lane::Runs), "the fifth waits");
        assert_eq!(lanes.in_lane(Lane::Runs), 4);
        lanes.finish("r2");
        assert!(lanes.start("r-next", Lane::Runs));
        assert!(!lanes.start("r-last", Lane::Runs));
    }

    #[test]
    fn checks_have_room_of_their_own_when_every_run_is_busy() {
        let mut lanes = Lanes::default();
        for n in 0..RUNS_AT_ONCE {
            assert!(lanes.start(&format!("r{n}"), Lane::Runs));
        }
        for n in 0..CHECKS_AT_ONCE {
            assert!(lanes.start(&format!("c{n}"), Lane::Checks), "c{n}");
        }
        assert!(!lanes.start("c-next", Lane::Checks));
        assert_eq!(
            (lanes.in_lane(Lane::Runs), lanes.in_lane(Lane::Checks)),
            (4, 4)
        );
    }
}
