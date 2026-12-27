//! What lies over each point of a letter, and what is left of the letter there (M10 T10.6;
//! ADR-037, 7). Several things that each let some of it through hide it together, and what is
//! drawn as one group is laid over it once, as clear as the whole group is.

use super::sight::{POINTS, Points};
use hayro_interpret::BlendMode;
use hayro_interpret::kurbo::Point;

/// A place of which less than a tenth comes through what is laid over it is not seen.
const THROUGH: f64 = 0.1;
/// Where this part of its light stands out from a ground that was made darker, it is seen. Between
/// the two some people see it on some screens.
const CLEAR: f64 = 0.3;
/// How much of what an eye sees comes from red, green and blue.
const LIGHT: [f64; 3] = [0.3, 0.59, 0.11];
/// What gives back less than this part of the light stands out from white paper.
const DARK: f64 = 0.7;
/// Numbers next to one another in the smaller kind they are kept in.
const NEARLY: f64 = 1e-6;
/// How far each part of a colour may be from white, and it is not seen on white.
const FAINT: f64 = 15.5 / 255.0;

/// How much something hides of what is below it.
#[derive(Clone, Copy)]
pub enum Hides<'c> {
    /// This part of it, from 0 to 1.
    Part(f64),
    /// At each place what this says.
    At(&'c dyn Fn(Point) -> f64),
    /// This part of it, by dashes so fine that nobody says where they are.
    Strewn(f64),
    /// It makes it darker by this part in some programs, and not in all.
    Mixed(f64),
    /// Nobody knows.
    Unknown,
}

/// Something that is laid over letters.
#[derive(Clone, Copy)]
pub struct Cover<'c> {
    pub hides: Hides<'c>,
    pub colour: [f64; 3],
    pub blend: BlendMode,
}

/// What is drawn together, as if it were one picture.
pub struct Group {
    pub alpha: f64,
    /// Whether it is laid on what is below it as it is.
    pub blend: BlendMode,
    /// Whether anyone can say what is seen of it without drawing it.
    pub is_known: bool,
    /// Whether what is in it does not mix with what is below it.
    pub is_isolated: bool,
    /// The first letter that is in it.
    pub from: usize,
}

/// How a cover works on what is below it.
#[derive(Clone, Copy)]
pub enum Laid<'c> {
    /// It hides some of it.
    Over(Hides<'c>),
    /// It only makes it darker: what is black stays, and what is white takes this colour, by this
    /// part. Of what a program draws by itself nobody is sure that it does so.
    Darker {
        colour: [f64; 3],
        part: f64,
        is_sure: bool,
        /// Whether it is the group around it that darkens, and it lies over what the group drew
        /// before as anything does.
        is_plain: bool,
    },
}

impl<'c> Cover<'c> {
    /// Whether it stands out from a ground that is so far from white.
    pub fn stands_out(&self, ground: [u8; 3]) -> bool {
        let ground = ground.map(|part| 1.0 - f64::from(part) / 255.0);
        let is_known = matches!(self.blend, BlendMode::Normal | BlendMode::Multiply);
        match self.hides {
            Hides::Part(part) if is_known => {
                part * (light_of(self.colour) - light_of(ground)).abs() >= 1.0 - DARK
            }
            _ => false,
        }
    }

    pub const UNKNOWN: Cover<'static> = Cover {
        hides: Hides::Unknown,
        colour: [1.0; 3],
        blend: BlendMode::Normal,
    };

    /// How it works on what is below these groups, which it is in.
    pub fn below(&self, groups: &[Group]) -> Laid<'c> {
        let mut blend = Some(self.blend);
        for group in groups.iter().rev() {
            blend = match (blend, group.blend) {
                (Some(BlendMode::Normal), theirs) => Some(theirs),
                // By itself it is as solid as any, and whoever draws it so did not mean that. In a
                // group that is not laid whole some programs draw it so as well.
                _ if group.is_isolated || group.alpha < 1.0 => None,
                (own, BlendMode::Normal) => own,
                (own, theirs) => own.filter(|own| *own == theirs),
            };
            if !group.is_known {
                blend = None;
            }
        }
        let is_plain = matches!(self.blend, BlendMode::Normal);
        match (blend, self.hides) {
            (Some(BlendMode::Multiply), Hides::Mixed(part)) => Laid::Darker {
                colour: self.colour,
                part,
                is_sure: false,
                is_plain,
            },
            (_, Hides::Mixed(_)) => Laid::Over(Hides::Unknown),
            (Some(BlendMode::Normal), hides) => Laid::Over(hides),
            (Some(BlendMode::Multiply), Hides::Part(part)) => Laid::Darker {
                colour: self.colour,
                part,
                is_sure: true,
                is_plain,
            },
            _ => Laid::Over(Hides::Unknown),
        }
    }
}

/// How light a colour is to an eye, from 0 to 1.
fn light_of(colour: [f64; 3]) -> f64 {
    colour.iter().zip(LIGHT).map(|(own, part)| own * part).sum()
}

/// How much of red, green and blue there is, of [`WHOLE`].
type Light = [u16; 3];
const WHOLE: f64 = u16::MAX as f64;
const WHITE: Light = [u16::MAX; 3];

/// What lies over the points of a letter.
#[derive(Clone)]
pub struct Veil {
    /// How much of each point comes through.
    through: [f32; POINTS],
    /// What is left of a white ground around it: red, green and blue. `None` as long as it is
    /// white.
    ground: Option<Box<[Light; POINTS]>>,
    /// How much of the letter fine dashes hide, all of them together.
    dashes: f32,
    /// Where nobody knows what lies there.
    unknown: Points,
    /// Where not all programs draw what lies there alike, and it hides the most as it is counted.
    in_doubt: Points,
    /// Those of them where the edge of a box, less than a dot of a screen away, is all that leaves
    /// it open.
    edges: Points,
    /// Whose it all is.
    by: By,
}

/// What lies over a letter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Nothing,
    /// Letters alone, and which is the last of them.
    Letter(u32),
    /// Something else as well.
    Other,
}

impl By {
    fn and(self, next: By) -> By {
        match (self, next) {
            (own, By::Nothing) => own,
            (By::Other, _) => By::Other,
            (_, next) => next,
        }
    }
}

/// What is known of a letter at a point.
#[derive(Debug, PartialEq)]
pub enum Left {
    Seen,
    Gone,
    Unsure,
    /// Gone where a program gives a box right beside it all the dots of the screen it touches.
    AtEdge,
}

impl Default for Veil {
    fn default() -> Veil {
        Veil {
            through: [1.0; POINTS],
            ground: None,
            dashes: 0.0,
            unknown: 0,
            in_doubt: 0,
            edges: 0,
            by: By::Nothing,
        }
    }
}

impl Veil {
    /// Notes what is laid next.
    pub fn is_laid_by(&mut self, by: By) {
        self.by = self.by.and(by);
    }

    pub fn by(&self) -> By {
        self.by
    }

    /// Gives the letter that lies over it another number.
    pub fn is_by_letter(&mut self, nth: u32) {
        self.by = By::Letter(nth);
    }

    /// Notes fine dashes that go over some of the letter.
    pub fn strew(&mut self, part: f64) {
        self.dashes += part as f32;
    }

    /// Lays something over one point. `is_again` says that a part of the same thing is there: some
    /// programs draw the two one over the other, and others both at once.
    pub fn lay(&mut self, nth: usize, laid: &Laid, at: Point, is_again: bool) {
        let bit: Points = 1 << nth;
        match laid {
            Laid::Over(Hides::Unknown | Hides::Mixed(_)) => self.unknown |= bit,
            Laid::Over(Hides::Part(part)) => self.hide(nth, *part, is_again),
            Laid::Over(Hides::At(part)) => self.hide(nth, part(at), is_again),
            Laid::Over(Hides::Strewn(part)) => {
                self.hide(nth, *part, is_again);
                // The dashes of one may stand in the gaps of another, or of its own way back.
                if is_again || 1.0 - f64::from(self.dashes) <= THROUGH + NEARLY {
                    self.through[nth] = 0.0;
                    self.doubt(bit);
                }
            }
            Laid::Darker {
                colour,
                part,
                is_sure,
                is_plain,
            } => {
                for (own, theirs) in self.ground_at(nth).iter_mut().zip(colour) {
                    let before = f64::from(*own);
                    let whole = if *is_plain { WHOLE } else { before };
                    *own = (before + part * (whole * theirs - before)).round() as u16;
                }
                if !is_sure {
                    self.doubt(bit);
                }
            }
        }
    }

    fn doubt(&mut self, bit: Points) {
        self.in_doubt |= bit;
        self.edges &= !bit;
    }

    /// Lays something over a point where some programs draw it and others do not. `is_edge` says
    /// that it is a box, whose edge is right beside the point.
    pub fn lay_in_doubt(&mut self, nth: usize, laid: &Laid, at: Point, is_edge: bool) {
        let bit: Points = 1 << nth;
        let was_open = self.in_doubt & !self.edges & bit != 0;
        self.lay(nth, laid, at, false);
        self.doubt(bit);
        if is_edge && !was_open {
            self.edges |= bit;
        }
    }

    /// Whether what darkens the ground below it leaves it light.
    pub fn is_light(&self) -> bool {
        (0..POINTS).all(|nth| {
            let ground = self.ground(nth).map(|part| f64::from(part) / WHOLE);
            light_of(ground) >= DARK
        })
    }

    fn ground_at(&mut self, nth: usize) -> &mut Light {
        &mut self.ground.get_or_insert_with(|| Box::new([WHITE; POINTS]))[nth]
    }

    fn ground(&self, nth: usize) -> Light {
        self.ground.as_ref().map_or(WHITE, |ground| ground[nth])
    }

    fn hide(&mut self, nth: usize, part: f64, is_again: bool) {
        let bit: Points = 1 << nth;
        if part >= 1.0 - THROUGH {
            // By itself it is enough.
            self.in_doubt &= !bit;
            self.edges &= !bit;
        } else if is_again {
            self.doubt(bit);
        }
        self.through[nth] *= (1.0 - part) as f32;
    }

    /// Lays a group that is drawn in another one over what that one drew before. Where both make
    /// what is below them darker, only drawing them would tell how much of it is left.
    pub fn lay_group_inside(&mut self, own: &Veil, alpha: f64, blend: BlendMode) {
        if matches!(blend, BlendMode::Normal) {
            let is_darker = |veil: &Veil, nth: usize| veil.ground(nth) != WHITE;
            let both = (0..POINTS).filter(|nth| is_darker(self, *nth) && is_darker(own, *nth));
            self.unknown |= both.map(|nth| 1 << nth).sum::<Points>();
        }
        self.lay_group(own, alpha);
    }

    /// Lays a group over what is below it, as clear as it is: `own` is what lies in it.
    pub fn lay_group(&mut self, own: &Veil, alpha: f64) {
        self.dashes += own.dashes * alpha as f32;
        self.by = self.by.and(own.by);
        self.unknown |= own.unknown;
        for nth in 0..POINTS {
            let bit: Points = 1 << nth;
            let through = f64::from(own.through[nth]);
            let light = |ground: u16| f64::from(ground) / WHOLE;
            let hides = alpha * (1.0 - through);
            let left = 1.0 - hides;
            if own.in_doubt & bit != 0 {
                let is_edge = own.edges & bit != 0 && self.in_doubt & !self.edges & bit == 0;
                self.doubt(bit);
                self.edges |= if is_edge { bit } else { 0 };
            } else if hides >= 1.0 - THROUGH {
                self.in_doubt &= !bit;
                self.edges &= !bit;
            }
            self.through[nth] *= left as f32;
            if left <= 0.0 || own.ground.is_none() {
                continue;
            }
            for (mine, theirs) in self.ground_at(nth).iter_mut().zip(own.ground(nth)) {
                let part = (1.0 - alpha + alpha * through * light(theirs)) / left;
                *mine = (f64::from(*mine) * part).round() as u16;
            }
        }
    }

    /// What is left of a letter of this colour at a point. `ink` is how far from white it is.
    pub fn left(&self, nth: usize, ink: [u8; 3]) -> Left {
        let bit: Points = 1 << nth;
        let own = ink.map(|part| f64::from(part) / 255.0);
        let stays = self.stays(nth, ink);
        let most = |parts: [f64; 3]| parts.into_iter().fold(0.0, f64::max);
        let is_gone =
            f64::from(self.through[nth]) <= THROUGH + NEARLY || most(stays) < THROUGH * most(own);
        let is_clear = light_of(stays) >= CLEAR * light_of(own);
        match (is_gone, self.in_doubt & bit != 0, self.unknown & bit != 0) {
            (true, false, _) => Left::Gone,
            (true, true, false) if self.edges & bit != 0 => Left::AtEdge,
            (true, true, _) | (_, _, true) => Left::Unsure,
            _ if !is_clear => Left::Unsure,
            _ => Left::Seen,
        }
    }

    /// Whether as little of it is left there as of white letters.
    pub fn is_faint(&self, nth: usize, ink: [u8; 3]) -> bool {
        let most = self.stays(nth, ink).into_iter().fold(0.0, f64::max);
        f64::from(self.through[nth]) * most <= FAINT
    }

    /// How far a letter stands out from its ground there, in red, green and blue, but for what
    /// hides both.
    fn stays(&self, nth: usize, ink: [u8; 3]) -> [f64; 3] {
        let ground = self.ground(nth);
        std::array::from_fn(|part| f64::from(ground[part]) / WHOLE * (f64::from(ink[part]) / 255.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: [u8; 3] = [255; 3];

    fn part(part: f64) -> Cover<'static> {
        Cover {
            hides: Hides::Part(part),
            colour: [1.0; 3],
            blend: BlendMode::Normal,
        }
    }

    fn group(alpha: f64, blend: BlendMode, is_isolated: bool) -> Group {
        Group {
            alpha,
            blend,
            is_known: true,
            is_isolated,
            from: 0,
        }
    }

    fn lay(veil: &mut Veil, laid: &Laid, is_again: bool) {
        veil.lay(0, laid, Point::ZERO, is_again);
    }

    #[test]
    fn covers_add_up_and_two_parts_of_one_thing_are_not_sure_to() {
        let half = part(0.6).below(&[]);
        let mut veil = Veil::default();
        lay(&mut veil, &half, false);
        lay(&mut veil, &half, false);
        assert_eq!(veil.left(0, BLACK), Left::Seen);
        lay(&mut veil, &half, false);
        assert_eq!(veil.left(0, BLACK), Left::Gone);
        let mut veil = Veil::default();
        lay(&mut veil, &half, false);
        lay(&mut veil, &half, true);
        assert_eq!(veil.left(0, BLACK), Left::Seen);
        lay(&mut veil, &half, false);
        assert_eq!(veil.left(0, BLACK), Left::Unsure);
        // Whatever is below something solid is gone for sure.
        lay(&mut veil, &part(0.9).below(&[]), false);
        assert_eq!(veil.left(0, BLACK), Left::Gone);
        let mut veil = Veil::default();
        lay(&mut veil, &Laid::Over(Hides::Unknown), false);
        assert_eq!(veil.left(0, BLACK), Left::Unsure);
        lay(&mut veil, &part(0.9).below(&[]), true);
        assert_eq!(veil.left(0, BLACK), Left::Gone);
    }

    #[test]
    fn a_group_is_laid_once_as_clear_as_it_is() {
        let mut own = Veil::default();
        lay(&mut own, &part(1.0).below(&[]), false);
        let mut below = Veil::default();
        below.lay_group(&own, 0.5);
        below.lay_group(&own, 0.5);
        assert!((below.through[0] - 0.25).abs() < 1e-6);
        below.lay_group(&own, 1.0);
        assert_eq!(below.left(0, BLACK), Left::Gone);
        // A group with a colour that darkens, at half.
        let mut own = Veil::default();
        let red = [1.0, 0.0, 0.0];
        let darker = |part| Laid::Darker {
            colour: red,
            part,
            is_sure: true,
            is_plain: false,
        };
        lay(&mut own, &darker(1.0), false);
        let mut below = Veil::default();
        below.lay_group(&own, 0.5);
        assert_eq!(below.ground(0), [65535, 32768, 32768]);
        assert_eq!(below.left(0, BLACK), Left::Seen);
        // Red letters are gone on a ground that red has darkened.
        assert_eq!(own.left(0, [0, 255, 255]), Left::Gone);
        assert_eq!(own.left(0, [255, 0, 0]), Left::Seen);
    }

    #[test]
    fn each_point_is_looked_at_by_itself() {
        let most = part(0.7).below(&[]);
        let mut veil = Veil::default();
        for nth in 0..4 {
            veil.lay(nth, &most, Point::ZERO, false);
            veil.lay(nth, &most, Point::ZERO, nth == 1);
        }
        let left = |veil: &Veil| [0, 1, 2, 3].map(|nth| veil.left(nth, BLACK));
        use Left::{Gone, Seen, Unsure};
        assert_eq!(left(&veil), [Gone, Unsure, Gone, Gone]);
        // The same through a group, whether it is laid whole or not.
        let mut below = Veil::default();
        below.lay_group(&veil, 1.0);
        assert_eq!(left(&below), [Gone, Unsure, Gone, Gone]);
        let mut solid = Veil::default();
        solid.lay(1, &part(1.0).below(&[]), Point::ZERO, false);
        below.lay_group(&solid, 0.8);
        assert_eq!(left(&below), [Gone, Unsure, Gone, Gone]);
        below.lay_group(&solid, 0.95);
        assert_eq!(left(&below), [Gone, Gone, Gone, Gone]);
        let mut veil = Veil::default();
        veil.lay(1, &Laid::Over(Hides::Unknown), Point::ZERO, false);
        assert_eq!(left(&veil), [Seen, Unsure, Seen, Seen]);
    }

    #[test]
    fn a_group_that_darkens_inside_another_one_is_only_known_alone() {
        let grey = Laid::Darker {
            colour: [0.7; 3],
            part: 1.0,
            is_sure: true,
            is_plain: false,
        };
        let dark = |nth: usize| {
            let mut veil = Veil::default();
            veil.lay(nth, &grey, Point::ZERO, false);
            veil
        };
        let left = |mut around: Veil, blend: BlendMode| {
            around.lay_group_inside(&dark(1), 1.0, blend);
            [0, 1, 2].map(|nth| around.left(nth, BLACK))
        };
        use Left::{Seen, Unsure};
        assert_eq!(left(dark(1), BlendMode::Normal), [Seen, Unsure, Seen]);
        assert_eq!(left(dark(2), BlendMode::Normal), [Seen, Seen, Seen]);
        assert_eq!(left(Veil::default(), BlendMode::Normal), [Seen, Seen, Seen]);
        assert_eq!(left(dark(1), BlendMode::Multiply), [Seen, Seen, Seen]);
    }

    #[test]
    fn a_ground_is_as_dark_as_all_that_lies_over_it() {
        let grey = Laid::Darker {
            colour: [0.5; 3],
            part: 1.0,
            is_sure: true,
            is_plain: false,
        };
        let mut own = Veil::default();
        lay(&mut own, &grey, false);
        assert_eq!(own.ground(0), [32768; 3]);
        let mut below = Veil::default();
        below.lay_group(&own, 1.0);
        below.lay_group(&own, 1.0);
        assert_eq!(below.ground(0), [16384; 3]);
        // What lets half of it through first is as if it were not there for what comes through.
        lay(&mut own, &part(0.5).below(&[]), false);
        own.strew(0.5);
        let mut below = Veil::default();
        below.lay_group(&own, 1.0);
        assert_eq!(below.ground(0), [32768; 3]);
        assert!((below.through[0] - 0.5).abs() < 1e-6);
        assert!((below.dashes - 0.5).abs() < 1e-6);
        below.lay_group(&own, 0.5);
        assert!((below.dashes - 0.75).abs() < 1e-6);
        // An eye sees green best, then red.
        let mut veil = Veil::default();
        let green = Laid::Darker {
            colour: [0.2, 0.6, 0.2],
            part: 1.0,
            is_sure: true,
            is_plain: false,
        };
        lay(&mut veil, &green, false);
        assert_eq!(veil.left(0, BLACK), Left::Seen);
    }

    #[test]
    fn a_colour_that_darkens_works_through_groups_that_let_it() {
        use BlendMode::{Darken, Multiply, Normal, Screen};
        let yellow = Cover {
            colour: [1.0, 1.0, 0.0],
            blend: Multiply,
            ..part(1.0)
        };
        let plain = Cover {
            blend: Normal,
            ..yellow
        };
        let is_darker =
            |cover: &Cover, groups: &[Group]| matches!(cover.below(groups), Laid::Darker { .. });
        let is_unknown = |cover: &Cover, groups: &[Group]| {
            matches!(cover.below(groups), Laid::Over(Hides::Unknown))
        };
        let of = |blend, is_isolated| group(1.0, blend, is_isolated);
        assert!(is_darker(&yellow, &[]));
        assert!(is_darker(&yellow, &[of(Normal, false)]));
        assert!(is_darker(&yellow, &[of(Multiply, false)]));
        assert!(is_darker(&plain, &[of(Multiply, true)]));
        assert!(is_darker(&plain, &[of(Multiply, false), of(Normal, true)]));
        assert!(is_unknown(&yellow, &[of(Normal, true)]));
        assert!(is_unknown(&yellow, &[of(Darken, false)]));
        assert!(is_unknown(&plain, &[of(Screen, false)]));
        // Not all programs mix what is in a group that is not laid whole with what is below it.
        let most = |blend| group(0.97, blend, false);
        assert!(is_unknown(&yellow, &[most(Normal)]));
        assert!(is_unknown(&yellow, &[most(Multiply)]));
        assert!(is_darker(&plain, &[most(Multiply)]));
        let darken = Cover {
            blend: Darken,
            ..yellow
        };
        assert!(is_unknown(&darken, &[]));
        let masked = Group {
            is_known: false,
            ..of(Normal, false)
        };
        assert!(is_unknown(&plain, &[masked]));
        assert!(matches!(
            plain.below(&[of(Normal, true)]),
            Laid::Over(Hides::Part(_))
        ));
    }

    #[test]
    fn letters_on_a_ground_made_darker_are_seen_gone_or_not_guessed_at() {
        let below = |colour: [f64; 3], times: usize, ink: [u8; 3]| {
            let mut veil = Veil::default();
            let laid = Laid::Darker {
                colour,
                part: 1.0,
                is_sure: true,
                is_plain: false,
            };
            (0..times).for_each(|_| lay(&mut veil, &laid, false));
            veil.left(0, ink)
        };
        assert_eq!(below([0.31; 3], 1, BLACK), Left::Seen);
        assert_eq!(below([0.29; 3], 1, BLACK), Left::Unsure);
        assert_eq!(below([0.11; 3], 1, BLACK), Left::Unsure);
        assert_eq!(below([0.09; 3], 1, BLACK), Left::Gone);
        assert_eq!(below([0.35; 3], 5, BLACK), Left::Gone);
        // Black on blue is hard to read, and it is there.
        assert_eq!(below([0.0, 0.0, 0.9], 1, BLACK), Left::Unsure);
        assert_eq!(below([1.0, 1.0, 0.0], 1, BLACK), Left::Seen);
        // Dark red on yellow many times, as a program draws it.
        assert_eq!(below([0.9, 0.9, 0.6], 6, [51, 230, 230]), Left::Seen);
        // Grey stands out as much of itself as black does.
        assert_eq!(below([0.31; 3], 1, [100; 3]), Left::Seen);
        assert_eq!(below([0.09; 3], 1, [100; 3]), Left::Gone);
    }

    #[test]
    fn fine_dashes_that_may_stand_in_each_others_gaps_are_not_guessed_at() {
        let laid = Laid::Over(Hides::Strewn(0.5));
        let mut veil = Veil::default();
        veil.strew(0.5);
        lay(&mut veil, &laid, false);
        assert_eq!(veil.left(0, BLACK), Left::Seen);
        veil.strew(0.5);
        lay(&mut veil, &laid, false);
        assert_eq!(veil.left(0, BLACK), Left::Unsure);
    }

    #[test]
    fn letters_below_a_veil_are_as_faint_as_both() {
        let mut veil = Veil::default();
        assert!(!veil.is_faint(0, [16; 3]) && veil.is_faint(0, [15; 3]));
        lay(&mut veil, &part(0.8).below(&[]), false);
        assert!(veil.is_faint(0, [77; 3]) && !veil.is_faint(0, [78; 3]));
        assert!(!veil.is_faint(0, BLACK));
    }
}
