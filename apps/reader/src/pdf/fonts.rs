//! A PDF's fonts, as far as they say which letters their shapes are (M10 T10.6; ADR-037, 8).
//!
//! The PDF library draws a font it cannot load in the shapes of another, and guesses letters that
//! nothing in the file says. Neither may pass: such a font refuses the file.

use super::around::{Around, Settings};
use super::frame::File;
use super::known;
use super::shapes::{Kept, Shape};
use super::tokens::{Dict, Value, damaged};
use super::unreadable;
use super::walk::numbers;
use crate::Read;
use crate::symbols::{self, is_private};
use hayro_interpret::font::FontQuery;
use hayro_interpret::hayro_cmap::{BfString, CMap, CMapName, CodespaceRange, load_embedded};
use hayro_interpret::hayro_syntax::content::TypedIter;
use hayro_interpret::hayro_syntax::page::Resources;
use hayro_interpret::kurbo::{Affine, Rect};
use hayro_interpret::{Context, DummyDevice, InterpreterCache, InterpreterSettings, interpret};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A font where a page names it, as the library has it.
pub struct Named<'n, 'f> {
    pub name: &'n [u8],
    pub theirs: &'n Resources<'f>,
}

/// How the codes of a text name the shapes of its font.
enum Kind {
    /// A byte for each.
    Simple,
    /// As many bytes as this list of codes says.
    Composite(Box<CMap>),
    /// The same as simple, with shapes that are drawings of the file's own.
    Drawn,
}

/// What says which letter a code of a simple font is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// The name of its shape.
    Name,
    /// A list of codes that programs share.
    Code,
    Nothing,
}

/// A letter by its number, and what the page has where it stands.
pub type Drawn = (u32, Option<Rc<Around>>);

/// What the file says of a letter that is a drawing.
#[derive(Clone, Copy)]
pub struct Drawing {
    /// The box it names, when it is only a shape in the page's colour.
    pub shape: Option<Rect>,
    /// How far it says that the next letter stands.
    pub wide: f64,
    /// How many steps it takes to go through its instructions.
    pub steps: usize,
}

impl Drawing {
    /// One that nothing is known of yet.
    pub const NOTHING: Drawing = Drawing {
        shape: None,
        wide: 0.0,
        steps: 0,
    };
}

/// What a font says of all its drawings.
pub struct Frame {
    /// How they stand in a letter that is one high.
    pub matrix: Affine,
    /// The box that all of them are in.
    pub bounds: Rect,
}

pub struct Font {
    kind: Kind,
    /// The letters the file says for its codes.
    letters: Option<CMap>,
    signs: symbols::Font,
    by: Box<[By; 256]>,
    /// Whether the program that draws its shapes is in the file.
    is_inside: bool,
    /// What every program draws for the codes of a font that is not in the file, when the file also
    /// has a list of their letters.
    known: Option<Vec<Option<String>>>,
    /// Its shapes by their codes, and by what they take from the page where they are drawings.
    pub shapes: RefCell<HashMap<Drawn, Shape>>,
    /// What its drawings take.
    pub takes: Cell<Settings>,
    /// The names its codes have there, and what is known of the drawing of each.
    names: HashMap<u32, Rc<[u8]>>,
    drawings: OnceCell<HashMap<u32, Drawing>>,
    /// Whether it has a drawing for all names that it has none for, and how large its letters are
    /// by the size it is said to have, in a line that is not turned over and in one that is.
    has_one_for_all: Cell<bool>,
    large_by: Cell<[f64; 2]>,
    pub frame: Option<Frame>,
    /// What its shapes took of what all fonts of the file have.
    pub kept: Rc<Kept>,
}

/// How high the highest letter of a font is, by the size of the font, and about how wide the widest.
const HIGHEST: f64 = 0.7;
/// A sign that hangs below its line, and so many times as deep as it is wide, goes over several
/// lines, like a large brace. A narrow letter stands on its line.
const TALL: f64 = 2.45;
/// How many times as large as the one in the middle a sign may be to say how large its font is.
const LIKE_OTHERS: f64 = 3.0;
/// By how much more or less than that its size may still be meant for it. The smallest is a font
/// that has only a point, and the largest one of signs that go over several lines.
const MEANT: RangeInclusive<f64> = 0.08..=6.0;
/// How many times as large as their size letters may be: some have the size of a dot of a printer.
const LARGEST_BY: f64 = 1e5;

/// The most drawings that one font shows: it has a byte for each.
const MAX_DRAWN: usize = 256;

/// The most letters that one shape stands for.
pub const MAX_OF_ONE: usize = 8;

/// The fourteen fonts every program has.
const STANDARD: [&str; 6] = [
    "Helvetica",
    "Times",
    "Courier",
    "Arial",
    "Symbol",
    "ZapfDingbats",
];

impl Font {
    pub fn of(file: &File, dict: &Dict, named: &Named, kept: Rc<Kept>) -> Read<Font> {
        let kind = file.get(dict, "Subtype")?;
        let kind = kind.name().ok_or_else(damaged)?;
        let mut described = dict.clone_of(file, "FontDescriptor")?;
        let kind = match kind {
            b"Type1" | b"MMType1" | b"TrueType" => Kind::Simple,
            b"Type3" => Kind::Drawn,
            b"Type0" => {
                let below = file.get(dict, "DescendantFonts")?;
                let below = below.list().and_then(<[Value]>::first).cloned();
                let below = file.at(&below.ok_or_else(damaged)?)?;
                described = below
                    .dict()
                    .ok_or_else(damaged)?
                    .clone_of(file, "FontDescriptor")?;
                Kind::Composite(Box::new(codes_of(file, &file.get(dict, "Encoding")?, 0)?))
            }
            _ => return Err(damaged()),
        };
        let name = file.get(dict, "BaseFont")?;
        let name = String::from_utf8_lossy(name.name().unwrap_or_default()).into_owned();
        let name = without_mark(&name);
        let mut font = Font {
            letters: letters_of(file, dict)?,
            signs: signs_of(name),
            by: Box::new([By::Nothing; 256]),
            is_inside: false,
            known: None,
            shapes: RefCell::default(),
            takes: Cell::default(),
            names: HashMap::new(),
            drawings: OnceCell::new(),
            has_one_for_all: Cell::new(false),
            large_by: Cell::new([1.0; 2]),
            frame: match kind {
                Kind::Drawn => Some(frame_of(file, dict)?),
                _ => None,
            },
            kept,
            kind,
        };
        for part in ["FontFile", "FontFile2", "FontFile3"] {
            if let Value::Stream(program) = file.get(&described, part)? {
                // The library unpacks it and looks through it for each font that names it.
                file.has_read(file.data(&program)?.len())?;
                font.is_inside = true;
            }
        }
        if font.is_inside {
            is_loaded(file, named, matches!(font.kind, Kind::Composite(_)))?;
        }
        if !matches!(font.kind, Kind::Composite(_)) {
            font.name_codes(file, dict, &described, name)?;
        }
        if matches!(font.kind, Kind::Simple) && !font.is_inside && font.letters.is_some() {
            font.known = Some(known::letters_of(file, dict)?);
        }
        Ok(font)
    }

    /// Whether its shapes are drawings of the file's own.
    pub fn is_drawn(&self) -> bool {
        matches!(self.kind, Kind::Drawn)
    }

    /// Notes what is known of its drawings, by their names, and what all of them take.
    pub fn set_drawings(&self, known: &HashMap<Rc<[u8]>, Drawing>, takes: Settings) {
        let own = self.names.iter().filter_map(|(code, name)| {
            let drawing = known.get(name)?;
            Some((*code, *drawing))
        });
        let own = own.collect();
        let large_by = [false, true].map(|is_turned| self.how_large(&own, is_turned));
        self.large_by.set(large_by);
        self.has_one_for_all.set(known.contains_key(NO_NAME));
        // It is noted once, before any letter of the font is shown.
        let _ = self.drawings.set(own);
        self.takes.set(takes);
    }

    /// How many times as large as its size a font of drawings is, by the largest of them that is
    /// not far larger than others are. The size of some fonts says nothing. Which side of a drawing
    /// hangs below its line depends on whether that line is turned over.
    fn how_large(&self, drawings: &HashMap<u32, Drawing>, is_turned: bool) -> f64 {
        let Some(frame) = &self.frame else {
            return 1.0;
        };
        let [right, up, left, high, ..] = frame.matrix.as_coeffs();
        let own = |drawing: &Drawing| {
            let wide = drawing.wide * right.hypot(up);
            let Some(shape) = drawing.shape else {
                return wide / HIGHEST;
            };
            let [low, top] = [shape.y0, shape.y1].map(|end| end * left.hypot(high));
            let [deep, tall] = match (high < 0.0) != is_turned {
                true => [top.abs(), low.abs()],
                false => [low.abs(), top.abs()],
            };
            // A point or a dash is low, a brace high, and both are known by their width.
            let is_brace = deep > tall && wide > 0.0 && deep > TALL * wide;
            match deep.max(tall) / HIGHEST {
                _ if is_brace => wide,
                high if high > 0.0 => high.max(wide),
                _ => wide / HIGHEST,
            }
        };
        let all = drawings.values().map(own).filter(|own| *own > 0.0);
        let mut all: Vec<f64> = all.collect();
        all.sort_by(f64::total_cmp);
        let middle = all.get(all.len() / 2).copied().unwrap_or(1.0);
        let is_like_others = |own: &&f64| **own <= LIKE_OTHERS * middle;
        match all.iter().rfind(is_like_others) {
            Some(by) if *by <= LARGEST_BY && !MEANT.contains(by) => *by,
            _ => 1.0,
        }
    }

    pub fn large_by(&self, is_turned: bool) -> f64 {
        self.large_by.get()[usize::from(is_turned)]
    }

    /// Whether some programs draw something for a code that the font has no drawing for.
    pub fn has_one_for_all(&self) -> bool {
        self.has_one_for_all.get()
    }

    /// What is known of the drawing of a code. `None` when the file has none under its name, or
    /// does not say the name itself.
    pub fn drawing(&self, code: u32) -> Option<Drawing> {
        self.drawings.get()?.get(&code).copied()
    }

    /// Whether its shapes are in the file. Those of another font only stand for them.
    pub fn has_its_shapes(&self) -> bool {
        self.is_inside || self.is_drawn()
    }

    /// Whether the program that draws its shapes is in the file.
    pub fn is_inside(&self) -> bool {
        self.is_inside
    }

    /// Whether a code is the one that every list has for a blank. Many files leave out its shape.
    pub fn is_code_of_blank(&self, code: u32) -> bool {
        matches!(self.kind, Kind::Simple) && matches!(code, 32 | 160)
    }

    /// Notes what says the letter of each code.
    fn name_codes(&mut self, file: &File, dict: &Dict, described: &Dict, name: &str) -> Read<()> {
        let encoding = file.get(dict, "Encoding")?;
        let (base, changes) = match encoding.dict() {
            Some(own) => (
                file.get(own, "BaseEncoding")?,
                file.get(own, "Differences")?,
            ),
            None => (encoding, Value::Nothing),
        };
        let usual: By = match base.name() {
            Some(b"WinAnsiEncoding" | b"MacRomanEncoding") => By::Code,
            Some(b"StandardEncoding" | b"MacExpertEncoding") => By::Code,
            _ => self.by_its_own(file, dict, described, name)?,
        };
        *self.by = [usual; 256];
        // By a letter's name, each program finds another sign in such a font, or none.
        let is_true_type = file.get(dict, "Subtype")?.name() == Some(b"TrueType");
        let named = match self.signs {
            symbols::Font::Plain => By::Name,
            _ if is_true_type => By::Nothing,
            _ => By::Name,
        };
        let mut code = None;
        for change in changes.list().unwrap_or_default() {
            match file.at(change)? {
                Value::Name(own) => {
                    let at: usize = code.ok_or_else(damaged)?;
                    *self.by.get_mut(at).ok_or_else(damaged)? = named;
                    code = Some(at + 1);
                    // Of two names some programs take the first, and others the last.
                    let at = u32::try_from(at).map_err(|_| damaged())?;
                    let before = self.names.insert(at, own.clone());
                    if before.is_some_and(|before| before != own) {
                        return Err(unreadable());
                    }
                }
                number => code = Some(number.count().ok_or_else(damaged)?),
            }
        }
        Ok(())
    }

    /// What says the letters of a font that names no list of codes. The library takes the names
    /// inside the font where it has some, and for the rest those of an old list.
    fn by_its_own(&self, file: &File, dict: &Dict, described: &Dict, name: &str) -> Read<By> {
        let flags = file.get(described, "Flags")?.count().unwrap_or(0);
        let has_plain_letters = flags & 32 != 0 && flags & 4 == 0;
        let is_standard = STANDARD.iter().any(|known| name.starts_with(known));
        let kind = file.get(dict, "Subtype")?;
        Ok(match kind.name() {
            Some(b"Type1" | b"MMType1") if self.is_inside || is_standard => By::Name,
            Some(b"Type1" | b"MMType1" | b"TrueType") if has_plain_letters => By::Code,
            // Programs have it, and draw the same sign for a code as everywhere.
            Some(_) if !self.is_inside && !matches!(self.signs, symbols::Font::Plain) => By::Code,
            _ => By::Nothing,
        })
    }

    /// The codes of a text, one for each of its letters.
    pub fn codes(&self, text: &[u8]) -> Read<Vec<u32>> {
        let Kind::Composite(list) = &self.kind else {
            return Ok(text.iter().map(|byte| u32::from(*byte)).collect());
        };
        let mut codes = Vec::with_capacity(text.len() / 2);
        let mut rest = text;
        while !rest.is_empty() {
            let size = (1..=rest.len().min(4)).find(|size| holds(list, &rest[..*size]));
            let (code, after) = rest.split_at(size.ok_or_else(damaged)?);
            codes.push(number_of(code));
            rest = after;
        }
        Ok(codes)
    }

    /// Whether nothing of a text is seen, whatever is done with it.
    pub fn is_blank(&self, code: u32) -> bool {
        match self
            .letters
            .as_ref()
            .and_then(|own| own.lookup_bf_string(code))
        {
            Some(BfString::Char(letter)) => delego_domain::text::is_blank(letter),
            Some(BfString::String(_)) => false,
            None => code == 32 && matches!(self.kind, Kind::Simple),
        }
    }

    /// Whether a code stands for no letter in a font every program has. They draw nothing for it,
    /// and give it no room. (Some of the fonts of signs draw a box.)
    pub fn is_no_letter(&self, code: u32) -> bool {
        let is_plain = matches!(self.signs, symbols::Font::Plain);
        let is_one = matches!(self.kind, Kind::Simple) && self.letters.is_none();
        code < 32 && is_plain && is_one && !self.is_inside
    }

    /// The letters of a code, when `theirs` is what the library takes it for.
    pub fn letters(&self, code: u32, theirs: Option<BfString>) -> Read<Rc<str>> {
        let text = self.said_letters(code, theirs)?;
        // One shape is no sentence, whatever the file says.
        if text.chars().count() > MAX_OF_ONE {
            return Err(unreadable());
        }
        if let Some(known) = &self.known {
            let at = usize::try_from(code).map_err(|_| damaged())?;
            let shown = match (self.signs, self.by.get(at)) {
                (symbols::Font::Plain, _) | (_, Some(By::Name)) => {
                    let known = known.get(at).and_then(Option::as_deref);
                    known.map(|known| known.chars().map(in_letters).collect())
                }
                (signs, _) => char::from_u32(code)
                    .and_then(|typed| signs.shows(typed))
                    .map(String::from),
            };
            if !known::is_shown(&text, shown.as_deref()) {
                return Err(unreadable());
            }
        }
        Ok(text)
    }

    fn said_letters(&self, code: u32, theirs: Option<BfString>) -> Read<Rc<str>> {
        let said = self
            .letters
            .as_ref()
            .and_then(|own| own.lookup_bf_string(code));
        let is_said = !matches!(said, None | Some(BfString::Char('\0')));
        let by = match usize::try_from(code).ok().and_then(|at| self.by.get(at)) {
            _ if is_said => By::Nothing,
            Some(By::Nothing) if !matches!(self.kind, Kind::Composite(_)) => {
                return Err(unreadable());
            }
            Some(by) => *by,
            None => By::Nothing,
        };
        if by == By::Code && !matches!(self.signs, symbols::Font::Plain) {
            let sign = char::from_u32(code).and_then(|typed| self.signs.shows(typed));
            let sign = sign.filter(|sign| *sign >= ' ').ok_or_else(unreadable)?;
            return Ok(sign.to_string().into());
        }
        let one = |letter: char| match (self.signs, by) {
            // A name says the sign itself, whichever font draws it.
            (_, By::Name) => Some(letter),
            (symbols::Font::Plain, _) => Some(letter),
            (signs, _) => self.sign(signs, code, letter),
        };
        let is_known = |letter: &char| !is_private(*letter) && *letter != '\u{FFFD}';
        let letters = |letter| match joined_letters(letter) {
            Some(letters) => Ok(letters.to_string()),
            None => {
                let letter = one(letter).filter(is_known).ok_or_else(unreadable)?;
                Ok(letter.to_string())
            }
        };
        match theirs.ok_or_else(unreadable)? {
            BfString::Char(letter) => Ok(letters(letter)?.into()),
            BfString::String(text) => {
                let text = text.chars().map(letters).collect::<Read<String>>()?;
                Ok(text.into())
            }
        }
    }

    /// The sign of a symbol font for which the file says a letter. Many programs say the one that
    /// was typed, and not the one it shows.
    fn sign(&self, signs: symbols::Font, code: u32, letter: char) -> Option<char> {
        let shown = signs.shows(letter);
        let is_typed = matches!(self.kind, Kind::Simple) && u32::from(letter) == code;
        if is_private(letter) || is_typed || shown == Some(letter) {
            return shown;
        }
        (u32::from(letter) >= 0x100 || delego_domain::text::is_blank(letter)).then_some(letter)
    }
}

/// The name of what stands for all that a font has no drawing for.
const NO_NAME: &[u8] = b".notdef";

/// How the drawings of a font stand, and the box around them. Some programs draw none of a font that
/// does not say the box.
fn frame_of(file: &File, dict: &Dict) -> Read<Frame> {
    let matrix = file.get(dict, "FontMatrix")?;
    if matrix.is_nothing() {
        return Err(unreadable());
    }
    let matrix = numbers::<6>(file, &matrix)?;
    // The library leaves out how far a font moves its letters. Programs put another matrix in the
    // place of one that begins with nought, or leaves nothing of a letter.
    let [first, .., right, up] = matrix;
    let is_usual = first != 0.0 && right == 0.0 && up == 0.0;
    let matrix = Affine::new(matrix);
    if !is_usual || matrix.determinant() == 0.0 || !matrix.inverse().is_finite() {
        return Err(unreadable());
    }
    // Without how wide its letters are, some programs show those of another font.
    let widths = file.get(dict, "Widths")?;
    let widths = widths.list().filter(|own| !own.is_empty());
    let widths = widths.ok_or_else(unreadable)?;
    if widths.len() > MAX_DRAWN {
        return Err(damaged());
    }
    for own in widths {
        file.at(own)?.number().ok_or_else(damaged)?;
    }
    Ok(Frame {
        matrix,
        bounds: box_of(numbers(file, &file.get(dict, "FontBBox")?)?),
    })
}

/// The box between two corners, whichever they are.
pub fn box_of([a, b, c, d]: [f64; 4]) -> Rect {
    Rect::new(a, b, c, d).abs()
}

impl Dict {
    /// A dictionary under a name, or an empty one.
    fn clone_of(&self, file: &File, name: &str) -> Read<Rc<Dict>> {
        super::layers::part_of(file, self, name)
    }
}

/// The letters of a sign: itself, or those that it is drawn of.
fn in_letters(letter: char) -> String {
    joined_letters(letter).map_or_else(|| letter.to_string(), str::to_string)
}

/// The letters of a shape that is several of them, drawn as one.
fn joined_letters(letter: char) -> Option<&'static str> {
    Some(match letter {
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' => "ſt",
        'ﬆ' => "st",
        _ => return None,
    })
}

/// A font's name without the letters that say it is only a part of one: `ABCDEF+Wingdings`.
fn without_mark(name: &str) -> &str {
    match name.split_once('+') {
        Some((mark, rest)) if mark.len() == 6 => rest,
        _ => name,
    }
}

/// Which signs a font shows, by its name: `Symbol,Bold`, `Wingdings-Regular`.
fn signs_of(name: &str) -> symbols::Font {
    let whole = symbols::Font::named(&name.replace('-', ""));
    match (whole, name.split([',', '-']).next()) {
        (symbols::Font::Plain, Some(first)) => symbols::Font::named(first),
        _ => whole,
    }
}

/// What the file says of the letters of a font's codes.
fn letters_of(file: &File, dict: &Dict) -> Read<Option<CMap>> {
    let Value::Stream(list) = file.get(dict, "ToUnicode")? else {
        // The library takes the name of a list of codes for one of letters.
        return match dict.get(b"ToUnicode").is_nothing() {
            true => Ok(None),
            false => Err(unreadable()),
        };
    };
    let list = CMap::parse(&file.data(&list)?, load_embedded);
    list.map(Some).ok_or_else(unreadable)
}

/// The list that says which bytes are one code.
fn codes_of(file: &File, encoding: &Value, depth: usize) -> Read<CMap> {
    const MAX_DEPTH: usize = 8;
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    let list = match encoding {
        Value::Name(name) => match CMapName::from_bytes(name) {
            CMapName::IdentityH => Some(CMap::identity_h()),
            CMapName::IdentityV => Some(CMap::identity_v()),
            name => load_embedded(name).and_then(|list| CMap::parse(list, load_embedded)),
        },
        Value::Stream(stream) => {
            let data = file.data(stream)?;
            match file.get(&stream.dict, "UseCMap")? {
                Value::Nothing => CMap::parse(&data, load_embedded),
                base => CMap::parse_with_base(&data, codes_of(file, &base, depth + 1)?),
            }
        }
        _ => None,
    };
    list.ok_or_else(unreadable)
}

fn number_of(code: &[u8]) -> u32 {
    code.iter()
        .fold(0, |code, byte| code << 8 | u32::from(*byte))
}

/// Whether these bytes are one code of a list: each of them within its own bounds.
fn holds(list: &CMap, code: &[u8]) -> bool {
    let is_in = |range: &CodespaceRange| {
        let bounds = |number: u32| number.to_be_bytes();
        let (low, high) = (bounds(range.low()), bounds(range.high()));
        let from = 4 - code.len();
        usize::from(range.byte_len()) == code.len()
            && (code.iter().zip(&low[from..]).zip(&high[from..]))
                .all(|((byte, low), high)| (low..=high).contains(&byte))
    };
    list.codespace_ranges().iter().any(is_in) || list.base().is_some_and(|base| holds(base, code))
}

/// Whether the library draws a font that is in the file in its own shapes. It says nothing when it
/// takes others, but it asks for them.
fn is_loaded(file: &File, named: &Named, is_composite: bool) -> Read<()> {
    let has_asked = Arc::new(AtomicBool::new(false));
    let (asked, failed) = (has_asked.clone(), has_asked.clone());
    let settings = InterpreterSettings {
        font_resolver: Arc::new(move |_: &FontQuery| {
            asked.store(true, Ordering::Relaxed);
            None
        }),
        warning_sink: Arc::new(move |_| failed.store(true, Ordering::Relaxed)),
        ..InterpreterSettings::default()
    };
    let cache = InterpreterCache::new();
    let nowhere = Rect::new(0.0, 0.0, 1.0, 1.0);
    let xref = file.library()?.xref();
    let mut context = Context::new(Affine::IDENTITY, nowhere, &cache, xref, settings);
    let name: String = named
        .name
        .iter()
        .map(|byte| format!("#{byte:02x}"))
        .collect();
    let code = if is_composite { "0000" } else { "41" };
    let text = format!("BT /{name} 1 Tf <{code}> Tj ET");
    let ops = TypedIter::new(text.as_bytes());
    interpret(ops, named.theirs, &mut context, &mut DummyDevice);
    match has_asked.load(Ordering::Relaxed) {
        true => Err(unreadable()),
        false => Ok(()),
    }
}
