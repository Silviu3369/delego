//! A PDF's frame: its first line, its end, and the table that says where each object stands
//! (M10 T10.6; ADR-037, 8).
//!
//! The PDF library makes a table of its own when it cannot read the file's, and goes without an
//! object that is not where the table says. Both can show another document than the one a person
//! sees, and it says nothing of either. So all that hangs on the file's catalog is looked up here
//! first, and a file in which one of these is not in its place is a damaged one.

use super::tokens::{Cut, Dict, Id, Stream, Value, damaged, id_of, is_blank};
use super::unpack::{Step, unpack};
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::hayro_syntax::object::{self, ObjectIdentifier};
use hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::Entry::{Occupied, Vacant};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The most tables one file may have, each with what changed since the one before.
const MAX_TABLES: usize = 200;
/// How often one object may only name another.
const MAX_LINKS: usize = 16;
/// The most that is unpacked of one file, in bytes: some seconds.
const MAX_UNPACKED: usize = 512 << 20;
/// The most bytes of objects and of the programs of fonts that are gone through, each time they are.
const MAX_READ: usize = 1 << 30;
/// The most functions that one may be made of, and how deep they may stand in one another.
const MAX_FUNCTIONS: usize = 10_000;
const MAX_FUNCTIONS_DEEP: usize = 16;
/// The most corners of a surface of triangles or patches. The library keeps about a kilobyte of each.
const MAX_CORNERS: usize = 250_000;
/// Of what is unpacked, what may be kept of the objects that stand in others.
const MAX_HELD: usize = 128 << 20;

/// Where an object stands.
#[derive(Clone, Copy, Debug)]
enum Entry {
    /// It is no longer in the file.
    Free,
    At {
        offset: usize,
        turn: u16,
    },
    /// The `nth` of the objects in another.
    In {
        holder: u32,
        nth: usize,
    },
}

impl Entry {
    fn turn(self) -> Option<u16> {
        match self {
            Entry::Free => None,
            Entry::At { turn, .. } => Some(turn),
            Entry::In { .. } => Some(0),
        }
    }
}

#[derive(Default)]
struct Table {
    /// The newest entry of each number.
    entries: HashMap<u32, Entry>,
    /// Objects that were in the file once. The library would still read them.
    older: HashSet<Id>,
}

/// An object that holds others, unpacked.
struct Holder {
    bytes: Vec<u8>,
    places: Vec<(usize, usize)>,
}

pub struct File<'b> {
    bytes: &'b [u8],
    table: Table,
    trailer: Rc<Dict>,
    holders: RefCell<HashMap<u32, Rc<Holder>>>,
    held: Cell<usize>,
    /// Those that are being unpacked. One whose length stands in itself has none.
    opened: RefCell<HashSet<u32>>,
    /// How many bytes of objects may still be read.
    to_read: Cell<usize>,
    /// The objects read since the last page began.
    read: RefCell<HashMap<Id, Value>>,
    unpacked: RefCell<HashMap<Id, Rc<[u8]>>>,
    /// How much may still be unpacked.
    room: Cell<usize>,
    library: OnceCell<Pdf>,
}

impl<'b> File<'b> {
    pub fn open(bytes: &'b [u8]) -> Read<File<'b>> {
        let (table, trailer) = tables(bytes)?;
        let file = File {
            bytes,
            table,
            trailer,
            holders: RefCell::default(),
            held: Cell::new(MAX_HELD),
            opened: RefCell::default(),
            to_read: Cell::new(MAX_READ),
            read: RefCell::default(),
            unpacked: RefCell::default(),
            room: Cell::new(MAX_UNPACKED),
            library: OnceCell::new(),
        };
        Ok(file)
    }

    pub fn trailer(&self) -> &Rc<Dict> {
        &self.trailer
    }

    /// Follows a value to the object it names. One that is not in the file is nothing.
    pub fn at(&self, value: &Value) -> Read<Value> {
        let mut value = value.clone();
        for _ in 0..MAX_LINKS {
            let Value::Link(id) = value else {
                return Ok(value);
            };
            let known = self.read.borrow().get(&id).cloned();
            value = match known {
                Some(known) => known,
                None => {
                    let read = self.object(id)?;
                    self.read.borrow_mut().insert(id, read.clone());
                    read
                }
            };
        }
        Err(damaged())
    }

    pub fn get(&self, dict: &Dict, name: &str) -> Read<Value> {
        self.at(dict.get(name.as_bytes()))
    }

    /// Forgets what was read and unpacked, which is not needed again on the next page.
    pub fn forget(&self) {
        self.read.borrow_mut().clear();
        self.unpacked.borrow_mut().clear();
    }

    /// An object as the file has it.
    fn object(&self, id: Id) -> Read<Value> {
        let entry = self.table.entries.get(&id.number).copied();
        match entry.filter(|entry| entry.turn() == Some(id.turn)) {
            Some(Entry::At { offset, .. }) => self.object_at(id, offset),
            Some(Entry::In { holder, nth }) => self.object_in(id, holder, nth),
            _ if self.table.older.contains(&id) => Err(damaged()),
            _ => Ok(Value::Nothing),
        }
    }

    fn object_at(&self, id: Id, offset: usize) -> Read<Value> {
        let begins_so = self.bytes.get(offset).is_some_and(u8::is_ascii_digit);
        let mut cut = Cut::objects(self.bytes, offset);
        let own = id_of(cut.whole()?, cut.whole()?);
        if !begins_so || own != Some(id) || !cut.takes(b"obj") {
            return Err(damaged());
        }
        let value = cut.value()?;
        self.has_read(cut.at - offset)?;
        if cut.takes(b"endobj") {
            return Ok(value);
        }
        match value {
            Value::Dict(dict) if cut.takes(b"stream") => self.stream(id, dict, cut.at),
            _ => Err(damaged()),
        }
    }

    /// A dictionary and its data, which begins on the next line and ends where it says.
    fn stream(&self, id: Id, dict: Rc<Dict>, at: usize) -> Read<Value> {
        let begins = match self.bytes.get(at..).unwrap_or_default() {
            [b'\r', b'\n', ..] => at + 2,
            [b'\n', ..] => at + 1,
            _ => return Err(damaged()),
        };
        let length = match dict.get(b"Length") {
            // A length that stands in the data of another object could need this one.
            Value::Link(length) => self.length(*length)?,
            value => value.count(),
        };
        let ends = begins + length.ok_or_else(damaged)?;
        let mut cut = Cut::objects(self.bytes, ends);
        let is_whole = ends <= self.bytes.len() && cut.takes(b"endstream") && cut.takes(b"endobj");
        if !is_whole {
            return Err(damaged());
        }
        Ok(Value::Stream(Rc::new(Stream {
            id,
            dict,
            data: begins..ends,
        })))
    }

    fn length(&self, id: Id) -> Read<Option<usize>> {
        match self.table.entries.get(&id.number) {
            Some(Entry::At { offset, turn }) if *turn == id.turn => {
                let mut cut = Cut::objects(self.bytes, *offset);
                let own = id_of(cut.whole()?, cut.whole()?);
                let is_there = own == Some(id) && cut.takes(b"obj");
                let length = cut.whole()?;
                Ok(is_there.then_some(length))
            }
            Some(Entry::In { holder, nth }) => Ok(self.object_in(id, *holder, *nth)?.count()),
            _ => Ok(None),
        }
    }

    fn object_in(&self, id: Id, holder: u32, nth: usize) -> Read<Value> {
        let holder = self.holder(holder)?;
        let (number, at) = *holder.places.get(nth).ok_or_else(damaged)?;
        if number != id.number as usize {
            return Err(damaged());
        }
        let mut cut = Cut::objects(&holder.bytes, at);
        let value = cut.value()?;
        self.has_read(cut.at - at)?;
        Ok(value)
    }

    /// Counts what is gone through, so that a small file that has the same gone through over and
    /// over ends.
    pub fn has_read(&self, bytes: usize) -> Read<()> {
        let left = self.to_read.get().checked_sub(bytes);
        self.to_read.set(left.ok_or(refused(Why::TooLarge))?);
        Ok(())
    }

    fn holder(&self, number: u32) -> Read<Rc<Holder>> {
        if let Some(known) = self.holders.borrow().get(&number) {
            return Ok(known.clone());
        }
        // It stands in the file itself, so none can hold itself.
        let entry = self.table.entries.get(&number).copied();
        let Some(Entry::At { offset, turn }) = entry else {
            return Err(damaged());
        };
        if !self.opened.borrow_mut().insert(number) {
            return Err(damaged());
        }
        let Value::Stream(stream) = self.object_at(Id { number, turn }, offset)? else {
            return Err(damaged());
        };
        let count = |name: &str| stream.dict.get(name.as_bytes()).count();
        let (many, first) = count("N").zip(count("First")).ok_or_else(damaged)?;
        let bytes = self.unpack(&stream)?;
        let held = self.held.get().checked_sub(bytes.len() + many * 16);
        self.held.set(held.ok_or(refused(Why::TooLarge))?);
        let mut heads = Cut::objects(bytes.get(..first).ok_or_else(damaged)?, 0);
        let mut places = Vec::new();
        for _ in 0..many {
            places.push((heads.whole()?, first + heads.whole()?));
        }
        let holder = Rc::new(Holder { bytes, places });
        self.holders.borrow_mut().insert(number, holder.clone());
        Ok(holder)
    }

    /// A stream's data as it was before it was packed, kept for the page.
    pub fn data(&self, stream: &Stream) -> Read<Rc<[u8]>> {
        if let Some(known) = self.unpacked.borrow().get(&stream.id) {
            return Ok(known.clone());
        }
        let data: Rc<[u8]> = self.unpack(stream)?.into();
        self.unpacked.borrow_mut().insert(stream.id, data.clone());
        Ok(data)
    }

    fn unpack(&self, stream: &Stream) -> Read<Vec<u8>> {
        let packed = self.bytes.get(stream.data.clone()).ok_or_else(damaged)?;
        // Its data would be in another file.
        if matches!(
            self.get(&stream.dict, "F")?,
            Value::Text(_) | Value::Dict(_)
        ) {
            return Err(damaged());
        }
        let steps = self.steps(&stream.dict)?;
        let data = match self.trailer.get(b"Encrypt").is_nothing() {
            true => unpack(packed, &steps)?,
            false => unpack(&self.unlocked(stream, packed)?, &steps)?,
        };
        let room = self.room.get().checked_sub(data.len());
        self.room.set(room.ok_or(refused(Why::TooLarge))?);
        Ok(data)
    }

    /// How a stream is packed.
    pub fn steps(&self, dict: &Dict) -> Read<Vec<Step>> {
        let either = |long: &str, short: &str| match self.get(dict, long)? {
            Value::Nothing => self.get(dict, short),
            value => Ok(value),
        };
        let listed = |value: Value| match value {
            Value::Nothing => Vec::new(),
            Value::List(list) => list.to_vec(),
            value => vec![value],
        };
        let names = listed(either("Filter", "F")?);
        let about = listed(either("DecodeParms", "DP")?);
        let step = |(nth, name): (usize, &Value)| {
            Ok(Step {
                name: self.at(name)?.name().ok_or_else(damaged)?.to_vec(),
                about: self.at(about.get(nth).unwrap_or(&Value::Nothing))?,
            })
        };
        names.iter().enumerate().map(step).collect()
    }

    /// The data of a file that is locked, but opens without a password. Only the library knows how.
    fn unlocked(&self, stream: &Stream, locked: &[u8]) -> Read<Vec<u8>> {
        let own = self
            .library()?
            .xref()
            .get::<object::Stream>(name_of(stream.id));
        let data = own.ok_or_else(damaged)?.raw_data();
        // It gives nothing where it fails.
        match data.is_empty() && !locked.is_empty() {
            true => Err(damaged()),
            false => Ok(data.into_owned()),
        }
    }

    /// The file as the PDF library reads it.
    pub fn library(&self) -> Read<&Pdf> {
        if self.library.get().is_none() {
            let pdf = Pdf::new(self.bytes.to_vec()).map_err(|fault| match fault {
                LoadPdfError::Decryption(DecryptionError::InvalidEncryption) => damaged(),
                LoadPdfError::Decryption(_) => refused(Why::Password),
                LoadPdfError::Invalid => damaged(),
            })?;
            let _ = self.library.set(pdf);
        }
        self.library.get().ok_or_else(damaged)
    }

    /// Looks up all that hangs on the file's catalog, and gives how many files it holds.
    pub fn look_up_all(&self) -> Read<usize> {
        let mut seen = HashSet::new();
        let mut to_see = Vec::new();
        let mut files = 0;
        for name in ["Root", "Info", "Encrypt"] {
            files += self.look_into(self.trailer.get(name.as_bytes()), &mut to_see);
        }
        let mut known = HashMap::new();
        while let Some(id) = to_see.pop() {
            if seen.insert(id) {
                let own = self.object(id)?;
                files += self.look_into(&own, &mut to_see);
                self.functions(&own, &mut known)?;
                self.surface(&own)?;
            }
        }
        Ok(files)
    }

    /// Sees that a surface, whose colours are said corner by corner, does not have too many of them.
    fn surface(&self, value: &Value) -> Read<()> {
        let Value::Stream(stream) = value else {
            return Ok(());
        };
        let count = |name: &str| Ok(self.get(&stream.dict, name)?.count().unwrap_or(0));
        if count("ShadingType")? == 0 {
            return Ok(());
        }
        // Where each stands, and one part of its colour at least.
        let bits = 2 * count("BitsPerCoordinate")? + count("BitsPerComponent")?;
        match self.data(stream)?.len() * 8 / bits.max(1) > MAX_CORNERS {
            true => Err(refused(Why::TooLarge)),
            false => Ok(()),
        }
    }

    /// Sees that the functions a value holds are not made of too many others. Each may be made of
    /// several, and those that name the next one twice are very many from a small file.
    fn functions(&self, value: &Value, known: &mut Sizes) -> Read<()> {
        match value {
            Value::List(list) => {
                for value in list.iter() {
                    self.functions(value, known)?;
                }
            }
            Value::Dict(dict) => {
                self.function(value, known, 0)?;
                for (_, value) in dict.entries() {
                    self.functions(value, known)?;
                }
            }
            Value::Stream(stream) => {
                for (_, value) in stream.dict.entries() {
                    self.functions(value, known)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Of how many functions one is made, and how deep they stand in one another.
    fn function(&self, value: &Value, known: &mut Sizes, depth: usize) -> Read<(usize, usize)> {
        if let Value::Link(id) = value
            && let Some(size) = known.get(id)
        {
            return Ok(*size);
        }
        if depth > MAX_FUNCTIONS_DEEP {
            return Err(refused(Why::TooLarge));
        }
        let own = self.at(value)?;
        let mut size = (1, 1);
        if let Some(own) = own.dict()
            && self.get(own, "FunctionType")?.count() == Some(3)
        {
            for part in self.get(own, "Functions")?.list().unwrap_or_default() {
                let (parts, deep) = self.function(part, known, depth + 1)?;
                size = (size.0 + parts, size.1.max(deep + 1));
                if size.0 > MAX_FUNCTIONS || size.1 > MAX_FUNCTIONS_DEEP {
                    return Err(refused(Why::TooLarge));
                }
            }
        }
        if let Value::Link(id) = value {
            known.insert(*id, size);
        }
        Ok(size)
    }

    /// Notes the objects a value names, and gives how many files it holds itself.
    fn look_into(&self, value: &Value, to_see: &mut Vec<Id>) -> usize {
        let mut into = |value: &Value| self.look_into(value, to_see);
        match value {
            Value::Link(id) => {
                to_see.push(*id);
                0
            }
            Value::List(list) => list.iter().map(into).sum(),
            Value::Dict(dict) => {
                let own = usize::from(!dict.get(b"EF").is_nothing());
                own + dict.entries().map(|(_, value)| into(value)).sum::<usize>()
            }
            Value::Stream(stream) => stream.dict.entries().map(|(_, value)| into(value)).sum(),
            _ => 0,
        }
    }
}

/// Of how many functions each is made, and how deep.
type Sizes = HashMap<Id, (usize, usize)>;

/// What the library calls an object.
pub fn name_of(id: Id) -> ObjectIdentifier {
    ObjectIdentifier::new(id.number, i32::from(id.turn))
}

/// The file's tables, from the newest on, and what the newest says of the file.
fn tables(bytes: &[u8]) -> Read<(Table, Rc<Dict>)> {
    let mut table = Table::default();
    let mut newest = None;
    let mut seen = HashSet::new();
    let mut next = Some(last_table(bytes)?);
    while let Some(at) = next {
        if !seen.insert(at) || seen.len() > MAX_TABLES {
            return Err(damaged());
        }
        let (entries, trailer) = table_at(bytes, at)?;
        next = match trailer.get(b"Prev") {
            Value::Nothing => None,
            before => Some(before.count().ok_or_else(damaged)?),
        };
        table.add(entries);
        newest.get_or_insert(trailer);
    }
    Ok((table, newest.ok_or_else(damaged)?))
}

impl Table {
    /// Adds the entries of a table that is older than the ones before.
    fn add(&mut self, entries: HashMap<u32, Entry>) {
        for (number, entry) in entries {
            match self.entries.entry(number) {
                Occupied(_) => {
                    let turn = entry.turn();
                    self.older.extend(turn.map(|turn| Id { number, turn }));
                }
                Vacant(place) => {
                    place.insert(entry);
                }
            }
        }
    }
}

/// Where the last lines of the file say its newest table is. They are the very last: what a
/// program adds to a file, or what a cut leaves of it, would otherwise be a document of its own.
fn last_table(bytes: &[u8]) -> Read<usize> {
    let without_blanks = |mut bytes: &[u8]| {
        while let [rest @ .., last] = bytes
            && is_blank(*last)
        {
            bytes = rest;
        }
        bytes.len()
    };
    let end = &bytes[..without_blanks(bytes)];
    let end = end.strip_suffix(b"%%EOF").ok_or_else(damaged)?;
    let end = &end[..without_blanks(end)];
    let digits = end.iter().rev().take_while(|byte| byte.is_ascii_digit());
    let (before, number) = end.split_at(end.len() - digits.count());
    let before = &before[..without_blanks(before)];
    if !before.ends_with(b"startxref") {
        return Err(damaged());
    }
    Cut::objects(number, 0).whole()
}

type Entries = HashMap<u32, Entry>;

/// One table of the file, in either of the two ways it may be written.
fn table_at(bytes: &[u8], at: usize) -> Read<(Entries, Rc<Dict>)> {
    let mut cut = Cut::objects(bytes, at);
    if !cut.takes(b"xref") {
        return packed_table(bytes, at);
    }
    let mut entries = Entries::new();
    while !cut.takes(b"trailer") {
        let (first, count) = (cut.whole()?, cut.whole()?);
        cut.skip_blanks();
        let rows = count
            .checked_mul(20)
            .and_then(|size| cut.at.checked_add(size));
        let rows = rows.and_then(|end| bytes.get(cut.at..end));
        let rows = rows.ok_or_else(damaged)?;
        cut.at += rows.len();
        for (nth, row) in rows.chunks(20).enumerate() {
            let number = u32::try_from(first + nth).map_err(|_| damaged())?;
            entries.insert(number, entry_of(row).ok_or_else(damaged)?);
        }
    }
    let trailer = cut.value()?;
    let trailer = trailer.dict().ok_or_else(damaged)?.clone();
    // The objects a program from before 2003 cannot read, and does not see in the table.
    if let Some(beside) = trailer.get(b"XRefStm").count() {
        for (number, entry) in packed_table(bytes, beside)?.0 {
            let own = entries.entry(number).or_insert(entry);
            if matches!(own, Entry::Free) {
                *own = entry;
            }
        }
    }
    Ok((entries, trailer))
}

/// A row of twenty signs: `0000012345 00000 n` and the end of its line.
fn entry_of(row: &[u8]) -> Option<Entry> {
    let [offset @ .., b' ', t1, t2, t3, t4, t5, b' ', kind, e1, e2] = row else {
        return None;
    };
    let number = |digits: &[u8]| {
        let is_one = digits.iter().all(u8::is_ascii_digit);
        let text = std::str::from_utf8(digits).ok().filter(|_| is_one)?;
        text.parse::<usize>().ok()
    };
    let (offset, turn) = (number(offset)?, number(&[*t1, *t2, *t3, *t4, *t5])?);
    let ends = matches!([*e1, *e2], [b' ', b'\r' | b'\n'] | [b'\r', b'\n']);
    match kind {
        b'n' if ends => u16::try_from(turn)
            .ok()
            .map(|turn| Entry::At { offset, turn }),
        b'f' if ends => Some(Entry::Free),
        _ => None,
    }
}

/// A table that stands packed in an object, and says of the file what a trailer would.
fn packed_table(bytes: &[u8], at: usize) -> Read<(Entries, Rc<Dict>)> {
    let own = Cut::objects(bytes, at);
    let id = numbers(own)?;
    let alone = File {
        bytes,
        table: Table::default(),
        trailer: Rc::default(),
        holders: RefCell::default(),
        held: Cell::new(0),
        opened: RefCell::default(),
        to_read: Cell::new(MAX_READ),
        read: RefCell::default(),
        unpacked: RefCell::default(),
        room: Cell::new(MAX_UNPACKED),
        library: OnceCell::new(),
    };
    let Value::Stream(stream) = alone.object_at(id, at)? else {
        return Err(damaged());
    };
    let dict = &stream.dict;
    if dict.get(b"Type").name() != Some(b"XRef") {
        return Err(damaged());
    }
    let whole = |value: &Value| {
        let list = value.list().ok_or_else(damaged)?;
        let numbers = list.iter().map(|n| n.count().ok_or_else(damaged));
        numbers.collect::<Read<Vec<usize>>>()
    };
    let widths = whole(dict.get(b"W"))?;
    let row: usize = widths.iter().sum();
    if widths.len() != 3 || widths.iter().any(|width| *width > 8) || row == 0 {
        return Err(damaged());
    }
    let parts = match dict.get(b"Index") {
        Value::Nothing => vec![0, dict.get(b"Size").count().ok_or_else(damaged)?],
        parts => whole(parts)?,
    };
    let data = alone.unpack(&stream)?;
    let mut rows = data.chunks_exact(row);
    let mut entries = Entries::new();
    for part in parts.chunks(2) {
        let [first, count] = part else {
            return Err(damaged());
        };
        for nth in 0..*count {
            let row = rows.next().ok_or_else(damaged)?;
            let number = u32::try_from(first + nth).map_err(|_| damaged())?;
            let entry = packed_entry(row, &widths).ok_or_else(damaged)?;
            entries.insert(number, entry);
        }
    }
    Ok((entries, dict.clone()))
}

/// The number and turn an object begins with.
fn numbers(mut cut: Cut) -> Read<Id> {
    id_of(cut.whole()?, cut.whole()?).ok_or_else(damaged)
}

fn packed_entry(row: &[u8], widths: &[usize]) -> Option<Entry> {
    let mut rest = row;
    let mut field = |width: usize| {
        let (own, after) = rest.split_at(width);
        rest = after;
        let number = own.iter().fold(0_u64, |n, byte| n << 8 | u64::from(*byte));
        usize::try_from(number).ok()
    };
    let (kind, one, two) = (field(widths[0])?, field(widths[1])?, field(widths[2])?);
    match if widths[0] == 0 { 1 } else { kind } {
        0 => Some(Entry::Free),
        1 => u16::try_from(two)
            .ok()
            .map(|turn| Entry::At { offset: one, turn }),
        2 => u32::try_from(one)
            .ok()
            .map(|holder| Entry::In { holder, nth: two }),
        _ => None,
    }
}
