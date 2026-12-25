//! The texts a workbook's cells share. Each is kept once, as a person sees it: a file may name one
//! text in every cell.

use super::rich::{Rich, Run, drawn, in_font};
use super::styles::{Palette, Style};
use crate::office::names::Program;
use crate::office::xml::{Space, Xml};
use crate::order::Order;
use crate::seen::{Looks, Seen, seen, shows_nothing};
use crate::symbols::Font;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The most texts a file may share, and the most they may hold. A reading holds at most 8 MiB, so
/// a file above these is one Delego does not take, or keeps them for sheets that are not read.
const MAX_STRINGS: usize = 4_000_000;
const MAX_KEPT: usize = 64 << 20;

/// A cell's text, on one line, as it is read.
#[derive(Clone, Debug)]
pub struct Text<'a> {
    pub text: Cow<'a, str>,
    pub looks: Looks,
    /// It also held letters that show nothing.
    pub hides_letters: bool,
    /// The format of its cell writes words beside it.
    pub is_added_to: bool,
    /// A person sees its words in another order.
    pub is_turned: bool,
}

impl Text<'_> {
    /// A number, a date or an error: whatever font draws it, its value is what is read.
    pub fn of_a_value(value: &str, looks: Looks) -> Self {
        Text {
            text: value.to_string().into(),
            looks,
            hides_letters: false,
            is_added_to: false,
            is_turned: false,
        }
    }

    /// A text that stands in its cell.
    pub fn of(rich: &Rich, style: &Style) -> Read<Self> {
        let signs = in_font(&rich.runs, style.font);
        let seen = one_line(&signs)?;
        Ok(Text {
            is_turned: Turned::of(&signs).is_so(style),
            text: seen.text.into(),
            looks: rich.looks(style.of_words),
            hides_letters: seen.hides_letters,
            is_added_to: false,
        })
    }
}

/// The texts one after the other, and where each ends.
#[derive(Default)]
pub struct Strings {
    text: String,
    kept: Vec<Kept>,
    /// The runs of the texts a symbol font would not draw as they are kept.
    runs: BTreeMap<usize, Vec<Run>>,
    in_runs: usize,
}

struct Kept {
    end: u32,
    own: Looks,
    takes_colour: bool,
    takes_size: bool,
    takes_font: bool,
    hides_letters: bool,
    turned: Turned,
}

/// Whether a person sees the words of a text in another order: in any cell, or in one that goes
/// from right to left.
#[derive(Clone, Copy)]
struct Turned {
    anywhere: bool,
    from_right: bool,
    /// It has lines that change places where they stand side by side, from right to left: in a
    /// cell that goes there, or in any, as their own letters go.
    has_lines: bool,
    goes_leftward: bool,
}

/// Whether a person sees the words of a text in another order than it has them, whatever way its
/// cell goes.
pub fn is_turned(text: &str) -> bool {
    Turned::of(text).anywhere
}

impl Turned {
    /// Excel lays the lines of a cell each by itself, in the way its first letters go. Any sign
    /// that is no letter and no mark parts a line of them as the end of a paragraph does.
    fn of(text: &str) -> Turned {
        let parted = |letter: char| match letter {
            '\n' => '\n',
            letter if letter.is_control() => '\u{2029}',
            letter => letter,
        };
        let text = &text.chars().map(parted).collect::<String>();
        let mut turned = Turned {
            anywhere: false,
            from_right: false,
            has_lines: false,
            goes_leftward: false,
        };
        let mut first = None;
        let mut with_words = 0;
        for (_, order) in Order::of_lines(text) {
            first = first.or(order.begins_leftward);
            turned.goes_leftward |= first == Some(true) || order.embeds;
            turned.from_right |= order.is_turned_from_right();
            turned.anywhere |= order.is_turned()
                || order.is_from_left() && order.takes_along
                || turned.goes_leftward && order.is_turned_from_right();
            with_words += usize::from(order.words > 0);
        }
        turned.has_lines = with_words > 1 && Order::of(text).is_from_left();
        turned
    }

    fn is_so(self, style: &Style) -> bool {
        let is_side_by_side = self.has_lines && !style.wraps;
        self.anywhere
            || self.from_right && style.goes_leftward
            || is_side_by_side && (style.goes_leftward || self.goes_leftward)
    }
}

impl Strings {
    /// Reads them. Whether a cell may give them a symbol font says what is kept of each.
    pub fn read(text: &str, palette: &Palette, with_symbols: bool) -> Read<Strings> {
        let mut strings = Strings::default();
        let mut xml = Xml::new(text, Some(Program::Excel));
        xml.root(Space::Sheet, "sst")?;
        while let Some(entry) = xml.child()? {
            if entry.is(Space::Sheet, "si") {
                strings.keep(Rich::read(&mut xml, palette)?, with_symbols)?;
            } else {
                xml.skip()?;
            }
        }
        xml.end()?;
        Ok(strings)
    }

    fn keep(&mut self, rich: Rich, with_symbols: bool) -> Read<()> {
        let too_large = refused(Why::TooLarge);
        let signs = in_font(&rich.runs, Font::Plain);
        let seen = one_line(&signs)?;
        let end = self.text.len() + seen.text.len();
        if end > MAX_KEPT || self.kept.len() >= MAX_STRINGS {
            return Err(too_large);
        }
        self.text.push_str(&seen.text);
        self.kept.push(Kept {
            end: u32::try_from(end).map_err(|_| too_large)?,
            own: rich.own,
            takes_colour: rich.takes_colour,
            takes_size: rich.takes_size,
            takes_font: rich.takes_font(),
            hides_letters: seen.hides_letters,
            turned: Turned::of(&signs),
        });
        if with_symbols && rich.is_more_than_its_text() {
            self.in_runs += rich.size();
            if self.in_runs > MAX_KEPT {
                return Err(too_large);
            }
            self.runs.insert(self.kept.len() - 1, rich.runs);
        }
        Ok(())
    }

    /// The text a cell names, with the looks its cell gives it.
    pub fn of(&self, at: usize, style: &Style) -> Read<Text<'_>> {
        let kept = self.kept.get(at).ok_or(refused(Why::Damaged))?;
        let of_the_cell = style.of_words;
        let start = match at.checked_sub(1) {
            Some(before) => self.kept[before].end,
            None => 0,
        };
        let looks = Looks {
            white: kept.takes_colour && of_the_cell.white,
            tiny: kept.takes_size && of_the_cell.tiny,
            ..Looks::default()
        };
        let text = &self.text[start as usize..kept.end as usize];
        let text = if !kept.takes_font || style.font == Font::Plain {
            Cow::Borrowed(text)
        } else {
            let signs = match self.runs.get(&at) {
                Some(runs) => in_font(runs, style.font),
                None => drawn(text, style.font),
            };
            Cow::Owned(one_line(&signs)?.text)
        };
        Ok(Text {
            text,
            looks: kept.own.with(looks),
            hides_letters: kept.hides_letters,
            is_added_to: false,
            is_turned: kept.turned.is_so(style),
        })
    }
}

/// A cell's text as a person sees it, on one line: a row is one line, with a tab between its
/// cells. A text of blanks only is none.
pub fn one_line(text: &str) -> Read<Seen> {
    let mut seen = seen(text)?;
    if shows_nothing(&seen.text) {
        seen.text.clear();
    } else if seen.text.contains(['\n', '\t']) {
        seen.text = seen.text.replace(['\n', '\t'], " ");
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::super::styles::Styles;
    use super::*;
    use crate::office::theme::Theme;

    const SST: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;

    #[test]
    fn a_shared_text_is_kept_on_one_line_with_its_looks() {
        let file = format!(
            "<sst {SST}><si><t>two&#10;lines</t></si><si/><si><t xml:space=\"preserve\">  </t></si>\
             <si><r><t>dark </t></r><r><rPr><color rgb=\"FFFFFFFF\"/></rPr><t>white</t></r>\
             <rPh><t>said</t></rPh></si></sst>"
        );
        let styles = Styles::read(None, Theme::default()).expect("none");
        let strings = Strings::read(&file, &styles.palette, true).expect("read");
        let cell = styles.of(0).expect("plain");
        let texts: Vec<Text> = (0..4).map(|n| strings.of(n, cell).unwrap()).collect();
        let texts: Vec<&str> = texts.iter().map(|text| text.text.as_ref()).collect();
        assert_eq!(texts, ["two lines", "", "", "dark white"]);
        assert!(strings.of(4, cell).is_err());
        assert!(!strings.of(0, cell).unwrap().looks.white);
        assert!(strings.of(3, cell).unwrap().looks.white, "one run is");
        let looks = Looks {
            white: true,
            tiny: true,
            ..Looks::default()
        };
        let cell = Style {
            of_words: looks,
            ..cell.clone()
        };
        assert_eq!(strings.of(0, &cell).unwrap().looks, looks, "as its cell");
    }
}
