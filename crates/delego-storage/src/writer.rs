//! The single writer of a process: one thread owns the write connection.

use crate::StorageError;
use crate::connection::{self, Access};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Runs write transactions, one at a time, on a dedicated thread.
///
/// Invariant: every write of this process happens inside a `BEGIN IMMEDIATE` transaction on this
/// thread, so writes from this process never interleave and never upgrade a read lock.
pub struct Writer {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub(crate) fn start(path: &Path) -> Result<Writer, StorageError> {
        let mut connection = connection::open(path, Access::ReadWrite)?;
        let (jobs, inbox) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("delego-db-writer".to_string())
            .spawn(move || {
                while let Ok(job) = inbox.recv() {
                    job(&mut connection);
                }
            })
            .map_err(|_| StorageError::WriterStopped)?;
        Ok(Writer {
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    /// Runs `work` in one `BEGIN IMMEDIATE` transaction on the writer thread and returns its
    /// result. Commits when `work` returns `Ok`; rolls back when it returns `Err`.
    ///
    /// `work` must not make network calls or wait on anything slow: the transaction holds the
    /// database's write lock for its whole duration (architecture.md §8.3).
    pub fn write<T, F>(&self, work: F) -> Result<T, StorageError>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T, StorageError> + Send + 'static,
        T: Send + 'static,
    {
        self.transact(work)
    }

    /// Like [`Writer::write`], with the caller's error type: any `Err` from `work` (a storage
    /// error or a rule the caller enforces, such as a stale fence) rolls the transaction back.
    pub fn transact<T, E, F>(&self, work: F) -> Result<T, E>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T, E> + Send + 'static,
        T: Send + 'static,
        E: From<StorageError> + Send + 'static,
    {
        let (reply, answer) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |connection: &mut Connection| {
            let result = run_in_transaction(connection, work);
            // The caller may have gone away; nothing to do then.
            let _ = reply.send(result);
        });
        self.jobs
            .as_ref()
            .ok_or(StorageError::WriterStopped)?
            .send(job)
            .map_err(|_| StorageError::WriterStopped)?;
        answer.recv().map_err(|_| StorageError::WriterStopped)?
    }
}

fn run_in_transaction<T, E, F>(connection: &mut Connection, work: F) -> Result<T, E>
where
    F: FnOnce(&Transaction<'_>) -> Result<T, E>,
    E: From<StorageError>,
{
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| E::from(StorageError::Sqlite(e)))?;
    let value = work(&transaction)?; // an error drops the transaction, which rolls it back
    transaction
        .commit()
        .map_err(|e| E::from(StorageError::Sqlite(e)))?;
    Ok(value)
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop after the jobs already queued.
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
