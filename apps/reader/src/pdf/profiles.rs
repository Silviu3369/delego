//! The colour profiles a page's colours may be of (M10 T10.6).
//!
//! A profile says which colour each number is, so one made to deceive makes black letters white, in
//! some programs only: each takes another part of the profile, and one that finds a fault shows
//! white, or stops there. So a profile is only taken when each part a program could use is one of
//! the usual kinds, and says about as dark a colour as its numbers do. The format of profiles is
//! ICC.1.

/// At how many places a curve is looked at.
const PLACES: usize = 33;

/// How light a colour may be at most that is as dark as this: from 0 for a light one to 1.
fn lightest(dark: f64) -> f64 {
    1.02 - 0.25 * dark
}

/// How light a colour must be at least that is as dark as this. A light ground that some programs
/// show black hides black letters.
fn darkest(dark: f64) -> f64 {
    (0.8 - 1.3 * dark).max(0.64 * (1.0 - dark)) - 0.05
}

/// How light a colour looks whose light is so much of the most, from 0 to 1.
fn looks(light: f64) -> f64 {
    match light > 0.008856 {
        true => 1.16 * light.cbrt() - 0.16,
        false => 9.033 * light,
    }
}

/// How dark so much of these inks is, or as little of these lights: of one, three or four.
pub fn darkness(colour: &[f64]) -> f64 {
    match *colour {
        [grey] => 1.0 - grey,
        [red, green, blue] => 1.0 - (0.3 * red + 0.59 * green + 0.11 * blue),
        [cyan, magenta, yellow, black] => {
            (black + 0.3 * cyan + 0.59 * magenta + 0.11 * yellow).min(1.0)
        }
        _ => 0.0,
    }
}

/// Whether the profile is a usual one for colours of so many numbers.
pub fn is_plain(profile: &[u8], parts: usize) -> bool {
    look_at(profile, parts).unwrap_or(false)
}

fn look_at(profile: &[u8], parts: usize) -> Option<bool> {
    let word = |at: usize| profile.get(at..at + 4);
    let (kind, space, colours) = (word(12)?, word(16)?, word(20)?);
    // Some programs show light only as profiles of screens say it, and all else in white.
    let is_usual_kind = matches!(kind, b"mntr" | b"prtr" | b"scnr" | b"spac");
    let is_of_its_kind = match parts {
        1 => space == b"GRAY" && is_usual_kind,
        3 => space == b"RGB " && kind == b"mntr",
        4 => space == b"CMYK" && is_usual_kind,
        _ => false,
    };
    let is_known = matches!(colours, b"XYZ " | b"Lab ");
    if !is_of_its_kind || !is_known || word(36)? != b"acsp" {
        return Some(false);
    }
    let count = whole(profile, 128)?;
    let mut tags = Vec::new();
    for nth in 0..count.min(200) {
        let at = 132 + 12 * nth;
        let (from, size) = (whole(profile, at + 4)?, whole(profile, at + 8)?);
        tags.push((word(at)?, profile.get(from..from.checked_add(size)?)?));
    }
    let tag = |name: &[u8]| {
        let own = tags.iter().find(|(own, _)| *own == name);
        own.map(|(_, data)| *data)
    };
    // Tables of colours. A program that finds one takes it before all else.
    let tables = [b"A2B0", b"A2B1", b"A2B2"].map(|name| tag(name));
    let has_table = tables.iter().any(Option::is_some);
    let newer = [b"D2B0", b"D2B1", b"D2B2", b"D2B3"];
    let are_plain = count <= 200
        && newer.iter().all(|name| tag(*name).is_none())
        && tables
            .into_iter()
            .flatten()
            .all(|table| colours == b"Lab " && is_plain_table(table, parts).unwrap_or(false));
    let has_curve = |name: &[u8]| {
        tag(name)
            .and_then(curve)
            .is_some_and(|curve| is_usual(&curve))
    };
    let has_way = match parts {
        1 => has_curve(b"kTRC"),
        3 if has_table && tag(b"rXYZ").is_none() => true,
        3 => {
            [b"rTRC", b"gTRC", b"bTRC"]
                .iter()
                .all(|name| has_curve(*name))
                && colours == b"XYZ "
                && are_usual_lights([tag(b"rXYZ")?, tag(b"gXYZ")?, tag(b"bXYZ")?])?
        }
        _ => has_table,
    };
    Some(are_plain && has_way)
}

fn whole(data: &[u8], at: usize) -> Option<usize> {
    let four = data.get(at..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_be_bytes(*four)).ok()
}

fn short(data: &[u8], at: usize) -> Option<f64> {
    let two = data.get(at..)?.first_chunk::<2>()?;
    Some(f64::from(u16::from_be_bytes(*two)))
}

/// A number with a sign, and with a part after its point in the last two bytes.
fn fixed(data: &[u8], at: usize) -> Option<f64> {
    let four = data.get(at..)?.first_chunk::<4>()?;
    Some(f64::from(i32::from_be_bytes(*four)) / 65536.0)
}

/// Whether red, green and blue light together are white, each with about its usual part of it.
fn are_usual_lights(lights: [&[u8]; 3]) -> Option<bool> {
    let mut all = [[0.0; 3]; 3];
    for (own, light) in all.iter_mut().zip(lights) {
        if light.get(..4)? != b"XYZ " {
            return Some(false);
        }
        *own = [fixed(light, 8)?, fixed(light, 12)?, fixed(light, 16)?];
    }
    Some(make_white(&all, [0.9642, 1.0, 0.8249]))
}

/// Whether three lights make this white, and none of them is much of it that should not be.
pub fn make_white(lights: &[[f64; 3]; 3], white: [f64; 3]) -> bool {
    let sum = |nth: usize| lights.iter().map(|light| light[nth]).sum::<f64>();
    let is_white = (0..3).all(|nth| (sum(nth) - white[nth]).abs() < 0.05);
    let most = [0.5, 0.9, 0.3];
    let is_usual = |(light, most): (&[f64; 3], f64)| (-0.02..=most).contains(&light[1]);
    is_white && lights.iter().zip(most).all(is_usual)
}

/// Whether values go up from nothing to all of it, and are nowhere much lighter or darker than what
/// they stand for.
pub fn is_usual(curve: &[f64]) -> bool {
    let last = (curve.len() - 1) as f64;
    let (Some(first), Some(end)) = (curve.first(), curve.last()) else {
        return false;
    };
    let goes_up = curve.is_sorted_by(|one, next| *next >= one - 0.002);
    let mut places = curve.iter().enumerate();
    goes_up
        && *first <= 0.05
        && *end >= 0.95
        && places.all(|(nth, value)| {
            let place = nth as f64 / last;
            (darkest(1.0 - place)..=lightest(1.0 - place)).contains(&looks(*value))
        })
}

/// The values of a curve that only raises them, at places that are as far from one another.
pub fn raised(by: f64) -> Vec<f64> {
    let places = (0..PLACES).map(|nth| nth as f64 / (PLACES - 1) as f64);
    places.map(|place| place.powf(by)).collect()
}

/// The values of a curve at places that are as far from one another, from 0 to 1.
fn curve(data: &[u8]) -> Option<Vec<f64>> {
    let places = (0..PLACES).map(|nth| nth as f64 / (PLACES - 1) as f64);
    if data.get(..4)? == b"curv" {
        return match whole(data, 8)? {
            0 => Some(vec![0.0, 1.0]),
            1 => Some(raised(short(data, 12)? / 256.0)),
            count => {
                let data = data.get(12..)?.get(..count.checked_mul(2)?)?;
                let values = data.as_chunks::<2>().0.iter();
                Some(
                    values
                        .map(|two| f64::from(u16::from_be_bytes(*two)) / 65535.0)
                        .collect(),
                )
            }
        };
    }
    if data.get(..4)? != b"para" {
        return None;
    }
    let kind = short(data, 8)? as usize;
    let count = *[1, 3, 4, 5, 7].get(kind)?;
    let mut own = [0.0; 7];
    for (nth, own) in own.iter_mut().enumerate().take(count) {
        *own = fixed(data, 12 + 4 * nth)?;
    }
    let [g, a, b, c, d, e, f] = own;
    // Where the power begins, what is added to it, and what is before it.
    let (a, b, from, more, before) = match kind {
        0 => (1.0, 0.0, 0.0, 0.0, (0.0, 0.0)),
        1 if a != 0.0 => (a, b, -b / a, 0.0, (0.0, 0.0)),
        2 if a != 0.0 => (a, b, -b / a, c, (0.0, c)),
        3 => (a, b, d, 0.0, (c, 0.0)),
        4 => (a, b, d, e, (c, f)),
        _ => return None,
    };
    let value = |place: f64| match place >= from {
        true => (a * place + b).powf(g) + more,
        false => before.0 * place + before.1,
    };
    Some(places.map(value).collect())
}

/// Whether a table of colours says one about as dark as its numbers for each of them. Before it
/// each number goes through a curve, and what it says too.
fn is_plain_table(data: &[u8], parts: usize) -> Option<bool> {
    let [ins, outs, side] = *data.get(8..)?.first_chunk::<3>()?;
    let (ins, side) = (usize::from(ins), usize::from(side));
    let (wide, entries, leaves, begins) = match data.get(..4)? {
        b"mft1" => (1, 256, 256, 48),
        b"mft2" => (2, short(data, 48)? as usize, short(data, 50)? as usize, 52),
        _ => return Some(false),
    };
    if ins != parts || outs != 3 || side < 2 || entries < 2 || leaves < 2 {
        return Some(false);
    }
    let values = data.get(begins..)?;
    let value = |nth: usize| match wide {
        1 => values.get(nth).map(|byte| f64::from(*byte) / 255.0),
        _ => short(values, 2 * nth).map(|two| two / 65535.0),
    };
    let nodes = side.checked_pow(u32::try_from(ins).ok()?)?;
    let first = ins * entries;
    let last = first.checked_add(nodes.checked_mul(3)?)?;
    // After the lightness come two numbers for the colour, with a curve each.
    let size = last.checked_add(3 * leaves)?.checked_mul(wide)?;
    if values.len() < size {
        return Some(false);
    }
    let is_ink = parts == 4;
    let mut curves = Vec::new();
    for own in 0..ins {
        let curve: Option<Vec<f64>> = (0..entries).map(|nth| value(own * entries + nth)).collect();
        let curve = curve?;
        let is_far = |(nth, value): (usize, &f64)| {
            let place = nth as f64 / (entries - 1) as f64;
            // Less ink than is said, or more light; and the other way round.
            match is_ink {
                true => *value < 0.5 * place - 0.05 || *value > place + 0.3,
                false => 1.0 - value < 0.5 * (1.0 - place) - 0.05 || *value < place - 0.3,
            }
        };
        if !curve.is_sorted() || curve.iter().enumerate().any(is_far) {
            return Some(false);
        }
        curves.push(curve);
    }
    let leaf: Option<Vec<f64>> = (0..leaves).map(|nth| value(last + nth)).collect();
    let leaf = leaf?;
    let is_far = |(nth, value): (usize, &f64)| {
        let place = nth as f64 / (leaves - 1) as f64;
        (value - place).abs() > 0.15
    };
    if !leaf.is_sorted() || leaf.iter().enumerate().any(is_far) {
        return Some(false);
    }
    let is_so = |colour: &[f64], light: f64| {
        let dark = darkness(colour);
        (darkest(dark)..=lightest(dark)).contains(&light)
    };
    let mut lights = Vec::with_capacity(nodes);
    for node in 0..nodes {
        lights.push(between(&leaf, value(first + 3 * node)?));
        if !is_so(&nth_colour(node, ins, side), lights[node]) {
            return Some(false);
        }
    }
    // Once more, through the curves too: colours in even steps, up to all of each.
    let steps: usize = if is_ink { 6 } else { 11 };
    let are_so = (0..steps.pow(ins as u32)).all(|nth| {
        let colour = nth_colour(nth, ins, steps);
        let through = colour.iter().zip(&curves);
        let places: Vec<f64> = through
            .map(|(own, curve)| between(curve, *own) * (side - 1) as f64)
            .collect();
        let light = (0..1_usize << ins).map(|corner| {
            let (mut node, mut part) = (0, 1.0);
            for (own, place) in places.iter().enumerate() {
                let is_next = corner >> own & 1 == 1;
                part *= if is_next {
                    place.fract()
                } else {
                    1.0 - place.fract()
                };
                let at = if is_next { place.ceil() } else { place.floor() };
                node = node * side + at as usize;
            }
            part * lights[node]
        });
        is_so(&colour, light.sum())
    });
    Some(are_so)
}

/// One of the colours that have each of their numbers in as many even steps.
fn nth_colour(nth: usize, parts: usize, steps: usize) -> Vec<f64> {
    let mut rest = nth;
    let mut colour = vec![0.0; parts];
    for own in colour.iter_mut().rev() {
        *own = (rest % steps) as f64 / (steps - 1) as f64;
        rest /= steps;
    }
    colour
}

/// The value of a curve at a place from 0 to 1.
fn between(curve: &[f64], place: f64) -> f64 {
    let place = place * (curve.len() - 1) as f64;
    let (low, high) = (curve[place.floor() as usize], curve[place.ceil() as usize]);
    low + (high - low) * place.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(one: f64, other: f64) -> bool {
        (one - other).abs() < 1e-9
    }

    #[test]
    fn a_colour_is_as_dark_as_its_parts_together() {
        for (colour, dark) in [
            (&[0.25][..], 0.75),
            (&[1.0, 0.0, 0.0], 0.7),
            (&[0.0, 1.0, 0.0], 0.41),
            (&[0.0, 0.0, 1.0], 0.89),
            (&[1.0, 0.0, 0.0, 0.0], 0.3),
            (&[0.0, 1.0, 0.0, 0.0], 0.59),
            (&[0.0, 0.0, 1.0, 0.0], 0.11),
            (&[0.0, 0.0, 0.0, 0.4], 0.4),
            (&[1.0, 1.0, 1.0, 1.0], 1.0),
        ] {
            assert!(is_near(darkness(colour), dark), "{colour:?}");
        }
    }

    /// Between what is taken for light and what is taken for dark, no colour may be both.
    #[test]
    fn a_light_colour_may_not_look_dark_nor_a_dark_one_light() {
        for (dark, from, to) in [
            (0.0, 0.75, 1.02),
            (0.1, 0.62, 0.995),
            (0.5, 0.27, 0.895),
            (1.0, -0.05, 0.77),
        ] {
            assert!(is_near(darkest(dark), from), "{dark}: {}", darkest(dark));
            assert!(is_near(lightest(dark), to), "{dark}: {}", lightest(dark));
        }
    }

    #[test]
    fn a_curve_is_looked_at_between_its_places_too() {
        let curve = [0.0, 1.0, 0.5];
        for (place, value) in [
            (0.0, 0.0),
            (0.25, 0.5),
            (0.5, 1.0),
            (0.75, 0.75),
            (1.0, 0.5),
        ] {
            assert!(is_near(between(&curve, place), value), "{place}");
        }
        assert_eq!(nth_colour(5, 2, 3), [0.5, 1.0]);
        assert_eq!(nth_colour(5, 3, 2), [1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_usual_curve_goes_up_and_stays_near_its_place() {
        for (curve, is_so) in [
            (&[0.0, 0.2, 1.0][..], true),
            // A little back, as rounding leaves it, and more than that.
            (&[0.0, 0.2, 0.199, 0.7, 1.0], true),
            (&[0.0, 0.25, 0.2, 0.7, 1.0], false),
            (&[0.04, 0.2, 0.96], true),
            (&[0.06, 0.2, 1.0], false),
            (&[0.0, 0.2, 0.94], false),
            (&[0.0, 0.7, 1.0], true),
            (&[0.0, 0.9, 1.0], false),
            (&[0.0, 0.04, 1.0], false),
        ] {
            assert_eq!(is_usual(curve), is_so, "{curve:?}");
        }
    }
}
