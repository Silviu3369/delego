//! Daily log files (M7 T7.9, architecture.md §18): each role writes `<name>-YYYY-MM-DD.log`, one
//! file per UTC day, so a day's log is deleted whole once it is older than the rule
//! ([`LOG_DAYS`]). Core's retention sweep deletes them; this module only names and writes them.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many days a log file is kept after its day (Silviu, 7 Dec 2026, T7.0).
pub const LOG_DAYS: i64 = 30;

const DAY_MS: i64 = 86_400_000;

/// The UTC day of `unix_ms`: whole days since 1970-01-01.
pub fn day_of(unix_ms: i64) -> i64 {
    unix_ms.div_euclid(DAY_MS)
}

/// The calendar date (year, month, day) of a UTC day (H. Hinnant's `civil_from_days`).
pub fn date_of(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    // `m` is 1..=12 and `d` 1..=31 by construction.
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// The UTC day of a calendar date (H. Hinnant's `days_from_civil`); `None` for a date that does
/// not exist, such as 30 February.
pub fn day_from_date(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (m, d) = (i64::from(month), i64::from(day));
    let y = if m <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (date_of(days) == (year, month, day)).then_some(days)
}

/// The file a role's log goes to on a UTC day: `<name>-YYYY-MM-DD.log`.
pub fn file_name(name: &str, day: i64) -> String {
    let (y, m, d) = date_of(day);
    format!("{name}-{y:04}-{m:02}-{d:02}.log")
}

/// The UTC day of a log file Delego wrote (`<name>-YYYY-MM-DD.log`, `name` lowercase letters,
/// digits and `-`); `None` for any other file, which retention never deletes.
pub fn day_of_file(file_name: &str) -> Option<i64> {
    let stem = file_name.strip_suffix(".log")?;
    // "-YYYY-MM-DD" is 11 ASCII characters at the end.
    let split = stem.len().checked_sub(11)?;
    let (name, date) = (stem.get(..split)?, stem.get(split..)?);
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let bytes = date.as_bytes();
    let shaped = bytes.len() == 11
        && bytes[0] == b'-'
        && bytes[5] == b'-'
        && bytes[8] == b'-'
        && [1, 2, 3, 4, 6, 7, 9, 10]
            .iter()
            .all(|&i| bytes[i].is_ascii_digit());
    if !plain || !shaped {
        return None;
    }
    let year: i64 = date.get(1..5)?.parse().ok()?;
    let month: u32 = date.get(6..8)?.parse().ok()?;
    let day: u32 = date.get(9..11)?.parse().ok()?;
    day_from_date(year, month, day)
}

/// Whether a log file of `file_day` is old enough to delete on `today` (both UTC days): more than
/// [`LOG_DAYS`] days before it.
pub fn log_expired(file_day: i64, today: i64) -> bool {
    today - file_day > LOG_DAYS
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// A role's log: each line goes, whole, to the file of the UTC day it is written on.
pub(crate) struct DailyFile {
    dir: PathBuf,
    name: String,
    /// The day's file, opened at its first line.
    open: Mutex<Option<(i64, File)>>,
}

impl DailyFile {
    pub(crate) fn new(dir: PathBuf, name: String) -> DailyFile {
        DailyFile {
            dir,
            name,
            open: Mutex::new(None),
        }
    }

    /// The file today's lines go to, opened (created) now: a bad folder fails at start-up.
    pub(crate) fn open_today(&self) -> io::Result<PathBuf> {
        let day = day_of(now_ms());
        let path = self.dir.join(file_name(&self.name, day));
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut open = self
            .open
            .lock()
            .map_err(|_| io::Error::other("the log file's lock"))?;
        *open = Some((day, file));
        Ok(path)
    }

    fn write_line(&self, line: &[u8]) -> io::Result<()> {
        let day = day_of(now_ms());
        let mut open = self
            .open
            .lock()
            .map_err(|_| io::Error::other("the log file's lock"))?;
        if !matches!(&*open, Some((current, _)) if *current == day) {
            let path = self.dir.join(file_name(&self.name, day));
            let file = OpenOptions::new().create(true).append(true).open(path)?;
            *open = Some((day, file));
        }
        match open.as_mut() {
            Some((_, file)) => file.write_all(line),
            None => Ok(()),
        }
    }
}

/// Writes one formatted line to a [`DailyFile`].
pub(crate) struct DailyWriter<'a>(&'a DailyFile);

impl Write for DailyWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write_line(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for DailyFile {
    type Writer = DailyWriter<'a>;

    fn make_writer(&'a self) -> DailyWriter<'a> {
        DailyWriter(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_days_agree() {
        assert_eq!(date_of(0), (1970, 1, 1));
        assert_eq!(day_from_date(1970, 1, 1), Some(0));
        assert_eq!(day_from_date(2000, 2, 29), Some(11_016));
        assert_eq!(day_from_date(2026, 12, 9), Some(20_796));
        assert_eq!(date_of(20_796), (2026, 12, 9));
        assert_eq!(date_of(-1), (1969, 12, 31));
        for day in -800..80_000 {
            let (y, m, d) = date_of(day);
            assert_eq!(day_from_date(y, m, d), Some(day), "{y}-{m}-{d}");
        }
        for (y, m, d) in [
            (2026, 2, 29),
            (2026, 2, 30),
            (2026, 4, 31),
            (2026, 13, 1),
            (2026, 0, 1),
        ] {
            assert_eq!(day_from_date(y, m, d), None, "{y}-{m}-{d}");
        }
        assert_eq!(day_of(1_796_774_400_000), 20_796);
        assert_eq!(day_of(1_796_774_399_999), 20_795);
    }

    #[test]
    fn only_a_log_file_delego_wrote_has_a_day() {
        assert_eq!(file_name("core", 20_796), "core-2026-12-09.log");
        assert_eq!(day_of_file("core-2026-12-09.log"), Some(20_796));
        assert_eq!(day_of_file("dev-fakes-2026-12-09.log"), Some(20_796));
        for other in [
            "core.log",
            "core-start.log",
            "core-2026-12-09.txt",
            "Core-2026-12-09.log",
            "-2026-12-09.log",
            "core-2026-02-30.log",
            "core-2026-1-09.log",
            "core-2026-12-9.log",
            "core_2026-12-09.log",
            "core-+026-12-09.log",
            "delego.db",
            "",
        ] {
            assert_eq!(day_of_file(other), None, "{other}");
        }
    }

    #[test]
    fn a_log_goes_after_more_than_thirty_days() {
        assert!(!log_expired(100, 100));
        assert!(!log_expired(100, 130));
        assert!(log_expired(100, 131));
    }
}
