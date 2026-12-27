//! Where a letter is looked at (M10 T10.6; ADR-037, 7): places on its ink, for what hides the ink
//! hides the letter, and what lies on the empty paper around it hides nothing.
//!
//! The ink is cut into parts of one size, from the bottom up and in each row from left to right.
//! Nine places stand in the middle of nine such parts, the same at each reading, and say whether
//! the letter is seen. Whoever writes a file knows where they are. So there are others, each
//! somewhere in its part, as chance says at each reading.
//!
//! What has the very ink of a letter does not hide that ink. It hides the letter where it fills the
//! empty paper between its lines, and so it is looked at in as many places all over its room.

use super::sight::{Area, MAX_PIECES, NINE, POINTS, Piece, stir};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::kurbo::{BezPath, PathEl, Point, Rect};
use std::rc::Rc;

/// Places of a letter, each as a part of the two sides of its shape.
pub type Places = [[f32; 2]; POINTS];

/// Where a letter is looked at. A place in its room says the same of it as the one with its number
/// on its ink.
#[derive(Debug, PartialEq)]
pub struct Spots {
    pub on_ink: Places,
    pub in_room: Places,
    /// How much of its room the ink fills, from 0 to 1, where that is known.
    pub filled: f32,
}

/// How many parts there are in each row: of the nine, and of the others.
const ROWS_OF_NINE: [usize; 3] = [3; 3];
const ROWS_OF_OTHERS: [usize; 5] = [5, 4, 5, 4, 5];
/// In how many lines from side to side the ink is looked for, and about how many places are taken
/// of it in all.
const LINES: usize = 96;
const TAKEN: usize = 1_200;

/// Numbers that nobody can know before, one after the other.
pub struct Chance(u64);

impl Chance {
    pub fn of(seed: u64) -> Chance {
        Chance(seed)
    }

    /// From 0 to 1, and never 1.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        (stir(self.0) >> 11) as f64 / 2_f64.powi(53)
    }
}

/// What a letter is drawn of.
pub enum Drawn<'s> {
    /// Shapes that are filled, and whether each is where its lines go around an odd number of times.
    Filled(&'s [(BezPath, bool)]),
    /// The line along a shape.
    Lined(&'s BezPath),
    /// Nobody knows: anywhere in its room.
    Room,
}

impl Drawn<'_> {
    /// The places of a letter in its room, and how many steps it took to find them.
    pub fn spots(&self, room: Rect, chance: &mut Chance) -> Read<(Rc<Spots>, usize)> {
        let mut steps = LINES;
        let mut filled = 0.0;
        let mut taken = |off: &mut dyn FnMut() -> f64| {
            let (places, took) = match self {
                Drawn::Filled(shapes) => {
                    let (places, long, took) = in_shapes(shapes, room, off)?;
                    filled = long / (LINES as f64 * room.width());
                    (places, took)
                }
                Drawn::Lined(path) => along(path, off),
                Drawn::Room => (Vec::new(), 0),
            };
            steps += took;
            Read::Ok(places)
        };
        let nine = taken(&mut || 0.5)?;
        let others = taken(&mut || chance.next())?;
        let in_room = in_room(chance);
        let on_ink = match nine.is_empty() || others.is_empty() {
            true => in_room,
            false => on_ink(&nine, &others, room, chance),
        };
        let spots = Spots {
            on_ink,
            in_room,
            filled: filled as f32,
        };
        Ok((Rc::new(spots), steps))
    }
}

/// The places on a letter's ink, of many that are taken of it.
fn on_ink(nine: &[Point], others: &[Point], room: Rect, chance: &mut Chance) -> Places {
    let mut places = [[0.0; 2]; POINTS];
    let middles = parts_of(nine, &ROWS_OF_NINE);
    for (own, part) in places[..NINE].iter_mut().zip(middles) {
        *own = in_its_room(middle_of(&part), room);
    }
    let parts = parts_of(others, &ROWS_OF_OTHERS);
    for (own, part) in places[NINE..].iter_mut().zip(parts) {
        let nth = (chance.next() * part.len() as f64) as usize;
        *own = in_its_room(part.get(nth).copied().unwrap_or(room.center()), room);
    }
    places
}

/// The places all over its room.
fn in_room(chance: &mut Chance) -> Places {
    let mut places = [[0.0; 2]; POINTS];
    let (nine, others) = places.split_at_mut(NINE);
    in_rows(nine, &ROWS_OF_NINE, &mut || 0.5);
    in_rows(others, &ROWS_OF_OTHERS, &mut || chance.next());
    places
}

/// Cuts a room into parts of one size, and sets a place in each.
fn in_rows(places: &mut [[f32; 2]], rows: &[usize], off: &mut dyn FnMut() -> f64) {
    let all = places.len() as f64;
    let mut nth = 0;
    for many in rows {
        let below = nth as f64 / all;
        for part in 0..*many {
            let along = (part as f64 + off()) / *many as f64;
            places[nth] = [along as f32, (below + off() * *many as f64 / all) as f32];
            nth += 1;
        }
    }
}

/// A place as parts of the two sides of a room.
fn in_its_room(at: Point, room: Rect) -> [f32; 2] {
    let part = |from: f64, to: f64, at: f64| ((at - from) / (to - from)).clamp(0.0, 1.0) as f32;
    [part(room.x0, room.x1, at.x), part(room.y0, room.y1, at.y)]
}

/// Places in what is filled, from the bottom up, how long all pieces are that they stand on, and
/// how many steps that took: on some lines from side to side, one as far from the next as all others.
fn in_shapes(
    shapes: &[(BezPath, bool)],
    room: Rect,
    off: &mut dyn FnMut() -> f64,
) -> Read<(Vec<Point>, f64, usize)> {
    let heights: Vec<f64> = (0..LINES)
        .map(|nth| room.y0 + (nth as f64 + off()) / LINES as f64 * room.height())
        .collect();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut steps = 0;
    for (path, is_even_odd) in shapes {
        let (own, took) = Area::pieces_of(path, *is_even_odd, &heights)?;
        steps += took;
        pieces.extend(own);
        if pieces.len() > MAX_PIECES {
            return Err(refused(Why::TooLarge));
        }
    }
    pieces.sort_by_key(|(line, ..)| *line);
    let whole: f64 = pieces.iter().map(|(_, from, to)| to - from).sum();
    let step = whole / TAKEN as f64;
    if step <= 0.0 || !step.is_finite() {
        return Ok((Vec::new(), 0.0, steps));
    }
    let mut places = Vec::with_capacity(TAKEN + 1);
    // How far it is to the next place, along all pieces one after the other.
    let mut to_next = off() * step;
    for (line, from, to) in pieces {
        while to_next < to - from {
            places.push(Point::new(from + to_next, heights[line]));
            to_next += step;
        }
        to_next -= to - from;
    }
    Ok((places, whole, steps))
}

/// Places along the line around a shape, from the bottom up.
fn along(path: &BezPath, off: &mut dyn FnMut() -> f64) -> (Vec<Point>, usize) {
    let mut pieces = Vec::new();
    let (mut begun, mut from) = (Point::ZERO, Point::ZERO);
    hayro_interpret::kurbo::flatten(path, 2.0, |part| {
        let to = match part {
            PathEl::MoveTo(to) => {
                (begun, from) = (to, to);
                return;
            }
            PathEl::LineTo(to) => to,
            _ => begun,
        };
        pieces.push((from, to));
        from = to;
    });
    let whole: f64 = pieces.iter().map(|(from, to)| (*to - *from).hypot()).sum();
    let step = whole / TAKEN as f64;
    let mut places = Vec::new();
    if step <= 0.0 || !step.is_finite() {
        return (places, pieces.len());
    }
    let mut to_next = off() * step;
    for (from, to) in &pieces {
        let long = (*to - *from).hypot();
        while to_next < long {
            places.push(from.lerp(*to, to_next / long));
            to_next += step;
        }
        to_next -= long;
    }
    places.sort_by(|one, two| one.y.total_cmp(&two.y));
    (places, pieces.len())
}

/// Places that go from the bottom up, cut into parts of as many each: rows, and in each row so many
/// from left to right.
fn parts_of(places: &[Point], rows: &[usize]) -> Vec<Vec<Point>> {
    let all: usize = rows.iter().sum();
    let mut parts = Vec::with_capacity(all);
    let mut before = 0;
    for many in rows {
        let at = |nth: usize| places.len() * nth / all;
        let mut row = places[at(before)..at(before + many)].to_vec();
        before += many;
        row.sort_by(|one, two| one.x.total_cmp(&two.x));
        parts.extend(
            (0..*many)
                .map(|nth| row[row.len() * nth / many..row.len() * (nth + 1) / many].to_vec()),
        );
    }
    parts
}

/// The place that is nearest to the middle of all.
fn middle_of(places: &[Point]) -> Point {
    let sum = places
        .iter()
        .fold(Point::ZERO.to_vec2(), |sum, own| sum + own.to_vec2());
    let middle = (sum / places.len().max(1) as f64).to_point();
    let far = |own: &Point| (*own - middle).hypot2();
    let nearest = places
        .iter()
        .min_by(|one, two| far(one).total_cmp(&far(two)));
    nearest.copied().unwrap_or(middle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro_interpret::kurbo::{Circle, Shape as _};

    const ROOM: Rect = Rect::new(0.0, 0.0, 500.0, 700.0);

    fn boxes(boxes: &[[f64; 4]]) -> Vec<(BezPath, bool)> {
        let path = |own: &[f64; 4]| Rect::new(own[0], own[1], own[2], own[3]).to_path(0.1);
        boxes.iter().map(|own| (path(own), false)).collect()
    }

    fn spots(drawn: &Drawn, seed: u64) -> Vec<Point> {
        let (spots, _) = drawn.spots(ROOM, &mut Chance::of(seed)).expect("places");
        let place =
            |own: &[f32; 2]| Point::new(f64::from(own[0]) * 500.0, f64::from(own[1]) * 700.0);
        spots.on_ink.iter().map(place).collect()
    }

    #[test]
    fn the_places_of_a_letter_are_on_its_ink() {
        // An `L`: its foot is a third of it, or nearly.
        let shape = boxes(&[[0.0, 0.0, 100.0, 700.0], [100.0, 0.0, 500.0, 100.0]]);
        for seed in 0..200 {
            let own = spots(&Drawn::Filled(&shape), seed);
            assert!(own.iter().all(|at| at.x <= 100.5 || at.y <= 100.5));
            let foot = |own: &[Point]| own.iter().filter(|at| at.x > 100.0).count();
            assert!((2..=4).contains(&foot(&own[..NINE])), "{own:?}");
            assert!((6..=11).contains(&foot(&own[NINE..])), "{own:?}");
        }
        // A ring has none in its middle, and by the other rule neither.
        let mut ring = Circle::new((250.0, 350.0), 240.0).to_path(0.1);
        ring.extend(Circle::new((250.0, 350.0), 200.0).to_path(0.1));
        let far = |at: &Point| (*at - Point::new(250.0, 350.0)).hypot();
        let odd = [(ring.clone(), true)];
        assert!(
            spots(&Drawn::Filled(&odd), 1)
                .iter()
                .all(|at| far(at) > 199.0)
        );
        let own = spots(&Drawn::Filled(&[(ring, false)]), 1);
        assert!(own.iter().any(|at| far(at) < 150.0));
        // Of a letter that is drawn as a line they are on that.
        let own = spots(&Drawn::Lined(&shape[0].0), 1);
        assert!(own.iter().all(|at| {
            let is_on = |at: f64, side: f64| (at - side).abs() < 0.5;
            is_on(at.x, 0.0) || is_on(at.x, 100.0) || is_on(at.y, 0.0) || is_on(at.y, 700.0)
        }));
    }

    #[test]
    fn a_line_as_thin_as_a_hair_has_its_share_of_them() {
        // A bar of a hundredth of the height that is as wide as the letter, and a stem.
        let shape = boxes(&[[0.0, 693.0, 500.0, 700.0], [246.0, 0.0, 251.0, 693.0]]);
        let on_bar = |seed| {
            let own = spots(&Drawn::Filled(&shape), seed);
            own[NINE..].iter().filter(|at| at.y > 693.0).count()
        };
        let all: usize = (0..400).map(on_bar).sum();
        let part = all as f64 / (400.0 * (POINTS - NINE) as f64);
        assert!((0.38..0.62).contains(&part), "{part}");
    }

    #[test]
    fn only_the_nine_are_the_same_at_each_reading() {
        let shape = boxes(&[[0.0, 0.0, 500.0, 700.0]]);
        let (one, two) = (
            spots(&Drawn::Filled(&shape), 1),
            spots(&Drawn::Filled(&shape), 2),
        );
        assert_eq!(one[..NINE], two[..NINE]);
        assert!(one[NINE..].iter().zip(&two[NINE..]).all(|(a, b)| a != b));
        let of_room = |seed| {
            let (own, _) = Drawn::Filled(&shape)
                .spots(ROOM, &mut Chance::of(seed))
                .expect("places");
            own.in_room
        };
        let (first, second) = (of_room(1), of_room(2));
        assert_eq!(first[..NINE], second[..NINE]);
        assert!(
            first[NINE..]
                .iter()
                .zip(&second[NINE..])
                .all(|(a, b)| a != b)
        );
        // Each is in a part of its own.
        for (nth, own) in first[..NINE].iter().enumerate() {
            let there = [nth % 3, nth / 3].map(|third| (third as f32 + 0.5) / 3.0);
            let off = |side: usize| (own[side] - there[side]).abs();
            assert!(off(0) < 1e-6 && off(1) < 1e-6);
        }
        for own in [first, second] {
            let is_in = |(from, to): (usize, usize), up: (f32, f32)| {
                let row = &own[NINE + from..NINE + to];
                let is_along = |(nth, at): (usize, &[f32; 2])| {
                    let part = |nth: usize| nth as f32 / (to - from) as f32;
                    (part(nth)..part(nth + 1)).contains(&at[0]) && (up.0..up.1).contains(&at[1])
                };
                row.iter().enumerate().all(is_along)
            };
            assert!(is_in((0, 5), (0.0, 5.0 / 23.0)) && is_in((18, 23), (18.0 / 23.0, 1.0)));
        }
        for (own, (x, y)) in one[..NINE].iter().zip([
            (1.0, 1.0),
            (3.0, 1.0),
            (5.0, 1.0),
            (1.0, 3.0),
            (3.0, 3.0),
            (5.0, 3.0),
            (1.0, 5.0),
            (3.0, 5.0),
            (5.0, 5.0),
        ]) {
            let there = Point::new(500.0 * x / 6.0, 700.0 * y / 6.0);
            assert!((*own - there).hypot() < 30.0, "{own:?} {there:?}");
        }
        // What has no ink that can be found is looked at anywhere in its room.
        let empty = boxes(&[[10.0, 10.0, 10.0, 600.0]]);
        let own = spots(&Drawn::Filled(&empty), 3);
        assert!(own.iter().any(|at| at.x > 400.0) && own.iter().any(|at| at.y > 600.0));
        let (own, _) = Drawn::Room.spots(ROOM, &mut Chance::of(3)).expect("places");
        assert_eq!(own.on_ink, own.in_room);
    }
}
