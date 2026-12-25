//! The rules by which a sheet changes the looks of its cells (conditional formatting): one may give
//! a cell a format that shows nothing, or put an icon or a bar in place of its number. Delego
//! computes no formula, so for most of them it cannot say whether they hold. Then it cannot say
//! what a person sees either, and the file is refused at that cell (ADR-037, 7 and 8).
//!
//! What each does was asked of Excel 16 (`docs/sources.md`).

use super::layout::Range;
use super::styles::{Change, Palette, Styles};
use super::value::{Shape, number};
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::cell::Cell;
use std::cmp::Reverse;

/// The most rules, and the most ranges of cells they are for, that may matter to a reading.
const MAX_RULES: usize = 100_000;

/// The most times a rule may be looked at, for all the cells and rows of a sheet: some seconds.
const MAX_LOOKS: usize = 500_000_000;

/// What a rule looks at in a cell that shows something.
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Number(f64),
    /// A day the file writes in words.
    Day,
    /// Words, `TRUE` or `FALSE`.
    Words,
}

impl Value {
    /// The number the parts of a format look at, when it is one.
    pub fn number(self) -> Option<f64> {
        match self {
            Value::Number(number) => Some(number),
            Value::Day => Some(1.0),
            Value::Words => None,
        }
    }
}

/// Whether what a cell holds is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Seen,
    Hidden,
    Unknown,
}

/// Of a comparison that is open on that side.
const NO_END: f64 = f64::INFINITY;

/// Which cells a rule holds for.
#[derive(Clone, Copy, Debug)]
enum Test {
    /// Every number: an icon or a bar.
    Numbers,
    /// Numbers between two others, or, when it is `turned`, all but those. The two themselves are
    /// between when `with_ends` says so.
    Between {
        least: f64,
        most: f64,
        with_ends: bool,
        turned: bool,
    },
    Unknown,
}

impl Test {
    /// Whether it holds, when that needs no computing.
    fn holds(self, value: Value) -> Option<bool> {
        let (least, most, with_ends, turned) = match self {
            Test::Unknown => return None,
            Test::Numbers => return Some(!matches!(value, Value::Words)),
            Test::Between {
                least,
                most,
                with_ends,
                turned,
            } => (least, most, with_ends, turned),
        };
        let is_between = match value {
            Value::Number(value) => {
                least < value && value < most || with_ends && (value == least || value == most)
            }
            // To Excel words are more than any number.
            Value::Words => most == NO_END,
            Value::Day => return None,
        };
        Some(is_between != turned)
    }

    fn compares(operator: &str, operands: &[Option<f64>]) -> Test {
        let (Some(Some(first)), second) = (operands.first().copied(), operands.get(1)) else {
            return Test::Unknown;
        };
        let between = |least: f64, most: f64, with_ends, turned| Test::Between {
            least,
            most,
            with_ends,
            turned,
        };
        match (operator, second) {
            ("lessThan", _) => between(-NO_END, first, false, false),
            ("lessThanOrEqual", _) => between(-NO_END, first, true, false),
            ("greaterThan", _) => between(first, NO_END, false, false),
            ("greaterThanOrEqual", _) => between(first, NO_END, true, false),
            ("equal", _) => between(first, first, true, false),
            ("notEqual", _) => between(first, first, true, true),
            ("between", Some(Some(second))) => {
                between(first.min(*second), first.max(*second), true, false)
            }
            ("notBetween", Some(Some(second))) => {
                between(first.min(*second), first.max(*second), true, true)
            }
            _ => Test::Unknown,
        }
    }
}

#[derive(Debug)]
struct Rule {
    /// The rule with the least of these comes first.
    priority: i64,
    test: Test,
    change: Change,
    /// It puts something else in place of the number.
    replaces: bool,
    /// Where it holds, none after it does.
    stops: bool,
}

impl Rule {
    fn may_hide(&self) -> bool {
        let shape = self.change.shape.as_ref();
        self.replaces || shape.is_some_and(|shape| shape.may_hide())
    }

    fn may_add_words(&self) -> bool {
        let shape = self.change.shape.as_ref();
        shape.is_some_and(Shape::may_add_words)
    }

    /// Whether it keeps a rule after it from having its effect.
    fn comes_before_others(&self) -> bool {
        self.stops || self.change.shape.is_some()
    }
}

/// Whether a format shows nothing of a value.
fn hides(shape: &Shape, value: Value) -> bool {
    match value.number() {
        Some(number) => shape.hides(number),
        None => shape.hides_words(),
    }
}

/// The rules of a sheet that matter to a reading, and the cells they are for by their first row.
#[derive(Debug, Default)]
pub struct Rules {
    rules: Vec<Rule>,
    ranges: Vec<(Range, usize)>,
    /// One of them gives a format that writes words of its own.
    add_words: bool,
}

impl Rules {
    /// Reads the rules for some cells. The reader stands in the element that holds them.
    pub fn read(&mut self, xml: &mut Xml, cells: &Element, styles: &Styles) -> Read<()> {
        let mut cells = xml.value(cells, "sqref")?.map(|cells| cells.into_owned());
        let first = self.rules.len();
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Sheet | Space::SheetAdded, "cfRule") => {
                    let rule = read_rule(xml, &part, styles)?;
                    self.add_words |= rule.may_add_words();
                    let matters = rule.may_hide() || rule.change.white;
                    if matters || rule.comes_before_others() {
                        self.rules.push(rule);
                    }
                }
                // The later form names the cells after the rules.
                (Space::SheetAdded, "sqref") => cells = Some(xml.words()?.into_owned()),
                _ => xml.skip()?,
            }
        }
        for rule in first..self.rules.len() {
            for range in cells.as_deref().unwrap_or_default().split_whitespace() {
                let range = Range::of_a_rule(range).ok_or(refused(Why::Damaged))?;
                self.ranges.push((range, rule));
                if self.ranges.len() > MAX_RULES {
                    return Err(refused(Why::TooLarge));
                }
            }
        }
        if self.rules.len() > MAX_RULES {
            return Err(refused(Why::TooLarge));
        }
        Ok(())
    }

    /// Reads the rules in the form Excel gave to those it added later, among what a sheet has more.
    pub fn read_later(&mut self, xml: &mut Xml, styles: &Styles) -> Read<()> {
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Sheet, "ext") | (Space::SheetAdded, "conditionalFormattings") => {
                    self.read_later(xml, styles)?;
                }
                (Space::SheetAdded, "conditionalFormatting") => self.read(xml, &part, styles)?,
                _ => xml.skip()?,
            }
        }
        Ok(())
    }

    /// Keeps what matters: when none hides anything, only those that make letters white or add
    /// words.
    pub fn put_in_order(&mut self) {
        let rules = &self.rules;
        let hides = rules.iter().any(Rule::may_hide);
        self.ranges
            .retain(|(_, rule)| hides || rules[*rule].change.white || rules[*rule].may_add_words());
        self.ranges.sort_by_key(|(range, _)| range.first);
    }

    /// The rules for rows that are asked for in order.
    pub fn over(&self) -> Over<'_> {
        Over {
            rules: &self.rules,
            ahead: &self.ranges,
            here: Vec::new(),
            next_end: u32::MAX,
            looks: Cell::new(0),
            add_words: self.add_words,
        }
    }
}

/// The rules for the row that is read, the first first. Of two that say they are equally so, that is
/// the later one in the file.
pub struct Over<'a> {
    rules: &'a [Rule],
    ahead: &'a [(Range, usize)],
    here: Vec<(Range, usize)>,
    /// The first row at which one of them ends.
    next_end: u32,
    /// How often a rule was looked at.
    looks: Cell<usize>,
    add_words: bool,
}

impl<'a> Over<'a> {
    pub fn step_to(&mut self, row: u32) -> Read<()> {
        if row > self.next_end {
            self.look(1)?;
            self.here.retain(|(range, _)| range.last.row >= row);
            self.next_end = self.ends_next();
        }
        let before = self.here.len();
        while let Some(((range, rule), ahead)) = self.ahead.split_first() {
            if range.first.row > row {
                break;
            }
            self.ahead = ahead;
            if range.last.row >= row {
                self.here.push((*range, *rule));
            }
        }
        if self.here.len() > before {
            // Putting them in order takes about so many times as long.
            self.look(10)?;
            let rules = self.rules;
            self.here
                .sort_by_key(|(_, rule)| (rules[*rule].priority, Reverse(*rule)));
            self.next_end = self.ends_next();
        }
        Ok(())
    }

    fn ends_next(&self) -> u32 {
        let ends = self.here.iter().map(|(range, _)| range.last.row);
        ends.min().unwrap_or(u32::MAX)
    }

    /// Counts that all the rules here are looked at so many times.
    fn look(&self, times: usize) -> Read<()> {
        let looks = self.looks.get() + self.here.len() * times;
        self.looks.set(looks);
        match looks > MAX_LOOKS {
            true => Err(refused(Why::TooLarge)),
            false => Ok(()),
        }
    }

    fn at(&self, column: u32) -> impl Iterator<Item = &'a Rule> {
        let (here, rules) = (self.here.iter(), self.rules);
        here.filter(move |(range, _)| (range.first.column..=range.last.column).contains(&column))
            .map(|(_, rule)| &rules[*rule])
    }

    /// Whether what a cell of this row and column holds is seen.
    pub fn sight(&self, column: u32, value: Value) -> Read<Sight> {
        self.look(1)?;
        // Of the rules before: whether one of which that is not known may have stopped the rest,
        // or given a format, after which no other's counts.
        let (mut may_be_over, mut may_have_format) = (false, false);
        let mut has_format = false;
        for rule in self.at(column) {
            let holds = rule.test.holds(value);
            if holds == Some(false) {
                continue;
            }
            let is_sure = holds == Some(true);
            let shape = rule.change.shape.as_ref().filter(|_| !has_format);
            let is_hidden = shape.is_some_and(|shape| hides(shape, value));
            if rule.replaces || is_hidden {
                let is_kept = may_be_over || is_hidden && !rule.replaces && may_have_format;
                return Ok(match is_sure && !is_kept {
                    true => Sight::Hidden,
                    false => Sight::Unknown,
                });
            }
            if is_sure && rule.stops {
                break;
            }
            may_be_over |= rule.stops;
            has_format |= is_sure && shape.is_some();
            may_have_format |= shape.is_some();
        }
        Ok(Sight::Seen)
    }

    /// Whether a rule may give a cell a format that writes words of its own beside its value.
    pub fn may_add_words(&self, column: u32, value: Value) -> Read<bool> {
        if !self.add_words {
            return Ok(false);
        }
        self.look(1)?;
        Ok(self.at(column).any(|rule| {
            let shape = rule.change.shape.as_ref();
            shape.is_some_and(|shape| shape.adds_words(value.number()))
                && rule.test.holds(value) != Some(false)
        }))
    }

    /// Whether a rule may make the letters of a cell white.
    pub fn may_whiten(&self, column: u32, value: Value) -> bool {
        self.at(column)
            .any(|rule| rule.change.white && rule.test.holds(value) != Some(false))
    }
}

fn read_rule(xml: &mut Xml, rule: &Element, styles: &Styles) -> Read<Rule> {
    let change = xml.number(rule, "dxfId")?;
    let change = change.and_then(|number| styles.change(number));
    let kind = xml.value(rule, "type")?;
    let operator = xml.value(rule, "operator")?.unwrap_or_default();
    let mut own = Rule {
        priority: xml.number(rule, "priority")?.unwrap_or(i64::MAX),
        test: Test::Unknown,
        change: change.cloned().unwrap_or_default(),
        replaces: false,
        stops: xml.flag(rule, "stopIfTrue")?,
    };
    let operands = read_inside(xml, &mut own, &styles.palette)?;
    match kind.as_deref() {
        Some("cellIs") => own.test = Test::compares(&operator, &operands),
        Some("iconSet" | "dataBar") => own.test = Test::Numbers,
        _ => {}
    }
    Ok(own)
}

/// Reads what stands in a rule, and gives the numbers its formulas are.
fn read_inside(xml: &mut Xml, rule: &mut Rule, palette: &Palette) -> Read<Vec<Option<f64>>> {
    let mut operands = Vec::new();
    while let Some(part) = xml.child()? {
        match part.named() {
            (Space::Sheet, "formula") | (Space::SheetAdded, "f") => {
                let formula = xml.words()?;
                if operands.len() < 2 {
                    let formula = formula.trim();
                    operands.push(number(formula.strip_prefix('=').unwrap_or(formula)));
                }
            }
            (Space::SheetAdded, "dxf") => rule.change = Change::read(xml, palette)?,
            // Excel looks for a bar's word only in the first form.
            (Space::Sheet, "iconSet" | "dataBar") | (Space::SheetAdded, "iconSet") => {
                let shows =
                    xml.value(&part, "showValue")?.is_none() || xml.flag(&part, "showValue")?;
                rule.replaces = !shows;
                xml.skip()?;
            }
            _ => xml.skip()?,
        }
    }
    Ok(operands)
}
