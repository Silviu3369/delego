//! The diagnostics file (M7 T7.11): what `ctl diagnostics --to <file>` and the desktop's "Save
//! diagnostics…" write. One JSON document: its format, a sentence that says what it holds, and
//! Core's `diagnostics.state` as it answered. The file holds only what Core answered, which is
//! facts and error kinds, never a log line, key, token, document content, payload, model text or
//! folder path.

use delego_protocol::DiagnosticsState;

/// The file's format.
pub const FORMAT: &str = "delego-diagnostics/1";

/// What the file says it holds, to whoever opens it.
pub const ABOUT: &str = "Delego's diagnostics, for whoever helps: versions, the database's \
     schema and size, stored files found missing or changed, backups, the last retention sweep, \
     the logs' size, and how many warnings and errors of each kind were logged in the last 7 \
     days. It holds no log line, key, token, document, task content or folder path.";

/// A file's name for diagnostics made at `at_ms`: `delego-diagnostics-<UTC>.json`.
pub fn file_name(at_ms: i64) -> String {
    let seconds = at_ms.div_euclid(1000);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // The civil date of a day count since 1970-01-01 (proleptic Gregorian calendar).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "delego-diagnostics-{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z.json",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The file's bytes: pretty JSON, ending with a line break.
pub fn file_bytes(state: &DiagnosticsState) -> Vec<u8> {
    let document = serde_json::json!({
        "format": FORMAT,
        "about": ABOUT,
        "diagnostics": state,
    });
    let mut bytes = serde_json::to_vec_pretty(&document).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_name_says_when_in_utc() {
        assert_eq!(
            file_name(1_765_360_800_000),
            "delego-diagnostics-20251210T100000Z.json"
        );
        assert_eq!(file_name(0), "delego-diagnostics-19700101T000000Z.json");
        assert_eq!(
            file_name(1_709_164_799_999),
            "delego-diagnostics-20240228T235959Z.json"
        );
    }
}
