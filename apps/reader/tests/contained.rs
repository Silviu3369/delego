//! The reader itself, started as Delego starts it (gate Q30).
#![cfg(windows)]

use delego_domain::reading::{Format, Refusal, Why};
use delego_win::reader::{Unread, read_document, remove_left_containers};
use std::path::Path;
use std::sync::OnceLock;

/// Puts the reader this build made beside this test's program, where Delego looks for it.
fn installed() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    INSTALLED.get_or_init(|| {
        let built = Path::new(env!("CARGO_BIN_EXE_delego-reader"));
        let name = built.file_name().expect("its name");
        let beside = std::env::current_exe()
            .expect("this test's program")
            .with_file_name(name);
        std::fs::copy(built, beside).expect("copied");
    });
}

#[test]
fn q30_the_reader_answers_from_inside_its_containment() {
    installed();
    for (format, file) in [
        (Format::Pdf, b"PK\x03\x04".as_slice()),
        (Format::Word, b"\xD0\xCF\x11\xE0".as_slice()),
        (Format::Excel, b"".as_slice()),
    ] {
        assert_eq!(
            read_document(format, file),
            Err(Unread {
                refusal: Refusal {
                    why: Why::NotItsFormat,
                    at: None
                },
                happened: None
            }),
            "{format:?}"
        );
    }
}

/// Until it knows a format (T10.6) the reader ends without an answer, which is one of the ways a
/// reader fails.
#[test]
fn q30_a_reader_that_gives_no_answer_is_a_refusal_with_a_reason() {
    installed();
    let unread = read_document(Format::Pdf, b"%PDF-1.7").expect_err("no answer yet");
    assert_eq!(unread.refusal.why, Why::ReaderFailed);
    assert_eq!(
        unread.happened.as_deref(),
        Some("it ended before it answered, with code 0x1")
    );
}

#[test]
fn what_other_readings_left_behind_is_looked_for() {
    remove_left_containers().expect("Windows lists this user's containers");
}
