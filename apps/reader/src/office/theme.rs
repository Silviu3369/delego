//! A file's theme: the colours and the fonts its parts name by what they are for, and not by what
//! they are (ADR-037, 6).

use super::xml::{Element, Space, Xml};
use crate::colour::Colour;
use crate::symbols::Font;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeMap;

/// The colours of a theme in the order Excel counts them.
const IN_ORDER: [&str; 12] = [
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// Letters of one alphabet, for each of which a theme has a font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Script {
    Latin,
    EastAsian,
    /// Those written from right to left, and others with rules of their own.
    Complex,
}

/// What the theme says. A file with none has black letters on white paper, and plain fonts.
pub struct Theme {
    colours: BTreeMap<String, Colour>,
    /// By whether they are for titles.
    fonts: BTreeMap<(bool, Script), Font>,
}

impl Default for Theme {
    fn default() -> Theme {
        let mut theme = Theme {
            colours: BTreeMap::new(),
            fonts: BTreeMap::new(),
        };
        for name in IN_ORDER {
            let is_paper = name.starts_with("lt");
            let colour = if is_paper {
                Colour::WHITE
            } else {
                Colour::BLACK
            };
            theme.colours.insert(name.to_string(), colour);
        }
        theme
    }
}

impl Theme {
    pub fn read(text: &str) -> Read<Theme> {
        let mut theme = Theme::default();
        let mut xml = Xml::new(text, None);
        xml.root(Space::Drawing, "theme")?;
        while let Some(part) = xml.child()? {
            if !part.is(Space::Drawing, "themeElements") {
                xml.skip()?;
                continue;
            }
            while let Some(list) = xml.child()? {
                match list.named() {
                    (Space::Drawing, "clrScheme") => theme.read_colours(&mut xml)?,
                    (Space::Drawing, "fontScheme") => theme.read_fonts(&mut xml)?,
                    _ => xml.skip()?,
                }
            }
        }
        xml.end()?;
        Ok(theme)
    }

    fn read_colours(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(entry) = xml.child()? {
            let name = entry.name().to_string();
            while let Some(colour) = xml.child()? {
                if let Some(paint) = Paint::read(xml, &colour, self)? {
                    self.colours.insert(name.clone(), paint.colour);
                }
            }
        }
        Ok(())
    }

    fn read_fonts(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(list) = xml.child()? {
            let is_for_titles = match list.name() {
                "majorFont" => true,
                "minorFont" => false,
                _ => {
                    xml.skip()?;
                    continue;
                }
            };
            while let Some(font) = xml.child()? {
                let script = match font.name() {
                    "latin" => Some(Script::Latin),
                    "ea" => Some(Script::EastAsian),
                    "cs" => Some(Script::Complex),
                    _ => None,
                };
                if let (Some(script), Some(name)) = (script, xml.value(&font, "typeface")?) {
                    let font = Font::named(&name);
                    self.fonts.insert((is_for_titles, script), font);
                }
                xml.skip()?;
            }
        }
        Ok(())
    }

    /// The colour of this name. Without a word of the file the paper is light and the letters are
    /// dark.
    pub fn colour(&self, name: &str) -> Option<Colour> {
        let own = match name {
            "bg1" => "lt1",
            "tx1" => "dk1",
            "bg2" => "lt2",
            "tx2" => "dk2",
            name => name,
        };
        self.colours
            .get(name)
            .or_else(|| self.colours.get(own))
            .copied()
    }

    /// The colour of this number, as Excel counts them.
    pub fn numbered(&self, number: usize) -> Option<Colour> {
        IN_ORDER.get(number).and_then(|name| self.colour(name))
    }

    /// The colour called `name` is the one that is called `is`.
    pub fn call(&mut self, name: &str, is: &str) {
        if let Some(colour) = self.colour(is) {
            self.colours.insert(name.to_string(), colour);
        }
    }

    pub fn font(&self, is_for_titles: bool, script: Script) -> Font {
        let font = self.fonts.get(&(is_for_titles, script));
        font.copied().unwrap_or(Font::Plain)
    }
}

/// A colour of a drawing, or of letters that are filled as one, and how much of what is behind it
/// is seen through it, from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub colour: Colour,
    pub clear: f64,
}

impl Paint {
    /// Reads the element the reader stands in to its end. `None` when it is no colour.
    pub fn read(xml: &mut Xml, element: &Element, theme: &Theme) -> Read<Option<Paint>> {
        let is_of_letters = element.is(Space::WordLetters, element.name());
        let value = |name: &str| match is_of_letters {
            true => xml.own(element, name),
            false => xml.value(element, name),
        };
        let part = |name: &str| -> Read<f64> {
            let part = value(name)?.unwrap_or("0".into());
            share(&part).ok_or(refused(Why::Damaged))
        };
        let colour = match element.name() {
            "srgbClr" => {
                let parts = value("val")?.unwrap_or_default();
                Some(Colour::of_parts(&parts).ok_or(refused(Why::Damaged))?)
            }
            "schemeClr" => theme.colour(&value("val")?.unwrap_or_default()),
            "sysClr" => match value("lastClr")? {
                Some(parts) => Colour::of_parts(&parts),
                None if value("val")?.as_deref() == Some("window") => Some(Colour::WHITE),
                None => Some(Colour::BLACK),
            },
            "scrgbClr" => Some(Colour::new([part("r")?, part("g")?, part("b")?])),
            // Of a colour given by its hue only its light says whether it is white.
            "hslClr" => Some(Colour::new([part("lum")?; 3])),
            "prstClr" => {
                let name = value("val")?.unwrap_or_default();
                Some(if is_a_white(&name) {
                    Colour::WHITE
                } else {
                    Colour::BLACK
                })
            }
            _ => {
                xml.skip()?;
                return Ok(None);
            }
        };
        let mut paint = Paint {
            colour: colour.unwrap_or(Colour::BLACK),
            clear: 0.0,
        };
        while let Some(change) = xml.child()? {
            let much = match is_of_letters {
                true => xml.own(&change, "val")?,
                false => xml.value(&change, "val")?,
            };
            let much = much.and_then(|much| share(&much));
            let colour = paint.colour;
            match (change.name(), much) {
                // Word says of letters how clear they are, and a drawing how solid it is.
                ("alpha", Some(much)) if is_of_letters => paint.clear = much,
                ("alpha", Some(much)) => paint.clear = 1.0 - much,
                ("tint", Some(much)) => paint.colour = colour.tinted(much),
                ("shade", Some(much)) => paint.colour = colour.shaded(much),
                ("lumMod", Some(much)) => paint.colour = colour.with_light(|light| light * much),
                ("lumOff", Some(much)) => paint.colour = colour.with_light(|light| light + much),
                ("lum", Some(much)) => paint.colour = colour.with_light(|_| much),
                ("inv", _) => paint.colour = colour.inverted(),
                _ => {}
            }
            xml.skip()?;
        }
        Ok(Some(paint))
    }

    /// Whether nothing of it is seen, or next to nothing.
    pub fn is_clear(&self) -> bool {
        self.clear >= 0.9
    }

    /// Whether it is not seen on white, with what is seen of that through it.
    pub fn is_white(&self) -> bool {
        self.colour.with_white(self.clear).is_white()
    }
}

/// A part of a whole: with a sign for hundredths, or in parts of which there are 100,000.
fn share(text: &str) -> Option<f64> {
    let text = text.trim();
    let (number, whole) = match text.strip_suffix('%') {
        Some(number) => (number, 100.0),
        None => (text, 100_000.0),
    };
    let number: f64 = number.parse().ok()?;
    number.is_finite().then_some(number / whole)
}

/// The names Office has for colours that are not seen on white.
fn is_a_white(name: &str) -> bool {
    const WHITES: [&str; 11] = [
        "white",
        "aliceBlue",
        "azure",
        "floralWhite",
        "ghostWhite",
        "honeydew",
        "ivory",
        "lavenderBlush",
        "mintCream",
        "snow",
        "whiteSmoke",
    ];
    WHITES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="x"><a:dk1><a:sysClr val="windowText" lastClr="FEFEFE"/></a:dk1><a:lt1><a:srgbClr val="101010"/></a:lt1><a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme><a:fontScheme name="x"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Wingdings"/><a:cs typeface="Symbol"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;

    #[test]
    fn a_theme_says_what_its_names_are() {
        let mut theme = Theme::read(THEME).expect("read");
        assert!(theme.colour("tx1").expect("one").is_white());
        assert!(!theme.colour("bg1").expect("one").is_white());
        assert_eq!(theme.numbered(1), theme.colour("dk1"));
        assert_eq!(theme.colour("accent9"), None);
        theme.call("bg1", "dk1");
        assert!(theme.colour("bg1").expect("one").is_white());
        assert_eq!(theme.font(false, Script::Latin), Font::Wingdings);
        assert_eq!(theme.font(false, Script::Complex), Font::Symbol);
        assert_eq!(theme.font(true, Script::Latin), Font::Plain);
        assert_eq!(theme.font(true, Script::Complex), Font::Plain);
        // With none, the paper is white.
        let none = Theme::default();
        assert!(none.colour("bg1").expect("one").is_white());
        assert!(!none.colour("tx1").expect("one").is_white());
    }

    #[test]
    fn a_paint_is_what_its_changes_make_of_it() {
        for (colour, white, clear) in [
            (r#"<a:srgbClr val="FFFFFF"/>"#, true, false),
            (
                r#"<a:srgbClr val="FFFFFF"><a:shade val="50000"/></a:srgbClr>"#,
                false,
                false,
            ),
            (
                r#"<a:srgbClr val="FFFFFF"><a:lumMod val="99%"/></a:srgbClr>"#,
                true,
                false,
            ),
            (
                r#"<a:schemeClr val="tx1"><a:lumMod val="0"/><a:lumOff val="100000"/></a:schemeClr>"#,
                true,
                false,
            ),
            (
                r#"<a:schemeClr val="tx1"><a:inv/></a:schemeClr>"#,
                true,
                false,
            ),
            (
                r#"<a:schemeClr val="tx1"><a:alpha val="5000"/></a:schemeClr>"#,
                false,
                true,
            ),
            (
                r#"<a:schemeClr val="tx1"><a:alpha val="60000"/></a:schemeClr>"#,
                false,
                false,
            ),
            (r#"<a:prstClr val="ghostWhite"/>"#, true, false),
            (r#"<a:prstClr val="aliceBlue"/>"#, true, false),
            (r#"<a:prstClr val="lightGray"/>"#, false, false),
            (r#"<a:prstClr val="red"/>"#, false, false),
            (
                r#"<a:scrgbClr r="100%" g="100000" b="99000"/>"#,
                true,
                false,
            ),
            (r#"<a:hslClr hue="0" sat="0" lum="100000"/>"#, true, false),
            (r#"<a:sysClr val="window"/>"#, true, false),
        ] {
            let text = format!(
                r#"<a:x xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{colour}</a:x>"#
            );
            let mut xml = Xml::new(&text, None);
            xml.root(Space::Drawing, "x").expect("a root");
            let element = xml.child().expect("read").expect("a colour");
            let paint = Paint::read(&mut xml, &element, &Theme::default());
            let paint = paint.expect("read").expect("a colour");
            assert_eq!(
                (paint.colour.is_white(), paint.is_clear()),
                (white, clear),
                "{colour}"
            );
        }
    }
}
