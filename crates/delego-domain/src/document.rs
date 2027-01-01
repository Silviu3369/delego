//! What Delego keeps and says of a document (ADR-037, 7 to 10; M10 T10.7): by which way it came,
//! where a passage of it stands, what of its file was not read, and why a file was not read at
//! all.
//!
//! Invariant: every sentence here is Delego's. Of a file it holds only numbers, a sheet's name
//! and a title, each on one line and in quotation marks it cannot end. Core, `ctl`, the tools,
//! the window and the native confirmations say these words and no others.

use crate::reading::{At, LeftOut, Reading, Refusal, Why};
use crate::text::{is_blank, is_invisible};
use serde::{Deserialize, Serialize};

/// By which way a document's version came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The person added the file.
    Added,
    /// From the inbox: a file from outside.
    Inbox,
    /// From a source that syncs.
    Synced,
}

impl Way {
    pub fn as_str(self) -> &'static str {
        match self {
            Way::Added => "ADDED",
            Way::Inbox => "INBOX",
            Way::Synced => "SYNCED",
        }
    }

    pub fn parse(text: &str) -> Option<Way> {
        [Way::Added, Way::Inbox, Way::Synced]
            .into_iter()
            .find(|way| way.as_str() == text)
    }

    /// Whether a version that came this way is untrusted. `was_read`: the reader read its file,
    /// which may hold text the person never saw, so their adding it vouches for nothing.
    pub fn untrusted(self, was_read: bool) -> bool {
        was_read || self != Way::Added
    }
}

/// Where a passage stands in the file it was read from. Everything is counted from 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PassagePlace {
    /// A PDF's page.
    Page(u32),
    /// A Word file's paragraph, and the title it stands under ([`PassagePlace::title`]).
    Paragraph {
        number: u32,
        under: Option<String>,
    },
    /// A footnote or an endnote.
    Footnote(u32),
    Header(u32),
    Footer(u32),
    /// Rows of a sheet that follow one another among those read, by their own numbers.
    Rows {
        sheet: String,
        first: u32,
        last: u32,
    },
}

/// The longest title a place names, in characters.
const TITLE: usize = 80;

/// A file's own name or title as it stands in Delego's sentence: in quotation marks no mark of
/// its own can end, so what follows them is never the file's (independent review of T10.7).
fn quoted(name: &str) -> String {
    let marks = [
        '"', '“', '”', '„', '‟', '«', '»', '″', '‶', '〝', '〞', '〟', '＂',
    ];
    format!("“{}”", name.replace(marks, "'"))
}

impl PassagePlace {
    /// A title as a place names it: on one line, with nothing nobody sees, cut when it is long.
    pub fn title(text: &str) -> Option<String> {
        let seen: String = text.chars().filter(|c| !is_invisible(*c)).collect();
        let words: Vec<&str> = seen.split(is_blank).filter(|w| !w.is_empty()).collect();
        let line = words.join(" ");
        let cut: String = line.chars().take(TITLE).collect();
        match line.chars().count() {
            0 => None,
            n if n > TITLE => Some(format!("{cut}…")),
            _ => Some(line),
        }
    }

    pub fn words(&self) -> String {
        match self {
            PassagePlace::Page(page) => format!("page {page}"),
            PassagePlace::Paragraph {
                number,
                under: None,
            } => format!("paragraph {number}"),
            PassagePlace::Paragraph {
                number,
                under: Some(title),
            } => format!("paragraph {number}, under {}", quoted(title)),
            PassagePlace::Footnote(number) => format!("note {number}"),
            PassagePlace::Header(number) => format!("header {number}"),
            PassagePlace::Footer(number) => format!("footer {number}"),
            PassagePlace::Rows { sheet, first, last } if first == last => {
                format!("sheet {}, row {first}", quoted(sheet))
            }
            PassagePlace::Rows { sheet, first, last } => {
                format!("sheet {}, rows {first} to {last}", quoted(sheet))
            }
        }
    }

    /// As the database keeps it.
    pub fn to_json(&self) -> String {
        // Numbers and strings only: there is nothing here that JSON cannot write.
        serde_json::to_string(self).expect("a place is JSON")
    }

    pub fn from_json(kept: &str) -> Option<PassagePlace> {
        serde_json::from_str(kept).ok()
    }
}

/// What a file holds and its reading does not (ADR-037, 7).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeftUnread {
    pub left_out: Vec<(LeftOut, u32)>,
    /// The pages that are only a picture.
    pub picture_pages: Vec<u32>,
}

/// The most pages, or runs of pages, named one by one.
const PAGES_NAMED: usize = 10;

impl LeftUnread {
    pub fn of(reading: &Reading) -> LeftUnread {
        LeftUnread {
            left_out: reading.left_out().to_vec(),
            picture_pages: reading.picture_pages().to_vec(),
        }
    }

    /// By kind and count, to stand after "Not read:". `None` when everything was read.
    pub fn words(&self) -> Option<String> {
        let mut said: Vec<String> = self
            .left_out
            .iter()
            .map(|(kind, count)| {
                let (one, more) = kind_words(*kind);
                format!("{count} {}", if *count == 1 { one } else { more })
            })
            .collect();
        said.extend(picture_pages_words(&self.picture_pages));
        listed(&said)
    }

    /// As the database keeps it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("kinds and counts are JSON")
    }

    pub fn from_json(kept: &str) -> Option<LeftUnread> {
        serde_json::from_str(kept).ok()
    }
}

fn kind_words(kind: LeftOut) -> (&'static str, &'static str) {
    match kind {
        LeftOut::HiddenSheet => ("hidden sheet", "hidden sheets"),
        LeftOut::HiddenRow => ("hidden row", "hidden rows"),
        LeftOut::HiddenColumn => ("hidden column", "hidden columns"),
        LeftOut::HiddenText => ("piece of hidden text", "pieces of hidden text"),
        LeftOut::Comment => ("comment", "comments"),
        LeftOut::DeletedText => ("piece of deleted text", "pieces of deleted text"),
        LeftOut::EmbeddedFile => ("file inside it", "files inside it"),
        LeftOut::Picture => ("picture", "pictures"),
        LeftOut::ListNumber => (
            "number its program gives by itself",
            "numbers its program gives by itself",
        ),
        LeftOut::FormatWords => (
            "cell whose format adds words",
            "cells whose format adds words",
        ),
    }
}

/// `a, b and c`. `None` for nothing.
fn listed(said: &[String]) -> Option<String> {
    let (last, before) = said.split_last()?;
    Some(match before {
        [] => last.clone(),
        _ => format!("{} and {last}", before.join(", ")),
    })
}

fn picture_pages_words(pages: &[u32]) -> Option<String> {
    if let [page] = pages {
        return Some(format!("page {page}, which is only a picture"));
    }
    // Pages that follow one another are one run.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for page in pages {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == *page => *last = *page,
            _ => runs.push((*page, *page)),
        }
    }
    let named = runs.len().min(PAGES_NAMED);
    let mut said: Vec<String> = runs[..named]
        .iter()
        .map(|(first, last)| match last - first {
            0 => first.to_string(),
            _ => format!("{first} to {last}"),
        })
        .collect();
    let more: u32 = runs[named..]
        .iter()
        .map(|(first, last)| last - first + 1)
        .sum();
    if more > 0 {
        said.push(format!("{more} more"));
    }
    listed(&said).map(|pages| format!("pages {pages}, which are only pictures"))
}

/// Said when Windows held much more of the computer's memory while a file was read, also the time
/// it was read with no other reading beside it: the reason may not be the file.
pub const CROWDED_WORDS: &str =
    "Windows held too much of the computer's memory while it was read: try again later";

/// Why a file was not read, to stand after "Not read:" or "Not added:".
pub fn refusal_words(refusal: &Refusal) -> String {
    let why = match refusal.why {
        Why::NotItsFormat => "it is not what its name says",
        Why::Damaged => "it is damaged or cut short",
        Why::Password => "it needs a password",
        Why::Macros => "it holds macros",
        Why::Scanned => "it is scanned: no page of it has text",
        Why::UnreadableText => "it has text Delego cannot read as a person sees it",
        Why::NoSavedResult => "a formula in it has no saved result, or is still to be worked out",
        Why::SameSheetNames => "two of its sheets have names a person cannot tell apart",
        Why::TooLarge => {
            "it is above a limit: 16 MiB a file, 2,000 pages, 200 sheets, 200,000 rows, 8 MiB of \
             text"
        }
        Why::ReaderFailed => "the reader failed on it",
        Why::NotContained => "Delego could not close the reader in, so nothing was opened",
    };
    match refusal.at {
        None => why.to_string(),
        Some(at) => format!("{why} ({})", at_words(at)),
    }
}

fn at_words(at: At) -> String {
    match at {
        At::Page(page) => format!("page {page}"),
        At::Sheet(sheet) => format!("sheet {sheet}"),
        At::Cell(sheet, row, column) => format!("sheet {sheet}, cell {}{row}", letters(column)),
    }
}

/// A column as Excel names it: 1 is `A`, 27 is `AA`.
fn letters(mut column: u32) -> String {
    let mut name = Vec::new();
    while column > 0 {
        let digit = u8::try_from((column - 1) % 26).unwrap_or(0);
        name.push(char::from(b'A' + digit));
        column = (column - 1) / 26;
    }
    name.iter().rev().collect()
}
