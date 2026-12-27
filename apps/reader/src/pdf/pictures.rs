//! Pictures that stand between a page's instructions (M10 T10.6). Nothing says where their data
//! ends but its size, so a program that counts otherwise reads words out of a picture, or none
//! where some are.

use super::frame::File;
use super::layers::part_of;
use super::tokens::{Cut, Dict, Value, damaged};
use super::unpack::undone;
use crate::Read;
use std::rc::Rc;

/// A picture between instructions: how many bytes its data has, with the blanks after it.
pub struct Inside {
    pub size: usize,
}

/// Either of the two names a picture may use, the long one or the short.
fn either(file: &File, dict: &Dict, long: &str, short: &str) -> Read<Value> {
    match file.get(dict, long)? {
        Value::Nothing => file.get(dict, short),
        value => Ok(value),
    }
}

/// How many dots a picture has in a row, and how many rows.
pub fn size_of(file: &File, dict: &Dict) -> Read<(usize, usize)> {
    let width = either(file, dict, "Width", "W")?.count();
    let height = either(file, dict, "Height", "H")?.count();
    let size = width
        .zip(height)
        .filter(|(width, height)| *width > 0 && *height > 0);
    size.ok_or_else(damaged)
}

/// Goes past a picture, from after its `BI` to after its `EI`. Gives what is said about it too.
pub fn inside(file: &File, cut: &mut Cut, data: &[u8], names: &Dict) -> Read<(Rc<Dict>, Inside)> {
    let dict = cut.picture_dict()?;
    let begins = cut.at;
    let rest = data.get(begins..).ok_or_else(damaged)?;
    let steps = file.steps(&dict)?;
    let size = match steps.first() {
        None => plain_size(file, &dict, names)?,
        Some(step) if matches!(&*step.name, b"DCTDecode" | b"DCT") => end_of_photograph(rest)?,
        // A fax. Where it ends is only known by who unpacks it.
        Some(step) if matches!(&*step.name, b"CCITTFaxDecode" | b"CCF") => return Err(damaged()),
        Some(step) => undone(rest, step)?.1,
    };
    cut.at = begins + size;
    if !cut.takes(b"EI") {
        return Err(damaged());
    }
    let size = cut.at - 2 - begins;
    Ok((dict, Inside { size }))
}

/// How many bytes a photograph has: parts that each say how long they are, and after some of them
/// its dots, which go on to the next part.
fn end_of_photograph(data: &[u8]) -> Read<usize> {
    const BEGINS: u8 = 0xD8;
    const ENDS: u8 = 0xD9;
    const DOTS: u8 = 0xDA;
    // Marks among the dots.
    let is_inside = |mark: u8| matches!(mark, 0 | 0xD0..=0xD7);
    let two = |at: usize| Some((*data.get(at)?, *data.get(at + 1)?));
    if two(0) != Some((0xFF, BEGINS)) {
        return Err(damaged());
    }
    let mut at = 2;
    loop {
        let (0xFF, mark) = two(at).ok_or_else(damaged)? else {
            return Err(damaged());
        };
        match mark {
            ENDS => return Ok(at + 2),
            // A mark may stand after more than one of these.
            0xFF => {
                at += 1;
                continue;
            }
            1 | BEGINS => return Err(damaged()),
            mark if is_inside(mark) => return Err(damaged()),
            _ => {}
        }
        let (high, low) = two(at + 2).ok_or_else(damaged)?;
        let size = usize::from(high) << 8 | usize::from(low);
        at += 2 + size.max(2);
        if mark == DOTS {
            let rest = data.get(at..).ok_or_else(damaged)?;
            let next = rest
                .windows(2)
                .position(|two| two[0] == 0xFF && !is_inside(two[1]));
            at += next.ok_or_else(damaged)?;
        }
    }
}

/// How many bytes a picture has that is not packed.
fn plain_size(file: &File, dict: &Dict, names: &Dict) -> Read<usize> {
    let (width, height) = size_of(file, dict)?;
    let is_mask = is_mask(file, dict)?;
    let (colours, bits) = match is_mask {
        true => (1, 1),
        false => (
            colours_of(file, &either(file, dict, "ColorSpace", "CS")?, names)?,
            either(file, dict, "BitsPerComponent", "BPC")?
                .count()
                .ok_or_else(damaged)?,
        ),
    };
    let row = width
        .checked_mul(colours * bits.min(16))
        .map(|bits| bits.div_ceil(8));
    row.and_then(|row| row.checked_mul(height))
        .ok_or_else(damaged)
}

/// How many numbers say one colour of a kind that has a name in the format itself.
fn by_name(name: &[u8]) -> Option<usize> {
    match name {
        b"DeviceGray" | b"G" | b"CalGray" | b"Indexed" | b"I" | b"Separation" => Some(1),
        b"DeviceRGB" | b"RGB" | b"CalRGB" | b"Lab" => Some(3),
        b"DeviceCMYK" | b"CMYK" => Some(4),
        _ => None,
    }
}

/// Whether the colours of a picture have a name that something around it gives them.
pub fn names_colours(file: &File, dict: &Dict) -> Read<bool> {
    let kind = either(file, dict, "ColorSpace", "CS")?;
    Ok(kind.name().is_some_and(|name| by_name(name).is_none()))
}

/// Whether a picture is only a shape, in the colour of what draws it.
pub fn is_mask(file: &File, dict: &Dict) -> Read<bool> {
    Ok(matches!(
        either(file, dict, "ImageMask", "IM")?,
        Value::Truth(true)
    ))
}

/// How many numbers say one colour.
fn colours_of(file: &File, kind: &Value, names: &Dict) -> Read<usize> {
    let kind = match kind.name() {
        Some(name) => match by_name(name) {
            Some(colours) => return Ok(colours),
            None => file.at(part_of(file, names, "ColorSpace")?.get(name))?,
        },
        None => kind.clone(),
    };
    if let Some(name) = kind.name() {
        return by_name(name).ok_or_else(damaged);
    }
    let list = kind.list().ok_or_else(damaged)?;
    let name = list.first().and_then(Value::name).ok_or_else(damaged)?;
    let more = file.at(list.get(1).unwrap_or(&Value::Nothing))?;
    let colours = match name {
        b"ICCBased" => file.get(more.dict().ok_or_else(damaged)?, "N")?.count(),
        b"DeviceN" => more.list().map(<[Value]>::len),
        name => by_name(name),
    };
    colours
        .filter(|colours| (1..=32).contains(colours))
        .ok_or_else(damaged)
}
