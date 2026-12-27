//! Letters that are drawn again: to make them bold, or for a shadow (M10 T10.6; ADR-037, 6). A
//! person reads them once.
//!
//! Of one letter by itself nobody can say that. `11` with its digits near one another and a `1` with
//! its shadow are drawn alike. So a text is looked at as a whole: letters beside one another of which
//! each stands as far from another one of its kind as the others do. Where one of them is wide and
//! lies more than half on its other one, as only the same letter drawn twice does, and a person sees
//! both, all of them are drawn twice. What `super::lines` finds after that is two letters, or nobody
//! knows. A word of narrow letters only, as `ill`, says nothing: with a shadow beside or above it
//! the page is refused.

use super::letters::{Before, Letter};
use super::unreadable;
use super::veils::By;
use crate::{Read, refused};
use delego_domain::reading::Why;
use hayro_interpret::kurbo::Vec2;
use std::cmp::Reverse;
use std::collections::HashMap;

/// How far a letter stands from the same one drawn again at most, in its sizes: a wide one no longer
/// lies half on itself then.
const REACH: f64 = 0.45;
/// How much the steps between two letters and their others may differ, in their sizes.
const SAME_STEP: f64 = 0.02;
/// How many of the letters of one kind that were last drawn near a place are asked about. A shadow
/// that is not found for that refuses the file, or is known by its own shape.
const MAX_NEAR: usize = 64;
/// Where a letter is drawn twice before the next one, or three times, that is so many further on.
const NEXT: [usize; 3] = [1, 2, 3];
/// How much of its room a letter may stand from another and be over it.
const OVER: f64 = 0.9;
/// How many pairs of letters a page may have, and what each costs to look at.
const MAX_PAIRS: usize = 2_000_000;
const STEPS_OF_PAIR: usize = 16;

/// Two letters that may be one drawn twice.
struct Pair {
    earlier: usize,
    later: usize,
    /// From the one to the other, along the line and across it.
    step: Vec2,
    /// How large they are, and whether one of them stands over the other.
    size: f64,
    is_over: bool,
}

impl Pair {
    /// Of two in one place there is only one.
    fn is_in_place(&self) -> bool {
        self.step.hypot() <= SAME_STEP * self.size
    }
}

/// Whether a person sees anything of a letter where it was drawn: it is seen, or it lies below
/// others that are.
fn is_there(letters: &[Option<Letter>], mut nth: usize) -> bool {
    loop {
        let Some(own) = letters.get(nth).and_then(Option::as_ref) else {
            return false;
        };
        if own.is_lost || own.is_seen() {
            return !own.is_lost;
        }
        match own.veil.as_ref().map_or(By::Nothing, |veil| veil.by()) {
            // It was drawn later, so this ends.
            By::Letter(over) if over as usize > nth => nth = over as usize,
            _ => return false,
        }
    }
}

/// All pairs of a page, by their later letter.
#[derive(Default)]
struct Pairs {
    all: Vec<Pair>,
    /// For each letter, how many pairs there are before its own.
    before: Vec<u32>,
}

impl Pairs {
    fn find(&self, earlier: usize, later: usize) -> Option<usize> {
        let from = *self.before.get(later)? as usize;
        let to = self
            .before
            .get(later + 1)
            .map_or(self.all.len(), |to| *to as usize);
        let own = self.all[from..to]
            .iter()
            .position(|own| own.earlier == earlier)?;
        Some(from + own)
    }
}

/// Takes away each letter that is only another one drawn again.
pub fn take_away(letters: &mut Vec<Option<Letter>>, steps: &mut usize) -> Read<()> {
    let pairs = pairs(letters, steps)?;
    if pairs.all.is_empty() {
        return Ok(());
    }
    let (mut goes_to, left) = groups(letters, &pairs);
    // Of two over one another a person sees the one that stands out.
    let mut is_seen = vec![false; letters.len()];
    for nth in 0..letters.len() {
        is_seen[first_of(&mut goes_to, nth)] |= is_there(letters, nth);
    }
    let mut are_gone = Vec::new();
    for pair in left {
        let ends = [pair.earlier, pair.later].map(|own| first_of(&mut goes_to, own));
        match ends.map(|end| is_seen[end]) {
            [true, false] if pair.is_over => are_gone.push((ends[1], ends[0])),
            [false, true] if pair.is_over => are_gone.push((ends[0], ends[1])),
            [true, true] if ends == [pair.earlier, pair.later] && is_unclear(letters, pair) => {
                return Err(unreadable());
            }
            _ => {}
        }
    }
    let ends = (0..letters.len()).map(|nth| (first_of(&mut goes_to, nth), nth));
    let mut own: Vec<(usize, usize)> = ends.filter(|(last, nth)| last != nth).collect();
    own.sort_unstable();
    for own in own.chunk_by(|one, next| one.0 == next.0) {
        let last = own[0].0;
        let all: Vec<usize> = own.iter().map(|own| own.1).chain([last]).collect();
        join(letters, &all, last);
    }
    // One that is there never goes, so this leads to one that stays.
    for (gone, stays) in are_gone {
        goes_to[gone] = stays;
    }
    keep_only_ends(letters, &mut goes_to);
    Ok(())
}

/// Which letters are one: each goes to a later one of the same, or stays. Also the pairs of which
/// nothing says that they are.
fn groups<'a>(letters: &[Option<Letter>], pairs: &'a Pairs) -> (Vec<usize>, Vec<&'a Pair>) {
    // How many pairs say of each that it is one letter.
    let many = told(letters, pairs);
    let mut all: Vec<(usize, &Pair)> = many.into_iter().zip(&pairs.all).collect();
    all.sort_by_key(|(many, pair)| (Reverse(*many), pair.later, pair.earlier));
    let mut goes_to: Vec<usize> = (0..letters.len()).collect();
    let mut most = vec![0; letters.len()];
    let mut left = Vec::new();
    for (many, pair) in all {
        // The shadow of the second `l` of `ll` may stand on the first. It is the shadow of the one
        // that most of the text around it says.
        let ends = [pair.earlier, pair.later];
        let is_of_another = ends.iter().any(|own| most[*own] > 2 * many);
        if is_of_another || many == 0 && !pair.is_in_place() {
            left.push(pair);
            continue;
        }
        for own in ends {
            most[own] = many.max(most[own]);
        }
        let ends = ends.map(|own| first_of(&mut goes_to, own));
        goes_to[ends[0].min(ends[1])] = ends[0].max(ends[1]);
    }
    (goes_to, left)
}

/// Takes away all letters that go to another one, and says to which one what lay below them lies.
fn keep_only_ends(letters: &mut Vec<Option<Letter>>, goes_to: &mut [usize]) {
    let ends: Vec<usize> = (0..letters.len())
        .map(|nth| first_of(goes_to, nth))
        .collect();
    let mut nth_of = vec![0_u32; letters.len()];
    let mut next = 0;
    for (nth, own) in nth_of.iter_mut().enumerate() {
        *own = next;
        next += u32::from(ends[nth] == nth);
    }
    let mut nth = 0;
    letters.retain_mut(|own| {
        nth += 1;
        if let Some(veil) = own.as_mut().and_then(|own| own.veil.as_mut())
            && let By::Letter(over) = veil.by()
        {
            veil.is_by_letter(nth_of[ends[over as usize]]);
        }
        ends[nth - 1] == nth - 1
    });
}

/// Whether nobody can say if two letters that a person sees are a letter and its shadow. In one text
/// they would be level, and in one colour or right beside each other.
fn is_unclear(letters: &[Option<Letter>], pair: &Pair) -> bool {
    let [Some(one), Some(two)] = [pair.earlier, pair.later].map(|nth| letters[nth].as_ref()) else {
        return false;
    };
    let but = SAME_STEP * pair.size;
    let is_level = pair.step.y.abs() <= but;
    let is_further = pair.step.x.abs() > one.width.max(two.width) + but;
    let is_a_word = one.text.chars().all(char::is_alphanumeric);
    is_a_word && (!is_level || is_further && one.ink != two.ink)
}

/// Makes one letter of some that are the same, in the place of the last. So all of a text stay
/// where one drawing of it put them. Of these a person sees the one that is clearest.
fn join(letters: &mut [Option<Letter>], own: &[usize], last: usize) {
    let how_clear = |nth: &usize| {
        let own = letters[*nth].as_ref();
        own.map(|own| {
            let is_clear = own.is_seen() && own.is_known() && !own.is_lost;
            (is_clear, own.is_seen(), *nth)
        })
    };
    let Some(best) = own.iter().copied().max_by_key(how_clear) else {
        return;
    };
    // What was noted of the first of several drawn one right after the other holds for the last.
    let first = own.iter().find(|nth| last - *nth < NEXT.len());
    let first = first.and_then(|nth| letters[*nth].as_ref());
    let noted = first.map(|own| (own.before, own.on_last));
    let looks = (best != last).then(|| letters[best].take()).flatten();
    let Some(own) = &mut letters[last] else {
        return;
    };
    if let Some(looks) = looks {
        own.look_as(looks);
    }
    if let Some((before, on_last)) = noted {
        if own.before == Before::Letter {
            own.before = before;
        }
        own.on_last = on_last;
    }
}

/// All letters near one of the same kind that another text of the page drew.
fn pairs(letters: &[Option<Letter>], steps: &mut usize) -> Read<Pairs> {
    // By what they begin with and how large they are, in steps of twice as large, and in which square they stand, whose side
    // is as long as the largest of them or longer.
    let mut near: HashMap<(char, i32, i64, i64), Vec<u32>> = HashMap::new();
    let mut pairs = Pairs::default();
    for (nth, letter) in letters.iter().enumerate() {
        let many = pairs.all.len();
        pairs
            .before
            .push(u32::try_from(many).map_err(|_| refused(Why::TooLarge))?);
        let Some(letter) = letter else {
            continue;
        };
        let Some(sign) = letter.text.chars().next() else {
            continue;
        };
        if letter.size <= 0.0 || letter.place.is_nowhere() {
            continue;
        }
        let class_of = |size: f64| size.log2().floor() as i32;
        let side_of = |class: i32| 2.0 * f64::from(class).exp2();
        let cell = |at: f64, class: i32| (at / side_of(class)).floor() as i64;
        let class = class_of(letter.size);
        let own = (
            sign,
            class,
            cell(letter.at.x, class),
            cell(letter.at.y, class),
        );
        // Those near it stand no further off, whichever way the text goes.
        let off = REACH * letter.size * std::f64::consts::SQRT_2;
        let from_to = |at: f64, class: i32| cell(at - off, class)..=cell(at + off, class);
        let classes = class_of(letter.size / 1.02)..=class_of(letter.size * 1.02);
        let mut seen = 0;
        // Of all that stand in the very place of this one the last says enough.
        let mut in_place: Option<Pair> = None;
        for class in classes {
            let rows = from_to(letter.at.y, class);
            let all = from_to(letter.at.x, class).flat_map(|x| rows.clone().map(move |y| (x, y)));
            for (x, y) in all {
                let Some(there) = near.get(&(sign, class, x, y)) else {
                    continue;
                };
                for other in there.iter().rev().take(MAX_NEAR) {
                    seen += 1;
                    let earlier = *other as usize;
                    let Some(other) = &letters[earlier] else {
                        continue;
                    };
                    if other.show == letter.show || !other.is_alike(letter) {
                        continue;
                    }
                    let step = other.step_to(letter);
                    if step.x.abs().max(step.y.abs()) > REACH * letter.size {
                        continue;
                    }
                    let pair = Pair {
                        earlier,
                        later: nth,
                        step,
                        size: letter.size,
                        is_over: step.x.abs() < OVER * letter.width.min(other.width),
                    };
                    if !pair.is_in_place() {
                        pairs.all.push(pair);
                    } else if in_place.as_ref().is_none_or(|last| last.earlier < earlier) {
                        in_place = Some(pair);
                    }
                }
            }
        }
        pairs.all.extend(in_place);
        let own_steps = 1 + seen + STEPS_OF_PAIR * (pairs.all.len() - many);
        *steps = steps.checked_sub(own_steps).ok_or(refused(Why::TooLarge))?;
        if pairs.all.len() > MAX_PAIRS {
            return Err(refused(Why::TooLarge));
        }
        let nth = u32::try_from(nth).map_err(|_| refused(Why::TooLarge))?;
        let there = near.entry(own).or_default();
        if there.len() >= 2 * MAX_NEAR {
            there.drain(..MAX_NEAR);
        }
        there.push(nth);
    }
    Ok(pairs)
}

/// Where one gets that goes on from each to the one it points to.
fn first_of(goes_to: &mut [usize], mut own: usize) -> usize {
    while goes_to[own] != own {
        goes_to[own] = goes_to[goes_to[own]];
        own = goes_to[own];
    }
    own
}

/// For each pair how many go with it, if they are letters drawn twice: a wide one among them says so.
fn told(letters: &[Option<Letter>], all: &Pairs) -> Vec<usize> {
    let pairs = &all.all;
    // Each points to another one of its block, and the first of a block to itself.
    let mut blocks: Vec<usize> = (0..pairs.len()).collect();
    let letter = |nth: usize| letters.get(nth).and_then(Option::as_ref);
    for (nth, own) in pairs.iter().enumerate() {
        let apart = own.later - own.earlier;
        // One after the other, or all of them and then all again. A letter is no copy of its own copy.
        for by in NEXT
            .into_iter()
            .filter(|by| *by == 1 && apart > 1 || *by > apart)
        {
            let Some(next) = all.find(own.earlier + by, own.later + by) else {
                continue;
            };
            let (Some(one), Some(two)) = (letter(own.earlier), letter(own.later)) else {
                continue;
            };
            let (Some(after_one), Some(after_two)) =
                (letter(own.earlier + by), letter(own.later + by))
            else {
                continue;
            };
            let is_same_step = (pairs[next].step - own.step).hypot() <= SAME_STEP * one.size;
            if is_same_step && one.is_beside(after_one) && two.is_beside(after_two) {
                let (one, two) = (first_of(&mut blocks, nth), first_of(&mut blocks, next));
                blocks[one.max(two)] = one.min(two);
            }
        }
    }
    let mut is_told = vec![false; pairs.len()];
    for (nth, own) in pairs.iter().enumerate() {
        let (Some(one), Some(two)) = (letter(own.earlier), letter(own.later)) else {
            continue;
        };
        let are_there = || is_there(letters, own.earlier) && is_there(letters, own.later);
        if one.is_surely_doubled(two) && are_there() {
            is_told[first_of(&mut blocks, nth)] = true;
        }
    }
    let firsts: Vec<usize> = (0..pairs.len())
        .map(|nth| first_of(&mut blocks, nth))
        .collect();
    let mut many = vec![0; pairs.len()];
    for first in firsts.iter().filter(|first| is_told[**first]) {
        many[*first] += 1;
    }
    firsts.into_iter().map(|first| many[first]).collect()
}
