//! `delego-verify <bundle folder>` (M7 T7.10; gate Q21): checks a run bundle with nothing else of
//! Delego installed, and says whether it verifies or the first thing that does not.
//!
//! Exit codes: 0 the bundle verifies; 1 it does not; 2 the command was not used as above.

use delego_bundle::{Verified, verify};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: delego-verify <bundle folder>\n\nChecks a Delego run bundle (\"Export \
                     proof…\" on a task's page, or `ctl run export`) with nothing else installed:\n\
                     its event chains, its manifest's heads, its payloads and its artifacts.";

/// A UTC time as `YYYY-MM-DD HH:MM:SS UTC`, from Unix milliseconds (the civil calendar from a day
/// count, as in Howard Hinnant's `civil_from_days`).
fn utc_text(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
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
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn report(verified: &Verified) -> String {
    let mut lines = vec![
        "The bundle verifies.".to_string(),
        format!(
            "  run {}: {}, data class {}; exported {} by Delego {}",
            verified.run_id,
            verified.run_status,
            verified.data_class,
            utc_text(verified.exported_at_ms),
            verified.delego_version
        ),
    ];
    for stream in &verified.streams {
        lines.push(format!(
            "  {} ({}): {} events, head seq {} hash {}; {} payloads in the bundle, {} deleted \
             under retention, {} left out",
            stream.folder.words(),
            stream.stream_id,
            stream.events,
            stream.head_seq,
            stream.head_hash,
            stream.payloads,
            stream.deleted,
            stream.left_out
        ));
    }
    lines.push(format!(
        "  {} outputs, each matching its SHA-256 and the run's write receipt that names it; every \
         output a receipt names is in the bundle",
        verified.artifacts
    ));
    lines.join("\n")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if folder == "--help" || folder == "-h" {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let folder = Path::new(folder);
    if !folder.is_dir() {
        eprintln!(
            "`{}` is not a folder\n\n{USAGE}",
            shown(&folder.display().to_string())
        );
        return ExitCode::from(2);
    }
    match verify(folder) {
        Ok(verified) => {
            println!("{}", shown(&report(&verified)));
            ExitCode::SUCCESS
        }
        Err(problem) => {
            println!(
                "The bundle does not verify: {}",
                shown(&problem.to_string())
            );
            ExitCode::from(1)
        }
    }
}

/// `text` with every control character but a line break, and every invisible formatting
/// character, written as `\u{..}` (independent reviews, finding 6 and the second's finding 3): a
/// bundle's manifest and file names come from whoever made the bundle, and a terminal must show
/// what they say, never act on escape sequences hidden in them, nor show `SUCCEEDED` for a word
/// that only looks like it.
fn shown(text: &str) -> String {
    text.chars()
        .map(|c| {
            if (c.is_control() && c != '\n') || invisible(c) {
                c.escape_unicode().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Unicode's default-ignorable characters and its bidirectional controls: they change how text
/// looks, or are not seen at all.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::{shown, utc_text};

    #[test]
    fn control_characters_are_shown_not_sent_to_the_terminal() {
        assert_eq!(
            shown("format `\u{1b}[2Jdelego`\r\nnext\tline\n"),
            "format `\\u{1b}[2Jdelego`\\u{d}\nnext\\u{9}line\n"
        );
        assert_eq!(shown("The bundle verifies."), "The bundle verifies.");
        // A word that only looks like another is shown as it is.
        assert_eq!(shown("SUCCEEDED\u{200B}"), "SUCCEEDED\\u{200b}");
        assert_eq!(shown("\u{202E}DEDEECCUS"), "\\u{202e}DEDEECCUS");
        assert_eq!(shown("Q3 raport, ü ț 漢"), "Q3 raport, ü ț 漢");
    }

    #[test]
    fn a_time_is_written_in_utc() {
        assert_eq!(utc_text(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc_text(951_782_400_000), "2000-02-29 00:00:00 UTC");
        assert_eq!(utc_text(1_796_860_799_999), "2026-12-09 23:59:59 UTC");
    }
}
