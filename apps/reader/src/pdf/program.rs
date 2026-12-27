//! The small programs a function may be written as (M10 T10.6).
//!
//! They have numbers, true and false, and a pile of them that each word takes from and lays onto.
//! A program is gone through for all values it may be given at once: each number on the pile is a
//! span of all it could be. Where it asks how two numbers stand, both answers are followed, each
//! with what it says of the numbers. So a word that could fail is found without trying all values.
//!
//! What a person's program makes of a number is not known to the last digit: some keep numbers in
//! four bytes, others in eight. Each span holds what any of them has.

use super::functions::Span;
use super::tokens::{damaged, is_blank, number_of};
use crate::{Read, refused};
use delego_domain::reading::Why;

/// The most values that may lie on the pile. The format lets a program have a hundred.
const MAX_PILE: usize = 100;
/// How deep parts of a program may stand in one another.
const MAX_DEPTH: usize = 32;
/// The most ways through a program that are kept apart at a time.
const MAX_WAYS: usize = 32;
/// The largest number a program may reach. Some programs stop at a larger one.
const LARGEST: f64 = 1e18;
/// The largest whole number that four bytes with a point keep to the last digit.
const MOST_EXACT: f64 = 16_777_216.0;
/// A number nearer to nothing than this may be nothing in some programs.
const LEAST: f64 = 1e-6;

/// All words but `if` and `ifelse`.
const WORDS: [&[u8]; 40] = [
    b"abs",
    b"add",
    b"and",
    b"atan",
    b"bitshift",
    b"ceiling",
    b"copy",
    b"cos",
    b"cvi",
    b"cvr",
    b"div",
    b"dup",
    b"eq",
    b"exch",
    b"exp",
    b"false",
    b"floor",
    b"ge",
    b"gt",
    b"idiv",
    b"index",
    b"le",
    b"ln",
    b"log",
    b"lt",
    b"mod",
    b"mul",
    b"ne",
    b"neg",
    b"not",
    b"or",
    b"pop",
    b"roll",
    b"round",
    b"sin",
    b"sqrt",
    b"sub",
    b"true",
    b"truncate",
    b"xor",
];

enum Step<'p> {
    Lay(Kind, Span),
    Word(&'p [u8]),
    /// What is done when a value is true, and otherwise.
    If(Vec<Step<'p>>, Vec<Step<'p>>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// False or true, as 0 or 1. It is always known which.
    Truth,
    Whole,
    /// A whole number that not all programs keep to the last digit.
    Large,
    Number,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    kind: Kind,
    span: Span,
    /// Values of the same name are the same number. The first names are of what is given.
    name: usize,
    /// The number that this one is without its sign.
    size_of: Option<usize>,
}

/// One way through a program, and what lies on the pile there.
#[derive(Clone)]
struct Way(Vec<Held>);

/// What a program gives, the last value on top.
pub struct Gives {
    pub spans: Vec<Span>,
    /// Whether it asks for the angle of a point that has none. Of what is given that is one point.
    pub has_gap: bool,
}

/// Goes through a program for these values. `left` is how much may still be done.
pub fn run(program: &[u8], given: &[Span], left: &mut usize) -> Read<Gives> {
    let mut words = Words(program);
    if words.next() != Some(b"{") {
        return Err(damaged());
    }
    let steps = steps(&mut words, 0)?;
    if words.next().is_some() {
        return Err(damaged());
    }
    let mut run = Run {
        left,
        names: 0,
        given: given.len(),
        has_gap: false,
    };
    let mut way = Way(Vec::new());
    for span in given {
        run.lay(&mut way, Kind::Number, *span)?;
    }
    let ways = run.follow(vec![way], &steps)?;
    let mut all: Option<Vec<Span>> = None;
    for Way(pile) in ways {
        if pile.iter().any(|held| held.kind == Kind::Truth) {
            return Err(damaged());
        }
        let own = pile.iter().map(|held| held.span);
        all = Some(match all {
            None => own.collect(),
            Some(all) if all.len() == pile.len() => all
                .iter()
                .zip(own)
                .map(|(all, own)| all.with(own))
                .collect(),
            Some(_) => return Err(damaged()),
        });
    }
    Ok(Gives {
        spans: all.ok_or_else(damaged)?,
        has_gap: run.has_gap,
    })
}

struct Words<'p>(&'p [u8]);

impl<'p> Iterator for Words<'p> {
    type Item = &'p [u8];

    fn next(&mut self) -> Option<&'p [u8]> {
        loop {
            match self.0 {
                [] => return None,
                [blank, rest @ ..] if is_blank(*blank) => self.0 = rest,
                // What is said about it, to the end of the line.
                [b'%', ..] => {
                    let ends = self.0.iter().position(|byte| matches!(byte, b'\r' | b'\n'));
                    self.0 = &self.0[ends.unwrap_or(self.0.len())..];
                }
                _ => break,
            }
        }
        let is_apart = |byte: &u8| is_blank(*byte) || matches!(byte, b'{' | b'}' | b'%');
        let size = match self.0.first() {
            Some(b'{' | b'}') => 1,
            _ => self.0.iter().position(is_apart).unwrap_or(self.0.len()),
        };
        let (word, rest) = self.0.split_at(size);
        self.0 = rest;
        Some(word)
    }
}

/// The steps up to the `}` that ends them.
fn steps<'p>(words: &mut Words<'p>, depth: usize) -> Read<Vec<Step<'p>>> {
    if depth > MAX_DEPTH {
        return Err(damaged());
    }
    let mut all = Vec::new();
    loop {
        let word = words.next().ok_or_else(damaged)?;
        all.push(match word {
            b"}" => return Ok(all),
            b"{" => {
                let first = steps(words, depth + 1)?;
                match words.next() {
                    Some(b"if") => Step::If(first, Vec::new()),
                    Some(b"{") => {
                        let other = steps(words, depth + 1)?;
                        if words.next() != Some(b"ifelse") {
                            return Err(damaged());
                        }
                        Step::If(first, other)
                    }
                    _ => return Err(damaged()),
                }
            }
            word if WORDS.contains(&word) => Step::Word(word),
            word => {
                let number = number_of(word).ok_or_else(damaged)?;
                match word.contains(&b'.') {
                    true => Step::Lay(Kind::Number, written(number)),
                    false => Step::Lay(whole_kind(number)?, Span::one(number)),
                }
            }
        });
    }
}

/// What programs may make of a number with a point.
fn written(number: f64) -> Span {
    match number.abs() < LEAST {
        true => Span::of(number, 0.0),
        false => Span::one(number).rounded(),
    }
}

/// How a whole number is kept, which must be one that programs have.
fn whole_kind(number: f64) -> Read<Kind> {
    match number.abs() {
        size if size <= MOST_EXACT => Ok(Kind::Whole),
        size if size <= f64::from(i32::MAX) => Ok(Kind::Large),
        _ => Err(damaged()),
    }
}

impl Way {
    fn take(&mut self) -> Read<Held> {
        self.0.pop().ok_or_else(damaged)
    }

    fn number(&mut self) -> Read<Held> {
        let held = self.take()?;
        match held.kind {
            Kind::Truth => Err(damaged()),
            _ => Ok(held),
        }
    }

    fn truth(&mut self) -> Read<bool> {
        let held = self.take()?;
        match held.kind {
            Kind::Truth => Ok(held.span.has(1.0)),
            _ => Err(damaged()),
        }
    }

    /// A whole number that is the same whatever the program is given.
    fn known(&mut self) -> Read<i32> {
        let held = self.take()?;
        let known = held.span.known().filter(|_| held.kind == Kind::Whole);
        known.map(|known| known as i32).ok_or_else(damaged)
    }

    /// How many values of the pile are meant.
    fn count(&mut self) -> Read<usize> {
        let count = usize::try_from(self.known()?).map_err(|_| damaged())?;
        (count <= self.0.len()).then_some(count).ok_or_else(damaged)
    }

    /// What is learned of a number, for each place where it lies. `false` when it cannot be so.
    fn learn(&mut self, about: &Held, span: Span) -> bool {
        // A number without its sign says something of the one with it.
        let size = |own: Span| {
            let most = own.within(Span::of(-span.to, span.to));
            match (most.from > -span.from, most.to < span.from) {
                (true, _) => Span::of(most.from.max(span.from), most.to),
                (_, true) => Span::of(most.from, most.to.min(-span.from)),
                _ => most,
            }
        };
        for held in &mut self.0 {
            if held.kind != Kind::Truth && held.name == about.name {
                let (from, to) = (held.span.from.max(span.from), held.span.to.min(span.to));
                if from > to {
                    return false;
                }
                held.span = Span::of(from, to);
            } else if Some(held.name) == about.size_of {
                held.span = size(held.span);
            }
        }
        true
    }

    /// Whether what lies on both piles is of the same kinds, and the same is true.
    fn is_like(&self, other: &Way) -> bool {
        let is_alike = |(one, other): (&Held, &Held)| match (one.kind, other.kind) {
            (Kind::Truth, Kind::Truth) => one.span == other.span,
            (one, other) => (one == Kind::Truth) == (other == Kind::Truth),
        };
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(is_alike)
    }
}

/// How one number stands to another.
#[derive(Clone, Copy, PartialEq)]
enum Order {
    Less,
    Same,
    More,
}

/// What two numbers can be when they stand so to one another. `None` when they cannot.
fn stand(order: Order, a: Span, b: Span) -> Option<(Span, Span)> {
    let span = |from: f64, to: f64| (from <= to).then(|| Span::of(from, to));
    match order {
        Order::Same => {
            let both = span(a.from.max(b.from), a.to.min(b.to))?;
            Some((both, both))
        }
        Order::Less => {
            let below = span(a.from, a.to.min(b.to.next_down()))?;
            Some((below, span(b.from.max(a.from.next_up()), b.to)?))
        }
        Order::More => stand(Order::Less, b, a).map(|(b, a)| (a, b)),
    }
}

struct Run<'r> {
    left: &'r mut usize,
    /// How many names were given.
    names: usize,
    given: usize,
    has_gap: bool,
}

impl Run<'_> {
    fn spend(&mut self, steps: usize) -> Read<()> {
        *self.left = self.left.checked_sub(steps).ok_or(refused(Why::TooLarge))?;
        Ok(())
    }

    fn follow(&mut self, mut ways: Vec<Way>, steps: &[Step]) -> Read<Vec<Way>> {
        for step in steps {
            let mut next = Vec::with_capacity(ways.len());
            for mut way in ways {
                self.spend(1)?;
                match step {
                    Step::Lay(kind, span) => {
                        self.lay(&mut way, *kind, *span)?;
                        next.push(way);
                    }
                    Step::Word(word) => self.does(word, way, &mut next)?,
                    Step::If(first, other) => {
                        let part = if way.truth()? { first } else { other };
                        next.extend(self.follow(vec![way], part)?);
                    }
                }
            }
            ways = self.joined(next)?;
        }
        Ok(ways)
    }

    /// Where there are many ways, those that differ in their numbers only become one.
    fn joined(&mut self, ways: Vec<Way>) -> Read<Vec<Way>> {
        if ways.len() <= MAX_WAYS {
            return Ok(ways);
        }
        let mut all: Vec<Way> = Vec::new();
        for way in ways {
            self.spend(way.0.len() + all.len())?;
            let Some(own) = all.iter_mut().find(|own| own.is_like(&way)) else {
                all.push(way);
                continue;
            };
            for (own, other) in own.0.iter_mut().zip(way.0) {
                if own.name != other.name {
                    self.names += 1;
                    own.name = self.names;
                    own.size_of = None;
                }
                own.kind = if own.kind == other.kind {
                    own.kind
                } else {
                    Kind::Number
                };
                own.span = own.span.with(other.span);
            }
        }
        match all.len() <= MAX_WAYS {
            true => Ok(all),
            false => Err(refused(Why::TooLarge)),
        }
    }

    fn lay(&mut self, way: &mut Way, kind: Kind, span: Span) -> Read<()> {
        if !(span.from >= -LARGEST && span.to <= LARGEST) || way.0.len() >= MAX_PILE {
            return Err(damaged());
        }
        let held = Held {
            kind,
            span: if kind == Kind::Large {
                span.about()
            } else {
                span
            },
            name: self.names,
            size_of: None,
        };
        self.names += 1;
        way.0.push(held);
        Ok(())
    }

    /// Lays the result of whole numbers, which must be one too.
    fn lay_whole(&mut self, way: &mut Way, span: Span) -> Read<()> {
        let kind = match (whole_kind(span.from)?, whole_kind(span.to)?) {
            (Kind::Whole, Kind::Whole) => Kind::Whole,
            _ => Kind::Large,
        };
        self.lay(way, kind, span)
    }

    fn lay_truth(&mut self, way: &mut Way, is_so: bool) -> Read<()> {
        self.lay(way, Kind::Truth, Span::one(f64::from(u8::from(is_so))))
    }

    fn does(&mut self, word: &[u8], mut way: Way, next: &mut Vec<Way>) -> Read<()> {
        match word {
            b"eq" | b"ne" | b"gt" | b"ge" | b"lt" | b"le" => {
                return self.compares(word, way, next);
            }
            b"true" | b"false" => self.lay_truth(&mut way, word == b"true")?,
            b"pop" | b"exch" | b"dup" | b"copy" | b"index" | b"roll" => moves(word, &mut way)?,
            b"add" | b"sub" | b"mul" | b"div" | b"idiv" | b"mod" | b"atan" | b"exp" => {
                self.reckons(word, &mut way)?;
            }
            b"and" | b"or" | b"xor" | b"not" | b"bitshift" => self.joins(word, &mut way)?,
            _ => self.changes(word, &mut way)?,
        }
        next.push(way);
        Ok(())
    }

    /// Follows each answer that is possible, with what it says of the two numbers.
    fn compares(&mut self, word: &[u8], mut way: Way, next: &mut Vec<Way>) -> Read<()> {
        let (b, a) = (way.take()?, way.take()?);
        let is_equal = matches!(word, b"eq" | b"ne");
        match (a.kind == Kind::Truth, b.kind == Kind::Truth) {
            (true, true) if is_equal => {
                self.lay_truth(&mut way, (a.span == b.span) == (word == b"eq"))?;
                next.push(way);
                return Ok(());
            }
            (false, false) => {}
            _ => return Err(damaged()),
        }
        let is_so = |order: Order| match word {
            b"lt" => order == Order::Less,
            b"le" => order != Order::More,
            b"gt" => order == Order::More,
            b"ge" => order != Order::Less,
            b"eq" => order == Order::Same,
            _ => order != Order::Same,
        };
        let mut before: Option<(bool, (Span, Span))> = None;
        let mut answers = Vec::new();
        for order in [Order::Less, Order::Same, Order::More] {
            let is_possible = order == Order::Same || a.name != b.name;
            let Some(both) = stand(order, a.span, b.span).filter(|_| is_possible) else {
                continue;
            };
            let truth = is_so(order);
            before = match before {
                // "No more than" is one answer, not two.
                Some((last, (a, b))) if last == truth => {
                    Some((truth, (a.with(both.0), b.with(both.1))))
                }
                last => {
                    answers.extend(last);
                    Some((truth, both))
                }
            };
        }
        answers.extend(before);
        for (truth, (own_a, own_b)) in answers {
            let mut way = way.clone();
            self.spend(way.0.len())?;
            if way.learn(&a, own_a) && way.learn(&b, own_b) {
                self.lay_truth(&mut way, truth)?;
                next.push(way);
            }
        }
        Ok(())
    }

    /// One number from two.
    fn reckons(&mut self, word: &[u8], way: &mut Way) -> Read<()> {
        let (second, first) = (way.number()?, way.number()?);
        let are = |kind: Kind| first.kind == kind && second.kind == kind;
        let has_point = first.kind == Kind::Number || second.kind == Kind::Number;
        let (a, b) = (first.span, second.span);
        // The least and the most lie where both numbers are at an end.
        let ends = |does: fn(f64, f64) -> f64| {
            let first = Span::of(does(a.from, b.from), does(a.from, b.to));
            first.with(Span::of(does(a.to, b.from), does(a.to, b.to)))
        };
        let span = match word {
            b"add" => ends(|a, b| a + b),
            b"sub" => ends(|a, b| a - b),
            b"mul" if first.name == second.name => power(a, 2.0),
            b"mul" => ends(|a, b| a * b),
            b"div" if !b.has(0.0) => {
                return self.lay(way, Kind::Number, ends(|a, b| a / b).rounded());
            }
            b"idiv" if are(Kind::Whole) && !b.has(0.0) => ends(|a, b| (a / b).trunc()),
            b"mod" if are(Kind::Whole) && !b.has(0.0) => remainder(a, b),
            b"exp" => {
                let raised = raised(a, b).ok_or_else(damaged)?;
                return self.lay(way, Kind::Number, raised.about().rounded());
            }
            b"atan" => {
                let is_nowhere = !a.has(0.0) || !b.has(0.0);
                // Of what is given, only one point has no angle, and no program minds it.
                let is_one_point = first.name != second.name
                    && [first, second]
                        .iter()
                        .all(|held| held.name < self.given && held.span.known().is_none());
                if !is_nowhere && !is_one_point {
                    return Err(damaged());
                }
                self.has_gap |= !is_nowhere;
                return self.lay(way, Kind::Number, angle(a, b).rounded());
            }
            _ => return Err(damaged()),
        };
        match has_point {
            true => {
                let mut own = span.rounded();
                // Two numbers of which one is larger are not the same, however near.
                if matches!(word, b"add" | b"sub") && span.from > 0.0 {
                    own.from = own.from.max(f64::from_bits(1));
                }
                self.lay(way, Kind::Number, own)
            }
            false if are(Kind::Whole) => self.lay_whole(way, span),
            // Some programs go on with another kind of number there, others stop.
            false => Err(damaged()),
        }
    }

    /// One number from another.
    fn changes(&mut self, word: &[u8], way: &mut Way) -> Read<()> {
        let held = way.number()?;
        let (kind, span) = (held.kind, held.span);
        // Of one that only grows with the number.
        let ends = |does: fn(f64) -> f64| Span::of(does(span.from), does(span.to));
        match word {
            b"abs" if span.from >= 0.0 => {
                way.0.push(held);
                return Ok(());
            }
            b"abs" => {
                let size = match span.has(0.0) {
                    true => ends(f64::abs).with(Span::one(0.0)),
                    false => ends(f64::abs),
                };
                self.lay(way, kind, size)?;
                if let Some(own) = way.0.last_mut() {
                    own.size_of = Some(held.name);
                }
                return Ok(());
            }
            b"cvi" => {
                // Below nothing some programs take the next whole number, others the one before.
                let span = Span::of(span.from.floor(), span.to.trunc());
                if span.from < -MOST_EXACT || span.to > MOST_EXACT {
                    return Err(damaged());
                }
                return self.lay(way, Kind::Whole, span);
            }
            _ => {}
        }
        let (kind, span) = match word {
            b"neg" => (kind, ends(|number| -number)),
            b"ceiling" => (kind, ends(f64::ceil)),
            b"floor" => (kind, ends(f64::floor)),
            b"round" => (kind, ends(|number| (number + 0.5).floor())),
            b"truncate" => (kind, ends(f64::trunc)),
            b"cvr" => (Kind::Number, span.rounded()),
            b"sqrt" if span.from >= 0.0 => (Kind::Number, ends(f64::sqrt).rounded()),
            b"ln" if span.from >= LEAST => (Kind::Number, ends(f64::ln).apart(LEAST).about()),
            b"log" if span.from >= LEAST => (Kind::Number, ends(f64::log10).apart(LEAST).about()),
            b"sin" | b"cos" => (Kind::Number, wave(word, span)),
            _ => return Err(damaged()),
        };
        self.lay(way, kind, span)
    }

    /// Truths, or the bits of whole numbers.
    fn joins(&mut self, word: &[u8], way: &mut Way) -> Read<()> {
        if word == b"bitshift" {
            let by = way.known()?;
            let number = way.known()?;
            // What a number below nothing becomes, each program says otherwise.
            if by.abs() > 31 || number < 0 {
                return Err(damaged());
            }
            let moved = match by >= 0 {
                true => i64::from(number) << by,
                false => i64::from(number) >> -by,
            };
            return self.lay_whole(way, Span::one(moved as f64));
        }
        if way.0.last().is_some_and(|held| held.kind == Kind::Truth) {
            let b = way.truth()?;
            let is_so = match word {
                b"not" => !b,
                b"and" => way.truth()? & b,
                b"or" => way.truth()? | b,
                _ => way.truth()? ^ b,
            };
            return self.lay_truth(way, is_so);
        }
        let b = way.known()?;
        let joined = match word {
            b"not" => !b,
            b"and" => way.known()? & b,
            b"or" => way.known()? | b,
            _ => way.known()? ^ b,
        };
        self.lay_whole(way, Span::one(f64::from(joined)))
    }
}

/// Moves values of the pile.
fn moves(word: &[u8], way: &mut Way) -> Read<()> {
    match word {
        b"pop" => {
            way.take()?;
        }
        b"exch" => {
            let (last, before) = (way.take()?, way.take()?);
            way.0.extend([last, before]);
        }
        b"dup" => {
            let last = way.take()?;
            way.0.extend([last, last]);
        }
        b"copy" => {
            let from = way.count().map(|count| way.0.len() - count)?;
            way.0.extend_from_within(from..);
        }
        b"index" => {
            let back = way.count()?;
            let at = (way.0.len() - back).checked_sub(1).ok_or_else(damaged)?;
            way.0.push(way.0[at]);
        }
        _ => {
            let by = way.known()?;
            let from = way.count().map(|count| way.0.len() - count)?;
            let moved = &mut way.0[from..];
            // Some programs stop when nothing is moved.
            if moved.is_empty() {
                return Err(damaged());
            }
            let by = i64::from(by).rem_euclid(moved.len() as i64);
            moved.rotate_right(by as usize);
        }
    }
    (way.0.len() <= MAX_PILE).then_some(()).ok_or_else(damaged)
}

/// What is left after one whole number was taken from another as often as it goes.
fn remainder(a: Span, b: Span) -> Span {
    if let Some((a, b)) = a.known().zip(b.known()) {
        return Span::one(a % b);
    }
    let most = b.from.abs().max(b.to.abs());
    Span::of(if a.from < 0.0 { -most } else { 0.0 }, most)
}

/// Numbers raised by a whole number that is not below nothing.
fn power(a: Span, raise: f64) -> Span {
    let own = Span::of(a.from.powf(raise), a.to.powf(raise));
    match a.has(0.0) {
        true => own.with(Span::one(0_f64.powf(raise))),
        false => own,
    }
}

/// One number raised by another. `None` when that could be no number.
pub fn raised(a: Span, by: Span) -> Option<Span> {
    if a.from > 0.0 || (a.from == 0.0 && by.from > 0.0) {
        return Some(power(a, by.from).with(power(a, by.to)));
    }
    let raise = by.known().filter(|raise| raise.fract() == 0.0)?;
    (raise > 0.0 || !a.has(0.0)).then(|| power(a, raise))
}

/// The angle whose tangent is one number over the other. The format wants it between 0 and 360,
/// and some programs give one below nothing.
fn angle(a: Span, b: Span) -> Span {
    let least = if a.from < 0.0 { -180.0 } else { 0.0 };
    let Some((a, b)) = a.known().zip(b.known()) else {
        return Span::of(least, 360.0);
    };
    let angle = a.atan2(b).to_degrees();
    Span::of(angle, angle.rem_euclid(360.0)).about()
}

/// The sine or cosine of an angle.
fn wave(word: &[u8], angle: Span) -> Span {
    let Some(angle) = angle.known() else {
        return Span::of(-1.0, 1.0);
    };
    // The larger the angle, the fewer digits are left behind the point.
    let far = LEAST * angle.abs().max(1.0);
    let angle = angle.to_radians();
    let own = if word == b"sin" {
        angle.sin()
    } else {
        angle.cos()
    };
    let own = Span::one(own).apart(far);
    own.within(Span::of(-1.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    fn gives(program: &str, given: &[(f64, f64)]) -> Option<Vec<(f64, f64)>> {
        let given: Vec<Span> = given.iter().map(|(a, b)| Span::of(*a, *b)).collect();
        let gives = run(program.as_bytes(), &given, &mut 1_000_000).ok()?;
        let gives = gives.spans.iter().map(|span| (span.from, span.to));
        Some(gives.collect())
    }

    /// Whether it gives this one number, and what programs may keep for it.
    fn is_just(gives: Option<Vec<(f64, f64)>>, from: f64, to: f64) -> bool {
        let near = |one: f64, other: f64| (one - other).abs() < 1e-3;
        gives.is_some_and(|gives| {
            gives.len() == 1
                && (gives[0].0 <= from && to <= gives[0].1)
                && near(gives[0].0, from)
                && near(gives[0].1, to)
        })
    }

    /// A program for one number, and the number it gives.
    #[test]
    fn each_word_does_what_the_format_says() {
        for (program, value) in [
            ("pop -3 abs", 3.0),
            ("pop 3 4 add 2 sub 5 mul", 25.0),
            ("pop 7 2 div", 3.5),
            ("pop 7 2 idiv", 3.0),
            ("pop -7 2 idiv", -3.0),
            ("pop 7 3 mod", 1.0),
            ("pop -5 3 mod", -2.0),
            ("pop 5 neg", -5.0),
            ("pop 3.2 ceiling", 4.0),
            ("pop -4.8 ceiling", -4.0),
            ("pop -4.8 floor", -5.0),
            ("pop 6.5 round", 7.0),
            ("pop -6.5 round", -6.0),
            ("pop -4.8 truncate", -4.0),
            ("pop 4.8 cvi 2 mod", 0.0),
            ("pop 5 cvr", 5.0),
            ("pop 9 sqrt", 3.0),
            ("pop 9 0.5 exp", 3.0),
            ("pop 100 log", 2.0),
            ("pop 1 ln", 0.0),
            ("pop 30 sin 2 mul 1000 mul round", 1000.0),
            ("pop 0 cos", 1.0),
            ("pop 1 0 atan", 90.0),
            ("pop 4 4 atan", 45.0),
            ("pop 7 3 bitshift", 56.0),
            ("pop 142 -3 bitshift", 17.0),
            ("pop 52 7 and", 4.0),
            ("pop 17 5 or", 21.0),
            ("pop 7 3 xor", 4.0),
            ("pop 52 not", -53.0),
            ("pop true not { 1 } { 2 } ifelse", 2.0),
            ("pop true false and { 1 } { 2 } ifelse", 2.0),
            ("pop true false or { 1 } { 2 } ifelse", 1.0),
            ("pop true true xor { 1 } { 2 } ifelse", 2.0),
            ("pop true true eq { 1 } { 2 } ifelse", 1.0),
            ("pop true false eq { 1 } { 2 } ifelse", 2.0),
            ("pop true false ne { 1 } { 2 } ifelse", 1.0),
            ("pop 1 1 bitshift", 2.0),
            ("pop 4 -1 bitshift", 2.0),
            ("pop 0 31 bitshift", 0.0),
            ("pop 16777216.0 cvi 2 mod", 0.0),
            ("pop -16777216.0 cvi 2 mod", 0.0),
            ("pop 4 4.0 eq { 1 } { 2 } ifelse", 1.0),
            ("pop 4 5 ne { 1 } { 2 } ifelse", 1.0),
            ("pop 4 4 ge { 1 } { 2 } ifelse", 1.0),
            ("pop 4 4 gt { 1 } { 2 } ifelse", 2.0),
            ("pop 4 4 lt { 1 } { 2 } ifelse", 2.0),
            ("pop 4 4 le { 1 } { 2 } ifelse", 1.0),
            ("pop 9 true { 1 add } if", 10.0),
            ("pop 9 false { 1 add } if", 9.0),
            ("pop 1 2 exch sub", 1.0),
            ("pop 3 dup mul", 9.0),
            ("pop 5 1 2 2 copy pop pop pop pop", 5.0),
            ("pop 8 9 1 index exch pop exch pop", 8.0),
            ("pop 1 2 3 3 1 roll pop pop", 3.0),
            ("pop 1 2 3 3 -1 roll pop pop", 2.0),
            ("% about it }\npop%more\n 1", 1.0),
        ] {
            let program = format!("{{ {program} }}");
            let own = gives(&program, &[(0.0, 1.0)]);
            assert!(is_just(own.clone(), value, value), "{program}: {own:?}");
        }
    }

    /// Of all values it may be given, the least and the most it gives.
    #[test]
    fn a_program_is_gone_through_for_all_values_at_once() {
        for (program, from, to) in [
            ("1 exch sub", 0.0, 1.0),
            ("2 mul 1 sub", -1.0, 1.0),
            ("2 mul 1 sub abs", 0.0, 1.0),
            ("1 add 4 exch div", 2.0, 4.0),
            ("dup 0.5 gt { pop 3 } { 1 add } ifelse", 1.0, 3.0),
            ("2 gt { 1 } { 0 } ifelse", 0.0, 0.0),
            ("0 lt { 1 } { 0 } ifelse", 0.0, 0.0),
            ("0.5 lt { 1 } { 0 } ifelse", 0.0, 1.0),
            ("2 exp", 0.0, 1.0),
            ("sqrt", 0.0, 1.0),
            ("0.5 exp", 0.0, 1.0),
            ("1 add -2 exp", 0.25, 1.0),
            ("1 add 1 exch 0.5 exp div", FRAC_1_SQRT_2, 1.0),
            // Either answer is right at the very end of what a number can be.
            ("0.5 sub dup abs 0.5 ge { } { pop -0.5 } ifelse", -0.5, 0.5),
            ("0.5 sub dup abs 0.5 ge { } { pop 0.5 } ifelse", -0.5, 0.5),
            ("360 mul sin", -1.0, 1.0),
            ("9 mul cvi 4 mod", 0.0, 4.0),
            ("pop -100 0 atan", -90.0, 270.0),
            ("pop -4.8 cvi", -5.0, -4.0),
            ("0.5 sub 2 exp", 0.0, 0.25),
            ("0.5 sub dup mul sqrt", 0.0, 0.5),
            (
                "dup 0.01 gt { 1 exch div 0 mul } { pop 0 } ifelse",
                0.0,
                0.0,
            ),
            (
                "dup 0 le { 1 add } if dup 0 gt { pop 3 } { pop pop } ifelse",
                3.0,
                3.0,
            ),
            (
                "0.01 sub dup abs 0.1 lt { pop 0 } { 1 exch div 0 mul } ifelse",
                0.0,
                0.0,
            ),
            (
                "0.01 sub 0.1 1 index abs gt { pop 0 } { 1 exch div 0 mul } ifelse",
                0.0,
                0.0,
            ),
            (
                "dup 0.5 le { pop 1 2 true } { pop 3 false } ifelse { add } if",
                3.0,
                3.0,
            ),
            ("dup 0.5 eq { 0.5 sub } { pop 0 } ifelse", 0.0, 0.0),
            ("dup sub 1 add", 0.0, 2.0),
            ("dup eq { 3 } { 4 } ifelse", 3.0, 3.0),
            // What is more than nothing stays so, however little it is.
            (
                "dup 0 gt { 0 sub 0 gt { 3 } { 4 } ifelse } { pop 3 } ifelse",
                3.0,
                3.0,
            ),
            (
                "dup 0 gt { 0 add 0 gt { 3 } { 4 } ifelse } { pop 3 } ifelse",
                3.0,
                3.0,
            ),
            ("0.1 mul 3 mul 0.3 eq { 3 } { 4 } ifelse", 3.0, 4.0),
            ("pop 0.1 3 mul 0.3 eq { 3 } { 4 } ifelse", 3.0, 4.0),
            ("pop 16777216.0 1.0 add 16777216.0 sub", 0.0, 2.0),
            ("0.5 eq not { 7 } { 8 } ifelse", 7.0, 8.0),
        ] {
            let program = format!("{{ {program} }}");
            let own = gives(&program, &[(0.0, 1.0)]);
            assert!(is_just(own.clone(), from, to), "{program}: {own:?}");
        }
        let two = gives("{ 2 copy add 3 1 roll mul }", &[(0.0, 1.0), (2.0, 3.0)]);
        assert_eq!(two, Some(vec![(2.0, 4.0), (0.0, 3.0)]));
        // More ways than are kept apart. What is true on some and false on others stays both.
        let asks: String = (1..60)
            .map(|nth| format!("dup 0.{nth:02} gt {{ }} if "))
            .collect();
        let many = format!("{{ dup 0.305 gt exch {asks} pop {{ 1 }} {{ 0 }} ifelse }}");
        assert!(is_just(gives(&many, &[(0.0, 1.0)]), 0.0, 1.0));
    }

    /// The angle of a point of the plane, which only one of them has not.
    #[test]
    fn an_angle_is_missing_at_one_point_only() {
        let all = [(0.0, 1.0), (0.0, 1.0)];
        assert_eq!(gives("{ atan }", &all), Some(vec![(0.0, 360.0)]));
        assert_eq!(gives("{ atan }", &[(0.0, 0.0), (0.0, 1.0)]), None);
        // Nothing for all points with a number below one.
        assert_eq!(gives("{ cvi atan }", &all), None);
        let run = |program: &str| {
            let given = all.map(|(from, to)| Span::of(from, to));
            run(program.as_bytes(), &given, &mut 1_000_000).expect("a program")
        };
        assert!(run("{ atan }").has_gap);
        assert!(!run("{ 1 add atan }").has_gap);
    }

    #[test]
    fn a_program_that_could_fail_is_none() {
        for program in [
            "",
            "0",
            "{",
            "{ 0 } 0",
            "{ { 0 }",
            "{ 0 } }",
            "{ foo }",
            "{ POP }",
            "{ /a }",
            "{ (a) }",
            "{ 16#FF }",
            "{ 1e5 }",
            "{ 99999999999 }",
            "{ pop pop }",
            "{ add }",
            "{ 0 div }",
            "{ 1 exch div }",
            "{ 0.5 sub 1 exch div }",
            "{ 0.5 sub sqrt }",
            "{ ln }",
            "{ log }",
            "{ 0 0 atan }",
            "{ 0 atan }",
            "{ 0 exp }",
            "{ -1 exp }",
            "{ 0.5 sub 0.5 exp }",
            "{ 0.5 sub -2 exp }",
            "{ pop -4 -1 bitshift }",
            "{ pop 1 30 bitshift 1 30 bitshift add }",
            "{ pop 1 2 0 5 roll pop }",
            "{ pop 2147483647 1 add }",
            "{ pop 2147483520.0 cvi }",
            "{ pop 16777218.0 cvi }",
            "{ pop -16777218.0 cvi }",
            "{ pop 1 -32 bitshift }",
            "{ pop 9999999999999999999.0 }",
            "{ pop 1 0.00000001 div }",
            "{ dup 0 ge { 1 exch div } if }",
            "{ dup dup sub abs 0.1 lt { ln } if }",
            "{ dup atan }",
            "{ 0.5 sub 0 atan }",
            "{ dup 0 gt { 1 exch div } if }",
            "{ pop 1 0 idiv }",
            "{ 1 idiv }",
            "{ pop 1 0 mod }",
            "{ 2 mod }",
            "{ 1 bitshift }",
            "{ pop 1 32 bitshift }",
            "{ not }",
            "{ true and }",
            "{ true 1 eq }",
            "{ true false gt }",
            "{ pop true }",
            "{ pop true neg }",
            "{ { 1 } if }",
            "{ 0.5 gt { 1 } if }",
            "{ true { 1 } }",
            "{ 0.5 gt { 1 } { 1 2 } ifelse }",
            "{ dup 0.5 gt { pop true } if }",
            "{ { 1 } pop }",
            "{ -1 copy }",
            "{ 2 copy }",
            "{ copy }",
            "{ 1 index }",
            "{ -1 index }",
            "{ 2 1 roll }",
            "{ -1 1 roll }",
            "{ 1 1.0 roll }",
            "{ pop 99999999999.0 cvi }",
            "{ 9 mul 1e }",
            "{ 1 add 99999999 mul 99999999 mul 99999999 mul 99999999 mul 1 mul }",
        ] {
            assert_eq!(gives(program, &[(0.0, 1.0)]), None, "{program}");
        }
        let deep = format!("{}{}", "{ ".repeat(100_000), "} ".repeat(100_000));
        assert_eq!(gives(&deep, &[(0.0, 1.0)]), None);
        assert!(gives(&format!("{{ {} }}", "dup ".repeat(99)), &[(0.0, 1.0)]).is_some());
        assert_eq!(
            gives(&format!("{{ {} }}", "dup ".repeat(100)), &[(0.0, 1.0)]),
            None
        );
    }
}
