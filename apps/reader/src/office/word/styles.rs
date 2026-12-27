//! How a Word file says what its letters and paragraphs look like, and the styles it says it with.
//! Of all that a reading needs what makes letters unseen, white, tiny or others than the ones the
//! file has, and what makes a paragraph a title, a step of a list, or one that stands off the page.

use super::known::Known;
use super::lists::Lists;
use super::page::twips;
use super::parts::Part;
use super::tables::{Empty, Table};
use crate::office::names::Program;
use crate::office::theme::Paint;
use crate::office::xml::{Element, Space, Xml};
use crate::raised::{Height, LARGE_RAISED};
use crate::seen::{Looks, TINY};
use crate::symbols::Font;
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeMap;
use std::rc::Rc;

/// The most styles a file may have. A Word file has some hundreds.
const MAX_STYLES: usize = 100_000;
/// The most tabs a paragraph has an end for, which is Word's own limit.
const MAX_STOPS: usize = 64;
/// The most looks of parts of tables they may have together. A table has twelve parts.
const MAX_PARTS: usize = 200_000;

/// What letters are filled with, when it is not one colour like any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fill {
    Nothing,
    White,
    Colour,
}

/// What a place in the file says of letters. `None` where it says nothing, and what is below it
/// decides.
#[derive(Clone, Copy, Debug, Default)]
pub struct Letters {
    hidden: Option<bool>,
    white: Option<bool>,
    fill: Option<Fill>,
    outline: Option<Fill>,
    points: Option<f64>,
    /// The size of letters of another script, and what says that these are such.
    others_points: Option<f64>,
    are_others: [Option<bool>; 2],
    /// A letter's width in parts of a hundred, and what stands between letters, in twips.
    width: Option<f64>,
    between: Option<f64>,
    /// How far they stand above their line, in points, and whether as a small number does.
    raised: Option<f64>,
    height: Option<Height>,
    /// The font of the first 128 letters, that of the others, and that of another script's.
    fonts: [Option<Font>; 3],
    /// They are squeezed, or spread, to a width of so many twips.
    fit: Option<Fit>,
    /// Of the mark at a paragraph's end: a change took it out.
    is_deleted: bool,
}

/// The width some letters are to fill together. Runs next to each other with one number share it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    number: Option<i64>,
    pub wide: f64,
}

impl Letters {
    /// What Word takes for the letters of a file that says nothing of them.
    fn of_word() -> Letters {
        Letters {
            points: Some(12.0),
            others_points: Some(12.0),
            ..Letters::default()
        }
    }

    /// Reads the element the reader stands in, an `rPr`, over what this already says. Gives the
    /// name of the style the letters have.
    pub fn read(&mut self, xml: &mut Xml, known: &Known) -> Read<Option<String>> {
        let mut style = None;
        while let Some(look) = xml.child()? {
            match look.named() {
                (Space::Word, "rStyle") => {
                    style = xml.own(&look, "val")?.map(|name| name.into_owned());
                }
                (Space::Word, "vanish") => self.hidden = Some(xml.is_on(&look)?),
                (Space::Word, "color") => self.white = Some(known.is_white(xml, &look)?),
                (Space::Word, "sz") => self.points = Some(half_points(xml, &look)?),
                (Space::Word, "szCs") => self.others_points = Some(half_points(xml, &look)?),
                (Space::Word, "cs") => self.are_others[0] = Some(xml.is_on(&look)?),
                (Space::Word, "rtl") => self.are_others[1] = Some(xml.is_on(&look)?),
                (Space::Word, "fitText") => {
                    self.fit = Some(Fit {
                        number: xml.own_number(&look, "id")?,
                        wide: length(xml, &look, "val")?.unwrap_or(0.0),
                    });
                }
                (Space::Word, "w") => {
                    let width = xml.own(&look, "val")?.unwrap_or("100".into());
                    self.width = Some(number(width.trim_end_matches('%'))?);
                }
                (Space::Word, "spacing") => self.between = length(xml, &look, "val")?,
                (Space::Word, "position") => self.raised = Some(half_points(xml, &look)?),
                (Space::Word, "vertAlign") => {
                    self.height = Some(match xml.own(&look, "val")?.as_deref() {
                        Some("superscript") => Height::Raised,
                        Some("subscript") => Height::Lowered,
                        _ => Height::Level,
                    });
                }
                (Space::Word, "rFonts") => self.read_fonts(xml, &look, known)?,
                (Space::Word, "del" | "moveFrom") => self.is_deleted = true,
                (Space::WordLetters, "textFill") => {
                    self.fill = Some(read_fill(xml, known)?);
                    continue;
                }
                (Space::WordLetters, "textOutline") => {
                    self.outline = Some(read_fill(xml, known)?);
                    continue;
                }
                _ => {}
            }
            xml.skip()?;
        }
        Ok(style)
    }

    fn read_fonts(&mut self, xml: &Xml, fonts: &Element, known: &Known) -> Read<()> {
        let names = [
            ("ascii", "asciiTheme"),
            ("hAnsi", "hAnsiTheme"),
            ("cs", "cstheme"),
        ];
        for (font, (own, of_the_theme)) in self.fonts.iter_mut().zip(names) {
            if let Some(name) = xml.own(fonts, of_the_theme)? {
                *font = Some(known.font_of(&name));
            } else if let Some(name) = xml.own(fonts, own)? {
                *font = Some(known.font(&name));
            }
        }
        Ok(())
    }

    /// What this says, and what `below` says where this says nothing. Not whether they are
    /// hidden: styles count that in a way of their own ([`Below`]).
    fn over(self, below: Letters) -> Letters {
        Letters {
            hidden: self.hidden,
            white: self.white.or(below.white),
            fill: self.fill.or(below.fill),
            outline: self.outline.or(below.outline),
            points: self.points.or(below.points),
            others_points: self.others_points.or(below.others_points),
            are_others: [0, 1].map(|n| self.are_others[n].or(below.are_others[n])),
            width: self.width.or(below.width),
            between: self.between.or(below.between),
            raised: self.raised.or(below.raised),
            height: self.height.or(below.height),
            fonts: [0, 1, 2].map(|n| self.fonts[n].or(below.fonts[n])),
            fit: self.fit.or(below.fit),
            is_deleted: self.is_deleted,
        }
    }

    /// The same for what one style says and what another says that it rests on: there the nearest
    /// word decides also whether they are hidden.
    fn of_style_over(self, below: Letters) -> Letters {
        Letters {
            hidden: self.hidden.or(below.hidden),
            ..self.over(below)
        }
    }

    /// Whether these themselves are marked as hidden.
    pub fn are_marked_hidden(&self) -> bool {
        self.hidden == Some(true)
    }

    /// Their size, and how far they stand above their line, where they say so.
    pub fn sizes(&self) -> [Option<f64>; 2] {
        [self.points, self.raised]
    }

    /// Whether they are drawn as those of another script, whichever letters they are.
    fn are_others(&self) -> bool {
        self.are_others.contains(&Some(true))
    }

    /// Their size, which is 10 points when nothing says it.
    pub fn points(&self) -> f64 {
        let points = match self.are_others() {
            true => self.others_points,
            false => self.points,
        };
        points.unwrap_or(10.0)
    }

    /// With this colour where nothing else says theirs.
    pub fn or_white(self, white: bool) -> Letters {
        Letters {
            white: self.white.or(Some(white)),
            ..self
        }
    }
}

/// What a fill of Word 2010 gives: `noFill`, one colour, or colours that change.
fn read_fill(xml: &mut Xml, known: &Known) -> Read<Fill> {
    let mut paints = Vec::new();
    let mut fill = Fill::Colour;
    while let Some(kind) = xml.child()? {
        if kind.name() == "noFill" {
            fill = Fill::Nothing;
            xml.skip()?;
        } else {
            read_paints(xml, known, &mut paints)?;
        }
    }
    if !paints.is_empty() {
        fill = if paints.iter().all(Paint::is_clear) {
            Fill::Nothing
        } else if paints.iter().all(Paint::is_white) {
            Fill::White
        } else {
            Fill::Colour
        };
    }
    Ok(fill)
}

/// The colours of a fill, however deep they stand in it.
fn read_paints(xml: &mut Xml, known: &Known, into: &mut Vec<Paint>) -> Read<()> {
    while let Some(part) = xml.child()? {
        if matches!(part.name(), "gsLst" | "gs") {
            read_paints(xml, known, into)?;
        } else if let Some(paint) = Paint::read(xml, &part, &known.theme)? {
            // No program has more than ten in one fill.
            if into.len() < 1_000 {
                into.push(paint);
            }
        }
    }
    Ok(())
}

fn number(text: &str) -> Read<f64> {
    let number = text.trim().parse().ok().filter(|n: &f64| n.is_finite());
    number.ok_or(refused(Why::Damaged))
}

/// A size in points, which Word writes in halves of one, and other programs also with their unit.
pub fn half_points(xml: &Xml, element: &Element) -> Read<f64> {
    let value = xml.own(element, "val")?.unwrap_or("0".into());
    if value.trim().ends_with(|c: char| c.is_ascii_alphabetic()) {
        return Ok(twips(&value).ok_or(refused(Why::Damaged))? / 20.0);
    }
    Ok(number(&value)? / 2.0)
}

/// The side of its place a paragraph stands at. The start is its left, or its right where lines go
/// from right to left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Start,
    Middle,
    End,
}

/// A frame of its own around a paragraph: what one place in the file says of it.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// None is as wide as its text needs.
    width: Option<f64>,
    height: Option<High>,
    /// Where it stands across and down the page.
    places: [Option<At>; 2],
    /// What that is counted from, and what stays empty around it.
    from: [Option<Rc<str>>; 2],
    beside: [Option<f64>; 2],
    /// How the text around it stands.
    wrap: Option<Rc<str>>,
}

#[derive(Clone, Copy, Debug, Default)]
struct High {
    least: f64,
    is_exact: bool,
}

/// A place counted, or a side of what it is counted from.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Far(f64),
    Side(Rc<str>),
}

impl Frame {
    fn read(xml: &Xml, says: &Element) -> Read<Frame> {
        // Each is kept, and compared with the next frame's. No word Word knows here is longer.
        const LONGEST: usize = 16;
        let word = |name: &str| -> Read<Option<Rc<str>>> {
            match xml.own(says, name)? {
                Some(word) if word.trim().len() > LONGEST => Err(refused(Why::Damaged)),
                word => Ok(word.map(|word| word.trim().into())),
            }
        };
        // Word goes by the word only when no number is given.
        let place = |number: &str, name: &str| -> Read<Option<At>> {
            let far = length(xml, says, number)?.map(At::Far);
            Ok(far.or(word(name)?.map(At::Side)))
        };
        let high = length(xml, says, "h")?;
        let rule = word("hRule")?;
        let least = high.unwrap_or(0.0).max(0.0);
        Ok(Frame {
            width: length(xml, says, "w")?,
            height: (high.is_some() || rule.is_some()).then(|| match rule.as_deref() {
                Some("auto") => High::default(),
                rule => High {
                    least,
                    is_exact: rule == Some("exact") && least > 0.0,
                },
            }),
            places: [place("x", "xAlign")?, place("y", "yAlign")?],
            from: [word("hAnchor")?, word("vAnchor")?],
            beside: [length(xml, says, "hSpace")?, length(xml, says, "vSpace")?],
            wrap: word("wrap")?,
        })
    }

    /// What this place says over what a style does.
    fn over(self, below: &Frame) -> Frame {
        let [across, down] = self.places;
        let [from_side, from_top] = self.from;
        Frame {
            width: self.width.or(below.width),
            height: self.height.or(below.height),
            places: [
                across.or_else(|| below.places[0].clone()),
                down.or_else(|| below.places[1].clone()),
            ],
            from: [
                from_side.or_else(|| below.from[0].clone()),
                from_top.or_else(|| below.from[1].clone()),
            ],
            beside: [0, 1].map(|side| self.beside[side].or(below.beside[side])),
            wrap: self.wrap.or_else(|| below.wrap.clone()),
        }
    }

    pub fn width(&self) -> Option<f64> {
        self.width.filter(|wide| *wide > 0.0)
    }

    /// How high it is, where it does not grow with its text.
    pub fn height(&self) -> Option<f64> {
        let high = self.height.filter(|high| high.is_exact);
        high.map(|high| high.least)
    }

    pub fn is_from_paper(&self) -> bool {
        self.from[0].as_deref() == Some("page")
    }

    /// Where it stands across the page: how far from the left, or at which side.
    pub fn across(&self) -> (f64, Option<Side>) {
        match &self.places[0] {
            None => (0.0, None),
            Some(At::Far(far)) => (*far, None),
            // The first page is taken for all: its outer side is the right one.
            Some(At::Side(word)) => {
                let side = match &**word {
                    "center" => Side::Middle,
                    "right" | "outside" => Side::End,
                    _ => Side::Start,
                };
                (0.0, Some(side))
            }
        }
    }

    /// Whether Word puts two paragraphs in one frame, which is then the first one's: when what the
    /// file says of theirs comes to the same. Whether the height is exact does not count.
    pub fn is_one_with(&self, next: &Frame) -> bool {
        self.compared() == next.compared()
    }

    fn compared(&self) -> ([f64; 4], [At; 2], [&str; 3]) {
        let [across, down] = &self.places;
        let across = match across {
            Some(At::Side(word)) if &**word == "left" => At::Far(0.0),
            at => at.clone().unwrap_or(At::Far(0.0)),
        };
        (
            [
                self.width().unwrap_or(0.0),
                self.height.unwrap_or_default().least,
                self.beside[0].unwrap_or(0.0),
                self.beside[1].unwrap_or(0.0),
            ],
            [across, down.clone().unwrap_or(At::Far(0.0))],
            [
                self.from[0].as_deref().unwrap_or("text"),
                self.from[1].as_deref().unwrap_or("margin"),
                self.wrap.as_deref().unwrap_or("auto"),
            ],
        )
    }
}

/// What a place in the file says of a paragraph. Lengths are in twips.
#[derive(Clone, Debug, Default)]
pub struct Paragraph {
    /// The level of the title it is; 9 is none.
    pub level: Option<u32>,
    /// What stands under it is folded away.
    is_folded: Option<bool>,
    /// The number of the list it is a step of, and the step's level.
    pub list: Option<i64>,
    pub list_level: Option<u32>,
    pub from_left: Option<f64>,
    pub from_right: Option<f64>,
    pub first_line: Option<f64>,
    pub side: Option<Side>,
    pub goes_left: Option<bool>,
    /// What is left empty above and below it, and whether Word counts that itself.
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub is_close: Option<bool>,
    /// Whether Word gives the gaps above and below it itself.
    pub gaps_by_word: [Option<bool>; 2],
    /// What it leaves empty to its borders, above and below.
    pub borders: [Option<f64>; 2],
    pub lines: Option<Lines>,
    /// Where its tabs end, from the left, and where those below it say one does and it does not.
    pub stops: Vec<f64>,
    cleared: Vec<f64>,
    pub frame: Option<Frame>,
    /// It is the first on its page.
    pub begins_a_page: Option<bool>,
    /// The look of the mark at its end, which is all an empty paragraph has, and the style of that.
    end: Letters,
    end_style: Option<String>,
}

/// How high its lines are: so many twips, or so many times their letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lines {
    Exact(f64),
    /// As high as its letters are, and at least this.
    AtLeast(f64),
    Times(f64),
}

impl Paragraph {
    /// Reads the element the reader stands in, a `pPr`, over what this already says. Gives the
    /// name of the paragraph's style, and whether a section of the file ends with it.
    pub fn read(&mut self, xml: &mut Xml, known: &Known) -> Read<(Option<String>, bool)> {
        let (mut style, mut ends_a_section) = (None, false);
        while let Some(look) = xml.child()? {
            match look.named() {
                (Space::Word, "pStyle") => {
                    style = xml.own(&look, "val")?.map(|name| name.into_owned());
                }
                (Space::Word, "outlineLvl") => self.level = Some(whole(xml, &look)?),
                (Space::WordParagraphs, "collapsed") => {
                    // What it says stands in an attribute of the first vocabulary.
                    let says = xml.of(&look, Space::Word, "val")?;
                    let is_off = matches!(says.as_deref(), Some("0" | "false" | "off"));
                    self.is_folded = Some(!is_off);
                }
                (Space::Word, "numPr") => {
                    self.read_list(xml)?;
                    continue;
                }
                (Space::Word, "ind") => self.read_indent(xml, &look)?,
                (Space::Word, "jc") => {
                    self.side = Some(match xml.own(&look, "val")?.as_deref() {
                        Some("center") => Side::Middle,
                        Some("right" | "end") => Side::End,
                        _ => Side::Start,
                    });
                }
                (Space::Word, "bidi") => self.goes_left = Some(xml.is_on(&look)?),
                (Space::Word, "pageBreakBefore") => {
                    self.begins_a_page = Some(xml.is_on(&look)?);
                }
                (Space::Word, "spacing") => self.read_spacing(xml, &look)?,
                (Space::Word, "contextualSpacing") => self.is_close = Some(xml.is_on(&look)?),
                (Space::Word, "pBdr") => {
                    self.read_borders(xml)?;
                    continue;
                }
                (Space::Word, "tabs") => {
                    self.read_tabs(xml)?;
                    continue;
                }
                (Space::Word, "framePr") => self.frame = Some(Frame::read(xml, &look)?),
                (Space::Word, "rPr") => {
                    self.end_style = self.end.read(xml, known)?;
                    continue;
                }
                (Space::Word, "sectPr") => ends_a_section = true,
                _ => {}
            }
            xml.skip()?;
        }
        Ok((style, ends_a_section))
    }

    fn read_tabs(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(tab) = xml.child()? {
            let at = length(xml, &tab, "pos")?.unwrap_or(0.0);
            let to = match xml.own(&tab, "val")?.as_deref() {
                Some("clear") => Some(&mut self.cleared),
                Some("bar") => None,
                _ => Some(&mut self.stops),
            };
            if let Some(to) = to.filter(|to| to.len() < MAX_STOPS) {
                to.push(at);
            }
            xml.skip()?;
        }
        self.stops.sort_by(f64::total_cmp);
        Ok(())
    }

    /// Where the tabs end of a paragraph that says this over what is below it.
    fn stops_over(&self, below: &Paragraph) -> Vec<f64> {
        let rest = below.stops.iter().filter(|at| !self.cleared.contains(at));
        let mut stops: Vec<f64> = self.stops.iter().chain(rest).copied().collect();
        stops.sort_by(f64::total_cmp);
        stops.dedup();
        stops.truncate(MAX_STOPS);
        stops
    }

    fn read_borders(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(border) = xml.child()? {
            let side = match border.named() {
                (Space::Word, "top") => Some(0),
                (Space::Word, "bottom") => Some(1),
                _ => None,
            };
            if let Some(side) = side {
                let kind = xml.own(&border, "val")?;
                // One of the kind `none` is not drawn, and takes its room.
                let is_none = kind.as_deref() == Some("nil");
                let space: Option<f64> = xml.own_number(&border, "space")?;
                let space = space.filter(|_| !is_none).unwrap_or(0.0);
                self.borders[side] = Some(space.max(0.0) * 20.0);
            }
            xml.skip()?;
        }
        Ok(())
    }

    fn read_list(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "numId") => {
                    self.list = xml.own_number(&part, "val")?;
                }
                (Space::Word, "ilvl") => self.list_level = Some(whole(xml, &part)?),
                _ => {}
            }
            xml.skip()?;
        }
        Ok(())
    }

    /// What Word takes for the paragraphs of a file that says nothing of them: 8 points below each,
    /// and its lines a little further apart.
    fn of_word() -> Paragraph {
        Paragraph {
            after: Some(160.0),
            lines: Some(Lines::Times(278.0 / 240.0)),
            ..Paragraph::default()
        }
    }

    fn read_indent(&mut self, xml: &Xml, indent: &Element) -> Read<()> {
        for name in ["left", "start"] {
            self.from_left = indented(xml, indent, name)?.or(self.from_left);
        }
        for name in ["right", "end"] {
            self.from_right = indented(xml, indent, name)?.or(self.from_right);
        }
        // Of the two, Word takes the one that hangs out.
        self.first_line = indented(xml, indent, "firstLine")?.or(self.first_line);
        let hanging = indented(xml, indent, "hanging")?.map(|out| -out);
        self.first_line = hanging.or(self.first_line);
        Ok(())
    }

    fn read_spacing(&mut self, xml: &Xml, spacing: &Element) -> Read<()> {
        for (name, lines, gap) in [
            ("before", "beforeLines", &mut self.before),
            ("after", "afterLines", &mut self.after),
        ] {
            *gap = length(xml, spacing, name)?.or(*gap);
            // In hundredths of a line.
            let lines = length(xml, spacing, lines)?.filter(|lines| *lines != 0.0);
            *gap = lines.map(|lines| lines * 2.4).or(*gap);
        }
        for (side, name) in ["beforeAutospacing", "afterAutospacing"].iter().enumerate() {
            if let Some(yes) = xml.own(spacing, name)? {
                self.gaps_by_word[side] = Some(!matches!(&*yes, "0" | "false" | "off"));
            }
        }
        if let Some(line) = length(xml, spacing, "line")? {
            self.lines = Some(match xml.own(spacing, "lineRule")?.as_deref() {
                Some("exact") => Lines::Exact(line),
                Some("atLeast") => Lines::AtLeast(line),
                _ => Lines::Times(line / 240.0),
            });
        }
        Ok(())
    }

    /// How far below a line with letters of this many points the next one is, at least: Word adds
    /// what the font asks for, which is a seventh or more of its letters.
    pub fn next_line(&self, points: f64) -> f64 {
        let line = points * 20.0 * 1.15;
        match self.lines {
            Some(Lines::Exact(line)) => line.abs(),
            Some(Lines::AtLeast(least)) => line.max(least),
            Some(Lines::Times(times)) => line * times.abs(),
            None => line,
        }
    }

    /// How high that line is itself: where lines stand further apart, the rest is below it.
    pub fn line(&self, points: f64) -> f64 {
        match self.lines {
            Some(Lines::Times(times)) if times.abs() > 1.0 => points * 20.0 * 1.15,
            _ => self.next_line(points),
        }
    }

    pub fn has_exact_lines(&self) -> bool {
        matches!(self.lines, Some(Lines::Exact(_)))
    }

    /// The level of the title it is, whose text Word folds away: a person who opens the file sees
    /// nothing up to the next title of that level or above. `end` is the look of its mark. One that
    /// is not seen itself folds nothing.
    pub fn folds(&self, end: &Face) -> Option<u32> {
        let is_seen = !end.hidden && !self.end.is_deleted;
        self.level
            .filter(|level| *level < 9 && is_seen && self.is_folded == Some(true))
    }

    /// Whether it is a step of a list. The list 0 is none.
    pub fn is_a_step(&self) -> bool {
        self.list.is_some_and(|list| list != 0)
    }

    pub fn over(self, below: &Paragraph) -> Paragraph {
        Paragraph {
            stops: self.stops_over(below),
            cleared: self.cleared,
            level: self.level.or(below.level),
            is_folded: self.is_folded.or(below.is_folded),
            list: self.list.or(below.list),
            list_level: self.list_level.or(below.list_level),
            from_left: self.from_left.or(below.from_left),
            from_right: self.from_right.or(below.from_right),
            first_line: self.first_line.or(below.first_line),
            side: self.side.or(below.side),
            goes_left: self.goes_left.or(below.goes_left),
            before: self.before.or(below.before),
            after: self.after.or(below.after),
            is_close: self.is_close.or(below.is_close),
            gaps_by_word: [0, 1].map(|side| self.gaps_by_word[side].or(below.gaps_by_word[side])),
            borders: [0, 1].map(|side| self.borders[side].or(below.borders[side])),
            lines: self.lines.or(below.lines),
            frame: match (self.frame, &below.frame) {
                (Some(own), Some(below)) => Some(own.over(below)),
                (own, below) => own.or_else(|| below.clone()),
            },
            begins_a_page: self.begins_a_page.or(below.begins_a_page),
            // That of a style is the look of its letters.
            end: self.end,
            end_style: self.end_style,
        }
    }
}

/// An indent, in twips or in hundredths of a letter, which Word prefers unless they are none.
fn indented(xml: &Xml, indent: &Element, name: &str) -> Read<Option<f64>> {
    let letters = length(xml, indent, &format!("{name}Chars"))?.filter(|letters| *letters != 0.0);
    // A letter counts as wide as it is high, which by itself is 10.5 points.
    Ok(letters
        .map(|letters| letters * 2.1)
        .or(length(xml, indent, name)?))
}

/// A length, when the file gives it.
pub fn length(xml: &Xml, element: &Element, name: &str) -> Read<Option<f64>> {
    let length = xml.own(element, name)?.map(|value| twips(&value));
    length
        .map(|length| length.ok_or(refused(Why::Damaged)))
        .transpose()
}

pub fn whole(xml: &Xml, element: &Element) -> Read<u32> {
    let value = xml.own(element, "val")?.unwrap_or("0".into());
    value.trim().parse().map_err(|_| refused(Why::Damaged))
}

// ------------------------------------------------------------------------- the file's styles

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Paragraph,
    Letters,
    Table,
    List,
}

/// A style with all that the ones it rests on say.
#[derive(Clone, Debug, Default)]
pub struct Style {
    pub letters: Letters,
    /// What it says of paragraphs, with the place a list gives its steps, and without it.
    pub paragraph: Paragraph,
    bare: Paragraph,
    pub table: Table,
    /// What it leaves empty in each cell.
    pub cells: Empty,
    /// What it says of some parts of a table.
    pub parts: BTreeMap<Part, Rc<Style>>,
    /// Of a band: the style that has it says how many rows or columns it takes.
    pub is_sized: bool,
}

#[derive(Default)]
pub struct Styles {
    styles: Vec<Style>,
    names: BTreeMap<(Kind, String), usize>,
    /// The kind and the name of the style each rests on.
    below: Vec<(Kind, Option<String>)>,
    parts: usize,
    /// What a paragraph or a table has that names no style.
    plain: BTreeMap<Kind, usize>,
    letters: Letters,
    paragraph: Paragraph,
}

impl Styles {
    /// Those of a file that has none.
    pub fn none() -> Styles {
        Styles {
            letters: Letters::of_word(),
            paragraph: Paragraph::of_word(),
            ..Styles::default()
        }
    }

    /// Reads the file's styles, each as it stands there. They are to be put together.
    pub fn read(text: &str, known: &Known) -> Read<Styles> {
        let mut styles = Styles::none();
        let mut xml = Xml::new(text, Some(Program::Word));
        xml.root(Space::Word, "styles")?;
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "docDefaults") => styles.read_defaults(&mut xml, known)?,
                (Space::Word, "style") => {
                    let below = styles.read_style(&mut xml, &part, known)?;
                    styles.below.push(below);
                    if styles.below.len() > MAX_STYLES {
                        return Err(refused(Why::TooLarge));
                    }
                }
                _ => xml.skip()?,
            }
        }
        xml.end()?;
        Ok(styles)
    }

    /// What the file says of the letters, or of the paragraphs, stands in the place of all that
    /// Word has for a file that says nothing of them, also where it is empty.
    fn read_defaults(&mut self, xml: &mut Xml, known: &Known) -> Read<()> {
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "rPrDefault") => self.letters = Letters::default(),
                (Space::Word, "pPrDefault") => self.paragraph = Paragraph::default(),
                _ => {
                    xml.skip()?;
                    continue;
                }
            }
            while let Some(looks) = xml.child()? {
                match looks.named() {
                    (Space::Word, "rPr") => drop(self.letters.read(xml, known)?),
                    (Space::Word, "pPr") => drop(self.paragraph.read(xml, known)?),
                    _ => xml.skip()?,
                }
            }
        }
        Ok(())
    }

    /// Reads one style. Gives the kind and the name of the one it rests on.
    fn read_style(
        &mut self,
        xml: &mut Xml,
        element: &Element,
        known: &Known,
    ) -> Read<(Kind, Option<String>)> {
        let kind = match xml.own(element, "type")?.as_deref() {
            None | Some("paragraph") => Kind::Paragraph,
            Some("character") => Kind::Letters,
            Some("table") => Kind::Table,
            Some("numbering") => Kind::List,
            Some(_) => return Err(refused(Why::Damaged)),
        };
        let at = self.styles.len();
        // Of two styles with one name, Word takes the last.
        if let Some(name) = xml.own(element, "styleId")? {
            self.names.insert((kind, name.into_owned()), at);
        }
        if matches!(
            xml.own(element, "default")?.as_deref(),
            Some("1" | "true" | "on")
        ) {
            self.plain.insert(kind, at);
        }
        let (mut style, mut below, mut title) = (Style::default(), None, None);
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "name") => title = title_of(&xml.own(&part, "val")?),
                (Space::Word, "basedOn") => {
                    below = xml.own(&part, "val")?.map(|name| name.into_owned());
                }
                (Space::Word, "rPr") => {
                    style.letters.read(xml, known)?;
                    continue;
                }
                (Space::Word, "pPr") => {
                    style.paragraph.read(xml, known)?;
                    continue;
                }
                (Space::Word, "tblPr") => {
                    style.table.read(xml)?;
                    // Word looks for these only where the table itself says them.
                    style.table.is_of_a_style();
                    continue;
                }
                (Space::Word, "tcPr") => {
                    style.cells = read_cells(xml)?.over(style.cells);
                    continue;
                }
                (Space::Word, "tblStylePr") => {
                    let kind = xml.own(&part, "type")?;
                    let looks = read_part(xml, known)?;
                    if let Some(kind) = kind.as_deref().and_then(Part::named) {
                        style.parts.insert(kind, Rc::new(looks));
                        self.parts += 1;
                    }
                    if self.parts > MAX_PARTS {
                        return Err(refused(Why::TooLarge));
                    }
                    continue;
                }
                _ => {}
            }
            xml.skip()?;
        }
        let sized = style
            .table
            .bands
            .map(|size| size.is_some_and(|size| size > 0));
        for (part, looks) in &mut style.parts {
            if let Some(columns) = part.band() {
                Rc::make_mut(looks).is_sized = sized[usize::from(columns)];
            }
        }
        style.paragraph.level = style.paragraph.level.or(title);
        self.styles.push(style);
        Ok((kind, below))
    }

    /// Puts under each style what the one it rests on says. Styles that rest on each other in a
    /// ring end where the ring closes.
    pub fn put_together(&mut self, lists: &Lists) {
        let below = std::mem::take(&mut self.below);
        let under: Vec<Option<usize>> = below
            .into_iter()
            .map(|(kind, name)| self.names.get(&(kind, name?)).copied())
            .collect();
        let mut met = vec![false; under.len()];
        let mut done = vec![false; under.len()];
        for first in 0..under.len() {
            let mut path = Vec::new();
            let mut at = Some(first);
            while let Some(style) = at.filter(|style| !met[*style]) {
                met[style] = true;
                path.push(style);
                at = under[style];
            }
            while let Some(style) = path.pop() {
                let below = under[style].filter(|under| done[*under]);
                let below = below.map(|under| self.styles[under].clone());
                self.styles[style].rest_on(&below.unwrap_or_default(), lists);
                done[style] = true;
            }
        }
    }

    /// The list a style of lists stands for, by the word of its own.
    pub fn list_of(&self, name: &str) -> Option<i64> {
        let at = self.names.get(&(Kind::List, name.to_string()))?;
        self.styles.get(*at)?.paragraph.list
    }

    /// The look of the mark at a paragraph's end.
    pub fn end(&self, own: &Paragraph, below: Below) -> Face {
        let style = own.end_style.as_deref();
        let style = style.and_then(|name| self.of(Kind::Letters, Some(name)));
        below.face(own.end, style)
    }

    /// The style of this name, or the one of a paragraph or a table that names none the file has.
    /// Letters that name none have none.
    pub fn of(&self, kind: Kind, name: Option<&str>) -> Option<&Style> {
        self.styles.get(self.number(kind, name)?)
    }

    /// Which of the file's styles that is.
    pub fn number(&self, kind: Kind, name: Option<&str>) -> Option<usize> {
        let named = name.and_then(|name| self.names.get(&(kind, name.to_string())));
        let plain = self.plain.get(&kind).filter(|_| kind != Kind::Letters);
        named.or(plain).copied()
    }

    /// What stands under the letters of a paragraph with this style, in a table with that one.
    pub fn below(&self, paragraph: Option<&Style>, table: Option<&Style>) -> Below {
        let mut below = Below {
            letters: self.letters,
            hidden_by_default: self.letters.hidden == Some(true),
            hidden: false,
        };
        for style in [table, paragraph].into_iter().flatten() {
            below = below.under(style);
        }
        below
    }

    /// All that is said of a paragraph with this style, in a table with that one.
    pub fn paragraph(
        &self,
        own: Paragraph,
        style: Option<&Style>,
        table: Option<&Style>,
        lists: &Lists,
    ) -> Paragraph {
        let mut all = match style {
            Some(style) => own.over_list(&style.paragraph, &style.bare, lists),
            None => own.over_list(&Paragraph::default(), &Paragraph::default(), lists),
        };
        if let Some(table) = table {
            all = all.over(&table.paragraph);
        }
        all.over(&self.paragraph)
    }
}

impl Paragraph {
    /// What this says over what is below it. Where it names a list, or a level of one, the place
    /// that gives its steps counts over what is below, and what is below counts without the place
    /// a list gave it there.
    fn over_list(self, below: &Paragraph, bare: &Paragraph, lists: &Lists) -> Paragraph {
        if self.list.is_none() && self.list_level.is_none() {
            return self.over(below);
        }
        let list = self.list.or(bare.list);
        let level = self.list_level.or(bare.list_level).unwrap_or(0);
        let place = list.and_then(|list| lists.place(list, level));
        match place {
            Some(place) => self.over(place).over(bare),
            None => self.over(bare),
        }
    }

    /// What a level of a list says of its steps, which is only where they stand.
    pub fn into_a_place(self) -> Paragraph {
        Paragraph {
            level: None,
            is_folded: None,
            list: None,
            list_level: None,
            end: Letters::default(),
            end_style: None,
            ..self
        }
    }
}

impl Style {
    fn rest_on(&mut self, below: &Style, lists: &Lists) {
        let own = std::mem::take(&mut self.paragraph);
        self.bare = own.clone().over(&below.bare);
        self.paragraph = own.over_list(&below.paragraph, &below.bare, lists);
        self.letters = self.letters.of_style_over(below.letters);
        self.table = self.table.over(below.table);
        self.cells = self.cells.over(below.cells);
        for (part, below) in &below.parts {
            match self.parts.get_mut(part) {
                Some(own) => {
                    let own = Rc::make_mut(own);
                    own.is_sized |= below.is_sized;
                    own.goes_over(below);
                }
                None => drop(self.parts.insert(*part, below.clone())),
            }
        }
    }

    /// The same for the looks of a part of a table, which names no list.
    fn goes_over(&mut self, below: &Style) {
        self.letters = self.letters.of_style_over(below.letters);
        self.paragraph = std::mem::take(&mut self.paragraph).over(&below.paragraph);
        self.table = self.table.over(below.table);
        self.cells = self.cells.over(below.cells);
    }

    /// A table's style as it is for a cell in these parts, of which the last counts most.
    pub fn at(&self, parts: &[Part]) -> Style {
        let mut style = Style {
            parts: BTreeMap::new(),
            ..self.clone()
        };
        for looks in parts.iter().filter_map(|part| self.parts.get(part)) {
            let mut own = Style::clone(looks);
            own.goes_over(&style);
            style = own;
        }
        style
    }
}

/// What a style leaves empty in a cell.
fn read_cells(xml: &mut Xml) -> Read<Empty> {
    let mut empty = Empty::default();
    while let Some(part) = xml.child()? {
        if part.is(Space::Word, "tcMar") {
            empty.read(xml)?;
        } else {
            xml.skip()?;
        }
    }
    Ok(empty)
}

/// What a style says of a part of a table.
fn read_part(xml: &mut Xml, known: &Known) -> Read<Style> {
    let mut style = Style::default();
    while let Some(part) = xml.child()? {
        match part.named() {
            (Space::Word, "rPr") => drop(style.letters.read(xml, known)?),
            (Space::Word, "pPr") => drop(style.paragraph.read(xml, known)?),
            (Space::Word, "tcPr") => style.cells = read_cells(xml)?.over(style.cells),
            (Space::Word, "tblPr") => {
                // Word takes no place of the table from a part of it.
                let mut table = Table::default();
                table.read(xml)?;
                style.table.empty = table.empty;
            }
            _ => xml.skip()?,
        }
    }
    Ok(style)
}

/// The titles Word has by itself are known by their names, whatever the file says of them.
fn title_of(name: &Option<std::borrow::Cow<str>>) -> Option<u32> {
    let name = name.as_deref()?.trim().to_ascii_lowercase();
    let level: u32 = name.strip_prefix("heading ")?.parse().ok()?;
    (1..=9).contains(&level).then(|| level - 1)
}

// ------------------------------------------------------------------------- the letters of a run

/// What the styles under some letters say of them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Below {
    pub letters: Letters,
    hidden_by_default: bool,
    /// Two styles that both hide undo each other. That is how Word counts them.
    hidden: bool,
}

/// What a person sees of letters.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub hidden: bool,
    pub looks: Looks,
    /// How high its letters are, and how far each moves the next, in twips.
    pub points: f64,
    pub advance: f64,
    /// How far they stand above their line, in points.
    pub raised: f64,
    pub height: Height,
    fonts: [Font; 2],
    pub fit: Option<Fit>,
    /// They go as letters from right to left do.
    pub goes_leftward: bool,
}

impl Below {
    fn under(self, style: &Style) -> Below {
        Below {
            letters: style.letters.over(self.letters),
            hidden: self.hidden ^ (style.letters.hidden == Some(true)),
            ..self
        }
    }

    /// The face of letters that say `own` of themselves and have this style.
    pub fn face(self, own: Letters, style: Option<&Style>) -> Face {
        let below = match style {
            Some(style) => self.under(style),
            None => self,
        };
        let all = own.over(below.letters);
        let marked = own
            .hidden
            .unwrap_or(below.hidden_by_default || below.hidden);
        // Letters with only a line around them have its colour.
        let paint = match (all.fill, all.outline) {
            (Some(Fill::Nothing), outline) => Some(outline.unwrap_or(Fill::Nothing)),
            (fill, _) => fill,
        };
        // As far below its line as any page is high.
        let lowered = all.raised.is_some_and(|raised| raised <= -792.0);
        // A letter is about half as wide as it is high.
        let wide = all.points() * 10.0 * all.width.unwrap_or(100.0) / 100.0;
        let advance = wide + all.between.unwrap_or(0.0);
        Face {
            hidden: marked || paint == Some(Fill::Nothing) || lowered,
            points: all.points(),
            advance,
            raised: all.raised.unwrap_or(0.0),
            height: match all.raised.unwrap_or(0.0) / all.points().max(0.1) {
                up if up >= LARGE_RAISED => Height::Raised,
                up if up <= -LARGE_RAISED => Height::Lowered,
                _ => all.height.unwrap_or_default(),
            },
            looks: Looks {
                white: match paint {
                    Some(fill) => fill == Fill::White,
                    None => all.white == Some(true),
                },
                // Letters narrower than tiny ones, and those less than a point apart, which stand
                // on top of each other.
                tiny: wide < TINY * 10.0 || advance < 20.0,
                ..Looks::default()
            },
            fonts: match all.are_others() {
                true => [all.fonts[2]; 2],
                false => [all.fonts[0], all.fonts[1]],
            }
            .map(|font| font.unwrap_or(Font::Plain)),
            fit: all.fit.filter(|fit| fit.wide > 0.0),
            goes_leftward: all.are_others[1] == Some(true),
        }
    }
}

impl Face {
    /// The look of letters of this size that stand above others, as the way to say a word does.
    pub fn above(self, points: f64, raised: f64) -> Face {
        let share = points / self.points.max(0.1);
        let looks = Looks {
            tiny: self.looks.tiny || points * 10.0 < TINY * 10.0,
            ..self.looks
        };
        Face {
            points,
            advance: self.advance * share,
            raised: self.raised + raised,
            looks,
            ..self
        }
    }

    /// One as large as the larger of these two, and as hard to see as either is.
    pub fn with(self, other: Face) -> Face {
        Face {
            hidden: self.hidden || other.hidden,
            looks: self.looks.with(other.looks),
            points: self.points.max(other.points),
            advance: self.advance.max(other.advance),
            raised: self.raised.max(other.raised),
            ..self
        }
    }

    /// The letter a person sees where the file has this one.
    pub fn shows(&self, letter: char) -> Option<char> {
        let font = self.fonts[usize::from(!letter.is_ascii())];
        font.shows(letter)
    }
}
