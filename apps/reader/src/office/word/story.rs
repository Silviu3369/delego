//! One story of a Word file: its body, a note, a header or a footer, read forwards once into
//! paragraphs and rows of tables. What a person does not see in it is counted, never kept.

use super::File;
use super::fields::{Again, Fields, Place, Shown};
use super::heights::Equation;
use super::outline::Old;
use super::page::Paper;
use super::pages::Breaks;
use super::sight::{Area, Column, Count, Lay, Push, Sight};
use super::styles::{Below, Face, Fit, Kind, Letters, Paragraph, Style, half_points};
use crate::gathered::{Gathered, one_of};
use crate::office::names::Program;
use crate::office::xml::{Element, Next, Space, Xml};
use crate::order::{Order, from_the_right, is_a_point, read_from_left};
use crate::raised::{Height, write_numbers};
use crate::seen::{Looks, TINY, Way, ends_leftward, seen, shows_nothing};
use crate::symbols::is_private;
use crate::{Read, refused};
use delego_domain::reading::{LeftOut, MAX_ROWS, MAX_TEXT, Why};
use delego_domain::text::{is_blank, is_invisible};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

/// A paragraph, or a row of a table. Until it is settled it may also be an empty one, which has
/// its height, and one that is out of sight where it stands.
#[derive(Clone, Debug, Default)]
pub struct Block {
    pub text: String,
    pub looks: Looks,
    pub is_title: bool,
    pub lay: Lay,
    /// Some of its letters are not seen.
    pub hides: bool,
    /// A person sees its words in another order.
    pub is_turned: bool,
    /// Word gives it a number.
    pub has_number: bool,
    pub is_settled: bool,
    /// The section it stands in, and the pages it begins.
    pub section: usize,
    pub breaks: Breaks,
}

impl Block {
    /// Takes away its place on the page: Word gives none to what is folded away.
    fn fold_away(&mut self) {
        (self.lay, self.breaks) = (Lay::default(), Breaks::default());
    }
}

/// The notes a story names.
#[derive(Debug, Default)]
pub struct Named {
    pub footnotes: BTreeMap<i64, Note>,
    pub endnotes: BTreeMap<i64, Note>,
}

/// A note's number, as they are named one after another, and the section that names it first.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub number: u32,
    pub section: usize,
    /// Word shows it. It does not when all that names it is folded away.
    pub is_seen: bool,
}

/// The blanks a file may be laid out with.
const IS_BLANK_IN_XML: [char; 4] = [' ', '\t', '\n', '\r'];

pub struct Story<'s, 'a> {
    pub xml: Xml<'a>,
    pub file: &'s File,
    pub gathered: &'s mut Gathered,
    pub named: Named,
    pub fields: Fields,
    /// The style of the table the reader stands in, as it is for its cell.
    pub table: Option<Rc<Style>>,
    /// Where it stands: the page, a cell or a text box.
    pub area: Area,
    /// The section it stands in, among those of the file. A section ends only in the body.
    pub section: usize,
    pub is_body: bool,
    /// The level of the folded title it stands under. Word shows nothing up to the next title of
    /// that level or above, or the end of the section.
    pub under: Option<u32>,
    /// The way the letters run whatever their own is.
    pub runs: Option<Way>,
    /// What is read stands in a part of its line that goes from right to left.
    pub goes_leftward: bool,
    /// The text of a box may go on in another.
    pub has_linked_boxes: bool,
    /// Letters are white here where nothing says their colour.
    pub is_white: bool,
    /// The kinds of shapes of the older form it has said so far, by name.
    pub old_kinds: BTreeMap<String, Old>,
    /// How much text is kept so far, given or not.
    kept: usize,
}

/// A paragraph as it is read.
#[derive(Default)]
pub struct Line {
    own: Paragraph,
    below: Below,
    text: String,
    looks: Looks,
    pub lay: Lay,
    hides: bool,
    ends_a_section: bool,
    /// What it says of itself was read, and some of its letters were: what is said of it after
    /// them comes too late, and Word does not look at it.
    is_said: bool,
    begun: bool,
    breaks: Breaks,
    /// The width its last letters fill, and how many they are.
    fit: Option<(Fit, usize)>,
    /// The size of the letters read now, when they stand above others and say how those are said,
    /// and how far they are raised.
    above: Option<(Option<f64>, f64)>,
    /// The text boxes that stand at it.
    pub boxes: Vec<Block>,
    /// The shapes at it that push lines down.
    pub pushes: Vec<Push>,
    /// The parts of its text made to go as letters from right to left do, and whether some stand
    /// in a part of the line that goes there. An empty part is something seen there that is not in
    /// the text, as the number of a note.
    leftward: Vec<Range<usize>>,
    goes_leftward: bool,
    /// The parts of its text that stand above or below it.
    moved: Vec<(Range<usize>, Height)>,
    /// Where something from left to right stood last that is not in the text: such a part does not
    /// go on past it.
    apart: Option<usize>,
    /// What is seen last goes from right to left, by its script or as it is told to.
    ends_leftward: bool,
    /// Where something Word puts there itself stands right after that.
    turning: Vec<usize>,
}

/// A part of a text, with the digit on either side of it: those further on are of the same number.
fn with_its_numbers<'t>(text: &'t str, part: &Range<usize>) -> &'t str {
    let size = |beside: Option<char>| {
        let digit = beside.filter(|letter| letter.is_numeric());
        digit.map_or(0, char::len_utf8)
    };
    let from = part.start - size(text[..part.start].chars().next_back());
    let to = part.end + size(text[part.end..].chars().next());
    &text[from..to]
}

/// A text whose numbers above and below the line are written as such.
fn with_numbers<'t>(text: &'t str, parts: &[(Range<usize>, Height)]) -> Cow<'t, str> {
    if parts.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut letters = Vec::new();
    let mut add = |part: &str, height| letters.extend(part.chars().map(|c| (c, height)));
    let mut at = 0;
    for (part, height) in parts {
        add(&text[at..part.start], Height::Level);
        add(&text[part.clone()], *height);
        at = part.end;
    }
    add(&text[at..], Height::Level);
    write_numbers(&mut letters);
    letters.into_iter().map(|(letter, _)| letter).collect()
}

/// Some letters of a paragraph that have one look.
#[derive(Default)]
struct Run {
    own: Letters,
    style: Option<String>,
}

impl Line {
    /// Takes in letters that are to fill a width. Whether they, with those before them that share
    /// it, have less room than tiny letters take.
    fn is_squeezed(&mut self, fit: Option<Fit>, letters: usize) -> bool {
        let before = self.fit.take().filter(|(last, _)| Some(*last) == fit);
        let letters = before.map_or(0, |(_, letters)| letters) + letters;
        self.fit = fit.map(|fit| (fit, letters));
        fit.is_some_and(|fit| fit.wide < letters as f64 * TINY * 10.0)
    }

    /// Something seen here that is not in the text, and that goes the way its letters would. What
    /// stands on both sides of it changes places in a line from right to left.
    fn stands_between(&mut self, goes_leftward: bool) {
        let here = self.text.len();
        let goes_on = self.leftward.last().is_some_and(|part| part.end == here);
        if !goes_leftward {
            self.apart = Some(here);
        } else if !goes_on {
            self.leftward.push(here..here);
        }
    }

    /// Something Word puts here itself, as one thing. After something from right to left it turns
    /// the words around it.
    pub fn turns_around(&mut self) {
        if self.ends_leftward {
            self.turning.push(self.text.len());
        }
    }

    /// The parts of one of its lines that go from right to left.
    fn leftward_in(&self, line: &Range<usize>) -> impl Iterator<Item = Range<usize>> {
        let Range { start, end } = *line;
        let first = self.leftward.partition_point(|part| part.end < start);
        let parts = self.leftward[first..].iter();
        parts
            .take_while(move |part| part.start <= end)
            .map(move |part| part.start.max(start)..part.end.min(end))
    }

    /// Whether a person sees its words in another order than the file has them. Word lays each of
    /// its lines by itself.
    fn is_turned(&self) -> bool {
        Order::of_lines(&self.text).any(|(line, order)| self.is_line_turned(&line, &order))
    }

    /// Word turns the words of a line that goes from right to left only where something else than
    /// words from left to right stands between them.
    fn is_line_turned(&self, line: &Range<usize>, order: &Order) -> bool {
        if order.is_turned() {
            return true;
        }
        let is_from_right = self.own.goes_left == Some(true);
        if !order.is_from_left() {
            return self.parts_a_number(line);
        }
        if order.words == 0 {
            // Only signs, some of which are seen from their other side there.
            let goes_leftward = self.leftward_in(line).any(|part| !part.is_empty());
            return order.compares && (goes_leftward || self.goes_leftward);
        }
        let words = line.start + order.from..line.start + order.to;
        let is_a_part_of_them = |part: &Range<usize>| {
            let is_whole = part.start <= words.start && part.end >= words.end;
            part.start < words.end && part.end > words.start && !is_whole
        };
        let is_parted = order.has_other_between
            || self.text[words.clone()].contains('\t')
            || self.leftward_in(line).any(|part| is_a_part_of_them(&part));
        // In a line from the left, what stands before all of its words turns them too.
        let from = match is_from_right || order.words == 1 {
            true => words.start + 1,
            false => line.start,
        };
        let next = self.turning.partition_point(|place| *place < from);
        (is_from_right || self.goes_leftward) && is_parted
            || self.goes_leftward && (order.words > 1 || order.compares)
            || self
                .turning
                .get(next)
                .is_some_and(|place| *place < words.end)
            || self.leftward_in(line).any(|part| {
                let part = with_its_numbers(&self.text, &part);
                // Each side of a tab goes by itself.
                let mut sides = part.split('\t').map(Order::of);
                sides.any(|side| side.is_led_by_a_number() || side.is_turned_from_right())
            })
            || self.takes_along(line)
            || !is_from_right && self.is_read_otherwise(line)
    }

    /// Whether something that goes to the left by itself takes along what comes after it, in one of
    /// the parts that go to the right.
    fn takes_along(&self, line: &Range<usize>) -> bool {
        let mut from = line.start;
        let mut takes = |to: usize, next: usize| {
            let part = &self.text[from..to];
            from = next;
            Order::of(part).takes_along
        };
        let mut parts = self.leftward_in(line).filter(|part| !part.is_empty());
        parts.any(|part| takes(part.start, part.end)) || takes(line.end, line.end)
    }

    /// Whether a person reads a line from the left otherwise than the file has it: its words and its
    /// numbers. What stands at one end of a part of it that goes from right to left is seen at the
    /// part's other end.
    fn is_read_otherwise(&self, line: &Range<usize>) -> bool {
        let mut seen = String::new();
        let mut from = line.start;
        for part in self.leftward_in(line).filter(|part| !part.is_empty()) {
            seen += &self.text[from..part.start];
            if part.start == from && from > line.start {
                // Something that is not in the text stands between two such parts.
                seen.push(' ');
            }
            let sides = self.text[part.clone()].split('\t').map(from_the_right);
            seen += &sides.collect::<Vec<_>>().join("\t");
            from = part.end;
        }
        if from == line.start {
            return false;
        }
        seen += &self.text[from..line.end];
        read_from_left(&seen) != read_from_left(&self.text[line.clone()])
    }

    /// Whether the digits of a number go two ways. That is another number to anyone.
    fn parts_a_number(&self, line: &Range<usize>) -> bool {
        let mut parts = self.leftward_in(line).filter(|part| !part.is_empty());
        let mut part = parts.next();
        // Which way the last digit goes, and whether a point stands after it.
        let mut number: Option<(bool, bool)> = None;
        for (at, letter) in self.text[line.clone()].char_indices() {
            let at = line.start + at;
            while part.as_ref().is_some_and(|part| part.end <= at) {
                part = parts.next();
            }
            let goes_leftward = part.as_ref().is_some_and(|part| part.start <= at);
            number = match number {
                _ if is_invisible(letter) => number,
                Some((way, _)) if letter.is_numeric() && way != goes_leftward => return true,
                _ if letter.is_numeric() => Some((goes_leftward, false)),
                Some((way, false)) if is_a_point(letter) => Some((way, true)),
                _ => None,
            };
        }
        false
    }
}

impl<'s, 'a> Story<'s, 'a> {
    pub fn new(text: &'a str, file: &'s File, gathered: &'s mut Gathered) -> Self {
        Story {
            xml: Xml::new(text, Some(Program::Word)),
            file,
            gathered,
            named: Named::default(),
            fields: Fields::new(file.known.updates_fields),
            table: None,
            area: Area::OPEN,
            section: 0,
            is_body: false,
            under: None,
            runs: None,
            goes_leftward: false,
            has_linked_boxes: text.contains("linkedTxbx"),
            is_white: false,
            old_kinds: BTreeMap::new(),
            kept: 0,
        }
    }

    /// After the story's end: a field that did not end is one whose code Word shows as text.
    pub fn end(&self) -> Read<()> {
        self.fields.end()
    }

    pub fn paper(&self) -> Paper {
        self.file.paper(self.section)
    }

    /// Everything in the element the reader stands in.
    pub fn blocks(&mut self, into: &mut Vec<Block>) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            self.block(&child, into)?;
        }
        Ok(())
    }

    pub fn block(&mut self, element: &Element, into: &mut Vec<Block>) -> Read<()> {
        match element.named() {
            (Space::Word, "p") => self.paragraph(into),
            (Space::Word, "tbl") => {
                let from = into.len();
                self.table(into)?;
                if self.under.is_some() {
                    into[from..].iter_mut().for_each(Block::fold_away);
                }
                Ok(())
            }
            _ if goes_around_blocks(element) => self.blocks(into),
            (Space::Equation, "oMath" | "oMathPara") => self.picture(self.under.is_some()),
            _ => self.other(element),
        }
    }

    // --------------------------------------------------------------------- paragraphs

    fn paragraph(&mut self, into: &mut Vec<Block>) -> Read<()> {
        let mut line = Line::default();
        self.style_line(&mut line, None);
        self.paragraph_parts(&mut line)?;
        let ends_a_section = line.ends_a_section;
        let is_folded = self.is_folded(&line);
        if self.is_body && !is_folded {
            let end = self.file.styles.end(&line.own, line.below);
            self.under = line.own.folds(&end);
        }
        self.end_line(line, is_folded, into)?;
        if ends_a_section {
            // Word opens no file where one ends in a cell, and no program writes one.
            if !self.is_body {
                return Err(refused(Why::Damaged));
            }
            self.section += 1;
            self.area = self.paper().area();
        }
        Ok(())
    }

    /// Whether a paragraph stands under a folded title, by what was read so far of what it says of
    /// itself. A title in a table or a box ends none.
    fn is_folded(&self, line: &Line) -> bool {
        self.under.is_some_and(|under| {
            let is_above = line.own.level.is_some_and(|level| level <= under);
            !(self.is_body && (is_above || line.ends_a_section))
        })
    }

    fn paragraph_parts(&mut self, line: &mut Line) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            if child.is(Space::Word, "pPr") && !line.begun {
                once(&mut line.is_said)?;
                let mut own = Paragraph::default();
                let (style, ends_a_section) = own.read(&mut self.xml, &self.file.known)?;
                line.own = own;
                line.ends_a_section |= ends_a_section;
                self.style_line(line, style.as_deref());
            } else {
                self.inline(line, &child)?;
            }
        }
        Ok(())
    }

    fn style_line(&self, line: &mut Line, style: Option<&str>) {
        let table = self.table.as_deref();
        let number = self.file.styles.number(Kind::Paragraph, style);
        let style = self.file.styles.of(Kind::Paragraph, style);
        line.below = self.file.styles.below(style, table);
        line.below.letters = line.below.letters.or_white(self.is_white);
        let own = std::mem::take(&mut line.own);
        let lists = &self.file.lists;
        line.own = self.file.styles.paragraph(own, style, table, lists);
        let end = self.file.styles.end(&line.own, line.below);
        line.lay = Lay::of(&line.own, number, end.points, self.file.known.tab);
    }

    /// A part of a paragraph: letters, or what goes around some of them.
    fn inline(&mut self, line: &mut Line, part: &Element) -> Read<()> {
        match part.named() {
            (Space::Word, "r") => {
                line.begun = true;
                self.run(line, &mut Run::default())
            }
            (Space::Equation, "oMath" | "oMathPara") => self.equation(line, part),
            // Before the letters of a paragraph Word takes some that stand deeper to be its own.
            // No program writes one there.
            (Space::Word, "pPr") if !line.begun => Err(refused(Why::Damaged)),
            (Space::Word, "fldSimple") => {
                line.begun = true;
                let face = self.face(line, &Run::default());
                let code = self.xml.own(part, "instr")?.unwrap_or_default();
                let again = Again::read(&self.xml, part)?;
                self.fields.open_simple(&code, again, face)?;
                self.inlines(line)?;
                let shown = self.fields.close(face, &self.file.known)?;
                self.end_field(line, face, shown)
            }
            (Space::Word, "bdo") => {
                let way = match self.xml.own(part, "val")?.as_deref() {
                    Some("rtl") => Way::Left,
                    _ => Way::Right,
                };
                let around = self.runs.replace(way);
                self.inlines(line)?;
                self.runs = around;
                Ok(())
            }
            (Space::Word, "dir") => {
                let is_leftward = self.xml.own(part, "val")?.as_deref() == Some("rtl");
                let around = std::mem::replace(&mut self.goes_leftward, is_leftward);
                self.inlines(line)?;
                self.goes_leftward = around;
                Ok(())
            }
            _ if goes_around_letters(part) => self.inlines(line),
            _ => self.other(part),
        }
    }

    /// Puts what is seen of a field where it ends.
    fn end_field(&mut self, line: &mut Line, face: Face, shown: Shown) -> Read<()> {
        if self.shows(face) && shown.is_one_thing {
            line.turns_around();
        }
        for (face, words) in &shown.pieces {
            self.put(line, *face, words)?;
        }
        line.hides |= shown.hides;
        if self.shows(face) {
            self.gathered
                .leave_out(LeftOut::Picture, one_of(shown.drawn.is_some()));
            self.gathered
                .leave_out(LeftOut::ListNumber, one_of(shown.number));
            if let Some(drawn) = shown.drawn {
                line.lay.add_drawn(&line.own, drawn);
            }
            if let Some((own, letters)) = shown.takes {
                self.takes_room(line, own, letters);
                if !shown.is_one_thing && self.shows(own) {
                    line.ends_leftward = own.goes_leftward;
                }
            }
        }
        Ok(())
    }

    /// Leaves the room of what Word puts there by itself, about as many letters with this face.
    fn takes_room(&self, line: &mut Line, face: Face, letters: usize) {
        if self.shows(face) {
            line.stands_between(face.goes_leftward);
            line.goes_leftward |= self.goes_leftward;
            let count = Count {
                letters,
                ..Count::default()
            };
            line.lay.add(&line.own, &face, count, false);
        }
    }

    /// What Word puts there itself whatever the file says: a number, which goes the way its letters
    /// would, and which turns the words around it as no letters do.
    fn stands_there(&self, line: &mut Line, face: Face, letters: usize) {
        if self.shows(face) {
            line.turns_around();
        }
        self.takes_room(line, face, letters);
    }

    /// Whether a person sees something with this face where the reader stands.
    fn shows(&self, face: Face) -> bool {
        !face.hidden && !self.fields.in_code() && !self.fields.hides()
    }

    fn inlines(&mut self, line: &mut Line) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            self.inline(line, &child)?;
        }
        Ok(())
    }

    fn run(&mut self, line: &mut Line, run: &mut Run) -> Read<()> {
        while let Some(child) = self.xml.child()? {
            // What is said of letters is said of those after it, also in the middle of a run.
            if child.is(Space::Word, "rPr") {
                let style = run.own.read(&mut self.xml, &self.file.known)?;
                run.style = style.or(run.style.take());
                continue;
            }
            let face = self.face(line, run);
            match child.named() {
                // The code of a field, which outside one Word shows as any letters.
                (Space::Word, "t" | "instrText") => {
                    let as_it_is =
                        self.xml.value(&child, "xml:space")?.as_deref() == Some("preserve");
                    let words = self.xml.words()?;
                    let words = if as_it_is {
                        &words
                    } else {
                        words.trim_matches(IS_BLANK_IN_XML)
                    };
                    self.letters(line, face, words)?;
                    continue;
                }
                (Space::Word, "tab" | "ptab") => self.put(line, face, "\t")?,
                (Space::Word, "br" | "cr") => {
                    if self.is_page_break(&child)? && !face.hidden && !self.fields.in_code() {
                        line.breaks.add();
                    }
                    self.put(line, face, "\n")?;
                }
                (Space::Word, "noBreakHyphen") => self.put(line, face, "-")?,
                // It shows only where a word is cut at the end of a line.
                (Space::Word, "softHyphen") => {
                    if self.shows(face) {
                        line.stands_between(face.goes_leftward);
                        line.ends_leftward = face.goes_leftward;
                    }
                }
                // It goes nowhere, whatever is said of it, and parts the words around it.
                (Space::Word, "sym") => {
                    let mut face = face;
                    face.goes_leftward = false;
                    let sign = self.sign(&child)?;
                    self.symbol(line, face, sign)?;
                }
                (Space::Word, "fldChar") => {
                    let kind = self.xml.own(&child, "fldCharType")?.unwrap_or_default();
                    let again = Again::read(&self.xml, &child)?;
                    let known = &self.file.known;
                    let shown = self.fields.mark(&kind, again, face, &mut self.xml, known)?;
                    self.end_field(line, face, shown)?;
                    continue;
                }
                // Word shows a note also where the letters that name it are hidden.
                (Space::Word, "footnoteReference" | "endnoteReference") => {
                    let is_seen = !self.is_folded(line);
                    let notes = match child.name() {
                        "footnoteReference" => &mut self.named.footnotes,
                        _ => &mut self.named.endnotes,
                    };
                    name_note(&self.xml, &child, self.section, is_seen, notes)?;
                    if !self.xml.own_flag(&child, "customMarkFollows")? {
                        self.stands_there(line, face, 1);
                    }
                }
                // The number of the note itself, and the line that sets notes apart from the text.
                (
                    Space::Word,
                    "footnoteRef" | "endnoteRef" | "separator" | "continuationSeparator",
                ) => self.stands_there(line, face, 1),
                // The number of the page, or the day, which Word puts there by itself.
                (
                    Space::Word,
                    "pgNum" | "dayShort" | "monthShort" | "yearShort" | "dayLong" | "monthLong"
                    | "yearLong",
                ) => {
                    let shows = self.shows(face);
                    self.gathered.leave_out(LeftOut::ListNumber, one_of(shows));
                    // The longest is the name of a month or a day.
                    self.stands_there(line, face, 9);
                }
                (Space::Word, "drawing" | "pict" | "object") if !self.fields.in_code() => {
                    let is_hidden = face.hidden || self.fields.hides();
                    self.shape(line, is_hidden, child.name() == "object")?;
                    continue;
                }
                (Space::Word, "contentPart") => {
                    if self.shows(face) {
                        line.turns_around();
                    }
                    self.picture(face.hidden)?;
                    continue;
                }
                // How a word is said stands above it; a person sees both.
                (Space::Word, "ruby") => {
                    if self.shows(face) {
                        line.turns_around();
                    }
                    self.ruby(line)?;
                    continue;
                }
                _ => {
                    self.other(&child)?;
                    continue;
                }
            }
            self.xml.skip()?;
        }
        Ok(())
    }

    /// Letters, and smaller ones above them.
    fn ruby(&mut self, line: &mut Line) -> Read<()> {
        let mut above = (None, 0.0);
        while let Some(part) = self.xml.child()? {
            match part.named() {
                (Space::Word, "rubyPr") => {
                    while let Some(look) = self.xml.child()? {
                        match look.named() {
                            (Space::Word, "hps") => above.0 = Some(half_points(&self.xml, &look)?),
                            (Space::Word, "hpsRaise") => above.1 = half_points(&self.xml, &look)?,
                            _ => {}
                        }
                        self.xml.skip()?;
                    }
                }
                (Space::Word, "rt") => {
                    line.above = Some(above);
                    self.inlines(line)?;
                    line.above = None;
                }
                _ => self.inline(line, &part)?,
            }
        }
        Ok(())
    }

    /// An equation, which is counted as a picture is.
    fn equation(&mut self, line: &mut Line, part: &Element) -> Read<()> {
        let equation = Equation {
            points: line.below.letters.points(),
            is_in_a_line: part.name() == "oMath" || !shows_nothing(&line.text),
            styles: &self.file.styles,
        };
        let size = equation.read(&mut self.xml, part.name())?;
        let shows = !self.is_folded(line) && !self.fields.in_code() && !self.fields.hides();
        self.gathered.leave_out(LeftOut::Picture, one_of(shows));
        if shows {
            line.stands_between(false);
            line.ends_leftward = false;
            line.lay
                .add_equation(&line.own, size, equation.is_in_a_line);
        }
        Ok(())
    }

    /// Whether what stands after a break is on another page. A break of columns is one where a page
    /// has a single column.
    fn is_page_break(&self, element: &Element) -> Read<bool> {
        Ok(match self.xml.own(element, "type")?.as_deref() {
            Some("page") => true,
            Some("column") => self.paper().last_column == 0.0,
            _ => false,
        })
    }

    fn face(&self, line: &Line, run: &Run) -> Face {
        let style = run.style.as_deref();
        let style = style.and_then(|name| self.file.styles.of(Kind::Letters, Some(name)));
        let mut face = line.below.face(run.own, style);
        if let Some((points, raised)) = line.above {
            face = face.above(points.unwrap_or(face.points), raised);
        }
        face.hidden |= self.is_folded(line);
        face
    }

    /// Adds letters as a person sees them: in a symbol font they are others than the file's, and a
    /// line break among them, which only sets the file's own lines apart, is a blank with those
    /// after it.
    fn letters(&mut self, line: &mut Line, face: Face, words: &str) -> Read<()> {
        if face.hidden || self.fields.in_code() {
            return self.put(line, face, words);
        }
        let mut shown = String::with_capacity(words.len());
        let mut words = words.chars().peekable();
        while let Some(letter) = words.next() {
            if matches!(letter, '\n' | '\r') {
                while words
                    .next_if(|next| IS_BLANK_IN_XML.contains(next))
                    .is_some()
                {}
                shown.push(' ');
            } else {
                shown.push(face.shows(letter).ok_or(refused(Why::UnreadableText))?);
            }
        }
        self.put(line, face, &shown)
    }

    fn put(&mut self, line: &mut Line, face: Face, text: &str) -> Read<()> {
        let shows = !text.chars().all(is_blank);
        match self.fields.take(face, text, shows && !face.hidden) {
            Place::Taken => return Ok(()),
            Place::Hidden => return Ok(()),
            Place::Here => {}
        }
        if face.hidden {
            line.hides |= shows;
            return Ok(());
        }
        if self.runs.is_some_and(|way| way.turns_some(text)) {
            return Err(refused(Why::UnreadableText));
        }
        self.keep(text.len())?;
        let from = line.text.len();
        line.text.push_str(text);
        if face.height != Height::Level {
            line.moved.push((from..line.text.len(), face.height));
        }
        line.goes_leftward |= self.goes_leftward;
        if face.goes_leftward && !text.is_empty() {
            let goes_on = |last: &&mut Range<usize>| last.end == from && line.apart != Some(from);
            match line.leftward.last_mut().filter(goes_on) {
                Some(last) => last.end = line.text.len(),
                None => line.leftward.push(from..line.text.len()),
            }
        }
        if text.ends_with('\n') {
            line.ends_leftward = false;
        } else if face.goes_leftward && !text.is_empty() {
            line.ends_leftward = true;
        } else if let Some(goes_leftward) = ends_leftward(text) {
            line.ends_leftward = goes_leftward;
        }
        let (tabs, breaks) = (text.matches('\t').count(), text.matches('\n').count());
        let count = Count {
            letters: text.chars().count() - tabs - breaks,
            tabs,
            breaks,
        };
        line.lay.add(&line.own, &face, count, shows);
        if shows {
            line.looks = line.looks.with(face.looks);
            line.looks.tiny |= line.is_squeezed(face.fit, count.letters);
            line.breaks.go_on();
        }
        Ok(())
    }

    /// The sign a `sym` stands for, as the file names it: a font, and a letter of it.
    fn sign(&self, element: &Element) -> Read<Option<char>> {
        let font = self.xml.own(element, "font")?.unwrap_or_default();
        let letter = self.xml.own(element, "char")?.unwrap_or_default();
        let letter = u32::from_str_radix(&letter, 16)
            .ok()
            .and_then(char::from_u32);
        let font = self.file.known.font(&font);
        Ok(font.shows(letter.ok_or(refused(Why::Damaged))?))
    }

    fn symbol(&mut self, line: &mut Line, face: Face, sign: Option<char>) -> Read<()> {
        match sign {
            Some(sign) => self.put(line, face, sign.encode_utf8(&mut [0; 4])),
            None if face.hidden || self.fields.in_code() => self.put(line, face, "?"),
            None => Err(refused(Why::UnreadableText)),
        }
    }

    /// Counts text that is kept until its place is given. A document above the limit ends here,
    /// before it fills the reader's memory.
    pub fn keep(&mut self, bytes: usize) -> Read<()> {
        self.kept += bytes;
        if self.kept > MAX_TEXT {
            return Err(refused(Why::TooLarge));
        }
        Ok(())
    }

    fn end_line(&mut self, mut line: Line, is_folded: bool, into: &mut Vec<Block>) -> Read<()> {
        let end = self.file.styles.end(&line.own, line.below).points;
        let level = line.own.list_level.unwrap_or(0);
        let lists = &self.file.lists;
        if let Some(sizes) = line.own.list.and_then(|list| lists.sizes(list, level, end)) {
            line.lay.add_number(&line.own, sizes);
        }
        line.lay.pushes = std::mem::take(&mut line.pushes);
        let seen = seen(&with_numbers(&line.text, &line.moved))?;
        let text = seen.text.trim_matches('\n');
        let shows = !shows_nothing(text);
        let low = Looks {
            tiny: line.lay.is_low(),
            ..Looks::default()
        };
        let is_turned = shows && line.is_turned();
        let mut block = Block {
            is_turned,
            text: if shows {
                text.to_string()
            } else {
                String::new()
            },
            looks: line.looks.with(low),
            is_title: line.own.level.is_some_and(|level| level < 9),
            hides: line.hides || seen.hides_letters,
            has_number: self.has_number(&line.own),
            lay: line.lay,
            is_settled: false,
            section: self.section,
            breaks: Breaks {
                before: line.own.begins_a_page == Some(true),
                ..line.breaks
            },
        };
        if is_folded {
            block.fold_away();
        }
        push(into, block)?;
        for block in line.boxes {
            push(into, block)?;
        }
        Ok(())
    }

    /// Reads ahead with a copy of the reader. What all of them read is counted: where things stand
    /// in one another, what is in the last is read again for each.
    pub fn ahead<T>(
        &mut self,
        xml: &mut Xml<'a>,
        look: impl FnOnce(&mut Xml<'a>) -> Read<T>,
    ) -> Read<T> {
        let from = xml.at();
        let found = look(xml)?;
        self.gathered.read_ahead(xml.at() - from)?;
        Ok(found)
    }

    fn has_number(&self, own: &Paragraph) -> bool {
        let level = own.list_level.unwrap_or(0);
        own.list
            .is_some_and(|list| self.file.lists.number(list, level))
    }

    /// Gives the blocks of one place that a person sees there, from the top down, and counts what
    /// is said of the others.
    pub fn settle(&mut self, blocks: Vec<Block>, column: &mut Column) -> Read<Vec<Block>> {
        let mut seen = Vec::new();
        column.begin(
            blocks
                .iter()
                .filter(|block| !block.is_settled)
                .map(|block| &block.lay),
        );
        for mut block in blocks {
            if block.is_settled {
                seen.push(block);
                continue;
            }
            let sight = column.looks_at(&block.lay);
            let is_empty = block.text.is_empty();
            let is_seen = !is_empty && sight != Sight::Out;
            let hides = block.hides || !is_empty && !is_seen;
            self.gathered.leave_out(LeftOut::HiddenText, one_of(hides));
            if is_seen {
                // Of words seen in another order a person would read others than a model.
                if block.is_turned || block.text.chars().any(is_private) {
                    return Err(refused(Why::UnreadableText));
                }
                block.looks.tiny |= sight == Sight::Cut;
                block.looks.partly |= sight == Sight::Partly;
                self.gathered
                    .leave_out(LeftOut::ListNumber, one_of(block.has_number));
                seen.push(block);
            }
        }
        Ok(seen)
    }

    // --------------------------------------------------------------------- what is not read

    /// Reads to the end of the element the reader stands in. Says whether it holds letters.
    pub fn holds_letters(&mut self) -> Read<bool> {
        let mut holds = false;
        let mut path = Vec::new();
        loop {
            match self.xml.next()? {
                Next::Child(child) => {
                    path.push(matches!(child.named(), (Space::Word, "t" | "delText")));
                }
                Next::Text(text) => {
                    let is_letters = path.last() == Some(&true);
                    holds |= is_letters && !text.chars().all(is_blank);
                }
                Next::End if path.pop().is_none() => return Ok(holds),
                Next::End => {}
            }
        }
    }

    /// An element with no letters in it that Delego knows of. Any there are said to be left out.
    pub fn other(&mut self, element: &Element) -> Read<()> {
        let deleted = matches!(
            element.named(),
            (Space::Word, "del" | "moveFrom" | "delText")
        );
        self.leave_out(if deleted {
            LeftOut::DeletedText
        } else {
            LeftOut::HiddenText
        })
    }

    /// Leaves out what is in the element the reader stands in. It counts when it holds letters.
    fn leave_out(&mut self, kind: LeftOut) -> Read<()> {
        let holds = self.holds_letters()?;
        self.gathered.leave_out(kind, one_of(holds));
        Ok(())
    }

    /// Something a person sees and Delego does not read, unless it is hidden.
    fn picture(&mut self, is_hidden: bool) -> Read<()> {
        if !is_hidden && !self.fields.in_code() && !self.fields.hides() {
            self.gathered.leave_out(LeftOut::Picture, 1);
        }
        self.xml.skip()
    }
}

/// Refuses what an element says of itself a second time: Word takes in both, and no program writes
/// two.
pub fn once(is_said: &mut bool) -> Read<()> {
    match std::mem::replace(is_said, true) {
        true => Err(refused(Why::Damaged)),
        false => Ok(()),
    }
}

pub fn push(into: &mut Vec<Block>, block: Block) -> Read<()> {
    if into.len() >= MAX_ROWS as usize {
        return Err(refused(Why::TooLarge));
    }
    into.push(block);
    Ok(())
}

/// Whether an element only goes around paragraphs and tables, and what is in it stands where it
/// does.
pub fn goes_around_blocks(element: &Element) -> bool {
    let named = ["sdt", "sdtContent", "customXml", "ins", "moveTo"];
    named.iter().any(|name| element.is(Space::Word, name))
}

/// The same for the letters of a paragraph.
pub fn goes_around_letters(element: &Element) -> bool {
    const NAMED: [&str; 10] = [
        "ins",
        "moveTo",
        "hyperlink",
        "smartTag",
        "customXml",
        "dir",
        "sdt",
        "sdtContent",
        "rt",
        "rubyBase",
    ];
    NAMED.iter().any(|name| element.is(Space::Word, name))
}

fn name_note(
    xml: &Xml,
    reference: &Element,
    section: usize,
    is_seen: bool,
    notes: &mut BTreeMap<i64, Note>,
) -> Read<()> {
    let id = xml.own(reference, "id")?.ok_or(refused(Why::Damaged))?;
    let id = id.trim().parse().map_err(|_| refused(Why::Damaged))?;
    let number = u32::try_from(notes.len() + 1).map_err(|_| refused(Why::TooLarge))?;
    let note = notes.entry(id).or_insert(Note {
        number,
        section,
        is_seen,
    });
    note.is_seen |= is_seen;
    Ok(())
}
