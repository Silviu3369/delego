//! Retrieval (M2 T2.13): authorisation before search and before materialisation. A document
//! outside the run's scope is never returned, even when it is the best match, and passages are
//! packed within the budget.

use delego_domain::{Clock, DataClass, SystemIds, Timestamp, WorkspaceId};
use delego_retrieval::{
    Scope, estimate_tokens, find, index_source, materialise, passages_of, read_source, search,
};
use delego_storage::Database;
use delego_storage::rusqlite::params;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_793_500_000_000)
    }
}

fn fresh(name: &str) -> Database {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "retrieval-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("root");
    Database::open(&root.join("delego.db"), &FixedClock).expect("open")
}

fn workspace(database: &Database) -> WorkspaceId {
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
    workspace
}

/// Adds a source version and indexes its text; the bytes themselves are not needed here.
fn document(
    database: &Database,
    workspace: WorkspaceId,
    origin: &str,
    class: DataClass,
    text: &str,
) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let id = format!(
        "src_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    );
    let (row, origin) = (id.clone(), origin.to_string());
    database
        .writer()
        .write(move |tx| {
            let version: i64 = tx.query_row(
                "SELECT COALESCE(MAX(version), 0) + 1 FROM sources
                 WHERE workspace_id = ?1 AND origin = ?2",
                params![workspace.to_string(), origin],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, ?4, zeroblob(32), 'text/plain', 0, 0, 0, ?5)",
                params![row, workspace.to_string(), origin, version, class.as_str()],
            )?;
            Ok(())
        })
        .expect("source");
    index_source(database, &id, text).expect("index");
    id
}

/// Marks the document `origin` removed, or, with `returned`, there again, as a sync records it
/// (M9 T9.5; `delego-ledger/tests/sync_sources.rs` tests the syncs themselves).
fn mark_removed(
    database: &Database,
    workspace: WorkspaceId,
    removal: &str,
    origin: &str,
    returned: bool,
) {
    let (removal, origin, workspace) = (
        removal.to_string(),
        origin.to_string(),
        workspace.to_string(),
    );
    database
        .writer()
        .write(move |tx| {
            if returned {
                tx.execute(
                    "UPDATE document_removals SET returned_at = 1 WHERE id = ?1",
                    params![removal],
                )?;
                return Ok(());
            }
            let source = format!("source-of-{workspace}");
            tx.execute(
                "INSERT OR IGNORE INTO accounts (id, workspace_id, name, connector, destination,
                                                 credential_ref, created_at)
                 VALUES (?1, ?2, ?1, 'example', 'halvren/documents', 'delego/account/' || ?1, 0)",
                params![source, workspace],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO sync_sources (id, workspace_id, name, account_id, branch,
                                                     folder, data_class, added_by, added_at)
                 VALUES (?1, ?2, ?1, ?1, 'main', '', 'INTERNAL', 'silviu', 0)",
                params![source, workspace],
            )?;
            tx.execute(
                "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                                removed_at)
                 VALUES (?1, ?2, ?3, ?4, 'GONE', 0)",
                params![removal, workspace, origin, source],
            )?;
            Ok(())
        })
        .expect("removal");
}

fn scope(workspace: WorkspaceId, max: DataClass) -> Scope {
    Scope {
        workspace,
        max_data_class: max,
        sources: None,
    }
}

fn ids(database: &Database, scope: &Scope, query: &str, limit: usize) -> Vec<String> {
    find(&database.reader().expect("reader"), scope, query, limit)
        .expect("find")
        .into_iter()
        .map(|hit| hit.source_id)
        .collect()
}

#[test]
fn documents_outside_the_scope_are_never_returned_even_when_they_match_best() {
    let database = fresh("scope");
    let (mine, other) = (workspace(&database), workspace(&database));
    let allowed = document(
        &database,
        mine,
        "file:a.md",
        DataClass::Internal,
        "Revenue grew in the third quarter.",
    );
    // Each of these matches better than the allowed document and must still never appear.
    let foreign = document(
        &database,
        other,
        "file:a.md",
        DataClass::Public,
        "revenue revenue revenue quarter",
    );
    let confidential = document(
        &database,
        mine,
        "file:board.md",
        DataClass::Confidential,
        "revenue revenue revenue",
    );
    let secret = document(
        &database,
        mine,
        "file:keys.md",
        DataClass::Secret,
        "revenue revenue revenue revenue",
    );
    let older = document(
        &database,
        mine,
        "file:plan.md",
        DataClass::Internal,
        "revenue revenue revenue third quarter",
    );
    let newer = document(
        &database,
        mine,
        "file:plan.md",
        DataClass::Internal,
        "Costs fell.",
    );

    let internal = scope(mine, DataClass::Internal);
    assert_eq!(
        ids(&database, &internal, "revenue quarter", 10),
        [allowed.as_str()]
    );
    // The forbidden matches do not take places in the limit either.
    assert_eq!(ids(&database, &internal, "revenue", 1), [allowed.as_str()]);
    assert_eq!(ids(&database, &internal, "costs", 10), [newer.as_str()]);

    // A higher class admits confidential data; secret data is never retrievable.
    for max in [DataClass::Confidential, DataClass::Secret] {
        let found = ids(&database, &scope(mine, max), "revenue", 10);
        assert_eq!(found, [confidential.clone(), allowed.clone()], "{max:?}");
    }
    let public = ids(&database, &scope(mine, DataClass::Public), "revenue", 10);
    assert!(public.is_empty(), "nothing public in this workspace");

    // A list of sources narrows the scope; an empty list allows nothing.
    let mut listed = scope(mine, DataClass::Confidential);
    listed.sources = Some(BTreeSet::from([
        allowed.clone(),
        foreign.clone(),
        older.clone(),
    ]));
    assert_eq!(ids(&database, &listed, "revenue", 10), [allowed.as_str()]);
    listed.sources = Some(BTreeSet::new());
    assert!(ids(&database, &listed, "revenue", 10).is_empty());

    // The full search gives the same answer, with the passage text and its provenance.
    let reader = database.reader().expect("reader");
    let passages = search(&reader, &internal, "revenue quarter", 10, 1_000).expect("search");
    assert_eq!(passages.len(), 1);
    assert_eq!(
        (passages[0].source_id.as_str(), passages[0].origin.as_str()),
        (allowed.as_str(), "file:a.md")
    );
    assert_eq!(passages[0].data_class, DataClass::Internal);
    assert_eq!(passages[0].text, "Revenue grew in the third quarter.");
    for forbidden in [&foreign, &confidential, &secret, &older] {
        assert!(passages.iter().all(|p| &p.source_id != forbidden));
    }
}

#[test]
fn a_source_that_leaves_the_scope_after_the_search_is_not_read() {
    let database = fresh("recheck");
    let mine = workspace(&database);
    let first = document(
        &database,
        mine,
        "file:a.md",
        DataClass::Internal,
        "Revenue grew.",
    );
    let other = document(
        &database,
        mine,
        "file:b.md",
        DataClass::Internal,
        "Revenue fell.",
    );
    let wide = scope(mine, DataClass::Internal);
    let hits = find(&database.reader().expect("reader"), &wide, "revenue", 10).expect("find");
    assert_eq!(hits.len(), 2);

    // A new version of a.md arrives between the search and the reading: the old one is dropped.
    document(
        &database,
        mine,
        "file:a.md",
        DataClass::Internal,
        "Revenue grew a lot.",
    );
    let reader = database.reader().expect("reader");
    let read = materialise(&reader, &wide, &hits, 1_000).expect("materialise");
    assert_eq!(
        read.iter()
            .map(|p| p.source_id.as_str())
            .collect::<Vec<_>>(),
        [other.as_str()]
    );
    assert!(read.iter().all(|p| p.source_id != first));

    // The scope narrowed in between: nothing outside it is read.
    let mut narrow = wide.clone();
    narrow.sources = Some(BTreeSet::from([first.clone()]));
    assert!(
        materialise(&reader, &narrow, &hits, 1_000)
            .expect("materialise")
            .is_empty()
    );
    let elsewhere = scope(workspace(&database), DataClass::Confidential);
    assert!(
        materialise(&reader, &elsewhere, &hits, 1_000)
            .expect("materialise")
            .is_empty()
    );
}

#[test]
fn passages_are_packed_in_rank_order_within_the_budget() {
    let database = fresh("budget");
    let mine = workspace(&database);
    let best = "revenue revenue revenue ".repeat(20); // 480 bytes, 120 tokens
    let middle = format!("revenue {}", "detail ".repeat(100)); // 708 bytes, 177 tokens
    let small = format!("revenue {}", "note ".repeat(30)); // 158 bytes, 40 tokens
    let text = format!("{best}\n\n{middle}\n\n{small}\n\nunrelated paragraph");
    let source = document(&database, mine, "file:q3.md", DataClass::Internal, &text);
    assert_eq!(passages_of(&text).len(), 4);
    let reader = database.reader().expect("reader");
    let within = scope(mine, DataClass::Internal);

    let all = search(&reader, &within, "revenue", 10, 10_000).expect("search");
    assert_eq!(all.len(), 3, "the unrelated paragraph does not match");
    assert_eq!(all[0].text, best.trim(), "best first");
    assert!(all.iter().all(|p| p.source_id == source));
    assert!(all.iter().all(|p| p.tokens == estimate_tokens(&p.text)));

    // 200 tokens: the best (120) fits, the middle one (177) does not, the small one (40) does.
    let packed = search(&reader, &within, "revenue", 10, 200).expect("search");
    assert_eq!(packed.len(), 2);
    assert_eq!(packed[0].text, best.trim());
    assert_eq!(packed[1].ordinal, 2);
    assert!(packed.iter().map(|p| p.tokens).sum::<u64>() <= 200);

    assert!(
        search(&reader, &within, "revenue", 10, 0)
            .expect("search")
            .is_empty()
    );
    assert_eq!(
        search(&reader, &within, "revenue", 1, 10_000)
            .expect("search")
            .len(),
        1
    );
}

#[test]
fn search_syntax_in_a_query_is_read_as_plain_words() {
    let database = fresh("syntax");
    let mine = workspace(&database);
    document(
        &database,
        mine,
        "file:a.md",
        DataClass::Internal,
        "Revenue grew; NEAR the end costs fell.",
    );
    let within = scope(mine, DataClass::Internal);
    for query in [
        "revenue\" OR *",
        "NEAR(revenue costs)",
        "-revenue",
        "text:revenue",
        "revenue AND",
        "\"\"\"",
        "^revenue{",
        "'; DROP TABLE passages; --",
    ] {
        // Never an error, never more than the scope allows.
        let found = ids(&database, &within, query, 10);
        assert!(found.len() <= 1, "{query}");
    }
    assert_eq!(ids(&database, &within, "text:revenue", 10).len(), 1);
    assert!(ids(&database, &within, "?!* ()", 10).is_empty());
    assert!(ids(&database, &within, "", 10).is_empty());
    let passages: i64 = database
        .reader()
        .expect("reader")
        .query_row("SELECT COUNT(*) FROM passages", [], |row| row.get(0))
        .expect("count");
    assert_eq!(passages, 1);
}

#[test]
fn a_source_version_is_indexed_once_and_the_index_stays_consistent() {
    let database = fresh("index");
    let mine = workspace(&database);
    let id = document(
        &database,
        mine,
        "file:a.md",
        DataClass::Internal,
        "one\n\ntwo\n\nthree",
    );
    assert_eq!(
        index_source(&database, &id, "one\n\ntwo\n\nthree").expect("again"),
        3
    );
    assert_eq!(
        index_source(&database, &id, "other text").expect("again"),
        3,
        "kept"
    );
    let reader = database.reader().expect("reader");
    let count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM passages WHERE source_id = ?1",
            params![id],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(count, 3);
    drop(reader);
    database
        .writer()
        .write(|tx| {
            tx.execute(
                "INSERT INTO passages_fts (passages_fts, rank) VALUES ('integrity-check', 1)",
                [],
            )?;
            Ok(())
        })
        .expect("the full-text index matches its content table");
}

#[test]
fn a_source_is_read_in_whole_passages_within_the_limit_and_only_in_scope() {
    let database = fresh("read");
    let (mine, other) = (workspace(&database), workspace(&database));
    let text = (0..5)
        .map(|n| format!("paragraph {n} {}", "x".repeat(90)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let id = document(&database, mine, "file:a.md", DataClass::Internal, &text);
    let reader = database.reader().expect("reader");
    let within = scope(mine, DataClass::Internal);

    let first = read_source(&reader, &within, &id, 0, 250)
        .expect("read")
        .expect("in scope");
    assert_eq!((first.origin.as_str(), first.version), ("file:a.md", 1));
    assert_eq!(
        first.text.split("\n\n").count(),
        2,
        "two passages of ~103 bytes fit in 250"
    );
    assert!(first.text.starts_with("paragraph 0"));
    assert_eq!(first.next, Some(2));
    let rest = read_source(&reader, &within, &id, 2, 10_000)
        .expect("read")
        .expect("in scope");
    assert!(rest.text.starts_with("paragraph 2") && rest.text.ends_with(&"x".repeat(90)));
    assert_eq!(rest.next, None);
    let tiny = read_source(&reader, &within, &id, 0, 1)
        .expect("read")
        .expect("in scope");
    assert!(tiny.text.starts_with("paragraph 0"), "at least one passage");
    assert_eq!(tiny.next, Some(1));
    let past = read_source(&reader, &within, &id, 99, 1_000)
        .expect("read")
        .expect("in scope");
    assert_eq!((past.text.as_str(), past.next), ("", None));

    // Outside the scope it is indistinguishable from an unknown source.
    let confidential = document(&database, mine, "file:c.md", DataClass::Confidential, "c");
    let secret = document(&database, mine, "file:s.md", DataClass::Secret, "s");
    let foreign = document(&database, other, "file:a.md", DataClass::Public, "f");
    let older = document(&database, mine, "file:v.md", DataClass::Internal, "v1");
    document(&database, mine, "file:v.md", DataClass::Internal, "v2");
    let reader = database.reader().expect("reader");
    for refused in [
        &confidential,
        &secret,
        &foreign,
        &older,
        &"src_unknown".to_string(),
    ] {
        assert_eq!(
            read_source(&reader, &within, refused, 0, 1_000).expect("read"),
            None,
            "{refused}"
        );
    }
    let mut listed = scope(mine, DataClass::Secret);
    assert!(
        read_source(&reader, &listed, &confidential, 0, 100)
            .expect("read")
            .is_some()
    );
    assert!(
        read_source(&reader, &listed, &secret, 0, 100)
            .expect("read")
            .is_none()
    );
    listed.sources = Some(BTreeSet::from([confidential.clone()]));
    assert!(
        read_source(&reader, &listed, &id, 0, 100)
            .expect("read")
            .is_none()
    );
}

/// ADR-036 (7): a removed document is neither found nor read, also one the run was given and one
/// found before it was removed; it comes back as it was.
#[test]
fn q27_a_removed_document_is_neither_found_nor_read() {
    let database = fresh("removed");
    let (mine, other) = (workspace(&database), workspace(&database));
    let text = "Revenue grew in the third quarter.";
    let gone = document(&database, mine, "file:a.md", DataClass::Internal, text);
    let kept = document(
        &database,
        mine,
        "file:b.md",
        DataClass::Internal,
        "Revenue fell.",
    );
    let theirs = document(&database, other, "file:a.md", DataClass::Internal, text);
    let internal = scope(mine, DataClass::Internal);
    let mut given = scope(mine, DataClass::Internal);
    given.sources = Some(BTreeSet::from([gone.clone()]));
    let reader = || database.reader().expect("reader");
    let before = find(&reader(), &internal, "revenue", 10).expect("find");
    assert_eq!(before.len(), 2);

    mark_removed(&database, mine, "r-1", "file:a.md", false);
    assert_eq!(ids(&database, &internal, "revenue", 10), [kept.as_str()]);
    assert!(ids(&database, &given, "revenue", 10).is_empty());
    let read: Vec<String> = materialise(&reader(), &internal, &before, 1_000)
        .expect("materialise")
        .into_iter()
        .map(|passage| passage.source_id)
        .collect();
    assert_eq!(read, [kept.as_str()], "found before it was removed");
    for scope in [&internal, &given] {
        let read = read_source(&reader(), scope, &gone, 0, 1_000).expect("read");
        assert!(read.is_none(), "{read:?}");
    }
    // Only in the workspace whose document it is.
    let found = ids(&database, &scope(other, DataClass::Internal), "revenue", 10);
    assert_eq!(found, [theirs.as_str()]);

    mark_removed(&database, mine, "r-1", "file:a.md", true);
    assert_eq!(ids(&database, &internal, "revenue", 10).len(), 2);
}
