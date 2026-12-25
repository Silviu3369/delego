//! An Office file's archive (ADR-037, 8, 11 and 12). Its parts are found by name and unpacked in
//! memory, within one limit for the whole file; what the archive says of a size is a promise the
//! part has to keep, and its sum is checked. An archive two programs could read in two ways, with
//! one name twice, with two names for one part or with bytes that no list of it has, is refused:
//! Word and Delego would read different documents.

use super::xml::{Space, Xml};
use crate::{Read, refused};
use delego_domain::reading::{Format, Why};
use miniz_oxide::inflate::decompress_slice_iter_to_slice;
use std::collections::{BTreeMap, BTreeSet};

/// The most parts, and the most bytes they may unpack to in all (ADR-037, 11).
const MAX_PARTS: usize = 2_000;
const MAX_UNPACKED: usize = 256 << 20;
/// The most relationships of one part. Excel follows at most 65,530 links from a sheet.
const MAX_LINKS: usize = 100_000;

pub struct Package<'a> {
    file: &'a [u8],
    /// By the part's name as [`plain`] gives it.
    parts: BTreeMap<String, Entry<'a>>,
    types: Types,
    /// How much may still be unpacked.
    room: usize,
}

/// A part, as the archive's directory lists it.
struct Entry<'a> {
    name: &'a [u8],
    flags: u16,
    method: u16,
    sum: u32,
    packed: usize,
    size: usize,
    at: usize,
}

/// A relationship of a part: what it is, and the part it names. One that names something outside
/// the file has no part, and nothing ever follows it.
pub struct Link {
    pub id: String,
    pub kind: String,
    pub part: Option<String>,
}

impl<'a> Package<'a> {
    pub fn open(file: &'a [u8]) -> Read<Self> {
        if !file.starts_with(b"PK\x03\x04") {
            return Err(refused(not_an_archive(file)));
        }
        let mut package = Package {
            file,
            parts: directory(file)?,
            types: Types::default(),
            room: MAX_UNPACKED,
        };
        let types = package
            .text("[content_types].xml")?
            .ok_or(refused(Why::NotItsFormat))?;
        package.types = Types::read(&types)?;
        Ok(package)
    }

    /// The part that holds the document, when the file is one of `format` and holds no macros.
    pub fn main_part(&mut self, format: Format) -> Read<String> {
        let links = self.links("")?;
        let mut documents = links
            .into_iter()
            .filter(|link| link.kind == "officeDocument");
        let main = documents
            .next()
            .and_then(|link| link.part)
            .ok_or(refused(Why::NotItsFormat))?;
        if documents.next().is_some() {
            return Err(refused(Why::Damaged));
        }
        let kind = self.types.of(&main);
        if is_with_macros(&kind) || self.holds_macros() {
            return Err(refused(Why::Macros));
        }
        let ours = match format {
            Format::Word => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            }
            Format::Excel => {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
            }
            Format::Pdf => "",
        };
        if kind == ours {
            Ok(main)
        } else {
            Err(refused(Why::NotItsFormat))
        }
    }

    /// Whether any part is one for macros, whatever the document says of itself: VBA's own, or a
    /// sheet of the macros Excel had before it.
    fn holds_macros(&self) -> bool {
        self.parts.keys().any(|name| {
            let kind = self.types.of(name);
            kind.contains("vbaproject")
                || kind.contains("macrosheet")
                || name.contains("vbaproject")
                || name.contains("/macrosheets/")
        })
    }

    /// A part's text, or `None` when the file has no such part. Every part Delego opens is XML.
    pub fn text(&mut self, name: &str) -> Read<Option<String>> {
        let Some(entry) = self.parts.get(name) else {
            return Ok(None);
        };
        let room = self
            .room
            .checked_sub(entry.size)
            .ok_or(refused(Why::TooLarge))?;
        let bytes = unpacked(self.file, entry)?;
        self.room = room;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| refused(Why::Damaged))
    }

    /// A part another part names: one that is not there means the file is damaged.
    pub fn named(&mut self, name: &str) -> Read<String> {
        self.text(name)?.ok_or(refused(Why::Damaged))
    }

    /// The relationships of a part, or of the whole file for "".
    pub fn links(&mut self, part: &str) -> Read<Vec<Link>> {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let slash = if folder.is_empty() { "" } else { "/" };
        let Some(text) = self.text(&format!("{folder}{slash}_rels/{name}.rels"))? else {
            return Ok(Vec::new());
        };
        let mut xml = Xml::new(&text, None);
        xml.root(Space::Links, "Relationships")?;
        let mut links = Vec::new();
        let mut ids = BTreeSet::new();
        let mut listed = 0;
        while let Some(link) = xml.child()? {
            listed += 1;
            if listed > MAX_LINKS {
                return Err(refused(Why::TooLarge));
            }
            if link.is(Space::Links, "Relationship") {
                let outside = xml.value(&link, "TargetMode")?.as_deref() == Some("External");
                let target = xml.value(&link, "Target")?.unwrap_or_default();
                let id = xml.value(&link, "Id")?.unwrap_or_default().into_owned();
                if !ids.insert(id.clone()) {
                    return Err(refused(Why::Damaged));
                }
                links.push(Link {
                    id,
                    kind: kind_of(&xml.value(&link, "Type")?.unwrap_or_default()),
                    part: (!outside).then(|| resolved(folder, &target)),
                });
            }
            xml.skip()?;
        }
        xml.end()?;
        Ok(links)
    }
}

/// What a relationship is: the last word of its type, when that is one of Office's own standards,
/// or one of those Microsoft added that Delego looks for. A program follows no other.
fn kind_of(kind: &str) -> String {
    const STANDARD: [&str; 2] = [
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/",
        "http://purl.oclc.org/ooxml/officeDocument/relationships/",
    ];
    const ADDED: [&str; 4] = [
        "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment",
        "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValue",
        "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValueStructure",
        "http://schemas.microsoft.com/office/2022/10/relationships/richValueRel",
    ];
    let word = if ADDED.contains(&kind) {
        kind.rsplit('/').next()
    } else {
        let rest = STANDARD.iter().find_map(|start| kind.strip_prefix(start));
        rest.filter(|rest| !rest.contains('/'))
    };
    word.unwrap_or_default().to_string()
}

/// The part a relationship names, from the folder of the part it belongs to. It is only ever
/// looked for among the archive's parts, so a name that climbs out of the archive finds nothing,
/// and neither does one that is none.
fn resolved(folder: &str, target: &str) -> String {
    let from_the_top = target.starts_with(['/', '\\']);
    let folder = if from_the_top { "" } else { folder };
    plain(&format!("{folder}/{target}")).unwrap_or_default()
}

/// The one name of a part, however it is written: Office tells no difference between small letters
/// and capitals, between a slash and a backslash, and between a letter and its code after a `%`.
/// `None` for a name with a code that is no letter, or that stands for a slash: which part that
/// names is each program's own choice.
fn plain(name: &str) -> Option<String> {
    let mut letters = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        rest = after;
        let code = after.first_chunk::<2>().filter(|_| *byte == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.map(|code| u8::from_str_radix(code, 16)) {
            Some(Ok(b'/' | b'\\')) => return None,
            Some(Ok(letter)) => {
                letters.push(letter);
                rest = after.get(2..).unwrap_or_default();
            }
            _ if *byte == b'\\' => letters.push(b'/'),
            _ => letters.push(*byte),
        }
    }
    let name = String::from_utf8(letters).ok()?;
    if name.contains(|c: char| c.is_control()) {
        return None;
    }
    let mut path: Vec<&str> = Vec::new();
    for step in name.split('/') {
        match step {
            "" | "." => {}
            ".." => drop(path.pop()),
            step => path.push(step),
        }
    }
    Some(path.join("/").to_ascii_lowercase())
}

fn is_with_macros(kind: &str) -> bool {
    kind.contains("macroenabled") && kind.ends_with("main+xml")
}

/// What each part says it is: by its own name, or by the end of its name.
#[derive(Default)]
struct Types {
    by_name: BTreeMap<String, String>,
    by_end: BTreeMap<String, String>,
}

impl Types {
    fn read(text: &str) -> Read<Self> {
        let mut types = Types::default();
        let mut xml = Xml::new(text, None);
        xml.root(Space::Types, "Types")?;
        while let Some(entry) = xml.child()? {
            let kind = xml.value(&entry, "ContentType")?.unwrap_or_default();
            // Office tells no difference between cases here either.
            let kind = kind.to_ascii_lowercase();
            let other = if entry.is(Space::Types, "Override") {
                let name = xml.value(&entry, "PartName")?.unwrap_or_default();
                types.by_name.insert(resolved("", &name), kind)
            } else if entry.is(Space::Types, "Default") {
                let end = xml.value(&entry, "Extension")?.unwrap_or_default();
                types.by_end.insert(end.to_ascii_lowercase(), kind)
            } else {
                None
            };
            if other.is_some() {
                return Err(refused(Why::Damaged));
            }
            xml.skip()?;
        }
        xml.end()?;
        Ok(types)
    }

    fn of(&self, name: &str) -> String {
        let end = name.rsplit_once('.').map_or("", |(_, end)| end);
        let kind = self.by_name.get(name).or_else(|| self.by_end.get(end));
        kind.cloned().unwrap_or_default()
    }
}

// ------------------------------------------------------------------------- the archive

/// Why a file that is no archive is refused. Office keeps a file with a password inside an older
/// container, which is also what `.doc` and `.xls` files are; the container's directory tells them
/// apart, in entries of 128 bytes that begin with their name.
fn not_an_archive(file: &[u8]) -> Why {
    const CONTAINER: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let name: Vec<u8> = "EncryptedPackage\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let with_password = file.chunks(128).any(|entry| entry.starts_with(&name));
    if file.starts_with(&CONTAINER) && with_password {
        Why::Password
    } else {
        Why::NotItsFormat
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let two = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(two.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

fn size_at(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32_at(bytes, at)?).ok()
}

/// The archive's directory: every part it lists, by its one name.
fn directory(file: &[u8]) -> Read<BTreeMap<String, Entry<'_>>> {
    let damaged = refused(Why::Damaged);
    let (at, mut listed, count) = listed_parts(file).ok_or(damaged)?;
    if count > MAX_PARTS {
        return Err(refused(Why::TooLarge));
    }
    let mut parts = BTreeMap::new();
    let mut places = Vec::with_capacity(count);
    for _ in 0..count {
        let (entry, rest) = listed_part(listed).ok_or(damaged)?;
        listed = rest;
        places.push((entry.at, place(file, &entry).ok_or(damaged)?));
        // A name that ends in a slash is a folder, and holds nothing.
        if entry.name.ends_with(b"/") || entry.name.ends_with(br"\") {
            continue;
        }
        let name = plain(&String::from_utf8_lossy(entry.name)).ok_or(damaged)?;
        if parts.insert(name, entry).is_some() {
            return Err(damaged);
        }
    }
    if listed.is_empty() && fills(&mut places, file, at) {
        Ok(parts)
    } else {
        Err(damaged)
    }
}

/// Whether parts stand one after another from the file's first byte to this one, with nothing
/// between them that the archive's list does not have.
fn fills(places: &mut [(usize, Place)], file: &[u8], to: usize) -> bool {
    places.sort_unstable_by_key(|(at, _)| *at);
    let next = places.iter().skip(1).map(|(at, _)| *at).chain([to]);
    let mut follow = places.iter().zip(next);
    let from_the_top = places.first().is_none_or(|(at, _)| *at == 0);
    from_the_top && follow.all(|((_, place), next)| place.reaches(file, next))
}

/// Where the archive's list of its parts stands, what it is, and how many it lists. It stands
/// before the end record, the file's last bytes but for a comment whose length it says.
fn listed_parts(file: &[u8]) -> Option<(usize, &[u8], usize)> {
    const END: usize = 22;
    let last = file.len().checked_sub(END)?;
    let end = (last.saturating_sub(0xFFFF)..=last).rev().find(|at| {
        file[*at..].starts_with(b"PK\x05\x06")
            && u16_at(file, at + 20).is_some_and(|comment| usize::from(comment) == last - at)
    })?;
    let count = u16_at(file, end + 10)?;
    let one_disk = u16_at(file, end + 4)? == 0 && u16_at(file, end + 8)? == count;
    let size = size_at(file, end + 12)?;
    let at = size_at(file, end + 16)?;
    let (listed, after) = file.get(at..end)?.split_at_checked(size)?;
    let whole = one_disk && (after.is_empty() || after == long_end(count, size, at));
    whole.then_some((at, listed, usize::from(count)))
}

/// What a program that writes every archive as one above 4 GiB puts after the list: the end record
/// of such a one, which says the same, and where that stands.
fn long_end(count: u16, size: usize, at: usize) -> Vec<u8> {
    let count = u64::from(count).to_le_bytes();
    let [size, at, record] = [size, at, at + size].map(|value| (value as u64).to_le_bytes());
    let mut bytes = b"PK\x06\x06".to_vec();
    bytes.extend(44u64.to_le_bytes());
    bytes.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend([count, count, size, at].concat());
    bytes.extend(b"PK\x06\x07\0\0\0\0");
    bytes.extend(record);
    bytes.extend([1, 0, 0, 0]);
    bytes
}

/// The first part a directory lists, and what follows it.
fn listed_part(listed: &[u8]) -> Option<(Entry<'_>, &[u8])> {
    const HEAD: usize = 46;
    if !listed.starts_with(b"PK\x01\x02") {
        return None;
    }
    let long = |at| u16_at(listed, at).map(usize::from);
    let (name, extra, comment) = (long(28)?, long(30)?, long(32)?);
    let rest = listed.get(HEAD..)?;
    let (name, rest) = rest.split_at_checked(name)?;
    let (extra, rest) = rest.split_at_checked(extra)?;
    let (_, rest) = rest.split_at_checked(comment)?;
    let mut sizes = [
        size_at(listed, 24)?,
        size_at(listed, 20)?,
        size_at(listed, 42)?,
    ];
    take_long_sizes(&mut sizes, extra)?;
    let [size, packed, at] = sizes;
    let entry = Entry {
        name,
        flags: u16_at(listed, 8)?,
        method: u16_at(listed, 10)?,
        sum: u32_at(listed, 16)?,
        packed,
        size,
        at,
    };
    Some((entry, rest))
}

/// Some programs keep the sizes in the form for archives above 4 GiB, whatever their size: the
/// ordinary field is then full of ones, and the real value stands in an extra field, in order.
fn take_long_sizes(sizes: &mut [usize], extra: &[u8]) -> Option<()> {
    const FULL: usize = u32::MAX as usize;
    let mut long = long_sizes(extra);
    for size in sizes.iter_mut().filter(|size| **size == FULL) {
        let (value, rest) = long.split_first_chunk()?;
        *size = usize::try_from(u64::from_le_bytes(*value)).ok()?;
        long = rest;
    }
    Some(())
}

fn long_sizes(mut extra: &[u8]) -> &[u8] {
    while let (Some(kind), Some(length)) = (u16_at(extra, 0), u16_at(extra, 2)) {
        let Some((field, rest)) = extra[4..].split_at_checked(usize::from(length)) else {
            break;
        };
        if kind == 1 {
            return field;
        }
        extra = rest;
    }
    &[]
}

/// A part's bytes, exactly as many as the archive says and with the sum it says.
fn unpacked(file: &[u8], entry: &Entry) -> Read<Vec<u8>> {
    let damaged = refused(Why::Damaged);
    if entry.flags & 1 != 0 {
        return Err(refused(Why::Password));
    }
    let place = place(file, entry).ok_or(damaged)?;
    let packed = file.get(place.begins..place.ends).ok_or(damaged)?;
    let bytes = match entry.method {
        0 if packed.len() == entry.size => packed.to_vec(),
        8 => {
            let mut bytes = vec![0; entry.size];
            let whole =
                decompress_slice_iter_to_slice(&mut bytes, std::iter::once(packed), false, true);
            match whole {
                Ok(size) if size == entry.size => bytes,
                // Also when it unpacks to more than it says; how much more is not found out.
                _ => return Err(damaged),
            }
        }
        _ => return Err(damaged),
    };
    if sum_of(&bytes) == entry.sum {
        Ok(bytes)
    } else {
        Err(damaged)
    }
}

/// Where a part's packed bytes stand in the file, and what must stand after them.
struct Place {
    begins: usize,
    ends: usize,
    /// A program that writes and does not go back puts the sum and the sizes after the bytes.
    said_after: Option<(u32, [usize; 2])>,
}

impl Place {
    /// Whether nothing else stands between the part's bytes and this place.
    fn reaches(&self, file: &[u8], next: usize) -> bool {
        let Some(mut after) = file.get(self.ends..next) else {
            return false;
        };
        let Some((sum, sizes)) = self.said_after else {
            return after.is_empty();
        };
        if matches!(after.len(), 16 | 24) {
            let Some(rest) = after.strip_prefix(b"PK\x07\x08") else {
                return false;
            };
            after = rest;
        }
        let same = match after.len() {
            12 => [size_at(after, 4), size_at(after, 8)],
            20 => [long_at(after, 4), long_at(after, 12)],
            _ => return false,
        };
        u32_at(after, 0) == Some(sum) && same == sizes.map(Some)
    }
}

fn long_at(bytes: &[u8], at: usize) -> Option<usize> {
    let eight = bytes.get(at..at.checked_add(8)?)?;
    usize::try_from(u64::from_le_bytes(eight.try_into().ok()?)).ok()
}

/// Where a part's bytes stand. The part says there once more what it is, and what stands there and
/// what the directory lists must agree: some programs read the one, and some the other.
fn place(file: &[u8], entry: &Entry) -> Option<Place> {
    const HEAD: usize = 30;
    let part = file.get(entry.at..)?;
    let name = usize::from(u16_at(part, 26)?);
    let extra = usize::from(u16_at(part, 28)?);
    let flags = u16_at(part, 6)?;
    let named = part.get(HEAD..HEAD + name)? == entry.name;
    let as_listed = u16_at(part, 8)? == entry.method && flags & 9 == entry.flags & 9;
    let begins = HEAD + name + extra;
    let mut sizes = [size_at(part, 22)?, size_at(part, 18)?];
    take_long_sizes(&mut sizes, part.get(HEAD + name..begins)?)?;
    let sum = u32_at(part, 14)?;
    let said_after = flags & 8 != 0;
    let same = sum == entry.sum && sizes == [entry.size, entry.packed];
    let not_said = said_after && sum == 0 && sizes == [0; 2];
    let whole = part.starts_with(b"PK\x03\x04") && named && as_listed && (same || not_said);
    let begins = entry.at.checked_add(begins)?;
    whole.then_some(Place {
        begins,
        ends: begins.checked_add(entry.packed)?,
        said_after: said_after.then_some((entry.sum, [entry.packed, entry.size])),
    })
}

/// The sum an archive keeps of each part (CRC-32).
fn sum_of(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = table();
    !bytes.iter().fold(!0, |sum: u32, byte| {
        (sum >> 8) ^ TABLE[((sum ^ u32::from(*byte)) & 0xFF) as usize]
    })
}

const fn table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let mut value = n as u32;
        let mut bit = 0;
        while bit < 8 {
            value = (value >> 1) ^ if value & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        table[n] = value;
        n += 1;
    }
    table
}
