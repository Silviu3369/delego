//! What `delego-reader` does with one file, apart from its input and output (ADR-037, 6 to 8).
//!
//! It is a library only for the reader's own program, its tests and its fuzz targets. No other
//! program of Delego may hold it: a test of their builds sees to that.
//!
//! Every file comes from a stranger. So nothing here believes what a file says of itself, nothing
//! outside the bytes given is ever opened, and a file ends as a whole reading or as a refusal with
//! its reason: a part that cannot be read is never passed over in silence.

mod colour;
mod gathered;
mod office;
mod order;
mod pdf;
mod raised;
mod seen;
mod symbols;

use delego_domain::reading::{At, Format, Refusal, Why, said};

/// Reads a file.
pub fn read(format: Format, file: &[u8]) -> said::Answer {
    let read = with_room(|| match format {
        Format::Pdf => pdf::read(file),
        Format::Word | Format::Excel => office::read(format, file),
    });
    match read {
        Ok(reading) => said::Answer::Reading(reading),
        Err(refusal) => said::Answer::Refused(refusal),
    }
}

/// How much room the functions that call one another have, in bytes. An element in another is read
/// by a function in another, up to the deepest an element may stand, and Windows ends a program
/// that needs more than it began with. Only what is used of it takes memory.
const ROOM: usize = 64 << 20;

/// Does the work on a thread with that much room, whatever the one who asks has left.
fn with_room<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new().stack_size(ROOM);
        let thread = thread.spawn_scoped(scope, work).expect("a thread");
        thread
            .join()
            .unwrap_or_else(|fault| std::panic::resume_unwind(fault))
    })
}

/// What a step of a reading gives: its value, or the reason the whole file is refused.
type Read<T> = Result<T, Refusal>;

fn refused(why: Why) -> Refusal {
    Refusal { why, at: None }
}

/// The refusal, standing `at` a place unless it already says where it stands.
fn standing(refusal: Refusal, at: At) -> Refusal {
    Refusal {
        at: refusal.at.or(Some(at)),
        ..refusal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_does_not_begin_as_its_format_is_not_its_format() {
        let not_its_format = said::Answer::Refused(refused(Why::NotItsFormat));
        assert_eq!(read(Format::Pdf, b"PK\x03\x04"), not_its_format);
        assert_eq!(read(Format::Word, b"\xD0\xCF\x11\xE0"), not_its_format);
        assert_eq!(read(Format::Word, b"%PDF-1.7"), not_its_format);
        assert_eq!(read(Format::Excel, b""), not_its_format);
        let damaged = said::Answer::Refused(refused(Why::Damaged));
        assert_eq!(read(Format::Pdf, b"%PDF-1.7"), damaged);
        assert_eq!(read(Format::Excel, b"PK\x03\x04"), damaged);
    }
}
