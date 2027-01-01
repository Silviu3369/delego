//! The one way in of a file the person adds or puts in the inbox (M10 T10.7; ADR-037, 9 to 11;
//! gate Q29), with a reader of these tests' own in place of the program.

#[path = "common/pages.rs"]
mod pages;

use delego_artifacts::store::{ContentStore, Kind, Reconciled, StoreError, reconcile};
use delego_domain::document::{LeftUnread, Way};
use delego_domain::reading::{Answer, Format, LeftOut, MAX_FILE, Why, check};
use delego_domain::{Clock, DataClass, SystemIds, Timestamp, WorkspaceId};
use delego_retrieval::{MAX_READ_PASSAGES, Scope, search};
use delego_storage::Database;
use delego_storage::rusqlite::params;
use delego_tools::documents::{
    DocumentFile, DocumentType, Documents, NotRead, NotTaken, OUTSIDE_TEXT_MAX_BYTES,
    TEXT_MAX_BYTES, Taken,
};
use pages::Pages;
use std::path::{Path, PathBuf};

const NOW: Timestamp = Timestamp::from_unix_millis(1_798_800_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

struct World {
    folder: PathBuf,
    store: ContentStore,
    database: Database,
    workspace: WorkspaceId,
    reads: Pages,
}

impl World {
    fn new(name: &str) -> World {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("documents-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("mine");
        std::fs::create_dir_all(&folder).expect("folder");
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
        World {
            folder,
            store: ContentStore::new(&root),
            database,
            workspace,
            reads: Pages {
                version: "1.10.0".to_string(),
                ..Pages::default()
            },
        }
    }

    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) {
        std::fs::write(self.folder.join(name), bytes).expect("file");
    }

    fn documents(&self) -> Documents<'_> {
        Documents {
            reads: &self.reads,
            store: &self.store,
            database: &self.database,
            workspace: self.workspace,
        }
    }

    fn take(&self, name: &str, way: Way) -> Result<Taken, NotTaken> {
        let file = DocumentFile {
            folder: &self.folder,
            name,
            way,
            data_class: DataClass::Internal,
        };
        self.documents().take(file, NOW)
    }

    fn rows(&self, table: &str) -> i64 {
        self.database
            .reader()
            .expect("reader")
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .expect(table)
    }

    fn times_read(&self) -> usize {
        self.reads.read.lock().expect("lock").len()
    }

    /// Nothing stands that a refused file left, in the database or beside it.
    fn holds_nothing(&self) {
        for table in ["sources", "readings", "passages"] {
            assert_eq!(self.rows(table), 0, "{table}");
        }
        assert_eq!(
            reconcile(&self.store, &self.database).expect("reconciled"),
            Reconciled::default()
        );
    }
}

#[test]
fn q29_a_file_is_taken_with_its_reading_and_is_read_once() {
    let mut world = World::new("taken");
    world.put(
        "a.PDF",
        "FreightDesk runs on HFX-\nAPP01.\x0cA second page.",
    );
    let taken = world.take("a.PDF", Way::Added).expect("taken");
    assert!(taken.source.taint, "untrusted, though the person added it");
    assert_eq!(taken.source.media_type, "application/pdf");
    assert_eq!(taken.source.version, 1);
    assert_eq!(taken.passages, 2);
    let reading = taken.reading.expect("its reading");
    assert_eq!(
        (reading.format, reading.reader.as_str()),
        (Format::Pdf, "1.10.0")
    );
    assert_eq!(
        reading.unread,
        LeftUnread {
            left_out: vec![(LeftOut::Comment, 2)],
            picture_pages: Vec::new()
        }
    );
    // The original is kept as it was, and the reading passes the check again.
    let original = world
        .store
        .read(Kind::Source, &taken.source.sha256)
        .expect("original");
    assert_eq!(
        original,
        b"FreightDesk runs on HFX-\nAPP01.\x0cA second page."
    );
    let kept = world
        .store
        .read(Kind::Reading, &reading.sha256)
        .expect("reading");
    assert!(matches!(check(Format::Pdf, &kept), Ok(Answer::Reading(_))));
    let reader = world.database.reader().expect("reader");
    let scope = Scope {
        workspace: world.workspace,
        max_data_class: DataClass::Internal,
        sources: None,
    };
    let found = search(&reader, &scope, "second", 5, 1_000).expect("search");
    assert_eq!(found.len(), 1);
    drop(reader);

    // The same file again is the version it has.
    let again = world.take("a.PDF", Way::Added).expect("taken");
    assert_eq!(again.source, taken.source);
    assert_eq!(again.passages, 2);
    assert_eq!(world.times_read(), 1);

    // The same bytes elsewhere take the reading that is there.
    world.put(
        "b.pdf",
        "FreightDesk runs on HFX-\nAPP01.\x0cA second page.",
    );
    let other = world.take("b.pdf", Way::Inbox).expect("taken");
    assert_ne!(other.source.id, taken.source.id);
    assert_eq!(
        other.reading.as_ref().map(|r| r.sha256),
        Some(reading.sha256)
    );
    assert_eq!(other.passages, 2);
    assert_eq!(world.times_read(), 1);

    // Unless that reading is not whole any more, or another version of the reader made it.
    std::fs::write(world.store.path_of(Kind::Reading, &reading.sha256), "cut").expect("damaged");
    world.put(
        "c.pdf",
        "FreightDesk runs on HFX-\nAPP01.\x0cA second page.",
    );
    world.take("c.pdf", Way::Added).expect("taken");
    assert_eq!(world.times_read(), 2);
    world.reads.version = "1.11.0".to_string();
    world.put(
        "d.pdf",
        "FreightDesk runs on HFX-\nAPP01.\x0cA second page.",
    );
    world.take("d.pdf", Way::Added).expect("taken");
    assert_eq!(world.times_read(), 3);

    // Other bytes are another version.
    world.put("a.PDF", "FreightDesk runs on HFX-APP02.");
    let changed = world.take("a.PDF", Way::Added).expect("taken");
    assert_eq!(changed.source.version, 2);
    assert_eq!(world.times_read(), 4);

    // What is kept is checked as a reader's answer is, also when its bytes are the ones recorded.
    let other = world
        .store
        .store(Kind::Reading, b"no answer", "application/json")
        .expect("stored");
    let id = changed.source.id.clone();
    world
        .database
        .writer()
        .write(move |tx| {
            tx.execute(
                "UPDATE readings SET sha256 = ?2, size = 9 WHERE source_id = ?1",
                params![id, other.sha256.to_vec()],
            )?;
            Ok(())
        })
        .expect("another content");
    world.put("e.pdf", "FreightDesk runs on HFX-APP02.");
    assert_eq!(world.take("e.pdf", Way::Added).expect("taken").passages, 1);
    assert_eq!(world.times_read(), 5);
}

#[test]
fn q29_a_file_that_is_not_taken_leaves_nothing() {
    let world = World::new("refused");
    world.put("locked.docx", "!");
    let refused = world.take("locked.docx", Way::Added).expect_err("refused");
    assert!(matches!(&refused, NotTaken::NotRead(NotRead::File(r)) if r.why == Why::Password));
    assert_eq!(
        refused.to_string(),
        "the file was not read: it needs a password"
    );
    assert_eq!(*world.reads.read.lock().expect("lock"), [Format::Word]);
    // Nor is it put in the inbox, where a run could not read it.
    let looked = world
        .documents()
        .look(&world.folder, "locked.docx", Way::Inbox)
        .expect_err("refused");
    assert!(matches!(looked, NotTaken::NotRead(NotRead::File(_))));

    world.put("later.xlsx", "?no memory");
    let later = world.take("later.xlsx", Way::Added).expect_err("not now");
    assert!(matches!(later, NotTaken::NotRead(NotRead::Now(_))));

    let many = "a\x0c".repeat(1_900) + &"a\n\n".repeat(MAX_READ_PASSAGES);
    world.put("many.pdf", many);
    let many = world
        .take("many.pdf", Way::Added)
        .expect_err("too many passages");
    assert!(matches!(&many, NotTaken::NotRead(NotRead::File(r)) if r.why == Why::TooLarge));

    // A text that is not UTF-8, as another editor saves it.
    world.put("utf-16.md", [0xff, 0xfe, 0x41, 0x00]);
    let utf_16 = world.take("utf-16.md", Way::Added).expect_err("not text");
    assert!(matches!(utf_16, NotTaken::NotText));

    for name in [
        "tool.exe",
        "old.doc",
        "old.xls",
        "macros.docm",
        "macros.xlsm",
        "pdf",
    ] {
        world.put(name, "x");
        let refused = world.take(name, Way::Added).expect_err(name);
        assert!(matches!(refused, NotTaken::Ending), "{name}");
    }
    assert!(matches!(
        world.take("../mine/locked.docx", Way::Added),
        Err(NotTaken::Store(StoreError::Path(_)))
    ));
    world.holds_nothing();
}

#[test]
fn a_file_has_the_same_limit_by_every_way_and_a_text_from_outside_a_smaller_one() {
    let (md, pdf) = (DocumentType::of("a.md"), DocumentType::of("a.pdf"));
    for way in [Way::Added, Way::Inbox, Way::Synced] {
        assert_eq!(pdf.expect("a file").most(way), 16 * 1024 * 1024);
    }
    let text = md.expect("a text");
    assert_eq!(text.most(Way::Added), 16 * 1024 * 1024);
    assert_eq!(text.most(Way::Inbox), 1024 * 1024);
    assert_eq!(text.most(Way::Synced), 1024 * 1024);

    let world = World::new("limits");
    for (name, bytes, way) in [
        ("big.pdf", MAX_FILE as u64, Way::Inbox),
        ("big.md", TEXT_MAX_BYTES, Way::Added),
        ("mail.md", OUTSIDE_TEXT_MAX_BYTES, Way::Inbox),
    ] {
        world.put(
            name,
            vec![b'x'; usize::try_from(bytes + 1).expect("a size")],
        );
        let refused = world.take(name, way).expect_err(name);
        assert!(
            matches!(refused, NotTaken::Store(StoreError::TooLarge(most)) if most == bytes),
            "{name}: {refused:?}"
        );
    }
    assert_eq!(world.times_read(), 0, "refused before it is opened");
    world.holds_nothing();
}

#[test]
fn a_text_is_taken_as_it_is() {
    let world = World::new("text");
    world.put("notes.md", "one\n\ntwo");
    let taken = world.take("notes.md", Way::Added).expect("taken");
    assert!(!taken.source.taint);
    assert_eq!((taken.reading, taken.passages), (None, 2));
    assert!(world.take("notes.md", Way::Added).expect("again").source == taken.source);
    world.put("mail.md", "three");
    assert!(
        world
            .take("mail.md", Way::Inbox)
            .expect("taken")
            .source
            .taint
    );
    assert_eq!(world.times_read(), 0);
}

/// The person asks for it (ADR-037, 9): only then does a document read before change, and only
/// when its original reads differently now.
#[test]
fn q29_a_document_is_read_again_only_when_asked_and_its_old_version_stays() {
    let mut world = World::new("read-again");
    world.put("a.pdf", "One page.\x0cAnother.");
    world.put("notes.md", "a text");
    let first = world.take("a.pdf", Way::Inbox).expect("taken").source;
    let text = world.take("notes.md", Way::Added).expect("taken").source;
    let again = |world: &World, id: &str| world.documents().take_again(id, NOW);
    let (same, made) = again(&world, &first.id).expect("read").expect("a document");
    assert_eq!((same.source.id.as_str(), made), (first.id.as_str(), false));
    assert_eq!(world.times_read(), 2, "asked, it is opened");
    assert_eq!(world.rows("events"), 0, "nothing changed");

    // A later reader reads it as other passages.
    world.reads.version = "1.11.0".to_string();
    world.reads.another_way = true;
    // The version and its event are made together, or neither is.
    let rename = |from: &str, to: &str| {
        let sql = format!("ALTER TABLE {from} RENAME TO {to}");
        let renamed = world.database.writer().write(move |tx| {
            tx.execute(&sql, [])?;
            Ok(())
        });
        renamed.expect("renamed");
    };
    rename("payloads", "payloads_away");
    assert!(again(&world, &first.id).is_err(), "no event can be written");
    rename("payloads_away", "payloads");
    assert_eq!((world.rows("sources"), world.rows("readings")), (2, 1));
    let (now, made) = again(&world, &first.id).expect("read").expect("a document");
    assert!(made);
    assert_eq!((now.source.version, now.passages), (2, 2));
    assert_eq!(now.source.origin, first.origin);
    assert_eq!(now.source.sha256, first.sha256, "the same original");
    assert!(now.source.taint);
    let reading = now.reading.as_ref().expect("its reading");
    assert_eq!(reading.reader, "1.11.0");
    let reader = world.database.reader().expect("reader");
    let (kind, payload): (String, String) = reader
        .query_row(
            "SELECT e.kind, CAST(p.body AS TEXT) FROM events e
             JOIN payloads p ON p.id = e.payload_ref",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("its event");
    assert_eq!(kind, "document.read_again");
    assert_eq!(payload, now.recorded().to_string());
    let words = |id: &str| -> String {
        reader
            .query_row(
                "SELECT text FROM passages WHERE source_id = ?1 AND ordinal = 0",
                params![id],
                |row| row.get(0),
            )
            .expect("a passage")
    };
    assert_eq!(words(&first.id), "One page.", "a citation still shows it");
    assert_eq!(words(&now.source.id), "ONE PAGE.");

    // Not an older version, a text or no document at all; and a refusal now changes nothing.
    for id in [&first.id, &text.id, "nothing"] {
        assert!(again(&world, id).expect("asked").is_none(), "{id}");
    }
    world.reads.refuses = true;
    assert!(matches!(
        again(&world, &now.source.id),
        Err(NotTaken::NotRead(NotRead::File(_)))
    ));
    assert_eq!((world.rows("sources"), world.rows("readings")), (3, 2));

    // Nor one that is gone from its source.
    world.reads.refuses = false;
    let (workspace, origin) = (world.workspace.to_string(), first.origin.clone());
    world
        .database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO accounts (id, workspace_id, name, connector, destination,
                                       credential_ref, created_at)
                 VALUES ('a', ?1, 'a', 'example', 'company/documents', 'delego/account/a', 0)",
                params![workspace],
            )?;
            tx.execute(
                "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder,
                                           data_class, added_by, added_at)
                 VALUES ('s', ?1, 's', 'a', 'main', '', 'INTERNAL', 'person', 0)",
                params![workspace],
            )?;
            tx.execute(
                "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                                removed_at)
                 VALUES ('r', ?1, ?2, 's', 'GONE', 1)",
                params![workspace, origin],
            )?;
            Ok(())
        })
        .expect("a removal");
    assert!(again(&world, &now.source.id).expect("asked").is_none());
}
