//! W7's Office files taken apart, so that a test can change a part and put the file together again.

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
        Format::Pdf => panic!("a PDF has no parts"),
    };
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
    let apart =
        |(file, bytes): (String, Vec<u8>)| parts_of(&bytes).map(|parts| Apart { file, parts });
    files.into_iter().filter_map(apart).collect()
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
