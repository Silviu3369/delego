//! Reading a PDF, Word or Excel file (ADR-037, 3 to 5). [`read_document`] is the only function
//! that starts the reader, and it always closes it in; a test sees that nothing else in Delego
//! names the program. What the reader answers is checked here, so a caller never holds an answer
//! nobody checked.

use crate::contained::{self, Limits, NoAnswer};
use delego_domain::reading::{Answer, Format, MAX_FILE, Reading, Refusal, Why, check};
use std::io;
use std::time::Duration;

/// The reader's program, installed beside this one and of the same version.
pub const PROGRAM: &str = "delego-reader.exe";

/// What one reading may use (ADR-037, 3 and 5).
const LIMITS: Limits = Limits {
    memory: 512 << 20,
    processor: Duration::from_secs(30),
    clock: Duration::from_secs(60),
};

/// A file that was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    /// The reason, from the closed list. Delego writes the sentence the person sees.
    pub refusal: Refusal,
    /// For Delego's log, when the reason is Delego's own: what happened, in Delego's words. It
    /// holds nothing of the file, of the reader's answer or of a path.
    pub happened: Option<String>,
    /// Windows held much more of the whole computer's memory while it was read, which another
    /// program may have brought about: read once more with no other reading beside it, it may
    /// be read.
    pub crowded: bool,
}

fn unread(why: Why, happened: String) -> Unread {
    Unread {
        refusal: Refusal { why, at: None },
        happened: Some(happened),
        crowded: false,
    }
}

/// Reads `file` in a process of its own that can reach none of the person's files, and that has
/// been ended when this returns. It blocks for as long as that takes, at most about a minute.
/// Nothing is taken from one that Windows could not clear away within 5 s.
///
/// When a part of the containment cannot be made, nothing is read: [`Why::NotContained`]. No
/// setting changes that.
pub fn read_document(format: Format, file: &[u8]) -> Result<Reading, Unread> {
    if file.len() > MAX_FILE {
        return Err(Unread {
            refusal: Refusal {
                why: Why::TooLarge,
                at: None,
            },
            happened: None,
            crowded: false,
        });
    }
    let program = std::env::current_exe()
        .map_err(|error| unread(Why::NotContained, format!("this program's place: {error}")))?
        .with_file_name(PROGRAM);
    let answer = contained::run(&program, format, file, &LIMITS).map_err(|none| match none {
        NoAnswer::NotContained(happened) => unread(Why::NotContained, happened),
        NoAnswer::Failed(happened) => unread(Why::ReaderFailed, happened),
        NoAnswer::Crowded(happened) => Unread {
            crowded: true,
            ..unread(Why::ReaderFailed, happened)
        },
    })?;
    checked(format, &answer)
}

fn checked(format: Format, answer: &[u8]) -> Result<Reading, Unread> {
    match check(format, answer) {
        Ok(Answer::Reading(reading)) => Ok(reading),
        Ok(Answer::Refused(refusal)) => Err(Unread {
            refusal,
            happened: None,
            crowded: false,
        }),
        Err(nonsense) => Err(unread(
            Why::ReaderFailed,
            format!("it answered what is no answer: {}", nonsense.0),
        )),
    }
}

/// Deletes the containers of readers whose Delego ended before it could. Core calls it once, when
/// it starts. Answers how many there were.
pub fn remove_left_containers() -> io::Result<usize> {
    contained::remove_left_behind()
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::reading::Place;

    #[test]
    fn a_file_above_the_limit_is_refused_before_anything_starts() {
        assert_eq!(
            read_document(Format::Pdf, &vec![0; MAX_FILE + 1]),
            Err(Unread {
                refusal: Refusal {
                    why: Why::TooLarge,
                    at: None
                },
                happened: None,
                crowded: false
            })
        );
    }

    #[test]
    fn q30_an_answer_that_does_not_pass_is_the_readers_failure_in_delegos_words() {
        let answer = |words: &str, text: &str| {
            let length = u32::try_from(words.len()).expect("a length");
            [&length.to_le_bytes(), words.as_bytes(), text.as_bytes()].concat()
        };
        let reading = checked(
            Format::Pdf,
            &answer(
                r#"{"reading":{"parts":[[4,{"page":2},""]],"sheets":[],"picture_pages":[],"left_out":[]}}"#,
                "Page",
            ),
        )
        .expect("a reading");
        assert_eq!(
            reading.parts().next().map(|part| part.place),
            Some(Place::Page(2))
        );

        let refused = checked(
            Format::Pdf,
            &answer(r#"{"refused":{"why":"PASSWORD","at":null}}"#, ""),
        )
        .expect_err("a refusal");
        assert_eq!(refused.refusal.why, Why::Password);
        assert_eq!(refused.happened, None);

        let nonsense = checked(
            Format::Pdf,
            &answer(
                r#"{"refused":{"why":"CALL +40 700 000 000","at":null}}"#,
                "",
            ),
        )
        .expect_err("nonsense");
        assert_eq!(nonsense.refusal.why, Why::ReaderFailed);
        let happened = nonsense.happened.expect("what happened");
        assert!(!happened.contains("CALL"), "{happened}");
    }
}
