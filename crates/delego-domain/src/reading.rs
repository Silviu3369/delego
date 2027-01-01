//! What Delego and its reader say to each other (ADR-037, 5 to 8): a file's format and bytes go
//! in, one answer comes back.
//!
//! The reader opens files a stranger may have made, so whatever it answers is untrusted.
//! [`check`] is the only way to a [`Reading`], and it takes an answer whole or not at all: its
//! shape with no field Delego does not know, its sizes, its characters, and places that follow
//! one another and cover the text exactly. What it finds wrong is said in Delego's own words,
//! never with a word of the answer.
//!
//! An answer is the length of its words (four bytes), its words as JSON, then the reading's text
//! as it is. The text stands outside the JSON because there a tab or a line break takes two
//! bytes, and a sheet inside every limit could then be too long for an answer.
//!
//! Only bytes and types here: no I/O, and no parser of any format.

use crate::text::{is_blank, is_invisible};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The largest file read (ADR-037, 11).
pub const MAX_FILE: usize = 16 << 20;
/// The longest answer taken (ADR-037, 5).
pub const MAX_ANSWER: usize = 16 << 20;
/// The most text a reading may hold.
pub const MAX_TEXT: usize = 8 << 20;
pub const MAX_PAGES: u32 = 2_000;
pub const MAX_SHEETS: u32 = 200;
pub const MAX_ROWS: u32 = 200_000;
/// The last row and column of any sheet: what the format itself can number.
pub const LAST_ROW: u32 = 1_048_576;
pub const LAST_COLUMN: u32 = 16_384;
/// The longest name of a sheet, in characters. Excel's own limit is 31; other programs go past it.
pub const MAX_SHEET_NAME: usize = 255;

/// The formats the reader knows. The four text formats have no reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Word,
    Excel,
}

impl Format {
    /// As the database keeps it.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Word => "WORD",
            Format::Excel => "EXCEL",
        }
    }

    pub fn parse(text: &str) -> Option<Format> {
        [Format::Pdf, Format::Word, Format::Excel]
            .into_iter()
            .find(|format| format.as_str() == text)
    }

    fn code(self) -> u8 {
        match self {
            Format::Pdf => 1,
            Format::Word => 2,
            Format::Excel => 3,
        }
    }
}

// ------------------------------------------------------------------------- the two pipes

/// What goes before a file's bytes: its format and its length. `None` when it is above
/// [`MAX_FILE`].
pub fn request_head(format: Format, bytes: usize) -> Option<[u8; 5]> {
    let length = u32::try_from(bytes).ok().filter(|_| bytes <= MAX_FILE)?;
    let [a, b, c, d] = length.to_le_bytes();
    Some([format.code(), a, b, c, d])
}

/// The format and the length a request's head names, for the reader.
pub fn request_format(head: [u8; 5]) -> Option<(Format, usize)> {
    let [code, a, b, c, d] = head;
    let format = [Format::Pdf, Format::Word, Format::Excel]
        .into_iter()
        .find(|format| format.code() == code)?;
    let bytes = usize::try_from(u32::from_le_bytes([a, b, c, d])).ok()?;
    (bytes <= MAX_FILE).then_some((format, bytes))
}

/// An answer with its length before it, as the reader writes it. `None` when it is above
/// [`MAX_ANSWER`].
pub fn answer_frame(answer: &[u8]) -> Option<Vec<u8>> {
    let length = u32::try_from(answer.len())
        .ok()
        .filter(|_| answer.len() <= MAX_ANSWER)?;
    let mut frame = Vec::with_capacity(answer.len() + 4);
    frame.extend_from_slice(&length.to_le_bytes());
    frame.extend_from_slice(answer);
    Some(frame)
}

/// The most the reader gives in one write.
pub const PIECE: usize = 64 << 10;

/// Gives a framed answer, a piece at a time. Windows keeps all of one write in memory of its own
/// until it is read, however little the pipe was made to hold, and counts it as the writer's: an
/// answer of more than 2 MiB written at once would end its reader for what it holds.
pub fn give_answer(output: &mut impl std::io::Write, frame: &[u8]) -> std::io::Result<()> {
    for piece in frame.chunks(PIECE) {
        output.write_all(piece)?;
    }
    output.flush()
}

/// The length an answer says it has. `None` when no answer has it: nothing is then read.
pub fn answer_length(head: [u8; 4]) -> Option<usize> {
    let bytes = usize::try_from(u32::from_le_bytes(head)).ok()?;
    (1..=MAX_ANSWER).contains(&bytes).then_some(bytes)
}

// ------------------------------------------------------------------------- the words of both

/// Where a part of the text stands. Everything is counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// A PDF's page.
    Page(u32),
    /// A Word file's paragraph, and the paragraph of the title it stands under.
    Paragraph(u32, Option<u32>),
    Footnote(u32),
    Header(u32),
    Footer(u32),
    /// A sheet, as its place among the sheets read, and the row's own number in it.
    Row(u32, u32),
}

/// Text that is read, and that a person may not see as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    White,
    Tiny,
    /// Less than half of it is out of sight, and more than a word.
    Partly,
    /// It holds words a formula once gave. The program that shows the file computes them again.
    Computed,
}

impl Mark {
    const ALL: [Mark; 4] = [Mark::White, Mark::Tiny, Mark::Partly, Mark::Computed];

    /// Marks as an answer says them and the database keeps them, a letter each.
    pub fn to_letters(marks: &[Mark]) -> String {
        marks.iter().map(|mark| mark.letter()).collect()
    }

    pub fn of_letters(letters: &str) -> Option<Vec<Mark>> {
        let mark = |letter| Mark::ALL.into_iter().find(|mark| mark.letter() == letter);
        letters.chars().map(mark).collect()
    }

    /// What a mark says of a text, in Delego's words.
    pub fn words(self) -> &'static str {
        match self {
            Mark::White => "white",
            Mark::Tiny => "tiny",
            Mark::Partly => "partly out of sight",
            Mark::Computed => "worked out again when the file is opened",
        }
    }

    /// How an answer says it. Every row may have all of them, and must still fit.
    fn letter(self) -> char {
        match self {
            Mark::White => 'W',
            Mark::Tiny => 'T',
            Mark::Partly => 'P',
            Mark::Computed => 'C',
        }
    }
}

/// What a file holds and its reading does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LeftOut {
    HiddenSheet,
    HiddenRow,
    HiddenColumn,
    HiddenText,
    Comment,
    DeletedText,
    EmbeddedFile,
    /// A person sees these three; Delego does not read them.
    Picture,
    ListNumber,
    /// What the format of a cell writes beside its value, as `NOT` before every word.
    FormatWords,
}

/// Why a file is not read (ADR-037, 8). Delego writes the sentence for each
/// (`document::refusal_words`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Why {
    NotItsFormat,
    Damaged,
    Password,
    Macros,
    Scanned,
    UnreadableText,
    NoSavedResult,
    /// Two sheets whose names a person cannot tell apart: a citation would name both.
    SameSheetNames,
    TooLarge,
    /// Only Delego says these two. The reader was stopped by its limits, ended, or answered
    /// something that is no answer.
    ReaderFailed,
    /// A part of the reader's containment could not be made, so it was not started.
    NotContained,
}

/// Where in the file the reason stands. Everything is counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    Page(u32),
    /// The sheet's place in the file. Never its name: that is the file's own text.
    Sheet(u32),
    /// A sheet, a row and a column.
    Cell(u32, u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    pub why: Why,
    // Always there, also when it is nothing: a reader that forgot it is not one of Delego's.
    #[serde(deserialize_with = "Option::deserialize")]
    pub at: Option<At>,
}

/// What the reader says, before anyone has checked it.
pub mod said {
    use super::{LeftOut, MAX_SHEETS, Mark, Place, Refusal};
    use serde::de::{Deserializer, Error, SeqAccess, Visitor};
    use serde::{Deserialize, Serialize, Serializer};

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Answer {
        Reading(Reading),
        Refused(Refusal),
    }

    impl Answer {
        /// The answer as it goes on the reader's output, inside its frame.
        pub fn to_bytes(&self) -> Vec<u8> {
            let text = match self {
                Answer::Reading(reading) => reading.text.as_bytes(),
                Answer::Refused(_) => &[],
            };
            // Strings, numbers and lists only: there is nothing here that JSON cannot write.
            let words = serde_json::to_vec(self).expect("an answer is JSON");
            let length = u32::try_from(words.len()).expect("a reading's words are below 4 GiB");
            [&length.to_le_bytes(), words.as_slice(), text].concat()
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Reading {
        /// The parts' text, one after the other with nothing between them. It stands after the
        /// words, not among them.
        #[serde(skip)]
        pub text: String,
        pub parts: Vec<Part>,
        /// The names of the sheets read, in the file's order.
        #[serde(deserialize_with = "names")]
        pub sheets: Vec<String>,
        /// The pages that are only a picture.
        pub picture_pages: Vec<u32>,
        pub left_out: Vec<(LeftOut, u32)>,
    }

    /// At most [`MAX_SHEETS`] names. An answer that lists more ends at the next one: a list of
    /// millions of empty names would take many times the answer's own size.
    fn names<'de, D: Deserializer<'de>>(words: D) -> Result<Vec<String>, D::Error> {
        struct Names;
        impl<'de> Visitor<'de> for Names {
            type Value = Vec<String>;

            fn expecting(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
                to.write_str("the names of the sheets")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut said: A) -> Result<Vec<String>, A::Error> {
                let mut names = Vec::new();
                while let Some(name) = said.next_element()? {
                    if names.len() >= MAX_SHEETS as usize {
                        return Err(A::Error::custom("more sheets than the limit"));
                    }
                    names.push(name);
                }
                Ok(names)
            }
        }
        words.deserialize_seq(Names)
    }

    /// How many bytes of the text the part takes, where it stands, and how it is marked. A list
    /// and not an object, and a letter for each mark, so 200,000 rows and 8 MiB of text fit in one
    /// answer.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Part(
        pub u32,
        pub Place,
        #[serde(serialize_with = "to_letters", deserialize_with = "of_letters")] pub Vec<Mark>,
    );

    fn to_letters<S: Serializer>(marks: &[Mark], words: S) -> Result<S::Ok, S::Error> {
        words.serialize_str(&Mark::to_letters(marks))
    }

    fn of_letters<'de, D: Deserializer<'de>>(words: D) -> Result<Vec<Mark>, D::Error> {
        let letters = String::deserialize(words)?;
        Mark::of_letters(&letters).ok_or_else(|| D::Error::custom("no such mark"))
    }
}

// ------------------------------------------------------------------------- the check

/// An answer Delego has checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Reading(Reading),
    Refused(Refusal),
}

/// A reading that passed [`check`]. There is no other way to make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading(said::Reading);

/// One part of a checked reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    pub text: &'a str,
    pub place: Place,
    pub marks: &'a [Mark],
}

impl Reading {
    /// The reading as the reader answered it, to be kept: [`check`] takes it back.
    pub fn to_bytes(&self) -> Vec<u8> {
        said::Answer::Reading(self.0.clone()).to_bytes()
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    pub fn parts(&self) -> impl Iterator<Item = Part<'_>> {
        let mut start = 0;
        self.0
            .parts
            .iter()
            .map(move |said::Part(bytes, place, marks)| {
                let end = start + *bytes as usize;
                let text = &self.0.text[start..end];
                start = end;
                Part {
                    text,
                    place: *place,
                    marks,
                }
            })
    }

    pub fn sheets(&self) -> &[String] {
        &self.0.sheets
    }

    pub fn picture_pages(&self) -> &[u32] {
        &self.0.picture_pages
    }

    pub fn left_out(&self) -> &[(LeftOut, u32)] {
        &self.0.left_out
    }
}

/// What is wrong with an answer, in Delego's words only: never a word of the answer itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonsense(pub &'static str);

type Checked = Result<(), Nonsense>;

fn sound(holds: bool, or_else: &'static str) -> Checked {
    if holds {
        Ok(())
    } else {
        Err(Nonsense(or_else))
    }
}

/// Takes the reader's answer about a file of `format`, whole or not at all.
pub fn check(format: Format, answer: &[u8]) -> Result<Answer, Nonsense> {
    sound(answer.len() <= MAX_ANSWER, "it is longer than any answer")?;
    let shape = Nonsense("it does not have the shape of an answer");
    let (length, rest) = answer.split_first_chunk().ok_or(shape)?;
    let (words, text) = usize::try_from(u32::from_le_bytes(*length))
        .ok()
        .and_then(|length| rest.split_at_checked(length))
        .ok_or(shape)?;
    // The parser's own message may quote the answer, so it is not kept.
    match serde_json::from_slice(words).map_err(|_| shape)? {
        said::Answer::Reading(mut reading) => {
            sound(text.len() <= MAX_TEXT, "its text is above the limit")?;
            reading.text = std::str::from_utf8(text)
                .map_err(|_| Nonsense("its text is not UTF-8"))?
                .to_string();
            check_reading(format, &reading)?;
            Ok(Answer::Reading(Reading(reading)))
        }
        said::Answer::Refused(refusal) => {
            sound(text.is_empty(), "it refuses the file and gives a text")?;
            check_refusal(format, refusal)?;
            Ok(Answer::Refused(refusal))
        }
    }
}

fn check_refusal(format: Format, refusal: Refusal) -> Checked {
    sound(
        !matches!(refusal.why, Why::ReaderFailed | Why::NotContained),
        "it gives a reason only Delego gives",
    )?;
    let page = 1..=MAX_PAGES;
    let sheet = 1..=MAX_SHEETS;
    let of_the_format = match (format, refusal.at) {
        (_, None) => true,
        (Format::Pdf, Some(At::Page(n))) => page.contains(&n),
        (Format::Excel, Some(At::Sheet(n))) => sheet.contains(&n),
        (Format::Excel, Some(At::Cell(n, row, column))) => {
            sheet.contains(&n)
                && (1..=LAST_ROW).contains(&row)
                && (1..=LAST_COLUMN).contains(&column)
        }
        _ => false,
    };
    sound(
        of_the_format,
        "its reason stands where the file has no place",
    )
}

fn check_reading(format: Format, reading: &said::Reading) -> Checked {
    sound(
        reading
            .text
            .chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\t')),
        "its text has a control character",
    )?;
    check_cover(reading)?;
    match format {
        Format::Pdf => check_pages(reading)?,
        Format::Word => check_paragraphs(reading)?,
        Format::Excel => check_rows(reading)?,
    }
    for part in &reading.parts {
        sound(rises(&part.2), "a part has a mark twice")?;
    }
    sound(
        reading.left_out.iter().all(|(_, count)| *count > 0),
        "it left out none of a kind it names",
    )?;
    let kinds: Vec<LeftOut> = reading.left_out.iter().map(|(kind, _)| *kind).collect();
    sound(rises(&kinds), "it names a kind it left out twice")
}

/// Each value above the one before it: in order, and none twice.
fn rises<T: PartialOrd>(values: &[T]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}

/// The parts take the whole text, each at least one letter, none cut inside a letter. What
/// [`Reading::parts`] slices without looking rests on this.
fn check_cover(reading: &said::Reading) -> Checked {
    let mut end = 0usize;
    for said::Part(bytes, _, _) in &reading.parts {
        sound(*bytes > 0, "a part has no text")?;
        end = usize::try_from(*bytes)
            .ok()
            .and_then(|bytes| end.checked_add(bytes))
            .filter(|end| reading.text.is_char_boundary(*end))
            .ok_or(Nonsense("a part ends outside the text or inside a letter"))?;
    }
    sound(end == reading.text.len(), "some of its text has no place")
}

fn check_pages(reading: &said::Reading) -> Checked {
    let pages = 1..=MAX_PAGES;
    let mut last = 1;
    let mut read = BTreeSet::new();
    for said::Part(_, place, _) in &reading.parts {
        let Place::Page(page) = place else {
            return Err(Nonsense("a place is not one of a PDF"));
        };
        sound(pages.contains(page), "a page is outside the limits")?;
        sound(*page >= last, "a page comes after a later one")?;
        last = *page;
        read.insert(*page);
    }
    sound(
        rises(&reading.picture_pages),
        "its picture pages are not in order",
    )?;
    for page in &reading.picture_pages {
        sound(pages.contains(page), "a picture page is outside the limits")?;
        sound(
            !read.contains(page),
            "a page is both read and only a picture",
        )?;
    }
    sound(reading.sheets.is_empty(), "a PDF has no sheets")
}

/// Paragraphs first, numbered with none left out, each under a title that came before it; then
/// the notes, the headers and the footers, each in order.
fn check_paragraphs(reading: &said::Reading) -> Checked {
    let mut paragraphs = 0;
    let mut last = (0, 0);
    for said::Part(_, place, _) in &reading.parts {
        let here = match place {
            Place::Paragraph(number, title) => {
                sound(*number == paragraphs + 1, "a paragraph is out of order")?;
                sound(
                    title.is_none_or(|title| (1..*number).contains(&title)),
                    "a paragraph stands under a title that does not come before it",
                )?;
                paragraphs = *number;
                (0, *number)
            }
            Place::Footnote(number) => (1, *number),
            Place::Header(number) => (2, *number),
            Place::Footer(number) => (3, *number),
            _ => return Err(Nonsense("a place is not one of a Word file")),
        };
        sound(here.1 > 0, "a place is numbered 0")?;
        sound(here > last, "a place comes after a later one")?;
        last = here;
    }
    sound(reading.sheets.is_empty(), "a Word file has no sheets")?;
    sound(
        reading.picture_pages.is_empty(),
        "a Word file does not know its pages",
    )
}

/// A sheet is chosen and cited by its name, so the name shows something, on one line, and holds
/// nothing that is not seen: with it two names could look the same, or read another way round.
fn readable(name: &str) -> bool {
    let unseen =
        |c: char| c.is_control() || is_invisible(c) || matches!(c, '\u{2028}' | '\u{2029}');
    name.chars().count() <= MAX_SHEET_NAME
        && !name.chars().any(unseen)
        && !name.chars().all(is_blank)
}

/// A name with its blanks as a person sees them: none at its ends, and one like another.
fn shown(name: &str) -> String {
    let words: Vec<&str> = name
        .split(is_blank)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ")
}

fn check_rows(reading: &said::Reading) -> Checked {
    sound(
        reading.sheets.iter().all(|name| readable(name)),
        "a sheet's name is not one a person can read",
    )?;
    let names: BTreeSet<String> = reading.sheets.iter().map(|name| shown(name)).collect();
    sound(
        names.len() == reading.sheets.len(),
        "two sheets have one name",
    )?;
    sound(
        reading.parts.len() <= MAX_ROWS as usize,
        "it has more rows than the limit",
    )?;
    let mut last = (0, 0);
    for said::Part(_, place, _) in &reading.parts {
        let Place::Row(sheet, row) = place else {
            return Err(Nonsense("a place is not one of an Excel file"));
        };
        sound(
            (1..=reading.sheets.len()).contains(&(*sheet as usize)),
            "a row stands in a sheet that is not there",
        )?;
        sound((1..=LAST_ROW).contains(row), "a row no sheet has")?;
        sound((*sheet, *row) > last, "a row comes after a later one")?;
        last = (*sheet, *row);
    }
    sound(
        reading.picture_pages.is_empty(),
        "an Excel file does not know its pages",
    )
}
