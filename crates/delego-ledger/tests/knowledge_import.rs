//! The import by code (M8 T8.5; ADR-035, 3; gate Q26): a CSV document version and the person's
//! column maps make SOURCE relations, each resting on its document version and row, with no
//! model. Every cell is text. The preview shows what the import makes and refuses, and the
//! import makes exactly that, in one transaction, or nothing. A new version shows what is added,
//! changed and gone; a relation it no longer states needs a look.
//!
//! The kinds here are W5's (`fixtures/w5/schema.json`): data, read from the schema the person
//! enabled. The core crates hold none of them (gate Q22).

use delego_domain::{Clock, DataClass, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    At, ImportEnd, ImportMap, ImportPlan, ImportRequest, ImportWaiting, KnowledgeSource, StreamId,
    Tier, add_knowledge_schema, check_entity_name, create_workspace, enable_knowledge_schema,
    import_rows, imports_waiting, knowledge_entities, knowledge_relations, normalize_entity_name,
    preview_import, reject_relation, stream_events, verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_797_000_000_000);
const W5_SCHEMA: &str = include_str!("../../../fixtures/w5/schema.json");
const W5_TRUTH: &str = include_str!("../../../fixtures/w5/truth.json");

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

struct Fixture {
    database: Database,
    workspace: WorkspaceId,
    other: WorkspaceId,
    added: AtomicUsize,
}

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    /// Adds document version `id` of `origin` with `content`, as Library records it: its
    /// SHA-256, its media type, and a time after every earlier one.
    fn add(
        &self,
        workspace: WorkspaceId,
        id: &str,
        origin: &str,
        version: i64,
        class: &str,
        content: &str,
    ) {
        self.add_as(workspace, id, origin, version, class, content, 0);
    }

    /// As [`Fixture::add`], with the document's taint: 1 for a file added through the inbox.
    #[allow(clippy::too_many_arguments)]
    fn add_as(
        &self,
        workspace: WorkspaceId,
        id: &str,
        origin: &str,
        version: i64,
        class: &str,
        content: &str,
        taint: i64,
    ) {
        let media_type = if origin.ends_with(".csv") {
            "text/csv"
        } else {
            "text/markdown"
        };
        let when = at(1_000 * self.added.fetch_add(1, Ordering::SeqCst) as i64);
        let sha: Vec<u8> = Sha256::digest(content.as_bytes()).to_vec();
        let (id, origin, class, workspace, size) = (
            id.to_string(),
            origin.to_string(),
            class.to_string(),
            workspace.to_string(),
            content.len() as i64,
        );
        let media_type = media_type.to_string();
        self.database
            .writer()
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type,
                                          size, taint, fetched_at, data_class)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        id,
                        workspace,
                        origin,
                        version,
                        sha,
                        media_type,
                        size,
                        taint,
                        when.unix_millis(),
                        class
                    ],
                )?;
                Ok(())
            })
            .expect("source");
    }

    fn csv(&self, id: &str, origin: &str, version: i64, class: &str, content: &str) {
        self.add(self.workspace, id, origin, version, class, content);
    }

    fn kinds(&self) -> Vec<String> {
        stream_events(&self.reader(), &StreamId::Workspace(self.workspace), 0)
            .expect("events")
            .into_iter()
            .map(|event| event.kind)
            .collect()
    }

    fn count(&self, table: &str) -> i64 {
        self.reader()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    /// Every count of the entity layer's records, to show an import made nothing.
    fn records(&self) -> Vec<i64> {
        [
            "entities",
            "entity_names",
            "entity_relations",
            "entity_relation_sources",
            "events",
        ]
        .iter()
        .map(|table| self.count(table))
        .collect()
    }
}

/// A workspace with W5's schema enabled, and another workspace with it too.
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "knowledge-import-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, other, "other", event(), NOW).expect("other workspace");
    for owner in [workspace, other] {
        let schema =
            add_knowledge_schema(&database, owner, W5_SCHEMA, event(), NOW).expect("schema added");
        enable_knowledge_schema(&database, owner, &schema.digest, "silviu", event(), NOW)
            .expect("schema enabled");
    }
    Fixture {
        database,
        workspace,
        other,
        added: AtomicUsize::new(0),
    }
}

/// Marks the document `origin` removed, or, with `returned`, there again, as a sync records it
/// (M9 T9.5; `tests/sync_sources.rs` tests the syncs themselves).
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

fn map(from: (&str, &str), relation: &str, to: (&str, &str)) -> ImportMap {
    ImportMap {
        from: ImportEnd {
            column: from.0.to_string(),
            kind: from.1.to_string(),
        },
        to: ImportEnd {
            column: to.0.to_string(),
            kind: to.1.to_string(),
        },
        relation: relation.to_string(),
    }
}

fn request(f: &Fixture, source_id: &str, content: &str, maps: Vec<ImportMap>) -> ImportRequest {
    ImportRequest {
        workspace: f.workspace,
        source_id: source_id.to_string(),
        content: content.to_string(),
        maps,
    }
}

fn preview(f: &Fixture, source_id: &str, content: &str, maps: Vec<ImportMap>) -> ImportPlan {
    preview_import(&f.reader(), &request(f, source_id, content, maps)).expect("preview")
}

fn import(f: &Fixture, source_id: &str, content: &str, maps: Vec<ImportMap>) -> ImportPlan {
    import_rows(
        &f.database,
        request(f, source_id, content, maps),
        "silviu".to_string(),
        SystemIds,
        NOW,
    )
    .expect("import")
}

/// Imports at `when`: a test of what needs a look imports after the documents it reads were
/// added, as a person does (independent review of T8.5: importing at `NOW`, before every
/// document's time, hid the order that matters).
fn import_at(
    f: &Fixture,
    source_id: &str,
    content: &str,
    maps: Vec<ImportMap>,
    when: Timestamp,
) -> ImportPlan {
    import_rows(
        &f.database,
        request(f, source_id, content, maps),
        "silviu".to_string(),
        SystemIds,
        when,
    )
    .expect("import")
}

/// A time after every document added so far and before the next one (each is added a second
/// after the one before).
fn after_adds(f: &Fixture) -> Timestamp {
    at(1_000 * f.added.load(Ordering::SeqCst) as i64 - 500)
}

/// The relations that need a look, by their names.
fn looks(f: &Fixture) -> BTreeSet<(String, String, String)> {
    let reader = f.reader();
    let names: BTreeMap<String, String> =
        knowledge_entities(&reader, f.workspace, DataClass::Confidential)
            .expect("entities")
            .into_iter()
            .map(|e| (e.id, e.names[0].name.clone()))
            .collect();
    knowledge_relations(&reader, f.workspace, DataClass::Confidential, None)
        .expect("relations")
        .into_iter()
        .filter(|r| r.needs_look)
        .map(|r| (r.kind, names[&r.from].clone(), names[&r.to].clone()))
        .collect()
}

fn refused_import(f: &Fixture, source_id: &str, content: &str, maps: Vec<ImportMap>) -> String {
    let before = f.records();
    let reason = import_rows(
        &f.database,
        request(f, source_id, content, maps.clone()),
        "silviu".to_string(),
        SystemIds,
        NOW,
    )
    .expect_err("refused")
    .to_string();
    assert_eq!(
        f.records(),
        before,
        "a refused import makes nothing: {reason}"
    );
    let previewed = preview_import(&f.reader(), &request(f, source_id, content, maps))
        .expect_err("the preview refuses it too")
        .to_string();
    assert_eq!(previewed, reason, "the preview and the import refuse alike");
    reason
}

const SERVERS: &str = "\
server,role,supplier,managed_by
HFX-APP01,application server,Nordvik Hosting,Tomas Brekke
HFX-APP02,application server,Nordvik Hosting,Lena Okafor
HFX-DC01,domain controller,,Tomas Brekke
";

fn server_maps() -> Vec<ImportMap> {
    vec![
        map(
            ("server", "SERVER"),
            "SUPPLIED_BY",
            ("supplier", "SUPPLIER"),
        ),
        map(("server", "SERVER"), "MANAGED_BY", ("managed_by", "PERSON")),
    ]
}

/// The current SOURCE relations as (kind, from name, to name) with their (source, row)s.
fn source_relations(
    f: &Fixture,
    ceiling: DataClass,
) -> BTreeMap<(String, String, String), BTreeSet<(String, u32)>> {
    let reader = f.reader();
    let names: BTreeMap<String, String> =
        knowledge_entities(&reader, f.workspace, DataClass::Confidential)
            .expect("entities")
            .into_iter()
            .map(|entity| (entity.id, entity.names[0].name.clone()))
            .collect();
    knowledge_relations(&reader, f.workspace, ceiling, None)
        .expect("relations")
        .into_iter()
        .filter(|relation| relation.tier == Tier::Source)
        .map(|relation| {
            let rows = relation
                .sources
                .iter()
                .map(|source| match source.at {
                    At::Row(row) => (source.source_id.clone(), row),
                    At::Passage(_) => panic!("a SOURCE relation rests on rows"),
                })
                .collect();
            (
                (
                    relation.kind.clone(),
                    names[&relation.from].clone(),
                    names[&relation.to].clone(),
                ),
                rows,
            )
        })
        .collect()
}

fn key(kind: &str, from: &str, to: &str) -> (String, String, String) {
    (kind.to_string(), from.to_string(), to.to_string())
}

fn rows(source: &str, rows: &[u32]) -> BTreeSet<(String, u32)> {
    rows.iter().map(|row| (source.to_string(), *row)).collect()
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5/documents")
}

#[test]
fn q26_the_import_equals_the_truths_source_relations() {
    // W5's tables, every version oldest first, each imported with its maps (fixtures/w5): the
    // SOURCE relations are exactly the truth's, each on exactly its rows, and those the new
    // inventory no longer states need a look.
    let f = fixture("w5");
    let truth: Value = serde_json::from_str(W5_TRUTH).expect("truth");
    let documents: BTreeMap<String, Value> = truth["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|d| (d["id"].as_str().expect("id").to_string(), d.clone()))
        .collect();
    let mut maps_of: BTreeMap<String, Vec<ImportMap>> = BTreeMap::new();
    for import in truth["imports"].as_array().expect("imports") {
        fn end(end: &Value) -> (&str, &str) {
            (
                end["column"].as_str().expect("column"),
                end["kind"].as_str().expect("kind"),
            )
        }
        maps_of
            .entry(import["document"].as_str().expect("document").to_string())
            .or_default()
            .push(map(
                end(&import["from"]),
                import["relation"].as_str().expect("relation"),
                end(&import["to"]),
            ));
    }
    let latest = |document: &str| {
        documents[document]["versions"]
            .as_array()
            .expect("versions")
            .len()
    };
    let rounds = maps_of.keys().map(|d| latest(d)).max().expect("a table");
    for version in 1..=rounds {
        for (document, maps) in &maps_of {
            let versions = documents[document]["versions"]
                .as_array()
                .expect("versions");
            let Some(file) = versions.get(version - 1) else {
                continue;
            };
            let file = file.as_str().expect("file");
            let content = std::fs::read_to_string(fixtures_dir().join(file)).expect("document");
            let class = documents[document]["class"].as_str().expect("class");
            let source = format!("{document}@{version}");
            f.csv(
                &source,
                &format!("file:{document}.csv"),
                version as i64,
                class,
                &content,
            );
            let previewed = preview(&f, &source, &content, maps.clone());
            let done = import(&f, &source, &content, maps.clone());
            assert_eq!(
                done, previewed,
                "{source}: the import makes what its preview showed"
            );
        }
    }

    // The truth's entities, by kind and every name they are known by.
    let mut truth_entity: BTreeMap<(String, String), String> = BTreeMap::new();
    for entity in truth["entities"].as_array().expect("entities") {
        for name in entity["names"].as_array().expect("names") {
            truth_entity.insert(
                (
                    entity["kind"].as_str().expect("kind").to_string(),
                    normalize_entity_name(name.as_str().expect("name")),
                ),
                entity["id"].as_str().expect("id").to_string(),
            );
        }
    }
    let reader = f.reader();
    let entity_of: BTreeMap<String, String> =
        knowledge_entities(&reader, f.workspace, DataClass::Confidential)
            .expect("entities")
            .into_iter()
            .map(|entity| {
                let truth_id = truth_entity
                    .get(&(
                        entity.kind.clone(),
                        normalize_entity_name(&entity.names[0].name),
                    ))
                    .unwrap_or_else(|| {
                        panic!(
                            "{} {:?} is not in the truth",
                            entity.kind, entity.names[0].name
                        )
                    })
                    .clone();
                (entity.id, truth_id)
            })
            .collect();

    type Rows = BTreeSet<(String, usize, u32)>;
    let mut actual: BTreeMap<(String, String, String), Rows> = BTreeMap::new();
    let mut actual_look: BTreeSet<(String, String, String)> = BTreeSet::new();
    for relation in
        knowledge_relations(&reader, f.workspace, DataClass::Confidential, None).expect("relations")
    {
        assert_eq!(
            relation.tier,
            Tier::Source,
            "an import makes SOURCE relations only"
        );
        let key = (
            relation.kind.clone(),
            entity_of[&relation.from].clone(),
            entity_of[&relation.to].clone(),
        );
        let set = actual.entry(key.clone()).or_default();
        for source in &relation.sources {
            let (document, version) = source.source_id.rsplit_once('@').expect("document@version");
            let At::Row(row) = source.at else {
                panic!("a SOURCE relation rests on rows")
            };
            set.insert((document.to_string(), version.parse().expect("version"), row));
        }
        if relation.needs_look {
            actual_look.insert(key);
        }
    }
    let mut expected: BTreeMap<(String, String, String), Rows> = BTreeMap::new();
    let mut expected_look: BTreeSet<(String, String, String)> = BTreeSet::new();
    for relation in truth["relations"].as_array().expect("relations") {
        if relation["tier"] != "SOURCE" {
            continue;
        }
        let key = (
            relation["kind"].as_str().expect("kind").to_string(),
            relation["from"].as_str().expect("from").to_string(),
            relation["to"].as_str().expect("to").to_string(),
        );
        let mut newest: BTreeMap<String, usize> = BTreeMap::new();
        let set = expected.entry(key.clone()).or_default();
        for source in relation["rests_on"].as_array().expect("rests on") {
            let document = source["document"].as_str().expect("document").to_string();
            let version = source["version"].as_u64().expect("version") as usize;
            let row = source["row"].as_u64().expect("row") as u32;
            let seen = newest.entry(document.clone()).or_default();
            *seen = (*seen).max(version);
            set.insert((document, version, row));
        }
        if newest
            .iter()
            .any(|(document, version)| latest(document) > *version)
        {
            expected_look.insert(key);
        }
    }
    assert_eq!(
        actual, expected,
        "the import gives exactly the truth's SOURCE relations"
    );
    assert!(
        !expected_look.is_empty(),
        "W5 has a row the new inventory dropped"
    );
    assert_eq!(
        actual_look, expected_look,
        "what the new version no longer states needs a look"
    );
    let chain = verify_chain(&reader, &StreamId::Workspace(f.workspace)).expect("verify");
    assert!(chain.broken.is_none(), "{chain:?}");
}

#[test]
fn q26_the_same_import_twice_makes_nothing_new() {
    let f = fixture("twice");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    let first = import(&f, "servers-v1", SERVERS, server_maps());
    assert_eq!(first.relations_new, 5);
    assert_eq!(first.entities_new, 6, "3 servers, 1 supplier, 2 people");
    let records = f.records();
    let again = preview(&f, "servers-v1", SERVERS, server_maps());
    assert_eq!(
        (
            again.entities_new,
            again.relations_new,
            again.relations_restated,
            again.relations_unchanged
        ),
        (0, 0, 0, 5)
    );
    let done = import(&f, "servers-v1", SERVERS, server_maps());
    assert_eq!(done, again);
    assert_eq!(
        f.records(),
        records,
        "nothing new: no entity, name, relation version or event"
    );
}

/// The imports waiting for the person, as (newest version, imported version, maps).
fn waiting(
    f: &Fixture,
    workspace: WorkspaceId,
    ceiling: DataClass,
) -> Vec<(String, String, Vec<ImportMap>)> {
    let (items, more) = imports_waiting(&f.reader(), workspace, ceiling, 50).expect("waiting");
    assert!(!more);
    items
        .into_iter()
        .map(|item: ImportWaiting| (item.source_id, item.imported_source_id, item.maps))
        .collect()
}

/// M9 T9.8 (independent review, finding 2): the maps saved for a document change only with an
/// event. The same import again writes nothing, not even who saved them or when; an import that
/// makes nothing new but has other maps saves them with `knowledge.import_maps_saved`.
#[test]
fn q27_saved_maps_change_only_with_an_event() {
    let f = fixture("maps-event");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    import(&f, "servers-v1", SERVERS, server_maps());
    let saved = |f: &Fixture| -> (String, i64) {
        f.reader()
            .query_row(
                "SELECT maps_json, saved_at FROM import_maps WHERE origin = 'file:servers.csv'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("saved maps")
    };
    let first = saved(&f);
    let records = f.records();

    // The same maps again, later: nothing new, the saved row untouched.
    import_at(
        &f,
        "servers-v1",
        SERVERS,
        server_maps(),
        Timestamp::from_unix_millis(NOW.unix_millis() + 60_000),
    );
    assert_eq!(f.records(), records);
    assert_eq!(saved(&f), first);

    // Other maps that make nothing new: saved, with an event that says so.
    let one = vec![server_maps()[0].clone()];
    let plan = import(&f, "servers-v1", SERVERS, one.clone());
    assert_eq!((plan.entities_new, plan.relations_new), (0, 0));
    assert_ne!(saved(&f).0, first.0);
    let events = stream_events(&f.reader(), &StreamId::Workspace(f.workspace), 0).expect("events");
    let last = events.last().expect("an event");
    assert_eq!(last.kind, "knowledge.import_maps_saved");
    let payload = last.payload.clone().expect("payload");
    assert_eq!(payload["origin"], "file:servers.csv");
    assert_eq!(payload["source_id"], "servers-v1");
    assert_eq!(payload["maps"], serde_json::to_value(&one).expect("maps"));
    assert_eq!(f.count("events"), records[4] + 1);
}

/// M9 T9.8 (Silviu, 21 Dec 2026: the last confirmed import's maps, for any document): an
/// import keeps its maps; a newer version of the document waits for the person with them, to
/// preview by code and confirm. A later import with other maps replaces them; a document
/// removed from its source waits for nothing until it is back; another workspace and a class
/// above the reader's see none, and a SECRET version waits for no reader.
#[test]
fn q27_an_import_keeps_its_maps_and_a_newer_version_waits_with_them() {
    let f = fixture("saved-maps");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    import(&f, "servers-v1", SERVERS, server_maps());
    assert!(waiting(&f, f.workspace, DataClass::Confidential).is_empty());

    let changed = SERVERS.replace("Lena Okafor", "Ines Varga");
    f.csv("servers-v2", "file:servers.csv", 2, "INTERNAL", &changed);
    assert_eq!(
        waiting(&f, f.workspace, DataClass::Confidential),
        [(
            "servers-v2".to_string(),
            "servers-v1".to_string(),
            server_maps()
        )]
    );
    assert!(waiting(&f, f.other, DataClass::Confidential).is_empty());
    assert!(waiting(&f, f.workspace, DataClass::Public).is_empty());
    // Waiting imports nothing: the preview with the saved maps is the person's to confirm.
    let plan = preview(&f, "servers-v2", &changed, server_maps());
    assert_eq!(plan.changed_count, 1);
    assert!(
        knowledge_relations(&f.reader(), f.workspace, DataClass::Confidential, None)
            .expect("relations")
            .iter()
            .all(|relation| relation.sources.iter().all(|s| s.source_id == "servers-v1"))
    );

    // The person imports it with one map only: that is what the next version waits with.
    let one = vec![server_maps()[0].clone()];
    import(&f, "servers-v2", &changed, one.clone());
    assert!(waiting(&f, f.workspace, DataClass::Confidential).is_empty());
    let again = changed.replace("Nordvik Hosting", "Fjordline Data");
    f.csv("servers-v3", "file:servers.csv", 3, "INTERNAL", &again);
    assert_eq!(
        waiting(&f, f.workspace, DataClass::Confidential),
        [(
            "servers-v3".to_string(),
            "servers-v2".to_string(),
            one.clone()
        )]
    );

    // Removed from its source: nothing waits until it is back.
    mark_removed(
        &f.database,
        f.workspace,
        "removal-1",
        "file:servers.csv",
        false,
    );
    assert!(waiting(&f, f.workspace, DataClass::Confidential).is_empty());
    mark_removed(
        &f.database,
        f.workspace,
        "removal-1",
        "file:servers.csv",
        true,
    );
    assert_eq!(waiting(&f, f.workspace, DataClass::Confidential).len(), 1);

    // An import of the same version twice keeps it imported: nothing waits.
    import(&f, "servers-v3", &again, one.clone());
    import(&f, "servers-v3", &again, one);
    assert!(waiting(&f, f.workspace, DataClass::Confidential).is_empty());

    // A newer version that is SECRET never waits, whatever the reader's class: nothing of the
    // entity layer is SECRET (ADR-035, 5).
    let secret = again.replace("Fjordline Data", "Nordvik Hosting");
    f.csv("servers-v4", "file:servers.csv", 4, "SECRET", &secret);
    assert!(waiting(&f, f.workspace, DataClass::Secret).is_empty());
}

#[test]
fn q26_a_cell_that_holds_a_formula_or_quotes_is_read_as_text() {
    let f = fixture("formula");
    let content = "server,supplier\n\
                   \"=HYPERLINK(\"\"http://x.example\"\",\"\"x\"\")\",\"Calder Software, Ltd.\"\n\
                   =1+2,\"Say \"\"hi\"\"\"\n\
                   +HFX-APP09,@Nordvik\n";
    f.csv("odd-v1", "file:odd.csv", 1, "INTERNAL", content);
    import(
        &f,
        "odd-v1",
        content,
        vec![map(
            ("server", "SERVER"),
            "SUPPLIED_BY",
            ("supplier", "SUPPLIER"),
        )],
    );
    let relations = source_relations(&f, DataClass::Internal);
    let expected: BTreeSet<_> = [
        key(
            "SUPPLIED_BY",
            "=HYPERLINK(\"http://x.example\",\"x\")",
            "Calder Software, Ltd.",
        ),
        key("SUPPLIED_BY", "=1+2", "Say \"hi\""),
        key("SUPPLIED_BY", "+HFX-APP09", "@Nordvik"),
    ]
    .into_iter()
    .collect();
    assert_eq!(relations.keys().cloned().collect::<BTreeSet<_>>(), expected);
    assert_eq!(
        relations[&key("SUPPLIED_BY", "=1+2", "Say \"hi\"")],
        rows("odd-v1", &[3])
    );
}

#[test]
fn q26_a_confidential_document_gives_confidential_relations() {
    let f = fixture("confidential");
    f.csv("servers-v1", "file:servers.csv", 1, "CONFIDENTIAL", SERVERS);
    let previewed = preview(&f, "servers-v1", SERVERS, server_maps());
    assert_eq!(previewed.data_class, DataClass::Confidential);
    import(&f, "servers-v1", SERVERS, server_maps());
    let reader = f.reader();
    let relations = knowledge_relations(&reader, f.workspace, DataClass::Confidential, None)
        .expect("relations");
    assert_eq!(relations.len(), 5);
    assert!(
        relations
            .iter()
            .all(|r| r.data_class == DataClass::Confidential)
    );
    for entity in
        knowledge_entities(&reader, f.workspace, DataClass::Confidential).expect("entities")
    {
        assert!(
            entity
                .names
                .iter()
                .all(|n| n.data_class == DataClass::Confidential)
        );
    }
    assert!(
        knowledge_relations(&reader, f.workspace, DataClass::Internal, None)
            .expect("relations")
            .is_empty()
    );
    assert!(
        knowledge_entities(&reader, f.workspace, DataClass::Internal)
            .expect("entities")
            .is_empty()
    );
}

#[test]
fn q26_the_preview_shows_what_the_import_makes_and_the_rows_it_refuses() {
    let f = fixture("preview");
    let content = "\
server,role,supplier,managed_by
HFX-APP01,application server,Nordvik Hosting,Tomas Brekke
HFX-APP01,application server,Nordvik Hosting,Tomas Brekke
HFX-DC01,domain controller,,Tomas Brekke
HFX-WEB01,web,Nordvik Hosting
Tomas\u{0007}Brekke,x,Nordvik Hosting,Tomas Brekke
HFX-APP02,application server,Nordvik Hosting,Lena Okafor
";
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", content);
    let records = f.records();
    let header = preview(&f, "servers-v1", content, vec![]);
    assert_eq!(
        header.header,
        vec!["server", "role", "supplier", "managed_by"]
    );
    assert_eq!(header.rows, 6);
    assert_eq!(header.first_rows.len(), 5);
    assert_eq!(header.first_rows[0].number, 2);
    assert_eq!(header.first_rows[0].cells[0], "HFX-APP01");
    let plan = preview(&f, "servers-v1", content, server_maps());
    assert_eq!(f.records(), records, "a preview writes nothing");
    assert_eq!(plan.origin, "file:servers.csv");
    assert_eq!(plan.version, 1);
    assert_eq!(plan.data_class, DataClass::Internal);
    let refused: Vec<(u32, String)> = plan
        .refused
        .iter()
        .map(|r| (r.row, r.reason.clone()))
        .collect();
    assert_eq!(
        refused,
        vec![
            (3, "repeats row 2".to_string()),
            (4, "SUPPLIED_BY: the cell `supplier` is empty".to_string()),
            (5, "has 3 cells; the header has 4".to_string()),
            (
                6,
                "the cell `server`: an entity's name holds a control or invisible character"
                    .to_string()
            ),
        ]
    );
    assert_eq!(plan.refused_count, 4);
    // Rows 2 and 7 make 4 relations; row 4 its MANAGED_BY one.
    assert_eq!(plan.relations_new, 5);
    assert_eq!(plan.entities_new, 6, "3 servers, 1 supplier, 2 people");
    assert_eq!(plan.added_count, 5);
    assert!(plan.added.iter().any(|line| line.kind == "MANAGED_BY"
        && line.from == "HFX-DC01"
        && line.to == "Tomas Brekke"));
    assert_eq!((plan.changed_count, plan.gone_count), (0, 0));
    let done = import(&f, "servers-v1", content, server_maps());
    assert_eq!(
        done, plan,
        "the import makes exactly what its preview showed"
    );
    let kinds = f.kinds();
    assert_eq!(
        kinds
            .iter()
            .filter(|k| *k == "knowledge.relation_imported")
            .count(),
        5
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| *k == "knowledge.entity_created")
            .count(),
        6
    );
    assert_eq!(kinds.last().map(String::as_str), Some("knowledge.imported"));
    let summary = stream_events(&f.reader(), &StreamId::Workspace(f.workspace), 0)
        .expect("events")
        .into_iter()
        .last()
        .expect("summary");
    let payload: Value = summary.payload.expect("payload");
    assert_eq!(payload["source_id"], "servers-v1");
    assert_eq!(payload["by"], "silviu");
    assert_eq!(payload["relations_new"], 5);
    assert_eq!(payload["refused"], 4);
    assert_eq!(payload["maps"][0]["relation"], "SUPPLIED_BY");
}

#[test]
fn q26_a_relation_two_rows_state_rests_on_both() {
    let f = fixture("two-rows");
    let content = "application,server,owner\nFreightDesk,HFX-APP01,Milan Dorsey\nFreightDesk,HFX-DB01,Milan Dorsey\n";
    f.csv("apps-v1", "file:applications.csv", 1, "INTERNAL", content);
    let plan = import(
        &f,
        "apps-v1",
        content,
        vec![map(
            ("application", "APPLICATION"),
            "MANAGED_BY",
            ("owner", "PERSON"),
        )],
    );
    assert_eq!((plan.relations_new, plan.refused_count), (1, 0));
    let relations = source_relations(&f, DataClass::Internal);
    assert_eq!(
        relations[&key("MANAGED_BY", "FreightDesk", "Milan Dorsey")],
        rows("apps-v1", &[2, 3])
    );
}

fn applications(owner_of_portal: &str, route_server: &str, last: &str) -> String {
    format!(
        "application,server,owner\n\
         FreightDesk,HFX-APP01,Milan Dorsey\n\
         Route Planner,{route_server},Milan Dorsey\n\
         Customer Portal,HFX-WEB01,{owner_of_portal}\n\
         {last}\n"
    )
}

fn application_maps() -> Vec<ImportMap> {
    vec![
        map(
            ("application", "APPLICATION"),
            "RUNS_ON",
            ("server", "SERVER"),
        ),
        map(
            ("application", "APPLICATION"),
            "MANAGED_BY",
            ("owner", "PERSON"),
        ),
    ]
}

#[test]
fn q26_a_new_version_shows_what_is_added_changed_and_gone() {
    let f = fixture("new-version");
    let v1 = applications(
        "Maren Solberg",
        "HFX-APP02",
        "Fax Gateway,HFX-APP02,Lena Okafor",
    );
    let v2 = applications(
        "Kofi Rasmussen",
        "HFX-APP01",
        "Yard Manager,HFX-WMS01,Jonas Albescu",
    );
    f.csv("apps-v1", "file:applications.csv", 1, "INTERNAL", &v1);
    import(&f, "apps-v1", &v1, application_maps());
    f.csv("apps-v2", "file:applications.csv", 2, "INTERNAL", &v2);
    let plan = preview(&f, "apps-v2", &v2, application_maps());
    let changed: BTreeSet<(String, String, String, String)> = plan
        .changed
        .iter()
        .map(|c| (c.kind.clone(), c.from.clone(), c.was.clone(), c.now.clone()))
        .collect();
    assert_eq!(
        changed,
        [
            ("RUNS_ON", "Route Planner", "HFX-APP02", "HFX-APP01"),
            (
                "MANAGED_BY",
                "Customer Portal",
                "Maren Solberg",
                "Kofi Rasmussen"
            ),
        ]
        .into_iter()
        .map(|(a, b, c, d)| (a.to_string(), b.to_string(), c.to_string(), d.to_string()))
        .collect()
    );
    let line = |l: &delego_ledger::ImportLine| (l.kind.clone(), l.from.clone(), l.to.clone());
    assert_eq!(
        plan.gone.iter().map(line).collect::<BTreeSet<_>>(),
        [
            key("RUNS_ON", "Fax Gateway", "HFX-APP02"),
            key("MANAGED_BY", "Fax Gateway", "Lena Okafor")
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        plan.added.iter().map(line).collect::<BTreeSet<_>>(),
        [
            key("RUNS_ON", "Yard Manager", "HFX-WMS01"),
            key("MANAGED_BY", "Yard Manager", "Jonas Albescu")
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        (plan.changed_count, plan.gone_count, plan.added_count),
        (2, 2, 2)
    );
    // FreightDesk's two relations, Route Planner's MANAGED_BY and Customer Portal's RUNS_ON.
    assert_eq!(plan.relations_restated, 4);
    assert_eq!(plan.relations_new, 4, "two changed, two added");
    import(&f, "apps-v2", &v2, application_maps());
    let reader = f.reader();
    let names: BTreeMap<String, String> =
        knowledge_entities(&reader, f.workspace, DataClass::Internal)
            .expect("entities")
            .into_iter()
            .map(|e| (e.id, e.names[0].name.clone()))
            .collect();
    let looks: BTreeSet<(String, String, String)> =
        knowledge_relations(&reader, f.workspace, DataClass::Internal, None)
            .expect("relations")
            .into_iter()
            .filter(|r| r.needs_look)
            .map(|r| (r.kind, names[&r.from].clone(), names[&r.to].clone()))
            .collect();
    assert_eq!(
        looks,
        [
            key("RUNS_ON", "Fax Gateway", "HFX-APP02"),
            key("MANAGED_BY", "Fax Gateway", "Lena Okafor"),
            key("RUNS_ON", "Route Planner", "HFX-APP02"),
            key("MANAGED_BY", "Customer Portal", "Maren Solberg"),
        ]
        .into_iter()
        .collect(),
        "what version 2 no longer states needs a look; what it states again does not"
    );
    let relations = source_relations(&f, DataClass::Internal);
    assert_eq!(
        relations[&key("RUNS_ON", "FreightDesk", "HFX-APP01")],
        [("apps-v1".to_string(), 2), ("apps-v2".to_string(), 2)]
            .into_iter()
            .collect()
    );
}

#[test]
fn q26_a_relation_keeps_the_rows_of_its_newest_10_versions() {
    let f = fixture("eleven");
    let content = "application,server\nFreightDesk,HFX-APP01\n";
    let maps = vec![map(
        ("application", "APPLICATION"),
        "RUNS_ON",
        ("server", "SERVER"),
    )];
    for version in 1..=11 {
        let source = format!("apps-v{version}");
        f.csv(
            &source,
            "file:applications.csv",
            version,
            "INTERNAL",
            content,
        );
        let plan = import(&f, &source, content, maps.clone());
        assert_eq!(plan.refused_count, 0, "version {version}");
    }
    let relations = source_relations(&f, DataClass::Internal);
    let expected: BTreeSet<(String, u32)> = (2..=11).map(|v| (format!("apps-v{v}"), 2)).collect();
    assert_eq!(
        relations[&key("RUNS_ON", "FreightDesk", "HFX-APP01")],
        expected
    );
    let looks = knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, None)
        .expect("relations")
        .into_iter()
        .filter(|r| r.needs_look)
        .count();
    assert_eq!(looks, 0);
}

#[test]
fn q26_a_relation_the_person_rejected_stays_rejected_when_imported_again() {
    let f = fixture("rejected");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    import(&f, "servers-v1", SERVERS, server_maps());
    let reader = f.reader();
    let names: BTreeMap<String, String> =
        knowledge_entities(&reader, f.workspace, DataClass::Internal)
            .expect("entities")
            .into_iter()
            .map(|e| (e.id, e.names[0].name.clone()))
            .collect();
    let dc01 = knowledge_relations(&reader, f.workspace, DataClass::Internal, None)
        .expect("relations")
        .into_iter()
        .find(|r| names[&r.from] == "HFX-DC01")
        .expect("HFX-DC01's relation");
    reject_relation(&f.database, f.workspace, &dc01.id, "silviu", event(), NOW).expect("rejected");
    f.csv("servers-v2", "file:servers.csv", 2, "INTERNAL", SERVERS);
    let plan = preview(&f, "servers-v2", SERVERS, server_maps());
    assert_eq!(
        (
            plan.relations_decided,
            plan.relations_restated,
            plan.relations_new
        ),
        (1, 4, 0)
    );
    import(&f, "servers-v2", SERVERS, server_maps());
    let relations = source_relations(&f, DataClass::Internal);
    assert!(!relations.contains_key(&key("MANAGED_BY", "HFX-DC01", "Tomas Brekke")));
    assert_eq!(relations.len(), 4);
}

#[test]
fn q26_an_import_is_refused_whole() {
    let f = fixture("refused");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    let one = |from: (&str, &str), relation: &str, to: (&str, &str)| vec![map(from, relation, to)];
    let cases: Vec<(Vec<ImportMap>, &str)> = vec![
        (
            one(("host", "SERVER"), "MANAGED_BY", ("managed_by", "PERSON")),
            "no column `host` in the header",
        ),
        (
            one(
                ("server", "MACHINE"),
                "MANAGED_BY",
                ("managed_by", "PERSON"),
            ),
            "`MACHINE` is not an entity kind of the enabled schema",
        ),
        (
            one(("server", "SERVER"), "OWNS", ("managed_by", "PERSON")),
            "`OWNS` is not a relation kind of the enabled schema",
        ),
        (
            one(
                ("server", "SERVER"),
                "SUPPLIED_BY",
                ("managed_by", "PERSON"),
            ),
            "SUPPLIED_BY does not join SERVER to PERSON",
        ),
        (
            one(("server", "SERVER"), "MANAGED_BY", ("server", "PERSON")),
            "a map joins two different columns",
        ),
        (
            vec![
                map(("server", "SERVER"), "MANAGED_BY", ("managed_by", "PERSON")),
                map(("server", "SERVER"), "MANAGED_BY", ("managed_by", "PERSON")),
            ],
            "the same map twice",
        ),
        (
            (0..17)
                .map(|_| map(("server", "SERVER"), "MANAGED_BY", ("managed_by", "PERSON")))
                .collect(),
            "an import has at most 16 maps",
        ),
    ];
    for (maps, expected) in cases {
        let reason = refused_import(&f, "servers-v1", SERVERS, maps);
        assert!(
            reason.contains(expected),
            "{reason:?} should say {expected:?}"
        );
    }
    let maps = server_maps;
    // No map: the preview shows the header to map, the import makes nothing.
    let before = f.records();
    let reason = import_rows(
        &f.database,
        request(&f, "servers-v1", SERVERS, vec![]),
        "silviu".to_string(),
        SystemIds,
        NOW,
    )
    .expect_err("no map")
    .to_string();
    assert!(
        reason.contains("an import maps at least one relation"),
        "{reason}"
    );
    assert_eq!(f.records(), before);
    assert_eq!(preview(&f, "servers-v1", SERVERS, vec![]).header.len(), 4);
    // The stored file is not the version recorded.
    let changed = SERVERS.replace("Lena Okafor", "Someone Else");
    let reason = refused_import(&f, "servers-v1", &changed, maps());
    assert!(reason.contains("is not the version recorded"), "{reason}");
    // A document that does not read as CSV.
    let broken = "server,supplier\n\"HFX-APP01,Nordvik\n";
    f.csv("broken-v1", "file:broken.csv", 1, "INTERNAL", broken);
    let reason = refused_import(&f, "broken-v1", broken, maps());
    assert!(
        reason.contains("row 2: a quoted cell is never closed"),
        "{reason}"
    );
    // Only a CSV document.
    let notes = "server,supplier\nHFX-APP01,Nordvik\n";
    f.csv("notes-v1", "file:notes.md", 1, "INTERNAL", notes);
    let reason = refused_import(&f, "notes-v1", notes, maps());
    assert!(
        reason.contains("only a CSV document is imported"),
        "{reason}"
    );
    // Nothing SECRET.
    f.csv("keys-v1", "file:keys.csv", 1, "SECRET", SERVERS);
    let reason = refused_import(&f, "keys-v1", SERVERS, maps());
    assert!(
        reason.contains("nothing SECRET is ever knowledge"),
        "{reason}"
    );
    // Another workspace's document is not found.
    f.add(
        f.other,
        "other-v1",
        "file:servers.csv",
        1,
        "INTERNAL",
        SERVERS,
    );
    let reason = refused_import(&f, "other-v1", SERVERS, maps());
    assert!(
        reason.contains("no document `other-v1` in this workspace"),
        "{reason}"
    );
    let reason = refused_import(&f, "missing", SERVERS, maps());
    assert!(
        reason.contains("no document `missing` in this workspace"),
        "{reason}"
    );
    // At most 5,000 rows of data.
    let mut large = String::from("server,supplier,managed_by\n");
    for n in 0..5_001 {
        large.push_str(&format!("HFX-{n},Nordvik Hosting,Tomas Brekke\n"));
    }
    f.csv("large-v1", "file:large.csv", 1, "INTERNAL", &large);
    let reason = refused_import(&f, "large-v1", &large, maps());
    assert!(
        reason.contains("large.csv cannot be imported: it has more than 5000 rows of data"),
        "{reason}"
    );
    // An empty document has no header.
    f.csv("empty-v1", "file:empty.csv", 1, "INTERNAL", "");
    let reason = refused_import(&f, "empty-v1", "", maps());
    assert!(
        reason.contains("the document has no header row"),
        "{reason}"
    );
}

#[test]
fn q26_a_row_naming_one_entity_at_both_ends_is_refused() {
    let f = fixture("self");
    let content = "process,depends_on\nDispatch,Shipment planning\nInvoicing, invoicing \n";
    f.csv("deps-v1", "file:deps.csv", 1, "INTERNAL", content);
    let plan = import(
        &f,
        "deps-v1",
        content,
        vec![map(
            ("process", "PROCESS"),
            "DEPENDS_ON",
            ("depends_on", "PROCESS"),
        )],
    );
    assert_eq!(plan.relations_new, 1);
    assert_eq!(
        plan.refused
            .iter()
            .map(|r| (r.row, r.reason.as_str()))
            .collect::<Vec<_>>(),
        vec![(3, "DEPENDS_ON: both ends name the same entity")]
    );
}

#[test]
fn q26_the_imported_names_and_relations_rest_on_their_rows() {
    let f = fixture("rows");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    import(&f, "servers-v1", SERVERS, server_maps());
    let relations = source_relations(&f, DataClass::Internal);
    assert_eq!(
        relations[&key("SUPPLIED_BY", "HFX-APP02", "Nordvik Hosting")],
        rows("servers-v1", &[3])
    );
    assert_eq!(
        relations[&key("MANAGED_BY", "HFX-DC01", "Tomas Brekke")],
        rows("servers-v1", &[4])
    );
    let reader = f.reader();
    let tomas = knowledge_entities(&reader, f.workspace, DataClass::Internal)
        .expect("entities")
        .into_iter()
        .find(|e| e.names[0].name == "Tomas Brekke")
        .expect("Tomas Brekke");
    let sources: BTreeSet<KnowledgeSource> = tomas.names[0]
        .statements
        .iter()
        .map(|s| s.source.clone())
        .collect();
    assert_eq!(
        sources,
        [2, 4]
            .into_iter()
            .map(|row| KnowledgeSource {
                source_id: "servers-v1".to_string(),
                at: At::Row(row)
            })
            .collect()
    );
    assert!(
        tomas.names[0]
            .statements
            .iter()
            .all(|s| s.tier == Tier::Source)
    );
}

fn owner_maps() -> Vec<ImportMap> {
    vec![map(
        ("application", "APPLICATION"),
        "MANAGED_BY",
        ("owner", "PERSON"),
    )]
}

/// Independent review of T8.5, finding 1: only a document's latest version is imported, so a
/// relation it states is never recorded as decided after a newer version that no longer states
/// it; the refusal names the file, never its folder.
#[test]
fn q26_only_a_documents_latest_version_is_imported() {
    let f = fixture("latest");
    let v1 = applications(
        "Maren Solberg",
        "HFX-APP02",
        "Fax Gateway,HFX-APP02,Lena Okafor",
    );
    let v2 = applications(
        "Kofi Rasmussen",
        "HFX-APP01",
        "Yard Manager,HFX-WMS01,Jonas Albescu",
    );
    let origin = "file:C:\\exports\\it\\applications.csv";
    f.csv("apps-v1", origin, 1, "INTERNAL", &v1);
    f.csv("apps-v2", origin, 2, "INTERNAL", &v2);
    let reason = refused_import(&f, "apps-v1", &v1, application_maps());
    assert!(
        reason.contains("applications.csv version 1 is not its latest: version 2 is"),
        "{reason}"
    );
    assert!(!reason.contains("exports"), "{reason}");
    let plan = import_at(&f, "apps-v2", &v2, application_maps(), after_adds(&f));
    assert_eq!(plan.version, 2);
}

/// Independent review of T8.5, finding 1 (ADR-035, 10): a look one document owes stays when
/// another document's import states the relation again; only a newer version of that document
/// that states it, or the person's look, clears it. The imports are made after the documents
/// they read were added, as a person makes them.
#[test]
fn q26_a_look_one_document_owes_stays_when_another_states_the_relation_again() {
    let f = fixture("look-per-document");
    let owners = |rows: &str| format!("application,owner\n{rows}");
    let freightdesk = key("MANAGED_BY", "FreightDesk", "Milan Dorsey");
    let a1 = owners("FreightDesk,Milan Dorsey\n");
    f.csv("owners-v1", "file:owners.csv", 1, "INTERNAL", &a1);
    import_at(&f, "owners-v1", &a1, owner_maps(), after_adds(&f));
    let b1 = owners("FreightDesk,Milan Dorsey\nRoute Planner,Milan Dorsey\n");
    f.csv("apps-v1", "file:applications.csv", 1, "INTERNAL", &b1);
    import_at(&f, "apps-v1", &b1, owner_maps(), after_adds(&f));
    assert!(looks(&f).is_empty());
    // applications.csv's version 2 no longer states it.
    let b2 = owners("Route Planner,Milan Dorsey\n");
    f.csv("apps-v2", "file:applications.csv", 2, "INTERNAL", &b2);
    let plan = import_at(&f, "apps-v2", &b2, owner_maps(), after_adds(&f));
    assert_eq!(plan.gone_count, 1);
    assert_eq!(looks(&f), [freightdesk.clone()].into_iter().collect());
    // owners.csv's version 2 states it again: that clears nothing applications.csv owes.
    let a2 = owners("FreightDesk,Milan Dorsey\nYard Manager,Jonas Albescu\n");
    f.csv("owners-v2", "file:owners.csv", 2, "INTERNAL", &a2);
    let plan = import_at(&f, "owners-v2", &a2, owner_maps(), after_adds(&f));
    assert_eq!(plan.relations_restated, 1);
    assert_eq!(
        looks(&f),
        [freightdesk.clone()].into_iter().collect(),
        "applications.csv still no longer states it"
    );
    // applications.csv's version 3 states it again: the look is cleared.
    let b3 = owners("FreightDesk,Milan Dorsey\nRoute Planner,Milan Dorsey\n");
    f.csv("apps-v3", "file:applications.csv", 3, "INTERNAL", &b3);
    import_at(&f, "apps-v3", &b3, owner_maps(), after_adds(&f));
    assert!(looks(&f).is_empty());
}

/// Independent review of T8.5, finding 3: a relation at its 10 sources, imported again, makes
/// nothing new: the rows it would add are the oldest, which the 10 leave out again.
#[test]
fn q26_a_relation_at_10_sources_imported_again_makes_nothing_new() {
    let f = fixture("ten-again");
    let mut servers = String::from("application,owner,server\n");
    for n in 1..=8 {
        servers.push_str(&format!("FreightDesk,Milan Dorsey,HFX-APP0{n}\n"));
    }
    let mut apps = String::from("application,owner,note\n");
    for n in 1..=3 {
        apps.push_str(&format!("FreightDesk,Milan Dorsey,{n}\n"));
    }
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", &servers);
    import_at(&f, "servers-v1", &servers, owner_maps(), after_adds(&f));
    f.csv("apps-v1", "file:applications.csv", 1, "INTERNAL", &apps);
    import_at(&f, "apps-v1", &apps, owner_maps(), after_adds(&f));
    let freightdesk = key("MANAGED_BY", "FreightDesk", "Milan Dorsey");
    let rested = source_relations(&f, DataClass::Internal)[&freightdesk].clone();
    assert_eq!(rested.len(), 10, "11 rows state it: it rests on 10");
    let records = f.records();
    let again = preview(&f, "servers-v1", &servers, owner_maps());
    assert_eq!(
        (
            again.relations_new,
            again.relations_restated,
            again.relations_unchanged
        ),
        (0, 0, 1)
    );
    import_at(&f, "servers-v1", &servers, owner_maps(), after_adds(&f));
    assert_eq!(
        f.records(),
        records,
        "nothing new: no relation version and no event"
    );
    assert_eq!(
        source_relations(&f, DataClass::Internal)[&freightdesk],
        rested
    );
}

/// Independent review of T8.5, findings 4 and 6: a header that names a column twice (also once
/// with a hidden character, or composed differently), holds a control character or a name longer
/// than 256 characters, a map's column longer than that, or more than 200 columns are refused
/// whole, also when previewed with no map; a long cell is shown cut, as a preview only shows it.
#[test]
fn q26_a_header_that_names_a_column_twice_or_hides_a_character_is_refused() {
    let f = fixture("header");
    let maps = || {
        vec![map(
            ("server", "SERVER"),
            "SUPPLIED_BY",
            ("supplier", "SUPPLIER"),
        )]
    };
    let long = "x".repeat(257);
    let wide = (1..=201)
        .map(|n| format!("c{n}"))
        .collect::<Vec<_>>()
        .join(",");
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "hidden",
            "server,supplier,supplier\u{200B}".to_string(),
            "the header's column 3 holds a control or invisible character",
        ),
        (
            "control",
            "server,supplier,note\u{7}".to_string(),
            "the header's column 3 holds a control or invisible character",
        ),
        (
            "twice",
            "server,supplier, supplier".to_string(),
            "the header names `supplier` twice",
        ),
        (
            "composed",
            "server,supplier,caf\u{e9},cafe\u{301}".to_string(),
            "the header names `caf\u{e9}` twice",
        ),
        (
            "long",
            format!("server,supplier,{long}"),
            "the header's column 3 is longer than 256 characters",
        ),
        (
            "wide",
            format!("server,supplier,{wide}"),
            "row 1 has more than 200 cells",
        ),
    ];
    for (id, header, expected) in cases {
        let columns = header.split(',').count();
        let row = std::iter::once("HFX-APP01")
            .chain(std::iter::once("Nordvik Hosting"))
            .chain(std::iter::repeat_n("x", columns - 2))
            .collect::<Vec<_>>()
            .join(",");
        let content = format!("{header}\n{row}\n");
        let origin = format!("file:{id}.csv");
        f.csv(id, &origin, 1, "INTERNAL", &content);
        let reason = refused_import(&f, id, &content, maps());
        assert!(reason.contains(expected), "{id}: {reason}");
        assert!(reason.chars().count() < 400, "{id}: {reason}");
        preview_import(&f.reader(), &request(&f, id, &content, vec![]))
            .expect_err("refused with no map too");
    }
    // A map's column longer than a header's name may be.
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    let reason = refused_import(
        &f,
        "servers-v1",
        SERVERS,
        vec![map(
            (long.as_str(), "SERVER"),
            "SUPPLIED_BY",
            ("supplier", "SUPPLIER"),
        )],
    );
    assert!(
        reason.contains("a column's name is at most 256 characters"),
        "{reason}"
    );
    assert!(!reason.contains(&long), "{reason}");
    // A long cell is shown cut; the document is read whole.
    let note = "z".repeat(300);
    let content = format!("server,supplier,note\nHFX-APP01,Nordvik Hosting,{note}\n");
    f.csv("notes-v1", "file:notes.csv", 1, "INTERNAL", &content);
    let plan = preview(&f, "notes-v1", &content, maps());
    assert_eq!(
        plan.first_rows[0].cells[2],
        format!("{}\u{2026}", "z".repeat(200))
    );
    assert_eq!(plan.relations_new, 1);
}

/// Silviu, 12 Dec 2026 (independent review of T8.5, finding 2): a CSV document added through the
/// inbox, content Delego cannot vouch for, is imported, and every name and relation it states
/// is marked tainted, as anything derived from it is (security.md §2). A relation it states
/// stays tainted when a document the person added states it too; the preview says where the
/// document came from.
#[test]
fn q26_a_document_from_the_inbox_gives_tainted_names_and_relations() {
    let f = fixture("inbox");
    f.add_as(
        f.workspace,
        "inbox-v1",
        "file:inventory.csv",
        1,
        "INTERNAL",
        SERVERS,
        1,
    );
    let plan = preview(&f, "inbox-v1", SERVERS, server_maps());
    assert!(plan.tainted, "the preview says it came through the inbox");
    import_at(&f, "inbox-v1", SERVERS, server_maps(), after_adds(&f));
    let reader = f.reader();
    let relations =
        knowledge_relations(&reader, f.workspace, DataClass::Internal, None).expect("relations");
    assert_eq!(relations.len(), 5);
    assert!(relations.iter().all(|r| r.tainted), "{relations:?}");
    let entities = knowledge_entities(&reader, f.workspace, DataClass::Internal).expect("entities");
    assert!(
        entities
            .iter()
            .flat_map(|e| &e.names)
            .flat_map(|n| &n.statements)
            .all(|s| s.tainted)
    );
    // The person's own document states one of them again: it stays tainted.
    let own = "server,supplier\nHFX-APP01,Nordvik Hosting\n";
    f.csv("own-v1", "file:own.csv", 1, "INTERNAL", own);
    let plan = import_at(
        &f,
        "own-v1",
        own,
        vec![map(
            ("server", "SERVER"),
            "SUPPLIED_BY",
            ("supplier", "SUPPLIER"),
        )],
        after_adds(&f),
    );
    assert!(!plan.tainted);
    assert_eq!(plan.relations_restated, 1);
    let restated = knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, None)
        .expect("relations")
        .into_iter()
        .find(|r| r.kind == "SUPPLIED_BY" && r.version == 2)
        .expect("restated");
    assert!(restated.tainted);
}

/// Silviu, 12 Dec 2026 (independent review of T8.5, finding 3): past 10 sources, a relation
/// keeps the newest row of each document that states it first, then the newest rows, so a new
/// version of any of them that no longer states it sends it for a look.
#[test]
fn q26_past_10_sources_a_relation_keeps_a_row_of_each_document() {
    let f = fixture("each-document");
    let freightdesk = key("MANAGED_BY", "FreightDesk", "Milan Dorsey");
    let owners = "application,owner\nFreightDesk,Milan Dorsey\n";
    f.csv("owners-v1", "file:owners.csv", 1, "INTERNAL", owners);
    import_at(&f, "owners-v1", owners, owner_maps(), after_adds(&f));
    let mut servers = String::from("application,owner,server\n");
    for n in 1..=10 {
        servers.push_str(&format!("FreightDesk,Milan Dorsey,HFX-APP{n:02}\n"));
    }
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", &servers);
    import_at(&f, "servers-v1", &servers, owner_maps(), after_adds(&f));
    let rested = source_relations(&f, DataClass::Internal)[&freightdesk].clone();
    assert_eq!(rested.len(), 10);
    assert!(
        rested.contains(&("owners-v1".to_string(), 2)),
        "owners.csv keeps its row: {rested:?}"
    );
    assert!(rested.contains(&("servers-v1".to_string(), 11)));
    assert!(
        !rested.contains(&("servers-v1".to_string(), 2)),
        "{rested:?}"
    );
    // owners.csv's version 2 no longer states it: it needs a look.
    let owners_v2 = "application,owner\nRoute Planner,Milan Dorsey\n";
    f.csv("owners-v2", "file:owners.csv", 2, "INTERNAL", owners_v2);
    import_at(&f, "owners-v2", owners_v2, owner_maps(), after_adds(&f));
    assert_eq!(looks(&f), [freightdesk].into_iter().collect());
}

/// Silviu, 12 Dec 2026 (independent review of T8.5, finding 7; ADR-035, 3): a name that mixes
/// letters of the Latin, Cyrillic or Greek alphabets is refused, so a name cannot read as
/// another; a name written wholly in one of them is a name.
#[test]
fn q26_a_name_that_mixes_alphabets_is_refused() {
    let f = fixture("alphabets");
    let content = "server,supplier\n\
                   HFX-APP01,Nordv\u{456}k Hosting\n\
                   HFX-APP02,\u{39f}mega Data\n\
                   HFX-APP03,\u{421}\u{435}\u{432}\u{435}\u{440} \u{425}\u{43e}\u{441}\u{442}\n\
                   HFX-APP04,Nordvik Hosting\n";
    f.csv("suppliers-v1", "file:suppliers.csv", 1, "INTERNAL", content);
    let maps = vec![map(
        ("server", "SERVER"),
        "SUPPLIED_BY",
        ("supplier", "SUPPLIER"),
    )];
    let plan = preview(&f, "suppliers-v1", content, maps);
    let refused: BTreeMap<u32, String> = plan
        .refused
        .iter()
        .map(|r| (r.row, r.reason.clone()))
        .collect();
    assert_eq!(refused.keys().copied().collect::<Vec<_>>(), vec![2, 3]);
    for reason in refused.values() {
        assert!(
            reason.contains("mixes letters of the Latin, Cyrillic or Greek alphabets"),
            "{reason}"
        );
    }
    assert_eq!(plan.relations_new, 2, "a name wholly in Cyrillic is a name");
    assert!(check_entity_name("Nordv\u{456}k Hosting").is_err());
    assert!(check_entity_name("Bj\u{f8}rn \u{c5}sheim").is_ok());
    assert!(check_entity_name("\u{396}\u{3b5}\u{3cd}\u{3c2} \u{39b}\u{3c4}\u{3b4}").is_ok());
}

/// ADR-036 (7): nothing is imported from a removed document, in the preview as in the import;
/// and it is imported again once the file is there again.
#[test]
fn q27_a_removed_document_is_not_imported() {
    let f = fixture("removed");
    f.csv("servers-v1", "file:servers.csv", 1, "INTERNAL", SERVERS);
    mark_removed(&f.database, f.workspace, "r-1", "file:servers.csv", false);
    let reason = refused_import(&f, "servers-v1", SERVERS, server_maps());
    assert!(reason.contains("was removed"), "{reason}");
    mark_removed(&f.database, f.workspace, "r-1", "file:servers.csv", true);
    import(&f, "servers-v1", SERVERS, server_maps());
}
