//! A document's rows (M10 T10.7; ADR-037, 9 and 10; gate Q29): a version that was read stands
//! with its reading and its places, is untrusted, and is not read twice; what was kept before
//! migration 42 stays as it was, and is found as before.

use delego_domain::document::{LeftUnread, PassagePlace, Way};
use delego_domain::reading::{Format, LeftOut, Mark};
use delego_domain::{Clock, DataClass, SourceId, SystemIds, Timestamp, WorkspaceId};
use delego_storage::documents::{
    NewPassage, NewReading, NewVersion, ReadAgain, StoredVersion, kept_reading, reading_of,
    record_passages, record_read_again, record_version,
};
use delego_storage::rusqlite::{Connection, params};
use delego_storage::{Database, MIGRATIONS};
use std::path::{Path, PathBuf};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

const NOW: Timestamp = Timestamp::from_unix_millis(1_798_800_000_000);

fn fresh_path(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("documents-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join("delego.db")
}

fn workspace_of(database: &Database) -> WorkspaceId {
    let workspace = WorkspaceId::new(&mut SystemIds);
    let id = workspace.to_string();
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)",
                params![id],
            )?;
            Ok(())
        })
        .expect("workspace");
    workspace
}

fn a_reading(content: u8, reader: &str) -> NewReading {
    NewReading {
        sha256: [content; 32],
        size: 10,
        format: Format::Pdf,
        reader: reader.to_string(),
        unread: LeftUnread {
            left_out: vec![(LeftOut::Comment, 3)],
            picture_pages: vec![5],
        },
    }
}

fn version(workspace: WorkspaceId, origin: &str, bytes: u8, way: Way) -> NewVersion {
    NewVersion {
        id: SourceId::new(&mut SystemIds),
        workspace,
        origin: origin.to_string(),
        sha256: [bytes; 32],
        size: 100,
        media_type: "application/pdf".to_string(),
        way,
        data_class: DataClass::Internal,
        added_at: NOW,
        reading: None,
    }
}

fn record(database: &Database, new: NewVersion) -> StoredVersion {
    database
        .writer()
        .transact(move |tx| record_version(tx, &new))
        .expect("recorded")
}

fn count(database: &Database, sql: &str) -> i64 {
    database
        .reader()
        .expect("reader")
        .query_row(sql, [], |row| row.get(0))
        .expect(sql)
}

/// The passages a word is found in, by their order.
fn found(connection: &Connection, word: &str) -> Vec<i64> {
    let mut statement = connection
        .prepare(
            "SELECT p.ordinal FROM passages_fts JOIN passages p ON p.id = passages_fts.rowid
             WHERE passages_fts MATCH ?1 ORDER BY p.ordinal",
        )
        .expect("search");
    statement
        .query_map(params![format!("\"{word}\"")], |row| row.get(0))
        .expect(word)
        .collect::<Result<_, _>>()
        .expect(word)
}

/// The index holds the words of the passages, no other and none missing.
fn index_is_whole(connection: &Connection) {
    connection
        .execute(
            "INSERT INTO passages_fts (passages_fts, rank) VALUES ('integrity-check', 1)",
            [],
        )
        .expect("the index and the passages agree");
}

#[test]
fn q29_a_version_that_was_read_is_kept_with_its_reading_and_is_untrusted() {
    let database = Database::open(&fresh_path("read"), &FixedClock).expect("open");
    let workspace = workspace_of(&database);

    let text = record(&database, version(workspace, "file:a.md", 1, Way::Added));
    assert!(text.made && !text.taint, "the person's own text");
    for way in [Way::Inbox, Way::Synced] {
        let origin = format!("file:{}.md", way.as_str());
        assert!(record(&database, version(workspace, &origin, 1, way)).taint);
    }

    let mut read = version(workspace, "file:a.pdf", 2, Way::Added);
    read.reading = Some(a_reading(7, "1.10.0"));
    let read = record(&database, read);
    assert!(read.made && read.taint, "the person's file, which was read");
    let reader = database.reader().expect("reader");
    let kept = kept_reading(&reader, &read.id)
        .expect("reading")
        .expect("one");
    assert_eq!(kept, a_reading(7, "1.10.0"));
    assert_eq!(kept_reading(&reader, &text.id).expect("text"), None);
    drop(reader);

    // The same bytes again are the same version, whatever reader asks: nothing is read anew.
    let mut again = version(workspace, "file:a.pdf", 2, Way::Added);
    again.reading = Some(a_reading(8, "1.11.0"));
    let same = record(&database, again);
    assert_eq!((same.id.as_str(), same.made), (read.id.as_str(), false));
    assert_eq!(count(&database, "SELECT count(*) FROM readings"), 1);
    assert_eq!(
        count(
            &database,
            "SELECT count(*) FROM sources WHERE way = 'ADDED' AND taint = 1"
        ),
        1
    );
}

#[test]
fn q29_bytes_a_reader_has_read_are_not_read_twice_by_it() {
    let database = Database::open(&fresh_path("once"), &FixedClock).expect("open");
    let (workspace, other) = (workspace_of(&database), workspace_of(&database));
    let mut new = version(workspace, "file:a.pdf", 2, Way::Added);
    new.reading = Some(a_reading(7, "1.10.0"));
    record(&database, new);

    let reader = database.reader().expect("reader");
    let known = |workspace, bytes: u8, format, version: &str| {
        reading_of(&reader, workspace, &[bytes; 32], format, version).expect("looked for")
    };
    assert_eq!(
        known(workspace, 2, Format::Pdf, "1.10.0"),
        Some(a_reading(7, "1.10.0"))
    );
    assert_eq!(
        known(workspace, 3, Format::Pdf, "1.10.0"),
        None,
        "other bytes"
    );
    assert_eq!(
        known(workspace, 2, Format::Word, "1.10.0"),
        None,
        "another format"
    );
    assert_eq!(
        known(workspace, 2, Format::Pdf, "1.11.0"),
        None,
        "another reader"
    );
    assert_eq!(
        known(other, 2, Format::Pdf, "1.10.0"),
        None,
        "another workspace"
    );
}

#[test]
fn q29_reading_again_makes_a_version_only_when_the_reading_differs() {
    let database = Database::open(&fresh_path("again"), &FixedClock).expect("open");
    let workspace = workspace_of(&database);
    let mut first = version(workspace, "sync:s/a.pdf", 2, Way::Synced);
    first.data_class = DataClass::Confidential;
    first.reading = Some(a_reading(7, "1.10.0"));
    let first = record(&database, first);

    let read_again = |document: &str, reading: NewReading| {
        let again = ReadAgain {
            id: SourceId::new(&mut SystemIds),
            workspace,
            document: document.to_string(),
            reading,
            at: NOW,
        };
        database
            .writer()
            .transact(move |tx| record_read_again(tx, &again))
            .expect("read again")
    };
    let same = read_again(&first.id, a_reading(7, "1.11.0")).expect("a document that was read");
    assert_eq!((same.id.as_str(), same.made), (first.id.as_str(), false));

    let other = read_again(&first.id, a_reading(8, "1.11.0")).expect("a document that was read");
    assert!(other.made && other.taint);
    assert_eq!(other.version, 2);
    let reader = database.reader().expect("reader");
    let (origin, way, class, same_bytes): (String, String, String, bool) = reader
        .query_row(
            "SELECT origin, way, data_class, sha256 = (SELECT sha256 FROM sources WHERE id = ?2)
             FROM sources WHERE id = ?1",
            params![other.id, first.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("the new version");
    assert_eq!(
        (origin.as_str(), way.as_str(), class.as_str(), same_bytes),
        ("sync:s/a.pdf", "SYNCED", "CONFIDENTIAL", true),
        "the same document and the same original"
    );
    assert_eq!(
        kept_reading(&reader, &other.id).expect("reading"),
        Some(a_reading(8, "1.11.0"))
    );
    drop(reader);

    // Only a document's latest version is read again, and only one that was read.
    assert_eq!(read_again(&first.id, a_reading(9, "1.11.0")), None);
    let text = record(&database, version(workspace, "file:a.md", 1, Way::Added));
    assert_eq!(read_again(&text.id, a_reading(9, "1.11.0")), None);
    assert_eq!(read_again("none", a_reading(9, "1.11.0")), None);
    assert_eq!(count(&database, "SELECT count(*) FROM readings"), 2);
}

#[test]
fn q29_a_passage_keeps_its_place_and_is_found_by_the_whole_word() {
    let database = Database::open(&fresh_path("places"), &FixedClock).expect("open");
    let workspace = workspace_of(&database);
    let mut new = version(workspace, "file:a.pdf", 2, Way::Added);
    new.reading = Some(a_reading(7, "1.10.0"));
    let passages = vec![
        NewPassage {
            text: "every fol-\nlow-up of a re-\nsponsible person".to_string(),
            place: Some(PassagePlace::Page(1)),
            marks: vec![Mark::White, Mark::Partly],
            whole_words: vec!["follow".to_string(), "responsible".to_string()],
        },
        NewPassage {
            text: "nothing cut".to_string(),
            place: Some(PassagePlace::Page(2)),
            ..NewPassage::default()
        },
        NewPassage::from("a text has no place".to_string()),
    ];
    let id = database
        .writer()
        .transact(move |tx| {
            let stored = record_version(tx, &new)?;
            assert_eq!(record_passages(tx, &stored.id, &passages)?, 3);
            assert_eq!(record_passages(tx, &stored.id, &passages)?, 3, "once");
            Ok::<_, delego_storage::StorageError>(stored.id)
        })
        .expect("recorded");

    let connection = Connection::open(database.path()).expect("raw");
    index_is_whole(&connection);
    assert_eq!(found(&connection, "responsible"), [0]);
    assert_eq!(found(&connection, "follow"), [0]);
    assert_eq!(found(&connection, "sponsible"), [0], "as the page shows it");
    assert_eq!(found(&connection, "cut"), [1]);
    let mut statement = connection
        .prepare(
            "SELECT text, place_json, marks FROM passages WHERE source_id = ?1 ORDER BY ordinal",
        )
        .expect("passages");
    let kept: Vec<(String, Option<String>, Option<String>)> = statement
        .query_map(params![id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("rows");
    assert_eq!(
        kept,
        [
            (
                "every fol-\nlow-up of a re-\nsponsible person".to_string(),
                Some(r#"{"page":1}"#.to_string()),
                Some("WP".to_string())
            ),
            (
                "nothing cut".to_string(),
                Some(r#"{"page":2}"#.to_string()),
                None
            ),
            ("a text has no place".to_string(), None, None),
        ]
    );
}

/// The database as the build before the reader left it, and after migration 42.
#[test]
fn q16_migration_42_keeps_every_document_removal_and_word() {
    let path = fresh_path("migration-42");
    let workspace = WorkspaceId::new(&mut SystemIds).to_string();
    {
        let connection = Connection::open(&path).expect("raw");
        connection
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
            .expect("wal");
        connection
            .execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL,
                                                 applied_at INTEGER NOT NULL) STRICT;",
            )
            .expect("history");
        for migration in MIGRATIONS.iter().filter(|m| m.version < 42) {
            connection
                .execute_batch(migration.sql)
                .expect(migration.name);
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, 1)",
                    params![migration.version, migration.name],
                )
                .expect("record");
        }
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");
        connection
            .execute_batch(&format!(
                "INSERT INTO workspaces (id, name, created_at) VALUES ('{workspace}', 'w', 1);
                 INSERT INTO accounts (id, workspace_id, name, connector, destination,
                                       credential_ref, created_at)
                   VALUES ('acc', '{workspace}', 'a', 'repository', 'o/r', 'delego/account/a', 1);
                 INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder,
                                           data_class, added_by, added_at)
                   VALUES ('src', '{workspace}', 'docs', 'acc', 'main', '', 'INTERNAL', 'silviu', 1);
                 INSERT INTO syncs (id, sync_source_id, workspace_id, number, started_by, status,
                                    found, started_at, ended_at)
                   VALUES ('y1', 'src', '{workspace}', 1, 'ADDED', 'COMPLETE', 'CHANGED', 1, 2);
                 INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class) VALUES
                   ('s-own', '{workspace}', 'file:own.md', 1, zeroblob(32), 'text/markdown', 1, 0, 1,
                    'INTERNAL'),
                   ('s-inbox', '{workspace}', 'file:mail.md', 1, zeroblob(32), 'text/markdown', 1, 1,
                    1, 'INTERNAL'),
                   ('s-sync', '{workspace}', 'sync:src/a.md', 1, zeroblob(32), 'text/markdown', 1, 1,
                    1, 'INTERNAL');
                 INSERT INTO passages (id, source_id, ordinal, text) VALUES
                   (1, 's-own', 0, 'Halvren keeps the invoice'),
                   (2, 's-own', 1, 'another Notițe line'),
                   (3, 's-inbox', 0, 'a letter about an invoice');
                 INSERT INTO passages_fts (rowid, text) SELECT id, text FROM passages;
                 INSERT INTO synced_files (sync_source_id, path, blob_id, refused_blob_id) VALUES
                   ('src', 'a.md', '{kept}', NULL), ('src', 'b.md', NULL, '{refused}');
                 INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                                removed_at, returned_at) VALUES
                   ('r-old', '{workspace}', 'sync:src/a.md', 'src', 'GONE', 5, 6),
                   ('r-now', '{workspace}', 'sync:src/a.md', 'src', 'NOT_UTF8', 7, NULL);
                 INSERT INTO sync_changes (sync_id, path, change, source_id, removal_id)
                   VALUES ('y1', 'a.md', 'REMOVED', 's-sync', 'r-now');
                 INSERT INTO removals_seen (removal_id, item_kind, item_id, workspace_id, seen_by,
                                            seen_at)
                   VALUES ('r-old', 'MEMORY', 'm', '{workspace}', 'silviu', 8);",
                kept = "a".repeat(40),
                refused = "b".repeat(40),
            ))
            .expect("as the build before left it");
    }

    drop(Database::open(&path, &FixedClock).expect("upgrade"));

    let connection = Connection::open(&path).expect("raw");
    connection
        .pragma_update(None, "foreign_keys", true)
        .expect("foreign keys");
    let texts = |sql: &str| -> Vec<String> {
        let mut statement = connection.prepare(sql).expect(sql);
        statement
            .query_map([], |row| row.get(0))
            .expect(sql)
            .collect::<Result<_, _>>()
            .expect(sql)
    };
    assert_eq!(
        texts("SELECT id || ' ' || way || ' ' || taint FROM sources ORDER BY id"),
        ["s-inbox INBOX 1", "s-own ADDED 0", "s-sync SYNCED 1"]
    );
    index_is_whole(&connection);
    assert_eq!(found(&connection, "invoice"), [0, 0]);
    assert_eq!(found(&connection, "notite"), [1]);
    assert_eq!(
        texts(
            "SELECT id || ' ' || reason || ' ' || removed_at || ' ' || ifnull(returned_at, '-')
             FROM document_removals ORDER BY id"
        ),
        ["r-now NOT_UTF8 7 -", "r-old GONE 5 6"]
    );
    let broken: i64 = connection
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .expect("foreign keys");
    assert_eq!(broken, 0);
    // What points at a removal still does, and a document is still removed once at a time.
    connection
        .execute("DELETE FROM document_removals WHERE id = 'r-now'", [])
        .expect_err("a change of a sync rests on it");
    let removal = |id: &str, origin: &str, reason: &str, refusal: Option<&str>| {
        connection.execute(
            "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                            removed_at, refusal_json)
             VALUES (?1, ?2, ?3, 'src', ?4, 9, ?5)",
            params![id, workspace, origin, reason, refusal],
        )
    };
    removal("r-2", "sync:src/a.md", "GONE", None).expect_err("it is removed already");
    removal("r-3", "sync:src/c.pdf", "NOT_READ", None).expect_err("a refusal without its reason");
    removal("r-4", "sync:src/c.pdf", "GONE", Some("{}")).expect_err("a reason of another kind");
    removal("r-5", "sync:src/c.pdf", "NOT_READ", Some("{}")).expect("a refused file");
    // A file from outside is never called the person's own, nor trusted.
    for (way, taint) in [("INBOX", 0), ("SYNCED", 0), ("MAIL", 1)] {
        connection
            .execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, way)
                 VALUES ('x', ?1, 'file:x', 1, zeroblob(32), 'text/plain', 1, ?3, 1, ?2)",
                params![workspace, way, taint],
            )
            .expect_err(way);
    }
}
