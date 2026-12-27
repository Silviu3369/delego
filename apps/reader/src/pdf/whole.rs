//! Whether what a page's instructions name is as the format says (M10 T10.6).
//!
//! A program that cannot carry out an instruction stops drawing the page there, and the PDF library
//! goes on to the next one: one line hides a sentence from every person, and the sentence is read.
//! Each program stops at other faults, and none says which. So nothing is taken here but what the
//! format describes: numbers where it has numbers and as many as it has, names it knows, and all
//! that a colour, a state, a pattern or a mask is made of.

use super::frame::File;
use super::functions::all_numbers;
use super::spaces::{Kind, Space, Spaces};
use super::tokens::{Dict, Id, Stream, Value, damaged};
use super::unreadable;
use super::walk::numbers;
use crate::Read;
use std::collections::HashSet;
use std::rc::Rc;

/// The largest whole number that programs take, and as far below nothing.
const LARGEST: f64 = 2_147_483_647.0;
/// What the library takes for no step from one small drawing to the next.
const SMALLEST_STEP: f64 = 1.0 / 256.0;

/// What a stream's names stand for, by their kind.
const KINDS: [&str; 7] = [
    "ColorSpace",
    "ExtGState",
    "Font",
    "Pattern",
    "Properties",
    "Shading",
    "XObject",
];

#[derive(Default)]
pub struct Whole {
    pub spaces: Spaces,
    /// States, patterns and shadings that were gone through.
    known: HashSet<Id>,
}

fn is_so(is_so: bool) -> Read<()> {
    is_so.then_some(()).ok_or_else(damaged)
}

/// The numbers of an instruction that shows no text. The library takes any.
pub fn instruction(word: &[u8], operands: &[Value]) -> Read<()> {
    is_so(operands.iter().all(is_kept))?;
    let number = operands.first().and_then(Value::number).unwrap_or(0.0);
    match word {
        b"J" | b"j" => is_so(operands[0].whole().is_some_and(|kind| kind <= 2)),
        b"Tr" => is_so(operands[0].whole().is_some_and(|mode| mode < 8)),
        b"w" | b"i" => is_so(number >= 0.0),
        b"M" => is_so(number >= 1.0),
        b"d" => dashes(operands[0].list().unwrap_or_default()),
        _ => Ok(()),
    }
}

/// Whether programs take a number that is as large.
fn is_kept(value: &Value) -> bool {
    match value {
        Value::Number(number) => (-LARGEST - 1.0..=LARGEST).contains(number),
        _ => true,
    }
}

/// How long the dashes of a line are, and the gaps between them.
fn dashes(dashes: &[Value]) -> Read<()> {
    is_so(dashes.iter().all(is_kept))?;
    let dashes: Option<Vec<f64>> = dashes.iter().map(Value::number).collect();
    let dashes = dashes.ok_or_else(damaged)?;
    let are_long = dashes.iter().all(|dash| *dash >= 0.0) && dashes.iter().any(|dash| *dash > 0.0);
    is_so(dashes.is_empty() || are_long)
}

fn numbers_of(operands: &[Value]) -> Read<Vec<f64>> {
    let numbers = operands.iter().map(Value::number);
    numbers.collect::<Option<_>>().ok_or_else(damaged)
}

/// Either of the two names a picture between instructions may use, the long one or the short.
fn either(file: &File, dict: &Dict, long: &str, short: &str) -> Read<Value> {
    match file.get(dict, long)? {
        Value::Nothing => file.get(dict, short),
        value => Ok(value),
    }
}

fn is_truth(value: &Value) -> bool {
    matches!(value, Value::Truth(_))
}

/// How something stands on the page, when that is said: six numbers.
fn stands(file: &File, dict: &Dict) -> Read<()> {
    match file.get(dict, "Matrix")? {
        Value::Nothing => Ok(()),
        matrix => numbers::<6>(file, &matrix).map(|_| ()),
    }
}

/// So many bits, of those the format has.
fn bits(file: &File, dict: &Dict, name: &str, of: &[usize]) -> Read<()> {
    let bits = file.get(dict, name)?.whole();
    is_so(bits.is_some_and(|bits| of.contains(&bits)))
}

impl Whole {
    /// What a stream's instructions may name.
    pub fn names(&mut self, file: &File, names: &Dict) -> Read<()> {
        for kind in KINDS {
            let kind = file.get(names, kind)?;
            is_so(matches!(kind, Value::Nothing | Value::Dict(_)))?;
        }
        match file.get(names, "ColorSpace")?.dict() {
            Some(spaces) => self.spaces.defaults(file, spaces),
            None => Ok(()),
        }
    }

    /// The numbers of a colour. In a list of colours it is the number of one of them.
    pub fn colour(&mut self, file: &File, space: Space, operands: &[Value]) -> Read<()> {
        let is_one = match (space.kind, operands) {
            (Kind::Pattern, _) => false,
            (Kind::Listed(last), [nth]) => nth.whole().is_some_and(|nth| nth <= last),
            (_, operands) => operands.len() == space.parts,
        };
        is_so(is_one)?;
        self.spaces.is_sure(file, space, &numbers_of(operands)?)
    }

    /// Whether this was gone through before. If not, it is about to be.
    fn is_known(&mut self, value: &Value) -> bool {
        match value {
            Value::Link(id) => !self.known.insert(*id),
            _ => false,
        }
    }

    /// The state that is set by name, except for the mask in it: `mask`.
    pub fn state(&mut self, file: &File, state: &Value) -> Read<()> {
        if self.is_known(state) {
            return Ok(());
        }
        let Value::Dict(state) = file.at(state)? else {
            return Err(damaged());
        };
        for (name, value) in state.entries() {
            self.spaces.functions.spend(1)?;
            let value = file.at(value)?;
            let number = value.number();
            let is_whole = match name {
                b"LW" => number.is_some_and(|wide| wide >= 0.0),
                b"LC" | b"LJ" => value.whole().is_some_and(|kind| kind <= 2),
                b"ML" => number.is_some_and(|most| most >= 1.0),
                b"CA" | b"ca" | b"FL" | b"SM" | b"OPM" => number.is_some(),
                b"RI" => value.name().is_some(),
                b"OP" | b"op" | b"SA" | b"AIS" | b"TK" => is_truth(&value),
                b"BM" => match value.list() {
                    Some(list) => list.first().is_some_and(|name| name.name().is_some()),
                    None => value.name().is_some(),
                },
                b"D" => {
                    let list = value.list().unwrap_or_default();
                    let [own, begins] = list else {
                        return Err(damaged());
                    };
                    let own = file.at(own)?;
                    dashes(own.list().ok_or_else(damaged)?)?;
                    file.at(begins)?.number().is_some()
                }
                b"TR" | b"TR2" => {
                    let each = value.list().map_or(vec![value.clone()], <[Value]>::to_vec);
                    for one in &each {
                        self.transfer(file, one)?;
                    }
                    matches!(each.len(), 1 | 4)
                }
                _ => true,
            };
            is_so(is_whole)?;
        }
        Ok(())
    }

    /// A function from one number to another, or the name of one that changes nothing.
    fn transfer(&mut self, file: &File, value: &Value) -> Read<()> {
        if let Some(name) = file.at(value)?.name() {
            return is_so(matches!(name, b"Identity" | b"Default"));
        }
        let functions = &mut self.spaces.functions;
        let own = functions.of(file, value)?;
        is_so(own.takes.len() == 1 && own.gives.len() == 1 && !own.has_gap)?;
        // Where it jumps, a program shows what another one hides.
        match functions.is_steady(file, value)? {
            true => Ok(()),
            false => Err(unreadable()),
        }
    }

    /// The mask of a state, and the drawing it is made of. `None` when it has none.
    pub fn mask(&mut self, file: &File, state: &Dict) -> Read<Option<Rc<Stream>>> {
        // One that is said to be nothing is a fault too.
        if state.entries().all(|(name, _)| name != b"SMask") {
            return Ok(None);
        }
        let mask = file.get(state, "SMask")?;
        let mask = match &mask {
            Value::Name(name) if **name == *b"None" => return Ok(None),
            Value::Dict(mask) => mask,
            _ => return Err(damaged()),
        };
        let Value::Stream(drawn) = file.get(mask, "G")? else {
            return Err(damaged());
        };
        let is_by_light = match file.get(mask, "S")?.name() {
            Some(b"Alpha") => false,
            Some(b"Luminosity") => true,
            _ => return Err(damaged()),
        };
        // Of the form of a mask programs want more than of another one.
        let [left, low, right, high] = numbers::<4>(file, &file.get(&drawn.dict, "BBox")?)?;
        is_so(left != right && low != high)?;
        stands(file, &drawn.dict)?;
        let kind = file.get(&drawn.dict, "FormType")?;
        is_so(kind.is_nothing() || kind.whole() == Some(1))?;
        let space = self.group(file, &drawn.dict)?;
        is_so(!file.get(&drawn.dict, "Group")?.is_nothing())?;
        is_so(space.is_some() || !is_by_light)?;
        let ground = file.get(mask, "BC")?;
        if !ground.is_nothing() {
            let ground = all_numbers(file, &ground)?;
            is_so(space.is_some_and(|space| space.parts == ground.len()))?;
        }
        let transfer = mask.get(b"TR");
        if !transfer.is_nothing() {
            self.transfer(file, transfer)?;
        }
        Ok(Some(drawn))
    }

    /// The group that a page or a form is drawn as, and the space of its colours.
    pub fn group(&mut self, file: &File, dict: &Dict) -> Read<Option<Space>> {
        let group = match file.get(dict, "Group")? {
            Value::Nothing => return Ok(None),
            Value::Dict(group) => group,
            _ => return Err(damaged()),
        };
        is_so(file.get(&group, "S")?.name() == Some(b"Transparency"))?;
        for name in ["I", "K"] {
            let value = file.get(&group, name)?;
            is_so(value.is_nothing() || is_truth(&value))?;
        }
        let space = group.get(b"CS");
        if space.is_nothing() {
            return Ok(None);
        }
        let space = self.spaces.of(file, space)?;
        is_so(space.kind == Kind::Plain)?;
        Ok(Some(space))
    }

    /// A pattern, in the space it is used in and with the numbers it is coloured by. Gives the
    /// drawing it is made of.
    pub fn pattern(
        &mut self,
        file: &File,
        pattern: &Value,
        space: Space,
        numbers: &[Value],
    ) -> Read<Option<Rc<Stream>>> {
        is_so(space.kind == Kind::Pattern)?;
        let numbers = numbers_of(numbers)?;
        let is_known = self.is_known(pattern);
        let own = file.at(pattern)?;
        let dict = own.dict().ok_or_else(damaged)?;
        let kind = file.get(dict, "PatternType")?.whole();
        match (kind, &own) {
            (Some(1), Value::Stream(drawn)) => {
                let paint = file.get(dict, "PaintType")?.whole();
                let parts = match paint {
                    Some(1) => 0,
                    // Coloured by who uses it.
                    Some(2) if space.parts > 0 => space.parts,
                    _ => return Err(damaged()),
                };
                is_so(numbers.len() == parts)?;
                if parts > 0 {
                    self.spaces.is_sure(file, space, &numbers)?;
                }
                if !is_known {
                    tiles(file, dict)?;
                }
                Ok(Some(drawn.clone()))
            }
            (Some(2), Value::Dict(dict)) => {
                is_so(numbers.is_empty())?;
                if !is_known {
                    stands(file, dict)?;
                    self.shading(file, dict.get(b"Shading"))?;
                    let state = dict.get(b"ExtGState");
                    if !state.is_nothing() {
                        self.state(file, state)?;
                    }
                }
                Ok(None)
            }
            _ => Err(damaged()),
        }
    }

    /// Colours that go over into one another.
    pub fn shading(&mut self, file: &File, shading: &Value) -> Read<()> {
        if self.is_known(shading) {
            return Ok(());
        }
        let own = file.at(shading)?;
        let dict = own.dict().ok_or_else(damaged)?;
        let kind = file.get(dict, "ShadingType")?.whole().ok_or_else(damaged)?;
        // The kinds from the fourth on have their places in their data.
        is_so((1..=7).contains(&kind) && matches!(own, Value::Stream(_)) == (kind >= 4))?;
        let space = self.spaces.of(file, dict.get(b"ColorSpace"))?;
        is_so(space.kind != Kind::Pattern)?;
        let ground = file.get(dict, "Background")?;
        if !ground.is_nothing() {
            is_so(all_numbers(file, &ground)?.len() == space.parts)?;
        }
        let edge = file.get(dict, "BBox")?;
        if !edge.is_nothing() {
            numbers::<4>(file, &edge)?;
        }
        let smooth = file.get(dict, "AntiAlias")?;
        is_so(smooth.is_nothing() || is_truth(&smooth))?;
        let takes = if kind == 1 { 2 } else { 1 };
        let has_function = self.mixes(file, dict.get(b"Function"), takes, space)?;
        is_so(has_function || kind >= 4)?;
        let domain = file.get(dict, "Domain")?;
        if !domain.is_nothing() {
            let domain = all_numbers(file, &domain)?;
            let (pairs, rest) = domain.as_chunks::<2>();
            let is_whole = pairs.len() == takes && rest.is_empty();
            is_so(is_whole && pairs.iter().all(|[from, to]| from <= to))?;
        }
        match kind {
            1 => stands(file, dict),
            2 => numbers::<4>(file, &file.get(dict, "Coords")?).and(goes_on(file, dict)),
            3 => {
                let [_, _, one, _, _, other] = numbers::<6>(file, &file.get(dict, "Coords")?)?;
                is_so(one >= 0.0 && other >= 0.0)?;
                goes_on(file, dict)
            }
            _ => {
                let parts = if has_function { 1 } else { space.parts };
                let of = [1, 2, 4, 8, 12, 16, 24, 32];
                bits(file, dict, "BitsPerCoordinate", &of)?;
                bits(file, dict, "BitsPerComponent", &of[..6])?;
                match kind {
                    5 => {
                        let row = file.get(dict, "VerticesPerRow")?.whole();
                        is_so(row.is_some_and(|row| row >= 2))?;
                    }
                    _ => bits(file, dict, "BitsPerFlag", &[2, 4, 8])?,
                }
                let decode = all_numbers(file, &file.get(dict, "Decode")?)?;
                is_so(decode.len() == 4 + 2 * parts)
            }
        }
    }

    /// The functions that say the colours of a shading: one for all of a colour, or one for each
    /// part of it. Whether there are any.
    fn mixes(&mut self, file: &File, value: &Value, takes: usize, space: Space) -> Read<bool> {
        let functions = match file.at(value)? {
            Value::Nothing => return Ok(false),
            Value::List(list) => list.to_vec(),
            _ => vec![value.clone()],
        };
        let mut parts = 0;
        for function in &functions {
            let function = self.spaces.functions.of(file, function)?;
            is_so(function.takes.len() == takes)?;
            is_so(functions.len() == 1 || function.gives.len() == 1)?;
            parts += function.gives.len();
        }
        is_so(parts == space.parts && !matches!(space.kind, Kind::Listed(_)))?;
        Ok(true)
    }

    /// The colours of a picture that stands between instructions.
    pub fn picture(&mut self, file: &File, dict: &Dict, names: &Dict) -> Read<()> {
        let of = |long: &str, short: &str| either(file, dict, long, short);
        let mask = of("ImageMask", "IM")?;
        is_so(mask.is_nothing() || is_truth(&mask))?;
        let smooth = of("Interpolate", "I")?;
        is_so(smooth.is_nothing() || is_truth(&smooth))?;
        let bits = of("BitsPerComponent", "BPC")?;
        let parts = match mask {
            Value::Truth(true) => 1,
            _ => {
                let bits = bits.count();
                is_so(bits.is_some_and(|bits| matches!(bits, 1 | 2 | 4 | 8 | 16)))?;
                self.space_of_picture(file, &of("ColorSpace", "CS")?, names)?
                    .parts
            }
        };
        let decode = of("Decode", "D")?;
        if !decode.is_nothing() {
            is_so(all_numbers(file, &decode)?.len() == 2 * parts)?;
        }
        Ok(())
    }

    /// The space of its colours, for which such a picture has names of its own.
    fn space_of_picture(&mut self, file: &File, space: &Value, names: &Dict) -> Read<Space> {
        let long = |name: &[u8]| match name {
            b"G" => &b"DeviceGray"[..],
            b"RGB" => b"DeviceRGB",
            b"CMYK" => b"DeviceCMYK",
            b"I" => b"Indexed",
            _ => b"",
        };
        let written = |value: &Value| match value {
            Value::Name(name) if !long(name).is_empty() => Value::Name(long(name).into()),
            value => value.clone(),
        };
        let space = match written(space) {
            Value::Name(name) => self.spaces.named(file, &name, names)?,
            Value::List(list) => {
                let list = list.iter().map(written).collect();
                self.spaces.of(file, &Value::List(list))?
            }
            _ => return Err(damaged()),
        };
        is_so(space.kind != Kind::Pattern)?;
        Ok(space)
    }
}

/// Whether colours go on beyond where they begin and end.
fn goes_on(file: &File, dict: &Dict) -> Read<()> {
    let extend = file.get(dict, "Extend")?;
    if extend.is_nothing() {
        return Ok(());
    }
    let extend = extend.list().ok_or_else(damaged)?;
    let extend = extend.iter().map(|one| Ok(is_truth(&file.at(one)?)));
    let extend = extend.collect::<Read<Vec<bool>>>()?;
    is_so(extend == [true, true])
}

/// A drawing that is drawn over and over, one beside the other.
fn tiles(file: &File, dict: &Dict) -> Read<()> {
    let kind = file.get(dict, "TilingType")?.whole();
    is_so(kind.is_some_and(|kind| (1..=3).contains(&kind)))?;
    let [left, low, right, high] = numbers::<4>(file, &file.get(dict, "BBox")?)?;
    is_so(left != right && low != high)?;
    // Some programs keep numbers in half as many bytes, and have no room between these then.
    if left as f32 == right as f32 || low as f32 == high as f32 {
        return Err(unreadable());
    }
    for step in ["XStep", "YStep"] {
        let step = file.get(dict, step)?.number().unwrap_or(0.0);
        is_so(step != 0.0)?;
        // The library draws nothing for a smaller one, however large it is on the page.
        if f64::from(step as f32).abs() <= SMALLEST_STEP {
            return Err(unreadable());
        }
    }
    let names = file.get(dict, "Resources")?;
    is_so(matches!(names, Value::Nothing | Value::Dict(_)))?;
    stands(file, dict)
}
