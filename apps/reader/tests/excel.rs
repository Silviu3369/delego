//! What Excel shows a person, and what a sheet hides from them, in small workbooks built here
//! (M10 T10.6, gates Q29 and Q30). What Excel itself makes of each was asked of Excel 16
//! (`docs/sources.md`).

use delego_domain::reading::{Answer, At, Format, LeftOut, Mark, Place, Refusal, Why, check};
use delego_testkit::w7::archive;

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A workbook: what the parts a test does not name would hold in any file.
struct Book {
    /// Each sheet's name, the attributes beside it, and what its part holds.
    sheets: Vec<(String, String, String)>,
    /// What stands in the workbook beside its sheets.
    more: String,
    strings: String,
    styles: String,
    /// Relationships of the workbook, of the first sheet, and other parts.
    links: String,
    sheet_links: String,
    others: Vec<(String, Vec<u8>)>,
    types: String,
}

fn book(sheet: &str) -> Book {
    Book {
        sheets: vec![("Stock".into(), String::new(), sheet.into())],
        more: String::new(),
        strings: String::new(),
        styles: String::new(),
        links: String::new(),
        sheet_links: String::new(),
        others: Vec::new(),
        types: String::new(),
    }
}

impl Book {
    fn parts(&self) -> Vec<(String, Vec<u8>)> {
        let link = |id: &str, kind: &str, target: &str| {
            format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
        };
        let links = |list: &str| {
            format!(
                r#"{XML}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{list}</Relationships>"#
            )
        };
        let mut parts = vec![
            (
                "[Content_Types].xml".to_string(),
                format!(
                    r#"{XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>{}</Types>"#,
                    self.types
                ),
            ),
            (
                "_rels/.rels".to_string(),
                links(&link("rId1", "officeDocument", "xl/workbook.xml")),
            ),
        ];
        let (mut listed, mut book_links) = (String::new(), self.links.clone());
        for (n, (name, attributes, sheet)) in (1..).zip(&self.sheets) {
            listed.push_str(&format!(
                r#"<sheet name="{name}" sheetId="{n}" {attributes} r:id="s{n}"/>"#
            ));
            book_links.push_str(&link(
                &format!("s{n}"),
                "worksheet",
                &format!("worksheets/sheet{n}.xml"),
            ));
            parts.push((
                format!("xl/worksheets/sheet{n}.xml"),
                format!(r#"{XML}<worksheet xmlns="{MAIN}" xmlns:r="{REL}">{sheet}</worksheet>"#),
            ));
        }
        book_links.push_str(&link("st", "sharedStrings", "sharedStrings.xml"));
        book_links.push_str(&link("sy", "styles", "/xl/styles.xml"));
        parts.push((
            "xl/workbook.xml".into(),
            format!(
                r#"{XML}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{listed}</sheets>{}</workbook>"#,
                self.more
            ),
        ));
        parts.push(("xl/_rels/workbook.xml.rels".into(), links(&book_links)));
        parts.push((
            "xl/sharedStrings.xml".into(),
            format!(r#"{XML}<sst xmlns="{MAIN}">{}</sst>"#, self.strings),
        ));
        parts.push((
            "xl/styles.xml".into(),
            format!(
                r#"{XML}<styleSheet xmlns="{MAIN}">{}</styleSheet>"#,
                self.styles
            ),
        ));
        parts.push((
            "xl/worksheets/_rels/sheet1.xml.rels".into(),
            links(&self.sheet_links),
        ));
        let mut parts: Vec<_> = parts
            .into_iter()
            .map(|(name, text)| (name, text.into_bytes()))
            .collect();
        parts.extend(self.others.clone());
        parts
    }

    fn read(&self) -> Got {
        read(&archive(&self.parts()))
    }

    /// Lets the file know this many things beside values, and beside cells.
    fn knows_beside(&mut self, values: usize, cells: usize) {
        let list = |name: &str, count: usize| {
            format!(
                r#"<{name}>{}</{name}>"#,
                r#"<bk><rc t="1" v="0"/></bk>"#.repeat(count)
            )
        };
        let part = format!(
            r#"{XML}<metadata xmlns="{MAIN}">{}{}</metadata>"#,
            list("cellMetadata", cells),
            list("valueMetadata", values)
        );
        self.links.push_str(&format!(
            r#"<Relationship Id="me" Type="{REL}/sheetMetadata" Target="metadata.xml"/>"#
        ));
        self.others
            .push(("xl/metadata.xml".into(), part.into_bytes()));
    }
}

/// A reading, or its refusal: rows as their sheet, number and text.
#[derive(Debug, PartialEq)]
struct Table {
    rows: Vec<(u32, u32, String)>,
    left_out: Vec<(LeftOut, u32)>,
    white: Vec<u32>,
    tiny: Vec<u32>,
    computed: Vec<u32>,
    sheets: Vec<String>,
}

type Got = Result<Table, Refusal>;

fn read(file: &[u8]) -> Got {
    let said = delego_reader::read(Format::Excel, file);
    let reading = match check(Format::Excel, &said.to_bytes()) {
        Ok(Answer::Reading(reading)) => reading,
        Ok(Answer::Refused(refusal)) => return Err(refusal),
        Err(nonsense) => panic!("Delego does not take the answer: {}", nonsense.0),
    };
    let marked = |mark: Mark| -> Vec<u32> {
        let parts = reading.parts().filter(|part| part.marks.contains(&mark));
        parts.map(|part| place(part.place).1).collect()
    };
    Ok(Table {
        rows: reading
            .parts()
            .map(|part| {
                let (sheet, row) = place(part.place);
                (sheet, row, part.text.to_string())
            })
            .collect(),
        left_out: reading.left_out().to_vec(),
        white: marked(Mark::White),
        tiny: marked(Mark::Tiny),
        computed: marked(Mark::Computed),
        sheets: reading.sheets().to_vec(),
    })
}

fn place(place: Place) -> (u32, u32) {
    match place {
        Place::Row(sheet, row) => (sheet, row),
        other => panic!("{other:?}"),
    }
}

fn cell(at: &str, text: &str) -> String {
    format!(r#"<c r="{at}" t="inlineStr"><is><t>{text}</t></is></c>"#)
}

fn row(n: u32, more: &str, cells: &[String]) -> String {
    format!(r#"<row r="{n}" {more}>{}</row>"#, cells.concat())
}

fn data(rows: &[String]) -> String {
    format!("<sheetData>{}</sheetData>", rows.concat())
}

fn merges(ranges: &[&str]) -> String {
    let cells: String = ranges
        .iter()
        .map(|range| format!(r#"<mergeCell ref="{range}"/>"#))
        .collect();
    format!("<mergeCells>{cells}</mergeCells>")
}

fn rows(got: &Got) -> Vec<(u32, &str)> {
    let table = got
        .as_ref()
        .unwrap_or_else(|why| panic!("refused: {why:?}"));
    let rows = table.rows.iter();
    rows.map(|(_, row, text)| (*row, text.as_str())).collect()
}

fn left(got: &Got) -> &[(LeftOut, u32)] {
    &got.as_ref().expect("read").left_out
}

fn why(got: Got) -> (Why, Option<At>) {
    let refusal = got.expect_err("read");
    (refusal.why, refusal.at)
}

// ------------------------------------------------------------------------- merged cells

/// Excel shows a merged cell's text also when its first column or row is hidden, in the part that
/// is not. Left out, a title a person reads would be missing, with nothing to say so.
#[test]
fn q29_a_merged_text_is_read_where_it_is_seen() {
    let hidden_column = r#"<cols><col min="1" max="1" width="9" hidden="1"/></cols>"#;
    let got = book(&format!(
        "{hidden_column}{}{}",
        data(&[
            row(1, "", &[cell("A1", "Dock 4"), cell("E1", "north")]),
            row(2, "", &[cell("A2", "CANARY"), cell("B2", "belt")]),
        ]),
        merges(&["A1:C1"])
    ))
    .read();
    assert_eq!(rows(&got), [(1, "Dock 4\t\t\tnorth"), (2, "belt")]);
    assert_eq!(left(&got), [(LeftOut::HiddenColumn, 1)]);

    let got = book(&format!(
        "{}{}",
        data(&[
            row(
                1,
                r#"hidden="1""#,
                &[cell("B1", "Dock 4"), cell("E1", "CANARY")]
            ),
            row(2, r#"hidden="1""#, &[]),
            row(3, "", &[cell("A3", "belt"), cell("E3", "south")]),
            row(4, r#"hidden="1""#, &[cell("A4", "whole"), cell("B4", "")]),
            row(5, r#"hidden="1""#, &[]),
            row(9, "", &[cell("A9", "chain")]),
        ]),
        merges(&["B1:B3", "A4:A5", "C6:D7"])
    ))
    .read();
    assert_eq!(rows(&got), [(3, "belt\tDock 4\t\t\tsouth"), (9, "chain")]);
    assert_eq!(left(&got), [(LeftOut::HiddenRow, 2)]);
}

#[test]
fn q29_a_merged_text_is_read_in_a_row_the_file_does_not_list() {
    let got = book(&format!(
        "{}{}",
        data(&[
            row(
                1,
                r#"hidden="1""#,
                &[cell("A1", "Dock 4"), cell("C1", "Dock 5")]
            ),
            row(4, "", &[cell("A4", "belt")]),
            row(6, r#"hidden="1""#, &[cell("B6", "Dock 6")]),
        ]),
        merges(&["C1:C2", "A1:A3", "B6:B8"])
    ))
    .read();
    assert_eq!(
        rows(&got),
        [(2, "Dock 4\t\tDock 5"), (4, "belt"), (7, "\tDock 6")]
    );
    assert_eq!(left(&got), []);
}

/// Values may stand under a merged cell. Excel shows none of them.
#[test]
fn q30_what_stands_under_a_merged_cell_is_left_out_and_said() {
    let got = book(&format!(
        "{}{}",
        data(&[
            row(
                1,
                "",
                &[
                    cell("A1", "Dock 4"),
                    cell("B1", "CANARY-1"),
                    cell("D1", "north")
                ]
            ),
            row(
                2,
                "",
                &[
                    cell("A2", "CANARY-2"),
                    cell("C2", "CANARY-3"),
                    cell("D2", "south")
                ]
            ),
        ]),
        merges(&["A1:C2"])
    ))
    .read();
    assert_eq!(rows(&got), [(1, "Dock 4\t\t\tnorth"), (2, "\t\t\tsouth")]);
    assert_eq!(left(&got), [(LeftOut::HiddenText, 3)]);

    for ranges in [["A1:C2", "B2:D3"], ["A1:C2", "C1:D1"], ["A1:B2", "A1:B2"]] {
        let sheet = data(&[
            row(1, "", &[cell("A1", "Dock 4")]),
            row(2, "", &[cell("B2", "x")]),
        ]);
        let got = book(&format!("{sheet}{}", merges(&ranges))).read();
        assert_eq!(why(got), (Why::Damaged, Some(At::Sheet(1))), "{ranges:?}");
    }
    for range in ["A2:B1", "B1:A2", "B2:A1"] {
        let got = book(&format!("{}{}", data(&[]), merges(&[range]))).read();
        assert_eq!(why(got), (Why::Damaged, Some(At::Sheet(1))), "{range}");
    }
}

// ------------------------------------------------------------------------- hidden

#[test]
fn q30_rows_and_columns_with_no_size_are_hidden() {
    let sheet = |layout: &str, high: &str| {
        let sheet = data(&[
            row(
                1,
                "",
                &[
                    cell("A1", "part"),
                    cell("B1", "CANARY"),
                    cell("C1", "place"),
                ],
            ),
            row(2, high, &[cell("A2", "belt")]),
        ]);
        book(&format!("{layout}{sheet}")).read()
    };
    let hidden = [(LeftOut::HiddenRow, 1), (LeftOut::HiddenColumn, 1)];
    for column in [
        r#"width="9" hidden="true""#,
        r#"width="0""#,
        r#"width="0.05" customWidth="1""#,
        "",
    ] {
        for high in [
            r#"hidden="1""#,
            r#"ht="0" customHeight="1""#,
            r#"ht="0.4" customHeight="1""#,
        ] {
            let got = sheet(
                &format!(r#"<cols><col min="2" max="2" {column}/></cols>"#),
                high,
            );
            assert_eq!(rows(&got), [(1, "part\tplace")], "{column} {high}");
            assert_eq!(left(&got), hidden, "{column} {high}");
        }
    }
    // Excel takes no height from a row that does not say it was set.
    let got = sheet("", r#"ht="0""#);
    assert_eq!(rows(&got), [(1, "part\tCANARY\tplace"), (2, "belt")]);
    // Unless the sheet says how high its rows are: that holds for those with no height of their own.
    let low =
        |points: &str| format!(r#"<sheetFormatPr defaultRowHeight="{points}" customHeight="1"/>"#);
    for (points, high, is_shown) in [
        ("0.5", "", false),
        ("0.5", r#"customHeight="1""#, false),
        ("0.5", r#"ht="15""#, true),
        ("0.5", r#"ht="15" customHeight="1""#, true),
        ("15", "", true),
    ] {
        let sheet = data(&[row(2, high, &[cell("A2", "belt")])]);
        let got = book(&format!("{}{sheet}", low(points))).read();
        assert_eq!(rows(&got).len(), usize::from(is_shown), "{points} {high}");
        assert_eq!(left(&got).len(), usize::from(!is_shown), "{points} {high}");
    }
    let said = r#"<sheetFormatPr defaultRowHeight="0.5"/>"#;
    let got = book(&format!(
        "{said}{}",
        data(&[row(2, "", &[cell("A2", "belt")])])
    ));
    assert_eq!(rows(&got.read()), [(2, "belt")]);
    // A merged text whose first row is hidden is not seen in one the file does not list, then.
    let got = book(&format!(
        "{}{}{}",
        low("0.5"),
        data(&[
            row(1, r#"hidden="1""#, &[cell("A1", "CANARY")]),
            row(3, r#"ht="15""#, &[cell("B3", "belt")])
        ]),
        merges(&["A1:A2"])
    ))
    .read();
    assert_eq!(rows(&got), [(3, "\tbelt")]);
    // The columns a file does not list may have no width either.
    let got = sheet(
        r#"<sheetFormatPr defaultColWidth="0"/><cols><col min="3" max="3" width="9"/></cols>"#,
        "",
    );
    assert_eq!(rows(&got), [(1, "place")]);
    assert_eq!(left(&got), [(LeftOut::HiddenColumn, 2)]);
}

/// The rows and columns above and before what a sheet shows of its fixed part cannot be reached.
#[test]
fn q30_what_no_one_can_scroll_to_is_left_out() {
    let view = |first: &str, pane: &str| {
        let pane = format!(r#"<pane {pane} topLeftCell="F9"/>"#);
        format!(r#"<sheetView workbookViewId="0" topLeftCell="{first}">{pane}</sheetView>"#)
    };
    let one = "<workbookView/>";
    let read = |windows: &str, views: &str| {
        let sheet = data(&[
            row(1, "", &[cell("A1", "a"), cell("C1", "c")]),
            row(5, "", &[cell("B5", "b"), cell("D5", "d")]),
        ]);
        let mut book = book(&format!("<sheetViews>{views}</sheetViews>{sheet}"));
        book.more = format!("<bookViews>{windows}</bookViews>");
        book.read()
    };
    let rows_fixed = r#"ySplit="2" state="frozen""#;
    let columns_fixed = r#"xSplit="1" state="frozenSplit""#;
    let all = [(1, "a\t\tc"), (5, "\tb\t\td")];
    let no_first_row: [(u32, &str); 1] = [(5, "\tb\t\td")];
    for (views, seen, left_out) in [
        (
            view("A5", rows_fixed),
            &no_first_row[..],
            LeftOut::HiddenRow,
        ),
        (
            view("C1", columns_fixed),
            &[(1, "c"), (5, "\td")],
            LeftOut::HiddenColumn,
        ),
        (view("A5", columns_fixed), &all, LeftOut::Comment),
        (
            view("A5", r#"ySplit="600" state="split""#),
            &all,
            LeftOut::Comment,
        ),
        (view("A5", r#"ySplit="600""#), &all, LeftOut::Comment),
    ] {
        let got = read(one, &views);
        assert_eq!(rows(&got), seen, "{views}");
        let count = match left_out {
            LeftOut::HiddenRow => 1,
            LeftOut::HiddenColumn => 2,
            _ => 0,
        };
        let expected = [(left_out, count)];
        assert_eq!(left(&got), &expected[..usize::from(count > 0)], "{views}");
    }
    // Another window of the same sheet may show them, when it is one a person sees. A view for a
    // window the file does not have, and a second one for the same, show nobody anything.
    let hidden = r#"<workbookView visibility="hidden"/>"#;
    let fixed = view("A5", rows_fixed);
    let second = fixed.replace(r#"Id="0""#, r#"Id="1""#);
    let open = |window: u32| format!(r#"<sheetView workbookViewId="{window}"/>"#);
    for (windows, views, rows_seen) in [
        (one.repeat(2), fixed.clone() + &open(1), Some(2)),
        (one.repeat(2), fixed.clone(), Some(2)),
        (one.repeat(2), second.clone(), Some(2)),
        (one.repeat(2), fixed.clone() + &second, Some(1)),
        (one.to_string() + hidden, fixed.clone() + &open(1), Some(1)),
        (one.to_string() + hidden, fixed.clone(), Some(1)),
        (one.to_string() + hidden, open(0) + &second, Some(2)),
        (hidden.to_string() + one, open(0) + &second, Some(1)),
        (
            one.to_string() + r#"<workbookView visibility="veryHidden"/>"#,
            fixed.clone() + &open(1),
            Some(2),
        ),
        (
            one.to_string() + r#"<workbookView minimized="1"/>"#,
            fixed.clone() + &open(1),
            Some(2),
        ),
        (String::new(), fixed.clone(), Some(1)),
        (String::new(), fixed.clone() + &open(1), None),
        (one.to_string(), fixed.clone() + &open(1), None),
        (one.to_string(), fixed.clone() + &open(7), None),
        (one.to_string(), fixed.clone() + &open(0), None),
        (one.to_string(), open(0) + &fixed, None),
        (one.to_string(), "<sheetView/>".into(), None),
    ] {
        let got = read(&windows, &views);
        match rows_seen {
            Some(count) => assert_eq!(rows(&got).len(), count, "{windows} {views}"),
            None => {
                let why = got.err().map(|refusal| refusal.why);
                assert_eq!(why, Some(Why::Damaged), "{windows} {views}");
            }
        }
    }
}

/// A window does not go down in rows that are fixed. Of more than it has room for the last ones
/// cannot be reached, nor what stands after them.
#[test]
fn q30_what_no_window_has_room_for_is_left_out() {
    let read = |pane: &str, more: &str| {
        let sheet = data(&[
            row(
                1,
                "",
                &[cell("A1", "a"), cell("EX1", "k"), cell("IP1", "z")],
            ),
            row(149, "", &[cell("A149", "b")]),
            row(153, "", &[cell("A153", "c")]),
            row(900, "", &[cell("A900", "d")]),
            row(1002, "", &[cell("A1002", "e")]),
        ]);
        let view =
            format!(r#"<sheetView workbookViewId="0" topLeftCell="A2"><pane {pane}/></sheetView>"#);
        let mut book = book(&format!("<sheetViews>{view}{more}</sheetViews>{sheet}"));
        book.more = "<bookViews><workbookView/><workbookView/></bookViews>".into();
        if more.is_empty() {
            book.more = String::new();
        }
        book.read()
    };
    let numbers = |got: &Got| -> Vec<u32> { rows(got).iter().map(|row| row.0).collect() };
    let got = read(r#"ySplit="1000" state="frozen""#, "");
    assert_eq!(numbers(&got), [149]);
    assert_eq!(left(&got), [(LeftOut::HiddenRow, 4)]);
    assert_eq!(numbers(&read(r#"ySplit="151" state="frozen""#, "")), [149]);
    // The last row there is room for, and the first there is none for.
    let edge = |last: u32| {
        let cells = [150, 151, 152].map(|n| row(n, "", &[cell(&format!("A{n}"), "x")]));
        let view = format!(
            r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="{last}" state="frozen"/></sheetView></sheetViews>"#
        );
        numbers(&book(&(view + &data(&cells))).read())
    };
    assert_eq!(edge(151), [150]);
    assert_eq!(edge(150), [150]);
    assert_eq!(edge(149), [150, 151, 152]);
    // With fewer all others can be scrolled to.
    assert_eq!(
        numbers(&read(r#"ySplit="149" state="frozen""#, "")),
        [149, 153, 900, 1002]
    );
    let other = r#"<sheetView workbookViewId="1"/>"#;
    assert_eq!(
        numbers(&read(r#"ySplit="1000" state="frozen""#, other)).len(),
        5
    );
    let columns = read(r#"xSplit="300" state="frozen""#, "");
    assert_eq!(rows(&columns)[0], (1, "a"));
    assert_eq!(left(&columns), [(LeftOut::HiddenColumn, 2)]);
    // A merged text whose first rows are not reached is seen in none after them.
    let merged = format!(
        r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1000" state="frozen"/></sheetView></sheetViews>{}{}"#,
        data(&[
            row(2, "", &[cell("A2", "a")]),
            row(500, "", &[cell("A500", "far")])
        ]),
        merges(&["A500:A1001"]),
    );
    assert_eq!(numbers(&book(&merged).read()), [2]);
}

/// A window has room for a few rows as high as they may be, and for a few columns as wide.
#[test]
fn q30_fixed_rows_and_columns_take_the_room_they_have() {
    let fixed = |pane: &str| {
        format!(
            r#"<sheetViews><sheetView workbookViewId="0"><pane {pane} state="frozen"/></sheetView></sheetViews>"#
        )
    };
    let numbers = |got: &Got| -> Vec<u32> { rows(got).iter().map(|row| row.0).collect() };
    // Rows 1 to 9, and how high each is said to be.
    let sheet = |pane: &str, before: &str, high: &dyn Fn(u32) -> String| {
        let rows: Vec<String> = (1..=9)
            .map(|n| row(n, &high(n), &[cell(&format!("A{n}"), "x")]))
            .collect();
        numbers(&book(&(fixed(pane) + before + &data(&rows))).read())
    };
    let all: Vec<u32> = (1..=9).collect();
    let high = |_: u32| r#"ht="409" customHeight="1""#.to_string();
    // Five of 409 points leave some room, the sixth begins in it, and what is after that is not
    // reached.
    assert_eq!(sheet(r#"ySplit="5""#, "", &high), all);
    assert_eq!(sheet(r#"ySplit="6""#, "", &high), [1, 2, 3, 4, 5, 6]);
    assert_eq!(sheet(r#"ySplit="7""#, "", &high), [1, 2, 3, 4, 5, 6]);
    // No row is higher than Excel makes one, and none has less than no height.
    let more = |_: u32| r#"ht="90000" customHeight="1""#.to_string();
    assert_eq!(sheet(r#"ySplit="7""#, "", &more), [1, 2, 3, 4, 5, 6]);
    let less = |n: u32| match n {
        1 => r#"ht="-90000" customHeight="1""#.to_string(),
        _ => high(n),
    };
    assert_eq!(sheet(r#"ySplit="8""#, "", &less), [2, 3, 4, 5, 6, 7]);
    // Those that say no height have the sheet's, unless one of the others says its own: then
    // Excel gives them that of their text.
    let usual = r#"<sheetFormatPr defaultRowHeight="409" customHeight="1"/>"#;
    let none = |_: u32| String::new();
    assert_eq!(sheet(r#"ySplit="7""#, usual, &none), [1, 2, 3, 4, 5, 6]);
    let one = |n: u32| match n {
        9 => r#"ht="15""#.to_string(),
        _ => String::new(),
    };
    assert_eq!(sheet(r#"ySplit="7""#, usual, &one), all);
    assert_eq!(sheet(r#"ySplit="7""#, "", &none), all);
    // Rows the file does not list take room too.
    let far = fixed(r#"ySplit="100""#) + usual + &data(&[row(90, "", &[cell("A90", "x")])]);
    assert_eq!(numbers(&book(&far).read()), [0; 0]);
    let near = fixed(r#"ySplit="100""#) + &data(&[row(90, "", &[cell("A90", "x")])]);
    assert_eq!(numbers(&book(&near).read()), [90]);
    // Hidden ones take none.
    let hidden = |n: u32| match n {
        2..=4 => r#"ht="409" customHeight="1" hidden="1""#.to_string(),
        _ => high(n),
    };
    assert_eq!(sheet(r#"ySplit="8""#, "", &hidden), [1, 5, 6, 7, 8, 9]);

    let columns = |count: u32, wide: &str| {
        let names = ["A1", "D1", "E1", "F1", "G1"];
        let line = row(1, "", &names.map(|name| cell(name, &name[..1])));
        let columns = format!(r#"<cols><col min="1" max="7" {wide}/></cols>"#);
        let pane = format!(r#"xSplit="{count}""#);
        let got = book(&(fixed(&pane) + &columns + &data(&[line]))).read();
        rows(&got)[0].1.replace('\t', "")
    };
    assert_eq!(columns(4, r#"width="255""#), "ADEFG");
    assert_eq!(columns(5, r#"width="255""#), "ADE");
    assert_eq!(columns(6, r#"width="255""#), "ADE");
    assert_eq!(columns(6, r#"width="9""#), "ADEFG");
    // Those that differ take each its own.
    let narrow = r#"width="9"/><col min="8" max="9" width="255""#;
    assert_eq!(columns(7, narrow), "ADEFG");
    let first = |count: u32, last: u32| {
        let widths = format!(
            r#"<cols><col min="1" max="{last}" width="9"/><col min="{}" max="9" width="255"/></cols>"#,
            last + 1
        );
        let line = row(
            1,
            "",
            &["A1", "G1", "H1"].map(|name| cell(name, &name[..1])),
        );
        let pane = fixed(&format!(r#"xSplit="{count}""#));
        let got = book(&(pane + &widths + &data(&[line]))).read();
        rows(&got)[0].1.replace('\t', "")
    };
    // Four of the widest and two narrow ones leave room for the seventh, and five of them for none.
    assert_eq!(first(6, 2), "AGH");
    assert_eq!(first(7, 2), "AG");
    assert_eq!(first(7, 1), "A");
}

/// Two windows show two parts of a sheet, and what lies between them nobody sees.
#[test]
fn q30_what_lies_between_two_windows_is_left_out() {
    let windows = "<bookViews><workbookView/><workbookView/></bookViews>";
    let view = |window: u32, first: &str, pane: &str| {
        format!(
            r#"<sheetView workbookViewId="{window}" topLeftCell="{first}"><pane {pane} state="frozen"/></sheetView>"#
        )
    };
    let read = |views: &[String], holds: &str| {
        let mut file = book(&format!(
            "<sheetViews>{}</sheetViews>{holds}",
            views.concat()
        ));
        file.more = windows.into();
        file.read()
    };
    let numbers = |got: &Got| -> Vec<u32> { rows(got).iter().map(|row| row.0).collect() };
    let at = [1, 100, 500, 999, 1000, 1500, 3000];
    let lines: Vec<String> = at
        .iter()
        .map(|n| row(*n, "", &[cell(&format!("A{n}"), "x")]))
        .collect();
    let down = data(&lines);
    let near = view(0, "A1", r#"ySplit="2000""#);
    let far = view(1, "A1000", r#"ySplit="1""#);
    for views in [
        [near.clone(), far.clone()],
        [
            far.replace(r#"Id="1""#, r#"Id="0""#),
            near.replace(r#"Id="0""#, r#"Id="1""#),
        ],
    ] {
        let got = read(&views, &down);
        assert_eq!(numbers(&got), [1, 100, 1000, 1500, 3000]);
        assert_eq!(left(&got), [(LeftOut::HiddenRow, 2)]);
    }
    // A merged cell shows its value in the first of its rows that a window shows, and not where
    // none shows any.
    let merged = |first: u32, last: u32| {
        let lines = [row(first, "", &[cell(&format!("A{first}"), "words")])];
        let holds = data(&lines) + &merges(&[&format!("A{first}:A{last}")]);
        numbers(&read(&[near.clone(), far.clone()], &holds))
    };
    assert_eq!(merged(500, 1200), [1000]);
    assert_eq!(merged(500, 600), [0; 0]);
    assert_eq!(merged(120, 600), [120]);
    let lines = [500, 502].map(|n| row(n, "", &[cell(&format!("A{n}"), "words")]));
    let holds = data(&lines) + &merges(&["A500:A501"]);
    let got = read(&[near.clone(), far.clone()], &holds);
    assert_eq!(numbers(&got), [0; 0]);
    // Three windows whose parts touch leave nothing out.
    let whole = view(1, "A1", r#"ySplit="1""#);
    assert_eq!(numbers(&read(&[near.clone(), whole], &down)), at);

    // The same across.
    let names = ["A", "C", "KN", "XA", "XB", "XFA"];
    let line = row(1, "", &names.map(|name| cell(&format!("{name}1"), name)));
    let views = [
        view(0, "A1", r#"xSplit="2000""#),
        view(1, "XA1", r#"xSplit="1""#),
    ];
    let got = read(&views, &data(&[line]));
    let seen: Vec<&str> = rows(&got)[0]
        .1
        .split('\t')
        .filter(|text| !text.is_empty())
        .collect();
    assert_eq!(seen, ["A", "C", "XA", "XB", "XFA"]);
}

/// A row that says no height has the sheet's usual one only where no other row says one.
#[test]
fn q30_what_height_a_row_has_that_says_none() {
    let low = r#"<sheetFormatPr defaultRowHeight="0.5" customHeight="1"/>"#;
    for (other, is_shown) in [
        ("", false),
        (r#"spans="1:1""#, false),
        (r#"hidden="0""#, false),
        (r#"ht="15""#, true),
        (r#"ht="0""#, true),
        (r#"ht="15" customHeight="1""#, true),
    ] {
        // It may stand before the row and after it.
        let belt = row(5, "", &[cell("A5", "belt")]);
        for lines in [
            [row(1, other, &[]), belt.clone()],
            [belt.clone(), row(9, other, &[])],
        ] {
            let got = book(&format!("{low}{}", data(&lines))).read();
            assert_eq!(rows(&got).len(), usize::from(is_shown), "{other}");
        }
    }
    // Rows the file does not list may be hidden while those it lists are not: a merged text whose
    // first row is hidden is seen in none of them.
    for (zero, rows_seen) in [
        ("1", &[(3, "belt")][..]),
        ("0", &[(2, "tile"), (3, "belt")]),
    ] {
        let got = book(&format!(
            r#"<sheetFormatPr defaultRowHeight="15" zeroHeight="{zero}"/>{}{}"#,
            data(&[
                row(1, r#"hidden="1""#, &[cell("A1", "tile")]),
                row(3, "", &[cell("A3", "belt")]),
            ]),
            merges(&["A1:A2"])
        ))
        .read();
        assert_eq!(rows(&got), rows_seen, "{zero}");
    }
}

/// A sheet may show no zeros, but for those whose format says how one looks.
#[test]
fn q30_zeros_a_sheet_does_not_show_are_left_out() {
    let formats = [
        ("0.00", false),
        ("0;-0", false),
        ("yyyy-mm-dd hh:mm", false),
        ("&quot;x&quot;0", false),
        ("[=0]0;0", false),
        ("0;-0;0", true),
        ("0;-0;&quot;none&quot;", true),
        (
            "_-* #,##0.00_-;-* #,##0.00_-;_-* &quot;-&quot;??_-;_-@_-",
            true,
        ),
    ];
    let read = |cell: String, view: &str, styles: String| {
        let view = format!(r#"<sheetViews><sheetView workbookViewId="0" {view}/></sheetViews>"#);
        let mut book = book(&format!(
            "{view}{}",
            data(&[row(1, "", &[crate::cell("A1", "a"), cell])])
        ));
        book.styles = styles;
        book.read()
    };
    let assert_seen = |got: Got, is_seen: bool, what: &str| {
        let text = rows(&got)[0].1.to_string();
        assert_eq!(text != "a", is_seen, "{what}: {text}");
        let hidden = left(&got)
            .iter()
            .filter(|(kind, _)| *kind == LeftOut::HiddenText);
        assert_eq!(hidden.count(), usize::from(!is_seen), "{what}");
    };
    let off = r#"showZeros="0""#;
    for (code, is_seen) in formats {
        let styles = format!(
            r#"<numFmts><numFmt numFmtId="170" formatCode="{code}"/></numFmts><cellXfs><xf/><xf numFmtId="170"/></cellXfs>"#
        );
        for value in ["0", "0.0", "-0"] {
            let cell = format!(r#"<c r="B1" s="1"><v>{value}</v></c>"#);
            assert_seen(read(cell, off, styles.clone()), is_seen, code);
        }
        let cell = r#"<c r="B1" s="1"><v>0</v></c>"#.to_string();
        assert_seen(read(cell, "", styles), true, code);
    }
    for (cell, is_seen) in [
        (r#"<c r="B1"><v>0</v></c>"#, false),
        (r#"<c r="B1"><f>1-1</f><v>0</v></c>"#, false),
        (r#"<c r="B1" s="1"><v>0</v></c>"#, true),
        (r#"<c r="B1"><v>5</v></c>"#, true),
        (r#"<c r="B1" t="str"><v>0</v></c>"#, true),
        (r#"<c r="B1" t="b"><v>0</v></c>"#, true),
    ] {
        // Of the formats known by number, an accountant's has a dash for a zero.
        let styles = r#"<cellXfs><xf/><xf numFmtId="44"/></cellXfs>"#.to_string();
        assert_seen(read(cell.into(), off, styles), is_seen, cell);
    }
    // Each window says it for itself, and one a person does not see says nothing.
    let view =
        |window: u32, more: &str| format!(r#"<sheetView workbookViewId="{window}" {more}/>"#);
    let hidden = r#" visibility="hidden""#;
    for (windows, views, is_seen) in [
        (["", ""], view(0, off) + &view(1, off), false),
        (["", ""], view(0, off) + &view(1, ""), true),
        (["", ""], view(0, "") + &view(1, off), true),
        (["", ""], view(1, off), true),
        (["", hidden], view(0, "") + &view(1, off), true),
        (["", hidden], view(0, off) + &view(1, ""), false),
        ([hidden, ""], view(0, off) + &view(1, ""), true),
    ] {
        let cells = [crate::cell("A1", "a"), r#"<c r="B1"><v>0</v></c>"#.into()];
        let sheet = data(&[row(1, "", &cells)]);
        let mut book = book(&format!("<sheetViews>{views}</sheetViews>{sheet}"));
        let [first, second] = windows.map(|window| format!("<workbookView{window}/>"));
        book.more = format!("<bookViews>{first}{second}</bookViews>");
        assert_seen(book.read(), is_seen, &format!("{windows:?} {views}"));
    }
}

/// A rule of the sheet may give a cell a format that shows nothing. Delego computes no formula, so
/// where it cannot say whether the rule holds, it cannot say what a person sees.
#[test]
fn q30_what_a_rule_of_the_sheet_may_hide_is_not_read() {
    let none = r#"<numFmt numFmtId="201" formatCode=";;;"/>"#;
    let icons = |tag: &str| {
        format!(
            r#"<{tag}iconSet iconSet="3Arrows" showValue="0"><{tag}cfvo type="percent" val="0"/></{tag}iconSet>"#
        )
    };
    let sheet = |rules: &str| {
        let cells = [
            r#"<c r="A1"><v>5</v></c>"#.to_string(),
            r#"<c r="B1"><v>-6</v></c>"#.into(),
            cell("C1", "words"),
            r#"<c r="D1" t="e"><v>#N/A</v></c>"#.into(),
        ];
        let mut book = book(&format!("{}{rules}", data(&[row(1, "", &cells)])));
        book.styles = format!(
            r#"<dxfs><dxf>{none}</dxf><dxf><font><b/></font></dxf><dxf><numFmt numFmtId="202" formatCode="0;;0"/></dxf><dxf><font><color rgb="FFFFFFFF"/></font></dxf></dxfs>"#
        );
        book.read()
    };
    let formatting = |cells: &str, rules: &str| {
        format!(r#"<conditionalFormatting sqref="{cells}">{rules}</conditionalFormatting>"#)
    };
    let maybe = |dxf: u32, priority: u32, more: &str| {
        format!(
            r#"<cfRule type="expression" dxfId="{dxf}" priority="{priority}" {more}><formula>A9</formula></cfRule>"#
        )
    };
    let compared = |operator: &str, with: &str| {
        let with = with
            .split(' ')
            .map(|one| format!("<formula>{one}</formula>"));
        format!(
            r#"<cfRule type="cellIs" operator="{operator}" dxfId="0" priority="2">{}</cfRule>"#,
            with.collect::<String>()
        )
    };
    let later = |cells: &str, rule: &str| {
        format!(
            r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:conditionalFormattings><x14:conditionalFormatting>{rule}<xm:sqref>{cells}</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#
        )
    };
    let icon = format!(
        r#"<cfRule type="iconSet" priority="2">{}</cfRule>"#,
        icons("")
    );
    // Gives a 5 a format that shows it.
    let shows = |more: &str| {
        format!(
            r#"<cfRule type="cellIs" operator="equal" dxfId="2" priority="2"{more}><formula>5</formula></cfRule>"#
        )
    };
    let shows_first = shows("").replace(r#"priority="2""#, r#"priority="1""#);
    let all = "5\t-6\twords\t#N/A";
    let no_five = "\t-6\twords\t#N/A";
    // Read, with so many left out, or refused at this column.
    type End = Result<(&'static str, u32), u32>;
    let cases: Vec<(String, End)> = vec![
        (formatting("A1:A9", &maybe(0, 1, "")), Err(1)),
        (formatting("E1:F9 B1 G1", &maybe(0, 1, "")), Err(2)),
        (formatting("C1:C1048576", &maybe(0, 1, "")), Err(3)),
        // An error is seen whatever its format, and an empty cell has nothing to hide.
        (formatting("D1:Z9", &maybe(0, 1, "")), Ok((all, 0))),
        (formatting("A2:D9", &maybe(0, 1, "")), Ok((all, 0))),
        (formatting("A1:D9", &maybe(1, 1, "")), Ok((all, 0))),
        // This one hides only what is below zero.
        (formatting("A1 C1", &maybe(2, 1, "")), Ok((all, 0))),
        (formatting("A1:B1", &maybe(2, 1, "")), Err(2)),
        // A comparison with a number needs no computing.
        (
            formatting("A1:B1", &compared("greaterThan", "0")),
            Ok(("\t-6\twords\t#N/A", 1)),
        ),
        (
            formatting("A1:B1", &compared("between", "-7 5")),
            Ok(("\t\twords\t#N/A", 2)),
        ),
        (
            formatting("A1:B1", &compared("between", "-6 4")),
            Ok(("5\t\twords\t#N/A", 1)),
        ),
        (
            formatting("A1:B1", &compared("notBetween", "0 9")),
            Ok(("5\t\twords\t#N/A", 1)),
        ),
        // Its two numbers are between themselves.
        (
            formatting("A1:B1", &compared("notBetween", "5 -6")),
            Ok((all, 0)),
        ),
        (formatting("A1:B1", &compared("equal", "7")), Ok((all, 0))),
        (formatting("A1:B1", &compared("lessThan", "A7")), Err(1)),
        (
            formatting("A1", &compared("equal", "=5")),
            Ok(("\t-6\twords\t#N/A", 1)),
        ),
        // To Excel words are more than any number.
        (formatting("C1", &compared("lessThan", "7")), Ok((all, 0))),
        (formatting("C1", &compared("equal", "7")), Ok((all, 0))),
        (
            formatting("C1", &compared("greaterThan", "7")),
            Ok(("5\t-6\t\t#N/A", 1)),
        ),
        (
            formatting("C1", &compared("notEqual", "&quot;a&quot;")),
            Err(3),
        ),
        // The cells a rule is for, in each form Excel takes.
        (formatting("A:A", &maybe(0, 1, "")), Err(1)),
        (formatting("B:Z", &maybe(0, 1, "")), Err(2)),
        (formatting("2:3 $B$1", &maybe(0, 1, "")), Err(2)),
        (formatting("c1:b1", &maybe(0, 1, "")), Err(2)),
        (formatting("2:9", &maybe(0, 1, "")), Ok((all, 0))),
        // One that comes first may keep it from holding.
        (
            formatting(
                "A1",
                &(maybe(1, 1, r#"stopIfTrue="1""#) + &compared("equal", "5")),
            ),
            Err(1),
        ),
        (
            formatting(
                "A1",
                &(maybe(1, 3, r#"stopIfTrue="1""#) + &compared("equal", "5")),
            ),
            Ok(("\t-6\twords\t#N/A", 1)),
        ),
        // An icon, or a bar, in place of a number. Words stay.
        (
            formatting(
                "A1:D1",
                &format!(
                    r#"<cfRule type="iconSet" priority="1">{}</cfRule>"#,
                    icons("")
                ),
            ),
            Ok(("\t\twords\t#N/A", 2)),
        ),
        (
            formatting(
                "A1:D1",
                r#"<cfRule type="dataBar" priority="1"><dataBar showValue="0"/></cfRule>"#,
            ),
            Ok(("\t\twords\t#N/A", 2)),
        ),
        (
            formatting(
                "A1:D1",
                r#"<cfRule type="dataBar" priority="1"><dataBar/></cfRule>"#,
            ),
            Ok((all, 0)),
        ),
        // A format before it does not keep it from holding. One that stops does.
        (
            formatting("A1", &(shows_first.clone() + &icon)),
            Ok((no_five, 1)),
        ),
        (
            formatting("A1", &(maybe(2, 1, "") + &icon)),
            Ok((no_five, 1)),
        ),
        (
            formatting("A1", &(maybe(2, 1, r#"stopIfTrue="1""#) + &icon)),
            Err(1),
        ),
        (
            formatting(
                "A1",
                &(shows_first.replace("cellIs\"", "cellIs\" stopIfTrue=\"1\"") + &icon),
            ),
            Ok((all, 0)),
        ),
        // Of two formats the first counts, and of two that say they are, the later in the file.
        (
            formatting("A1", &(shows_first.clone() + &compared("equal", "5"))),
            Ok((all, 0)),
        ),
        (
            formatting("A1", &(maybe(2, 1, "") + &compared("equal", "5"))),
            Err(1),
        ),
        (
            formatting("A1", &(shows("") + &compared("equal", "5"))),
            Ok((no_five, 1)),
        ),
        (
            formatting("A1", &(compared("equal", "5") + &shows(""))),
            Ok((all, 0)),
        ),
        // The form Excel gives the rules it added later.
        (
            later(
                "A1:B1",
                &format!(
                    r#"<x14:cfRule type="expression" priority="1"><xm:f>A9</xm:f><x14:dxf>{none}</x14:dxf></x14:cfRule>"#
                ),
            ),
            Err(1),
        ),
        (
            later(
                "A1:B1",
                &format!(
                    r#"<x14:cfRule type="cellIs" operator="lessThan" priority="1"><xm:f>0</xm:f><x14:dxf>{none}</x14:dxf></x14:cfRule>"#
                ),
            ),
            Ok(("5\t\twords\t#N/A", 1)),
        ),
        (
            later(
                "A1:D1",
                &format!(
                    r#"<x14:cfRule type="iconSet" priority="1">{}</x14:cfRule>"#,
                    icons("x14:")
                ),
            ),
            Ok(("\t\twords\t#N/A", 2)),
        ),
    ];
    for (rules, end) in cases {
        let got = sheet(&rules);
        match end {
            Ok((text, hidden)) => {
                assert_eq!(rows(&got), [(1, text)], "{rules}");
                let left_out = [(LeftOut::HiddenText, hidden)];
                assert_eq!(left(&got), &left_out[..usize::from(hidden > 0)], "{rules}");
            }
            Err(column) => {
                let at = Some(At::Cell(1, 1, column));
                assert_eq!(why(got), (Why::UnreadableText, at), "{rules}");
            }
        }
    }
    for cells in ["A1,B1", "A1:", "1A", "A:1", "0:1", "AAAA:B"] {
        let got = sheet(&formatting(cells, &maybe(0, 1, "")));
        assert_eq!(why(got), (Why::Damaged, Some(At::Sheet(1))), "{cells}");
    }
    // What a person does not see at all refuses nothing.
    let hidden = r#"<cols><col min="1" max="1" width="0"/></cols>"#;
    let rules = formatting("A1", &maybe(0, 1, ""));
    let cells = data(&[row(1, "", &[r#"<c r="A1"><v>5</v></c>"#.into()])]);
    let mut out_of_sight = book(&format!("{hidden}{cells}{rules}"));
    out_of_sight.styles = format!("<dxfs><dxf>{none}</dxf></dxfs>");
    assert_eq!(left(&out_of_sight.read()), [(LeftOut::HiddenColumn, 1)]);
    // White letters are marked wherever a rule may give them.
    let white = sheet(&formatting("B1", &maybe(3, 1, ""))).expect("read");
    assert_eq!(white.white, [1]);
    let dark = sheet(&formatting("E1", &maybe(3, 1, ""))).expect("read");
    assert_eq!(dark.white, [0; 0]);
    let below = compared("lessThan", "0").replace(r#"dxfId="0""#, r#"dxfId="3""#);
    let holds = sheet(&formatting("B1", &below)).expect("read");
    assert_eq!(holds.white, [1]);
    let does_not = sheet(&formatting("A1", &below)).expect("read");
    assert_eq!(does_not.white, [0; 0]);
}

/// Each cell is looked at with each rule over it. A file that asks for more of that than any would
/// ends with a reason, and not by the reader's time.
#[test]
fn q30_more_rules_over_more_cells_than_any_file_has_end() {
    let rule = r#"<cfRule type="cellIs" operator="equal" dxfId="0" stopIfTrue="1" priority="1"><formula>5</formula></cfRule>"#;
    let over = "A:A ".repeat(99_999);
    let end = |rows: u32| {
        let cells: Vec<String> = (1..=rows)
            .map(|n| row(n, "", &[format!(r#"<c r="A{n}"><v>5</v></c>"#)]))
            .collect();
        let mut book = book(&format!(
            r#"{}<conditionalFormatting sqref="{over}">{rule}</conditionalFormatting>"#,
            data(&cells)
        ));
        book.styles = r#"<dxfs><dxf><font><color rgb="FFFFFFFF"/></font></dxf></dxfs>"#.to_string();
        book.read()
    };
    assert_eq!(end(1_000).expect("read").white.len(), 1_000);
    assert_eq!(why(end(11_000)), (Why::TooLarge, None));
}

#[test]
fn q30_a_value_its_format_does_not_show_is_left_out_and_said() {
    let mut hiding = book(&data(&[row(
        1,
        "",
        &[
            cell("A1", "part"),
            r#"<c r="B1" s="1"><v>5</v></c>"#.into(),
            r#"<c r="C1" s="1" t="s"><v>0</v></c>"#.into(),
            r#"<c r="D1" s="2" t="str"><v>CANARY</v></c>"#.into(),
            r#"<c r="E1" s="1" t="b"><v>1</v></c>"#.into(),
            r#"<c r="F1" s="1" t="e"><v>#N/A</v></c>"#.into(),
            r#"<c r="G1" s="2"><v>-5</v></c>"#.into(),
        ],
    )]));
    hiding.strings = "<si><t>CANARY</t></si>".into();
    hiding.styles = r#"<numFmts><numFmt numFmtId="170" formatCode=";;;"/><numFmt numFmtId="171" formatCode="0;-0;0;&quot;approved&quot;"/></numFmts><cellXfs><xf/><xf numFmtId="170"/><xf numFmtId="171" applyNumberFormat="0"/></cellXfs>"#.into();
    let got = hiding.read();
    assert_eq!(rows(&got), [(1, "part\t\t\t\t\t#N/A\t-5")]);
    // In place of one of them a person sees another word.
    let words = (LeftOut::FormatWords, 1);
    assert_eq!(left(&got), [(LeftOut::HiddenText, 4), words]);
}

/// A sign in place of a number, or beside it, may say another number than the cell keeps.
#[test]
fn q30_a_number_its_format_shows_as_another_is_said() {
    let hidden = [(LeftOut::HiddenText, 1)];
    let added = [(LeftOut::FormatWords, 1)];
    for (code, value, reads, left_out) in [
        // A person sees only the sign.
        (r#""-""#, "250000", "", &hidden[..]),
        ("•", "250000", "", &hidden),
        ("*-", "250000", "", &hidden),
        ("#,,,", "250000", "", &hidden),
        ("#", "0", "", &hidden),
        // For a zero that is how one is written.
        (r#"0;-0;"-""#, "0", "0", &[]),
        (r#"#,##0;(#,##0);"-""#, "-250000", "-250000", &[]),
        // As if the number were below 0, or a part of a hundred, or only near it.
        (r#""-"0"#, "250000", "250000", &added),
        ("-0", "250000", "250000", &added),
        ("(0)", "250000", "250000", &added),
        ("0-", "250000", "250000", &added),
        (r"0\-", "250000", "250000", &added),
        (r#"0"%""#, "5", "5", &added),
        ("&lt;0", "5", "5", &added),
        (r#"0;"-"-0"#, "-5", "-5", &[]),
        ("[&lt;0]-0;0", "-5", "-5", &[]),
        ("[&lt;9]-0;0", "5", "5", &added),
        // These only write the number in another way.
        ("0%", "0.05", "0.05", &[]),
        ("000-00-0000", "123456789", "123456789", &[]),
        (r#"0" "000"#, "250000", "250000", &[]),
        ("0'000", "250000", "250000", &[]),
        ("0+000", "250000", "250000", &[]),
        ("0.00E+00", "250000", "250000", &[]),
        ("# ?/?", "1.5", "1.5", &[]),
        ("#,##0.00", "250000", "250000", &[]),
        ("[$€-407]#,##0.00", "250000", "250000", &[]),
        (r#"0"€""#, "250000", "250000", &[]),
        ("0.", "250000", "250000", &[]),
        ("h:mm:ss.00", "0.5", "12:00", &[]),
        // A sign of the format's own that is taken for a point: 2500.00, .250000, 2500€00.
        (r#"0"."00"#, "250000", "250000", &added),
        (r"0\.00", "250000", "250000", &added),
        (r#"0","00"#, "250000", "250000", &added),
        (r#""."0"#, "250000", "250000", &added),
        (r"\,0", "250000", "250000", &added),
        ("\"\u{2024}\"0", "250000", "250000", &added),
        ("\"\u{FF0E}\"0", "250000", "250000", &added),
        ("\"\u{FF0C}\"0", "250000", "250000", &added),
        ("\"\u{22C5}\"0", "250000", "250000", &added),
        (r#"0":"00"#, "250000", "250000", &added),
        (r#"0"/"00"#, "250000", "250000", &added),
        (r#"0"€"00"#, "250000", "250000", &added),
        ("0[$€-407]00", "250000", "250000", &added),
        ("0$00", "250000", "250000", &added),
        ("0\u{66B}00", "250000", "250000", &added),
        (r#"0.0"."0"#, "12.5", "12.5", &added),
        ("+0;-0", "5", "5", &[]),
        ("yyyy-mm-dd", "46000", "2025-12-09", &[]),
        ("General", "5", "5", &[]),
        ("General-", "5", "5", &added),
    ] {
        let mut book = book(&data(&[row(
            1,
            "",
            &[format!(r#"<c r="A1" s="1"><v>{value}</v></c>"#)],
        )]));
        let quoted = code.replace('"', "&quot;");
        book.styles = format!(
            r#"<numFmts><numFmt numFmtId="200" formatCode="{quoted}"/></numFmts><cellXfs><xf/><xf numFmtId="200"/></cellXfs>"#
        );
        let got = book.read();
        let seen = rows(&got).first().map_or("", |row| row.1);
        assert_eq!((seen, left(&got)), (reads, left_out), "{code} of {value}");
    }
    // Every sign a person may take for a point, right before the digits.
    let points = ".,‚·˙:٫،/\u{2024}\u{2027}\u{2219}\u{22C5}\u{2022}\u{3002}\u{FE50}\u{FE52}\u{FF0C}\u{FF0E}\u{FF1A}";
    for point in points.chars() {
        let code = format!("&quot;{point}&quot;0");
        let mut book = book(&data(&[row(
            1,
            "",
            &[r#"<c r="A1" s="1"><v>5</v></c>"#.into()],
        )]));
        book.styles = format!(
            r#"<numFmts><numFmt numFmtId="200" formatCode="{code}"/></numFmts><cellXfs><xf/><xf numFmtId="200"/></cellXfs>"#
        );
        assert_eq!(left(&book.read()), &added, "{point:?}");
    }
}

/// Delego reads the value a cell keeps. Where its format writes words of its own beside that, a
/// person sees more than Delego reads, and it says so.
#[test]
fn q29_words_a_format_adds_to_a_value_are_said() {
    let read = |code: &str, holds: &str, rule: &str| {
        let mut book = book(&format!("{}{rule}", data(&[row(1, "", &[holds.into()])])));
        let code = code.replace('"', "&quot;");
        book.styles = format!(
            r#"<numFmts><numFmt numFmtId="200" formatCode="{code}"/></numFmts><cellXfs><xf/><xf numFmtId="200"/></cellXfs><dxfs><dxf><numFmt numFmtId="201" formatCode="&quot;NOT &quot;@;&quot;NOT &quot;0"/></dxf></dxfs>"#
        );
        let got = book.read().expect("read");
        (got.rows[0].2.clone(), got.left_out)
    };
    let number = |value: &str| format!(r#"<c r="A1" s="1"><v>{value}</v></c>"#);
    let words = r#"<c r="A1" s="1" t="str"><v>approved</v></c>"#;
    for (code, holds, reads, is_added_to) in [
        ("0.00", number("5"), "5", false),
        (r#"0 "kg""#, number("5"), "5", true),
        (r#""1"0"#, number("5"), "5", true),
        (r"\N\o 0", number("5"), "5", true),
        ("0 \u{1D40F}", number("5"), "5", true),
        ("0 \u{1F600}", number("5"), "5", false),
        // Signs, a currency's too, are not words.
        (r#"0;"("0")""#, number("-5"), "-5", false),
        ("[$€-407] 0", number("5"), "5", false),
        ("[$RON] 0", number("5"), "5", true),
        // Only the part for the value counts.
        (r#"0;"minus "0"#, number("5"), "5", false),
        (r#"0;"minus "0"#, number("-5"), "-5", true),
        (r#"yyyy" year""#, number("46000"), "2025-12-09", true),
        ("dd mmmm yyyy", number("46000"), "2025-12-09", false),
        (r#""NOT "@"#, words.into(), "approved", true),
        (r#"0" kg""#, words.into(), "approved", false),
        ("@", words.into(), "approved", false),
    ] {
        let left_out: &[_] = if is_added_to {
            &[(LeftOut::FormatWords, 1)]
        } else {
            &[]
        };
        let got = read(code, &holds, "");
        assert_eq!(
            (got.0.as_str(), &*got.1),
            (reads, left_out),
            "{code}, {holds}"
        );
    }
    // A rule of the sheet may give a cell such a format, too.
    let rule = |formula: &str| {
        format!(
            r#"<conditionalFormatting sqref="A1"><cfRule type="cellIs" operator="greaterThan" priority="1" dxfId="0"><formula>{formula}</formula></cfRule></conditionalFormatting>"#
        )
    };
    let added = [(LeftOut::FormatWords, 1)];
    assert_eq!(
        read("0", &number("5"), &rule("1")),
        ("5".into(), added.to_vec())
    );
    assert_eq!(read("0", &number("5"), &rule("9")), ("5".into(), vec![]));
}

#[test]
fn q30_letters_that_show_nothing_do_not_reach_a_model() {
    let order: String = "pay"
        .chars()
        .map(|c| char::from_u32(0xE0000 + c as u32).expect("its copy"))
        .collect();
    let mut hiding = book(&data(&[
        row(
            1,
            "",
            &[cell("A1", &format!("belt{order}")), cell("B1", &order)],
        ),
        row(
            2,
            "",
            &[
                cell("A2", "\u{200B}\u{A0}\u{FEFF}"),
                cell("B2", "x\u{200B}y"),
            ],
        ),
    ]));
    hiding.sheets[0].0 = format!("St\u{200B}ock{order}");
    let got = hiding.read();
    assert_eq!(rows(&got), [(1, "belt"), (2, "\txy")]);
    assert_eq!(left(&got), [(LeftOut::HiddenText, 3)]);
    assert_eq!(got.expect("read").sheets, ["Stock"]);
}

/// A letter that only its font gives a shape: no text says what a person sees.
#[test]
fn q30_a_letter_of_a_private_font_refuses_the_file() {
    let private = book(&data(&[row(3, "", &[cell("B3", "belt \u{E014}")])]));
    let at = Some(At::Cell(1, 3, 2));
    assert_eq!(why(private.read()), (Why::UnreadableText, at));
}

#[test]
fn q29_white_and_tiny_letters_of_a_cell_are_marked() {
    let mut marked = book(&data(&[
        row(1, "", &[r#"<c r="A1" s="1" t="s"><v>0</v></c>"#.into()]),
        row(2, "", &[r#"<c r="A2" t="s"><v>1</v></c>"#.into()]),
        row(3, "", &[r#"<c r="A3" s="2" t="s"><v>0</v></c>"#.into()]),
        row(4, "", &[r#"<c r="A4" s="3"><v>4</v></c>"#.into()]),
        row(5, "", &[r#"<c r="A5" s="4"><v>5</v></c>"#.into()]),
        row(6, "", &[cell("A6", "plain"), r#"<c r="B6" s="1"/>"#.into()]),
    ]));
    marked.strings = r#"<si><t>words</t></si><si><r><t>seen </t></r><r><rPr><sz val="1"/><color rgb="FFFDFDFD"/></rPr><t>hardly</t></r></si>"#.into();
    marked.styles = r#"<fonts><font><sz val="11"/></font><font><color theme="0"/></font><font><sz val="2.5"/></font><font><color indexed="9"/></font><font><color theme="0" tint="-0.5"/></font></fonts><cellXfs><xf/><xf fontId="1"/><xf fontId="2"/><xf fontId="3"/><xf fontId="4"/></cellXfs>"#.into();
    let table = marked.read().expect("read");
    assert_eq!(table.rows.len(), 6);
    assert_eq!((table.white, table.tiny), (vec![1, 2, 4], vec![2, 3]));
}

/// White, in each form a file may say it: by its parts, by its number in the old table or in the
/// file's own, as a shade of the theme's, and by the number format.
#[test]
fn q29_white_letters_of_a_cell_are_known_in_every_form() {
    let theme = |light: &str| {
        let xml = format!(
            r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="x"><a:dk1><a:srgbClr val="222222"/></a:dk1><a:lt1><a:srgbClr val="{light}"/></a:lt1><a:dk2><a:srgbClr val="FFFFFF"/></a:dk2></a:clrScheme></a:themeElements></a:theme>"#
        );
        ("xl/theme/theme1.xml".to_string(), xml.into_bytes())
    };
    let link = format!(r#"<Relationship Id="th" Type="{REL}/theme" Target="theme/theme1.xml"/>"#);
    let own = r#"<colors><indexedColors><rgbColor rgb="00000000"/><rgbColor rgb="00000000"/><rgbColor rgb="00FFFFFF"/></indexedColors></colors>"#;
    let read = |colour: &str, code: &str, light: Option<&str>, more: &str| {
        let mut book = book(&data(&[row(
            1,
            "",
            &[r#"<c r="A1" s="1"><v>5</v></c>"#.into()],
        )]));
        book.styles = format!(
            r#"<numFmts><numFmt numFmtId="170" formatCode="{code}"/></numFmts><fonts><font/><font><color {colour}/></font></fonts><cellXfs><xf/><xf fontId="1" numFmtId="170"/></cellXfs>{more}"#
        );
        if let Some(light) = light {
            book.links = link.clone();
            book.others = vec![theme(light)];
        }
        !book.read().expect("read").white.is_empty()
    };
    for (colour, is_white) in [
        (r#"indexed="65""#, true),
        (r#"indexed="9""#, true),
        (r#"indexed="1""#, true),
        (r#"indexed="64""#, false),
        (r#"indexed="2""#, false),
        (r#"auto="1""#, false),
        (r#"rgb="FF000000" tint="1""#, true),
        (r#"rgb="FF000000" tint="0.5""#, false),
        (r#"rgb="FFFFFFFF" tint="-0.05""#, true),
        (r#"rgb="FFFFFFFF" tint="-0.15""#, false),
        (r#"theme="0""#, true),
        (r#"theme="1""#, false),
        (r#"theme="1" tint="1""#, true),
    ] {
        assert_eq!(read(colour, "0", None, ""), is_white, "{colour}");
    }
    // The theme's own colours, and the file's own table.
    assert!(!read(r#"theme="0""#, "0", Some("224466"), ""));
    assert!(read(r#"theme="0""#, "0", Some("FEFEFE"), ""));
    assert!(read(r#"theme="3""#, "0", Some("224466"), ""), "dk2");
    assert!(read(r#"indexed="2""#, "0", None, own));
    assert!(!read(r#"indexed="1""#, "0", None, own));
    // A format's colour counts over the font's.
    let (dark, white) = (r#"rgb="FF000000""#, r#"rgb="FFFFFFFF""#);
    for (code, is_white) in [
        ("[White]0", true),
        ("[white]General", true),
        ("[Color2]0", true),
        ("[Red]0", false),
        ("[Black]0", false),
        ("[Green]0", false),
        ("[Blue]0", false),
        ("[yellow]0", false),
        ("[Magenta]0", false),
        ("[Cyan]0", false),
        ("0;[White]0", false),
        ("[Color3]0", false),
    ] {
        assert_eq!(read(dark, code, None, ""), is_white, "{code}");
        let of_white = is_white || code.starts_with("0;");
        assert_eq!(read(white, code, None, ""), of_white, "{code} on white");
    }
    // Words have the colour of the part of the format that is for them.
    for (code, is_white) in [
        ("0;0;0;[White]@", true),
        ("[White]0;0;0;@", false),
        ("[White]@", true),
    ] {
        let mut book = book(&data(&[row(
            1,
            "",
            &[r#"<c r="A1" s="1" t="str"><v>words</v></c>"#.into()],
        )]));
        book.styles = format!(
            r#"<numFmts><numFmt numFmtId="170" formatCode="{code}"/></numFmts><cellXfs><xf/><xf numFmtId="170"/></cellXfs>"#
        );
        let got = book.read().expect("read");
        assert_eq!(!got.white.is_empty(), is_white, "{code} for words");
    }
}

/// Text in a row or a column too small for letters is on the sheet, and hard to see.
#[test]
fn q29_text_in_a_very_small_cell_is_marked() {
    let sheet = |layout: &str, high: &str| {
        let cells = [cell("A2", "belt"), cell("B2", "")];
        book(&format!("{layout}{}", data(&[row(2, high, &cells)])))
            .read()
            .expect("read")
            .tiny
    };
    let wide = |wide: &str| format!(r#"<cols><col min="1" max="1" width="{wide}"/></cols>"#);
    for (layout, high, is_tiny) in [
        (String::new(), r#"ht="2" customHeight="1""#, true),
        (String::new(), r#"ht="2""#, false),
        (String::new(), r#"ht="5" customHeight="1""#, false),
        (wide("0.2"), "", true),
        (wide("1"), "", false),
        (
            r#"<sheetFormatPr defaultRowHeight="2" customHeight="1"/>"#.into(),
            "",
            true,
        ),
        (r#"<sheetFormatPr defaultColWidth="0.2"/>"#.into(), "", true),
        (
            format!(r#"<sheetFormatPr defaultColWidth="0.2"/>{}"#, wide("9")),
            "",
            false,
        ),
    ] {
        let expected: &[u32] = if is_tiny { &[2] } else { &[] };
        assert_eq!(sheet(&layout, high), expected, "{layout} {high}");
    }

    // Cells that are one have the room of all their columns that are shown.
    let one = |columns: &str, wide: &str| {
        let listed = columns.split(' ').enumerate().map(|(at, more)| {
            let at = at + 1;
            format!(r#"<col min="{at}" max="{at}" width="{wide}" {more}/>"#)
        });
        let listed: String = listed.collect();
        let sheet = format!(
            "<cols>{listed}</cols>{}{}",
            data(&[row(2, "", &[cell("A2", "belt")])]),
            merges(&["A2:C2"])
        );
        book(&sheet).read().expect("read").tiny
    };
    let hidden = r#"hidden="1""#;
    assert_eq!(one("  ", "0.15"), [2]);
    assert_eq!(one("  ", "0.3"), [0; 0]);
    assert_eq!(one(&format!(" {hidden} {hidden}"), "0.3"), [2]);
}

/// Excel makes letters that are to shrink as small as it takes for all of them to fit their cell.
#[test]
fn q29_letters_made_too_small_to_fit_their_cell_are_marked() {
    let read = |wide: u32, letters: usize, looks: &str, merged: bool| {
        let words = "a".repeat(letters);
        let shrunk = cell("A1", &words).replace("<c ", r#"<c s="1" "#);
        let merge = if merged {
            merges(&["A1:C1"])
        } else {
            String::new()
        };
        let mut book = book(&format!(
            r#"<cols><col min="1" max="3" width="{wide}"/></cols>{}{merge}"#,
            data(&[row(1, "", &[shrunk])])
        ));
        book.styles =
            format!(r#"<cellXfs><xf/><xf applyAlignment="0"><alignment {looks}/></xf></cellXfs>"#);
        !book.read().expect("read").tiny.is_empty()
    };
    let fits = r#"shrinkToFit="1""#;
    for (wide, letters, looks, merged, is_tiny) in [
        (10, 20, fits, false, false),
        (10, 40, fits, false, true),
        (5, 10, fits, false, false),
        (5, 20, fits, false, true),
        (40, 100, fits, false, false),
        (20, 100, fits, false, true),
        // With the other two columns there is room enough.
        (10, 40, fits, true, false),
        (3, 40, fits, true, true),
        (3, 40, "", false, false),
        (3, 40, r#"shrinkToFit="0""#, false, false),
        (3, 40, r#"shrinkToFit="1" horizontal="center""#, false, true),
        // Excel breaks or repeats these, or lets them go up the cell.
        (3, 40, r#"shrinkToFit="1" wrapText="1""#, false, false),
        (3, 40, r#"shrinkToFit="1" horizontal="fill""#, false, false),
        (
            3,
            40,
            r#"shrinkToFit="1" horizontal="justify""#,
            false,
            false,
        ),
        (
            3,
            40,
            r#"shrinkToFit="1" horizontal="distributed""#,
            false,
            false,
        ),
        (3, 40, r#"shrinkToFit="1" textRotation="90""#, false, false),
        (3, 40, r#"shrinkToFit="1" textRotation="255""#, false, false),
        (3, 40, r#"shrinkToFit="1" textRotation="1""#, false, true),
    ] {
        let got = read(wide, letters, looks, merged);
        assert_eq!(got, is_tiny, "{letters} letters in {wide}, {looks}");
    }
}

/// In a symbol font a letter is another sign than the one the file has.
#[test]
fn q29_letters_of_a_symbol_font_in_a_cell_are_the_signs_they_draw() {
    let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme name="x"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Wingdings"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
    let shared = |n: u32, style: u32| format!(r#"<c r="A1" s="{style}" t="s"><v>{n}</v></c>"#);
    let own = |style: u32, kind: &str, holds: &str| {
        format!(r#"<c r="A1" s="{style}" t="{kind}">{holds}</c>"#)
    };
    let read = |cell: String| {
        let mut book = book(&data(&[row(1, "", &[cell, crate::cell("B1", "end")])]));
        book.links =
            format!(r#"<Relationship Id="th" Type="{REL}/theme" Target="theme/theme1.xml"/>"#);
        book.others = vec![("xl/theme/theme1.xml".into(), theme.as_bytes().to_vec())];
        book.styles = r#"<fonts><font><name val="Calibri"/></font><font><name val="Wingdings"/></font><font><name val="Calibri"/><scheme val="minor"/></font><font><name val="Webdings"/></font><font><name val="Drawn by hand"/><charset val="2"/></font><font><name val="Wingdings"/><scheme val="major"/></font></fonts><cellXfs><xf/><xf fontId="1" applyFont="0"/><xf fontId="2"/><xf fontId="3"/><xf fontId="4"/><xf fontId="5"/></cellXfs>"#.into();
        book.strings = [
            "<t>ü</t>",
            r#"<r><t>ü</t></r><r><rPr><rFont val="Calibri"/></rPr><t xml:space="preserve"> ü done</t></r>"#,
            r#"<r><t xml:space="preserve">5 </t></r><r><rPr><rFont val="Symbol"/></rPr><t>m</t></r><r><rPr><rFont val="Calibri"/></rPr><t>g</t></r>"#,
            r#"<r><rPr><rFont val="Webdings"/></rPr><t>a</t></r>"#,
            "<t>\u{AD}</t>",
            "<t>_x00FC_</t>",
            r#"<t xml:space="preserve">  </t>"#,
        ]
        .map(|holds| format!("<si>{holds}</si>"))
        .concat();
        book.read()
    };
    for (cell, seen) in [
        (shared(0, 0), "ü\tend"),
        (shared(0, 1), "✓\tend"),
        (shared(0, 2), "✓\tend"),
        (shared(0, 5), "ü\tend"),
        (shared(1, 0), "ü ü done\tend"),
        (shared(1, 1), "✓ ü done\tend"),
        (shared(2, 0), "5 µg\tend"),
        (shared(4, 0), "\tend"),
        // Other fonts do not show this one.
        (shared(4, 1), "✴\tend"),
        (shared(5, 1), "✓\tend"),
        (shared(6, 1), "\tend"),
        (own(1, "str", "<v>ü</v>"), "✓\tend"),
        (own(1, "inlineStr", "<is><t>ü</t></is>"), "✓\tend"),
        (
            own(
                1,
                "inlineStr",
                r#"<is><r><rPr><rFont val="Arial"/></rPr><t>ü</t></r></is>"#,
            ),
            "ü\tend",
        ),
        // The value of a number is what a reading gives, whatever draws it.
        (own(1, "n", "<v>5</v>"), "5\tend"),
    ] {
        assert_eq!(rows(&read(cell.clone())), [(1, seen)], "{cell}");
    }
    for cell in [
        shared(3, 0),
        shared(0, 3),
        shared(0, 4),
        own(3, "str", "<v>a</v>"),
    ] {
        let at = Some(At::Cell(1, 1, 1));
        assert_eq!(why(read(cell.clone())), (Why::UnreadableText, at), "{cell}");
    }
}

/// A raised number is another number: ten to the sixth is no hundred and six.
#[test]
fn q29_a_raised_or_lowered_number_in_a_cell_is_said_to_be_one() {
    let runs = |runs: &[(&str, &str)]| {
        let run = |(way, text): &(&str, &str)| {
            let look = match *way {
                "" => String::new(),
                way => format!(r#"<rPr><vertAlign val="{way}"/></rPr>"#),
            };
            format!(r#"<r>{look}<t xml:space="preserve">{text}</t></r>"#)
        };
        runs.iter().map(run).collect::<String>()
    };
    let (up, down) = ("superscript", "subscript");
    let cases = [
        (runs(&[("", "10"), (up, "6"), ("", " EUR")]), "10⁶ EUR"),
        (runs(&[("", "10"), (down, "2")]), "10₂"),
        (runs(&[("", "25 m"), (up, "2")]), "25 m2"),
        (runs(&[("", "10"), ("baseline", "6")]), "106"),
        // A cell that is raised as a whole says one number.
        (runs(&[(up, "10"), (up, "6")]), "106"),
    ];
    for (holds, text) in &cases {
        let cell = format!(r#"<c t="inlineStr"><is>{holds}</is></c>"#);
        let own = book(&data(&[row(1, "", &[cell])])).read();
        assert_eq!(rows(&own), [(1, *text)], "{holds}");
        let mut shared = book(&data(&[row(1, "", &[r#"<c t="s"><v>0</v></c>"#.into()])]));
        shared.strings = format!("<si>{holds}</si>");
        assert_eq!(rows(&shared.read()), [(1, *text)], "{holds}");
    }
}

// ------------------------------------------------------------------------- values

#[test]
fn q29_each_kind_of_value_is_the_one_the_file_keeps() {
    let mut kinds = book(&data(&[
        row(
            1,
            "",
            &[
                r#"<c><v>1250.50</v></c>"#.into(),
                r#"<c s="1"><v>44592.75</v></c>"#.into(),
                r#"<c t="d"><v>2026-12-23T00:00:00</v></c>"#.into(),
                r#"<c t="b"><v>0</v></c>"#.into(),
                r#"<c t="str"><f>"a"&amp;"b"</f><v>a_x000A_b</v></c>"#.into(),
                r#"<c t="str"><f>""</f><v></v></c>"#.into(),
                r#"<c t="e"><f>1/0</f><v>#DIV/0!</v></c>"#.into(),
                r#"<c><v/></c>"#.into(),
                r#"<c><f>1+1</f><v>2</v></c>"#.into(),
            ],
        ),
        r#"<row><c t="inlineStr"><is><r><t>two </t></r><r><t xml:space="preserve">runs &lt;1&gt; &#x2714;</t></r></is></c></row>"#.into(),
    ]));
    kinds.more = r#"<workbookPr date1904="1"/>"#.into();
    kinds.styles = r#"<cellXfs><xf/><xf numFmtId="14"/></cellXfs>"#.into();
    let first = "1250.5\t2026-02-01 18:00\t2026-12-23\tFALSE\ta b\t\t#DIV/0!\t\t2";
    assert_eq!(rows(&kinds.read()), [(1, first), (2, "two runs <1> ✔")]);

    // By itself a workbook counts its days from 1900, with a day in it that never was.
    let days = ["0", "0.5", "1", "59", "60", "61", "46054"];
    let cells = days.map(|day| format!(r#"<c s="1"><v>{day}</v></c>"#));
    let mut kinds = book(&data(&[
        row(1, "", &cells),
        r#"<row><c t="b"><v>true</v></c><c t="b"><v>false</v></c></row>"#.into(),
        r#"<row><c s="2"><v>0.5</v></c><c s="2"><v>1.5</v></c><c s="3"><v>1.5</v></c><c s="4"><v>0.5</v></c><c s="5"><v>1.5</v></c></row>"#
            .into(),
    ]));
    kinds.styles =
        r#"<cellXfs><xf/><xf numFmtId="14"/><xf numFmtId="20"/><xf numFmtId="11"/><xf numFmtId="45"/><xf numFmtId="46"/></cellXfs>"#
            .into();
    let got = kinds.read();
    let first = "0\t0.5\t1900-01-01\t1900-02-28\t1900-02-29\t1900-03-01\t2026-02-01";
    let times = "12:00\t1900-01-01 12:00\t1.5\t12:00\t36:00";
    assert_eq!(rows(&got), [(1, first), (2, "TRUE\tFALSE"), (3, times)]);
}

/// Some programs save no result, or save 0 for every formula and say that all are still to be
/// computed. Delego computes nothing, and 0 is not what a person would see.
#[test]
fn q30_a_formula_whose_result_is_not_saved_refuses_the_file() {
    let formula = |cell: &str, more: &str| {
        let mut book = book(&data(&[
            row(1, "", &[crate::cell("A1", "price")]),
            row(3, "", &[cell.into()]),
        ]));
        book.more = more.into();
        book.read()
    };
    let at = Some(At::Cell(1, 3, 2));
    for cell in [
        r#"<c r="B3"><f>2*21</f></c>"#,
        r#"<c r="B3"><f>2*21</f><v></v></c>"#,
        r#"<c r="B3" t="str"><f>"a"</f></c>"#,
        r#"<c r="B3"><f t="shared" si="0"/></c>"#,
    ] {
        assert_eq!(why(formula(cell, "")), (Why::NoSavedResult, at), "{cell}");
    }
    let saved = r#"<c r="B3"><f>2*21</f><v>0</v></c>"#;
    for stale in [
        r#"<calcPr fullCalcOnLoad="1"/>"#,
        r#"<calcPr calcCompleted="0"/>"#,
    ] {
        assert_eq!(
            why(formula(saved, stale)),
            (Why::NoSavedResult, at),
            "{stale}"
        );
        let no_formula = formula(r#"<c r="B3"><v>7</v></c>"#, stale);
        assert_eq!(rows(&no_formula), [(1, "price"), (3, "\t7")]);
    }
    let kept = formula(saved, r#"<calcPr calcId="191029" calcCompleted="1"/>"#);
    assert_eq!(rows(&kept), [(1, "price"), (3, "\t0")]);
}

// ------------------------------------------------------------------------- sheets

#[test]
fn q29_only_visible_sheets_are_read_and_a_chart_is_a_picture() {
    let mut book = book(&data(&[row(1, "", &[cell("A1", "one")])]));
    let hidden = data(&[row(
        1,
        "",
        &[cell("A1", "CANARY"), r#"<c r="B1"><f>1</f></c>"#.into()],
    )]);
    book.sheets
        .push(("H".into(), r#"state="hidden""#.into(), hidden.clone()));
    book.sheets
        .push(("V".into(), r#"state="veryHidden""#.into(), hidden));
    let last = data(&[row(2, "", &[cell("B2", "two")])]);
    book.sheets
        .push(("Last  one".into(), r#"state="visible""#.into(), last));
    let got = book.read().expect("read");
    assert_eq!(got.sheets, ["Stock", "Last  one"]);
    assert_eq!(got.rows, [(1, 1, "one".into()), (2, 2, "\ttwo".into())]);
    assert_eq!(got.left_out, [(LeftOut::HiddenSheet, 2)]);

    // A sheet that is only a chart, seen and hidden.
    for (state, left_out) in [
        ("visible", LeftOut::Picture),
        ("hidden", LeftOut::HiddenSheet),
    ] {
        let mut book = self::book(&data(&[row(1, "", &[cell("A1", "one")])]));
        book.sheets
            .push(("Chart".into(), format!(r#"state="{state}""#), String::new()));
        let parts = book.parts().into_iter().map(|(name, text)| {
            let text = String::from_utf8(text).expect("text");
            let of_the_chart = r#"worksheet" Target="worksheets/sheet2.xml""#;
            let changed = text.replace(
                of_the_chart,
                r#"chartsheet" Target="worksheets/sheet2.xml""#,
            );
            (name, changed.into_bytes())
        });
        let got = read(&archive(&parts.collect::<Vec<_>>())).expect("read");
        assert_eq!(got.rows, [(1, 1, "one".to_string())], "{state}");
        assert_eq!(got.left_out, [(left_out, 1)], "{state}");
    }
}

/// Excel shows nothing of a workbook whose windows are all hidden.
#[test]
fn q30_a_workbook_with_no_window_to_see_is_hidden() {
    let hidden = r#"<workbookView visibility="hidden"/>"#;
    for (windows, is_seen) in [
        ("", true),
        ("<workbookView/>", true),
        (r#"<workbookView minimized="1" xWindow="900000"/>"#, true),
        // Excel takes this for one that is seen.
        (r#"<workbookView visibility="veryHidden"/>"#, true),
        (hidden, false),
        (&hidden.repeat(2), false),
        (&format!("<workbookView/>{hidden}"), true),
        (&format!("{hidden}<workbookView/>"), true),
    ] {
        let mut book = book(&data(&[row(1, "", &[cell("A1", "belt")])]));
        book.more = format!("<bookViews>{windows}</bookViews>");
        let got = book.read().expect("read");
        assert_eq!(got.rows.len(), usize::from(is_seen), "{windows}");
        let left_out: &[_] = if is_seen {
            &[]
        } else {
            &[(LeftOut::HiddenSheet, 1)]
        };
        assert_eq!(got.left_out, left_out, "{windows}");
    }
}

/// A sheet is cited by its name. Two a person cannot tell apart would make a citation name both.
#[test]
fn q30_two_sheets_that_look_alike_refuse_the_file() {
    let two = |first: &str, second: &str, more: &str| {
        let mut book = book("");
        book.sheets[0].0 = first.into();
        book.sheets
            .push((second.into(), more.into(), String::new()));
        book.read()
    };
    for second in ["Stock", "Sto\u{200B}ck", " Stock\u{A0}", "_x0053_tock"] {
        let got = two("Stock", second, "");
        assert_eq!(
            why(got),
            (Why::SameSheetNames, Some(At::Sheet(2))),
            "{second:?}"
        );
        assert!(
            two("Stock", second, r#"state="hidden""#).is_ok(),
            "{second:?}"
        );
    }
    // One accented letter may be one character or two, and looks the same.
    for (first, second) in [("Café", "Cafe\u{301}"), ("Cafe\u{301}", "Café")] {
        let got = two(first, second, "");
        assert_eq!(why(got), (Why::SameSheetNames, Some(At::Sheet(2))));
    }
    assert!(two("Café", "Cafe", "").is_ok());
    assert!(two("Cafe\u{301} 1", "Café 2", "").is_ok());
    assert!(two("Cafe\u{301}", "Bare\u{301}", "").is_ok());
    assert_eq!(
        why(two("A", "\u{E014}", "")),
        (Why::UnreadableText, Some(At::Sheet(2)))
    );
    let got = two("Q 1", "Q\u{2003}\u{2003}1", "");
    assert_eq!(why(got), (Why::SameSheetNames, Some(At::Sheet(2))));
    assert!(two("Q1", "Q 1", "").is_ok());
    assert_eq!(
        why(two("A", "\u{200B} ", "")),
        (Why::Damaged, Some(At::Sheet(2)))
    );
    assert_eq!(why(two("A", &"b".repeat(256), "")), (Why::TooLarge, None));
    assert!(two("A", &"b".repeat(255), "").is_ok());
}

#[test]
fn q29_what_stands_beside_the_cells_is_counted() {
    let mut beside = book(&data(&[row(
        1,
        "",
        &[
            cell("A1", "belt"),
            r#"<c r="B1" t="e" vm="1"><v>#VALUE!</v></c>"#.into(),
        ],
    )]));
    let rel = |kind: &str, target: &str| {
        format!(r#"<Relationship Id="{kind}" Type="{REL}/{kind}" Target="{target}"/>"#)
    };
    beside.links = r#"<Relationship Id="p" Type="http://schemas.microsoft.com/office/2022/10/relationships/richValueRel" Target="richData/richValueRel.xml"/>"#.into();
    beside.sheet_links = [
        rel("comments", "../comments1.xml"),
        rel("drawing", "../drawings/drawing1.xml"),
        rel("package", "../embeddings/inner.xlsx"),
        r#"<Relationship Id="t" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/t.xml"/><Relationship Id="h" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://canary.example/" TargetMode="External"/>"#.into(),
    ]
    .concat();
    let xdr = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    let mc = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    beside.others = [
        ("xl/comments1.xml", format!(r#"<comments xmlns="{MAIN}"><commentList><comment ref="A1"><text><t>CANARY</t></text></comment><comment ref="B1"/></commentList></comments>"#)),
        ("xl/threadedComments/t.xml", "<x><threadedComment/></x>".to_string()),
        ("xl/embeddings/inner.xlsx", "CANARY".to_string()),
        ("xl/drawings/drawing1.xml", format!(r#"<d:wsDr xmlns:d="{xdr}" xmlns:mc="{mc}"><d:twoCellAnchor><d:grpSp><d:pic/><d:sp><d:txBody>CANARY</d:txBody></d:sp></d:grpSp></d:twoCellAnchor><mc:AlternateContent><mc:Choice Requires="d"><d:graphicFrame/></mc:Choice><mc:Fallback><d:sp/></mc:Fallback></mc:AlternateContent><d:cxnSp/></d:wsDr>"#)),
    ]
    .map(|(name, text)| (name.to_string(), text.into_bytes()))
    .to_vec();
    beside.knows_beside(1, 0);
    let got = beside.read();
    assert_eq!(rows(&got), [(1, "belt")]);
    let others = [(LeftOut::EmbeddedFile, 1), (LeftOut::Picture, 4)];
    assert_eq!(left(&got), [&[(LeftOut::Comment, 2)], &others[..]].concat());
    // A conversation is counted by itself when the file has no old comment for it.
    beside.sheet_links = beside
        .sheet_links
        .replacen(&rel("comments", "../comments1.xml"), "", 1);
    beside.others.remove(0);
    let got = beside.read();
    assert_eq!(left(&got), [&[(LeftOut::Comment, 1)], &others[..]].concat());
}

/// A cell may hold more than a value: a picture, a country, an error Excel had no name for when the
/// format was made. All are kept as an error, and only their kinds say what a person sees.
#[test]
fn q30_an_error_that_stands_for_something_else_is_no_error() {
    let rich = "http://schemas.microsoft.com/office";
    let read = |kinds: &str| {
        let error = r#"<c r="B1" t="e" vm="1"><v>#VALUE!</v></c>"#;
        let mut book = book(&data(&[row(1, "", &[cell("A1", "a"), error.into()])]));
        book.links = format!(
            r#"<Relationship Id="q" Type="{rich}/2017/06/relationships/rdRichValueStructure" Target="richData/s.xml"/>"#
        );
        let kinds = kinds
            .split_whitespace()
            .map(|kind| format!(r#"<s t="{kind}"><k n="x"/></s>"#));
        let part = format!(
            r#"<rvStructures xmlns="{rich}/spreadsheetml/2017/richdata">{}</rvStructures>"#,
            kinds.collect::<String>()
        );
        book.others = vec![("xl/richData/s.xml".into(), part.into_bytes())];
        book.knows_beside(1, 0);
        book.read()
    };
    for kinds in ["_localImage", "_webimage _localImage"] {
        let got = read(kinds);
        assert_eq!(rows(&got), [(1, "a")], "{kinds}");
        assert_eq!(left(&got), [(LeftOut::Picture, 1)], "{kinds}");
    }
    assert_eq!(rows(&read("_error")), [(1, "a\t#VALUE!")]);
    for kinds in ["_linkedentity2", "_localImage _error", "_error _entity"] {
        let at = Some(At::Cell(1, 1, 2));
        assert_eq!(why(read(kinds)), (Why::UnreadableText, at), "{kinds}");
    }
}

/// An error is one of a few. Excel does not open a file that calls other words one, but to repair
/// it, and shows a small one as what it is.
#[test]
fn q30_words_that_are_said_to_be_an_error_are_damaged() {
    let read = |formula: &str, error: &str| {
        let error = format!(r#"<c r="A1" t="e">{formula}<v>{error}</v></c>"#);
        let got = book(&data(&[row(1, "", &[error])])).read();
        got.map(|got| got.rows[0].2.clone()).map_err(|why| why.why)
    };
    for formula in ["", "<f>1/0</f>"] {
        for error in [
            "#NULL!",
            "#DIV/0!",
            "#VALUE!",
            "#REF!",
            "#NAME?",
            "#NUM!",
            "#N/A",
            "#BUSY!",
            "#GETTING_DATA",
        ] {
            assert_eq!(read(formula, error), Ok(error.to_string()));
        }
        assert_eq!(read(formula, " #name? "), Ok("#NAME?".to_string()));
        for words in ["CANARY", "#CANARY!", "#REF! CANARY", "#SPILL!", "7"] {
            assert_eq!(read(formula, words), Err(Why::Damaged), "{words}");
        }
    }
}

/// Excel computes a formula again when it opens the file. The words the file keeps for it are read,
/// with a mark: a person may see others.
#[test]
fn q29_words_a_formula_gave_are_marked() {
    let shared = "<si><t>words</t></si>";
    let read = |cells: &[&str]| {
        let rows: Vec<String> = (1..)
            .zip(cells)
            .map(|(n, cell)| row(n, "", &[cell.to_string()]))
            .collect();
        let mut book = book(&data(&rows));
        book.strings = shared.into();
        let got = book.read().expect("read");
        assert_eq!(got.rows.len(), cells.len());
        got.computed
    };
    let array = r#"<c t="str"><f t="array" ref="A1:A3">B1:B3</f><v>words</v></c>"#;
    for (cells, computed) in [
        (vec![r#"<c t="str"><f>B1</f><v>words</v></c>"#], vec![1]),
        (vec![r#"<c t="s"><f>B1</f><v>0</v></c>"#], vec![1]),
        (
            vec![r#"<c t="inlineStr"><f>B1</f><is><t>words</t></is></c>"#],
            vec![1],
        ),
        (vec![r#"<c t="str"><v>words</v></c>"#], vec![]),
        (vec![r#"<c t="b"><f>1=2</f><v>1</v></c>"#], vec![1]),
        (vec![r#"<c t="b"><v>1</v></c>"#], vec![]),
        // These say no words of their own.
        (vec![r#"<c><f>B1</f><v>1</v></c>"#], vec![]),
        (vec![r#"<c t="e"><f>1/0</f><v>#DIV/0!</v></c>"#], vec![]),
        // One formula may fill the cells after its own, which only keep their values.
        (
            vec![
                array,
                r#"<c t="str"><v>two</v></c>"#,
                r#"<c t="s"><v>0</v></c>"#,
                r#"<c t="s"><v>0</v></c>"#,
            ],
            vec![1, 2, 3],
        ),
        // Each fills cells of its own.
        (
            vec![
                &array.replace("A1:A3", "A1:A2"),
                r#"<c t="str"><v>two</v></c>"#,
                r#"<c t="str"><v>by itself</v></c>"#,
                &array.replace("A1:A3", "A4:A5"),
                r#"<c t="str"><v>five</v></c>"#,
                r#"<c t="str"><v>by itself</v></c>"#,
            ],
            vec![1, 2, 4, 5],
        ),
        // One beside it does not end what the first fills.
        (
            vec![
                &(array.to_string() + r#"<c t="str"><f t="array" ref="B1">C1</f><v>x</v></c>"#),
                r#"<c t="str"><v>two</v></c>"#,
                r#"<c t="str"><v>three</v></c>"#,
            ],
            vec![1, 2, 3],
        ),
        (
            vec![
                r#"<c t="s"><v>0</v></c>"#,
                r#"<c r="A2"><f t="dataTable" ref="A2:A3" r1="B1"/><v>5</v></c>"#,
                r#"<c t="str"><v>two</v></c>"#,
            ],
            vec![3],
        ),
    ] {
        assert_eq!(read(&cells), computed, "{cells:?}");
    }
}

/// The formula of several cells stands in the first of them. Where it does not, Excel opens the
/// file only to repair it.
#[test]
fn q30_a_formula_of_cells_that_stands_in_another_is_damaged() {
    let read = |at: usize, of: &str| {
        let cells = [1, 2, 3].map(|n| {
            let formula = format!(r#"<f t="array" ref="{of}">B1:B3</f>"#);
            let formula = if n == at { &*formula } else { "" };
            let cell = format!(r#"<c t="str">{formula}<v>words</v></c>"#);
            row(n as u32, "", &[cell])
        });
        book(&data(&cells)).read()
    };
    assert!(read(1, "A1:A3").is_ok());
    for (at, of) in [(2, "A1:A3"), (3, "A1:A3"), (1, "A2:A3"), (3, "A1:A2")] {
        assert_eq!(why(read(at, of)).0, Why::Damaged, "{at}, {of}");
    }
}

/// What is known beside a cell stands in a part of its own. Excel does not open a file whose cell
/// names more than there is, but to repair it.
#[test]
fn q30_a_cell_that_names_what_the_file_does_not_know_is_damaged() {
    let read = |says: &str, known: Option<[usize; 2]>| {
        let holds = [
            format!(r#"<c r="A1" {says}><v>5</v></c>"#),
            format!(r#"<c r="A1" t="e" {says}><v>#VALUE!</v></c>"#),
        ];
        holds.map(|holds| {
            let mut book = book(&data(&[row(1, "", &[holds])]));
            if let Some([values, cells]) = known {
                book.knows_beside(values, cells);
            }
            book.read().map(|got| got.rows[0].2.clone())
        })
    };
    let seen = || [Ok("5".to_string()), Ok("#VALUE!".to_string())];
    for (says, known) in [
        ("", None),
        (r#"vm="0" cm="0""#, None),
        (r#"cm="1""#, Some([0, 1])),
        (r#"vm="2""#, Some([2, 0])),
    ] {
        assert_eq!(read(says, known), seen(), "{says}");
    }
    for (says, known) in [
        (r#"vm="1""#, None),
        (r#"cm="1""#, None),
        (r#"vm="1""#, Some([0, 1])),
        (r#"cm="1""#, Some([1, 0])),
        (r#"vm="3""#, Some([2, 0])),
    ] {
        for got in read(says, known) {
            assert_eq!(got.expect_err(says).why, Why::Damaged, "{says}");
        }
    }
}

// ------------------------------------------------------------------------- two forms

const FORMS: &str = r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:odd="http://canary.example/odd" xmlns:late="http://schemas.microsoft.com/office/spreadsheetml/2099/main""#;

fn two(needs: &str, choice: &str, fallback: &str) -> String {
    format!(
        r#"<mc:AlternateContent {FORMS}><mc:Choice {needs}>{choice}</mc:Choice><mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"#
    )
}

/// Excel shows one of two forms wherever they stand, also inside a row and a cell. Read as if
/// they were not there, what a person sees would be missing with nothing to say so.
#[test]
fn q30_of_two_forms_the_one_excel_shows_is_read() {
    let known = r#"Requires="x14""#;
    let sheet = [
        two(
            known,
            r#"<cols><col min="4" max="4" hidden="1"/></cols>"#,
            "",
        ),
        "<sheetData>".to_string(),
        two(
            known,
            &row(1, "", &[cell("A1", "a row")]),
            &row(1, "", &[cell("A1", "CANARY-1")]),
        ),
        row(
            2,
            "",
            &[
                two(known, &cell("A2", "a cell"), &cell("A2", "CANARY-2")),
                // Excel does not know this one, and Word does.
                two(
                    r#"Requires="x14 v""#,
                    &cell("B2", "CANARY-3"),
                    &cell("B2", "beside"),
                ),
                cell("D2", "CANARY-4"),
            ],
        ),
        format!(
            r#"<row r="3"><c r="A3">{}</c><c r="B3" t="inlineStr"><is>{}</is></c></row>"#,
            two(known, "<v>7</v>", "<v>8</v>"),
            two(r#"Requires="odd""#, "<t>CANARY-5</t>", "<t>words</t>"),
        ),
        "</sheetData>".to_string(),
    ]
    .concat();
    let got = book(&sheet).read();
    assert_eq!(
        rows(&got),
        [(1, "a row"), (2, "a cell\tbeside"), (3, "7\twords")]
    );
    assert_eq!(left(&got), [(LeftOut::HiddenColumn, 1)]);

    // The same in the parts the sheets share.
    let mut shared = book(&data(&[row(
        1,
        "",
        &[r#"<c r="A1" t="s" s="1"><v>1</v></c>"#.into()],
    )]));
    shared.strings = two(
        known,
        "<si><t>zero</t></si><si><t>one</t></si>",
        "<si><t>CANARY</t></si>",
    );
    shared.styles = format!(
        "<fonts><font/>{}</fonts><cellXfs><xf/><xf fontId=\"1\"/></cellXfs>",
        two(
            known,
            r#"<font><color rgb="FFFFFFFF"/></font>"#,
            "<font/><font/>"
        )
    );
    let got = shared.read();
    assert_eq!(rows(&got), [(1, "one")]);
    assert_eq!(got.expect("read").white, [1]);
}

/// Excel opens none of these. For the last, a later Excel may show the first form and this one
/// the second, so no one can say what a person sees.
#[test]
fn q30_two_forms_no_program_writes_refuse_the_file() {
    let (a, b) = (
        row(1, "", &[cell("A1", "a")]),
        row(1, "", &[cell("A1", "b")]),
    );
    let forms = |holds: &str| {
        format!("<sheetData><mc:AlternateContent {FORMS}>{holds}</mc:AlternateContent></sheetData>")
    };
    let choice = |needs: &str| format!("<mc:Choice {needs}>{a}</mc:Choice>");
    let fallback = format!("<mc:Fallback>{b}</mc:Fallback>");
    let known = choice(r#"Requires="x14""#);
    for (about, holds, reason) in [
        (
            "the last form first",
            format!("{fallback}{known}"),
            Why::Damaged,
        ),
        (
            "two last forms",
            format!("{fallback}{fallback}"),
            Why::Damaged,
        ),
        (
            "a last form after the end",
            format!("{known}{fallback}{known}"),
            Why::Damaged,
        ),
        (
            "a form for no one",
            format!("{}{fallback}", choice("")),
            Why::Damaged,
        ),
        (
            "a form for nothing",
            format!("{}{fallback}", choice(r#"Requires="""#)),
            Why::Damaged,
        ),
        (
            "a prefix with no name",
            choice(r#"Requires="none""#),
            Why::Damaged,
        ),
        ("neither form", format!("<odd:x/>{known}"), Why::Damaged),
        (
            "a later program's",
            format!("{}{fallback}", choice(r#"Requires="late""#)),
            Why::UnreadableText,
        ),
    ] {
        let got = book(&forms(&holds)).read();
        assert_eq!(why(got), (reason, Some(At::Sheet(1))), "{about}");
    }
    // Rules that make Excel read an element it does not know as if it were not there.
    for rule in [
        r#"mc:Ignorable="odd" mc:ProcessContent="odd:x""#,
        r#"mc:MustUnderstand="odd""#,
    ] {
        let sheet = format!("<sheetData {FORMS} {rule}><odd:x>{a}</odd:x></sheetData>");
        let at = Some(At::Sheet(1));
        assert_eq!(
            why(book(&sheet).read()),
            (Why::UnreadableText, at),
            "{rule}"
        );
    }
    let sheet =
        format!(r#"<sheetData {FORMS} mc:Ignorable="odd">{a}<odd:x>{b}</odd:x></sheetData>"#);
    assert_eq!(rows(&book(&sheet).read()), [(1, "a")]);
}

// ------------------------------------------------------------------------- damaged and hostile

#[test]
fn q30_a_sheet_no_program_writes_is_damaged() {
    let a = cell("A1", "belt");
    for (about, sheet) in [
        ("a cell twice", data(&[row(1, "", &[a.clone(), a.clone()])])),
        (
            "cells out of order",
            data(&[row(1, "", &[cell("B1", "x"), a.clone()])]),
        ),
        (
            "a cell of another row",
            data(&[row(2, "", std::slice::from_ref(&a))]),
        ),
        (
            "a cell with no place",
            data(&[row(1, "", &[cell("AAAA1", "x")])]),
        ),
        (
            "a cell with no column",
            data(&[row(1, "", &[cell("1", "x")])]),
        ),
        (
            "a cell with a sign",
            data(&[row(1, "", &[cell("A+1", "x")])]),
        ),
        (
            "a cell past the last column",
            data(&[row(1, "", &[cell("XFE1", "x")])]),
        ),
        (
            "rows out of order",
            data(&[row(2, "", &[]), row(1, "", std::slice::from_ref(&a))]),
        ),
        ("row 0", data(&[row(0, "", &[])])),
        ("a row past the last", data(&[row(1_048_577, "", &[])])),
        (
            "no such style",
            data(&[r#"<row r="1"><c r="A1" s="9"><v>1</v></c></row>"#.into()]),
        ),
        (
            "a number that is none",
            data(&[r#"<row><c><v>1,5</v></c></row>"#.into()]),
        ),
        (
            "a number without end",
            data(&[r#"<row><c><v>1e999</v></c></row>"#.into()]),
        ),
        (
            "a kind that is none",
            data(&[r#"<row><c t="x"><v>1</v></c></row>"#.into()]),
        ),
        (
            "two values",
            data(&[r#"<row><c><v>1</v><v>2</v></c></row>"#.into()]),
        ),
        (
            "columns after the rows",
            format!(
                r#"{}<cols><col min="1" max="1" hidden="1"/></cols>"#,
                data(&[row(1, "", std::slice::from_ref(&a))])
            ),
        ),
        (
            "rows twice",
            format!("{0}{0}", data(&[row(1, "", std::slice::from_ref(&a))])),
        ),
        (
            "a column twice",
            format!(
                r#"<cols><col min="1" max="2" width="9"/><col min="2" max="3" hidden="1"/></cols>{}"#,
                data(&[])
            ),
        ),
        (
            "text after the end",
            "</worksheet>belt<worksheet>".to_string(),
        ),
        (
            "a second sheet in one",
            "</worksheet><worksheet>".to_string(),
        ),
        (
            "an entity of its own",
            data(&[row(1, "", &[cell("A1", "&canary;")])]),
        ),
        (
            "a flag that is none",
            data(&[row(1, r#"hidden="perhaps""#, &[])]),
        ),
        (
            "an attribute twice",
            data(&[row(1, r#"ht="1" ht="2""#, &[])]),
        ),
        ("an element that does not close", "<sheetData>".to_string()),
    ] {
        assert_eq!(
            why(book(&sheet).read()),
            (Why::Damaged, Some(At::Sheet(1))),
            "{about}"
        );
    }
}

/// The parts, each changed by `change`.
fn changed(name: &str, change: impl Fn(&str) -> String) -> Got {
    let mut parts = book(&data(&[row(1, "", &[cell("A1", "belt")])])).parts();
    let part = parts.iter_mut().find(|part| part.0 == name).expect(name);
    part.1 = change(std::str::from_utf8(&part.1).expect("text")).into_bytes();
    read(&archive(&parts))
}

#[test]
fn q30_a_workbook_is_held_to_what_it_says_it_is() {
    let same = |text: &str| text.to_string();
    assert_eq!(rows(&changed("xl/workbook.xml", same)), [(1, "belt")]);
    for encoding in ["utf-8", "UTF8", "US-ASCII", "ascii"] {
        let got = changed("xl/workbook.xml", |text| text.replace("UTF-8", encoding));
        assert_eq!(rows(&got), [(1, "belt")], "{encoding}");
    }
    let book = "xl/workbook.xml";
    let types = "[Content_Types].xml";
    let sheet = "xl/worksheets/sheet1.xml";
    let links = "xl/_rels/workbook.xml.rels";
    type Change = (&'static str, &'static str, &'static str, Why);
    let changes: [Change; 18] = [
        // Excel opens none of these but to repair it.
        (links, "sharedStrings.xml", "none.xml", Why::Damaged),
        (links, "/xl/styles.xml", "/xl/none.xml", Why::Damaged),
        (sheet, " t=\"inlineStr\"", "", Why::Damaged),
        (
            types,
            "sheet.main+xml",
            "sheet.macroEnabled.main+xml",
            Why::Macros,
        ),
        (
            types,
            "sheet.main+xml",
            "template.main+xml",
            Why::NotItsFormat,
        ),
        (types, "<Types ", "<Kinds ", Why::Damaged),
        (
            "_rels/.rels",
            "/officeDocument\"",
            "/other\"",
            Why::NotItsFormat,
        ),
        (
            "_rels/.rels",
            "Target=",
            "TargetMode=\"External\" Target=",
            Why::NotItsFormat,
        ),
        (
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/none.xml",
            Why::NotItsFormat,
        ),
        (book, "r:id=\"s1\"", "", Why::Damaged),
        (book, "r:id=\"s1\"", "r:id=\"s9\"", Why::Damaged),
        (book, "sheetId=", "state=\"odd\" sheetId=", Why::Damaged),
        (
            book,
            "encoding=\"UTF-8\"",
            "encoding=\"ISO-8859-1\"",
            Why::Damaged,
        ),
        (links, "/worksheet\"", "/dialogsheet\"", Why::Macros),
        // A sheet of the macros before VBA, whatever its name and whatever it is linked as.
        (
            types,
            "<Override ",
            "<Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.ms-excel.macrosheet+xml\"/><Override ",
            Why::Macros,
        ),
        (
            links,
            "worksheets/sheet1.xml",
            "../../../none.xml",
            Why::Damaged,
        ),
        (sheet, MAIN, "http://canary.example/main", Why::Damaged),
        (
            sheet,
            "<worksheet ",
            "<!DOCTYPE worksheet><worksheet ",
            Why::Damaged,
        ),
    ];
    for (part, from, to, reason) in changes {
        let got = changed(part, |text| {
            assert!(text.contains(from), "{part}: no {from}");
            text.replacen(from, to, 1)
        });
        let about = format!("{part}: {to}");
        assert_eq!(got.expect_err(&about).why, reason, "{about}");
    }
}

/// The stricter form of the format has other names for the same things.
#[test]
fn q29_the_strict_form_of_a_workbook_is_read_too() {
    let mut parts = book(&data(&[row(1, "", &[cell("A1", "belt")])])).parts();
    for (_, bytes) in &mut parts {
        let text = std::str::from_utf8(bytes).expect("text");
        let strict = text
            .replace(MAIN, "http://purl.oclc.org/ooxml/spreadsheetml/main")
            .replace(
                REL,
                "http://purl.oclc.org/ooxml/officeDocument/relationships",
            );
        *bytes = strict.into_bytes();
    }
    assert_eq!(rows(&read(&archive(&parts))), [(1, "belt")]);
}

/// Excel shows some words of a cell in another order than the file has them. A person who reads
/// from the left would read others than a model.
#[test]
fn q30_words_seen_in_another_order_refuse_the_file() {
    const HE: &str = "\u{5D0}\u{5D1}";
    let styles = |order: &str| {
        format!(
            r#"<fonts><font/></fonts><cellXfs><xf/><xf applyAlignment="1"><alignment {order}/></xf></cellXfs>"#
        )
    };
    let signed = "\u{200F}Aa \u{200F}Bb";
    // The words, and whether they are seen as they are in a cell that says nothing of their order,
    // in one from left to right, and in one from right to left.
    for (text, by_itself, from_left, from_right) in [
        ("Aa Bb Cc", true, true, true),
        ("Aa 11 22", true, true, true),
        ("11.22.33", true, true, true),
        ("\u{200E}Aa 11", true, true, true),
        ("\u{200E}1 250", true, true, false),
        (HE, true, true, true),
        ("1 250", true, true, false),
        ("-5", true, true, false),
        (".5", true, true, false),
        ("11 Bb 33", true, true, false),
        ("Aa \u{200F}Bb", true, true, false),
        ("Aa \u{5D0} Bb", true, true, false),
        ("\u{200F}1 250", false, false, false),
        ("\u{202B}Aa \u{200F}Bb\u{202C}", false, false, false),
        ("11 \u{200F}22", false, false, false),
        (signed, false, false, false),
    ] {
        for (order, is_shown_so) in [
            ("", by_itself),
            (r#"readingOrder="0""#, by_itself),
            (r#"readingOrder="1""#, from_left),
            (r#"readingOrder="2""#, from_right),
        ] {
            let own = format!(r#"<c r="B2" s="1" t="inlineStr"><is><t>{text}</t></is></c>"#);
            let shared = r#"<c r="B2" s="1" t="s"><v>0</v></c>"#.to_string();
            for held in [own, shared] {
                let other = [
                    row(1, "", &[cell("A1", "Other words")]),
                    row(2, "", &[held]),
                ];
                let mut file = book(&data(&other));
                file.styles = styles(order);
                file.strings = format!("<si><t>{text}</t></si>");
                let place = At::Cell(1, 2, 2);
                let refusal = Refusal {
                    why: Why::UnreadableText,
                    at: Some(place),
                };
                assert_eq!(
                    file.read().err(),
                    (!is_shown_so).then_some(refusal),
                    "{text:?} {order}"
                );
                // Whatever else the file holds: nobody may see that.
                file.strings += &format!("<si><t>{}</t></si>", HE.repeat(20));
                let line = [
                    cell("A1", &HE.repeat(20)),
                    r#"<c r="B1" s="1" t="s"><v>0</v></c>"#.into(),
                ];
                file.sheets[0].2 = data(&[row(1, "", &line)]);
                let got = file.read();
                assert_eq!(got.is_ok(), is_shown_so, "{text:?} {order} in Hebrew");
            }
        }
    }
    // Signs of Hebrew and Arabic do as their letters do, and so do numbers after either. In a cell
    // from left to right, and in one from right to left.
    for sign in [
        "\u{5BE}", "\u{5C3}", "\u{5F3}", "\u{5F4}", "\u{61F}", "\u{61B}", "\u{6D4}",
    ] {
        for (text, in_left, in_right) in [
            (format!("{sign}22 33"), false, false),
            (format!("{sign}-22"), false, false),
            (format!("{sign} Aa {sign} Bb"), false, false),
            (format!("Aa {sign} Bb"), true, false),
            (format!("Aa {sign} 22 33 Bb"), false, false),
            (format!("Aa {sign} -22 Bb"), false, false),
            (format!("Aa {sign} 22 Bb"), true, false),
            (format!("Aa 22 {sign} 33 Bb"), true, false),
            (format!("Aa 22{sign} 33 Bb"), false, false),
        ] {
            for (order, is_shown_so) in [("1", in_left), ("2", in_right)] {
                let mut file = book(&data(&[row(
                    1,
                    "",
                    &[r#"<c r="A1" s="1" t="s"><v>0</v></c>"#.into()],
                )]));
                file.styles = styles(&format!(r#"readingOrder="{order}""#));
                file.strings = format!("<si><t>{text}</t></si>");
                assert_eq!(file.read().is_ok(), is_shown_so, "{text:?} {order}");
            }
        }
    }
    for (text, in_left, in_right) in [
        (format!("Aa Bb Cc {HE} 22 33"), false, false),
        ("Aa \u{60C} Bb".to_string(), true, true),
        ("Aa \u{66A} Bb".to_string(), true, true),
        ("\u{66A}22 33".to_string(), true, false),
        ("Aa \u{660} Bb".to_string(), true, false),
        // Word turns these, and Excel does not.
        ("Aa Bb \u{660} 22 33".to_string(), false, false),
        ("\u{662}\u{663}/\u{661}\u{662}".to_string(), true, false),
        ("Aa 22\u{200F}33 Bb".to_string(), false, false),
        ("Aa \u{202B}22 Bb Cc".to_string(), false, false),
        // One sign that makes what follows go there turns words and numbers in many ways.
        ("Aa \u{202B}Bb Cc".to_string(), false, false),
        (
            "\u{202B}Aa\u{202C} \u{202B}Bb\u{202C}".to_string(),
            false,
            false,
        ),
        ("Bb 33\u{202B} Aa".to_string(), false, false),
        ("Bb 33\u{202B}".to_string(), false, false),
        ("Aa \u{202B}-22\u{202C}".to_string(), false, false),
        ("\u{202B}".to_string(), true, true),
        ("\u{202B}Aa\u{202C}".to_string(), true, true),
        ("\u{202B}1250\u{202C}".to_string(), true, true),
        ("\u{202B}-22\u{202C}".to_string(), false, false),
        ("-\u{200F}22".to_string(), false, false),
        // A sign at an end is seen at the other one.
        ("-22kg".to_string(), true, false),
        ("22kg-".to_string(), true, false),
        ("Aa 22-".to_string(), true, false),
        ("Aa 22 -".to_string(), true, false),
        ("- Aa 22".to_string(), true, false),
        ("Aa 22\u{BD}".to_string(), true, false),
        ("11\u{2C6}22".to_string(), true, false),
        ("Aa -".to_string(), true, true),
        ("Aa 22%".to_string(), true, true),
        // An Arabic digit is a word by itself.
        ("Aa\u{663} Bb Cc".to_string(), true, false),
        ("Aa \u{663}Bb Cc".to_string(), true, false),
        ("Aa \u{66B} Bb Cc".to_string(), true, false),
        // `½` and `①` are numbers, and go as signs do.
        ("\u{2460} Aa \u{2461} Bb".to_string(), true, false),
        ("Aa \u{BD}".to_string(), true, false),
        ("\u{BD}".to_string(), true, true),
        (
            "Aa \u{200F}\u{BD} \u{BC}\u{200F} Bb".to_string(),
            false,
            false,
        ),
        ("Aa \u{5D0} \u{BD} 22 Bb".to_string(), false, false),
        ("Aa \u{5D0} 22\u{BD} Bb".to_string(), false, false),
        ("Aa \u{5D0} 22- Bb".to_string(), false, false),
        ("Aa \u{5F4}22.\u{5F4} Bb".to_string(), false, false),
        ("Aa \u{5D0} 22. \u{5D0} Bb".to_string(), false, false),
        ("Aa \u{5D0} 22. Bb".to_string(), true, false),
        ("\u{202B} Aa\u{202C}Bb".to_string(), false, false),
        // Brackets turn no words.
        ("(Aa) Bb Cc".to_string(), true, true),
        ("Aa (Bb) Cc".to_string(), true, true),
        ("Aa 22 Cafe\u{301}".to_string(), true, true),
        // Letters in a circle are letters.
        (
            "\u{24D0}\u{24D1} \u{5D0} 22 33 \u{24D2}".to_string(),
            false,
            false,
        ),
        // Word turns it, and Excel does not.
        ("Aa 22\u{663} \u{5D0} Bb".to_string(), false, false),
        ("\u{200F}22.".to_string(), false, false),
        // A number is seen beside what the sign before it touches, or with its own at its end.
        ("Aa -\u{200F}22 Bb".to_string(), false, false),
        ("Aa 22.\u{200F} 33 Bb".to_string(), false, false),
        ("Aa\u{200F} 22 Bb".to_string(), false, false),
        ("Aa\u{5D0} 22 Bb".to_string(), false, false),
        ("Aa 22.\u{5D0} 33 Bb".to_string(), false, false),
        ("Aa \u{5D0} \u{2B9}22 33 Bb".to_string(), false, false),
        ("Aa \u{5D0}\u{345} -22 Bb".to_string(), false, false),
        ("Aa 22\u{200F}".to_string(), true, true),
        // The digits of a number, also in a cell that is read from the right.
        (format!("{HE}{HE} 22\u{200F}33 Aa"), false, false),
        (format!("{HE}{HE} 2\u{200F},250 Aa"), false, false),
        (format!("{HE}{HE} 22\u{200F} 33 Aa"), true, true),
        // `>` is seen as `<` there.
        ("Aa &gt; Bb".to_string(), true, true),
        ("&gt; Bb".to_string(), true, false),
        ("22 &gt; Bb".to_string(), true, false),
        ("Aa &gt; \u{2B9}".to_string(), true, false),
        ("\u{2B9}22 Bb".to_string(), true, false),
        ("Aa &gt; 22".to_string(), true, false),
        ("&gt;".to_string(), true, false),
        ("Aa \u{200F}&gt;\u{200F} Bb".to_string(), false, false),
        ("Aa \u{200F}\u{2264}\u{200F} Bb".to_string(), false, false),
        ("Aa \u{202B}&gt;\u{202C} Bb".to_string(), false, false),
        ("Aa \u{5D0} &gt; \u{5D0} Bb".to_string(), false, false),
        ("Aa \u{5F4}&gt;\u{5F4} Bb".to_string(), false, false),
        ("\u{663}\u{664}\u{665}".to_string(), true, true),
        ("Aa \u{6F0} Bb".to_string(), true, true),
        ("\u{2067}22 33\u{2069}".to_string(), true, false),
    ] {
        for (order, is_shown_so) in [("1", in_left), ("2", in_right)] {
            let mut file = book(&data(&[row(
                1,
                "",
                &[r#"<c r="A1" s="1" t="s"><v>0</v></c>"#.into()],
            )]));
            file.styles = styles(&format!(r#"readingOrder="{order}""#));
            file.strings = format!("<si><t>{text}</t></si>");
            assert_eq!(file.read().is_ok(), is_shown_so, "{text:?} {order}");
        }
    }
    // Excel lays each line of a cell by itself, one below the other where it wraps, and side by
    // side where it does not. The words, and whether they are seen as they are in a cell that
    // wraps, from left to right and from right to left, and in one that does not.
    let long = HE.repeat(20);
    for (text, wrapped, in_one) in [
        ("1250\n3400".to_string(), [true, true], [true, false]),
        ("Aa\nBb".to_string(), [true, true], [true, false]),
        ("Aa\n".to_string(), [true, true], [true, true]),
        ("11 22\n33".to_string(), [true, false], [true, false]),
        ("11\n22 33".to_string(), [true, false], [true, false]),
        (
            "\u{200F}1250\n3400".to_string(),
            [true, true],
            [false, false],
        ),
        (
            "\u{200F}11\n22 33".to_string(),
            [false, false],
            [false, false],
        ),
        (
            "\u{202B}11\n22 33".to_string(),
            [false, false],
            [false, false],
        ),
        (
            "Aa\n\u{200F}11 22".to_string(),
            [false, false],
            [false, false],
        ),
        (
            "Aa \u{200F}Bb\n11 22".to_string(),
            [true, false],
            [true, false],
        ),
        // A line from the left is one among many in Hebrew, and so is one without letters.
        (format!("{signed}\n{long}"), [false, false], [false, false]),
        (format!("{long}\n{signed}"), [false, false], [false, false]),
        (format!("{long}\n11 22"), [false, false], [false, false]),
        (format!("11 22\n{long}"), [true, false], [true, false]),
        (format!("{long}\n1250"), [true, true], [true, true]),
        // Only a line feed begins a new line. All else of its kind stands between two parts of
        // one, wherever the cell wraps.
        ("Aa\u{2029}Bb".to_string(), [true, false], [true, false]),
        ("Aa\u{85}Bb".to_string(), [true, false], [true, false]),
        ("Aa_x000D_Bb".to_string(), [true, false], [true, false]),
        ("Aa_x0001_Bb".to_string(), [true, false], [true, false]),
        ("Aa\tBb".to_string(), [true, false], [true, false]),
        ("Aa_x000D_\nBb".to_string(), [true, true], [true, false]),
        ("Aa\u{2028}Bb".to_string(), [true, true], [true, true]),
        (
            format!("11 22\n{HE} Aa Bb Cc"),
            [true, false],
            [false, false],
        ),
    ] {
        for (wraps, shown) in [("1", wrapped), ("0", in_one)] {
            for (order, is_shown_so) in ["1", "2"].into_iter().zip(shown) {
                let holds = text.replace('\n', "&#10;");
                let cell = r#"<c r="A1" s="1" t="s"><v>0</v></c>"#.to_string();
                let mut file = book(&data(&[row(1, "", &[cell])]));
                file.styles = styles(&format!(r#"wrapText="{wraps}" readingOrder="{order}""#));
                file.strings = format!("<si><t>{holds}</t></si>");
                let got = file.read();
                assert_eq!(got.is_ok(), is_shown_so, "{text:?} {wraps} {order}");
                let own = format!(r#"<c r="A1" s="1" t="inlineStr"><is><t>{holds}</t></is></c>"#);
                file.sheets[0].2 = data(&[row(1, "", &[own])]);
                assert_eq!(file.read().is_ok(), is_shown_so, "{text:?} {wraps} {order}");
            }
        }
    }
    // A cell with no style of its own does not wrap. Text spread over the cell does by itself.
    let beside = cell("A1", "\u{200F}1250&#10;3400");
    assert!(
        book(&data(&[row(1, "", std::slice::from_ref(&beside))]))
            .read()
            .is_err()
    );
    let beside = beside.replacen("<c ", r#"<c s="1" "#, 1);
    for (how, wraps) in [
        (r#"horizontal="justify""#, true),
        (r#"horizontal="distributed""#, true),
        (r#"vertical="justify""#, true),
        (r#"vertical="distributed""#, true),
        (r#"horizontal="fill""#, false),
        (r#"vertical="center""#, false),
    ] {
        let mut file = book(&data(&[row(1, "", std::slice::from_ref(&beside))]));
        file.styles = styles(how);
        assert_eq!(file.read().is_ok(), wraps, "{how}");
    }
    let mut named = book(&data(&[row(1, "", &[cell("A1", "words")])]));
    named.sheets[0].0 = "\u{200F}12 11".into();
    let refusal = Refusal {
        why: Why::UnreadableText,
        at: Some(At::Sheet(1)),
    };
    assert_eq!(named.read().err(), Some(refusal));
}
