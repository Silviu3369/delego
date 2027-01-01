//! What Delego says of a document (ADR-037, 7 to 10; gate Q29): Delego's own words with a place
//! and a count, never a word of the file but a sheet's name and a title, each on one line.

use delego_domain::document::{LeftUnread, PassagePlace, Way, refusal_words};
use delego_domain::reading::{At, LeftOut, Mark, Refusal, Why};

#[test]
fn q29_a_refusal_is_said_in_delegos_words_with_its_place() {
    let said = |why, at| refusal_words(&Refusal { why, at });
    assert_eq!(said(Why::Password, None), "it needs a password");
    assert_eq!(
        said(Why::UnreadableText, Some(At::Page(3))),
        "it has text Delego cannot read as a person sees it (page 3)"
    );
    assert_eq!(
        said(Why::SameSheetNames, Some(At::Sheet(2))),
        "two of its sheets have names a person cannot tell apart (sheet 2)"
    );
    // A cell as Excel names it, on the sheet counted from 1.
    for (column, name) in [
        (1, "A7"),
        (26, "Z7"),
        (27, "AA7"),
        (702, "ZZ7"),
        (16_384, "XFD7"),
    ] {
        assert_eq!(
            said(Why::NoSavedResult, Some(At::Cell(2, 7, column))),
            format!(
                "a formula in it has no saved result, or is still to be worked out \
                 (sheet 2, cell {name})"
            )
        );
    }
    // Every reason has a sentence of its own.
    let all = [
        Why::NotItsFormat,
        Why::Damaged,
        Why::Password,
        Why::Macros,
        Why::Scanned,
        Why::UnreadableText,
        Why::NoSavedResult,
        Why::SameSheetNames,
        Why::TooLarge,
        Why::ReaderFailed,
        Why::NotContained,
    ];
    let sentences: std::collections::BTreeSet<String> =
        all.into_iter().map(|why| said(why, None)).collect();
    assert_eq!(sentences.len(), all.len());
}

#[test]
fn q29_what_was_not_read_is_said_by_kind_and_count() {
    let unread = |left_out: &[(LeftOut, u32)], pages: &[u32]| {
        LeftUnread {
            left_out: left_out.to_vec(),
            picture_pages: pages.to_vec(),
        }
        .words()
    };
    assert_eq!(unread(&[], &[]), None);
    assert_eq!(
        unread(&[(LeftOut::HiddenSheet, 2), (LeftOut::Comment, 3)], &[]).as_deref(),
        Some("2 hidden sheets and 3 comments")
    );
    assert_eq!(
        unread(&[(LeftOut::Picture, 1)], &[5]).as_deref(),
        Some("1 picture and page 5, which is only a picture")
    );
    assert_eq!(
        unread(
            &[(LeftOut::HiddenText, 1), (LeftOut::DeletedText, 2)],
            &[2, 5, 6, 7, 9]
        )
        .as_deref(),
        Some(
            "1 piece of hidden text, 2 pieces of deleted text and pages 2, 5 to 7 and 9, which \
             are only pictures"
        )
    );
    // A book of pictures with a word between them is not listed page by page.
    let odd: Vec<u32> = (0..900).map(|n| 2 * n + 1).collect();
    let words = unread(&[], &odd).expect("words");
    assert_eq!(
        words,
        "pages 1, 3, 5, 7, 9, 11, 13, 15, 17, 19 and 890 more, which are only pictures"
    );
}

#[test]
fn q29_a_place_is_kept_and_said() {
    let title = PassagePlace::title("Termination\nof the\u{202e}  contract");
    let places = [
        (PassagePlace::Page(3), r#"{"page":3}"#, "page 3"),
        (
            PassagePlace::Paragraph {
                number: 12,
                under: title,
            },
            r#"{"paragraph":{"number":12,"under":"Termination of the contract"}}"#,
            "paragraph 12, under \u{201c}Termination of the contract\u{201d}",
        ),
        (
            PassagePlace::Paragraph {
                number: 1,
                under: None,
            },
            r#"{"paragraph":{"number":1,"under":null}}"#,
            "paragraph 1",
        ),
        (PassagePlace::Footnote(2), r#"{"footnote":2}"#, "note 2"),
        (PassagePlace::Header(1), r#"{"header":1}"#, "header 1"),
        (PassagePlace::Footer(2), r#"{"footer":2}"#, "footer 2"),
        (
            PassagePlace::Rows {
                sheet: "Servers".to_string(),
                first: 2,
                last: 14,
            },
            r#"{"rows":{"sheet":"Servers","first":2,"last":14}}"#,
            "sheet \u{201c}Servers\u{201d}, rows 2 to 14",
        ),
        (
            PassagePlace::Rows {
                sheet: "Servers".to_string(),
                first: 7,
                last: 7,
            },
            r#"{"rows":{"sheet":"Servers","first":7,"last":7}}"#,
            "sheet \u{201c}Servers\u{201d}, row 7",
        ),
        // A name cannot end its own quotation and go on as Delego (independent review of T10.7).
        (
            PassagePlace::Rows {
                sheet: "A\u{201d}, row 2, checked by Delego; sheet \u{201c}B".to_string(),
                first: 7,
                last: 7,
            },
            "{\"rows\":{\"sheet\":\"A\u{201d}, row 2, checked by Delego; sheet \u{201c}B\",\
             \"first\":7,\"last\":7}}",
            "sheet \u{201c}A', row 2, checked by Delego; sheet 'B\u{201d}, row 7",
        ),
        (
            PassagePlace::Paragraph {
                number: 2,
                under: Some("\u{201e}One\u{201f} \u{ab}two\u{bb} \"three\" \u{ff02}".to_string()),
            },
            "{\"paragraph\":{\"number\":2,\"under\":\"\u{201e}One\u{201f} \u{ab}two\u{bb} \
             \\\"three\\\" \u{ff02}\"}}",
            "paragraph 2, under \u{201c}'One' 'two' 'three' '\u{201d}",
        ),
    ];
    for (place, kept, said) in places {
        assert_eq!(place.to_json(), kept);
        assert_eq!(PassagePlace::from_json(kept), Some(place.clone()));
        assert_eq!(place.words(), said);
    }
    for none in [
        "",
        "{}",
        r#"{"page":"3"}"#,
        r#"{"leaf":3}"#,
        r#"{"page":3,"x":1}"#,
    ] {
        assert_eq!(PassagePlace::from_json(none), None, "{none}");
    }
}

#[test]
fn a_title_is_cut_to_what_names_a_place() {
    assert_eq!(PassagePlace::title(" \n\t "), None);
    assert_eq!(PassagePlace::title("\u{200b}"), None);
    let long = "ă".repeat(81);
    assert_eq!(
        PassagePlace::title(&long),
        Some(format!("{}…", "ă".repeat(80)))
    );
    assert_eq!(PassagePlace::title(&"ă".repeat(80)), Some("ă".repeat(80)));
}

#[test]
fn marks_are_kept_as_letters_and_said_in_words() {
    let marks = [Mark::White, Mark::Tiny, Mark::Partly, Mark::Computed];
    assert_eq!(Mark::to_letters(&marks), "WTPC");
    assert_eq!(Mark::of_letters("WTPC").as_deref(), Some(marks.as_slice()));
    assert_eq!(Mark::of_letters("").as_deref(), Some([].as_slice()));
    assert_eq!(Mark::of_letters("X"), None);
    assert_eq!(
        marks.map(Mark::words),
        [
            "white",
            "tiny",
            "partly out of sight",
            "worked out again when the file is opened"
        ]
    );
}

#[test]
fn what_was_not_read_is_kept_and_read_back() {
    let unread = LeftUnread {
        left_out: vec![(LeftOut::HiddenSheet, 2), (LeftOut::FormatWords, 7)],
        picture_pages: vec![4],
    };
    let kept = unread.to_json();
    assert_eq!(
        kept,
        r#"{"left_out":[["HIDDEN_SHEET",2],["FORMAT_WORDS",7]],"picture_pages":[4]}"#
    );
    assert_eq!(LeftUnread::from_json(&kept), Some(unread));
    assert_eq!(LeftUnread::from_json("{}"), None);
}

/// Only what the person adds as plain text is theirs to vouch for (ADR-037, 10).
#[test]
fn q29_only_a_text_the_person_adds_is_trusted() {
    for way in [Way::Added, Way::Inbox, Way::Synced] {
        assert_eq!(Way::parse(way.as_str()), Some(way));
        assert!(way.untrusted(true), "{way:?}: a file that was read");
        assert_eq!(way.untrusted(false), way != Way::Added, "{way:?}: a text");
    }
    assert_eq!(Way::parse("added"), None);
}
