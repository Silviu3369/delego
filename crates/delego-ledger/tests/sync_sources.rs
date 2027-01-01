//! Sources that sync and what each sync did, in the ledger (M9 T9.5; ADR-036; gates Q27 and
//! Q28).
//!
//! - A source is one folder of one branch of an account's repository, with one data class; two
//!   active sources of one repository never overlap (Silviu, 20 Dec 2026).
//! - A sync is recorded before its first request, one at a time, and closed with what it did. The
//!   last state is offered only after a complete sync.
//! - A kept file's version, passages, blob id and event are one transaction, and so is each
//!   removal: a sync cut off leaves no half file.
//! - A document's removal has an id of its own, and the document comes back as the same document.

use delego_domain::document::{LeftUnread, PassagePlace};
use delego_domain::reading::{At, Format, Mark, Refusal, Why};
use delego_domain::{
    Clock, ConnectionId, DataClass, DocumentRemovalId, EventId, RoutineId, RunId, SourceId, SyncId,
    SyncSourceId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    FileChange, Firing, FiringOutcome, LedgerError, NewAccount, NewRun, NewSyncSource, ReadingNow,
    RefusedBy, RefusedBytes, RemovalReason, RoutineFields, SkippedFile, StepTool, StreamId,
    SyncEnd, SyncFiring, SyncFound, SyncRecord, SyncStart, SyncStartedBy, SyncStatus, SyncStop,
    SyncedFile, SyncedState, UnderSync, account_has_new_token, add_account, add_routine,
    add_sync_source, begin_sync, bring_back_synced_file, check_sync_branch, check_sync_folder,
    check_synced_path, close_interrupted_syncs, create_workspace, enable_routine, end_sync,
    forget_refused_bytes, keep_synced_file, record_firing, record_repository, record_sync_firing,
    refuse_synced_file, remove_account, remove_sync_source, remove_synced_file, routine_versions,
    same_content_in_sync, stream_events, sync_changes, sync_source, sync_sources, synced_files,
    syncs, update_routine, verify_chain,
};
use delego_storage::Database;
use delego_storage::documents::{NewPassage, NewReading, kept_reading};
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_797_000_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn at(offset_ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + offset_ms)
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Forty hexadecimal digits that stand for `text`, as a git id does.
fn id_of(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))[..40].to_string()
}

fn refused<T: std::fmt::Debug>(result: Result<T, LedgerError>, words: &str) {
    match result {
        Err(
            error @ (LedgerError::InvalidOperation(_)
            | LedgerError::AnotherRepository
            | LedgerError::SourcesOverlap(_)),
        ) => {
            let reason = error.to_string();
            assert!(reason.contains(words), "`{reason}` does not say `{words}`");
        }
        other => panic!("expected a refusal saying `{words}`, got {other:?}"),
    }
}

struct Fixture {
    database: Database,
    workspace: WorkspaceId,
    other: WorkspaceId,
    account: String,
}

fn account(database: &Database, workspace: WorkspaceId, name: &str, destination: &str) -> String {
    add_account(
        database,
        workspace,
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: name.to_string(),
            connector: "example".to_string(),
            destination: destination.to_string(),
        },
        event(),
        NOW,
    )
    .expect("account")
    .id
}

fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "sync-sources-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    create_workspace(&database, other, "o", event(), NOW).expect("other workspace");
    let account = account(&database, workspace, "halvren", "halvren/documents");
    Fixture {
        database,
        workspace,
        other,
        account,
    }
}

fn source_of(account: &str, name: &str, folder: &str, class: DataClass) -> NewSyncSource {
    NewSyncSource {
        id: SyncSourceId::new(&mut SystemIds),
        name: name.to_string(),
        account_id: account.to_string(),
        branch: "main".to_string(),
        folder: folder.to_string(),
        data_class: class,
        by: "silviu".to_string(),
    }
}

/// The state a complete sync of commit `commit` with folder `folder` leaves.
fn state(commit: &str, folder: &str) -> SyncedState {
    SyncedState {
        commit_id: id_of(commit),
        tree_id: Some(id_of(folder)),
        etag: Some(format!("W/\"{commit}\"")),
    }
}

fn changed(commit: &str, folder: &str) -> SyncEnd {
    SyncEnd::Changed {
        state: state(commit, folder),
        skipped: Vec::new(),
        other_types: 0,
    }
}

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    fn add(&self, new: NewSyncSource) -> Result<String, LedgerError> {
        add_sync_source(&self.database, self.workspace, new, event(), NOW).map(|source| source.id)
    }

    /// The company's documents, INTERNAL.
    fn company(&self) -> String {
        self.add(source_of(
            &self.account,
            "Halvren company documents",
            "halvren/company",
            DataClass::Internal,
        ))
        .expect("source")
    }

    fn other_source(&self) -> String {
        self.add(source_of(
            &self.account,
            "Other",
            "other",
            DataClass::Internal,
        ))
        .expect("source")
    }

    fn try_begin(&self, source: &str, when: Timestamp) -> Result<SyncStart, LedgerError> {
        begin_sync(
            &self.database,
            self.workspace,
            source,
            SyncId::new(&mut SystemIds),
            SyncStartedBy::OnDemand,
            event(),
            when,
        )
    }

    /// A sync begun, its repository recorded.
    fn begin(&self, source: &str, when: Timestamp) -> String {
        let sync = self.try_begin(source, when).expect("sync").sync.id;
        record_repository(&self.database, self.under(&sync, when), "4711").expect("repository");
        sync
    }

    fn under(&self, sync: &str, when: Timestamp) -> UnderSync {
        UnderSync {
            workspace: self.workspace,
            sync: sync.to_string(),
            event: event(),
            now: when,
        }
    }

    fn file(path: &str, text: &str) -> SyncedFile {
        SyncedFile {
            path: path.to_string(),
            blob_id: id_of(text),
            version_id: SourceId::new(&mut SystemIds),
            sha256: Sha256::digest(text.as_bytes()).into(),
            size: text.len() as u64,
            media_type: "text/markdown".to_string(),
            reading: None,
            passages: text
                .split("\n\n")
                .map(|passage| NewPassage::from(passage.to_string()))
                .collect(),
        }
    }

    /// A PDF that version `reader` of the reader read: one page with one line.
    fn pdf(path: &str, text: &str, reader: &str) -> SyncedFile {
        SyncedFile {
            media_type: "application/pdf".to_string(),
            reading: Some(NewReading {
                sha256: Sha256::digest(format!("{reader} read {text}")).into(),
                size: 40,
                format: Format::Pdf,
                reader: reader.to_string(),
                unread: LeftUnread::default(),
            }),
            passages: vec![NewPassage {
                text: text.to_string(),
                place: Some(PassagePlace::Page(3)),
                marks: vec![Mark::White],
                whole_words: Vec::new(),
            }],
            ..Self::file(path, text)
        }
    }

    fn try_keep(
        &self,
        sync: &str,
        file: SyncedFile,
        when: Timestamp,
    ) -> Result<Vec<FileChange>, LedgerError> {
        keep_synced_file(&self.database, self.under(sync, when), file).map(|kept| kept.changes)
    }

    fn keep(&self, sync: &str, path: &str, text: &str, when: Timestamp) -> Vec<FileChange> {
        self.try_keep(sync, Self::file(path, text), when)
            .expect("kept")
    }

    fn try_remove(
        &self,
        sync: &str,
        path: &str,
        reason: RemovalReason,
        when: Timestamp,
    ) -> Result<String, LedgerError> {
        remove_synced_file(
            &self.database,
            self.under(sync, when),
            path,
            reason,
            DocumentRemovalId::new(&mut SystemIds),
        )
    }

    fn remove(&self, sync: &str, path: &str, when: Timestamp) -> String {
        self.try_remove(sync, path, RemovalReason::Gone, when)
            .expect("removed")
    }

    fn refuse(
        &self,
        sync: &str,
        path: &str,
        blob: &str,
        why: RefusedBytes,
    ) -> Result<(), LedgerError> {
        refuse_synced_file(
            &self.database,
            self.under(sync, NOW),
            path,
            (&id_of(blob), why),
            DocumentRemovalId::new(&mut SystemIds),
        )
    }

    fn refuse_text(&self, sync: &str, path: &str, blob: &str) -> Result<(), LedgerError> {
        self.refuse(sync, path, blob, RefusedBytes::NotUtf8)
    }

    fn back(&self, sync: &str, path: &str, text: &str) -> Result<(), LedgerError> {
        bring_back_synced_file(&self.database, self.under(sync, NOW), path, &id_of(text))
    }

    fn end(&self, sync: &str, end: SyncEnd, when: Timestamp) -> Result<SyncRecord, LedgerError> {
        end_sync(&self.database, self.under(sync, when), end)
    }

    fn incomplete(&self, sync: &str, because: SyncStop, when: Timestamp) {
        self.end(
            sync,
            SyncEnd::Incomplete {
                because,
                detail: "said in one sentence".to_string(),
            },
            when,
        )
        .expect("closed");
    }

    /// One complete sync that keeps `files`.
    fn synced(&self, source: &str, commit: &str, files: &[(&str, &str)], when: Timestamp) {
        let sync = self.begin(source, when);
        for (path, text) in files {
            self.keep(&sync, path, text, when);
        }
        self.end(&sync, changed(commit, commit), when)
            .expect("complete");
    }

    /// The document at `path` of `source`: each version's class, taint and passages.
    fn versions(&self, source: &str, path: &str) -> Vec<(i64, String, i64, String)> {
        let reader = self.reader();
        let mut statement = reader
            .prepare(
                "SELECT s.version, s.data_class, s.taint,
                        (SELECT group_concat(p.text, '|') FROM passages p WHERE p.source_id = s.id)
                 FROM sources s WHERE s.origin = ?1 ORDER BY s.version",
            )
            .expect("prepare");
        statement
            .query_map(params![format!("sync:{source}/{path}")], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    /// The files of `source`, and why each removed one is removed.
    fn files(&self, source: &str) -> Vec<(String, Option<RemovalReason>)> {
        synced_files(&self.reader(), self.workspace, source)
            .expect("files")
            .into_iter()
            .map(|file| (file.path, file.removed))
            .collect()
    }

    fn last_sync(&self, source: &str) -> SyncRecord {
        syncs(&self.reader(), self.workspace, source, 1)
            .expect("syncs")
            .remove(0)
    }

    fn not_before(&self, source: &str) -> Option<Timestamp> {
        sync_source(&self.reader(), self.workspace, source)
            .expect("read")
            .expect("there")
            .not_before
    }

    fn count(&self, table: &str) -> i64 {
        self.reader()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    fn counts(&self) -> Vec<i64> {
        [
            "sources",
            "passages",
            "passages_fts",
            "synced_files",
            "sync_changes",
            "document_removals",
        ]
        .iter()
        .map(|table| self.count(table))
        .collect()
    }

    fn events(&self, kind: &str) -> Vec<Value> {
        stream_events(&self.reader(), &StreamId::Workspace(self.workspace), 0)
            .expect("events")
            .into_iter()
            .filter(|event| event.kind == kind)
            .map(|event| event.payload.unwrap_or(Value::Null))
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------
// A source
// ---------------------------------------------------------------------------------------------

#[test]
fn q27_a_source_is_recorded_as_the_person_added_it() {
    let f = fixture("added");
    let id = f.company();
    let source = sync_source(&f.reader(), f.workspace, &id)
        .expect("read")
        .expect("there");
    assert_eq!(source.name, "Halvren company documents");
    assert_eq!(source.account_id, f.account);
    assert_eq!(source.branch, "main");
    assert_eq!(source.folder, "halvren/company");
    assert_eq!(source.data_class, DataClass::Internal);
    assert_eq!(source.added_by, "silviu");
    assert_eq!(source.added_at, NOW);
    assert!(!source.account_removed && !source.waits_for_account);
    assert_eq!(source.repository_id, None);
    assert_eq!(source.removed_at, None);
    assert_eq!(
        f.events("sync.source_added"),
        [json!({
            "sync_source_id": id, "name": "Halvren company documents", "account_id": f.account,
            "branch": "main", "folder": "halvren/company", "data_class": "INTERNAL",
            "by": "silviu",
        })]
    );
    // Nothing is sent or kept by adding it.
    assert_eq!((f.count("syncs"), f.count("sources")), (0, 0));
    assert_eq!(
        sync_sources(&f.reader(), f.workspace).expect("list"),
        [source]
    );
    // Another workspace neither lists nor reads it.
    assert!(sync_sources(&f.reader(), f.other).expect("list").is_empty());
    assert_eq!(sync_source(&f.reader(), f.other, &id).expect("read"), None);
}

#[test]
fn q28_a_source_is_refused_whole_when_a_field_is_not_plain() {
    let f = fixture("refused");
    let good = || {
        source_of(
            &f.account,
            "Company",
            "halvren/company",
            DataClass::Internal,
        )
    };
    // Nothing SECRET is ever synced: no source may hold it.
    refused(
        f.add(NewSyncSource {
            data_class: DataClass::Secret,
            ..good()
        }),
        "PUBLIC, INTERNAL or CONFIDENTIAL",
    );
    let long = "x".repeat(81);
    for name in [
        "",
        "   ",
        " padded",
        "two\nlines",
        "a\u{202E}b",
        "a\u{200B}b",
        &long,
    ] {
        refused(
            f.add(NewSyncSource {
                name: name.to_string(),
                ..good()
            }),
            "source's name",
        );
    }
    refused(
        f.add(NewSyncSource {
            by: " ".to_string(),
            ..good()
        }),
        "who added it",
    );
    // The account is one the person added in this workspace and did not remove.
    let theirs = account(&f.database, f.other, "theirs", "theirs/documents");
    let gone = account(&f.database, f.workspace, "gone", "halvren/gone");
    remove_account(&f.database, f.workspace, &gone, SystemIds, NOW).expect("removed");
    for unknown in ["", "no-such-account", &theirs, &gone] {
        let result = f.add(NewSyncSource {
            account_id: unknown.to_string(),
            ..good()
        });
        assert!(
            matches!(result, Err(LedgerError::UnknownAccount)),
            "{unknown}: {result:?}"
        );
    }
    // A model is told the source's name, so no two active sources have the same one.
    f.add(good()).expect("the good one");
    refused(
        f.add(NewSyncSource {
            name: "COMPANY".to_string(),
            folder: "halvren/else".to_string(),
            ..good()
        }),
        "a source with this name",
    );
    assert_eq!(f.count("sync_sources"), 1);
    assert_eq!(f.events("sync.source_added").len(), 1);
    // Nor two that read the same: `é` as one character, and as an `e` with an accent.
    let cafe = |name: &str, folder: &str| NewSyncSource {
        name: name.to_string(),
        folder: folder.to_string(),
        ..good()
    };
    f.add(cafe("Caf\u{e9}", "a")).expect("composed");
    refused(f.add(cafe("Cafe\u{301}", "b")), "a source with this name");
    // The database itself refuses a SECRET source, whatever code writes it.
    let (account, workspace) = (f.account.clone(), f.workspace.to_string());
    let direct = f.database.writer().write(move |tx| {
        tx.execute(
            "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder,
                                       data_class, added_by, added_at)
             VALUES ('x', ?1, 'x', ?2, 'main', 'x', 'SECRET', 'x', 0)",
            params![workspace, account],
        )?;
        Ok(())
    });
    assert!(direct.is_err());
}

#[test]
fn q28_a_sources_folder_and_branch_are_plain() {
    for folder in [
        "",
        "docs",
        "halvren/company",
        "a b/ă",
        "com1",
        "docs.",
        "..a/b..",
    ] {
        assert_eq!(check_sync_folder(folder), Ok(()), "{folder}");
    }
    let long = "x".repeat(1_025);
    for folder in [
        "/docs",
        "docs/",
        "a//b",
        ".",
        "..",
        "a/../b",
        "a/./b",
        "halvren\\company",
        "a\nb",
        "a\u{202E}b",
        "a\u{2028}b",
        "a\u{2029}b",
        "a\u{2800}b",
        &long,
    ] {
        assert!(check_sync_folder(folder).is_err(), "{folder}");
    }
    for branch in ["main", "feature/x", "é", "release-1.2", "a@b", "x.y"] {
        assert_eq!(check_sync_branch(branch), Ok(()), "{branch}");
    }
    // What git refuses as a branch's name, and what would not be one name in an address.
    let long = "x".repeat(256);
    for branch in [
        "",
        "a..b",
        "../x",
        "a b",
        "-x",
        ".a",
        "a/.b",
        "x.lock",
        "a.lock/b",
        "a/",
        "/a",
        "a//b",
        "@",
        "a@{b",
        "x.",
        "a\\b",
        "a~b",
        "a^b",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "HEAD",
        "a\tb",
        "a\u{7f}b",
        "a\u{200B}b",
        &long,
    ] {
        assert!(check_sync_branch(branch).is_err(), "{branch}");
    }
    // And a source is added only with both plain.
    let f = fixture("plain");
    let good = source_of(&f.account, "Company", "docs", DataClass::Internal);
    refused(
        f.add(NewSyncSource {
            folder: "../docs".to_string(),
            ..good.clone()
        }),
        "folder",
    );
    refused(
        f.add(NewSyncSource {
            branch: "a..b".to_string(),
            ..good
        }),
        "branch",
    );
    assert_eq!(f.count("sync_sources"), 0);
}

/// Silviu, 20 Dec 2026: a file has one class and is kept once, so two active sources of one
/// repository never overlap, on any branch and through any account.
#[test]
fn q28_two_sources_of_one_repository_never_overlap() {
    let f = fixture("overlap");
    let company = f.company();
    let second = account(&f.database, f.workspace, "second", "Halvren/Documents");
    let elsewhere = account(&f.database, f.workspace, "elsewhere", "halvren/other");
    let class = DataClass::Confidential;
    for (account, folder, branch) in [
        (&f.account, "halvren/company", "main"),
        (&f.account, "halvren/company/salaries", "main"),
        (&f.account, "halvren", "main"),
        (&f.account, "", "main"),
        (&f.account, "halvren/company/salaries", "draft"),
        // The same repository, through another account and written otherwise.
        (&second, "halvren/company/salaries", "main"),
    ] {
        refused(
            f.add(NewSyncSource {
                branch: branch.to_string(),
                ..source_of(account, "Another", folder, class)
            }),
            "overlaps `Halvren company documents`",
        );
    }
    // Beside it, or in another repository: no overlap.
    for (account, name, folder) in [
        (&f.account, "Beside", "halvren/company-archive"),
        // git tells case apart.
        (&f.account, "Case", "halvren/Company"),
        (&elsewhere, "Elsewhere", "halvren/company"),
    ] {
        f.add(source_of(account, name, folder, class)).expect(name);
    }
    // A removed source overlaps nothing.
    remove_sync_source(&f.database, f.workspace, &company, "silviu", SystemIds, NOW)
        .expect("removed");
    f.add(source_of(
        &f.account,
        "Again",
        "halvren/company/salaries",
        class,
    ))
    .expect("after the removal");
}

// ---------------------------------------------------------------------------------------------
// A sync
// ---------------------------------------------------------------------------------------------

#[test]
fn q27_a_sync_is_recorded_before_it_reads_and_one_runs_at_a_time() {
    let f = fixture("one");
    let company = f.company();
    let started = f.try_begin(&company, NOW).expect("sync");
    assert_eq!(started.sync.number, 1);
    assert_eq!(started.sync.status, SyncStatus::Running);
    assert_eq!(started.sync.ended_at, None);
    assert_eq!(started.source.id, company);
    assert_eq!(started.last, None);
    assert_eq!(
        f.events("sync.started"),
        [
            json!({"sync_id": started.sync.id, "sync_source_id": company, "number": 1,
                "started_by": "ON_DEMAND"})
        ]
    );
    refused(f.try_begin(&company, NOW), "already running");
    // Another source syncs meanwhile.
    let other = f.other_source();
    f.try_begin(&other, NOW).expect("its own");
    // Complete only for the repository it saw.
    let sync = started.sync.id;
    refused(f.end(&sync, changed("c1", "t1"), NOW), "repository");
    refused(
        f.try_keep(&sync, Fixture::file("a.md", "early"), NOW),
        "repository",
    );
    record_repository(&f.database, f.under(&sync, NOW), "4711").expect("recorded");
    let ended = f.end(&sync, changed("c1", "t1"), at(5)).expect("complete");
    assert_eq!(ended.status, SyncStatus::Complete);
    assert_eq!(ended.found, Some(SyncFound::Changed));
    assert_eq!(ended.commit_id, Some(id_of("c1")));
    assert_eq!(ended.ended_at, Some(at(5)));
    assert_eq!(f.events("sync.completed").len(), 1);
    // Closed once: nothing more is written under it.
    refused(f.end(&sync, changed("c2", "t2"), at(6)), "not running");
    refused(
        f.try_keep(&sync, Fixture::file("a.md", "late"), at(6)),
        "not running",
    );
    assert_eq!(f.try_begin(&company, at(7)).expect("next").sync.number, 2);
    // Unknown, or another workspace's: the same answer.
    for (workspace, id) in [(f.workspace, "nothing"), (f.other, company.as_str())] {
        let result = begin_sync(
            &f.database,
            workspace,
            id,
            SyncId::new(&mut SystemIds),
            SyncStartedBy::OnDemand,
            event(),
            at(8),
        );
        assert!(
            matches!(result, Err(LedgerError::UnknownSyncSource)),
            "{result:?}"
        );
    }
    let history = syncs(&f.reader(), f.workspace, &company, 10).expect("history");
    assert_eq!(history.iter().map(|s| s.number).collect::<Vec<_>>(), [2, 1]);
    assert!(
        syncs(&f.reader(), f.other, &company, 10)
            .expect("history")
            .is_empty()
    );
}

#[test]
fn q27_the_last_state_is_offered_only_after_a_complete_sync() {
    let f = fixture("state");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one")], NOW);
    // Unchanged: the state stays, and is offered again.
    let second = f.try_begin(&company, at(1)).expect("second");
    assert_eq!(second.last, Some(state("c1", "c1")));
    let ended = f
        .end(&second.sync.id, SyncEnd::NotModified, at(1))
        .expect("304");
    assert_eq!(ended.found, Some(SyncFound::NotModified));
    assert_eq!(ended.commit_id, Some(id_of("c1")));
    // The folder is the same at another commit: that commit and its etag are kept.
    let third = f.begin(&company, at(2));
    f.end(
        &third,
        SyncEnd::SameFolder {
            commit_id: id_of("c2"),
            etag: None,
        },
        at(2),
    )
    .expect("same folder");
    let fourth = f.try_begin(&company, at(3)).expect("fourth");
    assert_eq!(
        fourth.last,
        Some(SyncedState {
            commit_id: id_of("c2"),
            tree_id: Some(id_of("c1")),
            etag: None,
        })
    );
    // Incomplete: whatever it read, the next sync starts from nothing known.
    f.incomplete(&fourth.sync.id, SyncStop::ListingNotWhole, at(3));
    let fifth = f.try_begin(&company, at(4)).expect("fifth");
    assert_eq!(fifth.last, None);
    record_repository(&f.database, f.under(&fifth.sync.id, at(4)), "4711").expect("the same");
    // So it can end neither as unchanged nor as the same folder.
    for end in [
        SyncEnd::NotModified,
        SyncEnd::SameFolder {
            commit_id: id_of("c2"),
            etag: None,
        },
    ] {
        refused(f.end(&fifth.sync.id, end, at(4)), "nothing to compare with");
    }
    f.end(&fifth.sync.id, changed("c2", "t2"), at(4))
        .expect("complete");
    assert_eq!(
        f.try_begin(&company, at(5)).expect("sixth").last,
        Some(state("c2", "t2"))
    );
    // An etag that is no plain header value is not kept: the next sync asks without one.
    for (n, etag) in ["a\nb", "", &"x".repeat(257)].into_iter().enumerate() {
        let when = at(10 + i64::try_from(n).expect("small"));
        let open = f.last_sync(&company).id;
        f.incomplete(&open, SyncStop::Failed, when);
        let sync = f.begin(&company, when);
        let end = SyncEnd::Changed {
            state: SyncedState {
                etag: Some(etag.to_string()),
                ..state("c3", "t3")
            },
            skipped: Vec::new(),
            other_types: 0,
        };
        f.end(&sync, end, when).expect("complete");
        let next = f.try_begin(&company, when).expect("next");
        assert_eq!(next.last.expect("state").etag, None, "{etag:?}");
        // So no answer can say that nothing changed since.
        refused(
            f.end(&next.sync.id, SyncEnd::NotModified, when),
            "no `etag`",
        );
    }
}

#[test]
fn q27_a_sync_that_changed_something_does_not_end_as_unchanged() {
    let f = fixture("unchanged");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one")], NOW);
    let sync = f.begin(&company, at(1));
    f.keep(&sync, "a.md", "two", at(1));
    for end in [
        SyncEnd::NotModified,
        SyncEnd::SameFolder {
            commit_id: id_of("c2"),
            etag: None,
        },
    ] {
        refused(f.end(&sync, end, at(1)), "changed documents");
    }
    f.end(&sync, changed("c2", "t2"), at(1)).expect("changed");
    // An id is forty lowercase hexadecimal digits, or it is no id.
    let sync = f.begin(&company, at(2));
    for bad in ["", "abc", &"A".repeat(40), &"g".repeat(40)] {
        let words = "40 lowercase hexadecimal digits";
        for (commit_id, tree_id) in [
            (bad.to_string(), None),
            (id_of("c3"), Some(bad.to_string())),
        ] {
            let state = SyncedState {
                commit_id,
                tree_id,
                etag: None,
            };
            let end = SyncEnd::Changed {
                state,
                skipped: Vec::new(),
                other_types: 0,
            };
            refused(f.end(&sync, end, at(2)), words);
        }
        refused(
            f.end(
                &sync,
                SyncEnd::SameFolder {
                    commit_id: bad.to_string(),
                    etag: None,
                },
                at(2),
            ),
            words,
        );
    }
}

#[test]
fn q28_another_repository_under_the_same_name_is_refused() {
    let f = fixture("repository");
    let company = f.company();
    // The first sync that sees the repository records it, also when it is then cut off.
    let first = f.begin(&company, NOW);
    f.keep(&first, "a.md", "one", NOW);
    f.incomplete(&first, SyncStop::Failed, NOW);
    let second = f.try_begin(&company, at(1)).expect("second").sync.id;
    let record = |id: &str| record_repository(&f.database, f.under(&second, at(1)), id);
    refused(record("4712"), "another repository");
    // Not yet seen by this sync: it cannot be complete, whatever it found.
    refused(f.end(&second, changed("c1", "t1"), at(1)), "repository");
    record("4711").expect("the same");
    f.end(&second, changed("c1", "t1"), at(1))
        .expect("complete");
    let source = sync_source(&f.reader(), f.workspace, &company)
        .expect("read")
        .expect("there");
    assert_eq!(source.repository_id.as_deref(), Some("4711"));
    assert_eq!(f.events("sync.repository_recorded").len(), 1);
    let third = f.try_begin(&company, at(2)).expect("third").sync.id;
    let same = SyncEnd::SameFolder {
        commit_id: id_of("c2"),
        etag: None,
    };
    refused(f.end(&third, same, at(2)), "repository");
    for bad in ["", "a b", "47\n11", &"9".repeat(65)] {
        refused(
            record_repository(&f.database, f.under(&third, at(2)), bad),
            "repository's id",
        );
    }
}

/// T9.5's independent review, finding 3: a repository renamed on the service is still the same
/// one, so a source added by its new name is caught by the repository's id, before anything of it
/// is kept.
#[test]
fn q28_a_renamed_repository_is_still_the_same_one() {
    let f = fixture("renamed-repository");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one")], NOW);
    let renamed = account(&f.database, f.workspace, "renamed", "halvren/documents-2");
    let salaries = f
        .add(source_of(
            &renamed,
            "Salaries",
            "halvren/company/salaries",
            DataClass::Confidential,
        ))
        .expect("its repository is not known yet");
    let sync = f.try_begin(&salaries, at(1)).expect("sync").sync.id;
    let record = |sync: &str, id: &str| record_repository(&f.database, f.under(sync, at(1)), id);
    refused(
        record(&sync, "4711"),
        "overlaps `Halvren company documents`",
    );
    refused(
        f.try_keep(&sync, Fixture::file("a.md", "x"), at(1)),
        "repository",
    );
    let read = |id: &str| {
        sync_source(&f.reader(), f.workspace, id)
            .expect("read")
            .expect("there")
    };
    assert_eq!(read(&salaries).repository_id, None);
    f.incomplete(&sync, SyncStop::Overlap, at(1));
    assert_eq!(f.last_sync(&salaries).because, Some(SyncStop::Overlap));
    // Beside it in the same repository, or the same folder of another one: no overlap.
    let beside = f
        .add(source_of(&renamed, "Beside", "other", DataClass::Public))
        .expect("added");
    let sync = f.try_begin(&beside, at(1)).expect("sync").sync.id;
    record(&sync, "4711").expect("beside it");
    // Another service's ids are its own, and another workspace's sources are not named.
    let elsewhere = add_account(
        &f.database,
        f.workspace,
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: "elsewhere".to_string(),
            connector: "other".to_string(),
            destination: "halvren/documents".to_string(),
        },
        event(),
        NOW,
    )
    .expect("account")
    .id;
    let there = f
        .add(source_of(&elsewhere, "There", "", DataClass::Public))
        .expect("another service's");
    let sync = f.try_begin(&there, at(1)).expect("sync").sync.id;
    record(&sync, "4711").expect("the same id, elsewhere");
    let theirs = account(&f.database, f.other, "theirs", "halvren/documents");
    let company_too = source_of(
        &theirs,
        "Halvren company documents",
        "halvren/company",
        DataClass::Public,
    );
    let theirs = add_sync_source(&f.database, f.other, company_too, event(), NOW)
        .expect("another workspace's source neither overlaps nor is named")
        .id;
    let sync = begin_sync(
        &f.database,
        f.other,
        &theirs,
        SyncId::new(&mut SystemIds),
        SyncStartedBy::OnDemand,
        event(),
        at(1),
    )
    .expect("sync");
    let under = UnderSync {
        workspace: f.other,
        ..f.under(&sync.sync.id, at(1))
    };
    record_repository(&f.database, under, "4711").expect("theirs");
    // A removed source overlaps nothing.
    remove_sync_source(
        &f.database,
        f.workspace,
        &company,
        "silviu",
        SystemIds,
        at(2),
    )
    .expect("removed");
    let sync = f.begin(&salaries, at(3));
    f.keep(&sync, "a.md", "x", at(3));
}

// ---------------------------------------------------------------------------------------------
// The files
// ---------------------------------------------------------------------------------------------

#[test]
fn q27_each_change_of_a_file_is_a_version_a_removal_or_a_return() {
    let f = fixture("files");
    let company = f.company();
    f.synced(
        &company,
        "c1",
        &[("a.md", "one\n\nand more"), ("it/b.md", "b")],
        NOW,
    );
    assert_eq!(
        f.versions(&company, "a.md"),
        [(1, "INTERNAL".to_string(), 1, "one|and more".to_string())],
        "the source's class, and untrusted"
    );
    // One changed, one added, one gone.
    let sync = f.begin(&company, at(1));
    assert_eq!(f.keep(&sync, "a.md", "two", at(1)), [FileChange::Version]);
    assert_eq!(f.keep(&sync, "c.md", "c", at(1)), [FileChange::New]);
    let removal = f.remove(&sync, "it/b.md", at(1));
    f.end(&sync, changed("c2", "t2"), at(1)).expect("complete");
    assert_eq!(
        f.files(&company),
        [
            ("a.md".to_string(), None),
            ("c.md".to_string(), None),
            ("it/b.md".to_string(), Some(RemovalReason::Gone)),
        ]
    );
    let did = sync_changes(&f.reader(), f.workspace, &sync).expect("changes");
    assert_eq!(
        did.iter()
            .map(|c| (c.path.as_str(), c.change, c.version, c.removal_id.clone()))
            .collect::<Vec<_>>(),
        [
            ("a.md", FileChange::Version, 2, None),
            ("c.md", FileChange::New, 1, None),
            ("it/b.md", FileChange::Removed, 1, Some(removal.clone())),
        ]
    );
    // Changed back: a third version (ADR-036, 8). And the file is there again with the bytes it
    // had: the same document, with no new version, and nothing to read.
    let sync = f.begin(&company, at(2));
    assert_eq!(
        f.keep(&sync, "a.md", "one\n\nand more", at(2)),
        [FileChange::Version]
    );
    let files = synced_files(&f.reader(), f.workspace, &company).expect("files");
    assert_eq!(files[2].blob_id, Some(id_of("b")));
    f.back(&sync, "it/b.md", "b").expect("back");
    f.end(&sync, changed("c3", "t3"), at(2)).expect("complete");
    assert_eq!(f.versions(&company, "a.md").len(), 3);
    assert_eq!(f.versions(&company, "it/b.md").len(), 1);
    assert_eq!(f.files(&company)[2].1, None);
    let did = sync_changes(&f.reader(), f.workspace, &sync).expect("changes");
    assert_eq!(did[1].change, FileChange::Back);
    assert_eq!(did[1].removal_id, Some(removal));
    // Removed, then there with other bytes: back, and a new version.
    let sync = f.begin(&company, at(3));
    f.try_remove(&sync, "it/b.md", RemovalReason::TooLarge, at(3))
        .expect("removed");
    f.end(&sync, changed("c4", "t4"), at(3)).expect("complete");
    let sync = f.begin(&company, at(4));
    assert_eq!(
        f.keep(&sync, "it/b.md", "b, again", at(4)),
        [FileChange::Back, FileChange::Version]
    );
    f.end(&sync, changed("c5", "t5"), at(4)).expect("complete");
    assert_eq!(f.versions(&company, "it/b.md").len(), 2);
    assert_eq!(f.files(&company)[2].1, None);
    // Each is an event that names the sync, the path and the change, on a chain that verifies.
    let kept = f.events("sync.document_kept");
    assert_eq!(kept.len(), 6);
    assert_eq!(kept[5]["sync_id"], json!(sync));
    assert_eq!(kept[5]["changes"], json!(["BACK", "VERSION"]));
    assert_eq!(kept[5]["path"], "it/b.md");
    assert_eq!(kept[5]["version"], 2);
    assert_eq!(
        kept[5]["removal_id"],
        f.events("sync.document_removed")[1]["removal_id"],
        "the removal it ends"
    );
    assert_eq!(kept[4]["removal_id"], Value::Null);
    assert_eq!(kept[5]["sha256"], hex(&Sha256::digest(b"b, again")));
    assert_eq!(f.events("sync.document_back").len(), 1);
    assert_eq!(f.events("sync.document_removed").len(), 2);
    let check = verify_chain(&f.reader(), &StreamId::Workspace(f.workspace)).expect("chain");
    assert!(check.broken.is_none(), "{check:?}");
}

#[test]
fn q27_the_same_state_again_makes_nothing_new() {
    let f = fixture("again");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one"), ("b.md", "b")], NOW);
    let before = f.counts();
    let sync = f.begin(&company, at(1));
    assert!(f.keep(&sync, "a.md", "one", at(1)).is_empty());
    assert!(f.keep(&sync, "b.md", "b", at(1)).is_empty());
    f.end(&sync, changed("c1", "c1"), at(1)).expect("complete");
    assert_eq!(f.counts(), before);
    assert_eq!(f.events("sync.document_kept").len(), 2);
    // A file not removed is not brought back, and one that is not as it was is read first.
    let sync = f.begin(&company, at(2));
    refused(f.back(&sync, "a.md", "one"), "not removed");
    refused(f.back(&sync, "none.md", "one"), "not removed");
    f.remove(&sync, "a.md", at(2));
    refused(f.back(&sync, "a.md", "other bytes"), "read it first");
    // Removed once.
    for (path, words) in [("a.md", "already removed"), ("none.md", "no document")] {
        refused(f.try_remove(&sync, path, RemovalReason::Gone, at(2)), words);
    }
}

#[test]
fn q27_a_file_that_is_no_text_is_remembered_so_it_is_not_read_again() {
    let f = fixture("text");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    f.keep(&sync, "a.md", "one", NOW);
    for path in ["a.md", "b.md"] {
        f.refuse_text(&sync, path, "no text").expect("refused");
    }
    f.end(&sync, changed("c1", "t1"), NOW).expect("complete");
    let files = synced_files(&f.reader(), f.workspace, &company).expect("files");
    // `a.md` was kept: an old version is never left looking current.
    assert_eq!(files[0].path, "a.md");
    assert_eq!(files[0].blob_id, Some(id_of("one")));
    assert_eq!(files[0].refused_blob_id, Some(id_of("no text")));
    assert_eq!(files[0].removed, Some(RemovalReason::NotUtf8));
    // `b.md` never was: no document is made of it.
    assert_eq!(files[1].blob_id, None);
    assert_eq!(files[1].refused_blob_id, Some(id_of("no text")));
    assert_eq!(files[1].source_id, None);
    assert_eq!(files[1].removed, None);
    assert_eq!(f.count("sources"), 1);
    let said = || {
        (
            f.events("sync.document_removed").len(),
            f.events("sync.file_refused").len(),
        )
    };
    assert_eq!(said(), (1, 1));
    assert_eq!(
        f.events("sync.document_removed")[0]["reason"],
        json!("NOT_UTF8")
    );
    // The same refused bytes again change nothing.
    let before = f.counts();
    let sync = f.begin(&company, at(1));
    f.refuse_text(&sync, "a.md", "no text").expect("the same");
    assert_eq!(f.counts(), before);
    assert_eq!(said(), (1, 1));
    // Text again, as it was: the same document.
    f.back(&sync, "a.md", "one").expect("back");
    assert_eq!(f.versions(&company, "a.md").len(), 1);
    assert_eq!(f.files(&company)[0].1, None);
    // Gone, and there again as no text: still the removal it was, and the file is remembered.
    f.remove(&sync, "a.md", at(1));
    f.refuse_text(&sync, "a.md", "still no text")
        .expect("refused");
    let files = synced_files(&f.reader(), f.workspace, &company).expect("files");
    assert_eq!(files[0].removed, Some(RemovalReason::Gone));
    assert_eq!(files[0].refused_blob_id, Some(id_of("still no text")));
    assert_eq!(said(), (2, 2));
}

/// ADR-036 (9): a file's version, passages, blob id and event are one transaction, and so is
/// each removal. The event is written last, so refusing it shows that nothing else stays.
#[test]
fn q27_a_file_or_a_removal_is_whole_or_absent() {
    let f = fixture("whole");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    f.keep(&sync, "a.md", "one", NOW);
    let state_of = || (f.counts(), f.count("events"), f.last_sync(&company));
    let before = state_of();
    let refuse_events = |on: bool| {
        let sql = if on {
            "CREATE TRIGGER no_events BEFORE INSERT ON events
             BEGIN SELECT RAISE(ABORT, 'cut off'); END;"
        } else {
            "DROP TRIGGER no_events;"
        };
        f.database
            .writer()
            .write(move |tx| Ok(tx.execute_batch(sql)?))
            .expect("trigger");
    };
    refuse_events(true);
    let remove_source =
        || remove_sync_source(&f.database, f.workspace, &company, "silviu", SystemIds, NOW);
    for (what, result) in [
        (
            "a version",
            f.try_keep(&sync, Fixture::file("a.md", "two"), NOW)
                .map(|_| ()),
        ),
        (
            "a file",
            f.try_keep(&sync, Fixture::file("new.md", "new"), NOW)
                .map(|_| ()),
        ),
        (
            "a removal",
            f.try_remove(&sync, "a.md", RemovalReason::Gone, NOW)
                .map(|_| ()),
        ),
        ("a refused file", f.refuse_text(&sync, "a.md", "no text")),
        (
            "the end",
            f.end(&sync, changed("c1", "t1"), NOW).map(|_| ()),
        ),
        ("the source", remove_source().map(|_| ())),
    ] {
        let said = result.expect_err(what).to_string();
        assert!(said.contains("cut off"), "{what}: {said}");
        assert_eq!(state_of(), before, "{what}");
    }
    refuse_events(false);
    f.keep(&sync, "a.md", "two", NOW);
    f.remove(&sync, "a.md", NOW);
    assert_eq!(f.versions(&company, "a.md").len(), 2);
}

/// ADR-036 (5): a name that is no plain path in the folder makes no document, even if the
/// listing's own check let it through.
#[test]
fn q28_no_hostile_name_becomes_a_document() {
    let f = fixture("names");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    for path in [
        "",
        "../outside.md",
        "a/../../b.md",
        "/etc/a.md",
        "C:/a.md",
        "C:a.md",
        "a\\b.md",
        "..\\b.md",
        "NUL.md",
        "com1.txt",
        "a.md:stream",
        "a.md.",
        "a /b.md",
        "a//b.md",
        "a\u{202E}dm.md",
        "a\u{200B}.md",
        "a\nb.md",
        "a\u{2028}b.md",
        "a\u{2029}b.md",
        "a\u{2800}b.md",
    ] {
        assert!(check_synced_path(path).is_err(), "{path:?}");
        refused(
            f.try_keep(&sync, Fixture::file(path, "x"), NOW),
            "is not kept",
        );
        refused(f.refuse_text(&sync, path, "x"), "is not kept");
        refused(f.back(&sync, path, "x"), "is not kept");
    }
    for blob in ["", "abc", &"A".repeat(40)] {
        let file = SyncedFile {
            blob_id: blob.to_string(),
            ..Fixture::file("a.md", "x")
        };
        refused(
            f.try_keep(&sync, file, NOW),
            "40 lowercase hexadecimal digits",
        );
    }
    assert_eq!((f.count("sources"), f.count("synced_files")), (0, 0));
    // A space of another width shows as a space: it hides nothing.
    for path in [
        "a.md",
        "it/b c.txt",
        "é/ă.csv",
        "deep/er/x.json",
        "a\u{A0}b.md",
        "a\u{3000}b.md",
    ] {
        assert_eq!(check_synced_path(path), Ok(()), "{path}");
    }
    // Another workspace writes nothing under this sync.
    let under = UnderSync {
        workspace: f.other,
        ..f.under(&sync, NOW)
    };
    refused(
        keep_synced_file(&f.database, under, Fixture::file("a.md", "x")),
        "not running",
    );
}

#[test]
fn q27_a_renamed_file_is_a_removed_document_and_a_new_one_with_a_hint() {
    let f = fixture("renamed");
    let company = f.company();
    f.synced(
        &company,
        "c1",
        &[("a.md", "one"), ("b.md", "b"), ("c.md", "c")],
        NOW,
    );
    let sync = f.begin(&company, at(1));
    f.keep(&sync, "a-2026.md", "one", at(1));
    f.keep(&sync, "new.md", "new", at(1));
    f.remove(&sync, "a.md", at(1));
    f.remove(&sync, "b.md", at(1));
    f.end(&sync, changed("c2", "t2"), at(1)).expect("complete");
    assert_eq!(
        same_content_in_sync(&f.reader(), f.workspace, &sync).expect("hint"),
        [("a.md".to_string(), "a-2026.md".to_string())]
    );
    // It is a hint: the new document starts at version 1, and the old one is removed.
    assert_eq!(f.versions(&company, "a-2026.md").len(), 1);
    assert_eq!(
        f.files(&company)[1],
        ("a.md".to_string(), Some(RemovalReason::Gone))
    );
    // Another workspace is told nothing of it.
    let reader = f.reader();
    assert!(
        same_content_in_sync(&reader, f.other, &sync)
            .expect("hint")
            .is_empty()
    );
    assert!(
        sync_changes(&reader, f.other, &sync)
            .expect("changes")
            .is_empty()
    );
    assert!(
        synced_files(&reader, f.other, &company)
            .expect("files")
            .is_empty()
    );
}

/// A document with a new version that is what a removed one held was not renamed: it was there.
#[test]
fn q27_a_new_version_is_no_renamed_file() {
    let f = fixture("not-renamed");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one"), ("b.md", "b")], NOW);
    let sync = f.begin(&company, at(1));
    f.keep(&sync, "b.md", "one", at(1));
    f.remove(&sync, "a.md", at(1));
    f.end(&sync, changed("c2", "t2"), at(1)).expect("complete");
    let hint = same_content_in_sync(&f.reader(), f.workspace, &sync).expect("hint");
    assert_eq!(hint, Vec::new());
}

/// T9.5's independent review, finding 8: a later build may refuse a name an earlier one kept.
/// Its document is then removed, as ADR-036 (5) says, and no version of it is kept.
#[test]
fn q28_a_document_under_a_name_refused_now_is_still_removed() {
    let f = fixture("refused-later");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one")], NOW);
    let (from, to) = (
        format!("sync:{company}/a.md"),
        format!("sync:{company}/a\u{200B}.md"),
    );
    f.database
        .writer()
        .write(move |tx| {
            tx.execute(
                "UPDATE sources SET origin = ?2 WHERE origin = ?1",
                params![from, to],
            )?;
            tx.execute("UPDATE synced_files SET path = ?1", params!["a\u{200B}.md"])?;
            Ok(())
        })
        .expect("as another build left it");
    let sync = f.begin(&company, at(1));
    refused(
        f.try_keep(&sync, Fixture::file("a\u{200B}.md", "two"), at(1)),
        "is not kept",
    );
    f.try_remove(&sync, "a\u{200B}.md", RemovalReason::RefusedName, at(1))
        .expect("removed");
    assert_eq!(
        f.files(&company),
        [("a\u{200B}.md".to_string(), Some(RemovalReason::RefusedName))]
    );
}

#[test]
fn q27_what_a_listing_left_out_is_counted_and_the_first_named() {
    let f = fixture("skipped");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    let mut skipped = vec![SkippedFile {
        path: format!("{}.md", "x".repeat(400)),
        reason: RemovalReason::TooLarge,
        refusal: None,
    }];
    skipped.extend((0..130).map(|n| SkippedFile {
        path: format!("links/{n:03}.md"),
        reason: RemovalReason::Link,
        refusal: None,
    }));
    let end = SyncEnd::Changed {
        state: state("c1", "t1"),
        skipped,
        other_types: 7,
    };
    let ended = f.end(&sync, end, NOW).expect("complete");
    let left_out = ended.skipped.expect("left out");
    assert_eq!(left_out.other_types, 7);
    assert_eq!(
        left_out.counts,
        [(RemovalReason::TooLarge, 1), (RemovalReason::Link, 130)]
            .into_iter()
            .collect()
    );
    assert_eq!(left_out.first.len(), 100);
    assert_eq!(left_out.first[0].reason, RemovalReason::TooLarge);
    assert_eq!(left_out.first[0].path.chars().count(), 201);
    assert!(left_out.first[0].path.ends_with('…'));
    assert_eq!(left_out.first[1].path, "links/000.md");
    assert_eq!(f.last_sync(&company).skipped, Some(left_out));
}

// ---------------------------------------------------------------------------------------------
// Files a reader reads (M10 T10.7; ADR-037, 9)
// ---------------------------------------------------------------------------------------------

/// What version `reader` of the reader said of a file it does not read.
fn not_read(why: Why, reader: &str) -> RefusedBytes {
    RefusedBytes::NotRead(RefusedBy {
        refusal: Refusal {
            why,
            at: Some(At::Page(2)),
        },
        reader: reader.to_string(),
    })
}

#[test]
fn q29_a_synced_file_that_was_read_is_kept_whole_with_its_reading() {
    let f = fixture("read-file");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    let keep = |file| f.try_keep(&sync, file, NOW).expect("kept");
    assert_eq!(
        keep(Fixture::pdf("policy.pdf", "Backups run at night.", "1")),
        [FileChange::New]
    );
    let source_id = synced_files(&f.reader(), f.workspace, &company).expect("files")[0]
        .source_id
        .clone()
        .expect("a document");
    let reading = kept_reading(&f.reader(), &source_id)
        .expect("read")
        .expect("there");
    assert_eq!(
        (reading.format, reading.reader.as_str()),
        (Format::Pdf, "1")
    );
    let passage: (String, String, String) = f
        .reader()
        .query_row(
            "SELECT text, place_json, marks FROM passages WHERE source_id = ?1",
            params![source_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("one passage");
    assert_eq!(passage.0, "Backups run at night.");
    assert_eq!(
        PassagePlace::from_json(&passage.1),
        Some(PassagePlace::Page(3))
    );
    assert_eq!(Mark::of_letters(&passage.2), Some(vec![Mark::White]));
    assert_eq!(f.versions(&company, "policy.pdf")[0].2, 1, "untrusted");
    let kept = &f.events("sync.document_kept")[0];
    assert_eq!(
        kept["reading"],
        json!({"format": "PDF", "reader": "1", "sha256": hex(&reading.sha256)})
    );
    // The same bytes, read by another reader: the version stays as it was read (ADR-037, 9).
    assert_eq!(
        keep(Fixture::pdf("policy.pdf", "Backups run at night.", "2")),
        []
    );
    assert_eq!(f.count("readings"), 1);
    // A text has none, and its event says none.
    keep(Fixture::file("notes.md", "one"));
    assert_eq!(f.count("readings"), 1);
    assert_eq!(f.events("sync.document_kept")[1].get("reading"), None);
}

#[test]
fn q29_a_file_the_reader_refuses_is_removed_with_its_refusal() {
    let f = fixture("refused-file");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    f.try_keep(&sync, Fixture::pdf("a.pdf", "one", "1"), NOW)
        .expect("kept");
    let damaged = not_read(Why::Damaged, "1");
    for path in ["a.pdf", "b.pdf"] {
        f.refuse(&sync, path, "two", damaged.clone()).expect(path);
    }
    let files = synced_files(&f.reader(), f.workspace, &company).expect("files");
    assert_eq!(files[0].removed, Some(RemovalReason::NotRead));
    assert_eq!(files[0].refused_bytes(), damaged);
    assert_eq!((&files[1].source_id, files[1].removed), (&None, None));
    assert_eq!(files[1].refused_bytes(), damaged);
    let refusal = json!({"why": "DAMAGED", "at": {"page": 2}});
    let removed = &f.events("sync.document_removed")[0];
    assert_eq!(removed["reason"], json!("NOT_READ"));
    assert_eq!(removed["refusal"], refusal);
    let refused_event = &f.events("sync.file_refused")[0];
    assert_eq!(refused_event["refusal"], refusal);
    assert_eq!(refused_event["reader"], json!("1"));
    let changes = sync_changes(&f.reader(), f.workspace, &sync).expect("changes");
    let last = changes.last().expect("the removal");
    assert_eq!(last.reason, Some(RemovalReason::NotRead));
    assert_eq!(last.refusal.map(|refusal| refusal.why), Some(Why::Damaged));
    // The same again: nothing is written.
    let before = f.counts();
    f.refuse(&sync, "a.pdf", "two", damaged).expect("the same");
    assert_eq!(f.counts(), before);
    // Another reader refuses it too: that is remembered, and said once.
    f.refuse(&sync, "b.pdf", "two", not_read(Why::Damaged, "2"))
        .expect("another reader");
    assert_eq!(f.events("sync.file_refused").len(), 2);
}

/// A reader never reads again what it refused; another one does, and so does the same one when
/// it failed itself and the person asks. What was kept is then not also refused.
#[test]
fn q29_bytes_a_reader_refused_are_read_again_by_another() {
    let f = fixture("read-again");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    f.refuse(&sync, "a.pdf", "one", not_read(Why::Scanned, "1"))
        .expect("refused");
    f.refuse(&sync, "b.pdf", "one", not_read(Why::ReaderFailed, "1"))
        .expect("refused");
    f.refuse_text(&sync, "c.md", "one").expect("refused");
    let files = || synced_files(&f.reader(), f.workspace, &company).expect("files");
    let known = |reader, person| -> Vec<bool> {
        let now = ReadingNow { reader, person };
        files()
            .iter()
            .map(|file| file.refused(&id_of("one"), now))
            .collect()
    };
    assert_eq!(known("1", false), [true, true, true]);
    assert_eq!(known("1", true), [true, false, true]);
    assert_eq!(known("2", false), [false, false, true]);
    let now = ReadingNow {
        reader: "1",
        person: false,
    };
    assert!(!files()[0].refused(&id_of("other bytes"), now));
    f.try_keep(&sync, Fixture::pdf("a.pdf", "one", "2"), NOW)
        .expect("read by another");
    let file = files().remove(0);
    assert_eq!(file.blob_id, Some(id_of("one")));
    assert_eq!((file.refused_blob_id, file.refused_by), (None, None));
    // Other bytes of it stay remembered as refused.
    f.refuse(&sync, "b.pdf", "two", not_read(Why::Scanned, "2"))
        .expect("refused");
    f.try_keep(&sync, Fixture::pdf("b.pdf", "three", "2"), NOW)
        .expect("kept");
    assert_eq!(files()[1].refused_blob_id, Some(id_of("two")));
    // Until a whole listing does not name them: the document stays, a file never kept is gone.
    let said = || (f.count("sources"), f.count("document_removals"));
    let before = (said(), f.count("events"));
    let forget = |path: &str, text: &str| {
        let under = f.under(&sync, NOW);
        forget_refused_bytes(&f.database, under, path, &id_of(text)).expect(path);
    };
    // Bytes refused before others were: those others stay remembered.
    for path in ["b.pdf", "c.md"] {
        forget(path, "older");
    }
    assert_eq!(files()[1].refused_blob_id, Some(id_of("two")));
    assert_eq!(files()[2].refused_blob_id, Some(id_of("one")));
    assert_eq!((said(), f.count("events")), before, "nothing was forgotten");
    forget("b.pdf", "two");
    forget("c.md", "one");
    let paths: Vec<_> = files()
        .into_iter()
        .map(|file| (file.path, file.blob_id, file.refused_blob_id))
        .collect();
    assert_eq!(
        paths,
        [
            ("a.pdf".to_string(), Some(id_of("one")), None),
            ("b.pdf".to_string(), Some(id_of("three")), None),
        ]
    );
    assert_eq!(said(), before.0);
    let forgotten: Vec<_> = f
        .events("sync.refused_bytes_forgotten")
        .iter()
        .map(|event| (event["path"].clone(), event["blob_id"].clone()))
        .collect();
    assert_eq!(
        forgotten,
        [
            (json!("b.pdf"), json!(id_of("two"))),
            (json!("c.md"), json!(id_of("one"))),
        ]
    );
}

/// `NOT_READ` never stands without what the reader said, nor its words beside another reason.
#[test]
fn q29_a_file_is_left_out_as_not_read_only_with_the_refusal() {
    let f = fixture("left-out-read");
    let company = f.company();
    let sync = f.begin(&company, NOW);
    f.keep(&sync, "a.md", "one", NOW);
    refused(
        f.try_remove(&sync, "a.md", RemovalReason::NotRead, NOW),
        "only a reader's refusal",
    );
    let refusal = Refusal {
        why: Why::Password,
        at: None,
    };
    let ending = |reason, refusal| SyncEnd::Changed {
        state: state("c1", "t1"),
        skipped: vec![SkippedFile {
            path: "a.pdf".to_string(),
            reason,
            refusal,
        }],
        other_types: 0,
    };
    for (reason, refusal) in [
        (RemovalReason::NotRead, None),
        (RemovalReason::TooLarge, Some(refusal)),
    ] {
        refused(
            f.end(&sync, ending(reason, refusal), NOW),
            "the reader's refusal",
        );
    }
    f.end(&sync, ending(RemovalReason::NotRead, Some(refusal)), NOW)
        .expect("complete");
    let left_out = f.last_sync(&company).skipped.expect("left out");
    assert_eq!(left_out.counts[&RemovalReason::NotRead], 1);
    assert_eq!(left_out.first[0].refusal, Some(refusal));
}

// ---------------------------------------------------------------------------------------------
// A sync that stops, and what stops the next one
// ---------------------------------------------------------------------------------------------

#[test]
fn q27_a_sync_core_left_open_is_closed_as_incomplete() {
    let f = fixture("interrupted");
    let company = f.company();
    f.synced(&company, "c1", &[("a.md", "one"), ("b.md", "b")], NOW);
    let cut = f.begin(&company, at(1));
    f.keep(&cut, "a.md", "two", at(1));
    // Core stops here. At its next start:
    let closed = close_interrupted_syncs(&f.database, SystemIds, at(2)).expect("closed");
    assert_eq!(closed, std::slice::from_ref(&cut));
    let last = f.last_sync(&company);
    assert_eq!(last.status, SyncStatus::Incomplete);
    assert_eq!(last.because, Some(SyncStop::Interrupted));
    assert_eq!(last.ended_at, Some(at(2)));
    assert_eq!(f.events("sync.incomplete").len(), 1);
    // What it wrote is whole and stays. The next sync takes no shortcut, and reads only what
    // differs from what is kept.
    assert_eq!(f.versions(&company, "a.md").len(), 2);
    assert_eq!(f.try_begin(&company, at(3)).expect("next").last, None);
    let files = synced_files(&f.reader(), f.workspace, &company).expect("files");
    assert_eq!(files[0].blob_id, Some(id_of("two")));
    assert_eq!(files[1].blob_id, Some(id_of("b")));
    // Every open one, of every workspace; then none.
    let theirs = account(&f.database, f.other, "theirs", "theirs/documents");
    let their_source = add_sync_source(
        &f.database,
        f.other,
        source_of(&theirs, "Theirs", "docs", DataClass::Internal),
        event(),
        at(3),
    )
    .expect("theirs");
    begin_sync(
        &f.database,
        f.other,
        &their_source.id,
        SyncId::new(&mut SystemIds),
        SyncStartedBy::Added,
        event(),
        at(3),
    )
    .expect("theirs");
    let close = |when| close_interrupted_syncs(&f.database, SystemIds, when).expect("closed");
    assert_eq!(close(at(4)).len(), 2);
    assert!(close(at(5)).is_empty());
}

#[test]
fn q28_a_rate_limit_is_waited_for_and_nothing_is_tried_before() {
    let f = fixture("rate");
    let company = f.company();
    let limited = |when: i64, until: Option<i64>| {
        let sync = f.begin(&company, at(when));
        let end = SyncEnd::RateLimited {
            until: until.map(at),
            detail: "the service's limit is used up".to_string(),
        };
        let ended = f.end(&sync, end, at(when)).expect("closed");
        assert_eq!(ended.because, Some(SyncStop::RateLimited));
        f.not_before(&company).expect("a time").unix_millis() - NOW.unix_millis()
    };
    // The time the service named.
    assert_eq!(limited(0, Some(90_000)), 90_000);
    let before = f.count("syncs");
    refused(f.try_begin(&company, at(89_999)), "asked to wait");
    assert_eq!(f.count("syncs"), before, "answered without a sync");
    // No time named: one minute, doubled at each failure in a row, up to an hour. The one before
    // was the first in this row.
    let mut now = 90_000;
    for minutes in [2, 4, 8, 16, 32, 60, 60] {
        assert_eq!(limited(now, None) - now, minutes * 60_000);
        now += minutes * 60_000;
    }
    // A complete sync clears the wait and ends the row.
    f.synced(&company, "c1", &[("a.md", "one")], at(now));
    assert_eq!(f.not_before(&company), None);
    assert_eq!(limited(now, None) - now, 60_000);
    // A time already past names none: this computer's clock may run ahead of the service's.
    now += 60_000;
    assert_eq!(limited(now, Some(now)) - now, 120_000);
    now += 120_000;
    // Another failure is no answer that the limit is over: only a complete sync ends the row.
    let sync = f.begin(&company, at(now));
    f.incomplete(&sync, SyncStop::Failed, at(now));
    assert_eq!(limited(now, None) - now, 240_000);
}

/// A time the service names is waited for, up to one day (Silviu, 20 Dec 2026, M9 T9.6): one wrong
/// header, milliseconds for seconds, would otherwise stop every source of the account for years.
#[test]
fn q28_a_time_named_far_away_is_waited_for_one_day_at_most() {
    const DAY: i64 = 86_400_000;
    let f = fixture("far");
    let company = f.company();
    let limited = |when: i64, until: i64| {
        let sync = f.begin(&company, at(when));
        let end = SyncEnd::RateLimited {
            until: Some(at(until)),
            detail: "the service's limit is used up".to_string(),
        };
        f.end(&sync, end, at(when)).expect("closed");
        f.not_before(&company).expect("a time").unix_millis() - NOW.unix_millis() - when
    };
    assert_eq!(limited(0, DAY), DAY, "a day is waited for whole");
    assert_eq!(
        limited(DAY, DAY + DAY + 1),
        DAY,
        "one millisecond more is cut"
    );
    let years = 1_000 * DAY;
    assert_eq!(limited(2 * DAY, years), DAY);
    refused(f.try_begin(&company, at(3 * DAY - 1)), "asked to wait");
    f.try_begin(&company, at(3 * DAY)).expect("after one day");
}

/// The service limits and refuses a token, not a folder: what it answered one source holds for
/// every source of that account (T9.5's independent review, finding 6).
#[test]
fn q28_a_rate_limit_holds_for_every_source_of_the_account() {
    let f = fixture("rate-account");
    let (company, other) = (f.company(), f.other_source());
    let second = account(&f.database, f.workspace, "second", "halvren/other");
    let elsewhere = f
        .add(source_of(&second, "Elsewhere", "", DataClass::Public))
        .expect("another account's");
    let sync = f.begin(&company, NOW);
    let end = SyncEnd::RateLimited {
        until: Some(at(90_000)),
        detail: "the service's limit is used up".to_string(),
    };
    f.end(&sync, end, NOW).expect("closed");
    refused(f.try_begin(&other, at(1)), "asked to wait");
    assert_eq!(f.not_before(&other), Some(at(90_000)));
    f.try_begin(&elsewhere, at(1)).expect("its own account");
    // Removing the source and adding it again is no way around the wait.
    remove_sync_source(
        &f.database,
        f.workspace,
        &company,
        "silviu",
        SystemIds,
        at(2),
    )
    .expect("removed");
    let again = f.company();
    refused(f.try_begin(&again, at(3)), "asked to wait");
    let sync = f.begin(&again, at(90_000));
    f.begin(&other, at(90_000));
    // Nor around the growing wait: the limits in a row are the account's.
    let limited = |sync: &str, until: Option<i64>, when: i64| {
        let end = SyncEnd::RateLimited {
            until: until.map(at),
            detail: "the service's limit is used up".to_string(),
        };
        f.end(sync, end, at(when)).expect("closed");
        f.not_before(&other).expect("a time").unix_millis() - NOW.unix_millis() - when
    };
    assert_eq!(limited(&sync, None, 90_000), 120_000);
    remove_sync_source(
        &f.database,
        f.workspace,
        &again,
        "silviu",
        SystemIds,
        at(90_001),
    )
    .expect("removed");
    let third = f.company();
    let sync = f.begin(&third, at(210_000));
    assert_eq!(limited(&sync, None, 210_000), 240_000);
}

/// One limit, answered to several syncs of the account that were already running, is one: the
/// wait is the first one's, not doubled for each (T9.5's independent review, finding 16).
#[test]
fn q28_one_limit_told_to_several_running_syncs_counts_once() {
    let f = fixture("at-once");
    let limited = |sync: &str, when: i64| {
        let end = SyncEnd::RateLimited {
            until: None,
            detail: "the service's limit is used up".to_string(),
        };
        f.end(sync, end, at(when)).expect("closed");
    };
    let sources = ["a", "b", "c", "d"].map(|folder| {
        let source = source_of(&f.account, folder, folder, DataClass::Internal);
        f.add(source).expect("source")
    });
    let syncs = sources.clone().map(|source| f.begin(&source, NOW));
    for (when, sync) in (0_i64..).zip(&syncs) {
        limited(sync, when);
        assert_eq!(f.not_before(&sources[0]), Some(at(60_000)));
    }
    // The next one is the second in a row.
    limited(&f.begin(&sources[0], at(60_000)), 60_000);
    assert_eq!(f.not_before(&sources[1]), Some(at(180_000)));
}

/// What one account waits for, another one does not, also of another workspace; and what ends a
/// row of limits ends only its own.
#[test]
fn q28_an_accounts_wait_is_its_own() {
    let f = fixture("own-wait");
    let ours = f.company();
    let second = account(&f.database, f.workspace, "second", "halvren/other");
    let beside = f
        .add(source_of(&second, "Beside", "beside", DataClass::Public))
        .expect("another account's");
    let theirs = account(&f.database, f.other, "theirs", "halvren/documents");
    let their_source = source_of(&theirs, "Theirs", "", DataClass::Public);
    let their_source = add_sync_source(&f.database, f.other, their_source, event(), NOW)
        .expect("another workspace's")
        .id;
    let limited = || SyncEnd::RateLimited {
        until: None,
        detail: "the service's limit is used up".to_string(),
    };
    let their_wait = |when: i64| {
        let begun = begin_sync(
            &f.database,
            f.other,
            &their_source,
            SyncId::new(&mut SystemIds),
            SyncStartedBy::OnDemand,
            event(),
            at(when),
        )
        .expect("theirs");
        let under = UnderSync {
            workspace: f.other,
            ..f.under(&begun.sync.id, at(when))
        };
        end_sync(&f.database, under, limited()).expect("limited");
        let source = sync_source(&f.reader(), f.other, &their_source).expect("read");
        let until = source.expect("there").not_before.expect("a time");
        until.unix_millis() - NOW.unix_millis() - when
    };
    let beside_wait = |when: i64| {
        f.end(&f.begin(&beside, at(when)), limited(), at(when))
            .expect("limited");
        f.not_before(&beside).expect("a time").unix_millis() - NOW.unix_millis() - when
    };
    assert_eq!((beside_wait(0), their_wait(0)), (60_000, 60_000));
    // Ours syncs whole meanwhile: no wait of theirs, and no end of their rows.
    f.synced(&ours, "c1", &[("a.md", "one")], at(1));
    assert_eq!(
        (beside_wait(60_000), their_wait(60_000)),
        (120_000, 120_000)
    );
}

/// Two sources of one account sync at the same time, and the service answers them differently:
/// what one was told to wait for stays, whatever the other one ends with.
#[test]
fn q28_a_wait_stays_when_another_source_of_the_account_ends_otherwise() {
    let f = fixture("beside");
    let (one, two) = (f.company(), f.other_source());
    let limited = |until: i64| SyncEnd::RateLimited {
        until: Some(at(until)),
        detail: "the service's limit is used up".to_string(),
    };
    let both = |when: i64| (f.begin(&one, at(when)), f.begin(&two, at(when)));
    let refused_both = |when: i64, words: &str| {
        refused(f.try_begin(&one, at(when)), words);
        refused(f.try_begin(&two, at(when)), words);
    };
    // The other one completes.
    let (first, second) = both(0);
    f.end(&first, limited(90_000), at(1)).expect("limited");
    f.end(&second, changed("c1", "t1"), at(2))
        .expect("complete");
    refused_both(3, "asked to wait");
    // The other one is told a shorter time.
    let (first, second) = both(90_000);
    f.end(&first, limited(200_000), at(90_001))
        .expect("limited");
    f.end(&second, limited(100_000), at(90_002))
        .expect("limited");
    refused_both(150_000, "asked to wait");
    // The account is refused for one: for both, also once the first one is removed.
    let (first, second) = both(200_000);
    f.incomplete(&first, SyncStop::Account, at(200_001));
    f.end(&second, changed("c2", "t2"), at(200_002))
        .expect("complete");
    refused_both(200_003, "new token");
    remove_sync_source(
        &f.database,
        f.workspace,
        &one,
        "silviu",
        SystemIds,
        at(200_004),
    )
    .expect("removed");
    refused(f.try_begin(&two, at(200_005)), "new token");
    let ready = account_has_new_token(&f.database, f.workspace, &f.account, event(), at(200_006));
    assert_eq!(ready.expect("token"), std::slice::from_ref(&two));
    f.try_begin(&two, at(200_007)).expect("with the new token");
}

#[test]
fn q28_an_account_that_fails_is_waited_for_until_the_person_enters_a_token() {
    let f = fixture("account");
    let company = f.company();
    let other = f.other_source();
    let sync = f.try_begin(&company, NOW).expect("sync").sync.id;
    f.incomplete(&sync, SyncStop::Account, NOW);
    // Neither it nor another source of the account sends anything with that token.
    refused(f.try_begin(&company, at(1)), "new token");
    refused(f.try_begin(&other, at(1)), "new token");
    assert_eq!(f.count("syncs"), 1);
    // The person enters one: no sync starts by itself.
    let entered = |when| {
        account_has_new_token(&f.database, f.workspace, &f.account, event(), when).expect("token")
    };
    // Never from another workspace.
    let ready = account_has_new_token(&f.database, f.other, &f.account, event(), at(2));
    assert!(ready.expect("none").is_empty());
    refused(f.try_begin(&company, at(2)), "new token");
    assert_eq!(entered(at(2)), [company.clone(), other.clone()]);
    assert_eq!(f.count("syncs"), 1);
    assert!(entered(at(2)).is_empty());
    assert_eq!(
        f.events("sync.account_ready"),
        [
            json!({"account_id": f.account, "sync_source_ids": [company, other],
                "running_sync_ids": []})
        ]
    );
    f.try_begin(&other, at(3)).expect("the other one too");
    let sync = f.try_begin(&company, at(3)).expect("now it may").sync.id;
    let end = SyncEnd::Incomplete {
        because: SyncStop::Failed,
        detail: "x".repeat(2_000),
    };
    f.end(&sync, end, at(3)).expect("closed");
    let detail = f.last_sync(&company).detail.expect("detail");
    assert_eq!(detail.chars().count(), 301, "bounded");
    // The account removed: its sources no longer sync, and say why.
    remove_account(&f.database, f.workspace, &f.account, SystemIds, at(4)).expect("removed");
    let source = sync_source(&f.reader(), f.workspace, &company)
        .expect("read")
        .expect("there");
    assert!(source.account_removed);
    refused(f.try_begin(&company, at(5)), "account was removed");
}

/// T9.5's independent review, finding 5: the person enters a new token while a sync still waits
/// for its answer with the old one. That answer says nothing of the new token.
#[test]
fn q28_a_token_entered_while_a_sync_runs_is_not_the_one_refused() {
    let f = fixture("token");
    let (company, other) = (f.company(), f.other_source());
    let sync = f.begin(&company, NOW);
    // A token is one account's: another one's running sync still waits for its own.
    let second = account(&f.database, f.workspace, "second", "halvren/other");
    let beside = f
        .add(source_of(&second, "Beside", "beside", DataClass::Public))
        .expect("another account's");
    let besides = f.begin(&beside, NOW);
    let entered = |when| {
        account_has_new_token(&f.database, f.workspace, &f.account, event(), when).expect("token")
    };
    // Another workspace's word is none here.
    let theirs = account_has_new_token(&f.database, f.other, &f.account, event(), at(1));
    assert!(theirs.expect("none").is_empty());
    assert!(entered(at(1)).is_empty(), "no source waited");
    assert_eq!(
        f.events("sync.account_ready")[0]["running_sync_ids"],
        json!([sync])
    );
    f.incomplete(&besides, SyncStop::Account, at(2));
    refused(f.try_begin(&beside, at(3)), "new token");
    f.incomplete(&sync, SyncStop::Account, at(2));
    assert_eq!(f.last_sync(&company).because, Some(SyncStop::Account));
    // The next one asks with the new token. When that one is refused, the account waits.
    let next = f.try_begin(&company, at(3)).expect("the new token").sync.id;
    f.incomplete(&next, SyncStop::Account, at(4));
    refused(f.try_begin(&company, at(5)), "new token");
    refused(f.try_begin(&other, at(5)), "new token");
}

/// T9.7's independent review, finding 2 (ADR-036, 12): removing an account ends its sources'
/// running syncs in the same transaction, as removing a source does. Nothing a sync received
/// afterwards is kept or removed, and none of them ends as complete. Another account's sync
/// goes on.
#[test]
fn q28_removing_an_account_ends_its_sources_running_syncs() {
    let f = fixture("account-ends");
    let (company, other) = (f.company(), f.other_source());
    let sync = f.begin(&company, NOW);
    f.keep(&sync, "a.md", "Kept before the account was removed.", NOW);
    let beside_it = f.begin(&other, NOW);
    let second = account(&f.database, f.workspace, "second", "halvren/other");
    let beside = f
        .add(source_of(&second, "Beside", "beside", DataClass::Public))
        .expect("another account's");
    let besides = f.begin(&beside, NOW);

    remove_account(&f.database, f.workspace, &f.account, SystemIds, at(1)).expect("removed");
    for source in [&company, &other] {
        let last = f.last_sync(source);
        assert_eq!(last.status, SyncStatus::Incomplete, "{last:?}");
        assert_eq!(last.because, Some(SyncStop::AccountRemoved), "{last:?}");
    }
    refused(
        f.try_keep(&sync, Fixture::file("b.md", "Received after."), at(2)),
        "not running",
    );
    refused(
        f.try_remove(&sync, "a.md", RemovalReason::Gone, at(2)),
        "not running",
    );
    assert!(f.end(&beside_it, SyncEnd::NotModified, at(2)).is_err());
    let ended: Vec<Value> = f
        .events("sync.incomplete")
        .into_iter()
        .map(|payload| json!([payload["sync_id"], payload["because"]]))
        .collect();
    assert_eq!(ended.len(), 2, "{ended:?}");
    for running in [&sync, &beside_it] {
        assert!(
            ended.contains(&json!([running, "ACCOUNT_REMOVED"])),
            "{ended:?}"
        );
    }
    assert_eq!(f.last_sync(&beside).status, SyncStatus::Running);
    f.keep(&besides, "c.md", "Another account's file.", at(2));
}

#[test]
fn q27_removing_a_source_keeps_its_documents_marked_removed() {
    let f = fixture("removed");
    let company = f.company();
    f.synced(
        &company,
        "c1",
        &[("a.md", "one"), ("b.md", "b"), ("c.md", "c")],
        NOW,
    );
    let sync = f.begin(&company, at(1));
    f.remove(&sync, "b.md", at(1));
    f.refuse_text(&sync, "d.md", "no text").expect("remembered");
    let other = f.other_source();
    f.synced(&other, "c9", &[("a.md", "theirs")], at(1));
    let kept = (f.count("sources"), f.count("passages"));
    let remove = |workspace, source: &str, when| {
        remove_sync_source(&f.database, workspace, source, "silviu", SystemIds, when)
    };
    let removed = remove(f.workspace, &company, at(2)).expect("removed");
    assert_eq!(removed.documents, 2);
    assert_eq!(removed.source.removed_at, Some(at(2)));
    assert_eq!(
        (f.count("sources"), f.count("passages")),
        kept,
        "nothing is deleted"
    );
    assert_eq!(
        f.files(&company),
        [
            ("a.md".to_string(), Some(RemovalReason::SourceRemoved)),
            ("b.md".to_string(), Some(RemovalReason::Gone)),
            ("c.md".to_string(), Some(RemovalReason::SourceRemoved)),
            // It never was a document.
            ("d.md".to_string(), None),
        ]
    );
    assert_eq!(f.files(&other), [("a.md".to_string(), None)]);
    // The event names each removal, so a decision that covers it can be followed back.
    let by_source: Vec<Value> = {
        let reader = f.reader();
        let mut statement = reader
            .prepare(
                "SELECT s.id, r.id FROM document_removals r JOIN sources s ON s.origin = r.origin
                 WHERE r.reason = 'SOURCE_REMOVED' ORDER BY s.origin",
            )
            .expect("prepare");
        statement
            .query_map([], |row| {
                let (source, removal): (String, String) = (row.get(0)?, row.get(1)?);
                Ok(json!({"source_id": source, "removal_id": removal}))
            })
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    };
    assert_eq!(by_source.len(), 2);
    assert_eq!(
        f.events("sync.source_removed"),
        [
            json!({"sync_source_id": company, "name": "Halvren company documents",
                "documents": 2, "removals": by_source, "by": "silviu"})
        ]
    );
    // Its sync in flight ends there: nothing more is written under it.
    assert_eq!(f.last_sync(&company).because, Some(SyncStop::SourceRemoved));
    refused(
        f.try_keep(&sync, Fixture::file("a.md", "late"), at(3)),
        "not running",
    );
    // It is listed no more, still read by its id, and neither synced nor removed again.
    let listed = sync_sources(&f.reader(), f.workspace).expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, other);
    assert!(
        sync_source(&f.reader(), f.workspace, &company)
            .expect("read")
            .is_some()
    );
    for result in [
        f.try_begin(&company, at(3)).map(|_| ()),
        remove(f.workspace, &company, at(3)).map(|_| ()),
        remove(f.other, &other, at(3)).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(LedgerError::UnknownSyncSource)),
            "{result:?}"
        );
    }
    // That reason is the person's alone: no sync gives it.
    let sync = f.begin(&other, at(4));
    refused(
        f.try_remove(&sync, "a.md", RemovalReason::SourceRemoved, at(4)),
        "removing the source",
    );
}

// ---------------------------------------------------------------------------------------------
// A routine that syncs a source (M9 T9.7; ADR-036, 10)
// ---------------------------------------------------------------------------------------------

/// A scheduled instant: Monday 30 Nov 2026, 09:00 in Brussels.
const MONDAY: i64 = 1_796_025_600_000;
const DAY: i64 = 86_400_000;

/// A daily routine whose firings sync `source` instead of creating a task.
fn syncing(source: &str) -> RoutineFields {
    RoutineFields {
        name: "Company documents each morning".to_string(),
        agent_id: String::new(),
        agent_version: 0,
        goal: String::new(),
        task: Value::Null,
        trigger: json!({"every": "day", "at": "09:00"}),
        time_zone: "Europe/Brussels".to_string(),
        missed: "SKIP".to_string(),
        retries: 0,
        inbox: None,
        tools: Vec::new(),
        sync_source_id: Some(source.to_string()),
    }
}

/// A daily routine of an agent's task, as M5 wrote them.
fn tasking() -> RoutineFields {
    RoutineFields {
        name: "Inbox each morning".to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: "What came into the inbox?".to_string(),
        task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
        sync_source_id: None,
        ..syncing("unused")
    }
}

fn firing(routine: &str, at: i64, outcome: FiringOutcome) -> Firing {
    Firing {
        routine_id: routine.to_string(),
        version: 1,
        scheduled_at: at,
        local_time: "2026-11-30T09:00:00+01:00[Europe/Brussels]".to_string(),
        outcome,
        reason: None,
        decided_at: at + 1_000,
        inputs: json!([]),
    }
}

/// A firing's row: outcome, reason, sync, task, attempts.
type FiringRow = (String, Option<String>, Option<String>, Option<String>, i64);

impl Fixture {
    fn try_routine(&self, fields: RoutineFields) -> Result<String, LedgerError> {
        add_routine(
            &self.database,
            self.workspace,
            RoutineId::new(&mut SystemIds),
            fields,
            event(),
            NOW,
        )
        .map(|routine| routine.id)
    }

    fn try_enable(&self, routine: &str) -> Result<(), LedgerError> {
        enable_routine(
            &self.database,
            self.workspace,
            routine,
            1,
            "desktop (native confirmation)",
            MONDAY - DAY,
            None,
            event(),
            NOW,
        )
        .map(|_| ())
    }

    /// A routine that syncs `source`, enabled.
    fn routine(&self, source: &str) -> String {
        let id = self.try_routine(syncing(source)).expect("routine");
        self.try_enable(&id).expect("enabled");
        id
    }

    fn fire(&self, routine: &str, at: i64, when: Timestamp) -> Result<SyncFiring, LedgerError> {
        record_sync_firing(
            &self.database,
            self.workspace,
            firing(routine, at, FiringOutcome::OnTime),
            SyncId::new(&mut SystemIds),
            [event(), event()],
            when,
        )
    }

    fn firing_rows(&self, routine: &str) -> Vec<FiringRow> {
        let reader = self.reader();
        let mut statement = reader
            .prepare(
                "SELECT outcome, reason, sync_id, task_id, attempts FROM routine_firings
                 WHERE routine_id = ?1 ORDER BY scheduled_at",
            )
            .expect("prepare");
        statement
            .query_map(params![routine], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }

    /// Writes `sql` past the ledger, as a damaged or hostile database would hold it.
    fn raw(&self, sql: &str) -> Result<usize, delego_storage::rusqlite::Error> {
        let reader = self.reader();
        let path = reader.path().expect("a file").to_string();
        drop(reader);
        Connection::open(path).expect("raw").execute(sql, [])
    }

    /// As `raw`, with foreign keys not enforced: only the tables' checks and unique keys refuse.
    fn raw_checks(&self, sql: &str) -> Result<usize, delego_storage::rusqlite::Error> {
        let reader = self.reader();
        let path = reader.path().expect("a file").to_string();
        drop(reader);
        let connection = Connection::open(path).expect("raw");
        connection
            .pragma_update(None, "foreign_keys", false)
            .expect("foreign keys off");
        connection.execute(sql, [])
    }
}

#[test]
fn q27_a_routine_version_syncs_a_source_or_runs_an_agent_never_both() {
    let f = fixture("routine-either");
    let company = f.company();
    let both = "names no agent, goal or task";
    let cases = [
        RoutineFields {
            agent_id: "delego/investigator".to_string(),
            ..syncing(&company)
        },
        RoutineFields {
            agent_version: 1,
            ..syncing(&company)
        },
        RoutineFields {
            goal: "What changed?".to_string(),
            ..syncing(&company)
        },
        RoutineFields {
            task: json!({"config": {}, "acceptance": {}}),
            ..syncing(&company)
        },
        // Delego tries no sync again by itself (ADR-036, 10).
        RoutineFields {
            retries: 1,
            ..syncing(&company)
        },
        RoutineFields {
            inbox: Some("NEW".to_string()),
            ..syncing(&company)
        },
        // A sync calls no tool: the code reads the folder (ADR-036, 2).
        RoutineFields {
            tools: vec![StepTool {
                tool_id: "workspace.search".to_string(),
                version: "1".to_string(),
                class: "R1".to_string(),
                egress: false,
                connection: None,
                destination: None,
            }],
            ..syncing(&company)
        },
    ];
    for fields in cases {
        refused(f.try_routine(fields), both);
    }
    refused(
        f.try_routine(RoutineFields {
            sync_source_id: Some(" ".to_string()),
            ..syncing(&company)
        }),
        "source",
    );
    // A source unknown, of another workspace, or removed: nothing to sync.
    let unknown = |result: Result<String, LedgerError>| {
        assert!(
            matches!(result, Err(LedgerError::UnknownSyncSource)),
            "{result:?}"
        );
    };
    unknown(f.try_routine(syncing("no-such-source")));
    let elsewhere = add_sync_source(
        &f.database,
        f.other,
        source_of(
            &account(&f.database, f.other, "other", "other/docs"),
            "Theirs",
            "docs",
            DataClass::Internal,
        ),
        event(),
        NOW,
    )
    .expect("another workspace's source")
    .id;
    unknown(f.try_routine(syncing(&elsewhere)));
    let gone = f.other_source();
    remove_sync_source(&f.database, f.workspace, &gone, "silviu", SystemIds, NOW).expect("removed");
    unknown(f.try_routine(syncing(&gone)));
    assert_eq!(f.count("routines"), 0, "nothing written");
    // One that syncs is recorded as written, with no agent, goal or task.
    let id = f.try_routine(syncing(&company)).expect("added");
    let versions = routine_versions(&f.reader(), f.workspace, &id).expect("versions");
    assert_eq!(versions[0].fields, syncing(&company));
    type Row = (
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let row: Row = f
        .reader()
        .query_row(
            "SELECT agent_id, agent_version, goal, task_json, sync_source_id FROM routines
             WHERE id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .expect("row");
    assert_eq!(row, (None, None, None, None, Some(company.clone())));
    assert_eq!(
        f.events("routine.added")[0]["sync_source_id"],
        json!(company)
    );
    // An agent's routine is as before; its next version may sync instead.
    let task = f.try_routine(tasking()).expect("an agent's routine");
    update_routine(
        &f.database,
        f.workspace,
        &task,
        syncing(&company),
        event(),
        NOW,
    )
    .expect("its next version syncs");
    // The database itself refuses a version that names both, or neither.
    let both = f.raw(&format!(
        "UPDATE routines SET agent_id = 'delego/investigator', agent_version = 1, goal = 'g',
                task_json = '{{}}' WHERE id = '{id}'"
    ));
    assert!(both.is_err(), "both: {both:?}");
    let neither = f.raw(&format!(
        "UPDATE routines SET sync_source_id = NULL WHERE id = '{id}'"
    ));
    assert!(neither.is_err(), "neither: {neither:?}");
    let retries = f.raw(&format!(
        "UPDATE routines SET retries = 1 WHERE id = '{id}'"
    ));
    assert!(retries.is_err(), "retries: {retries:?}");
    // T9.7's independent review, finding 3: no tool, not even none recorded (a CHECK that
    // reads NULL passes in SQLite).
    let tools = f.raw(&format!(
        "UPDATE routines SET tools_json = NULL WHERE id = '{id}'"
    ));
    assert!(tools.is_err(), "tools: {tools:?}");
}

#[test]
fn q27_a_routine_that_syncs_is_enabled_only_while_its_source_syncs() {
    let f = fixture("routine-enable");
    let company = f.company();
    let other = f.other_source();
    let removed = f.try_routine(syncing(&other)).expect("routine");
    remove_sync_source(&f.database, f.workspace, &other, "silviu", SystemIds, NOW).expect("gone");
    assert!(matches!(
        f.try_enable(&removed),
        Err(LedgerError::UnknownSyncSource)
    ));
    let routine = f.try_routine(syncing(&company)).expect("routine");
    remove_account(&f.database, f.workspace, &f.account, SystemIds, NOW).expect("account removed");
    refused(f.try_enable(&routine), "account was removed");
    assert_eq!(f.events("routine.enabled").len(), 0);
}

#[test]
fn q27_a_sync_firing_begins_its_sync_with_the_firing_and_only_once() {
    let f = fixture("routine-fires");
    let company = f.company();
    let routine = f.routine(&company);
    let began = match f.fire(&routine, MONDAY, NOW).expect("fired") {
        SyncFiring::Began(start) => *start,
        other => panic!("expected a sync, got {other:?}"),
    };
    assert_eq!(began.sync.started_by, SyncStartedBy::Routine);
    assert_eq!(began.sync.status, SyncStatus::Running);
    assert_eq!(began.source.id, company);
    assert_eq!(
        f.firing_rows(&routine),
        [(
            "ON_TIME".to_string(),
            None,
            Some(began.sync.id.clone()),
            None,
            0
        )]
    );
    let fired = f.events("routine.fired");
    assert_eq!(fired[0]["sync_id"], json!(began.sync.id));
    assert_eq!(fired[0]["task_id"], Value::Null);
    assert_eq!(f.events("sync.started")[0]["started_by"], "ROUTINE");
    // The same instant again is decided already: no second sync, even after the first ended.
    f.incomplete(&began.sync.id, SyncStop::Interrupted, NOW);
    assert!(matches!(
        f.fire(&routine, MONDAY, NOW).expect("decided"),
        SyncFiring::Decided
    ));
    assert_eq!(f.count("syncs"), 1);
    assert_eq!(f.count("routine_firings"), 1);
    // The next instant syncs again: the sync left incomplete is completed by the next one.
    assert!(matches!(
        f.fire(&routine, MONDAY + DAY, at(1)).expect("fired"),
        SyncFiring::Began(_)
    ));
    assert_eq!(f.count("syncs"), 2);
    verify_chain(&f.reader(), &StreamId::Workspace(f.workspace)).expect("chain");
}

#[test]
fn q27_a_sync_firing_while_its_source_syncs_is_an_overlap() {
    let f = fixture("routine-overlap");
    let company = f.company();
    let routine = f.routine(&company);
    let running = f.try_begin(&company, NOW).expect("on demand").sync.id;
    assert!(matches!(
        f.fire(&routine, MONDAY, NOW).expect("decided"),
        SyncFiring::Overlap
    ));
    let rows = f.firing_rows(&routine);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "OVERLAP");
    assert!(
        rows[0]
            .1
            .as_deref()
            .is_some_and(|reason| reason.contains("already running"))
    );
    assert_eq!((rows[0].2.clone(), rows[0].3.clone()), (None, None));
    assert_eq!(f.count("syncs"), 1, "the one running only");
    assert_eq!(f.last_sync(&company).id, running);
}

#[test]
fn q28_a_sync_firing_while_the_service_or_the_account_waits_sends_nothing() {
    let f = fixture("routine-waits");
    let company = f.company();
    let routine = f.routine(&company);
    // A rate limit: refused, and the routine goes on with its next firing.
    let sync = f.begin(&company, NOW);
    let limit = SyncEnd::RateLimited {
        until: Some(at(90_000)),
        detail: "the service's limit is used up".to_string(),
    };
    f.end(&sync, limit, NOW).expect("limited");
    match f.fire(&routine, MONDAY, at(1)).expect("decided") {
        SyncFiring::Refused { reason, for_good } => {
            assert!(reason.contains("asked to wait"), "{reason}");
            assert!(!for_good);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    // The account refused: refused until the person enters a token.
    let sync = f.begin(&company, at(90_000));
    f.incomplete(&sync, SyncStop::Account, at(90_000));
    match f.fire(&routine, MONDAY + DAY, at(90_001)).expect("decided") {
        SyncFiring::Refused { reason, for_good } => {
            assert!(reason.contains("new token"), "{reason}");
            assert!(!for_good);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let rows = f.firing_rows(&routine);
    assert_eq!(
        rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
        ["REFUSED", "REFUSED"]
    );
    assert!(rows.iter().all(|row| row.2.is_none() && row.3.is_none()));
    assert_eq!(f.count("syncs"), 2, "none began for a firing");
    account_has_new_token(&f.database, f.workspace, &f.account, event(), at(90_002))
        .expect("token");
    assert!(matches!(
        f.fire(&routine, MONDAY + 2 * DAY, at(90_003))
            .expect("fired"),
        SyncFiring::Began(_)
    ));
}

#[test]
fn q27_a_sync_firing_of_a_source_or_account_removed_is_refused_for_good() {
    let f = fixture("routine-gone");
    let company = f.company();
    let other = f.other_source();
    let first = f.routine(&company);
    let second = f.routine(&other);
    remove_sync_source(&f.database, f.workspace, &company, "silviu", SystemIds, NOW)
        .expect("removed");
    match f.fire(&first, MONDAY, NOW).expect("decided") {
        SyncFiring::Refused { reason, for_good } => {
            assert!(reason.contains("source was removed"), "{reason}");
            assert!(for_good);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    remove_account(&f.database, f.workspace, &f.account, SystemIds, NOW).expect("account removed");
    match f.fire(&second, MONDAY, NOW).expect("decided") {
        SyncFiring::Refused { reason, for_good } => {
            assert!(reason.contains("account was removed"), "{reason}");
            assert!(for_good);
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(f.count("syncs"), 0);
}

#[test]
fn q27_a_routine_that_syncs_creates_no_task_and_an_agents_routine_no_sync() {
    let f = fixture("routine-kinds");
    let company = f.company();
    let routine = f.routine(&company);
    let run = NewRun {
        workspace: f.workspace,
        task: TaskId::new(&mut SystemIds),
        run: RunId::new(&mut SystemIds),
        owner: "routine".to_string(),
        goal: "What changed?".to_string(),
        acceptance: json!({}),
        pinned_config: json!({}),
        deadline_at: None,
        follows: None,
    };
    let tasked = record_firing(
        &f.database,
        f.workspace,
        firing(&routine, MONDAY, FiringOutcome::OnTime),
        Some(run),
        [event(), event()],
        NOW,
    );
    refused(tasked, "creates no task");
    // Only a firing that runs begins a sync; a missed one is recorded as before.
    let missed = record_sync_firing(
        &f.database,
        f.workspace,
        firing(&routine, MONDAY, FiringOutcome::Missed),
        SyncId::new(&mut SystemIds),
        [event(), event()],
        NOW,
    );
    refused(missed, "on time or late");
    let recorded = record_firing(
        &f.database,
        f.workspace,
        firing(&routine, MONDAY, FiringOutcome::Missed),
        None,
        [event(), event()],
        NOW,
    );
    assert!(recorded.expect("missed"));
    // An agent's routine never begins a sync.
    let task = f.try_routine(tasking()).expect("an agent's routine");
    f.try_enable(&task).expect("enabled");
    refused(f.fire(&task, MONDAY, NOW), "creates tasks");
    assert_eq!(f.count("syncs"), 0);
    assert_eq!(f.count("tasks"), 0);
    // The database refuses a sync with attempts (foreign keys off: only the checks refuse).
    let rows = f.raw_checks(&format!(
        "INSERT INTO routine_firings (routine_id, version, scheduled_at, local_time, outcome,
                                      inputs_json, attempts, decided_at, sync_id)
         VALUES ('{routine}', 1, {at}, 'x', 'ON_TIME', '[]', 1, 0, 'no-such-sync')",
        at = MONDAY + DAY
    ));
    assert!(rows.is_err(), "attempts without a task: {rows:?}");
    // Nor a firing that names both a task and a sync, one that runs and names neither, or one
    // sync that two firings began (foreign keys off: only these checks refuse).
    let insert = |day: i64, task: &str, sync: &str, attempts: u32| {
        f.raw_checks(&format!(
            "INSERT INTO routine_firings (routine_id, version, scheduled_at, local_time, outcome,
                                          inputs_json, attempts, decided_at, task_id, sync_id)
             VALUES ('{routine}', 1, {at}, 'x', 'ON_TIME', '[]', {attempts}, 0, {task}, {sync})",
            at = MONDAY + day * DAY
        ))
    };
    let both = insert(2, "'a-task'", "'a-sync'", 1);
    assert!(both.is_err(), "a task and a sync: {both:?}");
    let neither = insert(3, "NULL", "NULL", 0);
    assert!(neither.is_err(), "on time with nothing made: {neither:?}");
    insert(4, "NULL", "'one-sync'", 0).expect("a firing that began a sync");
    let twice = insert(5, "NULL", "'one-sync'", 0);
    assert!(twice.is_err(), "one sync, two firings: {twice:?}");
}
