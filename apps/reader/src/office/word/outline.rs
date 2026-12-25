//! The room a shape has for its text (ADR-037, 7). By the outline it has, that is all of the shape,
//! a part of it, or nothing: Word shows no text in a line, nor in an arrow made as thin as one.
//! What Word shows in each was asked of Word 16 (`docs/sources.md`).

use super::places::old_pair;
use super::rooms::{By, Empty, ROOMS};
use crate::Read;
use crate::office::xml::{Element, Space, Xml};

/// The outlines Word has by a name and shows no text in.
const LINES: [&str; 14] = [
    "line",
    "lineInv",
    "straightConnector1",
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
    "chartPlus",
    "chartStar",
    "chartX",
];

/// How much of a shape at its left, top, right and bottom its text leaves empty by its outline, as
/// shares of it. `None` when there is no room for text, or none Delego can work out.
pub type Room = Option<[f64; 4]>;

/// All of the shape.
pub const WHOLE: Room = Some([0.0; 4]);

/// Reads the element the reader stands in: an outline by its name, or one of the file's own. That
/// is drawn in the lengths of `drawn`, and `size` is how large the shape is.
pub fn read(xml: &mut Xml, outline: &Element, drawn: [f64; 2], size: [f64; 2]) -> Read<Room> {
    if outline.name() == "custGeom" {
        return read_own(xml, drawn);
    }
    let name = xml.value(outline, "prst")?.unwrap_or_default().into_owned();
    let mut settings = Vec::new();
    while let Some(list) = xml.child()? {
        if !list.is(Space::Drawing, "avLst") {
            xml.skip()?;
            continue;
        }
        while let Some(setting) = xml.child()? {
            // No outline has more than eight.
            if setting.is(Space::Drawing, "gd") && settings.len() < 100 {
                let name = xml.value(&setting, "name")?.unwrap_or_default();
                let is = xml.value(&setting, "fmla")?.unwrap_or_default();
                let value = is.strip_prefix("val ").and_then(number);
                settings.push((name.into_owned(), value));
            }
            xml.skip()?;
        }
    }
    Ok(room_of(&name, &settings, size))
}

type Settings = [(String, Option<f64>)];

/// The room for text in an outline of this name, in a shape of this size.
fn room_of(name: &str, settings: &Settings, size: [f64; 2]) -> Room {
    if LINES.contains(&name) {
        return None;
    }
    if name == "wedgeRoundRectCallout" {
        // The first two say where it points to, and the third how round it is.
        let third = settings.iter().find(|(name, _)| name == "adj3");
        let round = third.map(|(_, value)| ("adj".to_string(), *value));
        return room_of("roundRect", round.as_slice(), size);
    }
    let values = values_of(settings);
    if let Some(room) = arrow(name, values.as_deref(), size) {
        return room;
    }
    let Some((_, empty, by)) = ROOMS.iter().find(|(own, ..)| *own == name) else {
        return WHOLE;
    };
    let By::Settings(by_themselves, near, any) = by else {
        return as_large(name, empty, size);
    };
    let values = values?;
    if values.is_empty() {
        return as_large(name, empty, size);
    }
    if values.len() != by_themselves.len() {
        return None;
    }
    let all = |hold: fn(f64, f64) -> bool| {
        let mut both = values.iter().zip(*by_themselves);
        both.all(|(value, own)| hold(*value, *own))
    };
    if all(|value, own| (value - own).abs() <= own.abs() / 50.0) {
        as_large(name, empty, size)
    } else if all(|value, own| (own * 0.67..=own * 1.5 + 1.0).contains(&value)) {
        as_large(name, near.as_ref()?, size)
    } else if all(|value, own| (0.0..=(own * 2.0).max(1e5)).contains(&value)) {
        as_large(name, any.as_ref()?, size)
    } else {
        None
    }
}

/// What the settings are, when each has the name of its place. Word opens no file with others, nor
/// one that gives only some of them.
fn values_of(settings: &Settings) -> Option<Vec<f64>> {
    let mut values = Vec::new();
    for (at, (name, value)) in settings.iter().enumerate() {
        let number = name.strip_prefix("adj");
        let is_its_own = match number {
            Some("") => at == 0,
            Some(number) => number.parse() == Ok(at + 1),
            // How far the points of a star are drawn out to fill the shape.
            None => matches!(name.as_str(), "hf" | "vf"),
        };
        values.push(value.filter(|_| is_its_own)?);
    }
    Some(values)
}

/// What stays empty in a shape of this size. Some of it is as wide as the shape and some as its
/// shorter side, so between two shapes, and past them, it changes with how long the other one is.
fn as_large(name: &str, empty: &Empty, [wide, high]: [f64; 2]) -> Room {
    let shorter = wide.min(high);
    if shorter <= 0.0 {
        return None;
    }
    // These have their text in one arm, and it is the lying one only where they are wider.
    if matches!(name, "corner" | "plus") {
        let from = if wide > high { 0 } else { 4 };
        return Some([0, 1, 2, 3].map(|side| f64::from(empty[from + side]) / 100.0));
    }
    Some([0, 1, 2, 3].map(|side| {
        let [lying, standing] = [side, side + 4].map(|at| f64::from(empty[at]) / 100.0);
        // Where the side is the shorter one, and where it is the longer of ten and seven.
        let (short, long, side) = match side % 2 {
            0 => (standing, lying, wide),
            _ => (lying, standing, high),
        };
        let share = short + (long - short) * (1.0 - shorter / side) / 0.3;
        share.clamp(0.0, 1.0)
    }))
}

/// The room in a plain arrow, or `None` for any other outline. Its text stands as high as its
/// shaft, and goes on into the head up to where that is as high.
fn arrow(name: &str, values: Option<&[f64]>, [wide, high]: [f64; 2]) -> Option<Room> {
    let (stands, shorter) = (
        matches!(name, "upArrow" | "downArrow" | "upDownArrow"),
        wide.min(high),
    );
    let long = if stands { high } else { wide };
    if name == "chevron" {
        let point = match values {
            Some([]) => 0.5,
            Some([point]) if *point >= 0.0 && shorter > 0.0 => point / 1e5,
            _ => return Some(None),
        };
        // One with a point as long as half of it has its text all over it.
        let point = Some(point * shorter / long).filter(|point| *point < 0.5);
        let point = point.unwrap_or(0.0);
        return Some(Some([point, 0.0, point, 0.0]));
    }
    // Which of its ends are heads. The back of the notched one is cut out as its head is.
    let heads = match name {
        "rightArrow" | "downArrow" | "stripedRightArrow" => [false, true],
        "leftArrow" | "upArrow" => [true, false],
        "leftRightArrow" | "upDownArrow" | "notchedRightArrow" => [true, true],
        _ => return None,
    };
    let (shaft, head) = match values {
        Some([]) => (0.5, 0.5),
        Some([shaft, head]) if *shaft >= 0.0 && *head >= 0.0 => (shaft / 1e5, head / 1e5),
        _ => return Some(None),
    };
    if shorter <= 0.0 {
        return Some(None);
    }
    let shaft = shaft.min(1.0);
    let longest = match name {
        "leftRightArrow" | "upDownArrow" => 0.5,
        _ => 1.0,
    };
    let head = (head * shorter / long).min(longest);
    let mut ends = heads.map(|is_a_head| if is_a_head { head * shaft } else { 0.0 });
    if name == "stripedRightArrow" {
        ends[0] = shorter / long * 5.0 / 32.0;
    }
    let beside = (1.0 - shaft) / 2.0;
    Some(Some(match stands {
        true => [beside, ends[0], beside, ends[1]],
        false => [ends[0], beside, ends[1], beside],
    }))
}

/// The part of an outline of the file's own that is for text. With none, Word shows no text.
fn read_own(xml: &mut Xml, size: [f64; 2]) -> Read<Room> {
    let mut room = None;
    while let Some(part) = xml.child()? {
        if part.is(Space::Drawing, "rect") {
            let mut sides = [None; 4];
            for (at, (side, name)) in sides.iter_mut().zip(["l", "t", "r", "b"]).enumerate() {
                let place = xml.value(&part, name)?.unwrap_or_default();
                *side = share_of(&place, size[at % 2]);
            }
            room = within(sides);
        }
        xml.skip()?;
    }
    Ok(room)
}

/// How far into a shape a place in it is, as a share of the shape: one Word has a word for, or a
/// length. One the file works out from others is not known.
fn share_of(place: &str, size: f64) -> Option<f64> {
    match place.trim() {
        "l" | "t" | "0" => Some(0.0),
        "hc" | "vc" => Some(0.5),
        "r" | "b" | "w" | "h" => Some(1.0),
        place => number(place).filter(|_| size > 0.0).map(|at| at / size),
    }
}

fn within([left, top, right, bottom]: [Option<f64>; 4]) -> Room {
    Some([left?, top?, 1.0 - right?, 1.0 - bottom?])
}

fn number(text: &str) -> Option<f64> {
    let number: Option<f64> = text.trim().parse().ok();
    number.filter(|number| number.is_finite())
}

/// What the older form says of the outline of a shape, or of a kind of shapes.
#[derive(Clone, Copy, Debug)]
pub struct Old {
    from: [f64; 2],
    whole: [f64; 2],
    pub room: Room,
}

/// The room for text in a shape of the older form, by its element's name: one the file says nothing
/// else of. `kind` is a kind it names and the file does not have, and `round` how round it is.
pub fn older(name: &str, kind: Option<&str>, round: Option<&str>, size: [f64; 2]) -> Room {
    match name {
        "oval" => room_of("ellipse", &[], size),
        "roundrect" => rounded(round, size),
        _ => match kind.and_then(|kind| kind.strip_prefix("_x0000_t")) {
            // Word knows its own kinds by their numbers. These have text all over them.
            None | Some("1" | "20" | "32" | "75" | "136" | "202") => WHOLE,
            Some("2") => room_of("roundRect", &[], size),
            Some("3") => room_of("ellipse", &[], size),
            Some("4") => room_of("diamond", &[], size),
            Some("5") => room_of("triangle", &[], size),
            Some("13") => room_of("rightArrow", &[], size),
            Some(_) => None,
        },
    }
}

/// How round the older form's shape is counts as a part of its shorter side, a half at most.
fn rounded(round: Option<&str>, [wide, high]: [f64; 2]) -> Room {
    let part = |said: &str| match said.strip_suffix('f') {
        Some(parts) => number(parts).map(|parts| parts / 65_536.0),
        None => number(said),
    };
    let round = round.map_or(Some(0.2), part)?.clamp(0.0, 0.5);
    let empty = round * (1.0 - 0.5_f64.sqrt()) * wide.min(high);
    (wide > 0.0 && high > 0.0).then(|| [empty / wide, empty / high, empty / wide, empty / high])
}

impl Old {
    /// Reads what a shape of this kind says of itself.
    pub fn read(xml: &Xml, element: &Element, kind: Option<Old>) -> Read<Old> {
        let mut own = kind.unwrap_or(Old {
            from: [0.0; 2],
            whole: [1_000.0; 2],
            room: WHOLE,
        });
        if xml.value(element, "coordorigin")?.is_some() {
            own.from = old_pair(xml, element, "coordorigin", 0.0)?;
        }
        if xml.value(element, "coordsize")?.is_some() {
            own.whole = old_pair(xml, element, "coordsize", 1_000.0)?;
        }
        Ok(own)
    }

    /// Reads the part of it that says where its text stands. One worked out from other numbers, or
    /// one of several, is not known.
    pub fn read_path(&mut self, xml: &Xml, path: &Element) -> Read<()> {
        if let Some(said) = xml.value(path, "textboxrect")? {
            let mut sides = [None; 4];
            let mut said = said.split(',');
            for (at, side) in sides.iter_mut().enumerate() {
                let (from, whole) = (self.from[at % 2], self.whole[at % 2]);
                let place = said.next().unwrap_or_default();
                *side = number(place).and_then(|at| share_of(&(at - from).to_string(), whole));
            }
            self.room = within(sides).filter(|_| said.next().is_none());
        }
        Ok(())
    }
}
