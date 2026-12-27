//! What a page shows at each place so far (M10 T10.6; ADR-037, 7), for the letters and lines that are
//! drawn there next: letters in the colour of what is below them are seen by nobody, and a line over
//! a letter is seen itself only where it stands out.
//!
//! The page is cut into cells as large as a dot of a screen. For each it is kept which colour fills
//! all of it. Where something fills a part of one, or nobody can say what a thing looks like without
//! drawing it, nothing is known of the cell until something solid fills all of it.

use super::sight::{Area, Around, NINE, POINTS, Patches, Place, Points, Window};
use super::veils::{Hides, Laid};
use hayro_interpret::kurbo::{Point, Rect};
use std::ops::Range;

/// The side of a cell, in points.
const CELL: f64 = 0.75;
/// The most cells of a page. On a larger page they are larger.
const MAX_CELLS: f64 = 2_000_000.0;
/// The most cells that the outline of one thing and of its windows is followed through.
const MAX_FOLLOWED: usize = 4_000_000;
/// What each of them costs, in steps.
const STEPS_OF_CELL: usize = 40;
/// Of a cell of which nothing is known. Else it holds how far red, green and blue are from white.
const UNKNOWN: u32 = 1 << 24;
/// Of one where programs show different things: a letter there may be seen in one of them only. Else
/// it holds one more than the number of the two things that may be there, and 0 where they are not
/// known.
const DOUBTFUL: u32 = 1 << 25;
/// The most different pairs of such things on a page.
const MAX_PAIRS: usize = 64;
/// What covers as much as this leaves nothing of what was below it.
const SOLID: f64 = 0.99;
/// How far each part of a colour may be from another one that nobody tells from it.
const SAME: u8 = 15;
/// The same for a line on its ground, which a person sees more easily.
const SEEN: u8 = 3;
/// How many of a letter's points must stand on one colour, for it to be the letter's ground, and on
/// how many of them other letters may stand as well.
const NEARLY_ALL: usize = 28;
const FEW: usize = 8;

/// How a thing changes the colour of a place.
#[derive(Clone, Copy)]
pub enum Paint {
    /// It lays this much of a colour, given as how far from white it is, over what is there.
    Over([f64; 3], f64),
    /// It makes it darker with this much of the colour.
    Darker([f64; 3], f64),
    Unknown,
    /// Not in all programs, or not at this place. If at all, this colour hides what is below it.
    Doubtful(Option<[f64; 3]>),
}

impl Paint {
    /// How something of this colour changes the page itself, that is laid so on what is below it.
    pub fn of(laid: &Laid, colour: [f64; 3]) -> Paint {
        match laid {
            Laid::Over(Hides::Part(part)) => Paint::Over(colour.map(|own| 1.0 - own), *part),
            Laid::Darker {
                colour,
                part,
                is_sure: true,
                ..
            } => Paint::Darker(colour.map(|own| 1.0 - own), *part),
            _ => Paint::Unknown,
        }
    }

    /// The same for something that may not be there.
    pub fn in_doubt(self) -> Paint {
        match self {
            Paint::Over(colour, part) if part >= SOLID => Paint::Doubtful(Some(colour)),
            Paint::Doubtful(_) => self,
            _ => Paint::Doubtful(None),
        }
    }

    fn on(self, before: u32) -> u32 {
        let mixed = |mix: &dyn Fn(f64, usize) -> f64| {
            let parts = [16, 8, 0].map(|by| f64::from(before >> by & 0xFF) / 255.0);
            let all = [0, 1, 2].map(|nth| (mix(parts[nth], nth) * 255.0 + 0.5) as u32);
            all[0] << 16 | all[1] << 8 | all[2]
        };
        match self {
            Paint::Over(colour, part) if part >= SOLID => mixed(&|_, nth| colour[nth]),
            Paint::Over(..) | Paint::Darker(..) if before >= UNKNOWN => before,
            Paint::Over(colour, part) => mixed(&|own, nth| own + part * (colour[nth] - own)),
            Paint::Darker(colour, part) => {
                mixed(&|own, nth| own + part * (1.0 - own) * colour[nth])
            }
            Paint::Unknown => before.max(UNKNOWN),
            Paint::Doubtful(_) => DOUBTFUL,
        }
    }
}

/// How much of a cell something fills, the least first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fills {
    Nothing,
    Some,
    All,
}

/// What is below a letter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Below {
    /// How far red, green and blue of its ground are from white, where that is one colour.
    pub colour: Option<[u8; 3]>,
    /// The points where the letter has the very colour of its ground.
    pub alike: Points,
    /// Whether programs show different things there, and it may have the colour of one of them.
    pub is_in_doubt: bool,
}

/// What is known of an area's outline.
enum Followed {
    Box,
    Outline(Outline),
    /// Of too many lines to follow them.
    TooMuch,
}

/// Where the lines around an area go, row by row.
struct Outline {
    /// The row, from which column on the middles of its cells are to the right of a line, and which
    /// way that goes there.
    passes: Vec<(usize, usize, i32)>,
    /// The row, and from which to before which column a line goes through its cells.
    touched: Vec<(usize, usize, usize)>,
    is_even_odd: bool,
    /// Whether what is in it is so for all the lines that go through it.
    is_of_patches: bool,
    steps: usize,
    /// Which of the two are of the row that is looked at.
    own: [Range<usize>; 2],
}

impl Outline {
    /// Goes on to a later row. Gives outside of which columns nothing of it is in the area.
    fn next_row(&mut self, row: usize) -> Range<usize> {
        fn next<T>(
            all: &[T],
            before: usize,
            is: impl Fn(&T) -> std::cmp::Ordering,
        ) -> Range<usize> {
            let rest = &all[before..];
            let from = rest.iter().take_while(|own| is(own).is_lt()).count();
            let many = rest[from..]
                .iter()
                .take_while(|own| is(own).is_eq())
                .count();
            before + from..before + from + many
        }
        self.own = [
            next(&self.passes, self.own[0].end, |own| own.0.cmp(&row)),
            next(&self.touched, self.own[1].end, |own| own.0.cmp(&row)),
        ];
        let passes = self.passes[self.own[0].clone()].iter();
        let touched = self.touched[self.own[1].clone()].iter();
        let all = passes
            .map(|own| (own.1, own.1))
            .chain(touched.map(|own| (own.1, own.2)));
        let (from, to) = all.fold((usize::MAX, 0), |all, own| {
            (all.0.min(own.0), all.1.max(own.1))
        });
        from..to
    }

    /// Takes from cells of the row, from a column on, what is not in the area. A cell that no line
    /// goes through is all in it or all outside. `own` is room for that.
    fn take_away(&self, first: usize, fills: &mut [Fills], own: &mut Vec<Fills>) {
        let many = fills.len();
        let within = |column: usize| column.saturating_sub(first).min(many);
        own.clear();
        own.resize(many, Fills::Nothing);
        let touch = |own: &mut Vec<Fills>| {
            for (_, from, to) in &self.touched[self.own[1].clone()] {
                own[within(*from)..within(*to)].fill(Fills::Some);
            }
        };
        if self.is_of_patches {
            touch(own);
        }
        let (mut from, mut around) = (0, 0);
        for (_, column, way) in &self.passes[self.own[0].clone()] {
            let to = within(*column);
            let is_in = match self.is_even_odd {
                true => around % 2 != 0,
                false => around != 0,
            };
            if is_in {
                own[from..to].fill(Fills::All);
            }
            (from, around) = (to, around + way);
        }
        if !self.is_of_patches {
            touch(own);
        }
        for (all, own) in fills.iter_mut().zip(own) {
            *all = (*all).min(*own);
        }
    }
}

pub struct Grounds {
    page: Rect,
    side: f64,
    wide: usize,
    high: usize,
    /// Empty as long as the page is white.
    colours: Vec<u32>,
    /// One more than the number of the last letter whose shape goes over a cell, and 0 for none.
    letters: Vec<u32>,
    /// What there is in cells where programs show different things: one of two.
    pairs: Vec<[u32; 2]>,
}

/// What a page's cells were kept in, for those of the next page.
#[derive(Default)]
pub struct Room {
    colours: Vec<u32>,
    letters: Vec<u32>,
}

/// Cells from one to before another, to the right and up.
struct Cells {
    from: [usize; 2],
    to: [usize; 2],
}

impl Cells {
    fn wide(&self) -> usize {
        self.to[0] - self.from[0]
    }

    fn count(&self) -> usize {
        self.wide() * (self.to[1] - self.from[1])
    }
}

impl Grounds {
    pub fn of(page: Rect) -> Grounds {
        let (wide, high) = (page.width().max(CELL), page.height().max(CELL));
        let side = CELL.max((wide * high / MAX_CELLS).sqrt());
        let count = |long: f64| (long / side).ceil().clamp(1.0, MAX_CELLS) as usize;
        Grounds {
            page,
            side,
            wide: count(wide),
            high: count(high),
            colours: Vec::new(),
            letters: Vec::new(),
            pairs: Vec::new(),
        }
    }

    /// The same in the room of a page before it, of which nothing is left there.
    pub fn in_room(mut self, room: Room) -> Grounds {
        (self.colours, self.letters) = (room.colours, room.letters);
        self.colours.clear();
        self.letters.clear();
        self
    }

    pub fn room(self) -> Room {
        Room {
            colours: self.colours,
            letters: self.letters,
        }
    }

    /// The cells that a box touches, and `None` when it touches none.
    fn cells(&self, bounds: Rect) -> Option<Cells> {
        let is_on_page = bounds.x1 >= self.page.x0
            && bounds.x0 <= self.page.x1
            && bounds.y1 >= self.page.y0
            && bounds.y0 <= self.page.y1;
        let is_a_box = bounds.x0 <= bounds.x1 && bounds.y0 <= bounds.y1;
        if !is_on_page || !is_a_box {
            return None;
        }
        let first = |at: f64, from: f64, many: usize| {
            (((at - from) / self.side).floor().max(0.0) as usize).min(many - 1)
        };
        let last = |at: f64, from: f64, many: usize| {
            (((at - from) / self.side).ceil().max(1.0) as usize).min(many)
        };
        let from = [
            first(bounds.x0, self.page.x0, self.wide),
            first(bounds.y0, self.page.y0, self.high),
        ];
        let to = [
            last(bounds.x1, self.page.x0, self.wide).max(from[0] + 1),
            last(bounds.y1, self.page.y0, self.high).max(from[1] + 1),
        ];
        Some(Cells { from, to })
    }

    /// Whether something drawn so may change anything: not white on a page that is white so far.
    pub fn is_changed_by(&self, paint: Paint) -> bool {
        !self.colours.is_empty() || paint.on(0) != 0
    }

    /// Whether a person sees a thin line or box that is about to be drawn: along its middle it
    /// changes the page somewhere, or nobody can say whether it does. Counts the steps.
    pub fn shows(&self, line: Rect, paint: Paint, steps: &mut usize) -> bool {
        let is_seen = |before: u32| {
            let after = paint.on(before);
            let parts = |own: u32| [16, 8, 0].map(|by| (own >> by & 0xFF) as u8);
            let far = |(one, other): (u8, u8)| one.abs_diff(other) > SEEN;
            before.max(after) >= UNKNOWN || parts(before).into_iter().zip(parts(after)).any(far)
        };
        if self.colours.is_empty() {
            return is_seen(0);
        }
        let middle = line.center();
        let along = match line.width() > line.height() {
            true => Rect::new(line.x0, middle.y, line.x1, middle.y),
            false => Rect::new(middle.x, line.y0, middle.x, line.y1),
        };
        let Some(cells) = self.cells(along) else {
            return false;
        };
        (cells.from[1]..cells.to[1]).any(|y| {
            let row = y * self.wide;
            (row + cells.from[0]..row + cells.to[0]).any(|at| {
                *steps += 1;
                is_seen(self.colours[at])
            })
        })
    }

    /// Notes a thing that is drawn. Gives how many steps that took.
    pub fn paint(&mut self, area: &Area, window: &Window, paint: Paint) -> usize {
        if !self.is_changed_by(paint) {
            return 1;
        }
        let (one, other) = (area.bounds, window.bounds);
        let bounds = Rect::new(
            one.x0.max(other.x0),
            one.y0.max(other.y0),
            one.x1.min(other.x1),
            one.y1.min(other.y1),
        );
        let Some(cells) = self.cells(bounds) else {
            return 1;
        };
        if self.colours.is_empty() {
            self.colours.resize(self.wide * self.high, 0);
        }
        let whole = self.whole(&cells, bounds);
        if area.is_box() && window.others().next().is_none() {
            self.paint_box(&cells, &whole, paint);
            return 1 + cells.count() / 16;
        }
        let [across, up] = whole;
        let mut outlines = Vec::new();
        let (mut steps, mut left) = (0, MAX_FOLLOWED);
        for own in std::iter::once(area).chain(window.others()) {
            match self.outline(&cells, own, &mut left) {
                Followed::Box => {}
                Followed::Outline(own) => {
                    steps += own.steps;
                    outlines.push(own);
                }
                Followed::TooMuch => {
                    // Somewhere here something is drawn, and that is all that is known of it.
                    let paint = match paint {
                        Paint::Doubtful(_) => paint,
                        _ => Paint::Unknown,
                    };
                    self.paint_box(&cells, &[0..0, 0..0], paint);
                    return 1 + (steps + STEPS_OF_CELL * MAX_FOLLOWED + cells.count()) / 16;
                }
            }
        }
        let (mut fills, mut room) = (Vec::new(), Vec::new());
        let on_white = paint.on(0);
        for y in cells.from[1]..cells.to[1] {
            // Outside of these columns nothing of it is in this row.
            let mut columns = cells.from[0]..cells.to[0];
            for own in &mut outlines {
                let own = own.next_row(y);
                columns = columns.start.max(own.start)..columns.end.min(own.end);
            }
            if columns.is_empty() {
                continue;
            }
            // Each outline is looked at again.
            steps += columns.len() * (1 + outlines.len());
            fills.clear();
            fills.resize(columns.len(), Fills::Some);
            if up.contains(&y) {
                let (from, to) = (across.start.max(columns.start), across.end.min(columns.end));
                if from < to {
                    fills[from - columns.start..to - columns.start].fill(Fills::All);
                }
            }
            for own in &outlines {
                own.take_away(columns.start, &mut fills, &mut room);
            }
            let row = y * self.wide + columns.start;
            let mut from = 0;
            for same in fills.chunk_by(|one, next| one == next) {
                let to = from + same.len();
                self.lay(row + from..row + to, same[0], paint, on_white);
                from = to;
            }
        }
        // Each takes much less time than to ask whether a point is in something.
        1 + steps / 16
    }

    /// Lays a box on the cells it touches, of which it fills those in these columns and rows.
    fn paint_box(&mut self, cells: &Cells, [across, up]: &[Range<usize>; 2], paint: Paint) {
        let on_white = paint.on(0);
        for y in cells.from[1]..cells.to[1] {
            let row = y * self.wide;
            let (from, to) = (row + cells.from[0], row + cells.to[0]);
            if up.contains(&y) && !across.is_empty() {
                let whole = row + across.start..row + across.end;
                self.lay(from..whole.start, Fills::Some, paint, on_white);
                self.lay(whole.end..to, Fills::Some, paint, on_white);
                self.lay(whole, Fills::All, paint, on_white);
            } else {
                self.lay(from..to, Fills::Some, paint, on_white);
            }
        }
    }

    /// Lays something on cells of a row, of which it fills as much.
    /// `on_white` is what it makes of white.
    fn lay(&mut self, cells: Range<usize>, fills: Fills, paint: Paint, on_white: u32) {
        if fills == Fills::Nothing {
            return;
        }
        if let Paint::Doubtful(colour) = paint {
            return self.lay_in_doubt(cells, colour);
        }
        let own = &mut self.colours[cells.clone()];
        if let Paint::Unknown = paint {
            own.iter_mut().for_each(|own| *own = paint.on(*own));
            return;
        }
        if fills == Fills::All && matches!(paint, Paint::Over(_, part) if part >= SOLID) {
            own.fill(on_white);
            // The letters below it are no longer there.
            if let Some(over) = self.letters.get_mut(cells) {
                over.fill(0);
            }
            return;
        }
        // One colour after the other is often the same.
        let mut last = (0, on_white);
        for own in own {
            if *own >= DOUBTFUL {
                // What is only in a part of the cell leaves something of what may be there.
                if fills == Fills::All {
                    *own = DOUBTFUL;
                }
                continue;
            }
            if last.0 != *own {
                last = (*own, paint.on(*own));
            }
            if last.1 != *own {
                *own = match fills {
                    Fills::All => last.1,
                    _ => UNKNOWN.max(*own),
                };
            }
        }
    }

    /// Lays something on cells of a row that may be there or not, all or in part.
    fn lay_in_doubt(&mut self, cells: Range<usize>, colour: Option<[f64; 3]>) {
        let colour = colour.map(|colour| Paint::Over(colour, 1.0).on(0));
        let mut last = None;
        for own in &mut self.colours[cells] {
            let before = *own;
            *own = match (last, colour) {
                (Some((known, after)), _) if known == before => after,
                (_, None) => DOUBTFUL,
                (_, Some(colour)) if before >= DOUBTFUL => {
                    match pair_of(&self.pairs, before).contains(&colour) {
                        true => before,
                        false => DOUBTFUL,
                    }
                }
                (_, Some(colour)) if colour == before => before,
                (_, Some(colour)) => {
                    let both = [before, colour];
                    let known = self.pairs.iter().position(|pair| *pair == both);
                    let nth = known.or_else(|| {
                        let is_room = self.pairs.len() < MAX_PAIRS;
                        is_room.then(|| self.pairs.push(both))?;
                        Some(self.pairs.len() - 1)
                    });
                    DOUBTFUL + nth.map_or(0, |nth| nth as u32 + 1)
                }
            };
            last = Some((before, *own));
        }
    }

    /// Which of the cells that a box touches are all in it: from which to which column and row.
    fn whole(&self, cells: &Cells, bounds: Rect) -> [Range<usize>; 2] {
        const EDGE: f64 = 1e-6;
        let within = |nth: usize, from: f64, own: (f64, f64)| {
            let at = from + nth as f64 * self.side;
            own.0 <= at + EDGE && at + self.side <= own.1 + EDGE
        };
        let range = |side: usize, from: f64, own: (f64, f64)| {
            let all = cells.from[side]..cells.to[side];
            let first = all.clone().find(|nth| within(*nth, from, own));
            let last = all.rev().find(|nth| within(*nth, from, own));
            first
                .zip(last)
                .map_or(0..0, |(first, last)| first..last + 1)
        };
        [
            range(0, self.page.x0, (bounds.x0, bounds.x1)),
            range(1, self.page.y0, (bounds.y0, bounds.y1)),
        ]
    }

    /// Where the outline of an area goes through the cells that a box touches. It takes the cells
    /// from what is left to be followed.
    fn outline(&self, cells: &Cells, area: &Area, left: &mut usize) -> Followed {
        let (lines, is_even_odd) = match area.around() {
            Around::Box => return Followed::Box,
            Around::Patches(patches) => return self.outline_of_patches(cells, patches, left),
            Around::Lines(lines, is_even_odd) => (lines, is_even_odd),
        };
        let (low, high) = (cells.from[1], cells.to[1]);
        let mut passes = Vec::new();
        let mut touched = Vec::new();
        let mut steps = lines.len();
        // A line to the left of the cells still says what is in the area.
        let column = |x: f64| {
            let nth = ((x - self.page.x0) / self.side).floor();
            nth.clamp(cells.from[0] as f64 - 1.0, cells.to[0] as f64) as isize
        };
        for (from, to) in lines {
            let way = if from.y <= to.y { 1 } else { -1 };
            let (down, up) = if way > 0 { (from, to) } else { (to, from) };
            let row_of = |y: f64| ((y - self.page.y0) / self.side).floor();
            let first = row_of(down.y).max(low as f64);
            let last = row_of(up.y).min(high as f64 - 1.0);
            if last < first {
                continue;
            }
            let (first, last) = (first as usize, last as usize);
            match left.checked_sub(last + 1 - first) {
                Some(rest) => *left = rest,
                None => return Followed::TooMuch,
            }
            for row in first..=last {
                let y = self.page.y0 + row as f64 * self.side;
                let x_at = |at: f64| {
                    let part = (at - down.y) / (up.y - down.y);
                    down.x + part.clamp(0.0, 1.0) * (up.x - down.x)
                };
                let (one, two) = match up.y > down.y {
                    true => (x_at(y), x_at(y + self.side)),
                    false => (down.x, up.x),
                };
                let middle = y + self.side / 2.0;
                if down.y <= middle && middle < up.y {
                    passes.push((row, x_at(middle), way));
                }
                let (one, two) = (column(one.min(two)), column(one.max(two)));
                let one = one.max(cells.from[0] as isize) as usize;
                let two = (two + 1).clamp(0, cells.to[0] as isize) as usize;
                if one < two {
                    steps += two - one;
                    touched.push((row, one, two));
                }
            }
        }
        // Each is looked at in several ways.
        steps += STEPS_OF_CELL * (passes.len() + touched.len());
        passes.sort_by(|one, two| one.0.cmp(&two.0).then(one.1.total_cmp(&two.1)));
        touched.sort_unstable();
        // The first column whose middle is not left of a place.
        let after = |x: f64| {
            let nth = ((x - self.page.x0) / self.side - 0.5).ceil();
            nth.clamp(cells.from[0] as f64, cells.to[0] as f64) as usize
        };
        Followed::Outline(Outline {
            passes: passes
                .into_iter()
                .map(|(row, x, way)| (row, after(x), way))
                .collect(),
            touched,
            is_even_odd,
            is_of_patches: false,
            steps,
            own: [0..0, 0..0],
        })
    }

    /// The same for pieces that lie over each other. A cell on the edge of two of them may be
    /// filled by both together. It is, when no part of it is free at any of three heights.
    fn outline_of_patches(&self, cells: &Cells, patches: &Patches, left: &mut usize) -> Followed {
        const HEIGHTS: [f64; 3] = [0.01, 0.5, 0.99];
        const EDGE: f64 = 1e-6;
        let (low, high) = (cells.from[1], cells.to[1]);
        let within = |x: f64| x.clamp(cells.from[0] as f64, cells.to[0] as f64) as usize;
        let place = |x: f64| (x - self.page.x0) / self.side;
        let mut touched = Vec::new();
        let mut filled = Vec::new();
        for patch in patches {
            let row_of = |y: f64| ((y - self.page.y0) / self.side).floor();
            let first = row_of(patch.bounds.y0).max(low as f64);
            let last = row_of(patch.bounds.y1).min(high as f64 - 1.0);
            if last < first {
                continue;
            }
            let (first, last) = (first as usize, last as usize);
            match left.checked_sub((last + 1 - first) * HEIGHTS.len()) {
                Some(rest) => *left = rest,
                None => return Followed::TooMuch,
            }
            for row in first..=last {
                let y = self.page.y0 + row as f64 * self.side;
                if let Some((from, to)) = patch.across(y, y + self.side) {
                    let to = within(place(to).floor() + 1.0);
                    touched.push((row, within(place(from).floor()), to));
                }
                for (nth, part) in HEIGHTS.iter().enumerate() {
                    let at = y + part * self.side;
                    if let Some((from, to)) = patch.across(at, at) {
                        filled.push(((row, nth), place(from), place(to)));
                    }
                }
            }
        }
        filled.sort_by(|one, two| one.0.cmp(&two.0).then(one.1.total_cmp(&two.1)));
        let mut passes = Vec::new();
        for same in filled.chunk_by(|one, two| one.0.0 == two.0.0) {
            let mut ends = Vec::new();
            let mut add = |(from, to): (f64, f64)| {
                let (from, to) = (within((from - EDGE).ceil()), within((to + EDGE).floor()));
                if from < to {
                    ends.extend([(from, 1), (to, -1)]);
                }
            };
            for at_height in same.chunk_by(|one, two| one.0 == two.0) {
                let mut own = (at_height[0].1, at_height[0].2);
                for (_, from, to) in at_height {
                    if *from > own.1 + EDGE {
                        add(std::mem::replace(&mut own, (*from, *to)));
                    }
                    own.1 = own.1.max(*to);
                }
                add(own);
            }
            // At one height nothing is filled twice, so where all three begin all of it is.
            ends.sort_unstable();
            let (row, mut heights) = (same[0].0.0, 0);
            for (column, way) in ends {
                let was_full = heights == HEIGHTS.len() as i32;
                heights += way;
                if was_full != (heights == HEIGHTS.len() as i32) {
                    passes.push((row, column, way));
                }
            }
        }
        touched.sort_unstable();
        // Each is looked at in several ways.
        let steps = STEPS_OF_CELL * (touched.len() + filled.len());
        Followed::Outline(Outline {
            passes,
            touched,
            is_even_odd: false,
            is_of_patches: true,
            steps,
            own: [0..0, 0..0],
        })
    }

    /// Notes a letter over all of its shape's room. Gives how many steps that took.
    pub fn letter(&mut self, nth: usize, bounds: Rect) -> usize {
        let Some(cells) = self.cells(bounds) else {
            return 1;
        };
        if self.letters.is_empty() {
            self.letters.resize(self.wide * self.high, 0);
        }
        let own = u32::try_from(nth + 1).unwrap_or(u32::MAX);
        for y in cells.from[1]..cells.to[1] {
            let row = y * self.wide;
            self.letters[row + cells.from[0]..row + cells.to[0]].fill(own);
        }
        1 + cells.count() / 16
    }

    /// What is below a letter of this ink, which is already as faint as its colour is clear.
    /// `itself` says of another letter that stands there whether it is this one, drawn before, and
    /// then what that was drawn on.
    pub fn below(
        &self,
        place: &Place,
        ink: [u8; 3],
        alpha: f64,
        itself: impl Fn(usize) -> Option<Option<[u8; 3]>>,
    ) -> Below {
        let mut below = Below::default();
        // Each colour there, how many points stand on it, and whether it is the letter's own. What
        // is seen of the ground through a clear letter is no part of its ink.
        let mut colours = [([0; 3], 0, false); POINTS];
        let mut many = 0;
        let is_own = |own: [u8; 3]| {
            let own = own.map(|part| (f64::from(part) * alpha).round() as u8);
            are_alike(own, ink)
        };
        let mut on_letters = 0;
        // One point after the other is often on the same: what is there, and which of the colours
        // that is, if it is one.
        let mut last: Option<([u32; 2], bool, Option<usize>)> = None;
        for (nth, point) in place.points() {
            let Some(at) = self.cell_of(point) else {
                continue;
            };
            let there = [&self.letters, &self.colours].map(|own| own.get(at).copied().unwrap_or(0));
            let (_, is_on_letter, same) = match last {
                Some(known) if known.0 == there => known,
                _ => {
                    let itself = there[0].checked_sub(1).map(|on| itself(on as usize));
                    let is_on_letter = matches!(itself, Some(None));
                    let known = |own: u32| {
                        let [_, red, green, blue] = own.to_be_bytes();
                        (own < UNKNOWN).then_some([red, green, blue])
                    };
                    let ground = known(there[1]);
                    if there[1] >= DOUBTFUL {
                        // A letter that stands out from both is seen in all programs.
                        let pair = pair_of(&self.pairs, there[1]);
                        below.is_in_doubt |= pair.is_empty()
                            || pair.iter().filter_map(|own| known(*own)).any(is_own);
                    }
                    let own = itself.flatten().unwrap_or(ground);
                    let same = own.map(|own| {
                        let known = colours[..many]
                            .iter()
                            .position(|(colour, ..)| *colour == own);
                        // There are no more colours than points.
                        known.unwrap_or_else(|| {
                            colours[many] = (own, 0, is_own(own));
                            many += 1;
                            many - 1
                        })
                    });
                    (there, is_on_letter, same)
                }
            };
            last = Some((there, is_on_letter, same));
            on_letters += usize::from(is_on_letter);
            if let Some(same) = same {
                colours[same].1 += 1;
                below.alike |= u32::from(colours[same].2) << nth;
            }
        }
        let most = colours[..many].iter().max_by_key(|(_, count, _)| *count);
        below.colour = most
            .filter(|(_, count, _)| *count >= NEARLY_ALL && on_letters <= FEW)
            .map(|(colour, ..)| *colour);
        below
    }

    fn cell_of(&self, point: Point) -> Option<usize> {
        let off = (point - self.page.origin()) / self.side;
        let is_on_page = off.x >= 0.0 && off.y >= 0.0;
        let (x, y) = (off.x as usize, off.y as usize);
        (is_on_page && x < self.wide && y < self.high).then(|| y * self.wide + x)
    }
}

/// The two things of which one is in a cell where programs show different things. Of one that nobody
/// knows, nothing.
fn pair_of(pairs: &[[u32; 2]], own: u32) -> &[u32] {
    let nth = (own - DOUBTFUL).checked_sub(1);
    let pair = nth.and_then(|nth| pairs.get(nth as usize));
    pair.map_or(&[], |pair| pair)
}

/// Whether nobody tells two colours from one another.
pub fn are_alike(one: [u8; 3], other: [u8; 3]) -> bool {
    one.into_iter()
        .zip(other)
        .all(|(one, other)| one.abs_diff(other) <= SAME)
}

const _: () = assert!(NEARLY_ALL > NINE && NEARLY_ALL <= POINTS);

#[cfg(test)]
mod tests {
    use super::super::sight::stir;
    use super::super::spots::{Chance, Drawn};
    use super::super::wide;
    use super::*;
    use hayro_interpret::StrokeProps;
    use hayro_interpret::kurbo::{Affine, BezPath, Circle, Join, Shape, Vec2};

    const PAGE: Rect = Rect::new(0.0, 0.0, 600.0, 800.0);
    const YELLOW: [f64; 3] = [0.0, 0.0, 0.4];
    const BLACK: [u8; 3] = [255; 3];

    fn place(x: f64, y: f64, wide: f64, high: f64) -> Place {
        let room = Rect::new(0.0, 0.0, 1.0, 1.0);
        let spots = Drawn::Room.spots(room, &mut Chance::of(7)).expect("places");
        Place {
            corner: Point::new(x, y),
            sides: [Vec2::new(wide, 0.0), Vec2::new(0.0, high)],
            spots: Some(spots.0),
        }
    }

    fn below(grounds: &Grounds, place: &Place, ink: [u8; 3]) -> (Option<[u8; 3]>, u32) {
        let own = grounds.below(place, ink, 1.0, |_| None);
        (own.colour, own.alike.count_ones())
    }

    #[test]
    fn what_fills_all_around_a_letter_is_its_ground() {
        let mut grounds = Grounds::of(PAGE);
        let letter = place(100.0, 100.0, 8.0, 9.0);
        assert_eq!(below(&grounds, &letter, BLACK), (Some([0; 3]), 0));
        assert_eq!(below(&grounds, &letter, [0; 3]), (Some([0; 3]), 32));
        let page = Window::of(PAGE);
        let yellow = Paint::Over(YELLOW, 1.0);
        let boxed = Area::of_box(Rect::new(90.0, 95.0, 140.0, 115.0));
        grounds.paint(&boxed, &page, yellow);
        assert_eq!(below(&grounds, &letter, BLACK), (Some([0, 0, 102]), 0));
        assert_eq!(below(&grounds, &letter, [0, 0, 102]).1, 32);
        // One that stands half on it has no ground of one colour.
        let half = place(136.0, 100.0, 8.0, 9.0);
        let (colour, alike) = below(&grounds, &half, [0, 0, 102]);
        assert_eq!(colour, None);
        assert!((8..=20).contains(&alike), "{alike}");
        // Half of a colour on it, twice, and a colour that darkens.
        grounds.paint(&boxed, &page, Paint::Over([1.0; 3], 0.5));
        assert_eq!(below(&grounds, &letter, BLACK).0, Some([128, 128, 179]));
        grounds.paint(&boxed, &page, Paint::Darker([0.5; 3], 1.0));
        assert_eq!(below(&grounds, &letter, BLACK).0, Some([192, 192, 217]));
        // Of a picture nobody knows, until something solid is laid on it.
        grounds.paint(&boxed, &page, Paint::Unknown);
        grounds.paint(&boxed, &page, Paint::Over(YELLOW, 0.5));
        assert_eq!(below(&grounds, &letter, BLACK).0, None);
        grounds.paint(&boxed, &page, yellow);
        assert_eq!(below(&grounds, &letter, BLACK).0, Some([0, 0, 102]));
    }

    #[test]
    fn what_programs_do_not_draw_alike_is_in_doubt_until_something_hides_it() {
        let page = Window::of(PAGE);
        let mut grounds = Grounds::of(PAGE);
        let letter = place(100.0, 100.0, 8.0, 9.0);
        let is_in_doubt =
            |grounds: &Grounds| grounds.below(&letter, BLACK, 1.0, |_| None).is_in_doubt;
        let boxed = Area::of_box(Rect::new(90.0, 95.0, 140.0, 115.0));
        let round = Area::of(&Circle::new((104.0, 104.0), 3.0).to_path(0.01), false);
        let round = round.expect("a shape");
        let solid = Paint::Over([1.0; 3], 1.0);
        grounds.paint(&boxed, &page, Paint::Unknown);
        assert!(!is_in_doubt(&grounds));
        grounds.paint(&round, &page, Paint::Doubtful(None));
        assert!(is_in_doubt(&grounds));
        for laid in [
            Paint::Unknown,
            Paint::Over([1.0; 3], 0.9),
            Paint::Darker([1.0; 3], 0.9),
        ] {
            grounds.paint(&boxed, &page, laid);
            assert!(is_in_doubt(&grounds));
        }
        // Something solid that has its edge there does not hide it all.
        grounds.paint(&round, &page, solid);
        assert!(is_in_doubt(&grounds));
        grounds.paint(&boxed, &page, solid);
        assert!(!is_in_doubt(&grounds));
        // Beside the letter it is no matter.
        let beside = Area::of_box(Rect::new(120.0, 95.0, 140.0, 115.0));
        grounds.paint(&beside, &page, Paint::Doubtful(None));
        assert!(!is_in_doubt(&grounds));
        // Of a shape with too many corners it is known that there is something.
        let mut many = Rect::new(90.0, 95.0, 140.0, 115.0).to_path(0.1);
        many.move_to((90.0, 95.0));
        (0..700_000)
            .for_each(|nth| many.line_to((90.0 + f64::from(nth % 2), 95.0 + f64::from(nth % 7))));
        let many = Area::of(&many, false).expect("a shape");
        grounds.paint(&many, &page, Paint::Doubtful(None));
        assert!(is_in_doubt(&grounds));
    }

    #[test]
    fn a_letter_that_stands_out_from_what_may_be_there_and_from_the_page_is_in_no_doubt() {
        let page = Window::of(PAGE);
        let letter = place(100.0, 100.0, 8.0, 9.0);
        // Black, white, yellow and blue, by how far from white they are.
        let (black, white, blue) = ([1.0; 3], [0.0; 3], [1.0, 1.0, 0.0]);
        let inks = [BLACK, [0; 3], [0, 0, 102], [255, 255, 0]];
        let near = Area::of_box(Rect::new(90.0, 95.0, 140.0, 115.0));
        // It goes through the middle of the letter.
        let half = Area::of_box(Rect::new(90.0, 95.0, 104.1, 115.0));
        let over = |colour: [f64; 3]| Paint::Over(colour, 1.0);
        let may = |colour: [f64; 3]| over(colour).in_doubt();
        let doubts = |things: &[(&Area, Paint)]| {
            let mut grounds = Grounds::of(PAGE);
            for (area, paint) in things {
                grounds.paint(area, &page, *paint);
            }
            let below = |ink: [u8; 3]| grounds.below(&letter, ink, 1.0, |_| None);
            inks.map(|ink| below(ink).is_in_doubt)
        };
        let all = [true; 4];
        assert_eq!(doubts(&[(&near, may(YELLOW))]), [false, true, true, false]);
        assert_eq!(doubts(&[(&half, may(YELLOW))]), [false, true, true, false]);
        assert_eq!(doubts(&[(&near, may(white))]), [false; 4]);
        for unknown in [
            Paint::Over(YELLOW, 0.5),
            Paint::Unknown,
            Paint::Darker(YELLOW, 1.0),
        ] {
            assert_eq!(doubts(&[(&near, unknown.in_doubt())]), all);
        }
        // What is below it counts as well, and where nobody knows that, only the thing itself.
        let on = |below: Paint| doubts(&[(&near, below), (&near, may(YELLOW))]);
        assert_eq!(on(over(blue)), [false, false, true, true]);
        assert_eq!(on(Paint::Unknown), [false, false, true, false]);
        assert_eq!(on(may(YELLOW)), [false, true, true, false]);
        assert_eq!(on(may(blue)), all);
        // What is there for sure hides both, or leaves something of them, or makes them others.
        let more = |after: Paint| doubts(&[(&near, may(YELLOW)), (&half, after)]);
        for after in [over(YELLOW), over(blue), over(black), Paint::Unknown] {
            assert_eq!(more(after), [false, true, true, false]);
        }
        assert_eq!(more(Paint::Over(YELLOW, 0.5)), all);
        assert_eq!(more(Paint::Darker(YELLOW, 1.0)), all);
        let hidden = doubts(&[(&near, may(YELLOW)), (&near, over(blue))]);
        assert_eq!(hidden, [false; 4]);
        let round = Area::of(&Circle::new((104.0, 104.0), 0.4).to_path(0.01), false);
        let specks = [
            (&near, may(YELLOW)),
            (&round.expect("a speck"), Paint::Over(YELLOW, 0.5)),
        ];
        assert_eq!(doubts(&specks), [false, true, true, false]);
        // Of a page with very many such things only the first are known.
        let mut grounds = Grounds::of(PAGE);
        for nth in 0..200 {
            let paint = may([f64::from(nth) / 255.0, 1.0, 1.0]);
            let y = 700.0 - 3.0 * f64::from(nth);
            grounds.paint(
                &Area::of_box(Rect::new(300.0, y, 400.0, y + 3.0)),
                &page,
                paint,
            );
        }
        let is_known = |nth: f64| {
            let own = place(320.0, 700.5 - 3.0 * nth, 2.0, 2.0);
            !grounds.below(&own, [255, 0, 0], 1.0, |_| None).is_in_doubt
        };
        assert_eq!(
            [0.0, 63.0, 64.0, 199.0].map(is_known),
            [true, true, false, false]
        );
        assert_eq!(grounds.pairs.len(), MAX_PAIRS);
    }

    #[test]
    fn what_is_beside_the_page_changes_nothing() {
        let page = Window::of(PAGE.inflate(500.0, 500.0));
        for (x, y) in [
            (-50.0, 300.0),
            (650.0, 300.0),
            (300.0, -50.0),
            (300.0, 850.0),
        ] {
            let mut grounds = Grounds::of(PAGE);
            let area = Area::of_box(Rect::new(x - 20.0, y - 20.0, x + 20.0, y + 20.0));
            grounds.paint(&area, &page, Paint::Over(YELLOW, 1.0));
            assert!(grounds.colours.iter().all(|own| *own == 0), "{x} {y}");
        }
    }

    #[test]
    fn only_what_is_all_in_a_shape_and_in_the_window_is_filled() {
        let round: BezPath = Circle::new((200.0, 200.0), 30.0).to_path(0.01);
        let page = Window::of(PAGE);
        let mut grounds = Grounds::of(PAGE);
        let area = Area::of(&round, false).expect("a shape");
        grounds.paint(&area, &page, Paint::Over(YELLOW, 1.0));
        let colour = |grounds: &Grounds, x: f64, y: f64| {
            grounds.colours[grounds.cell_of(Point::new(x, y)).expect("on the page")]
        };
        for y in 0..80 {
            for x in 0..80 {
                let at = Point::new(160.0 + f64::from(x), 160.0 + f64::from(y));
                let off = (at - Point::new(200.0, 200.0)).hypot();
                let own = colour(&grounds, at.x, at.y);
                assert!(own == UNKNOWN || own == if off < 30.0 { 102 } else { 0 });
                assert!(own != UNKNOWN || (off - 30.0).abs() < 1.1, "{at:?}");
            }
        }
        // The same shape as a window, over a box.
        let mut grounds = Grounds::of(PAGE);
        let boxed = Area::of_box(Rect::new(100.0, 100.0, 200.0, 300.0));
        grounds.paint(
            &boxed,
            &page.within(area).expect("a window"),
            Paint::Over(YELLOW, 1.0),
        );
        assert_eq!(colour(&grounds, 190.0, 200.0), 102);
        assert_eq!(colour(&grounds, 210.0, 200.0), 0);
        assert_eq!(colour(&grounds, 150.0, 200.0), 0);
        assert_eq!(colour(&grounds, 170.2, 200.0), UNKNOWN);
    }

    #[test]
    fn a_cell_is_known_only_where_all_of_it_is_in_a_shape_or_none() {
        // Numbers that look like chance, the same each time.
        let mut seed = 7_u64;
        let mut number = |to: f64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 40) as f64 / f64::from(1 << 24) * to
        };
        let small = Rect::new(0.0, 0.0, 30.0, 24.0);
        let mut any = [0; 3];
        for nth in 0..300 {
            // Some go off the page, and some are two or three shapes in one.
            let mut shape = || {
                let mut path = BezPath::new();
                for corner in 0..3 + nth % 9 {
                    let at = (number(50.0) - 10.0, number(44.0) - 10.0);
                    if corner % 4 == 0 {
                        path.move_to(at);
                    } else {
                        path.line_to(at);
                    }
                }
                Area::of(&path, nth % 2 == 0).expect("a shape")
            };
            let (area, other) = (shape(), shape());
            let window = match nth % 3 {
                0 => Window::of(small),
                1 => Window::of(Rect::new(3.1, 2.2, 20.3, 21.4)),
                _ => Window::of(small).within(other).expect("a window"),
            };
            let mut grounds = Grounds::of(small);
            grounds.paint(&area, &window, Paint::Over(YELLOW, 1.0));
            let own = |x: usize, y: usize| match grounds.colours.get(y * grounds.wide + x) {
                Some(own) => *own,
                None => 0,
            };
            for (x, y) in (0..40).flat_map(|x| (0..32).map(move |y| (x, y))) {
                let at = |by_x: f64, by_y: f64| {
                    let point = Point::new((x as f64 + by_x) * 0.75, (y as f64 + by_y) * 0.75);
                    area.holds(point) && window.holds(point)
                };
                let some = [0.01, 0.3, 0.5, 0.7, 0.99];
                let mut all = some.iter().flat_map(|x| some.map(|y| at(*x, y)));
                let own = own(x, y);
                match own {
                    0 => assert!(!all.any(|is_in| is_in), "{nth}: {x} {y}"),
                    UNKNOWN => {}
                    _ => assert!(own == 102 && all.all(|is_in| is_in), "{nth}: {x} {y}"),
                }
                any[usize::from(own == 102) + 2 * usize::from(own == UNKNOWN)] += 1;
            }
        }
        // Each of the three, and not much of what nobody knows.
        assert!(
            any[0] > 100_000 && any[1] > 50_000 && any[2] < 130_000,
            "{any:?}"
        );
    }

    #[test]
    fn a_cell_that_pieces_of_a_line_fill_together_is_known() {
        let page = Rect::new(-30.0, 20.0, 15.0, 65.0);
        let mut seed = 7;
        let mut any = |most: f64| {
            seed += 1;
            (stir(seed) >> 11) as f64 / 2_f64.powi(53) * most
        };
        let (mut count, mut missed) = ([0; 3], 0);
        for nth in 0..24 {
            let point = [6.0, 30.0][nth % 2];
            let corners = [(); 4].map(|()| Point::new(any(point) - 20.0, any(point) + 30.0));
            let mut path = BezPath::new();
            path.move_to(corners[0]);
            match nth % 3 {
                0 => path.curve_to(corners[1], corners[2], corners[3]),
                _ => corners[1..].iter().for_each(|to| path.line_to(*to)),
            }
            let stroke = StrokeProps {
                line_width: 1.0 + any(40.0) as f32,
                line_join: [Join::Round, Join::Bevel][nth % 2],
                ..StrokeProps::default()
            };
            let line = wide::around(&path, &stroke, Affine::IDENTITY)
                .expect("a line")
                .sure;
            let mut grounds = Grounds::of(page);
            grounds.paint(&line, &Window::of(page), Paint::Over(YELLOW, 1.0));
            for (x, y) in (0..60).flat_map(|x| (0..60).map(move |y| (x, y))) {
                let own = grounds.colours[y * grounds.wide + x];
                let at = |by_x: f64, by_y: f64| {
                    page.origin() + Vec2::new((x as f64 + by_x) * 0.75, (y as f64 + by_y) * 0.75)
                };
                let some = [0.01, 0.3, 0.5, 0.7, 0.99];
                let points = some.iter().flat_map(|x| some.map(|y| at(*x, y)));
                let held = points.clone().filter(|point| line.holds(*point)).count();
                match own {
                    0 => assert_eq!(held, 0, "{nth}: {x} {y}"),
                    // Some may have a gap too narrow for these points.
                    UNKNOWN => {
                        let beside = [(0.4, 0.0), (-0.4, 0.0), (0.0, 0.4), (0.0, -0.4)];
                        let is_deep = |point: Point| {
                            let mut beside = beside.iter().map(|off| point + Vec2::from(*off));
                            beside.all(|point| line.holds(point))
                        };
                        missed += usize::from(held == 25 && points.clone().all(is_deep));
                    }
                    _ => {
                        assert!(own == 102 && held > 20, "{nth}: {x} {y} {held}");
                    }
                }
                count[usize::from(own == 102) + 2 * usize::from(own == UNKNOWN)] += 1;
            }
        }
        assert!(
            count[1] > 16_000 && count[2] < 7_000 && missed < 5,
            "{count:?} {missed}"
        );
    }

    #[test]
    fn thin_lines_side_by_side_leave_nothing_known() {
        let mut grounds = Grounds::of(PAGE);
        for nth in 0..12 {
            let y = 95.0 + 1.3 * f64::from(nth);
            let line = Area::of_line(Point::new(90.0, y), Point::new(140.0, y), 0.7);
            grounds.paint(&line, &Window::of(PAGE), Paint::Over([1.0; 3], 1.0));
        }
        let own = below(&grounds, &place(100.0, 100.0, 8.0, 1.0), BLACK);
        assert_ne!(own.0, Some([0; 3]));
        // What is drawn off the page changes nothing.
        let mut grounds = Grounds::of(PAGE);
        for off in [-900.0, 900.0] {
            let far = Area::of_box(Rect::new(off, off, off + 50.0, off + 50.0));
            grounds.paint(&far, &Window::of(PAGE), Paint::Over([1.0; 3], 1.0));
        }
        assert!(grounds.colours.iter().all(|own| *own == 0));
    }

    #[test]
    fn a_letter_on_other_letters_has_no_ground() {
        let mut grounds = Grounds::of(PAGE);
        grounds.letter(4, Rect::new(90.0, 90.0, 130.0, 130.0));
        let own = place(100.0, 100.0, 8.0, 9.0);
        assert_eq!(below(&grounds, &own, BLACK).0, None);
        // On its own copy it stands where that does.
        let itself = |nth| (nth == 4).then_some(Some([0; 3]));
        assert_eq!(grounds.below(&own, BLACK, 1.0, itself).colour, Some([0; 3]));
        let red = grounds.below(&own, BLACK, 1.0, |_| Some(Some([0, 255, 255])));
        assert_eq!((red.colour, red.alike), (Some([0, 255, 255]), 0));
        let black = grounds.below(&own, BLACK, 1.0, |_| Some(Some(BLACK)));
        assert_eq!((black.colour, black.alike), (Some(BLACK), Points::MAX));
        let unknown = grounds.below(&own, BLACK, 1.0, |_| Some(None));
        assert_eq!((unknown.colour, unknown.alike), (None, 0));
        // Something solid between them is the ground.
        let over = Area::of_box(Rect::new(80.0, 80.0, 140.0, 140.0));
        grounds.paint(&over, &Window::of(PAGE), Paint::Over([1.0; 3], 1.0));
        assert_eq!(below(&grounds, &own, BLACK).0, Some([255; 3]));
        // The one beside it only touches it.
        let mut grounds = Grounds::of(PAGE);
        grounds.letter(4, Rect::new(90.0, 100.0, 101.0, 109.0));
        assert_eq!(below(&grounds, &own, BLACK).0, Some([0; 3]));
    }
}
