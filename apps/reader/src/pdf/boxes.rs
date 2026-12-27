//! What the PDF library takes for a box (M10 T10.6; ADR-037, 8).
//!
//! It hands a path of four lines on as the box around it when each of them is level or upright, and
//! nearly is enough: a 256th of the path's own numbers. On a page that is drawn a thousand times
//! larger that is four points, and a shape whose edge passes below a word would cover it. A path
//! that is hardly longer than that itself may stand on its corner, or be as thin as a needle, and
//! a wide line around it goes elsewhere than one around a box. The library does not say either
//! whether the last corner was closed. So `walk` follows the paths too, and notes what may be wrong
//! with which box. How large that is on the page is known where the library draws it.

use super::tokens::Value;
use hayro_interpret::kurbo::{Join, Point, Rect, Vec2};
use hayro_interpret::{DrawMode, StrokeProps};
use std::collections::HashMap;
use std::f64::consts::SQRT_2;

/// What the library takes for nothing, and a little beside it that its numbers may differ by.
const NOTHING: f64 = 1.0 / 256.0;
const BESIDE: f64 = 1e-9;

/// How far from a box a shape on the page may be, in points, that the library takes for one.
pub const SLANT: f64 = 0.25;
/// Up to this slope of its sides what a line around it fills moves about as much as they do.
const FLAT: f64 = 0.125;
/// The most boxes of a file that are known one by one. Of more it is known what may be wrong with
/// any of them.
const MAX_KNOWN: usize = 200_000;

/// What may be wrong with the boxes that the library draws, by the numbers it says of each.
#[derive(Default)]
pub struct Boxes {
    known: HashMap<[u64; 4], Taken>,
    others: Taken,
}

impl Boxes {
    /// Notes what a path is that the library takes for a box. Another path may give the same one.
    pub fn note(&mut self, own: Rect, taken: Taken) {
        if taken.off == 0.0 && !taken.is_open {
            return;
        }
        let is_full = self.known.len() >= MAX_KNOWN;
        let known = match self.known.get_mut(&name_of(own)) {
            Some(known) => known,
            None if is_full => &mut self.others,
            None => self.known.entry(name_of(own)).or_default(),
        };
        known.off = known.off.max(taken.off);
        known.askew = known.askew.max(taken.askew);
        known.is_open |= taken.is_open;
    }

    /// What may be wrong with a box that the library draws.
    pub fn of(&self, own: Rect) -> Taken {
        let known = self.known.get(&name_of(own));
        known.copied().unwrap_or(self.others)
    }
}

/// The numbers of a box. The library reads each one from the file as Delego does.
fn name_of(own: Rect) -> [u64; 4] {
    // There are two noughts.
    [own.x0, own.y0, own.x1, own.y1].map(|number| (number + 0.0).to_bits())
}

/// How far beyond a path the corners of a line may go, for each unit that it is wide.
pub fn reach_of(line: &StrokeProps) -> f64 {
    match line.line_join {
        Join::Miter => f64::from(line.miter_limit).max(1.0),
        _ => 1.0,
    }
}

/// The path that instructions make, as far as the library may take it for a box.
#[derive(Default)]
pub struct Path {
    corners: Vec<Point>,
    is_closed: bool,
    /// Whether it is something else for sure, or a box that is said to be one.
    is_other: bool,
}

/// A path that the library takes for a box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Taken {
    /// How far a line goes to the side, at most, that should be level or upright.
    pub off: f64,
    /// The same for each unit that it is long.
    askew: f64,
    /// Whether it only comes back to its beginning.
    pub is_open: bool,
}

impl Taken {
    /// How far from the box that is what the path draws, by the path's own numbers.
    pub fn strays(&self, mode: &DrawMode) -> f64 {
        let (DrawMode::Stroke(line) | DrawMode::FillAndStroke(_, line)) = mode else {
            return self.off;
        };
        let miter = f64::from(line.miter_limit);
        // Whether the corner has its point, or is cut, may be another thing than for a box.
        let is_at_limit = (miter - SQRT_2).abs() <= 2.0 * self.askew;
        let turns = match line.line_join {
            _ if self.askew == 0.0 => 0.0,
            Join::Miter if is_at_limit => self.reach(line),
            _ if self.askew > FLAT => self.reach(line),
            _ => 2.0 * self.askew,
        };
        self.off + f64::from(line.line_width) * turns
    }

    /// How far beyond the path a line around it may go, for each unit that it is wide.
    pub fn reach(&self, line: &StrokeProps) -> f64 {
        match self.askew > FLAT {
            true => reach_of(line),
            // Its corners are nearly square.
            false => 1.0,
        }
    }
}

impl Path {
    pub fn is_begun(&self) -> bool {
        self.is_other || !self.corners.is_empty()
    }

    /// Goes on as an instruction says.
    pub fn go_on(&mut self, word: &[u8], operands: &[Value]) {
        let at = match operands {
            [x, y] => x.number().zip(y.number()),
            _ => None,
        };
        match (word, at) {
            (b"h", _) => self.is_closed |= !self.corners.is_empty(),
            (b"m", Some(at)) if !self.is_begun() => self.corners.push(at.into()),
            // Without a beginning there is no line.
            (b"l" | b"c" | b"v" | b"y", _) if !self.is_begun() => {}
            (b"l", Some(at)) if !self.is_closed && self.corners.len() < 5 => {
                self.corners.push(at.into());
            }
            _ => self.is_other = true,
        }
    }

    /// What the library takes for a box, once it is drawn, and which one.
    pub fn taken(&self) -> Option<(Rect, Taken)> {
        let first = *self.corners.first()?;
        let last = *self.corners.last()?;
        let back = apart(last, first);
        let is_back = back.x.max(back.y) <= NOTHING + BESIDE;
        let is_open = match (self.corners.len(), self.is_closed) {
            (4, true) => false,
            (5, false) if is_back => true,
            _ => return None,
        };
        if self.is_other {
            return None;
        }
        let mut off = if is_open { back.x.max(back.y) } else { 0.0 };
        let mut askew = 0.0_f64;
        let next = self.corners.iter().skip(1).chain([&first]);
        for (from, to) in self.corners.iter().zip(next).take(4) {
            let way = apart(*from, *to);
            let is_level = way.y <= NOTHING + BESIDE && way.x >= NOTHING - BESIDE;
            let is_upright = way.x <= NOTHING + BESIDE && way.y >= NOTHING - BESIDE;
            let (long, side) = match (is_level, is_upright) {
                (true, _) => (way.x, way.y),
                (_, true) => (way.y, way.x),
                _ => return None,
            };
            off = off.max(side);
            askew = askew.max(side / long);
        }
        let around = Rect::from_points(first, first);
        let around = self
            .corners
            .iter()
            .fold(around, |all, at| all.union_pt(*at));
        let taken = Taken {
            off,
            askew,
            is_open,
        };
        Some((around, taken))
    }
}

fn apart(from: Point, to: Point) -> Vec2 {
    Vec2::new((to.x - from.x).abs(), (to.y - from.y).abs())
}

#[cfg(test)]
mod tests {
    use super::super::tokens::number_of;
    use super::*;
    use hayro_interpret::FillRule;

    fn box_of(path: &str) -> Option<(Rect, Taken)> {
        let mut own = Path::default();
        let mut operands = Vec::new();
        for word in path.split_whitespace() {
            match number_of(word.as_bytes()) {
                Some(number) => operands.push(Value::Real(number)),
                None => own.go_on(word.as_bytes(), &std::mem::take(&mut operands)),
            }
        }
        own.taken()
    }

    /// How far off a path is that the library takes for a box, and whether it is open.
    fn taken(path: &str) -> Option<(f64, bool)> {
        box_of(path).map(|(_, own)| (own.off, own.is_open))
    }

    #[test]
    fn a_box_from_the_lesser_nought_is_the_same_box() {
        let mut all = Boxes::default();
        let (own, taken) = box_of("0 0 m 2 0.0039 l 2 1 l 0 1 l h").expect("a box");
        all.note(own, taken);
        let same = Rect::new(-0.0, own.y0, own.x1, own.y1);
        assert_eq!(all.of(same), taken);
        assert_eq!(all.of(own), taken);
        assert_eq!(all.of(own.inflate(1.0, 1.0)), Taken::default());
    }

    #[test]
    fn a_path_is_taken_for_a_box_as_the_library_takes_it() {
        let closed = "0 0 m 2 0 l 2 1 l 0 1 l h";
        assert_eq!(taken(closed), Some((0.0, false)));
        assert_eq!(taken(&format!("{closed} h")), Some((0.0, false)));
        assert_eq!(taken("0 0 m 2 0 l 2 1 l 0 1 l 0 0 l"), Some((0.0, true)));
        for (off, is_open) in [
            ("0 0 m 2 0.0039 l 2 1 l 0 1 l h", false),
            ("0 0.0039 m 0 1 l 2 1 l 2 0 l h", false),
            ("0 0 m 2 0 l 2.0039 1 l 0 1 l 0 0 l", true),
            ("0 0 m 2 0 l 2 1 l 0 1 l 0.0039 0 l", true),
        ] {
            let own = taken(off).expect("a box");
            assert!((own.0 - 0.0039).abs() < 1e-9 && own.1 == is_open, "{own:?}");
        }
        // Before the beginning nothing is drawn.
        for before in ["1 1 l", "0 0 1 1 1 1 c", "1 1 1 1 v", "1 1 1 1 y", "h"] {
            assert_eq!(taken(&format!("{before} {closed}")), Some((0.0, false)));
        }
        for no_box in [
            "0 0 m 2 0 l 2 1 l 0 1 l",
            "0 0 m 2 0 l 2 1 l 0 1 l 0 0 l h",
            "0 0 m 2 0 l 2 1 l 0 1 l 0 0 l 0 0 l",
            "0 0 m 2 0 l 2 1 l h 0 1 l",
            "0 0 m 0 0 m 2 0 l 2 1 l 0 1 l h",
            "0 0 1 1 re 0 0 m 2 0 l 2 1 l 0 1 l h",
            "0 0 m 2 0.004 l 2 1 l 0 1 l h",
            "0 0 m 2 0 l 2.004 1 l 0 1 l h",
            "0 0 m 2 0 l 2 1 l 0 1 l 0.004 0 l",
            "0 0 m 2 0 l 2 1 l 2 1 0 1 0 1 c h",
            "2 0 l 2 1 l 0 1 l 0 0 l h",
        ] {
            assert_eq!(taken(no_box), None, "{no_box}");
        }
    }

    #[test]
    fn a_line_strays_as_far_as_the_corners_that_it_goes_around() {
        let line = |line_join: Join, miter_limit: f32| {
            DrawMode::Stroke(StrokeProps {
                line_width: 10.0,
                line_join,
                miter_limit,
                ..StrokeProps::default()
            })
        };
        let strays = |path: &str, mode: DrawMode| box_of(path).expect("a box").1.strays(&mode);
        let is_about = |own: f64, all: f64| assert!((own - all).abs() < 1e-3, "{own} {all}");
        let filled = || DrawMode::Fill(FillRule::NonZero);
        let square = "0 0 m 4 0 l 4 4 l 0 4 l h";
        for mode in [
            filled(),
            line(Join::Miter, 1.4143),
            line(Join::Miter, 100.0),
        ] {
            assert_eq!(strays(square, mode), 0.0);
        }
        // A side of four that goes up a little, and one that goes up as far as it is long.
        let nearly = "0 0 m 4 0.0039 l 4 4 l 0 4 l h";
        is_about(strays(nearly, filled()), 0.0039);
        is_about(strays(nearly, line(Join::Miter, 100.0)), 0.0234);
        is_about(strays(nearly, line(Join::Miter, 1.415)), 10.0039);
        is_about(strays(nearly, line(Join::Miter, 1.413)), 10.0039);
        is_about(strays(nearly, line(Join::Miter, 1.41)), 0.0234);
        is_about(strays(nearly, line(Join::Bevel, 1.4143)), 0.0234);
        let corner = "0 0 m .0039 .0039 l 0 .0078 l -.0039 .0039 l h";
        assert_eq!(box_of(corner), None);
        let corner = "0 0 m .00392 .0039 l .00002 .00782 l -.0039 .00392 l h";
        is_about(strays(corner, filled()), 0.0039);
        is_about(strays(corner, line(Join::Miter, 100.0)), 1000.0039);
        is_about(strays(corner, line(Join::Miter, 0.5)), 10.0039);
        is_about(strays(corner, line(Join::Round, 100.0)), 10.0039);
    }

    #[test]
    fn each_box_is_known_by_its_numbers() {
        let mut boxes = Boxes::default();
        let mut note = |path: &str| {
            let (own, taken) = box_of(path).expect("a box");
            boxes.note(own, taken);
        };
        note("0 0 m 2 0 l 2 1 l 0 1 l h");
        note("5 0 m 7 0 l 7 1 l 5 1 l 5 0 l");
        note("5 0 m 7 .002 l 7 1 l 5 1 l h");
        note("5 .001 m 7 0 l 7 1 l 5 1 l h");
        note("-0 0 m 9 .003 l 9 1 l 0 1 l h");
        let of = |x0, y0, x1, y1| {
            let own = boxes.of(Rect::new(x0, y0, x1, y1));
            (own.off, own.is_open)
        };
        assert_eq!(boxes.known.len(), 2);
        assert_eq!(of(0.0, 0.0, 2.0, 1.0), (0.0, false));
        assert_eq!(of(5.0, 0.0, 7.0, 1.0), (0.002, true));
        assert_eq!(of(0.0, 0.0, 9.0, 1.0), (0.003, false));
        assert_eq!(of(5.0, 0.0, 7.0, 1.001), (0.0, false));
        // Of very many, all others are as wrong as the worst.
        let slope = |nth: usize| Taken {
            off: 0.001 * (nth % 3) as f64,
            is_open: true,
            ..Taken::default()
        };
        let at = |nth: usize| Rect::new(100.0, 0.0, 101.0 + nth as f64, 1.0);
        (0..=MAX_KNOWN).for_each(|nth| boxes.note(at(nth), slope(nth)));
        assert_eq!(boxes.known.len(), MAX_KNOWN);
        assert_eq!(boxes.of(at(0)).off, 0.0);
        assert_eq!(boxes.of(at(2)).off, 0.002);
        assert_eq!(boxes.of(at(MAX_KNOWN + 7)).off, 0.002);
    }
}
