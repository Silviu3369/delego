//! The reader of PDF, Word and Excel files as Core and the worker use it (M10 T10.7; ADR-037, 3
//! and 11): `delego_win::reader::read_document`, in turns.
//!
//! - **Turns.** One of these reads a fixed number of files at once ([`AT_ONCE_IN_CORE`],
//!   [`AT_ONCE_IN_THE_WORKER`]), so many files given at once do not fill the computer's memory.
//!   Whoever asks waits on its own thread, never on one that serves others.
//! - **Alone.** Windows may have held much more of the computer's memory while a file was read.
//!   Another program may be why, so the file is read once more with no other reading of this
//!   data folder's Delego beside it: readings hold [`LOCK`] shared, this one alone. If it ends
//!   so again, that is no refusal of the file, which is then not remembered as refused.
//! - **Containment** that cannot be made is no refusal of the file either: nothing is read until
//!   it can be.

use delego_domain::document::{CROWDED_WORDS, refusal_words};
use delego_domain::reading::{Format, Reading, Why};
use delego_tools::documents::{NotRead, ReadsDocuments};
use delego_win::reader::{Unread, read_document};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// How many files Core reads at once: those the person adds and those its syncs read.
pub const AT_ONCE_IN_CORE: usize = 1;
/// How many files the worker reads at once, of the runs it drives together.
pub const AT_ONCE_IN_THE_WORKER: usize = 2;
/// The file in the data folder that says who reads alone. It is empty.
const LOCK: &str = "reading.lock";

type Opens = dyn Fn(Format, &[u8]) -> Result<Reading, Unread> + Send + Sync;

/// The one reader of Core, or of the worker.
pub struct Reader {
    lock: PathBuf,
    turns: Turns,
    opens: Box<Opens>,
}

impl Reader {
    /// It reads with the contained reader beside this program, and with nothing else.
    pub fn contained(data: &Path, at_once: usize) -> Arc<dyn ReadsDocuments> {
        Arc::new(Reader::opening(data, at_once, read_document))
    }

    fn opening(
        data: &Path,
        at_once: usize,
        opens: impl Fn(Format, &[u8]) -> Result<Reading, Unread> + Send + Sync + 'static,
    ) -> Reader {
        Reader {
            lock: data.join(LOCK),
            turns: Turns::new(at_once),
            opens: Box::new(opens),
        }
    }

    /// Reads beside the others, or `alone`.
    fn open(&self, format: Format, bytes: &[u8], alone: bool) -> Result<Reading, NotOpened> {
        let _held = self.hold(alone).map_err(NotOpened::NoTurn)?;
        (self.opens)(format, bytes).map_err(NotOpened::Unread)
    }

    fn hold(&self, alone: bool) -> io::Result<Held> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock)?;
        match alone {
            true => file.lock()?,
            false => file.lock_shared()?,
        }
        Ok(Held(file))
    }
}

/// The lock while a file is read.
struct Held(File);

impl Drop for Held {
    /// Windows frees the lock of a closed file only when it comes to it.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

enum NotOpened {
    Unread(Unread),
    /// The lock could not be held.
    NoTurn(io::Error),
}

impl NotOpened {
    fn crowded(&self) -> bool {
        matches!(self, NotOpened::Unread(unread) if unread.crowded)
    }

    /// As the callers are told, with what happened in Delego's log. Neither holds anything of the
    /// file or its name.
    fn said(self) -> NotRead {
        let unread = match self {
            NotOpened::Unread(unread) => unread,
            NotOpened::NoTurn(error) => {
                tracing::error!(%error, "a file's turn to be read could not be taken");
                return NotRead::Now("Delego could not take its turn to read it".to_string());
            }
        };
        if let Some(happened) = &unread.happened {
            tracing::warn!(happened = happened.as_str(), "a file was not read");
        }
        match unread.refusal.why {
            _ if unread.crowded => NotRead::Now(CROWDED_WORDS.to_string()),
            Why::NotContained => NotRead::Now(refusal_words(&unread.refusal)),
            _ => NotRead::File(unread.refusal),
        }
    }
}

impl ReadsDocuments for Reader {
    /// The reader is installed beside this program and has its version.
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn read(&self, format: Format, file: &[u8]) -> Result<Reading, NotRead> {
        let _turn = self.turns.take();
        match self.open(format, file, false) {
            Err(first) if first.crowded() => self.open(format, file, true),
            answer => answer,
        }
        .map_err(NotOpened::said)
    }
}

/// What Core reads on a thread of its runtime: a document the person adds, reads again or puts in
/// the inbox, and the inbox for a routine.
///
/// Invariants (independent review of T10.7):
/// - An update neither begins while one is read nor is one read once it began. Reading may take
///   minutes on a thread that outlives Core's answer that it stops, and the shell, which waits
///   for a short while, would give the update up half way.
/// - Only what the person asked for, or what ends within seconds, holds an update up. A sync never
///   does: it has a thread of its own that ends with Core at any moment, and its repository could
///   make it read for hours. It only begins no reading once an update began.
/// - A request sent again while it is answered is not answered twice.
#[derive(Default)]
pub struct InHand(Mutex<Documents>);

#[derive(Default)]
struct Documents {
    taken: BTreeSet<Uuid>,
    closed: bool,
}

/// Why a document is not taken now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotBegun {
    /// Core stops for an update.
    Stopping,
    /// The same request is being answered.
    Again,
}

/// A document in hand, until this is dropped.
pub struct Taking(Arc<InHand>, Uuid);

impl InHand {
    fn documents(&self) -> MutexGuard<'_, Documents> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(self: &Arc<Self>, request: Uuid) -> Result<Taking, NotBegun> {
        let mut documents = self.documents();
        if documents.closed {
            return Err(NotBegun::Stopping);
        }
        if !documents.taken.insert(request) {
            return Err(NotBegun::Again);
        }
        Ok(Taking(self.clone(), request))
    }

    /// Takes no more, if none is in hand; answers whether that is so.
    pub fn close(&self) -> bool {
        let mut documents = self.documents();
        documents.closed |= documents.taken.is_empty();
        documents.closed
    }

    /// Whether Core stops for an update.
    pub fn is_closed(&self) -> bool {
        self.documents().closed
    }

    /// Core goes on: it takes documents again.
    pub fn reopen(&self) {
        self.documents().closed = false;
    }
}

impl Drop for Taking {
    fn drop(&mut self) {
        self.0.documents().taken.remove(&self.1);
    }
}

/// So many at once; the others wait.
struct Turns {
    free: Mutex<usize>,
    freed: Condvar,
}

/// One turn, given back when it is dropped.
struct Turn<'a>(&'a Turns);

impl Turns {
    fn new(at_once: usize) -> Turns {
        Turns {
            free: Mutex::new(at_once.max(1)),
            freed: Condvar::new(),
        }
    }

    fn take(&self) -> Turn<'_> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let mut free = self
            .freed
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner);
        *free -= 1;
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.freed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::reading::{Answer, Refusal, check, said};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("delego-reading-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("folder");
        folder
    }

    fn empty() -> Reading {
        let said = said::Reading {
            text: String::new(),
            parts: Vec::new(),
            sheets: Vec::new(),
            picture_pages: Vec::new(),
            left_out: Vec::new(),
        };
        match check(Format::Word, &said::Answer::Reading(said).to_bytes()) {
            Ok(Answer::Reading(reading)) => reading,
            other => panic!("an empty file: {other:?}"),
        }
    }

    fn unread(why: Why, crowded: bool) -> Unread {
        Unread {
            refusal: Refusal { why, at: None },
            happened: Some("it held too much".to_string()),
            crowded,
        }
    }

    /// The most readings that were under way at once.
    #[derive(Default)]
    struct Most {
        now: AtomicUsize,
        most: AtomicUsize,
    }

    impl Most {
        fn during(&self, work: impl FnOnce()) {
            self.most
                .fetch_max(self.now.fetch_add(1, SeqCst) + 1, SeqCst);
            work();
            self.now.fetch_sub(1, SeqCst);
        }
    }

    #[test]
    fn so_many_files_are_read_at_once_and_the_others_wait() {
        let data = folder("turns");
        for at_once in [AT_ONCE_IN_CORE, AT_ONCE_IN_THE_WORKER] {
            let most = Arc::new(Most::default());
            let seen = most.clone();
            let reader = Reader::opening(&data, at_once, move |_, _| {
                seen.during(|| std::thread::sleep(Duration::from_millis(40)));
                Ok(empty())
            });
            std::thread::scope(|scope| {
                for _ in 0..6 {
                    scope.spawn(|| reader.read(Format::Word, b"x").expect("read"));
                }
            });
            assert_eq!(most.most.load(SeqCst), at_once);
        }
    }

    /// A reading that ended because Windows held too much is made once more, alone: also without
    /// those of the other process, which has a reader of its own.
    #[test]
    fn q30_a_crowded_reading_is_made_once_more_with_none_beside_it() {
        let data = folder("alone");
        let under_way = Arc::new(Most::default());
        let beside = under_way.clone();
        let worker = Reader::opening(&data, 2, move |_, _| {
            beside.during(|| std::thread::sleep(Duration::from_millis(20)));
            Ok(empty())
        });
        let (tries, alone) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (tried, seen) = (tries.clone(), alone.clone());
        let core = Reader::opening(&data, 1, move |_, _| {
            if tried.fetch_add(1, SeqCst) % 2 == 0 {
                return Err(unread(Why::ReaderFailed, true));
            }
            for _ in 0..10 {
                seen.fetch_add(under_way.now.load(SeqCst), SeqCst);
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(empty())
        });
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    for _ in 0..5 {
                        worker.read(Format::Word, b"x").expect("read");
                    }
                });
            }
            for _ in 0..2 {
                core.read(Format::Word, b"x").expect("read the second time");
            }
        });
        assert_eq!(tries.load(SeqCst), 4);
        assert_eq!(alone.load(SeqCst), 0, "nothing else was read meanwhile");
    }

    /// Only what the file itself is refused for is remembered as its refusal.
    #[test]
    fn q30_what_may_not_be_the_files_fault_is_no_refusal_of_it() {
        let data = folder("said");
        let answers = |why, crowded| {
            let tries = Arc::new(AtomicUsize::new(0));
            let tried = tries.clone();
            let reader = Reader::opening(&data, 1, move |_, _| {
                tried.fetch_add(1, SeqCst);
                Err(unread(why, crowded))
            });
            let said = reader.read(Format::Pdf, b"x").expect_err("not read");
            (said, tries.load(SeqCst))
        };
        assert_eq!(
            answers(Why::ReaderFailed, true),
            (NotRead::Now(CROWDED_WORDS.to_string()), 2)
        );
        let not_contained = Refusal {
            why: Why::NotContained,
            at: None,
        };
        assert_eq!(
            answers(Why::NotContained, false),
            (NotRead::Now(refusal_words(&not_contained)), 1)
        );
        for why in [Why::ReaderFailed, Why::Password] {
            let refusal = Refusal { why, at: None };
            assert_eq!(answers(why, false), (NotRead::File(refusal), 1));
        }
    }

    #[test]
    fn no_document_is_taken_while_core_stops_and_core_stops_while_none_is() {
        let in_hand = Arc::new(InHand::default());
        let (one, two) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let first = in_hand.begin(one).expect("begun");
        let second = in_hand.begin(two).expect("begun");
        assert_eq!(in_hand.begin(one).err(), Some(NotBegun::Again));
        drop(second);
        assert!(!in_hand.close(), "one is in hand");
        assert!(!in_hand.is_closed());
        drop(in_hand.begin(two).expect("so nothing was closed"));
        drop(first);
        assert!(in_hand.close());
        assert!(in_hand.is_closed());
        assert_eq!(in_hand.begin(one).err(), Some(NotBegun::Stopping));
        in_hand.reopen();
        drop(in_hand.begin(one).expect("the same request, once answered"));
    }

    #[test]
    fn a_reader_that_cannot_take_its_turn_reads_nothing() {
        let reader = Reader::opening(Path::new("Z:\\no such folder"), 1, |_, _| Ok(empty()));
        assert!(matches!(
            reader.read(Format::Pdf, b"x"),
            Err(NotRead::Now(_))
        ));
    }
}
