//! Numbers above and below their line. Ten to the sixth would be a hundred and six if nothing said
//! so: a raised or lowered number beside another one is written with the signs made for it.

use delego_domain::text::is_invisible;

/// Where a letter stands in its line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Height {
    #[default]
    Level,
    Raised,
    Lowered,
}

/// How far off its line a letter is raised that is as large as the others there, in its own size.
pub const LARGE_RAISED: f64 = 0.25;

/// Writes the numbers of a text as they stand, letter by letter: those that stand off the line,
/// with nothing between them and a digit that does not. Letters nobody sees are passed over.
pub fn write_numbers(letters: &mut [(char, Height)]) {
    if letters.iter().all(|(_, height)| *height == Height::Level) {
        return;
    }
    let seen = letters.iter().enumerate();
    let seen = seen.filter(|(_, (letter, _))| !is_invisible(*letter));
    let seen: Vec<usize> = seen.map(|(at, _)| at).collect();
    // The digits as they were: one beside them may already be written anew.
    let is_level_digit = |letters: &[(char, Height)], nth: Option<usize>| {
        let beside = nth.and_then(|nth| seen.get(nth)).map(|at| letters[*at]);
        beside.is_some_and(|(letter, height)| letter.is_ascii_digit() && height == Height::Level)
    };
    let mut from = 0;
    while from < seen.len() {
        let (first, height) = letters[seen[from]];
        let goes_on = |at: &&usize| {
            let (letter, own) = letters[**at];
            own == height && !letter.is_whitespace()
        };
        let many = match first.is_whitespace() {
            true => 1,
            false => seen[from..].iter().take_while(goes_on).count(),
        };
        let to = from + many;
        if height != Height::Level
            && (is_level_digit(letters, from.checked_sub(1)) || is_level_digit(letters, Some(to)))
        {
            for at in &seen[from..to] {
                letters[*at].0 = moved(letters[*at].0, height);
            }
        }
        from = to;
    }
}

/// A sign as it is written above or below the line, for those that have one.
fn moved(letter: char, height: Height) -> char {
    const LEVEL: &str = "0123456789+-\u{2212}=()";
    let moved = match height {
        Height::Level => return letter,
        Height::Raised => "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾",
        Height::Lowered => "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎",
    };
    let at = LEVEL.chars().position(|level| level == letter);
    at.and_then(|at| moved.chars().nth(at)).unwrap_or(letter)
}
