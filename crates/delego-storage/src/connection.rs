//! Opening connections with Delego's settings.

use crate::StorageError;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// How long a connection waits for a lock held by the other process before failing.
/// Write transactions are short (no network call is ever made inside one), so this is generous.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    ReadWrite,
    /// Opened read-write at the file level (a reader of a WAL database may need to create the
    /// shared-memory file) but `query_only`, so SQL that writes is refused.
    ReadOnly,
}

pub(crate) fn open(path: &Path, access: Access) -> Result<Connection, StorageError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    let connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    // What is deleted is overwritten, not left in the file's free pages: retention's deletions
    // (M7 T7.9; independent review, finding 1) leave no words behind in delego.db. Delego deletes
    // rarely, so the extra writes cost little.
    connection.pragma_update(None, "secure_delete", true)?;

    // WAL: readers never block the writer and the writer never blocks readers.
    let mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StorageError::Sqlite(rusqlite::Error::InvalidQuery));
    }

    // synchronous = FULL, not NORMAL: in WAL mode NORMAL cannot corrupt the database, but a power
    // loss can roll back the last committed transactions. The ledger's rule "intent is committed
    // before dispatch" only holds if a commit survives a power loss, so every commit is synced.
    connection.pragma_update(None, "synchronous", "FULL")?;

    if access == Access::ReadOnly {
        connection.pragma_update(None, "query_only", true)?;
    }
    Ok(connection)
}
