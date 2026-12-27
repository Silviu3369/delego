//! W7's files taken apart, so that a test can change a part and put the file together again.

use delego_domain::reading::Format;
use delego_testkit::w7::{self, w7_dir, w7_file};

/// The most a part of these files unpacks to. A longer one is of a file made to be large.
const MAX_PART: usize = 1024 * 1024;

/// An Office file, by name, and its parts by theirs.
pub struct Apart {
    pub file: String,
    pub parts: Vec<(String, Vec<u8>)>,
}

/// Every Word or every Excel file of W7 that is a whole archive.
pub fn office_files(format: Format) -> Vec<Apart> {
    let end = match format {
        Format::Word => ".docx",
        Format::Excel => ".xlsx",
        Format::Pdf => panic!("a PDF has objects"),
    };
    let apart =
        |(file, bytes): (String, Vec<u8>)| parts_of(&bytes).map(|parts| Apart { file, parts });
    all_that_end(end).into_iter().filter_map(apart).collect()
}

/// W7's files with such a name, those built by code too.
fn all_that_end(end: &str) -> Vec<(String, Vec<u8>)> {
    let names = std::fs::read_dir(w7_dir().join("files")).expect("W7's files");
    let mut files: Vec<(String, Vec<u8>)> = names
        .map(|name| name.expect("a file").file_name().into_string())
        .map(|name| name.expect("its name"))
        .map(|name| (name.clone(), w7_file("files", &name)))
        .collect();
    files.extend(
        w7::cases()
            .into_iter()
            .map(|c| (c.file.to_string(), c.bytes)),
    );
    files.retain(|(name, _)| name.ends_with(end));
    files.sort();
    files
}

/// The parts of an archive as its directory lists them, unpacked. `None` when it is not whole.
fn parts_of(file: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let two = |at: usize| {
        Some(usize::from(u16::from_le_bytes(
            *file.get(at..)?.first_chunk()?,
        )))
    };
    let four = |at: usize| Some(two(at)? | two(at + 2)? << 16);
    let end = file.len().checked_sub(22)?;
    if !file[end..].starts_with(b"PK\x05\x06") {
        return None;
    }
    let mut at = four(end + 16)?;
    let mut parts = Vec::new();
    for _ in 0..two(end + 10)? {
        let (method, packed, name) = (two(at + 10)?, four(at + 20)?, two(at + 28)?);
        let here = four(at + 42)?;
        let begins = here + 30 + two(here + 26)? + two(here + 28)?;
        let data = file.get(begins..begins + packed)?;
        let data = match method {
            0 => data.to_vec(),
            _ => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_PART).ok()?,
        };
        let name_of = String::from_utf8(file.get(at + 46..at + 46 + name)?.to_vec()).ok()?;
        parts.push((name_of, data));
        at += 46 + name + two(at + 30)? + two(at + 32)?;
    }
    Some(parts)
}

/// A PDF, by name, and its objects: each what stands between `obj` and `endobj`, with its data
/// unpacked. Object 1 is the first, and one that is not there is `null`.
pub struct Pdf {
    pub file: String,
    pub objects: Vec<Vec<u8>>,
}

/// Where these bytes stand first.
pub fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|own| own == what)
}

/// Every PDF of W7 whose objects are found. Those of an encrypted one are not.
pub fn pdfs() -> Vec<Pdf> {
    let apart = |(file, bytes): (String, Vec<u8>)| {
        let objects = objects_of(&bytes);
        let is_plain = find(&bytes, b"/Encrypt").is_none();
        let is_whole = is_plain && objects.iter().any(|object| is_a_catalog(object));
        is_whole.then_some(Pdf { file, objects })
    };
    all_that_end(".pdf").into_iter().filter_map(apart).collect()
}

fn is_a_catalog(object: &[u8]) -> bool {
    find(object, b"/Type/Catalog").is_some() || find(object, b"/Type /Catalog").is_some()
}

/// Where a name ends in a dictionary: `/Length`, and not `/Length1`.
fn after(dictionary: &[u8], name: &[u8]) -> Option<usize> {
    let long = name.len();
    let is_it = |own: &[u8]| own.starts_with(name) && !own[long].is_ascii_alphanumeric();
    Some(dictionary.windows(long + 1).position(is_it)? + long)
}

/// The number after a name in a dictionary.
fn number_after(dictionary: &[u8], name: &[u8]) -> Option<usize> {
    let digits = dictionary[after(dictionary, name)?..]
        .trim_ascii_start()
        .iter();
    let digits: Vec<u8> = digits.copied().take_while(u8::is_ascii_digit).collect();
    String::from_utf8(digits).ok()?.parse().ok()
}

fn objects_of(file: &[u8]) -> Vec<Vec<u8>> {
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let mut put = |number: usize, object: Vec<u8>| {
        if (1..=2_000).contains(&number) {
            objects.resize(objects.len().max(number), b"null".to_vec());
            objects[number - 1] = object;
        }
    };
    let mut at = 0;
    while let Some(begins) = find(&file[at..], b" 0 obj") {
        let begins = at + begins;
        let digits = file[..begins].iter().rev();
        let long = digits.take_while(|byte| byte.is_ascii_digit()).count();
        let number = std::str::from_utf8(&file[begins - long..begins]);
        let number = number.ok().and_then(|number| number.parse().ok());
        let rest = &file[begins + 6..];
        let Some(ends) = find(rest, b"endobj") else {
            break;
        };
        at = begins + 6 + ends;
        let object = unpacked(rest[..ends].trim_ascii());
        let own = |name: &[u8]| find(&object, name).is_some();
        if own(b"/ObjStm") {
            for (number, object) in inside(&object).unwrap_or_default() {
                put(number, object);
            }
        } else if !own(b"/XRef") {
            put(number.unwrap_or(0), object);
        }
    }
    objects
}

/// An object whose data is packed in the usual way, without that.
fn unpacked(object: &[u8]) -> Vec<u8> {
    let plain = || {
        let begins = find(object, b"stream")?;
        let head = String::from_utf8(object[..begins].to_vec()).ok()?;
        let filter = ["/Filter/FlateDecode", "/Filter /FlateDecode"];
        let filter = filter.into_iter().find(|filter| head.contains(filter))?;
        let data = &object[begins + 6..];
        let data = data.strip_prefix(b"\r").unwrap_or(data);
        let data = data.strip_prefix(b"\n")?;
        // It says itself where it ends.
        let data = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_PART).ok()?;
        Some(
            [
                head.replacen(filter, "", 1).as_bytes(),
                b"stream\n",
                &data,
                b"\nendstream",
            ]
            .concat(),
        )
    };
    plain().unwrap_or_else(|| object.to_vec())
}

/// The objects inside an object, and their numbers.
fn inside(object: &[u8]) -> Option<Vec<(usize, Vec<u8>)>> {
    let first = number_after(object, b"/First")?;
    let data = &object[find(object, b"stream\n")? + 7..];
    let data = data.strip_suffix(b"\nendstream")?;
    let numbers = std::str::from_utf8(data.get(..first)?).ok()?;
    let numbers: Vec<usize> = numbers
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    let pairs: Vec<_> = numbers
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[number, at]| (*number, *at))
        .collect();
    let ends = pairs
        .iter()
        .skip(1)
        .map(|(_, at)| *at)
        .chain([data.len() - first]);
    let object = |((number, at), end): (&(usize, usize), usize)| {
        Some((*number, data.get(first + at..first + end)?.to_vec()))
    };
    pairs.iter().zip(ends).map(object).collect()
}

/// A PDF of these objects, each where its table says, and as long as it says.
pub fn together(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = String::from("0000000000 65535 f \n");
    for (nth, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n", nth + 1).as_bytes());
        out.extend(with_its_length(object));
        out.extend(b"\nendobj\n");
    }
    let (at, size) = (out.len(), objects.len() + 1);
    let root = objects.iter().position(|object| is_a_catalog(object));
    let root = root.map_or(1, |nth| nth + 1);
    out.extend(format!("xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root {root} 0 R >>\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

fn with_its_length(object: &[u8]) -> Vec<u8> {
    let own = || {
        let begins = find(object, b"stream\n")?;
        let long = object.len().checked_sub(begins + 7 + 10)?;
        let name = after(&object[..begins], b"/Length")?;
        let rest = object[name..begins].iter();
        let old = rest
            .take_while(|byte| matches!(byte, b'0'..=b'9' | b' ' | b'R'))
            .count();
        let new = format!(" {long} ");
        let (before, after) = (&object[..name], &object[name + old..]);
        Some([before, new.as_bytes(), after].concat())
    };
    own().unwrap_or_else(|| object.to_vec())
}
