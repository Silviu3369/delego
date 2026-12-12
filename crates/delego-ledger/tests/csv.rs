//! A CSV document read as rows (M8 T8.5; ADR-035, 3): RFC 4180, every cell text, nothing in it
//! evaluated. The import of relations rests each one on its document version and its row: the
//! row is the record's number in the file, the header being row 1.

use delego_ledger::{CsvLimits, CsvRow, csv_rows};

/// Reads `text` with room to spare: the limits have their own test.
fn read(text: &str) -> Result<Vec<CsvRow>, String> {
    csv_rows(
        text,
        CsvLimits {
            data_rows: 100,
            cells: 100,
        },
    )
}

fn cells(rows: &[CsvRow]) -> Vec<(u32, Vec<&str>)> {
    rows.iter()
        .map(|row| (row.number, row.cells.iter().map(String::as_str).collect()))
        .collect()
}

#[test]
fn plain_rows_are_numbered_from_the_header() {
    let rows = read("server,supplier\nHFX-APP01,Nordvik Hosting\nHFX-DC01,\n").expect("read");
    assert_eq!(
        cells(&rows),
        vec![
            (1, vec!["server", "supplier"]),
            (2, vec!["HFX-APP01", "Nordvik Hosting"]),
            (3, vec!["HFX-DC01", ""]),
        ]
    );
}

#[test]
fn quotes_commas_and_line_breaks_in_a_cell_are_text() {
    let text = "name,note\r\n\"Calder Software, Ltd.\",\"says \"\"hi\"\"\"\r\n\"two\nlines\",x\r\n";
    let rows = read(text).expect("read");
    assert_eq!(
        cells(&rows),
        vec![
            (1, vec!["name", "note"]),
            (2, vec!["Calder Software, Ltd.", "says \"hi\""]),
            (3, vec!["two\nlines", "x"]),
        ]
    );
}

#[test]
fn a_formula_is_read_as_its_text() {
    let rows = read("a,b\n=SUM(A1:A9),\"=HYPERLINK(\"\"x\"\")\"\n+1,@x\n").expect("read");
    assert_eq!(rows[1].cells, vec!["=SUM(A1:A9)", "=HYPERLINK(\"x\")"]);
    assert_eq!(rows[2].cells, vec!["+1", "@x"]);
}

#[test]
fn a_byte_order_mark_blank_lines_and_a_missing_last_line_break() {
    let rows = read("\u{FEFF}a,b\n\n1,2\r\n\r\n3,4").expect("read");
    // Blank lines are counted, so a row's number is its line, but give no row.
    assert_eq!(
        cells(&rows),
        vec![
            (1, vec!["a", "b"]),
            (3, vec!["1", "2"]),
            (5, vec!["3", "4"])
        ]
    );
}

#[test]
fn a_row_after_a_cell_with_a_line_break_keeps_its_record_number() {
    let rows = read("a,b\n\"x\ny\",1\n2,3\n").expect("read");
    assert_eq!(rows[2].number, 3);
}

#[test]
fn a_quote_inside_a_plain_cell_is_text() {
    let rows = read("a\n12\" monitor\n").expect("read");
    assert_eq!(rows[1].cells, vec!["12\" monitor"]);
}

#[test]
fn a_quoted_cell_never_closed_or_text_after_a_closing_quote_is_refused() {
    let open = read("a,b\n\"never closed,1\n2,3\n").expect_err("refused");
    assert!(open.contains("row 2"), "{open}");
    let after = read("a,b\n\"x\"y,1\n").expect_err("refused");
    assert!(after.contains("row 2"), "{after}");
}

#[test]
fn an_empty_document_has_no_rows() {
    assert!(read("").expect("read").is_empty());
    assert!(read("\n\n").expect("read").is_empty());
}

/// M8 T8.5 (independent review, finding 4): a document with more rows of data or more cells in a
/// row than allowed is refused as it is read, before it is all held, so a hostile file cannot
/// make Core hold millions of cells. Blank lines are no rows.
#[test]
fn more_rows_of_data_or_cells_than_allowed_refuse_the_document() {
    let limits = CsvLimits {
        data_rows: 2,
        cells: 3,
    };
    assert_eq!(
        csv_rows("a,b\n1,2\n\n\n3,4\n", limits).expect("read").len(),
        3
    );
    let rows = csv_rows("a,b\n1,2\n3,4\n5,6\n", limits).expect_err("refused");
    assert_eq!(rows, "it has more than 2 rows of data");
    let wide = csv_rows("a,b,c\n1,2,3,4\n", limits).expect_err("refused");
    assert_eq!(wide, "row 2 has more than 3 cells");
    let commas = ",".repeat(1_000);
    let header = csv_rows(&commas, limits).expect_err("refused");
    assert_eq!(header, "row 1 has more than 3 cells");
}
