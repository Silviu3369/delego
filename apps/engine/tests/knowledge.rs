//! The entity layer through `ctl` (M8 T8.4; ADR-035): entities, relations and knowledge schemas
//! read through Core. Nothing writes them through Core yet (the import by code is T8.5), so the
//! records are made through the ledger while Core is stopped, on documents added through `ctl`.
//! Checked: what the ledger recorded is what a client reads; an entity merged into another is
//! shown as the one kept; another workspace's records and unknown ids are not found.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir};
use delego_domain::{
    Clock, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId, SystemIds, Timestamp,
    WorkspaceId,
};
use delego_ledger::{
    At, EntityMerge, EntityStatement, KnowledgeSource, RelationStatement, Statement,
};
use delego_storage::Database;
use serde_json::Value;
use std::path::Path;

const W5_SCHEMA: &str = include_str!("../../../fixtures/w5/schema.json");

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// The real clock: Core takes the workspace made first as its own, and made it on its first
/// start, so the other workspace here must come later.
struct RealClock;
impl Clock for RealClock {
    fn now(&self) -> Timestamp {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970");
        Timestamp::from_unix_millis(i64::try_from(since.as_millis()).expect("millis"))
    }
}

fn now() -> Timestamp {
    RealClock.now()
}

fn add_document(dir: &Path, name: &str, text: &str, class: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("document");
    ctl_ok(
        dir,
        &[
            "document",
            "add",
            path.to_str().expect("path"),
            "--class",
            class,
        ],
    )["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

fn imported(source: &str, row: u32) -> Statement {
    Statement::Imported {
        by: "silviu".to_string(),
        sources: vec![KnowledgeSource {
            source_id: source.to_string(),
            at: At::Row(row),
        }],
    }
}

fn entity(
    database: &Database,
    workspace: WorkspaceId,
    kind: &str,
    name: &str,
    statement: Statement,
) -> String {
    delego_ledger::state_entity(
        database,
        EntityStatement {
            workspace,
            entity: EntityId::new(&mut SystemIds),
            name_id: EntityNameId::new(&mut SystemIds),
            kind: kind.to_string(),
            name: name.to_string(),
            statement,
        },
        event(),
        now(),
    )
    .expect("entity")
    .entity_id
}

fn relation(
    database: &Database,
    workspace: WorkspaceId,
    kind: &str,
    from: &str,
    to: &str,
    statement: Statement,
) -> String {
    delego_ledger::state_relation(
        database,
        RelationStatement {
            workspace,
            id: EntityRelationId::new(&mut SystemIds),
            kind: kind.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            statement,
            key: None,
        },
        event(),
        now(),
    )
    .expect("relation")
    .relation_id
}

fn schema(database: &Database, workspace: WorkspaceId) -> String {
    let added = delego_ledger::add_knowledge_schema(database, workspace, W5_SCHEMA, event(), now())
        .expect("schema");
    delego_ledger::enable_knowledge_schema(
        database,
        workspace,
        &added.digest,
        "silviu",
        event(),
        now(),
    )
    .expect("enabled");
    added.digest
}

/// The error a refused command answered with.
fn refused(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, _) = ctl(dir, args);
    assert_eq!(code, Some(1), "{args:?} should be refused: {lines:?}");
    lines[0]["body"].clone()
}

fn names(entity: &Value) -> Vec<String> {
    entity["names"]
        .as_array()
        .expect("names")
        .iter()
        .map(|name| name["name"].as_str().expect("name").to_string())
        .collect()
}

#[test]
fn q25_entities_and_relations_read_through_ctl_as_recorded() {
    let dir = fresh_dir("knowledge", "reads");
    let core = Core::start(&dir);
    let servers = add_document(
        &dir,
        "servers.csv",
        "server,application\nHFX-APP01,Route Planner\nHFX-DB01,Route Planner\n",
        "INTERNAL",
    );
    let contracts = add_document(
        &dir,
        "contracts.csv",
        "contract,server\nORION-2026,HFX-APP01\n",
        "CONFIDENTIAL",
    );
    drop(core);

    // Recorded through the ledger while Core is stopped.
    let database = Database::open(&dir.join("delego.db"), &RealClock).expect("database");
    let workspace: WorkspaceId = {
        let reader = database.reader().expect("reader");
        delego_ledger::first_workspace(&reader)
            .expect("workspace")
            .expect("Core made one")
            .parse()
            .expect("id")
    };
    let digest = schema(&database, workspace);
    let app01 = entity(
        &database,
        workspace,
        "SERVER",
        "HFX-APP01",
        imported(&servers, 2),
    );
    let planner = entity(
        &database,
        workspace,
        "APPLICATION",
        "Route Planner",
        imported(&servers, 2),
    );
    let runs_on = relation(
        &database,
        workspace,
        "RUNS_ON",
        &planner,
        &app01,
        imported(&servers, 2),
    );
    let orion = entity(
        &database,
        workspace,
        "CONTRACT",
        "ORION-2026",
        imported(&contracts, 2),
    );
    let covered = relation(
        &database,
        workspace,
        "COVERED_BY",
        &app01,
        &orion,
        imported(&contracts, 2),
    );
    // A second spelling of the same server, merged into it by the person.
    let spelled = entity(
        &database,
        workspace,
        "SERVER",
        "HFX APP 01",
        imported(&servers, 3),
    );
    delego_ledger::merge_entities(
        &database,
        EntityMerge {
            workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: app01.clone(),
            merged: spelled.clone(),
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        now(),
    )
    .expect("merged");
    // Another workspace, with an entity of its own.
    let other = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, other, "other", event(), now()).expect("other");
    schema(&database, other);
    let stranger = {
        let source = "stranger-source";
        database
            .writer()
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type,
                                          size, taint, fetched_at, data_class)
                     VALUES (?1, ?2, 'file:other.csv', 1, ?3, 'text/csv', 10, 0, 1, 'INTERNAL')",
                    delego_storage::rusqlite::params![source, other.to_string(), vec![7u8; 32]],
                )?;
                Ok(())
            })
            .expect("other source");
        entity(&database, other, "SERVER", "OTHER-01", imported(source, 2))
    };
    drop(database);

    let _core = Core::start(&dir);
    let schemas = ctl_ok(&dir, &["knowledge", "schemas"]);
    let schemas = schemas["schemas"].as_array().expect("schemas");
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0]["digest"], digest.as_str());
    assert_eq!(schemas[0]["name"], "it-dependency-map");
    assert_eq!(schemas[0]["enabled"], true);

    let listing = ctl_ok(&dir, &["knowledge", "entities"]);
    let entities = listing["entities"].as_array().expect("entities");
    let ids: Vec<&str> = entities
        .iter()
        .map(|entity| entity["entity_id"].as_str().expect("id"))
        .collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(listing["more"], false);
    for id in [&app01, &planner, &orion] {
        assert!(ids.contains(&id.as_str()), "{id} in {ids:?}");
    }
    assert!(!ids.contains(&spelled.as_str()) && !ids.contains(&stranger.as_str()));

    // The merged spelling is shown as the server kept, with both names and their rows.
    let shown = ctl_ok(&dir, &["knowledge", "entity", &spelled]);
    assert_eq!(shown["entity"]["entity_id"], app01.as_str());
    assert_eq!(shown["entity"]["kind"], "SERVER");
    assert_eq!(names(&shown["entity"]), ["HFX APP 01", "HFX-APP01"]);
    assert_eq!(shown["entity"]["merged"], serde_json::json!([spelled]));
    let statement = &shown["entity"]["names"][1]["statements"][0];
    assert_eq!(statement["tier"], "SOURCE");
    assert_eq!(statement["source"]["source_id"], servers.as_str());
    assert_eq!(statement["source"]["row"], 2);
    let relations = shown["relations"].as_array().expect("relations");
    let kinds: Vec<&str> = relations
        .iter()
        .map(|relation| relation["kind"].as_str().expect("kind"))
        .collect();
    assert_eq!(kinds, ["RUNS_ON", "COVERED_BY"]);
    assert_eq!(relations[0]["from"], planner.as_str());
    assert_eq!(relations[0]["to"], app01.as_str());
    assert_eq!(relations[1]["data_class"], "CONFIDENTIAL");
    assert_eq!(relations[1]["tier"], "SOURCE");
    assert_eq!(relations[1]["needs_look"], false);

    let all = ctl_ok(&dir, &["knowledge", "relations"]);
    assert_eq!(all["relations"].as_array().expect("relations").len(), 2);
    let of_planner = ctl_ok(&dir, &["knowledge", "relations", "--entity", &planner]);
    let of_planner = of_planner["relations"].as_array().expect("relations");
    assert_eq!(of_planner.len(), 1);
    assert_eq!(of_planner[0]["relation_id"], runs_on.as_str());

    let versions = ctl_ok(&dir, &["knowledge", "relation", &covered]);
    let versions = versions["versions"].as_array().expect("versions");
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["status"], "CURRENT");
    assert_eq!(versions[0]["sources"][0]["source_id"], contracts.as_str());
    assert_eq!(versions[0]["sources"][0]["row"], 2);

    // Another workspace's entity, and ids that do not exist, are not found alike.
    for args in [
        ["knowledge", "entity", stranger.as_str()],
        ["knowledge", "entity", "no-such-entity"],
        ["knowledge", "relation", "no-such-relation"],
    ] {
        let error = refused(&dir, &args);
        assert_eq!(error["code"], "not_found", "{args:?}: {error}");
    }
    let none = ctl_ok(&dir, &["knowledge", "relations", "--entity", &stranger]);
    assert_eq!(none["relations"], serde_json::json!([]));
}
