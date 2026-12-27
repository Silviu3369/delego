//! What of a page is in sight (M10 T10.6; ADR-037, 7): the parts of it something may be drawn in,
//! and what is drawn over letters.
//!
//! A letter is looked at in nine points of its ink. One of which fewer than half are in sight
//! counts as not seen: that is an estimate, as ADR-037 says. Who writes a file knows where the nine
//! are, and could lay something between them or on them alone. So others are spread over the ink as
//! chance says at each reading (`super::spots`): where the two say opposite things, the file is
//! refused. Of some points nobody knows whether something hides them. They count for neither.

use super::spots::{Places, Spots};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::kurbo::{
    Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, QuadBez, Rect, Shape, Vec2,
};
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::rc::Rc;

/// The points of a letter that are in sight, a bit for each: first the nine, and then the spread.
pub type Points = u32;
/// How many there are of each.
pub const NINE: usize = 9;
const SPREAD: usize = 23;
pub const POINTS: usize = NINE + SPREAD;
/// All of the nine.
const OWN: Points = (1 << NINE) - 1;
/// All of them.
#[cfg(test)]
pub const ALL: Points = Points::MAX;
/// Of the spread points as many as are in sight, at least, of a letter that is seen, and at most of
/// one that is not: about a third and two thirds. A side, a line or a box over a letter, of which
/// the nine points see most or least, hardly ever gets there.
const FEWEST: u32 = 8;
const MOST: u32 = 15;
/// Of the nine as many as must see a letter for sure, unless more than half of the others do. That
/// is one less than say that it is seen: they see it if what nobody knows hides nothing.
const FEWEST_OF_NINE: u32 = 4;

pub fn is_seen(points: Points) -> bool {
    (points & OWN).count_ones() >= 5
}

/// Whether anyone can say if a letter is seen. `points` are in sight if what nobody knows hides
/// nothing, and of `unsure` nobody knows.
pub fn is_known(points: Points, unsure: Points) -> bool {
    let count = |points: Points| [points & OWN, points & !OWN].map(Points::count_ones);
    match is_seen(points) {
        true => {
            let [nine, others] = count(points & !unsure);
            let is_half = others as usize * 2 > SPREAD;
            // Whatever the nine say of it, enough of the others must see it.
            others >= FEWEST && (nine >= FEWEST_OF_NINE || is_half)
        }
        false => count(points)[1] <= MOST,
    }
}

/// A number that nobody can know before: another one each time, from what Windows gives the
/// process for its tables.
pub fn chance() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// Another number for each number, that says nothing about it.
pub fn stir(number: u64) -> u64 {
    let number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    number ^ (number >> 31)
}

/// Where a letter's shape stands on the page: a corner, and the two sides from there.
#[derive(Clone, Debug)]
pub struct Place {
    pub corner: Point,
    pub sides: [Vec2; 2],
    /// Where in it its points are. Without them it has none.
    pub spots: Option<Rc<Spots>>,
}

impl Place {
    /// Of a letter that draws nothing.
    pub const NOWHERE: Place = Place {
        corner: Point::ZERO,
        sides: [Vec2::ZERO; 2],
        spots: None,
    };

    pub fn is_nowhere(&self) -> bool {
        self.sides == [Vec2::ZERO; 2]
    }

    /// The points on its ink, numbered from 0: first the nine, and then the others.
    pub fn points(&self) -> impl Iterator<Item = (usize, Point)> {
        self.points_of(|own| &own.on_ink)
    }

    /// As many all over its room, for what has the very same ink.
    pub fn points_of_room(&self) -> impl Iterator<Item = (usize, Point)> {
        self.points_of(|own| &own.in_room)
    }

    fn points_of(&self, which: fn(&Spots) -> &Places) -> impl Iterator<Item = (usize, Point)> {
        let spots = self.spots.iter().flat_map(move |own| which(own).iter());
        spots.enumerate().map(|(nth, [along, up])| {
            let point = self.sides[0] * f64::from(*along) + self.sides[1] * f64::from(*up);
            (nth, self.corner + point)
        })
    }

    /// The middles of the nine equal parts of its room, whatever is drawn there.
    pub fn middles(&self) -> impl Iterator<Item = Point> {
        (0..NINE).map(|nth| {
            let [along, up] = [nth % 3, nth / 3].map(|third| (third as f64 + 0.5) / 3.0);
            self.corner + self.sides[0] * along + self.sides[1] * up
        })
    }

    /// Where it begins and ends along a line that goes this way.
    pub fn ends(&self, along: Vec2) -> (f64, f64) {
        let [one, two] = self.sides;
        let first = self.corner.to_vec2().dot(along);
        let corners = [one, two, one + two].map(|side| (self.corner + side).to_vec2().dot(along));
        let ends = |edge: fn(f64, f64) -> f64| corners.into_iter().fold(first, edge);
        (ends(f64::min), ends(f64::max))
    }

    /// The four sides, as a path.
    pub fn path(&self) -> BezPath {
        let [one, two] = self.sides;
        let mut path = BezPath::new();
        path.move_to(self.corner);
        for side in [one, one + two, two] {
            path.line_to(self.corner + side);
        }
        path.close_path();
        path
    }

    pub fn bounds(&self) -> Rect {
        let [one, two] = self.sides;
        let corners = [one, two, one + two].map(|side| self.corner + side);
        let first = Rect::from_points(self.corner, self.corner);
        corners
            .into_iter()
            .fold(first, |all, corner| all.union_pt(corner))
    }
}

/// Some part of the page.
#[derive(Clone)]
pub struct Area {
    pub bounds: Rect,
    /// What it is inside those bounds.
    is: Is,
}

#[derive(Clone)]
enum Is {
    /// All of it.
    Whole,
    Outline(Rc<Outline>),
    /// As far as this from a straight line.
    Near(Point, Point, f64),
    /// The same, and beside it.
    Beside(Point, Point, f64),
    Patches(Rc<Patches>),
}

/// What goes around an area.
pub enum Around<'a> {
    /// Its bounds.
    Box,
    /// These straight lines, and whether what they go around an even number of times is outside.
    Lines(Vec<(Point, Point)>, bool),
    Patches(&'a Patches),
}

/// Shapes without dents, which may lie over each other. An area is all that is in any of them.
pub struct Patches {
    /// From where they are named to the page.
    transform: Affine,
    corners: Vec<Point>,
    /// The bounds of each, and before which corner it ends.
    each: Vec<(Rect, usize)>,
}

/// The most corners of all patches of a shape.
pub const MAX_CORNERS: usize = 2_000_000;

impl Patches {
    pub fn on(transform: Affine) -> Patches {
        Patches {
            transform,
            corners: Vec::new(),
            each: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.each.is_empty()
    }

    /// A shape with these corners, one after the other.
    pub fn add(&mut self, corners: &[Point]) -> Read<()> {
        if self.corners.len() + corners.len() > MAX_CORNERS {
            return Err(refused(Why::TooLarge));
        }
        let mut corners = corners.iter().map(|corner| self.transform * *corner);
        let Some(first) = corners.next() else {
            return Ok(());
        };
        let before = self.corners.len();
        self.corners.push(first);
        self.corners.extend(corners);
        let own = &self.corners[before..];
        let start = Rect::from_points(first, first);
        let bounds = own.iter().fold(start, |all, corner| all.union_pt(*corner));
        match own.iter().all(|corner| corner.is_finite()) {
            true => self.each.push((bounds, self.corners.len())),
            false => self.corners.truncate(before),
        }
        Ok(())
    }

    /// Adds all shapes of another one, which stands as this one does.
    pub fn append(&mut self, mut other: Patches) {
        let before = self.corners.len();
        self.corners.append(&mut other.corners);
        let each = other.each.into_iter();
        (self.each).extend(each.map(|(bounds, end)| (bounds, before + end)));
    }

    fn iter(&self) -> impl Iterator<Item = Patch<'_>> {
        let begun = std::iter::once(0).chain(self.each.iter().map(|(_, end)| *end));
        let each = self.each.iter().zip(begun);
        each.map(|((bounds, end), from)| Patch {
            bounds: *bounds,
            corners: &self.corners[from..*end],
        })
    }
}

impl<'a> IntoIterator for &'a Patches {
    type Item = Patch<'a>;
    type IntoIter = Box<dyn Iterator<Item = Patch<'a>> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// One shape without dents.
pub struct Patch<'a> {
    pub bounds: Rect,
    corners: &'a [Point],
}

impl Patch<'_> {
    fn lines(&self) -> impl Iterator<Item = Line> {
        let mut from = self.corners.last().copied().unwrap_or_default();
        self.corners.iter().map(move |to| Line {
            from: std::mem::replace(&mut from, *to),
            to: *to,
        })
    }

    fn holds(&self, point: Point) -> bool {
        let (mut left, mut right) = (false, false);
        for line in self.lines() {
            let side = (line.to - line.from).cross(point - line.from);
            left |= side > 0.0;
            right |= side < 0.0;
        }
        self.bounds.contains(point) && !(left && right)
    }

    /// From where to where it goes between two heights, or at one.
    pub fn across(&self, low: f64, high: f64) -> Option<(f64, f64)> {
        let mut own: Option<(f64, f64)> = None;
        for line in self.lines() {
            let (down, up) = match line.from.y <= line.to.y {
                true => (line.from, line.to),
                false => (line.to, line.from),
            };
            if up.y < low || down.y > high {
                continue;
            }
            let at = |height: f64| {
                let part = (height.clamp(down.y, up.y) - down.y) / (up.y - down.y);
                down.x + part * (up.x - down.x)
            };
            let ends = match up.y > down.y {
                true => [at(low), at(high)],
                false => [down.x, up.x],
            };
            for x in ends {
                let (from, to) = own.unwrap_or((x, x));
                own = Some((from.min(x), to.max(x)));
            }
        }
        own
    }
}

struct Outline {
    lines: Vec<Line>,
    is_even_odd: bool,
}

/// How far from a curve the straight lines may be that stand for it, in points.
const TOLERANCE: f64 = 0.05;
/// The most lines that stand for one curve, and for a whole outline or for all those of a window.
const MAX_OF_CURVE: f64 = 2_000.0;
const MAX_LINES: usize = 2_000_000;
/// The most pieces of a shape, or of all shapes of a letter, on the heights where it is looked at.
pub const MAX_PIECES: usize = 2_000_000;

impl Area {
    pub fn of(path: &BezPath, is_even_odd: bool) -> Read<Area> {
        let bounds = path.bounding_box();
        if !bounds.is_finite() {
            return Ok(Area::nothing());
        }
        if is_a_box(path) {
            return Ok(Area::of_box(bounds));
        }
        let lines = straight(path)?;
        let outline = Outline { lines, is_even_odd };
        Ok(Area {
            bounds,
            is: Is::Outline(Rc::new(outline)),
        })
    }

    pub fn of_box(bounds: Rect) -> Area {
        Area {
            bounds,
            is: Is::Whole,
        }
    }

    /// A straight line, and what is no further from it than this.
    pub fn of_line(from: Point, to: Point, half: f64) -> Area {
        Area {
            bounds: Rect::from_points(from, to).inflate(half, half),
            is: Is::Near(from, to, half),
        }
    }

    /// The same, but for what is before its beginning or after its end.
    pub fn of_stretch(from: Point, to: Point, half: f64) -> Area {
        Area {
            is: Is::Beside(from, to, half),
            ..Area::of_line(from, to, half)
        }
    }

    pub fn of_patches(patches: Patches) -> Area {
        let bounds = patches.each.iter().map(|(bounds, _)| *bounds);
        let Some(bounds) = bounds.reduce(|all, own| all.union(own)) else {
            return Area::nothing();
        };
        let is_at_its_corners = |own: &Point| {
            [bounds.x0, bounds.x1].contains(&own.x) && [bounds.y0, bounds.y1].contains(&own.y)
        };
        if patches.each.len() == 1
            && patches.corners.len() == 4
            && patches.corners.iter().all(is_at_its_corners)
        {
            return Area::of_box(bounds);
        }
        Area {
            bounds,
            is: Is::Patches(Rc::new(patches)),
        }
    }

    pub fn nothing() -> Area {
        Area::of_box(Rect::ZERO)
    }

    pub fn holds(&self, point: Point) -> bool {
        self.bounds.contains(point)
            && match &self.is {
                Is::Whole => true,
                Is::Outline(own) => own.holds(point),
                Is::Near(from, to, half) => {
                    let line = Line {
                        from: *from,
                        to: *to,
                    };
                    line.is_near(point, *half)
                }
                Is::Beside(from, to, half) => {
                    let (line, off) = (*to - *from, point - *from);
                    (0.0..line.hypot2()).contains(&off.dot(line))
                        && off.cross(line).abs() <= half * line.hypot()
                }
                Is::Patches(own) => {
                    let mut near = own.iter().filter(|patch| patch.bounds.contains(point));
                    near.any(|patch| patch.holds(point))
                }
            }
    }

    /// Whether a point is in it, or no further from it than this.
    pub fn is_near(&self, point: Point, off: f64) -> bool {
        if off <= 0.0 {
            return self.holds(point);
        }
        self.bounds.inflate(off, off).contains(point)
            && match &self.is {
                Is::Whole => true,
                Is::Outline(own) => {
                    own.holds(point) || own.lines.iter().any(|line| line.is_near(point, off))
                }
                Is::Near(from, to, half) | Is::Beside(from, to, half) => {
                    let line = Line {
                        from: *from,
                        to: *to,
                    };
                    line.is_near(point, half + off)
                }
                Is::Patches(own) => {
                    let is_near = |patch: &Patch| patch.bounds.inflate(off, off).contains(point);
                    own.iter().filter(is_near).any(|patch| {
                        patch.holds(point) || patch.lines().any(|line| line.is_near(point, off))
                    })
                }
            }
    }

    pub fn around(&self) -> Around<'_> {
        match &self.is {
            Is::Whole => Around::Box,
            Is::Outline(own) => {
                let lines = own.lines.iter().map(|line| (line.from, line.to));
                Around::Lines(lines.collect(), own.is_even_odd)
            }
            Is::Patches(own) => Around::Patches(own),
            Is::Near(from, to, half) | Is::Beside(from, to, half) => {
                let long = *to - *from;
                let way = match long.hypot() > 0.0 {
                    true => long / long.hypot(),
                    false => Vec2::new(1.0, 0.0),
                };
                let ends = match &self.is {
                    Is::Near(..) => way * *half,
                    _ => Vec2::ZERO,
                };
                let across = Vec2::new(-way.y, way.x) * *half;
                let corners = [
                    *from - ends - across,
                    *to + ends - across,
                    *to + ends + across,
                    *from - ends + across,
                ];
                let lines = (0..4).map(|nth| (corners[nth], corners[(nth + 1) % 4]));
                Around::Lines(lines.collect(), false)
            }
        }
    }

    /// Whether it is a box that stands straight.
    pub fn is_box(&self) -> bool {
        matches!(self.is, Is::Whole)
    }

    /// How many pieces it is made of that lie over each other.
    pub fn pieces(&self) -> usize {
        match &self.is {
            Is::Patches(own) => own.each.len(),
            Is::Whole | Is::Outline(_) | Is::Near(..) | Is::Beside(..) => 0,
        }
    }

    /// What of its pieces is in this box or touches it, when it is made of some.
    pub fn part(&self, room: Rect) -> Option<Area> {
        let Is::Patches(own) = &self.is else {
            return None;
        };
        let is_near = |patch: &Patch| {
            let own = patch.bounds;
            own.x0 <= room.x1 && room.x0 <= own.x1 && own.y0 <= room.y1 && room.y0 <= own.y1
        };
        let mut part = Patches::on(Affine::IDENTITY);
        for patch in own.iter().filter(is_near) {
            part.corners.extend(patch.corners);
            part.each.push((patch.bounds, part.corners.len()));
        }
        Some(Area {
            bounds: self.bounds,
            is: Is::Patches(Rc::new(part)),
        })
    }

    /// How many steps it takes to ask whether a point is in it.
    pub fn steps(&self) -> usize {
        match &self.is {
            Is::Outline(own) => 1 + own.lines.len(),
            Is::Patches(own) => 1 + own.each.len() + own.corners.len(),
            Is::Whole | Is::Near(..) | Is::Beside(..) => 1,
        }
    }
}

/// The number of a height, and from where to where something is in it.
pub type Piece = (usize, f64, f64);

impl Area {
    /// What of these heights, which go from the bottom up, is in a filled path: the number of the
    /// height, and from where to where. Also how many steps it took.
    pub fn pieces_of(
        path: &BezPath,
        is_even_odd: bool,
        heights: &[f64],
    ) -> Read<(Vec<Piece>, usize)> {
        let lines = straight(path)?;
        let mut passes: Vec<(usize, f64, i32)> = Vec::new();
        for line in &lines {
            let (low, high) = (line.from.y.min(line.to.y), line.from.y.max(line.to.y));
            let first = heights.partition_point(|height| *height < low);
            for (nth, height) in heights.iter().enumerate().skip(first) {
                if *height >= high {
                    break;
                }
                if passes.len() >= MAX_PIECES {
                    return Err(refused(Why::TooLarge));
                }
                let (at, way) = line.at(*height);
                passes.push((nth, at, way));
            }
        }
        passes.sort_by(|one, two| one.0.cmp(&two.0).then(one.1.total_cmp(&two.1)));
        let mut pieces = Vec::new();
        let mut around = 0;
        for (nth, pass) in passes.iter().enumerate() {
            around += pass.2;
            let is_in = if is_even_odd {
                around % 2 != 0
            } else {
                around != 0
            };
            match passes.get(nth + 1) {
                Some(next) if is_in && next.0 == pass.0 && next.1 > pass.1 => {
                    pieces.push((pass.0, pass.1, next.1));
                }
                Some(next) if next.0 != pass.0 => around = 0,
                _ => {}
            }
        }
        Ok((pieces, lines.len() + passes.len()))
    }
}

impl Outline {
    fn holds(&self, point: Point) -> bool {
        let around: i32 = self.lines.iter().map(|line| line.passes(point)).sum();
        match self.is_even_odd {
            true => around % 2 != 0,
            false => around != 0,
        }
    }
}

/// A straight piece of an outline.
struct Line {
    from: Point,
    to: Point,
}

impl Line {
    /// Where it is at a height that it passes, and whether it goes up (1) or down (-1).
    fn at(&self, height: f64) -> (f64, i32) {
        let (low, high, way) = match self.from.y <= self.to.y {
            true => (self.from, self.to, 1),
            false => (self.to, self.from, -1),
        };
        let part = (height - low.y) / (high.y - low.y);
        (low.x + part * (high.x - low.x), way)
    }

    /// Whether it passes on the right of a point, going up (1) or down (-1).
    fn passes(&self, point: Point) -> i32 {
        // One that lies flat passes on no side.
        if point.y < self.from.y.min(self.to.y) || point.y >= self.from.y.max(self.to.y) {
            return 0;
        }
        let (at, way) = self.at(point.y);
        if at > point.x { way } else { 0 }
    }

    fn is_near(&self, point: Point, off: f64) -> bool {
        let (line, from) = (self.to - self.from, point - self.from);
        let part = (from.dot(line) / line.hypot2().max(1e-12)).clamp(0.0, 1.0);
        (from - line * part).hypot2() <= off * off
    }
}

/// An outline as straight lines, each of its rounds closed.
fn straight(path: &BezPath) -> Read<Vec<Line>> {
    let mut lines = Vec::new();
    let (mut begun, mut from) = (Point::ZERO, Point::ZERO);
    let mut add = |from: Point, to: Point| {
        if lines.len() >= MAX_LINES {
            return Err(refused(Why::TooLarge));
        }
        if from != to {
            lines.push(Line { from, to });
        }
        Ok(())
    };
    // `bend` is the most a curve turns from a straight line at any place of it.
    let mut curve = |from: Point, bend: f64, at: &dyn Fn(f64) -> Point| {
        let count = (bend / (8.0 * TOLERANCE)).sqrt().ceil().max(1.0);
        if count > MAX_OF_CURVE {
            return Err(refused(Why::TooLarge));
        }
        let mut before = from;
        for nth in 1..=count as usize {
            let next = at(nth as f64 / count);
            add(before, next)?;
            before = next;
        }
        Ok(())
    };
    for part in path.elements() {
        match *part {
            PathEl::MoveTo(to) => {
                curve(from, 0.0, &|_| begun)?;
                (begun, from) = (to, to);
            }
            PathEl::LineTo(to) => {
                curve(from, 0.0, &|_| to)?;
                from = to;
            }
            PathEl::QuadTo(mid, to) => {
                let bend = turn(from, mid, to) * 2.0;
                curve(from, bend, &|at| QuadBez::new(from, mid, to).eval(at))?;
                from = to;
            }
            PathEl::CurveTo(one, two, to) => {
                let bend = turn(from, one, two).max(turn(one, two, to)) * 6.0;
                curve(from, bend, &|at| CubicBez::new(from, one, two, to).eval(at))?;
                from = to;
            }
            PathEl::ClosePath => {
                curve(from, 0.0, &|_| begun)?;
                from = begun;
            }
        }
    }
    curve(from, 0.0, &|_| begun)?;
    Ok(lines)
}

/// How far three points are from standing in one line, one as far from the next as the other.
fn turn(a: Point, b: Point, c: Point) -> f64 {
    (a.to_vec2() - 2.0 * b.to_vec2() + c.to_vec2()).hypot()
}

/// Whether a path is one box that stands straight.
pub fn is_a_box(path: &BezPath) -> bool {
    let mut corners = Vec::with_capacity(5);
    for (nth, part) in path.elements().iter().enumerate() {
        match part {
            PathEl::MoveTo(point) if nth == 0 => corners.push(*point),
            PathEl::LineTo(point) if corners.len() < 5 => corners.push(*point),
            PathEl::ClosePath => {}
            _ => return false,
        }
    }
    if corners.len() == 5 && corners[4] == corners[0] {
        corners.pop();
    }
    let [a, b, c, d] = corners[..] else {
        return false;
    };
    let lies = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let stands = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    lies || stands
}

/// The parts of the page that something may be drawn in: all of them together.
#[derive(Clone)]
pub struct Window {
    pub bounds: Rect,
    /// Those that are no boxes, from the last one on.
    others: Option<Rc<Others>>,
}

struct Others {
    area: Area,
    /// Of how many lines it is, with those before it.
    lines: usize,
    before: Option<Rc<Others>>,
}

impl Window {
    pub fn of(bounds: Rect) -> Window {
        Window {
            bounds,
            others: None,
        }
    }

    /// The same, but for what is outside this area.
    pub fn within(&self, area: Area) -> Read<Window> {
        let bounds = common(self.bounds, area.bounds);
        let own = match &area.is {
            Is::Whole => {
                return Ok(Window {
                    bounds,
                    others: self.others.clone(),
                });
            }
            Is::Outline(outline) => outline.lines.len(),
            Is::Patches(own) => own.each.len(),
            Is::Near(..) | Is::Beside(..) => 1,
        };
        let lines = own + self.others.as_ref().map_or(0, |others| others.lines);
        if lines > MAX_LINES {
            return Err(refused(Why::TooLarge));
        }
        let others = Some(Rc::new(Others {
            area,
            lines,
            before: self.others.clone(),
        }));
        Ok(Window { bounds, others })
    }

    /// Those of its parts that are no boxes.
    pub fn others(&self) -> impl Iterator<Item = &Area> {
        let mut next = self.others.as_deref();
        std::iter::from_fn(move || {
            let own = next?;
            next = own.before.as_deref();
            Some(&own.area)
        })
    }

    pub fn holds(&self, point: Point) -> bool {
        self.bounds.contains(point) && self.others().all(|area| area.holds(point))
    }

    /// Whether a point is in it, or no further from each part of it than this.
    pub fn is_near(&self, point: Point, off: f64) -> bool {
        self.bounds.inflate(off, off).contains(point)
            && self.others().all(|area| area.is_near(point, off))
    }

    /// How many steps it takes to ask about a point.
    pub fn steps(&self) -> usize {
        1 + self.others().map(Area::steps).sum::<usize>()
    }
}

/// What two boxes have in common, which is nothing when they are apart.
pub fn common(one: Rect, other: Rect) -> Rect {
    let both = one.intersect(other);
    match both.is_finite() {
        true => both,
        false => Rect::ZERO,
    }
}

/// Which letters stand near a place of the page.
#[derive(Default)]
pub struct Near {
    cells: HashMap<(i32, i32), Vec<Listed>>,
    /// Letters too large to be listed by where they stand.
    large: Vec<Listed>,
}

/// A letter, and the box around its points.
#[derive(Clone, Copy)]
struct Listed {
    letter: u32,
    bounds: [f32; 4],
}

impl Listed {
    fn meets(&self, [x0, y0, x1, y1]: [f32; 4]) -> bool {
        let own = self.bounds;
        own[0] <= x1 && x0 <= own[2] && own[1] <= y1 && y0 <= own[3]
    }
}

/// A box in smaller numbers, and never a smaller box.
fn rough(bounds: Rect) -> [f32; 4] {
    [
        (bounds.x0 as f32).next_down(),
        (bounds.y0 as f32).next_down(),
        (bounds.x1 as f32).next_up(),
        (bounds.y1 as f32).next_up(),
    ]
}

/// The side of a cell, in points.
const CELL: f64 = 36.0;
/// The most cells one letter is listed in.
const MAX_CELLS: i64 = 64;

/// From which cell to which a box goes, both ways.
fn cells_of(bounds: Rect) -> [i32; 4] {
    [bounds.x0, bounds.x1, bounds.y0, bounds.y1].map(|at| (at / CELL).floor() as i32)
}

fn count_of(cells: [i32; 4]) -> i64 {
    let [left, right, low, high] = cells.map(i64::from);
    (right - left + 1)
        .max(0)
        .saturating_mul((high - low + 1).max(0))
}

impl Near {
    pub fn add(&mut self, letter: u32, place: &Place) {
        // Those of its room as well, which what has its own ink is held against.
        let all = place.points().chain(place.points_of_room());
        let mut points = all.map(|(_, point)| point);
        let first = points.next().unwrap_or(place.corner);
        let bounds = points.fold(Rect::from_points(first, first), |all, point| {
            all.union_pt(point)
        });
        let listed = Listed {
            letter,
            bounds: rough(bounds),
        };
        let cells = cells_of(bounds);
        if count_of(cells) > MAX_CELLS {
            self.large.push(listed);
            return;
        }
        let [left, right, low, high] = cells;
        for x in left..=right {
            for y in low..=high {
                self.cells.entry((x, y)).or_default().push(listed);
            }
        }
    }

    /// Asks about each letter that has a point within these bounds, and forgets those that `keep`
    /// says are not to be asked about again. A letter may be asked about more than once. Gives how
    /// many were looked at.
    pub fn visit(&mut self, bounds: Rect, mut keep: impl FnMut(u32) -> bool) -> usize {
        let within = rough(bounds);
        let mut looks = 1;
        let mut look = |letters: &mut Vec<Listed>| {
            looks += letters.len();
            letters.retain(|own| !own.meets(within) || keep(own.letter));
        };
        look(&mut self.large);
        let cells = cells_of(bounds);
        let [left, right, low, high] = cells;
        if count_of(cells) > self.cells.len() as i64 {
            for ((x, y), letters) in &mut self.cells {
                if (left..=right).contains(x) && (low..=high).contains(y) {
                    look(letters);
                }
            }
            return looks;
        }
        for x in left..=right {
            for y in low..=high {
                if let Some(letters) = self.cells.get_mut(&(x, y)) {
                    look(letters);
                }
            }
        }
        looks
    }
}

#[cfg(test)]
mod tests {
    use super::super::spots::{Chance, Drawn};
    use super::*;
    use hayro_interpret::kurbo::Circle;

    /// A letter whose ink fills its room.
    fn place_of(corner: Point, wide: f64, high: f64, seed: u64) -> Place {
        let room = Rect::new(0.0, 0.0, 1.0, 1.0);
        let spots = Drawn::Room.spots(room, &mut Chance::of(seed));
        Place {
            corner,
            sides: [Vec2::new(wide, 0.0), Vec2::new(0.0, high)],
            spots: Some(spots.expect("places").0),
        }
    }

    fn place(x: f64, y: f64) -> Place {
        place_of(Point::new(x, y), 6.0, 9.0, 7)
    }

    fn seen(window: &Window, place: Place) -> Points {
        let held = place.points().filter(|(_, point)| window.holds(*point));
        held.map(|(nth, _)| 1 << nth).sum()
    }

    /// Each is kept as long as the ones inside it are, and together they would fill the memory.
    #[test]
    fn windows_in_one_another_are_of_so_many_lines_at_most() {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        for nth in 0..MAX_LINES / 5 {
            path.line_to((90.0, 10.0 + (nth % 80) as f64));
            path.line_to((10.0, 90.0));
        }
        let area = Area::of(&path, false).expect("an area");
        let mut window = Window::of(Rect::new(0.0, 0.0, 100.0, 100.0));
        for _ in 0..2 {
            window = window.within(area.clone()).expect("a window");
        }
        let refusal = window.within(area).err().expect("too many lines");
        assert_eq!(refusal.why, Why::TooLarge);
        // One that is a box is none of them.
        let boxed = Area::of_box(Rect::new(0.0, 0.0, 50.0, 50.0));
        assert!(window.within(boxed).is_ok());
    }

    #[test]
    fn what_of_a_height_is_in_a_shape_is_known_from_side_to_side() {
        let mut two = Rect::new(10.0, 0.0, 20.0, 30.0).to_path(0.1);
        two.extend(Rect::new(15.0, 0.0, 40.0, 10.0).to_path(0.1));
        two.extend(Rect::new(60.0, 0.0, 65.0, 10.0).to_path(0.1));
        let pieces = |is_even_odd| {
            let (pieces, _) =
                Area::pieces_of(&two, is_even_odd, &[-1.0, 5.0, 20.0, 31.0]).expect("a few lines");
            let long = |nth| {
                let own = pieces.iter().filter(|(height, ..)| *height == nth);
                own.map(|(_, from, to)| to - from).sum::<f64>()
            };
            [long(0), long(1), long(2), long(3)]
        };
        assert_eq!(pieces(false), [0.0, 35.0, 10.0, 0.0]);
        assert_eq!(pieces(true), [0.0, 30.0, 10.0, 0.0]);
    }

    #[test]
    fn a_shape_is_near_as_far_as_is_asked() {
        let area = Area::of(&Circle::new((50.0, 50.0), 20.0).to_path(0.01), false).expect("lines");
        let is_near = |x: f64, y: f64| area.is_near(Point::new(x, y), 0.75);
        assert!(is_near(50.0, 50.0) && is_near(70.7, 50.0) && is_near(50.0, 29.3));
        assert!(!is_near(70.8, 50.0) && !is_near(50.0, 29.2) && !is_near(65.0, 65.0));
        let line = Area::of_line(Point::new(0.0, 0.0), Point::new(30.0, 40.0), 0.5);
        // Beside the middle of it, off by a little less and a little more.
        let beside = |off: f64| Point::new(15.0 - 0.8 * off, 20.0 + 0.6 * off);
        assert!(line.is_near(beside(1.2), 0.75) && !line.is_near(beside(1.3), 0.75));
        assert!(line.holds(beside(0.4)) && !line.holds(beside(0.6)));
    }

    #[test]
    fn a_part_of_many_pieces_holds_what_all_of_them_hold_there() {
        let mut own = Patches::on(Affine::translate((100.0, 0.0)));
        for nth in 0..50 {
            let left = f64::from(nth) * 10.0;
            let corners = [(left, 0.0), (left + 12.0, 0.0), (left + 6.0, 9.0)];
            own.add(&corners.map(Point::from)).expect("room");
        }
        let all = Area::of_patches(own);
        assert_eq!(all.pieces(), 50);
        let room = Rect::new(148.0, 2.0, 152.0, 4.0);
        let part = all.part(room).expect("made of pieces");
        assert_eq!((part.pieces(), part.steps()), (2, 1 + 2 + 6));
        assert_eq!(part.bounds, all.bounds);
        for (along, up) in (0..=8).flat_map(|along| (0..=4).map(move |up| (along, up))) {
            let at = Point::new(148.0 + f64::from(along) / 2.0, 2.0 + f64::from(up) / 2.0);
            assert_eq!(part.holds(at), all.holds(at), "{at}");
        }
        // One that only touches it is there too.
        assert_eq!(
            all.part(Rect::new(50.0, 0.0, 100.0, 1.0))
                .map(|own| own.pieces()),
            Some(1)
        );
        assert_eq!(
            all.part(Rect::new(50.0, 0.0, 99.0, 1.0))
                .map(|own| own.pieces()),
            Some(0)
        );
        assert!(Area::of_box(room).part(room).is_none());
    }

    #[test]
    fn a_letter_cut_by_a_side_is_seen_when_most_of_it_is() {
        let page = Window::of(Rect::new(0.0, 0.0, 100.0, 100.0));
        assert_eq!(seen(&page, place(10.0, 10.0)), ALL);
        assert!(
            is_seen(seen(&page, place(96.0, 10.0))),
            "two of three columns"
        );
        assert!(!is_seen(seen(&page, place(98.0, 10.0))), "one of three");
        assert_eq!(seen(&page, place(-10.0, 10.0)), 0);
    }

    /// Which points of a letter 1 wide and 1 high what is laid over it leaves in sight.
    fn left_by(seed: u64, hides: impl Fn(Point) -> bool) -> Points {
        let own = place_of(Point::ZERO, 1.0, 1.0, seed);
        let points = own.points().filter(|(_, point)| !hides(*point));
        points.map(|(nth, _)| 1 << nth).sum()
    }

    /// Numbers from 0 to 1, as if by chance and always the same.
    fn numbers(from: u64) -> impl Iterator<Item = f64> {
        (0..).map(move |nth| stir(from * 1_000 + nth) as f64 / 2_f64.powi(64))
    }

    #[test]
    fn the_points_of_a_letter_say_the_same_of_whatever_is_not_laid_on_them() {
        let mut others = 0;
        for nth in 0..10_000_u64 {
            let mut by = numbers(nth);
            let mut between = |from: f64, to: f64| from + (to - from) * by.next().expect("one");
            // A line of any width that goes any way, half of them level; one side of it is a side.
            let turn = match nth % 4 {
                0 | 1 => 0.0,
                2 => std::f64::consts::FRAC_PI_2,
                _ => between(0.0, std::f64::consts::PI),
            };
            let (way, off, wide) = (
                Vec2::from_angle(turn),
                between(-0.7, 1.4),
                between(0.0, 1.5),
            );
            let line = |point: Point| (off..off + wide).contains(&point.to_vec2().dot(way));
            let at = Point::new(between(-0.5, 1.0), between(-0.5, 1.0));
            let area = Rect::from_origin_size(at, (between(0.0, 1.5), between(0.0, 1.5)));
            let is_a_side = |point: Point| point.to_vec2().dot(way) > off;
            assert!(is_known(left_by(nth, is_a_side), 0), "{nth}");
            others += [
                left_by(nth, line),
                left_by(nth, |point| area.contains(point)),
            ]
            .into_iter()
            .filter(|points| !is_known(*points, 0))
            .count();
        }
        assert!(others <= 40, "{others} of 20000");
    }

    #[test]
    fn what_nobody_knows_counts_for_neither() {
        // So many of the nine, and so many of the others.
        let some = |own: usize, spread: usize| ((1 << own) - 1) | ((1 << spread) - 1) << NINE;
        let all = some(9, 23);
        for (points, unsure, is_told) in [
            (all, 0, true),
            (0, 0, true),
            (OWN, 0, false),
            (!OWN, 0, false),
            (some(5, 8), 0, true),
            (some(5, 7), 0, false),
            (some(4, 15), 0, true),
            (some(4, 16), 0, false),
            // Nothing is known of the others, or of the nine.
            (all, !OWN, false),
            (all, OWN, true),
            (all, all ^ some(4, 8), true),
            (all, all ^ some(3, 11), false),
            (all, all ^ some(3, 12), true),
            (all, all, false),
            (all, all ^ some(9, 7), false),
            // It is not seen, whatever hides the rest of it.
            (some(4, 10), some(4, 10), true),
        ] {
            assert_eq!(is_known(points, unsure), is_told, "{points:b} {unsure:b}");
        }
    }

    #[test]
    fn what_leaves_little_but_the_nine_points_is_found_out() {
        let mut passed = 0;
        for nth in 0..3_000_u64 {
            for slit in [0.001, 0.01, 0.02, 0.03] {
                let is_free = |part: f64| {
                    let middles = [1.0, 3.0, 5.0].map(|sixth| sixth / 6.0);
                    middles.iter().any(|own| (part - own).abs() < slit / 2.0)
                };
                for points in [
                    left_by(nth, |point| !is_free(point.x)),
                    left_by(nth, |point| !is_free(point.y)),
                    left_by(nth, |point| !(is_free(point.x) && is_free(point.y))),
                ] {
                    passed += usize::from(is_seen(points) && is_known(points, 0));
                }
            }
            // Slits as far apart as anyone likes, and narrow ones at the nine.
            let step = 0.02 + 0.2 * numbers(nth).next().expect("one");
            for open in [0.03, 0.06] {
                let hides = |point: Point| {
                    let is_at_nine = [1.0, 3.0, 5.0]
                        .iter()
                        .any(|own| (point.x - own / 6.0).abs() < 0.005);
                    (point.x / step).fract() > open && !is_at_nine
                };
                let points = left_by(nth, hides);
                passed += usize::from(is_seen(points) && is_known(points, 0));
            }
        }
        assert!(passed <= 10, "{passed} of 42000");
        assert_ne!(chance(), chance());
    }

    #[test]
    fn what_is_near_an_area_is_no_further_from_it_than_that() {
        let page = Rect::new(10.0, 10.0, 60.0, 10.5);
        let leaning = |path: &[(f64, f64)]| {
            let mut own = BezPath::new();
            own.move_to(path[0]);
            path[1..].iter().for_each(|point| own.line_to(*point));
            Area::of(&own, false).expect("an area")
        };
        let level = leaning(&[(10.0, 10.0), (60.0, 10.0), (60.0, 10.5), (35.0, 10.5)]);
        let line = Area::of_line(Point::new(10.0, 10.25), Point::new(60.0, 10.25), 0.25);
        let stretch = Area::of_stretch(Point::new(10.0, 10.25), Point::new(60.0, 10.25), 0.25);
        for own in [Area::of_box(page), level, line, stretch] {
            for (down, is_near) in [(0.1, true), (0.7, true), (0.8, false)] {
                let point = Point::new(50.0, 10.0 - down);
                assert_eq!(own.is_near(point, 0.75), is_near, "{point:?}");
                assert!(!own.is_near(point, 0.0) && !own.holds(point));
            }
            assert!(
                own.holds(Point::new(50.0, 10.25)) && own.is_near(Point::new(50.0, 10.25), 0.0)
            );
        }
        let round = Circle::new((30.0, 10.0), 5.0).to_path(0.01);
        let window = Window::of(page)
            .within(Area::of(&round, false).expect("an area"))
            .expect("a window");
        assert!(window.holds(Point::new(30.0, 10.2)));
        for (x, y, is_near) in [(30.0, 9.5, true), (35.5, 10.2, true), (36.0, 10.2, false)] {
            assert!(!window.holds(Point::new(x, y)));
            assert_eq!(window.is_near(Point::new(x, y), 0.75), is_near, "{x} {y}");
        }
    }

    #[test]
    fn an_area_is_what_its_outline_says() {
        let area = |path: &BezPath, rule| Area::of(path, rule).expect("an area");
        let line = |points: &[(f64, f64)]| {
            let mut path = BezPath::new();
            path.move_to(points[0]);
            points[1..].iter().for_each(|point| path.line_to(*point));
            path.close_path();
            path
        };
        let straight = line(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0), (0.0, 50.0)]);
        assert!(is_a_box(&straight) && matches!(area(&straight, false).is, Is::Whole));
        let leaning = area(
            &line(&[(0.0, 0.0), (50.0, 10.0), (50.0, 50.0), (0.0, 50.0)]),
            false,
        );
        assert!(matches!(leaning.is, Is::Outline(_)) && !leaning.holds(Point::new(45.0, 5.0)));
        assert!(leaning.holds(Point::new(5.0, 5.0)));
        // A box in a box is a hole by one rule, and none by the other.
        let mut two = line(&[(0.0, 0.0), (50.0, 0.0), (50.0, 50.0), (0.0, 50.0)]);
        two.extend(line(&[
            (10.0, 10.0),
            (40.0, 10.0),
            (40.0, 40.0),
            (10.0, 40.0),
        ]));
        let hole = Point::new(25.0, 25.0);
        assert!(!area(&two, true).holds(hole));
        assert!(area(&two, false).holds(hole));
        let window = Window::of(Rect::new(0.0, 0.0, 100.0, 100.0))
            .within(area(&two, true))
            .expect("a window");
        assert!(!window.holds(hole) && window.holds(Point::new(5.0, 5.0)));
        // A curve is held as the lines that stand for it, and each of them counts.
        let round = area(&Circle::new((50.0, 50.0), 40.0).to_path(0.01), false);
        for (at, is_in) in [(9.0, false), (11.0, true), (89.0, true), (91.0, false)] {
            assert_eq!(round.holds(Point::new(at, 50.0)), is_in, "{at}");
            assert_eq!(round.holds(Point::new(50.0, at)), is_in, "{at}");
        }
        assert!((20..100).contains(&round.steps()), "{}", round.steps());
        // A round that is not closed is, as it is filled.
        let mut open = BezPath::new();
        open.move_to((0.0, 0.0));
        open.line_to((50.0, 10.0));
        open.line_to((0.0, 50.0));
        assert!(area(&open, false).holds(Point::new(1.0, 20.0)));
        let mut endless = BezPath::new();
        endless.move_to((0.0, 0.0));
        endless.curve_to((1e9, 0.0), (-1e9, 1e9), (0.0, 1e9));
        assert!(Area::of(&endless, false).is_err());
    }

    #[test]
    fn the_outline_of_a_line_goes_around_the_line() {
        for turn in 0..12 {
            let way = Vec2::from_angle(f64::from(turn) * 0.55);
            let across = Vec2::new(-way.y, way.x);
            let from = Point::new(50.0, 40.0);
            let to = from + way * 30.0;
            for (area, ends) in [
                (Area::of_line(from, to, 4.0), 4.0),
                (Area::of_stretch(from, to, 4.0), 0.0),
            ] {
                let Around::Lines(lines, rule) = area.around() else {
                    panic!("an outline");
                };
                let mut path = BezPath::new();
                path.move_to(lines[0].0);
                lines.iter().for_each(|(_, to)| path.line_to(*to));
                let around = Area::of(&path, rule).expect("an area");
                for (along, off, is_in) in [
                    (15.0, 0.0, true),
                    (15.0, 3.9, true),
                    (15.0, -3.9, true),
                    (15.0, 4.1, false),
                    (15.0, -4.1, false),
                    (0.1 - ends, 0.0, true),
                    (-0.1 - ends, 0.0, false),
                    (29.9 + ends, 0.0, true),
                    (30.1 + ends, 0.0, false),
                ] {
                    let at = from + way * along + across * off;
                    assert_eq!(around.holds(at), is_in, "{turn} {along} {off}");
                    assert_eq!(area.holds(at), is_in, "{turn} {along} {off}");
                }
            }
        }
    }

    #[test]
    fn letters_are_found_by_where_they_stand() {
        let mut near = Near::default();
        for nth in 0..100 {
            near.add(nth, &place(f64::from(nth) * 10.0, 40.0));
        }
        near.add(100, &place_of(Point::new(0.0, -500.0), 1000.0, 1000.0, 7));
        let mut found = Vec::new();
        near.visit(Rect::new(500.0, 30.0, 520.0, 45.0), |letter| {
            found.push(letter);
            letter != 51
        });
        assert!([50, 51, 100].iter().all(|letter| found.contains(letter)));
        assert!(found.len() < 12, "{found:?}");
        found.clear();
        near.visit(Rect::new(-1e12, -1e12, 1e12, 1e12), |letter| {
            found.push(letter);
            true
        });
        assert!(!found.contains(&51) && found.contains(&99));
    }
}
