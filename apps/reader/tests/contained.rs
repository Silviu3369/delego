//! The reader itself, started as Delego starts it (gate Q30).
#![cfg(windows)]

use delego_domain::reading::{Answer, Format, Refusal, Why, check};
use delego_testkit::w7::{archive, w7_file};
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

/// What the reader needs to read a file, its containment leaves it.
#[test]
fn q29_a_file_is_read_inside_the_containment_as_outside_it() {
    installed();
    for (format, name) in [
        (Format::Word, "process-dispatch.docx"),
        (Format::Word, "incident-0163.docx"),
        (Format::Excel, "inventory-servers.xlsx"),
    ] {
        let file = w7_file("files", name);
        let outside = delego_reader::read(format, &file).expect("a known format");
        let outside = check(format, &outside.to_bytes()).expect("Delego takes it");
        let inside = read_document(format, &file).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(Answer::Reading(inside), outside, "{name}");
    }
}

/// A file that unpacks to as much as any may, and one with as much text: the reader says that it is
/// too large before its memory ends.
#[test]
fn q30_a_file_that_unpacks_to_much_is_refused_with_its_reason() {
    installed();
    let word = |body: &str| {
        let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/d.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
        let links = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="d" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="d.xml"/></Relationships>"#;
        let document = format!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
        );
        archive(&[
            ("[Content_Types].xml".into(), types.into()),
            ("_rels/.rels".into(), links.into()),
            ("d.xml".into(), document.into()),
        ])
    };
    let text = |text: &str| word(&format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"));
    let short = read_document(Format::Word, &text("belt")).expect("read");
    assert_eq!(short.text(), "belt");
    let refused = read_document(Format::Word, &text(&"a".repeat(9 << 20))).expect_err("too much");
    assert_eq!(
        (refused.refusal.why, refused.happened),
        (Why::TooLarge, None)
    );
}

/// The reader does not know PDFs yet: it ends without an answer, which is one of the ways a reader
/// fails.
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
