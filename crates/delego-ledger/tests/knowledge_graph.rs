//! The entity layer read as a graph (M8 T8.8; ADR-035, 7 and 8; gates Q25 and Q26).
//!
//! - A run's neighbourhood of an entity (`graph.neighbours`): up to 3 steps, of the kinds and
//!   tiers asked for, at most 50 nearest first with `more`, only what the run's class may read,
//!   never another workspace's, merged entities read as the one kept.
//! - The chain of impact Core computes from an entity (`graph.impact`): what depends on it over
//!   SOURCE and CONFIRMED relations in the directions the schema declares, what an answer lists
//!   for the chain, the gaps, the INFERRED relations apart and the relations that need a look.
//! - ADR-020's target, measured: 3 steps on a generated company of 10,000 entities and 50,000
//!   relations in at most 200 ms.
//!
//! The kinds here are W5's (`fixtures/w5/schema.json`): data, read from the schema the person
//! enabled. The core crates hold none of them (gate Q22).

use delego_domain::{
    AttemptId, Clock, DataClass, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId,
    OperationId, RunId, SideEffectClass, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    At, AttemptResult, EntityMerge, EntityStatement, Fence, IMPACT_ENTITIES_MAX, IMPACT_GAPS_MAX,
    ImpactChain, KnowledgeProposal, KnowledgeSource, LedgerError, NEIGHBOURS_MAX, NamedEntity,
    NeighboursQuery, NewOperation, NewRun, OperationKind, PersonDecision, ProposedEntity,
    ProposedRelation, RelationCorrection, RelationStatement, Statement, Tier, ToolIdentity,
    activate, add_knowledge_schema, begin_attempt, claim, confirm_relations, correct_relation,
    create_run, create_workspace, enable_knowledge_schema, end_attempt, knowledge_entity_named,
    knowledge_impact, knowledge_known, knowledge_names, knowledge_neighbours, knowledge_reader_of,
    knowledge_relations, merge_entities, propose, propose_knowledge, reject_relation, state_entity,
    state_relation, undo_merge,
};
use delego_policy::{Basis, Decision, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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
    /// The database file, for the generated company's raw inserts.
    path: std::path::PathBuf,
    workspace: WorkspaceId,
    /// Another workspace with W5's schema and an entity of its own.
    other: WorkspaceId,
    internal_run: RunId,
    confidential_run: RunId,
    fences: BTreeMap<RunId, Fence>,
    steps: AtomicUsize,
}

fn new_dir(name: &str) -> std::path::PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "knowledge-graph-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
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

fn row(source: &str, row: u32) -> KnowledgeSource {
    KnowledgeSource {
        source_id: source.to_string(),
        at: At::Row(row),
    }
}

fn passage(source: &str, passage: u32) -> KnowledgeSource {
    KnowledgeSource {
        source_id: source.to_string(),
        at: At::Passage(passage),
    }
}

fn named(kind: &str, name: &str) -> NamedEntity {
    NamedEntity {
        kind: kind.to_string(),
        name: name.to_string(),
    }
}

fn fixture(name: &str) -> Fixture {
    let dir = new_dir(name);
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    create_workspace(&database, other, "o", event(), NOW).expect("other workspace");
    for (id, origin, class) in [
        ("servers-v1", "file:servers.csv", "INTERNAL"),
        ("apps-v1", "file:apps.csv", "INTERNAL"),
        ("notes-v1", "file:it-notes.md", "INTERNAL"),
        ("contract-v1", "file:contract.md", "CONFIDENTIAL"),
    ] {
        add_version(&database, workspace, id, origin, 1, class, NOW);
    }
    add_version(
        &database,
        other,
        "theirs-v1",
        "file:theirs.csv",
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
    let mut run_of = |class: &str| {
        let fence = new_run(&database, workspace, class);
        fences.insert(fence.run, fence);
        fence.run
    };
    let internal_run = run_of("INTERNAL");
    let confidential_run = run_of("CONFIDENTIAL");
    Fixture {
        database,
        path,
        workspace,
        other,
        internal_run,
        confidential_run,
        fences,
        steps: AtomicUsize::new(0),
    }
}

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    /// A SOURCE entity of `workspace`, from row `row_number` of `table`.
    fn entity_in(
        &self,
        workspace: WorkspaceId,
        kind: &str,
        name: &str,
        table: &str,
        row_number: u32,
    ) -> String {
        state_entity(
            &self.database,
            EntityStatement {
                workspace,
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

    /// A SOURCE relation of `table`'s row, with its two ends stated from the same row, at `when`.
    fn imported(
        &self,
        kind: &str,
        from: (&str, &str),
        to: (&str, &str),
        table: &str,
        row_number: u32,
        when: Timestamp,
    ) -> String {
        let from = self.entity_in(self.workspace, from.0, from.1, table, row_number);
        let to = self.entity_in(self.workspace, to.0, to.1, table, row_number);
        state_relation(
            &self.database,
            RelationStatement {
                workspace: self.workspace,
                id: EntityRelationId::new(&mut SystemIds),
                kind: kind.to_string(),
                from,
                to,
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: vec![row(table, row_number)],
                },
                key: None,
            },
            event(),
            when,
        )
        .expect("imported relation")
        .id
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
                    class: SideEffectClass::R1,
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

    /// A relation `run` proposes from passage `at` of `document`, with its two ends named there:
    /// INFERRED. Answers its version's id.
    fn proposed(
        &self,
        run: RunId,
        kind: &str,
        from: (&str, &str),
        to: (&str, &str),
        document: &str,
        at: u32,
    ) -> String {
        self.read(run, document);
        let key = format!("propose-{}", self.steps.fetch_add(1, Ordering::SeqCst));
        let recorded = propose_knowledge(
            &self.database,
            KnowledgeProposal {
                workspace: self.workspace,
                run,
                key,
                entities: [from, to]
                    .into_iter()
                    .map(|(kind, name)| ProposedEntity {
                        kind: kind.to_string(),
                        name: name.to_string(),
                        source: passage(document, at),
                    })
                    .collect(),
                relations: vec![ProposedRelation {
                    kind: kind.to_string(),
                    from: named(from.0, from.1),
                    to: named(to.0, to.1),
                    sources: vec![passage(document, at)],
                }],
                merges: Vec::new(),
                no_relations_in: Vec::new(),
            },
            SystemIds,
            NOW,
        )
        .expect("proposed");
        recorded.relations[0].clone()
    }

    /// The same, confirmed by the person: CONFIRMED. Answers the confirmed version's id.
    fn confirmed(
        &self,
        run: RunId,
        kind: &str,
        from: (&str, &str),
        to: (&str, &str),
        document: &str,
        at: u32,
    ) -> String {
        let proposal = self.proposed(run, kind, from, to, document, at);
        confirm_relations(
            &self.database,
            self.workspace,
            &[proposal],
            SystemIds,
            by("silviu"),
            event(),
            NOW,
        )
        .expect("confirmed")[0]
            .id
            .clone()
    }

    /// The entity of `kind` named `name`, as a CONFIDENTIAL reader finds it.
    fn id(&self, kind: &str, name: &str) -> String {
        knowledge_entity_named(
            &self.reader(),
            self.workspace,
            kind,
            name,
            DataClass::Confidential,
        )
        .expect("read")
        .unwrap_or_else(|| panic!("no {kind} named {name}"))
    }

    /// Entity ids by the first name a CONFIDENTIAL reader sees.
    fn names(&self) -> BTreeMap<String, String> {
        delego_ledger::knowledge_entities(&self.reader(), self.workspace, DataClass::Confidential)
            .expect("entities")
            .into_iter()
            .map(|entity| (entity.id, entity.names[0].name.clone()))
            .collect()
    }

    fn neighbours(
        &self,
        start: &str,
        steps: u32,
        kinds: &[&str],
        tiers: &[Tier],
        ceiling: DataClass,
    ) -> Option<delego_ledger::Neighbourhood> {
        knowledge_neighbours(
            &self.reader(),
            &NeighboursQuery {
                workspace: self.workspace,
                ceiling,
                start: start.to_string(),
                steps,
                kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
                tiers: tiers.to_vec(),
            },
        )
        .expect("neighbours")
    }

    fn impact(&self, start: &str, ceiling: DataClass) -> ImpactChain {
        knowledge_impact(&self.reader(), self.workspace, start, ceiling)
            .expect("impact")
            .expect("a start the reader may see")
    }
}

/// Halvren's IT in small, every kind of W5:
///
/// - `servers.csv` (INTERNAL, SOURCE): HFX-APP01 is supplied by Nordvik Hosting, managed by Tomas
///   Brekke and covered by the Hosting agreement; HFX-DB01 is managed by Tomas Brekke.
/// - `apps.csv` (INTERNAL, SOURCE): FreightDesk runs on HFX-APP01 and is managed by Lena Okafor;
///   Customer Portal runs on HFX-APP01 and is supplied by Nordvik Hosting Ltd.; Identity
///   Directory runs on HFX-DB01 and is managed by Lena Okafor.
/// - `it-notes.md` (INTERNAL, CONFIRMED from the INTERNAL run's proposals): FreightDesk supports
///   Dispatch, Customer Portal supports Order intake, Dispatch depends on Order intake, Dispatch
///   is owned by Operations, Kofi Mensah heads Operations. Passage 0's "Fleet Tracker runs on
///   HFX-APP01" is only proposed (INFERRED).
/// - `contract.md` (CONFIDENTIAL, CONFIRMED from the CONFIDENTIAL run's proposals): Customer
///   Portal depends on Identity Directory, and Payroll Hub, named nowhere else, runs on HFX-DB01.
/// - The person merged "Nordvik Hosting Ltd." into "Nordvik Hosting".
///
/// So Customer Portal has no manager and Order intake no owner: two gaps.
fn halvren(name: &str) -> Fixture {
    let f = fixture(name);
    let (servers, apps) = ("servers-v1", "apps-v1");
    let app01 = ("SERVER", "HFX-APP01");
    let db01 = ("SERVER", "HFX-DB01");
    let freight = ("APPLICATION", "FreightDesk");
    let portal = ("APPLICATION", "Customer Portal");
    let identity = ("APPLICATION", "Identity Directory");
    f.imported(
        "SUPPLIED_BY",
        app01,
        ("SUPPLIER", "Nordvik Hosting"),
        servers,
        2,
        NOW,
    );
    f.imported(
        "MANAGED_BY",
        app01,
        ("PERSON", "Tomas Brekke"),
        servers,
        2,
        NOW,
    );
    f.imported(
        "COVERED_BY",
        app01,
        ("CONTRACT", "Hosting agreement"),
        servers,
        2,
        NOW,
    );
    f.imported(
        "MANAGED_BY",
        db01,
        ("PERSON", "Tomas Brekke"),
        servers,
        3,
        NOW,
    );
    f.imported("RUNS_ON", freight, app01, apps, 2, NOW);
    f.imported(
        "MANAGED_BY",
        freight,
        ("PERSON", "Lena Okafor"),
        apps,
        2,
        NOW,
    );
    f.imported("RUNS_ON", portal, app01, apps, 3, NOW);
    f.imported(
        "SUPPLIED_BY",
        portal,
        ("SUPPLIER", "Nordvik Hosting Ltd."),
        apps,
        3,
        NOW,
    );
    f.imported("RUNS_ON", identity, db01, apps, 4, NOW);
    f.imported(
        "MANAGED_BY",
        identity,
        ("PERSON", "Lena Okafor"),
        apps,
        4,
        NOW,
    );
    let (dispatch, intake) = (("PROCESS", "Dispatch"), ("PROCESS", "Order intake"));
    let operations = ("DEPARTMENT", "Operations");
    let notes = "notes-v1";
    let run = f.internal_run;
    f.proposed(
        run,
        "RUNS_ON",
        ("APPLICATION", "Fleet Tracker"),
        app01,
        notes,
        0,
    );
    f.confirmed(run, "SUPPORTS", freight, dispatch, notes, 1);
    f.confirmed(run, "SUPPORTS", portal, intake, notes, 2);
    f.confirmed(run, "DEPENDS_ON", dispatch, intake, notes, 3);
    f.confirmed(run, "OWNED_BY", dispatch, operations, notes, 4);
    f.confirmed(
        run,
        "HEADS",
        ("PERSON", "Kofi Mensah"),
        operations,
        notes,
        5,
    );
    let contract = "contract-v1";
    let run = f.confidential_run;
    f.confirmed(run, "DEPENDS_ON", portal, identity, contract, 1);
    f.confirmed(
        run,
        "RUNS_ON",
        ("APPLICATION", "Payroll Hub"),
        db01,
        contract,
        2,
    );
    let kept = f.id("SUPPLIER", "Nordvik Hosting");
    let merged = f.id("SUPPLIER", "Nordvik Hosting Ltd.");
    // Before the merge each spelling is its own entity.
    assert_ne!(kept, merged);
    merge_entities(
        &f.database,
        EntityMerge {
            workspace: f.workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept,
            merged,
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        NOW,
    )
    .expect("merged");
    f
}

/// The names of a set of entity ids.
fn by_name(
    names: &BTreeMap<String, String>,
    ids: impl IntoIterator<Item = String>,
) -> BTreeSet<String> {
    ids.into_iter()
        .map(|id| names.get(&id).cloned().unwrap_or(id))
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| item.to_string()).collect()
}

/// A relation as (kind, from name, to name).
fn triple(names: &BTreeMap<String, String>, kind: &str, from: &str, to: &str) -> String {
    format!("{kind} {} -> {}", names[from], names[to])
}

#[test]
fn q25_neighbours_reads_up_to_three_steps_nearest_first() {
    let f = halvren("steps");
    let names = f.names();
    let app01 = f.id("SERVER", "HFX-APP01");
    let around = f
        .neighbours(&app01, 1, &[], &[], DataClass::Confidential)
        .expect("a start the reader may see");
    assert_eq!(around.start.id, app01);
    let one: BTreeSet<String> = around
        .relations
        .iter()
        .map(|n| triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to))
        .collect();
    assert_eq!(
        one,
        set(&[
            "SUPPLIED_BY HFX-APP01 -> Nordvik Hosting",
            "MANAGED_BY HFX-APP01 -> Tomas Brekke",
            "COVERED_BY HFX-APP01 -> Hosting agreement",
            "RUNS_ON FreightDesk -> HFX-APP01",
            "RUNS_ON Customer Portal -> HFX-APP01",
            "RUNS_ON Fleet Tracker -> HFX-APP01",
        ]),
        "one step: the relations of the start itself"
    );
    assert!(around.relations.iter().all(|n| n.steps == 1));
    assert!(!around.more);

    let three = f
        .neighbours(&app01, 3, &[], &[], DataClass::Confidential)
        .expect("three steps");
    let steps: Vec<u32> = three.relations.iter().map(|n| n.steps).collect();
    let mut sorted = steps.clone();
    sorted.sort();
    assert_eq!(steps, sorted, "nearest first");
    let ids: BTreeSet<&str> = three
        .relations
        .iter()
        .map(|n| n.relation.id.as_str())
        .collect();
    assert_eq!(ids.len(), three.relations.len(), "each relation once");
    let at = |relation: &str| {
        three
            .relations
            .iter()
            .find(|n| {
                triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to) == relation
            })
            .map(|n| n.steps)
    };
    assert_eq!(at("SUPPORTS FreightDesk -> Dispatch"), Some(2));
    // Nordvik Hosting Ltd. is read as Nordvik Hosting: Customer Portal's supplier is one step
    // from the start's.
    assert_eq!(
        at("SUPPLIED_BY Customer Portal -> Nordvik Hosting"),
        Some(2)
    );
    assert_eq!(at("OWNED_BY Dispatch -> Operations"), Some(3));
    assert_eq!(
        at("HEADS Kofi Mensah -> Operations"),
        None,
        "four steps away"
    );
    // Every end is described, with the names the reader may see; the start is not repeated.
    let described: BTreeSet<&str> = three.entities.iter().map(|e| e.id.as_str()).collect();
    for n in &three.relations {
        for end in [&n.relation.from, &n.relation.to] {
            assert!(
                end == &app01 || described.contains(end.as_str()),
                "{end} described"
            );
        }
    }
    assert!(!described.contains(app01.as_str()));
}

#[test]
fn q25_neighbours_keeps_to_the_kinds_and_tiers_asked_for() {
    let f = halvren("filters");
    let names = f.names();
    let app01 = f.id("SERVER", "HFX-APP01");
    let runs_on = f
        .neighbours(&app01, 3, &["RUNS_ON"], &[], DataClass::Confidential)
        .expect("runs on");
    let found: BTreeSet<String> = runs_on
        .relations
        .iter()
        .map(|n| triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to))
        .collect();
    assert_eq!(
        found,
        set(&[
            "RUNS_ON FreightDesk -> HFX-APP01",
            "RUNS_ON Customer Portal -> HFX-APP01",
            "RUNS_ON Fleet Tracker -> HFX-APP01",
        ]),
        "only RUNS_ON, and only through RUNS_ON: HFX-DB01's are reached through other kinds"
    );
    let confirmed = f
        .neighbours(
            &app01,
            3,
            &[],
            &[Tier::Source, Tier::Confirmed],
            DataClass::Confidential,
        )
        .expect("no hints");
    assert!(
        confirmed
            .relations
            .iter()
            .all(|n| n.relation.tier != Tier::Inferred)
    );
    assert!(
        confirmed
            .relations
            .iter()
            .any(|n| n.relation.tier == Tier::Confirmed),
        "CONFIRMED relations are reached through SOURCE ones"
    );
    let hints = f
        .neighbours(&app01, 3, &[], &[Tier::Inferred], DataClass::Confidential)
        .expect("hints");
    assert_eq!(hints.relations.len(), 1);
    assert_eq!(hints.relations[0].relation.tier, Tier::Inferred);
    // A kind the enabled schema does not declare is refused, as a model is told to correct it.
    let refused = knowledge_neighbours(
        &f.reader(),
        &NeighboursQuery {
            workspace: f.workspace,
            ceiling: DataClass::Confidential,
            start: app01.clone(),
            steps: 2,
            kinds: vec!["HOSTS".to_string()],
            tiers: Vec::new(),
        },
    );
    assert!(
        matches!(&refused, Err(LedgerError::InvalidOperation(reason)) if reason.contains("HOSTS")),
        "{refused:?}"
    );
}

#[test]
fn q25_neighbours_gives_at_most_50_with_more() {
    for (servers, more) in [(NEIGHBOURS_MAX, false), (NEIGHBOURS_MAX + 5, true)] {
        let f = fixture(&format!("hub-{servers}"));
        for n in 0..servers {
            f.imported(
                "MANAGED_BY",
                ("SERVER", &format!("HFX-H{n:03}")),
                ("PERSON", "Hub Keeper"),
                "servers-v1",
                2 + n as u32,
                NOW,
            );
        }
        let keeper = f.id("PERSON", "Hub Keeper");
        let around = f
            .neighbours(&keeper, 3, &[], &[], DataClass::Confidential)
            .expect("hub");
        assert_eq!(around.relations.len(), NEIGHBOURS_MAX, "{servers} servers");
        assert_eq!(around.more, more, "{servers} servers");
    }
}

#[test]
fn q25_neighbours_never_returns_what_the_runs_class_may_not_read() {
    let f = halvren("classes");
    let names = f.names();
    let db01 = f.id("SERVER", "HFX-DB01");
    let portal = f.id("APPLICATION", "Customer Portal");
    for ceiling in [DataClass::Internal, DataClass::Public] {
        let around = f.neighbours(&db01, 3, &[], &[], ceiling);
        let Some(around) = around else {
            assert_eq!(
                ceiling,
                DataClass::Public,
                "an INTERNAL reader sees HFX-DB01"
            );
            continue;
        };
        for n in &around.relations {
            assert!(n.relation.data_class <= ceiling, "{:?}", n.relation);
            assert!(
                n.relation
                    .sources
                    .iter()
                    .all(|s| s.source_id != "contract-v1"),
                "nothing resting on the CONFIDENTIAL contract: {:?}",
                n.relation
            );
        }
        let reached = by_name(&names, around.entities.iter().map(|e| e.id.clone()));
        assert!(
            !reached.contains("Payroll Hub"),
            "named only in the contract"
        );
        for entity in &around.entities {
            for name in &entity.names {
                assert!(name.data_class <= ceiling);
            }
        }
    }
    // The contract's relation between two visible entities is not returned, and is not a path.
    let internal = f
        .neighbours(&portal, 1, &["DEPENDS_ON"], &[], DataClass::Internal)
        .expect("the portal");
    assert!(internal.relations.is_empty());
    let confidential = f
        .neighbours(&portal, 1, &["DEPENDS_ON"], &[], DataClass::Confidential)
        .expect("the portal");
    assert_eq!(confidential.relations.len(), 1);
    // An entity named only in the contract is not found by an INTERNAL reader, whether by its
    // id or by its name.
    let payroll = f.id("APPLICATION", "Payroll Hub");
    assert!(
        f.neighbours(&payroll, 1, &[], &[], DataClass::Internal)
            .is_none()
    );
    assert!(
        knowledge_entity_named(
            &f.reader(),
            f.workspace,
            "APPLICATION",
            "Payroll Hub",
            DataClass::Internal
        )
        .expect("read")
        .is_none()
    );
    // A SECRET reader sees no more than a CONFIDENTIAL one: nothing SECRET is ever an entity.
    let secret = f
        .neighbours(&db01, 3, &[], &[], DataClass::Secret)
        .expect("db01");
    let confidential = f
        .neighbours(&db01, 3, &[], &[], DataClass::Confidential)
        .expect("db01");
    assert_eq!(secret.relations.len(), confidential.relations.len());
}

#[test]
fn q25_neighbours_reads_merged_entities_as_the_one_kept() {
    let f = halvren("merged");
    let names = f.names();
    let kept = f.id("SUPPLIER", "Nordvik Hosting");
    // The second spelling's own entity id is read as the one kept.
    let merged_id: String = f
        .reader()
        .query_row(
            "SELECT id FROM entities WHERE normalized_name = 'nordvik hosting ltd.'",
            [],
            |r| r.get(0),
        )
        .expect("the second spelling");
    assert_eq!(f.id("SUPPLIER", "Nordvik Hosting Ltd."), kept);
    let around = f
        .neighbours(&merged_id, 1, &[], &[], DataClass::Confidential)
        .expect("the merged spelling");
    assert_eq!(around.start.id, kept);
    let found: BTreeSet<String> = around
        .relations
        .iter()
        .map(|n| triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to))
        .collect();
    assert_eq!(
        found,
        set(&[
            "SUPPLIED_BY HFX-APP01 -> Nordvik Hosting",
            "SUPPLIED_BY Customer Portal -> Nordvik Hosting",
        ])
    );
    let spellings: BTreeSet<&str> = around.start.names.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        spellings,
        BTreeSet::from(["Nordvik Hosting", "Nordvik Hosting Ltd."])
    );
}

/// Independent review of T8.8, finding 8: through a merge a reader sees an entity only by the
/// names it may read, whichever of the two holds them. A server named only in a CONFIDENTIAL
/// contract, with an INTERNAL spelling merged into it, is read by an INTERNAL reader by that
/// spelling alone; a CONFIDENTIAL spelling merged into an INTERNAL server is never shown to it.
#[test]
fn q25_a_merge_shows_a_reader_only_the_names_it_may_read() {
    let f = fixture("merge-classes");
    let hidden = |kind: &str, name: &str| f.entity_in(f.workspace, kind, name, "contract-v1", 3);
    let merge = |kept: String, merged: String| {
        merge_entities(
            &f.database,
            EntityMerge {
                workspace: f.workspace,
                id: EntityMergeId::new(&mut SystemIds),
                kept,
                merged,
                by: "silviu".to_string(),
                proposal: None,
            },
            event(),
            NOW,
        )
        .expect("merged");
    };
    // The kept one hidden, the merged one visible.
    f.imported(
        "RUNS_ON",
        ("APPLICATION", "Timesheets"),
        ("SERVER", "PH-01"),
        "apps-v1",
        2,
        NOW,
    );
    let ph01 = f.id("SERVER", "PH-01");
    let payroll_host = hidden("SERVER", "Payroll Host");
    merge(payroll_host.clone(), ph01.clone());
    // The kept one visible, the merged one hidden.
    f.imported(
        "RUNS_ON",
        ("APPLICATION", "Rota"),
        ("SERVER", "PH-02"),
        "apps-v1",
        3,
        NOW,
    );
    let ph02 = f.id("SERVER", "PH-02");
    merge(ph02.clone(), hidden("SERVER", "Payroll Host Two"));

    for (start, shown) in [(&ph01, "PH-01"), (&ph02, "PH-02")] {
        let around = f
            .neighbours(start, 1, &[], &[], DataClass::Internal)
            .expect("visible");
        let spellings: Vec<&str> = around.start.names.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(spellings, vec![shown]);
        let impact = f.impact(start, DataClass::Internal);
        let spellings: Vec<&str> = impact.start.names.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(spellings, vec![shown]);
        assert_eq!(impact.affected.len(), 1);
        for read in [format!("{around:?}"), format!("{impact:?}")] {
            assert!(!read.contains("Payroll Host"), "{read}");
        }
    }
    // The hidden kept entity is read through the merge, as the one kept.
    assert_eq!(
        f.neighbours(&ph01, 1, &[], &[], DataClass::Internal)
            .expect("visible")
            .start
            .id,
        payroll_host
    );
    // A CONFIDENTIAL reader sees both spellings of each.
    let around = f
        .neighbours(&ph02, 1, &[], &[], DataClass::Confidential)
        .expect("visible");
    let spellings: BTreeSet<&str> = around.start.names.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(spellings, BTreeSet::from(["PH-02", "Payroll Host Two"]));
}

#[test]
fn q25_neighbours_reads_only_current_relations_of_its_workspace() {
    let f = halvren("current");
    let names = f.names();
    let app01 = f.id("SERVER", "HFX-APP01");
    let fleet = f
        .neighbours(&app01, 1, &[], &[Tier::Inferred], DataClass::Confidential)
        .expect("hints");
    reject_relation(
        &f.database,
        f.workspace,
        &fleet.relations[0].relation.id,
        "silviu",
        event(),
        NOW,
    )
    .expect("rejected");
    let after = f
        .neighbours(&app01, 1, &[], &[], DataClass::Confidential)
        .expect("after");
    assert!(
        after.relations.iter().all(|n| triple(
            &names,
            &n.relation.kind,
            &n.relation.from,
            &n.relation.to
        ) != "RUNS_ON Fleet Tracker -> HFX-APP01"),
        "a rejected relation is not read"
    );
    // A confirmed proposal's superseded INFERRED version is not read either.
    assert!(
        after
            .relations
            .iter()
            .all(|n| n.relation.status == delego_ledger::RelationStatus::Current)
    );
    // Another workspace's entity is none, by id or name; its own workspace reads it.
    let theirs = f.entity_in(f.other, "SERVER", "HFX-APP01", "theirs-v1", 2);
    let query = |workspace: WorkspaceId| {
        knowledge_neighbours(
            &f.reader(),
            &NeighboursQuery {
                workspace,
                ceiling: DataClass::Confidential,
                start: theirs.clone(),
                steps: 1,
                kinds: Vec::new(),
                tiers: Vec::new(),
            },
        )
        .expect("read")
    };
    assert!(query(f.workspace).is_none());
    assert!(query(f.other).is_some());
    assert_eq!(
        f.id("SERVER", "HFX-APP01"),
        app01,
        "a name finds this workspace's entity"
    );
    // Steps are 1 to 3.
    for steps in [0, 4] {
        let refused = knowledge_neighbours(
            &f.reader(),
            &NeighboursQuery {
                workspace: f.workspace,
                ceiling: DataClass::Confidential,
                start: app01.clone(),
                steps,
                kinds: Vec::new(),
                tiers: Vec::new(),
            },
        );
        assert!(
            matches!(&refused, Err(LedgerError::InvalidOperation(reason)) if reason.contains("1 to 3")),
            "{steps}: {refused:?}"
        );
    }
}

#[test]
fn q25_neighbours_marks_a_relation_whose_source_changed() {
    let f = halvren("look");
    let names = f.names();
    let app01 = f.id("SERVER", "HFX-APP01");
    add_version(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(1_000),
    );
    // The new version states the supplier and the manager again, not the contract.
    let app01_named = ("SERVER", "HFX-APP01");
    f.imported(
        "SUPPLIED_BY",
        app01_named,
        ("SUPPLIER", "Nordvik Hosting"),
        "servers-v2",
        2,
        at(2_000),
    );
    f.imported(
        "MANAGED_BY",
        app01_named,
        ("PERSON", "Tomas Brekke"),
        "servers-v2",
        2,
        at(2_000),
    );
    let around = f
        .neighbours(&app01, 1, &[], &[Tier::Source], DataClass::Confidential)
        .expect("app01");
    let looks: BTreeSet<String> = around
        .relations
        .iter()
        .filter(|n| n.relation.needs_look)
        .map(|n| triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to))
        .collect();
    assert_eq!(looks, set(&["COVERED_BY HFX-APP01 -> Hosting agreement"]));
}

/// Marks the document `origin` removed (ADR-036, 7), as a sync does.
fn mark_removed(f: &Fixture, origin: &str, when: Timestamp) {
    let (workspace, origin) = (f.workspace.to_string(), origin.to_string());
    f.database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO accounts (id, workspace_id, name, connector, destination,
                                       credential_ref, created_at)
                 VALUES ('a-1', ?1, 'a-1', 'example', 'halvren/documents', 'delego/account/a-1', 0)",
                params![workspace],
            )?;
            tx.execute(
                "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder,
                                           data_class, added_by, added_at)
                 VALUES ('s-1', ?1, 's-1', 'a-1', 'main', '', 'INTERNAL', 'silviu', 0)",
                params![workspace],
            )?;
            tx.execute(
                "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                                removed_at)
                 VALUES ('r-1', ?1, ?2, 's-1', 'GONE', ?3)",
                params![workspace, origin, when.unix_millis()],
            )?;
            Ok(())
        })
        .expect("removed");
}

/// ADR-036 (8): a relation resting on a removed document stays in what a run is told, around an
/// entity and in a chain of impact, marked with the removal.
#[test]
fn q27_a_run_is_told_that_a_relation_rests_on_a_removed_document() {
    let f = halvren("removed");
    let names = f.names();
    let app01 = f.id("SERVER", "HFX-APP01");
    let before = f.impact(&app01, DataClass::Internal);
    assert!(before.relations.iter().all(|r| !r.relation.needs_look));
    mark_removed(&f, "file:apps.csv", at(1_000));
    let marked = |relations: &mut dyn Iterator<Item = &delego_ledger::EntityRelationRecord>| {
        relations
            .filter(|relation| relation.needs_look)
            .map(|relation| {
                assert!(relation.newer_versions.is_empty());
                let removals: Vec<_> = relation.removals.iter().collect();
                assert_eq!(removals.len(), 1);
                assert_eq!(removals[0].removal_id, "r-1");
                assert_eq!(removals[0].source_id, "apps-v1");
                triple(&names, &relation.kind, &relation.from, &relation.to)
            })
            .collect::<BTreeSet<_>>()
    };
    let on_app01 = set(&[
        "RUNS_ON FreightDesk -> HFX-APP01",
        "RUNS_ON Customer Portal -> HFX-APP01",
    ]);
    let around = f
        .neighbours(&app01, 1, &[], &[Tier::Source], DataClass::Internal)
        .expect("app01");
    assert_eq!(
        marked(&mut around.relations.iter().map(|n| &n.relation)),
        on_app01
    );
    // The chain is the same one, with the marks.
    let chain = f.impact(&app01, DataClass::Internal);
    let ids = |chain: &ImpactChain| -> BTreeSet<String> {
        let relations = chain.relations.iter();
        relations.map(|r| r.relation.id.clone()).collect()
    };
    assert_eq!(ids(&chain), ids(&before));
    let in_chain = marked(&mut chain.relations.iter().map(|r| &r.relation));
    assert!(in_chain.is_superset(&on_app01), "{in_chain:?}");
}

/// Independent review of T8.8, finding 2: each version of a document has its own class, so a
/// reader is told a relation needs a look only for a newer version it may read, and of that
/// document the newest such version; one above its class is never named, nor that one exists.
#[test]
fn q25_a_look_is_owed_to_a_reader_only_for_versions_it_may_read() {
    let looks = |f: &Fixture, ceiling: DataClass| -> BTreeMap<String, Vec<String>> {
        let names = f.names();
        let app01 = f.id("SERVER", "HFX-APP01");
        let around = f
            .neighbours(&app01, 1, &[], &[Tier::Source], ceiling)
            .expect("app01");
        let mut looks: BTreeMap<String, Vec<String>> = around
            .relations
            .iter()
            .filter(|n| n.relation.needs_look)
            .map(|n| {
                let named = triple(&names, &n.relation.kind, &n.relation.from, &n.relation.to);
                (named, n.relation.newer_versions.clone())
            })
            .collect();
        // The chain of impact tells the same of the relations it uses.
        for relation in &f.impact(&app01, ceiling).relations {
            let named = triple(
                &names,
                &relation.relation.kind,
                &relation.relation.from,
                &relation.relation.to,
            );
            if relation.relation.needs_look {
                assert_eq!(looks.get(&named), Some(&relation.relation.newer_versions));
            } else {
                assert!(!looks.contains_key(&named), "{named}");
            }
        }
        looks.retain(|_, versions| !versions.is_empty());
        looks
    };
    let on_servers = [
        "SUPPLIED_BY HFX-APP01 -> Nordvik Hosting",
        "MANAGED_BY HFX-APP01 -> Tomas Brekke",
        "COVERED_BY HFX-APP01 -> Hosting agreement",
    ];
    let each = |version: &str| -> BTreeMap<String, Vec<String>> {
        on_servers
            .iter()
            .map(|named| (named.to_string(), vec![version.to_string()]))
            .collect()
    };

    // A newer version above the reader's class only.
    let f = halvren("look-above");
    add_version(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "CONFIDENTIAL",
        at(1_000),
    );
    assert_eq!(looks(&f, DataClass::Internal), BTreeMap::new());
    assert_eq!(looks(&f, DataClass::Confidential), each("servers-v2"));
    // A SECRET version is never named, to any reader.
    add_version(
        &f.database,
        f.workspace,
        "servers-v3",
        "file:servers.csv",
        3,
        "SECRET",
        at(2_000),
    );
    assert_eq!(looks(&f, DataClass::Internal), BTreeMap::new());
    assert_eq!(looks(&f, DataClass::Confidential), each("servers-v2"));
    assert_eq!(looks(&f, DataClass::Secret), each("servers-v2"));

    // One the reader may read, then a newer one it may not: it is told of the one it may read.
    let g = halvren("look-below");
    for (id, version, class, added) in [
        ("servers-v2", 2, "INTERNAL", 1_000),
        ("servers-v3", 3, "CONFIDENTIAL", 2_000),
    ] {
        add_version(
            &g.database,
            g.workspace,
            id,
            "file:servers.csv",
            version,
            class,
            at(added),
        );
    }
    assert_eq!(looks(&g, DataClass::Internal), each("servers-v2"));
    assert_eq!(looks(&g, DataClass::Confidential), each("servers-v3"));
    // The person's own pages read every version, as before (ADR-035, 10).
    let reader = g.reader();
    let relation = knowledge_relations(&reader, g.workspace, DataClass::Confidential, None)
        .expect("relations")
        .into_iter()
        .find(|relation| relation.kind == "COVERED_BY")
        .expect("covered");
    assert_eq!(relation.newer_versions, vec!["servers-v3".to_string()]);
}

#[test]
fn q25_an_entity_is_found_by_a_name_the_reader_may_see() {
    let f = halvren("named");
    let reader = f.reader();
    let find = |kind: &str, name: &str, ceiling: DataClass| {
        knowledge_entity_named(&reader, f.workspace, kind, name, ceiling).expect("read")
    };
    let app01 = find("SERVER", "HFX-APP01", DataClass::Internal).expect("found");
    // As an import matches names: trimmed, the spaces between words as one, any case.
    assert_eq!(
        find("SERVER", "  hfx-app01 ", DataClass::Internal),
        Some(app01)
    );
    assert_eq!(
        find("APPLICATION", "customer   portal", DataClass::Internal),
        Some(f.id("APPLICATION", "Customer Portal"))
    );
    assert!(
        find("APPLICATION", "HFX-APP01", DataClass::Internal).is_none(),
        "of its kind only"
    );
    assert!(find("SERVER", "HFX-APP99", DataClass::Internal).is_none());
    assert!(find("APPLICATION", "Payroll Hub", DataClass::Internal).is_none());
    assert!(find("APPLICATION", "Payroll Hub", DataClass::Confidential).is_some());
    let theirs = f.entity_in(f.other, "SERVER", "HFX-ZZ01", "theirs-v1", 3);
    assert!(find("SERVER", "HFX-ZZ01", DataClass::Confidential).is_none());
    assert_eq!(
        knowledge_entity_named(&reader, f.other, "SERVER", "HFX-ZZ01", DataClass::Internal)
            .expect("read"),
        Some(theirs)
    );
}

/// M9 T9.1 (gate Q25): the check of an impact answer reads the entity layer as the answer's run
/// may: its workspace, at most its class and never SECRET. What the run may not see is neither
/// named nor known to it; an entity known only from proposals is named, and not known.
#[test]
fn q25_an_answers_check_reads_the_entity_layer_as_its_run_may() {
    let f = halvren("check-reads");
    let theirs = f.entity_in(f.other, "SERVER", "HFX-ZZ01", "theirs-v1", 3);
    let secret_run = new_run(&f.database, f.workspace, "SECRET").run;
    let reader = f.reader();
    let reads = |run: RunId| knowledge_reader_of(&reader, &run.to_string()).expect("read");
    for (run, class) in [
        (f.internal_run, DataClass::Internal),
        (f.confidential_run, DataClass::Confidential),
        (secret_run, DataClass::Confidential),
    ] {
        assert_eq!(reads(run), Some((f.workspace, class)));
    }
    assert_eq!(reads(RunId::new(&mut SystemIds)), None);

    let names = |ceiling| knowledge_names(&reader, f.workspace, ceiling).expect("read");
    let (internal, confidential) = (names(DataClass::Internal), names(DataClass::Confidential));
    let spelled = |names: &[delego_ledger::EntityNameRead]| -> Vec<String> {
        names.iter().map(|read| read.name.clone()).collect()
    };
    assert!(spelled(&confidential).contains(&"Payroll Hub".to_string()));
    for (name, shown) in [
        ("Payroll Hub", false),
        ("HFX-ZZ01", false),
        ("HFX-APP01", true),
        ("Fleet Tracker", true),
        ("Dispatch", true),
    ] {
        let times = spelled(&internal).iter().filter(|n| *n == name).count();
        assert_eq!(times, usize::from(shown), "{name}");
    }
    // Stated at two classes, by a table and by a CONFIDENTIAL run, a name is still told once.
    let portal = spelled(&confidential);
    assert_eq!(portal.iter().filter(|n| *n == "Customer Portal").count(), 1);
    // Another spelling of a name that a table or the person gave adds none when it is only
    // proposed, nor when the person confirms it beside a table's (T9.1's second review): "it"
    // proposed is no name of IT. One the reader may not see hides no other.
    let spellings = |kind: &str, name: &str, ceiling| -> Vec<String> {
        let start = f.id(kind, name);
        let around = f.neighbours(&start, 1, &[], &[], ceiling).expect("seen");
        let own = around.start.spellings();
        own.iter().map(|name| name.to_string()).collect()
    };
    let internal_run = f.internal_run;
    f.proposed(
        internal_run,
        "SUPPORTS",
        ("APPLICATION", "freightdesk"),
        ("PROCESS", "DISPATCH"),
        "notes-v1",
        5,
    );
    f.confirmed(
        internal_run,
        "SUPPORTS",
        ("APPLICATION", "customer portal"),
        ("PROCESS", "order intake"),
        "notes-v1",
        5,
    );
    f.proposed(
        internal_run,
        "SUPPORTS",
        ("APPLICATION", "payroll hub"),
        ("PROCESS", "Dispatch"),
        "notes-v1",
        5,
    );
    // Of forms that are only proposed, the first counts: a later proposal adds none (T9.1's third
    // review), also when the person confirmed a relation of the entity and not its name.
    propose_knowledge(
        &f.database,
        KnowledgeProposal {
            workspace: f.workspace,
            run: internal_run,
            key: "a-later-spelling".to_string(),
            entities: vec![ProposedEntity {
                kind: "APPLICATION".to_string(),
                name: "FLEET TRACKER".to_string(),
                source: passage("notes-v1", 5),
            }],
            relations: Vec::new(),
            merges: Vec::new(),
            no_relations_in: Vec::new(),
        },
        SystemIds,
        at(1),
    )
    .expect("proposed");
    let (internal, confidential) = (names(DataClass::Internal), names(DataClass::Confidential));
    for (kind, name, seen, all) in [
        ("APPLICATION", "Fleet Tracker", vec!["Fleet Tracker"], None),
        ("APPLICATION", "FreightDesk", vec!["FreightDesk"], None),
        ("PROCESS", "Dispatch", vec!["Dispatch"], None),
        (
            "APPLICATION",
            "Customer Portal",
            vec!["Customer Portal"],
            None,
        ),
        // Both the person's.
        (
            "PROCESS",
            "Order intake",
            vec!["Order intake", "order intake"],
            None,
        ),
        // Its name is CONFIDENTIAL; the INTERNAL run's own proposal is all its class may see.
        (
            "APPLICATION",
            "Payroll Hub",
            vec!["payroll hub"],
            Some(vec!["Payroll Hub"]),
        ),
    ] {
        let id = f.id(kind, name);
        let all = all.unwrap_or_else(|| seen.clone());
        for (read, ceiling, expected) in [
            (&internal, DataClass::Internal, seen),
            (&confidential, DataClass::Confidential, all),
        ] {
            let mut told: Vec<&str> = read
                .iter()
                .filter(|read| read.entity == id)
                .map(|read| read.name.as_str())
                .collect();
            told.sort_unstable();
            assert_eq!(told, expected, "{name}");
            let mut own = spellings(kind, name, ceiling);
            own.sort_unstable();
            assert_eq!(own, expected, "{name}");
        }
    }
    // A merged entity's name is read as the one kept's.
    let kept = f.id("SUPPLIER", "Nordvik Hosting");
    let merged = internal
        .iter()
        .find(|read| read.name == "Nordvik Hosting Ltd.")
        .expect("the merged name");
    assert_eq!(merged.read_as, kept);
    assert_ne!(merged.entity, kept);

    let payroll = f.id("APPLICATION", "Payroll Hub");
    let known =
        |id: &str, ceiling| knowledge_known(&reader, f.workspace, id, ceiling).expect("read");
    for (id, at_internal, at_confidential) in [
        (f.id("SERVER", "HFX-APP01"), true, true),
        (f.id("PROCESS", "Dispatch"), true, true),
        (merged.entity.clone(), true, true),
        (f.id("APPLICATION", "Fleet Tracker"), false, false),
        (payroll, false, true),
        (theirs, false, false),
        ("no-such-entity".to_string(), false, false),
    ] {
        assert_eq!(known(&id, DataClass::Internal), at_internal, "{id}");
        assert_eq!(known(&id, DataClass::Confidential), at_confidential, "{id}");
    }
}

/// The impact of a start as names: affected by kind, listed, gaps as "entity missing kind",
/// relations as triples, INFERRED apart and those that need a look.
struct Named {
    affected: BTreeSet<String>,
    listed: BTreeSet<String>,
    gaps: BTreeSet<String>,
    relations: BTreeSet<String>,
    apart: BTreeSet<String>,
    looks: BTreeSet<String>,
    steps: u32,
}

fn named_impact(f: &Fixture, impact: &ImpactChain) -> Named {
    let names = f.names();
    let relations = |list: &[delego_ledger::ImpactRelation]| -> BTreeSet<String> {
        list.iter()
            .map(|r| triple(&names, &r.relation.kind, &r.relation.from, &r.relation.to))
            .collect()
    };
    Named {
        affected: by_name(&names, impact.affected.iter().map(|a| a.entity.id.clone())),
        listed: by_name(&names, impact.listed.iter().map(|l| l.entity.id.clone())),
        gaps: impact
            .gaps
            .iter()
            .map(|g| format!("{} missing {}", names[&g.entity], g.missing))
            .collect(),
        relations: relations(&impact.relations),
        apart: relations(&impact.inferred_apart),
        looks: impact
            .relations
            .iter()
            .filter(|r| r.relation.needs_look)
            .map(|r| triple(&names, &r.relation.kind, &r.relation.from, &r.relation.to))
            .collect(),
        steps: impact.steps,
    }
}

#[test]
fn q26_impact_follows_each_dependency_in_its_direction_and_lists_what_the_schema_says() {
    let f = halvren("impact");
    let app01 = f.id("SERVER", "HFX-APP01");
    let impact = f.impact(&app01, DataClass::Confidential);
    assert_eq!(impact.start.id, app01);
    let named = named_impact(&f, &impact);
    assert_eq!(
        named.affected,
        set(&[
            "FreightDesk",
            "Customer Portal",
            "Dispatch",
            "Order intake",
            "Operations"
        ]),
        "applications on the server, the processes they support, the process that needs one, \
         the department that owns one"
    );
    assert_eq!(named.steps, 3);
    let steps: BTreeMap<String, u32> = impact
        .affected
        .iter()
        .map(|a| (f.names()[&a.entity.id].clone(), a.steps))
        .collect();
    assert_eq!(steps["FreightDesk"], 1);
    assert_eq!(steps["Dispatch"], 2, "at its fewest steps");
    assert_eq!(steps["Operations"], 3);
    assert_eq!(
        named.listed,
        set(&[
            "Nordvik Hosting",
            "Tomas Brekke",
            "Hosting agreement",
            "Lena Okafor",
            "Kofi Mensah"
        ]),
        "the server's supplier, contract and manager, FreightDesk's manager, the owner's head; \
         Customer Portal's supplier is the same supplier, merged"
    );
    let nordvik = impact
        .listed
        .iter()
        .find(|l| l.entity.id == f.id("SUPPLIER", "Nordvik Hosting"))
        .expect("listed");
    assert_eq!(
        by_name(&f.names(), nordvik.listed_for.iter().cloned()),
        set(&["HFX-APP01", "Customer Portal"])
    );
    assert_eq!(
        named.gaps,
        set(&[
            "Customer Portal missing MANAGED_BY",
            "Order intake missing OWNED_BY"
        ])
    );
    assert_eq!(
        named.relations,
        set(&[
            "RUNS_ON FreightDesk -> HFX-APP01",
            "RUNS_ON Customer Portal -> HFX-APP01",
            "SUPPORTS FreightDesk -> Dispatch",
            "SUPPORTS Customer Portal -> Order intake",
            "DEPENDS_ON Dispatch -> Order intake",
            "OWNED_BY Dispatch -> Operations",
            "SUPPLIED_BY HFX-APP01 -> Nordvik Hosting",
            "SUPPLIED_BY Customer Portal -> Nordvik Hosting",
            "MANAGED_BY HFX-APP01 -> Tomas Brekke",
            "COVERED_BY HFX-APP01 -> Hosting agreement",
            "MANAGED_BY FreightDesk -> Lena Okafor",
            "HEADS Kofi Mensah -> Operations",
        ])
    );
    // Each dependency names the end it affects; a listed relation affects none.
    for r in &impact.relations {
        let kind = r.relation.kind.as_str();
        match kind {
            "RUNS_ON" | "DEPENDS_ON" => {
                assert_eq!(r.affects.as_deref(), Some(r.relation.from.as_str()))
            }
            "SUPPORTS" | "OWNED_BY" => {
                assert_eq!(r.affects.as_deref(), Some(r.relation.to.as_str()))
            }
            _ => assert_eq!(r.affects, None, "{kind}"),
        }
    }
    assert!(
        impact
            .relations
            .iter()
            .all(|r| r.relation.tier != Tier::Inferred)
    );
    // Each relation's ends are read through merges: an entity of the chain or one it lists,
    // never the merged "Nordvik Hosting Ltd." the portal's row named.
    let mut known: BTreeSet<String> = BTreeSet::from([impact.start.id.clone()]);
    known.extend(impact.affected.iter().map(|a| a.entity.id.clone()));
    known.extend(impact.listed.iter().map(|l| l.entity.id.clone()));
    for r in &impact.relations {
        assert!(
            known.contains(&r.relation.from) && known.contains(&r.relation.to),
            "{:?}",
            r.relation
        );
    }
}

#[test]
fn q25_impact_keeps_inferred_relations_apart_until_the_person_confirms_them() {
    let f = halvren("apart");
    let app01 = f.id("SERVER", "HFX-APP01");
    let named = named_impact(&f, &f.impact(&app01, DataClass::Confidential));
    assert_eq!(named.apart, set(&["RUNS_ON Fleet Tracker -> HFX-APP01"]));
    assert!(
        !named.affected.contains("Fleet Tracker"),
        "a hint never affects"
    );
    assert!(
        !named
            .relations
            .contains("RUNS_ON Fleet Tracker -> HFX-APP01")
    );
    // Confirmed, it is a step of the chain.
    let fleet = f
        .neighbours(&app01, 1, &[], &[Tier::Inferred], DataClass::Confidential)
        .expect("hints")
        .relations[0]
        .relation
        .id
        .clone();
    confirm_relations(
        &f.database,
        f.workspace,
        &[fleet],
        SystemIds,
        by("silviu"),
        event(),
        NOW,
    )
    .expect("confirmed");
    let named = named_impact(&f, &f.impact(&app01, DataClass::Confidential));
    assert!(named.apart.is_empty());
    assert!(named.affected.contains("Fleet Tracker"));
    assert!(named.gaps.contains("Fleet Tracker missing MANAGED_BY"));
}

/// The refusal of a chain from an entity of `kind` known only from proposals, as a reader is told
/// it: it names that kind and the schema's entity kinds, and nothing else.
fn known_only_from_proposals(kind: &str) -> String {
    format!(
        "no chain of impact starts from this {kind}: no name of it that this reader may see was \
         imported, and no relation of it that this reader may see is imported or confirmed now. \
         The entity asked about may be of another kind (the entity kinds are SERVER, APPLICATION, \
         PROCESS, DEPARTMENT, SUPPLIER, CONTRACT, PERSON)"
    )
}

fn impact_refusal(f: &Fixture, start: &str, ceiling: DataClass) -> String {
    match knowledge_impact(&f.reader(), f.workspace, start, ceiling) {
        Err(LedgerError::InvalidOperation(reason)) => reason,
        other => panic!("refused, not {other:?}"),
    }
}

/// M8 T8.9's live run (Silviu, 14 Dec 2026): a chain of impact never starts from an entity known
/// only from proposals, as one a wrong proposal made, which the person rejected ("StockPilot
/// SUPPORTS Label Printing" made Label Printing a PROCESS; the question meant the application).
/// Such a start answered "nothing is affected", and the answer's check accepted it. An entity
/// the reader may see through a name imported or confirmed, or an end of a current SOURCE or
/// CONFIRMED relation it may see, is a start as before.
#[test]
fn q25_impact_never_starts_from_an_entity_known_only_from_proposals() {
    let f = halvren("only-proposed");
    let run = f.internal_run;
    let freight = ("APPLICATION", "FreightDesk");
    // A proposal the person rejected: its PROCESS stays, named only by the proposal.
    let wrong = f.proposed(
        run,
        "SUPPORTS",
        freight,
        ("PROCESS", "Label Printing"),
        "notes-v1",
        5,
    );
    reject_relation(&f.database, f.workspace, &wrong, "silviu", event(), NOW).expect("rejected");
    let label = f.id("PROCESS", "Label Printing");
    for ceiling in [DataClass::Internal, DataClass::Confidential] {
        assert_eq!(
            impact_refusal(&f, &label, ceiling),
            known_only_from_proposals("PROCESS")
        );
    }
    // A proposal waiting for the person is no more a start: Fleet Tracker, only proposed.
    let fleet = f.id("APPLICATION", "Fleet Tracker");
    assert_eq!(
        impact_refusal(&f, &fleet, DataClass::Confidential),
        known_only_from_proposals("APPLICATION")
    );
    // The neighbourhood still reads it, its proposal apart: only the chain is refused.
    assert_eq!(
        f.neighbours(&fleet, 1, &[], &[], DataClass::Confidential)
            .expect("seen")
            .relations
            .len(),
        1
    );

    // Its relation confirmed, its names are confirmed with it: a start.
    let fleet_runs_on = f
        .neighbours(&fleet, 1, &[], &[Tier::Inferred], DataClass::Confidential)
        .expect("hint")
        .relations[0]
        .relation
        .id
        .clone();
    confirm_relations(
        &f.database,
        f.workspace,
        &[fleet_runs_on],
        SystemIds,
        by("silviu"),
        event(),
        NOW,
    )
    .expect("confirmed");
    let chain = f.impact(&fleet, DataClass::Confidential);
    assert_eq!(chain.start.id, fleet);

    // The person states a relation to an entity named only by a proposal, by correcting another
    // proposal: the entity's names stay proposed, but a CONFIRMED relation joins it, so it is a
    // start.
    let other = f.proposed(
        run,
        "SUPPORTS",
        ("APPLICATION", "Customer Portal"),
        ("PROCESS", "Shipment labels"),
        "notes-v1",
        5,
    );
    let printing = f.proposed(
        run,
        "SUPPORTS",
        ("APPLICATION", "Customer Portal"),
        ("PROCESS", "Label printing desk"),
        "notes-v1",
        5,
    );
    reject_relation(&f.database, f.workspace, &printing, "silviu", event(), NOW).expect("rejected");
    let desk = f.id("PROCESS", "Label printing desk");
    assert_eq!(
        impact_refusal(&f, &desk, DataClass::Internal),
        known_only_from_proposals("PROCESS")
    );
    correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: other,
            id: EntityRelationId::new(&mut SystemIds),
            kind: "SUPPORTS".to_string(),
            from: f.id("APPLICATION", "FreightDesk"),
            to: desk.clone(),
            by: "silviu".to_string(),
            removals: Vec::new(),
            newer_versions: Vec::new(),
        },
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(f.impact(&desk, DataClass::Internal).start.id, desk);

    // Within the reader's class: Payroll Hub is CONFIRMED from the CONFIDENTIAL contract only,
    // and an INTERNAL proposal names it too. An INTERNAL reader sees only the proposal, and is
    // told exactly what it is told of any entity known only from proposals; a CONFIDENTIAL
    // reader starts from it.
    f.proposed(
        run,
        "RUNS_ON",
        ("APPLICATION", "Payroll Hub"),
        ("SERVER", "HFX-APP01"),
        "notes-v1",
        5,
    );
    let payroll = f.id("APPLICATION", "Payroll Hub");
    assert_eq!(
        impact_refusal(&f, &payroll, DataClass::Internal),
        known_only_from_proposals("APPLICATION")
    );
    assert_eq!(
        f.impact(&payroll, DataClass::Confidential).start.id,
        payroll
    );

    // An imported entity with no relation at all is a start, its chain empty.
    let lone = f.entity_in(f.workspace, "SUPPLIER", "Lone Supplier", "servers-v1", 9);
    let chain = f.impact(&lone, DataClass::Internal);
    assert!(chain.affected.is_empty() && chain.relations.is_empty());
}

/// What makes a start, as Silviu decided after T8.9's independent review (14 Dec 2026): a name
/// imported, or a current SOURCE or CONFIRMED relation the reader may see. A name confirmed
/// with a relation is no longer enough once the person rejected or corrected that relation (the
/// review's finding 1: a wrong proposal confirmed by mistake, then rejected, was a start again).
/// Merges are read through, and undone; a stated relation whose other end the reader may not
/// see is no path to a start (the review's finding 3).
#[test]
fn q25_impact_starts_from_an_imported_name_or_a_current_stated_relation() {
    let f = halvren("stated-start");
    let run = f.internal_run;
    let (freight, portal) = (
        ("APPLICATION", "FreightDesk"),
        ("APPLICATION", "Customer Portal"),
    );

    // Confirmed by mistake, then rejected: its PROCESS's name stays CONFIRMED, but no current
    // relation joins it.
    let wrong = f.confirmed(
        run,
        "SUPPORTS",
        freight,
        ("PROCESS", "Label Printing"),
        "notes-v1",
        5,
    );
    let label = f.id("PROCESS", "Label Printing");
    assert_eq!(f.impact(&label, DataClass::Internal).start.id, label);
    reject_relation(&f.database, f.workspace, &wrong, "silviu", event(), NOW).expect("rejected");
    assert_eq!(
        impact_refusal(&f, &label, DataClass::Internal),
        known_only_from_proposals("PROCESS")
    );

    // Confirmed by mistake, then corrected to another end: the same.
    let mistaken = f.confirmed(
        run,
        "SUPPORTS",
        portal,
        ("PROCESS", "Shipment labels"),
        "notes-v1",
        5,
    );
    let labels = f.id("PROCESS", "Shipment labels");
    correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: mistaken,
            id: EntityRelationId::new(&mut SystemIds),
            kind: "SUPPORTS".to_string(),
            from: f.id("APPLICATION", "Customer Portal"),
            to: f.id("PROCESS", "Order intake"),
            by: "silviu".to_string(),
            removals: Vec::new(),
            newer_versions: Vec::new(),
        },
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(
        impact_refusal(&f, &labels, DataClass::Confidential),
        known_only_from_proposals("PROCESS")
    );

    // Merges: an entity known only from a proposal, kept with an imported one merged into it,
    // is a start; once the merge is undone, it is refused again. Merged into the imported one,
    // it is read as that one.
    f.proposed(
        run,
        "RUNS_ON",
        ("APPLICATION", "Freight Desk"),
        ("SERVER", "HFX-APP01"),
        "notes-v1",
        5,
    );
    let ghost = f.id("APPLICATION", "Freight Desk");
    let desk = f.id("APPLICATION", "FreightDesk");
    assert_eq!(
        impact_refusal(&f, &ghost, DataClass::Internal),
        known_only_from_proposals("APPLICATION")
    );
    let merge = |kept: &str, merged: &str| {
        merge_entities(
            &f.database,
            EntityMerge {
                workspace: f.workspace,
                id: EntityMergeId::new(&mut SystemIds),
                kept: kept.to_string(),
                merged: merged.to_string(),
                by: "silviu".to_string(),
                proposal: None,
            },
            event(),
            NOW,
        )
        .expect("merged")
    };
    let into_ghost = merge(&ghost, &desk);
    assert_eq!(f.impact(&ghost, DataClass::Internal).start.id, ghost);
    undo_merge(
        &f.database,
        f.workspace,
        &into_ghost.id,
        "silviu",
        event(),
        NOW,
    )
    .expect("undone");
    assert_eq!(
        impact_refusal(&f, &ghost, DataClass::Internal),
        known_only_from_proposals("APPLICATION")
    );
    merge(&desk, &ghost);
    assert_eq!(f.impact(&ghost, DataClass::Internal).start.id, desk);

    // A CONFIRMED relation whose other end only CONFIDENTIAL documents name: an INTERNAL
    // reader does not see it, so to that reader the PROCESS is known only from a proposal, and
    // is told exactly that; a CONFIDENTIAL reader starts from it.
    let proposal = f.proposed(
        run,
        "SUPPORTS",
        portal,
        ("PROCESS", "Payroll desk"),
        "notes-v1",
        5,
    );
    let payroll_desk = f.id("PROCESS", "Payroll desk");
    correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: proposal,
            id: EntityRelationId::new(&mut SystemIds),
            kind: "SUPPORTS".to_string(),
            from: f.id("APPLICATION", "Payroll Hub"),
            to: payroll_desk.clone(),
            by: "silviu".to_string(),
            removals: Vec::new(),
            newer_versions: Vec::new(),
        },
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(
        impact_refusal(&f, &payroll_desk, DataClass::Internal),
        known_only_from_proposals("PROCESS")
    );
    assert_eq!(
        f.impact(&payroll_desk, DataClass::Confidential).start.id,
        payroll_desk
    );
}

#[test]
fn q25_impact_marks_a_relation_whose_source_changed() {
    let f = halvren("impact-look");
    let app01 = f.id("SERVER", "HFX-APP01");
    add_version(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(1_000),
    );
    let app01_named = ("SERVER", "HFX-APP01");
    f.imported(
        "SUPPLIED_BY",
        app01_named,
        ("SUPPLIER", "Nordvik Hosting"),
        "servers-v2",
        2,
        at(2_000),
    );
    f.imported(
        "MANAGED_BY",
        app01_named,
        ("PERSON", "Tomas Brekke"),
        "servers-v2",
        2,
        at(2_000),
    );
    let named = named_impact(&f, &f.impact(&app01, DataClass::Confidential));
    assert_eq!(
        named.looks,
        set(&["COVERED_BY HFX-APP01 -> Hosting agreement"])
    );
    assert!(
        named.listed.contains("Hosting agreement"),
        "it stays in the chain, marked"
    );
}

#[test]
fn q25_impact_is_computed_within_the_readers_class() {
    let f = halvren("impact-class");
    let identity = f.id("APPLICATION", "Identity Directory");
    let confidential = named_impact(&f, &f.impact(&identity, DataClass::Confidential));
    assert_eq!(
        confidential.affected,
        set(&["Customer Portal", "Order intake", "Dispatch", "Operations"])
    );
    assert_eq!(confidential.steps, 4);
    let internal_impact = f.impact(&identity, DataClass::Internal);
    let internal = named_impact(&f, &internal_impact);
    assert!(
        internal.affected.is_empty(),
        "the contract's dependency is not read"
    );
    assert_eq!(internal.listed, set(&["Lena Okafor"]));
    assert!(internal.gaps.is_empty());
    for r in internal_impact
        .relations
        .iter()
        .chain(&internal_impact.inferred_apart)
    {
        assert!(r.relation.data_class <= DataClass::Internal);
    }
    let db01 = f.id("SERVER", "HFX-DB01");
    let internal = named_impact(&f, &f.impact(&db01, DataClass::Internal));
    assert_eq!(
        internal.affected,
        set(&["Identity Directory"]),
        "not Payroll Hub"
    );
    let confidential = named_impact(&f, &f.impact(&db01, DataClass::Confidential));
    assert!(confidential.affected.contains("Payroll Hub"));
    // A start the reader may not see is none; another workspace's too.
    let payroll = f.id("APPLICATION", "Payroll Hub");
    assert!(
        knowledge_impact(&f.reader(), f.workspace, &payroll, DataClass::Internal)
            .expect("read")
            .is_none()
    );
    let theirs = f.entity_in(f.other, "SERVER", "HFX-ZZ01", "theirs-v1", 3);
    assert!(
        knowledge_impact(&f.reader(), f.workspace, &theirs, DataClass::Confidential)
            .expect("read")
            .is_none()
    );
}

#[test]
fn q26_an_impact_too_large_to_answer_is_refused() {
    let f = fixture("too-large");
    for n in 0..IMPACT_ENTITIES_MAX {
        f.imported(
            "RUNS_ON",
            ("APPLICATION", &format!("App {n:03}")),
            ("SERVER", "HFX-BIG01"),
            "apps-v1",
            2 + n as u32,
            NOW,
        );
    }
    let server = f.id("SERVER", "HFX-BIG01");
    let refused = knowledge_impact(&f.reader(), f.workspace, &server, DataClass::Confidential);
    assert!(
        matches!(&refused, Err(LedgerError::InvalidOperation(reason))
            if reason.contains(&IMPACT_ENTITIES_MAX.to_string())),
        "{refused:?}"
    );
    // One fewer fits.
    let g = fixture("fits");
    for n in 0..IMPACT_ENTITIES_MAX - 1 {
        g.imported(
            "RUNS_ON",
            ("APPLICATION", &format!("App {n:03}")),
            ("SERVER", "HFX-BIG01"),
            "apps-v1",
            2 + n as u32,
            NOW,
        );
    }
    let server = g.id("SERVER", "HFX-BIG01");
    assert_eq!(
        g.impact(&server, DataClass::Confidential).affected.len(),
        IMPACT_ENTITIES_MAX - 1
    );
}

/// Independent review of T8.8, finding 3: a chain whose gaps are more than an answer's check
/// accepts ([`IMPACT_GAPS_MAX`]) is refused as too large, so Core never computes an answer the
/// check refuses when copied exactly. A schema that expects three relations of an application:
/// 133 applications on one server lack 399, the server its manager, 400 in all; 134 lack 403.
#[test]
fn q26_an_impact_with_more_gaps_than_an_answer_holds_is_refused() {
    let mut schema: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("schema");
    schema["version"] = json!(2);
    for kind in schema["entity_kinds"].as_array_mut().expect("kinds") {
        if kind["kind"] == "APPLICATION" {
            kind["expects"] = json!(["MANAGED_BY", "SUPPLIED_BY", "COVERED_BY"]);
        }
    }
    let gaps_of = |name: &str, applications: usize| {
        let f = fixture(name);
        let added =
            add_knowledge_schema(&f.database, f.workspace, &schema.to_string(), event(), NOW)
                .expect("schema");
        enable_knowledge_schema(
            &f.database,
            f.workspace,
            &added.digest,
            "silviu",
            event(),
            NOW,
        )
        .expect("enabled");
        for n in 0..applications {
            f.imported(
                "RUNS_ON",
                ("APPLICATION", &format!("App {n:03}")),
                ("SERVER", "HFX-BIG01"),
                "apps-v1",
                2 + n as u32,
                NOW,
            );
        }
        let server = f.id("SERVER", "HFX-BIG01");
        knowledge_impact(&f.reader(), f.workspace, &server, DataClass::Confidential)
            .map(|chain| chain.expect("visible").gaps.len())
    };
    assert_eq!(gaps_of("gaps-fit", 133).expect("fits"), IMPACT_GAPS_MAX);
    let refused = gaps_of("gaps-over", 134);
    assert!(
        matches!(&refused, Err(LedgerError::InvalidOperation(reason))
            if reason.contains(&format!("{IMPACT_GAPS_MAX} gaps"))),
        "{refused:?}"
    );
}

#[test]
fn q25_impact_needs_an_enabled_schema() {
    let dir = new_dir("no-schema");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let refused = knowledge_impact(
        &database.reader().expect("reader"),
        workspace,
        "no-such-entity",
        DataClass::Confidential,
    );
    assert!(
        matches!(&refused, Err(LedgerError::InvalidOperation(reason)) if reason.contains("schema")),
        "{refused:?}"
    );
}

/// The kinds of W5's schema with the pairs each relation kind joins.
const GENERATED: [(&str, &str, &str, u32); 13] = [
    // (kind, from kind, to kind, weight out of 100)
    ("RUNS_ON", "APPLICATION", "SERVER", 8),
    ("DEPENDS_ON", "APPLICATION", "APPLICATION", 10),
    ("DEPENDS_ON", "PROCESS", "PROCESS", 10),
    ("SUPPORTS", "APPLICATION", "PROCESS", 14),
    ("OWNED_BY", "PROCESS", "DEPARTMENT", 4),
    ("SUPPLIED_BY", "SERVER", "SUPPLIER", 2),
    ("SUPPLIED_BY", "APPLICATION", "SUPPLIER", 6),
    ("COVERED_BY", "SERVER", "CONTRACT", 2),
    ("COVERED_BY", "APPLICATION", "CONTRACT", 6),
    ("MANAGED_BY", "SERVER", "PERSON", 3),
    ("MANAGED_BY", "APPLICATION", "PERSON", 7),
    ("CONTRACT_WITH", "CONTRACT", "SUPPLIER", 4),
    ("MEMBER_OF", "PERSON", "DEPARTMENT", 24),
];

/// ADR-020's target (ADR-035, 7): 3 steps from an entity of a generated company of 10,000
/// entities and 50,000 relations in at most 200 ms, from a server, an application, a process
/// and a department, with no filter and with the kinds and tiers an impact question asks for.
/// Every relation rests on a row; one in ten is INFERRED, one in five CONFIRMED, one in seven
/// CONFIDENTIAL; 50 suppliers are merged into others.
#[test]
fn t88_three_steps_on_ten_thousand_entities_take_at_most_200_ms() {
    let f = fixture("timing");
    let generated = Instant::now();
    let workspace = f.workspace.to_string();
    let digest: String = f
        .reader()
        .query_row(
            "SELECT digest FROM knowledge_schemas WHERE workspace_id = ?1 AND enabled = 1",
            params![workspace],
            |r| r.get(0),
        )
        .expect("schema");
    let kinds = [
        ("SERVER", 500),
        ("APPLICATION", 2_000),
        ("PROCESS", 2_000),
        ("DEPARTMENT", 100),
        ("SUPPLIER", 400),
        ("CONTRACT", 1_000),
        ("PERSON", 4_000),
    ];
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let mut relations: u32 = 0;
    let proposer = f.internal_run.to_string();
    {
        let mut connection = Connection::open(&f.path).expect("raw");
        let tx = connection.transaction().expect("transaction");
        for document in 0..100 {
            let class = if document % 7 == 0 {
                "CONFIDENTIAL"
            } else {
                "INTERNAL"
            };
            tx.execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, 1, ?4, 'text/csv', 10, 0, ?5, ?6)",
                params![
                    format!("gen-{document:03}"),
                    workspace,
                    format!("file:gen-{document:03}.csv"),
                    vec![7u8; 32],
                    NOW.unix_millis(),
                    class
                ],
            )
            .expect("source");
        }
        let mut by_kind: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut n = 0;
        for (kind, count) in kinds {
            for i in 0..count {
                let id = format!("ent-{n:05}");
                let name = format!("{kind} {i:05}");
                tx.execute(
                    "INSERT INTO entities (id, workspace_id, kind, normalized_name, schema_digest,
                                           created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        id,
                        workspace,
                        kind,
                        name.to_lowercase(),
                        digest,
                        NOW.unix_millis()
                    ],
                )
                .expect("entity");
                // Every name from an INTERNAL table, so every entity is visible to the run.
                tx.execute(
                    "INSERT INTO entity_names (id, entity_id, name, tier, data_class, source_id,
                                               source_row, passage, proposed_by_run, tainted,
                                               created_at)
                     VALUES (?1, ?2, ?3, 'SOURCE', 'INTERNAL', 'gen-001', ?4, NULL, NULL, 0, ?5)",
                    params![format!("name-{n:05}"), id, name, 2 + i, NOW.unix_millis()],
                )
                .expect("name");
                by_kind.entry(kind).or_default().push(id);
                n += 1;
            }
        }
        let mut seen = BTreeSet::new();
        let total: u32 = GENERATED.iter().map(|(_, _, _, weight)| weight).sum();
        while relations < 50_000 {
            let mut pick = next(u64::from(total)) as u32;
            let (kind, from_kind, to_kind, _) = *GENERATED
                .iter()
                .find(|(_, _, _, weight)| {
                    if pick < *weight {
                        true
                    } else {
                        pick -= weight;
                        false
                    }
                })
                .expect("a kind");
            let froms = &by_kind[from_kind];
            let tos = &by_kind[to_kind];
            let from = &froms[next(froms.len() as u64) as usize];
            let to = &tos[next(tos.len() as u64) as usize];
            if from == to || !seen.insert((kind, from.clone(), to.clone())) {
                continue;
            }
            let tier = match next(10) {
                0 => "INFERRED",
                1 | 2 => "CONFIRMED",
                _ => "SOURCE",
            };
            let document = next(100);
            let class = if document % 7 == 0 {
                "CONFIDENTIAL"
            } else {
                "INTERNAL"
            };
            let id = format!("rel-{relations:05}");
            let run = (tier == "INFERRED").then_some(proposer.as_str());
            tx.execute(
                "INSERT INTO entity_relations (id, relation_id, version, workspace_id, kind,
                                               from_entity, to_entity, tier, status, data_class,
                                               schema_digest, proposed_by_run, proposal_key,
                                               tainted, by_person, decided_by, decided_at,
                                               supersedes, created_at)
                 VALUES (?1, ?1, 1, ?2, ?3, ?4, ?5, ?6, 'CURRENT', ?7, ?8, ?9, NULL, 0, 0,
                         ?10, ?11, NULL, ?12)",
                params![
                    id,
                    workspace,
                    kind,
                    from,
                    to,
                    tier,
                    class,
                    digest,
                    run,
                    (tier != "INFERRED").then_some("silviu"),
                    (tier != "INFERRED").then_some(NOW.unix_millis()),
                    NOW.unix_millis() + i64::from(relations)
                ],
            )
            .expect("relation");
            tx.execute(
                "INSERT INTO entity_relation_sources (relation_version, source_id, source_row,
                                                      passage)
                 VALUES (?1, ?2, ?3, NULL)",
                params![id, format!("gen-{document:03}"), 2 + relations % 1_000],
            )
            .expect("its row");
            relations += 1;
        }
        // 50 suppliers merged into others: read through as the one kept.
        let suppliers = &by_kind["SUPPLIER"];
        for m in 0..50 {
            tx.execute(
                "INSERT INTO entity_merges (id, workspace_id, kept, merged, merged_by, merged_at)
                 VALUES (?1, ?2, ?3, ?4, 'silviu', ?5)",
                params![
                    format!("merge-{m:02}"),
                    workspace,
                    suppliers[2 * m],
                    suppliers[2 * m + 1],
                    NOW.unix_millis()
                ],
            )
            .expect("merge");
        }
        tx.commit().expect("commit");
    }
    eprintln!(
        "generated {relations} relations in {:?}",
        generated.elapsed()
    );
    let reader = f.reader();
    let count: i64 = reader
        .query_row(
            "SELECT COUNT(*) FROM entities WHERE workspace_id = ?1",
            params![workspace],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(count, 10_000);
    let dependencies = ["RUNS_ON", "DEPENDS_ON", "SUPPORTS", "OWNED_BY"];
    let chain_tiers = [Tier::Source, Tier::Confirmed];
    // Ids by kind: servers 0 to 499, applications to 2,499, processes to 4,499, departments to
    // 4,599, suppliers to 4,999, contracts to 5,999, people to 9,999.
    let questions: [(&str, &[&str], &[Tier], DataClass); 7] = [
        ("ent-00007", &[], &[], DataClass::Confidential),
        ("ent-00007", &["RUNS_ON"], &[], DataClass::Confidential),
        ("ent-00700", &[], &[], DataClass::Internal),
        (
            "ent-00700",
            &["DEPENDS_ON"],
            &chain_tiers,
            DataClass::Internal,
        ),
        (
            "ent-03000",
            &dependencies,
            &chain_tiers,
            DataClass::Internal,
        ),
        ("ent-04550", &[], &[], DataClass::Confidential),
        ("ent-06500", &["MANAGED_BY"], &[], DataClass::Internal),
    ];
    let mut three_deep = 0;
    for (start, kinds, tiers, ceiling) in questions {
        let query = NeighboursQuery {
            workspace: f.workspace,
            ceiling,
            start: start.to_string(),
            steps: 3,
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            tiers: tiers.to_vec(),
        };
        // The first read warms SQLite's page cache, as a run's first call does.
        knowledge_neighbours(&reader, &query).expect("warm");
        let took = Instant::now();
        let around = knowledge_neighbours(&reader, &query)
            .expect("neighbours")
            .expect("visible");
        let took = took.elapsed();
        let deepest = around.relations.iter().map(|n| n.steps).max().unwrap_or(0);
        eprintln!(
            "{start} kinds {kinds:?} tiers {tiers:?} {ceiling:?}: {took:?}, {} relations, {} steps deep, more {}",
            around.relations.len(),
            deepest,
            around.more
        );
        if deepest == 3 {
            three_deep += 1;
        }
        assert!(
            took <= Duration::from_millis(200),
            "3 steps from {start} took {took:?}"
        );
    }
    assert!(
        three_deep >= 2,
        "{three_deep} of the questions reached 3 steps"
    );

    // `graph.impact`'s chain (independent review of T8.8, note 8). ADR-020's target is
    // `graph.neighbours`'; none was set for a chain. Measured on this workspace (13 Dec 2026):
    // its random relations join almost everything, so a chain from a server, an application or
    // a process passes 200 entities and is refused, in at most about 0.55 s; a department's is
    // answered in about 20 ms. Above 1 s fails, as a guard against a slower reading of the
    // records (an `OR` of the two ends made 3 steps take 980 ms).
    let mut answered = 0;
    for start in [
        "ent-00007",
        "ent-00123",
        "ent-00700",
        "ent-01800",
        "ent-03000",
        "ent-04100",
        "ent-04300",
        "ent-04480",
        "ent-04520",
        "ent-04580",
    ] {
        for ceiling in [DataClass::Internal, DataClass::Confidential] {
            let _ = knowledge_impact(&reader, f.workspace, start, ceiling);
            let took = Instant::now();
            let chain = knowledge_impact(&reader, f.workspace, start, ceiling);
            let took = took.elapsed();
            match &chain {
                Ok(Some(chain)) => {
                    answered += 1;
                    eprintln!(
                        "impact from {start} {ceiling:?}: {took:?}, {} affected, {} steps, {} relations, {} apart, {} gaps",
                        chain.affected.len(),
                        chain.steps,
                        chain.relations.len(),
                        chain.inferred_apart.len(),
                        chain.gaps.len()
                    );
                }
                other => eprintln!("impact from {start} {ceiling:?}: {took:?}, {other:?}"),
            }
            assert!(
                took <= Duration::from_secs(1),
                "the chain from {start} took {took:?}"
            );
        }
    }
    assert!(answered >= 4, "{answered} chains answered");
}
