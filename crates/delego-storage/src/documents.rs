//! The rows of a document version: `sources`, its passages, and whether the document is removed
//! (M9 T9.5).
//!
//! Three crates write or read them: `delego-artifacts` for a file the person adds, with
//! `delego-retrieval` for its passages, and `delego-ledger` for a file a sync reads, whose
//! version, passages and event are one transaction (ADR-036, 9). The statements live here once,
//! so the index never holds other words than the passages and a removed document is the same
//! thing to every reader.
//!
//! Since M10 T10.7 a version may rest on a reading of its file (ADR-037, 9). Invariants:
//! - A version that was read is made together with the row of its reading, never without it.
//! - Whether a version is untrusted follows from how it came and whether it was read
//!   ([`Way::untrusted`]); no caller says it.

use crate::StorageError;
use delego_domain::document::{LeftUnread, PassagePlace, Way};
use delego_domain::reading::{Format, Mark};
use delego_domain::{DataClass, SourceId, Timestamp, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

/// What a reader answered of a file, its content already in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewReading {
    /// Of the reading as it is kept.
    pub sha256: [u8; 32],
    pub size: u64,
    pub format: Format,
    /// The version of the reader that read the file.
    pub reader: String,
    pub unread: LeftUnread,
}

/// A passage of a version's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewPassage {
    pub text: String,
    /// Where it stands in the file it was read from. A text has no place.
    pub place: Option<PassagePlace>,
    pub marks: Vec<Mark>,
    /// The whole words of those its lines cut: the search finds them, nobody is shown them.
    pub whole_words: Vec<String>,
}

impl From<String> for NewPassage {
    fn from(text: String) -> NewPassage {
        NewPassage {
            text,
            ..NewPassage::default()
        }
    }
}

/// A document version to store, its content already in place.
#[derive(Clone, Debug)]
pub struct NewVersion {
    /// The id it gets if it is a new version.
    pub id: SourceId,
    pub workspace: WorkspaceId,
    /// Where it came from: `file:<path>`, or `sync:<source id>/<path in its folder>`.
    pub origin: String,
    pub sha256: [u8; 32],
    pub size: u64,
    pub media_type: String,
    pub way: Way,
    pub data_class: DataClass,
    pub added_at: Timestamp,
    /// The reading its passages are from, for a file that was read.
    pub reading: Option<NewReading>,
}

/// A document's latest version, read once more.
#[derive(Clone, Debug)]
pub struct ReadAgain {
    /// The id it gets if it is a new version.
    pub id: SourceId,
    pub workspace: WorkspaceId,
    /// The version whose original was read.
    pub document: String,
    pub reading: NewReading,
    pub at: Timestamp,
}

/// A document's latest version as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredVersion {
    pub id: String,
    pub version: u32,
    pub media_type: String,
    pub size: i64,
    pub taint: bool,
    /// As stored; the caller reads it.
    pub data_class: String,
    /// Whether this call made it: false when the latest version holds the same bytes.
    pub made: bool,
}

/// A version as it stands, from `id, version, media_type, size, taint, data_class`.
fn stored_version(row: &Row<'_>) -> rusqlite::Result<StoredVersion> {
    Ok(StoredVersion {
        id: row.get(0)?,
        version: row.get(1)?,
        media_type: row.get(2)?,
        size: row.get(3)?,
        taint: row.get::<_, i64>(4)? == 1,
        data_class: row.get(5)?,
        made: false,
    })
}

/// The latest version of a document, with the SHA-256 of its bytes.
pub fn latest_version(
    connection: &Connection,
    workspace: WorkspaceId,
    origin: &str,
) -> Result<Option<(StoredVersion, [u8; 32])>, StorageError> {
    Ok(connection
        .query_row(
            "SELECT id, version, media_type, size, taint, data_class, sha256 FROM sources
             WHERE workspace_id = ?1 AND origin = ?2 ORDER BY version DESC LIMIT 1",
            params![workspace.to_string(), origin],
            |row| Ok((stored_version(row)?, row.get(6)?)),
        )
        .optional()?)
}

/// Records a version of a document, unless its latest version holds the same bytes: then that
/// version is answered as it is, also when another reader read them now (ADR-037, 9: a newer
/// reader changes nothing already read).
pub fn record_version(
    tx: &Transaction<'_>,
    new: &NewVersion,
) -> Result<StoredVersion, StorageError> {
    let version = match latest_version(tx, new.workspace, &new.origin)? {
        Some((stored, sha256)) if sha256 == new.sha256 => return Ok(stored),
        Some((stored, _)) => stored.version + 1,
        None => 1,
    };
    let made = StoredVersion {
        id: new.id.to_string(),
        version,
        media_type: new.media_type.clone(),
        size: i64::try_from(new.size).unwrap_or(i64::MAX),
        taint: new.way.untrusted(new.reading.is_some()),
        data_class: new.data_class.as_str().to_string(),
        made: true,
    };
    tx.execute(
        "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                              taint, fetched_at, data_class, way)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            made.id,
            new.workspace.to_string(),
            new.origin,
            made.version,
            new.sha256.to_vec(),
            made.media_type,
            made.size,
            i64::from(made.taint),
            new.added_at.unix_millis(),
            made.data_class,
            new.way.as_str(),
        ],
    )?;
    if let Some(reading) = &new.reading {
        insert_reading(tx, &made.id, reading)?;
    }
    Ok(made)
}

fn insert_reading(
    tx: &Transaction<'_>,
    source_id: &str,
    reading: &NewReading,
) -> Result<(), StorageError> {
    tx.execute(
        "INSERT INTO readings (source_id, sha256, size, format, reader, unread_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            source_id,
            reading.sha256.to_vec(),
            i64::try_from(reading.size).unwrap_or(i64::MAX),
            reading.format.as_str(),
            reading.reader,
            reading.unread.to_json(),
        ],
    )?;
    Ok(())
}

/// Where the document whose latest version is `source_id` came from, and the hash of its
/// original. `None` for an older version, a removed document, or another workspace's.
pub fn current_document(
    connection: &Connection,
    workspace: WorkspaceId,
    source_id: &str,
) -> Result<Option<(String, [u8; 32])>, StorageError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT s.origin, s.sha256 FROM sources s
                 WHERE s.id = ?1 AND s.workspace_id = ?2 AND {NOT_REMOVED}
                   AND s.version = (SELECT MAX(t.version) FROM sources t
                                    WHERE t.workspace_id = s.workspace_id
                                      AND t.origin = s.origin)"
            ),
            params![source_id, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Records what reading a document's original again gave (ADR-037, 9): a new version when the
/// reading differs, else the version as it is. `None` when `document` is not the latest version
/// of a document of the workspace, or was never read.
pub fn record_read_again(
    tx: &Transaction<'_>,
    again: &ReadAgain,
) -> Result<Option<StoredVersion>, StorageError> {
    let Some(kept) = kept_reading(tx, &again.document)? else {
        return Ok(None);
    };
    let latest = tx
        .query_row(
            "SELECT s.id, s.version, s.media_type, s.size, s.taint, s.data_class
             FROM sources s WHERE s.id = ?1 AND s.workspace_id = ?2
               AND s.version = (SELECT MAX(t.version) FROM sources t
                                WHERE t.workspace_id = s.workspace_id AND t.origin = s.origin)",
            params![again.document, again.workspace.to_string()],
            stored_version,
        )
        .optional()?;
    let Some(latest) = latest else {
        return Ok(None);
    };
    if kept.sha256 == again.reading.sha256 {
        return Ok(Some(latest));
    }
    let made = StoredVersion {
        id: again.id.to_string(),
        version: latest.version + 1,
        made: true,
        ..latest
    };
    tx.execute(
        "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                              taint, fetched_at, data_class, way)
         SELECT ?2, workspace_id, origin, ?3, sha256, media_type, size, taint, ?4, data_class, way
         FROM sources WHERE id = ?1",
        params![
            again.document,
            made.id,
            made.version,
            again.at.unix_millis()
        ],
    )?;
    insert_reading(tx, &made.id, &again.reading)?;
    Ok(Some(made))
}

const READING: &str = "r.sha256, r.size, r.format, r.reader, r.unread_json";

/// The reading version `source_id` rests on. `None` for a text.
pub fn kept_reading(
    connection: &Connection,
    source_id: &str,
) -> Result<Option<NewReading>, StorageError> {
    Ok(connection
        .query_row(
            &format!("SELECT {READING} FROM readings r WHERE r.source_id = ?1"),
            params![source_id],
            reading_row,
        )
        .optional()?)
}

/// What version `reader` of the reader answered of these bytes before, for any document of the
/// workspace: the same bytes are not read twice (ADR-037, 9).
pub fn reading_of(
    connection: &Connection,
    workspace: WorkspaceId,
    sha256: &[u8; 32],
    format: Format,
    reader: &str,
) -> Result<Option<NewReading>, StorageError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {READING} FROM sources s JOIN readings r ON r.source_id = s.id
                 WHERE s.workspace_id = ?1 AND s.sha256 = ?2 AND r.format = ?3 AND r.reader = ?4
                 ORDER BY s.rowid LIMIT 1"
            ),
            params![
                workspace.to_string(),
                sha256.to_vec(),
                format.as_str(),
                reader
            ],
            reading_row,
        )
        .optional()?)
}

/// A stored value that is not what the schema promises is an error, never read as another.
fn promised<T>(value: Option<T>, column: usize, what: &str) -> rusqlite::Result<T> {
    value.ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(column, what.to_string(), rusqlite::types::Type::Text)
    })
}

fn reading_row(row: &Row<'_>) -> rusqlite::Result<NewReading> {
    let format: String = row.get(2)?;
    let unread: String = row.get(4)?;
    Ok(NewReading {
        sha256: row.get(0)?,
        size: row.get::<_, i64>(1)?.unsigned_abs(),
        format: promised(Format::parse(&format), 2, "format")?,
        reader: row.get(3)?,
        unread: promised(LeftUnread::from_json(&unread), 4, "unread_json")?,
    })
}

/// The place and the marks of a passage, from columns `place_json` and `marks`, the first of
/// them at `column`.
pub fn passage_place(
    row: &Row<'_>,
    column: usize,
) -> rusqlite::Result<(Option<PassagePlace>, Vec<Mark>)> {
    let place: Option<String> = row.get(column)?;
    let marks: Option<String> = row.get(column + 1)?;
    let place = place
        .map(|kept| promised(PassagePlace::from_json(&kept), column, "place_json"))
        .transpose()?;
    let marks = Mark::of_letters(&marks.unwrap_or_default());
    Ok((place, promised(marks, column + 1, "marks")?))
}

/// Writes and indexes the passages of a document version, once: again it does nothing. Answers
/// how many the version has.
pub fn record_passages(
    tx: &Transaction<'_>,
    source_id: &str,
    passages: &[NewPassage],
) -> Result<usize, StorageError> {
    let existing: i64 = tx.query_row(
        "SELECT COUNT(*) FROM passages WHERE source_id = ?1",
        params![source_id],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Ok(usize::try_from(existing).unwrap_or(usize::MAX));
    }
    // Prepared once: a long document has tens of thousands of passages.
    let mut passage_row = tx.prepare(
        "INSERT INTO passages (source_id, ordinal, text, place_json, marks, whole_words)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut index_row =
        tx.prepare("INSERT INTO passages_fts (rowid, text, whole_words) VALUES (?1, ?2, ?3)")?;
    let some = |text: String| (!text.is_empty()).then_some(text);
    for (ordinal, passage) in passages.iter().enumerate() {
        let place = passage.place.as_ref().map(PassagePlace::to_json);
        let marks = some(Mark::to_letters(&passage.marks));
        let whole_words = some(passage.whole_words.join(" "));
        passage_row.execute(params![
            source_id,
            ordinal as i64,
            passage.text,
            place,
            marks,
            whole_words
        ])?;
        let id = tx.last_insert_rowid();
        index_row.execute(params![id, passage.text, whole_words])?;
    }
    Ok(passages.len())
}

/// The SQL condition that the document of version `s` is not removed (ADR-036, 7).
pub const NOT_REMOVED: &str = "NOT EXISTS (SELECT 1 FROM document_removals gone \
     WHERE gone.workspace_id = s.workspace_id AND gone.origin = s.origin \
       AND gone.returned_at IS NULL)";

/// Whether the document of version `source_id` is removed now (ADR-036, 7). False for a version
/// that does not exist: the caller checks that it does.
pub fn is_removed(connection: &Connection, source_id: &str) -> Result<bool, StorageError> {
    let kept: Option<bool> = connection
        .query_row(
            &format!("SELECT {NOT_REMOVED} FROM sources s WHERE s.id = ?1"),
            params![source_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(kept == Some(false))
}
