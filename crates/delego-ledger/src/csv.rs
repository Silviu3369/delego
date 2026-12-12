//! A CSV document read as rows (M8 T8.5; ADR-035, 3), for the import of relations by code. It
//! lives in the ledger so that the whole way from a document version's bytes to a SOURCE relation
//! is in one reviewed crate.
//!
//! Invariants protected here:
//! - Every cell is text, exactly as written between its separators: nothing in it is evaluated,
//!   so a formula (`=SUM(A1:A9)`) is the text `=SUM(A1:A9)`.
//! - RFC 4180: cells are separated by `,` and records by a line break (CRLF, LF or a lone CR). A
//!   cell that starts with `"` is quoted: it may hold `,`, line breaks and `""` (one `"`) and ends
//!   at the next lone `"`, which only a `,`, a line break or the end may follow. A `"` inside a
//!   cell that does not start with one is text.
//! - A row's number is its record's number in the file: the header is row 1. A blank line
//!   counts as a record and gives no row, so in a file without line breaks inside cells a row's
//!   number is its line. A relation rests on that number.
//! - A quoted cell never closed, or text after a closing quote, refuses the whole document: a
//!   row is never guessed.
//! - More rows of data or more cells in a row than the caller's limits refuse the document as
//!   it is read, before it is all held (independent review of T8.5, finding 4): a file of commas
//!   cannot make the reader hold millions of cells.

use std::iter::Peekable;
use std::str::Chars;

/// One record of a CSV document: its number in the file (the header is 1) and its cells, as
/// written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvRow {
    pub number: u32,
    pub cells: Vec<String>,
}

/// The most a document may hold: rows of data after its header, and cells in any row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CsvLimits {
    pub data_rows: usize,
    pub cells: usize,
}

/// The rows of a CSV document, blank lines left out, or why it cannot be read. The first row is
/// the header; at most `limits.data_rows` rows follow it.
pub fn csv_rows(text: &str, limits: CsvLimits) -> Result<Vec<CsvRow>, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut chars = text.chars().peekable();
    let mut rows = Vec::new();
    let mut number: u32 = 0;
    while chars.peek().is_some() {
        number = number
            .checked_add(1)
            .ok_or_else(|| "the document has too many rows".to_string())?;
        let (cells, blank) = record(&mut chars, number, limits.cells)?;
        if blank {
            continue;
        }
        // The header and `data_rows` rows after it.
        if rows.len() > limits.data_rows {
            return Err(format!(
                "it has more than {} rows of data",
                limits.data_rows
            ));
        }
        rows.push(CsvRow { number, cells });
    }
    Ok(rows)
}

/// Reads one record, up to and with its line break or to the end, and answers its cells and
/// whether it was a blank line (one empty cell, not quoted). More than `max_cells` cells refuse
/// it as they are read.
fn record(
    chars: &mut Peekable<Chars>,
    number: u32,
    max_cells: usize,
) -> Result<(Vec<String>, bool), String> {
    let mut cells = Vec::new();
    let mut quoted = false;
    loop {
        if cells.len() == max_cells {
            return Err(format!("row {number} has more than {max_cells} cells"));
        }
        let cell = if chars.peek() == Some(&'"') {
            chars.next();
            quoted = true;
            quoted_cell(chars, number)?
        } else {
            plain_cell(chars)
        };
        cells.push(cell);
        match chars.next() {
            Some(',') => continue,
            Some('\r') => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                break;
            }
            // A line break or the end: the cell readers stop only at these and `,`.
            _ => break,
        }
    }
    let blank = !quoted && cells.len() == 1 && cells[0].is_empty();
    Ok((cells, blank))
}

/// A cell that does not start with `"`: everything up to the next `,` or line break.
fn plain_cell(chars: &mut Peekable<Chars>) -> String {
    let mut cell = String::new();
    while let Some(&c) = chars.peek() {
        if c == ',' || c == '\n' || c == '\r' {
            break;
        }
        cell.push(c);
        chars.next();
    }
    cell
}

/// A quoted cell, its opening `"` already read: up to its closing `"`, with `""` as one `"`.
fn quoted_cell(chars: &mut Peekable<Chars>, number: u32) -> Result<String, String> {
    let mut cell = String::new();
    loop {
        match chars.next() {
            None => return Err(format!("row {number}: a quoted cell is never closed")),
            Some('"') if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            Some('"') => break,
            Some(c) => cell.push(c),
        }
    }
    match chars.peek() {
        None | Some(',') | Some('\n') | Some('\r') => Ok(cell),
        Some(_) => Err(format!("row {number}: text after a cell's closing quote")),
    }
}
