//! The tables of a story: each row a line, with a tab between its cells (ADR-037, 6). A cell cuts
//! off what does not fit it, and a cell pushed off the page is not seen (7).

use super::page::goes_down;
use super::parts::{Asked, Part, Spot, parts_at};
use super::sight::{Area, Column, Lay, stands_by};
use super::story::{Block, Story, goes_around_blocks, once, push};
use super::styles::{Kind, Side, Style, length, whole};
use crate::gathered::one_of;
use crate::office::xml::{Element, Space, Xml};
use crate::seen::{Looks, shows_nothing};
use crate::{Read, refused};
use delego_domain::reading::{LeftOut, Why};
use std::collections::BTreeMap;
use std::rc::Rc;

/// The most columns a row may have. Word itself keeps to 63.
const MAX_COLUMNS: u32 = 1_000;

/// What a table, or its style, says of where it stands. Lengths are in twips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Table {
    from_left: Option<f64>,
    /// How wide the file says it is.
    wide: Option<Wide>,
    /// The side of the text around it a row of it stands at.
    side: Option<Side>,
    /// Its first column is its right one.
    runs_left: Option<bool>,
    /// How much is empty between two of its cells, and around them.
    apart: Option<f64>,
    /// Its columns are as wide as the file says. Any other table Word fits on the page.
    is_fixed: Option<bool>,
    floats: Option<Floats>,
    /// What is left empty around the text in each cell.
    pub empty: Empty,
    /// The parts it asks its style for.
    pub asked: Option<Asked>,
    /// How many rows and how many columns a band of its style takes.
    pub bands: [Option<u32>; 2],
}

/// The place of a table that floats.
#[derive(Clone, Copy, Debug)]
struct Floats {
    /// It is counted from the page, and not from the text there.
    is_of_the_page: bool,
    at: f64,
    /// The side it stands at, where the file says it by a word.
    side: Option<Side>,
}

/// How wide Word makes a cell where nothing says how wide it is and nothing makes it grow: as wide
/// as a short word.
const NO_WIDTH: f64 = 400.0;

/// What a cell leaves empty beside its text in every file that says nothing else. Word puts a table
/// that much further to the left, or counts it as a part of the room.
const USUAL: f64 = 108.0;

/// What the cells before one take at least of what Word lays out itself: a letter each.
fn least(cell: &Cell) -> f64 {
    100.0 * f64::from(cell.before)
}

/// How wide a table is: in twips, or as a share of the text around it.
#[derive(Clone, Copy, Debug)]
enum Wide {
    Twips(f64),
    Share(f64),
}

impl Wide {
    fn read(xml: &Xml, element: &Element) -> Read<Option<Wide>> {
        if xml.own(element, "type")?.as_deref() != Some("pct") {
            return Ok(width(xml, element)?.map(Wide::Twips));
        }
        let says = xml.own(element, "w")?.unwrap_or_default();
        // A share is said in fiftieths of a hundredth, or with its sign.
        let (number, whole) = match says.trim().strip_suffix('%') {
            Some(number) => (number, 100.0),
            None => (says.trim(), 5_000.0),
        };
        let share = number.parse::<f64>().ok().filter(|share| share.is_finite());
        Ok(share.map(|share| Wide::Share(share / whole)))
    }

    fn of(self, room: f64) -> f64 {
        match self {
            Wide::Twips(wide) => wide,
            Wide::Share(share) => share * room,
        }
    }
}

impl Table {
    /// Reads the element the reader stands in, a `tblPr`. Gives the name of the table's style.
    pub fn read(&mut self, xml: &mut Xml) -> Read<Option<String>> {
        let mut style = None;
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "tblStyle") => {
                    style = xml.own(&part, "val")?.map(|name| name.into_owned());
                }
                (Space::Word, "tblInd") => self.from_left = width(xml, &part)?,
                (Space::Word, "tblW") => self.wide = Wide::read(xml, &part)?,
                (Space::Word, "jc") => self.side = Some(side(xml, &part)?),
                (Space::Word, "bidiVisual") => self.runs_left = Some(xml.is_on(&part)?),
                (Space::Word, "tblCellSpacing") => self.apart = gap(xml, &part)?,
                (Space::Word, "tblLayout") => {
                    self.is_fixed = Some(xml.own(&part, "type")?.as_deref() == Some("fixed"));
                }
                (Space::Word, "tblpPr") => {
                    // The first page is taken for all: its outer side is the right one.
                    let side = xml.own(&part, "tblpXSpec")?.map(|word| match &*word {
                        "center" => Side::Middle,
                        "right" | "outside" => Side::End,
                        _ => Side::Start,
                    });
                    self.floats = Some(Floats {
                        is_of_the_page: xml.own(&part, "horzAnchor")?.as_deref() == Some("page"),
                        at: length(xml, &part, "tblpX")?.unwrap_or(0.0),
                        side,
                    });
                }
                (Space::Word, "tblCellMar") => {
                    self.empty.read(xml)?;
                    continue;
                }
                (Space::Word, "tblLook") => self.asked = Some(Asked::read(xml, &part)?),
                (Space::Word, "tblStyleRowBandSize") => {
                    self.bands[0] = Some(whole(xml, &part)?);
                }
                (Space::Word, "tblStyleColBandSize") => {
                    self.bands[1] = Some(whole(xml, &part)?);
                }
                _ => {}
            }
            xml.skip()?;
        }
        Ok(style)
    }

    /// Takes out what Word goes by only where a table itself says it.
    pub fn is_of_a_style(&mut self) {
        (self.asked, self.runs_left) = (None, None);
    }

    pub fn over(self, below: Table) -> Table {
        Table {
            from_left: self.from_left.or(below.from_left),
            wide: self.wide.or(below.wide),
            side: self.side.or(below.side),
            runs_left: self.runs_left.or(below.runs_left),
            apart: self.apart.or(below.apart),
            is_fixed: self.is_fixed.or(below.is_fixed),
            floats: self.floats.or(below.floats),
            empty: self.empty.over(below.empty),
            asked: self.asked.or(below.asked),
            bands: [0, 1].map(|way| self.bands[way].or(below.bands[way])),
        }
    }

    /// Whether where its cells stand rests on how wide the whole of a row is.
    fn rests_on_the_row(&self) -> bool {
        self.runs_left()
            || self.side.unwrap_or_default() != Side::Start
            || self.floats.is_some_and(|floats| floats.side.is_some())
            || self.apart.is_some_and(|apart| apart > 0.0)
    }

    fn runs_left(&self) -> bool {
        self.runs_left == Some(true)
    }

    /// How far a row this wide begins from the left of the text around it, which has this much
    /// room. Word moves a table that floats by a length back from the left of the page.
    fn begins(&self, around: &Area, room: f64, wide: f64) -> f64 {
        let at = |side: Side, room: f64| match side {
            Side::Start => 0.0,
            Side::Middle => (room - wide) / 2.0,
            Side::End => room - wide,
        };
        if let Some(floats) = self.floats {
            let (left, room) = match floats.is_of_the_page {
                true => (around.before, around.before + around.after),
                false => (0.0, room),
            };
            return match floats.side {
                Some(side) => at(side, room) - left,
                None => (floats.at - left).max(-around.before),
            };
        }
        let from_left = self.from_left.unwrap_or(0.0);
        match (self.side.unwrap_or_default(), self.runs_left()) {
            (Side::Start, false) => from_left,
            (Side::Start, true) => at(Side::End, room) - from_left,
            (Side::Middle, _) => at(Side::Middle, room),
            (Side::End, false) => at(Side::End, room),
            (Side::End, true) => 0.0,
        }
    }
}

/// The side a table, or a row of it, stands at.
fn side(xml: &Xml, element: &Element) -> Read<Side> {
    Ok(match xml.own(element, "val")?.as_deref() {
        Some("center") => Side::Middle,
        Some("right" | "end") => Side::End,
        _ => Side::Start,
    })
}

/// How much is left empty between two cells. Word leaves that much beside each of them.
fn gap(xml: &Xml, element: &Element) -> Read<Option<f64>> {
    Ok(width(xml, element)?.map(|gap| gap.max(0.0) * 2.0))
}

/// A width in twips. `None` for one in another measure, which Word works out by itself.
fn width(xml: &Xml, element: &Element) -> Read<Option<f64>> {
    match xml.own(element, "type")?.as_deref() {
        None | Some("dxa") => length(xml, element, "w"),
        _ => Ok(None),
    }
}

/// What is left empty above, before and after the text of a cell.
#[derive(Clone, Copy, Debug, Default)]
pub struct Empty {
    above: Option<f64>,
    below: Option<f64>,
    before: Option<f64>,
    after: Option<f64>,
}

impl Empty {
    pub fn read(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(side) = xml.child()? {
            let own = match side.named() {
                (Space::Word, "top") => Some(&mut self.above),
                (Space::Word, "bottom") => Some(&mut self.below),
                (Space::Word, "left" | "start") => Some(&mut self.before),
                (Space::Word, "right" | "end") => Some(&mut self.after),
                _ => None,
            };
            if let Some(own) = own {
                *own = width(xml, &side)?.or(*own);
            }
            xml.skip()?;
        }
        Ok(())
    }

    pub fn over(self, below: Empty) -> Empty {
        Empty {
            above: self.above.or(below.above),
            below: self.below.or(below.below),
            before: self.before.or(below.before),
            after: self.after.or(below.after),
        }
    }
}

/// A table as it is read.
struct Open<'s, 'a> {
    says: Table,
    /// What it leaves empty in its cells by its own word, which its style's cells count over.
    own_empty: Empty,
    own_bands: [Option<u32>; 2],
    style: Option<&'s Style>,
    /// The style as it is for the cells in some of its parts, by which parts they are.
    looks: BTreeMap<u32, Rc<Style>>,
    /// All of it, to be read ahead.
    ahead: Xml<'a>,
    /// How many rows were read, how many of the first are its head, and how many there are when
    /// something rests on that.
    rows: u32,
    head: u32,
    all_rows: Option<u32>,
    /// Where it stands.
    around: Area,
    /// How wide the file says each of its columns is.
    columns: Vec<f64>,
    /// The cells that reach down over other rows, and the columns where one reaches into the
    /// next.
    tall: Vec<Tall>,
    reaching: BTreeMap<u32, usize>,
    /// It stands off the page.
    is_out: bool,
    hides: bool,
    /// What it says of itself was read, and something of what it holds was: what the file says of
    /// it after that comes too late.
    is_said: bool,
    begun: bool,
}

#[derive(Default)]
struct Row<'a> {
    /// Which of the blocks it is, and what it says.
    block: usize,
    text: String,
    looks: Looks,
    column: u32,
    /// How far its next cell stands from its beginning, and how much of that is between cells.
    at: f64,
    gaps: f64,
    /// How much is empty between two of its cells.
    apart: f64,
    /// Where it begins, how wide it is and how many cells it has, as far as that is needed.
    begins: f64,
    wide: f64,
    cells: u32,
    /// Its height, when the file fixes it, and that of its highest cell.
    exact: Option<f64>,
    high: f64,
    /// Why a person does not see it, and whether it has letters they do not.
    gone: Option<LeftOut>,
    hides: bool,
    /// What it says of its table and of itself was read, and its first cell was.
    is_said: [bool; 2],
    begun: bool,
    /// Where its next cell stands, what the row asks the style for when that is not what the
    /// table does, and what it leaves empty in its cells.
    spot: Spot,
    asked: Asked,
    empty: Empty,
    /// All of it, to be read ahead: for its cells' style, and for where they stand.
    ahead: Option<Xml<'a>>,
    start: Option<Xml<'a>>,
}

/// A cell that reaches down over other rows, and is as high as they are together.
struct Tall {
    /// The row it begins in, among the blocks, and where its text stands in that row's.
    block: usize,
    at: usize,
    cell: Cell,
    stands: Stands,
    blocks: Vec<Block>,
    high: f64,
    /// The file fixes the height of the last of its rows.
    is_exact: bool,
}

/// How far a cell stands from the left of the text around its table, at most and at least: Word
/// makes the columns of a table that is not fixed narrower than the file says, too.
#[derive(Clone, Copy, Default)]
struct Stands {
    most: f64,
    least: f64,
}

/// A cell's place among the others, as the file says it.
#[derive(Clone, Copy, Default)]
struct Cell {
    columns: u32,
    /// How many cells stand before it in its row.
    before: u32,
    /// How wide it is when the file fixes that, and how wide the file says it should be.
    width: Option<f64>,
    about: Option<f64>,
    empty: Empty,
    reaches_down: bool,
    is_under_another: bool,
    is_beside_another: bool,
    /// Its lines go up or down.
    is_turned: bool,
    /// How far down its room the text stands that leaves some of it empty.
    text_at: f64,
}

impl<'s, 'a> Story<'s, 'a> {
    pub fn table(&mut self, into: &mut Vec<Block>) -> Read<()> {
        let around = self.table.take();
        let is_body = std::mem::take(&mut self.is_body);
        let mut table = Open {
            says: Table::default(),
            own_empty: Empty::default(),
            own_bands: [None; 2],
            style: None,
            looks: BTreeMap::new(),
            ahead: self.xml.clone(),
            rows: 0,
            head: 0,
            all_rows: None,
            around: self.area,
            columns: Vec::new(),
            tall: Vec::new(),
            reaching: BTreeMap::new(),
            is_out: false,
            hides: false,
            is_said: false,
            begun: false,
        };
        table.has_style(self.file.styles.of(Kind::Table, None));
        let first = into.len();
        self.rows(&mut table, into)?;
        self.settle_tall(&mut table, into)?;
        for row in into.iter_mut().skip(first) {
            row.text.truncate(row.text.trim_end_matches('\t').len());
            if shows_nothing(&row.text) {
                row.text.clear();
            }
        }
        self.gathered
            .leave_out(LeftOut::HiddenText, one_of(table.hides));
        (self.table, self.is_body) = (around, is_body);
        Ok(())
    }

    fn rows(&mut self, table: &mut Open<'s, 'a>, into: &mut Vec<Block>) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            match child.named() {
                (Space::Word, "tblPr") if !table.begun => {
                    once(&mut table.is_said)?;
                    self.read_table(table)?;
                }
                (Space::Word, "tblPr") => return Err(refused(Why::Damaged)),
                (Space::Word, "tblGrid") => {
                    table.begun = true;
                    self.read_columns(table)?;
                }
                (Space::Word, "tr") => {
                    table.begun = true;
                    // The first may still say where the table is.
                    if table.is_out && table.rows > 0 {
                        table.hides |= self.holds_letters()?;
                    } else {
                        self.row(table, into)?;
                    }
                }
                (Space::Word, "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo") => {
                    self.rows(table, into)?;
                }
                _ => self.other(&child)?,
            }
        }
        Ok(())
    }

    fn read_table(&mut self, table: &mut Open<'s, 'a>) -> Read<()> {
        table.says = Table::default();
        let style = table.says.read(&mut self.xml)?;
        (table.own_empty, table.own_bands) = (table.says.empty, table.says.bands);
        table.has_style(self.file.styles.of(Kind::Table, style.as_deref()));
        table.stands();
        Ok(())
    }

    fn read_columns(&mut self, table: &mut Open) -> Read<()> {
        while let Some(column) = self.xml.child()? {
            if column.is(Space::Word, "gridCol") && table.columns.len() < MAX_COLUMNS as usize {
                let wide = length(&self.xml, &column, "w")?;
                table.columns.push(wide.unwrap_or(0.0));
            }
            self.xml.skip()?;
        }
        Ok(())
    }

    fn row(&mut self, table: &mut Open<'s, 'a>, into: &mut Vec<Block>) -> Read<()> {
        let asked = table.says.asked.unwrap_or_default();
        if table.has_parts(&Part::OF_THE_LAST_ROW) && table.all_rows.is_none() {
            let rows = self.ahead(&mut table.ahead, |xml| count_ahead(xml, "tr"))?;
            table.all_rows = Some(rows);
        }
        table.head = table.head.max(1);
        let mut row = Row {
            block: into.len(),
            gone: table.is_out.then_some(LeftOut::HiddenText),
            asked,
            empty: table.own_empty,
            ahead: table
                .has_parts(&Part::OF_THE_LAST_CELL)
                .then(|| self.xml.clone()),
            // The first may still say what where they stand rests on.
            start: (table.rows == 0 || table.says.rests_on_the_row()).then(|| self.xml.clone()),
            apart: table.says.apart.unwrap_or(0.0),
            ..Row::default()
        };
        self.cells(table, &mut row)?;
        table.rows += 1;
        if table.is_out {
            table.hides |= row.hides;
            return Ok(());
        }
        self.gathered
            .leave_out(row.gone.unwrap_or(LeftOut::HiddenText), one_of(row.hides));
        let high = row.exact.unwrap_or(row.high);
        for tall in table.reaching.values().filter(|_| row.gone.is_none()) {
            let tall = &mut table.tall[*tall];
            tall.high += high;
            tall.is_exact = row.exact.is_some();
        }
        let block = Block {
            text: row.text,
            looks: row.looks,
            lay: Lay::as_high_as(high, self.file.styles.number(Kind::Paragraph, None)),
            section: self.section,
            ..Block::default()
        };
        push(into, block)
    }

    /// After the last row, when it is known how high the cells are that reach over some of them:
    /// puts what a person sees in them where it stands in its row.
    fn settle_tall(&mut self, table: &mut Open, into: &mut [Block]) -> Read<()> {
        // From the last to the first, so that what is put in moves none of the others' places.
        for tall in std::mem::take(&mut table.tall).into_iter().rev() {
            // The last of its rows grows with it.
            let high = tall.is_exact.then_some(tall.high);
            let area = table.area(&tall.cell, tall.stands, high, false);
            let (text, looks) = self.cell_text(tall.blocks, &mut Column::new(area))?;
            if let Some(row) = into.get_mut(tall.block) {
                row.text.insert_str(tall.at, &text);
                row.looks = row.looks.with(looks);
            }
        }
        Ok(())
    }

    /// What a person sees in a cell. A row is one line, with a tab between its cells.
    fn cell_text(&mut self, blocks: Vec<Block>, column: &mut Column) -> Read<(String, Looks)> {
        let (mut text, mut looks) = (String::new(), Looks::default());
        for (n, block) in self.settle(blocks, column)?.iter().enumerate() {
            if n > 0 {
                text.push(' ');
            }
            text.push_str(&block.text.replace(['\n', '\t'], " "));
            looks = looks.with(block.looks);
        }
        Ok((text, looks))
    }

    fn cells(&mut self, table: &mut Open<'s, 'a>, row: &mut Row<'a>) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            match child.named() {
                (Space::Word, "tblPrEx") if !row.begun => {
                    once(&mut row.is_said[0])?;
                    let mut own = Table::default();
                    own.read(&mut self.xml)?;
                    row.asked = own.asked.unwrap_or(row.asked);
                    row.empty = own.empty.over(row.empty);
                    row.apart = own.apart.unwrap_or(row.apart);
                    if table.rows == 0 {
                        // What the first row says of itself Word takes to be said of the table.
                        table.says = own.over(table.says);
                        table.own_empty = row.empty;
                        table.stands();
                        row.gone = table.is_out.then_some(LeftOut::HiddenText);
                    }
                }
                (Space::Word, "tblPrEx") => return Err(refused(Why::Damaged)),
                (Space::Word, "trPr") if !row.begun => {
                    once(&mut row.is_said[1])?;
                    self.read_row(table, row)?;
                }
                (Space::Word, "trPr") => return Err(refused(Why::Damaged)),
                (Space::Word, "tc") => {
                    if !row.begun && row.gone.is_none() {
                        self.place_row(table, row)?;
                    }
                    row.begun = true;
                    if row.gone.is_some() {
                        row.hides |= self.holds_letters()?;
                    } else {
                        self.cell(table, row)?;
                    }
                }
                (Space::Word, "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo") => {
                    self.cells(table, row)?;
                }
                _ => self.other(&child)?,
            }
        }
        Ok(())
    }

    /// Works out where a row stands, once all is known of it but its cells.
    fn place_row(&mut self, table: &Open, row: &mut Row<'a>) -> Read<()> {
        let start = row
            .start
            .take()
            .filter(|_| table.says.rests_on_the_row() || row.apart > 0.0);
        if let Some(mut start) = start {
            let mut ahead = Row {
                at: row.at,
                column: row.column,
                empty: row.empty,
                ..Row::default()
            };
            self.ahead(&mut start, |xml| table.measure(xml, &mut ahead))?;
            row.cells = ahead.spot.cell;
            row.wide = ahead.at + row.apart * f64::from(row.cells + 1);
        }
        row.begins = table.says.begins(&table.around, table.room(), row.wide);
        row.leave_a_gap();
        Ok(())
    }

    fn read_row(&mut self, table: &mut Open<'s, 'a>, row: &mut Row<'a>) -> Read<()> {
        let mut before = None;
        while let Some(part) = self.xml.child()? {
            match part.named() {
                (Space::Word, "del") => row.gone = Some(LeftOut::DeletedText),
                (Space::Word, "gridBefore") => {
                    let columns = columns(&self.xml, &part)?;
                    row.at = table.wide(0, columns).unwrap_or(0.0);
                    self.skip_columns(row, columns)?;
                }
                // Rows that are shown again on each page belong to the first, if they follow it.
                (Space::Word, "tblHeader") => {
                    if table.rows == table.head && self.xml.is_on(&part)? {
                        table.head += 1;
                    }
                }
                (Space::Word, "wBefore") => before = width(&self.xml, &part)?,
                // What the first row says of its side Word takes to be said of the table, and what
                // any other does of nothing.
                (Space::Word, "jc") if table.rows == 0 => {
                    table.says.side = Some(side(&self.xml, &part)?);
                }
                (Space::Word, "tblCellSpacing") => {
                    row.apart = gap(&self.xml, &part)?.unwrap_or(row.apart);
                }
                (Space::Word, "trHeight") => {
                    let exact = self.xml.own(&part, "hRule")?.as_deref() == Some("exact");
                    let high = length(&self.xml, &part, "val")?;
                    row.exact = high.filter(|_| exact);
                    row.high = high.unwrap_or(0.0);
                }
                _ => {}
            }
            self.xml.skip()?;
        }
        row.at = before.unwrap_or(row.at);
        Ok(())
    }

    /// Moves past columns: each has its tab, so that what stands in one column of a table stands
    /// after as many tabs in every row.
    fn skip_columns(&mut self, row: &mut Row<'a>, columns: u32) -> Read<()> {
        row.column += columns;
        if row.column > MAX_COLUMNS {
            return Err(refused(Why::Damaged));
        }
        for _ in 0..columns {
            self.keep(1)?;
            row.text.push('\t');
        }
        Ok(())
    }

    /// Puts the style of a cell over the one around it: the table's, with that of the parts the
    /// cell stands in.
    fn style_cell(&mut self, table: &mut Open<'s, 'a>, row: &mut Row<'a>) -> Read<()> {
        if let Some(mut ahead) = row.ahead.take() {
            row.spot.cells = Some(self.ahead(&mut ahead, |xml| count_ahead(xml, "tc"))?);
        }
        row.spot.row = table.rows;
        row.spot.head = table.head;
        row.spot.rows = table.all_rows;
        self.table = table.style_at(row.spot, row.asked);
        row.spot.cell += 1;
        Ok(())
    }

    fn cell(&mut self, table: &mut Open<'s, 'a>, row: &mut Row<'a>) -> Read<()> {
        self.style_cell(table, row)?;
        // The cells of a style count over the table's own word, and that over its style's.
        let below = self.table.as_ref().map(|style| {
            let own = row.empty.over(style.table.empty);
            style.cells.over(own)
        });
        let below = below.unwrap_or(row.empty);
        let around = self.area;
        let mut cell = Cell {
            columns: 1,
            empty: below,
            ..Cell::default()
        };
        let mut blocks = Vec::new();
        let (mut begun, mut hides, mut is_out, mut is_said) = (false, false, false, false);
        let mut stands = Stands::default();
        while let Some(child) = self.xml.child()? {
            if child.is(Space::Word, "tcPr") {
                if begun {
                    return Err(refused(Why::Damaged));
                }
                once(&mut is_said)?;
                cell = read_cell(&mut self.xml)?;
                cell.empty = cell.empty.over(below);
                cell.is_under_another &= table.reaching.contains_key(&row.column);
                cell.is_beside_another &= row.column > 0;
                continue;
            }
            if !begun {
                begun = true;
                cell.about = cell.width.filter(|wide| *wide > 0.0);
                cell.before = row.spot.cell.saturating_sub(1);
                let wide = table.says_wide(&cell, row.column);
                cell.width = wide.filter(|_| table.is_fixed());
                stands = table.stands_in(row, &cell, wide);
                is_out = cell.is_under_another
                    || cell.is_beside_another
                    || table.is_out(&cell, row, stands);
                let high = row.exact.map(|high| high - row.apart);
                self.area = table.area(&cell, stands, high, !cell.reaches_down);
            }
            if is_out {
                hides |= child.is(Space::Word, "p") | child.is(Space::Word, "tbl")
                    && self.holds_letters()?;
            } else {
                self.block(&child, &mut blocks)?;
            }
        }
        self.gathered.leave_out(LeftOut::HiddenText, one_of(hides));
        let above_it = table.reaching.get(&row.column).copied();
        for column in row.column..row.column + cell.columns {
            table.reaching.remove(&column);
        }
        if let Some(tall) = above_it.filter(|_| cell.is_under_another) {
            table.reaching.insert(row.column, tall);
        }
        // Where nothing says how wide it is, its text does.
        let needs = blocks.iter().map(|block| block.lay.wide());
        let needs = needs.fold(0.0, f64::max).min(table.room().max(0.0));
        let wide = table.says_wide(&cell, row.column).unwrap_or(needs);
        if cell.reaches_down {
            table.reaching.insert(row.column, table.tall.len());
            table.tall.push(Tall {
                block: row.block,
                at: row.text.len(),
                cell,
                stands,
                blocks,
                high: -row.apart,
                is_exact: false,
            });
        } else {
            let mut column = Column::new(self.area);
            let (text, looks) = self.cell_text(blocks, &mut column)?;
            row.text.push_str(&text);
            row.looks = row.looks.with(looks);
            let empty = [cell.empty.above, cell.empty.below];
            let [above, below] = empty.map(|empty| empty.unwrap_or(0.0));
            row.high = row.high.max(column.height() + above + below + row.apart);
        }
        self.area = around;
        row.pass(&cell, wide);
        self.skip_columns(row, cell.columns)
    }
}

impl Row<'_> {
    fn leave_a_gap(&mut self) {
        self.at += self.apart;
        self.gaps += self.apart;
    }

    /// Moves past a cell this wide. Word makes one as wide as what is to be left empty in it.
    fn pass(&mut self, cell: &Cell, wide: f64) {
        let empty = [cell.empty.before, cell.empty.after].map(|empty| empty.unwrap_or(0.0));
        self.at += wide.max(empty[0] + empty[1]);
        self.leave_a_gap();
    }
}

/// Reads what a cell says of itself, a `tcPr`.
fn read_cell(xml: &mut Xml) -> Read<Cell> {
    let mut cell = Cell {
        columns: 1,
        ..Cell::default()
    };
    while let Some(part) = xml.child()? {
        let value = xml.own(&part, "val")?;
        match part.named() {
            (Space::Word, "gridSpan") => cell.columns = columns(xml, &part)?.max(1),
            (Space::Word, "tcW") => cell.width = width(xml, &part)?,
            (Space::Word, "vMerge") => {
                cell.reaches_down = value.as_deref() == Some("restart");
                cell.is_under_another = !cell.reaches_down;
            }
            (Space::Word, "hMerge") => {
                cell.is_beside_another = value.as_deref() != Some("restart");
            }
            (Space::Word, "textDirection") => {
                cell.is_turned = goes_down(value.as_deref());
            }
            (Space::Word, "vAlign") => cell.text_at = stands_by(value.as_deref().unwrap_or("")),
            (Space::Word, "tcMar") => {
                cell.empty.read(xml)?;
                continue;
            }
            _ => {}
        }
        xml.skip()?;
    }
    Ok(cell)
}

/// How many rows a table has, or how many cells a row, in what is not read yet.
fn count_ahead(xml: &mut Xml, name: &str) -> Read<u32> {
    let mut count = 0;
    while let Some(child) = xml.child()? {
        if child.is(Space::Word, name) {
            count += 1;
        } else if goes_around_blocks(&child) {
            count += count_ahead(xml, name)?;
            continue;
        }
        xml.skip()?;
    }
    Ok(count)
}

impl<'s> Open<'s, '_> {
    fn has_style(&mut self, style: Option<&'s Style>) {
        self.style = style;
        if let Some(style) = style {
            self.says = self.says.over(style.table);
        }
    }

    fn has_parts(&self, parts: &[Part]) -> bool {
        self.style
            .is_some_and(|style| parts.iter().any(|part| style.parts.contains_key(part)))
    }

    /// Works out whether it is off the page as a whole, from what is said of it.
    fn stands(&mut self) {
        let ([left, right], begins) = (self.reach(), self.begins());
        // A table is no wider than the page, unless the file fixes its columns.
        let is_before = !self.is_fixed() && begins + left + right <= -left;
        self.is_out = !self.says.rests_on_the_row() && (begins >= right || is_before);
    }

    /// How far it begins from the left of the text around it, where that does not rest on how wide
    /// a row is. One Word fits on the page it does not push off it.
    fn begins(&self) -> f64 {
        let says = &self.says;
        let is_by_a_length = says
            .floats
            .map_or(says.side.unwrap_or_default() == Side::Start, |floats| {
                floats.side.is_none()
            });
        match (is_by_a_length, says.floats) {
            (false, _) => 0.0,
            (true, None) => says.from_left.unwrap_or(0.0),
            (true, Some(_)) => says.begins(&self.around, 0.0, 0.0),
        }
    }

    /// How far to the left of the text around it, and to the right, something in it can be seen.
    /// Of a table in a cell that is the page: no cell cuts one off.
    fn reach(&self) -> [f64; 2] {
        let around = &self.around;
        match around.cuts && around.page[0].is_finite() {
            true => around.page,
            false => [around.before, around.after],
        }
    }

    /// Reads ahead how wide the cells of a row are together, and how many there are.
    fn measure(&self, xml: &mut Xml, row: &mut Row) -> Read<()> {
        while let Some(child) = xml.child()? {
            if child.is(Space::Word, "tc") {
                let mut cell = Cell {
                    columns: 1,
                    ..Cell::default()
                };
                while let Some(part) = xml.child()? {
                    if part.is(Space::Word, "tcPr") {
                        cell = read_cell(xml)?;
                    } else {
                        xml.skip()?;
                    }
                }
                cell.empty = cell.empty.over(row.empty);
                cell.before = row.spot.cell;
                let wide = self.says_wide(&cell, row.column).unwrap_or(0.0);
                row.pass(&cell, wide);
                row.column += cell.columns;
                row.spot.cell += 1;
            } else if goes_around_blocks(&child) {
                self.measure(xml, row)?;
            } else {
                xml.skip()?;
            }
        }
        Ok(())
    }

    /// Where a cell stands that the file says is this wide.
    fn stands_in(&self, row: &Row, cell: &Cell, wide: Option<f64>) -> Stands {
        let wide = wide.unwrap_or(0.0);
        if self.is_fixed() {
            let across = match self.says.runs_left() {
                true => row.wide - row.at - wide,
                false => row.at,
            };
            let at = row.begins + across;
            return Stands {
                most: at,
                least: at,
            };
        }
        let begins = self.begins();
        if self.says.runs_left() && begins < 0.0 {
            // It ends past the text's right end by as much. Its last cell is as wide as is left.
            let is_last = cell.before + 1 >= row.cells;
            let at = if is_last {
                0.0
            } else {
                self.room() - begins - row.at - wide
            };
            return Stands {
                most: at,
                least: at,
            };
        }
        Stands {
            most: begins + row.at,
            least: begins + least(cell) + row.gaps,
        }
    }

    /// The style of a cell that stands there.
    fn style_at(&mut self, spot: Spot, asked: Asked) -> Option<Rc<Style>> {
        let style = self.style?;
        let sizes = self.says.bands.map(|size| size.unwrap_or(0));
        // A style's band has a size by the same style's word, or by the table's.
        let has = |part: Part| match (style.parts.get(&part), part.band()) {
            (Some(own), Some(columns)) => {
                own.is_sized || self.own_bands[usize::from(columns)].is_some()
            }
            (own, _) => own.is_some(),
        };
        let parts = parts_at(spot, asked, sizes, has);
        let which = parts
            .iter()
            .fold(0, |which, part| which | 1 << *part as u32);
        let made = self.looks.entry(which);
        Some(made.or_insert_with(|| Rc::new(style.at(&parts))).clone())
    }

    /// Its columns are as wide as the file says: by its own word, or because it stands in a table
    /// that is so.
    fn is_fixed(&self) -> bool {
        self.says.is_fixed == Some(true) || self.around.is_fixed
    }

    /// How wide the text around it is.
    fn room(&self) -> f64 {
        let around = &self.around;
        let width = around.width.filter(|width| *width > 0.0);
        width.or(around.grows).unwrap_or(around.after)
    }

    /// How wide the file says a cell is that begins at this column.
    fn says_wide(&self, cell: &Cell, column: u32) -> Option<f64> {
        let own = cell.width.or(cell.about);
        let wide = own.or(self.wide(column, cell.columns));
        wide.filter(|wide| *wide > 0.0).or(self.share(cell))
    }

    /// The share of its cell in what the file says the table is wide, which Word gives to all alike
    /// when it says nothing of theirs.
    fn share(&self, cell: &Cell) -> Option<f64> {
        let wide = self.says.wide?.of(self.room());
        let all = (self.columns.len() as u32).max(cell.before + cell.columns);
        Some(wide / f64::from(all) * f64::from(cell.columns)).filter(|wide| *wide > 0.0)
    }

    /// How far from where its text begins a cell grows whose width the file does not fix. `None`
    /// when it is the edge of the paper that ends it.
    fn grows(&self, cell: &Cell) -> Option<f64> {
        if self.is_fixed() {
            return Some(NO_WIDTH);
        }
        let (room, begins) = (self.room(), self.begins());
        let is_wider = self
            .says
            .wide
            .is_some_and(|wide| begins + wide.of(room) > room);
        let begins = if self.says.floats.is_some() {
            0.0
        } else {
            begins
        };
        let empty = cell.empty.before.unwrap_or(0.0);
        (!is_wider).then(|| room - begins - least(cell) - (empty - USUAL).max(0.0))
    }

    /// How wide the file says these columns are together.
    fn wide(&self, first: u32, columns: u32) -> Option<f64> {
        let first = first as usize;
        let columns = self.columns.get(first..first + columns as usize)?;
        Some(columns.iter().sum())
    }

    /// Whether a cell is pushed off the page by those before it, or its text by what is left
    /// empty before that.
    fn is_out(&self, cell: &Cell, row: &Row, stands: Stands) -> bool {
        let before = cell.empty.before.unwrap_or(0.0);
        let [left, right] = self.reach();
        match cell.width {
            Some(wide) => stands.least + before >= right || stands.least + wide <= -left,
            // What is to be empty between its cells leaves them no room.
            None => {
                let empty = row.apart * f64::from(row.cells + 1);
                before >= right || empty > 0.0 && empty >= self.room()
            }
        }
    }

    /// Where the text of a cell stands that is this high when the file fixes that.
    ///
    /// A row whose height is fixed does not go on to the next page: `on_one_page` says that the cell
    /// is of one such row, and what is below the end of the page is not seen.
    fn area(&self, cell: &Cell, stands: Stands, high: Option<f64>, on_one_page: bool) -> Area {
        let below = self.around.page_down[1];
        let end = if on_one_page { below } else { f64::INFINITY };
        let page_down = [f64::INFINITY, below];
        let empty = cell.empty;
        let [above, before, after] =
            [empty.above, empty.before, empty.after].map(|empty| empty.unwrap_or(0.0));
        let beside =
            |[left, right]: [f64; 2]| [left + stands.most + before, right - stands.least - before];
        let page = beside(self.around.page);
        let [left, right] = beside(self.reach());
        if cell.is_turned {
            // Its lines are as long as the row is high, and stand beside one another.
            let long = high.map(|high| high - above);
            let lines = Area::closed(long, cell.width.map(|wide| wide - before));
            return Area {
                is_a_cell: true,
                after: lines.after.min(end),
                page,
                page_down,
                ..lines
            };
        }
        let lines = cell.width.or(cell.about).map(|wide| wide - before - after);
        let grows = self.grows(cell).filter(|_| cell.width.is_none());
        Area {
            // What stands beside the text, in what is left empty there, is seen too.
            before: before.min(left),
            after: match (cell.width, grows) {
                (Some(wide), _) => (wide - before).min(right),
                (None, Some(grows)) => grows.min(page[1]),
                (None, None) => page[1],
            },
            width: lines.filter(|_| cell.width.is_some()),
            about: lines,
            grows,
            is_fixed: self.is_fixed(),
            height: high.map(|high| high.min(end) - above),
            room: high.map(|high| high - above),
            stands: cell.text_at,
            is_a_cell: true,
            cuts: true,
            page,
            page_down,
            ..Area::OPEN
        }
    }
}

fn columns(xml: &Xml, element: &Element) -> Read<u32> {
    let columns = whole(xml, element)?;
    if columns > MAX_COLUMNS {
        return Err(refused(Why::Damaged));
    }
    Ok(columns)
}
