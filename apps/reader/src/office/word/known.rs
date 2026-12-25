//! What a Word file names by its use and not by what it is: the colours and the fonts of its theme,
//! and the fonts it says draw symbols (ADR-037, 6 and 7).

use super::page::Margins;
use super::styles::length;
use crate::colour::Colour;
use crate::office::names::Program;
use crate::office::theme::{Script, Theme};
use crate::office::xml::{Element, Space, Xml};
use crate::symbols::Font;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeSet;

/// The most fonts a file may list.
const MAX_FONTS: usize = 100_000;

/// What the names in a file stand for.
pub struct Known {
    pub theme: Theme,
    /// The fonts that draw symbols, or do where Word has them drawn by another. Which signs, only
    /// the font knows.
    symbols: BTreeSet<String>,
    /// Word works out all fields again as it opens the file.
    pub updates_fields: bool,
    pub margins: Margins,
    /// How far a tab goes where the file has none end, in twips.
    pub tab: f64,
}

impl Default for Known {
    fn default() -> Known {
        Known {
            theme: Theme::default(),
            symbols: BTreeSet::new(),
            updates_fields: false,
            margins: Margins::default(),
            tab: 720.0,
        }
    }
}

impl Known {
    /// Reads which of the theme's colours the file has for its paper and its letters, what it says
    /// of its margins and its tabs, and whether it has its fields worked out again.
    pub fn read_settings(&mut self, text: &str) -> Read<()> {
        let mut xml = Xml::new(text, Some(Program::Word));
        xml.root(Space::Word, "settings")?;
        while let Some(setting) = xml.child()? {
            match setting.named() {
                (Space::Word, "updateFields") => self.updates_fields = xml.is_on(&setting)?,
                (Space::Word, "mirrorMargins") => {
                    self.margins.are_mirrored = xml.is_on(&setting)?;
                }
                (Space::Word, "defaultTabStop") => {
                    self.tab = length(&xml, &setting, "val")?.unwrap_or(self.tab).max(0.0);
                }
                (Space::Word, "gutterAtTop") => self.margins.gutter_at_top = xml.is_on(&setting)?,
                _ => {}
            }
            if setting.is(Space::Word, "clrSchemeMapping") {
                for (attribute, name) in
                    [("bg1", "bg1"), ("t1", "tx1"), ("bg2", "bg2"), ("t2", "tx2")]
                {
                    if let Some(is) = xml.own(&setting, attribute)? {
                        self.theme.call(name, own_name(&is));
                    }
                }
            }
            xml.skip()?;
        }
        xml.end()
    }

    pub fn read_fonts(&mut self, text: &str) -> Read<()> {
        let mut xml = Xml::new(text, Some(Program::Word));
        xml.root(Space::Word, "fonts")?;
        while let Some(font) = xml.child()? {
            let name = xml.own(&font, "name")?.unwrap_or_default().into_owned();
            if self.draws_symbols(&mut xml)? {
                self.symbols.insert(name.trim().to_lowercase());
            }
            if self.symbols.len() > MAX_FONTS {
                return Err(refused(Why::TooLarge));
            }
        }
        xml.end()
    }

    /// Whether the font the reader stands in is said to draw symbols, or to be drawn by one that
    /// does.
    fn draws_symbols(&self, xml: &mut Xml) -> Read<bool> {
        let mut does = false;
        while let Some(part) = xml.child()? {
            let value = xml.own(&part, "val")?;
            let value = value.as_deref().unwrap_or_default();
            does |= match part.named() {
                (Space::Word, "altName") => value
                    .split([',', ';'])
                    .any(|name| Font::named(name) != Font::Plain),
                (Space::Word, "charset") => u8::from_str_radix(value.trim(), 16) == Ok(2),
                _ => false,
            };
            xml.skip()?;
        }
        Ok(does)
    }

    pub fn font(&self, name: &str) -> Font {
        match Font::named(name) {
            Font::Plain if self.symbols.contains(&name.trim().to_lowercase()) => Font::Unknown,
            font => font,
        }
    }

    /// The font the theme has for a use, as `minorHAnsi`.
    pub fn font_of(&self, name: &str) -> Font {
        let script = if name.ends_with("Bidi") {
            Script::Complex
        } else if name.ends_with("EastAsia") {
            Script::EastAsian
        } else {
            Script::Latin
        };
        self.theme.font(name.starts_with("major"), script)
    }

    /// Whether letters of this colour are not seen on white. The theme's colour decides over the
    /// parts beside it.
    pub fn is_white(&self, xml: &Xml, colour: &Element) -> Read<bool> {
        let named = xml.own(colour, "themeColor")?;
        if let Some(own) = named.and_then(|name| self.theme.colour(own_name(&name))) {
            let part = |name: &str| -> Read<Option<f64>> {
                let part = xml.own(colour, name)?;
                let part = part.map(|part| u8::from_str_radix(part.trim(), 16));
                let part = part.transpose().map_err(|_| refused(Why::Damaged))?;
                Ok(part.map(|part| f64::from(part) / 255.0))
            };
            let own = part("themeTint")?.map_or(own, |part| own.tinted(part));
            let own = part("themeShade")?.map_or(own, |part| own.shaded(part));
            return Ok(own.is_white());
        }
        match xml.own(colour, "val")?.as_deref() {
            // The colour that can be read on what is behind it.
            None | Some("auto") => Ok(false),
            Some(parts) => {
                let own = Colour::of_parts(parts).ok_or(refused(Why::Damaged))?;
                Ok(own.is_white())
            }
        }
    }
}

/// A theme's name for the colour Word's own files call so.
fn own_name(name: &str) -> &str {
    match name {
        "background1" => "bg1",
        "text1" => "tx1",
        "background2" => "bg2",
        "text2" => "tx2",
        "light1" => "lt1",
        "dark1" => "dk1",
        "light2" => "lt2",
        "dark2" => "dk2",
        "hyperlink" => "hlink",
        "followedHyperlink" => "folHlink",
        name => name,
    }
}
