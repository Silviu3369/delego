//! A reading as it is put together: its text, the place of each part, and what was left out.

use crate::{Read, refused};
use delego_domain::reading::{LeftOut, MAX_ROWS, MAX_TEXT, Mark, Place, Why, said};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Gathered {
    text: String,
    parts: Vec<said::Part>,
    pub sheets: Vec<String>,
    /// The pages that show something, but no words.
    pub picture_pages: Vec<u32>,
    left_out: BTreeMap<LeftOut, u32>,
    /// How much of the file was read ahead, in bytes.
    ahead: u64,
}

/// The most that is read ahead of a file: some seconds.
const MAX_AHEAD: u64 = 250_000_000;

impl Gathered {
    /// Adds a part. It is refused as soon as the reading is above a limit, before the text that
    /// would take it there is kept.
    pub fn add(&mut self, text: &str, place: Place, marks: Vec<Mark>) -> Read<()> {
        let above =
            self.text.len() + text.len() > MAX_TEXT || self.parts.len() >= MAX_ROWS as usize;
        if above {
            return Err(refused(Why::TooLarge));
        }
        self.text.push_str(text);
        let bytes = u32::try_from(text.len()).map_err(|_| refused(Why::TooLarge))?;
        self.parts.push(said::Part(bytes, place, marks));
        Ok(())
    }

    /// Counts what was read ahead, to be read again.
    pub fn read_ahead(&mut self, bytes: u64) -> Read<()> {
        self.ahead += bytes;
        match self.ahead > MAX_AHEAD {
            true => Err(refused(Why::TooLarge)),
            false => Ok(()),
        }
    }

    /// How much text may still be added.
    pub fn room(&self) -> usize {
        MAX_TEXT - self.text.len()
    }

    pub fn leave_out(&mut self, kind: LeftOut, count: usize) {
        if count > 0 {
            let count = u32::try_from(count).unwrap_or(u32::MAX);
            let so_far = self.left_out.entry(kind).or_default();
            *so_far = so_far.saturating_add(count);
        }
    }

    /// The whole of it.
    pub fn reading(self) -> said::Reading {
        said::Reading {
            text: self.text,
            parts: self.parts,
            sheets: self.sheets,
            picture_pages: self.picture_pages,
            left_out: self.left_out.into_iter().collect(),
        }
    }
}

/// One when something is so, to count with.
pub fn one_of(is_so: bool) -> usize {
    usize::from(is_so)
}
