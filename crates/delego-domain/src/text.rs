//! Which characters show nothing, and which show as blank space (M7 T7.2's independent reviews;
//! moved here from `delego-protocol` in M8 T8.4, so the ledger refuses an entity's name that
//! hides text or reads as another with the same rules the shell's native confirmations and Core
//! use).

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
