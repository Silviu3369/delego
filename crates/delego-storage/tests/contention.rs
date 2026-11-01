//! Two processes writing the same database at the same time (M1 T1.1), as Core and the worker
//! will. Each transaction reads, then writes (the pattern that fails with SQLITE_BUSY when a
//! deferred transaction upgrades); every one must succeed and no row may be lost.
//!
//! The test runs its own binary twice as child processes; in a child, the environment variable
//! below selects the writer loop.

use delego_domain::{Clock, IdSource, SystemIds, Timestamp};
use delego_storage::Database;
use delego_storage::rusqlite::params;
use std::path::{Path, PathBuf};
use std::process::Command;

const CHILD_ENV: &str = "DELEGO_STORAGE_CONTENTION_CHILD";
const WRITES_PER_PROCESS: i64 = 150;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_793_500_000_000)
    }
}

fn database_path() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("storage-contention-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("delego.db")
}

/// The body of each child process: read the current count, then insert, many times.
#[test]
fn contention_child_writer() {
    let Ok(path) = std::env::var(CHILD_ENV) else {
        return; // not a child: nothing to do in a normal test run
    };
    let database = Database::open(Path::new(&path), &FixedClock).expect("child open");
    let label = std::process::id().to_string();
    for n in 0..WRITES_PER_PROCESS {
        let workspace = SystemIds.next_uuid().to_string();
        let label = label.clone();
        database
            .writer()
            .write(move |tx| {
                let seen: i64 =
                    tx.query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))?;
                tx.execute(
                    "INSERT INTO workspaces (id, name, created_at) VALUES (?1, ?2, ?3)",
                    params![workspace, label, seen + n],
                )?;
                Ok(())
            })
            .expect("every write succeeds under contention");
    }
}

#[test]
fn two_processes_write_concurrently_without_failures_or_lost_rows() {
    let path = database_path();
    drop(Database::open(&path, &FixedClock).expect("create")); // migrate once before the race

    let me = std::env::current_exe().expect("test binary");
    let children: Vec<_> = (0..2)
        .map(|_| {
            Command::new(&me)
                .args([
                    "--exact",
                    "contention_child_writer",
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .env(CHILD_ENV, &path)
                .spawn()
                .expect("child starts")
        })
        .collect();
    for child in children {
        let status = child.wait_with_output().expect("child ends").status;
        assert!(status.success(), "a child failed: {status}");
    }

    let database = Database::open(&path, &FixedClock).expect("reopen");
    let reader = database.reader().expect("reader");
    let total: i64 = reader
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    let writers: i64 = reader
        .query_row("SELECT count(DISTINCT name) FROM workspaces", [], |r| {
            r.get(0)
        })
        .expect("writers");
    assert_eq!(total, 2 * WRITES_PER_PROCESS);
    assert_eq!(writers, 2);
}
