//! What the rules of this module let through, beside Unicode's own rules for the order of a line
//! (UAX #9, without brackets and U+202B), in lines made at random of a few parts. Word and Excel
//! follow those rules but for a few cases, which are asked of them (`docs/sources.md`).

use super::*;

/// The parts a line is made of. No bracket is among them: UAX #9 gives them rules of their own.
const PARTS: [&str; 36] = [
    "Aa",
    "Bb",
    "Cc",
    "Dd",
    "Aa",
    "Bb",
    "Cc",
    "Dd",
    "ⓐⓑ",
    "⒜",
    "Cafe\u{301}",
    "22",
    "33",
    "5",
    "-€22",
    "22%-",
    "½",
    "①",
    "⒈",
    "٣",
    "٥",
    "-",
    "+",
    "*",
    "°",
    ".",
    ",",
    "%",
    "ʹ",
    "ˆ",
    "א",
    "ש",
    "س",
    "\u{200F}",
    "\u{61C}",
    "\u{200E}",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Rightward,
    Leftward,
    ArabicLetter,
    Digit,
    ArabicDigit,
    /// `-` and `+`, which go with the digits on both sides of them.
    Between,
    /// `%`, `€` and `°`, which go with digits beside them.
    Beside,
    Point,
    Neutral,
}

fn way(letter: char) -> Way {
    match letter {
        'א' | 'ש' | '\u{200F}' => Way::Leftward,
        'س' | '\u{61C}' => Way::ArabicLetter,
        '0'..='9' | '⒈' => Way::Digit,
        '٣' | '٥' => Way::ArabicDigit,
        '-' | '+' => Way::Between,
        '%' | '€' | '°' => Way::Beside,
        '.' | ',' => Way::Point,
        ' ' | '*' | '½' | '①' | 'ʹ' | 'ˆ' => Way::Neutral,
        _ => Way::Rightward,
    }
}

/// How deep each letter stands: an odd depth goes from right to left.
fn depths(line: &[char], is_from_right: bool) -> Vec<u8> {
    let own = if is_from_right {
        Way::Leftward
    } else {
        Way::Rightward
    };
    let mut ways: Vec<Way> = line.iter().map(|letter| way(*letter)).collect();
    // W2 and W3.
    let mut strong = own;
    for way in &mut ways {
        match way {
            Way::Rightward | Way::Leftward | Way::ArabicLetter => strong = *way,
            Way::Digit if strong == Way::ArabicLetter => *way = Way::ArabicDigit,
            _ => {}
        }
    }
    // W4.
    for at in 1..ways.len().saturating_sub(1) {
        let (before, after) = (ways[at - 1], ways[at + 1]);
        let is_inside = match ways[at] {
            Way::Between => before == Way::Digit,
            Way::Point => before == Way::Digit || before == Way::ArabicDigit,
            _ => false,
        };
        if is_inside && before == after {
            ways[at] = before;
        }
    }
    // W5.
    for run in runs(&ways, |way| way == Way::Beside) {
        let is_beside = |at: Option<usize>| at.is_some_and(|at| ways.get(at) == Some(&Way::Digit));
        if is_beside(run.start.checked_sub(1)) || is_beside(Some(run.end)) {
            ways[run].fill(Way::Digit);
        }
    }
    // W7.
    let mut strong = own;
    for way in &mut ways {
        match way {
            Way::Rightward => strong = Way::Rightward,
            Way::Leftward | Way::ArabicLetter => strong = Way::Leftward,
            Way::Digit if strong == Way::Rightward => *way = Way::Rightward,
            _ => {}
        }
    }
    // W6, N1 and N2.
    let is_neutral = |way| matches!(way, Way::Between | Way::Beside | Way::Point | Way::Neutral);
    for run in runs(&ways, is_neutral) {
        let side = |at: Option<usize>| match at.and_then(|at| ways.get(at)) {
            None => own,
            Some(Way::Rightward) => Way::Rightward,
            Some(_) => Way::Leftward,
        };
        let before = side(run.start.checked_sub(1));
        let is_same = before == side(Some(run.end));
        ways[run].fill(if is_same { before } else { own });
    }
    let depth = |way: Way| match way {
        Way::Rightward if !is_from_right => 0,
        Way::Leftward | Way::ArabicLetter => 1,
        _ => 2,
    };
    ways.into_iter().map(depth).collect()
}

/// Where letters that stand together are of the kind asked for.
fn runs(ways: &[Way], is_one: impl Fn(Way) -> bool) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (at, way) in ways.iter().enumerate() {
        match runs.last_mut() {
            Some(run) if is_one(*way) && run.end == at => run.end += 1,
            _ if is_one(*way) => runs.push(at..at + 1),
            _ => {}
        }
    }
    runs
}

/// A line from the left of the page to its right (L2).
fn seen(line: &str, is_from_right: bool) -> String {
    let line: Vec<char> = line.chars().collect();
    let depths = depths(&line, is_from_right);
    let mut order: Vec<usize> = (0..line.len()).collect();
    for depth in [2, 1] {
        let deep: Vec<Way> = order
            .iter()
            .map(|at| {
                if depths[*at] >= depth {
                    Way::Leftward
                } else {
                    Way::Rightward
                }
            })
            .collect();
        for run in runs(&deep, |way| way == Way::Leftward) {
            order[run].reverse();
        }
    }
    order.into_iter().map(|at| line[at]).collect()
}

/// The words and the numbers of a line, each number with the signs that touch it but for points, `%`
/// and `€`, which mean the same on its other side.
fn words(line: &str) -> Vec<String> {
    let is_a_mark = |letter: &char| matches!(letter, '\u{200E}' | '\u{200F}' | '\u{61C}');
    let line: String = line.chars().filter(|letter| !is_a_mark(letter)).collect();
    let parts = line.split([' ', '.', ',', 'א', 'ש', 'س']);
    let said = parts.map(|part| {
        let has_a_number = part.chars().any(char::is_numeric);
        let counts =
            |letter: &char| goes_right(*letter) || has_a_number && !matches!(letter, '%' | '€');
        part.chars().filter(counts).collect::<String>()
    });
    said.filter(|word| !word.is_empty()).collect()
}

/// Whether each number has a point right before it: `.5` is another number than `5.`.
fn points(line: &str) -> Vec<bool> {
    let is_a_mark = |letter: &char| matches!(letter, '\u{200E}' | '\u{200F}' | '\u{61C}');
    let mut before = [' '; 2];
    let mut points = Vec::new();
    for letter in line.chars().filter(|letter| !is_a_mark(letter)) {
        let has_a_point = is_a_point(before[1]);
        let goes_on = before[1].is_numeric() || has_a_point && before[0].is_numeric();
        if letter.is_numeric() && !goes_on {
            points.push(has_a_point);
        }
        before = [before[1], letter];
    }
    points
}

/// Numbers that are the same at each run.
struct Dice(u64);

impl Dice {
    fn up_to(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % count as u64).unwrap()
    }
}

#[test]
fn what_is_read_stands_as_unicode_lays_it_out() {
    let mut dice = Dice(0x2545_F491_4F6C_DD1D);
    let mut read = [0; 2];
    for _ in 0..60_000 {
        let mut line = String::new();
        for _ in 0..2 + dice.up_to(6) {
            line += PARTS[dice.up_to(PARTS.len())];
            line += ["", " ", " "][dice.up_to(3)];
        }
        // An accent goes with its letter.
        let line = line.trim().replace('\u{301}', "");
        let order = Order::of(&line);
        // Where a line has no letter of ours a person reads its numbers from the right.
        if !order.is_from_left() || order.letters[0] == 0 {
            continue;
        }
        for is_from_right in [false, true] {
            let is_refused = order.is_turned()
                || order.takes_along
                || is_from_right && order.is_turned_from_right();
            if !is_refused {
                read[usize::from(is_from_right)] += 1;
                let seen = seen(&line, is_from_right);
                assert_eq!(
                    words(&line),
                    words(&seen),
                    "{line:?} {seen:?} {is_from_right}"
                );
                // In one from the right a stop at the end is seen at the other one, as a person who
                // reads from the right expects it.
                assert!(
                    is_from_right || points(&line) == points(&seen),
                    "{line:?} {seen:?}"
                );
            }
        }
    }
    // Enough of them are read for this to say something.
    assert!(read[0] > 20_000 && read[1] > 5_000, "{read:?}");
}
