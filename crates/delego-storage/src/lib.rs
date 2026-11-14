//! SQLite access, migrations and Delego-managed files.
//!
//! One database file in WAL mode on a local disk (architecture.md §11.1). Core and the worker are
//! separate processes and both write, so every write transaction starts with `BEGIN IMMEDIATE`:
//! the write lock is taken up front instead of upgrading a read, which can fail with
//! `SQLITE_BUSY` even with a busy timeout. Inside one process all writes go through one writer
//! thread ([`Writer`]); reads use their own connections, which refuse writes.
//!
//! Storage stores and loads. It decides nothing, and it never reads the clock: timestamps come in
//! from the caller (the migration runner takes the time from an injected [`Clock`]).

mod connection;
mod migrations;
pub mod paths;
mod writer;

pub use connection::BUSY_TIMEOUT;
pub use migrations::{MIGRATIONS, Migration, schema_version};
pub use rusqlite;
pub use writer::Writer;

use delego_domain::Clock;
use std::fmt;
use std::path::{Path, PathBuf};

/// A storage operation failed.
#[derive(Debug)]
pub enum StorageError {
    Sqlite(rusqlite::Error),
    /// The database was written by a newer Delego; this build refuses to touch it.
    NewerSchema {
        database: u32,
        known: u32,
    },
    /// The recorded migration history does not match this build's migrations.
    MigrationMismatch {
        version: u32,
        recorded: String,
        expected: String,
    },
    /// The writer thread stopped (it panicked or the database was closed).
    WriterStopped,
    /// A migration would have left rows referring to rows that do not exist; nothing was
    /// applied.
    BrokenForeignKeys {
        rows: usize,
    },
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        StorageError::Sqlite(error)
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::Sqlite(error) => write!(f, "SQLite: {error}"),
            StorageError::NewerSchema { database, known } => write!(
                f,
                "database schema version {database} is newer than this build knows ({known}); refusing to open it"
            ),
            StorageError::MigrationMismatch {
                version,
                recorded,
                expected,
            } => write!(
                f,
                "migration {version} is recorded as `{recorded}` but this build has `{expected}`"
            ),
            StorageError::WriterStopped => write!(f, "the database writer has stopped"),
            StorageError::BrokenForeignKeys { rows } => write!(
                f,
                "a migration would leave {rows} rows referring to rows that do not exist; nothing was applied"
            ),
        }
    }
}

impl std::error::Error for StorageError {}

/// `PRAGMA data_version` of this connection. Compared between two calls on the same connection, it
/// changes only when another connection, in any process, committed in between; this connection's
/// own commits do not change it (sqlite.org, checked 1 Nov 2026). Core uses it as the fallback
/// signal that the worker wrote something.
pub fn data_version(connection: &rusqlite::Connection) -> Result<i64, StorageError> {
    Ok(connection.query_row("PRAGMA data_version", [], |row| row.get(0))?)
}

/// One Delego database: migrations applied, one writer thread, read connections on demand.
pub struct Database {
    path: PathBuf,
    writer: Writer,
}

impl Database {
    /// Opens (creating if needed) the database at `path`, applies pending migrations in one
    /// transaction and starts the writer thread. Refuses a database from a newer build.
    pub fn open(path: &Path, clock: &dyn Clock) -> Result<Database, StorageError> {
        let mut connection = connection::open(path, connection::Access::ReadWrite)?;
        migrations::migrate(&mut connection, clock.now())?;
        drop(connection);
        let writer = Writer::start(path)?;
        Ok(Database {
            path: path.to_path_buf(),
            writer,
        })
    }

    /// The single writer of this process.
    pub fn writer(&self) -> &Writer {
        &self.writer
    }

    /// A new connection for reads only; any attempt to write through it fails.
    pub fn reader(&self) -> Result<rusqlite::Connection, StorageError> {
        connection::open(&self.path, connection::Access::ReadOnly)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}
