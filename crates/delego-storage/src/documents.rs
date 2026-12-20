//! The rows of a document version: `sources`, its passages, and whether the document is removed
//! (M9 T9.5).
//!
//! Three crates write or read them: `delego-artifacts` for a file the person adds, with
//! `delego-retrieval` for its passages, and `delego-ledger` for a file a sync reads, whose
//! version, passages and event are one transaction (ADR-036, 9). The statements live here once,
//! so the index never holds other words than the passages and a removed document is the same
//! thing to every reader.

use crate::StorageError;
use delego_domain::{DataClass, SourceId, Timestamp, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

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
    pub taint: bool,
    pub data_class: DataClass,
    pub added_at: Timestamp,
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

/// Records a version of a document, unless its latest version holds the same bytes: then that
/// version is answered as it is.
pub fn record_version(
    tx: &Transaction<'_>,
    new: &NewVersion,
) -> Result<StoredVersion, StorageError> {
    let latest = tx
        .query_row(
            "SELECT id, version, media_type, size, taint, data_class, sha256 FROM sources
             WHERE workspace_id = ?1 AND origin = ?2 ORDER BY version DESC LIMIT 1",
            params![new.workspace.to_string(), new.origin],
            |row| {
                let stored = StoredVersion {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    media_type: row.get(2)?,
                    size: row.get(3)?,
                    taint: row.get::<_, i64>(4)? == 1,
                    data_class: row.get(5)?,
                    made: false,
                };
                Ok((stored, row.get::<_, Vec<u8>>(6)?))
            },
        )
        .optional()?;
    let version = match latest {
        Some((stored, sha256)) if sha256.as_slice() == new.sha256 => return Ok(stored),
        Some((stored, _)) => stored.version + 1,
        None => 1,
    };
    let made = StoredVersion {
        id: new.id.to_string(),
        version,
        media_type: new.media_type.clone(),
        size: i64::try_from(new.size).unwrap_or(i64::MAX),
        taint: new.taint,
        data_class: new.data_class.as_str().to_string(),
        made: true,
    };
    tx.execute(
        "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                              taint, fetched_at, data_class)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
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
        ],
    )?;
    Ok(made)
}

/// Writes and indexes the passages of a document version, once: again it does nothing. Answers
/// how many the version has.
pub fn record_passages(
    tx: &Transaction<'_>,
    source_id: &str,
    passages: &[String],
) -> Result<usize, StorageError> {
    let existing: i64 = tx.query_row(
        "SELECT COUNT(*) FROM passages WHERE source_id = ?1",
        params![source_id],
        |row| row.get(0),
    )?;
    if existing > 0 {
        return Ok(usize::try_from(existing).unwrap_or(usize::MAX));
    }
    for (ordinal, passage) in passages.iter().enumerate() {
        tx.execute(
            "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, ?3)",
            params![source_id, ordinal as i64, passage],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO passages_fts (rowid, text) VALUES (?1, ?2)",
            params![id, passage],
        )?;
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
