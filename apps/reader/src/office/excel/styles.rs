//! The looks a cell may have. Of them a reading needs four things: the number format, whether the
//! letters are white or tiny, and whether their font draws other signs than the file has letters.

use super::value::Shape;
use crate::colour::Colour;
use crate::office::names::Program;
use crate::office::theme::{Script, Theme};
use crate::office::xml::{Element, Space, Xml};
use crate::raised::Height;
use crate::seen::{Looks, TINY};
use crate::symbols;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeMap;

/// The most looks a file may list of one kind. Excel itself keeps to 65,490 cell styles.
const MAX_STYLES: usize = 100_000;

/// What a cell's style says of it.
#[derive(Clone, Debug)]
pub struct Style {
    pub shape: Shape,
    pub looks: Looks,
    /// The looks of words, for which the format may have a colour.
    pub of_words: Looks,
    pub font: symbols::Font,
    /// Its letters are made so small that they fit its cell.
    pub shrinks: bool,
    /// Its line goes from right to left, whatever it holds.
    pub goes_leftward: bool,
    /// Its text stands on as many lines as it has, or as it needs, and not on one.
    pub wraps: bool,
}

/// What a rule of a sheet changes in the looks of a cell it holds for.
#[derive(Clone, Debug, Default)]
pub struct Change {
    pub white: bool,
    pub shape: Option<Shape>,
}

pub struct Styles {
    cells: Vec<Style>,
    /// Of a file that lists no styles.
    plain: Style,
    changes: Vec<Change>,
    pub palette: Palette,
}

impl Styles {
    /// Reads the styles of a file, or of one that has none.
    pub fn read(text: Option<&str>, theme: Theme) -> Read<Styles> {
        let mut styles = Styles {
            cells: Vec::new(),
            plain: Style {
                shape: Shape::default(),
                looks: Looks::default(),
                of_words: Looks::default(),
                font: symbols::Font::Plain,
                shrinks: false,
                goes_leftward: false,
                wraps: false,
            },
            changes: Vec::new(),
            palette: Palette {
                theme,
                own: Vec::new(),
            },
        };
        if let Some(text) = text {
            // The file's table of colours stands after the looks that name them.
            if text.contains("indexedColors") {
                styles.palette.own = read_colours(text)?;
            }
            styles.read_lists(text)?;
        }
        Ok(styles)
    }

    fn read_lists(&mut self, text: &str) -> Read<()> {
        let mut formats = BTreeMap::new();
        let mut fonts = Vec::new();
        let mut cells: Vec<(u32, usize, Placed)> = Vec::new();
        let palette = &self.palette;
        let mut xml = Xml::new(text, Some(Program::Excel));
        xml.root(Space::Sheet, "styleSheet")?;
        while let Some(list) = xml.child()? {
            if list.is(Space::Sheet, "numFmts") {
                formats = read_formats(&mut xml)?;
            } else if list.is(Space::Sheet, "fonts") {
                fonts = listed(&mut xml, "font", |xml, _| Font::read(xml, palette))?;
            } else if list.is(Space::Sheet, "cellXfs") {
                cells = listed(&mut xml, "xf", |xml, cell| {
                    let format = xml.number(cell, "numFmtId")?.unwrap_or(0);
                    let font = xml.number(cell, "fontId")?.unwrap_or(0);
                    Ok((format, font, Placed::read(xml)?))
                })?;
            } else if list.is(Space::Sheet, "dxfs") {
                self.changes = listed(&mut xml, "dxf", |xml, _| Change::read(xml, palette))?;
            } else {
                xml.skip()?;
            }
        }
        xml.end()?;
        let whole = cells.into_iter().map(|(format, font, placed)| {
            let shape = formats.get(&format).cloned();
            let shape = shape.unwrap_or_else(|| Shape::by_number(format));
            let font: Font = fonts.get(font).copied().unwrap_or_default();
            let looks = font.looks(Looks::default());
            Style {
                of_words: palette.with_format(looks, shape.colour_of_words()),
                shape,
                looks,
                font: font.signs.unwrap_or(symbols::Font::Plain),
                shrinks: placed.shrinks,
                goes_leftward: placed.goes_leftward,
                wraps: placed.wraps,
            }
        });
        self.cells = whole.collect();
        Ok(())
    }

    /// The style of this number. A file with no styles has one.
    pub fn of(&self, style: usize) -> Read<&Style> {
        match self.cells.get(style) {
            Some(cell) => Ok(cell),
            None if style == 0 => Ok(&self.plain),
            None => Err(refused(Why::Damaged)),
        }
    }

    /// What the rules that name this number change.
    pub fn change(&self, number: usize) -> Option<&Change> {
        self.changes.get(number)
    }

    /// Whether letters may take a symbol font from their cell.
    pub fn have_symbols(&self) -> bool {
        let mut fonts = self.cells.iter().map(|cell| cell.font);
        fonts.any(|font| font != symbols::Font::Plain)
    }
}

impl Change {
    /// Reads the element the reader stands in to its end.
    pub fn read(xml: &mut Xml, palette: &Palette) -> Read<Change> {
        let mut change = Change::default();
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "font") {
                change.white |= Font::read(xml, palette)?.white == Some(true);
                continue;
            }
            if part.is(Space::Sheet, "numFmt") {
                let shape = match xml.value(&part, "formatCode")? {
                    Some(code) => Shape::by_code(&code),
                    None => Shape::by_number(xml.number(&part, "numFmtId")?.unwrap_or(0)),
                };
                change.white |= shape
                    .colours()
                    .any(|colour| palette.numbered(colour).is_white());
                change.shape = Some(shape);
            }
            xml.skip()?;
        }
        Ok(change)
    }
}

/// How the letters of a cell are placed in it.
#[derive(Clone, Copy, Default)]
struct Placed {
    /// They are made to fit it. Letters that fill more than one line of it, that are repeated in it
    /// or that stand on their side are not.
    shrinks: bool,
    goes_leftward: bool,
    wraps: bool,
}

impl Placed {
    fn read(xml: &mut Xml) -> Read<Placed> {
        let mut placed = Placed::default();
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "alignment") {
                let side = xml.value(&part, "horizontal")?;
                let height = xml.value(&part, "vertical")?;
                let is_spread = |way: Option<&str>| matches!(way, Some("justify" | "distributed"));
                let turned: u32 = xml.number(&part, "textRotation")?.unwrap_or(0);
                placed.goes_leftward = xml.number(&part, "readingOrder")? == Some(2);
                let is_told_to_wrap = xml.flag(&part, "wrapText")?;
                placed.wraps =
                    is_told_to_wrap || is_spread(side.as_deref()) || is_spread(height.as_deref());
                placed.shrinks = xml.flag(&part, "shrinkToFit")?
                    && !is_told_to_wrap
                    && side.as_deref() != Some("fill")
                    && !is_spread(side.as_deref())
                    && !matches!(turned, 90 | 180 | 255);
            }
            xml.skip()?;
        }
        Ok(placed)
    }
}

fn read_formats(xml: &mut Xml) -> Read<BTreeMap<u32, Shape>> {
    let formats = listed(xml, "numFmt", |xml, format| {
        let number = xml.number(format, "numFmtId")?;
        let code = xml.value(format, "formatCode")?;
        let shape = Shape::by_code(&code.unwrap_or_default());
        xml.skip()?;
        Ok((number.ok_or(refused(Why::Damaged))?, shape))
    })?;
    Ok(formats.into_iter().collect())
}

/// The elements of a list, each read by `read` to its end.
fn listed<'a, T>(
    xml: &mut Xml<'a>,
    name: &str,
    read: impl Fn(&mut Xml<'a>, &Element) -> Read<T>,
) -> Read<Vec<T>> {
    let mut list = Vec::new();
    while let Some(entry) = xml.child()? {
        if !entry.is(Space::Sheet, name) {
            xml.skip()?;
        } else if list.len() < MAX_STYLES {
            list.push(read(xml, &entry)?);
        } else {
            return Err(refused(Why::TooLarge));
        }
    }
    Ok(list)
}

/// What some letters say of their looks; what they do not say is their cell's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Font {
    pub white: Option<bool>,
    pub tiny: Option<bool>,
    pub signs: Option<symbols::Font>,
    pub height: Height,
}

impl Font {
    /// Reads the element the reader stands in: a font, or the looks of a run of letters.
    pub fn read(xml: &mut Xml, palette: &Palette) -> Read<Font> {
        let mut font = Font::default();
        let (mut of_the_theme, mut draws_symbols) = (None, false);
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Sheet, "color") => {
                    font.white = Some(palette.colour(xml, &part)?.is_white());
                }
                (Space::Sheet, "vertAlign") => {
                    font.height = match xml.value(&part, "val")?.as_deref() {
                        Some("superscript") => Height::Raised,
                        Some("subscript") => Height::Lowered,
                        _ => Height::Level,
                    };
                }
                (Space::Sheet, "sz") => {
                    let points: Option<f64> = xml.number(&part, "val")?;
                    font.tiny = points.map(|points| points < TINY);
                }
                (Space::Sheet, "name" | "rFont") => {
                    let name = xml.value(&part, "val")?;
                    font.signs = name.map(|name| symbols::Font::named(&name));
                }
                (Space::Sheet, "scheme") => {
                    of_the_theme = match xml.value(&part, "val")?.as_deref() {
                        Some("major") => Some(palette.theme.font(true, Script::Latin)),
                        Some("minor") => Some(palette.theme.font(false, Script::Latin)),
                        _ => None,
                    };
                }
                // The letters of a font that says so are signs, whatever its name.
                (Space::Sheet, "charset") => draws_symbols = xml.number(&part, "val")? == Some(2),
                _ => {}
            }
            xml.skip()?;
        }
        // Excel takes the theme's font before the one the file names beside it.
        font.signs = of_the_theme.or(font.signs);
        if draws_symbols && font.signs == Some(symbols::Font::Plain) {
            font.signs = Some(symbols::Font::Unknown);
        }
        Ok(font)
    }

    pub fn looks(self, of_the_cell: Looks) -> Looks {
        Looks {
            white: self.white.unwrap_or(of_the_cell.white),
            tiny: self.tiny.unwrap_or(of_the_cell.tiny),
            ..of_the_cell
        }
    }
}

// ------------------------------------------------------------------------- colours

/// The colours a file names: its theme's, and those of its own table when it has one.
pub struct Palette {
    theme: Theme,
    own: Vec<Colour>,
}

/// The old table of colours, from its eighth on: the first eight are these again.
const OLD: [u32; 56] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, //
    0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, //
    0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, //
    0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF, //
    0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99, //
    0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699, 0x969696, //
    0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
];
/// The number of the paper's colour, after which the table has no more.
const PAPER: u32 = 65;

impl Palette {
    /// The colour an element names. One that names none is that of letters.
    fn colour(&self, xml: &Xml, element: &Element) -> Read<Colour> {
        let own = if let Some(parts) = xml.value(element, "rgb")? {
            Colour::of_parts(&parts).ok_or(refused(Why::Damaged))?
        } else if let Some(number) = xml.number(element, "theme")? {
            self.theme.numbered(number).unwrap_or(Colour::BLACK)
        } else {
            let number = xml.number(element, "indexed")?;
            number.map_or(Colour::BLACK, |number| self.numbered(number))
        };
        let tint: f64 = xml.number(element, "tint")?.unwrap_or(0.0);
        Ok(if tint < 0.0 {
            own.shaded(1.0 + tint)
        } else {
            own.tinted(1.0 - tint)
        })
    }

    /// Looks with the colour a number format gives, when it gives one.
    pub fn with_format(&self, looks: Looks, colour: Option<u32>) -> Looks {
        Looks {
            white: colour.map_or(looks.white, |colour| self.numbered(colour).is_white()),
            ..looks
        }
    }

    /// The colour of this number in the table.
    pub fn numbered(&self, number: u32) -> Colour {
        let at = number as usize;
        let old = OLD.get(at.checked_sub(8).unwrap_or(at)).copied();
        match self.own.get(at) {
            Some(own) => *own,
            None if number == PAPER => Colour::WHITE,
            None => old.map_or(Colour::BLACK, Colour::of_number),
        }
    }
}

fn read_colours(text: &str) -> Read<Vec<Colour>> {
    let mut colours = Vec::new();
    let mut xml = Xml::new(text, Some(Program::Excel));
    xml.root(Space::Sheet, "styleSheet")?;
    while let Some(list) = xml.child()? {
        if !list.is(Space::Sheet, "colors") {
            xml.skip()?;
            continue;
        }
        while let Some(table) = xml.child()? {
            if table.is(Space::Sheet, "indexedColors") {
                colours = listed(&mut xml, "rgbColor", |xml, colour| {
                    let parts = xml.value(colour, "rgb")?.unwrap_or_default();
                    let own = Colour::of_parts(&parts).ok_or(refused(Why::Damaged));
                    xml.skip()?;
                    own
                })?;
            } else {
                xml.skip()?;
            }
        }
    }
    Ok(colours)
}
