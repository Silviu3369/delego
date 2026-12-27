//! How the data in a PDF is packed (M10 T10.6). A page whose words do not unpack to the end is a
//! damaged one: the PDF library would show what it had by then, and say nothing.

use super::tokens::{Value, bytes_of_digits, damaged, is_blank};
use crate::{Read, refused};
use delego_domain::reading::Why;
use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

/// The most one piece of data may unpack to.
pub const MAX_ONE: usize = 64 << 20;

/// One step of packing: its name, and what says more about it.
pub struct Step {
    pub name: Vec<u8>,
    pub about: Value,
}

/// Unpacks data in these steps, one after the other.
pub fn unpack(data: &[u8], steps: &[Step]) -> Read<Vec<u8>> {
    let mut data = data.to_vec();
    for step in steps {
        data = undone(&data, step)?.0;
    }
    Ok(data)
}

/// The data before this step of packing, and how many bytes it took.
pub fn undone(data: &[u8], step: &Step) -> Read<(Vec<u8>, usize)> {
    let number = |name: &str, usual: usize| match step.about.dict() {
        Some(about) => match about.get(name.as_bytes()) {
            Value::Nothing => Ok(usual),
            value => value.count().ok_or_else(damaged),
        },
        None => Ok(usual),
    };
    let (unpacked, taken) = match step.name.as_slice() {
        b"FlateDecode" | b"Fl" => inflated(data)?,
        b"LZWDecode" | b"LZW" => of_codes(data, number("EarlyChange", 1)?)?,
        b"ASCIIHexDecode" | b"AHx" => return of_digits(data),
        b"ASCII85Decode" | b"A85" => return of_85(data),
        b"RunLengthDecode" | b"RL" => return of_runs(data),
        _ => return Err(damaged()),
    };
    let rows = Rows {
        letters: number("Colors", 1)?,
        bits: number("BitsPerComponent", 8)?,
        columns: number("Columns", 1)?,
    };
    let unpacked = match number("Predictor", 1)? {
        1 => unpacked,
        2 => rows.told_by_the_left(unpacked)?,
        10..=15 => rows.told_by_their_own(&unpacked)?,
        _ => return Err(damaged()),
    };
    Ok((unpacked, taken))
}

fn room_for(size: usize) -> Read<()> {
    match size > MAX_ONE {
        true => Err(refused(Why::TooLarge)),
        false => Ok(()),
    }
}

/// Up to its own end, where its sum must be right. What stands after that is no part of it.
fn inflated(packed: &[u8]) -> Read<(Vec<u8>, usize)> {
    let flags =
        inflate_flags::TINFL_FLAG_PARSE_ZLIB_HEADER | inflate_flags::TINFL_FLAG_COMPUTE_ADLER32;
    let flags = flags | inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let mut unpacker = Box::<DecompressorOxide>::default();
    let mut out = vec![0; packed.len().saturating_mul(4).clamp(1024, MAX_ONE)];
    let (mut taken, mut made) = (0, 0);
    loop {
        let (status, read, written) =
            decompress(&mut unpacker, &packed[taken..], &mut out, made, flags);
        taken += read;
        made += written;
        match status {
            TINFLStatus::Done => {
                out.truncate(made);
                return Ok((out, taken));
            }
            TINFLStatus::HasMoreOutput => {
                room_for(out.len() + 1)?;
                out.resize((out.len() * 2).min(MAX_ONE), 0);
            }
            _ => return Err(damaged()),
        }
    }
}

/// Codes of nine to twelve bits, each for letters that came before.
fn of_codes(packed: &[u8], early: usize) -> Read<(Vec<u8>, usize)> {
    const EMPTIES: usize = 256;
    const ENDS: usize = 257;
    let mut out: Vec<u8> = Vec::new();
    // Where in `out` the letters of each code above those stand.
    let mut known: Vec<(usize, usize)> = Vec::new();
    let mut before: Option<(usize, usize)> = None;
    let (mut held, mut bits, mut taken, mut width) = (0_u32, 0, 0, 9);
    loop {
        while bits < width {
            held = held << 8 | u32::from(*packed.get(taken).ok_or_else(damaged)?);
            taken += 1;
            bits += 8;
        }
        bits -= width;
        let code = (held >> bits) as usize & ((1 << width) - 1);
        held &= (1 << bits) - 1;
        if code == ENDS {
            return Ok((out, taken));
        }
        if code == EMPTIES {
            known.clear();
            (before, width) = (None, 9);
            continue;
        }
        let from = out.len();
        match (code, before) {
            (0..=255, _) => out.push(code as u8),
            (_, Some((start, len))) if code == ENDS + 1 + known.len() => {
                out.extend_from_within(start..start + len);
                out.push(out[start]);
            }
            _ => {
                let place = known.get(code - ENDS - 1).ok_or_else(damaged)?;
                out.extend_from_within(place.0..place.0 + place.1);
            }
        }
        room_for(out.len())?;
        // What came before and the first letter of this is known from now on.
        if let Some((start, len)) = before
            && known.len() < 4096 - ENDS - 1
        {
            known.push((start, len + 1));
        }
        before = Some((from, out.len() - from));
        width = match ENDS + 1 + known.len() + early {
            0..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
    }
}

fn of_digits(packed: &[u8]) -> Read<(Vec<u8>, usize)> {
    let end = packed.iter().position(|byte| *byte == b'>');
    let end = end.ok_or_else(damaged)?;
    let bytes = bytes_of_digits(&packed[..end]).ok_or_else(damaged)?;
    Ok((bytes, end + 1))
}

/// Five letters for four bytes.
fn of_85(packed: &[u8]) -> Read<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let mut five: Vec<u8> = Vec::with_capacity(5);
    let mut at = 0;
    loop {
        let byte = *packed.get(at).ok_or_else(damaged)?;
        at += 1;
        match byte {
            b'!'..=b'u' => five.push(byte - b'!'),
            b'z' if five.is_empty() => out.extend([0; 4]),
            b'~' if packed.get(at) == Some(&b'>') => {
                at += 1;
                break;
            }
            byte if is_blank(byte) => {}
            _ => return Err(damaged()),
        }
        if five.len() == 5 {
            out.extend(four_of(&five)?);
            five.clear();
        }
    }
    match five.len() {
        0 => {}
        1 => return Err(damaged()),
        letters => {
            five.resize(5, 84);
            out.extend(&four_of(&five)?[..letters - 1]);
        }
    }
    room_for(out.len())?;
    Ok((out, at))
}

fn four_of(five: &[u8]) -> Read<[u8; 4]> {
    let number = five
        .iter()
        .fold(0_u64, |number, digit| number * 85 + u64::from(*digit));
    let number = u32::try_from(number).map_err(|_| damaged())?;
    Ok(number.to_be_bytes())
}

/// A count, and then that many bytes, or one byte so many times.
fn of_runs(packed: &[u8]) -> Read<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let count = usize::from(*packed.get(at).ok_or_else(damaged)?);
        at += 1;
        match count {
            128 => return Ok((out, at)),
            0..128 => {
                let some = packed.get(at..at + count + 1).ok_or_else(damaged)?;
                out.extend(some);
                at += count + 1;
            }
            _ => {
                let byte = *packed.get(at).ok_or_else(damaged)?;
                out.extend(std::iter::repeat_n(byte, 257 - count));
                at += 1;
            }
        }
        room_for(out.len())?;
    }
}

/// Data in rows, each told by how it differs from what is beside it.
struct Rows {
    letters: usize,
    bits: usize,
    columns: usize,
}

impl Rows {
    /// How many bytes a row has, and how many one place in it.
    fn sizes(&self) -> Read<(usize, usize)> {
        let is_known = matches!(self.bits, 1 | 2 | 4 | 8 | 16);
        let is_known = is_known && (1..=32).contains(&self.letters);
        let place = self.letters * self.bits;
        let row = place.checked_mul(self.columns).filter(|_| is_known);
        let row = row.ok_or_else(damaged)?.div_ceil(8);
        match (1..=MAX_ONE).contains(&row) {
            true => Ok((row, place.div_ceil(8))),
            false => Err(damaged()),
        }
    }

    /// Each byte is told by the one to its left.
    fn told_by_the_left(&self, mut data: Vec<u8>) -> Read<Vec<u8>> {
        let (row, place) = self.sizes()?;
        if self.bits != 8 || !data.len().is_multiple_of(row) {
            return Err(damaged());
        }
        for row in data.chunks_mut(row) {
            for at in place..row.len() {
                row[at] = row[at].wrapping_add(row[at - place]);
            }
        }
        Ok(data)
    }

    /// Each row begins with how it is told, as in a PNG.
    fn told_by_their_own(&self, data: &[u8]) -> Read<Vec<u8>> {
        let (row, place) = self.sizes()?;
        if !data.len().is_multiple_of(row + 1) {
            return Err(damaged());
        }
        let mut out: Vec<u8> = Vec::with_capacity(data.len());
        let mut above = vec![0; row];
        for told in data.chunks(row + 1) {
            let mut own = told[1..].to_vec();
            for at in 0..row {
                let left = |row: &[u8]| at.checked_sub(place).map_or(0, |at| row[at]);
                let (a, b, c) = (left(&own), above[at], left(&above));
                let add = match told[0] {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => a.midpoint(b),
                    4 => nearest(a, b, c),
                    _ => return Err(damaged()),
                };
                own[at] = own[at].wrapping_add(add);
            }
            out.extend(&own);
            above = own;
        }
        Ok(out)
    }
}

/// Of the bytes to the left, above, and above that to the left, the one nearest to their sum.
fn nearest(left: u8, above: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, above, corner].map(i16::from);
    let sum = a + b - c;
    let [to_a, to_b, to_c] = [a, b, c].map(|byte| (sum - byte).abs());
    if to_a <= to_b && to_a <= to_c {
        left
    } else if to_b <= to_c {
        above
    } else {
        corner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::compress_to_vec_zlib;

    fn step(name: &str) -> Step {
        Step {
            name: name.as_bytes().to_vec(),
            about: Value::Nothing,
        }
    }

    #[test]
    fn data_unpacks_whole_or_not_at_all() {
        let words = b"-----A---B-----A---B".repeat(300);
        let packed = compress_to_vec_zlib(&words, 9);
        let flate = step("FlateDecode");
        let unpacked = undone(&packed, &flate).expect("unpacked");
        assert!(unpacked == (words, packed.len()));
        let with_more = [packed.as_slice(), b"\r\nmore"].concat();
        assert_eq!(
            undone(&with_more, &flate).expect("unpacked").1,
            packed.len()
        );
        for cut in 0..packed.len() {
            assert!(undone(&packed[..cut], &flate).is_err(), "{cut}");
        }
    }

    /// The example of the format's own description, and the first codes that take ten bits.
    #[test]
    fn codes_grow_as_what_is_known_does() {
        let packed = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
        let unpacked = undone(&packed, &step("LZW")).expect("unpacked");
        assert_eq!(unpacked, (b"-----A---B".to_vec(), 9));
        assert!(undone(&packed[..8], &step("LZW")).is_err());
        for early in [0, 1] {
            let words: Vec<u8> = (0..3000_u32).map(|n| (n * n / 7) as u8).collect();
            let packed = in_codes(&words, early);
            let about = Value::Dict(
                crate::pdf::tokens::Cut::objects(format!("<</EarlyChange {early}>>").as_bytes(), 0)
                    .value()
                    .expect("a dictionary")
                    .dict()
                    .expect("a dictionary")
                    .clone(),
            );
            let name = b"LZWDecode".to_vec();
            let unpacked = undone(&packed, &Step { name, about }).expect("unpacked");
            assert!(unpacked.0 == words, "early {early}");
        }
    }

    /// Packs so, with every code the longest known one.
    fn in_codes(words: &[u8], early: usize) -> Vec<u8> {
        let mut known: std::collections::HashMap<Vec<u8>, usize> =
            (0..=255_u8).map(|n| (vec![n], usize::from(n))).collect();
        let mut bits: Vec<bool> = Vec::new();
        let mut next = 258;
        let mut put = |code: usize, next: usize| {
            let width = match next + early {
                0..=512 => 9,
                513..=1024 => 10,
                1025..=2048 => 11,
                _ => 12,
            };
            bits.extend((0..width).rev().map(|bit| code >> bit & 1 == 1));
        };
        put(256, 0);
        let mut some: Vec<u8> = Vec::new();
        for byte in words {
            let more = [some.as_slice(), &[*byte]].concat();
            if known.contains_key(&more) {
                some = more;
                continue;
            }
            put(known[&some], next);
            if next < 4096 {
                known.insert(more, next);
                next += 1;
            }
            some = vec![*byte];
        }
        put(known[&some], next);
        put(257, next + 1);
        let byte =
            |bits: &[bool]| (0..8).fold(0, |b, n| b << 1 | u8::from(bits.get(n) == Some(&true)));
        bits.chunks(8).map(byte).collect()
    }
}
