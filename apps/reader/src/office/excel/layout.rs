//! How a sheet is laid out: which columns and rows are hidden, which cells are one, and the rules
//! that change how cells look. It is read before the sheet's rows, since a file says after them
//! which cells are merged and what the rules are.
//!
//! What hides a row or a column, and where the text of a merged cell is seen when its first cell
//! is hidden, was asked of Excel 16 itself (`docs/sources.md`).

use super::rules::{Over, Rules};
use super::styles::Styles;
use crate::office::names::Program;
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::{LAST_COLUMN, LAST_ROW, Why};
use std::collections::BTreeMap;

/// The widest column, in letters, that Excel shows as hidden.
const NO_WIDTH: f64 = 0.05;
/// A row lower than this many points shows no letter.
const NO_HEIGHT: f64 = 1.0;
/// Below these there is less room than the smallest letters need that are not marked as tiny.
const LITTLE_WIDTH: f64 = 0.5;
const LITTLE_HEIGHT: f64 = 4.0;

/// How wide a letter is that is as small as those marked as tiny, where a digit of the usual size
/// is 1.
const TINY_LETTER: f64 = 0.3;

/// How wide a column is where the file does not say, and how high a row.
const USUAL_WIDTH: f64 = 8.43;
const USUAL_HEIGHT: f64 = 15.0;

/// The highest row Excel shows, whatever the file says.
const HIGHEST_ROW: f64 = 409.6;

/// More than any window shows at once: so many points of rows, and so many letters of columns.
const FILLS_A_WINDOW: [f64; 2] = [2_250.0, 1_260.0];

/// The last column's name.
const LAST_COLUMN_NAME: &str = "XFD";

/// The most ranges of merged cells a sheet may have.
const MAX_MERGES: usize = 1_000_000;

/// A cell's row and column, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub row: u32,
    pub column: u32,
}

impl Position {
    /// A cell's name, as `B12`.
    pub fn named(name: &str) -> Option<Position> {
        let letters = name.bytes().take_while(u8::is_ascii_uppercase).count();
        let (letters, digits) = name.split_at(letters);
        if !(1..=3).contains(&letters.len()) || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let column = letters.bytes().fold(0, |column, letter| {
            column * 26 + u32::from(letter - b'A') + 1
        });
        let row = digits.parse().ok()?;
        let there = (1..=LAST_ROW).contains(&row) && column <= LAST_COLUMN;
        there.then_some(Position { row, column })
    }
}

/// How much of a row or a column can be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Room {
    None,
    Little,
    #[default]
    Enough,
}

impl Room {
    fn of(size: f64, none: f64, little: f64) -> Room {
        if size < none {
            Room::None
        } else if size < little {
            Room::Little
        } else {
            Room::Enough
        }
    }

    fn of_height(height: f64) -> Room {
        Room::of(height, NO_HEIGHT, LITTLE_HEIGHT)
    }
}

/// The cells from one to another. Of cells that are one, the value stands in the first, and
/// whatever the others hold is not seen.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub first: Position,
    pub last: Position,
}

impl Range {
    pub fn named(name: &str) -> Option<Range> {
        let (first, last) = name.split_once(':').unwrap_or((name, name));
        let (first, last) = (Position::named(first)?, Position::named(last)?);
        let in_order = first.row <= last.row && first.column <= last.column;
        in_order.then_some(Range { first, last })
    }

    /// The cells a rule is for, for which Excel takes more forms: whole columns as `A:C`, whole
    /// rows as `1:3`, small letters, `$A$1`, and the last cell before the first.
    pub fn of_a_rule(name: &str) -> Option<Range> {
        let name = name.replace('$', "").to_ascii_uppercase();
        let (first, last) = name.split_once(':').unwrap_or((&name, &name));
        let whole = |first: &str, last: &str| {
            let (first, last) = (Position::named(first)?, Position::named(last)?);
            Some(Range {
                first: Position {
                    row: first.row.min(last.row),
                    column: first.column.min(last.column),
                },
                last: Position {
                    row: first.row.max(last.row),
                    column: first.column.max(last.column),
                },
            })
        };
        let of_columns = || whole(&format!("{first}1"), &format!("{last}{LAST_ROW}"));
        let of_rows = || whole(&format!("A{first}"), &format!("{LAST_COLUMN_NAME}{last}"));
        let is_a_range = name.contains(':');
        whole(first, last)
            .or_else(|| is_a_range.then(of_columns).flatten())
            .or_else(|| is_a_range.then(of_rows).flatten())
    }

    /// All the cells of two ranges, and those between them.
    pub fn with(self, other: Range) -> Range {
        let [first, last] = [
            (self.first, other.first, u32::min as fn(u32, u32) -> u32),
            (self.last, other.last, u32::max),
        ]
        .map(|(own, other, outer)| Position {
            row: outer(own.row, other.row),
            column: outer(own.column, other.column),
        });
        Range { first, last }
    }

    pub fn holds(&self, cell: Position) -> bool {
        (self.first.row..=self.last.row).contains(&cell.row)
            && (self.first.column..=self.last.column).contains(&cell.column)
    }
}

pub struct Layout {
    /// How many columns are shown up to each column, itself among them. The first is of none.
    shown: Vec<u32>,
    /// How wide those are together.
    wide: Vec<f64>,
    rows: Rows,
    /// The first and the last of each run of hidden rows, in order. Known in every sheet with
    /// merged cells.
    hidden_rows: Vec<(u32, u32)>,
    /// By their first row.
    merges: Vec<Range>,
    rules: Rules,
    /// The sheet shows no cell whose value is 0.
    pub hides_zeros: bool,
}

impl Layout {
    /// The layout of a sheet in a workbook with these windows, each shown or not.
    pub fn read(text: &str, styles: &Styles, windows: &[bool]) -> Read<Layout> {
        // An element's name stands in a file as it is, so a sheet without the word has none of
        // them, and its rows need not be read twice.
        let has_merges = text.contains("mergeCell");
        let has_rules = text.contains("cfRule");
        let mut columns = Columns::default();
        let mut rows = Rows::default();
        let mut views = Views::default();
        let mut rules = Rules::default();
        let mut hidden_rows = Vec::new();
        let mut merges = Vec::new();
        let mut xml = Xml::new(text, Some(Program::Excel));
        xml.root(Space::Sheet, "worksheet")?;
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "sheetFormatPr") {
                let width: Option<f64> = xml.number(&part, "defaultColWidth")?;
                columns.others = width.unwrap_or(USUAL_WIDTH);
                let height: Option<f64> = xml.number(&part, "defaultRowHeight")?;
                let height = height.filter(|_| matches!(xml.flag(&part, "customHeight"), Ok(true)));
                rows.listed = height.map_or(USUAL_HEIGHT, possible_height);
                rows.others = match xml.flag(&part, "zeroHeight")? {
                    true => 0.0,
                    false => rows.listed,
                };
                xml.skip()?;
            } else if part.is(Space::Sheet, "sheetViews") {
                views = Views::read(&mut xml, windows)?;
                rows.reach = views.reach(DOWN, |row| f64::from(row) * HIGHEST_ROW);
            } else if part.is(Space::Sheet, "cols") {
                columns.read(&mut xml)?;
            } else if part.is(Space::Sheet, "sheetData") {
                if has_merges || rows.listed != USUAL_HEIGHT || rows.reach.has_an_end() {
                    hidden_rows = rows.look_ahead(&mut xml, &views)?;
                } else if has_rules {
                    xml.skip()?;
                } else {
                    break;
                }
            } else if part.is(Space::Sheet, "conditionalFormatting") {
                rules.read(&mut xml, &part, styles)?;
            } else if part.is(Space::Sheet, "extLst") {
                rules.read_later(&mut xml, styles)?;
            } else if part.is(Space::Sheet, "mergeCells") {
                read_merges(&mut xml, &mut merges)?;
            } else {
                xml.skip()?;
            }
        }
        merges.sort_by_key(|merge| merge.first);
        rules.put_in_order();
        let wide = columns.wide();
        let before = |column: u32| wide[(column as usize - 1).min(wide.len() - 1)];
        columns.reach = views.reach(ACROSS, before);
        Ok(Layout {
            shown: columns.shown(),
            wide: columns.wide(),
            rows,
            hidden_rows,
            merges,
            rules,
            hides_zeros: views.hide_zeros,
        })
    }

    pub fn row(&self, xml: &Xml, row: &Element, number: u32) -> Read<Room> {
        self.rows.room(xml, row, number)
    }

    /// Whether these columns leave next to no room for this many letters. Excel makes letters that
    /// are to shrink so small that all of them have a place side by side.
    pub fn leaves_little(&self, first: u32, last: u32, letters: Option<usize>) -> bool {
        let wide = self.wide[last as usize] - self.wide[first as usize - 1];
        let least = letters.map_or(0.0, |letters| letters as f64 * TINY_LETTER);
        wide < least.max(LITTLE_WIDTH)
    }

    pub fn hides_column(&self, column: u32) -> bool {
        let at = column as usize;
        self.shown[at] == self.shown[at - 1]
    }

    /// How many of the columns before this one are shown.
    pub fn shown_before(&self, column: u32) -> u32 {
        self.shown[column as usize - 1]
    }

    /// Where the value of a merged cell is seen: its first row and its first column that are
    /// shown. `None` when all of either are hidden.
    pub fn seen_at(&self, merge: Range) -> Option<Position> {
        let (first, last) = (merge.first, merge.last);
        let before = self.shown_before(first.column);
        let columns = &self.shown[first.column as usize..=last.column as usize];
        let hidden = columns.partition_point(|shown| *shown == before);
        let column = first.column + u32::try_from(hidden).ok()?;
        let above = self.hidden_rows.partition_point(|run| run.1 < first.row);
        let row = match self.hidden_rows.get(above) {
            Some(run) if run.0 <= first.row => run.1 + 1,
            _ => first.row,
        };
        let seen = row <= last.row && column <= last.column;
        seen.then_some(Position { row, column })
    }

    /// The merged cells, for rows that are asked for in order.
    pub fn merged(&self) -> Merged<'_> {
        Merged {
            ahead: &self.merges,
            here: BTreeMap::new(),
        }
    }

    /// The same of the rules.
    pub fn rules(&self) -> Over<'_> {
        self.rules.over()
    }
}

/// The merged cells that reach the row being read, by their first column.
pub struct Merged<'a> {
    ahead: &'a [Range],
    here: BTreeMap<u32, Range>,
}

impl Merged<'_> {
    /// Takes in the merged cells that begin up to this row. Two that share a cell are a damaged
    /// file: the words of one would stand under the other.
    pub fn step_to(&mut self, row: u32) -> Read<()> {
        while let Some((merge, ahead)) = self.ahead.split_first() {
            if merge.first.row > row {
                break;
            }
            self.ahead = ahead;
            if merge.last.row >= row {
                self.take_in(*merge, row)?;
            }
        }
        Ok(())
    }

    fn take_in(&mut self, merge: Range, row: u32) -> Read<()> {
        // What ends above this row is taken away as it is met.
        while let Some((column, other)) = self.here.range(..=merge.last.column).next_back() {
            if other.last.row < row {
                let column = *column;
                self.here.remove(&column);
            } else if other.last.column >= merge.first.column {
                return Err(refused(Why::Damaged));
            } else {
                break;
            }
        }
        self.here.insert(merge.first.column, merge);
        Ok(())
    }

    pub fn at(&self, cell: Position) -> Option<Range> {
        let (_, merge) = self.here.range(..=cell.column).next_back()?;
        merge.holds(cell).then_some(*merge)
    }
}

// ------------------------------------------------------------------------- rows and columns

/// The first and the last row, or column, that can be reached in one window.
#[derive(Clone, Copy, Debug)]
struct Reach {
    first: u32,
    last: u32,
}

impl Default for Reach {
    fn default() -> Reach {
        Reach {
            first: 1,
            last: u32::MAX,
        }
    }
}

/// What can be reached in one window or another: in order, with something out of reach between each
/// and the next.
#[derive(Debug)]
struct Reaches(Vec<Reach>);

impl Default for Reaches {
    fn default() -> Reaches {
        Reaches(vec![Reach::default()])
    }
}

impl Reaches {
    fn of(mut each: Vec<Reach>) -> Reaches {
        each.sort_unstable_by_key(|reach| reach.first);
        let mut all: Vec<Reach> = Vec::new();
        for reach in each {
            let is_near = |last: &&mut Reach| reach.first <= last.last.saturating_add(1);
            match all.last_mut().filter(is_near) {
                Some(last) => last.last = last.last.max(reach.last),
                None => all.push(reach),
            }
        }
        Reaches(all)
    }

    /// Those from this row, or column, on.
    fn from(&self, first: u32) -> &[Reach] {
        &self.0[self.0.partition_point(|reach| reach.last < first)..]
    }

    fn holds(&self, number: u32) -> bool {
        let next = self.from(number).first();
        next.is_some_and(|reach| reach.first <= number)
    }

    /// Whether some are out of reach that stand after others that are not.
    fn has_an_end(&self) -> bool {
        self.0.first().is_none_or(|reach| reach.last != u32::MAX)
    }

    /// Those from one to another that are out of reach, in runs.
    fn past(&self, first: u32, last: u32) -> Vec<(u32, u32)> {
        let mut runs = Vec::new();
        let mut next = first;
        for reach in self
            .from(first)
            .iter()
            .take_while(|reach| reach.first <= last)
        {
            if next < reach.first {
                runs.push((next, reach.first - 1));
            }
            next = reach.last.saturating_add(1);
        }
        if next <= last {
            runs.push((next, last));
        }
        runs
    }
}

/// The two ways a window moves: down over the rows, and across over the columns.
const DOWN: usize = 0;
const ACROSS: usize = 1;

/// The first rows or columns a window shows, where they do not move with the others: from which
/// one on, and how many.
#[derive(Clone, Copy, Default)]
struct Fixed {
    first: u32,
    count: u32,
}

impl Fixed {
    /// What can be reached of all rows, or columns. Nothing before the fixed ones can, and when
    /// these fill the window, neither can the last of them, nor what stands after them. Says how
    /// much room is taken before each, and how much a window has.
    fn reach(self, before: impl Fn(u32) -> f64, room: f64) -> Reach {
        if self.count == 0 {
            return Reach::default();
        }
        let end = self.first.saturating_add(self.count);
        let has_room = |at: u32| before(at) - before(self.first) < room;
        let last = if has_room(end) {
            u32::MAX
        } else {
            // The last there is room for lies between one that has it and one that has not.
            let (mut last, mut too_far) = (self.first, end);
            while too_far - last > 1 {
                let between = last + (too_far - last) / 2;
                match has_room(between) {
                    true => last = between,
                    false => too_far = between,
                }
            }
            last
        };
        Reach {
            first: self.first,
            last,
        }
    }
}

/// What the windows that are shown show of a sheet.
#[derive(Default)]
struct Views {
    /// The rows and the columns each of them has fixed.
    fixed: Vec<[Fixed; 2]>,
    /// None shows a cell whose value is 0.
    hide_zeros: bool,
}

impl Views {
    fn read(xml: &mut Xml, windows: &[bool]) -> Read<Views> {
        let mut views = BTreeMap::new();
        while let Some(view) = xml.child()? {
            if !view.is(Space::Sheet, "sheetView") {
                xml.skip()?;
                continue;
            }
            // Excel opens no file whose view names no window, or one there is not, but to repair
            // it. No program writes two views for one window.
            let damaged = refused(Why::Damaged);
            let window: usize = xml.number(&view, "workbookViewId")?.ok_or(damaged)?;
            let hides_zeros =
                xml.value(&view, "showZeros")?.is_some() && !xml.flag(&view, "showZeros")?;
            let corner = xml.value(&view, "topLeftCell")?;
            let corner = corner.and_then(|name| Position::named(&name));
            let corner = corner.unwrap_or(Position { row: 1, column: 1 });
            let [down, across] = counts_of_fixed(xml)?;
            let fixed = [(corner.row, down), (corner.column, across)]
                .map(|(first, count)| Fixed { first, count });
            let is_known = window < windows.len();
            if !is_known || views.insert(window, (fixed, hides_zeros)).is_some() {
                return Err(damaged);
            }
        }
        // What one window does not show another may. One without a view shows all.
        let shown = (0..windows.len()).filter(|window| windows[*window]);
        let shown: Vec<_> = shown
            .map(|window| views.get(&window).copied().unwrap_or_default())
            .collect();
        Ok(Views {
            hide_zeros: !shown.is_empty() && shown.iter().all(|(_, hides_zeros)| *hides_zeros),
            fixed: shown.into_iter().map(|(fixed, _)| fixed).collect(),
        })
    }

    /// Which rows, or columns, can be reached in some window. Says how much room is taken before
    /// each.
    fn reach(&self, way: usize, before: impl Fn(u32) -> f64) -> Reaches {
        if self.fixed.is_empty() {
            return Reaches::default();
        }
        let room = FILLS_A_WINDOW[way];
        let each = self.fixed.iter();
        Reaches::of(each.map(|fixed| fixed[way].reach(&before, room)).collect())
    }
}

/// How many rows of a view are fixed, and how many columns. The reader stands in the view.
fn counts_of_fixed(xml: &mut Xml) -> Read<[u32; 2]> {
    let mut counts = [0; 2];
    while let Some(part) = xml.child()? {
        if part.is(Space::Sheet, "pane") {
            let state = xml.value(&part, "state")?;
            if matches!(state.as_deref(), Some("frozen" | "frozenSplit")) {
                for (count, split) in counts.iter_mut().zip(["ySplit", "xSplit"]) {
                    let split: f64 = xml.number(&part, split)?.unwrap_or(0.0);
                    // More than a sheet has are as many as it has.
                    *count = split.ceil().clamp(0.0, f64::from(LAST_ROW)) as u32;
                }
            }
        }
        xml.skip()?;
    }
    Ok(counts)
}

struct Columns {
    /// How wide those are the file lists. One that is not shown has no width.
    listed: BTreeMap<u32, f64>,
    others: f64,
    reach: Reaches,
}

impl Default for Columns {
    fn default() -> Columns {
        Columns {
            listed: BTreeMap::new(),
            others: USUAL_WIDTH,
            reach: Reaches::default(),
        }
    }
}

impl Columns {
    fn read(&mut self, xml: &mut Xml) -> Read<()> {
        let damaged = refused(Why::Damaged);
        while let Some(columns) = xml.child()? {
            if columns.is(Space::Sheet, "col") {
                let first: u32 = xml.number(&columns, "min")?.ok_or(damaged)?;
                let last: u32 = xml.number(&columns, "max")?.ok_or(damaged)?;
                let width: f64 = xml.number(&columns, "width")?.unwrap_or(0.0);
                let width = match xml.flag(&columns, "hidden")? {
                    true => 0.0,
                    false => width,
                };
                if first == 0 || first > last || last > LAST_COLUMN {
                    return Err(damaged);
                }
                for column in first..=last {
                    if self.listed.insert(column, width).is_some() {
                        return Err(damaged);
                    }
                }
            }
            xml.skip()?;
        }
        Ok(())
    }

    /// How wide a column is, when it is shown.
    fn width(&self, column: u32) -> Option<f64> {
        let width = self.listed.get(&column).copied().unwrap_or(self.others);
        (self.reach.holds(column) && width > NO_WIDTH).then_some(width)
    }

    fn shown(&self) -> Vec<u32> {
        let mut shown = vec![0];
        let mut count = 0;
        for column in 1..=LAST_COLUMN {
            count += u32::from(self.width(column).is_some());
            shown.push(count);
        }
        shown
    }

    fn wide(&self) -> Vec<f64> {
        let mut together = vec![0.0];
        let mut wide = 0.0;
        for column in 1..=LAST_COLUMN {
            wide += self.width(column).unwrap_or(0.0);
            together.push(wide);
        }
        together
    }
}

/// A row's number: its own, or the one after the last. A row that comes twice, or after a later
/// one, is a damaged file: a citation of it would name two.
pub fn row_number(xml: &Xml, row: &Element, last: u32) -> Read<u32> {
    let number = xml.number(row, "r")?.unwrap_or(last + 1);
    if number > last && number <= LAST_ROW {
        Ok(number)
    } else {
        Err(refused(Why::Damaged))
    }
}

/// How high the rows are.
struct Rows {
    /// Those the file lists and that do not say it themselves, and those it does not list.
    listed: f64,
    others: f64,
    reach: Reaches,
}

impl Default for Rows {
    fn default() -> Rows {
        Rows {
            listed: USUAL_HEIGHT,
            others: USUAL_HEIGHT,
            reach: Reaches::default(),
        }
    }
}

impl Rows {
    fn room(&self, xml: &Xml, row: &Element, number: u32) -> Read<Room> {
        if !self.reach.holds(number) {
            return Ok(Room::None);
        }
        let height = own_height(xml, row)?.unwrap_or(self.listed);
        Ok(Room::of_height(height))
    }

    /// Looks at all rows before they are read: which can be reached, and which are hidden.
    fn look_ahead(&mut self, xml: &mut Xml, views: &Views) -> Read<Vec<(u32, u32)>> {
        let mut rows: Vec<(u32, Option<f64>)> = Vec::new();
        let mut last = 0;
        while let Some(row) = xml.child()? {
            if row.is(Space::Sheet, "row") {
                last = row_number(xml, &row, last)?;
                rows.push((last, own_height(xml, &row)?));
                if xml.value(&row, "ht")?.is_some() {
                    // Excel gives those that say none their own height then, not the sheet's.
                    self.listed = USUAL_HEIGHT;
                }
            }
            xml.skip()?;
        }
        let heights = Heights::of(&rows, self);
        self.reach = views.reach(DOWN, |row| heights.before(row));
        let mut hidden = Vec::new();
        let mut next = 1;
        for (number, height) in rows {
            self.hide_unlisted(&mut hidden, next, number - 1);
            let height = height.unwrap_or(self.listed);
            if Room::of_height(height) == Room::None || !self.reach.holds(number) {
                add_run(&mut hidden, number, number);
            }
            next = number + 1;
        }
        self.hide_unlisted(&mut hidden, next, LAST_ROW);
        Ok(hidden)
    }

    /// Of the rows from one to another, which the file does not list, adds those not seen.
    fn hide_unlisted(&self, hidden: &mut Vec<(u32, u32)>, first: u32, last: u32) {
        let runs = match Room::of_height(self.others) {
            Room::None => vec![(first, last)],
            _ => self.reach.past(first, last),
        };
        for (first, last) in runs {
            if first <= last {
                add_run(hidden, first, last);
            }
        }
    }
}

/// How high a row is, when it says so.
fn own_height(xml: &Xml, row: &Element) -> Read<Option<f64>> {
    let height: Option<f64> = xml.number(row, "ht")?;
    // Excel takes a height only from a row that says it was set. Any other is as high as its text.
    let is_set = xml.flag(row, "customHeight")?;
    Ok(match height {
        _ if xml.flag(row, "hidden")? => Some(0.0),
        Some(height) if is_set => Some(possible_height(height)),
        Some(height) => Some(possible_height(height).max(USUAL_HEIGHT)),
        None => None,
    })
}

/// A height as Excel can show it.
fn possible_height(height: f64) -> f64 {
    match height.is_nan() {
        true => 0.0,
        false => height.clamp(0.0, HIGHEST_ROW),
    }
}

/// How far down each row begins.
struct Heights {
    /// Of the rows the file lists, their number, how far down they begin, and how high they are.
    listed: Vec<(u32, f64, f64)>,
    others: f64,
}

impl Heights {
    fn of(rows: &[(u32, Option<f64>)], usual: &Rows) -> Heights {
        let mut heights = Heights {
            listed: Vec::with_capacity(rows.len()),
            others: usual.others,
        };
        let mut end = (1, 0.0);
        for (number, height) in rows {
            let height = height.unwrap_or(usual.listed);
            let begins = end.1 + f64::from(number - end.0) * usual.others;
            heights.listed.push((*number, begins, height));
            end = (number + 1, begins + height);
        }
        heights
    }

    /// How high all rows above this one are together.
    fn before(&self, row: u32) -> f64 {
        let above = self.listed.partition_point(|listed| listed.0 < row);
        let (next, end) = match above.checked_sub(1).map(|last| self.listed[last]) {
            Some((number, begins, height)) => (number + 1, begins + height),
            None => (1, 0.0),
        };
        end + f64::from(row - next) * self.others
    }
}

/// Adds rows to those that are hidden, each run of them as its first and its last.
fn add_run(hidden: &mut Vec<(u32, u32)>, first: u32, last: u32) {
    match hidden.last_mut() {
        Some(run) if run.1 + 1 == first => run.1 = last,
        _ => hidden.push((first, last)),
    }
}

fn read_merges(xml: &mut Xml, merges: &mut Vec<Range>) -> Read<()> {
    while let Some(range) = xml.child()? {
        if range.is(Space::Sheet, "mergeCell") {
            let name = xml.value(&range, "ref")?.unwrap_or_default();
            if merges.len() >= MAX_MERGES {
                return Err(refused(Why::TooLarge));
            }
            merges.push(Range::named(&name).ok_or(refused(Why::Damaged))?);
        }
        xml.skip()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_between_two_windows_is_out_of_reach_to_the_last_row() {
        let reaches = |each: &[(u32, u32)]| {
            let of = |&(first, last)| Reach { first, last };
            Reaches::of(each.iter().map(of).collect())
        };
        // One row, two rows, and none between them.
        assert_eq!(reaches(&[(1, 9), (11, 20)]).past(1, 20), [(10, 10)]);
        assert_eq!(reaches(&[(12, 20), (1, 9)]).past(1, 20), [(10, 11)]);
        assert_eq!(reaches(&[(1, 9), (10, 20)]).past(1, 20), []);
        // Up to where the next one begins, past the last one, and from the middle of one.
        assert_eq!(reaches(&[(1, 9), (15, 20)]).past(1, 15), [(10, 14)]);
        assert_eq!(reaches(&[(1, 9), (15, 20)]).past(5, 14), [(10, 14)]);
        assert_eq!(
            reaches(&[(1, 9), (15, 20)]).past(1, 21),
            [(10, 14), (21, 21)]
        );
    }
}
