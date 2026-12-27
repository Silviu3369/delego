//! What a wide line fills (M10 T10.6; ADR-037, 7): a box along each straight part of it, what stands
//! out at its corners, and its ends.
//!
//! The library makes one outline of all that, which goes around what it fills once. Where the line
//! is wider than a turn of it is round, the two sides of that outline pass each other and it says
//! that nothing is there. Programs fill such places. So here a line is made of pieces, and what is
//! in any of them is in the line.
//!
//! Programs do not draw all lines alike. What some of them leave out is held apart: lines without
//! length, corners whose point is named twice, the corner where a line comes back to its beginning
//! and is not closed, the inner side of a curve that is tighter than the line is wide, the outer
//! side of one that is much tighter, and points that go out very far.

use super::covers::stretches;
use super::sight::{Area, MAX_CORNERS, Patches};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::StrokeProps;
use hayro_interpret::kurbo::{
    Affine, BezPath, Cap, CubicBez, Join, ParamCurve, PathEl, Point, QuadBez, Vec2,
};
use std::f64::consts::PI;

/// How far from a curve the straight lines may be that stand for it, in points.
const TOLERANCE: f64 = 0.05;
/// How far off the end of a curve's straight part may be at the sides of the line, in points.
const ASKEW: f64 = 0.25;
/// The most straight parts that a curve has for the sake of its sides, and of its own.
const MAX_FOR_SIDES: f64 = 500.0;
const MAX_OF_CURVE: f64 = 2_000.0;
/// The most pieces of a circle.
const MAX_OF_CIRCLE: f64 = 500.0;
/// A turn whose sides are no further apart than this, in points, leaves no gap.
const NO_GAP: f64 = 1e-7;
/// The length that the library gives to a line without any.
const LIBRARYS_LENGTH: Vec2 = Vec2::new(0.0001, 0.0);
/// Where a line is more than this many times as wide as its curve's radius, some programs make the
/// curve of so few straight parts that much is missing at its outer side.
const TIGHT: f64 = 4.0;
/// The most straight parts of a line. Each fills a patch of four corners.
const MAX_STRETCHES: usize = MAX_CORNERS / 4;
/// From this turn on programs differ where a point is named twice.
const SHARP: f64 = PI / 3.0;
/// A corner whose point is further out than this many times half the line's width is left out by
/// some programs, and with two such corners the whole line is.
const FAR: f64 = 100.0;

/// What a line fills.
pub struct Wide {
    /// In every program.
    pub sure: Area,
    /// In some.
    pub unsure: Option<Area>,
}

/// What a line along a path fills, as it is on the page. The path is not yet turned.
pub fn around(path: &BezPath, stroke: &StrokeProps, transform: Affine) -> Read<Wide> {
    let [large, _] = stretches(transform);
    let half = f64::from(stroke.line_width) / 2.0;
    let mut wide = Filler {
        half,
        large,
        join: stroke.line_join,
        cap: stroke.line_cap,
        miter: f64::from(stroke.miter_limit),
        goes_far: false,
        left: MAX_STRETCHES,
        sure: Patches::on(transform),
        unsure: Patches::on(transform),
    };
    let mut run = Run::default();
    for part in path.elements() {
        match *part {
            PathEl::MoveTo(to) => {
                wide.fill(&run)?;
                run = Run {
                    begun: to,
                    at: to,
                    is_begun: true,
                    ..Run::default()
                };
            }
            PathEl::LineTo(to) => {
                wide.count(1)?;
                run.go_to(to);
            }
            PathEl::QuadTo(mid, to) => {
                let own = QuadBez::new(run.at, mid, to);
                let bend = turn(run.at, mid, to) * 2.0;
                let count = wide.parts(bend, &[run.at, mid, to])?;
                run.bend(count, |part| own.eval(part));
            }
            PathEl::CurveTo(one, two, to) => {
                let own = CubicBez::new(run.at, one, two, to);
                let bend = turn(run.at, one, two).max(turn(one, two, to)) * 6.0;
                let count = wide.parts(bend, &[run.at, one, two, to])?;
                run.bend(count, |part| own.eval(part));
            }
            PathEl::ClosePath => {
                run.close();
                wide.fill(&run)?;
                run = Run {
                    begun: run.begun,
                    at: run.begun,
                    ..Run::default()
                };
            }
        }
    }
    wide.fill(&run)?;
    if wide.goes_far {
        let sure = std::mem::replace(&mut wide.sure, Patches::on(transform));
        wide.unsure.append(sure);
    }
    let unsure = (!wide.unsure.is_empty()).then(|| Area::of_patches(wide.unsure));
    Ok(Wide {
        sure: Area::of_patches(wide.sure),
        unsure,
    })
}

/// What the lines around a box fill, of which nobody knows where they begin and whether they are
/// closed there. Two ends stand at that corner then, which leave some of it free.
pub fn around_open_box(path: &BezPath, stroke: &StrokeProps, transform: Affine) -> Read<Wide> {
    let mut sides = BezPath::new();
    for own in path.segments() {
        sides.move_to(own.start());
        sides.line_to(own.end());
    }
    let flat = StrokeProps {
        line_cap: Cap::Butt,
        ..stroke.clone()
    };
    Ok(Wide {
        sure: around(&sides, &flat, transform)?.sure,
        ..around_dashed_box(path, stroke, transform)?
    })
}

/// All that the lines around a box may fill, however they begin and end and wherever there are gaps.
pub fn around_dashed_box(path: &BezPath, stroke: &StrokeProps, at: Affine) -> Read<Wide> {
    let pointed = StrokeProps {
        line_join: Join::Miter,
        miter_limit: 2.0,
        ..stroke.clone()
    };
    Ok(Wide {
        sure: Area::nothing(),
        unsure: Some(around(path, &pointed, at)?.sure),
    })
}

/// How far three points are from standing in one line, one as far from the next as the other.
fn turn(a: Point, b: Point, c: Point) -> f64 {
    (a.to_vec2() - 2.0 * b.to_vec2() + c.to_vec2()).hypot()
}

/// A part of a path that is drawn without a gap, as straight lines.
#[derive(Default)]
struct Run {
    begun: Point,
    at: Point,
    /// Those that have a length.
    stretches: Vec<Stretch>,
    is_begun: bool,
    /// Whether anything goes on from its beginning.
    is_drawn: bool,
    is_closed: bool,
    is_begun_twice: bool,
}

struct Stretch {
    from: Point,
    to: Point,
    /// Whether the next one is of the same curve.
    is_within: bool,
    /// Whether a line without length comes after it.
    is_named_twice: bool,
}

impl Stretch {
    fn long(&self) -> f64 {
        (self.to - self.from).hypot()
    }

    fn along(&self) -> Vec2 {
        (self.to - self.from) / self.long()
    }
}

impl Run {
    /// Goes straight on. Whether that has a length.
    fn go(&mut self, to: Point, is_within: bool) -> bool {
        if to == self.at + LIBRARYS_LENGTH {
            return false;
        }
        let from = std::mem::replace(&mut self.at, to);
        let own = Stretch {
            from,
            to,
            is_within,
            is_named_twice: false,
        };
        let is_long = own.long() > 0.0;
        if is_long {
            self.stretches.push(own);
        }
        is_long
    }

    fn go_to(&mut self, to: Point) {
        self.is_drawn = true;
        if !self.go(to, false) {
            match self.stretches.last_mut() {
                Some(last) => last.is_named_twice = true,
                None => self.is_begun_twice = true,
            }
        }
    }

    fn bend(&mut self, count: usize, at: impl Fn(f64) -> Point) {
        self.is_drawn = true;
        for nth in 1..=count {
            self.go(at(nth as f64 / count as f64), nth < count);
        }
    }

    fn close(&mut self) {
        self.go(self.begun, false);
        self.is_closed = true;
    }
}

struct Filler {
    /// Half as wide as the line, before the page is turned.
    half: f64,
    /// How much the page makes things larger, along the way it does most.
    large: f64,
    join: Join,
    cap: Cap,
    miter: f64,
    /// Whether a point of it goes out very far.
    goes_far: bool,
    /// How many straight parts it may still have.
    left: usize,
    sure: Patches,
    unsure: Patches,
}

impl Filler {
    fn count(&mut self, stretches: usize) -> Read<()> {
        let left = self.left.checked_sub(stretches);
        self.left = left.ok_or(refused(Why::TooLarge))?;
        Ok(())
    }

    /// How many straight parts stand for a curve through these points, that bends as much.
    fn parts(&mut self, bend: f64, points: &[Point]) -> Read<usize> {
        let own = (bend * self.large / (8.0 * TOLERANCE)).sqrt().ceil();
        if own > MAX_OF_CURVE {
            return Err(refused(Why::TooLarge));
        }
        let legs = points.windows(2).map(|two| two[1] - two[0]);
        let legs: Vec<Vec2> = legs.filter(|leg| leg.hypot() > 0.0).collect();
        let turns = legs.windows(2).map(|two| turned(two[0], two[1]).abs());
        let sides = turns.sum::<f64>() * self.half * self.large / (2.0 * ASKEW);
        let count = own.max(sides.ceil().min(MAX_FOR_SIDES)).max(1.0) as usize;
        self.count(count)?;
        Ok(count)
    }

    fn fill(&mut self, run: &Run) -> Read<()> {
        let (Some(first), Some(last)) = (run.stretches.first(), run.stretches.last()) else {
            return self.dot(run);
        };
        for own in &run.stretches {
            let side = self.side(own.along());
            let sides = [
                own.from - side,
                own.to - side,
                own.to + side,
                own.from + side,
            ];
            self.sure.add(&sides)?;
        }
        for two in run.stretches.windows(2) {
            self.corner(&two[0], &two[1], two[0].is_named_twice)?;
        }
        if !run.is_closed {
            let ends = [(first.from, -first.along()), (last.to, last.along())];
            let ends = ends.map(|(at, way)| self.end(at, way));
            // Where it comes back to its beginning some programs close it, and draw no ends.
            let is_back = last.to == first.from;
            let close = self.outer(last.to, [last.along(), first.along()], self.join);
            let to = if is_back {
                &mut self.unsure
            } else {
                &mut self.sure
            };
            for own in ends.iter().chain(is_back.then_some(&close)) {
                to.add(own)?;
            }
            return Ok(());
        }
        // A box without height or width goes back where it came from at both ends.
        let is_back = last.along().dot(first.along()) < -0.999;
        let is_box = is_back && run.stretches.iter().any(|own| own.is_named_twice);
        self.corner(last, first, run.is_begun_twice || is_box)
    }

    /// From the middle of the line to its left side.
    fn side(&self, along: Vec2) -> Vec2 {
        Vec2::new(-along.y, along.x) * self.half
    }

    /// A line without length. A round end makes a dot of it, and a square one or a closed line does
    /// so in some programs. One that is only begun may have been closed: the library does not tell.
    fn dot(&mut self, run: &Run) -> Read<()> {
        let is_round = self.cap == Cap::Round;
        if is_round && run.is_drawn {
            for from in [self.half, -self.half] {
                let from = Vec2::new(from, 0.0);
                self.sure.add(&self.circle(run.begun, from, PI))?;
            }
        }
        let is_there = match run.is_drawn {
            true => run.is_closed || self.cap == Cap::Square,
            false => run.is_begun && is_round,
        };
        match is_there {
            true => self.beyond(run.begun - Vec2::new(self.half, 0.0), Vec2::new(2.0, 0.0)),
            false => Ok(()),
        }
    }

    /// As far as half the line's width from a place, or as many times that: as wide as the line.
    fn beyond(&mut self, from: Point, way: Vec2) -> Read<()> {
        let side = self.side(way / way.hypot());
        let to = from + way * self.half;
        self.unsure
            .add(&[from - side, to - side, to + side, from + side])
    }

    /// An end of the line, which goes on this way.
    fn end(&self, at: Point, way: Vec2) -> Vec<Point> {
        let side = self.side(way);
        let to = at + way * self.half;
        match self.cap {
            Cap::Butt => Vec::new(),
            Cap::Round => self.circle(at, -side, PI),
            Cap::Square => vec![at - side, to - side, to + side, at + side],
        }
    }

    /// What stands out where one part of the line goes on to the next.
    fn corner(&mut self, before: &Stretch, after: &Stretch, is_named_twice: bool) -> Read<()> {
        let (at, ways) = (before.to, [before.along(), after.along()]);
        let turn = turned(ways[0], ways[1]);
        let shorter = before.long().min(after.long());
        if before.is_within {
            let own = self.outer(at, ways, Join::Round);
            match shorter * TIGHT < turn.abs() * self.half * 2.0 {
                true => self.unsure.add(&own)?,
                false => self.sure.add(&own)?,
            }
            // The inner side is in the parts themselves, where they are long enough.
            let back = self.half * turn.abs().min(PI / 2.0).sin();
            if shorter < back {
                let inner = self.side(ways[0]) * turn.signum();
                self.unsure.add(&self.circle(at, inner, turn))?;
            }
            return Ok(());
        }
        let own = self.outer(at, ways, self.join);
        if self.join == Join::Miter && (FAR..=self.miter).contains(&self::far(turn)) {
            self.goes_far = true;
        }
        if !is_named_twice || self.join == Join::Round || turn.abs() < SHARP {
            return self.sure.add(&own);
        }
        // Some programs cut it, and some go on beyond it both ways.
        self.sure.add(&self.outer(at, ways, Join::Bevel))?;
        self.unsure.add(&own)?;
        self.beyond(at, ways[0])?;
        self.beyond(at, -ways[1])
    }

    /// What is between the outer sides of two parts of the line that meet here.
    fn outer(&self, at: Point, ways: [Vec2; 2], join: Join) -> Vec<Point> {
        let turn = turned(ways[0], ways[1]);
        if turn.abs() * self.half * self.large < NO_GAP {
            return Vec::new();
        }
        let [from, to] = ways.map(|way| self.side(way) * -turn.signum());
        let point = far(turn);
        match join {
            Join::Round => self.circle(at, from, turn),
            Join::Miter if (0.0..=self.miter).contains(&point) => {
                let tip = (from + to) * (point * point / 2.0);
                vec![at, at + from, at + tip, at + to]
            }
            _ => vec![at, at + from, at + to],
        }
    }

    /// A piece of a circle around a place, from one side of it.
    fn circle(&self, at: Point, from: Vec2, turn: f64) -> Vec<Point> {
        let wide = from.hypot() * self.large;
        let step = 2.0 * (1.0 - TOLERANCE / wide.max(TOLERANCE)).acos();
        let count = (turn.abs() / step).ceil().clamp(1.0, MAX_OF_CIRCLE);
        let corner = |nth: usize| {
            let (sin, cos) = (turn * nth as f64 / count).sin_cos();
            at + Vec2::new(from.x * cos - from.y * sin, from.x * sin + from.y * cos)
        };
        std::iter::once(at)
            .chain((0..=count as usize).map(corner))
            .collect()
    }
}

/// How far out the point of a corner is, for each half of the line's width.
fn far(turn: f64) -> f64 {
    1.0 / (turn / 2.0).cos()
}

/// How far to the left one way turns from another.
fn turned(from: Vec2, to: Vec2) -> f64 {
    from.cross(to).atan2(from.dot(to))
}

#[cfg(test)]
mod tests {
    use super::super::sight::stir;
    use super::*;
    use hayro_interpret::kurbo::{ParamCurveNearest as _, PathSeg};

    fn stroke(width: f64, join: Join, cap: Cap) -> StrokeProps {
        StrokeProps {
            line_width: width as f32,
            line_cap: cap,
            line_join: join,
            miter_limit: 10.0,
            ..StrokeProps::default()
        }
    }

    /// Which of these places a line holds for sure (`#`), in some programs (`?`), or not.
    fn drawn(path: &str, stroke: &StrokeProps, places: &[(f64, f64)]) -> String {
        let path = BezPath::from_svg(path).expect("a path");
        let own = around(&path, stroke, Affine::IDENTITY).expect("a line");
        let sign = |(x, y): &(f64, f64)| {
            let at = Point::new(*x, *y);
            let is_unsure = own.unsure.as_ref().is_some_and(|area| area.holds(at));
            match own.sure.holds(at) {
                true => '#',
                false if is_unsure => '?',
                false => '.',
            }
        };
        places.iter().map(sign).collect()
    }

    /// With round corners and ends a line fills all that is no further from its path than half its
    /// width, however short or bent that is, and nothing else.
    #[test]
    fn a_line_fills_all_that_is_near_its_path() {
        let mut seed = 7;
        let mut any = |most: f64| {
            seed += 1;
            (stir(seed) >> 11) as f64 / 2_f64.powi(53) * most
        };
        let (mut sure, mut unsure) = (0, 0);
        for nth in 0..200 {
            let width = 2.0 + any(60.0);
            let point = [30.0, 6.0][nth % 2];
            let corners = [(); 4].map(|()| Point::new(any(point), any(point)));
            let mut path = BezPath::new();
            path.move_to(corners[0]);
            match nth % 5 {
                0 | 1 => path.curve_to(corners[1], corners[2], corners[3]),
                2 => path.quad_to(corners[1], corners[2]),
                _ => corners[1..].iter().for_each(|to| path.line_to(*to)),
            }
            if nth % 3 == 0 {
                path.close_path();
            }
            let turned = Affine::rotate(any(6.0)) * Affine::translate((any(9.0), 5.0));
            let own =
                around(&path, &stroke(width, Join::Round, Cap::Round), turned).expect("a line");
            let parts: Vec<_> = path.segments().collect();
            for _ in 0..200 {
                let at = Point::new(any(120.0) - 50.0, any(120.0) - 50.0);
                let off = |part: &PathSeg| part.nearest(at, 1e-6).distance_sq.sqrt();
                let off = parts.iter().map(off).fold(f64::MAX, f64::min) - width / 2.0;
                if off.abs() > 0.3 {
                    let is_sure = own.sure.holds(turned * at);
                    let area = own.unsure.as_ref();
                    let is_unsure = !is_sure && area.is_some_and(|area| area.holds(turned * at));
                    assert_eq!(is_sure || is_unsure, off < 0.0, "{nth} {at} {off}");
                    // Only where a curve is tight do programs differ.
                    assert!(!is_unsure || nth % 5 < 3, "{nth} {at} {off}");
                    sure += usize::from(is_sure);
                    unsure += usize::from(is_unsure);
                }
            }
        }
        assert!(
            sure > 3_000 && unsure > 0 && unsure < sure / 5,
            "{sure} {unsure}"
        );
    }

    #[test]
    fn a_line_has_so_many_parts_at_most() {
        let line = |parts: usize| {
            let mut path = BezPath::new();
            path.move_to((0.0, 0.0));
            (0..parts).for_each(|nth| path.line_to((nth as f64, 1.0)));
            around(
                &path,
                &stroke(2.0, Join::Bevel, Cap::Butt),
                Affine::IDENTITY,
            )
            .is_ok()
        };
        assert!(line(1000));
        assert!(!line(MAX_STRETCHES + 1));
        let mut curves = BezPath::new();
        curves.move_to((0.0, 0.0));
        for _ in 0..MAX_STRETCHES / 400 {
            curves.curve_to((9.0, 0.0), (0.0, 9.0), (0.0, 0.0));
        }
        let wide = stroke(500.0, Join::Round, Cap::Butt);
        assert!(around(&curves, &wide, Affine::IDENTITY).is_err());
    }

    #[test]
    fn corners_and_ends_are_as_the_format_says() {
        // To the right and then up: outside of the corner, at its tip, and before the beginning.
        let path = "M0,0 L100,0 L100,100";
        let places = [
            (103.0, -4.0),
            (108.0, -4.0),
            (109.0, -9.0),
            (-7.0, 7.0),
            (-9.0, 9.0),
        ];
        for (join, cap, own) in [
            (Join::Bevel, Cap::Butt, "#...."),
            (Join::Miter, Cap::Butt, "###.."),
            (Join::Round, Cap::Butt, "##..."),
            (Join::Bevel, Cap::Round, "#..#."),
            (Join::Bevel, Cap::Square, "#..##"),
        ] {
            assert_eq!(drawn(path, &stroke(20.0, join, cap), &places), own);
        }
        // Closed, its beginning is a corner like the others.
        let closed = "M0,0 L100,0 L100,100 L0,100 Z";
        let pointed = stroke(20.0, Join::Miter, Cap::Butt);
        assert_eq!(drawn(closed, &pointed, &places), "#####");
        assert_eq!(drawn(closed, &pointed, &[(50.0, 9.0), (50.0, 11.0)]), "#.");
        // One that turns back too sharply has no tip, however pointed the others are.
        let sharp = "M0,0 L100,0 L0,10";
        assert_eq!(drawn(sharp, &pointed, &[(100.3, 0.0), (115.0, 0.5)]), "#.");
        let limit = StrokeProps {
            miter_limit: 30.0,
            ..pointed.clone()
        };
        assert_eq!(drawn(sharp, &limit, &[(100.3, 0.0), (115.0, 0.5)]), "##");
        // One that goes out very far may not be there, and the line with it.
        let needle = |up: &str, miter_limit: f32| {
            let line = StrokeProps {
                miter_limit,
                ..pointed.clone()
            };
            let path = format!("M0,0 L100,0 L0,{up}");
            drawn(&path, &line, &[(99.0, 9.0), (100.05, 0.0), (300.0, 1.0)])
        };
        assert_eq!(needle("2.1", 1000.0), "###");
        assert_eq!(needle("1.9", 1000.0), "???");
        assert_eq!(needle("1.9", 104.0), "##.");
        assert_eq!(needle("1.9", 106.0), "???");
    }

    #[test]
    fn what_programs_draw_in_different_ways_is_unsure() {
        let line = |cap: Cap, join: Join| stroke(20.0, join, cap);
        // On a dot, at its side and at the corner of a square around it.
        let dot = |path: &str, own: &StrokeProps| {
            drawn(path, own, &[(50.0, 51.0), (58.0, 51.0), (59.0, 59.0)])
        };
        let (butt, round, square) = (Cap::Butt, Cap::Round, Cap::Square);
        for (path, cap, own) in [
            ("M50,50", round, "???"),
            ("M50,50", square, "..."),
            ("M50,50 L50,50", butt, "..."),
            ("M50,50 L50,50", round, "##."),
            ("M50,50 L50,50", square, "???"),
            // As the library names it.
            ("M50,50 L50.0001,50", round, "##."),
            ("M50,50 L50.0001,50", square, "???"),
            ("M50,50 C50,50 50,50 50,50", round, "##."),
            ("M50,50 L50,50 Z", butt, "???"),
            ("M50,50 L50,50 Z", round, "##?"),
            ("M50,50 Z", round, "???"),
            ("M50,50 Z", butt, "..."),
            ("M50,50 L50,50 L50,50 L50,50 Z", butt, "???"),
        ] {
            assert_eq!(dot(path, &line(cap, Join::Miter)), own, "{path} {cap:?}");
        }
        let far = [
            (39.0, 50.0),
            (41.0, 50.0),
            (59.0, 50.0),
            (61.0, 50.0),
            (80.0, 50.0),
        ];
        assert_eq!(
            drawn("M50,50 L50,50", &line(square, Join::Miter), &far),
            ".??.."
        );
        let corners = [(41.0, 41.0), (59.0, 41.0), (41.0, 59.0), (59.0, 59.0)];
        assert_eq!(
            drawn("M50,50 L50,50", &line(square, Join::Miter), &corners),
            "????"
        );
        // Beyond both ends of a box without height, and of one without width.
        let flat = "M20,50 L80,50 L80,50 L20,50 Z";
        let ends = [(11.0, 50.0), (50.0, 50.0), (89.0, 50.0), (91.0, 50.0)];
        assert_eq!(drawn(flat, &line(butt, Join::Miter), &ends), "?#?.");
        assert_eq!(drawn(flat, &line(butt, Join::Round), &ends), "###.");
        let upright = "M50,20 L50,20 L50,80 L50,80 Z";
        let ends = ends.map(|(x, y)| (y, x));
        assert_eq!(drawn(upright, &line(butt, Join::Bevel), &ends), "?#?.");
        // A line back and forth without a point named twice is drawn alike.
        let back = "M20,50 L80,50 Z";
        let ends = ends.map(|(x, y)| (y, x));
        assert_eq!(drawn(back, &line(butt, Join::Bevel), &ends), ".#..");
        // A sharp corner whose point is named twice, and one that hardly turns.
        let beyond = [(88.0, 45.0)];
        let sharp = "M20,50 L80,50 L80,50 L20,52";
        assert_eq!(drawn(sharp, &line(butt, Join::Bevel), &beyond), "?");
        assert_eq!(
            drawn(
                &sharp.replace(" L80,50 L80,50", " L80,50"),
                &line(butt, Join::Bevel),
                &beyond
            ),
            "."
        );
        // A square end reaches as far on both sides.
        let end = [
            (82.0, 41.0),
            (89.0, 41.0),
            (82.0, 59.0),
            (89.0, 59.0),
            (91.0, 50.0),
        ];
        assert_eq!(
            drawn("M20,50 L80,50", &line(square, Join::Bevel), &end),
            "####."
        );
        // The tip of such a corner is cut by some, and what is within the cut is there.
        let twice = "M20,50 L80,50 L80,50 L80,110";
        let corner = [(84.0, 47.0), (89.0, 41.0)];
        assert_eq!(drawn(twice, &line(butt, Join::Miter), &corner), "#?");
        // The same where a closed line begins.
        let begun = "M80,50 L80,50 L80,110 L20,50 Z";
        assert_eq!(drawn(begun, &line(butt, Join::Miter), &corner), "#?");
        let once = begun.replace(" L80,50", "");
        assert_eq!(drawn(&once, &line(butt, Join::Miter), &corner), "##");
        assert_eq!(drawn(twice, &line(butt, Join::Round), &corner), "#.");
        let once = twice.replace(" L80,50 L80,50", " L80,50");
        assert_eq!(drawn(&once, &line(butt, Join::Miter), &corner), "##");
        // Where a line comes back to its beginning without being closed, some close it.
        let back = "M20,20 L80,20 L80,80 L20,80 L20,20";
        let corners = [(13.0, 13.0), (13.0, 25.0), (87.0, 13.0), (20.0, 50.0)];
        assert_eq!(drawn(back, &line(butt, Join::Miter), &corners), "?###");
        assert_eq!(drawn(back, &line(square, Join::Bevel), &corners), "?#.#");
        let beside = back.replace("L20,20", "L20,20.001");
        assert_eq!(drawn(&beside, &line(butt, Join::Miter), &corners), ".###");
        // Of the lines around a box nobody may know where they begin.
        let closed = BezPath::from_svg("M20,20 L80,20 L80,80 L20,80 Z").expect("a path");
        let own = around_open_box(&closed, &line(square, Join::Miter), Affine::IDENTITY);
        let own = own.expect("a line");
        for (at, is_sure, is_unsure) in [
            (Point::new(13.0, 13.0), false, true),
            (Point::new(87.0, 13.0), false, true),
            (Point::new(13.0, 25.0), true, true),
            (Point::new(50.0, 50.0), false, false),
        ] {
            assert_eq!(own.sure.holds(at), is_sure, "{at}");
            assert_eq!(
                own.unsure.as_ref().is_some_and(|own| own.holds(at)),
                is_unsure,
                "{at}"
            );
        }
        // The inner side of a curve that is tighter than the line is wide, beyond its ends.
        // So is the outer side of one much tighter.
        let tight = "M50,50 C50,56 40,56 40,50";
        let sides = [(45.0, 80.0), (45.0, 25.0)];
        for (width, join, own) in [
            (80.0, Join::Round, "??"),
            (80.0, Join::Miter, "??"),
            (80.0, Join::Bevel, "??"),
        ] {
            assert_eq!(drawn(tight, &stroke(width, join, butt), &sides), own);
        }
        let near = [(45.0, 60.0), (45.0, 63.0)];
        assert_eq!(drawn(tight, &stroke(14.0, Join::Miter, butt), &near), "#.");
        let wide = "M80,50 C80,100 10,100 10,50";
        assert_eq!(
            drawn(
                wide,
                &line(butt, Join::Miter),
                &[(45.0, 88.0), (45.0, 70.0)]
            ),
            "#."
        );
    }
}
