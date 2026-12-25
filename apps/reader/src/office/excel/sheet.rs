//! One visible sheet, read as a table: a line for each row with something to see in it, with a tab
//! between its cells (ADR-037, 6). What a person does not see there is counted (7).

use super::layout::{Layout, Merged, Position, Range, Room, row_number};
use super::rich::Rich;
use super::rules::{Over, Sight, Value};
use super::strings::Text;
use super::styles::Style;
use super::value::{number, written_date};
use super::{Behind, Book};
use crate::gathered::{Gathered, one_of};
use crate::office::names::Program;
use crate::office::xml::{Element, Space, Xml};
use crate::seen::Looks;
use crate::symbols::is_private;
use crate::{Read, refused, standing};
use delego_domain::reading::{At, LAST_COLUMN, LeftOut, Place, Refusal, Why};
use std::collections::{BTreeMap, BTreeSet};

/// The sheet's places: among the sheets of the file, for a refusal, and among those read.
#[derive(Clone, Copy)]
pub struct Numbers {
    pub in_the_file: u32,
    pub among_read: u32,
}

pub fn read(text: &str, book: &Book, numbers: Numbers, gathered: &mut Gathered) -> Read<()> {
    let layout = Layout::read(text, &book.styles, &book.windows)?;
    let mut sheet = Sheet {
        book,
        numbers,
        merged: layout.merged(),
        rules: layout.rules(),
        layout: &layout,
        moved: BTreeMap::new(),
        moved_bytes: 0,
        filled: None,
        hidden_columns: BTreeSet::new(),
        gathered,
    };
    let mut xml = Xml::new(text, Some(Program::Excel));
    xml.root(Space::Sheet, "worksheet")?;
    let mut rows_read = false;
    while let Some(part) = xml.child()? {
        let twice = ["sheetData", "cols", "sheetFormatPr", "sheetViews"]
            .iter()
            .any(|name| rows_read && part.is(Space::Sheet, name));
        if twice {
            // The layout was read before the rows, and did not see it.
            return Err(refused(Why::Damaged));
        }
        if part.is(Space::Sheet, "sheetData") {
            sheet.read_rows(&mut xml)?;
            rows_read = true;
        } else {
            xml.skip()?;
        }
    }
    xml.end()?;
    let hidden = sheet.hidden_columns.len();
    gathered.leave_out(LeftOut::HiddenColumn, hidden);
    Ok(())
}

struct Sheet<'a> {
    book: &'a Book,
    numbers: Numbers,
    layout: &'a Layout,
    merged: Merged<'a>,
    rules: Over<'a>,
    /// The values of merged cells whose first row is hidden, for the row they are seen in.
    moved: BTreeMap<Position, (String, Looks)>,
    moved_bytes: usize,
    /// The cells some formulas fill beside their own. Where there are several, those between them
    /// are taken for filled too.
    filled: Option<Range>,
    /// The hidden columns that hold something in a row that is shown.
    hidden_columns: BTreeSet<u32>,
    gathered: &'a mut Gathered,
}

impl<'a> Sheet<'a> {
    fn read_rows(&mut self, xml: &mut Xml) -> Read<()> {
        let mut last = 0;
        while let Some(row) = xml.child()? {
            if !row.is(Space::Sheet, "row") {
                xml.skip()?;
                continue;
            }
            let number = row_number(xml, &row, last)?;
            let room = self.layout.row(xml, &row, number)?;
            self.add_moved_above(number)?;
            self.merged.step_to(number)?;
            self.rules.step_to(number)?;
            self.read_row(xml, number, room)?;
            last = number;
        }
        self.add_moved_above(u32::MAX)
    }

    fn read_row(&mut self, xml: &mut Xml, row: u32, room: Room) -> Read<()> {
        let hidden = room == Room::None;
        let mut line = Line::default();
        let mut holds_something = false;
        let mut last = 0;
        while let Some(cell) = xml.child()? {
            if !cell.is(Space::Sheet, "c") {
                xml.skip()?;
                continue;
            }
            let at = position(xml, &cell, row, last)?;
            last = at.column;
            let held = self.held(xml, &cell, at)?;
            if matches!(held, Held::Nothing) {
                continue;
            }
            match self.seen_at(at, hidden) {
                Some(seen_at) => self.take(&mut line, at, seen_at, held)?,
                None if hidden => holds_something = true,
                None if self.layout.hides_column(at.column) => {
                    self.hidden_columns.insert(at.column);
                }
                None => self.gathered.leave_out(LeftOut::HiddenText, 1),
            }
        }
        if hidden {
            self.gathered
                .leave_out(LeftOut::HiddenRow, usize::from(holds_something));
            return Ok(());
        }
        self.add_moved_to(&mut line, row, LAST_COLUMN)?;
        line.looks.tiny |= room == Room::Little;
        self.add_line(row, line)
    }

    /// Where a cell's value is seen, or `None` when it is not: its row or its column is hidden, or
    /// it stands under a merged cell.
    fn seen_at(&self, at: Position, row_hidden: bool) -> Option<Position> {
        match self.merged.at(at) {
            Some(merge) if merge.first == at => self.layout.seen_at(merge),
            Some(_) => None,
            None => (!row_hidden && !self.layout.hides_column(at.column)).then_some(at),
        }
    }

    fn take(&mut self, line: &mut Line, at: Position, seen_at: Position, held: Held) -> Read<()> {
        let place = At::Cell(self.numbers.in_the_file, at.row, at.column);
        let text = match held {
            Held::Nothing => return Ok(()),
            Held::NotShown { is_added_to } => {
                self.gathered.leave_out(LeftOut::HiddenText, 1);
                self.gathered
                    .leave_out(LeftOut::FormatWords, one_of(is_added_to));
                return Ok(());
            }
            Held::Picture => {
                self.gathered.leave_out(LeftOut::Picture, 1);
                return Ok(());
            }
            Held::NoResult => return Err(standing(refused(Why::NoSavedResult), place)),
            Held::Unknown => return Err(standing(refused(Why::UnreadableText), place)),
            Held::Text(text) => text,
        };
        if text.hides_letters {
            self.gathered.leave_out(LeftOut::HiddenText, 1);
        }
        if text.is_added_to {
            self.gathered.leave_out(LeftOut::FormatWords, 1);
        }
        if text.text.is_empty() {
            return Ok(());
        }
        // Of words seen in another order a person would read others than a model.
        if text.is_turned || text.text.chars().any(is_private) {
            return Err(standing(refused(Why::UnreadableText), place));
        }
        if seen_at.row == at.row {
            self.add_moved_to(line, at.row, seen_at.column)?;
            return line.add(
                self.layout,
                seen_at.column,
                &text.text,
                text.looks,
                self.gathered,
            );
        }
        // Every value that is moved is read in the end, so none is kept beyond what may be.
        self.moved_bytes += text.text.len();
        if self.moved_bytes > self.gathered.room() {
            return Err(refused(Why::TooLarge));
        }
        self.moved
            .insert(seen_at, (text.text.into_owned(), text.looks));
        Ok(())
    }

    /// The moved values of rows above this one. The file does not list these rows, or they would
    /// have been read.
    fn add_moved_above(&mut self, row: u32) -> Read<()> {
        while let Some(first) = self.moved.keys().next().map(|at| at.row) {
            if first >= row {
                break;
            }
            let mut line = Line::default();
            self.add_moved_to(&mut line, first, LAST_COLUMN)?;
            self.add_line(first, line)?;
        }
        Ok(())
    }

    /// The moved values of a row, up to a column.
    fn add_moved_to(&mut self, line: &mut Line, row: u32, column: u32) -> Read<()> {
        while let Some(first) = self.moved.first_entry() {
            let at = *first.key();
            if at.row != row || at.column > column {
                break;
            }
            let (text, looks) = first.remove();
            self.moved_bytes -= text.len();
            line.add(self.layout, at.column, &text, looks, self.gathered)?;
        }
        Ok(())
    }

    fn add_line(&mut self, row: u32, line: Line) -> Read<()> {
        if line.text.is_empty() {
            return Ok(());
        }
        let place = Place::Row(self.numbers.among_read, row);
        self.gathered.add(&line.text, place, line.looks.marks())
    }

    /// What a cell holds, as far as a person sees it there. The reader stands in the cell, and
    /// after it when this returns.
    fn held(&mut self, xml: &mut Xml, cell: &Element, at: Position) -> Read<Held<'a>> {
        let kind = xml.value(cell, "t")?.map(|kind| kind.into_owned());
        let kind = kind.as_deref().unwrap_or("n");
        let style = self.book.styles.of(xml.number(cell, "s")?.unwrap_or(0))?;
        let has_more = self.has_more(xml, cell)?;
        let inside = Inside::read(xml, self.book)?;
        if inside.rich.is_some() && kind != "inlineStr" {
            // Excel opens no such file but to repair it.
            return Err(refused(Why::Damaged));
        }
        if inside.has_no_result(kind) || inside.formula && self.book.results_are_stale {
            return Ok(Held::NoResult);
        }
        if let Some(filled) = inside.fills {
            // Excel opens no file but to repair it where the formula of some cells stands in
            // another than the first of them.
            if filled.first != at {
                return Err(refused(Why::Damaged));
            }
            self.filled = Some(self.filled.map_or(filled, |before| before.with(filled)));
        }
        if kind == "e" {
            let error = self.error(&inside, style, has_more)?;
            return Ok(self.with_its_room(at, style, error));
        }
        let Some((value, text)) = self.value(kind, &inside, style)? else {
            return Ok(Held::Nothing);
        };
        let mut held = self.as_shown(at, style, value, text)?;
        if let Held::Text(text) = &mut held {
            let is_computed = inside.formula || self.filled.is_some_and(|cells| cells.holds(at));
            text.looks.computed = is_computed && matches!(kind, "s" | "str" | "inlineStr" | "b");
        }
        Ok(self.with_its_room(at, style, held))
    }

    /// Whether the file knows more of a cell's value than the cell says.
    fn has_more(&self, xml: &Xml, cell: &Element) -> Read<bool> {
        let of_the_value: u32 = xml.number(cell, "vm")?.unwrap_or(0);
        let of_the_cell: u32 = xml.number(cell, "cm")?.unwrap_or(0);
        let known = self.book.known_beside;
        if of_the_value > known.values || of_the_cell > known.cells {
            // Excel opens no such file but to repair it.
            return Err(refused(Why::Damaged));
        }
        Ok(of_the_value > 0)
    }

    /// What a cell holds with how much room it has there: its own columns, or those of the cells
    /// that are one with it.
    fn with_its_room(&self, at: Position, style: &Style, mut held: Held<'a>) -> Held<'a> {
        if let Held::Text(text) = &mut held {
            let merge = self.merged.at(at);
            let last = merge.map_or(at.column, |merge| merge.last.column);
            let letters = style.shrinks.then(|| text.text.chars().count());
            text.looks.tiny |= self.layout.leaves_little(at.column, last, letters);
        }
        held
    }

    /// An error is shown whatever its format. One may stand for something else.
    fn error(&self, inside: &Inside, style: &Style, has_more: bool) -> Read<Held<'a>> {
        let words = inside.value.as_deref().unwrap_or_default().trim();
        if words.is_empty() {
            return Ok(Held::Nothing);
        }
        let error = ERRORS
            .iter()
            .find(|error| error.eq_ignore_ascii_case(words));
        // Excel opens a file with any other only to repair it.
        let error = error.ok_or(refused(Why::Damaged))?;
        Ok(match self.book.behind_errors {
            Behind::Pictures if has_more => Held::Picture,
            Behind::Others if has_more => Held::Unknown,
            _ => Held::Text(Text::of_a_value(error, style.looks)),
        })
    }

    /// The value of a cell that is no error, and its text. `None` when it has none.
    fn value(
        &self,
        kind: &str,
        inside: &Inside,
        style: &Style,
    ) -> Read<Option<(Value, Option<Text<'a>>)>> {
        let book = self.book;
        let damaged = refused(Why::Damaged);
        let of_the_cell = |rich: &Rich| Read::Ok((Value::Words, Some(Text::of(rich, style)?)));
        if kind == "inlineStr" {
            return Ok(match (&inside.rich, &inside.value) {
                (Some(rich), _) => Some(of_the_cell(rich)?),
                // Excel shows nothing of a text that stands where a number would.
                (None, Some(words)) if !words.trim().is_empty() => Some((Value::Words, None)),
                _ => None,
            });
        }
        let words = inside.value.as_deref().unwrap_or_default();
        let value = words.trim();
        if value.is_empty() {
            return Ok(None);
        }
        let of_a_value = |text: &str| Some(Text::of_a_value(text, style.of_words));
        Ok(Some(match kind {
            "s" => {
                let at = value.parse().map_err(|_| damaged)?;
                let text = book.strings.of(at, style)?;
                (Value::Words, Some(text))
            }
            "str" => of_the_cell(&Rich::plain(words)?)?,
            "b" => match value {
                "1" | "true" => (Value::Words, of_a_value("TRUE")),
                "0" | "false" => (Value::Words, of_a_value("FALSE")),
                _ => return Err(damaged),
            },
            "d" => {
                let date = written_date(value).ok_or(damaged)?;
                let is_shown = !style.shape.hides(1.0);
                (Value::Day, of_a_value(&date).filter(|_| is_shown))
            }
            "n" => {
                let value = number(value).ok_or(damaged)?;
                let is_hidden_zero =
                    value == 0.0 && self.layout.hides_zeros && !style.shape.has_own_zero();
                let text = style.shape.number(value, book.from_1904);
                let colour = style.shape.colour_of(value);
                let looks = book.styles.palette.with_format(style.looks, colour);
                let text = text.filter(|_| !is_hidden_zero);
                let text = text.map(|text| Text::of_a_value(&text, looks));
                (Value::Number(value), text)
            }
            _ => return Err(damaged),
        }))
    }

    /// What is seen of a value: its format may show nothing of it, and a rule of the sheet may give
    /// it another format, or white letters.
    fn as_shown(
        &self,
        at: Position,
        style: &Style,
        value: Value,
        text: Option<Text<'a>>,
    ) -> Read<Held<'a>> {
        let is_empty = |text: &Text| text.text.is_empty() && !text.hides_letters;
        if text.as_ref().is_some_and(is_empty) {
            return Ok(Held::Nothing);
        }
        let hides_words = matches!(value, Value::Words) && style.shape.hides_words();
        let is_added_to =
            style.shape.adds_words(value.number()) || self.rules.may_add_words(at.column, value)?;
        let Some(mut text) = text.filter(|_| !hides_words) else {
            return Ok(Held::NotShown { is_added_to });
        };
        match self.rules.sight(at.column, value)? {
            Sight::Seen => {}
            Sight::Hidden => return Ok(Held::NotShown { is_added_to }),
            Sight::Unknown => return Ok(Held::Unknown),
        }
        text.looks.white |= self.rules.may_whiten(at.column, value);
        text.is_added_to = is_added_to;
        Ok(Held::Text(text))
    }
}

/// What a cell holds, as far as a reading cares.
enum Held<'a> {
    Nothing,
    /// A value its format shows nothing of, or something else in place of.
    NotShown {
        is_added_to: bool,
    },
    Picture,
    NoResult,
    /// Something of which the file does not say what a person sees.
    Unknown,
    Text(Text<'a>),
}

/// The errors a file may name. Excel keeps those it added later as `#VALUE!`, with more beside it.
const ERRORS: [&str; 9] = [
    "#NULL!",
    "#DIV/0!",
    "#VALUE!",
    "#REF!",
    "#NAME?",
    "#NUM!",
    "#N/A",
    "#BUSY!",
    "#GETTING_DATA",
];

/// The parts of a cell.
#[derive(Default)]
struct Inside {
    formula: bool,
    /// The cells its formula gives a value.
    fills: Option<Range>,
    value: Option<String>,
    rich: Option<Rich>,
}

impl Inside {
    fn read(xml: &mut Xml, book: &Book) -> Read<Inside> {
        let mut inside = Inside::default();
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "v") && inside.value.is_none() {
                inside.value = Some(xml.words()?.into_owned());
            } else if part.is(Space::Sheet, "is") && inside.rich.is_none() {
                inside.rich = Some(Rich::read(xml, &book.styles.palette)?);
            } else if part.is(Space::Sheet, "v") || part.is(Space::Sheet, "is") {
                return Err(refused(Why::Damaged));
            } else {
                // Of a formula only that it is there, and for which cells: Delego computes nothing.
                if part.is(Space::Sheet, "f") {
                    inside.formula = true;
                    let kind = xml.value(&part, "t")?;
                    if matches!(kind.as_deref(), Some("array" | "dataTable")) {
                        let cells = xml.value(&part, "ref")?;
                        let cells = cells.and_then(|cells| Range::named(&cells));
                        inside.fills = Some(cells.ok_or(refused(Why::Damaged))?);
                    }
                }
                xml.skip()?;
            }
        }
        Ok(inside)
    }

    /// A formula's saved result may be a text with nothing in it, but no number is written so.
    fn has_no_result(&self, kind: &str) -> bool {
        let saved = match (&self.value, &self.rich) {
            (Some(value), _) => kind == "str" || !value.trim().is_empty(),
            (None, rich) => rich.is_some(),
        };
        self.formula && !saved
    }
}

/// The cell's place: its own, or the one after the last. Never one that was passed.
fn position(xml: &Xml, cell: &Element, row: u32, last: u32) -> Read<Position> {
    let damaged = refused(Why::Damaged);
    let at = match xml.value(cell, "r")? {
        Some(name) => Position::named(&name).ok_or(damaged)?,
        None => Position {
            row,
            column: last + 1,
        },
    };
    if at.row == row && at.column > last && at.column <= LAST_COLUMN {
        Ok(at)
    } else {
        Err(damaged)
    }
}

/// A row as it is put together, from its first column on.
#[derive(Default)]
struct Line {
    text: String,
    /// How many tabs it has: one for each shown column that was passed.
    tabs: u32,
    looks: Looks,
}

impl Line {
    fn add(
        &mut self,
        layout: &Layout,
        column: u32,
        text: &str,
        looks: Looks,
        gathered: &Gathered,
    ) -> Result<(), Refusal> {
        let before = layout.shown_before(column);
        // Two cells in one place cannot be: rows and merged cells were held against that.
        let tabs = before.checked_sub(self.tabs).ok_or(refused(Why::Damaged))? as usize;
        if self.text.len() + tabs + text.len() > gathered.room() {
            return Err(refused(Why::TooLarge));
        }
        self.text.extend(std::iter::repeat_n('\t', tabs));
        self.text.push_str(text);
        self.tabs = before;
        self.looks = self.looks.with(looks);
        Ok(())
    }
}
