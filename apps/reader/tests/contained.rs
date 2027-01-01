//! The reader itself, started as Delego starts it (gate Q30).
#![cfg(windows)]

use delego_domain::reading::{Answer, At, Format, Refusal, Why, check};
use delego_testkit::w7::{Extra, archive, one_page, pdf, simple, stream, w7_file};
use delego_win::reader::{Unread, read_document, remove_left_containers};
use miniz_oxide::deflate::compress_to_vec_zlib;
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
                happened: None,
                crowded: false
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
        (Format::Pdf, "contract-nordvik-hosting.pdf"),
        (Format::Pdf, "contract-merrow-systems.pdf"),
    ] {
        let file = w7_file("files", name);
        let outside = delego_reader::read(format, &file);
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

/// One line of very many bends, each of which stands for many straight ones: a small file, and more
/// memory than the reader has.
#[test]
fn q30_a_drawing_of_many_bends_is_refused_with_its_reason() {
    installed();
    let bends = |count: usize| {
        let bend = "0 700 90 700 9 9 c 0 9 90 700 400 700 c ";
        let words = "BT /F1 12 Tf 72 600 Td (belt) Tj ET";
        let content = format!("9 9 m {}S {words}", bend.repeat(count / 2));
        read_document(Format::Pdf, &simple(&content, Extra::default()))
    };
    assert_eq!(bends(1_000).expect("read").text(), "belt");
    let refusal = Refusal {
        why: Why::TooLarge,
        at: Some(At::Page(1)),
    };
    let unread = Unread {
        refusal,
        happened: None,
        crowded: false,
    };
    assert_eq!(bends(200_000), Err(unread));
}

/// A window with an outline of very many lines, each as high as the page: what is painted through it
/// is not followed line by line.
#[test]
fn q30_a_window_of_many_lines_is_not_followed_to_its_end() {
    installed();
    let lines = "580 700 l 30 90 l 9 400 l 100 30 l ".repeat(6_000);
    let content = format!(
        "q 9 9 m {lines}W n 0.5 g 0 0 612 792 re f Q 0 g BT /F1 12 Tf 72 600 Td (belt) Tj ET"
    );
    let read = read_document(Format::Pdf, &simple(&content, Extra::default()));
    assert_eq!(read.expect("read").text(), "belt");
}

/// A text of very many letters is small in the file, and would take more memory than the reader has.
#[test]
fn q30_a_very_long_text_is_refused_with_its_reason() {
    installed();
    let content = format!("BT /F1 1 Tf ({}) Tj ET", "a".repeat(62_000_000));
    let packed = compress_to_vec_zlib(content.as_bytes(), 1);
    let drawn = stream("/Filter /FlateDecode", &packed);
    let file = pdf(&one_page(drawn, Extra::default()), |_| String::new());
    let unread = read_document(Format::Pdf, &file).expect_err("too much");
    let refusal = Refusal {
        why: Why::TooLarge,
        at: Some(At::Page(1)),
    };
    assert_eq!((unread.refusal, unread.happened), (refusal, None));
}

/// A font whose letters are all the same drawing of very many boxes. The reader keeps what it knows
/// of each letter.
#[test]
fn q30_letters_drawn_of_very_much_are_refused_with_their_reason() {
    installed();
    let letters = |boxes: usize| {
        let codes = 0x41..=0x68_u32;
        let each = |write: &dyn Fn(u32) -> String| codes.clone().map(write).collect::<String>();
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << {} >> /Encoding << /Differences [65 {}] >> /FirstChar 65 /LastChar 104 /Widths [{}] /Resources << >> >>",
            each(&|code| format!("/uni{code:04X} 7 0 R ")),
            each(&|code| format!("/uni{code:04X} ")),
            each(&|_| "900 ".into()),
        );
        let shape = format!(
            "900 0 d0 9 9 700 700 re f {}",
            "9 9 1 1 re f ".repeat(boxes)
        );
        let extra = Extra {
            fonts: "/T 6 0 R",
            objects: vec![font.into_bytes(), stream("", shape.as_bytes())],
            ..Extra::default()
        };
        let text = each(&|code| format!("{code:02x}"));
        let content = format!("BT /T 9 Tf 72 600 Td <{text}> Tj ET");
        read_document(Format::Pdf, &simple(&content, extra))
    };
    let read = letters(100).expect("read");
    assert_eq!(read.text(), "ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefgh");
    let refusal = Refusal {
        why: Why::TooLarge,
        at: Some(At::Page(1)),
    };
    let unread = Unread {
        refusal,
        happened: None,
        crowded: false,
    };
    assert_eq!(letters(8_000), Err(unread));

    // One letter, that goes up and down very often.
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 7 0 R >> /Encoding << /Differences [65 /A] >> /FirstChar 65 /LastChar 65 /Widths [900] /Resources << >> >>";
    let shape = format!("900 0 d0 9 9 m {}f", "9 700 l 700 9 l ".repeat(15_000));
    let extra = Extra {
        fonts: "/T 6 0 R",
        objects: vec![font.into(), stream("", shape.as_bytes())],
        ..Extra::default()
    };
    let one = simple("BT /T 9 Tf 72 600 Td (A) Tj ET", extra);
    let unread = read_document(Format::Pdf, &one).expect_err("too much");
    assert_eq!((unread.refusal.why, unread.happened), (Why::TooLarge, None));
}

/// A program in the reader's place that ends and says nothing. It stands beside a copy of this
/// test, in a folder of their own.
#[test]
fn q30_a_reader_that_gives_no_answer_is_a_refusal_with_a_reason() {
    const IS_THE_COPY: &str = "DELEGO_TEST_NO_ANSWER";
    if std::env::var_os(IS_THE_COPY).is_none() {
        let own = std::env::current_exe().expect("this test's program");
        let silent = own.with_file_name("../examples/gives_no_answer.exe");
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let folder = folder.join(format!("no-answer-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let copy = folder.join("contained.exe");
        std::fs::copy(&own, &copy).expect("copied");
        std::fs::copy(silent, folder.join("delego-reader.exe"))
            .expect("cargo build -p delego-reader --examples makes it");
        let done = std::process::Command::new(copy)
            .arg("q30_a_reader_that_gives_no_answer_is_a_refusal_with_a_reason")
            .env(IS_THE_COPY, "1")
            .output()
            .expect("started");
        let said = String::from_utf8_lossy(&done.stdout);
        std::fs::remove_dir_all(&folder).expect("cleared away");
        assert!(done.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let unread = read_document(Format::Pdf, b"%PDF-1.7").expect_err("no answer");
    assert_eq!(unread.refusal.why, Why::ReaderFailed);
    assert_eq!(
        unread.happened.as_deref(),
        Some("it ended before it answered, with code 0x1")
    );
}

/// The reader itself says nothing when it is asked for what it does not know.
#[test]
fn q30_the_reader_asked_for_no_format_ends_without_a_word() {
    use std::process::{Command, Stdio};
    let mut reader = Command::new(env!("CARGO_BIN_EXE_delego-reader"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("started");
    let mut asks = reader.stdin.take().expect("its input");
    std::io::Write::write_all(&mut asks, &[9, 0, 0, 0, 0]).expect("asked");
    drop(asks);
    let done = reader.wait_with_output().expect("ended");
    assert_eq!((done.status.code(), done.stdout.len()), (Some(1), 0));
}

#[test]
fn what_other_readings_left_behind_is_looked_for() {
    remove_left_containers().expect("Windows lists this user's containers");
}
