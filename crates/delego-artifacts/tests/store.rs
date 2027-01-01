//! The content store (M2 T2.12): `staging → hash → validate → atomic rename → database row`.
//! A child process is killed after each step; afterwards no row refers to incomplete or missing
//! bytes, and start-up reconciliation removes exactly what the crash left behind.

use delego_artifacts::store::{
    ContentStore, Kind, NewArtifact, NewSource, Reconciled, Step, StoreError, artifact,
    create_artifact, create_artifact_unless_unchanged, find_file, ingest_read_source,
    ingest_source, reconcile,
};
use delego_domain::document::{LeftUnread, PassagePlace, Way};
use delego_domain::reading::Format;
use delego_domain::{ArtifactId, Clock, SystemIds, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::documents::{NewPassage, NewReading};
use delego_storage::rusqlite::params;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
/// Set for the child process: `<root>|<step>|<kind>|<workspace>`.
const CHILD: &str = "DELEGO_STORE_CRASH_CHILD";
const BYTES: &[u8] = b"# Q3 report\n\nRevenue grew.\n";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn fresh(name: &str) -> (PathBuf, Database, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "store-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("root");
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    let id = workspace.to_string();
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 0)",
                params![id],
            )?;
            Ok(())
        })
        .expect("workspace");
    (root, database, workspace)
}

fn new_artifact(workspace: WorkspaceId, path_id: &str) -> NewArtifact {
    NewArtifact {
        id: ArtifactId::new(&mut SystemIds),
        workspace,
        run: None,
        path_id: path_id.to_string(),
        media_type: "text/markdown".to_string(),
        taint: true,
    }
}

fn source(workspace: WorkspaceId, media_type: &str) -> NewSource {
    NewSource {
        workspace,
        origin: r"file:C:\docs\q3.md".to_string(),
        media_type: media_type.to_string(),
        way: Way::Added,
        data_class: delego_domain::DataClass::Internal,
    }
}

/// A file that was read: its bytes, and its reading with one passage. The reading goes into the
/// store first.
fn read_source(
    store: &ContentStore,
    database: &Database,
    workspace: WorkspaceId,
) -> Result<delego_artifacts::store::SourceRecord, StoreError> {
    let kept = store.store(Kind::Reading, b"what the reader said", "application/json")?;
    let reading = NewReading {
        sha256: kept.sha256,
        size: kept.size,
        format: Format::Pdf,
        reader: "1.10.0".to_string(),
        unread: LeftUnread::default(),
    };
    let passage = NewPassage {
        text: "Revenue grew.".to_string(),
        place: Some(PassagePlace::Page(1)),
        ..NewPassage::default()
    };
    let new = source(workspace, "application/pdf");
    ingest_read_source(store, database, new, BYTES, (reading, vec![passage]), NOW)
}

fn write(kind: &str, store: &ContentStore, database: &Database, workspace: WorkspaceId) {
    match kind {
        "artifact" => {
            create_artifact(
                store,
                database,
                new_artifact(workspace, "reports/q3.md"),
                BYTES,
                NOW,
            )
            .map(|_| ())
            .expect("artifact");
        }
        // A file that was read: its reading is written first, then the file, then their rows.
        "reading" | "original" => {
            read_source(store, database, workspace).expect("read");
        }
        _ => {
            ingest_source(
                store,
                database,
                source(workspace, "text/markdown"),
                BYTES,
                NOW,
            )
            .map(|_| ())
            .expect("source");
        }
    }
}

/// Runs only as the child process of the crash test.
#[test]
fn crash_child() {
    let Ok(spec) = std::env::var(CHILD) else {
        return;
    };
    let parts: Vec<&str> = spec.split('|').collect();
    let [root, step, kind, workspace] = parts.as_slice() else {
        panic!("bad spec");
    };
    let database = Database::open(&Path::new(root).join("delego.db"), &FixedClock).expect("open");
    let crash_at = step.to_string();
    // The original is the second thing written; the rows are written once.
    let passed = AtomicUsize::new(usize::from(*kind != "original" || *step == "Recorded"));
    let store = ContentStore::new(*root).with_hook(move |reached| {
        if format!("{reached:?}") == crash_at && passed.fetch_add(1, Ordering::SeqCst) == 1 {
            std::process::abort();
        }
    });
    write(
        kind,
        &store,
        &database,
        workspace.parse().expect("workspace"),
    );
}

fn rows(database: &Database, table: &str) -> i64 {
    database
        .reader()
        .expect("reader")
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .expect("count")
}

fn files_under(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            if entry.path().is_dir() {
                files_under(&entry.path())
            } else {
                1
            }
        })
        .sum()
}

#[test]
fn a_crash_at_any_step_leaves_no_reference_to_incomplete_bytes() {
    let steps = [
        Step::Staged,
        Step::Hashed,
        Step::Validated,
        Step::Renamed,
        Step::Recorded,
    ];
    for (kind, table, folder) in [
        ("artifact", "artifacts", "artifacts"),
        ("source", "sources", "sources"),
        ("reading", "readings", "readings"),
        ("original", "readings", "sources"),
    ] {
        for step in steps {
            let (root, database, workspace) = fresh("crash");
            drop(database);
            let status = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args(["--exact", "crash_child", "--nocapture", "--test-threads=1"])
                .env(
                    CHILD,
                    format!("{}|{step:?}|{kind}|{workspace}", root.display()),
                )
                .status()
                .expect("child");
            assert!(!status.success(), "{kind} {step:?}: the child was killed");

            let database = Database::open(&root.join("delego.db"), &FixedClock).expect("reopen");
            let store = ContentStore::new(&root);
            let recorded = step == Step::Recorded;
            assert_eq!(
                rows(&database, table),
                i64::from(recorded),
                "{kind} {step:?}"
            );

            let found = reconcile(&store, &database).expect("reconcile");
            assert!(found.damaged.is_empty(), "{kind} {step:?}: {found:?}");
            let staged = matches!(step, Step::Staged | Step::Hashed | Step::Validated);
            assert_eq!(
                found.staging_removed,
                usize::from(staged),
                "{kind} {step:?}"
            );
            // The reading of a file that was not kept yet.
            let alone = usize::from(kind == "original" && !recorded);
            assert_eq!(
                found.orphans_removed,
                usize::from(step == Step::Renamed) + alone,
                "{kind} {step:?}: bytes in place but no row"
            );
            assert_eq!(files_under(&root.join("staging")), 0);
            assert_eq!(files_under(&root.join(folder)), usize::from(recorded));

            // The store works again, and reconciling twice finds nothing more.
            write(kind, &store, &database, workspace);
            let again = reconcile(&store, &database).expect("reconcile");
            assert_eq!(
                (
                    again.staging_removed,
                    again.orphans_removed,
                    again.damaged.len()
                ),
                (0, 0, 0)
            );
        }
    }
}

#[test]
fn artifacts_are_versioned_by_name_and_stored_once_by_content() {
    let (root, database, workspace) = fresh("versions");
    let store = ContentStore::new(&root);
    let first = create_artifact(
        &store,
        &database,
        new_artifact(workspace, "reports\\q3.md"),
        BYTES,
        NOW,
    )
    .expect("first");
    assert_eq!(
        (first.version, first.path_id.as_str()),
        (1, "reports/q3.md")
    );
    let second = create_artifact(
        &store,
        &database,
        new_artifact(workspace, "reports/q3.md"),
        BYTES,
        NOW,
    )
    .expect("second");
    assert_eq!(second.version, 2);
    assert_eq!(first.sha256, second.sha256);
    assert_eq!(
        files_under(&root.join("artifacts")),
        1,
        "the same bytes once"
    );
    let read = artifact(&database.reader().expect("reader"), &second.id)
        .expect("read")
        .expect("present");
    assert_eq!(read, second);
    assert_eq!(
        std::fs::read(store.path_of(delego_artifacts::store::Kind::Artifact, &read.sha256))
            .expect("bytes"),
        BYTES
    );

    for bad in ["../outside.md", "C:\\Windows\\x", "q3.md:stream", "NUL.md"] {
        assert!(
            matches!(
                create_artifact(&store, &database, new_artifact(workspace, bad), BYTES, NOW),
                Err(StoreError::Path(_))
            ),
            "{bad}"
        );
    }
    let mut odd = new_artifact(workspace, "x.bin");
    odd.media_type = "not a media type".into();
    assert!(matches!(
        create_artifact(&store, &database, odd, BYTES, NOW),
        Err(StoreError::InvalidMediaType(_))
    ));
    assert_eq!(rows(&database, "artifacts"), 2, "nothing half-written");
    assert_eq!(files_under(&root.join("staging")), 0);
}

#[test]
fn a_source_gets_a_new_version_only_when_its_content_changes() {
    let (root, database, workspace) = fresh("sources");
    let store = ContentStore::new(&root);
    let ingest = |bytes: &[u8]| {
        ingest_source(
            &store,
            &database,
            source(workspace, "text/plain"),
            bytes,
            NOW,
        )
        .expect("ingest")
    };
    let first = ingest(b"one");
    let same = ingest(b"one");
    assert_eq!(same, first, "the same bytes again: the same version");
    let changed = ingest(b"two");
    assert_eq!(changed.version, 2);
    assert_ne!(changed.id, first.id);
    assert_eq!(rows(&database, "sources"), 2);
}

#[test]
fn a_file_is_found_only_through_the_path_rules_and_within_its_limit() {
    let (root, _database, _workspace) = fresh("files");
    let folder = root.join("documents");
    std::fs::create_dir_all(folder.join("q3")).expect("folder");
    std::fs::write(folder.join("q3").join("notes.md"), b"notes").expect("file");
    let found = find_file(&folder, "q3/notes.md", 5).expect("found");
    assert!(found.origin.starts_with("file:") && found.origin.ends_with("notes.md"));
    assert_eq!(found.bytes, b"notes");
    assert!(matches!(
        find_file(&folder, "q3/notes.md", 4),
        Err(StoreError::TooLarge(4))
    ));
    assert!(matches!(
        find_file(&folder, "q3", 1024),
        Err(StoreError::Io(_))
    ));
    for bad in ["../delego.db", "q3/../../delego.db", "C:\\Windows\\win.ini"] {
        assert!(
            matches!(find_file(&folder, bad, 1024), Err(StoreError::Path(_))),
            "{bad}"
        );
    }
}

/// M10 T10.7 (ADR-037, 9): the original, its reading, the row of it and its passages stand
/// together, and start-up finds nothing of them to remove.
#[test]
fn q29_a_read_file_is_kept_beside_its_reading() {
    let (root, database, workspace) = fresh("read");
    let store = ContentStore::new(&root);
    let first = read_source(&store, &database, workspace).expect("read");
    assert!(first.taint, "a file that was read is untrusted");
    let again = read_source(&store, &database, workspace).expect("read again");
    assert_eq!(again, first, "the same file: the same version");
    assert_eq!(rows(&database, "sources"), 1);
    assert_eq!(rows(&database, "readings"), 1);
    assert_eq!(rows(&database, "passages"), 1);
    assert_eq!(
        reconcile(&store, &database).expect("reconciled"),
        Reconciled::default()
    );
    let kept = *b"what the reader said";
    let sha256 = store
        .store(Kind::Reading, &kept, "application/json")
        .expect("there already")
        .sha256;
    assert_eq!(store.read(Kind::Reading, &sha256).expect("whole"), kept);

    // A reading nothing refers to is removed, and one that is missing is said.
    store
        .store(Kind::Reading, b"of a file never kept", "application/json")
        .expect("stored");
    std::fs::remove_file(store.path_of(Kind::Reading, &sha256)).expect("lost");
    let found = reconcile(&store, &database).expect("reconciled");
    assert_eq!(found.orphans_removed, 1);
    assert_eq!(found.damaged.len(), 1);
    assert!(found.damaged[0].starts_with("readings/"), "{found:?}");
}

#[test]
fn changed_bytes_are_reported_never_repaired_silently() {
    let (root, database, workspace) = fresh("damaged");
    let store = ContentStore::new(&root);
    let record = create_artifact(
        &store,
        &database,
        new_artifact(workspace, "a.md"),
        BYTES,
        NOW,
    )
    .expect("artifact");
    let path = store.path_of(delego_artifacts::store::Kind::Artifact, &record.sha256);
    std::fs::write(&path, b"tampered").expect("tamper");
    let found = reconcile(&store, &database).expect("reconcile");
    assert_eq!(found.damaged.len(), 1);
    assert!(path.exists(), "kept for inspection");
}

#[test]
fn writing_the_bytes_a_path_already_holds_records_no_new_version() {
    let (root, database, workspace) = fresh("unchanged");
    let store = ContentStore::new(&root);
    let write = |bytes: &[u8], taint: bool| {
        let mut new = new_artifact(workspace, "report.md");
        new.taint = taint;
        create_artifact_unless_unchanged(&store, &database, new, bytes, NOW).expect("write")
    };
    let first = write(BYTES, true);
    let again = write(BYTES, true);
    assert_eq!(again, first, "the same bytes again: the same version");
    let changed = write(b"changed", true);
    assert_eq!(changed.version, 2);
    let back = write(BYTES, true);
    assert_eq!(back.version, 3, "only the latest version is compared");
    let untainted = write(BYTES, false);
    assert_eq!(
        untainted.version, 4,
        "a different taint is a different artifact"
    );
    assert_eq!(rows(&database, "artifacts"), 4);

    // Concurrent writes of the same bytes (a call re-sent after a timeout) leave one version.
    let (root, database, workspace) = fresh("unchanged-concurrent");
    let (store, database) = (
        std::sync::Arc::new(ContentStore::new(&root)),
        std::sync::Arc::new(database),
    );
    let writers: Vec<_> = (0..8)
        .map(|_| {
            let (store, database) = (store.clone(), database.clone());
            std::thread::spawn(move || {
                create_artifact_unless_unchanged(
                    &store,
                    &database,
                    new_artifact(workspace, "same.md"),
                    BYTES,
                    NOW,
                )
                .expect("write")
            })
        })
        .collect();
    let written: Vec<_> = writers
        .into_iter()
        .map(|w| w.join().expect("writer"))
        .collect();
    assert!(written.iter().all(|record| record == &written[0]));
    assert_eq!(rows(&database, "artifacts"), 1);
}

#[test]
fn bytes_are_read_back_only_when_they_match_their_hash() {
    let (root, database, workspace) = fresh("read");
    let store = ContentStore::new(&root);
    let record = create_artifact(
        &store,
        &database,
        new_artifact(workspace, "reports/q3.md"),
        BYTES,
        NOW,
    )
    .expect("artifact");
    let read = store
        .read(delego_artifacts::store::Kind::Artifact, &record.sha256)
        .expect("read");
    assert_eq!(read, BYTES);
    let path = store.path_of(delego_artifacts::store::Kind::Artifact, &record.sha256);
    std::fs::write(&path, b"tampered").expect("tamper");
    let refused = store.read(delego_artifacts::store::Kind::Artifact, &record.sha256);
    assert!(
        matches!(refused, Err(StoreError::Corrupt(_))),
        "changed bytes are refused: {refused:?}"
    );
}

/// M7 T7.3 (gate Q15): a backup holds the content store while it copies; start-up reconciliation,
/// which deletes content no row refers to, waits for it. Here the row of a file the backup's copy
/// of the database still refers to is gone from the live database (as retention, T7.9, will
/// delete rows), so reconciliation would delete the file the backup has yet to copy.
#[test]
fn q15_reconciliation_waits_for_a_backup_that_still_copies() {
    let (root, database, workspace) = fresh("held");
    let store = ContentStore::new(&root);
    let record = create_artifact(
        &store,
        &database,
        new_artifact(workspace, "a.md"),
        BYTES,
        NOW,
    )
    .expect("artifact");
    let path = store.path_of(delego_artifacts::store::Kind::Artifact, &record.sha256);
    let id = record.id.clone();
    database
        .writer()
        .write(move |tx| {
            tx.execute("DELETE FROM artifacts WHERE id = ?1", params![id])?;
            Ok(())
        })
        .expect("the row removed");

    let hold = store.hold_for_copy().expect("a backup holds the store");
    let database = std::sync::Arc::new(database);
    let reconciling = {
        let database = database.clone();
        let root = root.clone();
        std::thread::spawn(move || reconcile(&ContentStore::new(&root), &database))
    };
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(path.exists(), "deleted while a backup still copies it");
    assert!(!reconciling.is_finished(), "reconciliation did not wait");
    // A second backup may hold the store at the same time.
    let second = store.hold_for_copy().expect("another copy");
    drop(second);
    drop(hold);
    let found = reconciling
        .join()
        .expect("thread")
        .expect("reconcile after the backup");
    assert_eq!(found.orphans_removed, 1);
    assert!(!path.exists());
}
