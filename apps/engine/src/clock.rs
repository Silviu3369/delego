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

/// The file of the backups' test clock in the data directory (development builds only).
#[cfg(feature = "dev-fakes")]
pub const DEV_BACKUP_CLOCK_FILE: &str = "dev-backup-clock";

/// The time backups are made and found due by (M7 T7.3), in UTC milliseconds: the system clock.
/// A development build with `dev-fakes` reads it instead from the file `dev-backup-clock` in the
/// data directory when that file holds a number, so the backup tests can move a day ahead; a
/// release build never reads the file. A clock of its own, not the routines' (`dev-clock`): a
/// routine test that moves its clock makes no backup.
pub fn backup_now(data: &Path) -> i64 {
    #[cfg(feature = "dev-fakes")]
    if let Some(ms) = std::fs::read_to_string(data.join(DEV_BACKUP_CLOCK_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
    {
        return ms;
    }
    #[cfg(not(feature = "dev-fakes"))]
    let _ = data;
    SystemClock.now().unix_millis()
}

/// The file of retention's test clock in the data directory (development builds only).
#[cfg(feature = "dev-fakes")]
pub const DEV_RETENTION_CLOCK_FILE: &str = "dev-retention-clock";

/// The time retention sweeps by (M7 T7.9), in UTC milliseconds: the system clock. A development
/// build with `dev-fakes` reads it instead from the file `dev-retention-clock` in the data
/// directory when that file holds a number, so the retention tests can move 91 days ahead; a
/// release build never reads the file. A clock of its own: moving the routines' or the backups'
/// clock deletes nothing.
pub fn retention_now(data: &Path) -> i64 {
    #[cfg(feature = "dev-fakes")]
    if let Some(ms) = std::fs::read_to_string(data.join(DEV_RETENTION_CLOCK_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
    {
        return ms;
    }
    #[cfg(not(feature = "dev-fakes"))]
    let _ = data;
    SystemClock.now().unix_millis()
}
