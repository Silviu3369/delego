//! `delego-reader`: reads one PDF, Word or Excel file and ends (ADR-037).
//!
//! It is given a format and a file's bytes on its input, and answers once on its output, in the
//! words of `delego_domain::reading`. Delego starts it closed in: it can open no file of the
//! person's, no socket and no other program, and Delego checks whatever it says. So it needs no
//! caution of its own beyond an honest answer; a fault here ends this process and nothing more.
//!
//! It knows no format yet (T10.6): it answers for a file whose first bytes are not its format's,
//! and gives no answer for any other, which Delego says as "the reader failed on this file".

use delego_domain::reading::{
    Format, Refusal, Why, answer_frame, give_answer, request_format, said,
};
use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    match read_one() {
        Some(()) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

/// One file in, one answer out. `None` when there is no answer to give.
fn read_one() -> Option<()> {
    let (format, file) = request(&mut std::io::stdin().lock())?;
    let frame = framed(&answer(format, &file)?)?;
    give_answer(&mut std::io::stdout().lock(), &frame).ok()
}

/// The answer inside its frame. One that is longer than any answer may be is of a file with more
/// than Delego takes, and is said so.
fn framed(answer: &said::Answer) -> Option<Vec<u8>> {
    answer_frame(&answer.to_bytes()).or_else(|| {
        let too_large = said::Answer::Refused(Refusal {
            why: Why::TooLarge,
            at: None,
        });
        answer_frame(&too_large.to_bytes())
    })
}

fn request(input: &mut impl Read) -> Option<(Format, Vec<u8>)> {
    let mut head = [0u8; 5];
    input.read_exact(&mut head).ok()?;
    let (format, length) = request_format(head)?;
    let mut file = vec![0u8; length];
    input.read_exact(&mut file).ok()?;
    Some((format, file))
}

fn answer(format: Format, file: &[u8]) -> Option<said::Answer> {
    let first: &[u8] = match format {
        Format::Pdf => b"%PDF-",
        // A Word or Excel file is an archive of its parts.
        Format::Word | Format::Excel => b"PK",
    };
    (!file.starts_with(first)).then_some(said::Answer::Refused(Refusal {
        why: Why::NotItsFormat,
        at: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::reading::Place;

    #[test]
    fn a_request_is_taken_whole_or_not_at_all() {
        let whole = [&[1, 3, 0, 0, 0], b"abc".as_slice()].concat();
        assert_eq!(
            request(&mut whole.as_slice()),
            Some((Format::Pdf, b"abc".to_vec()))
        );
        assert_eq!(request(&mut &whole[..7]), None, "cut short");
        assert_eq!(request(&mut &whole[..4]), None, "no head");
        assert_eq!(request(&mut [9, 0, 0, 0, 0].as_slice()), None, "no format");
    }

    #[test]
    fn an_answer_too_long_to_give_says_the_file_is_too_large() {
        let short = said::Answer::Refused(Refusal {
            why: Why::Damaged,
            at: None,
        });
        assert_eq!(framed(&short), answer_frame(&short.to_bytes()));
        // A Word file of a letter a paragraph: its text is short, and its places are not.
        let paragraphs = 600_000;
        let long = said::Answer::Reading(said::Reading {
            text: "x".repeat(paragraphs as usize),
            parts: (1..=paragraphs)
                .map(|n| said::Part(1, Place::Paragraph(n, None), vec![]))
                .collect(),
            sheets: vec![],
            picture_pages: vec![],
            left_out: vec![],
        });
        let too_large = said::Answer::Refused(Refusal {
            why: Why::TooLarge,
            at: None,
        });
        assert_eq!(framed(&long), answer_frame(&too_large.to_bytes()));
    }

    #[test]
    fn a_file_that_does_not_begin_as_its_format_is_not_its_format() {
        let refused = Some(said::Answer::Refused(Refusal {
            why: Why::NotItsFormat,
            at: None,
        }));
        assert_eq!(answer(Format::Pdf, b"PK\x03\x04"), refused);
        assert_eq!(answer(Format::Word, b"\xD0\xCF\x11\xE0"), refused);
        assert_eq!(answer(Format::Excel, b""), refused);
        assert_eq!(answer(Format::Pdf, b"%PDF-1.7"), None);
        assert_eq!(answer(Format::Excel, b"PK\x03\x04"), None);
    }
}
