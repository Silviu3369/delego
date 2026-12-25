//! Files broken at random (M10 T10.6, gate Q30): W7's own files with some of their XML cut out,
//! doubled, moved or given other values, and put together again so that the archive is whole. The
//! reader ends each with an answer Delego takes: a reading or a reason, never a panic, and never
//! places or counts that do not fit the text.
//!
//! The same files are broken in the same way each time. `apps/reader/fuzz` goes further.

mod parts;

use delego_domain::reading::{Answer, Format, check};
use delego_testkit::w7::archive;
use parts::{Apart, office_files};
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

/// How many of a file's broken copies are read, and how many refused.
fn read_broken_one(format: Format, file: &Apart, seed: u64, times: u32) -> [u32; 2] {
    let mut ends = [0, 0];
    for time in 0..times {
        let bytes = broken(file, &mut Numbers(seed << 32 | u64::from(time)));
        let name = format!("{} broken the {time}th time", file.file);
        let said = catch_unwind(|| delego_reader::read(format, &bytes));
        let said = said.unwrap_or_else(|_| panic!("{name}: the reader panicked"));
        let said = said.expect("a format the reader knows").to_bytes();
        match check(format, &said) {
            Ok(Answer::Reading(_)) => ends[0] += 1,
            Ok(Answer::Refused(_)) => ends[1] += 1,
            Err(nonsense) => panic!("{name}: Delego does not take it: {}", nonsense.0),
        }
    }
    ends
}

fn read_broken(format: Format, times: u32) {
    let files = office_files(format);
    assert!(files.len() > 10, "W7's files were found");
    let seeded: Vec<_> = (0u64..).zip(&files).collect();
    let ends = std::thread::scope(|scope| {
        let some = seeded.chunks(files.len().div_ceil(4)).map(|some| {
            let one = |(n, file): &(u64, &Apart)| read_broken_one(format, file, *n, times);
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
