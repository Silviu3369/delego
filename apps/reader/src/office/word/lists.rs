//! The lists of a Word file: which steps Word gives a number by itself, and where they stand. A
//! person sees that number and the file does not have it as text, so Delego does not read it and
//! says so (ADR-037, 7).

use super::known::Known;
use super::styles::{Letters, Paragraph, Styles};
use crate::office::names::Program;
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeMap;

type Levels = BTreeMap<u32, Level>;

/// The most levels a file may list in all. A list has nine, and few files have a thousand lists.
const MAX_LEVELS: usize = 200_000;

/// A level of a list.
struct Level {
    /// It shows a number, or words, that Word puts there by itself.
    shows: bool,
    /// Something stands there before a step, also where it says nothing, as a blank.
    stands: bool,
    /// The size of that, and how far it is raised, when it says so.
    sizes: [Option<f64>; 2],
    /// Where its steps stand, when it says so.
    place: Option<Box<Paragraph>>,
}

#[derive(Default)]
struct Pattern {
    levels: Levels,
    /// The style of a list this one takes its levels from.
    style: Option<String>,
}

#[derive(Default)]
struct List {
    pattern: Option<i64>,
    levels: Levels,
}

#[derive(Default)]
pub struct Lists {
    patterns: BTreeMap<i64, Pattern>,
    lists: BTreeMap<i64, List>,
    /// The list each style of lists stands for.
    of_styles: BTreeMap<String, i64>,
    count: usize,
}

impl Lists {
    pub fn read(text: &str, known: &Known) -> Read<Lists> {
        let mut lists = Lists::default();
        let mut xml = Xml::new(text, Some(Program::Word));
        xml.root(Space::Word, "numbering")?;
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "abstractNum") => {
                    let name = number_of(&xml, &part, "abstractNumId")?;
                    let pattern = lists.read_pattern(&mut xml, known)?;
                    lists.patterns.insert(name, pattern);
                }
                (Space::Word, "num") => {
                    let name = number_of(&xml, &part, "numId")?;
                    let list = lists.read_list(&mut xml, known)?;
                    lists.lists.insert(name, list);
                }
                _ => xml.skip()?,
            }
        }
        xml.end()?;
        Ok(lists)
    }

    fn read_pattern(&mut self, xml: &mut Xml, known: &Known) -> Read<Pattern> {
        let mut pattern = Pattern::default();
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "lvl") => self.read_level(xml, &part, &mut pattern.levels, known)?,
                (Space::Word, "numStyleLink") => {
                    let name = xml.own(&part, "val")?.ok_or(refused(Why::Damaged))?;
                    pattern.style = Some(name.trim().to_string());
                    xml.skip()?;
                }
                _ => xml.skip()?,
            }
        }
        Ok(pattern)
    }

    fn read_list(&mut self, xml: &mut Xml, known: &Known) -> Read<List> {
        let mut list = List::default();
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "abstractNumId") => {
                    list.pattern = Some(number_of(xml, &part, "val")?);
                    xml.skip()?;
                }
                (Space::Word, "lvlOverride") => {
                    while let Some(level) = xml.child()? {
                        if level.is(Space::Word, "lvl") {
                            self.read_level(xml, &level, &mut list.levels, known)?;
                        } else {
                            xml.skip()?;
                        }
                    }
                }
                _ => xml.skip()?,
            }
        }
        Ok(list)
    }

    fn read_level(
        &mut self,
        xml: &mut Xml,
        level: &Element,
        levels: &mut Levels,
        known: &Known,
    ) -> Read<()> {
        self.count += 1;
        if self.count > MAX_LEVELS {
            return Err(refused(Why::TooLarge));
        }
        let number = xml
            .own_number(level, "ilvl")?
            .ok_or(refused(Why::Damaged))?;
        let (mut is_a_number, mut words, mut place) = (true, None, None);
        let mut letters = Letters::default();
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "numFmt") => {
                    let format = xml.own(&part, "val")?;
                    is_a_number = !matches!(format.as_deref(), Some("bullet" | "none"));
                }
                (Space::Word, "lvlText") => {
                    words = xml.own(&part, "val")?.map(|words| words.into_owned());
                }
                (Space::Word, "rPr") => {
                    letters.read(xml, known)?;
                    continue;
                }
                (Space::Word, "pPr") => {
                    let mut own = Paragraph::default();
                    own.read(xml, known)?;
                    place = Some(Box::new(own.into_a_place()));
                    continue;
                }
                _ => {}
            }
            xml.skip()?;
        }
        let is_hidden = letters.are_marked_hidden();
        let stands = words
            .as_ref()
            .map_or(is_a_number, |words| !words.is_empty());
        let shows_some = match words {
            Some(words) if is_a_number => !words.trim().is_empty(),
            Some(words) => holds_words(&words),
            None => is_a_number,
        };
        let level = Level {
            shows: shows_some && !is_hidden,
            stands: stands && !is_hidden,
            sizes: letters.sizes(),
            place,
        };
        levels.insert(number, level);
        Ok(())
    }

    /// Takes from the styles which list each style of lists stands for.
    pub fn follow(&mut self, styles: &Styles) {
        let named = self.patterns.values().filter_map(|own| own.style.as_ref());
        let lists = named.filter_map(|name| Some((name.clone(), styles.list_of(name)?)));
        self.of_styles = lists.collect();
    }

    /// The level of this list, when the file has it.
    fn level(&self, list: i64, level: u32) -> Option<&Level> {
        let list = self.lists.get(&list)?;
        if let Some(own) = list.levels.get(&level) {
            return Some(own);
        }
        let pattern = |list: &List| self.patterns.get(list.pattern.as_ref()?);
        let mut own = pattern(list)?;
        // A pattern that takes its levels from a style, whose list has the pattern that lists them.
        if let Some(style) = &own.style {
            let list = self.of_styles.get(style);
            let list = list.and_then(|list| self.lists.get(list));
            own = list.and_then(pattern).unwrap_or(own);
        }
        own.levels.get(&level)
    }

    /// Whether Word gives a number to a step of this list and level. It numbers also one of a list
    /// the file does not have, and of a level it does not list.
    pub fn number(&self, list: i64, level: u32) -> bool {
        list != 0 && self.level(list, level).is_none_or(|level| level.shows)
    }

    /// How large what stands before a step of this list and level is, and how far it is raised, in
    /// points, where the end of the step has letters of this size.
    pub fn sizes(&self, list: i64, level: u32, end: f64) -> Option<[f64; 2]> {
        let [points, raised] = match self.level(list, level).filter(|_| list != 0) {
            Some(level) if !level.stands => return None,
            Some(level) => level.sizes,
            None => [None; 2],
        };
        (list != 0).then_some([points.unwrap_or(end), raised.unwrap_or(0.0)])
    }

    /// Where a list puts the steps of this level.
    pub fn place(&self, list: i64, level: u32) -> Option<&Paragraph> {
        let level = self.level(list, level).filter(|_| list != 0)?;
        level.place.as_deref()
    }
}

/// Whether what stands before the steps of a list that are not numbered is more than a sign:
/// words Word puts there. One letter is a sign, as the "o" that many lists have.
fn holds_words(text: &str) -> bool {
    let mut words = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        // The number of a level, of which there is none here.
        let is_number = letter == '%' && letters.next_if(|next| next.is_ascii_digit()).is_some();
        if !is_number {
            words.push(letter);
        }
    }
    words
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .count()
        > 1
}

fn number_of(xml: &Xml, element: &Element, attribute: &str) -> Read<i64> {
    let number = xml.own_number(element, attribute)?;
    number.ok_or(refused(Why::Damaged))
}
