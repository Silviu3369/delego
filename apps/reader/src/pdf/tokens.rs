//! The signs a PDF is written with: its values, and the words between them (M10 T10.6).
//!
//! The PDF library passes over what it cannot make sense of. This does not: what is not written as
//! the format says makes the file a damaged one.

use crate::{Read, refused};
use delego_domain::reading::{Refusal, Why};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

/// What an object is called: its number, and how often that number was used before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    pub number: u32,
    pub turn: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nothing,
    Truth(bool),
    /// Written without a point.
    Number(f64),
    /// Written with one. Programs do not take `1.0` where a whole number belongs.
    Real(f64),
    Name(Rc<[u8]>),
    Text(Rc<[u8]>),
    List(Rc<[Value]>),
    Dict(Rc<Dict>),
    Stream(Rc<Stream>),
    /// Another object, to be looked up.
    Link(Id),
}

/// A dictionary, in which each name stands once.
#[derive(Debug, Default, PartialEq)]
pub struct Dict(Vec<(Rc<[u8]>, Value)>);

/// A dictionary with data after it.
#[derive(Debug, PartialEq)]
pub struct Stream {
    pub id: Id,
    pub dict: Rc<Dict>,
    /// Where in the file its data stands.
    pub data: Range<usize>,
}

pub fn damaged() -> Refusal {
    refused(Why::Damaged)
}

impl Dict {
    /// What the dictionary itself holds under a name. A link is not followed.
    pub fn get(&self, name: &[u8]) -> &Value {
        let found = self.0.iter().find(|(own, _)| **own == *name);
        found.map_or(&Value::Nothing, |(_, value)| value)
    }

    pub fn entries(&self) -> impl Iterator<Item = (&[u8], &Value)> {
        self.0.iter().map(|(name, value)| (&**name, value))
    }

    /// How much it takes to go through all that it holds. A link is not followed.
    pub fn size(&self) -> usize {
        let own = |(name, value): &(Rc<[u8]>, Value)| name.len() + value.size();
        self.0.iter().map(own).sum()
    }
}

impl Value {
    fn size(&self) -> usize {
        match self {
            Value::Name(own) | Value::Text(own) => 1 + own.len(),
            Value::List(own) => 1 + own.iter().map(Value::size).sum::<usize>(),
            Value::Dict(own) => 1 + own.size(),
            Value::Stream(own) => 1 + own.dict.size(),
            _ => 1,
        }
    }

    pub fn is_nothing(&self) -> bool {
        matches!(self, Value::Nothing)
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Value::Number(number) | Value::Real(number) => Some(*number),
            _ => None,
        }
    }

    /// A whole number that is not below zero.
    pub fn count(&self) -> Option<usize> {
        let number = self.number()?;
        let is_one = (0.0..=f64::from(u32::MAX)).contains(&number) && number.fract() == 0.0;
        is_one.then_some(number as usize)
    }

    /// One that is also written as a whole number.
    pub fn whole(&self) -> Option<usize> {
        self.count().filter(|_| matches!(self, Value::Number(_)))
    }

    pub fn name(&self) -> Option<&[u8]> {
        match self {
            Value::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(list) => Some(list),
            _ => None,
        }
    }

    /// The dictionary it is, or the one before its data.
    pub fn dict(&self) -> Option<&Rc<Dict>> {
        match self {
            Value::Dict(dict) => Some(dict),
            Value::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }
}

/// How deep lists and dictionaries may stand in one another.
const MAX_DEPTH: usize = 100;
/// The most values one object may hold, or one instruction.
const MAX_VALUES: usize = 4_000_000;

/// A blank between two signs.
pub fn is_blank(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

/// Whether a byte goes on in a word: no blank, and no sign that parts two words.
fn is_regular(byte: u8) -> bool {
    !is_blank(byte) && !b"()<>[]{}/%".contains(&byte)
}

fn digit_of(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

/// Bytes read sign by sign.
pub struct Cut<'b> {
    bytes: &'b [u8],
    pub at: usize,
    /// Whether two numbers and an `R` are a link here.
    has_links: bool,
    values: usize,
}

/// What comes next in a page's instructions.
pub enum Next<'b> {
    Value(Value),
    Word(&'b [u8]),
    End,
}

impl<'b> Cut<'b> {
    /// The objects of a file, from a place on.
    pub fn objects(bytes: &'b [u8], at: usize) -> Cut<'b> {
        Cut {
            bytes,
            at,
            has_links: true,
            values: 0,
        }
    }

    /// The instructions of a page, in which nothing is a link.
    pub fn instructions(bytes: &'b [u8]) -> Cut<'b> {
        Cut {
            has_links: false,
            ..Cut::objects(bytes, 0)
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn rest(&self) -> &'b [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    /// Goes past blanks, and past comments, which go on to the end of their line.
    pub fn skip_blanks(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                let line = self.rest().iter().position(|b| matches!(b, 10 | 13));
                self.at = line.map_or(self.bytes.len(), |line| self.at + line);
            } else if is_blank(byte) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    /// Whether nothing but blanks and comments is left.
    pub fn is_at_end(&mut self) -> bool {
        self.skip_blanks();
        self.peek().is_none()
    }

    /// The letters that go on from here as one word, which may be none.
    pub fn word(&mut self) -> &'b [u8] {
        let rest = self.rest();
        let end = rest.iter().position(|byte| !is_regular(*byte));
        let word = &rest[..end.unwrap_or(rest.len())];
        self.at += word.len();
        word
    }

    /// Takes this word if it is the next one.
    pub fn takes(&mut self, word: &[u8]) -> bool {
        let before = self.at;
        self.skip_blanks();
        let is_next = self.word() == word;
        if !is_next {
            self.at = before;
        }
        is_next
    }

    /// The next word, which must be a whole number.
    pub fn whole(&mut self) -> Read<usize> {
        self.skip_blanks();
        let word = self.word();
        let is_one = !word.is_empty() && word.iter().all(u8::is_ascii_digit);
        let number = std::str::from_utf8(word)
            .ok()
            .filter(|_| is_one)
            .and_then(|word| word.parse().ok());
        number.ok_or_else(damaged)
    }

    /// The next instruction's value or word, for the ones that follow one another on a page.
    pub fn next(&mut self) -> Read<Next<'b>> {
        self.skip_blanks();
        match self.peek() {
            None => Ok(Next::End),
            Some(b'.' | b'+' | b'-' | b'0'..=b'9' | b'/' | b'(' | b'<' | b'[') => {
                self.values = 0;
                self.value().map(Next::Value)
            }
            Some(byte) if is_regular(byte) => Ok(match self.word() {
                b"true" => Next::Value(Value::Truth(true)),
                b"false" => Next::Value(Value::Truth(false)),
                b"null" => Next::Value(Value::Nothing),
                word => Next::Word(word),
            }),
            Some(_) => Err(damaged()),
        }
    }

    pub fn value(&mut self) -> Read<Value> {
        self.value_in(0)
    }

    fn value_in(&mut self, depth: usize) -> Read<Value> {
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(refused(Why::TooLarge));
        }
        if depth > MAX_DEPTH {
            return Err(damaged());
        }
        self.skip_blanks();
        match self.peek().ok_or_else(damaged)? {
            b'/' => self.name().map(Value::Name),
            b'(' => self.text().map(Value::Text),
            b'[' => self.list(depth),
            b'<' if self.rest().starts_with(b"<<") => self.dict(depth),
            b'<' => self.digits().map(Value::Text),
            b'.' | b'+' | b'-' | b'0'..=b'9' => self.number(),
            _ => match self.word() {
                b"true" => Ok(Value::Truth(true)),
                b"false" => Ok(Value::Truth(false)),
                b"null" => Ok(Value::Nothing),
                _ => Err(damaged()),
            },
        }
    }

    fn number(&mut self) -> Read<Value> {
        let word = self.word();
        let number = number_of(word).ok_or_else(damaged)?;
        if word.contains(&b'.') {
            return Ok(Value::Real(number));
        }
        Ok(self.link(number).unwrap_or(Value::Number(number)))
    }

    /// The object a number begins the name of, as in `12 0 R`.
    fn link(&mut self, number: f64) -> Option<Value> {
        let number = Value::Number(number).count().filter(|_| self.has_links)?;
        let before = self.at;
        let mut turn = || {
            let turn = self.whole().ok()?;
            self.skip_blanks();
            let is_link = self.word() == b"R";
            is_link.then_some(turn)
        };
        let id = turn().and_then(|turn| id_of(number, turn));
        if id.is_none() {
            self.at = before;
        }
        id.map(Value::Link)
    }

    fn name(&mut self) -> Read<Rc<[u8]>> {
        self.at += 1;
        let word = self.word();
        if !word.contains(&b'#') {
            return Ok(word.into());
        }
        let mut name = Vec::with_capacity(word.len());
        let mut rest = word;
        while let [first, after @ ..] = rest {
            rest = after;
            name.push(match (first, after) {
                (b'#', [high, low, after @ ..]) => {
                    rest = after;
                    let digits = digit_of(*high).zip(digit_of(*low));
                    digits.map(|(high, low)| high << 4 | low)
                }
                (b'#', _) => None,
                (byte, _) => Some(*byte),
            });
        }
        let name: Option<Vec<u8>> = name.into_iter().collect();
        name.map(Rc::from).ok_or_else(damaged)
    }

    /// Letters between brackets, which may hold brackets of their own.
    fn text(&mut self) -> Read<Rc<[u8]>> {
        let mut text = Vec::new();
        let mut open = 0_usize;
        loop {
            let byte = self.peek().ok_or_else(damaged)?;
            self.at += 1;
            match byte {
                b'(' => {
                    if open > 0 {
                        text.push(byte);
                    }
                    open += 1;
                }
                b')' if open == 1 => return Ok(text.into()),
                b')' => {
                    text.push(byte);
                    open -= 1;
                }
                b'\\' => text.extend(self.escaped()?),
                b'\r' => {
                    self.at += usize::from(self.peek() == Some(b'\n'));
                    text.push(b'\n');
                }
                byte => text.push(byte),
            }
        }
    }

    /// What a `\` in a text and the signs after it stand for.
    fn escaped(&mut self) -> Read<Option<u8>> {
        let byte = self.peek().ok_or_else(damaged)?;
        self.at += 1;
        Ok(match byte {
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'b' => Some(8),
            b'f' => Some(12),
            b'0'..=b'7' => {
                let mut code = u32::from(byte - b'0');
                for _ in 0..2 {
                    let Some(digit @ b'0'..=b'7') = self.peek() else {
                        break;
                    };
                    code = code * 8 + u32::from(digit - b'0');
                    self.at += 1;
                }
                Some((code & 0xFF) as u8)
            }
            b'\r' => {
                self.at += usize::from(self.peek() == Some(b'\n'));
                None
            }
            b'\n' => None,
            byte => Some(byte),
        })
    }

    /// Letters written as digits between `<` and `>`.
    fn digits(&mut self) -> Read<Rc<[u8]>> {
        self.at += 1;
        let end = self.rest().iter().position(|byte| *byte == b'>');
        let inside = &self.rest()[..end.ok_or_else(damaged)?];
        self.at += inside.len() + 1;
        let text = bytes_of_digits(inside).ok_or_else(damaged)?;
        Ok(text.into())
    }

    fn list(&mut self, depth: usize) -> Read<Value> {
        self.at += 1;
        let mut list = Vec::new();
        loop {
            self.skip_blanks();
            if self.peek() == Some(b']') {
                self.at += 1;
                return Ok(Value::List(list.into()));
            }
            list.push(self.value_in(depth + 1)?);
        }
    }

    fn dict(&mut self, depth: usize) -> Read<Value> {
        self.at += 2;
        let mut entries = Vec::new();
        loop {
            self.skip_blanks();
            if self.rest().starts_with(b">>") {
                self.at += 2;
                return dict_of(entries).map(Value::Dict);
            }
            entries.push(self.entry(depth)?);
        }
    }

    fn entry(&mut self, depth: usize) -> Read<(Rc<[u8]>, Value)> {
        if self.peek() != Some(b'/') {
            return Err(damaged());
        }
        Ok((self.name()?, self.value_in(depth + 1)?))
    }

    /// What says how a picture between instructions is packed, up to the word before its data.
    pub fn picture_dict(&mut self) -> Read<Rc<Dict>> {
        let mut entries = Vec::new();
        loop {
            self.skip_blanks();
            if self.peek() != Some(b'/') {
                let is_whole = self.word() == b"ID" && self.peek().is_some_and(is_blank);
                self.at += if self.rest().starts_with(b"\r\n") {
                    2
                } else {
                    1
                };
                return if is_whole {
                    dict_of(entries)
                } else {
                    Err(damaged())
                };
            }
            entries.push(self.entry(0)?);
        }
    }
}

/// Two of one name are two files in one: each program would read another.
fn dict_of(entries: Vec<(Rc<[u8]>, Value)>) -> Read<Rc<Dict>> {
    let mut names = HashSet::new();
    match entries.iter().all(|(name, _)| names.insert(name.clone())) {
        true => Ok(Rc::new(Dict(entries))),
        false => Err(damaged()),
    }
}

pub fn id_of(number: usize, turn: usize) -> Option<Id> {
    let number = u32::try_from(number).ok()?;
    let turn = u16::try_from(turn).ok()?;
    Some(Id { number, turn })
}

/// A number: a sign, digits and a point among them, and nothing else. The format has none that is
/// larger than what programs keep one in.
pub fn number_of(word: &[u8]) -> Option<f64> {
    let digits = word.strip_prefix(b"-").or(word.strip_prefix(b"+"));
    let digits = digits.unwrap_or(word);
    let points = digits.iter().filter(|byte| **byte == b'.').count();
    let others = digits.iter().filter(|byte| byte.is_ascii_digit()).count();
    if points > 1 || others == 0 || points + others != digits.len() {
        return None;
    }
    let number: f64 = std::str::from_utf8(word).ok()?.parse().ok()?;
    (number.abs() <= f64::from(f32::MAX)).then_some(number)
}

/// The bytes two digits each say. A last one alone is the first of two.
pub fn bytes_of_digits(digits: &[u8]) -> Option<Vec<u8>> {
    let digits = digits.iter().filter(|byte| !is_blank(**byte));
    let digits: Option<Vec<u8>> = digits.map(|byte| digit_of(*byte)).collect();
    let bytes = digits?
        .chunks(2)
        .map(|two| two[0] << 4 | two.get(1).unwrap_or(&0))
        .collect();
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Option<String> {
        let mut cut = Cut::objects(text.as_bytes(), 0);
        let value = cut.value().ok()?;
        Some(format!("{} {}", show(&value), text.len() - cut.at))
    }

    fn show(value: &Value) -> String {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        match value {
            Value::Nothing => "-".to_string(),
            Value::Truth(is_so) => is_so.to_string(),
            Value::Number(number) => number.to_string(),
            Value::Real(number) => format!("{number:?}"),
            Value::Name(name) => format!("/{}", text(name)),
            Value::Text(letters) => format!("({})", text(letters)),
            Value::List(list) => list.iter().map(show).collect::<Vec<_>>().join(","),
            Value::Dict(dict) => dict
                .entries()
                .map(|(name, value)| format!("{}={}", text(name), show(value)))
                .collect::<Vec<_>>()
                .join(";"),
            Value::Stream(_) => "data".to_string(),
            Value::Link(id) => format!("->{}.{}", id.number, id.turn),
        }
    }

    #[test]
    fn each_value_is_read_as_the_format_writes_it() {
        for (text, value) in [
            ("12 ", "12 1"),
            ("-.5]", "-0.5 1"),
            ("+4.", "4.0 0"),
            ("12 0 R", "->12.0 0"),
            ("12 0 Rx", "12 5"),
            ("12 0", "12 2"),
            ("/Na#6De ", "/Name 1"),
            ("/", "/ 0"),
            ("(a(b)c)", "(a(b)c) 0"),
            (r"(\101\)\1x\n)", "(A)\u{1}x\n) 0"),
            ("(a\\\r\nb\rc)", "(ab\nc) 0"),
            ("<41 4>", "(A@) 0"),
            ("[1 2 0 R(x)/N]", "1,->2.0,(x),/N 0"),
            ("<</A 1/B<</C[true null]>>>>", "A=1;B=C=true,- 0"),
            ("% a comment\n 7", "7 0"),
        ] {
            assert_eq!(said(text).as_deref(), Some(value), "{text}");
        }
    }

    #[test]
    fn what_is_written_otherwise_is_no_value() {
        for text in [
            "",
            "1..2",
            "--1",
            "1e5",
            "0cm",
            "-",
            "(a",
            "<4x>",
            "<41",
            "[1",
            "[1 >>",
            "<</A>>",
            "<</A 1/A 2>>",
            "<<(A) 1>>",
            "fish",
            ")",
            "/A#4",
            "/A#zz",
            "}",
        ] {
            assert_eq!(said(text), None, "{text}");
        }
        let deep = "[".repeat(200_000);
        assert_eq!(said(&deep), None);
    }
}
