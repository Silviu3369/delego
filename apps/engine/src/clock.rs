//! The system clock. Library crates never read it; the binary injects it (domain `Clock`).

use delego_domain::{Clock, Timestamp};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        Timestamp::from_unix_millis(millis)
    }
}

/// The file of the routines' test clock in the data directory (development builds only).
#[cfg(feature = "dev-fakes")]
pub const DEV_CLOCK_FILE: &str = "dev-clock";

/// The time routines fire by (M5 T5.9), in UTC milliseconds: the system clock. A development
/// build with `dev-fakes` reads it instead from the file `dev-clock` in the data directory when
/// that file holds a number, so the routine tests (gate Q14) can move time; a release build
/// never reads the file.
pub fn routine_now(data: &Path) -> i64 {
    #[cfg(feature = "dev-fakes")]
    if let Some(ms) = std::fs::read_to_string(data.join(DEV_CLOCK_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
    {
        return ms;
    }
    #[cfg(not(feature = "dev-fakes"))]
    let _ = data;
    SystemClock.now().unix_millis()
}
