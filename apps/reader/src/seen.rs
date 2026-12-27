//! A file's characters as a person sees them (`fixtures/w7/README.md`): in every format a space of
//! any kind is a space, a hyphen that only may break a word is nothing, and one that never breaks
//! is a hyphen. A character nobody sees is left out: a model would read it.

use crate::{Read, refused};
use delego_domain::reading::{Mark, Why};
use delego_domain::text::{is_blank, is_invisible};

/// Letters lower than this many points are marked as tiny (ADR-037, 7).
pub const TINY: f64 = 4.0;
/// The same for the longer side of a letter's own shape. A font may have letters far smaller than
/// it says, and one that is less than four points large has an `a` of about this.
pub const TINY_SHAPE: f64 = 1.5;
/// And for the shorter one: no letter is as thin as this that anybody reads.
pub const THIN_SHAPE: f64 = 0.1;

/// What is hard to see about some letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub white: bool,
    pub tiny: bool,
    /// Some of them are out of sight.
    pub partly: bool,
    /// A formula gave them.
    pub computed: bool,
}

impl Looks {
    pub fn with(self, other: Looks) -> Looks {
        Looks {
            white: self.white || other.white,
            tiny: self.tiny || other.tiny,
            partly: self.partly || other.partly,
            computed: self.computed || other.computed,
        }
    }

    pub fn marks(self) -> Vec<Mark> {
        [
            (self.white, Mark::White),
            (self.tiny, Mark::Tiny),
            (self.partly, Mark::Partly),
            (self.computed, Mark::Computed),
        ]
        .into_iter()
        .filter_map(|(is_so, mark)| is_so.then_some(mark))
        .collect()
    }
}

/// What is seen of some text.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub text: String,
    /// It also held letters in characters that show nothing. That is text the file hides.
    pub hides_letters: bool,
}

/// The way letters are made to run whatever their own is: each word then reads backwards that
/// would run the other way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
}

impl Way {
    /// Whether some letters or digits of a text run the other way by themselves.
    pub fn turns_some(self, text: &str) -> bool {
        text.chars().any(|letter| match self {
            Way::Left => letter.is_alphanumeric() && !runs_left(letter),
            Way::Right => runs_left(letter),
        })
    }
}

/// Whether a letter is of a script that is written from right to left: Hebrew, Arabic, and the
/// others Unicode keeps beside them.
pub fn runs_left(letter: char) -> bool {
    letter.is_alphabetic() && is_kept_with_them(letter)
}

fn is_kept_with_them(letter: char) -> bool {
    matches!(letter,
        '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
        | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
}

/// Whether something is a letter that is written by itself in such a script, and not a sign on one:
/// some alphabets have dozens of those on a letter.
pub fn is_written_leftward(letter: char) -> bool {
    matches!(letter,
        '\u{5D0}'..='\u{5EA}' | '\u{5EF}'..='\u{5F2}' | '\u{620}'..='\u{64A}'
        | '\u{66E}'..='\u{66F}' | '\u{671}'..='\u{6D3}' | '\u{6D5}' | '\u{6FA}'..='\u{6FC}'
        | '\u{710}' | '\u{712}'..='\u{72F}' | '\u{74D}'..='\u{7A5}' | '\u{7CA}'..='\u{7EA}'
        | '\u{8A0}'..='\u{8C9}' | '\u{FB1D}' | '\u{FB1F}'..='\u{FB28}' | '\u{FB2A}'..='\u{FBB1}'
        | '\u{FBD3}'..='\u{FD3D}' | '\u{FD50}'..='\u{FDFB}' | '\u{FE70}'..='\u{FEFC}'
        | '\u{1E900}'..='\u{1E943}')
        && letter.is_alphabetic()
}

/// Whether a letter surely goes from left to right: of a script known for it, and no sign on
/// another letter or beside one, which go as what is around them does. Letters in a circle or in
/// brackets, `ⓐ` and `⒜`, do too, and so do those that flags are made of.
pub fn goes_right(letter: char) -> bool {
    let is_drawn_around = matches!(letter,
        '\u{249C}'..='\u{24E9}' | '\u{1F110}'..='\u{1F12E}' | '\u{1F130}'..='\u{1F169}'
        | '\u{1F170}'..='\u{1F1AC}' | '\u{1F1E6}'..='\u{1F1FF}');
    let is_a_letter = matches!(letter,
        'A'..='Z' | 'a'..='z' | '\u{C0}'..='\u{2B8}' | '\u{370}'..='\u{373}'
        | '\u{376}'..='\u{377}' | '\u{37B}'..='\u{481}' | '\u{48A}'..='\u{587}'
        | '\u{1E00}'..='\u{1FFF}' | '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}'
        | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}'
        | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}');
    is_drawn_around || is_a_letter && letter.is_alphabetic()
}

/// Whether something that Unicode counts among letters is a sign beside them, and goes as what is
/// around it does: `ʹ`, `ˆ`.
pub fn is_a_sign(letter: char) -> bool {
    matches!(letter,
        '\u{2B9}' | '\u{2BA}' | '\u{2C6}'..='\u{2CF}' | '\u{2EC}' | '\u{374}' | '\u{2E2F}'
        | '\u{A67F}' | '\u{A717}'..='\u{A71F}' | '\u{A788}')
}

/// Whether a number goes as what is around it does, as a sign would: `½`, `①`.
pub fn is_a_sign_of_a_number(letter: char) -> bool {
    matches!(letter,
        '\u{BC}'..='\u{BE}' | '\u{C78}'..='\u{C7E}' | '\u{17F0}'..='\u{17F9}'
        | '\u{2150}'..='\u{215F}' | '\u{2189}' | '\u{2460}'..='\u{2487}'
        | '\u{24EA}'..='\u{24FF}' | '\u{2776}'..='\u{2793}' | '\u{2CFD}'
        | '\u{3251}'..='\u{325F}' | '\u{32B1}'..='\u{32BF}' | '\u{10140}'..='\u{10178}'
        | '\u{1018A}' | '\u{1018B}' | '\u{11052}'..='\u{11065}' | '\u{1F10B}' | '\u{1F10C}')
}

/// Whether something is drawn on what is before it, and goes with it: an accent of its own.
pub fn is_an_accent(letter: char) -> bool {
    matches!(letter,
        '\u{300}'..='\u{36F}' | '\u{483}'..='\u{489}' | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20F0}' | '\u{FE20}'..='\u{FE2F}')
}

/// Whether something goes from right to left by itself: such a letter, or a sign or a number of such
/// a script, but for the digits of Arabic and the signs that go as what is around them does.
pub fn goes_left(letter: char) -> bool {
    let goes_along = matches!(letter,
        '\u{606}' | '\u{607}' | '\u{609}' | '\u{60A}' | '\u{60C}' | '\u{60E}' | '\u{60F}'
        | '\u{66A}'..='\u{66C}' | '\u{6DE}' | '\u{6E9}' | '\u{6F0}'..='\u{6F9}'
        | '\u{7F6}'..='\u{7F9}' | '\u{FD3E}'..='\u{FD4F}' | '\u{FDCF}'
        | '\u{FDFD}'..='\u{FDFF}');
    is_kept_with_them(letter) && !is_arabic_digit(letter) && !goes_along
}

/// The digits that Arabic writes. A number of them goes to the right in itself, and what is before
/// it and after it goes to the left where the text does.
pub fn is_arabic_digit(letter: char) -> bool {
    matches!(letter, '\u{660}'..='\u{669}' | '\u{10D30}'..='\u{10D39}' | '\u{10E60}'..='\u{10E7E}')
}

/// Whether what follows a text stands after something that goes from right to left: a letter or a
/// sign of such a script, or one that shows nothing. `None` when nothing in it says so.
pub fn ends_leftward(text: &str) -> Option<bool> {
    let ways = text.chars().rev().map(|letter| match letter {
        '\u{200E}' => Some(false),
        '\u{200F}' | '\u{61C}' | '\u{202B}' | '\u{202E}' | '\u{2067}' => Some(true),
        _ if is_invisible(letter) => None,
        _ => Some(is_kept_with_them(letter) && !letter.is_numeric()),
    });
    ways.flatten().next()
}

/// What a person sees of a text. One in which letters are made to run against their own way is
/// refused: a person would read them backwards.
pub fn seen(text: &str) -> Read<Seen> {
    let mut seen = Seen::default();
    // What says which way letters run, from the outermost, each up to its own end.
    let mut ways: Vec<Option<Way>> = Vec::new();
    seen.text.reserve(text.len());
    let mut before = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '\u{202A}' | '\u{202B}' => ways.push(None),
            '\u{202D}' => ways.push(Some(Way::Right)),
            '\u{202E}' => ways.push(Some(Way::Left)),
            '\u{202C}' => drop(ways.pop()),
            _ => {}
        }
        let way = ways.last().copied().flatten();
        if way.is_some_and(|way| way.turns_some(c.encode_utf8(&mut [0; 4]))) {
            return Err(refused(Why::UnreadableText));
        }
        match c {
            '\n' if before == Some('\r') => {}
            '\r' => seen.text.push('\n'),
            '\n' | '\t' => seen.text.push(c),
            '\u{2011}' => seen.text.push('-'),
            BLACK_FLAG => {
                seen.text.push(c);
                rest = after_a_flag(rest);
            }
            // Copies of the letters that show nothing.
            '\u{E0020}'..='\u{E007E}' => seen.hides_letters = true,
            '\u{1C}'..='\u{1F}' => {}
            c if is_invisible(c) => {}
            // Word and Excel draw a box for one of these, or leave a gap.
            c if c.is_control() || is_blank(c) => seen.text.push(' '),
            c => seen.text.push(c),
        }
        before = Some(c);
    }
    Ok(seen)
}

const BLACK_FLAG: char = '\u{1F3F4}';

/// The flags of England, Scotland and Wales are a black flag with their codes after it, in letters
/// that show nothing. No others are. Gives what stands after such a code.
fn after_a_flag(rest: &str) -> &str {
    let codes = ["gbeng", "gbsct", "gbwls"].iter().map(|code| {
        let letters = code
            .chars()
            .filter_map(|c| char::from_u32(0xE0000 + u32::from(c)));
        letters.chain(['\u{E007F}']).collect::<String>()
    });
    let mut found = codes.filter_map(|code| rest.strip_prefix(&code));
    found.next().unwrap_or(rest)
}

/// Whether a person sees nothing of a text that [`seen`] gave.
pub fn shows_nothing(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_hyphens_and_line_breaks_are_what_a_person_sees() {
        for (file, person) in [
            ("a\u{A0}b\u{202F}c\u{2003}d\u{3000}e", "a b c d e"),
            ("Kai\u{AD}ser\u{2011}weg", "Kaiser-weg"),
            (
                "one\r\ntwo\rthree\u{0B}four\u{2028}five",
                "one\ntwo\nthree four five",
            ),
            ("a\u{200B}b\u{FEFF}c\u{1F}d", "abcd"),
            // A box, or a gap: `10` is not what a person sees there.
            ("1\u{1}0\u{7F}0\u{85}0\u{92}0\u{2029}0", "1 0 0 0 0 0"),
            ("Iași, 5 µg · ✔\u{FE0F}", "Iași, 5 µg · ✔"),
        ] {
            assert_eq!(seen(file).expect("read").text, person, "{file:?}");
            assert!(!seen(file).expect("read").hides_letters, "{file:?}");
        }
    }

    /// Unicode has a copy of the letters that shows nothing: an order a model reads and no person.
    #[test]
    fn signs_and_digits_of_a_script_from_the_right_go_there_but_for_some() {
        for letter in "\u{5D0}\u{5BE}\u{5F4}\u{61B}\u{61F}\u{633}\u{66D}\u{6D4}\u{7C0}".chars() {
            assert!(goes_left(letter), "{letter:?}");
        }
        let along = "Aa1.\u{606}\u{607}\u{609}\u{60A}\u{60C}\u{60E}\u{60F}\u{660}\u{669}\u{66A}\
            \u{66B}\u{66C}\u{6DE}\u{6E9}\u{6F0}\u{6F9}\u{7F6}\u{FD3E}\u{FDCF}\u{FDFD}\u{10E60}";
        for letter in along.chars() {
            assert!(!goes_left(letter), "{letter:?}");
        }
    }

    #[test]
    fn letters_go_one_way_and_signs_on_them_none() {
        // Hebrew, Yiddish, Arabic, Persian, Syriac, Thaana, N'Ko, Adlam and their older forms.
        let leftward = "\u{5D0}\u{5EA}\u{5F2}\u{627}\u{64A}\u{66E}\u{6A9}\u{6D5}\u{6FA}\u{710}\u{712}\
            \u{75D}\u{780}\u{7CA}\u{8A0}\u{FB1D}\u{FB2A}\u{FBD3}\u{FDFB}\u{FE8D}\u{1E900}";
        for letter in leftward.chars() {
            assert!(
                is_written_leftward(letter) && !goes_right(letter),
                "{letter:?}"
            );
        }
        for letter in
            "Aaéșß\u{3A9}\u{42F}\u{561}\u{1E9E}\u{1F00}\u{3042}\u{30A2}\u{4E2D}\u{AC00}\u{FF21}"
                .chars()
        {
            assert!(
                goes_right(letter) && !is_written_leftward(letter),
                "{letter:?}"
            );
        }
        let neither = "\u{5B8}\u{5BF}\u{610}\u{64E}\u{670}\u{6E5}\u{730}\u{7A6}\u{7EB}\u{8E3}\u{FB1E}\u{FB29}\
            \u{345}\u{2B9}\u{2C6}\u{483}\u{660}\u{6F0}1.×÷ ";
        for letter in "ⒶⓩⓐⒶ⒜⒵🄐🅐🇷🇴".chars() {
            assert!(goes_right(letter) && !letter.is_numeric(), "{letter:?}");
        }
        for sign in "ʹʺˆ\u{2EC}\u{374}".chars() {
            assert!(is_a_sign(sign) && sign.is_alphabetic(), "{sign:?}");
        }
        for number in "¼¾⅓↉①⑩⑴⒇⓪⓿❶➓㉑㊿".chars() {
            assert!(
                is_a_sign_of_a_number(number) && number.is_numeric(),
                "{number:?}"
            );
        }
        for accent in "\u{301}\u{345}\u{36F}\u{20E3}".chars() {
            assert!(is_an_accent(accent) && !is_a_sign(accent), "{accent:?}");
        }
        for other in "A5²ªµʻ\u{660}\u{2160}⒈⒜ⓐ\u{4E00}\u{915}-".chars() {
            let is_other = is_a_sign(other) || is_a_sign_of_a_number(other) || is_an_accent(other);
            assert!(!is_other, "{other:?}");
        }
        for sign in neither.chars() {
            assert!(!goes_right(sign) && !is_written_leftward(sign), "{sign:?}");
        }
    }

    #[test]
    fn letters_that_show_nothing_are_left_out_and_known() {
        let order: String = "pay"
            .chars()
            .map(|c| char::from_u32(0xE0000 + c as u32).expect("its copy"))
            .collect();
        let hidden = seen(&format!("The dock opens at six.{order}")).expect("read");
        assert_eq!(hidden.text, "The dock opens at six.");
        assert!(hidden.hides_letters);
        let tags = |text: &str| -> String {
            let tag = |c: char| char::from_u32(0xE0000 + u32::from(c)).expect("its copy");
            text.chars().map(tag).collect()
        };
        for (code, is_a_flag) in [
            ("gbeng\u{7F}", true),
            ("gbsct\u{7F}", true),
            ("gbwls\u{7F}", true),
            ("gbeng", false),
            ("gbxxx\u{7F}", false),
            ("gbeng\u{7F}pay", false),
            ("payall", false),
        ] {
            let flag = seen(&format!("\u{1F3F4}{} office", tags(code))).expect("read");
            assert_eq!(flag.text, "\u{1F3F4} office", "{code}");
            assert_eq!(flag.hides_letters, !is_a_flag, "{code}");
        }
    }

    /// A mark no person sees makes the letters after it run the other way: the file has "pay", and
    /// a person reads "yap".
    #[test]
    fn letters_made_to_run_backwards_refuse_the_text() {
        for text in [
            "a \u{202E}pay\u{202C}",
            "\u{202E}12",
            "\u{202D}\u{5D0}\u{5D1}",
            "\u{202E}\u{202A}a\u{202C}b",
        ] {
            assert_eq!(seen(text), Err(refused(Why::UnreadableText)), "{text:?}");
        }
        for text in [
            "\u{202E}\u{5D0}\u{5D1}\u{202C} pay",
            "\u{202D}pay 12\u{202C}",
            "\u{202B}pay\u{202C}",
            "\u{202E}. - \u{202C}",
            "\u{202C}pay",
        ] {
            assert!(seen(text).is_ok(), "{text:?}");
        }
    }
}
