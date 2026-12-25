//! The reader on arbitrary Word and Excel files (M10 T10.6): it never panics, and Delego takes
//! whatever it answers.
//!
//! The first byte says what the others are: 0 and 1 an archive as it is, 2 and 3 the parts of one,
//! each a name, a line's end and its text, with a byte no text has between them. Those are put into
//! an archive with the right sums, so that what is tried is the reader of the parts.
#![no_main]

use delego_domain::reading::{Format, check};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let format = if first % 2 == 0 {
        Format::Word
    } else {
        Format::Excel
    };
    let file = if first % 4 < 2 {
        rest.to_vec()
    } else {
        let parts = rest.split(|byte| *byte == 0xFF).filter_map(|part| {
            let end = part.iter().position(|byte| *byte == b'\n')?;
            let name = std::str::from_utf8(&part[..end]).ok()?;
            Some((name.to_string(), part[end + 1..].to_vec()))
        });
        archive(&parts.collect::<Vec<_>>())
    };
    let said = delego_reader::read(format, &file).expect("a format the reader knows");
    if let Err(nonsense) = check(format, &said.to_bytes()) {
        panic!("Delego does not take it: {}", nonsense.0);
    }
});

/// An archive of these parts, none of them packed.
fn archive(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut file, mut directory) = (Vec::new(), Vec::new());
    for (name, text) in parts {
        let at = file.len() as u32;
        let mut head = [20u16, 0x0800, 0, 0, 0].map(u16::to_le_bytes).concat();
        head.extend(sum(text).to_le_bytes());
        head.extend([text.len() as u32; 2].map(u32::to_le_bytes).concat());
        head.extend([name.len() as u16, 0].map(u16::to_le_bytes).concat());
        file.extend(b"PK\x03\x04");
        file.extend(&head);
        file.extend(name.as_bytes());
        file.extend(text);
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(&head);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let (at, long) = (file.len() as u32, directory.len() as u32);
    file.extend(directory);
    file.extend(b"PK\x05\x06\0\0\0\0");
    file.extend([parts.len() as u16; 2].map(u16::to_le_bytes).concat());
    file.extend([long, at].map(u32::to_le_bytes).concat());
    file.extend([0; 2]);
    file
}

/// The sum an archive keeps of each part (CRC-32).
fn sum(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            if sum & 1 == 1 {
                0xEDB8_8320 ^ (sum >> 1)
            } else {
                sum >> 1
            }
        })
    })
}
