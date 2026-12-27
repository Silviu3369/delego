//! The text of a cell, which may be written in runs of letters with looks of their own.

use super::styles::{Font, Palette};
use crate::office::xml::{Space, Xml};
use crate::raised::{Height, write_numbers};
use crate::seen::Looks;
use crate::symbols;
use crate::{Read, refused};
use delego_domain::reading::{MAX_TEXT, Why};

/// A letter no text says, as a symbol font may have: one of those kept for private use, which no
/// reading holds. It refuses the file where it is seen.
const UNREADABLE: char = '\u{F8FF}';

/// Letters one after the other, as they are seen when the font is their own. Of those that take it
/// from the cell, the file's.
#[derive(Clone, Debug)]
pub struct Run {
    text: String,
    is_of_the_cell: bool,
}

/// The text of one cell.
#[derive(Debug, Default)]
pub struct Rich {
    pub runs: Vec<Run>,
    long: usize,
    /// The looks of the runs that say theirs.
    pub own: Looks,
    /// Whether some letters take their colour, or their size, from the cell.
    pub takes_colour: bool,
    pub takes_size: bool,
}

impl Rich {
    /// A text with no looks of its own.
    pub fn plain(words: &str) -> Read<Rich> {
        let mut runs = Runs::default();
        runs.add(words, Font::default())?;
        Ok(runs.rich())
    }

    /// Reads the element the reader stands in: a shared text, or one that stands in its cell. How
    /// a word is said, which Japanese files keep beside it, is not part of the text.
    pub fn read(xml: &mut Xml, palette: &Palette) -> Read<Rich> {
        let mut runs = Runs::default();
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "t") {
                runs.add(&xml.words()?, Font::default())?;
            } else if part.is(Space::Sheet, "r") {
                runs.read(xml, palette)?;
            } else {
                xml.skip()?;
            }
        }
        Ok(runs.rich())
    }

    fn add(&mut self, words: String, font: Font) {
        self.long += words.len();
        if !words.trim().is_empty() {
            self.own = self.own.with(font.looks(Looks::default()));
            self.takes_colour |= font.white.is_none();
            self.takes_size |= font.tiny.is_none();
        }
        let is_of_the_cell = font.signs.is_none();
        let text = match font.signs {
            Some(signs) => drawn(&words, signs),
            None => words,
        };
        match self.runs.last_mut() {
            Some(last) if last.is_of_the_cell == is_of_the_cell => last.text.push_str(&text),
            _ => self.runs.push(Run {
                text,
                is_of_the_cell,
            }),
        }
    }

    pub fn looks(&self, of_the_cell: Looks) -> Looks {
        self.own.with(Looks {
            white: self.takes_colour && of_the_cell.white,
            tiny: self.takes_size && of_the_cell.tiny,
            ..Looks::default()
        })
    }

    /// Whether some letters take their font from the cell.
    pub fn takes_font(&self) -> bool {
        self.runs.iter().any(|run| run.is_of_the_cell)
    }

    /// How much room its runs take.
    pub fn size(&self) -> usize {
        self.long * 3 + self.runs.len() * size_of::<Run>()
    }

    /// Whether the text alone, as it is seen in an ordinary font, does not say what a symbol font
    /// draws for it: some of its letters have a font of their own, or are ones only such a font
    /// shows.
    pub fn is_more_than_its_text(&self) -> bool {
        let shows_only_there = |letter| matches!(letter, '\u{7F}'..='\u{9F}' | '\u{AD}');
        self.takes_font()
            && (self.runs.len() > 1
                || self
                    .runs
                    .iter()
                    .any(|run| run.text.chars().any(shows_only_there)))
    }
}

/// The runs of a text as the file has them, each with its looks.
#[derive(Default)]
struct Runs {
    runs: Vec<(String, Font)>,
    long: usize,
}

impl Runs {
    fn read(&mut self, xml: &mut Xml, palette: &Palette) -> Read<()> {
        let mut font = Font::default();
        while let Some(part) = xml.child()? {
            if part.is(Space::Sheet, "rPr") {
                font = Font::read(xml, palette)?;
            } else if part.is(Space::Sheet, "t") {
                self.add(&xml.words()?, font)?;
            } else {
                xml.skip()?;
            }
        }
        Ok(())
    }

    fn add(&mut self, words: &str, font: Font) -> Read<()> {
        self.long += words.len();
        if self.long > MAX_TEXT {
            return Err(refused(Why::TooLarge));
        }
        self.runs.push((unescaped(words), font));
        Ok(())
    }

    fn rich(mut self) -> Rich {
        self.write_numbers();
        let mut rich = Rich::default();
        for (words, font) in self.runs {
            rich.add(words, font);
        }
        rich
    }

    /// Writes the numbers above and below the line as such. A number may stand in several runs.
    fn write_numbers(&mut self) {
        if self
            .runs
            .iter()
            .all(|(_, font)| font.height == Height::Level)
        {
            return;
        }
        let runs = self.runs.iter();
        let letters = runs.flat_map(|(words, font)| words.chars().map(|c| (c, font.height)));
        let mut letters: Vec<(char, Height)> = letters.collect();
        write_numbers(&mut letters);
        let mut letters = letters.into_iter().map(|(letter, _)| letter);
        for (words, _) in &mut self.runs {
            *words = letters.by_ref().take(words.chars().count()).collect();
        }
    }
}

/// The letters of a text in a cell with this font.
pub fn in_font(runs: &[Run], font: symbols::Font) -> String {
    let mut text = String::new();
    for run in runs {
        match run.is_of_the_cell {
            true => text.push_str(&drawn(&run.text, font)),
            false => text.push_str(&run.text),
        }
    }
    text
}

/// The signs a font draws for these letters.
pub fn drawn(letters: &str, font: symbols::Font) -> String {
    let signs = letters.chars().map(|letter| font.shows(letter));
    signs.map(|sign| sign.unwrap_or(UNREADABLE)).collect()
}

/// Some letters stand in a file as `_x000D_`: those XML cannot hold, and an underscore that would
/// look like one of these.
pub fn unescaped(text: &str) -> String {
    let mut units = Vec::new();
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(letter) = rest.chars().next() {
        if let Some(unit) = escape_at(rest) {
            units.push(unit);
            rest = &rest[7..];
        } else {
            take_units(&mut units, &mut plain);
            plain.push(letter);
            rest = &rest[letter.len_utf8()..];
        }
    }
    take_units(&mut units, &mut plain);
    plain
}

fn escape_at(text: &str) -> Option<u16> {
    let digits = text.strip_prefix("_x")?.get(..5)?.strip_suffix('_')?;
    let all = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    all.then(|| u16::from_str_radix(digits, 16).ok()).flatten()
}

/// Half a letter, which a pair of escapes may give, is none.
fn take_units(units: &mut Vec<u16>, plain: &mut String) {
    plain.extend(char::decode_utf16(units.drain(..)).filter_map(Result::ok));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Excel 16 reads them (`docs/sources.md`).
    #[test]
    fn an_escaped_letter_is_that_letter() {
        for (file, read) in [
            ("a_x000D_b_x0041_c_x005F_x0041_d", "a\rbAc_x0041_d"),
            ("_xD83D__xDE00_!", "\u{1F600}!"),
            ("_xD83D_!", "!"),
            ("_x00_ _x000Z_ _x0041 _x", "_x00_ _x000Z_ _x0041 _x"),
            ("_xțțț_", "_xțțț_"),
            ("", ""),
        ] {
            assert_eq!(unescaped(file), read);
        }
    }
}
