//! Where a text names an entity (M9 T9.1): how the summary of an impact answer is read
//! ([`crate::evals::judge_impact`]).
//!
//! Invariants protected here:
//! - A name is found only as whole words: neither a letter nor a digit right before or after it.
//! - A name of several words, or with a digit, is found in any case; a name of one word without
//!   one only as it is written, since many are also common words ("IT" is not "it", "Dispatch"
//!   is not "they dispatch").
//! - The spaces between words read as one, and an accent written as a letter of its own as the
//!   letter it makes (Unicode NFC), in the text and in the name: as the ledger compares names.

use std::collections::{BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Characters `start` to `end` (not included) of a [`Text`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    start: usize,
    end: usize,
}

impl Place {
    /// Whether `other` is inside this place, or the same.
    pub(crate) fn holds(self, other: Place) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// A text as names are looked for in it.
pub(crate) struct Text {
    /// As written, one space between words.
    written: Vec<char>,
    /// The same characters in lower case, one for one.
    lower: Vec<char>,
    /// Where a word may start, by its first character in lower case, so that a long text is read
    /// once for many names.
    starts: HashMap<char, Vec<usize>>,
}

/// Whether `c` is part of a word: a letter, a digit, or a mark on one.
fn in_a_word(c: char) -> bool {
    c.is_alphanumeric() || is_combining_mark(c)
}

/// A character in lower case: the first of its lower-case form, so that a text keeps its length.
fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// A hyphen or an apostrophe as a keyboard writes it, also when a typesetter's was written.
fn plain(c: char) -> char {
    match c {
        '\u{2010}' | '\u{2011}' => '-',
        '\u{2019}' => '\'',
        other => other,
    }
}

/// `text`'s words, composed and in plain characters, one space between them.
pub(crate) fn words<C: FromIterator<char>>(text: &str) -> C {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.nfc().map(plain).collect()
}

impl Text {
    pub(crate) fn new(text: &str) -> Text {
        let written: Vec<char> = words(text);
        let lowered: Vec<char> = written.iter().copied().map(lower).collect();
        let mut starts: HashMap<char, Vec<usize>> = HashMap::new();
        let mut inside = false;
        for (at, c) in lowered.iter().enumerate() {
            if !inside {
                starts.entry(*c).or_default().push(at);
            }
            inside = in_a_word(*c);
        }
        Text {
            written,
            lower: lowered,
            starts,
        }
    }

    /// Every place where the text has `name`.
    pub(crate) fn places(&self, name: &str) -> Vec<Place> {
        let written: Vec<char> = words(name);
        let lowered: Vec<char> = written.iter().copied().map(lower).collect();
        let Some(first) = lowered.first() else {
            return Vec::new();
        };
        let in_any_case = written.iter().any(|c| *c == ' ' || c.is_numeric());
        let (text, name) = if in_any_case {
            (&self.lower, &lowered)
        } else {
            (&self.written, &written)
        };
        self.starts
            .get(first)
            .into_iter()
            .flatten()
            .map(|start| Place {
                start: *start,
                end: start + name.len(),
            })
            .filter(|place| {
                text.get(place.start..place.end) == Some(name.as_slice())
                    && !text.get(place.end).copied().is_some_and(in_a_word)
            })
            .collect()
    }
}

/// `places` without those inside a longer one of them: "Order Desk" in "Order Desk Archive" is
/// not a name of its own when both are names.
pub(crate) fn outermost(places: impl IntoIterator<Item = Place>) -> BTreeSet<Place> {
    let mut places: Vec<Place> = places.into_iter().collect();
    // Of two places that start together the longer comes first: so a place is inside another
    // exactly when one before it ends no sooner.
    places.sort_by_key(|place| (place.start, std::cmp::Reverse(place.end)));
    let mut kept = BTreeSet::new();
    let mut furthest = 0;
    for place in places {
        if place.end > furthest {
            furthest = place.end;
            kept.insert(place);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, name: &str) -> usize {
        Text::new(text).places(name).len()
    }

    #[test]
    fn q26_a_name_is_found_as_whole_words_and_one_word_only_as_written() {
        for (text, name, times) in [
            ("HFX-DB01 and HFX-DB01.", "HFX-DB01", 2),
            ("hfx-db01 fails", "HFX-DB01", 1),
            ("HFX-DB010 fails", "HFX-DB01", 0),
            ("it fails in IT", "IT", 1),
            ("the order\n  desk, Order Desk", "Order  Desk", 2),
            ("Order Desks", "Order Desk", 0),
            ("préOrder Desk", "Order Desk", 0),
            ("the ÉTAT CIVIL office", "État civil", 1),
            // A lower case of another length moves no place.
            ("İSTANBUL depot and Izmir Depot", "izmir depot", 1),
            ("İSTANBUL DEPOT", "İstanbul depot", 1),
            // An accent written as a letter of its own, as some systems do, in either of the two.
            ("Montre\u{301}al fails", "Montr\u{e9}al", 1),
            ("Montr\u{e9}al fails", "Montre\u{301}al", 1),
            ("Cafe\u{301} fails", "Cafe", 0),
            // A mark no single letter holds is still part of its word.
            ("x\u{304}1 fails", "x", 0),
            // A hyphen or an apostrophe as a typesetter writes it.
            ("HFX\u{2011}DB01 and HFX\u{2010}DB01", "HFX-DB01", 2),
            ("the Driver\u{2019}s Desk", "Driver's Desk", 1),
            ("", "Order Desk", 0),
            ("Order Desk", " ", 0),
        ] {
            assert_eq!(found(text, name), times, "`{name}` in `{text}`");
        }
    }

    #[test]
    fn a_name_inside_a_longer_one_is_not_one_of_its_own() {
        let text = Text::new("Order Desk Archive, Order Desk");
        let (long, short) = (text.places("Order Desk Archive"), text.places("Order Desk"));
        assert_eq!((long.len(), short.len()), (1, 2));
        let all = || short.iter().chain(&long).copied();
        // The same place twice is one; two names that only overlap are both kept.
        assert_eq!(
            outermost(all().chain(all())),
            BTreeSet::from([long[0], short[1]])
        );
        let desk = text.places("Desk Archive, Order")[0];
        assert_eq!(
            outermost([short[0], desk]),
            BTreeSet::from([short[0], desk])
        );
        assert!(outermost([]).is_empty());
    }
}
