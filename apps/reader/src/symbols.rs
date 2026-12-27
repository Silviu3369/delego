//! The letters of the symbol fonts (M10 T10.6). Such a font draws other signs than the letters a
//! file has: in Symbol an `m` is a µ, so a dose of "5 mg" is one a person reads as "5 µg". A file
//! has these letters as themselves or, as Word writes most of them, 0xF000 higher, among the
//! letters Unicode keeps for private use.
//!
//! Symbol's table is the one its maker published (`docs/sources.md`). Those of Wingdings are the
//! nearest sign Unicode has for each picture of the font. A letter with no sign here is one the
//! file does not say, and the file is refused (ADR-037, 8).

/// The signs of the letters 0x21 to 0xFF. A place with no sign holds [`NONE`].
const SYMBOL: &str = "\
    !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠ\
    ΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλµνοπθρστυϖωξψζ{|}∼��\
    �������������������������������€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°\
    ±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊\
    ⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪�⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭�";
const WINGDINGS: &str = "\
    ✏✂✁👓🔔📖🕯☎✆✉�����📁📂📄📄��⌛⌨������✇✍✍✌👌👍👎☜☞☝☟✋☺😐☹💣☠⚐�\
    ✈☼💧❄✝✞✟✠✡☪☯ॐ☸♈♉♊♋♌♍♎♏♐♑♒♓&&●❍■□□❑❒⬧⧫◆❖⬥☒�⌘❀✿❝❞�⓪\
    ①②③④⑤⑥⑦⑧⑨⑩⓿❶❷❸❹❺❻❼❽❾❿❧❧❧❧❧❧❧❧·•▪○○◎◉◎❍▪☐�✦★✶✴✹✵�\
    ������🕐🕑🕒🕓🕔🕕🕖🕗🕘🕙🕚🕛������������������⌫⌦�➢���➲��←→\
    ↑↓↖↗↙↘⬅➔⬆⬇⬉⬈⬋⬊⇦⇨⇧⇩⇔⇳����▭▫✗✓☒☑�";
/// Of Wingdings 2 only what people use to tick a box, and the dots of lists.
const WINGDINGS_2: [(char, char); 19] = [
    ('\u{2A}', '☐'),
    ('\u{30}', '☐'),
    ('\u{4F}', '✗'),
    ('\u{50}', '✓'),
    ('\u{51}', '☒'),
    ('\u{52}', '☑'),
    ('\u{53}', '☒'),
    ('\u{54}', '☒'),
    ('\u{55}', '⊗'),
    ('\u{56}', '⊗'),
    ('\u{95}', '·'),
    ('\u{96}', '•'),
    ('\u{97}', '●'),
    ('\u{98}', '●'),
    ('\u{9F}', '▪'),
    ('\u{A0}', '▪'),
    ('\u{A1}', '▪'),
    ('\u{A2}', '■'),
    ('\u{A3}', '☐'),
];

const NONE: char = '\u{FFFD}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// One whose letters are the ones the file has.
    Plain,
    Symbol,
    Wingdings,
    Wingdings2,
    /// A symbol font whose signs Delego does not know.
    Unknown,
}

impl Font {
    pub fn named(name: &str) -> Font {
        // A PDF names a font without its blanks.
        match name.replace(' ', "").to_ascii_lowercase().as_str() {
            "symbol" | "symbolmt" => Font::Symbol,
            "wingdings" => Font::Wingdings,
            "wingdings2" => Font::Wingdings2,
            "wingdings3" | "webdings" | "marlett" | "zapfdingbats" | "itczapfdingbats"
            | "mtextra" | "monotypesorts" | "bookshelfsymbol7" => Font::Unknown,
            _ => Font::Plain,
        }
    }

    /// The letter a person sees where the file has `letter` in this font. `None` when nothing
    /// says which it is.
    pub fn shows(self, letter: char) -> Option<char> {
        let code = match u32::from(letter) {
            private @ 0xF020..=0xF0FF => private - 0xF000,
            other => other,
        };
        if self == Font::Plain || code > 0xFF {
            return (!is_private(letter)).then_some(letter);
        }
        if letter < ' ' {
            return Some(letter);
        }
        if letter == '\u{A0}' || code <= 0x20 {
            return Some(' ');
        }
        let place = (code as usize).checked_sub(0x21)?;
        let sign = match self {
            Font::Symbol => SYMBOL.chars().nth(place),
            Font::Wingdings => WINGDINGS.chars().nth(place),
            Font::Wingdings2 => WINGDINGS_2
                .iter()
                .find(|(own, _)| u32::from(*own) == code)
                .map(|(_, sign)| *sign),
            Font::Plain | Font::Unknown => None,
        };
        sign.filter(|sign| *sign != NONE)
    }
}

/// A letter Unicode gives no meaning: only the font it is drawn in knows its sign.
pub fn is_private(letter: char) -> bool {
    matches!(letter, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{10FFFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_font_shows_its_own_signs() {
        for table in [SYMBOL, WINGDINGS] {
            assert_eq!(table.chars().count(), 0xFF - 0x20, "a sign for each letter");
        }
        for (font, file, sign) in [
            (Font::Symbol, 'm', Some('µ')),
            (Font::Symbol, '\u{F06D}', Some('µ')),
            (Font::Symbol, '\u{F0A3}', Some('≤')),
            (Font::Symbol, '\u{B0}', Some('°')),
            (Font::Symbol, '\u{F0B7}', Some('•')),
            (Font::Symbol, '7', Some('7')),
            (Font::Symbol, '\u{F0F0}', None),
            (Font::Symbol, 'ț', Some('ț')),
            (Font::Wingdings, '\u{F0E0}', Some('→')),
            (Font::Wingdings, 'ü', Some('✓')),
            (Font::Wingdings, 'þ', Some('☑')),
            (Font::Wingdings, '\u{A8}', Some('☐')),
            (Font::Wingdings, 'J', Some('☺')),
            (Font::Wingdings, '\u{F020}', Some(' ')),
            (Font::Wingdings, '\u{FF}', None),
            (Font::Wingdings2, 'P', Some('✓')),
            (Font::Wingdings2, 'z', None),
            (Font::Unknown, 'a', None),
            (Font::Plain, 'm', Some('m')),
            (Font::Plain, '\u{F06D}', None),
            (Font::Plain, '\u{10FFFD}', None),
        ] {
            assert_eq!(font.shows(file), sign, "{font:?} {file:?}");
        }
        let ticks = "*0OPQRSTUV\u{95}\u{96}\u{97}\u{98}\u{9F}\u{A1}\u{A2}\u{A3}";
        let shown: String = ticks
            .chars()
            .map(|tick| Font::Wingdings2.shows(tick).expect("a sign"))
            .collect();
        assert_eq!(shown, "☐☐✗✓☒☑☒☒⊗⊗·•●●▪▪■☐");
        assert_eq!(Font::named(" WingDings "), Font::Wingdings);
        assert_eq!(Font::named("Calibri"), Font::Plain);
        for name in [
            "Wingdings 3",
            "Webdings",
            "Marlett",
            "Zapf Dingbats",
            "ZapfDingbats",
            "ITC Zapf Dingbats",
            "MT Extra",
            "Monotype Sorts",
            "Bookshelf Symbol 7",
        ] {
            assert_eq!(Font::named(name), Font::Unknown, "{name}");
        }
    }
}
