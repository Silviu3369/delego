//! A reader of files for this crate's tests, in place of the program: no file of any format, only
//! the trait's answers.

use delego_domain::reading::{
    Answer, Format, LeftOut, Mark, Place, Reading, Refusal, Why, check, said,
};
use delego_tools::documents::{NotRead, ReadsDocuments};
use std::sync::Mutex;
use std::time::Duration;

/// How long a file that begins with `~` takes to read.
pub const SLOW: Duration = Duration::from_millis(1_500);

/// Reads `<page>\x0c<page>`, a page that begins with `-` as white; refuses what begins with `!`,
/// and for now what begins with `?`.
#[derive(Default)]
pub struct Pages {
    pub version: String,
    /// As a later version of a reader may: every letter large.
    pub another_way: bool,
    /// Every file, as one that needs a password.
    pub refuses: bool,
    /// What it was asked to read, in order.
    pub read: Mutex<Vec<Format>>,
}

impl ReadsDocuments for Pages {
    fn version(&self) -> &str {
        &self.version
    }

    fn read(&self, format: Format, file: &[u8]) -> Result<Reading, NotRead> {
        self.read.lock().expect("lock").push(format);
        let text = std::str::from_utf8(file).expect("this test's file");
        let text = &match self.another_way {
            true => text.to_uppercase(),
            false => text.to_string(),
        };
        if self.refuses || text.starts_with('!') {
            return Err(NotRead::File(Refusal {
                why: Why::Password,
                at: None,
            }));
        }
        if let Some(words) = text.strip_prefix('?') {
            return Err(NotRead::Now(words.to_string()));
        }
        if text.starts_with('~') {
            std::thread::sleep(SLOW);
        }
        let parts = text.split('\x0c').filter(|page| !page.is_empty());
        let said = said::Reading {
            text: parts.clone().collect(),
            parts: parts
                .zip(1..)
                .map(|(page, n)| {
                    let length = u32::try_from(page.len()).expect("a length");
                    let marks = match page.starts_with('-') {
                        true => vec![Mark::White],
                        false => Vec::new(),
                    };
                    said::Part(length, Place::Page(n), marks)
                })
                .collect(),
            sheets: Vec::new(),
            picture_pages: Vec::new(),
            left_out: vec![(LeftOut::Comment, 2)],
        };
        match check(Format::Pdf, &said::Answer::Reading(said).to_bytes()).expect("sound") {
            Answer::Reading(reading) => Ok(reading),
            Answer::Refused(_) => unreachable!("it was given a reading"),
        }
    }
}
