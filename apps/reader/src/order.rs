//! In which order a person sees the words of a line. Letters from left to right and numbers stand
//! in the order the file has them, unless something says that the line, or a part of it, goes from
//! right to left: signs that show nothing, or the program's own words for it. Then `11 22` is seen
//! as `22 11`, and `-5` as `5-`. When that is so was asked of Word 16 and Excel 16
//! (`docs/sources.md`).
//!
//! What goes from right to left in Hebrew or Arabic is read from there, in the file's order. So
//! only a line that is mostly from left to right is taken for turned.

use crate::seen::{
    goes_left, goes_right, is_a_sign, is_a_sign_of_a_number, is_an_accent, is_arabic_digit,
    is_written_leftward, runs_left,
};
use delego_domain::text::{is_blank, is_invisible};
use std::ops::Range;

/// How the words of a line stand, as far as their order goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    /// How many letters go to the right, and how many to the left.
    letters: [usize; 2],
    /// The words and numbers that go to the right: how many, and from where to where.
    pub words: usize,
    pub from: usize,
    pub to: usize,
    /// What the first of them is.
    first: Option<Kind>,
    /// It holds a number, and before its first word or after its last one a sign that says more.
    /// From right to left that sign is seen at the other end.
    has_sign_at_end: bool,
    /// A point stands after a number, where it says nothing. Before one it does.
    has_number_with_end: bool,
    /// Whether the first of its letters and signs that go one way go to the left.
    pub begins_leftward: Option<bool>,
    /// It holds a sign that shows nothing and goes to the left, one with a digit after it, and one
    /// between two words.
    has_mark: bool,
    has_digit_after_mark: bool,
    has_mark_between: bool,
    /// It holds a sign that makes what follows go there.
    pub embeds: bool,
    /// Letters or signs that go to the left stand between two words, or something that parts words
    /// only where they go from right to left, as Arabic digits do.
    pub has_other_between: bool,
    has_break_between: bool,
    /// Something that goes to the left takes what comes after it along: two numbers, one with a
    /// sign before it or letters right after it, or a sign that compares. A letter that goes to
    /// the right ends that.
    pub takes_along: bool,
    /// It holds a sign that compares, and one that stands not between two letters that go to the
    /// right. Where such a sign goes from right to left, a person sees `>` as `<`.
    pub compares: bool,
    compares_loosely: bool,
    /// A sign that shows nothing stands inside a number, whose parts then change places.
    parts_a_number: bool,
}

/// What stands before a letter since the last one that goes to the right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum After {
    #[default]
    Nothing,
    Leftward,
    /// A number that goes along with it, or something it touches: the next number joins that.
    Joined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Number,
}

const LEFT_TO_RIGHT: char = '\u{200E}';
const RIGHT_TO_LEFT: [char; 2] = ['\u{200F}', '\u{061C}'];
const EMBEDDING: char = '\u{202B}';
const END_OF_IT: char = '\u{202C}';

/// Signs that part what is before them from what is after, in a part that goes from right to left.
fn parts_a_line(letter: char) -> bool {
    matches!(letter, '\u{85}' | '\u{2029}')
}

/// The points of Arabic numbers. One that stands in none does as their digits do.
fn is_arabic_point(letter: char) -> bool {
    matches!(letter, '\u{66B}' | '\u{66C}')
}

fn is_a_mark(letter: char) -> bool {
    let is_one = matches!(letter, LEFT_TO_RIGHT | EMBEDDING | END_OF_IT);
    is_one || RIGHT_TO_LEFT.contains(&letter)
}

/// Signs that mean the same on either side of a number.
const IS_PLAIN: [char; 22] = [
    '.', ',', ';', ':', '!', '?', '(', ')', '[', ']', '"', '\'', '“', '”', '„', '‘', '’', '%', '€',
    '$', '£', '•',
];

/// Signs that part the digits of one number.
pub fn is_a_point(letter: char) -> bool {
    matches!(letter, '.' | ',' | ':' | '\u{66B}' | '\u{66C}')
}

/// Whether a sign beside a number says more of it.
fn says_more(letter: char) -> bool {
    (!letter.is_alphanumeric() || is_a_sign(letter))
        && !is_blank(letter)
        && !is_a_mark(letter)
        && !IS_PLAIN.contains(&letter)
}

/// Whether what goes along with something after this would be read as one with this: not after a
/// blank, a bracket or a quotation mark.
fn joins_what_is_next(letter: char) -> bool {
    let is_apart = matches!(
        letter,
        '(' | '[' | ')' | ']' | '"' | '\'' | '“' | '”' | '„' | '‘' | '’'
    );
    !is_blank(letter) && !is_apart
}

/// Signs that say something else when they are seen from their other side, as `<` and `>` do.
fn compares(letter: char) -> bool {
    matches!(letter,
        '<' | '>' | '\u{2208}'..='\u{220D}' | '\u{2264}'..='\u{228C}' | '\u{228F}'..='\u{2292}'
        | '\u{22A2}' | '\u{22A3}' | '\u{22A6}'..='\u{22B8}' | '\u{22C9}'..='\u{22CD}'
        | '\u{22D0}' | '\u{22D1}' | '\u{22D6}'..='\u{22ED}' | '\u{22F2}'..='\u{22FF}'
        | '\u{27C3}'..='\u{27C9}' | '\u{2976}'..='\u{297B}' | '\u{2A79}'..='\u{2AF1}'
        | '\u{276E}' | '\u{276F}' | '\u{29C0}' | '\u{29C1}' | '\u{2AF7}' | '\u{2AF8}'
        | '\u{FE64}' | '\u{FE65}' | '\u{FF1C}' | '\u{FF1E}')
}

/// What a person reads of a text from the left: its words and its numbers, one after the other,
/// with the points inside a number and a sign before it that says more.
pub fn read_from_left(text: &str) -> String {
    let mut read = String::new();
    // What stands right before a letter, and how many of the kind since the last one read.
    let mut before = None;
    let mut since = 0;
    for letter in text.chars().filter(|letter| !is_invisible(*letter)) {
        if !letter.is_alphanumeric() || runs_left(letter) {
            before = Some(letter);
            since += 1;
            continue;
        }
        let is_a_sign = |sign: &char| is_a_point(*sign) || says_more(*sign);
        let sign = before.filter(|sign| letter.is_numeric() && is_a_sign(sign));
        let is_in_a_number =
            since == 1 && sign.is_some_and(is_a_point) && read.ends_with(char::is_numeric);
        if since > 0 && !is_in_a_number || read.is_empty() {
            read.push(' ');
        }
        read.extend(sign);
        read.push(letter);
        before = None;
        since = 0;
    }
    read
}

/// A text as it is seen where it goes from right to left. A number stays as it is, and so do words
/// from left to right, with what stands between them. All else changes places.
pub fn from_the_right(text: &str) -> String {
    let mut seen = vec![0; text.len()];
    let mut rest = text;
    while !rest.is_empty() {
        let (first, after) = rest.split_at(first_to_stay(rest));
        seen[after.len()..rest.len()].copy_from_slice(first.as_bytes());
        rest = after;
    }
    String::from_utf8_lossy(&seen).into_owned()
}

/// How much of the beginning of a text stays together where it goes from right to left.
fn first_to_stay(text: &str) -> usize {
    let goes_rightward = |letter: char| letter.is_alphanumeric() && !runs_left(letter);
    let goes_leftward =
        |letter: char| goes_left(letter) || RIGHT_TO_LEFT.contains(&letter) || parts_a_line(letter);
    let mut letters = text.char_indices().peekable();
    let Some((_, first)) = letters.next() else {
        return 0;
    };
    let mut end = first.len_utf8();
    if !goes_rightward(first) {
        return end;
    }
    let mut is_a_number = first.is_numeric();
    while let Some((at, letter)) = letters.next() {
        if is_arabic_digit(letter) != is_arabic_digit(first) && letter.is_alphanumeric() {
            break;
        }
        if goes_rightward(letter) {
            is_a_number &= letter.is_numeric();
            end = at + letter.len_utf8();
            continue;
        }
        let next_is_digit = letters.peek().is_some_and(|(_, next)| next.is_numeric());
        if goes_leftward(letter) || is_a_number && !(is_a_point(letter) && next_is_digit) {
            break;
        }
    }
    end
}

impl Order {
    /// The lines of a text, each as it stands by itself: from where to where.
    pub fn of_lines(text: &str) -> impl Iterator<Item = (Range<usize>, Order)> {
        let mut from = 0;
        text.split('\n').map(move |line| {
            let at = from..from + line.len();
            from = at.end + 1;
            (at, Order::of(line))
        })
    }

    /// One line.
    pub fn of(text: &str) -> Order {
        let mut looked = Looked::default();
        let shown = |(_, letter): &(usize, char)| is_a_mark(*letter) || !is_invisible(*letter);
        for (at, letter) in text.char_indices().filter(shown) {
            if is_an_accent(letter) {
                continue;
            }
            if is_a_mark(letter) {
                looked.mark(letter);
                continue;
            }
            if is_blank(letter) {
                looked.begins_anew();
            }
            if goes_left(letter) {
                looked.leftward(letter);
            } else if (letter.is_alphanumeric() || goes_right(letter)) && !is_a_sign(letter) {
                looked.letter(at, letter);
            } else {
                let mut after = text[at + letter.len_utf8()..].chars();
                looked.sign(letter, after.find(|next| !is_invisible(*next)));
            }
            looked.before = Some(letter);
        }
        looked.order.compares_loosely |= looked.has_compared;
        // With no letters of ours a person reads such numbers from the right, as the file has them.
        looked.order.takes_along |= looked.takes_arabic && looked.order.letters[0] > 0;
        looked.order.has_sign_at_end =
            looked.has_number && (looked.is_signed || looked.ends_signed);
        looked.order
    }

    /// Whether a person would read it from the left.
    pub fn is_from_left(&self) -> bool {
        let [rightward, leftward] = self.letters;
        leftward == 0 || leftward < rightward
    }

    /// Whether it is seen in another order where it goes from right to left as letters of a
    /// language that does: it begins with a number, and holds more than that.
    pub fn is_led_by_a_number(&self) -> bool {
        self.first == Some(Kind::Number) && (self.words > 1 || self.has_sign_at_end)
    }

    /// Whether the signs in it that show nothing may turn it, wherever it stands. One that makes
    /// what follows go to the left turns words, blanks and stops in more ways than are worth
    /// telling apart, and so does one that only goes there itself when a number comes after it.
    pub fn is_turned(&self) -> bool {
        // One word, or one number with nothing beside it, has nothing to change places with.
        let is_alone = self.words == 1 && !self.compares;
        let is_alone = is_alone && !self.has_sign_at_end && !self.has_number_with_end;
        let turns = self.embeds && (self.words > 0 || self.compares)
            || self.has_digit_after_mark
            || self.has_mark && self.compares;
        self.parts_a_number || self.is_from_left() && turns && !is_alone
    }

    /// Whether it may be turned in a line that goes from right to left.
    pub fn is_turned_from_right(&self) -> bool {
        let is_parted = self.has_mark_between || self.has_other_between || self.has_break_between;
        let is_led = self.is_led_by_a_number() || self.has_sign_at_end;
        self.is_from_left() && (is_led || is_parted || self.compares_loosely)
    }
}

/// A line up to one of its letters.
#[derive(Default)]
struct Looked {
    order: Order,
    after: After,
    /// Digits that Arabic writes came since the last letter that goes to the right, and something
    /// after them that goes along.
    after_arabic: bool,
    takes_arabic: bool,
    /// The first of them touches what is before it. After it goes along with something, it does not.
    joins_arabic: bool,
    /// What goes on here is a number of them.
    is_arabic: bool,
    /// A sign that says more came before the first word, or since the last word or number.
    is_signed: bool,
    ends_signed: bool,
    has_number: bool,
    /// The last of what is seen.
    before: Option<char>,
    /// Since the last blank a sign came that says more of a number, or a number.
    has_sign_before: bool,
    has_number_before: bool,
    /// That number goes along with something, also when what comes after it no longer does.
    goes_along: bool,
    /// Something that goes to the left came last, and a number of Arabic before that: what touches
    /// it now is seen beside that number.
    is_beside_arabic: bool,
    /// Since something that goes to the left, a sign that says more came and touched what is before
    /// it.
    has_sign_since: bool,
    /// The number that goes along, or one of Arabic, ends in a point, which is seen before it if
    /// something that goes to the left comes next.
    ends_in_a_point: bool,
    /// The word or number that goes on here.
    in_a: Option<Kind>,
    /// What came since the first word: signs that show nothing, letters that go to the left, and
    /// what parts words there.
    mark: bool,
    other: bool,
    parting: bool,
    /// A letter that goes to the right came.
    is_after_a_letter: bool,
    /// A sign that compares came since, and no such letter yet.
    has_compared: bool,
    /// A number goes on here, up to a digit or a point, and a sign that goes to the left came since.
    in_a_number: bool,
    is_number_marked: bool,
}

impl Looked {
    fn is_after_a_digit(&self) -> bool {
        self.before.is_some_and(char::is_numeric)
    }

    /// A sign that shows nothing.
    fn mark(&mut self, letter: char) {
        if letter == END_OF_IT {
            // What stood before the word there is seen in the middle of it.
            self.in_a = self.in_a.filter(|_| !self.order.embeds);
            return;
        }
        let is_leftward = RIGHT_TO_LEFT.contains(&letter);
        self.in_a = None;
        self.is_arabic = false;
        if letter == LEFT_TO_RIGHT {
            self.order.begins_leftward.get_or_insert(false);
            // A number that goes along with something ends here, and its other digits do not.
            self.is_number_marked |= self.in_a_number && self.after != After::Nothing;
            self.ends_what_is_taken_along();
            return;
        }
        self.is_number_marked |= self.in_a_number;
        self.order.embeds |= letter == EMBEDDING;
        if is_leftward {
            self.order.has_mark = true;
            self.mark |= self.order.words > 0;
            self.order.begins_leftward.get_or_insert(true);
        }
        self.goes_leftward();
    }

    /// A letter or a sign that goes to the left.
    fn leftward(&mut self, letter: char) {
        self.order.letters[1] += usize::from(is_written_leftward(letter));
        self.order.begins_leftward.get_or_insert(true);
        self.other |= self.order.words > 0;
        self.in_a = None;
        self.in_a_number = false;
        self.goes_leftward();
        self.begins_anew();
    }

    /// What comes next touches no sign and no number.
    fn begins_anew(&mut self) {
        self.has_sign_before = false;
        self.has_number_before = false;
        self.goes_along = false;
    }

    fn goes_leftward(&mut self) {
        // Of what stands between two such parts the last is seen first, beside what the first one
        // touches, and a sign that touched that is seen away from it.
        let has_sign = self.has_sign_since || self.before.is_some_and(says_more);
        self.order.takes_along |= self.after == After::Joined && has_sign || self.ends_in_a_point;
        self.has_sign_since = false;
        // What it touches is then seen beside the number that comes next.
        let is_joined = self.before.is_some_and(joins_what_is_next);
        self.after = match self.after {
            After::Nothing if is_joined => After::Joined,
            After::Nothing => After::Leftward,
            _ if self.is_after_a_digit() => After::Joined,
            after => after,
        };
        self.order.takes_along |= self.joins_arabic;
        self.is_beside_arabic |= self.after_arabic;
        self.compared_with(false);
    }

    fn ends_what_is_taken_along(&mut self) {
        self.after = After::Nothing;
        self.ends_in_a_point = false;
        self.after_arabic = false;
        self.joins_arabic = false;
    }

    /// What a sign that compares is followed by.
    fn compared_with(&mut self, is_a_letter: bool) {
        self.order.compares_loosely |= self.has_compared && !is_a_letter;
        self.has_compared = false;
    }

    /// A letter or a digit that goes to the right, or with what is around it.
    fn letter(&mut self, at: usize, letter: char) {
        let is_digit = letter.is_numeric();
        let is_a_sign_too = is_a_sign_of_a_number(letter);
        let is_arabic = is_arabic_digit(letter);
        if is_arabic != self.is_arabic || is_a_sign_too {
            // Such a number is a word by itself, whatever it touches.
            self.in_a = None;
            let is_joined = self.has_sign_before || self.before.is_some_and(joins_what_is_next);
            self.joins_arabic |= is_arabic && is_joined;
        }
        self.is_arabic = is_arabic;
        self.has_number |= is_digit;
        self.ends_signed = false;
        self.order.parts_a_number |= is_digit && self.in_a_number && self.is_number_marked;
        self.in_a_number = is_digit;
        self.is_number_marked = false;
        self.compared_with(goes_right(letter));
        self.parting |= self.order.words > 0 && self.in_a.is_none() && is_arabic;
        if is_digit {
            self.order.has_digit_after_mark |= self.order.has_mark;
            self.digit(letter);
        } else {
            self.order.letters[0] += 1;
            // The number that goes along leaves its letters behind.
            self.order.takes_along |= self.goes_along;
            if goes_right(letter) {
                self.order.begins_leftward.get_or_insert(false);
                self.ends_what_is_taken_along();
                self.is_after_a_letter = true;
            }
        }
        if self.in_a.is_none() {
            self.begin_a_word(at);
        }
        self.name(letter);
        self.has_sign_before = false;
        self.has_number_before = is_digit;
        self.goes_along &= is_digit;
        self.order.takes_along |= self.is_beside_arabic;
        self.is_beside_arabic = false;
        self.order.to = at + letter.len_utf8();
        if is_a_sign_too {
            // The last of several is seen at the other end, as a sign would be.
            self.ends_signed = self.order.words > 1;
            self.in_a = None;
        }
    }

    fn digit(&mut self, letter: char) {
        let goes_on = |before: char| before.is_numeric() || is_a_point(before);
        let goes_on = self.in_a.is_some() && self.before.is_some_and(goes_on);
        if !goes_on {
            self.order.takes_along |= self.goes_along;
            self.goes_along = self.after != After::Nothing;
        }
        if !goes_on && self.after != After::Nothing {
            self.order.takes_along |= self.after == After::Joined || self.has_sign_before;
            self.after = After::Joined;
        }
        self.takes_arabic |= !goes_on && self.after_arabic;
        self.after_arabic |= is_arabic_digit(letter);
    }

    fn begin_a_word(&mut self, at: usize) {
        let order = &mut self.order;
        if order.words == 0 {
            order.from = at;
        }
        order.words += 1;
        order.has_mark_between |= self.mark;
        order.has_other_between |= self.other;
        order.has_break_between |= self.parting;
    }

    /// Letters on a number make a word of it, when they go to the right by themselves.
    fn name(&mut self, letter: char) {
        let kind = match self.in_a {
            Some(Kind::Word) => Kind::Word,
            _ if goes_right(letter) => Kind::Word,
            _ => Kind::Number,
        };
        if self.order.words == 1 {
            self.order.first = Some(kind);
        }
        self.in_a = Some(kind);
    }

    /// Any other sign, or a blank.
    fn sign(&mut self, letter: char, next: Option<char>) {
        let next_is_digit = next.is_some_and(char::is_numeric);
        let is_inside = is_a_point(letter) && next_is_digit;
        self.order.parts_a_number |= is_inside && self.in_a_number && self.is_number_marked;
        self.in_a_number &= is_a_point(letter);
        if self.in_a == Some(Kind::Number) && is_inside {
            return;
        }
        self.in_a = None;
        let is_parting = parts_a_line(letter) || is_arabic_point(letter);
        self.parting |= self.order.words > 0 && is_parting;
        // By itself such a point goes as the digits of Arabic do.
        let is_by_itself = is_arabic_point(letter) && !next_is_digit;
        self.takes_arabic |= is_by_itself && self.after_arabic;
        self.order.takes_along |= is_by_itself && self.ends_in_a_point;
        self.after_arabic |= is_by_itself;
        let is_after_a_number = self.has_number_before && (self.goes_along || self.after_arabic);
        self.ends_in_a_point |= is_a_point(letter) && is_after_a_number;
        if says_more(letter) || is_inside {
            self.is_signed |= self.order.words == 0;
            self.ends_signed = true;
        }
        if says_more(letter) && self.has_number_before {
            // The number goes along with what is before it, and this stays behind.
            self.order.takes_along |= self.goes_along;
            self.joins_arabic |= self.is_arabic;
        }
        let is_joined = joins_what_is_next(letter) && !is_a_point(letter);
        self.order.takes_along |= is_joined && self.is_beside_arabic;
        self.has_sign_before |= is_a_point(letter) || says_more(letter);
        let is_touching = self.before.is_some_and(|before| !is_blank(before));
        self.has_sign_since |= is_touching && says_more(letter);
        self.is_beside_arabic &= !is_blank(letter);
        self.order.has_number_with_end |= is_a_point(letter) && self.is_after_a_digit();
        if compares(letter) {
            self.order.compares = true;
            self.order.takes_along |= self.after != After::Nothing;
            self.order.compares_loosely |= !self.is_after_a_letter;
            self.has_compared = true;
        }
    }
}

#[cfg(test)]
mod laid_out;

#[cfg(test)]
mod tests {
    use super::*;

    const RLM: &str = "\u{200F}";
    const RLE: &str = "\u{202B}";
    const PDF: &str = "\u{202C}";

    /// As Excel 16 shows them, in a cell that says nothing of its order, or that it is from right
    /// to left.
    #[test]
    fn words_are_turned_where_excel_turns_them() {
        for (text, by_itself, from_right) in [
            ("Aa Bb Cc", false, false),
            ("Aa 11 22", false, false),
            ("A4 B5", false, false),
            ("11a 22b", false, false),
            ("11.22.33", false, false),
            ("1,250.75", false, false),
            ("11:22", false, false),
            ("11%", false, false),
            ("1 250", false, true),
            ("11 Bb 33", false, true),
            ("-5", false, true),
            (".5", false, true),
            ("Aa .5", false, false),
            ("-5kg", false, true),
            (".5kg", false, true),
            ("5kg-", false, true),
            ("Aa 5-", false, true),
            ("Aa 5 -", false, true),
            ("- Aa 5", false, true),
            ("Aa 5\u{BD}", false, true),
            ("Aa* - Bb-", false, false),
            ("Aa 5-6 Bb 5.", false, false),
            ("5\u{2C6}6", false, true),
            ("\u{2B9}5", false, true),
            (&format!("{RLM}- 5"), true, true),
            (&format!("{RLM}5\u{BD}"), true, true),
            ("Aa\u{663} Bb", false, true),
            ("Aa \u{663}Bb", false, true),
            ("Aa \u{66B} Bb", false, true),
            ("Aa \u{663}\u{66B}\u{665}", false, true),
            ("\u{663}\u{66B}\u{665}", false, false),
            ("Aa 5\u{663} \u{5D0} Bb", true, true),
            ("Aa\u{663} \u{5D0} Bb", true, true),
            ("Aa -\u{663} \u{5D0} Bb", true, true),
            ("Aa \u{663}- \u{5D0} Bb", true, true),
            ("Aa \u{663}\u{200E} -\u{663} \u{5D0} Bb", true, true),
            ("Aa \u{5D0} 5- Bb", true, true),
            ("Aa \u{5F4}5.\u{5F4} Bb", true, true),
            ("Aa \u{5D0} 1,5, \u{5D0} Bb", true, true),
            ("Aa \u{5D0} 5.\u{200F} Bb", true, true),
            ("Aa \u{5D0} 5. Bb \u{5D0} Cc", false, true),
            ("Aa \u{5F4}Bb 5.\u{5F4} Cc", false, true),
            ("Aa 5. \u{5D0} Bb", false, true),
            ("Aa 5\u{66C} \u{663} Bb", true, true),
            ("Aa \u{5D0} 5. \u{66C} Bb", true, true),
            ("Aa \u{5D0} 5 \u{66C} Bb", false, true),
            ("Aa 5\u{66C} Bb", false, true),
            ("Aa 1\u{66C}250 Bb", false, false),
            ("Aa \u{663}, \u{5D0} Bb", true, true),
            ("Aa \u{663}\u{61C}, \u{5D0} Bb", true, true),
            ("Aa \u{5D0} 5%. \u{5D0} Bb", true, true),
            ("Aa \u{5D0} 5 . \u{5D0} Bb", false, true),
            ("Aa \u{663}, Bb \u{5D0} Cc", false, true),
            (&format!("{RLE} Aa{PDF}Bb"), true, true),
            (&format!("{RLE}-5{PDF}6"), true, true),
            (&format!("{RLE} Aa{PDF}"), false, false),
            (&format!("Aa{PDF}Bb"), false, false),
            ("Aa \u{5D0} 5\u{200E}- Bb", true, true),
            ("Aa \u{5D0} 5\u{200E} - Bb", false, true),
            ("Aa \u{5D0} 5Bb", true, true),
            ("Aa \u{5D0} 5\u{200E}Bb", true, true),
            ("Aa \u{5D0} 5\u{200E} Bb", false, true),
            ("Aa \u{5D0} -€5 Bb", true, true),
            ("Aa \u{5D0} -(5) Bb", true, true),
            ("Aa \u{5D0} €5 (6) Bb", true, true),
            ("Aa \u{5D0} €5 Bb", false, true),
            ("Aa \u{5D0} - €5 Bb", false, true),
            ("Aa \u{5D0} 5%- Bb", true, true),
            ("Aa \u{5D0} 5% - Bb", false, true),
            ("Aa 5\u{5D0} -\u{200F} Bb", true, true),
            ("Aa 5\u{200F}- , \u{5D0} Bb", true, true),
            ("Aa 5\u{200F}- Bb", false, true),
            ("Aa \u{5D0} 5 - \u{5D0} Bb", false, true),
            ("Aa 5 \u{5D0}-\u{5D0} Bb", false, true),
            ("Aa \u{663}%- \u{5D0} Bb", true, true),
            ("Aa -(\u{663}) \u{5D0} Bb", true, true),
            ("Aa (\u{663}) \u{5D0} Bb", false, true),
            ("Aa \u{663} \u{5D0}- Bb", true, true),
            ("Aa \u{663} \u{5D0}Bb", true, true),
            ("Aa \u{663} \u{5D0} - Bb", false, true),
            ("Aa \u{663} \u{5D0}% Bb", true, true),
            ("Aa \u{663} \u{5D0}\u{200E}5 Bb", true, true),
            ("Aa \u{663} \u{5D0}\u{200E} 5 Bb", false, true),
            ("Aa \u{663} \u{5D0}\u{200E}\u{200F}Bb", true, true),
            ("Aa \u{5D0} \u{663}\u{200E}%5 Bb", true, true),
            ("Aa \u{663} \u{5D0}, Bb", false, true),
            ("Aa \u{663} \u{5D0},Bb", true, true),
            ("Aa 5 \u{5D0}- Bb", false, true),
            ("Aa 5\u{5D0} \u{5D0} Bb", false, true),
            ("Aa \u{663} - \u{5D0} Bb", false, true),
            ("Aa(\u{663}) \u{5D0} Bb", false, true),
            ("Aa \u{5D0} \u{663}Bb", true, true),
            ("Aa \u{5D0}\u{663}Bb", true, true),
            ("Aa \u{5D0} 5½ Bb", true, true),
            ("Aa \u{5D0} 5 - Bb", false, true),
            ("Aa \u{5D0} 5, 6% Bb", true, true),
            ("Aa \u{5D0} 5% Bb", false, true),
            ("Aa \u{5D0} ½ 5 Bb", true, true),
            ("Aa \u{5D0} ½ Bb", false, true),
            ("Aa \u{5D0} ⒈ ⒉ Bb", true, true),
            ("Aa \u{5F4}½ ¼\u{5F4} Bb", true, true),
            (&format!("Aa {RLM}½ ¼{RLM} Bb"), true, true),
            (&format!("Aa {RLM}½{RLM} Bb"), true, true),
            (&format!("{RLM}½"), false, false),
            ("ⓐⓑ \u{5D0} 5 6 ⓒ", true, true),
            ("⒜⒝ \u{5D0} 5 6 ⒞", true, true),
            ("① Aa ② Bb", false, true),
            ("½ Aa ¼ Bb", false, true),
            ("Aa ½", false, true),
            ("Aa ½ Bb", false, false),
            ("½", false, false),
            ("Aa 5 Cafe\u{301}", false, false),
            ("Aa 5 Cafe\u{301}-", false, true),
            ("Hawaiʻi 5ʹ", false, true),
            ("Aa \u{663} \u{5D0} Bb", false, true),
            ("Aa \u{663} Bb \u{5D0} Cc", false, true),
            ("\u{662} \u{663} Aa", true, true),
            ("\u{662} \u{663}", false, true),
            ("Aa > Bb", false, false),
            ("Aa > \u{5D0}", false, true),
            ("Aa > 11", false, true),
            ("11 > Aa", false, true),
            ("Aa \u{5D0}\u{5D1} Cc", false, true),
            (&format!("{RLM}Aa Bb Cc"), false, false),
            (&format!("{RLM}Aa {RLM}Bb {RLM}Cc"), false, true),
            (&format!("Aa {RLM}Bb {RLM}Cc"), false, true),
            (&format!("{RLM}1 250"), true, true),
            (&format!("11 {RLM}22 {RLM}33"), true, true),
            (&format!("{RLM}-5"), true, true),
            (&format!("Bb Cc{RLM}"), false, false),
            (&format!("\u{202B}Aa {RLM}Bb\u{202C}"), true, true),
            // Such a sign turns more than is worth telling apart.
            ("\u{202B}Aa Bb\u{202C}", true, true),
            ("Aa Bb\u{202B}", true, true),
            // One word has nothing to change places with, nor has a number without a sign.
            ("\u{202B}Aa.\u{202C}", false, false),
            ("\u{202B}1,250%\u{202C}", false, false),
            (&format!("{RLM}1250"), false, false),
            (&format!("{RLM}.5"), true, true),
            (&format!("-{RLM}5"), true, true),
            (&format!("{RLM}5."), true, true),
            (&format!("{RLM}5\u{200B}-"), true, true),
            (&format!("{RLM}>Aa"), true, true),
            ("\u{202B}(. \u{202C}", false, false),
            ("\u{202B}11 22\u{202C}", true, true),
            ("\u{200E}Aa Bb 11 22", false, false),
            // A person who reads these reads them from the right, as the file has them.
            ("\u{5D0}\u{5D1} 11 22", false, false),
            ("\u{5D0}\u{5D1}\u{5D2} Aa 11", false, false),
            ("11 \u{5D0}\u{5D1}\u{5D2} Aa", false, false),
        ] {
            let order = Order::of(text);
            let turns_itself = order.is_turned() || order.is_from_left() && order.takes_along;
            assert_eq!(turns_itself, by_itself, "{text:?} by itself");
            let is_turned = turns_itself || order.is_turned_from_right();
            assert_eq!(is_turned, from_right, "{text:?} from right to left");
        }
    }

    #[test]
    fn each_line_stands_by_itself() {
        let text = format!("Aa 11\n{RLM}22 33\n\n-5");
        let lines: Vec<(Range<usize>, Order)> = Order::of_lines(&text).collect();
        let at: Vec<&str> = lines.iter().map(|(at, _)| &text[at.clone()]).collect();
        assert_eq!(at, ["Aa 11", &format!("{RLM}22 33"), "", "-5"]);
        let turned: Vec<bool> = lines.iter().map(|(_, order)| order.takes_along).collect();
        assert_eq!(turned, [false, true, false, false]);
        let words: Vec<usize> = lines.iter().map(|(_, order)| order.words).collect();
        assert_eq!(words, [2, 2, 0, 1]);
    }

    #[test]
    fn what_stands_before_the_first_word_stands_between_none() {
        for (before, is_between) in [("", false), ("Aa ", true)] {
            let marked = Order::of(&format!("{before}{RLM}Bb Cc"));
            assert_eq!(marked.has_mark_between, is_between);
            let other = Order::of(&format!("{before}\u{5D0}Bb Cc"));
            assert_eq!(other.has_other_between, is_between);
            let parted = Order::of(&format!("{before}\u{2029}Bb Cc"));
            assert_eq!(parted.has_break_between, is_between);
        }
    }

    /// Its parts change places, whichever way the rest is read.
    #[test]
    fn a_sign_that_shows_nothing_parts_a_number() {
        for (text, is_parted) in [
            ("12\u{200F}34", true),
            ("1\u{200F},250", true),
            ("1,\u{61C}250", true),
            ("12\u{202B}34", true),
            ("12\u{200E}34", true),
            ("12\u{200F} 34", false),
            ("12\u{200F}Aa34", false),
            ("12\u{5D0}\u{200F}34", false),
            ("12\u{200F}..34", true),
            ("12.\u{200F}Aa", false),
            ("12\u{200B}34", false),
        ] {
            let order = Order::of(&format!("\u{5D0}\u{5D1}\u{5D2}\u{5D3} {text} Aa"));
            assert_eq!(
                (order.is_from_left(), order.parts_a_number),
                (false, is_parted),
                "{text:?}"
            );
            assert_eq!(order.is_turned(), is_parted, "{text:?}");
        }
        // Nothing there goes to the left.
        assert!(!Order::of("Aa 12\u{200E}34").parts_a_number);
    }

    /// A Hebrew letter with a dozen points on it is one letter, and a sign beside a letter of ours
    /// is none.
    #[test]
    fn only_letters_say_which_way_a_line_is_read() {
        let points = "\u{5B8}".repeat(12);
        assert!(Order::of(&format!("Alice \u{5D0}{points}")).is_from_left());
        assert!(!Order::of("Aa \u{5D0}\u{5D1}\u{5D2}").is_from_left());
        for ends_it in ["Bb", "\u{3A9}", "\u{42F}", "\u{4E2D}", "\u{200E}"] {
            let order = Order::of(&format!("Aa \u{5D0} {ends_it} 22 33"));
            assert!(!order.takes_along, "{ends_it:?}");
        }
        for sign in ["\u{2B9}", "\u{2C6}", "\u{345}", "\u{5B8}", "\u{915}", "."] {
            for text in [
                format!("Aa \u{5D0} {sign} 22 33"),
                format!("Aa \u{5D0} {sign}22 33"),
            ] {
                assert!(Order::of(&text).takes_along, "{text:?}");
            }
        }
    }

    #[test]
    fn a_word_is_as_long_as_its_letters_and_digits() {
        let order = Order::of("(11.5 Aa3b, 7\u{AD}8!)");
        assert_eq!((order.words, order.first), (3, Some(Kind::Number)));
        assert_eq!(Order::of("3b, 78").first, Some(Kind::Word));
        assert_eq!(Order::of("78, 3b").first, Some(Kind::Number));
        // A sign that is taken for a letter goes as the number does.
        assert_eq!(Order::of("\u{2B9}78 3b").first, Some(Kind::Number));
        assert_eq!((order.from, order.to), (1, 16));
        assert_eq!(Order::of(" - ").words, 0);
    }

    #[test]
    fn what_stands_beside_a_number_is_seen_at_its_other_end() {
        const HE: &str = "\u{5D0}\u{5D1}";
        const EH: &str = "\u{5D1}\u{5D0}";
        for (text, seen) in [
            ("", String::new()),
            ("22.", ".22".into()),
            (".5", "5.".into()),
            ("-5", "5-".into()),
            ("1,250.75", "1,250.75".into()),
            ("22. 5", "5 .22".into()),
            ("22 33", "33 22".into()),
            // Words that go from left to right stay, with what is between them.
            ("Aa 22", "Aa 22".into()),
            ("Aa.Bb, Cc.", ".Aa.Bb, Cc".into()),
            ("22 Aa", "Aa 22".into()),
            (&format!("Aa{HE}Bb"), format!("Bb{EH}Aa")),
            (&format!("22 {HE}."), format!(".{EH} 22")),
            ("Aa\u{200F}Bb", "Bb\u{200F}Aa".into()),
            ("Aa\u{85}Bb", "Bb\u{85}Aa".into()),
            ("Aa\u{660}", "\u{660}Aa".into()),
            // Letters on a number make a word of it, whose points part nothing.
            ("22kg. Aa", "22kg. Aa".into()),
        ] {
            assert_eq!(from_the_right(text), seen, "{text:?}");
        }
    }

    #[test]
    fn two_texts_are_the_same_only_when_a_person_reads_the_same() {
        assert_eq!(read_from_left("Aa 22.33, -5 .5%"), " Aa 22.33 -5 .5");
        for (one, other, are_same) in [
            ("Bob pays", "pays Bob", false),
            ("no table", "notable", false),
            ("22 Bob", "Bob 22", false),
            ("a.b", "a b", true),
            ("22.33", ".2233", false),
            ("22.33", "2233", false),
            ("22.33", "22 .33", false),
            ("22 33", "2233", false),
            ("22 33", "33 22", false),
            ("-5", "5-", false),
            ("5", "-5", false),
            (".5", "5", false),
            // What is no part of a number changes nothing, nor do words.
            ("22 33", "22  33", true),
            ("22, 33", "22 ,33", false),
            ("22 33.", ". 22 33", true),
            ("11%", "%11", true),
            ("", ".", true),
        ] {
            assert_eq!(
                read_from_left(one) == read_from_left(other),
                are_same,
                "{one:?}, {other:?}"
            );
        }
    }
}
