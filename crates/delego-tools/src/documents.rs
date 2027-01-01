//! The documents Delego takes: which files, how large, and the one way in of a file the person
//! adds or puts in the inbox (M10 T10.7; ADR-037, 9 to 11). A source that syncs uses the same
//! types, limits and reader; the ledger writes its files.
//!
//! Invariants protected here:
//! - A file becomes a version of a document only as UTF-8 text or with a whole reading. Any
//!   other is refused before anything of it is stored, so no version stands that nobody can
//!   read, in the place of one that could be.
//! - A PDF, Word or Excel file is opened only by [`ReadsDocuments`], which in Delego is the
//!   reader closed in by Windows (`delego-win`).
//! - The same bytes are read once by one version of the reader: again they take the reading
//!   already kept, which passes the same check as the reader's own answer.

use crate::dispatcher::hex;
use delego_artifacts::store::{
    ContentStore, Kind, NewSource, SourceRecord, StoreError, find_file, ingest_read_source,
    ingest_source, source_record,
};
use delego_domain::document::{LeftUnread, Way, refusal_words};
use delego_domain::reading::{Answer, Format, MAX_FILE, Reading, Refusal, Why, check};
use delego_domain::{DataClass, EventId, SourceId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{LedgerError, append_workspace_event};
use delego_retrieval::{RetrievalError, index_source, passages_of_reading};
use delego_storage::documents::{
    NewPassage, NewReading, ReadAgain, current_document, kept_reading, latest_version, reading_of,
    record_passages, record_read_again,
};
use delego_storage::rusqlite::{Connection, params};
use delego_storage::{Database, StorageError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

/// The largest text the person may add.
pub const TEXT_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// The largest text taken from the inbox or a source. A PDF, Word or Excel file may have
/// [`MAX_FILE`] bytes wherever it comes from.
pub const OUTSIDE_TEXT_MAX_BYTES: u64 = 1024 * 1024;
/// The files taken, by the end of their names, to stand after "only" or "a file".
pub const ENDINGS: &str = ".md, .txt, .csv, .json, .pdf, .docx and .xlsx";

/// A kind of document Delego takes, by the end of its file's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentType {
    /// Text as it is, with its media type.
    Text(&'static str),
    /// A file the reader opens.
    File(Format),
}

impl DocumentType {
    pub fn of(name: &str) -> Option<DocumentType> {
        let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match ending.as_str() {
            "md" | "markdown" => DocumentType::Text("text/markdown"),
            "txt" => DocumentType::Text("text/plain"),
            "csv" => DocumentType::Text("text/csv"),
            "json" => DocumentType::Text("application/json"),
            "pdf" => DocumentType::File(Format::Pdf),
            "docx" => DocumentType::File(Format::Word),
            "xlsx" => DocumentType::File(Format::Excel),
            _ => return None,
        })
    }

    pub fn media_type(self) -> &'static str {
        match self {
            DocumentType::Text(media_type) => media_type,
            DocumentType::File(Format::Pdf) => "application/pdf",
            DocumentType::File(Format::Word) => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            }
            DocumentType::File(Format::Excel) => {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            }
        }
    }

    /// The most bytes of one that came this way.
    pub fn most(self, way: Way) -> u64 {
        match (self, way) {
            (DocumentType::File(_), _) => MAX_FILE as u64,
            (DocumentType::Text(_), Way::Added) => TEXT_MAX_BYTES,
            (DocumentType::Text(_), Way::Inbox | Way::Synced) => OUTSIDE_TEXT_MAX_BYTES,
        }
    }
}

/// What opens a PDF, Word or Excel file.
pub trait ReadsDocuments: Send + Sync {
    /// The reader's version, which each reading is kept with.
    fn version(&self) -> &str;

    /// Reads a file. It blocks while it waits for its turn and reads: a minute or more.
    fn read(&self, format: Format, file: &[u8]) -> Result<Reading, NotRead>;
}

/// Why there is no reading of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotRead {
    /// The file is refused. The same reader refuses it again.
    File(Refusal),
    /// It was not read this time, for a reason that may not be the file: another time it may be.
    Now(String),
}

impl fmt::Display for NotRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotRead::File(refusal) => write!(f, "{}", refusal_words(refusal)),
            NotRead::Now(words) => write!(f, "{words}"),
        }
    }
}

/// Why a document was not taken, in words the person reads.
#[derive(Debug)]
pub enum NotTaken {
    /// By its name, it is no file Delego takes.
    Ending,
    NotText,
    NotRead(NotRead),
    Store(StoreError),
}

impl fmt::Display for NotTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotTaken::Ending => write!(f, "only {ENDINGS} files are read"),
            NotTaken::NotText => write!(f, "the file is not UTF-8 text"),
            NotTaken::NotRead(why) => write!(f, "the file was not read: {why}"),
            NotTaken::Store(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for NotTaken {}

impl From<NotRead> for NotTaken {
    fn from(error: NotRead) -> Self {
        NotTaken::NotRead(error)
    }
}

impl From<StoreError> for NotTaken {
    fn from(error: StoreError) -> Self {
        NotTaken::Store(error)
    }
}

impl From<StorageError> for NotTaken {
    fn from(error: StorageError) -> Self {
        NotTaken::Store(StoreError::Storage(error))
    }
}

impl From<LedgerError> for NotTaken {
    fn from(error: LedgerError) -> Self {
        match error {
            LedgerError::Storage(error) => error.into(),
            other => NotTaken::Store(StoreError::Corrupt(other.to_string())),
        }
    }
}

impl From<RetrievalError> for NotTaken {
    fn from(error: RetrievalError) -> Self {
        match error {
            RetrievalError::Storage(error) => error.into(),
        }
    }
}

/// What the documents' files are read with and kept in.
#[derive(Clone, Copy)]
pub struct Documents<'a> {
    pub reads: &'a dyn ReadsDocuments,
    pub store: &'a ContentStore,
    pub database: &'a Database,
    pub workspace: WorkspaceId,
}

/// A file in a folder: what the person added, or a file of the inbox.
#[derive(Clone, Copy, Debug)]
pub struct DocumentFile<'a> {
    pub folder: &'a Path,
    /// Its name inside the folder, checked by the path rules.
    pub name: &'a str,
    pub way: Way,
    pub data_class: DataClass,
}

/// A document that was taken, or the version it already had.
#[derive(Clone, Debug)]
pub struct Taken {
    pub source: SourceRecord,
    /// What of its file was read. `None` for a text.
    pub reading: Option<NewReading>,
    pub passages: usize,
}

impl Taken {
    /// What the record says of it.
    pub fn recorded(&self) -> Value {
        recorded(&self.source, self.reading.as_ref(), self.passages)
    }
}

fn recorded(source: &SourceRecord, reading: Option<&NewReading>, passages: usize) -> Value {
    let mut payload = json!({
        "source_id": source.id,
        "origin": source.origin,
        "version": source.version,
        "data_class": source.data_class.as_str(),
        "passages": passages,
        "sha256": hex(&source.sha256),
    });
    if let Some(reading) = reading {
        payload["reading"] = json!({
            "format": reading.format.as_str(),
            "reader": reading.reader,
            "sha256": hex(&reading.sha256),
        });
    }
    payload
}

impl Documents<'_> {
    /// Takes a file as a version of its document: text as it is, another file with its reading.
    /// The same file again answers the version it has, and is not read again.
    pub fn take(&self, file: DocumentFile<'_>, now: Timestamp) -> Result<Taken, NotTaken> {
        let kind = DocumentType::of(file.name).ok_or(NotTaken::Ending)?;
        let found = find_file(file.folder, file.name, kind.most(file.way))?;
        let new = NewSource {
            workspace: self.workspace,
            origin: found.origin,
            media_type: kind.media_type().to_string(),
            way: file.way,
            data_class: file.data_class,
        };
        match kind {
            DocumentType::Text(_) => self.take_text(new, &found.bytes, now),
            DocumentType::File(format) => self.take_file(format, new, &found.bytes, now),
        }
    }

    fn take_text(&self, new: NewSource, bytes: &[u8], now: Timestamp) -> Result<Taken, NotTaken> {
        let text = std::str::from_utf8(bytes).map_err(|_| NotTaken::NotText)?;
        let source = ingest_source(self.store, self.database, new, bytes, now)?;
        let passages = index_source(self.database, &source.id, text)?;
        Ok(Taken {
            source,
            reading: None,
            passages,
        })
    }

    fn take_file(
        &self,
        format: Format,
        new: NewSource,
        bytes: &[u8],
        now: Timestamp,
    ) -> Result<Taken, NotTaken> {
        let sha256: [u8; 32] = Sha256::digest(bytes).into();
        let connection = self.database.reader()?;
        let latest = latest_version(&connection, self.workspace, &new.origin)?;
        let source = match latest {
            Some((stored, same)) if same == sha256 => source_record(stored, new.origin, sha256)?,
            _ => {
                drop(connection);
                let read = self.read(format, bytes)?;
                ingest_read_source(self.store, self.database, new, bytes, read, now)?
            }
        };
        self.taken(source)
    }

    /// Reads the original of a document again, with the reader there is now: its latest version,
    /// and whether this made it, as it does when the original reads differently. `None` when
    /// `source_id` is not the latest version of a document that was read and is not removed.
    /// A version made and its event `document.read_again` are one transaction: asked again after
    /// a crash between them, nothing would differ and nothing be recorded (independent review of
    /// T10.7).
    pub fn take_again(
        &self,
        source_id: &str,
        now: Timestamp,
    ) -> Result<Option<(Taken, bool)>, NotTaken> {
        let (original, kept) = {
            let connection = self.database.reader()?;
            (
                current_document(&connection, self.workspace, source_id)?,
                kept_reading(&connection, source_id)?,
            )
        };
        let (Some((origin, sha256)), Some(kept)) = (original, kept) else {
            return Ok(None);
        };
        let bytes = self.store.read(Kind::Source, &sha256)?;
        let (reading, passages) = self.read_anew(kept.format, &bytes)?;
        let again = ReadAgain {
            id: SourceId::new(&mut SystemIds),
            workspace: self.workspace,
            document: source_id.to_string(),
            reading,
            at: now,
        };
        let (workspace, from) = (self.workspace, origin.clone());
        let stored = self.database.writer().transact(move |tx| {
            // It may have been removed, or have a newer version, since it was asked for.
            if current_document(tx, again.workspace, &again.document)?.is_none() {
                return Ok(None);
            }
            let stored = record_read_again(tx, &again)?;
            if let Some(made) = stored.as_ref().filter(|stored| stored.made) {
                let count = record_passages(tx, &made.id, &passages)?;
                let source = source_record(made.clone(), from, sha256)?;
                let payload = recorded(&source, Some(&again.reading), count);
                let event = EventId::new(&mut SystemIds);
                append_workspace_event(tx, workspace, "document.read_again", &payload, event, now)?;
            }
            Ok::<_, NotTaken>(stored)
        })?;
        let Some(stored) = stored else {
            return Ok(None);
        };
        let made = stored.made;
        let taken = self.taken(source_record(stored, origin, sha256)?)?;
        Ok(Some((taken, made)))
    }

    fn taken(&self, source: SourceRecord) -> Result<Taken, NotTaken> {
        let connection = self.database.reader()?;
        let passages = passages_in(&connection, &source.id)?;
        let reading = kept_reading(&connection, &source.id)?;
        Ok(Taken {
            source,
            reading,
            passages,
        })
    }

    /// The bytes of a file [`Self::take`] would take as one that came this way. Nothing is kept:
    /// only such a file is put in the inbox, where a run takes it.
    pub fn look(&self, folder: &Path, name: &str, way: Way) -> Result<Vec<u8>, NotTaken> {
        let kind = DocumentType::of(name).ok_or(NotTaken::Ending)?;
        let bytes = find_file(folder, name, kind.most(way))?.bytes;
        match kind {
            DocumentType::Text(_) => {
                std::str::from_utf8(&bytes).map_err(|_| NotTaken::NotText)?;
            }
            DocumentType::File(format) => {
                if self.already_read(format, &bytes)?.is_none() {
                    self.opened(format, &bytes)?;
                }
            }
        }
        Ok(bytes)
    }

    /// What the reader answers of these bytes, ready to be recorded: its content is in the store.
    /// The reading this version of the reader already made of them is taken instead.
    pub fn read(
        &self,
        format: Format,
        bytes: &[u8],
    ) -> Result<(NewReading, Vec<NewPassage>), NotTaken> {
        match self.already_read(format, bytes)? {
            Some(read) => Ok(read),
            None => self.read_anew(format, bytes),
        }
    }

    fn already_read(
        &self,
        format: Format,
        bytes: &[u8],
    ) -> Result<Option<(NewReading, Vec<NewPassage>)>, NotTaken> {
        let sha256: [u8; 32] = Sha256::digest(bytes).into();
        let kept = {
            let connection = self.database.reader()?;
            let version = self.reads.version();
            reading_of(&connection, self.workspace, &sha256, format, version)?
        };
        Ok(kept.and_then(|kept| {
            let passages = passages_of_reading(&self.kept(&kept)?)?;
            Some((kept, passages))
        }))
    }

    fn opened(&self, format: Format, bytes: &[u8]) -> Result<(Reading, Vec<NewPassage>), NotRead> {
        let reading = self.reads.read(format, bytes)?;
        let passages = passages_of_reading(&reading).ok_or(NotRead::File(Refusal {
            why: Why::TooLarge,
            at: None,
        }))?;
        Ok((reading, passages))
    }

    /// What the reader answers of these bytes now.
    pub fn read_anew(
        &self,
        format: Format,
        bytes: &[u8],
    ) -> Result<(NewReading, Vec<NewPassage>), NotTaken> {
        let (reading, passages) = self.opened(format, bytes)?;
        let content = self
            .store
            .store(Kind::Reading, &reading.to_bytes(), "application/json")?;
        let reading = NewReading {
            sha256: content.sha256,
            size: content.size,
            format,
            reader: self.reads.version().to_string(),
            unread: LeftUnread::of(&reading),
        };
        Ok((reading, passages))
    }

    /// A kept reading, checked as the reader's answer is. `None` when it is not whole any more:
    /// the file is then read again.
    fn kept(&self, kept: &NewReading) -> Option<Reading> {
        let bytes = self.store.read(Kind::Reading, &kept.sha256).ok()?;
        match check(kept.format, &bytes) {
            Ok(Answer::Reading(reading)) => Some(reading),
            _ => None,
        }
    }
}

fn passages_in(connection: &Connection, source_id: &str) -> Result<usize, StorageError> {
    let passages: i64 = connection.query_row(
        "SELECT count(*) FROM passages WHERE source_id = ?1",
        params![source_id],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(passages).unwrap_or(0))
}
