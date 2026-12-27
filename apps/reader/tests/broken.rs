//! Files broken at random (M10 T10.6, gate Q30): W7's own files with some of their XML, or of the
//! objects of a PDF, cut out, doubled, moved or given other values, and put together again so that
//! the archive is whole, or the PDF's table of objects. The
//! reader ends each with an answer Delego takes: a reading or a reason, never a panic, and never
//! places or counts that do not fit the text.
//!
//! The same files are broken in the same way each time. `apps/reader/fuzz` goes further.

mod parts;

use delego_domain::reading::{Answer, Format, check};
use delego_testkit::w7::{self, archive};
use parts::{Apart, Pdf, office_files, pdfs, together};
use std::panic::catch_unwind;

/// Numbers that look random and are the same on every computer (SplitMix64).
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut n = self.0;
        n = (n ^ (n >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        n ^ (n >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }

    fn one_of<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Values that are at an edge of what a number, a name or a yes may be.
const VALUES: [&str; 22] = [
    "",
    "0",
    "-1",
    "1",
    "2",
    "65535",
    "4294967296",
    "-20000",
    "99999999999999999999",
    "1e308",
    "NaN",
    "inf",
    "0.05",
    "true",
    "off",
    "auto",
    "FFFFFF",
    "exact",
    "A1:XFD1048576",
    "XFE1",
    "r1",
    "\u{202E}",
];

/// Text where a letter, a tag or nothing may stand.
const TEXTS: [&str; 14] = [
    "&#1;",
    "&#0;",
    "&#xE000;",
    "&#x110000;",
    "&amp;",
    "&nbsp;",
    "<!--x-->",
    "<![CDATA[<w:t>]]>",
    "<?x?>",
    "\u{200B}",
    "\n",
    "]]>",
    "<w:t>",
    "</w:p>",
];

/// Where the tags of a part begin, and where each ends.
fn tags(text: &str) -> Vec<(usize, usize)> {
    let begins = text.match_indices('<').map(|(at, _)| at);
    begins
        .filter_map(|at| Some((at, at + text[at..].find('>')? + 1)))
        .collect()
}

/// Where the values of attributes stand.
fn values(text: &str) -> Vec<(usize, usize)> {
    let begins = text.match_indices("=\"").map(|(at, _)| at + 2);
    begins
        .filter_map(|at| Some((at, at + text[at..].find('"')?)))
        .collect()
}

/// What may stand anywhere in a PDF, and what an instruction of a page may be.
const PDF_VALUES: [&str; 30] = [
    "0",
    "-1",
    "1",
    "2",
    "65536",
    "4294967296",
    "-99999999999999999999",
    "340282360000000000000000000000000000000.0",
    "0.0000001",
    ".",
    "-",
    "1e9",
    "null",
    "true",
    "/X",
    "()",
    "<>",
    "<0041>",
    "[]",
    "[(x) -99999999 (y)]",
    "<<>>",
    "5 0 R",
    "999 0 R",
    "%",
    "[",
    "<<",
    "(",
    ")",
    "\u{0}",
    "endstream",
];
const INSTRUCTIONS: [&str; 26] = [
    " q ",
    " Q ",
    " BT ",
    " ET ",
    " BT ET ",
    " /F1 0 Tf ",
    " 3 Tr ",
    " 7 Tr ",
    " 0 Tz ",
    " -900 Tc ",
    " 99999999 0 0 99999999 0 0 cm ",
    " 0 0 0 0 0 0 cm ",
    " -1 0 0 1 0 0 cm ",
    " 1 0 0 1 0 0 Tm ",
    " 0 0 9999 9999 re f ",
    " 0 0 1 1 re W n ",
    " W n ",
    " (x) Tj ",
    " T* ",
    " 1 1 1 rg ",
    " /OC /X BDC ",
    " EMC ",
    " BI /W 1 /H 1 /BPC 8 /CS /G ID x EI ",
    " /X Do ",
    " 1 g ",
    " f ",
];

/// The words of a PDF: names, numbers, texts, and the signs between them.
fn words_of(data: &[u8]) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let is_sign = |byte: &u8| b"()<>[]/%{}".contains(byte);
        let long = match data[at] {
            byte if byte.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'(' => data[at..]
                .iter()
                .position(|byte| *byte == b')')
                .map_or(1, |end| end + 1),
            byte if is_sign(&byte) && byte != b'/' => 1,
            _ => {
                let is_over = |byte: &u8| byte.is_ascii_whitespace() || is_sign(byte);
                let rest = data[at + 1..].iter().position(is_over);
                1 + rest.unwrap_or(data.len() - at - 1)
            }
        };
        words.push((at, at + long));
        at += long;
    }
    words
}

/// Whether a word is an instruction of a page, and not something that is given to one.
fn is_an_instruction(word: &[u8]) -> bool {
    let is_name = |byte: &u8| byte.is_ascii_alphabetic() || matches!(byte, b'*' | b'\'' | b'"');
    word.iter().all(is_name) && !matches!(word, b"true" | b"false" | b"null")
}

/// Breaks it so that it can still be taken apart: a whole instruction is gone, is there twice or
/// stands elsewhere, a number is another number, or a name another name.
fn change_object(object: &mut Vec<u8>, numbers: &mut Numbers) {
    let words = words_of(&object[..object.len().min(20_000)]);
    let word = |(from, to): (usize, usize)| &object[from..to];
    let ends = words.iter().filter(|at| is_an_instruction(word(**at)));
    let ends: Vec<usize> = [0].into_iter().chain(ends.map(|(_, to)| *to)).collect();
    let kind = |is: fn(&u8) -> bool| {
        let own = words.iter().copied().filter(|at| is(&word(*at)[0]));
        own.collect::<Vec<_>>()
    };
    let (names, figures) = (
        kind(|b| *b == b'/'),
        kind(|b| b.is_ascii_digit() || *b == b'-'),
    );
    let nth = numbers.below(ends.len().saturating_sub(1));
    let (other, own) = (ends[numbers.below(ends.len())], ends.get(nth..nth + 2));
    match (numbers.below(6), own) {
        (0, Some(own)) => drop(object.splice(own[0]..own[1], *b" ")),
        (1 | 2, Some(own)) => {
            let own = object[own[0]..own[1]].to_vec();
            object.splice(other..other, own);
        }
        (3, Some(_)) => drop(object.splice(other..other, numbers.one_of(&INSTRUCTIONS).bytes())),
        (4, _) if names.len() > 1 => {
            let (one, other) = (
                names[numbers.below(names.len())],
                names[numbers.below(names.len())],
            );
            let other = object[other.0..other.1].to_vec();
            object.splice(one.0..one.1, other);
        }
        _ if !figures.is_empty() => {
            let (from, to) = figures[numbers.below(figures.len())];
            object.splice(from..to, numbers.one_of(&PDF_VALUES[..9]).bytes());
        }
        _ => {}
    }
}

fn break_object(object: &mut Vec<u8>, numbers: &mut Numbers) {
    // Of the data of a font or a picture only the beginning is taken for words.
    let words = words_of(&object[..object.len().min(20_000)]);
    if words.is_empty() {
        return;
    }
    let (from, to) = words[numbers.below(words.len())];
    let (other, _) = words[numbers.below(words.len())];
    let (first, last) = (from.min(other), from.max(other));
    let mut put = |range: std::ops::Range<usize>, new: &[u8]| {
        object.splice(range, new.iter().copied());
    };
    let is_page = numbers.below(3) != 0;
    match numbers.below(10) {
        0 => put(from..to, b" "),
        1 => put(first..last, b" "),
        2 => {
            let between = object[first..last].to_vec();
            if between.len() < 4_000 {
                object.splice(first..first, between);
            }
        }
        3 => {
            let word = [b" ", &object[from..to], b" "].concat();
            object.splice(other..other, word);
        }
        4 | 5 if is_page => put(to..to, numbers.one_of(&INSTRUCTIONS).as_bytes()),
        6 if numbers.below(4) == 0 => object.truncate(from),
        7 => {
            let at = numbers.below(object.len());
            object[at] ^= 1 << numbers.below(8);
        }
        _ => put(
            from..to,
            format!(" {} ", numbers.one_of(&PDF_VALUES)).as_bytes(),
        ),
    }
}

/// Breaks one object of the file in one to three places: half of the time one that draws words.
fn broken_pdf(pdf: &Pdf, numbers: &mut Numbers) -> Vec<u8> {
    let mut objects = pdf.objects.clone();
    let draws = |object: &Vec<u8>| parts::find(object, b" Tf").is_some();
    let all: Vec<usize> = (0..objects.len()).collect();
    let drawing: Vec<usize> = all
        .iter()
        .copied()
        .filter(|n| draws(&objects[*n]))
        .collect();
    let from = match numbers.below(2) == 0 && !drawing.is_empty() {
        true => &drawing,
        false => &all,
    };
    let which = from[numbers.below(from.len())];
    for _ in 0..1 + numbers.below(3) {
        match numbers.below(4) {
            0 => break_object(&mut objects[which], numbers),
            _ => change_object(&mut objects[which], numbers),
        }
    }
    together(&objects)
}

fn break_once(text: &mut String, numbers: &mut Numbers) {
    let tags = tags(text);
    if tags.is_empty() {
        return;
    }
    let (from, to) = tags[numbers.below(tags.len())];
    let (other, _) = tags[numbers.below(tags.len())];
    let (first, last) = (from.min(other), from.max(other));
    let (tag, between) = (text[from..to].to_string(), text[first..last].to_string());
    match numbers.below(8) {
        // A tag is gone, is there twice, or stands elsewhere too.
        0 => text.replace_range(from..to, ""),
        1 => text.insert_str(from, &tag),
        2 => text.insert_str(other, &tag),
        // All between two tags is gone, or stands there twice.
        3 => text.replace_range(first..last, ""),
        4 if between.len() < 4_000 => text.insert_str(first, &between),
        5 => text.insert_str(to, numbers.one_of(&TEXTS)),
        // It ends in the middle.
        6 if numbers.below(4) == 0 => text.truncate(from),
        _ => {
            let values = values(text);
            if !values.is_empty() {
                let (from, to) = values[numbers.below(values.len())];
                text.replace_range(from..to, numbers.one_of(&VALUES));
            }
        }
    }
}

/// Breaks one part of the file in one to three places.
fn broken(file: &Apart, numbers: &mut Numbers) -> Vec<u8> {
    let mut parts = file.parts.clone();
    let which = numbers.below(parts.len());
    let part = &mut parts[which].1;
    if let Ok(mut text) = String::from_utf8(part.clone()) {
        for _ in 0..1 + numbers.below(3) {
            break_once(&mut text, numbers);
        }
        *part = text.into_bytes();
    }
    archive(&parts)
}

/// Gives a broken copy, by what the numbers say.
type Break = dyn Fn(&mut Numbers) -> Vec<u8> + Send + Sync;

/// A file, and how it is broken.
struct Breaks {
    file: String,
    how: Box<Break>,
}

fn files_to_break(format: Format) -> Vec<Breaks> {
    let office = |own: Apart| Breaks {
        file: own.file.clone(),
        how: Box::new(move |numbers| broken(&own, numbers)),
    };
    let pdf = |own: Pdf| Breaks {
        file: own.file.clone(),
        how: Box::new(move |numbers| broken_pdf(&own, numbers)),
    };
    match format {
        Format::Pdf => pdfs().into_iter().map(pdf).collect(),
        _ => office_files(format).into_iter().map(office).collect(),
    }
}

/// How many of a file's broken copies are read, and how many refused.
fn read_broken_one(format: Format, file: &Breaks, seed: u64, times: u32) -> [u32; 2] {
    let mut ends = [0, 0];
    for time in 0..times {
        let bytes = (file.how)(&mut Numbers(seed << 32 | u64::from(time)));
        let name = format!("{} broken the {time}th time", file.file);
        let said = catch_unwind(|| delego_reader::read(format, &bytes));
        let said = said.unwrap_or_else(|_| panic!("{name}: the reader panicked"));
        let said = said.to_bytes();
        match check(format, &said) {
            Ok(Answer::Reading(_)) => ends[0] += 1,
            Ok(Answer::Refused(_)) => ends[1] += 1,
            Err(nonsense) => panic!("{name}: Delego does not take it: {}", nonsense.0),
        }
    }
    ends
}

fn read_broken(format: Format, times: u32) {
    let files = files_to_break(format);
    assert!(files.len() > 10, "W7's files were found");
    let seeded: Vec<_> = (0u64..).zip(&files).collect();
    let ends = std::thread::scope(|scope| {
        let some = seeded.chunks(files.len().div_ceil(4)).map(|some| {
            let one = |(n, file): &(u64, &Breaks)| read_broken_one(format, file, *n, times);
            scope.spawn(move || some.iter().map(one).collect::<Vec<_>>())
        });
        let some: Vec<_> = some.collect();
        let ends = some
            .into_iter()
            .map(|some| some.join().expect("each has its answer"));
        ends.collect::<Vec<_>>().concat()
    });
    let [read, refused] = [0, 1].map(|n| ends.iter().map(|ends| ends[n]).sum::<u32>());
    println!("{format:?}: {read} read, {refused} refused");
    // The files are broken, and not all in the same way.
    assert!(
        read * 10 > refused && refused * 10 > read,
        "{read} {refused}"
    );
}

#[test]
fn q30_a_word_file_broken_at_random_ends_with_an_answer() {
    read_broken(Format::Word, 40);
}

#[test]
fn q30_an_excel_file_broken_at_random_ends_with_an_answer() {
    read_broken(Format::Excel, 60);
}

/// Taken apart and put together again they are read as before: what is broken below is only what
/// was meant to be.
#[test]
fn a_pdf_put_together_again_is_read_as_before() {
    let files = pdfs();
    let from_programs = files
        .iter()
        .filter(|own| w7::w7_dir().join("files").join(&own.file).exists());
    let mut count = 0;
    for own in from_programs {
        let read = |bytes: &[u8]| delego_reader::read(Format::Pdf, bytes).to_bytes();
        let before = read(&w7::w7_file("files", &own.file));
        assert_eq!(read(&together(&own.objects)), before, "{}", own.file);
        count += 1;
    }
    assert_eq!(count, 12);
}

#[test]
fn q30_a_pdf_broken_at_random_ends_with_an_answer() {
    read_broken(Format::Pdf, 40);
}
