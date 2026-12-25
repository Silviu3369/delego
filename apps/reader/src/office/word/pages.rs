//! The pages the text of a document fills, as far as its headers and footers rest on them: a header
//! for the pages after a section's first is seen only when there is one (ADR-037, 7). How many
//! there are is Delego's own estimate, and what may be on a page is taken to be.

use super::page::{Begins, Section};

/// More pages than this show nothing that these do not.
const ENOUGH: u32 = 4;

/// The breaks in a paragraph that begin a page.
#[derive(Clone, Copy, Debug, Default)]
pub struct Breaks {
    /// One stands before it.
    pub before: bool,
    /// Those with something after them in the paragraph.
    pub inside: u32,
    /// One is the last thing in it. It begins a page for what stands after the paragraph.
    pub is_last: bool,
}

impl Breaks {
    /// A break stands next in the paragraph.
    pub fn add(&mut self) {
        self.inside += u32::from(self.is_last);
        self.is_last = true;
    }

    /// Something else does.
    pub fn go_on(&mut self) {
        self.inside += u32::from(self.is_last);
        self.is_last = false;
    }
}

/// Counts the pages each section begins as its text is read.
pub struct Count<'s> {
    sections: &'s [Section],
    begun: Vec<u32>,
    /// How far down its page the last paragraph ended.
    down: f64,
    /// The next paragraph begins a page.
    waits: bool,
}

impl<'s> Count<'s> {
    pub fn new(sections: &'s [Section]) -> Count<'s> {
        Count {
            sections,
            begun: vec![1],
            down: 0.0,
            waits: false,
        }
    }

    fn enter(&mut self, section: usize) {
        while self.begun.len() <= section {
            let begins = begins_a_page(self.sections, self.begun.len());
            self.begun.push(u32::from(begins));
            if begins {
                (self.down, self.waits) = (0.0, false);
            }
        }
    }

    /// Whether a paragraph or a row of this section with these breaks begins a page, as far as the
    /// file says.
    pub fn begins(&self, section: usize, breaks: Breaks) -> bool {
        let mut new = self.begun.len()..section + 1;
        self.waits || breaks.before || new.any(|at| begins_a_page(self.sections, at))
    }

    /// Adds a paragraph or a row of this section, and how high it is.
    pub fn add(&mut self, section: usize, breaks: Breaks, high: f64) {
        self.enter(section);
        let is_first = breaks.before && self.down > 0.0;
        let turns = u32::from(self.waits || is_first) + breaks.inside;
        if turns > 0 {
            self.down = 0.0;
        }
        self.down += high / f64::from(breaks.inside + 1);
        self.waits = breaks.is_last;
        let room = self.sections.get(section).map(|own| own.paper.room());
        let full = (self.down / room.unwrap_or(f64::MAX).max(1.0)).floor();
        self.down -= full * room.unwrap_or(0.0);
        if let Some(begun) = self.begun.get_mut(section) {
            *begun = begun.saturating_add(turns).saturating_add(full as u32);
        }
    }

    /// The kinds of pages each section has.
    pub fn end(mut self) -> Vec<Shown> {
        self.enter(self.sections.len().saturating_sub(1));
        let each = self.sections.iter().zip(&self.begun).enumerate();
        each.map(|(at, (section, begun))| {
            Shown::of(section, begins_a_page(self.sections, at), at == 0, *begun)
        })
        .collect()
    }
}

/// Whether a section begins on a page of its own. One that goes on where the one before it ends
/// cannot when its paper is another.
fn begins_a_page(sections: &[Section], at: usize) -> bool {
    let size = |section: &Section| (section.paper.width, section.paper.height);
    let before = at.checked_sub(1).and_then(|before| sections.get(before));
    match (before, sections.get(at)) {
        (Some(before), Some(own)) => own.begins != Begins::There || size(own) != size(before),
        _ => true,
    }
}

/// Which kinds of pages a section has, or may have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub first: bool,
    pub odd: bool,
    pub even: bool,
}

impl Shown {
    fn of(section: &Section, begins_a_page: bool, is_the_first: bool, begun: u32) -> Shown {
        let mut shown = Shown::default();
        let mut number = match (section.first_number, section.begins) {
            (Some(number), _) => Some(number),
            (None, Begins::OddPage) => Some(1),
            (None, Begins::EvenPage) => Some(2),
            (None, _) if is_the_first => Some(1),
            // It goes on from a number that is an estimate.
            _ => None,
        };
        for page in 0..begun.min(ENOUGH) {
            if page == 0 && begins_a_page && section.first_is_other {
                shown.first = true;
            } else {
                shown.odd |= number.is_none_or(|number| number % 2 == 1);
                shown.even |= number.is_none_or(|number| number % 2 == 0);
            }
            number = number.map(|number| number.wrapping_add(1));
        }
        shown
    }
}
