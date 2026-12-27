//! The letters a page draws: which they are, where they stand, and whether a person sees them
//! (M10 T10.6; ADR-037, 6 to 8). The PDF library draws the page, and this only looks at what it
//! would have drawn: exactly the texts that `super::walk` found in the page's instructions, and no
//! others. `super::covers` notes what is drawn over them.

use super::accents::without_accents;
use super::boxes::{Boxes, SLANT, Taken};
use super::copies;
use super::covers::{Covered, Ink, Over, stretches};
use super::fonts::{Font, MAX_OF_ONE};
use super::grounds::{Grounds, Room, are_alike};
use super::lines::{RAISED, TAB, is_written_on};
use super::rules::Rules;
use super::shapes::{CLEAR, Painted, Shape, Solid, says_a_letter, shape_of};
use super::sight::{Area, Near, POINTS, Place, Points, Window, is_known, is_seen};
use super::spots::Chance;
use super::tokens::damaged;
use super::unreadable;
use super::veils::{By, Cover, Group, Hides, Veil};
use super::walk::{Said, Show};
use crate::colour::Colour;
use crate::seen::is_an_accent;
use crate::symbols::is_private;
use crate::{Read, refused};
use delego_domain::reading::{Refusal, Why};
use delego_domain::text::{is_blank, is_invisible};
use hayro_interpret::color::{AlphaColor, Color};
use hayro_interpret::font::{Glyph, GlyphRun, PositionedGlyph};
use hayro_interpret::hayro_cmap::WritingMode;
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use hayro_interpret::{
    BlendMode, ClipPath, Device, DrawMode, DrawProps, FillRule, Image, ImageDrawProps, Paint,
    SoftMask,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::vec::IntoIter;

/// The most steps taken for one page to find what covers its letters. They take up to about a
/// quarter of a minute.
const MAX_STEPS: usize = 300_000_000;
/// How far a letter may stand from another of its kind, in its own sizes, to be the same one drawn
/// again: to make it bold, or for its shadow.
pub const AGAIN: f64 = 0.15;
/// How much of a letter may be cut off for nobody to miss it, in points and in sizes of the letter:
/// less than half of the thinnest line of a small one.
const HAIR: f64 = 0.2;
const HAIR_OF_LETTER: f64 = 0.02;
/// How much of the room of a letter that draws nothing the shape of its neighbour goes over, when
/// the two are drawn as one sign. The two lines of `||` stand close together.
const JOINED: f64 = 0.1;
/// How far the shape of such a sign may go over the room of its letters, in widths of an `m`.
const OVERHANG: f64 = 0.25;
/// How much the letters of a font for code differ in width, if it says that they do.
const SAME_WIDTH: f64 = 0.01;
/// How wide the lines around letters are that hide most of them, in their sizes: half of it is on
/// the letter, on both sides of its stems.
const WIDE_LINES: f64 = 0.05;
/// How much larger a letter is with a line around it, in its sizes.
const LINED: f64 = 0.1;
/// The most letters that are drawn as one sign: `<!---` and `<--->` are five.
const MAX_JOINED: usize = 5;

/// What was drawn right before a letter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Before {
    #[default]
    Letter,
    Blank,
    /// One blank between two letters of the same text. In a line that fills its column it may be
    /// any width.
    OneBlank,
    /// A code of no letter, for which some programs leave room.
    Gap,
}

/// A letter as a page draws it.
pub struct Letter {
    pub text: Rc<str>,
    /// Where it begins, and the way it goes from there.
    pub at: Point,
    pub way: Vec2,
    /// How far it goes.
    pub width: f64,
    /// How large it is, across the line and along it.
    pub size: f64,
    pub breadth: f64,
    /// How long the shorter and the longer side of its shape are, where that is known.
    pub sides: [f64; 2],
    /// Which of the texts of its page it is in.
    pub show: u32,
    /// Where its shape stands.
    pub place: Place,
    pub is_white: bool,
    /// How far red, green and blue of it are from white.
    pub ink: [u8; 3],
    pub before: Before,
    pub in_sight: Points,
    /// What is laid over it, if anything is.
    pub veil: Option<Box<Veil>>,
    pub covered: Covered,
    /// The one colour it was drawn on, as far from white as its ink is said to be.
    pub ground: Option<[u8; 3]>,
    /// The points where it has the very colour of what it was drawn on.
    pub alike: Points,
    /// Whether nobody sees it for its colour, though it is in sight.
    pub is_lost: bool,
    /// Whether a part of it is out of sight.
    pub is_cut: bool,
    /// The points that a line through the text hides, or more of its own ink.
    pub excused: Points,
    /// The points out of the part of the page it is drawn in, but no further than a hair.
    pub at_a_hair: Points,
    /// The points of which nobody knows whether something hides them, and those of which nobody
    /// knows only because they stand less than a dot of a screen from the edge of a box.
    pub unsure: Points,
    pub at_edge: Points,
    /// How many of them stand on what the letter before it draws.
    pub on_last: usize,
    /// Whether anything is to be seen of it: letters may be drawn without any colour.
    is_drawn: bool,
    /// Whether it draws nothing, and the file says only of it and others together what they are.
    is_unsaid: bool,
    /// Whether its font draws letters as pictures of any kind.
    pub is_a_drawing: bool,
}

/// How many of its points a letter may miss for the edge of a box beside it to be all that hides
/// more of it.
const MISSED: u32 = 8;

impl Letter {
    pub fn is_seen(&self) -> bool {
        is_seen(self.in_sight)
    }

    /// Whether anyone can say if it is seen.
    pub fn is_known(&self) -> bool {
        is_known(self.in_sight, self.unsure | self.at_edge)
    }

    /// Whether only a box right beside it leaves that open: some programs show a little less of it.
    fn is_at_an_edge(&self) -> bool {
        let missed = (!self.in_sight & !self.excused).count_ones();
        self.is_seen() && is_known(self.in_sight, self.unsure) && missed <= MISSED
    }

    /// From where to where it goes along a line, by what its font says.
    fn room(&self, along: Vec2) -> (f64, f64) {
        let from = self.at.to_vec2().dot(along);
        (from, from + self.width)
    }

    /// Whether most of it is as faint as white letters, by what is laid over it.
    fn is_faint(&self) -> bool {
        self.veil.as_ref().is_some_and(|veil| {
            let clear = (0..POINTS).filter(|nth| !veil.is_faint(*nth, self.ink));
            let clear: Points = clear.map(|nth| 1 << nth).sum();
            !is_seen(self.in_sight & clear)
        })
    }

    /// A letter that draws nothing, as the shape of another shows it that goes over its room.
    fn shown_by(&self, other: &Letter) -> Option<Letter> {
        let across = Vec2::new(-self.way.y, self.way.x);
        let is_in_line = self.way.dot(other.way) > 0.999_85
            && (self.at - other.at).dot(across).abs() <= AGAIN * other.size;
        let own = self.room(self.way);
        let common = |(from, to): (f64, f64)| to.min(own.1) - from.max(own.0);
        // It stands beside the room of the other one, and not in it.
        let is_beside = common(other.room(self.way)) <= AGAIN * self.width;
        let is_over = common(other.place.ends(self.way)) >= JOINED * self.width;
        let is_one = self.text.chars().count() == 1;
        if !self.is_drawn || !is_one || !is_in_line || self.width <= 0.0 || !is_beside || !is_over {
            return None;
        }
        let raised = across * (other.place.corner - other.at).dot(across);
        Some(Letter {
            text: self.text.clone(),
            place: Place {
                corner: self.at + raised,
                sides: [self.way * self.width, other.place.sides[1]],
                spots: other.place.spots.clone(),
            },
            is_white: other.is_white,
            is_lost: other.is_lost,
            in_sight: other.in_sight,
            veil: None,
            unsure: other.unsure,
            ..*self
        })
    }

    /// Whether its shape takes the same room as that of another one, but for so much of its size.
    fn has_same_room(&self, other: &Letter, but: f64) -> bool {
        let is_near = |one: Vec2, two: Vec2| (one - two).hypot() <= but * self.size;
        let [own, theirs] = [self, other].map(|letter| letter.place.corner - letter.at);
        is_near(own, theirs)
            && is_near(self.place.sides[0], other.place.sides[0])
            && is_near(self.place.sides[1], other.place.sides[1])
    }

    /// Whether it says the same as another one and is as large. With a line around it, it may be
    /// a little larger.
    pub fn is_alike(&self, other: &Letter) -> bool {
        self.text == other.text
            && self.way.dot(other.way) > 0.999_85
            && self.has_same_room(other, LINED)
    }

    /// Whether it also looks the same.
    fn has_same_shape(&self, other: &Letter) -> bool {
        match (&self.place.spots, &other.place.spots) {
            (Some(own), Some(theirs)) if Rc::ptr_eq(own, theirs) => true,
            _ => !self.is_a_drawing && !other.is_a_drawing && self.has_same_room(other, 0.02),
        }
    }

    /// Makes it look as another one that is the same letter, where it stands.
    pub fn look_as(&mut self, other: Letter) {
        *self = Letter {
            at: self.at,
            show: self.show,
            place: Place {
                corner: other.place.corner + (self.at - other.at),
                ..other.place
            },
            before: self.before,
            on_last: self.on_last,
            ..other
        };
    }

    /// Whether this is the same letter as another in the same ink, drawn again in its place, or
    /// beside it to make it bold. It hides nothing of it then.
    pub fn is_again(&self, other: &Letter) -> bool {
        are_alike(self.ink, other.ink)
            && self.is_alike(other)
            && ((self.at - other.at).hypot() <= AGAIN * self.size || self.is_surely_doubled(other))
    }

    /// Whether another letter follows it in its line, or goes before it.
    pub fn is_beside(&self, other: &Letter) -> bool {
        let step = self.step_to(other);
        let gap = match step.x >= 0.0 {
            true => step.x - self.width,
            false => -step.x - other.width,
        };
        step.y.abs() <= RAISED * self.size && gap > -0.5 * self.breadth && gap < TAB * self.breadth
    }

    /// Whether nobody sees most of it, for it has the colour of its ground.
    fn is_of_its_ground(&self) -> bool {
        !is_seen(!self.alike)
    }

    /// How far another letter stands from this one, along the line and across it.
    pub fn step_to(&self, other: &Letter) -> Vec2 {
        let off = other.at - self.at;
        Vec2::new(off.dot(self.way), off.cross(self.way))
    }

    /// Whether two letters are one drawn twice, and nobody would take them for two: they are wide
    /// and high, and more than half on one another. A line to write on is as good as itself twice.
    pub fn is_surely_doubled(&self, other: &Letter) -> bool {
        let step = self.step_to(other);
        let across = Vec2::new(-self.way.y, self.way.x);
        let long = |(from, to): (f64, f64)| to - from;
        let wide = long(self.place.ends(self.way)).min(self.width);
        self.text == other.text
            && self.text.chars().all(char::is_alphanumeric)
            && self.has_same_shape(other)
            && wide > 2.0 * step.x.abs()
            && long(self.place.ends(across)) > 2.0 * step.y.abs()
    }
}

/// What a page shows.
#[derive(Default)]
pub struct Drawn {
    /// In the order they are drawn, without the blanks. `None` for some that are never drawn.
    pub letters: Vec<Option<Letter>>,
    pub pictures: usize,
    /// The thin lines it draws, between the cells of a table or elsewhere.
    pub rules: Rules,
    /// Whether anything is drawn that is not white.
    pub shows_something: bool,
}

/// The groups around something, as if they were one.
#[derive(Clone, Copy)]
pub struct Around {
    pub alpha: f64,
    pub blend: BlendMode,
    pub is_known: bool,
}

pub struct Sheet {
    shows: IntoIter<Show>,
    pub drawn: Drawn,
    pub near: Near,
    /// How many things were drawn, and how many pieces of them laid over letters.
    pub thing: u32,
    pub piece: u32,
    /// How many times something was laid over letters.
    pub lines: u32,
    /// What the page shows so far, but for letters.
    pub grounds: Grounds,
    pub last_ink: Option<Ink>,
    windows: Vec<Window>,
    pub groups: Vec<Group>,
    /// For each group, what it drew so far over the letters that are not in it.
    pub veils: Vec<BTreeMap<u32, Veil>>,
    /// What may be wrong with the boxes of the file.
    boxes: Rc<RefCell<Boxes>>,
    /// And with what is drawn now, if that is one to the library.
    pub as_a_box: Option<Taken>,
    /// The shape that was filled right before: how many parts it has, and the box around it.
    filled: Option<(usize, Rect)>,
    /// Says for the letters of each font where they are looked at.
    chance: Chance,
    /// Whether the last that was drawn is a blank, and whether a code of no letter is among those
    /// since the last letter.
    is_after_blank: bool,
    is_after_gap: bool,
    /// The last text, which some are drawn twice: filled, and then its lines.
    last: Option<(Show, usize)>,
    pub steps: usize,
    fault: Option<Refusal>,
}

impl Sheet {
    pub fn new(
        shows: Vec<Show>,
        boxes: Rc<RefCell<Boxes>>,
        page: Rect,
        seed: u64,
        room: Room,
    ) -> Sheet {
        Sheet {
            shows: shows.into_iter(),
            drawn: Drawn::default(),
            near: Near::default(),
            thing: 0,
            piece: 0,
            lines: 0,
            grounds: Grounds::of(page).in_room(room),
            last_ink: None,
            windows: vec![Window::of(page)],
            groups: Vec::new(),
            veils: Vec::new(),
            boxes,
            as_a_box: None,
            filled: None,
            chance: Chance::of(seed),
            is_after_blank: false,
            is_after_gap: false,
            last: None,
            steps: MAX_STEPS,
            fault: None,
        }
    }

    /// Goes on with what stands on the page besides, and says how many letters came before it.
    pub fn go_on(&mut self, shows: Vec<Show>) -> Read<usize> {
        self.finish()?;
        self.shows = shows.into_iter();
        // Whatever the page left open does not go on.
        self.windows.truncate(1);
        while !self.groups.is_empty() {
            self.end_group();
        }
        Ok(self.drawn.letters.len())
    }

    /// All that was to be drawn must have been.
    fn finish(&mut self) -> Read<()> {
        if let Some(fault) = self.fault.take() {
            return Err(fault);
        }
        self.last = None;
        while let Some(show) = self.shows.next() {
            if show.is_on {
                return Err(damaged());
            }
            self.leave_out(&show);
        }
        Ok(())
    }

    /// What was drawn, and the room it was looked at in.
    pub fn drawn(mut self) -> Read<(Drawn, Room)> {
        self.finish()?;
        for letter in self.drawn.letters.iter_mut().flatten() {
            // White letters are seen on a ground that is known to be another colour.
            let is_on_white = letter.is_white && letter.ground.is_none();
            let is_faint = letter.is_seen() && letter.is_faint();
            letter.is_lost = is_faint || letter.is_of_its_ground() || is_on_white;
            letter.is_white |= letter.is_lost;
        }
        self.join_shapes()?;
        copies::take_away(&mut self.drawn.letters, &mut self.steps)?;
        let letters = &self.drawn.letters;
        let is_refused = |(nth, letter): (usize, &Option<Letter>)| {
            let is_told = |own: &Letter| own.is_known() || own.is_at_an_edge();
            // A form's dot that a letter was written on may show beside it or not.
            letter.as_ref().is_some_and(|own| !is_told(own)) && !is_written_on(letters, nth)
        };
        if letters.iter().enumerate().any(is_refused) {
            return Err(unreadable());
        }
        for letter in self.drawn.letters.iter_mut().flatten() {
            let missed = !letter.in_sight & !letter.excused & !letter.at_a_hair;
            letter.is_cut = letter.is_seen() && (missed != 0 || !letter.is_known());
        }
        Ok((self.drawn, self.grounds.room()))
    }

    /// Fonts for code draw `!=` as one sign: a letter that draws nothing, and beside it one whose
    /// shape goes over the room of both. The first is seen as far as the other is. They do so with
    /// signs, all of one width. Were that said of letters or digits, any words could be hidden in
    /// the lines of a form.
    fn join_shapes(&mut self) -> Read<()> {
        let is_empty =
            |letter: &Option<Letter>| letter.as_ref().is_some_and(|own| own.place.is_nowhere());
        let mut from = 0;
        while from < self.drawn.letters.len() {
            let letters = &self.drawn.letters[from..];
            let many = letters.iter().take_while(|own| is_empty(own)).count();
            if many > 0 {
                self.join_to_shapes(from, from + many)?;
            }
            from += many + 1;
        }
        Ok(())
    }

    /// The same for letters that draw nothing and stand between two that do, which ends before `to`.
    fn join_to_shapes(&mut self, from: usize, to: usize) -> Read<()> {
        let letters = &self.drawn.letters;
        let shape = |nth: Option<usize>| letters.get(nth?)?.as_ref();
        let (left, right) = (shape(from.checked_sub(1)), shape(Some(to)));
        let shown = |other: Option<&Letter>| {
            let own = letters[from..to].iter().enumerate();
            let own =
                own.filter_map(|(nth, own)| Some((from + nth, own.as_ref()?.shown_by(other?)?)));
            own.collect::<Vec<_>>()
        };
        // One shape does not stand for a whole line of letters, and it fills the room of those that
        // it stands for.
        let is_as_wide = |other: &Letter, shown: &[(usize, Letter)]| {
            let is_one = |own: &Letter| (own.width - other.width).abs() <= SAME_WIDTH * other.width;
            shown.iter().all(|(_, own)| is_one(own))
        };
        let is_a_sign = |other: Option<&Letter>, shown: &[(usize, Letter)]| {
            other.is_some_and(|other| {
                let room = shown.iter().map(|(_, own)| own.room(other.way));
                let room = room.fold(other.room(other.way), |all, own| {
                    (all.0.min(own.0), all.1.max(own.1))
                });
                let shape = other.place.ends(other.way);
                let off = OVERHANG * other.breadth;
                shown.len() < MAX_JOINED && shape.0 >= room.0 - off && shape.1 <= room.1 + off
            })
        };
        let mut all = Vec::new();
        for other in [left, right] {
            let shown = shown(other);
            if !is_a_sign(other, &shown) {
                continue;
            }
            // One letter is joined all the same, as in `www`: more of the one that is drawn.
            let is_said = |own: &Letter| {
                let is_no_word = !own.text.chars().any(char::is_alphanumeric);
                let is_more_of = |other: &Letter| {
                    own.text == other.text && own.text.chars().all(char::is_alphabetic)
                };
                !own.is_unsaid && (is_no_word || other.is_some_and(is_more_of))
            };
            let is_told = other.is_some_and(|other| is_as_wide(other, &shown))
                && shown.iter().all(|(_, own)| is_said(own));
            if !is_told {
                return Err(unreadable());
            }
            all.push(shown);
        }
        for (nth, letter) in all.into_iter().flatten() {
            self.drawn.letters[nth] = Some(letter);
        }
        Ok(())
    }

    fn leave_out(&mut self, show: &Show) {
        let is_text = show.codes.iter().any(|code| !show.font.is_blank(*code));
        if is_text && !show.is_comment {
            self.drawn.letters.push(None);
        }
    }

    pub fn window(&self) -> &Window {
        self.windows.last().expect("the page")
    }

    pub fn page(&self) -> Rect {
        self.windows.first().expect("the page").bounds
    }

    /// The groups around, as one.
    pub fn around(&self) -> Around {
        let alone = Around {
            alpha: 1.0,
            blend: BlendMode::Normal,
            is_known: true,
        };
        self.groups.iter().fold(alone, |all, own| Around {
            alpha: all.alpha * own.alpha,
            blend: match own.blend {
                BlendMode::Normal => all.blend,
                own => own,
            },
            is_known: all.is_known && own.is_known,
        })
    }

    fn try_to(&mut self, work: impl FnOnce(&mut Self) -> Read<()>) {
        if self.fault.is_none()
            && let Err(fault) = work(self)
        {
            self.fault = Some(fault);
        }
    }

    pub fn spend(&mut self, steps: usize) -> Read<()> {
        self.steps = self
            .steps
            .checked_sub(steps)
            .ok_or(refused(Why::TooLarge))?;
        Ok(())
    }

    // ------------------------------------------------------------------ letters

    fn run(&mut self, run: &GlyphRun, props: &DrawProps, mode: &DrawMode) -> Read<()> {
        let paint = self.paint(props);
        self.filled = None;
        if let (DrawMode::Stroke(stroke), Some((show, from))) = (mode, self.last.take())
            && matches!(show.mode, 2 | 6)
        {
            // What was filled before them is not below its own lines.
            let over = Over {
                before: from,
                again: None,
                by: By::Letter(u32::try_from(from).map_err(|_| damaged())?),
            };
            for glyph in run.glyphs() {
                if let Glyph::Outline(own) = &**glyph {
                    let outline = glyph.transform() * own.outline();
                    self.lines(&outline, props.transform, stroke, &paint, &over)?;
                }
            }
            let width = f64::from(stroke.line_width) * stretches(props.transform)[0];
            return self.outline(from, &paint, width);
        }
        let show = loop {
            let show = self.shows.next().ok_or_else(damaged)?;
            if show.is_on {
                break show;
            }
            self.leave_out(&show);
        };
        let glyphs = run.glyphs();
        let codes = glyphs.iter().map(|glyph| glyph.char_code());
        if !codes.eq(show.codes.iter().copied()) {
            return Err(damaged());
        }
        self.begin();
        let from = self.drawn.letters.len();
        // How many blanks this text has drawn since its last letter.
        let mut blanks = None;
        for (at, glyph) in glyphs.iter().enumerate() {
            let place = props.transform * glyph.transform();
            let around = show.around.as_ref();
            let looked = shape_of(&show.font, glyph, &self.boxes.borrow(), around, props);
            let (mut shape, steps) = looked?;
            self.spend(steps)?;
            let stretch = stretches(place)[0];
            if shape.off * stretch > SLANT || shape.outside * stretch > OUTSIDE {
                return Err(unreadable());
            }
            if show.font.is_drawn() && shape.room.is_some() {
                may_be_drawn(&show, glyph.char_code(), props)?;
            }
            hear(&mut shape, &show);
            if !says_a_letter(&shape.text) {
                if show.font.has_its_shapes()
                    && let Some(room) = shape.room
                {
                    let is_last = at + 1 == show.codes.len();
                    let room = place.transform_rect_bbox(room);
                    let accents = self.accents(&show, room, is_last);
                    shape.text = accents.ok_or_else(unreadable)?;
                } else if !shape.text.chars().all(is_blank) && !show.font.has_its_shapes() {
                    return Err(unreadable());
                }
            }
            if !says_a_letter(&shape.text) {
                self.is_after_blank = true;
                self.is_after_gap |= shape.is_gap;
                blanks = blanks.map(|count: usize| count + 1);
                continue;
            }
            let is_vertical = matches!(run.writing_mode(), WritingMode::Vertical);
            let own = self.own_paint(&shape, props);
            let paint = own.as_ref().unwrap_or(&paint);
            let is_drawn = show.mode != 3 && paint.alpha >= CLEAR;
            // Of one that is filled with nothing, or white, it is the line around it that is seen.
            let is_empty = paint.is_white || paint.alpha < CLEAR;
            let is_lined =
                matches!(mode, DrawMode::Stroke(_)) || matches!(show.mode, 2 | 6) && is_empty;
            let letter = self.letter(glyph, &show.font, &shape, place, (is_vertical, is_lined))?;
            let Some(mut letter) = letter else {
                continue;
            };
            letter.is_white = paint.is_white;
            letter.ink = paint.ink;
            letter.is_drawn = is_drawn;
            letter.is_unsaid =
                shape.room.is_none() && matches!(show.said, Said::Two(_) | Said::Several);
            letter.before = self.before(blanks);
            blanks = Some(0);
            if is_drawn {
                self.lay(&letter, glyph, shape.fills.as_ref(), props, mode, paint)?;
            }
            if show.is_comment {
                continue;
            }
            if is_drawn {
                let nth = self.drawn.letters.len();
                self.look(&mut letter, nth, paint)?;
                match &shape.painted {
                    Painted::Mixed(ways) => {
                        for own in ways.iter() {
                            let inks = own.all().iter().map(|own| self.in_colour(*own, props));
                            let inks: Vec<_> = inks.map(|own| (own.ink, own.alpha)).collect();
                            self.set_all_on_ground(&mut letter, nth, (&inks, own.has_more))?;
                        }
                    }
                    _ => self.set_on_ground(&mut letter, nth, paint.alpha)?,
                }
                let cover = &paint.cover;
                let solid = if is_lined {
                    &Solid::No
                } else {
                    shape.solid(glyph)
                };
                self.be_ground(&letter, solid, props.transform * glyph.transform(), cover)?;
                let fills = shape.fills.as_ref();
                letter.on_last = self.stand(&letter, glyph, fills, props.transform)?;
            }
            self.drawn.letters.push(Some(letter));
        }
        if !show.font.is_drawn() {
            self.last = Some((show, from));
        }
        Ok(())
    }

    /// The accents that a sign is which its font does not name, when it is drawn over the letter
    /// before. The file says them of that letter, which is then one without them, or beside both.
    fn accents(&mut self, show: &Show, room: Rect, is_last: bool) -> Option<Rc<str>> {
        // How high and wide accents are and how far from the line their middles stand, in the size
        // of their letter. In the fonts tried it is up to 0.25, 0.41, and -0.13 to 0.82.
        const HIGH: f64 = 0.4;
        const WIDE: f64 = 0.8;
        const FROM_LINE: Range<f64> = -0.4..1.2;
        let is_beside = !self.is_after_blank && !self.is_after_gap;
        let before = self.drawn.letters.last_mut()?.as_mut();
        let before = before.filter(|_| is_beside)?;
        let (way, middle) = (before.way, room.center() - before.at);
        let is_over = (0.0..=before.width).contains(&middle.dot(way))
            && FROM_LINE.contains(&(way.cross(middle) / before.size));
        // As long along the letter's line, and across it.
        let [along, across] = [way, Vec2::new(-way.y, way.x)]
            .map(|way| (room.width() * way.x).abs() + (room.height() * way.y).abs());
        let is_small = across <= HIGH * before.size && along <= WIDE * before.size;
        if !is_over || !is_small {
            return None;
        }
        let own = one_letter(&before.text)?;
        let said = match &show.said {
            Said::Two(said) if is_last => {
                let accents = said.strip_prefix(own).unwrap_or_default();
                if !accents.is_empty() && accents.chars().all(is_an_accent) {
                    return Some(accents.into());
                }
                one_letter(said)?
            }
            _ => own,
        };
        let (plain, accents) = without_accents(said)?;
        if said == own {
            before.text = plain.to_string().into();
        }
        (said == own || plain == own).then(|| accents.into())
    }

    /// What stands before a letter, when so many blanks of its own text do.
    fn before(&mut self, blanks: Option<usize>) -> Before {
        let is_after_blank = std::mem::take(&mut self.is_after_blank);
        match (std::mem::take(&mut self.is_after_gap), blanks) {
            (true, _) => Before::Gap,
            _ if !is_after_blank => Before::Letter,
            (_, Some(1)) => Before::OneBlank,
            _ => Before::Blank,
        }
    }

    /// The lines around letters that were filled before. Of those filled with nothing, it is the
    /// lines that are seen, and so it is of those that lines of another ink leave little of.
    fn outline(&mut self, from: usize, paint: &Paints, width: f64) -> Read<()> {
        for nth in from..self.drawn.letters.len() {
            let Some(mut letter) = self.drawn.letters[nth].take() else {
                continue;
            };
            let is_below_them = paint.alpha >= CLEAR
                && width > WIDE_LINES * letter.size
                && !are_alike(letter.ink, paint.ink);
            letter.is_white = paint.is_white && (letter.is_white || is_below_them);
            letter.is_drawn |= paint.alpha >= CLEAR;
            for (own, theirs) in letter.ink.iter_mut().zip(paint.ink) {
                *own = if is_below_them {
                    theirs
                } else {
                    theirs.max(*own)
                };
            }
            if letter.in_sight == 0 && paint.alpha >= CLEAR {
                self.look(&mut letter, nth, paint)?;
            }
            self.set_on_ground(&mut letter, nth, paint.alpha)?;
            self.drawn.letters[nth] = Some(letter);
        }
        Ok(())
    }

    /// Notes how much of a letter is in sight, as it is drawn.
    fn look(&mut self, letter: &mut Letter, nth: usize, paint: &Paints) -> Read<()> {
        (letter.in_sight, letter.at_a_hair) = self.in_sight(letter)?;
        if letter.is_seen() && !paint.is_known {
            return Err(unreadable());
        }
        if letter.in_sight != 0 {
            let nth = u32::try_from(nth).map_err(|_| damaged())?;
            self.near.add(nth, &letter.place);
        }
        Ok(())
    }

    /// A letter where it stands. `None` for a sign that shows nothing, and is nothing.
    fn letter(
        &mut self,
        glyph: &PositionedGlyph,
        font: &Font,
        shape: &Shape,
        place: Affine,
        (is_vertical, is_lined): (bool, bool),
    ) -> Read<Option<Letter>> {
        let text = match &*shape.text {
            // Drawn, so it is one.
            "\u{AD}" if shape.room.is_some() => "-".into(),
            text if !text.chars().all(is_invisible) => shape.text.clone(),
            _ if shape.room.is_none() => return Ok(None),
            _ => return Err(unreadable()),
        };
        let wide = match &**glyph {
            Glyph::Outline(own) => own.advance_width(),
            Glyph::Type3(own) => own.advance_width(),
        };
        let wide = f64::from(wide.unwrap_or(0.0));
        let ways = Ways::of(place);
        // Letters in a mirror are other letters, or none. The drawings of a font of the file's own
        // may stand the other way in it.
        let is_turned = ways.right.cross(ways.up) < 0.0;
        if is_turned && !font.is_drawn() && shape.room.is_some() {
            return Err(unreadable());
        }
        let (way, begins, width) = match is_vertical {
            true => (
                -ways.up,
                place * Point::new(wide / 2.0, 880.0),
                ways.up.hypot(),
            ),
            false => (
                ways.right,
                place * Point::ZERO,
                ways.right.hypot() * wide / 1000.0,
            ),
        };
        let stretches = match is_vertical {
            true => [ways.right, ways.up],
            false => [ways.up, ways.right],
        };
        let [size, breadth] = stretches.map(|side| side.hypot() * font.large_by(is_turned));
        let sides = shape.room.map_or([f64::INFINITY; 2], |room| {
            let wide = room.width() / 1000.0 * ways.right.hypot();
            let high = room.height() / 1000.0 * ways.up.hypot();
            [wide.min(high), wide.max(high)]
        });
        let mut letter = Letter {
            text,
            at: begins,
            way: way / way.hypot(),
            width,
            size,
            breadth,
            sides,
            show: self.thing,
            place: Place::NOWHERE,
            is_white: false,
            ink: [u8::MAX; 3],
            before: Before::Letter,
            in_sight: 0,
            veil: None,
            covered: Covered::default(),
            ground: None,
            alike: 0,
            is_lost: false,
            is_cut: false,
            excused: 0,
            at_a_hair: 0,
            unsure: 0,
            at_edge: 0,
            on_last: 0,
            is_drawn: false,
            is_unsaid: false,
            is_a_drawing: font.is_drawn(),
        };
        if !letter.is_somewhere() {
            letter.at = Point::ZERO;
            letter.way = Vec2::new(1.0, 0.0);
            (letter.width, letter.size, letter.breadth) = (0.0, 0.0, 0.0);
            return Ok(Some(letter));
        }
        // What a font that is not in the file would draw is not known, only how much room it takes.
        let usual = Rect::new(0.0, 0.0, wide.max(100.0), 700.0);
        if let Some(room) = shape.room.or((!font.has_its_shapes()).then_some(usual)) {
            let (spots, steps) = shape.spots(glyph, room, is_lined, &mut self.chance)?;
            self.spend(steps)?;
            letter.place = Place {
                corner: place * Point::new(room.x0, room.y0),
                sides: [
                    ways.right * (room.width() / 1000.0),
                    ways.up * (room.height() / 1000.0),
                ],
                spots: Some(spots),
            };
        }
        Ok(Some(letter))
    }

    /// The points of a letter that are on the page and in no part that is cut away, and those that
    /// are less than a hair from there. Some programs draw each paragraph in a room that is as large
    /// as its letters are said to be, and a little less than they are.
    fn in_sight(&mut self, letter: &Letter) -> Read<(Points, Points)> {
        if letter.place.is_nowhere() {
            return Ok((0, 0));
        }
        let steps = self.window().steps() * POINTS * 2;
        self.spend(steps)?;
        let window = self.window();
        let hair = HAIR.min(letter.size * HAIR_OF_LETTER);
        let (mut held, mut at_a_hair) = (0, 0);
        for (nth, point) in letter.place.points() {
            if window.holds(point) {
                held |= 1 << nth;
            } else if window.is_near(point, hair) {
                at_a_hair |= 1 << nth;
            }
        }
        Ok((held, at_a_hair))
    }

    // ------------------------------------------------------------------ paints

    /// How a letter is drawn that has colours of its own: of several, the darkest.
    fn own_paint(&self, shape: &Shape, props: &DrawProps) -> Option<Paints> {
        match &shape.painted {
            Painted::ByPage => None,
            Painted::As(own) => Some(self.in_colour(*own, props)),
            Painted::Mixed(ways) => Some(Paints {
                cover: Cover::UNKNOWN,
                ..self.in_colour(ways[0].and(ways[1]).plainest(), props)
            }),
        }
    }

    /// How something is drawn in a colour of its own: red, green, blue, and how much of it is seen.
    fn in_colour(&self, [red, green, blue, part]: [u8; 4], props: &DrawProps) -> Paints {
        let colour = AlphaColor::from_rgba8(red, green, blue, part);
        self.paint(&DrawProps {
            paint: Paint::Color(Color::from_rgba(colour)),
            ..props.clone()
        })
    }

    /// What is known of how something is drawn.
    fn paint(&self, props: &DrawProps) -> Paints {
        let around = self.around();
        let is_plain = |blend| {
            matches!(
                blend,
                BlendMode::Normal | BlendMode::Multiply | BlendMode::Darken
            )
        };
        let mut paints = Paints {
            alpha: around.alpha,
            is_white: false,
            ink: [u8::MAX; 3],
            is_known: around.is_known
                && props.soft_mask.is_none()
                && is_plain(around.blend)
                && is_plain(props.blend_mode),
            cover: Cover {
                blend: props.blend_mode,
                ..Cover::UNKNOWN
            },
        };
        match &props.paint {
            Paint::Color(colour) => {
                let [red, green, blue, alpha] = colour.to_rgba().to_rgba8();
                let alpha = f64::from(alpha) / 255.0;
                paints.alpha *= alpha;
                let solid = paints.alpha.clamp(0.0, 1.0);
                let parts = [red, green, blue];
                paints.ink = parts.map(|part| (f64::from(255 - part) * solid).round() as u8);
                paints.cover.colour = parts.map(|part| f64::from(part) / 255.0);
                let colour = Colour::new(paints.cover.colour).with_white(1.0 - solid);
                paints.is_white = colour.is_white();
                if props.soft_mask.is_none() {
                    paints.cover.hides = Hides::Part(alpha);
                }
            }
            // A colour that runs, or small drawings side by side. Either may leave places free.
            Paint::Pattern(_) => paints.is_known = false,
        }
        paints
    }
}

/// How far a drawn letter may reach out of the box that it names, in points: programs round it.
const OUTSIDE: f64 = 0.05;

/// Whether all programs draw a letter that is a drawing, or none of them. Some take how the text is
/// drawn for it, and others only for one that is a shape. And where the page fills with a pattern
/// some stop there.
fn may_be_drawn(show: &Show, code: u32, props: &DrawProps) -> Read<()> {
    let is_a_shape = || {
        show.font
            .drawing(code)
            .is_some_and(|own| own.shape.is_some())
    };
    let is_plain = show.mode == 0 || show.mode == 3 && is_a_shape();
    match is_plain && !matches!(props.paint, Paint::Pattern(_)) {
        true => Ok(()),
        false => Err(unreadable()),
    }
}

fn one_letter(text: &str) -> Option<char> {
    let mut letters = text.chars();
    letters.next().filter(|_| letters.next().is_none())
}

/// Takes the file's word for a letter whose shape says nothing: one that draws nothing, or several
/// letters drawn as one. A font has one shape for `ft` and for `st`, or the same empty one beside
/// all signs that are drawn as one.
fn hear(shape: &mut Shape, show: &Show) {
    let Said::One(said) = &show.said else {
        return;
    };
    let many = |text: &str| text.chars().count();
    let is_heard = match shape.room {
        None => !said.is_empty(),
        Some(_) => many(&shape.text) > 1 && many(said) == many(&shape.text),
    };
    let is_text = said
        .chars()
        .all(|letter| !letter.is_control() && !is_invisible(letter) && !is_private(letter));
    if is_heard && is_text && many(said) <= MAX_OF_ONE && show.font.has_its_shapes() {
        shape.text = said.clone();
    }
}

/// How something is drawn.
pub struct Paints {
    /// How much of its colour is seen, with the groups it is in.
    pub alpha: f64,
    pub is_white: bool,
    /// How far red, green and blue of it are from white.
    pub ink: [u8; 3],
    /// Whether anyone can say what it looks like without drawing the page.
    pub is_known: bool,
    /// How it is laid over what is below it.
    pub cover: Cover<'static>,
}

/// Where a letter's font has its right and its top on the page, as far away as it is large.
struct Ways {
    right: Vec2,
    up: Vec2,
}

impl Ways {
    fn of(place: Affine) -> Ways {
        let step = |x: f64, y: f64| place * Point::new(x, y) - place * Point::ZERO;
        Ways {
            right: step(1000.0, 0.0),
            up: step(0.0, 1000.0),
        }
    }
}

impl Letter {
    /// Whether all numbers that say where it stands are some.
    fn is_somewhere(&self) -> bool {
        let all = [
            self.at.x,
            self.at.y,
            self.way.x,
            self.way.y,
            self.width,
            self.size,
            self.breadth,
        ];
        all.iter().all(|number| number.is_finite())
    }
}

impl<'a> Device<'a> for Sheet {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        self.try_to(|sheet| {
            let paints = sheet.paint(&props);
            // Some programs lay a shape and the line around it at once, and others one by one.
            let own = Some((path.elements().len(), path.bounding_box()));
            let is_around = matches!(mode, DrawMode::Stroke(_)) && sheet.filled.take() == own;
            if !is_around {
                sheet.begin();
            }
            sheet.filled = own.filter(|_| matches!(mode, DrawMode::Fill(_)));
            let (fills, lines) = match mode {
                DrawMode::Fill(rule) => (Some(rule), None),
                DrawMode::Stroke(stroke) => (None, Some(stroke)),
                DrawMode::FillAndStroke(rule, stroke) => (Some(rule), Some(stroke)),
                DrawMode::Invisible => (None, None),
            };
            if let Some(rule) = fills {
                let is_even_odd = matches!(rule, FillRule::EvenOdd);
                let path = props.transform * path.clone();
                sheet.path(&path, is_even_odd, &paints, &Over::ALL)?;
            }
            match lines {
                Some(stroke) => sheet.lines(path, props.transform, stroke, &paints, &Over::ALL),
                None => Ok(()),
            }
        });
    }

    fn draw_rect(&mut self, own: &Rect, props: DrawProps<'a>, mode: &DrawMode) {
        let taken = self.boxes.borrow().of(*own);
        if taken.strays(mode) * stretches(props.transform)[0] > SLANT {
            self.try_to(|sheet| {
                let paints = sheet.paint(&props);
                sheet.slanted(own, taken, props.transform, mode, &paints.cover)
            });
            return;
        }
        self.as_a_box = Some(taken);
        self.draw_path(&own.to_path(0.1), props, mode);
        self.as_a_box = None;
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        let mut window = self.window().clone();
        self.try_to(|sheet| {
            let area = Area::of(&clip.path, matches!(clip.fill, FillRule::EvenOdd))?;
            sheet.spend(area.steps() * 4)?;
            window = window.within(area)?;
            Ok(())
        });
        self.windows.push(window);
    }

    fn push_transparency_group(
        &mut self,
        alpha: f32,
        mask: Option<SoftMask<'a>>,
        blend: BlendMode,
        is_isolated: bool,
        takes_away: bool,
    ) {
        self.begin_group(Group {
            alpha: f64::from(alpha),
            blend,
            // In a group that says so each thing takes away what the group drew below it.
            is_known: mask.is_none() && !takes_away,
            is_isolated,
            from: self.drawn.letters.len(),
        });
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        self.try_to(|sheet| sheet.run(run, &props, mode));
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.try_to(|sheet| sheet.picture(&image, &props));
    }

    fn pop_clip(&mut self) {
        // The page itself stays.
        if self.windows.len() > 1 {
            self.windows.pop();
        }
    }

    fn pop_transparency_group(&mut self) {
        self.end_group();
    }
}

/// A letter that is all in sight, to be put in lines.
#[cfg(test)]
pub fn seen_letter(text: &str, at: (f64, f64), way: (f64, f64), width: f64, size: f64) -> Letter {
    let (at, way) = (Point::new(at.0, at.1), Vec2::new(way.0, way.1));
    let up = Vec2::new(-way.y, way.x);
    Letter {
        text: text.into(),
        at,
        way,
        width,
        size,
        breadth: size,
        sides: [size * 0.5, size * 0.7],
        show: 0,
        place: Place {
            corner: at,
            sides: [way * width, up * size * 0.7],
            spots: None,
        },
        is_white: false,
        ink: [u8::MAX; 3],
        before: Before::Letter,
        in_sight: super::sight::ALL,
        veil: None,
        covered: Covered::default(),
        ground: None,
        alike: 0,
        is_lost: false,
        is_cut: false,
        excused: 0,
        at_a_hair: 0,
        unsure: 0,
        at_edge: 0,
        on_last: 0,
        is_drawn: true,
        is_unsaid: false,
        is_a_drawing: false,
    }
}
