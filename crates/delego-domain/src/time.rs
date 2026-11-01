//! Time as Delego stores it: UTC milliseconds since the Unix epoch (architecture.md §9).
//!
//! No code in a library crate reads the system clock. The current time comes from a [`Clock`]
//! that the caller injects, so tests control time and sleep/hibernate can be simulated.

/// A point in time: UTC milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    pub const fn from_unix_millis(millis: i64) -> Self {
        Timestamp(millis)
    }

    pub const fn unix_millis(self) -> i64 {
        self.0
    }

    /// `self + millis`, or `None` on overflow.
    pub const fn checked_add_millis(self, millis: i64) -> Option<Timestamp> {
        match self.0.checked_add(millis) {
            Some(sum) => Some(Timestamp(sum)),
            None => None,
        }
    }
}

/// The source of the current time. Injected; never read directly by library code.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_order_and_add() {
        let t = Timestamp::from_unix_millis(1_000);
        assert!(t < Timestamp::from_unix_millis(1_001));
        assert_eq!(
            t.checked_add_millis(500),
            Some(Timestamp::from_unix_millis(1_500))
        );
        assert_eq!(
            Timestamp::from_unix_millis(i64::MAX).checked_add_millis(1),
            None
        );
        assert_eq!(t.unix_millis(), 1_000);
    }
}
