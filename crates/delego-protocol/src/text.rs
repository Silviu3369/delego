//! The text messages carry, as a person reads it: which characters show nothing, and which show
//! as blank space (M7 T7.2's independent reviews). The shell's native confirmations clean
//! untrusted values with them, and Core compares a plan's words with them (the `name_by`,
//! `goal_by` and `items_by` of its views), so that two texts that read the same are the same
//! words. Here, in the protocol, as both Core and the shell use it (`architecture.md` §6).

/// A character that shows nothing: Unicode's format characters (general category Cf) and its
/// default-ignorable code points (Unicode 16.0), except the prepended concatenation marks
/// (U+0600-0605, U+06DD, U+070F, U+0890-0891, U+08E2, U+110BD, U+110CD), which show as a sign
/// over the digits after them (T7.2's third independent review, finding 4). Some reorder the text
/// around them (bidirectional controls); others hide where a value ends (zero-width spaces,
/// joiners, variation selectors, tag characters, Hangul fillers). None carries a meaning a
/// confirmation or a comparison of words needs.
pub fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFFB}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// A character that shows as blank space: Unicode's white space (line breaks and tabs too), and
/// the blank Braille pattern, which is a letter to Unicode but shows nothing.
pub fn is_blank(c: char) -> bool {
    c.is_whitespace() || c == '\u{2800}'
}

/// A text's words as a person reads them: invisible characters left out, and blank space of
/// any kind and length, at either end or between words, as one space or none. Two texts with the
/// same words read the same, whatever a form's trimming, a text box's line breaks or a hidden
/// character changed.
pub fn words(text: &str) -> String {
    let visible: String = text.chars().filter(|c| !is_invisible(*c)).collect();
    visible
        .split(is_blank)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A text as a form may give it back: its blank space as one space, none at either end, and
/// U+FEFF counted as blank space (JavaScript's `trim` drops it at the ends); every other
/// character kept, the invisible ones too, where they are. Two texts that are the same after a
/// form's trimming or a text box's line breaks are the same here, but not if one has an
/// invisible character the other does not (T7.2's third independent review, finding 1).
pub fn spaced(text: &str) -> String {
    text.split(|c: char| is_blank(c) || c == '\u{FEFF}')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_that_read_the_same_have_the_same_words() {
        assert_eq!(words("Read the Q3 report."), "Read the Q3 report.");
        assert_eq!(
            words("  Read the\u{FEFF} Q3\r\n report.\u{200B}\n"),
            "Read the Q3 report."
        );
        assert_eq!(words("Q3 revenue "), words("Q3 revenue"));
        assert_eq!(words("a\u{2800}\u{3164}b"), "a b");
        assert_eq!(words("\u{E0041}\u{FE0F}"), "");
        // Different words stay different.
        assert_ne!(words("Read it."), words("Read it!"));
        assert_ne!(words("ab"), words("a b"));
    }

    #[test]
    fn a_text_spaced_as_a_form_gives_it_back_keeps_its_invisible_characters() {
        let hidden = "Summarise the notes.\u{E0041}\u{E0042}";
        assert_eq!(spaced(&format!("  {hidden}\u{FEFF}\r\n")), hidden);
        assert_eq!(spaced("a\u{FEFF}b\u{3000} c"), "a b c");
        assert_ne!(spaced("a\u{200B}b"), spaced("a\u{202E}b"));
        assert_ne!(spaced("ab"), spaced("a\u{200B}b"));
        assert_eq!(spaced(" \u{FEFF} "), "");
    }

    #[test]
    fn invisible_characters_are_the_format_and_default_ignorable_ones() {
        for c in [
            '\u{00AD}',
            '\u{034F}',
            '\u{061C}',
            '\u{115F}',
            '\u{180E}',
            '\u{200B}',
            '\u{200D}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{3164}',
            '\u{FE0F}',
            '\u{FEFF}',
            '\u{FFA0}',
            '\u{FFF9}',
            '\u{1D173}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{E0100}',
        ] {
            assert!(is_invisible(c), "{c:?}");
        }
        // The prepended concatenation marks show as a sign (third review, finding 4).
        for c in [
            'a',
            ' ',
            '\n',
            '\u{2800}',
            '\u{FF1A}',
            '…',
            'é',
            '\u{0300}',
            '\u{0600}',
            '\u{06DD}',
            '\u{110BD}',
        ] {
            assert!(!is_invisible(c), "{c:?}");
        }
        for c in [
            ' ', '\t', '\n', '\r', '\u{0085}', '\u{00A0}', '\u{2003}', '\u{3000}', '\u{2800}',
        ] {
            assert!(is_blank(c), "{c:?}");
        }
        assert!(!is_blank('a'));
    }
}
