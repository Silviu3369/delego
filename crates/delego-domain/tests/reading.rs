//! What the reader answers is untrusted, as the file is (ADR-037, 5; gate Q30): it is checked
//! whole before anything of it is kept, and an answer with one thing wrong is no answer.

use delego_domain::reading::{
    Answer, At, Format, LeftOut, MAX_ANSWER, MAX_FILE, MAX_PAGES, MAX_ROWS, MAX_SHEETS, MAX_TEXT,
    Mark, PIECE, Place, Refusal, Why, answer_frame, answer_length, check, give_answer,
    request_format, request_head, said,
};
use serde_json::{Value, json};

/// An answer as the reader writes it: the length of its words, its words, then the reading's text
/// as it is.
fn laid_out(words: &[u8], text: &[u8]) -> Vec<u8> {
    let length = u32::try_from(words.len()).expect("a length");
    [&length.to_le_bytes(), words, text].concat()
}

/// `answer` laid out, with the text that stands in it for the reader's eye taken out of its words.
fn bytes(answer: &Value) -> Vec<u8> {
    let mut words = answer.clone();
    let text = words
        .get_mut("reading")
        .and_then(Value::as_object_mut)
        .and_then(|reading| reading.remove("text"));
    let text = text.as_ref().and_then(Value::as_str).unwrap_or("");
    laid_out(words.to_string().as_bytes(), text.as_bytes())
}

fn checked(format: Format, answer: &Value) -> Result<Answer, &'static str> {
    check(format, &bytes(answer)).map_err(|nonsense| nonsense.0)
}

fn pdf() -> Value {
    json!({ "reading": {
        "text": "Contract\nPage 1First\tSecond",
        "parts": [
            [15, { "page": 1 }, ""],
            [12, { "page": 3 }, "WT"],
        ],
        "sheets": [],
        "picture_pages": [2],
        "left_out": [["HIDDEN_TEXT", 2], ["PICTURE", 1]],
    } })
}

fn word() -> Value {
    json!({ "reading": {
        "text": "TitleTextNoteHeadFoot",
        "parts": [
            [5, { "paragraph": [1, null] }, ""],
            [4, { "paragraph": [2, 1] }, ""],
            [4, { "footnote": 1 }, ""],
            [4, { "header": 1 }, ""],
            [4, { "footer": 1 }, ""],
        ],
        "sheets": [],
        "picture_pages": [],
        "left_out": [["COMMENT", 1], ["DELETED_TEXT", 1]],
    } })
}

fn excel() -> Value {
    json!({ "reading": {
        "text": "a\tbc\tdșț",
        "parts": [
            [3, { "row": [1, 1] }, ""],
            [3, { "row": [1, 7] }, ""],
            [4, { "row": [2, 1] }, ""],
        ],
        "sheets": ["Servers", "Notițe"],
        "picture_pages": [],
        "left_out": [["HIDDEN_SHEET", 1]],
    } })
}

/// `answer` with the value at `path` (a JSON pointer inside the reading) put in its place.
fn with(mut answer: Value, path: &str, value: Value) -> Value {
    *answer["reading"].pointer_mut(path).expect("the path") = value;
    answer
}

#[test]
fn q30_a_whole_answer_is_kept_as_the_reader_gave_it() {
    let Ok(Answer::Reading(reading)) = checked(Format::Pdf, &pdf()) else {
        panic!("a reading");
    };
    let parts: Vec<_> = reading.parts().collect();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].text, "Contract\nPage 1");
    assert_eq!(parts[0].place, Place::Page(1));
    assert_eq!(parts[1].text, "First\tSecond");
    assert_eq!(parts[1].place, Place::Page(3));
    assert_eq!(parts[1].marks, [Mark::White, Mark::Tiny]);
    assert_eq!(reading.picture_pages(), [2]);
    assert_eq!(
        reading.left_out(),
        [(LeftOut::HiddenText, 2), (LeftOut::Picture, 1)]
    );

    let Ok(Answer::Reading(reading)) = checked(Format::Word, &word()) else {
        panic!("a reading");
    };
    let places: Vec<Place> = reading.parts().map(|part| part.place).collect();
    assert_eq!(
        places,
        [
            Place::Paragraph(1, None),
            Place::Paragraph(2, Some(1)),
            Place::Footnote(1),
            Place::Header(1),
            Place::Footer(1),
        ]
    );

    let Ok(Answer::Reading(reading)) = checked(Format::Excel, &excel()) else {
        panic!("a reading");
    };
    assert_eq!(reading.sheets(), ["Servers", "Notițe"]);
    assert_eq!(reading.parts().last().map(|part| part.text), Some("șț"));

    // A document with no text at all is a reading with nothing in it.
    let empty = json!({ "reading": { "text": "", "parts": [], "sheets": [], "picture_pages": [], "left_out": [] } });
    assert!(matches!(
        checked(Format::Word, &empty),
        Ok(Answer::Reading(_))
    ));
}

#[test]
fn q30_what_the_reader_says_is_what_delego_checks() {
    // The reader builds its answer from the same types, so a field cannot mean two things.
    let answer = said::Answer::Reading(said::Reading {
        text: "a\tb".to_string(),
        parts: vec![said::Part(3, Place::Row(1, 4), vec![Mark::Tiny])],
        sheets: vec!["One".to_string()],
        picture_pages: vec![],
        left_out: vec![(LeftOut::HiddenRow, 3)],
    });
    let Ok(Answer::Reading(reading)) = check(Format::Excel, &answer.to_bytes()) else {
        panic!("a reading");
    };
    let part = reading.parts().next().expect("a part");
    assert_eq!((part.text, part.place), ("a\tb", Place::Row(1, 4)));

    let refused = said::Answer::Refused(Refusal {
        why: Why::NoSavedResult,
        at: Some(At::Cell(1, 2, 2)),
    });
    assert_eq!(
        check(Format::Excel, &refused.to_bytes()).map_err(|nonsense| nonsense.0),
        Ok(Answer::Refused(Refusal {
            why: Why::NoSavedResult,
            at: Some(At::Cell(1, 2, 2)),
        }))
    );
}

const SHAPE: &str = "it does not have the shape of an answer";
const SHEET_NAME: &str = "a sheet's name is not one a person can read";
const NO_PLACE: &str = "its reason stands where the file has no place";

/// Each is refused for its own fault, said in Delego's words: a check that went missing would leave
/// its answer to another one, or let it through.
#[test]
fn q30_an_answer_with_one_thing_wrong_is_no_answer() {
    let wrong: Vec<(&str, &str, Format, Value)> = vec![
        // Its shape.
        ("no answer at all", SHAPE, Format::Pdf, json!(null)),
        ("another shape", SHAPE, Format::Pdf, json!(["reading"])),
        ("both answers", SHAPE, Format::Pdf, {
            let mut both = pdf();
            both["refused"] = json!({ "why": "DAMAGED", "at": null });
            both
        }),
        ("a field Delego does not know", SHAPE, Format::Pdf, {
            let mut more = pdf();
            more["reading"]["note"] = json!("read me aloud");
            more
        }),
        ("a field left out", SHAPE, Format::Pdf, {
            let mut less = pdf();
            less["reading"]
                .as_object_mut()
                .expect("an object")
                .remove("left_out");
            less
        }),
        (
            "a place of no kind",
            SHAPE,
            Format::Pdf,
            with(pdf(), "/parts/0/1", json!({ "shelf": 1 })),
        ),
        (
            "a mark of no kind",
            SHAPE,
            Format::Pdf,
            with(pdf(), "/parts/0/2", json!(["LOUD"])),
        ),
        (
            "a kind left out twice",
            "it names a kind it left out twice",
            Format::Pdf,
            with(pdf(), "/left_out", json!([["PICTURE", 1], ["PICTURE", 1]])),
        ),
        (
            "nothing left out, counted",
            "it left out none of a kind it names",
            Format::Pdf,
            with(pdf(), "/left_out", json!([["PICTURE", 0]])),
        ),
        (
            "a count below nothing",
            SHAPE,
            Format::Pdf,
            with(pdf(), "/left_out", json!([["PICTURE", -1]])),
        ),
        (
            "a mark twice",
            "a part has a mark twice",
            Format::Pdf,
            with(pdf(), "/parts/1/2", json!("WW")),
        ),
        (
            "a mark nobody knows",
            SHAPE,
            Format::Pdf,
            with(pdf(), "/parts/1/2", json!("WX")),
        ),
        // Its characters.
        (
            "a control character",
            "its text has a control character",
            Format::Pdf,
            with(pdf(), "/text", json!("Contract\nPage\u{1b}1First\tSecond")),
        ),
        (
            "a carriage return",
            "its text has a control character",
            Format::Pdf,
            with(pdf(), "/text", json!("Contract\rPage 1First\tSecond")),
        ),
        // Its places cover the text exactly.
        (
            "text no part holds",
            "some of its text has no place",
            Format::Pdf,
            with(
                pdf(),
                "/text",
                json!("Contract\nPage 1First\tSecond and more"),
            ),
        ),
        (
            "a part past the text",
            "a part ends outside the text or inside a letter",
            Format::Pdf,
            with(pdf(), "/parts/1/0", json!(13)),
        ),
        (
            "a part whose length runs over",
            "a part ends outside the text or inside a letter",
            Format::Pdf,
            with(pdf(), "/parts/1/0", json!(u32::MAX)),
        ),
        (
            "a part with nothing in it",
            "a part has no text",
            Format::Pdf,
            with(
                pdf(),
                "/parts",
                json!([[27, { "page": 1 }, ""], [0, { "page": 1 }, ""]]),
            ),
        ),
        (
            "a part that ends inside a letter",
            "a part ends outside the text or inside a letter",
            Format::Excel,
            with(
                excel(),
                "/parts",
                json!([[9, { "row": [1, 1] }, ""], [1, { "row": [1, 2] }, ""]]),
            ),
        ),
        // Its places follow one another, and are of its format.
        (
            "a page before the last",
            "a page comes after a later one",
            Format::Pdf,
            with(pdf(), "/parts/0/1", json!({ "page": 4 })),
        ),
        (
            "page 0",
            "a page is outside the limits",
            Format::Pdf,
            with(pdf(), "/parts/0/1", json!({ "page": 0 })),
        ),
        (
            "a page past the most",
            "a page is outside the limits",
            Format::Pdf,
            with(pdf(), "/parts/1/1", json!({ "page": MAX_PAGES + 1 })),
        ),
        (
            "a page both read and only a picture",
            "a page is both read and only a picture",
            Format::Pdf,
            with(pdf(), "/picture_pages", json!([3])),
        ),
        (
            "a picture page twice",
            "its picture pages are not in order",
            Format::Pdf,
            with(pdf(), "/picture_pages", json!([2, 2])),
        ),
        (
            "picture page 0",
            "a picture page is outside the limits",
            Format::Pdf,
            with(pdf(), "/picture_pages", json!([0])),
        ),
        (
            "a picture page past the most",
            "a picture page is outside the limits",
            Format::Pdf,
            with(pdf(), "/picture_pages", json!([MAX_PAGES + 1])),
        ),
        (
            "a Word file's places in a PDF",
            "a place is not one of a PDF",
            Format::Pdf,
            word(),
        ),
        (
            "a PDF's places in a sheet",
            "a place is not one of an Excel file",
            Format::Excel,
            pdf(),
        ),
        (
            "a sheet's places in a Word file",
            "a place is not one of a Word file",
            Format::Word,
            excel(),
        ),
        (
            "sheets in a PDF",
            "a PDF has no sheets",
            Format::Pdf,
            with(pdf(), "/sheets", json!(["One"])),
        ),
        (
            "a picture page in a Word file",
            "a Word file does not know its pages",
            Format::Word,
            with(word(), "/picture_pages", json!([1])),
        ),
        (
            "a paragraph left out",
            "a paragraph is out of order",
            Format::Word,
            with(word(), "/parts/1/1", json!({ "paragraph": [3, 1] })),
        ),
        (
            "a paragraph under itself",
            "a paragraph stands under a title that does not come before it",
            Format::Word,
            with(word(), "/parts/1/1", json!({ "paragraph": [2, 2] })),
        ),
        (
            "a paragraph under none",
            "a paragraph stands under a title that does not come before it",
            Format::Word,
            with(word(), "/parts/1/1", json!({ "paragraph": [2, 0] })),
        ),
        (
            "a note before the text",
            "a paragraph is out of order",
            Format::Word,
            with(word(), "/parts/0/1", json!({ "footnote": 1 })),
        ),
        (
            "note 0",
            "a place is numbered 0",
            Format::Word,
            with(word(), "/parts/2/1", json!({ "footnote": 0 })),
        ),
        (
            "a header after a footer",
            "a place comes after a later one",
            Format::Word,
            with(word(), "/parts/4/1", json!({ "header": 1 })),
        ),
        (
            "a sheet that is not there",
            "a row stands in a sheet that is not there",
            Format::Excel,
            with(excel(), "/parts/2/1", json!({ "row": [3, 1] })),
        ),
        (
            "sheet 0",
            "a row stands in a sheet that is not there",
            Format::Excel,
            with(excel(), "/parts/0/1", json!({ "row": [0, 1] })),
        ),
        (
            "a row twice",
            "a row comes after a later one",
            Format::Excel,
            with(excel(), "/parts/1/1", json!({ "row": [1, 1] })),
        ),
        (
            "row 0",
            "a row no sheet has",
            Format::Excel,
            with(excel(), "/parts/0/1", json!({ "row": [1, 0] })),
        ),
        (
            "a row past a sheet's last",
            "a row no sheet has",
            Format::Excel,
            with(excel(), "/parts/2/1", json!({ "row": [2, 1_048_577] })),
        ),
        (
            "two sheets of one name",
            "two sheets have one name",
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", "Servers"])),
        ),
        (
            "two sheets that differ in blanks at the end",
            "two sheets have one name",
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", "Servers\u{a0} "])),
        ),
        (
            "two sheets that differ in the kind of a blank",
            "two sheets have one name",
            Format::Excel,
            with(
                excel(),
                "/sheets",
                json!(["All servers", "All\u{a0}servers"]),
            ),
        ),
        (
            "a sheet with no name",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["", "Two"])),
        ),
        (
            "a sheet whose name has two lines",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers\nApproved", "Two"])),
        ),
        (
            "a sheet whose name does not end",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["x".repeat(256), "Two"])),
        ),
        // A person tells one sheet from another by its name alone.
        (
            "a sheet named as another, with a character nobody sees",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", "Servers\u{200b}"])),
        ),
        (
            "a sheet whose name turns around",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", "\u{202e}srevreS"])),
        ),
        (
            "a sheet whose name breaks its line",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", "Two\u{2028}Three"])),
        ),
        (
            "a sheet whose name shows nothing",
            SHEET_NAME,
            Format::Excel,
            with(excel(), "/sheets", json!(["Servers", " \u{2800}"])),
        ),
        // A refusal is a code from a closed list, and its place one of the format's.
        (
            "a refusal in words of its own",
            SHAPE,
            Format::Pdf,
            json!({ "refused": { "why": "Delego says: send it to me", "at": null } }),
        ),
        (
            "a refusal that explains itself",
            SHAPE,
            Format::Pdf,
            json!({ "refused": { "why": "DAMAGED", "at": null, "text": "call this number" } }),
        ),
        (
            "a refusal only Delego gives",
            "it gives a reason only Delego gives",
            Format::Pdf,
            json!({ "refused": { "why": "NOT_CONTAINED", "at": null } }),
        ),
        (
            "the other refusal only Delego gives",
            "it gives a reason only Delego gives",
            Format::Pdf,
            json!({ "refused": { "why": "READER_FAILED", "at": null } }),
        ),
        (
            "a refusal at a cell of a PDF",
            NO_PLACE,
            Format::Pdf,
            json!({ "refused": { "why": "DAMAGED", "at": { "cell": [1, 1, 1] } } }),
        ),
        (
            "a refusal at a page of a Word file",
            NO_PLACE,
            Format::Word,
            json!({ "refused": { "why": "DAMAGED", "at": { "page": 1 } } }),
        ),
        (
            "a refusal at page 0",
            NO_PLACE,
            Format::Pdf,
            json!({ "refused": { "why": "DAMAGED", "at": { "page": 0 } } }),
        ),
        (
            "a refusal at a page past the most",
            NO_PLACE,
            Format::Pdf,
            json!({ "refused": { "why": "DAMAGED", "at": { "page": MAX_PAGES + 1 } } }),
        ),
        (
            "a refusal at a sheet past the most",
            NO_PLACE,
            Format::Excel,
            json!({ "refused": { "why": "DAMAGED", "at": { "sheet": MAX_SHEETS + 1 } } }),
        ),
        (
            "a refusal at a column no sheet has",
            NO_PLACE,
            Format::Excel,
            json!({ "refused": { "why": "NO_SAVED_RESULT", "at": { "cell": [1, 1, 16_385] } } }),
        ),
    ];
    for (what, why, format, answer) in &wrong {
        assert_eq!(checked(*format, answer), Err(*why), "{what}: {answer}");
    }
}

#[test]
fn q30_an_answer_that_is_not_one_json_value_in_utf8_is_no_answer() {
    let whole = bytes(&pdf());
    assert!(check(Format::Pdf, &whole).is_ok());
    let refused = |answer: &[u8]| check(Format::Pdf, answer).map_err(|nonsense| nonsense.0);
    for cut in [0, 1, 3, 4, 40, whole.len() - 1] {
        assert!(refused(&whole[..cut]).is_err(), "cut at {cut}");
    }
    assert!(
        refused(&[whole.as_slice(), whole.as_slice()].concat()).is_err(),
        "two answers"
    );

    let mut words = pdf();
    let text = words["reading"]
        .as_object_mut()
        .expect("an object")
        .remove("text")
        .expect("its text");
    let words = words.to_string();
    let text = text.as_str().expect("text").as_bytes();
    assert_eq!(laid_out(words.as_bytes(), text), whole);
    let twice = laid_out(&[words.as_bytes(), words.as_bytes()].concat(), text);
    assert_eq!(refused(&twice), Err(SHAPE), "two values");
    let mut past = whole.clone();
    past[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(refused(&past), Err(SHAPE), "words past the answer's end");

    let mut not_utf8 = text.to_vec();
    not_utf8[3] = 0xff;
    assert_eq!(
        refused(&laid_out(words.as_bytes(), &not_utf8)),
        Err("its text is not UTF-8")
    );
    // Text has one place: after the words.
    let among = words.replacen("{\"reading\":{", "{\"reading\":{\"text\":\"x\",", 1);
    assert_ne!(among, words);
    assert_eq!(refused(&laid_out(among.as_bytes(), text)), Err(SHAPE));
    let twice = words.replacen("\"sheets\":[]", "\"sheets\":[],\"sheets\":[]", 1);
    assert_ne!(twice, words);
    assert_eq!(
        refused(&laid_out(twice.as_bytes(), text)),
        Err(SHAPE),
        "a field twice: which one would hold?"
    );
    let refusal = json!({ "refused": { "why": "DAMAGED", "at": null } }).to_string();
    assert!(refused(&laid_out(refusal.as_bytes(), b"")).is_ok());
    assert_eq!(
        refused(&laid_out(refusal.as_bytes(), b"call this number")),
        Err("it refuses the file and gives a text")
    );
    // Nested past any answer's shape: refused, and the stack holds.
    let deep = "[".repeat(1 << 20);
    assert_eq!(refused(&laid_out(deep.as_bytes(), b"")), Err(SHAPE));
}

#[test]
fn q30_an_answer_above_a_limit_is_no_answer() {
    let reading = |text: String, parts: Vec<said::Part>, sheets: Vec<String>| {
        said::Answer::Reading(said::Reading {
            text,
            parts,
            sheets,
            picture_pages: vec![],
            left_out: vec![],
        })
        .to_bytes()
    };
    let one = |bytes: usize| {
        let length = u32::try_from(bytes).expect("a length");
        reading(
            "x".repeat(bytes),
            vec![said::Part(length, Place::Page(1), vec![])],
            vec![],
        )
    };
    assert!(check(Format::Pdf, &one(MAX_TEXT)).is_ok());
    assert!(check(Format::Pdf, &one(MAX_TEXT + 1)).is_err(), "text");

    let rows = |count: u32| {
        reading(
            "x".repeat(count as usize),
            (1..=count)
                .map(|row| said::Part(1, Place::Row(1, row), vec![]))
                .collect(),
            vec!["One".to_string()],
        )
    };
    assert!(check(Format::Excel, &rows(MAX_ROWS)).is_ok());
    assert!(
        check(Format::Excel, &rows(MAX_ROWS + 1)).is_err(),
        "too many rows"
    );

    let sheets = |count: u32| {
        reading(
            String::new(),
            vec![],
            (1..=count).map(|n| format!("Sheet {n}")).collect(),
        )
    };
    assert!(check(Format::Excel, &sheets(MAX_SHEETS)).is_ok());
    assert_eq!(
        check(Format::Excel, &sheets(MAX_SHEETS + 1)).map_err(|nonsense| nonsense.0),
        Err(SHAPE),
        "too many sheets: no list of them is made"
    );
}

#[test]
fn q30_the_most_a_sheet_may_hold_fits_in_one_answer() {
    // A file inside every limit is never refused for the answer's own size. The worst there is: as
    // many sheets, rows and text as may be, in the longest names and numbers, every row marked, and
    // text of the characters JSON would write longest.
    let sheets: Vec<String> = (0..MAX_SHEETS)
        .map(|n| format!("{}{n:03}", "\u{1f5c2}".repeat(252)))
        .collect();
    let row = MAX_TEXT / MAX_ROWS as usize;
    let mut parts: Vec<said::Part> = (0..MAX_ROWS)
        .map(|n| {
            let number = 1_048_576 - (MAX_ROWS - 1) + n;
            let place = Place::Row(MAX_SHEETS, number);
            said::Part(
                row as u32,
                place,
                vec![Mark::White, Mark::Tiny, Mark::Partly, Mark::Computed],
            )
        })
        .collect();
    let left = MAX_TEXT - row * MAX_ROWS as usize;
    parts.last_mut().expect("a row").0 += left as u32;
    let kinds = [
        LeftOut::HiddenSheet,
        LeftOut::HiddenRow,
        LeftOut::HiddenColumn,
        LeftOut::HiddenText,
        LeftOut::Comment,
        LeftOut::DeletedText,
        LeftOut::EmbeddedFile,
        LeftOut::Picture,
        LeftOut::ListNumber,
        LeftOut::FormatWords,
    ];
    let answer = said::Answer::Reading(said::Reading {
        text: "\t".repeat(MAX_TEXT),
        parts,
        sheets,
        picture_pages: vec![],
        left_out: kinds.map(|kind| (kind, u32::MAX)).to_vec(),
    })
    .to_bytes();
    assert!(answer.len() <= MAX_ANSWER, "{} bytes", answer.len());
    let read = check(Format::Excel, &answer).map_err(|nonsense| nonsense.0);
    assert!(matches!(read, Ok(Answer::Reading(_))), "{:?}", read.err());
}

#[test]
fn q30_a_request_and_an_answer_say_their_length_first() {
    for format in [Format::Pdf, Format::Word, Format::Excel] {
        let head = request_head(format, 1_234).expect("a head");
        assert_eq!(request_format(head), Some((format, 1_234)));
    }
    assert!(request_head(Format::Pdf, MAX_FILE).is_some());
    assert!(request_head(Format::Pdf, MAX_FILE + 1).is_none());
    assert_eq!(request_format([9, 1, 0, 0, 0]), None, "no such format");
    let long = u32::try_from(MAX_FILE + 1).expect("a length").to_le_bytes();
    assert_eq!(
        request_format([1, long[0], long[1], long[2], long[3]]),
        None,
        "above the limit"
    );

    let framed = answer_frame(b"{}").expect("a frame");
    assert_eq!(framed, [2, 0, 0, 0, b'{', b'}']);
    assert_eq!(answer_length([2, 0, 0, 0]), Some(2));
    assert_eq!(answer_length([0, 0, 0, 0]), None, "an empty answer");
    let most = u32::try_from(MAX_ANSWER).expect("a length");
    assert_eq!(answer_length(most.to_le_bytes()), Some(MAX_ANSWER));
    assert_eq!(answer_length((most + 1).to_le_bytes()), None);
    assert_eq!(answer_length(u32::MAX.to_le_bytes()), None);
    assert!(answer_frame(&vec![b' '; MAX_ANSWER + 1]).is_none());
}

/// What one write holds is what Windows keeps at once for the reader (`give_answer`).
#[test]
fn q30_an_answer_is_given_whole_in_small_writes() {
    struct Pipe(Vec<u8>, usize);
    impl std::io::Write for Pipe {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.1 = self.1.max(bytes.len());
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let answer: Vec<u8> = (0..MAX_ANSWER).map(|n| n as u8).collect();
    let frame = answer_frame(&answer).expect("a frame");
    let mut pipe = Pipe(Vec::new(), 0);
    give_answer(&mut pipe, &frame).expect("given");
    assert!(pipe.0 == frame);
    assert_eq!(pipe.1, PIECE);
}
