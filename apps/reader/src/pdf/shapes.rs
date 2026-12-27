//! The shape of each letter of a font, looked at once (M10 T10.6): how much room it takes, and
//! whether anything of it is seen at all.
//!
//! Some fonts have small drawings for letters, made of the same instructions as a page. Such a
//! drawing may show nothing, or something where the font says a blank.

use super::around::{Around, CORNERS, ENDS, LINE, SHARP, Settings, WIDTH};
use super::boxes::Boxes;
use super::covers::stretches;
use super::fonts::Font;
use super::grounds::are_alike;
use super::sight::common;
use super::spots::{Chance, Drawn, Spots};
use super::tokens::damaged;
use super::unreadable;
use super::wide;
use crate::colour::Colour;
use crate::{Read, refused};
use delego_domain::reading::Why;
use delego_domain::text::{is_blank, is_invisible};
use hayro_interpret::color::{AlphaColor, Color};
use hayro_interpret::font::{Glyph, GlyphId, GlyphRun, Type3Glyph};
use hayro_interpret::kurbo::{Affine, BezPath, Rect, Shape as _};
use hayro_interpret::{
    BlendMode, ClipPath, Device, DrawMode, DrawProps, FillRule, Image, ImageData, ImageDrawProps,
    LumaData, Paint, SoftMask, StrokeProps,
};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

/// What is drawn with less of its colour than this is not seen.
pub const CLEAR: f64 = 0.02;
/// The most dots of a picture that is a letter.
const MAX_DOTS: u64 = 4_000_000;
/// How far a drawing may reach over what is let through of it, in thousandths of its size.
const SLACK: f64 = 5.0;
/// How much of what a drawing showed so far white pieces may be drawn over, all of them together: a
/// tick in its box is less, and what takes the drawing away is more.
const MOST_WHITE: f64 = 0.5;
/// How much of its room the ink of a letter fills at least, for which that is as good as a box.
const DENSE: f32 = 0.6;
/// Of how many lines and curves such a letter is at most, for its shape to be looked at each time.
const MAX_PARTS: usize = 1_000;

/// How much of the shapes of letters may still be kept, in corners. A shape is looked at once, and
/// known as long as its font is. All fonts of a file have it together.
pub struct Left(Rc<Cell<usize>>);

impl Default for Left {
    fn default() -> Left {
        Left(Rc::new(Cell::new(MAX_KEPT)))
    }
}

impl Left {
    /// For the shapes of one font.
    pub fn for_font(&self) -> Rc<Kept> {
        Rc::new(Kept {
            left: self.0.clone(),
            own: Cell::new(0),
        })
    }
}

/// What the shapes of one font took of it, which is given back with the font.
pub struct Kept {
    left: Rc<Cell<usize>>,
    own: Cell<usize>,
}

impl Kept {
    /// Takes so much more, or says that there is not so much.
    fn take(&self, corners: usize) -> bool {
        let Some(left) = self.left.get().checked_sub(corners) else {
            return false;
        };
        self.left.set(left);
        self.own.set(self.own.get() + corners);
        true
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.left.set(self.left.get() + self.own.get());
    }
}

/// The most corners that are kept, each in 56 bytes. The other two are what a shape and a piece of
/// it take besides, in corners.
const MAX_KEPT: usize = 4_000_000;
const OF_SHAPE: usize = 16;
const OF_PIECE: usize = 8;

/// What a letter is as the ground of others.
pub enum Solid {
    /// It is mostly room between lines, so nobody says what stands out from it.
    No,
    /// It is as good as a box, and this is what it fills.
    Shapes(Fills),
    /// It is, of so many parts that only its room is known.
    Room,
}

/// In which colour a letter is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Painted {
    /// In the page's.
    ByPage,
    /// In one of its own, or the page's as the drawing took it: red, green, blue, and how much of
    /// it is seen.
    As([u8; 4]),
    /// In several, or as a picture. Some programs draw lines in the page's colour for what it fills,
    /// and others in the one for lines, so there are two answers.
    Mixed(Rc<[Colours; 2]>),
}

/// How many colours of one letter are told apart. On a ground of one colour one of so many is seen,
/// for no more than eight are like it and not like one another.
const FEW: usize = 16;

/// The colours something is drawn in: red, green, blue, and how much of it is seen. Those that
/// nobody tells apart are one, as clear as the clearest of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    first: [[u8; 4]; FEW],
    count: usize,
    /// Whether there were more.
    pub has_more: bool,
}

impl Colours {
    fn one(own: [u8; 4]) -> Colours {
        Colours {
            first: [own; FEW],
            count: 1,
            has_more: false,
        }
    }

    pub fn all(&self) -> &[[u8; 4]] {
        &self.first[..self.count]
    }

    fn add(&mut self, own: [u8; 4]) {
        let [red, green, blue, part] = own;
        let mut known = self.first[..self.count].iter_mut();
        let known =
            known.find(|known| are_alike([known[0], known[1], known[2]], [red, green, blue]));
        match known {
            Some(known) => known[3] = known[3].max(part),
            None if self.count == FEW => self.has_more = true,
            None => {
                self.first[self.count] = own;
                self.count += 1;
            }
        }
    }

    pub fn and(mut self, other: Colours) -> Colours {
        other.all().iter().for_each(|own| self.add(*own));
        self.has_more |= other.has_more;
        self
    }

    /// The one that stands out most from white.
    pub fn plainest(&self) -> [u8; 4] {
        let plain = |own: &&[u8; 4]| {
            let [red, green, blue, part] = own.map(u32::from);
            (part * (765 - red - green - blue), part)
        };
        self.all()
            .iter()
            .max_by_key(plain)
            .copied()
            .unwrap_or_default()
    }

    fn is_white(&self) -> bool {
        self.all().iter().all(|own| is_white_colour(*own))
    }
}

/// A letter of a font: what it says, and how much room its shape takes, in thousandths of its
/// size.
#[derive(Clone)]
pub struct Shape {
    pub text: Rc<str>,
    /// `None` when it draws nothing.
    pub room: Option<Rect>,
    /// Of one that is a drawing: the shapes it fills, when it is nothing but these.
    pub fills: Option<Fills>,
    pub painted: Painted,
    /// Whether it stands for no letter. Some programs leave room for it, and others none.
    pub is_gap: bool,
    /// How far from a box, at most, is what the library takes for one in it.
    pub off: f64,
    /// How far a drawing reaches out of the box that it names.
    pub outside: f64,
    /// Where it is looked at when it is filled, and when only the line around it is drawn.
    spots: Rc<[OnceCell<Rc<Spots>>; 2]>,
    /// What it is as the ground of others.
    solid: Rc<OnceCell<Solid>>,
    kept: Rc<Kept>,
}

impl Shape {
    /// Where the letter is looked at, and how many steps it took to say so: many the first time.
    pub fn spots(
        &self,
        glyph: &Glyph,
        room: Rect,
        is_lined: bool,
        chance: &mut Chance,
    ) -> Read<(Rc<Spots>, usize)> {
        let known = &self.spots[usize::from(is_lined)];
        if let Some(own) = known.get() {
            return Ok((own.clone(), 1));
        }
        let (own, steps) = match (glyph, &self.fills) {
            // Another font's shape stands for this one's.
            _ if self.room.is_none() => Drawn::Room.spots(room, chance)?,
            (Glyph::Outline(own), _) if is_lined => {
                Drawn::Lined(&own.outline()).spots(room, chance)?
            }
            (Glyph::Outline(own), _) => {
                Drawn::Filled(&[(own.outline(), false)]).spots(room, chance)?
            }
            (Glyph::Type3(_), Some(fills)) => Drawn::Filled(fills).spots(room, chance)?,
            (Glyph::Type3(_), None) => Drawn::Room.spots(room, chance)?,
        };
        Ok((known.get_or_init(|| own).clone(), steps))
    }

    /// What it is as the ground of others, when it is filled.
    pub fn solid(&self, glyph: &Glyph) -> &Solid {
        self.solid.get_or_init(|| {
            if self.spots[0].get().is_none_or(|own| own.filled < DENSE) {
                return Solid::No;
            }
            let shapes = match (glyph, &self.fills) {
                (Glyph::Outline(own), _) => Rc::new(vec![(own.outline(), false)]),
                (Glyph::Type3(_), Some(fills)) => fills.clone(),
                (Glyph::Type3(_), None) => return Solid::No,
            };
            let parts = shapes.iter().map(|(own, _)| own.elements().len());
            let parts = parts.sum::<usize>();
            match parts <= MAX_PARTS && self.kept.take(parts) {
                true => Solid::Shapes(shapes),
                false => Solid::Room,
            }
        })
    }
}

/// Shapes, and whether each is filled where its lines go around an odd number of times.
pub type Fills = Rc<Vec<(BezPath, bool)>>;

/// A letter of a font, looked at once for all places where it takes the same from the page. `props`
/// say how the text is drawn that it is in. Says too how many steps that took.
pub fn shape_of(
    font: &Font,
    glyph: &Glyph,
    boxes: &Boxes,
    around: Option<&Rc<Around>>,
    props: &DrawProps,
) -> Read<(Shape, usize)> {
    let code = glyph.char_code();
    let own = (code, around.cloned());
    if let Some(known) = font.shapes.borrow().get(&own) {
        return Ok((known.clone(), 0));
    }
    let looked = match glyph {
        Glyph::Outline(own) => Looked {
            room: Some(own.outline().bounding_box()),
            fills: None,
            painted: Painted::ByPage,
            off: 0.0,
            outside: 0.0,
            steps: 0,
        },
        Glyph::Type3(own) => {
            let lines = around.map_or(0, |around| around.lines);
            drawing_of(own, font, Look::new(boxes, font, lines, props))?
        }
    };
    let Looked {
        room,
        fills,
        painted,
        off,
        outside,
        steps,
    } = looked;
    let room = room.filter(|room| room.is_finite() && !room.is_zero_area());
    let is_gap = glyph.as_unicode().is_none() && font.is_no_letter(code);
    let text = match font.letters(code, glyph.as_unicode()) {
        // Nothing says what it is, and nobody draws anything for it: it only takes room.
        Err(_) if room.is_none() && is_gap => " ".into(),
        text => text?,
    };
    // Programs find a shape in a font in different ways. One that the library does not find may be
    // seen, also when the file says that it is a blank.
    let is_found = match glyph {
        Glyph::Outline(own) => own.glyph_id() != GlyphId::NOTDEF,
        Glyph::Type3(_) => true,
    };
    if !is_found && font.is_inside() && !font.is_code_of_blank(code) && !says_a_letter(&text) {
        return Err(unreadable());
    }
    let shape = Shape {
        text,
        room,
        fills,
        painted,
        is_gap,
        off,
        outside,
        spots: Rc::default(),
        solid: Rc::default(),
        kept: font.kept.clone(),
    };
    if !font.kept.take(OF_SHAPE) {
        return Err(refused(Why::TooLarge));
    }
    font.shapes.borrow_mut().insert(own, shape.clone());
    Ok((shape, steps))
}

/// Whether a font says of a shape what it is. It says of some that they are blanks, also with
/// signs beside them that nobody sees, or signs that are no letters.
pub fn says_a_letter(text: &str) -> bool {
    let is_none = |letter: char| letter.is_control() && !is_blank(letter);
    let is_a_blank = text.contains(is_blank)
        && text
            .chars()
            .all(|letter| is_blank(letter) || is_invisible(letter));
    !is_a_blank && !text.contains(is_none)
}

/// Looks at a letter that is a drawing. A shape is drawn in the colour the library is given for it,
/// and a drawing in its own.
fn drawing_of(own: &Type3Glyph, font: &Font, fresh: Look) -> Read<Looked> {
    // How clear the page is there is no matter here: a shape is as clear in one place and not in
    // another.
    let [red, green, blue, _] = fresh.page.unwrap_or_default();
    let colour = AlphaColor::from_rgba8(red, green, blue, u8::MAX);
    let paint = Paint::Color(Color::from_rgba(colour));
    let look_at = |mut look: Look, transform| {
        own.interpret(&mut look, transform, Affine::IDENTITY, &paint);
        look.seen()
    };
    let again = fresh.clone();
    let mut looked = look_at(fresh, Affine::IDENTITY)?;
    let Some(drawing) = font.drawing(own.char_code()) else {
        // The file does not say itself which drawing it is.
        return match looked.room {
            None if !font.has_one_for_all() => Ok(looked),
            _ => Err(unreadable()),
        };
    };
    if let (Some(bounds), Some(_)) = (drawing.shape, looked.room) {
        let frame = font.frame.as_ref().ok_or_else(damaged)?;
        // As the drawing's own instructions stand, which the box is said for, and about as large as
        // before.
        let stands = frame.matrix * Affine::scale(OF_A_LETTER);
        let large = Affine::scale(stretches(stands)[0]);
        let room = look_at(again, large * stands.inverse())?.room;
        let [own, of_font] = [bounds, frame.bounds].map(|own| large.transform_rect_bbox(own));
        if let Some(room) = room {
            looked.outside = outside(room, own, of_font).ok_or_else(unreadable)?;
        }
        looked.steps *= 2;
        if matches!(looked.painted, Painted::As(_)) {
            looked.painted = Painted::ByPage;
        }
    }
    looked.steps += drawing.steps * OF_INSTRUCTION;
    Ok(looked)
}

/// How far a shape reaches out of the box that it names, or out of that of its font when it names
/// none. Some programs show nothing of it there. `None` when it is a large part of it.
fn outside(room: Rect, own: Rect, of_font: Rect) -> Option<f64> {
    let named = if own.is_zero_area() { of_font } else { own };
    let across = (named.x0 - room.x0).max(room.x1 - named.x1).max(0.0);
    let up = (named.y0 - room.y0).max(room.y1 - named.y1).max(0.0);
    let is_little = across <= PART_OUTSIDE * room.width() && up <= PART_OUTSIDE * room.height();
    is_little.then_some(across.max(up))
}

/// How large the library makes a letter that is one high.
const OF_A_LETTER: f64 = 1000.0;
/// How much of a shape may be out of its box, on each side. A dash has little to lose one way.
const PART_OUTSIDE: f64 = 0.25;
/// What it takes to follow an instruction once more, in steps.
const OF_INSTRUCTION: usize = 10;

/// What a drawing shows.
struct Looked {
    room: Option<Rect>,
    fills: Option<Fills>,
    painted: Painted,
    off: f64,
    outside: f64,
    steps: usize,
}

/// Looks at what a drawing shows.
#[derive(Clone)]
struct Look<'b> {
    /// What may be wrong with the boxes of the file.
    boxes: &'b Boxes,
    /// Which settings of lines the page has another way than they begin, and whether a letter of the
    /// font has lines in the page's colour.
    lines: Settings,
    has_lines: bool,
    /// The page's colour for what it fills, and how it lays that over what is below.
    page: Option<[u8; 4]>,
    blend: BlendMode,
    is_masked: bool,
    /// How far what is there may be from what is drawn, at most.
    off: f64,
    room: Option<Rect>,
    fills: Vec<(BezPath, bool)>,
    /// Whether it shows something besides them, or not all of them.
    has_more: bool,
    /// Whether something of it is not white.
    has_ink: bool,
    /// The colours of all that it drew so far, as programs draw it that take the page's colour for
    /// what it fills also for lines, and as others do.
    colours: [Option<Colours>; 2],
    /// How many dots its pictures have.
    dots: usize,
    /// How much white was drawn over what it showed so far, as large as each piece was.
    whitened: f64,
    /// What each cut lets through: a box, and whether that is all of it.
    cuts: Vec<(Rect, bool)>,
    /// How clear what is drawn together is.
    groups: Vec<f64>,
    /// Whether nobody can say what is seen of it without drawing it.
    is_unsure: bool,
    kept: Rc<Kept>,
    /// Whether that had no room for all of this one.
    is_too_large: bool,
}

impl Look<'_> {
    fn new<'b>(boxes: &'b Boxes, font: &Font, lines: Settings, props: &DrawProps) -> Look<'b> {
        Look {
            boxes,
            lines,
            has_lines: font.takes.get() & LINE != 0,
            page: colour_of(&props.paint),
            blend: props.blend_mode,
            is_masked: props.soft_mask.is_some(),
            off: 0.0,
            room: None,
            fills: Vec::new(),
            has_more: false,
            has_ink: false,
            colours: [None; 2],
            dots: 0,
            whitened: 0.0,
            cuts: Vec::new(),
            groups: Vec::new(),
            is_unsure: false,
            kept: font.kept.clone(),
            is_too_large: false,
        }
    }

    fn seen(self) -> Read<Looked> {
        if self.is_too_large {
            return Err(refused(Why::TooLarge));
        }
        if self.is_unsure {
            return Err(unreadable());
        }
        let painted = match self.colours {
            [Some(one), Some(other)] => match (one.all(), one == other && !one.has_more) {
                ([own], true) => Painted::As(*own),
                _ => Painted::Mixed(Rc::new([one, other])),
            },
            _ => Painted::ByPage,
        };
        Ok(Looked {
            room: self.room,
            fills: (!self.has_more).then(|| Rc::new(self.fills)),
            painted,
            off: self.off,
            outside: 0.0,
            steps: self.dots,
        })
    }

    /// Notes the colours of something that is seen, which are not the same in all programs.
    fn paint(&mut self, own: [Colours; 2]) {
        let faint = self.groups.iter().product::<f64>().clamp(0.0, 1.0);
        for (known, mut own) in self.colours.iter_mut().zip(own) {
            for [.., part] in &mut own.first {
                *part = (f64::from(*part) * faint).round() as u8;
            }
            *known = Some(known.map_or(own, |known| known.and(own)));
        }
    }

    /// Looks at lines, and says what room they take. Those that take something from the page are
    /// drawn in different ways, so they may stray from what the library draws.
    fn line(&mut self, path: &BezPath, line: &StrokeProps, transform: Affine) -> Read<Rect> {
        // One of no width is there too.
        let all = (transform * path.clone()).bounding_box().inflate(0.5, 0.5);
        let room_of = |line: &StrokeProps| -> Read<Rect> {
            let own = wide::around(path, line, transform)?;
            let areas = [Some(own.sure), own.unsure].into_iter().flatten();
            Ok(areas.fold(all, |all, own| all.union(own.bounds)))
        };
        let own = room_of(line)?;
        if self.lines == 0 {
            return Ok(own);
        }
        let mut usual = line.clone();
        for (setting, set) in [
            (
                WIDTH,
                (|line| line.line_width = 1.0) as fn(&mut StrokeProps),
            ),
            (ENDS, |line| line.line_cap = StrokeProps::default().line_cap),
            (CORNERS, |line| {
                line.line_join = StrokeProps::default().line_join
            }),
            (SHARP, |line| {
                line.miter_limit = StrokeProps::default().miter_limit
            }),
        ] {
            if self.lines & setting != 0 {
                set(&mut usual);
            }
        }
        let width = f64::from(line.line_width.max(usual.line_width));
        self.off = self.off.max(width / 2.0 * stretches(transform)[0]);
        Ok(own.union(room_of(&usual)?))
    }

    /// In which colours lines are. Some programs draw those in the page's colour for lines in the
    /// one for what it fills.
    fn colours_of_line(&mut self, own: [u8; 4]) -> [Colours; 2] {
        let theirs = self.page.filter(|_| self.has_lines).unwrap_or(own);
        self.is_unsure |= is_white_colour(own) != is_white_colour(theirs);
        [theirs, own].map(Colours::one)
    }

    fn add(&mut self, bounds: Rect, is_white: bool) {
        if self.groups.iter().product::<f64>() < CLEAR || !bounds.is_finite() {
            return;
        }
        for (cut, is_a_box) in &self.cuts {
            if common(*cut, bounds).is_zero_area() {
                return;
            }
            let slack = cut.inflate(SLACK, SLACK);
            let is_whole = *is_a_box && slack.union(bounds) == slack;
            self.is_unsure |= !is_whole;
        }
        // White over what it drew before may take it away, in one piece or in several.
        if let (true, true, Some(all)) = (is_white, self.has_ink, self.room) {
            self.whitened += common(all, bounds).area();
            self.is_unsure |= self.whitened > MOST_WHITE * all.area();
        }
        self.has_ink |= !is_white;
        self.room = Some(self.room.map_or(bounds, |all| all.union(bounds)));
    }

    fn add_picture(&mut self, image: &Image, transform: Affine) {
        self.has_more = true;
        let dots = u64::from(image.width()) * u64::from(image.height());
        if dots > MAX_DOTS {
            self.is_unsure = true;
            return;
        }
        self.dots += dots as usize;
        let whole = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
        // What it shows, and in which colours. Nobody unpacks one that says nothing here.
        let (mut seen, mut dots) = (None, 0);
        match image {
            Image::Stencil(stencil) => {
                let look = |parts: LumaData, paint: &Paint| {
                    let own = colour_of(paint).map(Colours::one);
                    seen = own.map(|own| room_of(&parts, whole).zip(Some(own)));
                };
                stencil.with_stencil(look, None);
            }
            Image::Raster(raster) => raster.with_rgba(
                |colours, parts| {
                    dots = parts.as_ref().map_or(0, |parts| parts.data.len());
                    let room = parts
                        .as_ref()
                        .map_or(Some(whole), |parts| room_of(parts, whole));
                    seen = Some(room.zip(colours_of(&colours, parts.as_ref())));
                },
                None,
            ),
        }
        self.dots += dots;
        match seen {
            Some(Some((room, own))) => {
                self.paint([own; 2]);
                self.add(transform.transform_rect_bbox(room), own.is_white());
            }
            Some(None) => {}
            None => self.is_unsure = true,
        }
    }
}

/// Whether a dot of a picture is seen that is drawn by so much.
fn is_drawn(dot: u8) -> bool {
    f64::from(dot) / 255.0 >= CLEAR
}

/// The colours of the dots of a picture of which something is drawn. What says how much may have
/// more dots or fewer.
fn colours_of(picture: &ImageData, parts: Option<&LumaData>) -> Option<Colours> {
    let (bytes, each) = match picture {
        ImageData::Rgb(own) => (&own.data, 3),
        ImageData::Luma(own) => (&own.data, 1),
    };
    let [width, height] = [picture.width(), picture.height()].map(|own| (own as usize).max(1));
    // The dots of the one that a dot of the other lies on.
    let below = |own: usize, all: usize, theirs: u32| {
        let theirs = theirs as usize;
        own * theirs / all..((own + 1) * theirs).div_ceil(all)
    };
    // As much as of the clearest of them.
    let part_of = |nth: usize| {
        let Some(parts) = parts else {
            return u8::MAX;
        };
        let rows = below(nth / width, height, parts.height).map(|row| {
            let from = row * parts.width as usize;
            let dots = below(nth % width, width, parts.width);
            let dots = parts.data.get(from + dots.start..from + dots.end);
            dots.map_or(u8::MAX, |dots| dots.iter().copied().max().unwrap_or(0))
        });
        rows.max().unwrap_or(0)
    };
    let mut colours: Option<Colours> = None;
    for (nth, dot) in bytes.chunks_exact(each).enumerate() {
        let part = part_of(nth);
        if !is_drawn(part) {
            continue;
        }
        let [red, green, blue] = [0, each / 2, each - 1].map(|nth| dot[nth]);
        let own = [red, green, blue, part];
        match &mut colours {
            Some(colours) => colours.add(own),
            None => colours = Some(Colours::one(own)),
        }
    }
    colours
}

/// The box around all dots of a picture that are drawn, in the room that the picture takes.
fn room_of(parts: &LumaData, whole: Rect) -> Option<Rect> {
    let width = (parts.width as usize).max(1);
    let mut room: Option<Rect> = None;
    for (nth, row) in parts.data.chunks(width).enumerate() {
        let first = row.iter().position(|dot| is_drawn(*dot));
        let last = row.iter().rposition(|dot| is_drawn(*dot));
        if let (Some(first), Some(last)) = (first, last) {
            let own = Rect::new(
                first as f64,
                nth as f64,
                last as f64 + 1.0,
                nth as f64 + 1.0,
            );
            room = Some(room.map_or(own, |all| all.union(own)));
        }
    }
    let [across, down] = [
        whole.width() / f64::from(parts.width.max(1)),
        whole.height() / f64::from(parts.height.max(1)),
    ];
    room.map(|room| Affine::scale_non_uniform(across, down).transform_rect_bbox(room))
}

fn is_clear(paint: &Paint) -> bool {
    colour_of(paint).is_some_and(|[.., part]| f64::from(part) / 255.0 < CLEAR)
}

/// Red, green and blue of it, and how much of it is seen. `None` of a pattern.
fn colour_of(paint: &Paint) -> Option<[u8; 4]> {
    match paint {
        Paint::Color(colour) => Some(colour.to_rgba().to_rgba8()),
        Paint::Pattern(_) => None,
    }
}

fn is_white_colour([red, green, blue, _]: [u8; 4]) -> bool {
    Colour::new([red, green, blue].map(|part| f64::from(part) / 255.0)).is_white()
}

impl<'a> Device<'a> for Look<'_> {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if is_clear(&props.paint) || path.elements().is_empty() {
            return;
        }
        self.is_too_large |= !self.kept.take(path.elements().len() + OF_PIECE);
        if self.is_too_large {
            return;
        }
        // The library does not always tell that something is a box to it.
        let strays = self.boxes.of(path.bounding_box()).strays(mode);
        self.off = self.off.max(strays * stretches(props.transform)[0]);
        self.is_unsure |= matches!(props.paint, Paint::Pattern(_))
            || props.soft_mask.is_some() != self.is_masked
            || props.blend_mode != self.blend;
        let own = props.transform * path.clone();
        let bounds = own.bounding_box();
        match mode {
            DrawMode::Fill(rule) if self.groups.is_empty() => {
                self.fills.push((own, matches!(rule, FillRule::EvenOdd)));
            }
            _ => self.has_more = true,
        }
        // It is unsure already where a pattern fills it.
        let own = colour_of(&props.paint).unwrap_or_default();
        let (bounds, colours) = match mode {
            DrawMode::Fill(_) | DrawMode::Invisible => (Ok(bounds), [Colours::one(own); 2]),
            DrawMode::Stroke(line) | DrawMode::FillAndStroke(_, line) => {
                let room = self.line(path, line, props.transform);
                (room, self.colours_of_line(own))
            }
        };
        let Ok(bounds) = bounds else {
            self.is_unsure = true;
            return;
        };
        if !bounds.is_zero_area() {
            self.paint(colours);
            self.add(bounds, is_white_colour(own));
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        let bounds = clip.path.bounding_box();
        let bounds = if bounds.is_finite() {
            bounds
        } else {
            Rect::ZERO
        };
        self.cuts.push((bounds, super::sight::is_a_box(&clip.path)));
    }

    fn push_transparency_group(
        &mut self,
        alpha: f32,
        mask: Option<SoftMask<'a>>,
        blend: BlendMode,
        _: bool,
        takes_away: bool,
    ) {
        self.groups.push(f64::from(alpha));
        self.is_unsure |= mask.is_some() != self.is_masked || takes_away || blend != self.blend;
    }

    // `super::walk` has refused a font whose drawings show a text of their own.
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.add_picture(&image, props.transform);
    }

    fn pop_clip(&mut self) {
        self.cuts.pop();
    }

    fn pop_transparency_group(&mut self) {
        self.groups.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_that_nobody_tells_apart_are_one_as_clear_as_the_clearest() {
        let mut all = Colours::one([10, 10, 10, 40]);
        all.add([12, 9, 10, 200]);
        all.add([10, 10, 10, 90]);
        assert_eq!(all.all(), [[10, 10, 10, 200]]);
        all.add([200, 10, 10, 60]);
        assert_eq!(all.all(), [[10, 10, 10, 200], [200, 10, 10, 60]]);
    }

    #[test]
    fn the_plainest_colour_stands_out_most_from_white() {
        let of = |[one, other]: [[u8; 4]; 2]| Colours::one(one).and(Colours::one(other)).plainest();
        let [black, grey, red] = [[0, 0, 0, 255], [150, 150, 150, 255], [255, 0, 0, 255]];
        let faint = [0, 0, 0, 20];
        for [plain, other] in [[black, grey], [black, red], [red, grey], [grey, faint]] {
            assert_eq!([of([plain, other]), of([other, plain])], [plain; 2]);
        }
    }

    #[test]
    fn a_shape_may_reach_a_little_out_of_its_box_on_any_side() {
        let own = Rect::new(0.0, 0.0, 10.0, 20.0);
        let of = |room: [f64; 4]| outside(Rect::new(room[0], room[1], room[2], room[3]), own, own);
        assert_eq!(of([0.0, 0.0, 10.0, 20.0]), Some(0.0));
        assert_eq!(of([-1.0, 0.0, 10.0, 20.0]), Some(1.0));
        assert_eq!(of([0.0, 0.0, 12.0, 20.0]), Some(2.0));
        assert_eq!(of([0.0, -3.0, 10.0, 20.0]), Some(3.0));
        assert_eq!(of([-1.0, 0.0, 10.0, 24.0]), Some(4.0));
        assert_eq!(of([0.0, 0.0, 14.0, 20.0]), None, "wide");
        assert_eq!(of([0.0, 0.0, 10.0, 27.0]), None, "high");
        let none = Rect::new(0.0, 0.0, 0.0, 0.0);
        assert_eq!(
            outside(Rect::new(0.0, 0.0, 11.0, 20.0), none, own),
            Some(1.0)
        );
    }

    #[test]
    fn colours_that_are_not_kept_are_said() {
        let own = |nth: usize| [nth as u8 * 50, 0, 0, 255];
        let other = |nth: usize| [nth as u8 * 50, 200, 0, 255];
        let four = |of: &dyn Fn(usize) -> [u8; 4]| {
            let mut all = Colours::one(of(0));
            (1..4).for_each(|nth| all.add(of(nth)));
            all
        };
        let eight = four(&own).and(four(&other));
        assert_eq!((eight.all().len(), eight.has_more), (8, false));
        let mut all = eight;
        for nth in 0..FEW - 8 {
            all.add([nth as u8 * 30, 100, 200, 255]);
        }
        assert_eq!((all.all().len(), all.has_more), (FEW, false));
        all.add(own(1));
        assert!(!all.has_more, "one that is known");
        all.add([0, 0, 100, 255]);
        assert_eq!((all.all().len(), all.has_more), (FEW, true));
        assert!(eight.and(all).has_more);
    }
}
