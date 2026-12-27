//! What a PDF shows (M10 T10.6; ADR-037, 6 to 8).
//!
//! The PDF library draws each page, and the letters it would draw are the page's text. It says
//! nothing when it repairs a file, goes without a part of it or guesses. So the file is also read
//! here, by code that repairs and guesses nothing: `frame` finds its objects and `unpack` their
//! data, `walk` goes through each page's instructions beside the library, `whole` sees that all they
//! name is as the format says, and `fonts` that a font says its letters. `letters` then takes from the library exactly the texts that were found,
//! with where they stand and whether anyone sees them, `covers` notes what is drawn over them, and
//! `lines` puts them into words.
//!
//! Where the two readings differ, the file is refused: one of them is not what a person sees.

mod accents;
mod around;
mod boxes;
mod copies;
mod covers;
mod fonts;
mod frame;
mod functions;
mod grounds;
mod known;
mod layers;
mod letters;
mod lines;
mod notes;
mod opens;
mod pictures;
mod profiles;
mod program;
mod rules;
mod shapes;
mod sight;
mod spaces;
mod spots;
mod tokens;
mod unpack;
mod veils;
mod walk;
mod whole;
mod wide;

use crate::gathered::Gathered;
use crate::{Read, refused, standing};
use delego_domain::reading::{At, LeftOut, Place, Refusal, Why, said};
use frame::File;
use grounds::Room;
use hayro_interpret::hayro_syntax::content::TypedIter;
use hayro_interpret::hayro_syntax::page;
use hayro_interpret::kurbo::{Affine, Rect};
use hayro_interpret::{
    Context, InterpreterCache, InterpreterSettings, InterpreterWarning, RenderContent, interpret,
    interpret_page,
};
use letters::Sheet;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokens::damaged;
use walk::Walk;

/// The furthest that anything of a page may be from where its places are counted, in points: some
/// hundred metres. Beyond it the library's places are not exact, and in the end there are none.
const FURTHEST: f64 = 1_000_000.0;

/// Text that is there, and that nobody can be sure of.
fn unreadable() -> Refusal {
    refused(Why::UnreadableText)
}

pub fn read(bytes: &[u8]) -> Read<said::Reading> {
    if !bytes.starts_with(b"%PDF-") {
        return Err(refused(Why::NotItsFormat));
    }
    let file = File::open(bytes)?;
    if !file.trailer().get(b"Encrypt").is_nothing() {
        // Nothing in it can be read without the library, which says whether it needs a password.
        file.library()?;
    }
    let mut gathered = Gathered::default();
    gathered.leave_out(LeftOut::EmbeddedFile, file.look_up_all()?);
    let catalog = file.get(file.trailer(), "Root")?;
    let catalog = catalog.dict().ok_or_else(damaged)?;
    let pages = walk::pages(&file, catalog)?;
    let mut walk = Walk::new(&file, catalog)?;
    let library = Library {
        seed: sight::chance(),
        ..Library::default()
    };
    let mut has_text = false;
    for ((page, theirs), number) in pages.iter().zip(file.library()?.pages().iter()).zip(1..) {
        let read = library.page(&file, &mut walk, page, theirs);
        let read = read.map_err(|refusal| standing(refusal, At::Page(number)))?;
        gathered.leave_out(LeftOut::Picture, read.pictures);
        gathered.leave_out(LeftOut::HiddenText, read.hidden);
        gathered.leave_out(LeftOut::Comment, read.comments);
        has_text |= !read.parts.is_empty();
        if read.parts.is_empty() && read.shows_something {
            gathered.picture_pages.push(number);
        }
        for (text, looks) in read.parts {
            gathered.add(&text, Place::Page(number), looks.marks())?;
        }
        file.forget();
    }
    match has_text {
        true => Ok(gathered.reading()),
        false => Err(refused(Why::Scanned)),
    }
}

/// What one page shows, and what of it is not read.
struct Shown {
    parts: Vec<(String, crate::seen::Looks)>,
    hidden: usize,
    comments: usize,
    pictures: usize,
    shows_something: bool,
}

/// What the library keeps from one page to the next.
#[derive(Default)]
struct Library<'f> {
    cache: InterpreterCache<'f>,
    /// Whether it drew letters in shapes of another font than theirs.
    has_failed: Arc<AtomicBool>,
    /// Chance, which nobody who writes a file can know.
    seed: u64,
    room: RefCell<Room>,
}

impl<'f> Library<'f> {
    /// How the library is to draw some of a page.
    fn context(&self, theirs: &page::Page<'f>, bounds: Rect, what: RenderContent) -> Context<'f> {
        let has_failed = self.has_failed.clone();
        let settings = InterpreterSettings {
            render_content: what,
            warning_sink: Arc::new(move |warning| {
                if matches!(warning, InterpreterWarning::UnsupportedFont) {
                    has_failed.store(true, Ordering::Relaxed);
                }
            }),
            ..InterpreterSettings::default()
        };
        Context::new(
            Affine::IDENTITY,
            bounds,
            &self.cache,
            theirs.xref(),
            settings,
        )
    }

    fn page(
        &self,
        file: &'f File,
        walk: &mut Walk<'f, '_>,
        page: &walk::Page<'f>,
        theirs: &page::Page<'f>,
    ) -> Read<Shown> {
        let (content, shows) = walk.content(page)?;
        if !shows.is_empty() && takes_away(file, page)? {
            return Err(unreadable());
        }
        let bounds = bounds_of(theirs)?;
        let boxes = walk.boxes.clone();
        let mut sheet = Sheet::new(shows, boxes, bounds, self.seed, self.room.take());
        let mut context = self.context(theirs, bounds, RenderContent::PAGE);
        interpret(
            TypedIter::new(&content),
            theirs.resources(),
            &mut context,
            &mut sheet,
        );
        let (notes, shows) = walk.notes(page)?;
        let of_page = sheet.go_on(shows)?;
        if sheet.is_seen_below(&notes.drawn_by_some)? {
            return Err(unreadable());
        }
        let mut context = self.context(theirs, bounds, RenderContent::ANNOTATIONS);
        interpret_page(theirs, &mut context, &mut sheet);
        if sheet.stands_below(&notes.drawn_by_some, of_page)? {
            return Err(unreadable());
        }
        for drawing in &notes.drawn_by_program {
            sheet.drawn_by_program(drawing)?;
        }
        let (drawn, room) = sheet.drawn()?;
        self.room.replace(room);
        if self.has_failed.load(Ordering::Relaxed) {
            return Err(unreadable());
        }
        let written = lines::written(&drawn.letters, &drawn.rules, page.unit(file)?)?;
        Ok(Shown {
            parts: written.parts,
            hidden: written.hidden,
            comments: notes.comments,
            pictures: drawn.pictures,
            shows_something: drawn.shows_something,
        })
    }
}

/// Whether each thing on a page takes away what is drawn below it.
fn takes_away(file: &File, page: &walk::Page) -> Read<bool> {
    let group = layers::part_of(file, &page.own, "Group")?;
    Ok(matches!(file.get(&group, "K")?, tokens::Value::Truth(true)))
}

/// The part of the page that is seen.
fn bounds_of(page: &page::Page) -> Read<Rect> {
    let bounds = page.intersected_crop_box();
    let ends = [bounds.x0, bounds.y0, bounds.x1, bounds.y1];
    match ends.iter().all(|end| end.abs() <= FURTHEST) {
        true => Ok(Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1).abs()),
        false => Err(refused(Why::TooLarge)),
    }
}
