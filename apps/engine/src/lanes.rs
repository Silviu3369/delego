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

use std::collections::BTreeMap;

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

#[cfg(test)]
mod tests {
    use super::*;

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
