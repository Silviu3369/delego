//! Whether a paragraph can be seen where it stands (ADR-037, 7): on the page, and inside the cell,
//! the text box or the frame it is in, which cut off what does not fit.
//!
//! Delego does not lay a page out as Word does. It takes a letter to be half as wide as it is
//! high, whatever its font. What by this measure has less than about half in sight is not seen. So
//! a paragraph that is all in sight is not left out, and one that is far out of it is. What Word
//! shows of each case is in `docs/sources.md`. Lengths are in twips.

use super::heights::{Drawn, Size};
use super::styles::{Face, Frame, Paragraph, Side};
use super::turns::Tilt;
use crate::seen::TINY;

impl Frame {
    /// The room for its text. Word moves a frame that begins off the page to its left, its top or
    /// its end back on it, and one off to its right it does not.
    fn area(&self, around: &Area) -> Area {
        let [left, right] = around.page;
        let (width, (far, side)) = (self.width(), self.across());
        let (from, room) = match self.is_from_paper() {
            true => (-left, Some(left + right)),
            false => (0.0, around.width),
        };
        let beside = room.zip(width).map(|(room, wide)| room - wide);
        let across = match side {
            None => Some(from + far),
            Some(Side::Start) => Some(from),
            Some(Side::Middle) => beside.map(|beside| from + beside / 2.0),
            Some(Side::End) => beside.map(|beside| from + beside),
        };
        let is_known = across.is_some();
        let across = across.unwrap_or(from).max(-left);
        // It does not go on to the next page.
        let page: f64 = around.page_down.iter().sum();
        let high = self.height().unwrap_or(f64::INFINITY).min(page);
        let area = Area::closed(width, Some(high).filter(|high| high.is_finite()));
        Area {
            after: area.after.min(right - across),
            page: match is_known {
                true => [left + across, right - across],
                false => [f64::INFINITY; 2],
            },
            page_down: [f64::INFINITY, page],
            ..area
        }
    }

    /// The room for the text of a cell whose first paragraph says it stands in this frame. Word
    /// puts all of the cell in it, and its table where that is.
    fn of_a_cell(&self, cell: &Area) -> Area {
        let own = self.area(cell);
        let least =
            |own: Option<f64>, cell: Option<f64>| own.into_iter().chain(cell).reduce(f64::min);
        let height = least(own.height, cell.height);
        Area {
            after: own.after.min(cell.after),
            width: least(own.width, cell.width),
            about: least(own.about, cell.about),
            grows: cell.grows.filter(|_| own.width.is_none()),
            height,
            room: height,
            is_fixed: cell.is_fixed,
            is_a_cell: true,
            ..own
        }
    }
}

/// How a paragraph's letters lie.
#[derive(Clone, Debug, Default)]
pub struct Lay {
    from_left: f64,
    from_right: f64,
    first_line: f64,
    side: Side,
    goes_left: bool,
    before: Gap,
    after: Gap,
    /// What it leaves empty to its borders, above and below.
    borders: [f64; 2],
    frame: Option<Frame>,
    /// All its letters in one line.
    wide: f64,
    /// Its highest letters and its lowest, and how far above their line stand those that are
    /// raised most and those that are lowered most.
    tall: f64,
    small: f64,
    raised: f64,
    lowest: f64,
    /// Its lines do not grow with what stands in them.
    is_exact: bool,
    /// Its highest line, and one with no letters.
    high: f64,
    end: f64,
    /// How far below its highest line the next one is, and below one with no letters.
    next: f64,
    next_end: f64,
    /// What its lines cover, those that are full and those that end with a break of its own.
    covers: f64,
    broken: f64,
    /// How high the lines across the page are together that stand in it.
    rules: f64,
    /// What the shapes in its lines cover of them, and how wide the widest is.
    shapes: f64,
    widest: f64,
    /// The tabs in it, and where the file has them end.
    tabs: usize,
    stops: Vec<f64>,
    tab: f64,
    /// The shapes that stand at it and let no text stand beside them.
    pub pushes: Vec<Push>,
}

/// Some letters as they lie, with the tabs and the breaks of lines among them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Count {
    pub letters: usize,
    pub tabs: usize,
    pub breaks: usize,
}

/// A shape that pushes the lines down that would stand beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    /// Where it begins and ends, below the top of its paragraph, or below that of its place.
    pub from: f64,
    pub to: f64,
    pub is_of_the_paragraph: bool,
}

/// The letters of a word, at least.
const WORD: f64 = 10.0;

/// The gap Word gives above or below a paragraph where the file leaves it to Word: 14 points.
const GAP: f64 = 280.0;

/// What is left empty above or below a paragraph, and what Word looks at to know whether it is.
#[derive(Clone, Copy, Debug, Default)]
struct Gap {
    high: f64,
    /// Word gives it itself, and gives none where a place begins or ends, nor between two steps of
    /// lists.
    by_word: bool,
    is_a_step: bool,
    /// There is none between two paragraphs of one style.
    is_close: bool,
    style: Option<usize>,
}

impl Gap {
    /// How much of it is left beside another.
    fn beside(self, other: Gap) -> f64 {
        let is_closed = self.is_close && self.style == other.style
            || self.by_word && self.is_a_step && other.is_a_step;
        if is_closed { 0.0 } else { self.high }
    }

    /// How much of it is left with nothing beside it.
    fn alone(self) -> f64 {
        if self.by_word { 0.0 } else { self.high }
    }
}

impl Lay {
    /// The lay of a paragraph in this of the file's styles, whose end has letters of this many
    /// points. What its borders leave empty stands beside the gap that Word may join with
    /// another's. A tab is as long as `tab` where the file has none end.
    pub fn of(own: &Paragraph, style: Option<usize>, points: f64, tab: f64) -> Lay {
        let gap = |high: Option<f64>, side: usize| {
            let by_word = own.gaps_by_word[side] == Some(true);
            Gap {
                high: match by_word {
                    true => GAP,
                    false => high.unwrap_or(0.0).max(0.0),
                },
                by_word,
                is_a_step: own.is_a_step(),
                is_close: own.is_close == Some(true),
                style,
            }
        };
        Lay {
            from_left: own.from_left.unwrap_or(0.0),
            from_right: own.from_right.unwrap_or(0.0),
            first_line: own.first_line.unwrap_or(0.0),
            side: own.side.unwrap_or_default(),
            goes_left: own.goes_left == Some(true),
            before: gap(own.before, 0),
            after: gap(own.after, 1),
            borders: own.borders.map(|space| space.unwrap_or(0.0)),
            is_exact: own.has_exact_lines(),
            frame: own.frame.clone(),
            end: own.line(points),
            next_end: own.next_line(points),
            stops: own.stops.clone(),
            tab,
            ..Lay::default()
        }
    }

    /// Where it stands: in a frame of its own, or where the text around it does.
    pub fn area(&self, around: Area) -> Area {
        match &self.frame {
            Some(frame) => frame.area(&around),
            None => around,
        }
    }

    /// The lay of a row, which stands where its table does. `plain` is the style of most
    /// paragraphs: Word takes a table for one of them.
    pub fn as_high_as(high: f64, plain: Option<usize>) -> Lay {
        let none = Gap {
            style: plain,
            ..Gap::default()
        };
        Lay {
            before: none,
            after: none,
            high,
            tall: high,
            small: high,
            next: high,
            ..Lay::default()
        }
    }

    /// Adds letters. What only has their size, as a blank, makes a line as high as they do.
    pub fn add(&mut self, own: &Paragraph, face: &Face, count: Count, shows: bool) {
        let points = face.points + face.raised.max(0.0);
        let raised = face.raised * 20.0;
        let below = if self.is_exact { 0.0 } else { -raised.min(0.0) };
        let next = own.next_line(points) + below;
        let wide = face.advance.max(0.0) * count.letters as f64;
        self.wide += wide;
        self.covers += wide * next;
        self.tabs += count.tabs;
        self.broken += next * count.breaks as f64;
        self.high = self.high.max(own.line(points));
        self.next = self.next.max(next);
        if shows {
            let tall = face.points * 20.0;
            if self.tall == 0.0 {
                (self.small, self.raised, self.lowest) = (tall, raised, raised);
            }
            self.tall = self.tall.max(tall);
            self.small = self.small.min(tall);
            self.raised = self.raised.max(raised);
            self.lowest = self.lowest.min(raised);
        }
    }

    /// Adds an equation. Among the letters of a line, those stand at its middle.
    pub fn add_equation(&mut self, own: &Paragraph, size: Size, is_in_a_line: bool) {
        let points = size.high;
        let line = own.line(points);
        self.high = self.high.max(match is_in_a_line {
            true => (line + self.end) / 2.0,
            false => line,
        });
        self.next = self.next.max(own.next_line(points));
        self.add_covered(own, size.long, size.has_signs, own.next_line(points));
    }

    /// Adds what a field draws.
    pub fn add_drawn(&mut self, own: &Paragraph, drawn: Drawn) {
        let Drawn { reach, points, .. } = drawn;
        let above = own.line(points) + reach.above * 20.0;
        self.high = self.high.max(above);
        self.next = self.next.max(above + reach.below * 20.0);
        self.add_covered(own, drawn.long, false, above + reach.below * 20.0);
        if self.is_exact {
            (self.high, self.next) = (self.end, self.next_end);
        }
    }

    /// Adds what something that is no letter covers of its lines. What does not go on in the next
    /// line takes one at most, whatever its length.
    fn add_covered(&mut self, own: &Paragraph, long: f64, goes_on: bool, high: f64) {
        const LINE: f64 = 4_000.0;
        let long = if goes_on { long } else { long.min(LINE) };
        self.covers += long
            * if self.is_exact {
                own.next_line(0.0)
            } else {
                high
            };
    }

    /// Adds what Word puts before a step of a list, which is as high as letters of this size.
    pub fn add_number(&mut self, own: &Paragraph, [points, raised]: [f64; 2]) {
        (self.high, self.next) = self.line();
        let points = points + raised.max(0.0);
        self.high = self.high.max(own.line(points));
        self.next = self.next.max(own.next_line(points));
    }

    /// Adds a shape that stands in its line as a letter does, and is so wide and so high.
    pub fn add_shape(&mut self, [wide, high]: [f64; 2]) {
        self.widest = self.widest.max(wide);
        if self.is_exact {
            self.shapes += wide * self.next_end;
        } else {
            self.high = self.high.max(high);
            self.next = self.next.max(high);
            self.shapes += wide * high;
        }
    }

    /// Adds a line across the page, this thick. It is a line of its own, with some room around it.
    pub fn add_rule(&mut self, high: f64) {
        const AROUND: f64 = 140.0;
        self.rules += match self.is_exact {
            true => self.next_end,
            false => self.next_end.max(high + AROUND),
        };
    }

    /// How long its letters are in one line, with its tabs: as far as the file has them end, and
    /// each after those as long as one is by itself.
    pub fn wide(&self) -> f64 {
        let listed = self.tabs.min(self.stops.len());
        let last = listed.checked_sub(1).map_or(0.0, |last| self.stops[last]);
        self.wide + last.max(0.0) + (self.tabs - listed) as f64 * self.tab
    }

    /// Whether its lines are lower than letters that can be read.
    pub fn is_low(&self) -> bool {
        self.high > 0.0 && self.high < TINY * 20.0
    }

    /// How high its first line is, and how far below its top the next one is.
    fn line(&self) -> (f64, f64) {
        if self.high > 0.0 {
            (self.high, self.next)
        } else {
            (self.end, self.next_end)
        }
    }

    /// How high the lines of its letters are together, in an area.
    fn lines(&self, area: &Area) -> f64 {
        let beside = self.from_left + self.from_right;
        let letter = self.tall / 2.0;
        let wide = match (area.width, area.about) {
            (Some(width), _) => Some((width - beside).max(letter)),
            // One Word widens has room for a word at least.
            (None, Some(about)) => Some((about - beside).max(letter * WORD)),
            _ => None,
        };
        let tabs = (self.wide() - self.wide) * self.line().1;
        let lines = wide.map_or(0.0, |wide| {
            // As many shapes stand in a line as it has whole room for.
            let holds = (wide / self.widest.max(1.0)).floor().max(1.0) * self.widest;
            let shapes = self.shapes / holds.min(wide).max(1.0);
            (self.covers + tabs) / wide.max(1.0) + shapes
        });
        self.broken.max(lines) + self.rules
    }

    /// How far below its top what cuts it off must be for its letters to be seen, but for this
    /// part of them. Letters stand at the bottom of their line, above an eighth of it.
    fn needs(&self, high: f64, but: f64) -> f64 {
        // A line that grows with what is lowered in it has room for that.
        let raised = if self.is_exact {
            self.lowest
        } else {
            self.lowest.max(0.0)
        };
        (high * 0.88 - raised - self.small * but).max(0.0)
    }
}

/// Where text stands: a page, a cell, a text box or a frame.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    /// How far to the left of its text something can still be seen.
    pub before: f64,
    /// How far to the right of where its text begins.
    pub after: f64,
    /// How wide its lines are, and how high it is, when the file fixes them.
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// How wide the file says its lines are, also where Word widens them for what does not fit.
    pub about: Option<f64>,
    /// How far Word widens it at most. A line that needs more goes on in the next one, a letter at
    /// least in each.
    pub grows: Option<f64>,
    /// A table in it is as wide as the file says, and grows with nothing.
    pub is_fixed: bool,
    /// It cuts off what stands above where its text begins, as letters higher than their line do,
    /// and what stands below its end.
    pub cuts: bool,
    pub is_a_cell: bool,
    /// How far the page reaches to the left of where its text begins, and to the right, at most:
    /// without end where the file does not say.
    pub page: [f64; 2],
    /// The same above where its text begins, and below it.
    pub page_down: [f64; 2],
    /// How much of the room for its text is above the page.
    pub above: f64,
    /// How high the room for its text is, with what of it is off the page, and how far down that
    /// text stands which leaves some of it empty: from 0 for its top to 1 for its end.
    pub room: Option<f64>,
    pub stands: f64,
    /// Where on the page it stands when it is turned by no whole quarter.
    pub tilt: Option<Tilt>,
}

/// How far down its room text stands by the word a file has for that. Any other word than these
/// has it begin at the top, as in Word.
pub fn stands_by(word: &str) -> f64 {
    match word {
        "ctr" | "center" | "middle" => 0.5,
        "b" | "bottom" => 1.0,
        _ => 0.0,
    }
}

impl Default for Area {
    fn default() -> Area {
        Area::OPEN
    }
}

impl Area {
    /// One that cuts nothing off.
    pub const OPEN: Area = Area {
        before: f64::MAX,
        after: f64::MAX,
        width: None,
        height: None,
        about: None,
        grows: None,
        is_fixed: false,
        cuts: false,
        is_a_cell: false,
        page: [f64::INFINITY; 2],
        page_down: [f64::INFINITY; 2],
        above: 0.0,
        room: None,
        stands: 0.0,
        tilt: None,
    };

    /// One with edges that cut off what stands beside it.
    pub fn closed(width: Option<f64>, height: Option<f64>) -> Area {
        Area {
            before: 0.0,
            after: width.unwrap_or(f64::MAX),
            width,
            height,
            about: width,
            grows: None,
            is_fixed: false,
            cuts: true,
            is_a_cell: false,
            page: [f64::INFINITY; 2],
            page_down: [f64::INFINITY; 2],
            above: 0.0,
            room: height,
            stands: 0.0,
            tilt: None,
        }
    }

    /// How far from the left of its text a shape this wide begins that stands in a line of a
    /// paragraph as a letter does. Such a shape has its place in the first line also where it does
    /// not fit it, and no cell cuts it off.
    pub fn shape_begins(&self, lay: &Lay, wide: f64) -> f64 {
        let left = lay.from_left + lay.first_line;
        let Some(width) = self.width else {
            return left;
        };
        let right = width - lay.from_right;
        let begins = match lay.side {
            Side::Middle if right > lay.from_left => (left + right - wide) / 2.0,
            Side::End if right > lay.from_left => right - wide,
            _ => left,
        };
        if lay.goes_left {
            width - begins - wide
        } else {
            begins
        }
    }

    /// Whether what stands above it cuts off the letters of a paragraph that begins this far below
    /// where its text begins, or what stands below it those that are lowered.
    fn cuts_off(&self, lay: &Lay, top: f64, high: f64) -> bool {
        let line = lay.line().0;
        let above = top + line.max(high / 2.0) - lay.raised;
        let is_below = match self.height {
            Some(height) => top - lay.lowest > height,
            // As high as its lines, which do not grow with what is lowered.
            None => lay.is_exact && -lay.lowest > lay.tall / 2.0 + lay.after.high,
        };
        self.cuts && (above < lay.tall * 0.45 || is_below)
    }

    /// Whether the letters of a paragraph that begins this far below where the text does are raised
    /// above the top of their page, or lowered below its end. A line that grows with its letters
    /// takes raised ones along.
    fn is_off_the_page(&self, lay: &Lay, top: f64) -> bool {
        let [above, below] = self.page_down;
        let line = lay.line().0.min(lay.tall * 1.15);
        // Of a long text it is not known where its pages begin: what is raised may stand at the end
        // of one, and what is lowered at the beginning.
        let highest = top.min(below);
        let lowest = if top > below * 0.75 { 0.0 } else { top };
        lay.is_exact && highest + line + above - lay.raised < lay.tall * 0.45
            || lay.lowest < 0.0 && lowest + line - lay.lowest > below + lay.tall * 0.45
    }

    /// How much of a paragraph is on its page that begins this far down and has lines this high
    /// together, as a share of it.
    fn shows_on_the_page(&self, lay: &Lay, top: f64, high: f64) -> f64 {
        let Some(tilt) = self.tilt else { return 1.0 };
        let width = self
            .width
            .unwrap_or(lay.from_left + lay.wide + lay.from_right);
        let room = (width - lay.from_left - lay.from_right).max(0.0);
        let long = lay.wide.min(room);
        let from = match lay.side {
            Side::Start => lay.from_left,
            Side::Middle => lay.from_left + (room - long) / 2.0,
            Side::End => lay.from_left + room - long,
        };
        let from = if lay.goes_left {
            width - from - long
        } else {
            from
        };
        let end = (top + high).min(self.height.unwrap_or(f64::MAX));
        tilt.shows([from, from + long], [top, end])
    }

    /// How much of a paragraph's lines cannot be seen from side to side, when that is not more than
    /// half.
    fn hides_across(&self, lay: &Lay) -> Option<f64> {
        let letter = lay.tall / 2.0;
        // Where lines go from right to left, the left and the right change places.
        let (before, after) = match self.width {
            Some(width) if lay.goes_left => (self.after - width, self.before + width),
            _ => (self.before, self.after),
        };
        // How much of a line is not in sight that begins here and is this long.
        let hidden = |begins: f64, long: f64| {
            let seen = (begins + long).min(after) - begins.max(-before);
            long - seen.clamp(0.0, long)
        };
        // The same of all its lines, which are alike.
        let of_all = |begins: f64, long: f64| {
            let hidden = hidden(begins, long);
            (hidden <= long / 2.0).then(|| hidden * (lay.wide / long).max(1.0))
        };
        let (left, right, first) = (lay.from_left, lay.from_right, lay.first_line);
        let Some(width) = self.width else {
            // It is as wide as its text needs: only what is less than nothing pushes the text out.
            let begins = match lay.side {
                Side::Start => left + first,
                Side::Middle => (left.min(0.0) + right.min(0.0)) / 2.0,
                Side::End => right.min(0.0),
            };
            // A line ends where there is no more room, and holds a word at least, or a letter where
            // its cell grows no more.
            let room = match self.grows {
                Some(grows) => (grows - begins).max(letter),
                None => (after - begins).max(letter * WORD),
            };
            return of_all(begins, lay.wide.min(room));
        };
        let room = width - left - right;
        let long = lay.wide.min(room.max(letter));
        match lay.side {
            Side::Middle if room > 0.0 => of_all((left + width - right - long) / 2.0, long),
            Side::End if room > 0.0 => of_all(width - right - long, long),
            // With no room between its sides, a paragraph has a letter a line at its beginning.
            _ => {
                let in_first = match room - first {
                    room if room > letter => lay.wide.min(room),
                    _ => 0.0,
                };
                let others = lay.wide - in_first;
                let line = others.min(room.max(letter));
                let lines = if line > 0.0 { others / line } else { 0.0 };
                let hidden = [
                    (in_first, hidden(left + first, in_first)),
                    (others, hidden(left, line) * lines),
                ];
                let together = hidden[0].1 + hidden[1].1;
                // A first line, or the others, may be out of sight alone, but for a word.
                let is_seen = together <= lay.wide / 2.0
                    && hidden
                        .iter()
                        .all(|(all, hidden)| *hidden <= (all / 2.0).max(letter * WORD));
                is_seen.then_some(together)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Seen,
    /// Most of it is seen, and more than a word is not.
    Partly,
    /// The top of its letters is seen, and not the rest.
    Cut,
    Out,
}

/// How far down its place a paragraph ends, and the gap below it.
#[derive(Clone, Copy, Debug, Default)]
struct End {
    bottom: f64,
    /// `None` where nothing stands above.
    gap: Option<Gap>,
}

impl End {
    /// Where the next one begins. Of the two gaps between them the larger counts.
    fn next(self, lay: &Lay) -> f64 {
        let gap = match self.gap {
            Some(gap) => gap.beside(lay.before).max(lay.before.beside(gap)),
            None => lay.before.alone(),
        };
        self.bottom + gap
    }
}

/// The paragraphs of one place, looked at from the top down.
pub struct Column {
    pub area: Area,
    end: End,
    /// How far below the top of the column what cuts it off must be for the last paragraph to be
    /// seen.
    pub needs: f64,
    /// The frame the last paragraph stood in, and where in it that ends. Paragraphs with the same
    /// frame after one another stand in it together.
    frame: Option<(Frame, End)>,
    /// Where shapes let no text stand, down the column.
    pushes: Vec<[f64; 2]>,
}

/// The most shapes that are followed at one place. Of more, all are taken for one.
const MAX_PUSHES: usize = 100;

impl Column {
    pub fn new(area: Area) -> Column {
        Column {
            area,
            end: End {
                bottom: -area.above,
                gap: None,
            },
            needs: 0.0,
            frame: None,
            pushes: Vec::new(),
        }
    }

    /// Takes in the frame of a cell, how far shapes that begin above their paragraphs push all the
    /// text down, and how far down its room the text stands when all of it fits that.
    pub fn begin<'l>(&mut self, all: impl Iterator<Item = &'l Lay> + Clone) {
        let first = all.clone().next().and_then(|lay| lay.frame.as_ref());
        if let Some(frame) = first.filter(|_| self.area.is_a_cell) {
            self.area = frame.of_a_cell(&self.area);
        }
        if self.area.cuts {
            let shapes = all.clone().flat_map(|lay| &lay.pushes);
            let above = shapes.filter(|push| push.is_of_the_paragraph && push.from < 0.0);
            self.end.bottom += above.map(|push| push.to - push.from).sum::<f64>();
        }
        let Some(room) = self.area.room.filter(|_| self.area.stands > 0.0) else {
            return;
        };
        let begins = self.end.bottom;
        let mut own = Column::new(self.area);
        own.end.bottom = begins;
        for lay in all {
            own.looks_at(lay);
        }
        let empty = room - (own.height() - begins);
        self.end.bottom += empty.max(0.0) * self.area.stands;
    }

    /// Takes in the shapes at a paragraph that begins here. Gives how far below them it begins,
    /// and how far they part its lines, which are this high together.
    fn push(&mut self, lay: &Lay, top: f64, line: f64, lines: f64) -> (f64, f64) {
        if !self.area.cuts {
            return (top, 0.0);
        }
        self.pushes.retain(|[_, to]| *to > top);
        for push in &lay.pushes {
            let from = if push.is_of_the_paragraph { top } else { 0.0 };
            if !push.is_of_the_paragraph || push.from >= 0.0 {
                self.pushes.push([from + push.from, from + push.to]);
            }
        }
        if self.pushes.len() > MAX_PUSHES {
            let all = |all: [f64; 2], one: &[f64; 2]| [all[0].min(one[0]), all[1].max(one[1])];
            self.pushes = vec![self.pushes.iter().fold([f64::MAX, f64::MIN], all)];
        }
        self.pushes
            .sort_by(|one, other| one[0].total_cmp(&other[0]));
        let mut begins = top;
        let mut ends = f64::NEG_INFINITY;
        let mut parts = 0.0;
        for [from, to] in &self.pushes {
            if *from < begins + line && *to > begins {
                begins = *to;
            } else if *from < begins + lines + parts && *to > begins {
                parts += (to - from.max(ends)).max(0.0);
                ends = to.max(ends);
            }
        }
        (begins, parts)
    }

    pub fn looks_at(&mut self, lay: &Lay) -> Sight {
        let last = self.frame.take();
        // A frame that goes on is the one its first paragraph says. In a cell and in a text box Word
        // has no more of them.
        let own = lay.frame.as_ref().filter(|_| !self.area.cuts);
        let frame = own.map(|own| match last {
            Some((frame, end)) if frame.is_one_with(own) => (frame, end),
            _ => (own.clone(), End::default()),
        });
        let (area, top) = match &frame {
            Some((frame, end)) => (frame.area(&self.area), end.next(lay)),
            None => (self.area, self.end.next(lay)),
        };
        let top = top + lay.borders[0];
        let (line, next) = lay.line();
        let lines = lay.lines(&area);
        let (top, parted) = self.push(lay, top, line, lines);
        let high = lines.max(next) + parted;
        let end = End {
            bottom: top + high + lay.borders[1],
            gap: Some(lay.after),
        };
        match frame {
            Some((frame, _)) => self.frame = Some((frame, end)),
            None => self.end = end,
        }
        let half = if parted > 0.0 { parted + lines } else { lines } * 0.5;
        self.needs = top + lay.needs(line, 0.4).max(half);
        let height = area.height.unwrap_or(f64::MAX);
        let shows = area.shows_on_the_page(lay, top, lines.max(line));
        let is_out = height < self.needs
            || shows < 0.5
            || area.cuts_off(lay, top, lines)
            || area.is_off_the_page(lay, top);
        let Some(beside) = area.hides_across(lay).filter(|_| !is_out) else {
            return Sight::Out;
        };
        if height < top + lay.needs(line, 0.2) {
            Sight::Cut
        } else if beside.max((1.0 - shows) * lay.wide) > lay.tall / 2.0 * WORD
            || height < top + parted + lines - line * 0.6
            || area.cuts && lines > line && top < -line * 0.6
        {
            Sight::Partly
        } else {
            Sight::Seen
        }
    }

    /// The next paragraph is the first on its page.
    pub fn begin_a_page(&mut self) {
        (self.end, self.frame) = (End::default(), None);
        self.pushes.clear();
    }

    /// How high what was looked at is, at least.
    pub fn height(&self) -> f64 {
        self.end.bottom + self.end.gap.map_or(0.0, Gap::alone)
    }
}
