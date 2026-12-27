//! The functions a page mixes its colours with (M10 T10.6).
//!
//! A program that finds a fault in one stops drawing the page there, and the PDF library goes on: a
//! person then sees less than is read. So each function is gone through beforehand, over all values
//! it may be given at once: what it is said to give is a span from a least to a most value. One that
//! could divide by nothing somewhere, or leave a value too many, is no whole function.
//!
//! A colour is mixed once more, for its own numbers and all that lie as near as programs may take
//! them. One that could be black in one program and white in another is no colour anyone knows.

use super::frame::File;
use super::program;
use super::tokens::{Dict, Id, Value, damaged};
use crate::{Read, refused};
use delego_domain::reading::Why;
use std::collections::HashMap;
use std::rc::Rc;

/// How deep functions may stand in one another.
const MAX_DEPTH: usize = 16;
/// The most values functions and what goes with them may be gone through for one file.
const MAX_WORK: usize = 20_000_000;
/// The most values one function takes, and gives: as many as a colour may have.
const MAX_VALUES: usize = 32;
/// How far from a number the one may be that a program keeps for it. Some keep sixteen bits behind
/// the point, so a number that these hold is the same in all of them.
const NEAR: f64 = 2e-5;
/// How many parts what a function takes is cut into, to see whether it jumps.
const PIECES: usize = 256;

/// All numbers from one to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

impl Span {
    pub fn of(one: f64, other: f64) -> Span {
        Span {
            from: one.min(other),
            to: one.max(other),
        }
    }

    pub fn one(number: f64) -> Span {
        Span::of(number, number)
    }

    pub fn known(self) -> Option<f64> {
        (self.from == self.to).then_some(self.from)
    }

    pub fn has(self, number: f64) -> bool {
        self.from <= number && number <= self.to
    }

    /// Both, and what is between them.
    pub fn with(self, other: Span) -> Span {
        Span::of(self.from.min(other.from), self.to.max(other.to))
    }

    /// How far it is from the least to the most.
    pub fn width(self) -> f64 {
        self.to - self.from
    }

    /// These numbers as programs keep them that have four bytes for each, or more.
    pub fn rounded(self) -> Span {
        let (from, to) = (self.from as f32, self.to as f32);
        let from = if f64::from(from) > self.from {
            from.next_down()
        } else {
            from
        };
        let to = if f64::from(to) < self.to {
            to.next_up()
        } else {
            to
        };
        Span::of(f64::from(from), f64::from(to))
    }

    /// These numbers, and those that differ from them in the last digits.
    pub fn about(self) -> Span {
        let far = |number: f64| number.abs() * 1e-6;
        Span::of(self.from - far(self.from), self.to + far(self.to))
    }

    /// These numbers, and those that are no farther from them.
    pub fn apart(self, far: f64) -> Span {
        Span::of(self.from - far, self.to + far)
    }

    /// The nearest of these numbers to each of the others.
    pub fn within(self, other: Span) -> Span {
        let near = |number: f64| number.clamp(other.from, other.to);
        Span::of(near(self.from), near(self.to))
    }

    /// Where the numbers go when `from` is moved to `to`.
    fn moved(self, from: Span, to: [f64; 2]) -> Span {
        let size = from.to - from.from;
        let place = |number: f64| match size > 0.0 {
            true => to[0] + (number - from.from) / size * (to[1] - to[0]),
            false => to[0],
        };
        Span::of(place(self.from), place(self.to)).rounded()
    }
}

/// What a function takes and gives.
#[derive(Debug)]
pub struct Function {
    pub takes: Vec<Span>,
    pub gives: Vec<Span>,
    /// Whether it gives nothing for one single point. Only a drawing of colours that go over into
    /// one another may do so.
    pub has_gap: bool,
}

/// What of a file was gone through already, and how much more may be.
pub struct Functions {
    known: HashMap<Id, Rc<Function>>,
    left: usize,
}

impl Default for Functions {
    fn default() -> Self {
        Functions {
            known: HashMap::new(),
            left: MAX_WORK,
        }
    }
}

/// The numbers of a list, two by two. A pair may stand the other way round in some places only.
fn pairs(file: &File, dict: &Dict, name: &str) -> Read<Option<Vec<[f64; 2]>>> {
    let list = file.get(dict, name)?;
    if list.is_nothing() {
        return Ok(None);
    }
    let numbers = all_numbers(file, &list)?;
    let (pairs, rest) = numbers.as_chunks::<2>();
    let is_whole = rest.is_empty() && !pairs.is_empty() && pairs.len() <= MAX_VALUES;
    is_whole.then(|| Some(pairs.to_vec())).ok_or_else(damaged)
}

fn spans(file: &File, dict: &Dict, name: &str) -> Read<Option<Vec<Span>>> {
    let Some(pairs) = pairs(file, dict, name)? else {
        return Ok(None);
    };
    let in_order = pairs.iter().all(|[from, to]| from <= to);
    let spans = pairs.iter().map(|[from, to]| Span::of(*from, *to));
    in_order.then(|| Some(spans.collect())).ok_or_else(damaged)
}

/// A list of nothing but numbers.
pub fn all_numbers(file: &File, list: &Value) -> Read<Vec<f64>> {
    let list = list.list().ok_or_else(damaged)?;
    let numbers = list
        .iter()
        .map(|value| file.at(value)?.number().ok_or_else(damaged));
    numbers.collect()
}

impl Functions {
    pub fn spend(&mut self, steps: usize) -> Read<()> {
        let left = self.left.checked_sub(steps);
        self.left = left.ok_or(refused(Why::TooLarge))?;
        Ok(())
    }

    /// A function, over all it takes.
    pub fn of(&mut self, file: &File, function: &Value) -> Read<Rc<Function>> {
        self.within(file, function, 0)
    }

    fn within(&mut self, file: &File, function: &Value, depth: usize) -> Read<Rc<Function>> {
        if let Value::Link(id) = function
            && let Some(known) = self.known.get(id)
        {
            return Ok(known.clone());
        }
        let own = Rc::new(self.run(file, function, None, depth)?);
        if let Value::Link(id) = function {
            self.known.insert(*id, own.clone());
        }
        Ok(own)
    }

    /// What a function gives for the numbers of a colour, in any program.
    pub fn at(&mut self, file: &File, function: &Value, numbers: &[f64]) -> Read<Vec<Span>> {
        let kept = |number: &f64| {
            let own = match (number * 65536.0).fract() == 0.0 {
                true => Span::one(*number),
                false => Span::one(*number).apart(NEAR),
            };
            // The PDF library has 256 steps for each number of a colour.
            let step = (number.clamp(0.0, 1.0) * 255.0).round() / 255.0;
            own.with(Span::one(step)).rounded()
        };
        let numbers: Vec<Span> = numbers.iter().map(kept).collect();
        Ok(self.run(file, function, Some(&numbers), 0)?.gives)
    }

    /// Whether what a function of one number gives nowhere changes at once.
    pub fn is_steady(&mut self, file: &File, function: &Value) -> Read<bool> {
        for nth in 0..PIECES {
            let at = |nth: usize| nth as f64 / PIECES as f64;
            let piece = Span::of(at(nth), at(nth + 1));
            let gives = self.run(file, function, Some(&[piece]), 0)?.gives;
            if gives.iter().any(|own| own.width() > 0.15) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// What a function gives: for these numbers, or for all it takes.
    fn run(
        &mut self,
        file: &File,
        function: &Value,
        numbers: Option<&[Span]>,
        depth: usize,
    ) -> Read<Function> {
        let whole = file.at(function)?;
        let dict = whole.dict().ok_or_else(damaged)?;
        let takes = spans(file, dict, "Domain")?.ok_or_else(damaged)?;
        let range = spans(file, dict, "Range")?;
        self.spend(10 + takes.len() + range.as_ref().map_or(0, Vec::len))?;
        let given: Vec<Span> = match numbers {
            Some(numbers) if numbers.len() == takes.len() => {
                let pairs = numbers.iter().zip(&takes);
                pairs.map(|(own, domain)| own.within(*domain)).collect()
            }
            Some(_) => return Err(damaged()),
            None => takes.clone(),
        };
        let kind = file.get(dict, "FunctionType")?.whole();
        let mut has_gap = false;
        let gives = match (kind, &whole, &given[..]) {
            (Some(0), Value::Stream(stream), _) => {
                let range = range.as_ref().ok_or_else(damaged)?;
                let data = file.data(stream)?;
                let table = Table::of(file, dict, &data, &takes, range)?;
                match numbers {
                    Some(_) => {
                        let places = table.places(&given);
                        self.spend(table.work(&places))?;
                        table.near(&places)
                    }
                    None => table.all(),
                }
            }
            (Some(4), Value::Stream(stream), _) if range.is_some() => {
                let data = file.data(stream)?;
                self.spend(data.len())?;
                let own = program::run(&data, &given, &mut self.left)?;
                has_gap = own.has_gap;
                own.spans
            }
            (Some(2), Value::Dict(_), [given]) => power(file, dict, *given)?,
            (Some(3), Value::Dict(_), [given]) => {
                let own = self.parts(file, dict, (takes[0], *given), numbers.is_some(), depth)?;
                has_gap = own.has_gap;
                own.gives
            }
            _ => return Err(damaged()),
        };
        let Some(range) = range else {
            return Ok(Function {
                takes,
                gives,
                has_gap,
            });
        };
        if range.len() != gives.len() {
            return Err(damaged());
        }
        let gives = gives
            .iter()
            .zip(range)
            .map(|(own, range)| own.within(range));
        let gives = gives.collect();
        Ok(Function {
            takes,
            gives,
            has_gap,
        })
    }

    /// Several functions, each for its part of the values (type 3).
    fn parts(
        &mut self,
        file: &File,
        dict: &Dict,
        (domain, given): (Span, Span),
        is_near: bool,
        depth: usize,
    ) -> Read<Function> {
        let functions = file.get(dict, "Functions")?;
        let functions = functions.list().ok_or_else(damaged)?;
        let bounds = all_numbers(file, &file.get(dict, "Bounds")?)?;
        let encode = all_numbers(file, &file.get(dict, "Encode")?)?;
        let ends = [&[domain.from][..], &bounds, &[domain.to]].concat();
        let is_whole = depth < MAX_DEPTH
            && functions.len() == bounds.len() + 1
            && encode.len() == 2 * functions.len()
            && ends.is_sorted();
        if !is_whole {
            return Err(damaged());
        }
        self.spend(functions.len())?;
        let mut all: Option<Function> = None;
        for (nth, function) in functions.iter().enumerate() {
            let part = Span::of(ends[nth], ends[nth + 1]);
            let own = match is_near {
                false => self.within(file, function, depth + 1)?,
                // Not all programs give a bound to the same of the two that it stands between.
                true if given.to < part.from - NEAR || given.from > part.to + NEAR => continue,
                true => {
                    let to = encode.as_chunks::<2>().0[nth];
                    let own = given.within(part).moved(part, to);
                    Rc::new(self.run(file, function, Some(&[own]), depth + 1)?)
                }
            };
            let count = all.as_ref().map_or(own.gives.len(), |all| all.gives.len());
            if own.takes.len() != 1 || own.gives.len() != count {
                return Err(damaged());
            }
            all = Some(match all {
                Some(all) => Function {
                    gives: joined(&all.gives, &own.gives),
                    has_gap: all.has_gap | own.has_gap,
                    ..all
                },
                None => Function {
                    takes: vec![domain],
                    gives: own.gives.clone(),
                    has_gap: own.has_gap,
                },
            });
        }
        all.ok_or_else(damaged)
    }
}

/// All of the ones and all of the others, each with what is between them.
fn joined(ones: &[Span], others: &[Span]) -> Vec<Span> {
    let pairs = ones.iter().zip(others);
    pairs.map(|(one, other)| one.with(*other)).collect()
}

/// Values from a table, and those between them (type 0).
struct Table<'d> {
    data: &'d [u8],
    bits: usize,
    /// How many places each number has, and from which to which it goes.
    sizes: Vec<usize>,
    takes: Vec<Span>,
    encode: Vec<[f64; 2]>,
    decode: Vec<[f64; 2]>,
}

impl<'d> Table<'d> {
    fn of(
        file: &File,
        dict: &Dict,
        data: &'d [u8],
        takes: &[Span],
        range: &[Span],
    ) -> Read<Table<'d>> {
        let sizes = file.get(dict, "Size")?;
        let sizes = sizes.list().ok_or_else(damaged)?.iter();
        let sizes = sizes.map(|size| file.at(size)?.whole().ok_or_else(damaged));
        let sizes: Vec<usize> = sizes.collect::<Read<_>>()?;
        let bits = file.get(dict, "BitsPerSample")?.whole();
        let bits = bits.filter(|bits| matches!(bits, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32));
        let bits = bits.ok_or_else(damaged)?;
        let order = file.get(dict, "Order")?;
        let has_order = order.is_nothing() || matches!(order.whole(), Some(1 | 3));
        let own = range.iter().map(|span| [span.from, span.to]);
        let decode = pairs(file, dict, "Decode")?.unwrap_or(own.collect());
        let samples = sizes.iter().try_fold(range.len() * bits, |all, size| {
            all.checked_mul(*size).filter(|_| *size > 0)
        });
        let last = sizes
            .iter()
            .map(|size| [0.0, size.saturating_sub(1) as f64]);
        let encode = pairs(file, dict, "Encode")?.unwrap_or(last.collect());
        let is_whole = has_order
            && sizes.len() == takes.len()
            && encode.len() == takes.len()
            && decode.len() == range.len()
            && samples.is_some_and(|samples| samples.div_ceil(8) <= data.len());
        is_whole.then_some(()).ok_or_else(damaged)?;
        Ok(Table {
            data,
            bits,
            sizes,
            takes: takes.to_vec(),
            encode,
            decode,
        })
    }

    /// Anything the table could say.
    fn all(&self) -> Vec<Span> {
        let all = self.decode.iter().map(|[from, to]| Span::of(*from, *to));
        all.collect()
    }

    /// Which places these numbers stand for, and what is between those.
    fn places(&self, given: &[Span]) -> Vec<Span> {
        let place = |(nth, own): (usize, &Span)| {
            let last = (self.sizes[nth] - 1) as f64;
            let place = own.moved(self.takes[nth], self.encode[nth]);
            place.within(Span::of(0.0, last))
        };
        given.iter().enumerate().map(place).collect()
    }

    /// How many values are looked at for these places: two for each number, with each other, at
    /// every stop.
    fn work(&self, places: &[Span]) -> usize {
        let each = self.decode.len();
        places.iter().fold(each, |all, place| {
            all.saturating_mul(2).saturating_mul(stops(*place))
        })
    }

    /// The value in one place of the table, from 0 to 1.
    fn value(&self, row: usize, nth: usize) -> f64 {
        let at = (row * self.decode.len() + nth) * self.bits;
        let bit = |at: usize| u64::from(self.data[at / 8] >> (7 - at % 8) & 1);
        let value = (at..at + self.bits).fold(0, |all, at| all << 1 | bit(at));
        value as f64 / ((1_u64 << self.bits) - 1) as f64
    }

    /// What it says for these places. Between two of them a value goes evenly from one to the other,
    /// so the least and the most stand at stops.
    fn near(&self, places: &[Span]) -> Vec<Span> {
        let many: usize = places.iter().map(|place| stops(*place)).product();
        let at = |mut nth: usize| -> Vec<f64> {
            let own = places.iter().map(|place| {
                let own = nth % stops(*place);
                nth /= stops(*place);
                stop(*place, own)
            });
            own.collect()
        };
        let gives = self.decode.iter().enumerate().map(|(nth, to)| {
            let values = (0..many).map(|stop| Span::one(self.between(&at(stop), nth)));
            let own = values.reduce(Span::with).unwrap_or(Span::of(0.0, 1.0));
            own.moved(Span::of(0.0, 1.0), *to)
        });
        gives.collect()
    }

    /// The value between all the places around this one, by how near each is.
    fn between(&self, at: &[f64], nth: usize) -> f64 {
        (0..1_usize << at.len())
            .map(|corner| {
                let (mut row, mut step, mut part) = (0, 1, 1.0);
                for (own, at) in at.iter().enumerate() {
                    let (place, near) = match corner >> own & 1 {
                        1 => (at.ceil(), at.fract()),
                        _ => (at.floor(), 1.0 - at.fract()),
                    };
                    part *= near;
                    row += place as usize * step;
                    step *= self.sizes[own];
                }
                match part == 0.0 {
                    true => 0.0,
                    false => part * self.value(row, nth),
                }
            })
            .sum()
    }
}

/// Where the places of a table must be looked at from one to another: at both, and at every whole
/// one between them.
fn stops(place: Span) -> usize {
    match place.known() {
        Some(_) => 1,
        None => (place.to.ceil() - place.from.floor()) as usize + 1,
    }
}

fn stop(place: Span, nth: usize) -> f64 {
    let own = if nth == 0 {
        place.from
    } else {
        place.from.floor() + nth as f64
    };
    own.min(place.to)
}

/// A power of the value, from one colour to another (type 2).
fn power(file: &File, dict: &Dict, given: Span) -> Read<Vec<Span>> {
    let raise = file.get(dict, "N")?.number().ok_or_else(damaged)?;
    let ends = |name: &str, usual: f64| match file.get(dict, name)? {
        Value::Nothing => Ok(vec![usual]),
        list => all_numbers(file, &list),
    };
    let (first, last) = (ends("C0", 0.0)?, ends("C1", 1.0)?);
    if first.len() != last.len() || !(1..=MAX_VALUES).contains(&first.len()) {
        return Err(damaged());
    }
    let powers = match raise == 0.0 {
        true => Span::one(1.0),
        false => program::raised(given, Span::one(raise)).ok_or_else(damaged)?,
    };
    if !powers.from.is_finite() || !powers.to.is_finite() {
        return Err(damaged());
    }
    let gives = first
        .iter()
        .zip(&last)
        .map(|(first, last)| powers.moved(Span::of(0.0, 1.0), [*first, *last]));
    Ok(gives.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_testkit::w7::{Extra, simple, stream};

    /// The least and the most a function gives for these numbers, for each of its values.
    fn gives(function: &[u8], numbers: &[f64]) -> Option<Vec<Span>> {
        let more = Extra {
            objects: vec![function.to_vec()],
            ..Extra::default()
        };
        let bytes = simple("", more);
        let file = File::open(&bytes).ok()?;
        let own = Value::Link(Id { number: 6, turn: 0 });
        Functions::default().at(&file, &own, numbers).ok()
    }

    fn is_about(gives: Option<Vec<Span>>, values: &[(f64, f64)]) -> bool {
        let near = |own: f64, value: f64| (own - value).abs() < 1e-3;
        gives.is_some_and(|gives| {
            gives.len() == values.len()
                && gives
                    .iter()
                    .zip(values)
                    .all(|(own, (from, to))| near(own.from, *from) && near(own.to, *to))
        })
    }

    #[test]
    fn a_table_gives_what_stands_between_its_places() {
        let three: &[u8] = &[0, 255, 51];
        for (about, data, number, value) in [
            ("/BitsPerSample 8 /Size [3]", three, 0.0, 0.0),
            ("/BitsPerSample 8 /Size [3]", three, 0.2, 0.4),
            ("/BitsPerSample 8 /Size [3]", three, 0.6, 0.84),
            ("/BitsPerSample 8 /Size [3]", three, 0.8, 0.52),
            ("/BitsPerSample 8 /Size [3]", three, 1.0, 0.2),
            ("/BitsPerSample 8 /Size [3] /Encode [2 0]", three, 0.2, 0.52),
            ("/BitsPerSample 8 /Size [3] /Encode [0 4]", three, 0.8, 0.2),
            ("/BitsPerSample 8 /Size [3] /Decode [1 0]", three, 0.2, 0.6),
            ("/BitsPerSample 8 /Size [3] /Decode [0 2]", three, 0.2, 0.8),
            ("/BitsPerSample 8 /Size [3] /Decode [0 2]", three, 0.6, 1.0),
            ("/BitsPerSample 1 /Size [3]", &[0b0110_0000], 0.2, 0.4),
            ("/BitsPerSample 2 /Size [3]", &[0b0011_0100], 0.8, 0.6),
            ("/BitsPerSample 4 /Size [3]", &[0x0F, 0x30], 0.8, 0.52),
            (
                "/BitsPerSample 12 /Size [3]",
                &[0x00, 0x0F, 0xFF, 0x33, 0x30],
                0.8,
                0.52,
            ),
            (
                "/BitsPerSample 16 /Size [3]",
                &[0, 0, 255, 255, 0x33, 0x33],
                0.8,
                0.52,
            ),
        ] {
            let table = format!("/FunctionType 0 /Domain [0 1] /Range [0 1] {about}");
            let own = gives(&stream(&table, data), &[number]);
            assert!(
                is_about(own.clone(), &[(value, value)]),
                "{about} {number}: {own:?}"
            );
        }
        // The first number goes through its places first.
        let of_two = "/FunctionType 0 /Domain [0 1 0 1] /Range [0 1] /Size [2 3] /BitsPerSample 8";
        let of_two = stream(of_two, &[0, 51, 102, 153, 204, 255]);
        let own = gives(&of_two, &[0.2, 0.6]);
        assert!(is_about(own.clone(), &[(0.52, 0.52)]), "{own:?}");
        let gives_two = "/FunctionType 0 /Domain [0 1] /Range [0 1 0 1] /Size [2] /BitsPerSample 8";
        let own = gives(&stream(gives_two, &[0, 255, 255, 0]), &[0.2]);
        assert!(is_about(own.clone(), &[(0.2, 0.2), (0.8, 0.8)]), "{own:?}");
    }

    /// The PDF library has 256 steps for a number. All that is between the nearest of them and the
    /// number itself counts, also what is only there.
    #[test]
    fn a_table_gives_all_that_a_number_may_stand_for() {
        let mut spike = vec![0; 1000];
        spike[501] = 255;
        let table = "/FunctionType 0 /Domain [0 1] /Range [0 1] /Size [1000] /BitsPerSample 8";
        for (number, value) in [(0.5, (0.0, 1.0)), (0.49, (0.0, 0.0)), (0.51, (0.0, 0.0))] {
            let own = gives(&stream(table, &spike), &[number]);
            assert!(is_about(own.clone(), &[value]), "{number}: {own:?}");
        }
    }

    #[test]
    fn a_function_gives_what_the_format_says() {
        let plain = "/FunctionType 2 /Domain [0 1]";
        let itself = format!("<< {plain} /N 1 >>");
        let parts = |about: &str| {
            format!("/FunctionType 3 /Domain [0 1] /Functions [{itself} {itself}] {about}")
        };
        for (about, number, values) in [
            (format!("{plain} /N 1"), 0.2, &[(0.2, 0.2)][..]),
            (format!("{plain} /N 2"), 0.2, &[(0.04, 0.04)]),
            (
                format!("{plain} /N 1 /C0 [1 0] /C1 [0 0.5]"),
                0.2,
                &[(0.8, 0.8), (0.1, 0.1)],
            ),
            (
                format!("{plain} /N 1 /C1 [3] /Range [0 0.4]"),
                0.2,
                &[(0.4, 0.4)],
            ),
            (
                "/FunctionType 2 /Domain [0 0.3] /N 1".into(),
                0.8,
                &[(0.3, 0.3)],
            ),
            (parts("/Bounds [0.5] /Encode [0 1 1 0]"), 0.2, &[(0.4, 0.4)]),
            (parts("/Bounds [0.5] /Encode [0 1 1 0]"), 0.8, &[(0.4, 0.4)]),
            (
                parts("/Bounds [0.5] /Encode [0 0.5 0.8 1]"),
                0.6,
                &[(0.84, 0.84)],
            ),
            // On both sides of the bound.
            (parts("/Bounds [0.6] /Encode [0 0 1 1]"), 0.6, &[(0.0, 1.0)]),
        ] {
            let own = gives(format!("<< {about} >>").as_bytes(), &[number]);
            assert!(is_about(own.clone(), values), "{about} {number}: {own:?}");
        }
        // What every program keeps to the last digit, and what some keep in sixteen bits.
        let own = |number: f64| {
            let gives = gives(itself.as_bytes(), &[number]).expect("a function");
            gives[0]
        };
        assert_eq!(own(1.0), Span::one(1.0));
        assert_eq!(own(0.5).from, 0.5);
        let third = own(1.0 / 3.0);
        assert!(third.from < 1.0 / 3.0 - 1e-5 && third.to > 1.0 / 3.0 + 1e-5);
    }
}
