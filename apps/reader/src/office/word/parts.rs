//! The parts of a table a style may give looks of their own: its first row, every second column, a
//! corner. Which of them a cell stands in rests on its place and on what the table asks for. How
//! Word counts them was asked of Word 16 (`docs/sources.md`).

use crate::Read;
use crate::office::xml::{Element, Xml};

/// From the one that counts least to the one that counts most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    OddRows,
    EvenRows,
    OddColumns,
    EvenColumns,
    LastColumn,
    FirstColumn,
    LastRow,
    FirstRow,
    LastOfLastRow,
    FirstOfLastRow,
    LastOfFirstRow,
    FirstOfFirstRow,
}

impl Part {
    /// Those that rest on which row is the last, and on which cell of a row is.
    pub const OF_THE_LAST_ROW: [Part; 3] =
        [Part::LastRow, Part::FirstOfLastRow, Part::LastOfLastRow];
    pub const OF_THE_LAST_CELL: [Part; 3] =
        [Part::LastColumn, Part::LastOfFirstRow, Part::LastOfLastRow];

    /// By the word a file has for it. Word takes no look from one with another name, nor from
    /// `wholeTable`.
    pub fn named(name: &str) -> Option<Part> {
        Some(match name {
            "band1Horz" => Part::OddRows,
            "band2Horz" => Part::EvenRows,
            "band1Vert" => Part::OddColumns,
            "band2Vert" => Part::EvenColumns,
            "lastCol" => Part::LastColumn,
            "firstCol" => Part::FirstColumn,
            "lastRow" => Part::LastRow,
            "firstRow" => Part::FirstRow,
            "seCell" => Part::LastOfLastRow,
            "swCell" => Part::FirstOfLastRow,
            "neCell" => Part::LastOfFirstRow,
            "nwCell" => Part::FirstOfFirstRow,
            _ => return None,
        })
    }

    /// For a band, whether it is one of columns.
    pub fn band(self) -> Option<bool> {
        match self {
            Part::OddRows | Part::EvenRows => Some(false),
            Part::OddColumns | Part::EvenColumns => Some(true),
            _ => None,
        }
    }
}

/// What a table asks for of its style: these parts, and none of the others.
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    first_row: bool,
    last_row: bool,
    first_column: bool,
    last_column: bool,
    rows: bool,
    columns: bool,
}

impl Default for Asked {
    /// What Word takes when the table does not say.
    fn default() -> Asked {
        Asked {
            first_row: true,
            last_row: false,
            first_column: true,
            last_column: false,
            rows: true,
            columns: false,
        }
    }
}

impl Asked {
    /// Reads a `tblLook`: a number, each bit of which stands for a part, and words that count over
    /// it.
    pub fn read(xml: &Xml, look: &Element) -> Read<Asked> {
        let bits = xml.own(look, "val")?.unwrap_or_default();
        let bits = u32::from_str_radix(bits.trim(), 16).unwrap_or(0);
        let says = |name: &str, bit: u32| -> Read<bool> {
            let own = xml.own(look, name)?;
            Ok(match own.as_deref() {
                Some(own) => matches!(own, "1" | "true" | "on"),
                None => bits & bit != 0,
            })
        };
        Ok(Asked {
            first_row: says("firstRow", 0x20)?,
            last_row: says("lastRow", 0x40)?,
            first_column: says("firstColumn", 0x80)?,
            last_column: says("lastColumn", 0x100)?,
            rows: !says("noHBand", 0x200)?,
            columns: !says("noVBand", 0x400)?,
        })
    }
}

/// Where a cell stands. Rows and cells are counted from 0, and a cell that takes many columns is
/// one like any other.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    pub row: u32,
    pub cell: u32,
    /// How many of the first rows are its head, when it is known: the first one, and those after
    /// it that are to be shown again on every page.
    pub head: u32,
    /// How many rows the table has, and how many cells the row, where something rests on it.
    pub rows: Option<u32>,
    pub cells: Option<u32>,
}

/// The parts a cell stands in, of those the style `has`, from the one that counts least. Bands take
/// as many rows, and as many columns, as `sizes` say.
pub fn parts_at(
    spot: Spot,
    asked: Asked,
    sizes: [u32; 2],
    has: impl Fn(Part) -> bool,
) -> Vec<Part> {
    let is_first_row = asked.first_row && spot.row < spot.head;
    let is_last_row = asked.last_row && spot.rows == Some(spot.row + 1);
    let is_first = asked.first_column && spot.cell == 0;
    let is_last = asked.last_column && spot.cells == Some(spot.cell + 1);
    let mut parts = Vec::new();
    // A row or a column with a look of its own is in no band, and the bands begin after it.
    let first_rows = match asked.first_row && has(Part::FirstRow) {
        true => spot.head,
        false => 0,
    };
    let first_cells = u32::from(asked.first_column && has(Part::FirstColumn));
    let row_is_apart = spot.row < first_rows || is_last_row && has(Part::LastRow);
    let cell_is_apart = spot.cell < first_cells || is_last && has(Part::LastColumn);
    if asked.rows && !row_is_apart && sizes[0] > 0 {
        let is_even = (spot.row - first_rows) / sizes[0] % 2 == 1;
        parts.push([Part::OddRows, Part::EvenRows][usize::from(is_even)]);
    }
    if asked.columns && !cell_is_apart && sizes[1] > 0 {
        let is_even = (spot.cell - first_cells) / sizes[1] % 2 == 1;
        parts.push([Part::OddColumns, Part::EvenColumns][usize::from(is_even)]);
    }
    // The only cell of a table is in both, and has the looks of neither when both have some.
    let is_alone = is_first_row
        && is_last_row
        && is_first
        && is_last
        && has(Part::FirstOfLastRow)
        && has(Part::LastOfFirstRow);
    for (is_in, part) in [
        (is_last, Part::LastColumn),
        (is_first, Part::FirstColumn),
        (is_last_row, Part::LastRow),
        (is_first_row, Part::FirstRow),
        (is_last_row && is_last, Part::LastOfLastRow),
        (is_last_row && is_first && !is_alone, Part::FirstOfLastRow),
        (is_first_row && is_last && !is_alone, Part::LastOfFirstRow),
        (is_first_row && is_first, Part::FirstOfFirstRow),
    ] {
        if is_in {
            parts.push(part);
        }
    }
    parts.retain(|part| has(*part));
    parts
}
