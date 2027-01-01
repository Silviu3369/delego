//! A source that synced (M9 T9.5), written on a stopped Core's data folder with the ledger's own
//! functions, and everything of it read back: what a backup, a restore and a retention sweep
//! must leave as it was.

use super::released_within;
use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::{
    Clock, ConnectionId, DataClass, DocumentRemovalId, EventId, SourceId, SyncId, SyncSourceId,
    SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{
    NewAccount, NewSyncSource, RemovalReason, SyncEnd, SyncStartedBy, SyncStatus, SyncedFile,
    SyncedState, UnderSync, add_account, add_sync_source, begin_sync, end_sync, first_workspace,
    keep_synced_file, record_repository, remove_synced_file, sync_changes, sync_sources,
    synced_files, syncs,
};
use delego_storage::Database;
use delego_storage::rusqlite::types::Value;
use delego_storage::rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

struct At(Timestamp);

impl Clock for At {
    fn now(&self) -> Timestamp {
        self.0
    }
}

fn workspace_of(connection: &Connection) -> WorkspaceId {
    first_workspace(connection)
        .expect("workspace")
        .expect("Core made one")
        .parse()
        .expect("its id")
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// One complete sync at `when`: each file with its text, or `None` for one that is gone.
fn sync(
    database: &Database,
    data: &Path,
    (workspace, source): (WorkspaceId, &str),
    files: &[(&str, Option<&str>)],
    when: Timestamp,
) {
    let begun = begin_sync(
        database,
        workspace,
        source,
        SyncId::new(&mut SystemIds),
        SyncStartedBy::OnDemand,
        event(),
        when,
    )
    .expect("sync");
    let under = || UnderSync {
        workspace,
        sync: begun.sync.id.clone(),
        event: event(),
        now: when,
    };
    record_repository(database, under(), "4711").expect("repository");
    for (path, text) in files {
        let Some(text) = text else {
            let removal = DocumentRemovalId::new(&mut SystemIds);
            remove_synced_file(database, under(), path, RemovalReason::Gone, removal)
                .expect("removed");
            continue;
        };
        let sha256: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        // Its content is in place before its version is recorded (ADR-036, 9).
        let content = ContentStore::new(data).path_of(Kind::Source, &sha256);
        std::fs::create_dir_all(content.parent().expect("folder")).expect("folder");
        std::fs::write(&content, text).expect("content");
        let file = SyncedFile {
            path: (*path).to_string(),
            blob_id: sha256[..20].iter().map(|b| format!("{b:02x}")).collect(),
            version_id: SourceId::new(&mut SystemIds),
            sha256,
            size: text.len() as u64,
            media_type: "text/markdown".to_string(),
            reading: None,
            passages: vec![(*text).to_string().into()],
        };
        keep_synced_file(database, under(), file).expect("kept");
    }
    let end = SyncEnd::Changed {
        state: SyncedState {
            commit_id: "c".repeat(40),
            tree_id: Some("d".repeat(40)),
            etag: Some("W/\"1\"".to_string()),
        },
        skipped: Vec::new(),
        other_types: 2,
    };
    let ended = end_sync(database, under(), end).expect("complete");
    assert_eq!(ended.status, SyncStatus::Complete);
}

/// Adds a source to the stopped Core's `dir` and syncs it twice: `a.md` has two versions, and
/// `it/b.md` was kept and is removed.
pub fn a_source_that_synced(dir: &Path, when: Timestamp) {
    let file = dir.join("delego.db");
    released_within(&file, Duration::from_secs(30));
    let database = Database::open(&file, &At(when)).expect("the stopped Core's database");
    let workspace = workspace_of(&database.reader().expect("reader"));
    let account = NewAccount {
        id: ConnectionId::new(&mut SystemIds),
        name: "documents-test".to_string(),
        connector: "example".to_string(),
        destination: "halvren/documents".to_string(),
    };
    let account = add_account(&database, workspace, account, event(), when).expect("account");
    let source = NewSyncSource {
        id: SyncSourceId::new(&mut SystemIds),
        name: "Company documents".to_string(),
        account_id: account.id,
        branch: "main".to_string(),
        folder: "halvren/company".to_string(),
        data_class: DataClass::Internal,
        by: "silviu".to_string(),
    };
    let source = add_sync_source(&database, workspace, source, event(), when).expect("source");
    let source = (workspace, source.id.as_str());
    let first = [
        ("a.md", Some("what a says")),
        ("it/b.md", Some("what b says")),
    ];
    sync(&database, dir, source, &first, when);
    let second = [("a.md", Some("what a says now")), ("it/b.md", None)];
    sync(&database, dir, source, &second, when);
    // A decision of the person that covers the removal: what must not be asked again.
    let seen = "INSERT INTO removals_seen (removal_id, item_kind, item_id, workspace_id, seen_by,
                                           seen_at)
                SELECT id, 'RELATION', 'a-relation', workspace_id, 'silviu', 2
                FROM document_removals";
    // And what the account waits for: what must not be forgotten.
    let waits = "INSERT INTO sync_accounts (account_id, waits_for_token, not_before,
                                            limits_in_a_row)
                 SELECT account_id, 1, 3, 4 FROM sync_sources";
    for statement in [seen, waits] {
        let rows = database
            .writer()
            .write(move |tx| Ok(tx.execute(statement, [])?))
            .expect("recorded");
        assert_eq!(rows, 1);
    }
}

/// Every row of `table`, column by column.
fn rows_of(reader: &Connection, table: &str) -> Vec<String> {
    let mut statement = reader
        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
        .expect("table");
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            let values = (0..columns).map(|n| row.get::<_, Value>(n));
            let values = values.collect::<Result<Vec<_>, _>>()?;
            Ok(format!("{table} {values:?}"))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("rows")
}

/// Everything of the sources in `dir` that must outlive a backup, a restore and a sweep, as
/// text: every row of the sources' tables (with their last state, each sync and what it changed,
/// the removals and the decisions that cover them), the same as the ledger reads it, every
/// version with its passages and its content read back and checked, and the events with their
/// payloads.
pub fn all_of_the_sources(dir: &Path) -> Vec<String> {
    let reader =
        Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database");
    let workspace = workspace_of(&reader);
    let mut all = Vec::new();
    for table in [
        "sync_sources",
        "sync_accounts",
        "syncs",
        "synced_files",
        "document_removals",
        "sync_changes",
        "removals_seen",
    ] {
        let rows = rows_of(&reader, table);
        assert!(!rows.is_empty(), "{table}");
        all.extend(rows);
    }
    for source in sync_sources(&reader, workspace).expect("sources") {
        all.push(format!("{source:?}"));
        for sync in syncs(&reader, workspace, &source.id, 100).expect("syncs") {
            all.push(format!("{sync:?}"));
            let changes = sync_changes(&reader, workspace, &sync.id).expect("changes");
            all.extend(changes.iter().map(|change| format!("{change:?}")));
        }
        let files = synced_files(&reader, workspace, &source.id).expect("files");
        all.extend(files.iter().map(|file| format!("{file:?}")));
    }
    let store = ContentStore::new(dir);
    let mut versions = reader
        .prepare(
            "SELECT s.id, s.origin, s.version, s.sha256, p.text
             FROM sources s JOIN passages p ON p.source_id = s.id
             WHERE s.origin LIKE 'sync:%' ORDER BY s.origin, s.version, p.ordinal",
        )
        .expect("versions");
    let versions = versions
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Vec<u8>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .expect("versions")
        .collect::<Result<Vec<_>, _>>()
        .expect("versions");
    assert_eq!(
        versions.len(),
        3,
        "two versions of one file, one of another"
    );
    for (id, origin, version, sha256, text) in versions {
        let sha256: [u8; 32] = sha256.try_into().expect("a hash");
        let content = store.read(Kind::Source, &sha256).expect("its content");
        assert_eq!(content, text.as_bytes(), "{origin} {version}");
        all.push(format!("{id} {origin} {version} {text}"));
    }
    let mut events = reader
        .prepare(
            "SELECT e.seq || ' ' || e.kind || ' ' || lower(hex(e.hash)) || ' '
                    || CAST(p.body AS TEXT)
             FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind LIKE 'sync.%' ORDER BY e.gseq",
        )
        .expect("events");
    let events = events
        .query_map([], |row| row.get::<_, String>(0))
        .expect("events")
        .collect::<Result<Vec<_>, _>>()
        .expect("events");
    assert_eq!(events.len(), 10, "{events:#?}");
    all.extend(events);
    all
}
