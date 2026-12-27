//! The thin lines a page draws beside its words (M10 T10.6; ADR-037, 6): one between two words of a
//! line stands between two cells of a table, however near these are to one another.

use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::kurbo::{BezPath, PathEl, Point, Rect, Vec2};

/// How thick a line is at most, and how long at least, in points.
const THICKEST: f64 = 3.0;
const SHORTEST: f64 = 3.0;
/// The most lines of a page.
const MAX_RULES: usize = 1_000_000;
/// Which part of a letter's height a line must stand beside, from the foot of the letter up, in
/// sizes of it.
const BESIDE: (f64, f64) = (0.1, 0.4);

/// The lines of a page that go straight across it or down.
#[derive(Default)]
pub struct Rules {
    all: Vec<[f32; 4]>,
    /// What was drawn last, with the pieces it goes on from, and whether that is in the list yet.
    last: Option<(Rect, bool)>,
}

/// Whether one piece goes on from others in the way of a line of dots or dashes: as wide as they
/// are, in the same place, and hardly further from them than its own length.
fn goes_on(before: Rect, own: Rect) -> bool {
    const ALIKE: f64 = 0.05;
    let is_line = |sides: [(f64, f64); 2], ends: [(f64, f64); 2]| {
        let [side, own_side] = sides;
        let [end, own_end] = ends;
        let between = (own_end.0 - end.1).max(end.0 - own_end.1);
        (side.0 - own_side.0).abs() < ALIKE
            && (side.1 - own_side.1).abs() < ALIKE
            && side.1 - side.0 <= THICKEST
            && between <= 1.5 * (own_end.1 - own_end.0)
    };
    let across = [before, own].map(|own| (own.x0, own.x1));
    let up = [before, own].map(|own| (own.y0, own.y1));
    is_line(across, up) || is_line(up, across)
}

impl Rules {
    /// Notes a line or a box as thin as one, where the page shows it. `is_seen` says whether a thin
    /// one stands out from what is below it.
    fn add(
        &mut self,
        bounds: Rect,
        seen: Rect,
        is_seen: &mut impl FnMut(Rect) -> bool,
    ) -> Read<()> {
        let is_in_sight = bounds.x0 <= seen.x1
            && bounds.x1 >= seen.x0
            && bounds.y0 <= seen.y1
            && bounds.y1 >= seen.y0;
        if !is_in_sight {
            return Ok(());
        }
        let own = bounds.intersect(seen);
        let is_thin = own.width().min(own.height()) <= THICKEST;
        if !own.is_finite() || is_thin && !is_seen(own) {
            return Ok(());
        }
        let (own, is_noted) = match self.last {
            Some((before, is_noted)) if goes_on(before, own) => (before.union(own), is_noted),
            _ => (own, false),
        };
        let (short, long) = (own.width().min(own.height()), own.width().max(own.height()));
        let is_a_rule = short <= THICKEST && long >= SHORTEST && long >= 2.0 * short;
        self.last = Some((own, is_a_rule));
        if !is_a_rule {
            return Ok(());
        }
        if is_noted {
            self.all.pop();
        } else if self.all.len() >= MAX_RULES {
            return Err(refused(Why::TooLarge));
        }
        self.all
            .push([own.x0, own.y0, own.x1, own.y1].map(|own| own as f32));
        Ok(())
    }

    /// Notes the shapes of a path that is filled.
    pub fn fill(
        &mut self,
        path: &BezPath,
        seen: Rect,
        mut is_seen: impl FnMut(Rect) -> bool,
    ) -> Read<()> {
        let mut shape: Option<Rect> = None;
        for part in path.elements() {
            let to = match part {
                PathEl::MoveTo(to) => {
                    if let Some(shape) = shape.replace(Rect::from_points(*to, *to)) {
                        self.add(shape, seen, &mut is_seen)?;
                    }
                    continue;
                }
                PathEl::LineTo(to) | PathEl::QuadTo(_, to) | PathEl::CurveTo(_, _, to) => *to,
                PathEl::ClosePath => continue,
            };
            shape = shape.map(|own| own.union_pt(to));
        }
        shape.map_or(Ok(()), |own| self.add(own, seen, &mut is_seen))
    }

    /// Notes the straight parts of a line.
    pub fn lines(
        &mut self,
        parts: &[(Point, Point)],
        width: f64,
        seen: Rect,
        mut is_seen: impl FnMut(Rect) -> bool,
    ) -> Read<()> {
        let half = width / 2.0;
        for (from, to) in parts {
            let way = *to - *from;
            // One that goes askew stands between no words.
            let by = match (way.x.abs() < THICKEST / 10.0, way.y.abs() < THICKEST / 10.0) {
                (true, false) => (half, 0.0),
                (false, true) => (0.0, half),
                _ => continue,
            };
            let own = Rect::from_points(*from, *to).inflate(by.0, by.1);
            self.add(own, seen, &mut is_seen)?;
        }
        Ok(())
    }

    /// The ones that stand across lines of text that go this way.
    pub fn across(&self, along: Vec2) -> Across {
        let next = Vec2::new(along.y, -along.x);
        // Text goes askew: so would the lines between its words.
        let is_level = along.x.abs().max(along.y.abs()) > 0.999_8;
        let of = |own: &[f32; 4]| {
            let [x0, y0, x1, y1] = own.map(f64::from);
            let own = Rect::new(x0, y0, x1, y1);
            let is_across = match along.x.abs() > along.y.abs() {
                true => own.height() > own.width(),
                false => own.width() > own.height(),
            };
            let ends = [Point::new(x0, y0), Point::new(x1, y1)].map(|end| end.to_vec2().dot(next));
            is_across.then(|| Standing {
                at: own.center().to_vec2().dot(along),
                from: ends[0].min(ends[1]),
                to: ends[0].max(ends[1]),
            })
        };
        let mut all: Vec<Standing> = match is_level {
            true => self.all.iter().filter_map(of).collect(),
            false => Vec::new(),
        };
        all.sort_by(|one, other| one.at.total_cmp(&other.at));
        Across(all)
    }
}

struct Standing {
    /// How far along the lines of text it stands, and from how far down to how far.
    at: f64,
    from: f64,
    to: f64,
}

/// Lines that stand across text, in the order in which it comes to them.
#[derive(Default)]
pub struct Across(Vec<Standing>);

impl Across {
    /// Whether one stands between two places of a line of text of this size that is so far down.
    pub fn is_between(
        &self,
        (from, to): (f64, f64),
        (down, size): (f64, f64),
        looks: &mut usize,
    ) -> Read<bool> {
        let first = self.0.partition_point(|own| own.at < from);
        let (low, high) = (down - BESIDE.0 * size, down - BESIDE.1 * size);
        for own in self.0[first..].iter().take_while(|own| own.at <= to) {
            *looks = looks.checked_sub(1).ok_or(refused(Why::TooLarge))?;
            if own.from <= high && own.to >= low {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Rect = Rect::new(0.0, 0.0, 600.0, 800.0);

    /// Whether a line stands between two places of text of 10 points at the height of 100.
    fn is_between(rules: &Rules, from: f64, to: f64) -> bool {
        let across = rules.across(Vec2::new(1.0, 0.0));
        across
            .is_between((from, to), (-100.0, 10.0), &mut 100)
            .expect("few")
    }

    fn a_box(bounds: Rect) -> BezPath {
        use hayro_interpret::kurbo::Shape;
        bounds.to_path(0.1)
    }

    #[test]
    fn a_thin_box_or_a_line_beside_the_text_stands_between_words() {
        let filled = |bounds: Rect| {
            let mut rules = Rules::default();
            rules.fill(&a_box(bounds), PAGE, |_| true).expect("few");
            is_between(&rules, 50.0, 60.0)
        };
        assert!(filled(Rect::new(55.0, 90.0, 56.0, 120.0)));
        // Too thick, beside other text, or before the words.
        assert!(!filled(Rect::new(51.0, 80.0, 58.0, 120.0)));
        assert!(!filled(Rect::new(55.0, 110.0, 56.0, 140.0)));
        assert!(!filled(Rect::new(48.0, 90.0, 49.0, 120.0)));
        // One along the text is none.
        assert!(!filled(Rect::new(40.0, 102.0, 70.0, 103.0)));

        let drawn = |from: (f64, f64), to: (f64, f64)| {
            let mut rules = Rules::default();
            let parts = [(from.into(), to.into())];
            rules.lines(&parts, 1.0, PAGE, |_| true).expect("few");
            is_between(&rules, 50.0, 60.0)
        };
        assert!(drawn((55.0, 120.0), (55.0, 90.0)));
        assert!(!drawn((52.0, 120.0), (58.0, 90.0)));
        assert!(!drawn((55.0, 101.0), (55.0, 103.0)));
    }

    #[test]
    fn each_shape_of_a_path_is_a_line_of_its_own() {
        let mut both = a_box(Rect::new(20.0, 90.0, 21.0, 120.0));
        both.extend(a_box(Rect::new(55.0, 90.0, 56.0, 120.0)));
        let mut rules = Rules::default();
        rules.fill(&both, PAGE, |_| true).expect("few");
        assert!(is_between(&rules, 50.0, 60.0) && is_between(&rules, 10.0, 30.0));
        assert!(!is_between(&rules, 30.0, 50.0));
        // Out of the window that it is drawn in.
        let mut rules = Rules::default();
        let beside = Rect::new(0.0, 0.0, 40.0, 800.0);
        rules.fill(&both, beside, |_| true).expect("few");
        assert!(!is_between(&rules, 50.0, 60.0));
    }

    #[test]
    fn pieces_one_after_the_other_are_one_line() {
        // Each a point wide and as high, from the foot of the letters up.
        let is_line = |step: f64, askew: f64, count: u32| {
            let mut rules = Rules::default();
            for nth in 0..count {
                let nth = f64::from(nth);
                let from = Point::new(55.0 + askew * nth, 95.0 + step * nth);
                rules
                    .fill(
                        &a_box(Rect::from_origin_size(from, (1.0, 1.0))),
                        PAGE,
                        |_| true,
                    )
                    .expect("few");
            }
            assert!(rules.all.len() <= 1, "{:?}", rules.all);
            is_between(&rules, 50.0, 60.0)
        };
        assert!(is_line(2.0, 0.0, 12) && is_line(2.4, 0.0, 6));
        assert!(!is_line(2.0, 0.0, 1));
        assert!(!is_line(3.0, 0.0, 12) && !is_line(2.0, 0.2, 12));
        // In the same path, and downwards.
        let mut dots = BezPath::new();
        for nth in (0..12).rev() {
            let from = Point::new(55.0, 95.0 + 2.0 * f64::from(nth));
            dots.extend(a_box(Rect::from_origin_size(from, (1.0, 1.0))));
        }
        let mut rules = Rules::default();
        rules.fill(&dots, PAGE, |_| true).expect("few");
        assert!(rules.all.len() == 1 && is_between(&rules, 50.0, 60.0));
    }

    #[test]
    fn text_that_goes_up_the_page_has_its_own() {
        let mut rules = Rules::default();
        let across = Rect::new(90.0, 55.0, 120.0, 56.0);
        rules.fill(&a_box(across), PAGE, |_| true).expect("few");
        assert!(!is_between(&rules, 0.0, 600.0));
        let upwards = rules.across(Vec2::new(0.0, 1.0));
        let is_there = |from, to| upwards.is_between((from, to), (100.0, 10.0), &mut 100);
        assert_eq!(is_there(50.0, 60.0).ok(), Some(true));
        assert_eq!(is_there(60.0, 70.0).ok(), Some(false));
    }
}
