//! A number as Excel keeps it, and what its format makes of it (ADR-037, 6). Delego reads the
//! value the file keeps and never the look of it. From the format it takes only what the value
//! cannot say itself: that it is a date or a time, that it is not shown at all, and the colour it
//! is shown in.
//!
//! What a format shows was asked of Excel 16 itself, format by format (`docs/sources.md`).

use delego_domain::text::is_blank;

/// A number format, or what a reading needs of one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    /// For numbers: at most three. None at all is Excel's general format.
    numbers: Vec<Section>,
    /// Whether words, and `TRUE` or `FALSE`, are shown as they are.
    hides_words: bool,
    colour_of_words: Option<u32>,
    /// It has a part for zeros, so a sheet that shows none shows these.
    has_own_zero: bool,
    /// It writes letters or digits of its own beside words, or in place of them.
    adds_to_words: bool,
}

/// One of the parts a format has between semicolons.
#[derive(Clone, Debug, Default, PartialEq)]
struct Section {
    condition: Option<Condition>,
    /// The smallest number something is seen of, whatever its sign. `None` where it writes no
    /// number at all, only what is its own.
    least: Option<f64>,
    /// It writes something of its own that is no blank.
    shows_signs: bool,
    shows_words: bool,
    /// It writes letters or digits of its own beside the value, or a sign that makes another
    /// number of it.
    adds: bool,
    clock: Option<Clock>,
    /// Its colour's number in the old table.
    colour: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Condition {
    less: bool,
    equal: bool,
    more: bool,
    than: f64,
}

impl Condition {
    fn holds(self, value: f64) -> bool {
        self.less && value < self.than
            || self.equal && value == self.than
            || self.more && value > self.than
    }
}

/// A format of dates and times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clock {
    /// A date, and the time of day when the format has one.
    Day {
        with_time: bool,
    },
    TimeOfDay,
    /// Hours, minutes or seconds that go on past a day.
    Elapsed,
}

impl Section {
    /// Whether a person sees this number, in whatever look. A zero is seen in a sign that stands
    /// for it, as an accountant's dash.
    fn shows(&self, number: f64) -> bool {
        self.clock.is_some()
            || self.least.is_some_and(|least| number.abs() >= least)
            || number == 0.0 && self.shows_signs
    }

    fn may_hide(&self) -> bool {
        self.clock.is_none() && self.least != Some(0.0)
    }
}

impl Shape {
    /// The formats a file only names by number. The numbers mean the same in every language but
    /// for how a date is written.
    pub fn by_number(number: u32) -> Shape {
        let clock = match number {
            14..=17 | 27..=31 | 36 | 50..=58 => Clock::Day { with_time: false },
            22 => Clock::Day { with_time: true },
            18..=21 | 32..=35 | 45 | 47 => Clock::TimeOfDay,
            46 => Clock::Elapsed,
            _ => {
                return Shape {
                    // An accountant's, with a dash for a zero.
                    has_own_zero: matches!(number, 41..=44),
                    ..Shape::default()
                };
            }
        };
        Shape {
            numbers: vec![Section {
                clock: Some(clock),
                ..Section::default()
            }],
            ..Shape::default()
        }
    }

    pub fn by_code(code: &str) -> Shape {
        let mut numbers = sections(code);
        let hides_words = numbers.get(3).is_some_and(|words| !words.shows_words);
        let is_last = numbers.len() == 4;
        let of_words = numbers.last().filter(|last| is_last || last.shows_words);
        let colour_of_words = of_words.and_then(|words| words.colour);
        let adds_to_words = of_words.is_some_and(|words| words.adds);
        numbers.truncate(3);
        Shape {
            hides_words,
            colour_of_words,
            adds_to_words,
            has_own_zero: numbers.len() == 3,
            numbers,
        }
    }

    /// Whether there is anything it does not show.
    pub fn may_hide(&self) -> bool {
        self.hides_words || self.numbers.iter().any(Section::may_hide)
    }

    pub fn has_own_zero(&self) -> bool {
        self.has_own_zero
    }

    /// The colours it gives, by their numbers in the old table.
    pub fn colours(&self) -> impl Iterator<Item = u32> {
        let of_numbers = self.numbers.iter().filter_map(|part| part.colour);
        of_numbers.chain(self.colour_of_words)
    }

    pub fn colour_of(&self, number: f64) -> Option<u32> {
        self.section(number)?.colour
    }

    pub fn colour_of_words(&self) -> Option<u32> {
        self.colour_of_words
    }

    pub fn may_add_words(&self) -> bool {
        self.adds_to_words || self.numbers.iter().any(|part| part.adds)
    }

    /// Whether it writes something of its own beside words, or beside this number.
    pub fn adds_words(&self, number: Option<f64>) -> bool {
        match number {
            Some(number) => self.section(number).is_some_and(|part| part.adds),
            None => self.adds_to_words,
        }
    }

    pub fn hides_words(&self) -> bool {
        self.hides_words
    }

    /// Whether nothing is shown of a number, or something else in its place.
    pub fn hides(&self, number: f64) -> bool {
        self.section(number).is_some_and(|part| !part.shows(number))
    }

    /// The number as it is read, or `None` when its format does not show it.
    pub fn number(&self, value: f64, from_1904: bool) -> Option<String> {
        let Some(section) = self.section(value) else {
            return Some(plain(value));
        };
        if !section.shows(value) {
            return None;
        }
        let at = section
            .clock
            .and_then(|clock| date_or_time(value, clock, from_1904));
        Some(at.unwrap_or_else(|| plain(value)))
    }

    /// The part of the format Excel uses for a value. Without conditions of its own the first is
    /// for numbers above 0, the second for those below and the last for the rest.
    fn section(&self, value: f64) -> Option<&Section> {
        let last = self.numbers.len().checked_sub(1)?;
        let holds = |at: usize, section: &Section| match (section.condition, at, last) {
            (Some(condition), _, _) => condition.holds(value),
            (None, 0, 1) => value >= 0.0,
            (None, 0, 2) => value > 0.0,
            (None, 1, 2) => value < 0.0,
            _ => true,
        };
        let mut before_last = self.numbers[..last].iter().enumerate();
        before_last
            .find(|(at, section)| holds(*at, section))
            .map(|(_, section)| section)
            .or(self.numbers.last())
    }
}

// ------------------------------------------------------------------------- a format's code

/// The signs that a person takes for no more than a gap where they stand between digits, as in a
/// telephone number.
const PARTS_DIGITS: [char; 10] = ['-', '−', '–', '—', '(', ')', '+', '\'', '’', '‘'];

/// Those that make a part of 1 of the digits after them.
const LOOKS_LIKE_A_POINT: [char; 20] = [
    '.', ',', '‚', '·', '˙', ':', '٫', '،', '/', '\u{2024}', '\u{2027}', '\u{2219}', '\u{22C5}',
    '\u{2022}', '\u{3002}', '\u{FE50}', '\u{FE52}', '\u{FF0C}', '\u{FF0E}', '\u{FF1A}',
];

/// What a section's code holds, letter by letter.
#[derive(Default)]
struct Letters {
    section: Section,
    /// It has places for digits, and one of them is never empty.
    digits: bool,
    always: bool,
    /// The digits after a point, and what makes the number shown smaller or larger: a comma after
    /// the last digit, by a thousand, and a `%`, by a hundred.
    is_after_the_point: bool,
    decimals: i32,
    commas: i32,
    thousands: i32,
    hundreds: i32,
    /// A sign that makes another number of the one it stands by; one that does when digits come
    /// after it; and a minus, or a parenthesis, before the digits, and one after the last of them
    /// so far.
    turns: bool,
    points: bool,
    before: bool,
    after: bool,
    day: bool,
    month_or_minute: usize,
    time: bool,
    elapsed: bool,
    year_or_exponent: bool,
}

impl Letters {
    /// The part of the format these are. Before a number below 0 a minus is its own.
    fn finish(self, is_below_zero: bool) -> Section {
        let with_time = self.time || self.elapsed;
        let day = self.day
            || self.year_or_exponent && !self.digits
            || self.month_or_minute > 0 && (!with_time || self.month_or_minute > 2);
        let clock = match (self.elapsed, day, self.time) {
            (true, false, _) => Some(Clock::Elapsed),
            (_, true, _) => Some(Clock::Day { with_time }),
            (_, false, true) => Some(Clock::TimeOfDay),
            _ => None,
        };
        let least = match self.always {
            true => 0.0,
            // Half of the last place that is written.
            false => {
                let places = (self.thousands + self.commas) * 3 - self.hundreds * 2 - self.decimals;
                0.5 * 10f64.powi(places)
            }
        };
        let is_below_zero = match self.section.condition {
            Some(only) => only.less && only.than <= 0.0,
            None => is_below_zero,
        };
        let turns = self.turns || (self.before || self.after) && !is_below_zero;
        Section {
            least: self.digits.then_some(least),
            adds: self.section.adds || turns && self.digits && clock.is_none(),
            clock,
            ..self.section
        }
    }

    fn literal(&mut self, text: &str) {
        self.section.shows_signs |= !text.trim().is_empty();
        self.section.adds |= text.chars().any(char::is_alphanumeric);
        for sign in text.chars() {
            match sign {
                '%' | '‰' | '<' | '>' | '≤' | '≥' | '≠' | '~' | '≈' | '±' | '×' | '^' =>
                {
                    self.turns = true;
                }
                '-' | '−' | '–' | '—' | '(' if self.digits => self.after = true,
                '-' | '−' | '–' | '—' | '(' => self.before = true,
                _ => {}
            }
            self.points |= match self.digits {
                true => !is_blank(sign) && !PARTS_DIGITS.contains(&sign),
                false => LOOKS_LIKE_A_POINT.contains(&sign),
            };
        }
    }

    fn digit(&mut self, digit: char) {
        self.digits = true;
        self.always |= digit == '0';
        // A minus or a parenthesis between digits only parts them. Another sign there may be taken
        // for a point: Excel writes 250000 with `0"."00` as `2500.00`.
        self.turns |= self.points;
        (self.after, self.commas) = (false, 0);
        self.decimals += i32::from(self.is_after_the_point);
    }

    /// Excel's general format, which shows a number as it is.
    fn general(&mut self) {
        self.digit('0');
        self.section.shows_words = true;
    }

    /// What stands between brackets: hours that go on past a day, a condition, a currency's sign
    /// or a colour.
    fn bracket(&mut self, inside: &str) {
        let same = |letter: char| {
            !inside.is_empty() && inside.chars().all(|c| c.eq_ignore_ascii_case(&letter))
        };
        if same('h') || same('m') || same('s') {
            self.elapsed = true;
        } else if inside.starts_with(['<', '>', '=']) {
            self.section.condition = condition(inside);
        } else if let Some(sign) = inside.strip_prefix('$') {
            self.literal(sign.split('-').next().unwrap_or_default());
        } else if let Some(colour) = colour(inside) {
            self.section.colour = Some(colour);
        }
    }

    fn letter(&mut self, letter: char) {
        match letter.to_ascii_lowercase() {
            digit @ ('0' | '#' | '?') => self.digit(digit),
            '@' => self.general(),
            ',' => self.commas += 1,
            '%' => {
                self.hundreds += 1;
                self.section.shows_signs = true;
            }
            // A fraction, which is written whatever it is.
            '/' => self.always |= self.digits,
            '.' => {
                self.thousands += std::mem::take(&mut self.commas);
                self.is_after_the_point = true;
                self.section.shows_signs = true;
            }
            'd' | 'y' => self.day = true,
            'e' | 'g' | 'b' => self.year_or_exponent = true,
            'm' => self.month_or_minute += 1,
            'h' | 's' => self.time = true,
            _ => self.literal(letter.encode_utf8(&mut [0; 4])),
        }
    }
}

fn sections(code: &str) -> Vec<Section> {
    let mut sections = Vec::new();
    let mut letters = Letters::default();
    let mut rest = code;
    while let Some(letter) = rest.chars().next() {
        let after = &rest[letter.len_utf8()..];
        rest = match letter {
            ';' => {
                let is_below_zero = sections.len() == 1;
                sections.push(std::mem::take(&mut letters).finish(is_below_zero));
                after
            }
            '"' => {
                let (quoted, after) = after.split_once('"').unwrap_or((after, ""));
                letters.literal(quoted);
                after
            }
            '[' => {
                let (inside, after) = after.split_once(']').unwrap_or((after, ""));
                letters.bracket(inside);
                after
            }
            // The letter after it is shown, repeated, or only as wide as a blank.
            '\\' | '!' | '*' | '_' => {
                let next = after.chars().next().map_or(0, char::len_utf8);
                if letter != '_' {
                    letters.literal(&after[..next]);
                }
                &after[next..]
            }
            _ => {
                if let Some(after) = without(rest, "general") {
                    letters.general();
                    after
                } else if let Some(after) = without(rest, "am/pm").or(without(rest, "a/p")) {
                    letters.time = true;
                    after
                } else {
                    letters.letter(letter);
                    after
                }
            }
        };
    }
    let is_below_zero = sections.len() == 1;
    sections.push(letters.finish(is_below_zero));
    sections
}

/// The text after a word it begins with, in capital or small letters.
fn without<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(word.len())?;
    start.eq_ignore_ascii_case(word).then_some(rest)
}

/// A colour's number in the old table: one of eight by its name, or one of 56 as `Color12`.
fn colour(name: &str) -> Option<u32> {
    const NAMES: [&str; 8] = [
        "black", "white", "red", "green", "blue", "yellow", "magenta", "cyan",
    ];
    let name = name.to_ascii_lowercase();
    let number = match name.strip_prefix("color") {
        Some(number) => number.trim().parse().ok()?,
        None => 1 + u32::try_from(NAMES.iter().position(|own| *own == name)?).ok()?,
    };
    // The table begins with the eight that have names, twice.
    (1..=56).contains(&number).then_some(number + 7)
}

fn condition(inside: &str) -> Option<Condition> {
    let number = inside.trim_start_matches(['<', '>', '=']);
    let sign = &inside[..inside.len() - number.len()];
    let not_equal = sign == "<>";
    Some(Condition {
        less: sign.contains('<') || not_equal,
        equal: sign.contains('=') && !not_equal,
        more: sign.contains('>') || not_equal,
        than: number.trim().parse().ok()?,
    })
}

// ------------------------------------------------------------------------- the value

/// A number in its shortest exact form with a point (ADR-037, 6). Only one that would need a row
/// of zeros is written with an exponent.
fn plain(value: f64) -> String {
    let size = value.abs();
    if value == 0.0 {
        "0".to_string()
    } else if (1e-7..1e21).contains(&size) {
        value.to_string()
    } else {
        format!("{value:e}")
    }
}

/// A date is kept as days since 1900, or 1904, and a time as a part of a day. `None` for a value
/// that is no date: Excel shows none for it either.
fn date_or_time(value: f64, clock: Clock, from_1904: bool) -> Option<String> {
    const SECONDS: i64 = 86_400;
    /// The last day Excel knows, 9999-12-31, in the days since 1900.
    const LAST: f64 = 2_958_466.0;
    if !(0.0..LAST).contains(&value) {
        return None;
    }
    // Below 2^53, so nothing is lost. A time is kept to the second: what is left is the error of
    // a part of a day written in twos.
    let seconds = (value * SECONDS as f64).round() as i64;
    let (day, of_the_day) = if value < 1.0 {
        (0, seconds)
    } else {
        (seconds / SECONDS, seconds % SECONDS)
    };
    if clock == Clock::Elapsed {
        return Some(time(seconds));
    }
    let is_a_day = match clock {
        Clock::Day { .. } => day > 0 || from_1904,
        _ => day > 0,
    };
    match (is_a_day, clock) {
        (true, _) if of_the_day == 0 => date(day, from_1904),
        (true, _) => Some(format!("{} {}", date(day, from_1904)?, time(of_the_day))),
        (false, Clock::Day { with_time: false }) => None,
        // Excel shows it as the day 0 of January 1900, which is no day: an empty cell's value.
        (false, Clock::Day { with_time: true }) if of_the_day == 0 => None,
        (false, _) => Some(time(of_the_day)),
    }
}

fn time(seconds: i64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if seconds == 0 {
        format!("{hours:02}:{minutes:02}")
    } else {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    }
}

fn date(day: i64, from_1904: bool) -> Option<String> {
    // The days before 1970-01-01 at which each count begins. Excel counts a 29 February 1900 that
    // never was, so the days before it stand one further.
    let since_1970 = match (from_1904, day) {
        (true, _) => day - 24_107,
        (false, 60) => return Some("1900-02-29".to_string()),
        (false, ..60) => day - 25_568,
        (false, _) => day - 25_569,
    };
    let (year, month, day) = civil(since_1970);
    (year <= 9999).then(|| format!("{year:04}-{month:02}-{day:02}"))
}

/// The date so many days after 1970-01-01, in years that begin in March: the leap day is then the
/// last of its year.
fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let of_the_month = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    (year + era * 400 + next, month, of_the_month)
}

/// A number as the file writes it. Only the letters of a number: `inf` and `nan` are none.
pub fn number(text: &str) -> Option<f64> {
    let of_a_number = |c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E');
    text.chars()
        .all(of_a_number)
        .then(|| text.parse().ok())
        .flatten()
        .filter(|value: &f64| value.is_finite())
}

/// A date the file writes in words, as `2026-12-23T17:45:00Z`, in the form dates are read in.
pub fn written_date(text: &str) -> Option<String> {
    let text = text.strip_suffix('Z').unwrap_or(text);
    let (day, time) = match text.split_once('T') {
        Some((day, time)) => (Some(day), Some(time)),
        None if text.contains(':') => (None, Some(text)),
        None => (Some(text), None),
    };
    let day = day.filter(|day| !day.is_empty());
    if let Some(day) = day {
        let [year, month, date] = digits(day, '-', [4, 2, 2])?;
        let is_one = year > 0 && (1..=12).contains(&month) && (1..=31).contains(&date);
        is_one.then_some(())?;
    }
    let time = match time {
        None => None,
        Some(time) => {
            let time = time.split_once('.').map_or(time, |(whole, _)| whole);
            let [hours, minutes, seconds] = digits(time, ':', [2, 2, 2])?;
            (hours < 24 && minutes < 60 && seconds < 60).then_some(())?;
            Some(self::time(hours * 3600 + minutes * 60 + seconds))
        }
    };
    match (day, time) {
        (Some(day), Some(time)) if time != "00:00" => Some(format!("{day} {time}")),
        (Some(day), _) => Some(day.to_string()),
        (None, time) => time,
    }
}

/// Three numbers of exactly so many digits, with a sign between them.
fn digits(text: &str, sign: char, lengths: [usize; 3]) -> Option<[i64; 3]> {
    let mut parts = text.split(sign);
    let mut numbers = [0; 3];
    for (number, length) in numbers.iter_mut().zip(lengths) {
        let part = parts.next()?;
        let whole = part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit());
        *number = whole.then(|| part.parse().ok()).flatten()?;
    }
    parts.next().is_none().then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Excel 16 shows for 5, -5, 0 and a text, and whether that is anything.
    #[test]
    fn a_format_that_shows_nothing_hides_the_value() {
        for (code, five, minus_five, zero, words) in [
            (";;;", false, false, false, false),
            ("0;-0;;@", true, true, false, true),
            ("0;", true, false, true, true),
            ("0;;", true, false, false, true),
            (";", false, false, false, true),
            (";;", false, false, false, true),
            (r#""";"";"";"""#, false, false, false, false),
            (r#"" ";;;"#, false, false, false, false),
            (";;;@", false, false, false, true),
            ("0;-0;0;", true, true, true, false),
            ("@", true, true, true, true),
            ("[White]0", true, true, true, true),
            ("[>100]0;;", false, false, false, true),
            ("[>1]0;;", true, false, false, true),
            (r#"[=1]"yes";[=0]"no";"#, false, false, true, true),
            ("_-", false, false, false, true),
            ("* ", false, false, false, true),
            ("0;-0", true, true, true, true),
            // A person sees this, and no number.
            (r#""x";;"#, false, false, false, true),
            (r#""-""#, false, false, true, true),
            ("•", false, false, true, true),
            ("0;-0;•", true, true, true, true),
            (r#"0;"-""#, true, false, true, true),
            ("*-", false, false, true, true),
            ("#", true, true, false, true),
            ("#,###", true, true, false, true),
            ("?", true, true, false, true),
            ("#%", true, true, true, true),
            // In thousands, 5 is nothing.
            ("#,", false, false, false, true),
            ("#,.", false, false, true, true),
            ("0,", true, true, true, true),
            ("#,.###", true, true, true, true),
            ("# ?/?", true, true, true, true),
            // An accountant's format shows a zero as a dash.
            (
                r#"_-* #,##0.00_-;-* #,##0.00_-;_-* "-"??_-;_-@_-"#,
                true,
                true,
                true,
                true,
            ),
            // Other words than the cell's own: those of the cell are not seen.
            (r#";;;"OK""#, false, false, false, false),
            ("General", true, true, true, true),
        ] {
            let shape = Shape::by_code(code);
            for (value, shown) in [(5.0, five), (-5.0, minus_five), (0.0, zero)] {
                let read = shape.number(value, false);
                assert_eq!(read.is_some(), shown, "{code} for {value}");
                assert!(read.is_none_or(|read| read == plain(value)), "{code}");
            }
            assert_eq!(!shape.hides_words(), words, "{code} for words");
        }
    }

    /// By how little a number is too small for its format to show, as Excel rounds it.
    #[test]
    fn a_number_too_small_for_its_format_is_not_shown() {
        for (code, seen, not) in [
            ("#", 0.5, 0.49),
            ("#.##", 0.005, 0.004_9),
            ("#%", 0.005, 0.004_9),
            ("#.#%", 0.000_5, 0.000_49),
            ("#,,", 500_000.0, 499_999.0),
            ("#,##", 0.5, 0.49),
            ("#,,.#", 50_000.0, 49_999.0),
        ] {
            let shape = Shape::by_code(code);
            assert!(shape.may_hide(), "{code}");
            assert!(!shape.hides(seen) && !shape.hides(-seen), "{code}");
            assert!(shape.hides(not) && shape.hides(-not), "{code}");
        }
        for code in ["0", "General", "0.00", "yyyy", "@", "#,##0;(#,##0)"] {
            assert!(!Shape::by_code(code).may_hide(), "{code}");
        }
    }

    #[test]
    fn a_number_is_read_in_its_shortest_exact_form() {
        for (file, read) in [
            ("1.1000000000000001", "1.1"),
            ("1250.5", "1250.5"),
            ("0.30000000000000004", "0.30000000000000004"),
            ("3000", "3000"),
            ("-0", "0"),
            ("1E+21", "1e21"),
            ("123456789012", "123456789012"),
            ("1.5E-9", "1.5e-9"),
            (".5", "0.5"),
        ] {
            let value = number(file).expect("a number");
            assert_eq!(plain(value), read);
            assert_eq!(number(read), Some(value), "exact");
        }
        for file in ["", "inf", "NaN", "1e999", "0x10", "1,5", " 1", "1_000"] {
            assert_eq!(number(file), None, "{file:?}");
        }
    }

    #[test]
    fn a_date_is_read_as_a_date_whatever_its_format_looks_like() {
        for (code, value, read) in [
            ("yyyy-mm-dd", 46_054.0, "2026-02-01"),
            (r#"d\ mmmm\ yyyy"#, 46_054.0, "2026-02-01"),
            ("[$-409]d-mmm;@", 46_054.0, "2026-02-01"),
            ("mm/yy", 46_054.0, "2026-02-01"),
            ("yyyy", 46_054.0, "2026-02-01"),
            ("d", 46_054.0, "2026-02-01"),
            ("m", 46_054.0, "2026-02-01"),
            ("mmm", 46_054.0, "2026-02-01"),
            ("d h:mm", 46_054.75, "2026-02-01 18:00"),
            ("e", 46_054.0, "2026-02-01"),
            (
                "yyyy-mm-dd hh:mm",
                46_053.739_583_333_336,
                "2026-01-31 17:45",
            ),
            // The day is there, though this format does not show it.
            ("h:mm", 46_054.75, "2026-02-01 18:00"),
            ("yyyy-mm-dd", 46_054.75, "2026-02-01 18:00"),
            ("h:mm", 0.739_583_333_333_333, "17:45"),
            ("h:mm:ss AM/PM", 0.5, "12:00"),
            ("mm:ss.0", 0.000_973, "00:01:24"),
            ("[h]:mm:ss", 1.5, "36:00"),
            ("[mm]:ss", 0.5, "12:00"),
            ("h:mm", 0.999_999_9, "24:00"),
            ("yyyy-mm-dd", 1.0, "1900-01-01"),
            ("yyyy-mm-dd", 59.0, "1900-02-28"),
            ("yyyy-mm-dd", 60.0, "1900-02-29"),
            ("yyyy-mm-dd", 61.0, "1900-03-01"),
            ("yyyy-mm-dd", 2_958_465.0, "9999-12-31"),
            // No dates, and Excel shows none: the value stays a number.
            ("yyyy-mm-dd", 2_958_466.0, "2958466"),
            ("yyyy-mm-dd", -1.0, "-1"),
            ("yyyy-mm-dd", 0.0, "0"),
            ("yyyy-mm-dd hh:mm:ss", 0.0, "0"),
            ("yyyy-mm-dd hh:mm:ss", 0.5, "12:00"),
            ("yyyy-mm-dd", 0.5, "0.5"),
            // Numbers, with letters that are no date's.
            ("0.00E+00", 1_250.5, "1250.5"),
            (r#"#,##0.00 "lei""#, 1_250.5, "1250.5"),
            (
                r#"[$€-407] #,##0.00;[Red]-[$€-407] #,##0.00"#,
                1_250.5,
                "1250.5",
            ),
            (r#"0.0\ \m"#, 1_250.5, "1250.5"),
            ("0%", 0.25, "0.25"),
            ("[<1]0.00;0", 0.25, "0.25"),
        ] {
            let shape = Shape::by_code(code);
            assert_eq!(shape.number(value, false).as_deref(), Some(read), "{code}");
        }
        let day = Shape::by_number(14);
        assert_eq!(day.number(44_592.0, true).as_deref(), Some("2026-02-01"));
        assert_eq!(day.number(0.0, true).as_deref(), Some("1904-01-01"));
        assert_eq!(Shape::by_number(0).number(5.0, false).as_deref(), Some("5"));
        assert_eq!(
            Shape::by_number(46).number(1.25, false).as_deref(),
            Some("30:00")
        );
    }

    #[test]
    fn a_date_written_in_words_is_read_in_the_same_form() {
        for (file, read) in [
            ("2026-12-23", "2026-12-23"),
            ("2026-12-23T00:00:00", "2026-12-23"),
            ("2026-12-23T17:45:00.000", "2026-12-23 17:45"),
            ("2026-12-23T17:45:09Z", "2026-12-23 17:45:09"),
            ("17:45:00", "17:45"),
        ] {
            assert_eq!(written_date(file).as_deref(), Some(read), "{file}");
        }
        for file in [
            "",
            "T",
            "2026-13-01",
            "26-12-23",
            "2026-12-23T25:00:00",
            "2026-12-23-01",
        ] {
            assert_eq!(written_date(file), None, "{file:?}");
        }
    }
}
