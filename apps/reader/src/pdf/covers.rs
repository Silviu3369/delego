//! What is drawn over letters, and how much of them is seen after it (M10 T10.6; ADR-037, 7):
//! shapes, lines, pictures and other letters. `super::veils` adds them up. Where only drawing the
//! page would tell, that is noted, and `super::letters` refuses the page if a letter is seen by it
//! alone.
//!
//! Programs that show a page on a screen give a box or a picture all the dots of the screen that it
//! touches, and a line without width one dot. So nobody knows what of a letter is seen that stands
//! no further from such a thing than one dot.

use super::boxes::{Taken, reach_of};
use super::grounds::{Below, Paint};
use super::letters::{Letter, Paints, Sheet};
use super::notes::Drawing;
use super::shapes::{Fills, Solid};
use super::sight::{Area, POINTS, Points, Window, common, is_a_box, is_known};
use super::tokens::damaged;
use super::unreadable;
use super::veils::{By, Cover, Group, Hides, Laid, Left};
use super::wide::{self, Wide};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::font::{Glyph, OutlineGlyph, PositionedGlyph};
use hayro_interpret::kurbo::{self, Affine, BezPath, PathEl, Point, Rect, Shape as _, Vec2};
use hayro_interpret::{
    self as library, BlendMode, DrawMode, DrawProps, Image, ImageDrawProps, LumaData, StrokeProps,
};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;

/// What is laid with less of its colour than this changes nothing, however often.
const NOTHING: f64 = 0.002;
/// The most points of a wide line, or dashes in it. What it covers takes many times its room.
const MAX_LINE: usize = 50_000;
/// The most straight parts of one drawing's lines. A curve has many.
const MAX_STRETCHES: usize = 1_000_000;
/// A line thinner than this, in points, is held against each letter by itself.
const THIN: f64 = 1.5;
/// No program draws a line thinner than this, however large it shows the page.
const THINNEST: f64 = 0.25;
/// One dot of a screen, in points, for a page shown as large as it is. Lines are not thinner there.
const SCREEN: f64 = 0.75;
/// What stands on an edge is in the part of the page that the edge goes around.
const EDGE: f64 = 1e-6;
/// The least height and width of a box, in points, of whose edges nobody asks more than how much one
/// dot of a screen more or less shows.
const THICK: f64 = 3.0;
/// How long a line through a text is at least, in widths of the letter it goes through, and how much
/// of an `m` it may begin after the letter does or end before.
const LONG: f64 = 3.0;
const SHORT: f64 = 0.1;
/// What is smaller than this both ways, in points, fills no dot of a screen for sure.
const SPECK: f64 = 1.5;
/// Of a sign that is less high or wide than this a line of one dot may hide most.
const SMALL_SIGN: f64 = 5.0 * SCREEN;
/// How far red, green and blue of a line and of a letter may be apart, of 255, to be one colour.
const SAME_INK: f64 = 25.5;
/// Dashes and gaps that are no longer than this together are as fine as a screen's dots.
const FINE: f64 = 3.0;
/// The largest place a line is followed to, in points.
const MAX_REACH: f64 = 1e7;
/// The largest picture that is unpacked to see through it, in dots.
const MAX_DOTS: u64 = 40_000_000;

/// The last letter that was drawn, to see what the next one stands on.
pub struct Ink {
    /// Its place in the list of letters.
    nth: usize,
    bounds: Rect,
    transform: Affine,
    shape: InkShape,
}

enum InkShape {
    Outline(OutlineGlyph),
    Fills(Fills),
}

impl Ink {
    /// `None` of a drawing whose shape is not known.
    fn of(
        nth: usize,
        letter: &Letter,
        glyph: &Glyph,
        fills: Option<&Fills>,
        transform: Affine,
    ) -> Option<Ink> {
        let shape = match glyph {
            Glyph::Outline(own) => InkShape::Outline(own.clone()),
            Glyph::Type3(_) => InkShape::Fills(fills?.clone()),
        };
        Some(Ink {
            nth,
            bounds: letter.place.bounds(),
            transform,
            shape,
        })
    }

    fn areas(&self) -> Read<Vec<Area>> {
        let of =
            |shape: &BezPath, is_even_odd| Area::of(&(self.transform * shape.clone()), is_even_odd);
        match &self.shape {
            InkShape::Outline(own) => Ok(vec![of(&own.outline(), false)?]),
            InkShape::Fills(fills) => fills.iter().map(|(shape, rule)| of(shape, *rule)).collect(),
        }
    }
}

/// Which letters something is over: those before a place in the list, and not the same one that is
/// only drawn again.
pub struct Over<'l> {
    pub before: usize,
    pub again: Option<&'l Letter>,
    /// What it is.
    pub by: By,
}

impl Over<'_> {
    /// All that was drawn so far.
    pub const ALL: Over<'static> = Over {
        before: usize::MAX,
        again: None,
        by: By::Other,
    };

    fn is_over(&self, nth: u32, letter: &Letter) -> bool {
        // White letters over the same ones in another colour take them away.
        let takes_away = |own: &Letter| own.is_white && !letter.is_white;
        (nth as usize) < self.before
            && self
                .again
                .is_none_or(|own| takes_away(own) || !own.is_again(letter))
    }
}

/// Where a thing hides what is below it.
#[derive(Clone, Copy)]
enum Reach {
    /// Where it is.
    There,
    /// Also as far beside it as one dot of a screen, but nobody knows whether.
    Beside,
    /// Nobody knows whether it hides anything there.
    Unsure,
}

impl Reach {
    /// How far from it a letter must stand to be clear of it.
    fn beyond(self) -> f64 {
        match self {
            Reach::Beside => SCREEN,
            Reach::There | Reach::Unsure => 0.0,
        }
    }

    /// Whether it hides a point, and whether that is sure.
    fn hides(self, area: &Area, window: &Window, point: Point) -> Option<bool> {
        let is_there = area.holds(point) && window.holds(point);
        match self {
            Reach::There | Reach::Beside if is_there => return Some(true),
            _ => {}
        }
        let is_near = area.is_near(point, self.beyond()) && window.is_near(point, SCREEN);
        is_near.then_some(false)
    }
}

/// What was laid over a letter last, and which of its points that covers.
#[derive(Clone, Copy, Default)]
pub struct Covered {
    /// Something that is drawn by one instruction, and the piece of it that was last laid.
    thing: u32,
    piece: u32,
    by_thing: Points,
    by_piece: Points,
    /// The first line that is seen and went through it, and 0 before.
    struck_by: u32,
}

impl Covered {
    /// Goes on to a piece of a thing, or to more of the same one: a letter may be asked about more
    /// than once. Says whether the thing is another than before.
    fn begin(&mut self, thing: u32, piece: u32) -> bool {
        let is_another = self.thing != thing;
        if is_another {
            self.by_thing = 0;
        }
        if is_another || self.piece != piece {
            (self.thing, self.piece, self.by_piece) = (thing, piece, 0);
        }
        is_another
    }

    /// Lays the piece over a point, which it is laid over once. Says whether another piece of the
    /// same thing already was, or `None` when this one was.
    fn lay(&mut self, bit: Points) -> Option<bool> {
        if self.by_piece & bit != 0 {
            return None;
        }
        self.by_piece |= bit;
        let is_again = self.by_thing & bit != 0;
        self.by_thing |= bit;
        Some(is_again)
    }

    /// Whether this line, which is not 0, is the first that goes through it.
    fn is_struck_first_by(&mut self, line: u32) -> bool {
        if self.struck_by == 0 {
            self.struck_by = line;
        }
        self.struck_by == line
    }
}

/// Whether nobody knows if a letter is seen of which these points are, when some programs draw
/// something here and others do not.
fn is_in_doubt_below(letter: &Letter, seen: Points, note: &Rect) -> bool {
    let below = letter.place.points().filter(|(_, at)| note.contains(*at));
    let below: Points = below.map(|(nth, _)| 1 << nth).sum();
    below != 0 && !is_known(seen, below)
}

/// Whether it leaves less than half of what is below it, or nobody knows.
fn covers_most(laid: &Laid) -> bool {
    match laid {
        Laid::Over(Hides::Part(part) | Hides::Strewn(part)) => *part > 0.5,
        Laid::Over(_) => true,
        Laid::Darker { .. } => false,
    }
}

/// How many of the groups that are open a letter is in: those that were when it was drawn.
fn groups_of(groups: &[Group], nth: usize) -> usize {
    groups.partition_point(|group| group.from <= nth)
}

impl Letter {
    /// Whether nobody can tell its ink from this colour.
    fn is_of_ink(&self, colour: [f64; 3]) -> bool {
        let is_one_ink =
            |(own, theirs): (u8, f64)| (f64::from(own) - (1.0 - theirs) * 255.0).abs() <= SAME_INK;
        self.ink.into_iter().zip(colour).all(is_one_ink)
    }

    /// Whether a line of this colour is seen where it goes over it.
    fn shows(&self, line: &Cover) -> bool {
        self.ground.is_some_and(|ground| line.stands_out(ground))
            && self.veil.as_ref().is_none_or(|veil| veil.is_light())
    }

    /// Whether something goes along the text that it stands in, over all of its room and further.
    fn is_passed_by(&self, line: Rect) -> bool {
        let ends = |way: Vec2| {
            let corners = [
                Vec2::new(line.x0, line.y0),
                Vec2::new(line.x1, line.y0),
                Vec2::new(line.x0, line.y1),
                Vec2::new(line.x1, line.y1),
            ];
            let all = corners.map(|corner| corner.dot(way));
            let edge = |first: f64, edge: fn(f64, f64) -> f64| all.into_iter().fold(first, edge);
            (
                edge(f64::INFINITY, f64::min),
                edge(f64::NEG_INFINITY, f64::max),
            )
        };
        let (from, to) = ends(self.way);
        let (low, high) = ends(Vec2::new(-self.way.y, self.way.x));
        let own = self.at.to_vec2().dot(self.way);
        let short = SHORT * self.breadth;
        // A short one over a hyphen is a hyphen, and over a point it is none any more.
        let is_a_dash = matches!(
            &*self.text,
            "-" | "=" | "\u{2010}" | "\u{2011}" | "\u{2013}" | "\u{2014}"
        );
        to - from > high - low
            && (is_a_dash || to - from >= LONG * self.width)
            && from <= own + short
            && to >= own + self.width - short
    }

    /// Whether it is so small that one line through it, not much thicker than a dot of a screen,
    /// may hide most of it, as the one through struck-out words does with a hyphen.
    fn is_small_across(&self, line: Rect) -> bool {
        let own = self.place.bounds();
        let is_across = |line: f64, own: f64| line <= THIN && own < SMALL_SIGN;
        is_across(line.height(), own.height()) || is_across(line.width(), own.width())
    }

    /// Notes which of its points are gone below what now lies over it.
    fn settle(&mut self) {
        let Some(veil) = &self.veil else {
            return;
        };
        for nth in 0..POINTS {
            let bit: Points = 1 << nth;
            match veil.left(nth, self.ink) {
                Left::Seen => {}
                Left::Gone => self.in_sight &= !bit,
                Left::Unsure => self.unsure |= bit,
                Left::AtEdge => self.at_edge |= bit,
            }
        }
    }
}

impl Sheet {
    /// Whether anything that is seen so far stands in this part of the page.
    fn is_over_letters(&mut self, area: &Area, reach: Reach, over: &Over) -> Read<bool> {
        let window = self.window().clone();
        if common(area.bounds, window.bounds).is_zero_area() {
            return Ok(false);
        }
        let bounds = beside(area.bounds, reach, &window);
        let letters = &self.drawn.letters;
        let mut is_over = false;
        let looks = self.near.visit(bounds, |nth| {
            let Some(Some(letter)) = letters.get(nth as usize) else {
                return false;
            };
            is_over = is_over
                || over.is_over(nth, letter)
                    && letter
                        .place
                        .points()
                        .chain(letter.place.points_of_room())
                        .any(|(nth, point)| {
                            let own = letter.in_sight | letter.excused;
                            own & 1 << nth != 0 && bounds.contains(point)
                        });
            letter.in_sight != 0
        });
        self.spend(looks)?;
        Ok(is_over)
    }

    /// How something of this kind changes the page. What a group shows is known only once it is
    /// laid on the page, unless that is as it is.
    fn paint_of(&self, cover: &Cover) -> Paint {
        let is_as_it_is = |group: &Group| group.is_known && group.alpha >= 1.0 - NOTHING;
        match self.groups.iter().all(is_as_it_is) {
            true => Paint::of(&cover.below(&self.groups), cover.colour),
            false => Paint::Unknown,
        }
    }

    /// Notes what the page shows from now on where something is drawn.
    fn paint_ground(&mut self, area: &Area, paint: Paint) -> Read<()> {
        let window = self.window().clone();
        let steps = self.grounds.paint(area, &window, paint);
        self.spend(steps)
    }

    /// The same for a shape that is filled.
    fn paint_shape(&mut self, path: &BezPath, is_even_odd: bool, cover: &Cover) -> Read<()> {
        let bounds = path.bounding_box();
        let paint = self.paint_of(cover);
        if !bounds.is_finite() || !self.grounds.is_changed_by(paint) {
            return Ok(());
        }
        // Of a speck, or of something with very many corners, only that there is something.
        let is_speck = bounds.width().max(bounds.height()) < SPECK;
        let area = match is_speck || path.elements().len() > MAX_LINE {
            true => None,
            false => Area::of(path, is_even_odd).ok(),
        };
        match area {
            Some(area) => self.paint_ground(&area, paint),
            None => self.paint_ground(&Area::of_box(bounds), Paint::Unknown),
        }
    }

    /// Notes on what a letter stands. It may be there already, before the line around it is drawn.
    pub fn set_on_ground(&mut self, letter: &mut Letter, own: usize, alpha: f64) -> Read<()> {
        let below = self.below(letter, own, (letter.ink, alpha));
        (letter.ground, letter.alike) = (below.colour, below.alike);
        match below.is_in_doubt {
            true => Err(unreadable()),
            false => Ok(()),
        }
    }

    /// The same for one of several inks, which of them is where nobody knows. It is seen where one of
    /// them is unlike all that is below the letter.
    pub fn set_all_on_ground(
        &mut self,
        letter: &mut Letter,
        own: usize,
        (inks, has_more): (&[([u8; 3], f64)], bool),
    ) -> Read<()> {
        self.spend(inks.len())?;
        let below = inks.iter().map(|ink| self.below(letter, own, *ink));
        let below: Vec<Below> = below.collect();
        letter.ground = below.first().and_then(|below| below.colour);
        letter.alike |= alike_in_all(&below, has_more)?;
        Ok(())
    }

    /// What is below a letter that is drawn in this ink, and so much of it.
    fn below(&self, letter: &Letter, own: usize, (ink, alpha): ([u8; 3], f64)) -> Below {
        let (letters, before) = (&self.drawn.letters, letter.ground);
        let itself = |nth: usize| {
            if nth == own {
                return Some(before);
            }
            let other = letters.get(nth).and_then(Option::as_ref)?;
            other.is_alike(letter).then_some(other.ground)
        };
        (self.grounds).below(&letter.place, ink, alpha, itself)
    }

    /// Notes that a letter is the ground of others from now on. One that is as good as a box has its
    /// own colour, and of others nobody says what stands out from them.
    pub fn be_ground(
        &mut self,
        letter: &Letter,
        solid: &Solid,
        transform: Affine,
        cover: &Cover,
    ) -> Read<()> {
        let nth = self.drawn.letters.len();
        match solid {
            Solid::No => {}
            Solid::Shapes(all) => {
                for (shape, is_even_odd) in all.iter() {
                    self.paint_shape(&(transform * shape.clone()), *is_even_odd, cover)?;
                }
            }
            Solid::Room => {
                self.paint_ground(&Area::of_box(letter.place.bounds()), Paint::Unknown)?;
            }
        }
        let steps = self.grounds.letter(nth, letter.place.bounds());
        self.spend(steps)
    }

    /// Begins something that one instruction draws.
    pub fn begin(&mut self) {
        self.thing = self.thing.wrapping_add(1);
    }

    /// Notes for each letter what is laid over it.
    fn cover(&mut self, area: &Area, reach: Reach, cover: &Cover, over: &Over) -> Read<()> {
        self.piece = self.piece.wrapping_add(1);
        self.lines = self.lines.wrapping_add(1).max(1);
        self.cover_more(area, reach, cover, over, self.lines)
    }

    /// The same for more of the piece that was begun last. Each part of it that may be a line
    /// through a letter has a number of its own.
    fn cover_more(
        &mut self,
        area: &Area,
        reach: Reach,
        cover: &Cover,
        over: &Over,
        line: u32,
    ) -> Read<()> {
        let (thing, piece) = (self.thing, self.piece);
        let window = self.window().clone();
        if common(area.bounds, window.bounds).is_zero_area() {
            return Ok(());
        }
        let bounds = beside(area.bounds, reach, &window);
        // How it works on a letter by how many of the groups that one is in.
        let groups = &self.groups;
        let laid: Vec<Laid> = (0..=groups.len())
            .map(|nth| cover.below(&groups[nth..]))
            .collect();
        let pieces = area.pieces();
        let (mut steps, mut is_too_much) = (self.steps, false);
        let (letters, veils) = (&mut self.drawn.letters, &mut self.veils);
        let in_window = common(area.bounds, window.bounds);
        let is_letter = over.again.is_some();
        let is_box =
            matches!(reach, Reach::Beside) && area.is_box() && window.others().next().is_none();
        let is_thick = is_box && in_window.width().min(in_window.height()) >= THICK;
        let looks = self.near.visit(bounds, |nth| {
            let Some(Some(letter)) = letters.get_mut(nth as usize) else {
                return false;
            };
            if is_too_much || !over.is_over(nth, letter) {
                return true;
            }
            let is_near = |(nth, point): &(usize, Point)| {
                letter.in_sight & 1 << nth != 0 && bounds.contains(*point)
            };
            let is_own_ink = letter.is_of_ink(cover.colour);
            let near: Vec<(usize, Point)> = match is_own_ink {
                true => letter.place.points_of_room().filter(is_near).collect(),
                false => letter.place.points().filter(is_near).collect(),
            };
            // What hides a line over a letter hides too what that left of it.
            let is_excused = |(nth, point): &(usize, Point)| {
                letter.excused & 1 << nth != 0 && bounds.contains(*point)
            };
            let excused: Vec<(usize, Point)> = letter.place.points().filter(is_excused).collect();
            // Of the many pieces of a line only a few are near one letter.
            let points = near.iter().chain(&excused).map(|(_, point)| *point);
            let part = points
                .map(|point| Rect::from_points(point, point))
                .reduce(|all, point| all.union(point))
                .and_then(|room| area.part(room.inflate(SCREEN, SCREEN)));
            let area = part.as_ref().unwrap_or(area);
            let of_a_point = area.steps() + window.steps();
            let own = POINTS + pieces + (near.len() + excused.len()) * of_a_point;
            is_too_much = steps < own;
            if is_too_much {
                return true;
            }
            steps -= own;
            let is_below = |(nth, point): (usize, Point)| {
                Some((nth, point, reach.hides(area, &window, point)?))
            };
            let mut below: Vec<(usize, Point, bool)> =
                near.into_iter().filter_map(is_below).collect();
            let is_line = !is_letter
                && in_window.width().min(in_window.height()) <= THIN
                && (is_own_ink || letter.shows(cover));
            if !is_line
                && !(is_letter && is_own_ink)
                && covers_most(&laid[groups_of(groups, nth as usize)])
            {
                let is_hidden =
                    |(_, point): &(usize, Point)| reach.hides(area, &window, *point).is_some();
                let hidden = excused.iter().filter(|own| is_hidden(own));
                letter.excused &= !hidden.map(|(nth, _)| 1 << nth).sum::<Points>();
            }
            let is_struck = is_line && !below.is_empty() && letter.covered.is_struck_first_by(line);
            // Of a hyphen or a point such a line leaves nothing, but it is seen there itself, if it
            // goes along the text and on. An upright one makes another sign of it.
            let is_a_sign = is_struck
                && !letter.text.chars().any(char::is_alphanumeric)
                && letter.is_small_across(in_window);
            let is_along = is_a_sign && letter.is_passed_by(in_window);
            if is_struck && (is_along || !is_a_sign) || is_letter && is_own_ink {
                letter.excused |= below.iter().map(|(nth, ..)| 1 << nth).sum::<Points>();
            }
            if is_struck {
                below.retain(|(.., is_sure)| *is_sure && !is_along);
            }
            if below.is_empty() {
                return letter.in_sight != 0;
            }
            let is_another = letter.covered.begin(thing, piece);
            let within = groups_of(groups, nth as usize);
            // What it does to letters below a group is known once all of the group is drawn.
            let veil = match within < groups.len() {
                true => veils.last_mut().map(|own| own.entry(nth).or_default()),
                false => Some(&mut **letter.veil.get_or_insert_default()),
            };
            let Some(veil) = veil else {
                return true;
            };
            if let (true, Hides::Strewn(part)) = (is_another, cover.hides) {
                veil.strew(part);
            }
            for (nth, point, is_sure) in below {
                match letter.covered.lay(1 << nth) {
                    Some(is_again) if is_sure => veil.lay(nth, &laid[within], point, is_again),
                    // Not where the thing itself is.
                    Some(false) => veil.lay_in_doubt(nth, &laid[within], point, is_thick),
                    _ => {}
                }
            }
            veil.is_laid_by(over.by);
            if within == groups.len() {
                letter.settle();
            }
            letter.in_sight != 0
        });
        self.steps = steps;
        match is_too_much {
            true => Err(refused(Why::TooLarge)),
            false => self.spend(looks),
        }
    }

    pub fn begin_group(&mut self, group: Group) {
        self.groups.push(group);
        self.veils.push(BTreeMap::new());
    }

    /// Lays all that a group drew over the letters below it, once.
    pub fn end_group(&mut self) {
        let (Some(group), Some(veils)) = (self.groups.pop(), self.veils.pop()) else {
            return;
        };
        for (nth, own) in veils {
            if groups_of(&self.groups, nth as usize) < self.groups.len() {
                if let Some(around) = self.veils.last_mut() {
                    let around = around.entry(nth).or_default();
                    around.lay_group_inside(&own, group.alpha, group.blend);
                }
            } else if let Some(Some(letter)) = self.drawn.letters.get_mut(nth as usize) {
                let veil = letter.veil.get_or_insert_default();
                veil.lay_group(&own, group.alpha);
                letter.settle();
            }
        }
    }

    /// Whether a text of the page is seen where some programs draw a note and others do not: one
    /// person sees it, and another does not.
    pub fn is_seen_below(&mut self, notes: &[Rect]) -> Read<bool> {
        let mut is_seen = false;
        for note in notes {
            let letters = &self.drawn.letters;
            let looks = self.near.visit(*note, |nth| {
                if let Some(Some(letter)) = letters.get(nth as usize) {
                    is_seen |= is_in_doubt_below(letter, letter.in_sight, note);
                }
                true
            });
            self.spend(looks)?;
        }
        Ok(is_seen)
    }

    /// The same for the texts of notes, the letters from this one on. The drawing in question may
    /// already lie over them.
    pub fn stands_below(&mut self, notes: &[Rect], from: usize) -> Read<bool> {
        self.spend((self.drawn.letters.len() - from) * notes.len())?;
        let mut letters = self.drawn.letters.iter().skip(from).flatten();
        Ok(letters.any(|letter| {
            let is_below = |note| is_in_doubt_below(letter, Points::MAX, note);
            notes.iter().any(is_below)
        }))
    }

    /// A part of the page over which a program draws something of its own.
    pub fn drawn_by_program(&mut self, drawing: &Drawing) -> Read<()> {
        self.begin();
        let area = Area::of_box(drawing.place);
        self.paint_ground(&area, Paint::Unknown)?;
        self.cover(&area, Reach::Beside, &drawing.cover, &Over::ALL)
    }

    /// A shape that is filled.
    pub fn path(
        &mut self,
        path: &BezPath,
        is_even_odd: bool,
        paints: &Paints,
        over: &Over,
    ) -> Read<()> {
        let bounds = path.bounding_box();
        if paints.alpha < NOTHING || common(bounds, self.window().bounds).is_zero_area() {
            return Ok(());
        }
        self.drawn.shows_something |= !paints.is_white;
        if over.again.is_none() {
            let (paint, seen) = (self.paint_of(&paints.cover), self.window().bounds);
            let (grounds, mut steps) = (&self.grounds, 0);
            let is_seen = |line: Rect| grounds.shows(line, paint, &mut steps);
            self.drawn.rules.fill(path, seen, is_seen)?;
            self.spend(steps)?;
            self.paint_shape(path, is_even_odd, &paints.cover)?;
        }
        // Letters are drawn as they are, but for the boxes that some are made of.
        let reach = match over.again {
            Some(own) if !(own.is_a_drawing && is_a_box(path)) => Reach::There,
            _ => Reach::Beside,
        };
        if !self.is_over_letters(&Area::of_box(bounds), reach, over)? {
            return Ok(());
        }
        let area = Area::of(path, is_even_odd)?;
        self.spend(area.steps() * 4)?;
        self.cover(&area, reach, &paints.cover, over)
    }

    /// How many of nine places in a letter's room are on the letter drawn right before it, and keeps
    /// it for the next one.
    pub fn stand(
        &mut self,
        letter: &Letter,
        glyph: &PositionedGlyph,
        fills: Option<&Fills>,
        transform: Affine,
    ) -> Read<usize> {
        let nth = self.drawn.letters.len();
        let transform = transform * glyph.transform();
        let own = Ink::of(nth, letter, glyph, fills, transform);
        let last = std::mem::replace(&mut self.last_ink, own);
        let is_near = |last: &Ink| {
            last.nth + 1 == nth && !common(last.bounds, letter.place.bounds()).is_zero_area()
        };
        let Some(last) = last.filter(is_near) else {
            return Ok(0);
        };
        let areas = last.areas()?;
        self.spend(areas.iter().map(Area::steps).sum::<usize>() * 13)?;
        let is_on = |point: Point| areas.iter().any(|area| area.holds(point));
        Ok(letter.place.middles().filter(|point| is_on(*point)).count())
    }

    /// A letter over others. Usually it is over none.
    pub fn lay(
        &mut self,
        letter: &Letter,
        glyph: &PositionedGlyph,
        fills: Option<&Fills>,
        props: &DrawProps,
        mode: &DrawMode,
        paints: &Paints,
    ) -> Read<()> {
        let nth = self.drawn.letters.len();
        let over = Over {
            before: nth,
            again: Some(letter),
            by: By::Letter(u32::try_from(nth).map_err(|_| damaged())?),
        };
        if let (DrawMode::Stroke(stroke), Glyph::Outline(own)) = (mode, &**glyph) {
            let outline = glyph.transform() * own.outline();
            return self.lines(&outline, props.transform, stroke, paints, &over);
        }
        let bounds = Area::of_box(letter.place.bounds());
        let reach = match &**glyph {
            Glyph::Type3(_) => Reach::Beside,
            Glyph::Outline(_) => Reach::There,
        };
        if !self.is_over_letters(&bounds, reach, &over)? {
            return Ok(());
        }
        match &**glyph {
            Glyph::Outline(own) => {
                let outline = props.transform * glyph.transform() * own.outline();
                self.path(&outline, false, paints, &over)
            }
            Glyph::Type3(_) => {
                let Some(fills) = fills else {
                    // A drawing, of which only the room is known.
                    let room = Area::of(&letter.place.path(), false)?;
                    return self.cover(&room, reach, &Cover::UNKNOWN, &over);
                };
                for (shape, is_even_odd) in fills.iter() {
                    let shape = props.transform * glyph.transform() * shape.clone();
                    self.path(&shape, *is_even_odd, paints, &over)?;
                }
                Ok(())
            }
        }
    }

    /// Lines along a path, which is not yet turned as they are on the page.
    pub fn lines(
        &mut self,
        path: &BezPath,
        transform: Affine,
        stroke: &StrokeProps,
        paints: &Paints,
        over: &Over,
    ) -> Read<()> {
        let [large, small] = stretches(transform);
        let width = f64::from(stroke.line_width) * large;
        // A line that is only begun has no bounds, and may be a dot for all that.
        let begun = path.elements().iter().filter_map(|part| match part {
            PathEl::MoveTo(at) => Some(transform * *at),
            _ => None,
        });
        let bounds = (transform * path.clone()).bounding_box();
        let bounds = begun.fold(bounds, |all, at| all.union_pt(at));
        let is_drawn = bounds.is_finite() && width.is_finite() && !path.elements().is_empty();
        if !is_drawn || paints.alpha < NOTHING {
            return Ok(());
        }
        let reach = (width * reach_of(stroke)).max(0.5);
        let room = Area::of_box(bounds.inflate(reach, reach));
        if common(room.bounds, self.window().bounds).is_zero_area() {
            return Ok(());
        }
        self.drawn.shows_something |= !paints.is_white;
        // Some programs ask whether a line reaches the page before they make it larger, and leave
        // out one that does so only then.
        let is_on_page = |wide: f64| {
            let line = bounds.inflate(wide / 2.0, wide / 2.0);
            !are_apart(line, self.page())
        };
        let is_beside_page = is_on_page(width) && !is_on_page(f64::from(stroke.line_width));
        if matches!(over.by, By::Other) {
            let paint = match self.paint_of(&paints.cover) {
                paint if is_beside_page => paint.in_doubt(),
                paint => paint,
            };
            self.paint_line(path, transform, width, stroke, paint)?;
        }
        if !self.is_over_letters(&room, Reach::Beside, over)? {
            return Ok(());
        }
        let mut cover = paints.cover;
        if is_beside_page {
            cover.hides = Hides::Unknown;
        }
        if bounds.width().max(bounds.height()) > MAX_REACH {
            return Err(refused(Why::TooLarge));
        }
        let is_even = large <= 1.5 * small;
        let mut dashes = Dashes::of(stroke);
        if dashes.is_half_open() && dashes.whole * large <= FINE {
            // As a line without gaps that lets much of what is below it through.
            if let Hides::Part(part) = cover.hides {
                cover.hides = match is_even {
                    true => Hides::Strewn(part * dashes.on),
                    false => Hides::Unknown,
                };
            }
            if is_even {
                let half = width.max(SCREEN) / 2.0;
                let stretches = self.stretches_of(&(transform * path.clone()))?;
                return self.dashed(&stretches, half, &cover, over);
            }
            dashes.pieces.clear();
        }
        let pieces = match dashes.pieces.len() {
            0 => 0.0,
            many => path.perimeter(1.0) / dashes.whole * many as f64,
        };
        // The library does not say from which corner of a box they go around it.
        let are_anywhere = self.as_a_box.is_some() && !dashes.pieces.is_empty();
        if are_anywhere {
            dashes.pieces.clear();
        }
        let is_thin = width < THIN && is_even;
        if path.elements().len() > MAX_LINE && !is_thin || pieces > MAX_LINE as f64 {
            return Err(refused(Why::TooLarge));
        }
        if is_thin {
            let stretches =
                self.stretches_of(&(transform * dashes.cut(path, stroke).into_owned()))?;
            let is_flat = !dashes.pieces.is_empty() && stroke.line_cap == kurbo::Cap::Butt;
            let is_there = !are_anywhere && !is_in_place_of_a_box(path, width, stroke);
            let line = Line {
                stretches,
                width,
                is_flat,
                is_there,
            };
            return self.thin_line(&line, &cover, over);
        }
        let line = match self.as_a_box {
            Some(own) => around_box(path, own.is_open, stroke, transform)?,
            None => wide::around(&dashes.cut(path, stroke), stroke, transform)?,
        };
        self.spend(line.sure.steps() * 4)?;
        self.cover(&line.sure, Reach::There, &cover, over)?;
        let Some(unsure) = line.unsure else {
            return Ok(());
        };
        self.piece = self.piece.wrapping_add(1);
        self.cover_more(&unsure, Reach::Unsure, &cover, over, self.lines)
    }

    /// Something that the library takes for a box, and that is none: it is this far off. What it
    /// covers nobody can say here, but it matters only where a letter is, or comes to be.
    pub fn slanted(
        &mut self,
        own: &Rect,
        taken: Taken,
        transform: Affine,
        mode: &DrawMode,
        cover: &Cover,
    ) -> Read<()> {
        self.begin();
        self.drawn.shows_something = true;
        let mut room = own.inflate(taken.off, taken.off);
        if let DrawMode::Stroke(stroke) | DrawMode::FillAndStroke(_, stroke) = mode {
            let reach = f64::from(stroke.line_width) * taken.reach(stroke);
            room = room.inflate(reach, reach);
        }
        let room = Area::of_box(transform.transform_rect_bbox(room));
        if self.is_over_letters(&room, Reach::Beside, &Over::ALL)? {
            return Err(unreadable());
        }
        let paint = self.paint_of(cover);
        self.paint_ground(&room, paint.in_doubt())?;
        // What is further from its sides than it is off is in it for sure.
        let within = own.inflate(-taken.off, -taken.off);
        let is_some = within.width() > 0.0 && within.height() > 0.0;
        match mode {
            DrawMode::Fill(_) if is_some => {
                let within = Area::of(&(transform * within.to_path(0.1)), false)?;
                self.paint_ground(&within, paint)
            }
            _ => Ok(()),
        }
    }

    /// Notes what the page shows from now on where a line is drawn.
    fn paint_line(
        &mut self,
        path: &BezPath,
        transform: Affine,
        width: f64,
        stroke: &StrokeProps,
        own: Paint,
    ) -> Read<()> {
        let is_there = stroke.dash_array.is_empty() && !is_in_place_of_a_box(path, width, stroke);
        let paint = match own {
            Paint::Doubtful(_) => own,
            // Of the same line one stretch may lie over another.
            Paint::Over(_, solid) | Paint::Darker(_, solid) if is_there && solid >= 1.0 => own,
            _ => Paint::Unknown,
        };
        let stretches = self.stretches_of(&(transform * path.clone()))?;
        let seen = self.window().bounds;
        let (grounds, mut steps) = (&self.grounds, 0);
        let is_seen = |line: Rect| grounds.shows(line, own, &mut steps);
        self.drawn.rules.lines(&stretches, width, seen, is_seen)?;
        self.spend(steps)?;
        if !self.grounds.is_changed_by(paint) {
            return Ok(());
        }
        let mut width = width;
        if width >= SCREEN && path.elements().len() <= MAX_LINE {
            // Of one with very many parts, only that there is something.
            let line = match self.as_a_box {
                Some(own) => around_box(path, own.is_open, stroke, transform),
                None => wide::around(path, stroke, transform),
            };
            let Ok(line) = line else {
                let bounds = (transform * path.clone())
                    .bounding_box()
                    .inflate(width, width);
                return self.paint_ground(&Area::of_box(bounds), own.in_doubt());
            };
            self.spend(line.sure.steps() * 4)?;
            if let Some(unsure) = line.unsure {
                self.paint_ground(&unsure, own.in_doubt())?;
            }
            self.paint_ground(&line.sure, paint)?;
            // Where the page is stretched one way only, it may be thinner than programs draw it.
            let [_, small] = self::stretches(transform);
            if f64::from(stroke.line_width) * small >= SCREEN {
                return Ok(());
            }
            width = THINNEST;
        }
        let half = width.max(THINNEST) / 2.0;
        for (from, to) in stretches {
            self.paint_ground(&Area::of_line(from, to, half), paint)?;
        }
        Ok(())
    }

    /// The straight parts of a path, one after the other.
    fn stretches_of(&mut self, path: &BezPath) -> Read<Vec<(Point, Point)>> {
        let mut pieces = Vec::new();
        let (mut begun, mut from) = (Point::ZERO, Point::ZERO);
        // One curve gives some thousands at most, so it is enough to look before each.
        let is_full = Cell::new(false);
        let parts = path.elements().iter().copied();
        kurbo::flatten(parts.take_while(|_| !is_full.get()), 0.05, |part| {
            is_full.set(pieces.len() >= MAX_STRETCHES);
            let to = match part {
                PathEl::MoveTo(to) => {
                    begun = to;
                    from = to;
                    return;
                }
                PathEl::LineTo(to) => to,
                _ => begun,
            };
            pieces.push((from, to));
            from = to;
        });
        self.spend(pieces.len())?;
        match is_full.get() {
            true => Err(refused(Why::TooLarge)),
            false => Ok(pieces),
        }
    }

    /// A line so thin that its corners hide nothing.
    fn thin_line(&mut self, line: &Line, cover: &Cover, over: &Over) -> Read<()> {
        let half = line.width.max(THINNEST) / 2.0;
        // Each stretch is one line, whether all programs draw it so or some.
        let first = self.lines.wrapping_add(1).max(1);
        let many = u32::try_from(line.stretches.len()).map_err(|_| refused(Why::TooLarge))?;
        self.lines = first.checked_add(many).ok_or(refused(Why::TooLarge))?;
        self.piece = self.piece.wrapping_add(1);
        for (nth, (from, to)) in (first..).zip(&line.stretches) {
            if !line.is_there {
                break;
            }
            let area = match line.is_flat {
                true => Area::of_stretch(*from, *to, half),
                false => Area::of_line(*from, *to, half),
            };
            self.cover_more(&area, Reach::There, cover, over, nth)?;
        }
        if line.width >= SCREEN && line.is_there {
            return Ok(());
        }
        self.piece = self.piece.wrapping_add(1);
        for (nth, (from, to)) in (first..).zip(&line.stretches) {
            let area = Area::of_line(*from, *to, half.max(SCREEN / 2.0));
            self.cover_more(&area, Reach::Unsure, cover, over, nth)?;
        }
        Ok(())
    }

    /// A line of fine dashes. Each stretch is a piece of its own: one that goes over another may
    /// have its dashes in the gaps of that one.
    fn dashed(
        &mut self,
        stretches: &[(Point, Point)],
        half: f64,
        cover: &Cover,
        over: &Over,
    ) -> Read<()> {
        for (from, to) in stretches {
            let area = Area::of_stretch(*from, *to, half);
            self.cover(&area, Reach::There, cover, over)?;
        }
        Ok(())
    }

    /// A picture. What can be seen through it must be known.
    pub fn picture(&mut self, picture: &Image, props: &ImageDrawProps) -> Read<()> {
        self.begin();
        let around = self.around();
        let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
        let path = props.transform * Rect::new(0.0, 0.0, width, height).to_path(0.1);
        let area = Area::of(&path, false)?;
        let in_sight = common(area.bounds, self.window().bounds);
        if around.alpha < NOTHING || in_sight.is_zero_area() {
            return Ok(());
        }
        self.paint_ground(&area, Paint::Unknown)?;
        self.drawn.pictures += 1;
        self.drawn.shows_something = true;
        if !self.is_over_letters(&area, Reach::Beside, &Over::ALL)? {
            return Ok(());
        }
        let dots = u64::from(picture.width()) * u64::from(picture.height());
        if dots > MAX_DOTS {
            return Err(refused(Why::TooLarge));
        }
        // One that cannot be unpacked is drawn by nobody, or by each program in its own way.
        let mut holes = None;
        match picture {
            Image::Stencil(stencil) => {
                let look = |parts: LumaData, paint: &library::Paint| {
                    holes = matches!(paint, library::Paint::Color(_)).then_some(Some(parts));
                };
                stencil.with_stencil(look, None);
            }
            Image::Raster(raster) => raster.with_rgba(|_, parts| holes = Some(parts), None),
        }
        let back = props.transform.inverse();
        // The library puts each picture in a group of its own, which says how clear it is.
        let solid = |parts: &LumaData, point: Point| {
            let own = back * point;
            solid_at(parts, own.x / width, own.y / height)
        };
        let is_plain = matches!(around.blend, BlendMode::Normal);
        let at;
        let hides = match &holes {
            Some(None) if is_plain => Hides::Part(1.0),
            Some(Some(parts)) if is_plain => {
                at = |point: Point| solid(parts, point);
                Hides::At(&at)
            }
            _ => Hides::Unknown,
        };
        let cover = Cover {
            hides,
            ..Cover::UNKNOWN
        };
        self.cover(&area, Reach::Beside, &cover, &Over::ALL)
    }
}

/// What a wide line around a box fills. The library does not say from where it goes around.
fn around_box(own: &BezPath, is_open: bool, stroke: &StrokeProps, at: Affine) -> Read<Wide> {
    match (stroke.dash_array.is_empty(), is_open) {
        (true, false) => wide::around(own, stroke, at),
        (true, true) => wide::around_open_box(own, stroke, at),
        (false, _) => wide::around_dashed_box(own, stroke, at),
    }
}

/// Whether two boxes have nothing in common, not even a side.
fn are_apart(one: Rect, other: Rect) -> bool {
    one.x1 < other.x0 || other.x1 < one.x0 || one.y1 < other.y0 || other.y1 < one.y0
}

/// The part of the page in which something may hide a letter, in some programs.
fn beside(bounds: Rect, reach: Reach, window: &Window) -> Rect {
    let wider = |own: Rect, by: f64| own.inflate(by + EDGE, by + EDGE);
    common(wider(bounds, reach.beyond()), wider(window.bounds, SCREEN))
}

/// A line that is drawn, one straight stretch after the other.
struct Line {
    stretches: Vec<(Point, Point)>,
    width: f64,
    /// Whether each stretch ends where it says.
    is_flat: bool,
    /// Whether all programs draw it.
    is_there: bool,
}

/// Whether a line is what the library draws in place of a filled box without height or width. Some
/// programs draw nothing there.
fn is_in_place_of_a_box(path: &BezPath, width: f64, stroke: &StrokeProps) -> bool {
    path.elements().len() == 2
        && (width - 1.0).abs() < 1e-3
        && stroke.line_join == kurbo::Join::Bevel
        && stroke.line_cap == kurbo::Cap::Butt
}

/// How solid a picture is at a place in it, each side counted from 0 to 1.
fn solid_at(parts: &LumaData, x: f64, y: f64) -> f64 {
    let (width, height) = (parts.width as usize, parts.height as usize);
    if width == 0 || height == 0 {
        return 0.0;
    }
    let at = |part: f64, size: usize| ((part * size as f64).max(0.0) as usize).min(size - 1);
    let dot = parts.data.get(at(y, height) * width + at(x, width));
    dot.map_or(0.0, |dot| f64::from(*dot) / 255.0)
}

/// The dashes and gaps of a line, by turns.
struct Dashes {
    /// Empty for a line without gaps.
    pieces: Vec<f64>,
    whole: f64,
    /// Which part of it is no gap.
    on: f64,
}

impl Dashes {
    fn of(stroke: &StrokeProps) -> Dashes {
        let mut pieces: Vec<f64> = stroke
            .dash_array
            .iter()
            .map(|piece| f64::from(*piece).max(0.0))
            .collect();
        if pieces.len() % 2 == 1 {
            // The next time around its gaps are the dashes.
            pieces.extend_from_within(..);
        }
        let whole: f64 = pieces.iter().sum();
        if whole <= 0.0 || !whole.is_finite() {
            return Dashes {
                pieces: Vec::new(),
                whole: 0.0,
                on: 1.0,
            };
        }
        // Ends that are round or square make each piece longer, and dots of those without length.
        let ends = match stroke.line_cap {
            kurbo::Cap::Butt => 0.0,
            kurbo::Cap::Round | kurbo::Cap::Square => f64::from(stroke.line_width),
        };
        if ends > 0.0 {
            for piece in pieces.iter_mut().step_by(2) {
                *piece = piece.max(whole / 1000.0);
            }
        }
        let on: f64 = pieces.iter().step_by(2).map(|piece| piece + ends).sum();
        Dashes {
            on: (on / whole).min(1.0),
            whole: pieces.iter().sum(),
            pieces,
        }
    }

    /// Whether half of it or more is gap.
    fn is_half_open(&self) -> bool {
        self.on <= 0.5
    }

    /// The dashes themselves, or all of a line without gaps.
    fn cut<'a>(&self, path: &'a BezPath, stroke: &StrokeProps) -> Cow<'a, BezPath> {
        if self.pieces.is_empty() {
            return Cow::Borrowed(path);
        }
        let parts = path.elements().iter().copied();
        let offset = f64::from(stroke.dash_offset);
        Cow::Owned(kurbo::dash(parts, offset, &self.pieces).collect())
    }
}

/// How much a transform makes things larger, along the way it does most and the way it does least.
pub fn stretches(transform: Affine) -> [f64; 2] {
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let (sum, apart) = (a * a + b * b + c * c + d * d, (a * d - b * c).abs());
    let rest = (sum * sum - 4.0 * apart * apart).max(0.0).sqrt();
    [(sum + rest) / 2.0, (sum - rest) / 2.0].map(|square| square.max(0.0).sqrt())
}

/// Where a letter in several inks is like what is below it, by what is below each of them. Nowhere if
/// one of them is unlike all of it. Without such a one nobody knows of inks that were not looked at.
fn alike_in_all(below: &[Below], has_more: bool) -> Read<u32> {
    if below.iter().any(|own| own.alike == 0 && !own.is_in_doubt) {
        return Ok(0);
    }
    if has_more || below.iter().any(|own| own.is_in_doubt) {
        return Err(unreadable());
    }
    Ok(below.iter().fold(0, |all, own| all | own.alike))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_that_have_a_side_in_common_are_not_apart() {
        let own = Rect::new(0.0, 0.0, 2.0, 2.0);
        for (x, y, is_apart) in [
            (2.0, 0.0, false),
            (0.0, -2.0, false),
            (2.1, 0.0, true),
            (-2.1, 0.0, true),
            (0.0, 2.1, true),
            (0.0, -2.1, true),
        ] {
            assert_eq!(are_apart(own, own + Vec2::new(x, y)), is_apart, "{x} {y}");
        }
    }

    #[test]
    fn a_thing_is_laid_over_a_point_again_only_by_another_piece_of_it() {
        let mut covered = Covered::default();
        assert!(covered.begin(1, 1));
        assert_eq!(
            [1, 1, 4].map(|bit| covered.lay(bit)),
            [Some(false), None, Some(false)]
        );
        assert!(!covered.begin(1, 1));
        assert_eq!(covered.lay(1), None);
        assert!(!covered.begin(1, 2), "the same thing goes on");
        assert_eq!(
            [1, 2].map(|bit| covered.lay(bit)),
            [Some(true), Some(false)]
        );
        assert!(covered.begin(2, 3));
        assert_eq!([1, 2, 4].map(|bit| covered.lay(bit)), [Some(false); 3]);
    }

    #[test]
    fn a_letter_in_several_inks_is_seen_by_one_that_is_unlike_its_ground() {
        let of = |own: &[(u32, bool)], has_more: bool| {
            let below = own.iter().map(|(alike, is_in_doubt)| Below {
                colour: None,
                alike: *alike,
                is_in_doubt: *is_in_doubt,
            });
            alike_in_all(&below.collect::<Vec<_>>(), has_more).ok()
        };
        assert_eq!(of(&[(1, false), (6, false)], false), Some(7));
        assert_eq!(of(&[(1, false), (6, false)], true), None, "more inks");
        assert_eq!(of(&[(1, false), (0, true)], false), None, "a doubt");
        for has_more in [false, true] {
            assert_eq!(of(&[(1, true), (0, false)], has_more), Some(0));
        }
    }

    #[test]
    fn a_transform_stretches_most_one_way_and_least_another() {
        let is = |own: Affine, [large, small]: [f64; 2]| {
            let [most, least] = stretches(own);
            assert!((most - large).abs() < 1e-9 && (least - small).abs() < 1e-9);
        };
        is(Affine::scale(3.0), [3.0, 3.0]);
        is(Affine::rotate(0.7) * Affine::scale(3.0), [3.0, 3.0]);
        is(Affine::scale_non_uniform(0.5, 40.0), [40.0, 0.5]);
        is(Affine::new([1.0, 0.0, 0.0, 0.0, 0.0, 0.0]), [1.0, 0.0]);
    }

    #[test]
    fn a_line_is_half_open_by_what_its_ends_leave_of_the_gaps() {
        let of = |pieces: &[f32], line_cap: kurbo::Cap| {
            let stroke = StrokeProps {
                line_width: 2.0,
                line_cap,
                dash_array: pieces.iter().copied().collect(),
                ..StrokeProps::default()
            };
            let own = Dashes::of(&stroke);
            (own.pieces.len(), own.whole, own.is_half_open())
        };
        use kurbo::Cap::{Butt, Round};
        assert_eq!(of(&[], Butt), (0, 0.0, false));
        assert_eq!(of(&[0.0, 0.0], Butt), (0, 0.0, false));
        assert_eq!(of(&[3.0, 3.0], Butt), (2, 6.0, true));
        assert_eq!(of(&[4.0, 3.0], Butt), (2, 7.0, false));
        assert_eq!(of(&[3.0], Butt), (2, 6.0, true));
        assert_eq!(of(&[1.0, 5.0], Round), (2, 6.0, true));
        assert_eq!(of(&[2.0, 5.0], Round), (2, 7.0, false));
        assert_eq!(of(&[0.0, 5.0], Round).0, 2);
    }
}
