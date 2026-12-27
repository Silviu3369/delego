//! What a letter that is a drawing takes from the page around it (M10 T10.6). Its instructions
//! begin with the colours, the clearness and the lines that the page has there, unless they say
//! their own, so one letter may be seen in one place of a page and not in another.
//!
//! The library keeps to that, and programs do so for what is filled. Of lines some take the width,
//! the ends, the corners and the clearness of the page, and others begin anew; some draw them in
//! the page's colour for lines, and others in the one for what it fills.

use super::frame::File;
use super::tokens::{Dict, Value, damaged};
use super::unreadable;
use crate::Read;
use std::rc::Rc;

/// What a drawing begins with as the page has it, one bit for each.
pub type Settings = u16;
/// The colours of what is filled, and of lines.
pub const FILL: Settings = 1;
pub const LINE: Settings = 1 << 1;
/// How clear both are.
pub const CLEAR_FILL: Settings = 1 << 2;
const CLEAR_LINE: Settings = 1 << 3;
/// How wide lines are, how they end, and how their corners are made.
pub const WIDTH: Settings = 1 << 4;
pub const ENDS: Settings = 1 << 5;
pub const CORNERS: Settings = 1 << 6;
/// How far a sharp corner reaches, and whether that is further than usual.
pub const SHARP: Settings = 1 << 7;
const SHARPER: Settings = 1 << 8;
const DASHES: Settings = 1 << 9;
const OF_LINES: Settings = WIDTH | ENDS | CORNERS | SHARP | SHARPER | DASHES;
const ALL: Settings = FILL | LINE | CLEAR_FILL | CLEAR_LINE | OF_LINES;
const _: () = assert!(ALL.count_ones() == 10, "each setting has a bit of its own");

/// How far a sharp corner reaches when nothing is said.
const USUAL_REACH: f64 = 10.0;

/// A colour as a page says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Colour {
    /// How many numbers say it, or for one of a space with a name, which instruction did.
    by: usize,
    parts: [u64; 4],
}

/// How many numbers say a colour at most. A larger number is one of an instruction.
const MOST_PARTS: usize = 4;

/// What a page has where a letter stands.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Around {
    /// Of what is filled, and of lines.
    colours: [Colour; 2],
    clear: [u64; 2],
    /// How it is laid over what is below, through which mask, and how its colours are changed: 0
    /// when nothing is said, or which instruction said it.
    laid: [usize; 3],
    /// Which settings of lines are not as they are when nothing is said.
    pub lines: Settings,
    width: u64,
}

impl Default for Around {
    fn default() -> Around {
        let black = Colour {
            by: 1,
            parts: [0; MOST_PARTS],
        };
        Around {
            colours: [black; 2],
            clear: [bits(1.0); 2],
            laid: [0; 3],
            lines: 0,
            width: bits(1.0),
        }
    }
}

/// The same bits for the same number.
fn bits(number: f64) -> u64 {
    (number + 0.0).to_bits()
}

impl Around {
    /// Notes a colour of so many numbers, or `None` of a space with a name.
    fn colour(&mut self, nth: usize, numbers: Option<&[Value]>, instruction: usize) {
        let mut own = Colour {
            by: MOST_PARTS + 1 + instruction,
            parts: [0; MOST_PARTS],
        };
        if let Some(numbers) = numbers.filter(|numbers| numbers.len() <= MOST_PARTS) {
            own.by = numbers.len();
            for (part, number) in own.parts.iter_mut().zip(numbers) {
                *part = bits(number.number().unwrap_or(0.0));
            }
        }
        self.colours[nth] = own;
    }

    fn line(&mut self, setting: Settings, is_usual: bool) {
        match is_usual {
            true => self.lines &= !setting,
            false => self.lines |= setting,
        }
    }

    /// One setting of lines, by the number that says it.
    fn number(&mut self, setting: Settings, number: f64) {
        match setting {
            WIDTH => {
                self.width = bits(number);
                self.line(WIDTH, number == 1.0);
            }
            SHARP => {
                self.line(SHARP, number == USUAL_REACH);
                self.line(SHARPER, number <= USUAL_REACH);
            }
            setting => self.line(setting, number == 0.0),
        }
    }
}

/// Where instructions stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum In {
    /// Not in a letter.
    #[default]
    Page,
    /// At the first instruction of a letter, which says what kind it is.
    Start,
    /// In one that is only a shape, in the page's colour.
    Shape,
    Drawing,
}

/// What instructions have there, and what of it a letter has not said itself.
#[derive(Clone, Default)]
pub struct Standing {
    around: Around,
    is_in: In,
    theirs: Settings,
}

impl Standing {
    /// Where a letter begins.
    pub fn letter() -> Standing {
        Standing {
            is_in: In::Start,
            theirs: ALL,
            ..Standing::default()
        }
    }

    /// Whether it began as one of a letter.
    pub fn is_letter(&self) -> bool {
        self.is_in != In::Page
    }

    /// Follows an instruction, and says what of the page it uses. `instruction` is a number that no
    /// other one has.
    pub fn follow(
        &mut self,
        word: &[u8],
        operands: &[Value],
        instruction: usize,
    ) -> Read<Settings> {
        // Some programs draw a letter that does not say its kind first, and others do not.
        let is_first = matches!(word, b"d0" | b"d1");
        match self.is_in {
            In::Start if word == b"d1" => {
                self.is_in = In::Shape;
                return Ok(0);
            }
            In::Start if is_first => {
                self.is_in = In::Drawing;
                return Ok(0);
            }
            In::Start => return Err(unreadable()),
            In::Shape | In::Drawing if is_first => return Err(unreadable()),
            _ => {}
        }
        let number = operands.first().and_then(Value::number).unwrap_or(0.0);
        let own = match word {
            b"f" | b"F" | b"f*" => return Ok(self.uses(FILL | CLEAR_FILL)),
            b"S" | b"s" => return Ok(self.uses(LINE | CLEAR_LINE | OF_LINES)),
            b"B" | b"B*" | b"b" | b"b*" => return Ok(self.uses(ALL)),
            // It has colours of its own, and only shapes belong in a shape.
            b"sh" if self.is_in == In::Shape => return Err(unreadable()),
            b"sh" => return Ok(self.uses(CLEAR_FILL)),
            b"g" | b"rg" | b"k" => {
                self.around.colour(0, Some(operands), instruction);
                FILL
            }
            b"G" | b"RG" | b"K" => {
                self.around.colour(1, Some(operands), instruction);
                LINE
            }
            b"cs" | b"sc" | b"scn" => {
                self.around.colour(0, None, instruction);
                FILL
            }
            b"CS" | b"SC" | b"SCN" => {
                self.around.colour(1, None, instruction);
                LINE
            }
            b"w" => self.line(WIDTH, number),
            b"J" => self.line(ENDS, number),
            b"j" => self.line(CORNERS, number),
            b"M" => self.line(SHARP, number),
            b"d" => {
                let list = operands.first().and_then(Value::list).unwrap_or_default();
                self.line(DASHES, list.len() as f64)
            }
            _ => 0,
        };
        // A shape has no colours of its own, whatever it says.
        if self.is_in != In::Shape || own & OF_LINES != 0 {
            self.theirs &= !own;
        }
        Ok(0)
    }

    /// Notes one setting of lines, and says which bits it has.
    fn line(&mut self, setting: Settings, number: f64) -> Settings {
        self.around.number(setting, number);
        match setting {
            SHARP => SHARP | SHARPER,
            own => own,
        }
    }

    /// What of these is still as the page has it. What a shape fills is always in its colour, and so
    /// nothing has to be known of it.
    fn uses(&self, settings: Settings) -> Settings {
        let own = match self.is_in {
            In::Shape => settings & !(FILL | CLEAR_FILL),
            _ => settings,
        };
        own & self.theirs
    }

    /// Follows a picture. One that is only a shape takes the page's colour.
    pub fn picture(&self, is_shape: bool) -> Read<Settings> {
        match (is_shape, self.is_in) {
            (false, In::Shape) => Err(unreadable()),
            (false, _) => Ok(self.uses(CLEAR_FILL)),
            (true, _) => Ok(self.uses(FILL | CLEAR_FILL)),
        }
    }

    /// Follows what is drawn together, as if it were one picture. It is laid on the page as clear as
    /// it is to be, and what is in it begins anew.
    pub fn group(&mut self) -> Read<Settings> {
        if self.is_in == In::Shape {
            return Err(unreadable());
        }
        let used = self.uses(CLEAR_FILL);
        let [_, _, changed] = self.around.laid;
        self.around.clear = Around::default().clear;
        self.around.laid = [0, 0, changed];
        self.theirs &= !(CLEAR_FILL | CLEAR_LINE);
        Ok(used)
    }

    /// Follows a state that has a name.
    pub fn state(&mut self, file: &File, state: &Dict, instruction: usize) -> Read<Settings> {
        let mut used = 0;
        for (name, value) in state.entries() {
            let value = file.at(value)?;
            let number = value.number();
            let is_plain = |plain: &[&[u8]]| value.name().is_some_and(|own| plain.contains(&own));
            let laid = |is_plain: bool| if is_plain { 0 } else { instruction + 1 };
            let own = match name {
                b"LW" => self.line(WIDTH, number.ok_or_else(damaged)?),
                b"LC" => self.line(ENDS, number.ok_or_else(damaged)?),
                b"LJ" => self.line(CORNERS, number.ok_or_else(damaged)?),
                b"ML" => self.line(SHARP, number.ok_or_else(damaged)?),
                b"D" => {
                    let own = value.list().and_then(<[Value]>::first);
                    let own = file.at(own.ok_or_else(damaged)?)?;
                    self.line(DASHES, own.list().ok_or_else(damaged)?.len() as f64)
                }
                b"ca" | b"CA" => {
                    let number = number.ok_or_else(damaged)?;
                    // Some programs take it for a shape, and others do not.
                    if self.is_in == In::Shape {
                        used |= CLEAR_LINE;
                        if number != 1.0 {
                            return Err(unreadable());
                        }
                    }
                    self.around.clear[usize::from(name == b"CA")] = bits(number);
                    match name {
                        b"CA" => CLEAR_LINE,
                        _ => CLEAR_FILL,
                    }
                }
                b"BM" => {
                    self.around.laid[0] = laid(is_plain(&[b"Normal", b"Compatible"]));
                    0
                }
                b"SMask" => {
                    self.around.laid[1] = laid(is_plain(&[b"None"]));
                    0
                }
                b"TR" | b"TR2" => {
                    self.around.laid[2] = laid(is_plain(&[b"Identity", b"Default"]));
                    0
                }
                _ => 0,
            };
            if self.is_in == In::Drawing || own & OF_LINES != 0 {
                self.theirs &= !own;
            }
        }
        Ok(used)
    }

    /// What a page has where it shows a text, as far as the drawings of its font take it. `None`
    /// when that is what they have where nothing is said.
    pub fn for_text(&self, takes: Settings) -> Read<Option<Rc<Around>>> {
        let usual = Around::default();
        let mut own = self.around.clone();
        own.lines &= takes;
        let is_line_clear = takes & CLEAR_LINE != 0 && own.clear != usual.clear;
        if own.lines & (DASHES | SHARPER) != 0 || is_line_clear {
            return Err(unreadable());
        }
        if takes & LINE == 0 {
            own.colours[1] = usual.colours[1];
        }
        if takes & (FILL | LINE) == 0 {
            own.colours[0] = usual.colours[0];
        }
        own.clear[1] = usual.clear[1];
        if takes & CLEAR_FILL == 0 {
            own.clear[0] = usual.clear[0];
        }
        if takes & WIDTH == 0 {
            own.width = usual.width;
        }
        Ok((own != usual).then(|| Rc::new(own)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tokens::number_of;
    use super::*;

    /// What instructions use of the page, and what they leave, or `None` where that is refused.
    fn follow(standing: &mut Standing, content: &str) -> Option<Settings> {
        let (mut used, mut operands) = (0, Vec::new());
        for (nth, word) in content.split_whitespace().enumerate() {
            match number_of(word.as_bytes()) {
                Some(number) => operands.push(Value::Real(number)),
                None => {
                    let mut own = std::mem::take(&mut operands);
                    if word == "d" {
                        // Here a nought stands for no dashes at all.
                        own.retain(|part| part.number() != Some(0.0));
                        own = vec![Value::List(own.into())];
                    }
                    used |= standing.follow(word.as_bytes(), &own, nth).ok()?;
                }
            }
        }
        Some(used)
    }

    fn uses(letter: &str) -> Option<Settings> {
        follow(&mut Standing::letter(), letter)
    }

    /// What a page that says this gives a font that takes so much.
    fn given(page: &str, takes: Settings) -> Option<Option<Rc<Around>>> {
        let mut standing = Standing::default();
        assert_eq!(follow(&mut standing, page), Some(0), "{page}");
        standing.for_text(takes).ok()
    }

    #[test]
    fn a_letter_uses_of_the_page_what_it_does_not_say_itself() {
        let line = LINE | CLEAR_LINE | OF_LINES;
        for (letter, own) in [
            ("9 0 d0", 0),
            ("9 0 d0 f", FILL | CLEAR_FILL),
            ("9 0 d0 F", FILL | CLEAR_FILL),
            ("9 0 d0 f*", FILL | CLEAR_FILL),
            ("9 0 d0 0 g f", CLEAR_FILL),
            ("9 0 d0 0 0 0 rg f", CLEAR_FILL),
            ("9 0 d0 0 0 0 1 k f", CLEAR_FILL),
            ("9 0 d0 cs f", CLEAR_FILL),
            ("9 0 d0 0 G f", FILL | CLEAR_FILL),
            ("9 0 d0 f 0 g f", FILL | CLEAR_FILL),
            ("9 0 d0 sh", CLEAR_FILL),
            ("9 0 d0 S", line),
            ("9 0 d0 s", line),
            ("9 0 d0 0 G S", line & !LINE),
            ("9 0 d0 0 0 0 RG S", line & !LINE),
            ("9 0 d0 0 0 0 1 K S", line & !LINE),
            ("9 0 d0 CS S", line & !LINE),
            ("9 0 d0 0 g S", line),
            ("9 0 d0 2 w S", line & !WIDTH),
            ("9 0 d0 2 J S", line & !ENDS),
            ("9 0 d0 2 j S", line & !CORNERS),
            ("9 0 d0 2 M S", line & !SHARP & !SHARPER),
            ("9 0 d0 0 d S", line & !DASHES),
            ("9 0 d0 B", ALL),
            ("9 0 d0 b*", ALL),
        ] {
            assert_eq!(uses(letter), Some(own), "{letter}");
        }
        // What a shape fills is in the page's colour, whatever it says.
        for (letter, own) in [
            ("9 0 0 0 9 9 d1 f", 0),
            ("9 0 0 0 9 9 d1 0 g f", 0),
            ("9 0 0 0 9 9 d1 S", line),
            ("9 0 0 0 9 9 d1 0 G 2 w S", line & !WIDTH),
        ] {
            assert_eq!(uses(letter), Some(own), "{letter}");
        }
        for letter in ["f", "0 g 9 0 d0", "9 0 d0 9 0 d0", "9 0 0 0 9 9 d1 sh"] {
            assert_eq!(uses(letter), None, "{letter}");
        }
        // On a page it is no matter.
        assert_eq!(
            follow(&mut Standing::default(), "9 0 d0 f 9 0 d0 S"),
            Some(0)
        );
    }

    #[test]
    fn pictures_and_groups_take_how_clear_the_page_is() {
        let mut drawing = Standing::letter();
        assert_eq!(follow(&mut drawing, "9 0 d0"), Some(0));
        assert_eq!(drawing.picture(false).ok(), Some(CLEAR_FILL));
        assert_eq!(drawing.picture(true).ok(), Some(FILL | CLEAR_FILL));
        assert_eq!(drawing.group().ok(), Some(CLEAR_FILL));
        assert_eq!(drawing.group().ok(), Some(0));
        assert_eq!(follow(&mut drawing, "f"), Some(FILL));
        let mut shape = Standing::letter();
        assert_eq!(follow(&mut shape, "9 0 0 0 9 9 d1"), Some(0));
        assert!(shape.picture(false).is_err() && shape.group().is_err());
        assert_eq!(shape.picture(true).ok(), Some(0));
        assert_eq!(Standing::default().picture(false).ok(), Some(0));
    }

    #[test]
    fn places_are_alike_where_the_page_has_the_same_of_what_a_font_takes() {
        let same = |one: &str, other: &str, takes: Settings| {
            let both = [one, other].map(|page| given(page, takes).expect("known"));
            both[0] == both[1]
        };
        let usual = Some(None);
        for page in ["", "0 g", "0 G", "1 w", "0 J 0 j 10 M 0 d", "1 g 0 g"] {
            assert_eq!(given(page, ALL), usual, "{page}");
        }
        for page in ["1 g", "1 G", "2 w", "2 J"] {
            assert_eq!(given(page, 0), usual, "{page}");
            assert!(given(page, ALL).flatten().is_some(), "{page}");
        }
        assert!(same("1 0 0 rg", "1 0 0 rg", FILL));
        assert!(!same("1 0 0 rg", "0 1 0 rg", FILL));
        assert!(!same("1 g", "1 1 1 rg", FILL));
        // Lines are drawn in either colour, and what is filled only in its own.
        assert!(!same("1 0 0 rg", "0 1 0 rg", LINE));
        assert!(same("1 G", "0 G", FILL) && !same("1 G", "0 G", LINE));
        assert!(same("2 w", "3 w", ENDS) && !same("2 w", "3 w", WIDTH));
        // A colour of a space with a name is one of its own each time.
        assert!(!same("cs", "0 g cs", FILL) && !same("CS", "0 g CS", LINE));
        for by in ["sc", "scn"] {
            assert!(!same("cs", &format!("cs 1 {by}"), FILL), "{by}");
            let by = by.to_uppercase();
            assert!(!same("CS", &format!("CS 1 {by}"), LINE), "{by}");
        }
        // What programs draw in different ways.
        for page in ["9 d", "11 M"] {
            assert_eq!(given(page, OF_LINES), None, "{page}");
            assert_eq!(given(page, FILL | WIDTH), usual, "{page}");
        }
        assert!(given("4 M", OF_LINES).is_some());
    }
}
