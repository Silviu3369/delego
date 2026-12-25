//! How high and how long things are that a person sees and Delego does not read: equations, and
//! what fields draw. They push down what stands below them, which a row or a box may then cut off
//! (ADR-037, 7).
//!
//! These are estimates, near what Word gave for each of these kinds (`docs/sources.md`). They are
//! said as letters of so many points are high, so that a paragraph's lines treat them as such.

use super::styles::{Kind, Styles, half_points};
use crate::Read;
use crate::office::xml::{Space, Xml};

/// An equation as it is read.
#[derive(Clone, Copy)]
pub struct Equation<'s> {
    /// The size of its letters where it does not say another.
    pub points: f64,
    /// It stands among the letters of a line, where its parts are smaller than in a line of its
    /// own.
    pub is_in_a_line: bool,
    /// Those of the file, which its letters may name.
    pub styles: &'s Styles,
}

/// How large an equation is, or a piece of one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Size {
    /// As high as letters of so many points.
    pub high: f64,
    /// How long it is in one line, in twips.
    pub long: f64,
    /// It goes on in the next line where one ends: Word breaks it only at its signs.
    pub has_signs: bool,
}

/// How many letters a sign is as long as, with what Word leaves empty around it and in a line that
/// an equation goes on in.
const SIGN: f64 = 3.0;

impl Size {
    /// That of letters of this size, on as many lines more as they have breaks.
    fn of_letters(text: &str, points: f64, breaks: f64) -> Size {
        let count = |is_one: fn(char) -> bool| text.chars().filter(|c| is_one(*c)).count() as f64;
        let signs = count(|c| !c.is_alphanumeric() && !c.is_whitespace());
        Size {
            high: points * (1.0 + breaks),
            long: (count(|_| true) + signs * (SIGN - 1.0)) * points * 10.0,
            has_signs: signs > 0.0,
        }
    }
}

/// How high the parts of a piece of an equation are.
#[derive(Debug, Default)]
struct Parts {
    highest: f64,
    /// All of them together, and how many they are.
    all: f64,
    count: usize,
    over: f64,
    under: f64,
    /// The longest of them, and how long they are together.
    longest: f64,
    long: f64,
    has_signs: bool,
    says: Says,
}

/// What a piece of an equation says of itself.
#[derive(Debug, Default)]
struct Says {
    /// The two parts of a fraction stand beside each other.
    is_flat: bool,
    /// The limits stand above and below the sign, and not beside it.
    has_limits_around: bool,
    /// It takes no more room than a letter, whatever is in it.
    is_empty: bool,
    /// By which rule its rows stand apart, and how far.
    rule: Option<f64>,
    apart: Option<f64>,
}

impl Equation<'_> {
    /// Reads the element the reader stands in, and gives how large it is.
    pub fn read(self, xml: &mut Xml, piece: &str) -> Read<Size> {
        let mut parts = Parts::default();
        let (mut points, mut letters) = (self.points, String::new());
        let (mut breaks, mut is_hidden) = (0.0, false);
        while let Some(part) = xml.child()? {
            match part.named() {
                (Space::Word, "rPr") => {
                    self.read_letters(xml, &mut points, &mut is_hidden)?;
                }
                (Space::Word, "br") => {
                    breaks += 1.0;
                    xml.skip()?;
                }
                (Space::Equation | Space::Word, "t") => letters.push_str(&xml.words()?),
                (Space::Equation, name) if name.ends_with("Pr") => parts.says.read(xml)?,
                (_, name) => {
                    let size = self.read(xml, name)?;
                    parts.add(name, size);
                }
            }
        }
        Ok(match piece {
            "r" if is_hidden => Size::default(),
            "r" => Size::of_letters(&letters, points, breaks),
            _ => Size {
                high: self.together(piece, &parts),
                long: match piece {
                    // Their parts stand above one another.
                    "f" if !parts.says.is_flat => parts.longest,
                    "m" | "eqArr" | "limLow" | "limUpp" | "groupChr" => parts.longest,
                    _ => parts.long,
                },
                has_signs: parts.has_signs,
            },
        })
    }

    fn read_letters(self, xml: &mut Xml, points: &mut f64, is_hidden: &mut bool) -> Read<()> {
        let mut says_size = false;
        while let Some(look) = xml.child()? {
            match look.named() {
                (Space::Word, "sz") => (*points, says_size) = (half_points(xml, &look)?, true),
                (Space::Word, "rStyle") if !says_size => {
                    let name = xml.own(&look, "val")?;
                    let style = self.styles.of(Kind::Letters, name.as_deref());
                    let own = style.and_then(|style| style.letters.sizes()[0]);
                    *points = own.unwrap_or(*points);
                }
                (Space::Word, "vanish") => *is_hidden = xml.is_on(&look)?,
                _ => {}
            }
            xml.skip()?;
        }
        Ok(())
    }

    fn together(self, piece: &str, parts: &Parts) -> f64 {
        let (one, highest) = (self.points, parts.highest);
        match piece {
            "f" if parts.says.is_flat => highest,
            "f" if self.is_in_a_line => parts.all * 0.75,
            "f" => parts.all * 0.9,
            "m" | "eqArr" => {
                let between = parts.count.saturating_sub(1) as f64;
                let row = parts.all / parts.count.max(1) as f64;
                parts.all + between * parts.says.apart(row)
            }
            "nary" if self.is_in_a_line => highest.max(one * 1.3),
            "nary" if parts.says.has_limits_around => {
                highest.max(one * 2.2 + (parts.over + parts.under) * 0.4)
            }
            "nary" => highest.max(one * 2.2),
            "limLow" | "limUpp" => highest + parts.over * 0.4,
            "sSup" | "sSub" => highest.max(one * 0.4 + parts.over.max(parts.under) * 0.7),
            "sSubSup" | "sPre" => highest.max((parts.over + parts.under) * 0.7 - one * 0.3),
            "bar" | "borderBox" | "groupChr" => highest + one * 0.2,
            "acc" | "rad" => highest + one * 0.1,
            "phant" if parts.says.is_empty => highest.min(one),
            _ => highest,
        }
    }
}

impl Parts {
    fn add(&mut self, name: &str, size: Size) {
        let high = size.high;
        self.long += size.long;
        self.longest = self.longest.max(size.long);
        self.has_signs |= size.has_signs;
        match name {
            "sup" | "lim" => self.over = self.over.max(high),
            "sub" => self.under = self.under.max(high),
            // The small number of a root stands in the room the root has.
            "deg" => {}
            _ => {
                self.highest = self.highest.max(high);
                self.all += high;
                self.count += 1;
            }
        }
    }
}

impl Says {
    fn read(&mut self, xml: &mut Xml) -> Read<()> {
        while let Some(look) = xml.child()? {
            let own = |xml: &Xml| -> Read<Option<f64>> { xml.own_number(&look, "val") };
            match look.named() {
                (Space::Equation, "type") => {
                    let kind = xml.own(&look, "val")?;
                    self.is_flat = matches!(kind.as_deref(), Some("lin" | "skw"));
                }
                (Space::Equation, "limLoc") => {
                    let place = xml.own(&look, "val")?;
                    self.has_limits_around = place.as_deref() == Some("undOvr");
                }
                (Space::Equation, "zeroAsc" | "zeroDesc") => {
                    self.is_empty |= xml.is_on(&look)?;
                }
                (Space::Equation, "rSpRule") => self.rule = own(xml)?,
                (Space::Equation, "rSp") => self.apart = own(xml)?,
                _ => {}
            }
            xml.skip()?;
        }
        Ok(())
    }

    /// What stands between two rows that are so high.
    fn apart(&self, row: f64) -> f64 {
        let apart = self.apart.unwrap_or(0.0);
        let more = match self.rule.map(|rule| rule as i64) {
            Some(1) => row * 0.5,
            Some(2) => row,
            // Twips, from one row to the next.
            Some(3) => apart / 23.0 - row,
            // Halves of a line.
            Some(4) => (apart / 2.0 - 1.0) * row,
            _ => 0.0,
        };
        more.max(0.0)
    }
}

/// What a field draws.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub reach: Reach,
    /// It is a line of letters of this size beside that.
    pub points: f64,
    /// How long it is, in twips.
    pub long: f64,
}

impl Drawn {
    /// The equation this code of an `EQ` field writes. About half of a code is letters.
    pub fn by_code(code: &str, points: f64) -> Drawn {
        Drawn {
            reach: Reach::of_code(code, points),
            points,
            long: code.len() as f64 / 2.0 * points * 10.0,
        }
    }

    /// The bars, or the square, of a code of bars.
    pub fn by_bars(code: &str, points: f64) -> Drawn {
        let reach = Reach::of_bars(code);
        Drawn {
            reach,
            points,
            long: reach.above * 20.0,
        }
    }
}

/// How far something drawn reaches above a line of letters and below it, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reach {
    pub above: f64,
    pub below: f64,
}

impl Reach {
    /// Both, one after the other in a line.
    fn beside(self, other: Reach) -> Reach {
        Reach {
            above: self.above.max(other.above),
            below: self.below.max(other.below),
        }
    }

    fn both(self) -> f64 {
        self.above + self.below
    }

    /// As far above as below.
    fn around(both: f64) -> Reach {
        Reach {
            above: both / 2.0,
            below: both / 2.0,
        }
    }

    /// How high the bars of a code are that a field draws: an inch, or as many twips as it says.
    fn of_bars(code: &str) -> Reach {
        let mut words = code.split_whitespace();
        let says = words.find(|word| word.eq_ignore_ascii_case("\\h"));
        let high = says.and_then(|_| words.next()?.trim_matches('"').parse::<f64>().ok());
        Reach {
            above: high.map_or(72.0, |twips| twips.abs() / 20.0),
            below: 0.0,
        }
    }

    /// How far an equation reaches that is written as the code of an `EQ` field, whose letters are
    /// this high.
    fn of_code(code: &str, points: f64) -> Reach {
        let mut code = Code {
            letters: code.chars().peekable(),
            line: points * 1.15,
            inside: 0,
        };
        let mut all = Reach::default();
        while code.letters.peek().is_some() {
            all = all.beside(code.piece());
            // What ends a piece with none open is a letter as any other.
            code.letters.next();
        }
        all
    }
}

/// The code of an `EQ` field as it is read.
struct Code<'c> {
    letters: std::iter::Peekable<std::str::Chars<'c>>,
    line: f64,
    inside: usize,
}

/// What stands before the parentheses of a piece of such a code.
#[derive(Clone, Copy, Debug, Default)]
struct Told {
    kind: char,
    /// How far it is raised and lowered, and what it adds to its line above and below.
    up: f64,
    down: f64,
    /// How far its rows stand apart, and how many of its parts one row has.
    apart: f64,
    columns: f64,
}

/// Word writes no equation that goes deeper.
const MOST_INSIDE: usize = 60;

impl Code<'_> {
    /// Reads up to where the piece ends: a comma, or the end of the parentheses it stands in.
    fn piece(&mut self) -> Reach {
        let mut all = Reach::default();
        let mut told = Told::default();
        while let Some(letter) = self
            .letters
            .next_if(|next| !matches!(next, ',' | ';' | ')'))
        {
            match letter {
                '\\' => self.option(&mut told),
                '(' => {
                    all = all.beside(self.parts(told));
                    told = Told {
                        kind: told.kind,
                        ..Told::default()
                    };
                }
                _ => {}
            }
        }
        all
    }

    /// An option: letters, and a number after some of them.
    fn option(&mut self, told: &mut Told) {
        let mut name = String::new();
        // With no letter it is the sign itself, as a comma that ends nothing.
        let Some(first) = self.letters.next() else {
            return;
        };
        if first.is_ascii_alphabetic() {
            name.push(first.to_ascii_lowercase());
            while let Some(more) = self.letters.next_if(char::is_ascii_alphabetic) {
                name.push(more.to_ascii_lowercase());
            }
        }
        let mut number = String::new();
        while let Some(more) = self.letters.next_if(char::is_ascii_digit) {
            number.push(more);
        }
        let number: f64 = number.parse().unwrap_or(0.0);
        match &*name {
            "up" | "ai" => told.up = number,
            "do" | "di" => told.down = number,
            "vs" => told.apart = number,
            "co" => told.columns = number,
            _ if name.len() == 1 => told.kind = first.to_ascii_lowercase(),
            _ => {}
        }
    }

    /// The parts in parentheses, as what stands before them puts them together.
    fn parts(&mut self, told: Told) -> Reach {
        let (mut all, mut together, mut count) = (Reach::default(), 0.0, 0.0);
        if self.inside >= MOST_INSIDE {
            return all;
        }
        self.inside += 1;
        loop {
            let part = self.piece();
            all = all.beside(part);
            together += part.both();
            count += 1.0;
            if !matches!(self.letters.next(), Some(',' | ';')) {
                break;
            }
        }
        self.inside -= 1;
        let columns = told.columns.max(1.0);
        match told.kind {
            's' => Reach {
                above: all.above + told.up,
                below: all.below + told.down,
            },
            'f' => Reach::around(together + self.line * 1.1),
            'a' => {
                let more: f64 = (count / columns).ceil() - 1.0;
                Reach::around(together / columns + more * (self.line + told.apart))
            }
            'i' => Reach::around(all.both() + self.line * 2.3),
            'r' => Reach::around(all.both() + self.line * 0.9),
            'x' => Reach::around(all.both() + self.line * 0.7),
            _ => all,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far down each of these fields, of letters of 10 points, pushes the line below it, as
    /// Word 16 did.
    #[test]
    fn the_code_of_an_equation_is_about_as_high_as_word_draws_it() {
        let cases = [
            (r"\s\up10(HHH)", 10.0),
            (r"\s\up40(HHH)", 40.0),
            (r"\s\do40(HHH)", 40.0),
            (r"\s\ai40()HHH", 33.7),
            (r"\s\di40()HHH", 34.9),
            (r"\s\up20(\s\up20(HHH))", 40.0),
            (r"\f(HHH,HHH)", 12.6),
            (r"\f(HHH;HHH)", 12.6),
            (r"\f(\f(HHH,HHH),\f(HHH,HHH))", 37.5),
            (r"\a(HHH,HHH,HHH)", 23.1),
            (r"\a(H,H,H,H,H,H,H,H)", 80.5),
            (r"\a\vs20(H,H,H)", 63.0),
            (r"\r(3,HHH)", 10.6),
            (r"\i(a,b,HHH)", 29.2),
            (r"\i\su(a,b,HHH)", 24.3),
            (r"\x\to\bo(HHH)", 8.1),
            (r"\l(H,H)", 0.0),
            (r"\o(H,H)", 0.0),
            (r"\b(HHH)", 1.3),
            (r"\d\fo20()HHH", 0.0),
        ];
        for (code, word) in cases {
            let own = Reach::of_code(&format!("EQ {code}"), 10.0).both();
            assert!(
                (own - word).abs() <= 2.0 + word * 0.2,
                "{code}: {own}, {word}"
            );
        }
        // Two columns make half as many rows, and a sign with a line before it is only that.
        let of = |code: &str| Reach::of_code(code, 10.0).both();
        assert_eq!(of(r"EQ \a\co2(a,b,c,d)"), of(r"EQ \a(a,b)"));
        assert_eq!(of(r"EQ \f(a\,b\,c,d)"), of(r"EQ \f(a,b)"));
        assert_eq!(of(r"EQ a),\f(a,b)"), of(r"EQ \f(a,b)"));
    }

    #[test]
    fn a_code_that_goes_deeper_than_any_is_read_to_its_end() {
        for deep in [59, 61, 5_000] {
            let code = r"\f(".repeat(deep) + "a" + &",b)".repeat(deep);
            assert!(Reach::of_code(&code, 10.0).both().is_finite());
        }
    }

    #[test]
    fn a_code_of_bars_is_as_high_as_it_says() {
        assert_eq!(Reach::of_bars("DISPLAYBARCODE 1 QR").above, 72.0);
        assert_eq!(Reach::of_bars(r"DISPLAYBARCODE 1 QR \h 2000").above, 100.0);
    }
}
