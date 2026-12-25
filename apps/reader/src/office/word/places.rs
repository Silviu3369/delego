//! Where a drawing stands on its page: what it is counted from, and how far from there. Files say
//! it in two forms, which have words of their own for the same things. Lengths are in twips.

use super::page::{Paper, twips};
use crate::office::xml::{Element, Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::BTreeMap;

/// Lengths in the newer form are in parts of which there are 635 to a twip.
pub const PER_TWIP: f64 = 635.0;

/// What a place is counted from, across the page or down it. The outer margin is the right one or
/// the lower one, as on the first page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum From {
    Page,
    /// Where the text of the page is.
    Margin,
    /// The margin before it, and the one after it.
    Before,
    After,
    Letter,
    /// The column, the paragraph or the line it stands in.
    #[default]
    Text,
}

impl From {
    /// By the word a file has for it, in either form. `way` is 0 across the page and 1 down it.
    pub fn named(word: &str, way: usize) -> From {
        match (word, way) {
            ("page", _) => From::Page,
            ("margin", _) => From::Margin,
            ("insideMargin" | "inner-margin-area", _)
            | ("leftMargin" | "left-margin-area", 0)
            | ("topMargin" | "top-margin-area", 1) => From::Before,
            ("outsideMargin" | "outer-margin-area", _)
            | ("rightMargin" | "right-margin-area", 0)
            | ("bottomMargin" | "bottom-margin-area", 1) => From::After,
            ("character" | "char", 0) => From::Letter,
            _ => From::Text,
        }
    }

    /// How long that is of which a share is meant.
    pub fn whole(self, paper: &Paper, way: usize) -> f64 {
        let (all, before, after) = match way {
            0 => (paper.width, paper.left, paper.right),
            _ => (paper.height, paper.top.abs(), paper.bottom.abs()),
        };
        match self {
            From::Page => all,
            From::Before => before,
            From::After => after,
            From::Margin | From::Letter | From::Text => (all - before - after).max(0.0),
        }
    }

    /// How long that is in which a word gives a place. A letter is a place itself, and so is the
    /// line it stands in, down the page.
    pub fn room(self, paper: &Paper, way: usize) -> f64 {
        match (self, way) {
            (From::Letter, _) | (From::Text, 1) => 0.0,
            _ => self.whole(paper, way),
        }
    }
}

/// A place given by a word, as "centre": how far into what it is counted from a shape stands, from
/// 0 for its beginning to 1 for its end, and how long that is.
#[derive(Clone, Copy, Debug)]
pub struct Aligned {
    pub share: f64,
    pub whole: f64,
}

impl Aligned {
    /// The inner side of a page is its left one, as on the first page.
    pub fn named(word: &str, whole: f64) -> Option<Aligned> {
        let share = match word {
            "left" | "top" | "inside" => 0.0,
            "center" => 0.5,
            "right" | "bottom" | "outside" => 1.0,
            _ => return None,
        };
        Some(Aligned { share, whole })
    }
}

/// Where a shape stands, in one direction.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stand {
    /// How far from the edge of the page what it is counted from is, at least and at most. A
    /// paragraph may stand anywhere on the page, and so may what the file does not say.
    pub from: Option<[f64; 2]>,
    pub at: Option<f64>,
    /// Its place when a word gives it, which counts before a length.
    pub aligned: Option<Aligned>,
    pub size: Option<f64>,
}

impl Stand {
    /// How far it stands from where it is counted from. A shape longer than that begins before it
    /// when it stands at its end.
    pub fn at(self) -> Option<f64> {
        let by_a_word = |own: Aligned| (own.whole - self.size.unwrap_or(0.0)) * own.share;
        self.aligned.map(by_a_word).or(self.at)
    }

    /// How far it begins from the edge of a page this long, at least and at most.
    pub fn begins(self, page: f64) -> Option<[f64; 2]> {
        let at = self.at()?;
        Some(self.from.unwrap_or([0.0, page]).map(|from| from + at))
    }

    /// Whether no part of it can be on the page. Where the pages are not alike, one of them that
    /// does not show it is enough.
    pub fn is_off(self, page: f64, are_alike: bool) -> bool {
        self.begins(page).is_some_and(|[nearest, farthest]| {
            let (first, last) = match are_alike {
                true => (farthest, nearest),
                false => (nearest, farthest),
            };
            first + self.size.unwrap_or(0.0) <= 0.0 || last >= page
        })
    }
}

/// How a group counts the places of the shapes in it: where it begins, and how much one of its
/// own lengths is.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub begins: f64,
    pub one: f64,
}

pub fn pair(xml: &Xml, element: &Element, names: [&str; 2]) -> Read<[f64; 2]> {
    let mut pair = [0.0; 2];
    for (value, name) in pair.iter_mut().zip(names) {
        *value = xml.number::<f64>(element, name)?.unwrap_or(0.0) / PER_TWIP;
    }
    Ok(pair)
}

/// How far a shape stands from where it is counted from, when the file gives a number: a length,
/// or thousandths of a hundredth of the `whole`.
pub fn offset(xml: &mut Xml, whole: f64) -> Read<Option<f64>> {
    share(
        xml,
        whole,
        &["posOffset"],
        &["pctPosHOffset", "pctPosVOffset"],
    )
}

/// The word a file gives for the place of a shape, when it gives one.
pub fn word_ahead(mut xml: Xml) -> Read<Option<String>> {
    while let Some(part) = xml.child()? {
        if part.is(Space::WordDrawing, "align") {
            return Ok(Some(xml.words()?.trim().to_string()));
        }
        xml.skip()?;
    }
    Ok(None)
}

/// The size of a shape as a share of the `whole`, when the file gives one. Word goes by it and not
/// by the length beside it.
pub fn size_of(xml: &mut Xml, whole: f64) -> Read<Option<f64>> {
    let size = share(xml, whole, &[], &["pctWidth", "pctHeight"])?;
    // Less than a tenth of a hundredth is none.
    Ok(size.filter(|size| *size >= whole / 1_000.0 && *size > 0.0))
}

fn share(xml: &mut Xml, whole: f64, lengths: &[&str], shares: &[&str]) -> Read<Option<f64>> {
    let mut share = None;
    while let Some(part) = xml.child()? {
        let one = match part.named() {
            (Space::WordDrawing, name) if lengths.contains(&name) => 1.0 / PER_TWIP,
            (Space::WordDrawing, name) if shares.contains(&name) => whole / 100_000.0,
            _ => {
                xml.skip()?;
                continue;
            }
        };
        let words = xml.words()?;
        let number: Option<f64> = words.trim().parse().ok().filter(|n: &f64| n.is_finite());
        share = Some(number.ok_or(refused(Why::Damaged))? * one);
    }
    Ok(share)
}

/// What the older form says of a shape, in one attribute, as a page of the web does: each look with
/// its value, in small letters. Of two values of one look the last counts.
pub fn looks_of(style: &str) -> BTreeMap<String, String> {
    let mut looks = BTreeMap::new();
    for look in style.split(';') {
        let Some((name, value)) = look.split_once(':') else {
            continue;
        };
        let (name, value) = (name.trim().to_lowercase(), value.trim().to_lowercase());
        looks.insert(name, value);
    }
    looks
}

/// A length of the older form. A number with no unit, or with one nobody knows, is of the points
/// of a screen.
pub fn old_length(value: &str) -> Option<f64> {
    let value = value.trim();
    let unit = value.find(|c: char| !matches!(c, '0'..='9' | '+' | '-' | '.'));
    let number = &value[..unit.unwrap_or(value.len())];
    let known = twips(value).filter(|_| unit.is_some());
    known.or_else(|| twips(&format!("{number}px")))
}

/// Two numbers of the older form, each what it is `by_itself` where it is left out.
pub fn old_pair(xml: &Xml, element: &Element, name: &str, by_itself: f64) -> Read<[f64; 2]> {
    let value = xml.value(element, name)?.unwrap_or_default();
    let (across, down) = value.split_once(',').unwrap_or((&value, ""));
    Ok([across, down].map(|number| {
        let number: Option<f64> = number.trim().parse().ok();
        number
            .filter(|number| number.is_finite())
            .unwrap_or(by_itself)
    }))
}
