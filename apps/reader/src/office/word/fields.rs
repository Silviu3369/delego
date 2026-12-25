//! The fields of a Word file: a page's number, a date, a table of contents. Each has a code, which
//! is an order to Word, and the words Word last put there. A person sees those words, but for some
//! kinds of field. The code is never followed (ADR-037, 6).
//!
//! What is shown of each kind was asked of Word 16 (`docs/sources.md`).

use super::heights::Drawn;
use super::known::Known;
use super::styles::Face;
use crate::office::xml::{Element, Space, Xml};
use crate::symbols::{Font, is_private};
use crate::{Read, refused};
use delego_domain::reading::Why;

/// The most fields inside one another, as of any element.
const MAX_INSIDE: usize = 256;
/// How much of a field's code is kept. Some programs keep whole records of sources there.
const MAX_CODE: usize = 4_096;
/// The longest number and the longest date Word gives by itself, and how many digits they have.
const LONGEST_NUMBER: usize = 16;
const LONGEST_DATE: usize = 40;
const DIGITS_OF_A_NUMBER: usize = 8;
const DIGITS_OF_A_DATE: usize = 17;

/// The fields whose words Word keeps also where it works out the others again.
const KEPT: [&str; 5] = ["HYPERLINK", "ADDIN", "NEXT", "NEXTIF", "SKIPIF"];
/// The ones it always works out again in a header or a footer. The words of any other it keeps
/// there, also of one it does not know. The last eight reach outside the file, and were not asked.
const WORKED_OUT_IN_AN_EDGE: [&str; 41] = [
    "REF",
    "STYLEREF",
    "PAGEREF",
    "NOTEREF",
    "FTNREF",
    "IF",
    "COMPARE",
    "QUOTE",
    "TITLE",
    "AUTHOR",
    "SUBJECT",
    "KEYWORDS",
    "COMMENTS",
    "LASTSAVEDBY",
    "FILENAME",
    "TEMPLATE",
    "INFO",
    "DOCPROPERTY",
    "DOCVARIABLE",
    "USERNAME",
    "USERINITIALS",
    "USERADDRESS",
    "NUMWORDS",
    "NUMCHARS",
    "EDITTIME",
    "REVNUM",
    "CREATEDATE",
    "MERGEFIELD",
    "ADDRESSBLOCK",
    "GREETINGLINE",
    "AUTOTEXT",
    "AUTOTEXTLIST",
    "SHAPE",
    "GLOSSARY",
    "INCLUDEPICTURE",
    "INCLUDETEXT",
    "INCLUDE",
    "IMPORT",
    "LINK",
    "FILLIN",
    "DATABASE",
];

/// What a person sees of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The words the file has for it.
    Saved,
    /// Not those: Word works its words out again as it opens the file.
    Again,
    /// What Word puts there once more as it opens the file: a number, or a date. Where the file's
    /// words may be such, they are read as the last ones saved, and marked as computed.
    Number,
    Date,
    /// Such a one that has no words of its own: Word numbers something by itself.
    OwnNumber,
    /// Nothing, whatever words the file has.
    Nothing,
    /// The words of its code, after the first of what it is told.
    Code,
    /// One sign, which its code names.
    Sign,
    /// Something drawn: an equation, or a code of bars.
    Drawn,
}

impl Kind {
    fn of(code: &str) -> Kind {
        let name = words(code).next().unwrap_or_default();
        match name.to_ascii_uppercase().as_str() {
            "" | "SET" | "ASK" | "TC" | "XE" | "RD" | "TA" | "DATA" | "PRINT" | "PRIVATE"
            | "ADVANCE" | "FORMCHECKBOX" | "FORMDROPDOWN" => Kind::Nothing,
            "MACROBUTTON" | "GOTOBUTTON" => Kind::Code,
            "SYMBOL" => Kind::Sign,
            "EQ" | "BARCODE" | "DISPLAYBARCODE" => Kind::Drawn,
            "AUTONUM" | "AUTONUMLGL" | "AUTONUMOUT" | "LISTNUM" | "BIDIOUTLINE" => Kind::OwnNumber,
            "PAGE" | "NUMPAGES" | "SECTION" | "SECTIONPAGES" | "SEQ" => Kind::Number,
            "DATE" | "TIME" | "SAVEDATE" | "PRINTDATE" => Kind::Date,
            _ => Kind::Saved,
        }
    }

    /// Whether these may be words Word gives by itself: those of a number or a date in digits,
    /// and of a page counted in letters. Any others could say something, and nobody sees them.
    fn may_give(self, words: &str) -> bool {
        let long = words.chars().count();
        let digits = words.matches(char::is_numeric).count();
        let is_in_digits =
            |most| (1..=most).contains(&digits) && !words.contains(char::is_alphabetic);
        match self {
            Kind::Number => {
                long <= LONGEST_NUMBER
                    && (is_in_digits(DIGITS_OF_A_NUMBER) || counts_in_letters(words))
            }
            Kind::Date => is_like_a_date(words) && is_in_digits(DIGITS_OF_A_DATE),
            _ => true,
        }
    }
}

/// Whether this may be a date, with its month in words or in digits.
fn is_like_a_date(words: &str) -> bool {
    words.chars().count() <= LONGEST_DATE
        && !words.contains('\n')
        && words.contains(char::is_numeric)
}

/// Whether this is a number as pages may have them: in the letters of the Romans, or one letter
/// that stands there once or more, with or without a line at each side.
fn counts_in_letters(words: &str) -> bool {
    let letters = words.trim_matches(['-', ' ']);
    let mut each = letters.chars();
    let first = each.next().filter(char::is_ascii_alphabetic);
    let is_one = first.is_some_and(|first| each.all(|letter| letter == first));
    let of_romans = |all: &str| letters.chars().all(|letter| all.contains(letter));
    is_one || !letters.is_empty() && (of_romans("ivxlcdm") || of_romans("IVXLCDM"))
}

/// What a file says of when a field is worked out again.
#[derive(Clone, Copy, Debug, Default)]
pub struct Again {
    is_dirty: bool,
    is_locked: bool,
}

impl Again {
    /// Reads what the beginning of a field says.
    pub fn read(xml: &Xml, field: &Element) -> Read<Again> {
        Ok(Again {
            is_dirty: xml.own_flag(field, "dirty")?,
            is_locked: xml.own_flag(field, "fldLock")?,
        })
    }
}

/// The words of a code.
fn words(code: &str) -> impl Iterator<Item = &str> {
    let mut rest = code.trim();
    std::iter::from_fn(move || {
        let word;
        (word, rest) = Some(rest).filter(|rest| !rest.is_empty()).map(first_word)?;
        Some(word)
    })
}

/// The first word of a code, and what stands after it. Quotes keep more than one together.
fn first_word(code: &str) -> (&str, &str) {
    let code = code.trim_start();
    let (word, rest) = match code.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => code.split_at(code.find([' ', '\t', '\n', '"']).unwrap_or(code.len())),
    };
    (word, rest.trim_start())
}

/// What stands in a story where a field is, instead of the words the file has for it.
#[derive(Debug, Default)]
pub struct Shown {
    pub pieces: Vec<(Face, String)>,
    /// Some of the file's words are not seen.
    pub hides: bool,
    /// Something is drawn.
    pub drawn: Option<Drawn>,
    /// Something Word works out by itself, and Delego does not.
    pub number: bool,
    /// The room that takes: letters with this face, and about how many.
    pub takes: Option<(Face, usize)>,
    /// Word puts it there as one thing, and not as letters.
    pub is_one_thing: bool,
}

/// Where letters belong that stand inside fields.
pub enum Place {
    /// Where they are.
    Here,
    /// They were taken in: a field's code, or what may be its answer.
    Taken,
    /// Nowhere a person sees them.
    Hidden,
}

/// The fields the reader stands in, from the outermost.
pub struct Fields {
    open: Vec<Field>,
    /// They stand in a header or a footer.
    pub is_in_an_edge: bool,
    /// The file has all of them worked out again.
    are_updated: bool,
}

struct Field {
    in_code: bool,
    kind: Kind,
    code: Vec<(Face, String)>,
    /// How long the code is, all of it.
    long: usize,
    /// The words the file has for a field whose own Word works out by itself.
    answer: Vec<(Face, String)>,
    /// What was chosen in a form. Word draws it itself, whatever words the field has.
    chosen: Option<String>,
    /// Whether some of its words were read where they stand.
    has_words: bool,
    hides: bool,
    /// Word works it out again, unless it is one of those whose words it keeps; or it is one that
    /// stands in a header or a footer.
    is_dirty: bool,
    is_in_an_edge: bool,
}

impl Field {
    fn new(chosen: Option<String>) -> Field {
        Field {
            in_code: true,
            kind: Kind::Saved,
            code: Vec::new(),
            long: 0,
            answer: Vec::new(),
            chosen,
            has_words: false,
            hides: false,
            is_dirty: false,
            is_in_an_edge: false,
        }
    }

    fn add_code(&mut self, face: Face, text: &str) {
        if self.long < MAX_CODE {
            self.code.push((face, text.to_string()));
        }
        self.long += text.len();
    }

    fn code(&self) -> String {
        self.code.iter().map(|(_, piece)| piece.as_str()).collect()
    }

    fn end_code(&mut self) {
        self.in_code = false;
        let code = self.code();
        self.kind = Kind::of(&code);
        if self.kind == Kind::Saved && self.is_worked_out_again(&code) {
            self.kind = Kind::Again;
        }
    }

    /// How large what its code draws is.
    fn drawn(&self) -> Drawn {
        let code = self.code();
        let name = words(&code).next().unwrap_or_default();
        let sizes = self.code.iter().map(|(face, _)| face.points);
        let points = sizes.fold(0.0, f64::max);
        match name.eq_ignore_ascii_case("EQ") {
            true => Drawn::by_code(&code, points),
            false => Drawn::by_bars(&code, points),
        }
    }

    /// The face of what Word puts there itself. It takes that of the code's first letters, or that
    /// of the words it had before. Delego takes the largest of them, and what any is hard to see
    /// by.
    fn face(&self, around: Face) -> Face {
        let all = self.code.iter().chain(&self.answer);
        let faces = all.filter(|(_, words)| !words.trim().is_empty());
        faces
            .map(|(face, _)| *face)
            .reduce(Face::with)
            .unwrap_or(around)
    }

    /// About how many letters Word puts there itself.
    fn long(&self) -> usize {
        let code = self.code();
        let name = words(&code).next().unwrap_or_default().to_ascii_uppercase();
        let picture = code.split_once("\\@").map(|(_, picture)| picture.trim());
        match (self.kind, name.as_str()) {
            // As the code draws it, or a day, which has its time in it when the file was kept.
            (Kind::Date, _) if picture.is_some() => picture.map_or(0, str::len),
            (Kind::Date, "DATE" | "TIME") => 10,
            (Kind::Date, _) => 19,
            // Its words come from what its code names, or stand in it.
            (Kind::Again, _) => self.long,
            // Word says that it did not find what the code names.
            (Kind::Saved, "PAGEREF" | "NOTEREF") => 28,
            (Kind::Saved, "STYLEREF") => 46,
            (Kind::Saved, _) => 34,
            _ => 1,
        }
    }

    /// Whether Word puts there one thing, and not letters: a number of its own, a drawing, a sign,
    /// a button, a box to tick, a gap.
    fn is_one_thing(&self) -> bool {
        const SHOWS_NO_WORDS: [&str; 3] = ["ADVANCE", "FORMCHECKBOX", "FORMDROPDOWN"];
        match self.kind {
            Kind::Drawn | Kind::OwnNumber | Kind::Code | Kind::Sign => true,
            Kind::Nothing => {
                let code = self.code();
                let name = words(&code).next().unwrap_or_default();
                SHOWS_NO_WORDS
                    .iter()
                    .any(|one| name.eq_ignore_ascii_case(one))
            }
            _ => false,
        }
    }

    fn is_worked_out_again(&self, code: &str) -> bool {
        let name = words(code).next().unwrap_or_default().to_ascii_uppercase();
        let is_one = |names: &[&str]| names.contains(&name.as_str());
        let in_an_edge = is_one(&WORKED_OUT_IN_AN_EDGE) || name.starts_with('=');
        self.is_dirty && !is_one(&KEPT) || self.is_in_an_edge && in_an_edge
    }

    /// What a person sees of it, but for words read where they are.
    fn shown(mut self, face: Face, known: &Known) -> Read<Shown> {
        if let Some(chosen) = self.chosen {
            return Ok(Shown {
                pieces: vec![(face, chosen)],
                is_one_thing: true,
                ..Shown::default()
            });
        }
        if self.in_code {
            self.end_code();
        }
        let answer: String = self
            .answer
            .iter()
            .map(|(_, words)| words.as_str())
            .collect();
        let mut shown = Shown {
            hides: self.hides,
            is_one_thing: self.is_one_thing(),
            ..Shown::default()
        };
        match self.kind {
            Kind::Nothing => {}
            Kind::Drawn => shown.drawn = Some(self.drawn()),
            Kind::OwnNumber | Kind::Again => shown.number = true,
            Kind::Code => {
                if self.long > MAX_CODE {
                    return Err(refused(Why::TooLarge));
                }
                shown.pieces = after_two_words(std::mem::take(&mut self.code));
                for (face, words) in shown.pieces.iter_mut().filter(|(face, _)| !face.hidden) {
                    let shown: Option<String> =
                        words.chars().map(|letter| face.shows(letter)).collect();
                    *words = shown.ok_or(refused(Why::UnreadableText))?;
                }
            }
            Kind::Sign => {
                let (sign, points) = sign(&self.code(), known)?;
                let own = self.face(face);
                let own = points.map_or(own, |points| own.above(points, 0.0));
                shown.pieces = vec![(own, sign.to_string())];
            }
            Kind::Saved => shown.number = !self.has_words && points_elsewhere(&self.code()),
            Kind::Number | Kind::Date if answer.trim().is_empty() => shown.number = true,
            Kind::Number | Kind::Date if self.kind.may_give(answer.trim()) => {
                let mut own = self.face(face);
                own.looks.computed = true;
                // What Word puts there now may be longer.
                let longer = self.long().saturating_sub(answer.chars().count());
                shown.takes = Some((own, longer));
                shown.pieces = vec![(own, answer)];
            }
            // A person sees the day of today. One in words is not read, as it could say something.
            Kind::Date if is_like_a_date(answer.trim()) => shown.number = true,
            Kind::Number | Kind::Date => (shown.number, shown.hides) = (true, true),
        }
        if shown.number {
            shown.takes = Some((self.face(face), self.long()));
        }
        Ok(shown)
    }
}

impl Fields {
    pub fn new(are_updated: bool) -> Fields {
        Fields {
            open: Vec::new(),
            is_in_an_edge: false,
            are_updated,
        }
    }

    /// None yet, of a text box that stands where these do.
    pub fn of_a_box(&self) -> Fields {
        Fields {
            is_in_an_edge: self.is_in_an_edge,
            ..Fields::new(self.are_updated)
        }
    }

    pub fn in_code(&self) -> bool {
        self.open.iter().any(|field| field.in_code)
    }

    /// Whether what stands here is part of what a field has and Word does not show.
    pub fn hides(&self) -> bool {
        self.open.iter().any(|field| {
            !field.in_code && !matches!(field.kind, Kind::Saved | Kind::Number | Kind::Date)
        })
    }

    /// Reads a field's beginning, middle or end, to the end of its element. Gives what is seen of
    /// one that ends here.
    pub fn mark(
        &mut self,
        kind: &str,
        again: Again,
        face: Face,
        xml: &mut Xml,
        known: &Known,
    ) -> Read<Shown> {
        match kind {
            "begin" => {
                let chosen = read_form(xml)?;
                self.open(Field::new(chosen), again)?;
            }
            "separate" => {
                xml.skip()?;
                // One with no field to it does nothing, as in Word.
                if let Some(field) = self.open.last_mut()
                    && field.in_code
                    && field.chosen.is_none()
                {
                    field.end_code();
                }
            }
            "end" => {
                xml.skip()?;
                return self.close(face, known);
            }
            _ => return Err(refused(Why::Damaged)),
        }
        Ok(Shown::default())
    }

    /// Begins a field whose code stands with it, and what is in it is what the file has for it.
    pub fn open_simple(&mut self, code: &str, again: Again, face: Face) -> Read<()> {
        self.open(Field::new(None), again)?;
        if let Some(field) = self.open.last_mut() {
            field.add_code(face, code);
            field.end_code();
        }
        Ok(())
    }

    fn open(&mut self, field: Field, again: Again) -> Read<()> {
        if self.open.len() >= MAX_INSIDE {
            return Err(refused(Why::TooLarge));
        }
        self.open.push(Field {
            is_dirty: (again.is_dirty || self.are_updated) && !again.is_locked,
            is_in_an_edge: self.is_in_an_edge && !again.is_locked,
            ..field
        });
        Ok(())
    }

    /// Ends the last field. One that did not begin shows nothing.
    pub fn close(&mut self, face: Face, known: &Known) -> Read<Shown> {
        match self.open.pop() {
            Some(field) => field.shown(face, known),
            None => Ok(Shown::default()),
        }
    }

    /// Takes in letters that belong to a field and not to the text around it.
    pub fn take(&mut self, face: Face, text: &str, shows: bool) -> Place {
        let in_code = self.open.iter().rposition(|field| field.in_code);
        let inside = in_code.map_or(0, |at| at + 1);
        let hidden =
            |field: &&mut Field| !matches!(field.kind, Kind::Saved | Kind::Number | Kind::Date);
        if let Some(field) = self.open[inside..].iter_mut().find(hidden) {
            // Of one worked out again a person sees other words, which is said of it as a whole.
            field.hides |= shows && field.kind != Kind::Again;
            return Place::Hidden;
        }
        let worked_out = |field: &&mut Field| matches!(field.kind, Kind::Number | Kind::Date);
        if let Some(field) = self.open[inside..].iter_mut().rfind(worked_out) {
            // One more piece than the longest answer has letters is no answer.
            if field.answer.len() <= LONGEST_DATE {
                let end = text.char_indices().nth(LONGEST_DATE + 1);
                let text = end.map_or(text, |(end, _)| &text[..end]);
                field.answer.push((face, text.to_string()));
            }
            return Place::Taken;
        }
        match in_code {
            Some(at) => {
                self.open[at].add_code(face, text);
                Place::Taken
            }
            None => {
                for field in &mut self.open {
                    field.has_words |= shows;
                }
                Place::Here
            }
        }
    }

    pub fn end(&self) -> Read<()> {
        if self.open.is_empty() {
            Ok(())
        } else {
            Err(refused(Why::Damaged))
        }
    }
}

/// Whether Word says something in place of a field with no words yet: what it points to, or that
/// it did not find it.
fn points_elsewhere(code: &str) -> bool {
    let name = words(code).next().unwrap_or_default().to_ascii_uppercase();
    matches!(
        name.as_str(),
        "REF" | "PAGEREF" | "NOTEREF" | "STYLEREF" | "FTNREF"
    )
}

/// The pieces of a code after its name and the first thing it is told.
fn after_two_words(pieces: Vec<(Face, String)>) -> Vec<(Face, String)> {
    let all: String = pieces.iter().map(|(_, piece)| piece.as_str()).collect();
    let words = first_word(first_word(&all).1).1;
    let mut before = all.len() - words.len();
    let mut rest = Vec::new();
    for (face, piece) in pieces {
        let from = before.min(piece.len());
        before -= from;
        if from < piece.len() {
            rest.push((face, piece[from..].to_string()));
        }
    }
    rest
}

/// The sign a `SYMBOL` field stands for: a letter's number, a font, and a size when it says one.
fn sign(code: &str, known: &Known) -> Read<(char, Option<f64>)> {
    let unreadable = refused(Why::UnreadableText);
    let mut words = words(code).skip(1);
    let number = words.next().unwrap_or_default().to_ascii_lowercase();
    let number = match number.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => number.parse(),
    };
    let letter = number.ok().and_then(char::from_u32).ok_or(unreadable)?;
    let (mut font, mut is_unicode, mut points) = (Font::Plain, false, None);
    while let Some(word) = words.next() {
        match word {
            "\\f" => font = known.font(words.next().unwrap_or_default()),
            "\\u" => is_unicode = true,
            "\\s" => points = words.next().and_then(|points| points.parse::<f64>().ok()),
            _ => {}
        }
    }
    // Without a font of signs, the letters from 128 to 159 are those of the computer's own table.
    let is_known = font != Font::Plain || is_unicode || !matches!(letter, '\u{80}'..='\u{9F}');
    let shown = font.shows(letter).filter(|shown| !is_private(*shown));
    let shown = shown.filter(|_| is_known).ok_or(unreadable)?;
    Ok((shown, points.filter(|points| *points > 0.0)))
}

/// What a form's field shows: the entry chosen of a list, or whether a box is ticked. `None` for
/// any other field.
fn read_form(xml: &mut Xml) -> Read<Option<String>> {
    let mut chosen = None;
    while let Some(part) = xml.child()? {
        match part.named() {
            (Space::Word, "ffData") => chosen = read_form(xml)?,
            (Space::Word, "ddList") => chosen = Some(read_choice(xml)?),
            (Space::Word, "checkBox") => chosen = Some(read_tick(xml)?),
            _ => xml.skip()?,
        }
    }
    Ok(chosen)
}

fn read_choice(xml: &mut Xml) -> Read<String> {
    let (mut at, mut by_itself, mut entries) = (None, 0, Vec::new());
    while let Some(part) = xml.child()? {
        match part.named() {
            (Space::Word, "result") => at = Some(super::styles::whole(xml, &part)?),
            (Space::Word, "default") => by_itself = super::styles::whole(xml, &part)?,
            // A list has at most 25 entries.
            (Space::Word, "listEntry") if entries.len() < 1_000 => {
                entries.push(xml.own(&part, "val")?.unwrap_or_default().into_owned());
            }
            _ => {}
        }
        xml.skip()?;
    }
    let at = at.unwrap_or(by_itself) as usize;
    Ok(entries.into_iter().nth(at).unwrap_or_default())
}

fn read_tick(xml: &mut Xml) -> Read<String> {
    let (mut ticked, mut by_itself) = (None, false);
    while let Some(part) = xml.child()? {
        match part.named() {
            (Space::Word, "checked") => ticked = Some(xml.is_on(&part)?),
            (Space::Word, "default") => by_itself = xml.is_on(&part)?,
            _ => {}
        }
        xml.skip()?;
    }
    let sign = if ticked.unwrap_or(by_itself) {
        "☒"
    } else {
        "☐"
    };
    Ok(sign.to_string())
}
