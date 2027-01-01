//! The person's review of the entity layer (M8 T8.7; ADR-035, 2, 9, 10 and 13; gate Q25).
//!
//! - Confirming a proposal confirms the names its run stated from the document it rests on, and
//!   no other (Silviu, 13 Dec 2026).
//! - "Still holds" is the person's look at a decided relation whose document has a newer
//!   version: it clears that need for each document, changes nothing else, and is refused for a
//!   proposal or a relation that needs none.
//! - A merge proposal is decided only by the person: merged with the proposal named, or
//!   rejected. One whose entities the person already merged is said so.
//! - What waits, what needs a look, and the organization's relations beside a document's and a
//!   run's "Related" list: bounded, of one workspace, as a reader of its class may see them.
//!
//! The kinds here are W5's (`fixtures/w5/schema.json`): data, read from the schema the person
//! enabled. The core crates hold none of them (gate Q22).

use delego_domain::{
    AttemptId, Clock, ConnectionId, DataClass, DocumentRemovalId, EntityId, EntityMergeId,
    EntityNameId, EntityRelationId, EventId, OperationId, RunId, SourceId, SyncId, SyncSourceId,
    SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    At, AttemptResult, EntityMerge, EntityRelationRecord, EntityStatement, Fence,
    KnowledgeProposal, KnowledgeSource, LedgerError, NamedEntity, NewAccount, NewOperation, NewRun,
    NewSyncSource, OperationKind, PersonDecision, ProposedEntity, ProposedMerge, ProposedRelation,
    RelationCorrection, RelationLook, RelationStatement, RelationStatus, RemovalReason, Statement,
    StreamId, SyncEnd, SyncStartedBy, SyncStop, SyncedFile, Tier, ToolIdentity, UnderSync,
    activate, add_account, add_knowledge_schema, add_sync_source, begin_attempt, begin_sync, claim,
    confirm_relations, correct_relation, create_run, create_workspace, enable_knowledge_schema,
    end_attempt, end_sync, keep_synced_file, knowledge_entity, knowledge_merge_proposal,
    knowledge_merge_proposals, knowledge_proposed_by, knowledge_relation_versions,
    knowledge_resting_on, knowledge_to_look_at, knowledge_waiting, look_at_relations,
    merge_entities, propose, propose_knowledge, record_repository, reject_merge_proposal,
    reject_relation, remove_sync_source, remove_synced_file, state_entity, state_relation,
    stream_events, synced_origin, undo_merge,
};
use delego_policy::{Basis, Decision, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_797_000_000_000);
const W5_SCHEMA: &str = include_str!("../../../fixtures/w5/schema.json");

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

/// A decision of `name` whose confirmation showed no removal.
fn by(name: &str) -> PersonDecision<'_> {
    PersonDecision {
        by: name,
        removals: &[],
        newer_versions: &[],
    }
}

struct Fixture {
    database: Database,
    workspace: WorkspaceId,
    /// Another workspace, with a run of its own.
    other: WorkspaceId,
    internal_run: RunId,
    confidential_run: RunId,
    fences: BTreeMap<RunId, Fence>,
    steps: AtomicUsize,
}

/// A workspace with W5's schema enabled, its documents and two runs, claimed and active:
///
/// - `servers-v1`, `apps-v1`: `file:servers.csv` and `file:apps.csv`, version 1, INTERNAL tables.
/// - `notes-v1`, `more-v1`: `file:it-notes.md` and `file:more-notes.md`, version 1, INTERNAL.
/// - `contract-v1`: `file:contract.md` version 1, CONFIDENTIAL.
///
/// Each has passages 0 to 5. Every version is added at `NOW`.
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "knowledge-review-{name}-{}-{}",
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
    for (id, origin, class) in [
        ("servers-v1", "file:servers.csv", "INTERNAL"),
        ("apps-v1", "file:apps.csv", "INTERNAL"),
        ("notes-v1", "file:it-notes.md", "INTERNAL"),
        ("more-v1", "file:more-notes.md", "INTERNAL"),
        ("contract-v1", "file:contract.md", "CONFIDENTIAL"),
    ] {
        add_version(&database, workspace, id, origin, 1, class, NOW);
    }
    add_version(
        &database,
        other,
        "theirs-v1",
        "file:theirs.md",
        1,
        "INTERNAL",
        NOW,
    );
    for ws in [workspace, other] {
        let schema = add_knowledge_schema(&database, ws, W5_SCHEMA, event(), NOW).expect("schema");
        enable_knowledge_schema(&database, ws, &schema.digest, "silviu", event(), NOW)
            .expect("enabled");
    }
    let mut fences = BTreeMap::new();
    let mut run_of = |ws: WorkspaceId, class: &str| {
        let fence = new_run(&database, ws, class);
        fences.insert(fence.run, fence);
        fence.run
    };
    let internal_run = run_of(workspace, "INTERNAL");
    let confidential_run = run_of(workspace, "CONFIDENTIAL");
    run_of(other, "INTERNAL");
    Fixture {
        database,
        workspace,
        other,
        internal_run,
        confidential_run,
        fences,
        steps: AtomicUsize::new(0),
    }
}

fn new_run(database: &Database, workspace: WorkspaceId, class: &str) -> Fence {
    let run = RunId::new(&mut SystemIds);
    create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run,
            owner: "silviu".to_string(),
            goal: "Propose the relations the documents state".to_string(),
            acceptance: json!({}),
            pinned_config: json!({"data_class": class}),
            deadline_at: None,
            follows: None,
        },
        event(),
        NOW,
    )
    .expect("run");
    let lease = claim(database, run, "worker", NOW, 3_600_000, event())
        .expect("claim")
        .expect("free");
    let fence = lease.fence();
    activate(database, fence, event(), NOW).expect("active");
    fence
}

/// A document version with six passages, added at `added`.
fn add_version(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    origin: &str,
    version: i64,
    class: &str,
    added: Timestamp,
) {
    let (id, origin, class, workspace) = (
        id.to_string(),
        origin.to_string(),
        class.to_string(),
        workspace.to_string(),
    );
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'text/plain', 10, 0, ?6, ?7)",
                params![
                    id,
                    workspace,
                    origin,
                    version,
                    vec![7u8; 32],
                    added.unix_millis(),
                    class
                ],
            )?;
            for ordinal in 0..6 {
                tx.execute(
                    "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'text')",
                    params![id, ordinal],
                )?;
            }
            Ok(())
        })
        .expect("source");
}

fn passage(source: &str, passage: u32) -> KnowledgeSource {
    KnowledgeSource {
        source_id: source.to_string(),
        at: At::Passage(passage),
    }
}

fn row(source: &str, row: u32) -> KnowledgeSource {
    KnowledgeSource {
        source_id: source.to_string(),
        at: At::Row(row),
    }
}

fn named(kind: &str, name: &str) -> NamedEntity {
    NamedEntity {
        kind: kind.to_string(),
        name: name.to_string(),
    }
}

fn entity(kind: &str, name: &str, source: KnowledgeSource) -> ProposedEntity {
    ProposedEntity {
        kind: kind.to_string(),
        name: name.to_string(),
        source,
    }
}

fn relation(
    kind: &str,
    from: (&str, &str),
    to: (&str, &str),
    sources: Vec<KnowledgeSource>,
) -> ProposedRelation {
    ProposedRelation {
        kind: kind.to_string(),
        from: named(from.0, from.1),
        to: named(to.0, to.1),
        sources,
    }
}

fn refused<T: std::fmt::Debug>(result: Result<T, LedgerError>, words: &str) {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            assert!(reason.contains(words), "`{reason}` does not say `{words}`");
        }
        other => panic!("expected a refusal saying `{words}`, got {other:?}"),
    }
}

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    /// `source.read` returned `run` passages 0 to 5 of `source`.
    fn read(&self, run: RunId, source: &str) {
        let fence = self.fences[&run];
        let step = format!("read-{}", self.steps.fetch_add(1, Ordering::SeqCst));
        let op = OperationId::new(&mut SystemIds);
        propose(
            &self.database,
            fence,
            NewOperation {
                id: op,
                step_key: step.clone(),
                kind: OperationKind::Tool,
                digest: Some(Sha256::digest(step.as_bytes()).into()),
                tool: Some(ToolIdentity {
                    id: "source.read".to_string(),
                    version: "1".to_string(),
                    class: delego_domain::SideEffectClass::R1,
                }),
            },
            event(),
            NOW,
        )
        .expect("propose");
        let attempt = begin_attempt(
            &self.database,
            fence,
            op,
            Decision::Allow {
                basis: Basis::ClassDefault,
                policy_version: POLICY_VERSION,
            },
            AttemptId::new(&mut SystemIds),
            event(),
            NOW,
        )
        .expect("dispatch");
        end_attempt(
            &self.database,
            fence,
            op,
            attempt.id.parse().expect("attempt"),
            AttemptResult::Succeeded {
                receipt: json!({"source_id": source, "start": 0, "next": 6}),
            },
            event(),
            NOW,
        )
        .expect("receipt");
    }

    /// One `relation.propose` call of `run`, after it read every document it names.
    fn propose(
        &self,
        run: RunId,
        key: &str,
        entities: Vec<ProposedEntity>,
        relations: Vec<ProposedRelation>,
        merges: Vec<ProposedMerge>,
    ) -> Vec<String> {
        let mut documents: Vec<String> = entities
            .iter()
            .map(|e| e.source.source_id.clone())
            .chain(
                relations
                    .iter()
                    .flat_map(|r| r.sources.iter().map(|s| s.source_id.clone())),
            )
            .chain(
                merges
                    .iter()
                    .flat_map(|m| m.sources.iter().map(|s| s.source_id.clone())),
            )
            .collect();
        documents.sort();
        documents.dedup();
        for document in &documents {
            self.read(run, document);
        }
        propose_knowledge(
            &self.database,
            KnowledgeProposal {
                workspace: self.workspace,
                run,
                key: key.to_string(),
                entities,
                relations,
                merges,
                no_relations_in: Vec::new(),
            },
            SystemIds,
            NOW,
        )
        .expect("proposed")
        .relations
    }

    /// A SOURCE entity, from row `row` of `table`.
    fn imported_entity(&self, kind: &str, name: &str, table: &str, row_number: u32) -> String {
        state_entity(
            &self.database,
            EntityStatement {
                workspace: self.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: kind.to_string(),
                name: name.to_string(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: vec![row(table, row_number)],
                },
            },
            event(),
            NOW,
        )
        .expect("imported entity")
        .entity_id
    }

    /// A SOURCE relation resting on `rows`, imported at `when`.
    fn imported_relation(
        &self,
        kind: &str,
        from: &str,
        to: &str,
        rows: Vec<KnowledgeSource>,
        when: Timestamp,
    ) -> EntityRelationRecord {
        state_relation(
            &self.database,
            RelationStatement {
                workspace: self.workspace,
                id: EntityRelationId::new(&mut SystemIds),
                kind: kind.to_string(),
                from: from.to_string(),
                to: to.to_string(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: rows,
                },
                key: None,
            },
            event(),
            when,
        )
        .expect("imported relation")
    }

    fn current(&self, relation_id: &str) -> EntityRelationRecord {
        knowledge_relation_versions(
            &self.reader(),
            self.workspace,
            relation_id,
            DataClass::Confidential,
        )
        .expect("versions")
        .into_iter()
        .find(|version| version.status == RelationStatus::Current)
        .expect("a current version")
    }

    fn workspace_events(&self) -> Vec<(String, Value)> {
        stream_events(&self.reader(), &StreamId::Workspace(self.workspace), 0)
            .expect("events")
            .into_iter()
            .map(|event| (event.kind, event.payload.unwrap_or(Value::Null)))
            .collect()
    }

    /// The tiers of the statements of each name of entity `id`, as (name, source, tier).
    fn name_tiers(&self, id: &str) -> Vec<(String, String, Tier)> {
        let entity = knowledge_entity(&self.reader(), self.workspace, id, DataClass::Confidential)
            .expect("read")
            .expect("entity");
        let mut tiers: Vec<(String, String, Tier)> = entity
            .names
            .iter()
            .flat_map(|name| {
                name.statements.iter().map(|statement| {
                    (
                        name.name.clone(),
                        statement.source.source_id.clone(),
                        statement.tier,
                    )
                })
            })
            .collect();
        tiers.sort_by(|a, b| (&a.0, &a.1, a.2.as_str()).cmp(&(&b.0, &b.1, b.2.as_str())));
        tiers
    }

    fn entity_named(&self, name: &str) -> String {
        let reader = self.reader();
        let id: String = reader
            .query_row(
                "SELECT entity_id FROM entity_names WHERE name = ?1 LIMIT 1",
                params![name],
                |row| row.get(0),
            )
            .expect("named");
        id
    }
}

#[test]
fn q25_confirming_a_proposal_confirms_the_names_its_run_stated_from_its_document() {
    let f = fixture("names");
    let run = f.internal_run;
    let db01 = f.imported_entity("SERVER", "HFX-DB01", "servers-v1", 2);
    // The run names FreightDesk from two documents, HFX-APP01 and Pallet from the notes.
    let made = f.propose(
        run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
            entity("APPLICATION", "FreightDesk", passage("more-v1", 0)),
            entity("SERVER", "HFX-APP01", passage("notes-v1", 1)),
            entity("APPLICATION", "Pallet", passage("notes-v1", 4)),
        ],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 1), passage("notes-v1", 2)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-DB01"),
                vec![passage("notes-v1", 3)],
            ),
        ],
        Vec::new(),
    );
    // Another run names HFX-APP01 from the same passage.
    f.propose(
        f.confidential_run,
        "op-2",
        vec![entity("SERVER", "HFX-APP01", passage("notes-v1", 1))],
        Vec::new(),
        Vec::new(),
    );
    let (freightdesk, app01) = (f.entity_named("FreightDesk"), f.entity_named("HFX-APP01"));
    let pallet = f.entity_named("Pallet");
    let db01_before = f.name_tiers(&db01);

    let confirmed = confirm_relations(
        &f.database,
        f.workspace,
        &made[..1],
        SystemIds,
        by("silviu"),
        event(),
        at(1_000),
    )
    .expect("confirmed");
    assert_eq!(confirmed[0].tier, Tier::Confirmed);

    // FreightDesk's statement from the notes is confirmed, not the one from the other document.
    assert_eq!(
        f.name_tiers(&freightdesk),
        vec![
            (
                "FreightDesk".to_string(),
                "more-v1".to_string(),
                Tier::Inferred
            ),
            (
                "FreightDesk".to_string(),
                "notes-v1".to_string(),
                Tier::Confirmed
            ),
            (
                "FreightDesk".to_string(),
                "notes-v1".to_string(),
                Tier::Inferred
            ),
        ]
    );
    // HFX-APP01: this run's statement confirmed; the other run's stays a proposal.
    let app01_tiers = f.name_tiers(&app01);
    assert_eq!(
        app01_tiers
            .iter()
            .filter(|(_, _, tier)| *tier == Tier::Confirmed)
            .count(),
        1
    );
    assert_eq!(
        app01_tiers
            .iter()
            .filter(|(_, _, tier)| *tier == Tier::Inferred)
            .count(),
        2
    );
    // A name of no confirmed relation, and an imported name, are left as they were.
    assert_eq!(
        f.name_tiers(&pallet),
        vec![("Pallet".to_string(), "notes-v1".to_string(), Tier::Inferred)]
    );
    assert_eq!(f.name_tiers(&db01), db01_before);
    // The confirmation's event names the statements it confirmed.
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relations_confirmed");
    assert_eq!(
        payload["confirmed"][0]["names"]
            .as_array()
            .expect("names")
            .len(),
        2
    );
    // The same names confirmed again with the next relation are not stated twice.
    confirm_relations(
        &f.database,
        f.workspace,
        &made[1..],
        SystemIds,
        by("silviu"),
        event(),
        at(2_000),
    )
    .expect("confirmed");
    assert_eq!(
        f.name_tiers(&freightdesk)
            .iter()
            .filter(|(_, _, tier)| *tier == Tier::Confirmed)
            .count(),
        1
    );
}

/// ADR-035 (6): a proposal that repeats a SOURCE relation, once the person confirms it, is their
/// statement of the new passage beside the SOURCE one, which stays as the document states it. A
/// rejected proposal leaves the names its run stated as they were: proposals.
#[test]
fn q25_a_confirmed_proposal_that_repeats_a_source_relation_stands_beside_it() {
    let f = fixture("repeats");
    let app = f.imported_entity("APPLICATION", "FreightDesk", "servers-v1", 2);
    let server = f.imported_entity("SERVER", "HFX-APP01", "servers-v1", 2);
    let imported = f.imported_relation("RUNS_ON", &app, &server, vec![row("servers-v1", 2)], NOW);
    let made = f.propose(
        f.internal_run,
        "op-1",
        vec![entity("SERVER", "HFX-APP02", passage("notes-v1", 2))],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 1)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP02"),
                vec![passage("notes-v1", 2)],
            ),
        ],
        Vec::new(),
    );
    let confirmed = confirm_relations(
        &f.database,
        f.workspace,
        &made[..1],
        SystemIds,
        by("silviu"),
        event(),
        at(1_000),
    )
    .expect("confirmed");
    assert_eq!(confirmed[0].tier, Tier::Confirmed);
    assert_ne!(confirmed[0].relation_id, imported.relation_id);
    assert_eq!(
        (confirmed[0].from.as_str(), confirmed[0].to.as_str()),
        (app.as_str(), server.as_str())
    );
    assert_eq!(confirmed[0].sources, vec![passage("notes-v1", 1)]);
    let source = f.current(&imported.relation_id);
    assert_eq!(
        (source.id.as_str(), source.tier, &source.sources),
        (
            imported.id.as_str(),
            Tier::Source,
            &vec![row("servers-v1", 2)]
        )
    );

    // Rejected: the relation is, and HFX-APP02's name stays the run's proposal.
    let app02 = f.entity_named("HFX-APP02");
    let rejected = reject_relation(
        &f.database,
        f.workspace,
        &made[1],
        "silviu",
        event(),
        at(2_000),
    )
    .expect("rejected");
    assert_eq!(rejected.status, RelationStatus::Rejected);
    assert_eq!(
        f.name_tiers(&app02),
        vec![(
            "HFX-APP02".to_string(),
            "notes-v1".to_string(),
            Tier::Inferred
        )]
    );
}

/// Two documents changed after a SOURCE relation was imported: the person's look clears both,
/// and a later version of one makes it need a look again, for that one only.
#[test]
fn q25_a_look_clears_each_document_the_person_saw_and_changes_nothing_else() {
    let f = fixture("look");
    let server = f.imported_entity("SERVER", "HFX-APP01", "servers-v1", 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", "apps-v1", 2);
    let imported = f.imported_relation(
        "RUNS_ON",
        &app,
        &server,
        vec![row("servers-v1", 2), row("apps-v1", 3)],
        NOW,
    );
    assert!(!imported.needs_look);
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: vec![imported.id.clone()],
                newer_versions: vec!["servers-v1".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(500),
        ),
        "needs no look",
    );
    add_version(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(1_000),
    );
    add_version(
        &f.database,
        f.workspace,
        "apps-v2",
        "file:apps.csv",
        2,
        "INTERNAL",
        at(1_000),
    );
    let before = f.current(&imported.relation_id);
    assert_eq!(before.newer_versions, ["apps-v2", "servers-v2"]);
    let listed = knowledge_to_look_at(&f.reader(), f.workspace, DataClass::Confidential, 10)
        .expect("listed");
    assert_eq!(listed.items.len(), 1);

    let looked = look_at_relations(
        &f.database,
        RelationLook {
            workspace: f.workspace,
            versions: vec![before.id.clone()],
            newer_versions: before.newer_versions.clone(),
            removals: Vec::new(),
            by: "silviu".to_string(),
        },
        event(),
        at(2_000),
    )
    .expect("looked");
    let after = &looked[0];
    assert!(!after.needs_look && after.newer_versions.is_empty());
    // Nothing else changed: the same version, tier, sources and class.
    assert_eq!(
        (&after.id, after.tier, &after.sources, after.data_class),
        (&before.id, before.tier, &before.sources, before.data_class)
    );
    assert!(
        knowledge_to_look_at(&f.reader(), f.workspace, DataClass::Confidential, 10)
            .expect("listed")
            .items
            .is_empty()
    );
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relations_looked");
    assert_eq!(
        payload["looked"][0]["documents"],
        json!(["apps-v2", "servers-v2"])
    );

    // A third version of the servers: a look again, for that document only.
    add_version(
        &f.database,
        f.workspace,
        "servers-v3",
        "file:servers.csv",
        3,
        "INTERNAL",
        at(3_000),
    );
    assert_eq!(
        f.current(&imported.relation_id).newer_versions,
        ["servers-v3"]
    );
}

/// The person's look holds for the newer versions its confirmation showed, and for no other
/// (independent review of T8.7, finding 1): a version added while the confirmation was open is
/// refused, so is one the relations need no look for, and a later version needs a look again
/// even when the computer's clock went back, since looks are compared by version.
#[test]
fn q25_a_look_holds_only_for_the_versions_the_person_saw() {
    let f = fixture("look-seen");
    let server = f.imported_entity("SERVER", "HFX-APP01", "servers-v1", 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", "apps-v1", 2);
    let imported = f.imported_relation(
        "RUNS_ON",
        &app,
        &server,
        vec![row("servers-v1", 2), row("apps-v1", 3)],
        NOW,
    );
    add_version(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(1_000),
    );
    let shown = f.current(&imported.relation_id);
    assert_eq!(shown.newer_versions, ["servers-v2"]);
    // While the confirmation is open: a third version of the servers, a second of the apps.
    add_version(
        &f.database,
        f.workspace,
        "servers-v3",
        "file:servers.csv",
        3,
        "INTERNAL",
        at(1_500),
    );
    add_version(
        &f.database,
        f.workspace,
        "apps-v2",
        "file:apps.csv",
        2,
        "INTERNAL",
        at(1_500),
    );
    let look = |seen: &[&str], when: i64| {
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: vec![shown.id.clone()],
                newer_versions: seen.iter().map(|id| (*id).to_string()).collect(),
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(when),
        )
    };
    refused(look(&["servers-v2"], 2_000), "changed since");
    assert_eq!(
        f.current(&imported.relation_id).newer_versions,
        ["apps-v2", "servers-v3"]
    );
    // A version they need no look for: an older one, or none of theirs.
    refused(
        look(&["apps-v2", "servers-v3", "servers-v2"], 2_000),
        "need no look for",
    );
    refused(look(&[], 2_000), "names the newer versions");
    refused(look(&["apps-v2", "apps-v2"], 2_000), "twice");
    let looked = look(&["servers-v3", "apps-v2"], 2_000).expect("looked");
    assert!(looked[0].newer_versions.is_empty());

    // A fourth version, added with the clock gone back to before the look: still a look.
    add_version(
        &f.database,
        f.workspace,
        "servers-v4",
        "file:servers.csv",
        4,
        "INTERNAL",
        at(1_800),
    );
    assert_eq!(
        f.current(&imported.relation_id).newer_versions,
        ["servers-v4"]
    );
}

#[test]
fn q25_a_look_is_only_for_a_decided_relation_of_the_workspace_that_needs_one() {
    let f = fixture("look-refused");
    let run = f.internal_run;
    let made = f.propose(
        run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
            entity("SERVER", "HFX-APP01", passage("notes-v1", 1)),
            entity("SERVER", "HFX-APP02", passage("notes-v1", 2)),
        ],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 1)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP02"),
                vec![passage("notes-v1", 2)],
            ),
        ],
        Vec::new(),
    );
    add_version(
        &f.database,
        f.workspace,
        "notes-v2",
        "file:it-notes.md",
        2,
        "INTERNAL",
        at(1_000),
    );
    // A proposal whose document changed is listed among those waiting, marked; never looked at.
    let waiting =
        knowledge_waiting(&f.reader(), f.workspace, DataClass::Confidential, 10).expect("waiting");
    assert!(waiting.items.iter().all(|r| r.needs_look));
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: made[..1].to_vec(),
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(2_000),
        ),
        "is a proposal",
    );
    // Confirmed with the new version shown (M9 T9.8: a decision covers the newer versions its
    // confirmation showed, never those added before it by time): it needs no look.
    let shown = ["notes-v2".to_string()];
    let confirmed = confirm_relations(
        &f.database,
        f.workspace,
        &made[..1],
        SystemIds,
        PersonDecision {
            by: "silviu",
            removals: &[],
            newer_versions: &shown,
        },
        event(),
        at(2_000),
    )
    .expect("confirmed");
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: vec![confirmed[0].id.clone()],
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(3_000),
        ),
        "needs no look",
    );
    let rejected = reject_relation(
        &f.database,
        f.workspace,
        &made[1],
        "silviu",
        event(),
        at(2_000),
    )
    .expect("rejected");
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: vec![rejected.id.clone()],
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(3_000),
        ),
        "not a relation's current version",
    );
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.other,
                versions: vec![confirmed[0].id.clone()],
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(3_000),
        ),
        "no relation",
    );
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: Vec::new(),
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(3_000),
        ),
        "at least one",
    );
    let twice = vec![confirmed[0].id.clone(), confirmed[0].id.clone()];
    refused(
        look_at_relations(
            &f.database,
            RelationLook {
                workspace: f.workspace,
                versions: twice,
                newer_versions: vec!["notes-v2".to_string()],
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            at(3_000),
        ),
        "twice",
    );
}

#[test]
fn q25_a_merge_proposal_is_decided_only_by_the_person() {
    let f = fixture("merge-proposals");
    let run = f.internal_run;
    f.propose(
        run,
        "op-1",
        vec![
            entity("SUPPLIER", "Nordvik Hosting", passage("notes-v1", 1)),
            entity("SUPPLIER", "Nordvik AS", passage("notes-v1", 2)),
            entity("SUPPLIER", "Palisade Print", passage("notes-v1", 3)),
            entity("SUPPLIER", "Palisade", passage("notes-v1", 4)),
        ],
        Vec::new(),
        vec![
            ProposedMerge {
                one: named("SUPPLIER", "Nordvik Hosting"),
                other: named("SUPPLIER", "Nordvik AS"),
                sources: vec![passage("notes-v1", 2)],
            },
            ProposedMerge {
                one: named("SUPPLIER", "Palisade Print"),
                other: named("SUPPLIER", "Palisade"),
                sources: vec![passage("notes-v1", 4)],
            },
        ],
    );
    let listed = knowledge_merge_proposals(&f.reader(), f.workspace, DataClass::Confidential, 10)
        .expect("listed");
    assert_eq!(listed.items.len(), 2);
    assert!(
        listed
            .items
            .iter()
            .all(|p| !p.already_one && p.status == "PROPOSED")
    );
    let of = |name: &str| {
        let id = f.entity_named(name);
        listed
            .items
            .iter()
            .find(|p| p.one == id)
            .expect("its proposal")
            .clone()
    };
    let (nordvik, palisade) = (&of("Nordvik Hosting"), &of("Palisade Print"));

    // A merge naming a proposal about two other entities is refused, and merges nothing.
    refused(
        merge_entities(
            &f.database,
            EntityMerge {
                workspace: f.workspace,
                id: EntityMergeId::new(&mut SystemIds),
                kept: palisade.one.clone(),
                merged: palisade.other.clone(),
                by: "silviu".to_string(),
                proposal: Some(nordvik.id.clone()),
            },
            event(),
            NOW,
        ),
        "about two other entities",
    );
    // The person merges with the proposal, the other way round from how the run named them.
    merge_entities(
        &f.database,
        EntityMerge {
            workspace: f.workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: nordvik.other.clone(),
            merged: nordvik.one.clone(),
            by: "silviu".to_string(),
            proposal: Some(nordvik.id.clone()),
        },
        event(),
        NOW,
    )
    .expect("merged");
    let decided = knowledge_merge_proposal(&f.reader(), f.workspace, &nordvik.id)
        .expect("read")
        .expect("proposal");
    assert_eq!(
        (decided.status.as_str(), decided.decided_by.as_deref()),
        ("MERGED", Some("silviu"))
    );
    // The other is rejected: no confirmation needed, and it cannot be decided twice.
    let rejected = reject_merge_proposal(
        &f.database,
        f.workspace,
        &palisade.id,
        "silviu",
        event(),
        NOW,
    )
    .expect("rejected");
    assert_eq!(rejected.status, "REJECTED");
    refused(
        reject_merge_proposal(
            &f.database,
            f.workspace,
            &palisade.id,
            "silviu",
            event(),
            NOW,
        ),
        "already decided",
    );
    refused(
        reject_merge_proposal(&f.database, f.other, &nordvik.id, "silviu", event(), NOW),
        "no merge proposal",
    );
    assert!(
        knowledge_merge_proposals(&f.reader(), f.workspace, DataClass::Confidential, 10)
            .expect("listed")
            .items
            .is_empty()
    );
    let kinds: Vec<String> = f
        .workspace_events()
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert!(kinds.ends_with(&[
        "knowledge.entities_merged".to_string(),
        "knowledge.merge_proposal_rejected".to_string()
    ]));
}

/// A run proposes a merge the person already made, from passages it read: listed as already
/// one; undoing the person's merge makes it a proposal again.
#[test]
fn q25_a_merge_proposal_of_entities_already_one_is_said_so() {
    let f = fixture("already-one");
    let a = f.imported_entity("SERVER", "HFX-DB01", "servers-v1", 2);
    let b = f.imported_entity("SERVER", "HFX-SQL01", "servers-v1", 3);
    let merge = merge_entities(
        &f.database,
        EntityMerge {
            workspace: f.workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: a,
            merged: b,
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        NOW,
    )
    .expect("merged");
    f.propose(
        f.internal_run,
        "op-1",
        vec![
            entity("SERVER", "HFX-DB01", passage("notes-v1", 1)),
            entity("SERVER", "HFX-SQL01", passage("notes-v1", 1)),
        ],
        Vec::new(),
        vec![ProposedMerge {
            one: named("SERVER", "HFX-DB01"),
            other: named("SERVER", "HFX-SQL01"),
            sources: vec![passage("notes-v1", 1)],
        }],
    );
    let listed = knowledge_merge_proposals(&f.reader(), f.workspace, DataClass::Confidential, 10)
        .expect("listed");
    assert!(listed.items[0].already_one);
    undo_merge(&f.database, f.workspace, &merge.id, "silviu", event(), NOW).expect("undone");
    let listed = knowledge_merge_proposals(&f.reader(), f.workspace, DataClass::Confidential, 10)
        .expect("listed");
    assert!(!listed.items[0].already_one);
}

/// A document's "Related" list gains the relations resting on it, and a run's the relations it
/// proposed as they stand now: bounded, of one workspace, at most the reader's class.
#[test]
fn q25_related_gains_the_relations_resting_on_a_document_and_a_runs_proposals() {
    let f = fixture("related");
    let run = f.internal_run;
    let servers: Vec<String> = (0..55).map(|n| format!("HFX-SRV{n:02}")).collect();
    let mut entities = vec![entity("APPLICATION", "FreightDesk", passage("notes-v1", 0))];
    entities.extend(
        servers
            .iter()
            .map(|s| entity("SERVER", s, passage("notes-v1", 1))),
    );
    let relations: Vec<ProposedRelation> = servers
        .iter()
        .take(49)
        .map(|s| {
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", s),
                vec![passage("notes-v1", 1)],
            )
        })
        .collect();
    // 56 entities and 49 relations at most 50 in a call: two calls.
    let (first, second) = entities.split_at(25);
    f.propose(run, "op-1", first.to_vec(), Vec::new(), Vec::new());
    f.propose(run, "op-2", second.to_vec(), Vec::new(), Vec::new());
    let made = f.propose(run, "op-3", Vec::new(), relations, Vec::new());
    let more = f.propose(
        run,
        "op-4",
        Vec::new(),
        servers[49..]
            .iter()
            .map(|s| {
                relation(
                    "RUNS_ON",
                    ("APPLICATION", "FreightDesk"),
                    ("SERVER", s),
                    vec![passage("notes-v1", 1)],
                )
            })
            .collect(),
        Vec::new(),
    );
    assert_eq!(made.len() + more.len(), 55);
    // A CONFIDENTIAL proposal resting on the notes too.
    f.propose(
        f.confidential_run,
        "op-5",
        vec![entity(
            "CONTRACT",
            "HOST-2024-11",
            passage("contract-v1", 0),
        )],
        vec![relation(
            "COVERED_BY",
            ("SERVER", "HFX-SRV00"),
            ("CONTRACT", "HOST-2024-11"),
            vec![passage("contract-v1", 0), passage("notes-v1", 1)],
        )],
        Vec::new(),
    );

    let resting = knowledge_resting_on(
        &f.reader(),
        f.workspace,
        "notes-v1",
        DataClass::Internal,
        50,
    )
    .expect("resting");
    assert_eq!((resting.items.len(), resting.more), (50, true));
    assert!(
        resting
            .items
            .iter()
            .all(|r| r.data_class == DataClass::Internal)
    );
    // An INTERNAL reader never sees the CONFIDENTIAL relation, however long the list.
    let internal = knowledge_resting_on(
        &f.reader(),
        f.workspace,
        "notes-v1",
        DataClass::Internal,
        100,
    )
    .expect("resting");
    assert_eq!((internal.items.len(), internal.more), (55, false));
    let all = knowledge_resting_on(
        &f.reader(),
        f.workspace,
        "notes-v1",
        DataClass::Confidential,
        100,
    )
    .expect("resting");
    assert_eq!((all.items.len(), all.more), (56, false));
    assert!(
        knowledge_resting_on(
            &f.reader(),
            f.other,
            "notes-v1",
            DataClass::Confidential,
            100
        )
        .expect("resting")
        .items
        .is_empty()
    );

    // The run's proposals as they stand now: one confirmed, one rejected, the rest waiting.
    confirm_relations(
        &f.database,
        f.workspace,
        &made[..1],
        SystemIds,
        by("silviu"),
        event(),
        NOW,
    )
    .expect("confirmed");
    reject_relation(&f.database, f.workspace, &made[1], "silviu", event(), NOW).expect("rejected");
    let proposed = knowledge_proposed_by(
        &f.reader(),
        f.workspace,
        &run.to_string(),
        DataClass::Confidential,
        100,
    )
    .expect("proposed");
    assert_eq!(proposed.items.len(), 55);
    let count = |tier: Tier, status: RelationStatus| {
        proposed
            .items
            .iter()
            .filter(|r| r.tier == tier && r.status == status)
            .count()
    };
    assert_eq!(
        (
            count(Tier::Confirmed, RelationStatus::Current),
            count(Tier::Inferred, RelationStatus::Rejected),
            count(Tier::Inferred, RelationStatus::Current)
        ),
        (1, 1, 53)
    );
    let bounded = knowledge_proposed_by(
        &f.reader(),
        f.workspace,
        &run.to_string(),
        DataClass::Confidential,
        50,
    )
    .expect("proposed");
    assert_eq!((bounded.items.len(), bounded.more), (50, true));
    assert!(
        knowledge_proposed_by(
            &f.reader(),
            f.other,
            &run.to_string(),
            DataClass::Confidential,
            100
        )
        .expect("proposed")
        .items
        .is_empty()
    );
    let waiting =
        knowledge_waiting(&f.reader(), f.workspace, DataClass::Confidential, 10).expect("waiting");
    assert_eq!((waiting.items.len(), waiting.more), (10, true));
}

/// ADR-036 (8): "a relation resting on an older version needs a look". A run read version 1; a
/// sync brought version 2 while it worked; then it proposed on what it had read.
#[test]
fn q27_a_proposal_made_on_a_version_already_replaced_needs_a_look() {
    let f = fixture("late");
    let run = f.internal_run;
    f.read(run, "notes-v1");
    add_version(
        &f.database,
        f.workspace,
        "notes-v2",
        "file:it-notes.md",
        2,
        "INTERNAL",
        at(-1_000),
    );
    let made = f.propose(
        run,
        "op-late",
        vec![
            entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
            entity("SERVER", "HFX-APP01", passage("notes-v1", 1)),
        ],
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", "HFX-APP01"),
            vec![passage("notes-v1", 1)],
        )],
        Vec::new(),
    );
    let waiting =
        knowledge_waiting(&f.reader(), f.workspace, DataClass::Confidential, 10).expect("waiting");
    assert_eq!(waiting.items.len(), 1);
    assert_eq!(waiting.items[0].id, made[0]);
    assert_eq!(waiting.items[0].newer_versions, ["notes-v2"]);
    assert!(waiting.items[0].needs_look);
}

// ---------------------------------------------------------------------------------------------
// A removed document (M9 T9.5; ADR-036, 7, 8 and 13; gate Q27)
// ---------------------------------------------------------------------------------------------

/// A source that syncs, with the syncs a test runs on it.
struct Synced<'a> {
    f: &'a Fixture,
    source: String,
}

impl Fixture {
    /// An INTERNAL source of another account, so each test may add several.
    fn source_that_syncs(&self, name: &str) -> Synced<'_> {
        let account = add_account(
            &self.database,
            self.workspace,
            NewAccount {
                id: ConnectionId::new(&mut SystemIds),
                name: name.to_string(),
                connector: "example".to_string(),
                destination: format!("halvren/{name}"),
            },
            event(),
            NOW,
        )
        .expect("account");
        let source = add_sync_source(
            &self.database,
            self.workspace,
            NewSyncSource {
                id: SyncSourceId::new(&mut SystemIds),
                name: name.to_string(),
                account_id: account.id,
                branch: "main".to_string(),
                folder: String::new(),
                data_class: DataClass::Internal,
                by: "silviu".to_string(),
            },
            event(),
            NOW,
        )
        .expect("source");
        Synced {
            f: self,
            source: source.id,
        }
    }

    fn looked_at(
        &self,
        version: &str,
        newer: &[String],
        removals: &[String],
        when: i64,
    ) -> Result<Vec<EntityRelationRecord>, LedgerError> {
        look_at_relations(
            &self.database,
            RelationLook {
                workspace: self.workspace,
                versions: vec![version.to_string()],
                newer_versions: newer.to_vec(),
                removals: removals.to_vec(),
                by: "silviu".to_string(),
            },
            event(),
            at(when),
        )
    }

    /// The person confirms `versions`, with the confirmation showing `removals`.
    fn confirm(
        &self,
        versions: &[String],
        removals: &[String],
        when: i64,
    ) -> Vec<EntityRelationRecord> {
        let decision = PersonDecision {
            by: "silviu",
            removals,
            newer_versions: &[],
        };
        confirm_relations(
            &self.database,
            self.workspace,
            versions,
            SystemIds,
            decision,
            event(),
            at(when),
        )
        .expect("confirmed")
    }

    /// The relations that wait in "Needs a look", by their ids.
    fn to_look_at(&self) -> Vec<String> {
        knowledge_to_look_at(&self.reader(), self.workspace, DataClass::Confidential, 100)
            .expect("listed")
            .items
            .into_iter()
            .map(|relation| relation.relation_id)
            .collect()
    }
}

impl Synced<'_> {
    /// One sync at `when`: each file with its text, or `None` for a file that is gone.
    fn sync(&self, files: &[(&str, Option<&str>)], when: i64) {
        let (f, when) = (self.f, at(when));
        let sync = begin_sync(
            &f.database,
            f.workspace,
            &self.source,
            SyncId::new(&mut SystemIds),
            SyncStartedBy::OnDemand,
            event(),
            when,
        )
        .expect("sync")
        .sync
        .id;
        let under = || UnderSync {
            workspace: f.workspace,
            sync: sync.clone(),
            event: event(),
            now: when,
        };
        let id_of = |text: &str| {
            Sha256::digest(text.as_bytes())[..20]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        record_repository(&f.database, under(), &self.source).expect("repository");
        for (path, text) in files {
            match text {
                Some(text) => {
                    let file = SyncedFile {
                        path: (*path).to_string(),
                        blob_id: id_of(text),
                        version_id: SourceId::new(&mut SystemIds),
                        sha256: Sha256::digest(text.as_bytes()).into(),
                        size: text.len() as u64,
                        media_type: "text/markdown".to_string(),
                        reading: None,
                        passages: vec![(*text).to_string().into(); 6],
                    };
                    keep_synced_file(&f.database, under(), file).expect("kept");
                }
                None => {
                    remove_synced_file(
                        &f.database,
                        under(),
                        path,
                        RemovalReason::Gone,
                        DocumentRemovalId::new(&mut SystemIds),
                    )
                    .expect("removed");
                }
            }
        }
        let end = SyncEnd::Incomplete {
            because: SyncStop::Failed,
            detail: String::new(),
        };
        end_sync(&f.database, under(), end).expect("ended");
    }

    /// The latest version of the document at `path`.
    fn latest(&self, path: &str) -> String {
        self.f
            .reader()
            .query_row(
                "SELECT id FROM sources WHERE origin = ?1 ORDER BY version DESC LIMIT 1",
                params![synced_origin(&self.source, path)],
                |row| row.get(0),
            )
            .expect("version")
    }
}

/// The removals a relation version shows, as (document version it rests on, reason).
fn removed(relation: &EntityRelationRecord) -> Vec<(String, RemovalReason)> {
    relation
        .removals
        .iter()
        .map(|removal| (removal.source_id.clone(), removal.reason))
        .collect()
}

fn removal_ids(relation: &EntityRelationRecord) -> Vec<String> {
    relation
        .removals
        .iter()
        .map(|removal| removal.removal_id.clone())
        .collect()
}

#[test]
fn q27_a_relation_on_a_removed_document_needs_a_look_with_the_reason() {
    let f = fixture("removed");
    let docs = f.source_that_syncs("company");
    docs.sync(
        &[
            ("servers.csv", Some("a table")),
            ("notes.md", Some("what the notes say")),
            ("kept.csv", Some("another table")),
        ],
        0,
    );
    let (servers, notes) = (docs.latest("servers.csv"), docs.latest("notes.md"));
    let kept = docs.latest("kept.csv");
    let server = f.imported_entity("SERVER", "HFX-APP01", &servers, 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", &kept, 2);
    let ana = f.imported_entity("PERSON", "Ana Weiss", &kept, 3);
    // One of each tier on a document that goes, and one on a document that stays.
    let imported = f.imported_relation("RUNS_ON", &app, &server, vec![row(&servers, 2)], NOW);
    let stays = f.imported_relation("MANAGED_BY", &server, &ana, vec![row(&kept, 2)], NOW);
    let made = f.propose(
        f.internal_run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage(&notes, 1)),
            entity("SERVER", "HFX-APP02", passage(&notes, 1)),
            entity("SERVER", "HFX-APP03", passage(&notes, 1)),
        ],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP02"),
                vec![passage(&notes, 1)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP03"),
                vec![passage(&notes, 1)],
            ),
        ],
        Vec::new(),
    );
    let confirm = |version: &String, shown: &[String], when: i64| {
        let versions = std::slice::from_ref(version);
        f.confirm(versions, shown, when).remove(0)
    };
    let confirmed = confirm(&made[0], &[], 500);
    assert!(f.to_look_at().is_empty());

    docs.sync(&[("servers.csv", None), ("notes.md", None)], 1_000);
    for (relation, on) in [(&imported, &servers), (&confirmed, &notes)] {
        let now = f.current(&relation.relation_id);
        // The same version, still current and still in the chain, marked with the reason.
        assert_eq!(
            (&now.id, now.status),
            (&relation.id, RelationStatus::Current)
        );
        assert!(now.needs_look && now.newer_versions.is_empty());
        assert_eq!(removed(&now), [(on.clone(), RemovalReason::Gone)]);
        assert_eq!(now.removals[0].removed_at, at(1_000));
    }
    assert!(!f.current(&stays.relation_id).needs_look);
    assert_eq!(
        f.to_look_at(),
        [imported.relation_id.clone(), confirmed.relation_id.clone()]
    );
    // A proposal waits for its answer, marked; it is never looked at.
    let waiting = knowledge_waiting(&f.reader(), f.workspace, DataClass::Confidential, 10)
        .expect("waiting")
        .items;
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].needs_look);
    assert_eq!(removed(&waiting[0]), [(notes.clone(), RemovalReason::Gone)]);
    refused(
        f.looked_at(&made[1], &[], &removal_ids(&waiting[0]), 2_000),
        "is a proposal",
    );

    // The person's look clears it, and changes nothing else.
    let before = f.current(&imported.relation_id);
    let looked = f
        .looked_at(&before.id, &[], &removal_ids(&before), 2_000)
        .expect("looked")
        .remove(0);
    assert!(!looked.needs_look && looked.removals.is_empty());
    assert_eq!(
        (&looked.id, looked.tier, &looked.sources),
        (&before.id, before.tier, &before.sources)
    );
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relations_looked");
    assert_eq!(
        payload["looked"][0]["removals"],
        json!(removal_ids(&before))
    );
    // So does a correction, and the confirmation of a proposal.
    let corrected = correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: confirmed.id.clone(),
            id: EntityRelationId::new(&mut SystemIds),
            kind: "RUNS_ON".to_string(),
            from: confirmed.from.clone(),
            to: server.clone(),
            by: "silviu".to_string(),
            removals: removal_ids(&f.current(&confirmed.relation_id)),
            newer_versions: Vec::new(),
        },
        event(),
        at(2_000),
    )
    .expect("corrected");
    assert!(!corrected.needs_look);
    let shown = removal_ids(&waiting[0]);
    assert!(!confirm(&made[1], &shown, 2_000).needs_look);
    assert!(f.to_look_at().is_empty());

    // The same file back, then gone again: another removal, which none of them covers.
    docs.sync(&[("servers.csv", Some("a table"))], 3_000);
    assert!(f.to_look_at().is_empty());
    docs.sync(&[("servers.csv", None)], 4_000);
    assert_eq!(f.to_look_at(), std::slice::from_ref(&imported.relation_id));
    assert_eq!(f.current(&imported.relation_id).id, imported.id);
}

/// The person's look is at exactly the removals the confirmation showed, as at the newer
/// versions (independent review of T8.7, finding 1), and is recorded, never compared by time.
#[test]
fn q27_a_look_is_at_the_removals_the_person_saw() {
    let f = fixture("removals-seen");
    let docs = f.source_that_syncs("company");
    docs.sync(
        &[
            ("servers.csv", Some("a table")),
            ("apps.csv", Some("another table")),
        ],
        0,
    );
    let (servers, apps) = (docs.latest("servers.csv"), docs.latest("apps.csv"));
    let server = f.imported_entity("SERVER", "HFX-APP01", &servers, 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", &apps, 2);
    let rows = vec![row(&servers, 2), row(&apps, 2)];
    let imported = f.imported_relation("RUNS_ON", &app, &server, rows, NOW);
    let look = |newer: &[String], removals: &[String], when: i64| {
        f.looked_at(&imported.id, newer, removals, when)
    };
    let shown = || removal_ids(&f.current(&imported.relation_id));

    docs.sync(&[("servers.csv", None)], 1_000);
    let first = shown();
    assert_eq!(first.len(), 1);
    // While the confirmation is open the file comes back and goes again: another removal.
    docs.sync(&[("servers.csv", Some("a table"))], 1_100);
    refused(look(&[], &first, 1_200), "needs no look");
    docs.sync(&[("servers.csv", None)], 1_300);
    let second = shown();
    assert_ne!(first, second);
    refused(look(&[], &first, 2_000), "removed since");
    // Nor one it rests on since: both must have been shown, each once, and no other.
    docs.sync(&[("apps.csv", None)], 1_400);
    refused(look(&[], &second, 2_000), "removed since");
    let both = shown();
    assert_eq!(both.len(), 2);
    let twice = [both.clone(), second.clone()].concat();
    refused(look(&[], &twice, 2_000), "twice");
    let more = [both.clone(), first.clone()].concat();
    refused(look(&[], &more, 2_000), "need no look for");
    refused(look(&[], &[], 2_000), "names the newer versions");
    look(&[], &both, 2_000).expect("looked");
    assert!(!f.current(&imported.relation_id).needs_look);

    // Back with other content: a newer version needs a look. Gone before the person looked: the
    // removal is the reason, and the newer version counts again when the file is there again.
    docs.sync(&[("servers.csv", Some("a table, changed"))], 3_000);
    let changed = docs.latest("servers.csv");
    let now = f.current(&imported.relation_id);
    assert_eq!(now.newer_versions, std::slice::from_ref(&changed));
    assert!(now.removals.is_empty(), "the other removal was seen");
    docs.sync(&[("servers.csv", None)], 3_100);
    let now = f.current(&imported.relation_id);
    assert!(now.newer_versions.is_empty());
    assert_eq!(removed(&now), [(servers.clone(), RemovalReason::Gone)]);
    look(&[], &shown(), 3_200).expect("looked");
    docs.sync(&[("servers.csv", Some("a table, changed"))], 3_300);
    let now = f.current(&imported.relation_id);
    assert_eq!(now.newer_versions, std::slice::from_ref(&changed));
    look(std::slice::from_ref(&changed), &[], 3_400).expect("looked");
    assert!(!f.current(&imported.relation_id).needs_look);

    // Gone again, with the clock gone back to before every look: still a look.
    docs.sync(&[("servers.csv", None)], 10);
    assert_eq!(f.to_look_at(), std::slice::from_ref(&imported.relation_id));
}

/// A look at one relation covers no other that rests on the same removed document.
#[test]
fn q27_a_look_at_one_relation_clears_no_other() {
    let f = fixture("removal-seen-for-one");
    let docs = f.source_that_syncs("company");
    docs.sync(&[("servers.csv", Some("a table"))], 0);
    let servers = docs.latest("servers.csv");
    let server = f.imported_entity("SERVER", "HFX-APP01", &servers, 2);
    let one = f.imported_entity("APPLICATION", "FreightDesk", &servers, 2);
    let two = f.imported_entity("APPLICATION", "Payroll", &servers, 3);
    let first = f.imported_relation("RUNS_ON", &one, &server, vec![row(&servers, 2)], NOW);
    let second = f.imported_relation("RUNS_ON", &two, &server, vec![row(&servers, 3)], NOW);
    docs.sync(&[("servers.csv", None)], 1_000);
    let shown = removal_ids(&f.current(&first.relation_id));
    assert_eq!(shown, removal_ids(&f.current(&second.relation_id)));
    f.looked_at(&first.id, &[], &shown, 2_000).expect("looked");
    assert_eq!(f.to_look_at(), std::slice::from_ref(&second.relation_id));
    assert_eq!(removal_ids(&f.current(&second.relation_id)), shown);
}

/// T9.5's independent review, finding 2: a document removed while the confirmation was open is
/// not one the person saw. What they confirmed or corrected then still needs a look.
#[test]
fn q27_a_decision_covers_only_the_removals_it_showed() {
    let f = fixture("removed-unseen");
    let docs = f.source_that_syncs("company");
    docs.sync(
        &[
            ("notes.md", Some("what the notes say")),
            ("more.md", Some("what more notes say")),
        ],
        0,
    );
    let (notes, more) = (docs.latest("notes.md"), docs.latest("more.md"));
    let made = f.propose(
        f.internal_run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage(&notes, 1)),
            entity("SERVER", "HFX-APP02", passage(&notes, 1)),
            entity("SERVER", "HFX-APP03", passage(&more, 1)),
        ],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP02"),
                vec![passage(&notes, 1), passage(&more, 1)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP03"),
                vec![passage(&more, 1)],
            ),
        ],
        Vec::new(),
    );
    let shown = |version: &str| {
        let waiting = knowledge_waiting(&f.reader(), f.workspace, DataClass::Confidential, 10)
            .expect("waiting")
            .items;
        let found = waiting.iter().find(|relation| relation.id == version);
        removal_ids(found.expect("it waits"))
    };
    // The person is shown that the notes are gone. Then the other document goes too.
    docs.sync(&[("notes.md", None)], 1_000);
    let seen = shown(&made[0]);
    assert_eq!(seen.len(), 1);
    docs.sync(&[("more.md", None)], 1_100);
    let confirmed = f.confirm(&made[..1], &seen, 2_000).remove(0);
    assert_eq!(confirmed.tier, Tier::Confirmed);
    assert_eq!(removed(&confirmed), [(more.clone(), RemovalReason::Gone)]);
    assert_eq!(f.to_look_at(), std::slice::from_ref(&confirmed.relation_id));
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relations_confirmed");
    assert_eq!(payload["confirmed"][0]["removals"], json!(seen));

    // A correction the same: here nothing was shown.
    let correct = |removals: Vec<String>, version: &str, to: &str| {
        correct_relation(
            &f.database,
            RelationCorrection {
                workspace: f.workspace,
                version: version.to_string(),
                id: EntityRelationId::new(&mut SystemIds),
                kind: "RUNS_ON".to_string(),
                from: confirmed.from.clone(),
                to: to.to_string(),
                by: "silviu".to_string(),
                removals,
                newer_versions: Vec::new(),
            },
            event(),
            at(3_000),
        )
        .expect("corrected")
    };
    let unseen = shown(&made[1]);
    let corrected = correct(Vec::new(), &made[1], &confirmed.to);
    assert_eq!(removal_ids(&corrected), unseen);
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relation_corrected");
    assert_eq!(payload["removals"], json!([]));
    // Shown: it covers it, and the event names it.
    let other = f.imported_entity("SERVER", "HFX-APP09", "servers-v1", 2);
    let corrected = correct(unseen.clone(), &corrected.id, &other);
    assert!(!corrected.needs_look);
    let (_, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(payload["removals"], json!(unseen));
}

/// Of a document a relation rests on in two versions, the removal names the newer one.
#[test]
fn q27_a_removal_names_the_newest_version_a_relation_rests_on() {
    let f = fixture("removal-version");
    let docs = f.source_that_syncs("company");
    docs.sync(&[("servers.csv", Some("a table"))], 0);
    let first = docs.latest("servers.csv");
    docs.sync(&[("servers.csv", Some("a table, changed"))], 0);
    let second = docs.latest("servers.csv");
    let server = f.imported_entity("SERVER", "HFX-APP01", &first, 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", &first, 2);
    let rows = vec![row(&first, 2), row(&second, 2)];
    let imported = f.imported_relation("RUNS_ON", &app, &server, rows, NOW);
    docs.sync(&[("servers.csv", None)], 1_000);
    assert_eq!(
        removed(&f.current(&imported.relation_id)),
        [(second, RemovalReason::Gone)]
    );
}

#[test]
fn q27_a_source_the_person_removed_marks_what_rests_on_it() {
    let f = fixture("source-removed");
    let (docs, others) = (f.source_that_syncs("company"), f.source_that_syncs("other"));
    docs.sync(&[("servers.csv", Some("a table"))], 0);
    others.sync(&[("servers.csv", Some("a table"))], 0);
    let (servers, theirs) = (docs.latest("servers.csv"), others.latest("servers.csv"));
    let server = f.imported_entity("SERVER", "HFX-APP01", &servers, 2);
    let app = f.imported_entity("APPLICATION", "FreightDesk", &servers, 2);
    let ana = f.imported_entity("PERSON", "Ana Weiss", &theirs, 2);
    let mine = f.imported_relation("RUNS_ON", &app, &server, vec![row(&servers, 2)], NOW);
    f.imported_relation("MANAGED_BY", &server, &ana, vec![row(&theirs, 2)], NOW);
    remove_sync_source(
        &f.database,
        f.workspace,
        &docs.source,
        "silviu",
        SystemIds,
        at(1_000),
    )
    .expect("removed");
    assert_eq!(f.to_look_at(), std::slice::from_ref(&mine.relation_id));
    assert_eq!(
        removed(&f.current(&mine.relation_id)),
        [(servers, RemovalReason::SourceRemoved)]
    );
}

/// ADR-036 (7): no run rests a proposal on a removed document, also one it read before.
#[test]
fn q27_no_proposal_rests_on_a_removed_document() {
    let f = fixture("removed-proposal");
    let docs = f.source_that_syncs("company");
    docs.sync(&[("notes.md", Some("what the notes say"))], 0);
    let notes = docs.latest("notes.md");
    f.read(f.internal_run, &notes);
    docs.sync(&[("notes.md", None)], 10);
    let try_propose = |key: &str| {
        propose_knowledge(
            &f.database,
            KnowledgeProposal {
                workspace: f.workspace,
                run: f.internal_run,
                key: key.to_string(),
                entities: vec![entity("SERVER", "HFX-APP02", passage(&notes, 1))],
                relations: Vec::new(),
                merges: Vec::new(),
                no_relations_in: Vec::new(),
            },
            SystemIds,
            NOW,
        )
    };
    refused(try_propose("op-1"), "was removed");
    // And nothing is imported from one, whatever code asks.
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: f.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SERVER".to_string(),
                name: "HFX-APP02".to_string(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: vec![row(&notes, 2)],
                },
            },
            event(),
            NOW,
        ),
        "was removed",
    );
    docs.sync(&[("notes.md", Some("what the notes say"))], 20);
    try_propose("op-1").expect("there again");
}

// ---------------------------------------------------------------------------------------------
// The newer versions a decision covers (M9 T9.8; T9.5's independent review, findings 2 and 11)
// ---------------------------------------------------------------------------------------------

impl Fixture {
    /// The person confirms `versions`, with the confirmation showing `newer` and `removals`.
    fn confirm_shown(
        &self,
        versions: &[String],
        newer: &[String],
        removals: &[String],
        when: i64,
    ) -> Vec<EntityRelationRecord> {
        let decision = PersonDecision {
            by: "silviu",
            removals,
            newer_versions: newer,
        };
        confirm_relations(
            &self.database,
            self.workspace,
            versions,
            SystemIds,
            decision,
            event(),
            at(when),
        )
        .expect("confirmed")
    }

    /// The person corrects `version` to run on `to`, with the confirmation showing `newer`.
    fn correct_shown(
        &self,
        version: &EntityRelationRecord,
        to: &str,
        newer: &[String],
        when: i64,
    ) -> EntityRelationRecord {
        correct_relation(
            &self.database,
            RelationCorrection {
                workspace: self.workspace,
                version: version.id.clone(),
                id: EntityRelationId::new(&mut SystemIds),
                kind: version.kind.clone(),
                from: version.from.clone(),
                to: to.to_string(),
                by: "silviu".to_string(),
                removals: Vec::new(),
                newer_versions: newer.to_vec(),
            },
            event(),
            at(when),
        )
        .expect("corrected")
    }

    /// The proposal `version` as "Waiting for you" shows it.
    fn waiting(&self, version: &str) -> EntityRelationRecord {
        knowledge_waiting(&self.reader(), self.workspace, DataClass::Confidential, 10)
            .expect("waiting")
            .items
            .into_iter()
            .find(|relation| relation.id == version)
            .expect("it waits")
    }
}

/// A confirmation and a correction cover the newer versions their confirmation showed and no
/// other, compared by version, never by time (T9.5's independent review, finding 2): a version a
/// sync added while the confirmation was open still needs a look.
#[test]
fn q27_a_decision_covers_only_the_newer_versions_it_showed() {
    let f = fixture("newer-unseen");
    let docs = f.source_that_syncs("company");
    docs.sync(
        &[
            ("notes.md", Some("what the notes say")),
            ("servers.csv", Some("a table")),
        ],
        0,
    );
    let (notes, servers) = (docs.latest("notes.md"), docs.latest("servers.csv"));
    let other = f.imported_entity("SERVER", "HFX-APP01", &servers, 2);
    let made = f.propose(
        f.internal_run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage(&notes, 1)),
            entity("SERVER", "HFX-APP02", passage(&notes, 1)),
            entity("SERVER", "HFX-APP03", passage(&notes, 1)),
        ],
        vec![
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP02"),
                vec![passage(&notes, 1)],
            ),
            relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP03"),
                vec![passage(&notes, 1)],
            ),
        ],
        Vec::new(),
    );
    assert!(!f.waiting(&made[0]).needs_look, "what the person was shown");
    // A sync adds a newer version while the confirmation is open: it was never shown.
    docs.sync(&[("notes.md", Some("what the notes say now"))], 1_000);
    let changed = docs.latest("notes.md");
    let unseen = f.confirm_shown(&made[..1], &[], &[], 2_000).remove(0);
    assert_eq!(unseen.tier, Tier::Confirmed);
    assert!(unseen.needs_look);
    assert_eq!(unseen.newer_versions, std::slice::from_ref(&changed));
    // Shown to the person, it is covered; the event names it.
    assert_eq!(
        f.waiting(&made[1]).newer_versions,
        std::slice::from_ref(&changed)
    );
    let seen = f
        .confirm_shown(&made[1..], std::slice::from_ref(&changed), &[], 2_000)
        .remove(0);
    assert!(!seen.needs_look && seen.newer_versions.is_empty());
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relations_confirmed");
    assert_eq!(payload["confirmed"][0]["newer_versions"], json!([changed]));
    // A version shown that this relation does not need a look for covers nothing of it.
    assert_eq!(
        f.to_look_at(),
        std::slice::from_ref(&unseen.relation_id),
        "only the one confirmed unseen"
    );

    // A correction that was not shown the newer version leaves it marked; one that was, not.
    let corrected = f.correct_shown(&unseen, &other, &[], 3_000);
    assert!(corrected.needs_look);
    assert_eq!(corrected.newer_versions, std::slice::from_ref(&changed));
    let corrected = f.correct_shown(&corrected, &seen.to, std::slice::from_ref(&changed), 3_100);
    assert!(!corrected.needs_look);
    let (kind, payload) = f.workspace_events().pop().expect("an event");
    assert_eq!(kind, "knowledge.relation_corrected");
    assert_eq!(payload["newer_versions"], json!([changed]));

    // A later version, with the clock gone back to before every decision: still a look.
    docs.sync(&[("notes.md", Some("what the notes say at last"))], -5_000);
    let last = docs.latest("notes.md");
    for relation in [&corrected, &seen] {
        let now = f.current(&relation.relation_id);
        assert!(now.needs_look);
        assert_eq!(now.newer_versions, std::slice::from_ref(&last));
    }
}

/// M9 T9.8 (ADR-036): what a proposal rests on taints it as much as its run does. One resting on
/// a synced document's passage is tainted even from a run not marked so; one on a document the
/// person added, from the same run, is not.
#[test]
fn q27_a_proposal_resting_on_a_synced_document_is_tainted() {
    let f = fixture("synced-taint");
    let docs = f.source_that_syncs("company");
    docs.sync(&[("notes.md", Some("what the notes say"))], 0);
    let synced = docs.latest("notes.md");
    let added = f.propose(
        f.internal_run,
        "op-added",
        vec![
            entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
            entity("SERVER", "HFX-APP02", passage("notes-v1", 1)),
        ],
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", "HFX-APP02"),
            vec![passage("notes-v1", 1)],
        )],
        Vec::new(),
    );
    assert!(!f.waiting(&added[0]).tainted, "the person's own document");
    let from_sync = f.propose(
        f.internal_run,
        "op-synced",
        vec![
            entity("APPLICATION", "PayrollHub", passage(&synced, 1)),
            entity("SERVER", "HFX-APP03", passage(&synced, 1)),
        ],
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "PayrollHub"),
            ("SERVER", "HFX-APP03"),
            vec![passage(&synced, 1)],
        )],
        Vec::new(),
    );
    assert!(f.waiting(&from_sync[0]).tainted, "a synced document");
}

/// T9.5's independent review, finding 11: a newer version that a removal hid was never shown.
/// A decision that showed only the removal leaves it, and it needs a look when the file is
/// there again with that version's bytes.
#[test]
fn q27_a_newer_version_a_removal_hid_needs_a_look_once_the_file_is_back() {
    let f = fixture("newer-hidden");
    let docs = f.source_that_syncs("company");
    docs.sync(&[("notes.md", Some("what the notes say"))], 0);
    let notes = docs.latest("notes.md");
    let made = f.propose(
        f.internal_run,
        "op-1",
        vec![
            entity("APPLICATION", "FreightDesk", passage(&notes, 1)),
            entity("SERVER", "HFX-APP02", passage(&notes, 1)),
        ],
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", "HFX-APP02"),
            vec![passage(&notes, 1)],
        )],
        Vec::new(),
    );
    docs.sync(&[("notes.md", Some("what the notes say now"))], 1_000);
    let changed = docs.latest("notes.md");
    docs.sync(&[("notes.md", None)], 1_100);
    // Removed now: the removal is the reason, and the newer version is not shown.
    let waiting = f.waiting(&made[0]);
    assert!(waiting.newer_versions.is_empty());
    let shown = removal_ids(&waiting);
    assert_eq!(shown.len(), 1);
    let confirmed = f.confirm_shown(&made, &[], &shown, 2_000).remove(0);
    assert!(!confirmed.needs_look);
    // The file is there again with the newer version's bytes: no new version, and a look.
    docs.sync(&[("notes.md", Some("what the notes say now"))], 3_000);
    assert_eq!(docs.latest("notes.md"), changed);
    let now = f.current(&confirmed.relation_id);
    assert!(now.needs_look && now.removals.is_empty());
    assert_eq!(now.newer_versions, std::slice::from_ref(&changed));
    f.looked_at(&now.id, std::slice::from_ref(&changed), &[], 4_000)
        .expect("looked");
    assert!(!f.current(&confirmed.relation_id).needs_look);
}
