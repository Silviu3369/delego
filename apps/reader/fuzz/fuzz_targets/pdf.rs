//! The reader on arbitrary PDFs (M10 T10.6): it never panics, and Delego takes whatever it answers.
//!
//! The first byte says what the others are: 0 a file as it is; 1 what a page draws, with fonts, a
//! form, a picture, states and layers it may name; 2 the objects of a file, with `endobj` between
//! them. The last two are put into a file with the right lengths and the right table, so that what
//! is tried is the reader of the objects and of the page.
#![no_main]

use delego_domain::reading::{Format, check};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let file = match first % 3 {
        0 => rest.to_vec(),
        1 => page(rest),
        _ => together(&objects(rest)),
    };
    let said = delego_reader::read(Format::Pdf, &file);
    if let Err(nonsense) = check(Format::Pdf, &said.to_bytes()) {
        panic!("Delego does not take it: {}", nonsense.0);
    }
});

const BETWEEN: &[u8] = b"\nendobj\n";

fn objects(mut data: &[u8]) -> Vec<Vec<u8>> {
    let mut objects = Vec::new();
    while let Some(ends) = find(data, BETWEEN) {
        objects.push(data[..ends].to_vec());
        data = &data[ends + BETWEEN.len()..];
    }
    objects.push(data.to_vec());
    objects
}

/// A page that draws this, with one of everything it may name.
fn page(content: &[u8]) -> Vec<u8> {
    let held = |dictionary: &str, data: &[u8]| {
        let head = format!("<< /Length 0 {dictionary} >>\nstream\n");
        [head.as_bytes(), data, b"\nendstream"].concat()
    };
    let one = |text: &str| text.as_bytes().to_vec();
    together(&[
        one("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [12 0 R 13 0 R] /D << /OFF [13 0 R] >> >> >>"),
        one("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        one("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources 5 0 R >>"),
        held("", content),
        one("<< /Font << /F1 6 0 R /F2 7 0 R /F3 9 0 R >> /XObject << /X1 10 0 R /P1 11 0 R >> /ExtGState << /G1 << /ca 0 >> /G2 << /ca 0.5 /BM /Multiply >> /G3 << /SMask /None /Font [6 0 R 9] >> >> /Properties << /M1 12 0 R /M2 13 0 R >> >>"),
        one("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"),
        one("<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 98 /Widths [1000 500] /Resources << >> /Encoding << /Type /Encoding /Differences [97 /a /b] >> /CharProcs << /a 8 0 R /b 8 0 R >> >>"),
        held("", b"1000 0 0 0 750 750 d1 0 0 750 750 re f"),
        one("<< /Type /Font /Subtype /Type0 /BaseFont /Odd /Encoding /Identity-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Odd /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] /ToUnicode 14 0 R >>"),
        held("/Type /XObject /Subtype /Form /BBox [0 0 300 300] /Resources 5 0 R", b"BT /F1 9 Tf 10 10 Td (in a form) Tj ET"),
        held("/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray", b"\x00\xff\xff\x00"),
        one("<< /Type /OCG /Name (on) >>"),
        one("<< /Type /OCG /Name (off) >>"),
        held("", b"begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0000> <00FF> <0000> endbfrange endcmap"),
    ])
}

fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|own| own == what)
}

/// A PDF of these objects, each where its table says, and with data as long as it says.
fn together(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = String::from("0000000000 65535 f \n");
    for (nth, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n", nth + 1).as_bytes());
        out.extend(with_its_length(object));
        out.extend(BETWEEN);
    }
    let is_root = |object: &Vec<u8>| find(object, b"/Catalog").is_some();
    let root = objects.iter().position(is_root).map_or(1, |nth| nth + 1);
    let (at, size) = (out.len(), objects.len() + 1);
    out.extend(
        format!(
            "xref\n0 {size}\n{table}trailer\n<< /Size {size} /Root {root} 0 R >>\nstartxref\n{at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

fn with_its_length(object: &[u8]) -> Vec<u8> {
    let own = || {
        let begins = find(object, b"stream\n")?;
        let long = object.len().checked_sub(begins + 7 + 10)?;
        let is_it = |own: &[u8]| own.starts_with(b"/Length") && !own[7].is_ascii_alphanumeric();
        let name = object[..begins].windows(8).position(is_it)? + 7;
        let rest = object[name..begins].iter();
        let old = rest
            .take_while(|byte| matches!(byte, b'0'..=b'9' | b' ' | b'R'))
            .count();
        let new = format!(" {long} ");
        Some([&object[..name], new.as_bytes(), &object[name + old..]].concat())
    };
    own().unwrap_or_else(|| object.to_vec())
}
