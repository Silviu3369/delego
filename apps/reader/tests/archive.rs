//! The archive an Office file is (M10 T10.6, gate Q30): what it says of its parts is held against
//! the parts themselves, and one that two programs could read in two ways is refused.

use delego_domain::reading::{Format, Refusal, Why, said};
use delego_testkit::w7::crc32;

/// A part, and the ways its two entries may differ from what any program writes.
#[derive(Clone)]
struct Part {
    name: String,
    /// The name beside the part itself. The directory has `name`.
    name_there: Option<String>,
    bytes: Vec<u8>,
    flags: u16,
    method: u16,
    sum: u32,
    says: u32,
    /// The sizes and the place stand in the field for archives above 4 GiB.
    long: bool,
    /// The sum and the sizes beside the part itself. The directory has the ones above.
    there: Option<[u32; 3]>,
    /// What stands in front of it that no list has, and after its bytes.
    before: Vec<u8>,
    after: Vec<u8>,
}

fn part(name: &str, text: &str) -> Part {
    let bytes = text.as_bytes().to_vec();
    Part {
        name: name.into(),
        name_there: None,
        flags: 0x0800,
        method: 0,
        sum: crc32(&bytes),
        says: bytes.len() as u32,
        long: false,
        there: None,
        before: Vec::new(),
        after: Vec::new(),
        bytes,
    }
}

fn archive(parts: &[Part], comment: &[u8]) -> Vec<u8> {
    archive_with(parts, comment, b"", b"")
}

/// One with something between its parts and their list, and between that and the end record.
fn archive_with(parts: &[Part], comment: &[u8], unlisted: &[u8], after: &[u8]) -> Vec<u8> {
    let (mut file, mut directory) = (Vec::new(), Vec::new());
    for part in parts {
        file.extend(&part.before);
        let at = file.len() as u64;
        let packed = part.bytes.len() as u32;
        let there = part.name_there.as_ref().unwrap_or(&part.name);
        let head = |sum: u32, sizes: [u32; 2], name: &str, extra: u16| {
            let mut head = Vec::new();
            head.extend(20u16.to_le_bytes());
            head.extend(part.flags.to_le_bytes());
            head.extend(part.method.to_le_bytes());
            head.extend([0; 4]);
            head.extend(sum.to_le_bytes());
            head.extend(sizes[0].to_le_bytes());
            head.extend(sizes[1].to_le_bytes());
            head.extend((name.len() as u16).to_le_bytes());
            head.extend(extra.to_le_bytes());
            head
        };
        file.extend(b"PK\x03\x04");
        let [sum, packed_there, says] = part.there.unwrap_or([part.sum, packed, part.says]);
        let mut long_there = Vec::new();
        if part.long {
            // Here the long field has the sizes alone: unpacked, packed.
            long_there.extend([1, 0, 16, 0]);
            long_there.extend(u64::from(says).to_le_bytes());
            long_there.extend(u64::from(packed_there).to_le_bytes());
        }
        let sizes = if part.long {
            [u32::MAX; 2]
        } else {
            [packed_there, says]
        };
        file.extend(head(sum, sizes, there, long_there.len() as u16));
        file.extend(there.as_bytes());
        file.extend(long_there);
        file.extend(&part.bytes);
        file.extend(&part.after);
        let mut extra = Vec::new();
        let (mut sizes, mut place) = ([packed, part.says], at as u32);
        if part.long {
            // Another field first, then the long one: unpacked, packed, place.
            extra.extend([0x55, 0x54, 1, 0, 0, 1, 0, 24, 0]);
            for value in [u64::from(part.says), u64::from(packed), at] {
                extra.extend(value.to_le_bytes());
            }
            (sizes, place) = ([u32::MAX; 2], u32::MAX);
        }
        directory.extend(b"PK\x01\x02\x14\0");
        directory.extend(head(part.sum, sizes, &part.name, extra.len() as u16));
        directory.extend([0; 10]);
        directory.extend(place.to_le_bytes());
        directory.extend(part.name.as_bytes());
        directory.extend(extra);
    }
    file.extend(unlisted);
    let at = file.len() as u32;
    file.extend(&directory);
    file.extend(after);
    file.extend(b"PK\x05\x06\0\0\0\0");
    file.extend((parts.len() as u16).to_le_bytes());
    file.extend((parts.len() as u16).to_le_bytes());
    file.extend((directory.len() as u32).to_le_bytes());
    file.extend(at.to_le_bytes());
    file.extend((comment.len() as u16).to_le_bytes());
    file.extend(comment);
    file
}

const SHEET: &str = "xl/worksheets/sheet1.xml";

/// The parts of a workbook with the one word "belt" in it.
fn workbook() -> Vec<Part> {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let package = "http://schemas.openxmlformats.org/package/2006";
    let link = |kind: &str, target: &str| {
        format!(
            r#"<Relationships xmlns="{package}/relationships"><Relationship Id="r" Type="{rel}/{kind}" Target="{target}"/></Relationships>"#
        )
    };
    vec![
        part(
            "[Content_Types].xml",
            &format!(
                r#"<Types xmlns="{package}/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#
            ),
        ),
        part("_rels/.rels", &link("officeDocument", "xl/workbook.xml")),
        part(
            "xl/workbook.xml",
            &format!(
                r#"<workbook xmlns="{main}" xmlns:r="{rel}"><sheets><sheet name="Stock" r:id="r"/></sheets></workbook>"#
            ),
        ),
        part(
            "xl/_rels/workbook.xml.rels",
            &link("worksheet", "worksheets/sheet1.xml"),
        ),
        part(SHEET, &sheet("belt")),
    ]
}

fn sheet(word: &str) -> String {
    format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row><c t="str"><v>{word}</v></c></row></sheetData></worksheet>"#
    )
}

fn read(file: &[u8]) -> Result<String, Why> {
    match delego_reader::read(Format::Excel, file).expect("an answer") {
        said::Answer::Reading(reading) => Ok(reading.text),
        said::Answer::Refused(Refusal { why, .. }) => Err(why),
    }
}

/// The workbook with its sheet's part changed.
fn with(change: impl Fn(&mut Part)) -> Result<String, Why> {
    let mut parts = workbook();
    change(parts.last_mut().expect("the sheet"));
    read(&archive(&parts, b""))
}

#[test]
fn q29_an_archive_is_read_however_a_program_writes_it() {
    assert_eq!(with(|_| {}).as_deref(), Ok("belt"));
    assert_eq!(with(|sheet| sheet.long = true).as_deref(), Ok("belt"));
    // Its sum and sizes stand after the part, for a program that writes and does not go back:
    // with the mark of what they are or without it, and in the long form.
    for mark in [b"PK\x07\x08".as_slice(), b""] {
        for long in [false, true] {
            for there in [Some([0; 3]), None] {
                let after = with(|sheet| written_through(sheet, mark, long, there));
                assert_eq!(after.as_deref(), Ok("belt"), "{mark:?} {long} {there:?}");
            }
        }
    }
    // Some programs write the end record of archives above 4 GiB for every one.
    let whole = archive_with(&workbook(), b"", b"", &long_end(&workbook(), 0));
    assert_eq!(read(&whole).as_deref(), Ok("belt"));
    let mut parts = workbook();
    parts.push(part("xl/", ""));
    parts.push(part("customXml/item1.xml", "not XML at all"));
    parts[4].name = "XL/Worksheets/Sheet1.XML".into();
    // A comment with an end record inside it: the archive's own end is the one that fits.
    let comment = [b"PK\x05\x06".as_slice(), &[0; 30]].concat();
    assert_eq!(read(&archive(&parts, &comment)).as_deref(), Ok("belt"));
}

#[test]
fn q30_a_part_that_is_not_what_the_archive_says_is_damaged() {
    let damaged = Err(Why::Damaged);
    assert_eq!(with(|sheet| sheet.sum ^= 1), damaged, "another sum");
    assert_eq!(with(|sheet| sheet.says -= 1), damaged, "longer than said");
    assert_eq!(with(|sheet| sheet.says += 1), damaged, "shorter than said");
    assert_eq!(with(|sheet| sheet.method = 8), damaged, "not packed so");
    assert_eq!(
        with(|sheet| sheet.method = 14),
        damaged,
        "a packing unknown"
    );
    let renamed = with(|sheet| sheet.name_there = Some("xl/worksheets/sheet2.xml".into()));
    assert_eq!(renamed, damaged, "two names for one part");
    assert_eq!(
        with(|sheet| sheet.name = "xl/a.xml".into()),
        damaged,
        "gone"
    );
    let letters = with(|sheet| {
        let at = sheet.bytes.windows(4).position(|word| word == b"belt");
        sheet.bytes[at.expect("belt")] = 0xFF;
        sheet.sum = crc32(&sheet.bytes);
    });
    assert_eq!(letters, damaged, "no letters");
    assert_eq!(with(|sheet| sheet.flags |= 1), Err(Why::Password));

    // What stands before a part says something else of it than the list at the end.
    let whole = archive(&workbook(), b"");
    let name = whole
        .windows(SHEET.len())
        .position(|word| word == SHEET.as_bytes());
    let header = name.expect("the sheet's own header") - 30;
    for (at, about) in [
        (6, "it has a password"),
        (8, "it is packed another way"),
        (14, "it has another sum"),
        (18, "it is longer"),
        (22, "it unpacks to more"),
    ] {
        let mut file = whole.clone();
        file[header + at] ^= 1;
        assert_eq!(read(&file), damaged, "{about}");
    }
}

/// A part whose sum and sizes stand after its bytes.
fn written_through(part: &mut Part, mark: &[u8], long: bool, there: Option<[u32; 3]>) {
    part.flags |= 8;
    part.there = there;
    part.after = [mark, &part.sum.to_le_bytes()].concat();
    for size in [part.bytes.len() as u32, part.says] {
        part.after.extend(size.to_le_bytes());
        part.after
            .extend([0; 4].iter().take(if long { 4 } else { 0 }));
    }
}

/// The end record of an archive above 4 GiB and what points to it, with this added to where it says
/// it stands.
fn long_end(parts: &[Part], wrong: u64) -> Vec<u8> {
    let plain = archive(parts, b"");
    let number = |at: usize| u32::from_le_bytes(plain[at..at + 4].try_into().expect("four"));
    let end = plain.len() - 22;
    let (size, at) = (u64::from(number(end + 12)), u64::from(number(end + 16)));
    let mut record = b"PK\x06\x06".to_vec();
    record.extend(44u64.to_le_bytes());
    record.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for value in [parts.len() as u64, parts.len() as u64, size, at] {
        record.extend(value.to_le_bytes());
    }
    record.extend(b"PK\x06\x07\0\0\0\0");
    record.extend((at + size).wrapping_add(wrong).to_le_bytes());
    record.extend([1, 0, 0, 0]);
    record
}

/// Whatever stands in an archive and is on no list is something another program may find.
#[test]
fn q30_bytes_that_no_list_of_an_archive_has_are_damage() {
    let damaged = Err(Why::Damaged);
    let plain = archive(&workbook(), b"");
    let hidden = &plain[..60];
    for at in 0..workbook().len() {
        let mut parts = workbook();
        parts[at].after = hidden.to_vec();
        assert_eq!(read(&archive(&parts, b"")), damaged, "after part {at}");
    }
    let first = with(|_| {});
    assert_eq!(first.as_deref(), Ok("belt"));
    let mut parts = workbook();
    parts.push(part("xl/", ""));
    parts[5].after = b"x".to_vec();
    assert_eq!(read(&archive(&parts, b"")), damaged, "after a folder");
    let unlisted = archive_with(&workbook(), b"", b"x", b"");
    assert_eq!(read(&unlisted), damaged, "before the list");
    let after = archive_with(&workbook(), b"", b"", b"x");
    assert_eq!(read(&after), damaged, "after the list");
    for (wrong, about) in [
        (1, "it points elsewhere"),
        (u64::MAX, "it points before it"),
    ] {
        let end = long_end(&workbook(), wrong);
        let file = archive_with(&workbook(), b"", b"", &end);
        assert_eq!(read(&file), damaged, "{about}");
    }
    let mut end = long_end(&workbook(), 0);
    end[24] += 1;
    let file = archive_with(&workbook(), b"", b"", &end);
    assert_eq!(read(&file), damaged, "it counts other parts");
    // Two parts in one place: the list has the last one stand where the one before it does.
    let mut parts = workbook();
    parts.insert(4, part("xl/worksheets/sheet1.xmm", &sheet("CANARY")));
    let mut file = archive(&parts, b"");
    let named = |file: &[u8], name: &str| {
        file.windows(name.len())
            .rposition(|at| at == name.as_bytes())
    };
    let [one, other] =
        ["xl/worksheets/sheet1.xmm", SHEET].map(|name| named(&file, name).expect("listed"));
    let place: [u8; 4] = file[one - 4..one].try_into().expect("its place");
    file[other - 4..other].copy_from_slice(&place);
    assert_eq!(read(&file), damaged, "two in one place");
}

/// What a program puts after a part's bytes is what the list says of them.
#[test]
fn q30_a_sum_that_stands_after_a_part_and_is_another_is_damage() {
    let mark = b"PK\x07\x08";
    for at in [4, 8, 12] {
        let changed = with(|sheet| {
            written_through(sheet, mark, false, Some([0; 3]));
            sheet.after[at] ^= 1;
        });
        assert_eq!(changed, Err(Why::Damaged), "{at}");
    }
    let none = with(|sheet| {
        written_through(sheet, mark, false, Some([0; 3]));
        sheet.after.clear();
    });
    assert_eq!(none, Err(Why::Damaged), "nothing after it");
    // Beside the part they are either not said, or the same.
    for there in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
        let other = with(|sheet| written_through(sheet, mark, false, Some(there)));
        assert_eq!(other, Err(Why::Damaged), "{there:?}");
    }
}

/// Two parts with one name: which of them a program reads is its own choice, so what Delego reads
/// may not be what the person saw.
#[test]
fn q30_an_archive_with_one_name_twice_is_damaged() {
    for name in [SHEET, "xl/Worksheets/SHEET1.xml"] {
        let mut parts = workbook();
        parts.push(part(name, &sheet("CANARY")));
        assert_eq!(read(&archive(&parts, b"")), Err(Why::Damaged), "{name}");
    }
}

/// Excel finds a part whatever way its name is written, and so does Delego.
#[test]
fn q29_a_part_is_found_however_its_name_is_written() {
    for target in [
        "/xl/worksheets/%73heet1.xml",
        "WORKSHEETS/Sheet1.XML",
        r"..\xl\worksheets\sheet1.xml",
        "./worksheets//sheet1.xml",
    ] {
        let mut parts = workbook();
        relink(&mut parts[3], "worksheets/sheet1.xml", target);
        assert_eq!(
            read(&archive(&parts, b"")).as_deref(),
            Ok("belt"),
            "{target}"
        );
        // And the part itself, where the name that names it is plain.
        let mut parts = workbook();
        parts[4].name = format!(
            "xl/{}",
            target.trim_start_matches(['/', '.', 'x', 'l', '\\'])
        );
        assert_eq!(
            read(&archive(&parts, b"")).as_deref(),
            Ok("belt"),
            "{target}"
        );
    }
}

/// A part's text changed, and its size and sum with it.
fn relink(part: &mut Part, from: &str, to: &str) {
    let text = String::from_utf8(part.bytes.clone()).expect("text");
    assert!(text.contains(from), "no {from}");
    let name = part.name.clone();
    *part = self::part(&name, &text.replacen(from, to, 1));
}

/// Two names of one part are one name twice, as Excel holds them to be. So are two that no
/// program tells apart in the list of what parts are, and in that of a part's relationships.
#[test]
fn q30_an_archive_with_two_ways_to_read_it_is_damaged() {
    for name in [
        "xl/worksheets/%73heet1.xml",
        r"xl\worksheets\sheet1.xml",
        "/xl/worksheets/sheet1.xml",
        "xl/worksheets/./sheet1.xml",
        "xl/x/../worksheets/sheet1.xml",
        // Names that are none.
        "xl/worksheets%2Fother.xml",
        "xl/worksheets%5cother.xml",
        "xl/other%00.xml",
        "xl/other%FF.xml",
    ] {
        let mut parts = workbook();
        parts.push(part(name, &sheet("CANARY")));
        assert_eq!(read(&archive(&parts, b"")), Err(Why::Damaged), "{name}");
    }
    let mut changed = Vec::new();
    let kind = r#"ContentType="application/xml"/>"#;
    for twice in [
        format!(r#"<Override PartName="/XL/workbook.xml" {kind}"#),
        format!(r#"<Default Extension="a" {kind}<Default Extension="A" {kind}"#),
    ] {
        changed.push((0, "</Types>", format!("{twice}</Types>")));
    }
    let link = r#"<Relationship Id="r" Type="odd" Target="odd"/></Relationships>"#;
    changed.push((3, "</Relationships>", link.to_string()));
    // Two forms of a thing, where no program looks for them.
    let forms = r#"<AlternateContent xmlns="http://schemas.openxmlformats.org/markup-compatibility/2006"/></Relationships>"#;
    changed.push((3, "</Relationships>", forms.to_string()));
    for (at, from, to) in changed {
        let mut parts = workbook();
        relink(&mut parts[at], from, &to);
        assert_eq!(read(&archive(&parts, b"")), Err(Why::Damaged), "{to}");
    }
}

/// What a relationship is stands in the whole of its kind. Excel looks past any other.
#[test]
fn q30_a_relationship_of_another_kind_is_not_one_of_office() {
    let known = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
    for kind in [
        "http://schemas.openxmlformats.org/odd/worksheet",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/odd/worksheet",
        "http://schemas.microsoft.com/office/2017/10/relationships/worksheet",
        "worksheet",
    ] {
        let mut parts = workbook();
        relink(&mut parts[3], known, kind);
        assert!(read(&archive(&parts, b"")).is_err(), "{kind}");
    }
}

#[test]
fn q30_a_part_with_more_relationships_than_any_file_ends() {
    let mut parts = workbook();
    let more: String = (0..100_001).map(|n| format!(r#"<R Id="{n}"/>"#)).collect();
    relink(
        &mut parts[3],
        "</Relationships>",
        &(more + "</Relationships>"),
    );
    assert_eq!(read(&archive(&parts, b"")), Err(Why::TooLarge));
}

/// Wherever a file is cut, and whatever stands after its end, it is refused.
#[test]
fn q30_a_file_cut_anywhere_is_refused() {
    let whole = archive(&workbook(), b"");
    for length in 0..whole.len() {
        let why = read(&whole[..length]).expect_err("cut");
        let expected = if length < 4 {
            Why::NotItsFormat
        } else {
            Why::Damaged
        };
        assert_eq!(why, expected, "{length} bytes");
    }
    let longer = [&whole, b"more".as_slice()].concat();
    assert_eq!(read(&longer), Err(Why::Damaged));
}
