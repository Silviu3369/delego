//! Letters put into words, lines and parts as they stand on the page (M10 T10.6; ADR-037, 6).
//!
//! A PDF has no words, no lines and no paragraphs, only letters at places. So where a word ends is
//! told by a gap, and where a paragraph does by the room between two lines. Lines are read in the
//! order they are drawn in; a letter that is drawn later into a line is read where it stands.

use super::letters::{AGAIN, Before, Letter};
use super::rules::{Across, Rules};
use super::unreadable;
use super::veils::By;
use crate::order::from_the_right;
use crate::raised::{Height, LARGE_RAISED, write_numbers};
use crate::seen::{
    Looks, THIN_SHAPE, TINY, TINY_SHAPE, goes_left, goes_right, is_an_accent, seen, shows_nothing,
};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::kurbo::Vec2;
use std::collections::BTreeMap;

/// How far lines of one part stand from one another at most, in sizes of the smaller one. It fits
/// all files of W7: three programs, tables and paragraphs.
const ONE_PART: f64 = 1.75;
/// The gaps that are a blank and a tab, in widths of an `m`. After a blank that is drawn, a smaller
/// gap will do.
const BLANK: f64 = 0.15;
const DRAWN_BLANK: f64 = 0.05;
pub const TAB: f64 = 0.9;
/// Between the shapes of two letters there is some room without a blank too.
const SEEN_BLANK: f64 = 0.2;
/// A small gap without a drawn blank is none where the shapes nearly touch: it only keeps the tail of
/// a `j` off the bracket before it.
const SMALL_GAP: f64 = 0.22;
const TOUCHING: f64 = 0.08;
/// How much further apart than the others in their row two digits stand that are of two numbers.
const OWN_NUMBER: f64 = 0.06;
/// Letters may be set nearer to one another by about a thirteenth of their size, as two `1`s are in
/// some fonts. So this much more is not counted beside two that may be.
const SET_NEARER: f64 = 0.035;
/// Other signs are set nearer in some fonts, and by no more than this.
const MOST_NEARER: f64 = 0.06;
/// Nor from a text to one that goes on right where it ends.
const RIGHT_AFTER: f64 = 0.02;
/// The widest blank before a word that was drawn later than the line it belongs to. A gap as wide as
/// a tab is one between columns.
const WORD_GAP: f64 = 0.6;
/// How much two lines of a column differ in where they begin, end or have their middle.
const ALIGNED: f64 = 0.02;
/// The widest that a line which fills its column may make one of its blanks.
const WIDE_BLANK: f64 = 3.0;
/// How much nearer, in its sizes, a letter may begin than the one before ends, on its very height,
/// and be the next one of its word: the `a` of `Yard` stands partly under the `Y`.
const UNDER: f64 = 0.2;
/// How far from a line's own height a letter may stand that goes on in it, and one that is only
/// drawn near it.
const GOES_ON: f64 = 0.5;
const BESIDE: f64 = 0.3;
/// The same for a small number that is drawn later than its line, right after a letter of it, and how
/// far from that letter it may stand, and over the ones around it.
const RAISED_LATER: f64 = 0.6;
const RIGHT_BESIDE: f64 = 0.1;
/// How much of two shapes is in one place when they are a blot.
const NEARLY_ALL: f64 = 0.75;
/// How much of a sign's room is below another one's when one stands above the other.
const ONE_ABOVE: f64 = 0.3;
/// How far from the middle of a letter a point stands that is not a part of it.
const OFF_MIDDLE: f64 = 0.02;
/// So many of a letter's nine points on the ink of the one before, and it is lost in it.
const HIDDEN_ON: usize = 3;
/// How far off its line a number is raised or lowered, in sizes of the line, and one that is nearly
/// as large as the others. A smaller one has less than this part of their size.
pub const RAISED: f64 = 0.1;
const SMALLER: f64 = 0.9;
/// How many times as large a letter is that is larger than another.
const LARGER: f64 = 1.001;
/// The smallest that a raised letter is, in sizes of its line.
const MUCH_SMALLER: f64 = 0.4;
/// The most from one dot or line of a form to the next, in widths of an `m`, and from one sign of
/// three dots to the next. And how much one step may differ from another.
const STEP: f64 = 0.65;
const WIDE_STEP: f64 = 1.1;
const UNEVEN: f64 = 0.05;
/// So many dots that stand by themselves are a line to write on.
const ROW: usize = 3;
/// How many steps such a line goes on at most without a dot.
const MISSING: i32 = 3;
/// How much nearer than its room is wide a letter may stand and still be the next one, in its sizes.
const SAME_STEP: f64 = 0.02;
/// How much of its room a letter keeps, at least, where the letters of a line are set nearer. And
/// of how much of it two that touch are still two.
const NARROWED: f64 = 0.6;
const HARDLY_NARROWED: f64 = 0.75;
/// The most times a letter is held against a line on one page: some seconds.
const MAX_LOOKS: usize = 20_000_000;

/// The letters of a page as a person reads them.
#[derive(Default)]
pub struct Written {
    pub parts: Vec<(String, Looks)>,
    /// How many texts are out of sight.
    pub hidden: usize,
}

/// A place along a line, to be put in order by.
type At = (i64, usize);

struct Line {
    /// How far down it stands, and how large its largest letters are.
    down: f64,
    size: f64,
    breadth: f64,
    /// Its letters from its beginning on: where each ends, and which it is. None when they were
    /// put into another line.
    letters: BTreeMap<At, (f64, usize)>,
    /// Where the last of them ends.
    end: f64,
    /// The line of the letter that was drawn before its first one.
    after: usize,
    /// The line of the large word that it stands beside, if it is of a text of small lines there.
    beside: Option<usize>,
    /// Whether it begins above or below another line, right after a larger letter, as the `st` of
    /// `1st` may.
    is_raised: bool,
}

/// Lines that go the same way.
struct Way {
    along: Vec2,
    lines: Vec<Line>,
    /// Which lines stand at each height.
    heights: BTreeMap<i64, Vec<usize>>,
    /// The line of the letter before, and how far down that stands.
    last: usize,
    down: f64,
    /// The last letters, if they were taken for a number above or below a line drawn before.
    raised: Option<Above>,
    /// The last letters, if they are above or below the end of their line.
    above: Option<Above>,
    /// The lines that are drawn across them.
    rules: Across,
}

/// Letters that were put above or below a line, one after the other.
struct Above {
    line: usize,
    /// Where the line ended before them.
    after: f64,
    /// Which places they have in the line, and how many are no numbers or signs.
    places: Vec<At>,
    letters: usize,
    /// Where they stand, as a line of their own would, and where the last one ends.
    down: f64,
    size: f64,
    breadth: f64,
    end: f64,
}

/// Places are put in order in steps of a thousandth.
fn step_of(at: f64) -> i64 {
    (at * 1000.0).round() as i64
}

/// Where a letter stands for its line: how far down, and from where to where.
struct Stands {
    down: f64,
    from: f64,
    to: f64,
    /// Where its shape does.
    shape: (f64, f64),
}

impl Stands {
    fn of(letter: &Letter, along: Vec2) -> Stands {
        // The next line is on the right of one who goes along this one.
        let next = Vec2::new(along.y, -along.x);
        let from = letter.at.to_vec2().dot(along);
        let down = letter.at.to_vec2().dot(next);
        let shape = letter.place.ends(along);
        if is_a_mark_on_another(letter) {
            // It stands on the letter that its middle is in.
            let middle = (shape.0 + shape.1) / 2.0;
            return Stands {
                down,
                from: middle,
                to: middle,
                shape,
            };
        }
        // A font may not say how wide its letters are.
        let to = if letter.width > 0.0 {
            from + letter.width
        } else {
            shape.1.max(from)
        };
        Stands {
            down,
            from,
            to,
            shape,
        }
    }
}

fn is_a_mark_on_another(letter: &Letter) -> bool {
    letter.text.chars().all(is_an_accent)
}

struct Page {
    ways: Vec<Way>,
    /// The line of each part's first letter and so on, in the order they are drawn.
    order: Vec<(usize, usize)>,
    looks: usize,
}

/// Puts the letters of a page in lines, and the lines in parts. `unit` is how large a unit of the
/// page is, in points.
pub fn written(letters: &[Option<Letter>], rules: &Rules, unit: f64) -> Read<Written> {
    let mut page = Page {
        ways: Vec::new(),
        order: Vec::new(),
        looks: MAX_LOOKS,
    };
    let mut last = 0;
    for (nth, letter) in letters.iter().enumerate() {
        if let Some(letter) = letter
            && letter.is_seen()
        {
            last = page.way(letter, last);
            page.put(letter, nth, last)?;
        }
    }
    for way in &mut page.ways {
        way.rules = rules.across(way.along);
    }
    page.join_lines()?;
    let mut written = Written {
        parts: Vec::new(),
        hidden: page.hidden(letters)?,
    };
    // Which part a line may still go on in, for each way.
    let mut open: Vec<Option<(usize, usize)>> = vec![None; page.ways.len()];
    for (way, line) in std::mem::take(&mut page.order) {
        let own = &page.ways[way];
        if own.lines[line].letters.is_empty() {
            continue;
        }
        let (text, looks) = own.lines[line].read(letters, own, unit, &mut page.looks)?;
        let text = seen(&text)?;
        written.hidden += usize::from(text.hides_letters);
        if shows_nothing(&text.text) {
            continue;
        }
        let goes_on = open[way].filter(|(_, before)| {
            let (before, line) = (&own.lines[*before], &own.lines[line]);
            let apart = line.down - before.down;
            apart > 0.0 && apart <= ONE_PART * before.size.min(line.size)
        });
        let part = match goes_on {
            Some((part, _)) => {
                let (all, its) = &mut written.parts[part];
                all.push('\n');
                all.push_str(&text.text);
                *its = its.with(looks);
                part
            }
            None => {
                written.parts.push((text.text, looks));
                written.parts.len() - 1
            }
        };
        open[way] = Some((part, line));
    }
    Ok(written)
}

impl Page {
    /// The lines that go the way of a letter: the ones of the letter before, if they do.
    fn way(&mut self, letter: &Letter, last: usize) -> usize {
        // About one degree.
        let is_same = |way: &Way| way.along.dot(letter.way) > 0.999_85;
        if self.ways.get(last).is_some_and(is_same) {
            return last;
        }
        self.ways.iter().position(is_same).unwrap_or_else(|| {
            self.ways.push(Way {
                along: letter.way,
                lines: Vec::new(),
                heights: BTreeMap::new(),
                last: 0,
                down: 0.0,
                raised: None,
                above: None,
                rules: Across::default(),
            });
            self.ways.len() - 1
        })
    }

    /// Puts a letter that is seen into its line.
    fn put(&mut self, letter: &Letter, nth: usize, way: usize) -> Read<()> {
        let stands = Stands::of(letter, self.ways[way].along);
        let own = &mut self.ways[way];
        if let Some(no_number) = own.goes_on_over_letters(letter, &stands) {
            self.order.push((way, own.part(no_number)));
        }
        let line = own.line_of(letter, nth, &stands, &mut self.looks)?;
        let line = match own.turns_back(line, letter, &stands) {
            Some(above) => {
                let large = above.line;
                self.order.push((way, own.part(above)));
                let second = own.begin(letter, &stands);
                own.lines[second].beside = Some(large);
                self.order.push((way, second));
                second
            }
            None => match line {
                Some(line) => line,
                None => {
                    let is_raised = own.right_beside(letter, None, &stands, &mut self.looks)?;
                    let line = own.begin(letter, &stands);
                    own.lines[line].is_raised = is_raised.is_some();
                    self.order.push((way, line));
                    line
                }
            },
        };
        own.note_above(line, letter, &stands, nth);
        own.add(line, letter, &stands, nth);
        Ok(())
    }

    /// Puts lines together that have grown so near to one another that they are read as one: words
    /// were drawn before the beginning of a line that was there.
    fn join_lines(&mut self) -> Read<()> {
        for way in &mut self.ways {
            let columns = Columns::of(&way.lines);
            for line in (0..way.lines.len()).rev() {
                if let Some(other) = way.joins(line, &columns, &mut self.looks)? {
                    way.join(line, other);
                }
            }
        }
        Ok(())
    }

    /// Notes in their lines the letters that nobody sees, and counts the texts that are in none.
    fn hidden(&mut self, letters: &[Option<Letter>]) -> Read<usize> {
        let mut texts = 0;
        let mut is_in_one = false;
        for (nth, letter) in letters.iter().enumerate() {
            let Some(letter) = letter else {
                texts += 1;
                is_in_one = false;
                continue;
            };
            if letter.is_seen() {
                is_in_one = false;
                continue;
            }
            match self.missing(letter, nth, letters)? {
                // Said by the mark of its line.
                Missing::FromALine | Missing::Not => {}
                Missing::Whole => {
                    texts += usize::from(!is_in_one);
                    is_in_one = true;
                }
            }
        }
        Ok(texts)
    }

    /// What a letter that nobody sees is missing from.
    fn missing(
        &mut self,
        letter: &Letter,
        nth: usize,
        letters: &[Option<Letter>],
    ) -> Read<Missing> {
        let is_same = |way: &Way| way.along.dot(letter.way) > 0.999_85;
        let Some(way) = self.ways.iter().position(is_same) else {
            return Ok(Missing::Whole);
        };
        let way = &mut self.ways[way];
        let stands = Stands::of(letter, way.along);
        let Some(line) = way.beside(letter, &stands, Near::Drawn, &mut self.looks)? else {
            return Ok(Missing::Whole);
        };
        let width = stands.to - stands.from;
        let around: Vec<_> = way.lines[line].around(&stands).collect();
        // A thin letter of a shadow, lost below the letters of its own text.
        let is_its_own = |other: &Letter| {
            let step = letter.step_to(other);
            let is_near = step.x.abs() <= width && step.y.abs() <= letter.size / 2.0;
            other.is_seen() && other.text == letter.text && is_near
        };
        let is_a_letter = kind_of(letters, nth) == Kind::Letter;
        let mut others = around.iter().filter_map(|own| letters[own.2].as_ref());
        if is_a_letter && lies_below_letters(letter, letters) && others.any(is_its_own) {
            return Ok(Missing::Not);
        }
        for (from, to, over) in around {
            let Some(other) = &letters[over] else {
                continue;
            };
            let both = to.min(stands.to) - from.max(stands.from);
            if other.is_seen() && both > width.min(to - from) / 2.0 {
                // It was drawn again where it is seen, or is a dot that is written on, or other
                // letters were drawn in its place.
                let kind = kind_of(letters, nth);
                let is_read = match kind {
                    Kind::Dots => is_there(letter, letters),
                    _ => kind != Kind::Letter,
                };
                let is_read = is_read || other.text == letter.text;
                // A box that was drawn over its tick does not take it away.
                if !is_read && kind_of(letters, over) == Kind::Box {
                    return Err(unreadable());
                }
                if !is_read {
                    return Ok(Missing::Whole);
                }
                if kind == Kind::Dots {
                    // It says that the letters around are written on a line of dots.
                    way.add(line, letter, &stands, nth);
                }
                return Ok(Missing::Not);
            }
        }
        way.add(line, letter, &stands, nth);
        Ok(Missing::FromALine)
    }
}

enum Missing {
    Not,
    FromALine,
    Whole,
}

/// Which lines a letter may be read with that it stands beside, and not between their letters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Near {
    /// Any one.
    Drawn,
    /// The one of the letter before. Where other lines were drawn since, it is the first line of
    /// another cell or column, however near that stands.
    Read,
}

impl Way {
    /// The line that a letter belongs to, if there is one.
    fn line_of(
        &mut self,
        letter: &Letter,
        nth: usize,
        stands: &Stands,
        looks: &mut usize,
    ) -> Read<Option<usize>> {
        let before = self.raised.take();
        let far = self.goes_on(letter, stands);
        if far.is_some_and(|line| stands.from - self.lines[line].end < TAB * letter.breadth) {
            return Ok(far);
        }
        let own = match far {
            Some(line) => Some(line),
            None => self.beside(letter, stands, Near::Read, looks)?,
        };
        // What stands above a line far to the left may be level with a number above another one.
        // What stands in a row of its own, of letters of its size, goes on there, though it may come
        // to stand right below the end of a heading.
        let is_in_a_row = own.is_some_and(|line| {
            let line = &self.lines[line];
            let is_of_raised = far.is_some() && line.is_raised;
            !is_of_raised && letter.size >= SMALLER * line.size
        });
        let raised = match before.filter(|before| before.goes_on(letter, stands)) {
            None if !is_in_a_row => {
                let line = self.raised_beside(letter, nth, stands, looks)?;
                line.map(|line| self.above(line, letter, stands))
            }
            before => before,
        };
        let Some(mut raised) = raised else {
            return Ok(own);
        };
        raised.add(letter, stands, nth);
        let line = raised.line;
        self.raised = Some(raised);
        Ok(Some(line))
    }

    /// The letters before, where they were taken for a number above a line, or below one, and this
    /// letter goes on after them over the letters of that line. So they are no part of it.
    fn goes_on_over_letters(&mut self, letter: &Letter, stands: &Stands) -> Option<Above> {
        let lines = &self.lines;
        self.raised.take_if(|raised| {
            let line = &lines[raised.line];
            let few = RIGHT_BESIDE * line.size;
            raised.goes_on(letter, stands) && line.last_before(stands, few).is_none()
        })
    }

    /// The words that were put above the end of a line just before, where this letter is drawn back
    /// to below or before them. So these are the first line of a text beside a large word, and this
    /// is its second one. One number above another may be a fraction, or two numbers of one letter,
    /// and are not told apart so.
    fn turns_back(
        &mut self,
        line: Option<usize>,
        letter: &Letter,
        stands: &Stands,
    ) -> Option<Above> {
        let few = 0.1 * letter.breadth;
        let lines = &self.lines;
        self.above.take_if(|above| {
            let is_beside = match line {
                Some(line) => line == above.line,
                None => (stands.down - above.down).abs() <= ONE_PART * letter.size.min(above.size),
            };
            is_beside
                && above.letters > 1
                && stands.from < lines[above.line].end - few
                && stands.from > above.after - few
        })
    }

    /// Makes a line of its own of letters above another one.
    fn part(&mut self, above: Above) -> usize {
        let own = &mut self.lines[above.line];
        let places = above.places.iter();
        let letters: BTreeMap<_, _> = places
            .filter_map(|place| own.letters.remove_entry(place))
            .collect();
        let end = std::mem::replace(&mut own.end, above.after);
        self.last = self.start(Line {
            down: above.down,
            size: above.size,
            breadth: above.breadth,
            letters,
            end,
            after: above.line,
            beside: Some(above.line),
            is_raised: false,
        });
        self.last
    }

    /// Notes a letter that is put above or below the end of its line.
    fn note_above(&mut self, line: usize, letter: &Letter, stands: &Stands, nth: usize) {
        let own = &self.lines[line];
        let is_above = letter.size < own.size
            && (stands.down - own.down).abs() > BESIDE * letter.size
            && stands.from > own.end - 0.1 * letter.breadth;
        let before = self.above.take().filter(|before| before.line == line);
        if !is_above {
            return;
        }
        let mut above = before.unwrap_or_else(|| self.above(line, letter, stands));
        above.add(letter, stands, nth);
        self.above = Some(above);
    }

    /// Letters to be put above a line, of which this one is the first.
    fn above(&self, line: usize, letter: &Letter, stands: &Stands) -> Above {
        Above {
            line,
            after: self.lines[line].end,
            places: Vec::new(),
            letters: 0,
            down: stands.down,
            size: letter.size,
            breadth: letter.breadth,
            end: stands.from,
        }
    }

    /// The line of the letter before, when this one goes on in it.
    fn goes_on(&self, letter: &Letter, stands: &Stands) -> Option<usize> {
        let line = self.lines.get(self.last)?;
        let (small, large) = (line.size.min(letter.size), line.size.max(letter.size));
        let off = (stands.down - line.down).abs();
        let gap = stands.from - line.end;
        let is_near = match small >= MUCH_SMALLER * large && gap < TAB * letter.breadth {
            true => off <= GOES_ON * large,
            false => off <= BESIDE * small,
        };
        // Letters are often moved a little nearer.
        let is_level = (stands.down - self.down).abs() <= RAISED * small;
        let nearest = match is_level && small >= SMALLER * large {
            true => UNDER * letter.size,
            false => 0.1 * letter.breadth,
        };
        (is_near && gap > -nearest).then_some(self.last)
    }

    /// The line a letter falls into, or stands so near to that it is read with it.
    fn beside(
        &self,
        letter: &Letter,
        stands: &Stands,
        near: Near,
        looks: &mut usize,
    ) -> Read<Option<usize>> {
        let off = BESIDE * letter.size;
        let range = step_of(stands.down - off)..=step_of(stands.down + off);
        let mut nearest: Option<(f64, usize)> = None;
        for line in self.heights.range(range).flat_map(|(_, lines)| lines) {
            *looks = looks.checked_sub(1).ok_or(refused(Why::TooLarge))?;
            let own = &self.lines[*line];
            if (stands.down - own.down).abs() > BESIDE * letter.size.min(own.size) {
                continue;
            }
            let apart = (own.begin() - stands.to)
                .max(stands.from - own.end)
                .max(0.0);
            let is_near = match near == Near::Drawn || *line == self.last {
                true => apart < TAB * letter.breadth,
                false => apart <= 0.0,
            };
            if is_near && nearest.is_none_or(|(before, _)| apart < before) {
                nearest = Some((apart, *line));
            }
        }
        Ok(nearest.map(|(_, line)| line))
    }

    /// The line that a small number belongs to which stands above or below it, right after one of its
    /// letters and over none. Some programs draw it after all else, as it is moved there. What is
    /// drawn right after a letter and does not go on in its line is something else: the text beside a
    /// large first letter.
    fn raised_beside(
        &self,
        letter: &Letter,
        nth: usize,
        stands: &Stands,
        looks: &mut usize,
    ) -> Read<Option<usize>> {
        let is_of_a_number =
            |sign: char| sign.is_numeric() || matches!(sign, '+' | '-' | '\u{2212}' | '.' | ',');
        match letter.text.starts_with(is_of_a_number) {
            true => self.right_beside(letter, Some(nth), stands, looks),
            false => Ok(None),
        }
    }

    /// The line that a letter stands above or below, right after a larger letter of it. Given which
    /// letter it is, not after the one that was drawn just before.
    fn right_beside(
        &self,
        letter: &Letter,
        nth: Option<usize>,
        stands: &Stands,
        looks: &mut usize,
    ) -> Read<Option<usize>> {
        // The line's letters are larger, but not by more than this. Beside much larger ones there
        // are other texts.
        let off = RAISED_LATER * letter.size / MUCH_SMALLER;
        let range = step_of(stands.down - off)..=step_of(stands.down + off);
        let mut nearest: Option<(f64, usize)> = None;
        for line in self.heights.range(range).flat_map(|(_, lines)| lines) {
            *looks = looks.checked_sub(1).ok_or(refused(Why::TooLarge))?;
            let own = &self.lines[*line];
            let off = (stands.down - own.down).abs();
            let is_smaller =
                letter.size < SMALLER * own.size && letter.size >= MUCH_SMALLER * own.size;
            if !is_smaller || off > RAISED_LATER * own.size {
                continue;
            }
            let few = RIGHT_BESIDE * own.size;
            let Some((end, before)) = own.last_before(stands, few) else {
                continue;
            };
            if stands.from - end > few || nth == Some(before + 1) {
                continue;
            }
            let is_nearer = nearest.is_none_or(|(before, _)| off < before);
            let (room, height) = ((end, stands.from), (own.down, own.size));
            if is_nearer && !self.rules.is_between(room, height, looks)? {
                nearest = Some((off, *line));
            }
        }
        Ok(nearest.map(|(_, line)| line))
    }

    /// The earliest line that is read as one with this one.
    fn joins(&self, line: usize, columns: &Columns, looks: &mut usize) -> Read<Option<usize>> {
        let own = &self.lines[line];
        let off = BESIDE * own.size;
        let range = step_of(own.down - off)..=step_of(own.down + off);
        let mut first = None;
        for other in self.heights.range(range).flat_map(|(_, lines)| lines) {
            *looks = looks.checked_sub(1).ok_or(refused(Why::TooLarge))?;
            let theirs = &self.lines[*other];
            let apart = (theirs.begin() - own.end).max(own.begin() - theirs.end);
            let large = own.breadth.max(theirs.breadth);
            let is_level = (own.down - theirs.down).abs() <= BESIDE * own.size.min(theirs.size);
            let is_one = *other < line
                && is_level
                && own.beside != Some(*other)
                && match own.after == *other {
                    true => apart < TAB * large,
                    false if apart < 0.0 => true,
                    false => {
                        apart < WORD_GAP * large && self.goes_with(line, *other, columns, looks)?
                    }
                };
            if is_one && first.is_none_or(|first| *other < first) {
                first = Some(*other);
            }
        }
        Ok(first)
    }

    /// Whether a line drawn later goes on in one beside it, though others were drawn between them:
    /// some programs draw all the words of one font before those of another. No line is drawn
    /// between the two then, and the right one stands in no column.
    fn goes_with(
        &self,
        line: usize,
        other: usize,
        columns: &Columns,
        looks: &mut usize,
    ) -> Read<bool> {
        let (own, theirs) = (&self.lines[line], &self.lines[other]);
        let (left, right) = match own.begin() < theirs.begin() {
            true => (line, other),
            false => (other, line),
        };
        let gap = (self.lines[left].end, self.lines[right].begin());
        let is_ruled = (self.rules).is_between(gap, (theirs.down, theirs.size), looks)?;
        Ok(!is_ruled && !columns.has(&self.lines, left, right, looks)?)
    }

    fn join(&mut self, line: usize, other: usize) {
        let own = &mut self.lines[line];
        let (letters, end, height) = (std::mem::take(&mut own.letters), own.end, own.down);
        if let Some(lines) = self.heights.get_mut(&step_of(height)) {
            lines.retain(|own| *own != line);
        }
        let other = &mut self.lines[other];
        other.letters.extend(letters);
        other.end = other.end.max(end);
    }

    fn begin(&mut self, letter: &Letter, stands: &Stands) -> usize {
        self.start(Line {
            down: stands.down,
            size: letter.size,
            breadth: letter.breadth,
            letters: BTreeMap::new(),
            end: stands.to,
            after: self.last,
            beside: None,
            is_raised: false,
        })
    }

    fn start(&mut self, line: Line) -> usize {
        let nth = self.lines.len();
        let height = step_of(line.down);
        self.heights.entry(height).or_default().push(nth);
        self.lines.push(line);
        nth
    }

    fn add(&mut self, line: usize, letter: &Letter, stands: &Stands, nth: usize) {
        let own = &mut self.lines[line];
        own.letters
            .insert((step_of(stands.from), nth), (stands.to, nth));
        own.end = own.end.max(stands.to);
        if letter.is_seen() {
            self.last = line;
            self.down = stands.down;
        }
        // A line stands where its largest letters do. Files round sizes, so that those of one size
        // are not quite the same.
        if letter.is_seen() && letter.size > LARGER * own.size {
            own.size = letter.size;
            own.breadth = letter.breadth;
            let before = step_of(std::mem::replace(&mut own.down, stands.down));
            if let Some(lines) = self.heights.get_mut(&before) {
                lines.retain(|other| *other != line);
            }
            self.heights
                .entry(step_of(stands.down))
                .or_default()
                .push(line);
        }
    }
}

impl Above {
    fn add(&mut self, letter: &Letter, stands: &Stands, nth: usize) {
        self.places.push((step_of(stands.from), nth));
        self.letters += usize::from(letter.text.contains(char::is_alphabetic));
        self.end = stands.to;
    }

    /// Whether a letter goes on after these, at their height. So a number is not cut at its point,
    /// or another sign.
    fn goes_on(&self, letter: &Letter, stands: &Stands) -> bool {
        let is_level = (stands.down - self.down).abs() <= RAISED * self.size;
        let is_as_large = letter.size >= SMALLER * self.size && self.size >= SMALLER * letter.size;
        let gap = stands.from - self.end;
        is_level && is_as_large && gap > -0.1 * letter.breadth && gap < TAB * letter.breadth
    }
}

/// Where the lines of a page begin, end and have their middle, each in order.
struct Columns([Vec<(i64, usize)>; 3]);

impl Columns {
    fn of(lines: &[Line]) -> Columns {
        let sorted = |place: fn(&Line) -> f64| {
            let places = lines.iter().map(|line| step_of(place(line)));
            let mut all: Vec<_> = places.zip(0..).collect();
            all.sort_unstable();
            all
        };
        Columns(PLACES.map(sorted))
    }

    /// Whether the right one of two lines stands in a column: it begins where another line does that
    /// is as far to the right, or was drawn later and ends there or has its middle there.
    fn has(&self, lines: &[Line], left: usize, right: usize, looks: &mut usize) -> Read<bool> {
        let own = &lines[right];
        let off = ALIGNED * own.size;
        let middle = (lines[left].begin() + lines[left].end) / 2.0;
        let how_many = if right > left { PLACES.len() } else { 1 };
        for (place, all) in PLACES.iter().zip(&self.0).take(how_many) {
            let at = place(own);
            let first = all.partition_point(|(other, _)| *other < step_of(at - off));
            let last = step_of(at + off);
            for (_, other) in all[first..].iter().take_while(|(other, _)| *other <= last) {
                *looks = looks.checked_sub(1).ok_or(refused(Why::TooLarge))?;
                let is_another = *other != left && *other != right;
                // The lines of a text that fills its column end together too, and begin before.
                if is_another && lines[*other].begin() >= middle {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Where a line begins, ends and has its middle.
const PLACES: [fn(&Line) -> f64; 3] = [
    |line| line.begin(),
    |line| line.end,
    |line| (line.begin() + line.end) / 2.0,
];

/// Some letters of a line that are read as one.
struct Word {
    text: String,
    from: f64,
    to: f64,
    shape: (f64, f64),
    breadth: f64,
    before: Before,
    /// How much of the gap before it is taken by letters that nobody sees.
    taken: f64,
    /// Which letter of the page it is, in the order they are drawn.
    nth: usize,
    /// Which of the texts of the page it is in.
    show: u32,
    on_last: usize,
    kind: Kind,
    stands: Height,
}

/// What may be written over a sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Nothing.
    Letter,
    /// A tick: it is a box for one.
    Box,
    /// Words: it is a part of a line to write on.
    Rule,
    /// The same, but by itself it would be a part of what is said.
    Dots,
}

/// Whether a dot is where it was drawn: it is seen, or letters that are seen are written on it and
/// nothing else lies over it.
fn is_there(dot: &Letter, letters: &[Option<Letter>]) -> bool {
    dot.is_seen() || lies_below_letters(dot, letters)
}

fn lies_below_letters(dot: &Letter, letters: &[Option<Letter>]) -> bool {
    match dot.veil.as_ref().map_or(By::Nothing, |veil| veil.by()) {
        By::Letter(nth) => letters
            .get(nth as usize)
            .and_then(Option::as_ref)
            .is_some_and(|own| own.is_seen() && !own.is_white),
        By::Nothing | By::Other => false,
    }
}

/// Whether this is a dot of a form, and all that lies over it are letters that are seen.
pub fn is_written_on(letters: &[Option<Letter>], nth: usize) -> bool {
    let dot = letters.get(nth).and_then(Option::as_ref);
    dot.is_some_and(|dot| lies_below_letters(dot, letters)) && kind_of(letters, nth) == Kind::Dots
}

/// Letters and numbers that are only a point or a short line in any size: an Arabic and a Persian
/// nought, the line that makes an Arabic word longer, and Greek and Armenian signs beside a letter.
const SMALL_ONES: [char; 6] = [
    '\u{660}', '\u{6F0}', '\u{640}', '\u{374}', '\u{37A}', '\u{559}',
];

/// Whether hardly anybody reads a letter for its size, on a page whose unit is so many points. The
/// size of a font of drawings says nothing. Signs of how a letter is spoken are small in any size.
fn is_tiny(letter: &Letter, unit: f64) -> bool {
    let is_so_by_font = letter.size.min(letter.breadth) * unit < TINY;
    let is_small = |own: char| ('\u{2B0}'..='\u{2FF}').contains(&own) || SMALL_ONES.contains(&own);
    let is_a_letter = |own: char| own.is_alphanumeric() && !is_small(own);
    let is_a_letter = letter.text.chars().any(is_a_letter);
    let [short, long] = letter.sides.map(|side| side * unit);
    let is_thin = long < TINY_SHAPE || short < THIN_SHAPE;
    (is_so_by_font && !letter.is_a_drawing) || (is_a_letter && is_thin)
}

/// The lines and dots of a form stand in a row, one after the other. A point by itself is a part
/// of what is said, and so is one beside others that nobody sees there.
fn kind_of(letters: &[Option<Letter>], nth: usize) -> Kind {
    let letter = |nth: Option<usize>| letters.get(nth?)?.as_ref();
    let Some(own) = letter(Some(nth)) else {
        return Kind::Letter;
    };
    let kind = match &*own.text {
        "☐" | "□" | "❏" | "❐" | "❑" | "❒" | "▢" | "◻" => return Kind::Box,
        "_" => Kind::Rule,
        "." | "…" => Kind::Dots,
        _ => return Kind::Letter,
    };
    let most = if &*own.text == "…" { WIDE_STEP } else { STEP };
    let is_own_there = is_there(own, letters);
    // How far another one is along the line, if it is one of the same row.
    let step_to = |by: isize| {
        let other = letter(nth.checked_add_signed(by))?;
        if is_own_there && !is_there(other, letters) {
            return None;
        }
        let off = other.at - own.at;
        let along = off.dot(own.way) / by as f64;
        let is_level = off.cross(own.way).abs() <= RAISED * own.size;
        let is_near = along > 0.0 && along <= most * own.breadth;
        (other.text == own.text && is_level && is_near).then_some(along)
    };
    let is_a_row = |[one, two]: [isize; 2]| match (step_to(one), step_to(two)) {
        (Some(one), Some(two)) => (one - two).abs() <= UNEVEN * own.breadth,
        _ => false,
    };
    match [[-2, -1], [-1, 1], [1, 2]].into_iter().any(is_a_row) {
        true => kind,
        false => Kind::Letter,
    }
}

/// The sign that goes with the letter below it, for an accent that is drawn on its own.
fn as_a_mark(text: &str) -> Option<char> {
    Some(match text {
        "`" => '\u{300}',
        "´" => '\u{301}',
        "ˆ" => '\u{302}',
        "˜" => '\u{303}',
        "¯" => '\u{304}',
        "˘" => '\u{306}',
        "˙" => '\u{307}',
        "¨" => '\u{308}',
        "˚" => '\u{30A}',
        "˝" => '\u{30B}',
        "ˇ" => '\u{30C}',
        "¸" => '\u{327}',
        "˛" => '\u{328}',
        _ => return None,
    })
}

/// A letter with the accent drawn on it. Some fonts have an `i` without its dot for that.
fn with_mark(letter: &str, mark: char) -> Option<String> {
    let mut letters = letter.chars();
    let base = letters.next()?;
    if !base.is_alphabetic() {
        return None;
    }
    let base = match base {
        'ı' => 'i',
        'ȷ' => 'j',
        base => base,
    };
    Some([base, mark].into_iter().chain(letters).collect())
}

impl Line {
    fn begin(&self) -> f64 {
        self.letters
            .keys()
            .next()
            .map_or(self.end, |at| at.0 as f64 / 1000.0)
    }

    /// The letters around a place: from where to where, and which.
    fn around(&self, stands: &Stands) -> impl Iterator<Item = (f64, f64, usize)> {
        let at = (step_of(stands.from), usize::MAX);
        let before = self.letters.range(..at).rev().take(4);
        let after = self.letters.range(at..).take(4);
        before
            .chain(after)
            .map(|((from, _), (to, nth))| (*from as f64 / 1000.0, *to, *nth))
    }

    /// Where the letter ends that stands before this place, and which it is, if the place is over no
    /// letter by more than this.
    fn last_before(&self, stands: &Stands, few: f64) -> Option<(f64, usize)> {
        let mut last: Option<(f64, usize)> = None;
        for (from, to, nth) in self.around(stands) {
            if from >= stands.from {
                if from < stands.to - few {
                    return None;
                }
            } else if to > stands.from + few {
                return None;
            } else if last.is_none_or(|(end, _)| to > end) {
                last = Some((to, nth));
            }
        }
        last
    }

    /// Whether a letter stands higher or lower than the line does.
    fn height_of(&self, letter: &Letter, stands: &Stands) -> Height {
        let least = match letter.size < SMALLER * self.size {
            true => RAISED,
            false => LARGE_RAISED,
        };
        match (self.down - stands.down) / self.size {
            up if up >= least => Height::Raised,
            up if up <= -least => Height::Lowered,
            _ => Height::Level,
        }
    }

    /// What stands before each letter.
    fn gaps(&self, words: &[Word], rules: &Across, looks: &mut usize) -> Read<Vec<Gap>> {
        let rooms = Room::before_each(words);
        let usual = Usual::of(words, &rooms);
        let nearest = nearest_digits(words, &rooms, &usual);
        let mut is_ruled = |nth: usize| {
            let (end, end_of_shapes) = rooms[nth].ends;
            let word = &words[nth];
            let room = (end.min(end_of_shapes), word.from.max(word.shape.0));
            rules.is_between(room, (self.down, self.size), looks)
        };
        let mut gaps = Vec::with_capacity(words.len());
        for (nth, word) in words.iter().enumerate() {
            let Some(before) = nth.checked_sub(1).map(|before| &words[before]) else {
                gaps.push("");
                continue;
            };
            let is_apart = is_another_number(before, word, rooms[nth].gap, nearest[nth])
                || may_be_of_two_cells(before, word, rooms[nth].gap)
                    && is_ruled(nth)?
                    && is_wider_than_beside(words, &rooms, nth, &mut is_ruled)?;
            gaps.push(match gap_before(word, before, rooms[nth].ends) {
                _ if is_apart => "\t",
                "" if is_beside_a_number(words, &rooms, &nearest, &usual, nth) => " ",
                own => own,
            });
        }
        Ok(gaps)
    }

    /// The text of a line, and what is hard to see about it.
    fn read(
        &self,
        letters: &[Option<Letter>],
        way: &Way,
        unit: f64,
        looks_left: &mut usize,
    ) -> Read<(String, Looks)> {
        let mut words: Vec<Word> = Vec::new();
        let mut dots = Vec::new();
        let mut looks = Looks::default();
        let mut taken = 0.0;
        // How far to the right letters that nobody sees go.
        let mut covered = f64::NEG_INFINITY;
        for (_, nth) in self.letters.values() {
            let Some(letter) = &letters[*nth] else {
                continue;
            };
            let stands = Stands::of(letter, way.along);
            let is_written_on = !letter.is_seen() && is_there(letter, letters);
            if is_written_on && kind_of(letters, *nth) == Kind::Dots {
                dots.push(WrittenOn {
                    at: (stands.shape.0 + stands.shape.1) / 2.0,
                    breadth: letter.breadth,
                    is_seen: false,
                });
                continue;
            }
            if !letter.is_seen() {
                looks.partly = true;
                let seen = words.last().map_or(f64::NEG_INFINITY, |word| word.to);
                taken += (stands.to - covered.max(seen).max(stands.from)).max(0.0);
                covered = covered.max(stands.to);
                continue;
            }
            // Only what is between the letters that are seen.
            taken = (taken - (covered - stands.from).max(0.0)).max(0.0);
            looks.white |= letter.is_white;
            let kind = kind_of(letters, *nth);
            looks.partly |= letter.is_cut && kind == Kind::Letter;
            looks.tiny |= is_tiny(letter, unit);
            if is_a_mark_on_another(letter)
                && let Some(word) = words.last_mut()
            {
                // Some fonts have an `i` without its dot for that.
                if let Some(rest) = word.text.strip_suffix('ı') {
                    word.text = format!("{rest}i");
                }
                word.text.push_str(&letter.text);
                continue;
            }
            let word = Word {
                text: letter.text.to_string(),
                from: stands.from,
                to: stands.to,
                shape: stands.shape,
                breadth: letter.breadth,
                before: letter.before,
                taken,
                nth: *nth,
                show: letter.show,
                on_last: letter.on_last,
                kind,
                stands: self.height_of(letter, &stands),
            };
            if add(&mut words, word, letters, &mut dots)? {
                taken = 0.0;
            }
        }
        leave_dots_between(&mut words, &mut dots)?;
        // A person may see them there.
        looks.partly |= dots.iter().any(|dot| dot.is_seen);
        let is_unsure = |dot: &WrittenOn| is_in_a_number(dot, &words);
        if dots.iter().any(is_unsure) || !are_of_a_row(&dots, &words) {
            return Err(unreadable());
        }
        let gaps = self.gaps(&words, &way.rules, looks_left)?;
        Ok((in_reading_order(joined(&words, &gaps))?, looks))
    }
}

/// Whether two letters stand on one another, so that nobody can say which they are: their shapes do,
/// and also the room they take or nearly all of both shapes. A letter that leans over the next one
/// does neither, and how much room a letter takes the file may say wrongly.
fn is_on(one: &Word, other: &Word) -> bool {
    let both = |one: (f64, f64), other: (f64, f64)| one.1.min(other.1) - one.0.max(other.0);
    let (shapes, rooms) = (
        both(one.shape, other.shape),
        both((one.from, one.to), (other.from, other.to)),
    );
    let wide = |of: (f64, f64)| of.1 - of.0;
    let (own, its) = (wide(one.shape), wide(other.shape));
    let narrow_room = (one.to - one.from).min(other.to - other.from);
    let is_in_its_room = narrow_room > 0.0 && rooms > narrow_room / 2.0;
    match (one.kind, other.kind) {
        // Words between the lines of a form are on them too.
        (Kind::Box | Kind::Rule, _) | (_, Kind::Box | Kind::Rule) => return is_in_its_room,
        _ if one.nth.abs_diff(other.nth) == 1 && are_beside(one, other) => return false,
        // A dot is a part of what is said, but where a letter stands on it.
        (Kind::Dots, _) => return shapes > own / 2.0,
        (Kind::Letter, Kind::Dots) => return shapes > its / 2.0,
        (Kind::Letter, Kind::Letter) => {}
    }
    shapes > own.min(its) / 2.0 && (is_in_its_room || shapes > NEARLY_ALL * own.max(its))
}

/// Whether two signs of about one size stand one above the other, as in a fraction without its line.
/// In a row they would be a number that nobody wrote.
fn is_above_another(one: &Word, other: &Word) -> bool {
    let both = one.to.min(other.to) - one.from.max(other.from);
    let narrow = (one.to - one.from).min(other.to - other.from);
    let (small, large) = (
        one.breadth.min(other.breadth),
        one.breadth.max(other.breadth),
    );
    let are_letters = one.kind == Kind::Letter && other.kind == Kind::Letter;
    are_letters
        && one.stands != other.stands
        && small >= SMALLER * large
        && narrow > 0.0
        && both > ONE_ABOVE * narrow
}

/// Whether two letters drawn one right after the other stand beside each other, though the shape of
/// one goes over or under the other's: a point under the arm of a `V`, a quote over the foot of an
/// `A`, an `f` whose tail reaches back.
fn are_beside(one: &Word, other: &Word) -> bool {
    let later = if one.nth > other.nth { one } else { other };
    if later.on_last >= HIDDEN_ON {
        return false;
    }
    let (left, right) = match one.from <= other.from {
        true => (one, other),
        false => (other, one),
    };
    let middle = |word: &Word| (word.shape.0 + word.shape.1) / 2.0;
    let wide = |word: &Word| word.shape.1 - word.shape.0;
    let step = right.from - left.from;
    let ends_after = right.to > left.to || right.shape.1 > left.shape.1;
    // The middle of one of them is clear of the other.
    let is_past = right.from.max(right.shape.0) > middle(left) && ends_after;
    let is_before = left.shape.1 < middle(right) && step > wide(left) / 2.0;
    // One begins where the other ends, and the file is not wrong about that.
    let is_next =
        right.from > left.to - left.breadth / 100.0 && step > wide(left).min(wide(right)) / 2.0;
    // A sign made of two has the small one in its middle.
    let is_a_point = matches!(&*right.text, "." | "," | "\u{2026}")
        && middle(right) - middle(left) > OFF_MIDDLE * left.breadth;
    is_past || is_before || is_next || is_a_point
}

/// Whether a letter that stands beside one like it, nearer than its room is wide, is that one drawn
/// again. Where the letters around say so, `super::copies` took it away before. Where nothing does,
/// nobody knows whether there are two.
fn is_a_copy(before: &Word, own: &Word, letters: &[Option<Letter>]) -> Read<bool> {
    let letter = |nth: usize| letters.get(nth)?.as_ref();
    let (Some(one), Some(two)) = (letter(before.nth), letter(own.nth)) else {
        return Ok(false);
    };
    let step = one.step_to(two);
    let (size, breadth) = (one.size.min(two.size), one.breadth.min(two.breadth));
    let room = (before.to - before.from).min(own.to - own.from);
    let is_near = step.x.abs() < room + SAME_STEP * breadth && one.size.max(two.size) <= 1.2 * size;
    // In one text each letter stands where its font puts it.
    if before.text != own.text || before.kind != own.kind || one.show == two.show || !is_near {
        return Ok(false);
    }
    // Two lines to write on are as good as one.
    if own.kind != Kind::Letter {
        return Ok(step.x.abs() < room / 2.0);
    }
    if one.is_surely_doubled(two) {
        return Ok(true);
    }
    // Letters that are drawn one after the other may stand a little nearer than their room is wide.
    let is_level = step.y.abs() <= SAME_STEP * size;
    let is_clear = step.x >= before.shape.1 - before.shape.0 + SAME_STEP * breadth
        || step.x >= HARDLY_NARROWED * room;
    // A point may stand between two digits, below the first of them.
    let is_after = (before.nth + 1..=before.nth + 2).contains(&own.nth);
    let is_set_nearer = is_after && step.x >= NARROWED * room && is_clear;
    let is_next = is_level && (step.x >= room - SAME_STEP * breadth || is_set_nearer);
    let is_on_itself =
        is_on(before, own) && step.x.abs() <= AGAIN * breadth && step.y.abs() <= AGAIN * size && {
            // Two lines one above the other are another sign.
            let across = one.place.ends(Vec2::new(-one.way.y, one.way.x));
            step.y.abs() <= (across.1 - across.0) / 2.0
        };
    match is_next {
        true => Ok(false),
        false if is_on_itself => Ok(true),
        false => Err(unreadable()),
    }
}

/// Adds a letter after the ones before it. `false` when it is one of them, drawn again, or a dot of
/// a form that is written on.
fn add(
    words: &mut Vec<Word>,
    mut own: Word,
    letters: &[Option<Letter>],
    dots: &mut Vec<WrittenOn>,
) -> Read<bool> {
    let mut nth = words.len();
    // The widest letter in question is not far back.
    let first = nth.saturating_sub(8);
    while nth > first {
        nth -= 1;
        let before = &mut words[nth];
        if is_a_copy(before, &own, letters)? {
            return Ok(false);
        }
        if !is_on(before, &own) {
            if is_above_another(before, &own) {
                return Err(unreadable());
            }
            continue;
        }
        if before.text == own.text {
            // Drawn again, to make it bold or for its shadow; or two letters on one another.
            let apart = (own.shape.0 - before.shape.0).abs();
            if apart > AGAIN * own.breadth.max(before.breadth) {
                return Err(unreadable());
            }
            // A point that is typed on a dot of a form is a part of what is said.
            if own.kind == Kind::Letter {
                before.kind = Kind::Letter;
            }
            return Ok(false);
        }
        if let Some(both) = as_a_mark(&own.text).and_then(|mark| with_mark(&before.text, mark)) {
            before.text = both;
            return Ok(false);
        }
        let over = as_a_mark(&before.text).and_then(|mark| with_mark(&own.text, mark));
        match over {
            Some(both) => own.text = both,
            None if own.kind != Kind::Letter => {
                dots.extend(own.as_a_dot());
                return Ok(false);
            }
            None if before.kind != Kind::Letter => dots.extend(before.as_a_dot()),
            None => return Err(unreadable()),
        }
        own.from = own.from.min(before.from);
        own.shape.0 = own.shape.0.min(before.shape.0);
        own.taken = before.taken;
        own.before = before.before;
        words.remove(nth);
    }
    words.push(own);
    Ok(true)
}

impl Word {
    /// The middle of its shape.
    fn middle(&self) -> f64 {
        (self.shape.0 + self.shape.1) / 2.0
    }

    fn as_a_dot(&self) -> Option<WrittenOn> {
        (self.kind == Kind::Dots).then_some(WrittenOn {
            at: self.middle(),
            breadth: self.breadth,
            is_seen: true,
        })
    }
}

/// A dot of a form that a letter was written on.
struct WrittenOn {
    /// Its middle.
    at: f64,
    /// How wide an `m` is.
    breadth: f64,
    /// Whether it is still to be seen there.
    is_seen: bool,
}

/// For each word whether it is written over a line of dots: it, or one that stands beside it
/// without a blank, stands on such a dot.
fn written_over(words: &[Word], dots: &[WrittenOn]) -> Vec<bool> {
    let mut all: Vec<f64> = dots.iter().map(|dot| dot.at).collect();
    all.sort_by(f64::total_cmp);
    let is_over = |word: &Word| {
        let next = all.partition_point(|at| *at < word.shape.0);
        word.kind == Kind::Letter && all.get(next).is_some_and(|at| *at <= word.shape.1)
    };
    let is_together =
        |one: &Word, next: &Word| next.from - one.to < BLANK * one.breadth.min(next.breadth);
    words
        .chunk_by(is_together)
        .flat_map(|near| vec![near.iter().any(is_over); near.len()])
        .collect()
}

/// Whether each dot that was taken away though a person sees it goes on a row of dots of which some
/// stand by themselves. By others nobody can say whether it is a part of a word.
fn are_of_a_row(dots: &[WrittenOn], words: &[Word]) -> bool {
    let left: Vec<WrittenOn> = words.iter().filter_map(Word::as_a_dot).collect();
    let mut all: Vec<(&WrittenOn, bool)> = dots.iter().map(|dot| (dot, false)).collect();
    all.extend(left.iter().map(|dot| (dot, true)));
    all.sort_by(|(one, _), (other, _)| one.at.total_cmp(&other.at));
    all.dedup_by(|(next, _), (one, _)| next.at - one.at <= AGAIN * one.breadth);
    let mut is_told = vec![false; all.len()];
    for from in 0..(all.len() + 1).saturating_sub(ROW) {
        let row = from..from + ROW;
        let breadth = all[from].0.breadth;
        let step = all[from + 1].0.at - all[from].0.at;
        // One is missing where a point is typed on it, and one more where a letter beside that is.
        let goes_on = |one: usize, next: usize, most: i32| {
            let apart = all[next].0.at - all[one].0.at;
            (1..=most).any(|by| (apart - f64::from(by) * step).abs() <= UNEVEN * breadth)
        };
        let is_a_row = all[row.clone()].iter().all(|(_, is_left)| *is_left)
            && row.clone().skip(1).all(|nth| goes_on(nth - 1, nth, 1))
            && step <= WIDE_STEP * breadth;
        if !is_a_row || is_told[from] && is_told[row.end - 1] {
            continue;
        }
        is_told[row.clone()].fill(true);
        let before = (0..from).rev();
        for nth in before.take_while(|nth| goes_on(*nth, nth + 1, MISSING)) {
            is_told[nth] = true;
        }
        for nth in (row.end..all.len()).take_while(|nth| goes_on(nth - 1, *nth, MISSING)) {
            is_told[nth] = true;
        }
    }
    all.iter()
        .zip(is_told)
        .all(|((dot, is_left), is_told)| is_told || *is_left || !dot.is_seen)
}

/// Takes away each dot of a form that is left between two letters of a word written over it: there
/// is no room for one between them. Where none of them stands on such a dot, nothing is written
/// over. Beside a digit nobody can say whether it is the point of an amount.
fn leave_dots_between(words: &mut Vec<Word>, dots: &mut Vec<WrittenOn>) -> Read<()> {
    let is_written_over = written_over(words, dots);
    let is_between = |nth: usize| {
        let (Some(before), Some(after)) = (words.get(nth.wrapping_sub(1)), words.get(nth + 1))
        else {
            return false;
        };
        let small = before.breadth.min(after.breadth);
        words[nth].kind == Kind::Dots
            && before.kind == Kind::Letter
            && after.kind == Kind::Letter
            && is_written_over[nth]
            && after.from - before.to < BLANK * small
    };
    let between: Vec<bool> = (0..words.len()).map(is_between).collect();
    let is_beside_digit = |nth: usize| {
        let (before, after) = (nth.checked_sub(1), nth.checked_add(1));
        between[nth] && (is_digit(words, before) || is_digit(words, after))
    };
    if (0..words.len()).any(is_beside_digit) {
        return Err(unreadable());
    }
    let mut nth = 0;
    words.retain(|word| {
        nth += 1;
        if between[nth - 1] {
            dots.extend(word.as_a_dot());
        }
        !between[nth - 1]
    });
    Ok(())
}

fn is_digit(words: &[Word], nth: Option<usize>) -> bool {
    nth.and_then(|nth| words.get(nth))
        .is_some_and(|word| word.text.chars().any(char::is_numeric))
}

/// Whether a dot that is written on stands between two digits, or on one beside another. Then
/// nobody can say whether it is the point of an amount.
fn is_in_a_number(dot: &WrittenOn, words: &[Word]) -> bool {
    let after = words.partition_point(|word| word.middle() <= dot.at);
    dot.is_seen && is_digit(words, after.checked_sub(1)) && is_digit(words, Some(after))
}

/// Whether a blank that is drawn before a letter is seen there, though the file says that the letter
/// before it is wider than its shape and leaves no room for one.
fn is_apart(word: &Word, end_of_shapes: f64, small: f64) -> bool {
    let is_drawn = !matches!(word.before, Before::Letter);
    is_drawn && word.shape.0 - end_of_shapes >= SEEN_BLANK * small
}

/// Whether a blank is drawn between a point, a comma or a colon and a large letter, as after `App.` in
/// `App. V.`. Such a letter leans away from the point, so a font may leave the blank hardly any
/// room, and it is seen all the same.
fn is_after_a_stop(word: &Word, before: Option<&Word>, gap: f64) -> bool {
    let ends = before.is_some_and(|before| before.text.ends_with(['.', ',', ':', ';']));
    let begins = word.text.starts_with(char::is_uppercase);
    !matches!(word.before, Before::Letter) && ends && begins && gap >= 0.0
}

/// Whether the file only moved a letter so far that its shape stands clear of the one before: a
/// bracket or a quote beside a letter that leans, or a `j`, whose foot reaches back. The words of a
/// leaning font may stand as near, so between two letters it is a blank.
fn is_kept_off(
    word: &Word,
    before: Option<&Word>,
    gap: f64,
    end_of_shapes: f64,
    small: f64,
) -> bool {
    let is_a_sign = |letter: Option<char>| letter.is_some_and(|own| !own.is_alphanumeric());
    let is_moved = is_a_sign(word.text.chars().next())
        || is_a_sign(before.and_then(|before| before.text.chars().last()));
    matches!(word.before, Before::Letter)
        && is_moved
        && gap < SMALL_GAP * small
        && word.shape.0 - end_of_shapes < TOUCHING * small
}

/// What stands between two letters of a line: nothing, a blank or a tab.
type Gap = &'static str;

/// Where there is room for a blank or a tab. Where letters stand that nobody
/// sees there is a gap to a person, and it is no wider than it would be with them.
fn gap_before(word: &Word, before: &Word, (end, end_of_shapes): (f64, f64)) -> Gap {
    let gap = word.from - end;
    let (small, large) = (
        word.breadth.min(before.breadth),
        word.breadth.max(before.breadth),
    );
    let (blank, tab) = match word.before {
        Before::Letter => (BLANK, TAB),
        Before::Blank => (DRAWN_BLANK, TAB),
        Before::OneBlank => (DRAWN_BLANK, WIDE_BLANK),
        Before::Gap => (f64::NEG_INFINITY, TAB),
    };
    if gap - word.taken > tab * large {
        "\t"
    } else if is_kept_off(word, Some(before), gap, end_of_shapes, small) {
        ""
    } else if gap >= blank * small
        || is_apart(word, end_of_shapes, small)
        || is_after_a_stop(word, Some(before), gap)
    {
        " "
    } else {
        ""
    }
}

/// Whether an upright line between two letters may be the one between two cells. It is none below a
/// word that is written at once, or that goes on in another text right where the first one ends. A
/// frame around a word of a sentence looks the same as a cell, for some programs end each cell with
/// a drawn blank.
fn may_be_of_two_cells(before: &Word, word: &Word, gap: f64) -> bool {
    let small = word.breadth.min(before.breadth);
    match word.show == before.show {
        true => word.before == Before::Letter && gap >= BLANK * small,
        false => gap > RIGHT_AFTER * small,
    }
}

/// Whether a number may go on from one letter to the other.
fn are_digits(before: &Word, word: &Word) -> bool {
    let is_digit = |letter: Option<char>| letter.is_some_and(char::is_numeric);
    is_digit(before.text.chars().last()) && is_digit(word.text.chars().next())
}

/// Whether two digits are of the numbers of two cells, which with a blank or without would be read
/// as one: they are in two texts and further apart than the digits around them, wherever those are
/// drawn. A blank within a number is drawn, or left by the one text that the number is in, and a
/// raised digit belongs to the number that it stands on.
fn is_another_number(before: &Word, word: &Word, gap: f64, nearest: f64) -> bool {
    let is_told = word.before == Before::Letter && word.show != before.show;
    let small = word.breadth.min(before.breadth);
    is_told
        && are_digits(before, word)
        && word.stands == before.stands
        && gap > nearest + OWN_NUMBER * small
}

/// Whether a letter and a digit are of two cells that are so near to one another that there is no room
/// for a blank, as `Bolts` and `7`: they are in two texts and further apart than all the letters
/// beside them that are surely of one cell, or than one of the others where none is.
fn is_beside_a_number(
    words: &[Word],
    rooms: &[Room],
    nearest: &[f64],
    usual: &Usual,
    nth: usize,
) -> bool {
    let (before, word) = (&words[nth - 1], &words[nth]);
    let (last, first) = (before.text.chars().last(), word.text.chars().next());
    let is_one = |one: Option<char>, other: Option<char>| {
        one.is_some_and(char::is_numeric) && other.is_some_and(char::is_alphabetic)
    };
    let is_told = word.before == Before::Letter && word.show != before.show;
    if !is_told || word.stands != before.stands || !(is_one(last, first) || is_one(first, last)) {
        return false;
    }
    let small = word.breadth.min(before.breadth);
    // The next gap may be one between two cells as well.
    let is_in_a_cell = |own: &usize| {
        let (before, word) = (&words[*own - 1], &words[*own]);
        !is_one(before.text.chars().last(), word.text.chars().next())
            && !is_one(word.text.chars().next(), before.text.chars().last())
            && rooms[*own].gap < BLANK * small
            && !is_another_number(before, word, rooms[*own].gap, nearest[*own])
    };
    let (own, others): (Vec<_>, Vec<_>) = gaps_beside(words, nth).partition(is_in_a_cell);
    let is_wider = |own: usize| {
        let gap = gap_as_set(&words[own - 1], &words[own], &rooms[own]);
        rooms[nth].gap > usual.or_nearer(gap, small) + OWN_NUMBER * small
    };
    match own.is_empty() {
        true => others.into_iter().any(is_wider),
        false => own.into_iter().all(is_wider),
    }
}

/// The gaps before and after this one that have nothing drawn in them.
fn gaps_beside(words: &[Word], nth: usize) -> impl Iterator<Item = usize> {
    let is_a_gap = |own: &usize| {
        let word = words.get(*own).filter(|_| *own > 0);
        word.is_some_and(|word| word.before == Before::Letter)
    };
    [nth - 1, nth + 1].into_iter().filter(is_a_gap)
}

/// How far apart the digits are that stand nearest to one another, for each letter in a row of digits
/// with their points and commas. A number may be set wide, and then all its digits are.
fn nearest_digits(words: &[Word], rooms: &[Room], usual: &Usual) -> Vec<f64> {
    let is_of_a_number = |word: &Word| {
        let is_one = |sign: char| sign.is_numeric() || matches!(sign, '.' | ',');
        word.text.chars().all(is_one)
    };
    let mut all = Vec::with_capacity(words.len());
    while let Some(first) = words.get(all.len()) {
        let from = all.len();
        let goes_on = |nth: &usize| {
            let word = &words[*nth];
            word.before == Before::Letter
                && word.stands == first.stands
                && is_of_a_number(word)
                && rooms[*nth].gap < TAB * word.breadth
        };
        let many = match is_of_a_number(first) {
            true => (from + 1..words.len()).take_while(goes_on).count(),
            false => 0,
        };
        // Points are often moved nearer to a digit, so these say it only where no others do.
        let (mut digits, mut signs) = ((f64::INFINITY, 0), f64::INFINITY);
        for nth in from + 1..=from + many {
            let (before, word) = (&words[nth - 1], &words[nth]);
            let gap = gap_as_set(before, word, &rooms[nth]);
            match are_digits(before, word) {
                true => digits = (gap.min(digits.0), digits.1 + 1),
                false => signs = gap.min(signs),
            }
        }
        let mut nearest = if digits.1 > 1 {
            digits.0
        } else {
            digits.0.min(signs)
        };
        // Some fonts set a `7` and a `4` nearer than others. So they do not say how wide a number is
        // set that stands among other words.
        if 2 * many <= usual.of {
            nearest = usual.or_nearer(nearest, first.breadth);
        }
        all.resize(from + 1 + many, nearest);
    }
    all
}

/// How far apart most of a line's letters stand.
struct Usual {
    gap: f64,
    /// Of how many gaps, or none if they are too few to say it.
    of: usize,
}

impl Usual {
    const LEAST: usize = 4;

    fn of(words: &[Word], rooms: &[Room]) -> Usual {
        let own = words.iter().zip(rooms).skip(1);
        let own = own.filter(|(word, _)| word.before == Before::Letter);
        let mut gaps: Vec<f64> = own.map(|(_, room)| room.gap.max(0.0)).collect();
        gaps.sort_unstable_by(f64::total_cmp);
        match gaps.len() < Usual::LEAST {
            true => Usual { gap: 0.0, of: 0 },
            false => Usual {
                gap: gaps[(gaps.len() - 1) / 2],
                of: gaps.len(),
            },
        }
    }

    /// How far apart two signs would stand that are set nearer than others, if they are. No font
    /// sets them nearer by more than a little: where the others stand much further apart, they are
    /// in cells of their own, as ticks are.
    fn or_nearer(&self, gap: f64, breadth: f64) -> f64 {
        gap.max(self.gap.min(gap + MOST_NEARER * breadth))
    }
}

/// How far apart two letters stand, but for what a font sets two `1`s nearer.
fn gap_as_set(before: &Word, word: &Word, room: &Room) -> f64 {
    let nearer = match before.text.ends_with('1') && word.text.starts_with('1') {
        true => SET_NEARER * word.breadth,
        false => 0.0,
    };
    (room.gap + nearer).max(0.0)
}

/// Whether two letters are further apart than the ones beside them, but for those that a line stands
/// between as well. Below letters that are set wide there may be lines that have nothing to do with
/// them, as those of a chart.
fn is_wider_than_beside(
    words: &[Word],
    rooms: &[Room],
    nth: usize,
    is_ruled: &mut impl FnMut(usize) -> Read<bool>,
) -> Read<bool> {
    let small = words[nth].breadth.min(words[nth - 1].breadth);
    for beside in gaps_beside(words, nth) {
        let is_as_wide = rooms[nth].gap <= rooms[beside].gap + RIGHT_AFTER * small;
        if is_as_wide && !is_ruled(beside)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The room before a letter of a line.
struct Room {
    /// Where the letters before it end, and where their shapes do.
    ends: (f64, f64),
    gap: f64,
}

impl Room {
    fn before_each(words: &[Word]) -> Vec<Room> {
        let mut ends = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        let room = |word: &Word| {
            let gap = word.from - ends.0;
            let own = Room { ends, gap };
            ends = (ends.0.max(word.to), ends.1.max(word.shape.1));
            own
        };
        words.iter().map(room).collect()
    }
}

/// Letters with what stands before each of them.
fn joined(words: &[Word], gaps: &[Gap]) -> String {
    let mut letters = Vec::new();
    for (word, gap) in words.iter().zip(gaps) {
        letters.extend(gap.chars().map(|letter| (letter, Height::Level)));
        letters.extend(word.text.chars().map(|letter| (letter, word.stands)));
    }
    write_numbers(&mut letters);
    letters.into_iter().map(|(letter, _)| letter).collect()
}

/// A line whose letters stand from left to right, in the order they are read in.
fn in_reading_order(text: String) -> Read<String> {
    if !text.chars().any(goes_left) {
        return Ok(text);
    }
    // With words of both ways, nothing says which are read first.
    if text.chars().any(goes_right) {
        return Err(unreadable());
    }
    let read = from_the_right(&text);
    if from_the_right(&read) != text {
        return Err(unreadable());
    }
    // A bracket is seen as the other one there.
    let turned = |letter| match letter {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        letter => letter,
    };
    Ok(read.chars().map(turned).collect())
}

#[cfg(test)]
mod tests {
    use super::super::letters::seen_letter;
    use super::*;

    /// Letters half as wide as they are high, one after the other.
    fn drawn(text: &str, x: f64, y: f64) -> Vec<Option<Letter>> {
        let at = |nth: usize| (x + 5.0 * nth as f64, y);
        let letters = text
            .chars()
            .enumerate()
            .filter(|(_, letter)| *letter != ' ');
        let letter = |(nth, own): (usize, char)| {
            seen_letter(&own.to_string(), at(nth), (1.0, 0.0), 5.0, 10.0)
        };
        letters.map(|own| Some(letter(own))).collect()
    }

    fn read(texts: &[(&str, f64, f64)]) -> Vec<String> {
        let letters: Vec<_> = texts
            .iter()
            .flat_map(|(text, x, y)| drawn(text, *x, *y))
            .collect();
        let written = written(&letters, &Rules::default(), 1.0).expect("read");
        written.parts.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn some_letters_are_only_a_point_in_any_size() {
        let of = |text: &str| {
            let mut own = seen_letter(text, (0.0, 0.0), (1.0, 0.0), 2.0, 10.0);
            own.sides = [1.2, 1.3];
            is_tiny(&own, 1.0)
        };
        for own in ["a", "0", "٥", "ي", "0a"] {
            assert!(of(own), "{own}");
        }
        for own in ["٠", "۰", "ـ", "ʹ", "ͺ", "ʰ", ".", "٠."] {
            assert!(!of(own), "{own}");
        }
    }

    #[test]
    fn a_letter_is_tiny_by_what_its_page_is_measured_in() {
        let of = |sides: [f64; 2], unit: f64| {
            let mut own = seen_letter("a", (0.0, 0.0), (1.0, 0.0), 2.0, 20.0);
            own.sides = sides;
            is_tiny(&own, unit)
        };
        for (sides, is_so) in [
            ([1.0, 1.4], true),
            ([1.0, 1.5], false),
            ([0.09, 9.0], true),
            ([0.1, 9.0], false),
        ] {
            assert_eq!(of(sides, 1.0), is_so, "{sides:?}");
            assert_eq!(of(sides.map(|side| side * 4.0), 0.25), is_so, "{sides:?}");
        }
        assert!(is_tiny(
            &seen_letter("a", (0.0, 0.0), (1.0, 0.0), 5.0, 10.0),
            0.39
        ));
    }

    #[test]
    fn lines_are_one_part_as_long_as_they_stand_close() {
        assert_eq!(
            read(&[("one", 0.0, 100.0), ("two", 0.0, 82.5)]),
            ["one\ntwo"]
        );
        assert_eq!(
            read(&[("one", 0.0, 100.0), ("two", 0.0, 82.4)]),
            ["one", "two"]
        );
        assert_eq!(
            read(&[("one", 0.0, 82.5), ("two", 0.0, 100.0)]),
            ["one", "two"]
        );
    }

    #[test]
    fn a_gap_is_a_blank_or_a_tab() {
        for (x, text) in [
            (16.4, "onetwo"),
            (16.5, "one two"),
            (23.9, "one two"),
            (24.1, "one\ttwo"),
        ] {
            assert_eq!(
                read(&[("one", 0.0, 100.0), ("two", x, 100.0)]),
                [text],
                "{x}"
            );
        }
    }

    #[test]
    fn a_column_drawn_after_another_is_a_part_of_its_own() {
        let columns = [
            ("a1", 0.0, 100.0),
            ("a2", 0.0, 88.0),
            ("b1", 80.0, 100.0),
            ("b2", 80.0, 88.0),
        ];
        assert_eq!(read(&columns), ["a1\na2", "b1\nb2"]);
    }

    #[test]
    fn letters_drawn_backwards_stand_where_they_stand() {
        let mut letters = drawn("backwards", 0.0, 100.0);
        letters.reverse();
        let written = written(&letters, &Rules::default(), 1.0).expect("read");
        assert_eq!(written.parts[0].0, "backwards");
    }

    #[test]
    fn letters_on_one_another_are_one_or_none() {
        let on = |one: &str, two: &str| {
            let letters: Vec<_> = [drawn(one, 0.0, 100.0), drawn(two, 0.5, 100.0)]
                .into_iter()
                .flatten()
                .collect();
            written(&letters, &Rules::default(), 1.0).map(|written| written.parts[0].0.clone())
        };
        assert_eq!(on("same", "same").as_deref(), Ok("same"));
        assert_eq!(on("ı", "´").as_deref(), Ok("i\u{301}"));
        assert_eq!(on("¨", "u").as_deref(), Ok("u\u{308}"));
        assert_eq!(on("____", " x").as_deref(), Ok("_x__"));
        for tick_box in ["☐", "□", "❏", "❐", "❑", "❒", "▢", "◻"] {
            assert_eq!(on(tick_box, "x").as_deref(), Ok("x"), "{tick_box}");
            assert_eq!(on("x", tick_box).as_deref(), Ok("x"), "{tick_box}");
        }
        assert_eq!(on("yes", "not"), Err(unreadable()));
    }

    /// Dots each at its place, and an `x` drawn after or before them.
    fn with_dots(sign: &str, dots: &[(f64, f64)], x: f64) -> Read<String> {
        let one = |text: &str, at: (f64, f64)| Some(seen_letter(text, at, (1.0, 0.0), 5.0, 10.0));
        let mut letters: Vec<_> = dots.iter().map(|at| one(sign, *at)).collect();
        letters.push(one("x", (x, 100.0)));
        let after =
            written(&letters, &Rules::default(), 1.0).map(|written| written.parts[0].0.clone());
        let last = letters.pop().expect("one");
        letters.insert(0, last);
        let before =
            written(&letters, &Rules::default(), 1.0).map(|written| written.parts[0].0.clone());
        assert_eq!(before, after);
        after
    }

    #[test]
    fn dots_are_a_line_to_write_on_when_they_stand_in_a_row() {
        let level = |steps: &[f64]| steps.iter().map(|x| (*x, 100.0)).collect::<Vec<_>>();
        let row = level(&[0.0, 5.0, 10.0, 15.0]);
        for (x, text) in [(0.5, "x..."), (15.5, "...x")] {
            assert_eq!(with_dots(".", &row, x).as_deref(), Ok(text));
            assert_eq!(
                with_dots("…", &row, x).as_deref(),
                Ok(&*text.replace('.', "…"))
            );
        }
        // Three have to stand by themselves for anyone to see a line in them.
        assert_eq!(with_dots(".", &row, 5.5), Err(unreadable()));
        let long = level(&[0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0]);
        assert_eq!(with_dots(".", &long, 5.5).as_deref(), Ok(".x....."));
        assert_eq!(with_dots(".", &long[..3], 5.5), Err(unreadable()));
        // More than half of a dot is below the letter, or less.
        assert_eq!(with_dots(".", &long, 3.2).as_deref(), Ok(".x ....."));
        // Nearly level, and not.
        let last_at = |x: f64, y: f64| [&level(&[0.0, 5.0, 10.0])[..], &[(x, y)]].concat();
        for (x, y, is_a_row) in [
            (15.0, 100.9, true),
            (15.0, 101.1, false),
            (15.45, 100.0, true),
            (15.55, 100.0, false),
        ] {
            let own = with_dots(".", &last_at(x, y), 0.5);
            let all = if is_a_row {
                Ok("x...")
            } else {
                Err(&unreadable())
            };
            assert_eq!(own.as_deref(), all, "{x} {y}");
        }
        // Two of them, one by itself, some far from one another and some drawn backwards.
        for dots in [
            &[0.0, 5.0][..],
            &[0.0],
            &[0.0, 6.6, 13.2, 19.8],
            &[15.0, 10.0, 5.0, 0.0],
        ] {
            assert_eq!(
                with_dots(".", &level(dots), 0.5),
                Err(unreadable()),
                "{dots:?}"
            );
        }
        let far = level(&[0.0, 6.4, 12.8, 19.2]);
        assert_eq!(with_dots(".", &far, 0.5).as_deref(), Ok("x..."));
        let far = |step: f64| level(&[0.0, 1.0, 2.0, 3.0].map(|nth| nth * step));
        let own = with_dots("…", &far(10.9), 0.5);
        assert_eq!(own.as_deref(), Ok("x … … …"));
        assert_eq!(with_dots("…", &far(11.1), 0.5), Err(unreadable()));
        // One or two may be missing further on, but no three.
        for (from, is_a_row) in [(5.0, true), (15.0, true), (20.0, false)] {
            let all = [-10.0, -5.0, 0.0, from, from + 5.0, from + 10.0];
            let own = with_dots(".", &level(&all), -2.4);
            assert_eq!(own.is_ok(), is_a_row, "{from}: {own:?}");
        }
    }

    #[test]
    fn a_dot_between_two_letters_written_over_it_is_not_said() {
        let one = |text: &str, x: f64, width: f64| {
            Some(seen_letter(text, (x, 100.0), (1.0, 0.0), width, 10.0))
        };
        let with = |second: f64| {
            let mut letters: Vec<_> = (0..9)
                .map(|nth| one(".", 2.0 * f64::from(nth), 1.0))
                .collect();
            letters.extend([one("a", -1.0, 5.0), one("b", second, 5.0)]);
            written(&letters, &Rules::default(), 1.0)
                .expect("read")
                .parts[0]
                .0
                .clone()
        };
        // The dot from 4 to 5 stands below neither of them.
        assert_eq!(with(5.2), "ab....");
        assert_eq!(with(5.45), "ab....");
        assert_eq!(with(5.6), "a.b...");
    }
}
