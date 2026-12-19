//! A run's proposals (M8 T8.6; ADR-035, 6 and 9; gate Q25): entities, relations and merges a
//! model proposes through `relation.propose`. Each rests on passages one of the run's own read
//! tools returned to it; every kind is in the enabled schema; a relation's ends exist or are
//! proposed in the same call. A proposal is INFERRED, never more, and tainted when its run read
//! untrusted content. A merge is only proposed: only the person merges. A call with one wrong
//! proposal records nothing and names each problem (Silviu, 12 Dec 2026). The same operation's
//! call sent again is the same proposal.
//!
//! The kinds here are W5's (`fixtures/w5/schema.json`): data, read from the schema the person
//! enabled. The core crates hold none of them (gate Q22).

use delego_domain::{
    AttemptId, Clock, DataClass, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId,
    OperationId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    At, AttemptResult, EntityMerge, EntityStatement, Fence, KnowledgeProposal, KnowledgeSource,
    LedgerError, NamedEntity, NewOperation, NewRun, OperationKind, PROPOSALS_MAX, ProposalOutcome,
    ProposedEntity, ProposedMerge, ProposedRelation, RelationStatement, Statement, StreamId, Tier,
    ToolIdentity, activate, add_knowledge_schema, begin_attempt, claim, create_run,
    create_workspace, enable_knowledge_schema, end_attempt, knowledge_entities,
    knowledge_relations, merge_entities, propose, propose_knowledge, state_entity, state_relation,
    stream_events, taint,
};
use delego_policy::{Basis, Decision, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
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

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

struct Fixture {
    database: Database,
    workspace: WorkspaceId,
    internal_run: RunId,
    confidential_run: RunId,
    fences: BTreeMap<RunId, Fence>,
    steps: AtomicUsize,
}

/// A workspace with W5's schema enabled and three documents, and two runs, claimed and active:
///
/// - `servers-v1`: `file:servers.csv` version 1, INTERNAL (a table: rows).
/// - `notes-v1`: `file:it-notes.md` version 1, INTERNAL (passages 0 to 5).
/// - `contract-v1`: `file:contract.md` version 1, CONFIDENTIAL (passages 0 to 5).
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "knowledge-propose-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    for (id, origin, class) in [
        ("servers-v1", "file:servers.csv", "INTERNAL"),
        ("notes-v1", "file:it-notes.md", "INTERNAL"),
        ("contract-v1", "file:contract.md", "CONFIDENTIAL"),
    ] {
        add_source(&database, workspace, id, origin, class);
    }
    let schema =
        add_knowledge_schema(&database, workspace, W5_SCHEMA, event(), NOW).expect("schema");
    enable_knowledge_schema(&database, workspace, &schema.digest, "silviu", event(), NOW)
        .expect("enabled");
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
        workspace,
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
            goal: "Propose the relations the IT notes state".to_string(),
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

/// A document version with six passages, as retrieval stores them.
fn add_source(database: &Database, workspace: WorkspaceId, id: &str, origin: &str, class: &str) {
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
                 VALUES (?1, ?2, ?3, 1, ?4, 'text/plain', 10, 0, ?5, ?6)",
                params![
                    id,
                    workspace,
                    origin,
                    vec![7u8; 32],
                    NOW.unix_millis(),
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

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    /// One of `run`'s tool operations, `tool`, that succeeded with `receipt`.
    fn tool(&self, run: RunId, tool: &str, receipt: Value) {
        self.tool_in(
            self.fences[&run],
            tool,
            Some(AttemptResult::Succeeded { receipt }),
        );
    }

    /// A tool operation of the run `fence` holds, `tool`, that ended with `result`, or that is
    /// still being dispatched when `result` is `None`.
    fn tool_in(&self, fence: Fence, tool: &str, result: Option<AttemptResult>) {
        let step = format!("tool-{}", self.steps.fetch_add(1, Ordering::SeqCst));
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
                    id: tool.to_string(),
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
        let Some(result) = result else {
            return;
        };
        end_attempt(
            &self.database,
            fence,
            op,
            attempt.id.parse().expect("attempt"),
            result,
            event(),
            NOW,
        )
        .expect("ended");
    }

    /// `source.read` returned `run` passages `start` up to, not including, `next` of `source`.
    fn read(&self, run: RunId, source: &str, start: u32, next: u32) {
        self.tool(
            run,
            "source.read",
            json!({"source_id": source, "start": start, "next": next}),
        );
    }

    /// A SOURCE entity, from row `row` of `servers-v1`.
    fn imported_entity(&self, kind: &str, name: &str, row: u32) -> String {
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
                    sources: vec![KnowledgeSource {
                        source_id: "servers-v1".to_string(),
                        at: At::Row(row),
                    }],
                },
            },
            event(),
            NOW,
        )
        .expect("imported entity")
        .entity_id
    }

    fn propose(
        &self,
        run: RunId,
        key: &str,
        entities: Vec<ProposedEntity>,
        relations: Vec<ProposedRelation>,
        merges: Vec<ProposedMerge>,
    ) -> Result<ProposalOutcome, LedgerError> {
        propose_knowledge(
            &self.database,
            KnowledgeProposal {
                workspace: self.workspace,
                run,
                key: key.to_string(),
                entities,
                relations,
                merges,
            },
            SystemIds,
            NOW,
        )
    }

    /// The workspace stream's events, by kind.
    fn workspace_events(&self) -> Vec<String> {
        stream_events(&self.reader(), &StreamId::Workspace(self.workspace), 0)
            .expect("events")
            .into_iter()
            .map(|event| event.kind)
            .collect()
    }

    /// The relations an INTERNAL or CONFIDENTIAL run may see, as (kind, from name, to name, tier).
    fn relations(&self, ceiling: DataClass) -> BTreeSet<(String, String, String, Tier)> {
        let reader = self.reader();
        let names = names_of(&reader, self.workspace);
        knowledge_relations(&reader, self.workspace, ceiling, None)
            .expect("relations")
            .into_iter()
            .map(|r| (r.kind, names[&r.from].clone(), names[&r.to].clone(), r.tier))
            .collect()
    }
}

/// Each entity's first name, by its id.
fn names_of(reader: &Connection, workspace: WorkspaceId) -> BTreeMap<String, String> {
    knowledge_entities(reader, workspace, DataClass::Confidential)
        .expect("entities")
        .into_iter()
        .map(|e| (e.id, e.names[0].name.clone()))
        .collect()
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

fn merge(one: (&str, &str), other: (&str, &str), sources: Vec<KnowledgeSource>) -> ProposedMerge {
    ProposedMerge {
        one: named(one.0, one.1),
        other: named(other.0, other.1),
        sources,
    }
}

fn refused(result: Result<ProposalOutcome, LedgerError>, words: &[&str]) -> String {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            for word in words {
                assert!(reason.contains(word), "`{reason}` does not say `{word}`");
            }
            reason
        }
        other => panic!("expected a refusal saying {words:?}, got {other:?}"),
    }
}

/// The merge proposals recorded, as (status, data class, tainted, run).
fn merge_proposals(f: &Fixture) -> Vec<(String, String, bool, String)> {
    let reader = f.reader();
    let mut statement = reader
        .prepare(
            "SELECT status, data_class, tainted, proposed_by_run FROM merge_proposals
             ORDER BY created_at, id",
        )
        .expect("prepare");
    statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, i64>(2)? == 1,
                row.get(3)?,
            ))
        })
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

#[test]
fn q25_a_proposal_rests_only_on_passages_the_runs_read_tools_returned() {
    let f = fixture("returned");
    let run = f.internal_run;
    // `source.read` returned passages 1 and 2; a search listed passage 4.
    f.read(run, "notes-v1", 1, 3);
    f.tool(
        run,
        "workspace.search",
        json!({"passages": [{"source_id": "notes-v1", "passage": 4}]}),
    );
    // Another tool's receipt naming passage 0 is not a read; nor is another run's read of 5.
    f.tool(
        run,
        "artifact.write",
        json!({"source_id": "notes-v1", "passages": [{"source_id": "notes-v1", "passage": 0}]}),
    );
    f.read(f.confidential_run, "notes-v1", 5, 6);
    let made = f
        .propose(
            run,
            "op-1",
            vec![
                entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
                entity("SERVER", "HFX-APP01", passage("notes-v1", 4)),
            ],
            vec![relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 2), passage("notes-v1", 4)],
            )],
            Vec::new(),
        )
        .expect("rests on passages it read");
    assert_eq!(made.relations.len(), 1);
    for (n, unread) in [0, 3, 5].into_iter().enumerate() {
        refused(
            f.propose(
                run,
                &format!("op-2:{n}"),
                Vec::new(),
                vec![relation(
                    "RUNS_ON",
                    ("APPLICATION", "FreightDesk"),
                    ("SERVER", "HFX-APP01"),
                    vec![passage("notes-v1", unread)],
                )],
                Vec::new(),
            ),
            &[&format!(
                "passage {unread} of `notes-v1` was not returned to this run by its read tools"
            )],
        );
    }
    // A name, and a merge, rest on read passages too.
    refused(
        f.propose(
            run,
            "op-3",
            vec![entity("SERVER", "HFX-APP02", passage("notes-v1", 0))],
            Vec::new(),
            Vec::new(),
        ),
        &["passage 0 of `notes-v1` was not returned"],
    );
    refused(
        f.propose(
            run,
            "op-4",
            vec![entity("SERVER", "HFX-APP02", passage("notes-v1", 1))],
            Vec::new(),
            vec![merge(
                ("SERVER", "HFX-APP01"),
                ("SERVER", "HFX-APP02"),
                vec![passage("notes-v1", 0)],
            )],
        ),
        &["passage 0 of `notes-v1` was not returned"],
    );
}

#[test]
fn q25_a_call_with_one_wrong_proposal_records_nothing_and_names_each_problem() {
    let f = fixture("whole");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let before = f.workspace_events();
    let reason = refused(
        f.propose(
            run,
            "op-1",
            vec![
                entity("APPLICATION", "FreightDesk", passage("notes-v1", 1)),
                entity("PLANET", "Mars", passage("notes-v1", 1)),
            ],
            vec![
                relation(
                    "RUNS_ON",
                    ("APPLICATION", "FreightDesk"),
                    ("SERVER", "HFX-APP01"),
                    vec![passage("notes-v1", 2)],
                ),
                relation(
                    "OWNS_A_BOAT",
                    ("APPLICATION", "FreightDesk"),
                    ("APPLICATION", "FreightDesk"),
                    vec![passage("notes-v1", 2)],
                ),
            ],
            vec![merge(
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 3)],
            )],
        ),
        &[
            "nothing was recorded",
            "entity 2",
            "`PLANET` is not an entity kind of the enabled schema",
            "relation 1",
            "no entity `HFX-APP01` of kind SERVER",
            "relation 2",
            "`OWNS_A_BOAT` is not a relation kind of the enabled schema",
            "merge 1",
        ],
    );
    assert!(!reason.contains("entity 1:"), "{reason}");
    // Nothing of it was recorded: not even the entity that was right.
    assert_eq!(f.workspace_events(), before);
    assert!(
        knowledge_entities(&f.reader(), f.workspace, DataClass::Confidential)
            .expect("entities")
            .is_empty()
    );
    // At least one proposal, at most PROPOSALS_MAX.
    refused(
        f.propose(run, "op-2", Vec::new(), Vec::new(), Vec::new()),
        &["at least one"],
    );
    let many = (0..=PROPOSALS_MAX)
        .map(|n| entity("SERVER", &format!("HFX-APP{n:02}"), passage("notes-v1", 1)))
        .collect();
    refused(
        f.propose(run, "op-3", many, Vec::new(), Vec::new()),
        &[&format!("at most {PROPOSALS_MAX}")],
    );
}

#[test]
fn q25_a_relations_ends_exist_or_are_proposed_in_the_same_call() {
    let f = fixture("ends");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    f.read(f.confidential_run, "contract-v1", 0, 6);
    // Neither end exists, nor is proposed: refused.
    refused(
        f.propose(
            run,
            "op-1",
            Vec::new(),
            vec![relation(
                "RUNS_ON",
                ("APPLICATION", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 1)],
            )],
            Vec::new(),
        ),
        &[
            "no entity `FreightDesk` of kind APPLICATION",
            "propose it in the same call",
        ],
    );
    // One end imported, named as written in another case and spacing; the other proposed now.
    f.imported_entity("SERVER", "HFX-APP01", 2);
    f.propose(
        run,
        "op-2",
        vec![entity("APPLICATION", "FreightDesk", passage("notes-v1", 1))],
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", " hfx-app01 "),
            vec![passage("notes-v1", 1)],
        )],
        Vec::new(),
    )
    .expect("an existing end and one proposed now");
    assert!(f.relations(DataClass::Internal).contains(&(
        "RUNS_ON".to_string(),
        "FreightDesk".to_string(),
        "HFX-APP01".to_string(),
        Tier::Inferred
    )));
    // An entity only the CONFIDENTIAL contract names is no end for an INTERNAL run.
    f.propose(
        f.confidential_run,
        "op-3",
        vec![entity(
            "CONTRACT",
            "Orion Support",
            passage("contract-v1", 0),
        )],
        Vec::new(),
        Vec::new(),
    )
    .expect("the CONFIDENTIAL run's name");
    refused(
        f.propose(
            run,
            "op-4",
            Vec::new(),
            vec![relation(
                "COVERED_BY",
                ("SERVER", "HFX-APP01"),
                ("CONTRACT", "Orion Support"),
                vec![passage("notes-v1", 2)],
            )],
            Vec::new(),
        ),
        &["no entity `Orion Support` of kind CONTRACT"],
    );
    // A kind the schema does not join is refused.
    refused(
        f.propose(
            run,
            "op-5",
            Vec::new(),
            vec![relation(
                "RUNS_ON",
                ("SERVER", "HFX-APP01"),
                ("APPLICATION", "FreightDesk"),
                vec![passage("notes-v1", 2)],
            )],
            Vec::new(),
        ),
        &["RUNS_ON does not join SERVER to APPLICATION"],
    );
}

#[test]
fn q25_proposals_are_inferred_and_tainted_when_their_run_read_untrusted_content() {
    let f = fixture("tainted");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    f.imported_entity("SUPPLIER", "Nordvik Hosting", 2);
    let clean = f
        .propose(
            run,
            "op-1",
            vec![entity("SERVER", "HFX-APP01", passage("notes-v1", 1))],
            vec![relation(
                "SUPPLIED_BY",
                ("SERVER", "HFX-APP01"),
                ("SUPPLIER", "Nordvik Hosting"),
                vec![passage("notes-v1", 1)],
            )],
            Vec::new(),
        )
        .expect("clean");
    taint(&f.database, f.fences[&run], "a tool result", event(), NOW).expect("taint");
    f.propose(
        run,
        "op-2",
        vec![
            entity("SERVER", "HFX-APP02", passage("notes-v1", 2)),
            entity("SUPPLIER", "Nordvik Hosting Ltd.", passage("notes-v1", 2)),
        ],
        vec![relation(
            "SUPPLIED_BY",
            ("SERVER", "HFX-APP02"),
            ("SUPPLIER", "Nordvik Hosting Ltd."),
            vec![passage("notes-v1", 2)],
        )],
        vec![merge(
            ("SUPPLIER", "Nordvik Hosting"),
            ("SUPPLIER", "Nordvik Hosting Ltd."),
            vec![passage("notes-v1", 2)],
        )],
    )
    .expect("tainted");
    let reader = f.reader();
    let relations =
        knowledge_relations(&reader, f.workspace, DataClass::Internal, None).expect("relations");
    assert_eq!(relations.len(), 2);
    for record in &relations {
        assert_eq!(record.tier, Tier::Inferred);
        assert_eq!(
            record.tainted,
            record.id != clean.relations[0],
            "{record:?}"
        );
    }
    for e in knowledge_entities(&reader, f.workspace, DataClass::Internal).expect("entities") {
        for name in &e.names {
            for statement in &name.statements {
                let proposed_after_taint = name.name.contains("02") || name.name.ends_with("Ltd.");
                if statement.tier == Tier::Inferred {
                    assert_eq!(statement.tainted, proposed_after_taint, "{name:?}");
                }
            }
        }
    }
    assert_eq!(
        merge_proposals(&f),
        vec![(
            "PROPOSED".to_string(),
            "INTERNAL".to_string(),
            true,
            run.to_string()
        )]
    );
}

#[test]
fn q25_the_same_operation_sent_again_is_the_same_proposal() {
    let f = fixture("again");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    f.read(f.confidential_run, "notes-v1", 0, 6);
    let call = |run: RunId| {
        f.propose(
            run,
            "op-1",
            vec![
                entity("SUPPLIER", "Nordvik Hosting", passage("notes-v1", 1)),
                entity("SUPPLIER", "Nordvik Hosting Ltd.", passage("notes-v1", 2)),
                entity("SERVER", "HFX-APP01", passage("notes-v1", 1)),
            ],
            vec![relation(
                "SUPPLIED_BY",
                ("SERVER", "HFX-APP01"),
                ("SUPPLIER", "Nordvik Hosting"),
                vec![passage("notes-v1", 1)],
            )],
            vec![merge(
                ("SUPPLIER", "Nordvik Hosting"),
                ("SUPPLIER", "Nordvik Hosting Ltd."),
                vec![passage("notes-v1", 2)],
            )],
        )
    };
    let first = call(run).expect("first");
    let events = f.workspace_events();
    let again = call(run).expect("again");
    assert_eq!(again, first);
    assert_eq!(f.workspace_events(), events, "nothing new");
    // Another run's operation never answers with this one's proposal: a merge's key, alone, too.
    refused(call(f.confidential_run), &["belongs to another run"]);
    refused(
        f.propose(
            f.confidential_run,
            "op-1",
            Vec::new(),
            Vec::new(),
            vec![merge(
                ("SUPPLIER", "Nordvik Hosting"),
                ("SUPPLIER", "Nordvik Hosting Ltd."),
                vec![passage("notes-v1", 2)],
            )],
        ),
        &["merge 1: this proposal key belongs to another run"],
    );
    assert_eq!(f.workspace_events(), events);
}

#[test]
fn q25_a_merge_is_only_proposed() {
    let f = fixture("merge");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let kept = f.imported_entity("SUPPLIER", "Nordvik Hosting", 2);
    let made = f
        .propose(
            run,
            "op-1",
            vec![entity(
                "SUPPLIER",
                "Nordvik Hosting Ltd.",
                passage("notes-v1", 3),
            )],
            Vec::new(),
            vec![merge(
                ("SUPPLIER", "Nordvik Hosting"),
                ("SUPPLIER", "Nordvik Hosting Ltd."),
                vec![passage("notes-v1", 3)],
            )],
        )
        .expect("proposed");
    assert_eq!(made.merges.len(), 1);
    assert_eq!(merge_proposals(&f)[0].0, "PROPOSED");
    // Nothing is merged: two entities, no merge recorded.
    let reader = f.reader();
    let merged: i64 = reader
        .query_row("SELECT count(*) FROM entity_merges", [], |row| row.get(0))
        .expect("count");
    assert_eq!(merged, 0);
    let entities = knowledge_entities(&reader, f.workspace, DataClass::Internal).expect("entities");
    assert_eq!(entities.len(), 2);
    assert!(entities.iter().all(|e| e.merged.is_empty()));
    assert!(entities.iter().any(|e| e.id == kept));
    assert!(
        f.workspace_events()
            .contains(&"knowledge.merge_proposed".to_string())
    );
    // One entity named twice, two kinds, and an entity that does not exist are refused.
    for (n, (one, other, words)) in [
        (
            ("SUPPLIER", "Nordvik Hosting"),
            ("SUPPLIER", "nordvik  hosting"),
            "already one entity",
        ),
        (
            ("SUPPLIER", "Nordvik Hosting"),
            ("SERVER", "HFX-APP01"),
            "no entity `HFX-APP01` of kind SERVER",
        ),
        (
            ("SUPPLIER", "Nordvik Hosting"),
            ("SUPPLIER", "Baltic Cloud"),
            "no entity `Baltic Cloud` of kind SUPPLIER",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        refused(
            f.propose(
                run,
                &format!("op-2:{n}"),
                Vec::new(),
                Vec::new(),
                vec![merge(one, other, vec![passage("notes-v1", 3)])],
            ),
            &[words],
        );
    }
    f.imported_entity("SERVER", "HFX-APP01", 3);
    refused(
        f.propose(
            run,
            "op-3",
            Vec::new(),
            Vec::new(),
            vec![merge(
                ("SUPPLIER", "Nordvik Hosting"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 3)],
            )],
        ),
        &["a merge joins two entities of one kind"],
    );
}

#[test]
fn q25_a_proposal_that_repeats_a_known_relation_stays_a_proposal() {
    let f = fixture("known");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let app = f.imported_entity("APPLICATION", "FreightDesk", 2);
    let server = f.imported_entity("SERVER", "HFX-APP01", 2);
    state_relation(
        &f.database,
        RelationStatement {
            workspace: f.workspace,
            id: EntityRelationId::new(&mut SystemIds),
            kind: "RUNS_ON".to_string(),
            from: app,
            to: server,
            statement: Statement::Imported {
                by: "silviu".to_string(),
                sources: vec![KnowledgeSource {
                    source_id: "servers-v1".to_string(),
                    at: At::Row(2),
                }],
            },
            key: None,
        },
        event(),
        NOW,
    )
    .expect("imported relation");
    f.propose(
        run,
        "op-1",
        Vec::new(),
        vec![relation(
            "RUNS_ON",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", "HFX-APP01"),
            vec![passage("notes-v1", 1)],
        )],
        Vec::new(),
    )
    .expect("proposed");
    let runs_on: Vec<Tier> = f
        .relations(DataClass::Internal)
        .into_iter()
        .filter(|(kind, ..)| kind == "RUNS_ON")
        .map(|(.., tier)| tier)
        .collect();
    assert_eq!(runs_on, vec![Tier::Source, Tier::Inferred]);
}

#[test]
fn q25_a_name_two_runs_of_two_classes_propose_from_one_passage_is_each_runs() {
    let f = fixture("two-runs");
    f.read(f.confidential_run, "notes-v1", 0, 6);
    f.read(f.internal_run, "notes-v1", 0, 6);
    // The CONFIDENTIAL run first: its statement of the name is CONFIDENTIAL, as its run.
    f.propose(
        f.confidential_run,
        "op-1",
        vec![entity("SERVER", "HFX-APP09", passage("notes-v1", 2))],
        Vec::new(),
        Vec::new(),
    )
    .expect("confidential run");
    assert!(
        knowledge_entities(&f.reader(), f.workspace, DataClass::Internal)
            .expect("entities")
            .is_empty()
    );
    // The INTERNAL run's own statement of it, from the same passage, is its own, and INTERNAL:
    // the run sees the entity it proposed, and may name it as an end in the same call.
    f.propose(
        f.internal_run,
        "op-2",
        vec![
            entity("SERVER", "HFX-APP09", passage("notes-v1", 2)),
            entity("PERSON", "Milan Dorsey", passage("notes-v1", 2)),
        ],
        vec![relation(
            "MANAGED_BY",
            ("SERVER", "HFX-APP09"),
            ("PERSON", "Milan Dorsey"),
            vec![passage("notes-v1", 2)],
        )],
        Vec::new(),
    )
    .expect("internal run");
    let seen = knowledge_entities(&f.reader(), f.workspace, DataClass::Internal).expect("seen");
    assert_eq!(seen.len(), 2);
    let server = seen
        .iter()
        .find(|e| e.kind == "SERVER")
        .expect("the server");
    assert_eq!(server.names[0].data_class, DataClass::Internal);
}

/// A call whose proposals are each right, on passages the run read: two servers, a contract, a
/// relation and a merge.
fn a_whole_call(f: &Fixture, run: RunId, key: &str) -> Result<ProposalOutcome, LedgerError> {
    f.propose(
        run,
        key,
        vec![
            entity("SERVER", "HFX-APP01", passage("notes-v1", 1)),
            entity("SERVER", "HFX-APP02", passage("notes-v1", 2)),
            entity("CONTRACT", "HOST-2024-11", passage("notes-v1", 1)),
        ],
        vec![relation(
            "COVERED_BY",
            ("SERVER", "HFX-APP01"),
            ("CONTRACT", "HOST-2024-11"),
            vec![passage("notes-v1", 1)],
        )],
        vec![merge(
            ("SERVER", "HFX-APP01"),
            ("SERVER", "HFX-APP02"),
            vec![passage("notes-v1", 2)],
        )],
    )
}

/// Independent review of T8.6, finding 7: a read that failed, that is UNKNOWN, or that is still
/// being dispatched returned nothing; only a read that succeeded did.
#[test]
fn q25_a_read_that_failed_or_is_unknown_or_unfinished_returned_nothing() {
    let f = fixture("unfinished-reads");
    let run = f.internal_run;
    let fence = f.fences[&run];
    f.tool_in(
        fence,
        "source.read",
        Some(AttemptResult::Failed {
            error_class: "definite".to_string(),
            reason: Some("no such source in this run's scope".to_string()),
        }),
    );
    f.tool_in(
        fence,
        "source.read",
        Some(AttemptResult::Unknown {
            error_class: "ambiguous".to_string(),
        }),
    );
    f.tool_in(fence, "workspace.search", None);
    let before = f.workspace_events().len();
    refused(
        f.propose(
            run,
            "op-1",
            vec![entity("SERVER", "HFX-APP01", passage("notes-v1", 1))],
            Vec::new(),
            Vec::new(),
        ),
        &["passage 1 of `notes-v1` was not returned to this run by its read tools"],
    );
    assert_eq!(f.workspace_events().len(), before);
    // Once a read of it succeeds, the same proposal is accepted.
    f.read(run, "notes-v1", 1, 2);
    f.propose(
        run,
        "op-2",
        vec![entity("SERVER", "HFX-APP01", passage("notes-v1", 1))],
        Vec::new(),
        Vec::new(),
    )
    .expect("rests on a read that succeeded");
}

/// Independent review of T8.6, finding 7: a SECRET run, and a run of another workspace, propose
/// nothing, even on passages they were returned.
#[test]
fn q25_a_secret_run_or_a_run_of_another_workspace_proposes_nothing() {
    let f = fixture("secret-and-foreign");
    let secret = new_run(&f.database, f.workspace, "SECRET");
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&f.database, other, "other", event(), NOW).expect("workspace");
    let foreign = new_run(&f.database, other, "INTERNAL");
    let before = f.workspace_events().len();
    for (fence, words) in [
        (secret, "a SECRET run's proposal is never knowledge"),
        (foreign, "the run belongs to another workspace"),
    ] {
        f.tool_in(
            fence,
            "source.read",
            Some(AttemptResult::Succeeded {
                receipt: json!({"source_id": "notes-v1", "start": 0, "next": 6}),
            }),
        );
        refused(a_whole_call(&f, fence.run, "op-1"), &[words]);
    }
    assert_eq!(f.workspace_events().len(), before, "nothing was recorded");
    assert!(merge_proposals(&f).is_empty());
    assert!(f.relations(DataClass::Confidential).is_empty());
}

/// W5's schema without its contracts: a newer version the person may enable.
fn schema_without_contracts() -> String {
    let mut schema: Value = serde_json::from_str(W5_SCHEMA).expect("schema");
    schema["version"] = json!(2);
    let kinds = schema["entity_kinds"].as_array_mut().expect("entity kinds");
    kinds.retain(|kind| kind["kind"] != "CONTRACT");
    let relations = schema["relation_kinds"]
        .as_array_mut()
        .expect("relation kinds");
    relations.retain(|kind| {
        !kind["ends"]
            .as_array()
            .expect("ends")
            .iter()
            .flat_map(|ends| ends.as_array().expect("pair").iter())
            .any(|end| end == "CONTRACT")
    });
    let kept: Vec<Value> = relations.iter().map(|kind| kind["kind"].clone()).collect();
    for kind in schema["entity_kinds"].as_array_mut().expect("entity kinds") {
        kind["expects"]
            .as_array_mut()
            .expect("expects")
            .retain(|expected| kept.contains(expected));
    }
    schema.to_string()
}

/// Independent review of T8.6, finding 2: the same call sent again, after the person enabled a
/// schema without one of its kinds, answers what it made and records nothing new; a new call is
/// checked against the schema enabled now.
#[test]
fn q25_the_same_call_sent_again_after_another_schema_is_enabled_answers_what_it_made() {
    let f = fixture("again-after-schema");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let made = a_whole_call(&f, run, "op-1").expect("made");
    assert_eq!(
        (made.entities, made.relations.len(), made.merges.len()),
        (3, 1, 1)
    );
    let schema = add_knowledge_schema(
        &f.database,
        f.workspace,
        &schema_without_contracts(),
        event(),
        NOW,
    )
    .expect("schema 2");
    enable_knowledge_schema(
        &f.database,
        f.workspace,
        &schema.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    let before = f.workspace_events().len();
    assert_eq!(a_whole_call(&f, run, "op-1").expect("sent again"), made);
    assert_eq!(f.workspace_events().len(), before, "nothing new");
    assert_eq!(merge_proposals(&f).len(), 1);
    // A new call is checked against the schema enabled now. Its names the run already stated
    // from the same passages are what they were (nothing new); its relation is refused.
    refused(
        a_whole_call(&f, run, "op-2"),
        &["relation 1: `COVERED_BY` is not a relation kind of the enabled schema"],
    );
    refused(
        f.propose(
            run,
            "op-3",
            vec![entity("CONTRACT", "HOST-2025-01", passage("notes-v1", 3))],
            Vec::new(),
            Vec::new(),
        ),
        &["entity 1: `CONTRACT` is not an entity kind of the enabled schema"],
    );
    assert_eq!(f.workspace_events().len(), before);
}

/// Independent review of T8.6, finding 3: the dispatcher keeps at most 500 characters of a
/// refusal, so a call with many problems names those that fit, each by its place, and counts
/// the rest.
#[test]
fn q25_a_refusal_names_the_problems_that_fit_and_counts_the_rest() {
    let f = fixture("many-problems");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let planets: Vec<ProposedEntity> = (1..=30)
        .map(|n| entity(&format!("PLANET-{n}"), "Kepler", passage("notes-v1", 1)))
        .collect();
    let reason = refused(
        f.propose(run, "op-1", planets, Vec::new(), Vec::new()),
        &["nothing was recorded: entity 1: `PLANET-1` is not an entity kind"],
    );
    assert!(
        reason.chars().count() <= 500,
        "{} characters",
        reason.chars().count()
    );
    let named = (1..=30)
        .filter(|n| reason.contains(&format!("entity {n}: `PLANET-{n}`")))
        .count();
    assert!(named >= 5, "{reason}");
    let left = 30 - named;
    assert!(
        reason.ends_with(&format!("; and {left} more, named once these are fixed")),
        "{reason}"
    );
    // A call with a few problems names each of them, with nothing counted.
    let reason = refused(
        f.propose(
            run,
            "op-2",
            (1..=3)
                .map(|n| entity(&format!("PLANET-{n}"), "Kepler", passage("notes-v1", 1)))
                .collect(),
            Vec::new(),
            Vec::new(),
        ),
        &["entity 1:", "entity 2:", "entity 3:"],
    );
    assert!(!reason.contains("more"), "{reason}");
}

/// M9 T9.1, notes 1 and 2 (gate Q25): a refusal of a kind names the schema's kinds, so that the
/// model can choose one: once for the entities' kinds and once for the relations', whole, also
/// when there are more problems than fit; an end's kind is refused like an entity's.
#[test]
fn q25_a_refused_kind_is_answered_with_the_schemas_kinds() {
    const ENTITIES: &str = "`PLANET-1` is not an entity kind of the enabled schema (entity \
                            kinds: SERVER, APPLICATION, PROCESS, DEPARTMENT, SUPPLIER, CONTRACT, PERSON)";
    const RELATIONS: &str = "`ORBITS` is not a relation kind of the enabled schema (\
                             relation kinds: RUNS_ON, DEPENDS_ON, SUPPORTS, OWNED_BY, SUPPLIED_BY, COVERED_BY, \
                             MANAGED_BY, HEADS, CONTRACT_WITH, MEMBER_OF)";
    let f = fixture("refused-kinds");
    let run = f.internal_run;
    f.read(run, "notes-v1", 0, 6);
    let planet = |n: usize| entity(&format!("PLANET-{n}"), "Kepler", passage("notes-v1", 1));
    let orbits = || {
        relation(
            "ORBITS",
            ("APPLICATION", "FreightDesk"),
            ("SERVER", "HFX-APP01"),
            vec![passage("notes-v1", 2)],
        )
    };
    assert_eq!(
        refused(
            f.propose(run, "op-1", vec![planet(1)], Vec::new(), Vec::new()),
            &[],
        ),
        format!("nothing was recorded: entity 1: {ENTITIES}")
    );
    assert_eq!(
        refused(
            f.propose(run, "op-2", Vec::new(), vec![orbits()], Vec::new()),
            &[],
        ),
        format!("nothing was recorded: relation 1: {RELATIONS}")
    );
    // Each list once, after the first problem of its kind; the later ones in fewer words.
    assert_eq!(
        refused(
            f.propose(
                run,
                "op-3",
                vec![planet(1), planet(2)],
                vec![orbits()],
                Vec::new(),
            ),
            &[],
        ),
        format!(
            "nothing was recorded: entity 1: {ENTITIES}; entity 2: `PLANET-2` is not an entity \
             kind; relation 1: {RELATIONS}"
        )
    );
    // An end of a kind the schema does not declare, in a relation and in a merge.
    let reason = refused(
        f.propose(
            run,
            "op-4",
            vec![entity("SERVER", "HFX-APP01", passage("notes-v1", 2))],
            vec![relation(
                "RUNS_ON",
                ("APP", "FreightDesk"),
                ("SERVER", "HFX-APP01"),
                vec![passage("notes-v1", 2)],
            )],
            vec![merge(
                ("HOST", "HFX-APP01"),
                ("HOST", "HFX-APP02"),
                vec![passage("notes-v1", 2)],
            )],
        ),
        &[
            "relation 1: `APP` is not an entity kind of the enabled schema (entity kinds: \
             SERVER, ",
            "PERSON); merge 1: `HOST` is not an entity kind; `HOST` is not an entity kind",
        ],
    );
    assert_eq!(reason.matches("(entity kinds").count(), 1, "{reason}");
    // The kinds are there also when the problem's own words are cut, and are never put into a
    // name the run wrote (independent review of T9.1, finding 6).
    let long = "n".repeat(150);
    let reason = refused(
        f.propose(
            run,
            "op-5",
            vec![entity(
                "PROCESS",
                "x is not a relation kind of the enabled schema",
                passage("notes-v1", 99),
            )],
            vec![relation(
                "RUNS_ON",
                ("APPLICATION", &long),
                (&"H".repeat(90), "HFX-APP01"),
                vec![passage("notes-v1", 2)],
            )],
            Vec::new(),
        ),
        &[
            "propose it in the same call; `HHH",
            "PROCESS, DEPARTMENT, SUPPLIER, CONTRACT, PERSON)",
        ],
    );
    assert_eq!(reason.matches("(entity kinds").count(), 1, "{reason}");
    assert!(!reason.contains("(relation kinds"), "{reason}");
    // More problems than fit: the kinds are still there, whole, and the rest is counted.
    for planets in [5, 6, 7, 8, 30] {
        let reason = refused(
            f.propose(
                run,
                &format!("op-many-{planets}"),
                (1..=planets).map(planet).collect(),
                vec![orbits()],
                Vec::new(),
            ),
            &[ENTITIES],
        );
        assert!(
            reason.chars().count() <= 480,
            "{planets}: {} characters: {reason}",
            reason.chars().count()
        );
    }
    assert!(
        f.workspace_events()
            .iter()
            .all(|event| !event.contains("proposed"))
    );
}

/// Independent review of T8.6, finding 1: a run learns nothing of a merge the person made between
/// entities it may not see. Two CONFIDENTIAL servers, merged by the person in one workspace and
/// not in another; an INTERNAL run names both from passages it read and proposes they are one.
/// Both calls are answered alike, and each records its proposal.
#[test]
fn q25_a_merge_proposal_answers_alike_whether_the_person_merged_entities_the_run_cannot_see() {
    let mut answers = Vec::new();
    for merged_by_the_person in [false, true] {
        let f = fixture(if merged_by_the_person {
            "hidden-merge"
        } else {
            "no-merge"
        });
        let confidential = f.confidential_run;
        f.read(confidential, "contract-v1", 0, 6);
        f.propose(
            confidential,
            "op-c",
            vec![
                entity("SERVER", "HFX-DB01", passage("contract-v1", 1)),
                entity("SERVER", "HFX-SQL01", passage("contract-v1", 2)),
            ],
            Vec::new(),
            Vec::new(),
        )
        .expect("confidential names");
        if merged_by_the_person {
            let ids: BTreeMap<String, String> =
                knowledge_entities(&f.reader(), f.workspace, DataClass::Confidential)
                    .expect("entities")
                    .into_iter()
                    .map(|e| (e.names[0].name.clone(), e.id))
                    .collect();
            merge_entities(
                &f.database,
                EntityMerge {
                    workspace: f.workspace,
                    id: EntityMergeId::new(&mut SystemIds),
                    kept: ids["HFX-DB01"].clone(),
                    merged: ids["HFX-SQL01"].clone(),
                    by: "silviu".to_string(),
                    proposal: None,
                },
                event(),
                NOW,
            )
            .expect("merged");
        }
        let run = f.internal_run;
        assert!(
            f.relations(DataClass::Internal).is_empty()
                && knowledge_entities(&f.reader(), f.workspace, DataClass::Internal)
                    .expect("entities")
                    .is_empty(),
            "the INTERNAL run sees nothing of them"
        );
        f.read(run, "notes-v1", 0, 6);
        let answer = f
            .propose(
                run,
                "op-i",
                vec![
                    entity("SERVER", "HFX-DB01", passage("notes-v1", 1)),
                    entity("SERVER", "HFX-SQL01", passage("notes-v1", 2)),
                ],
                Vec::new(),
                vec![merge(
                    ("SERVER", "HFX-DB01"),
                    ("SERVER", "HFX-SQL01"),
                    vec![passage("notes-v1", 3)],
                )],
            )
            .map(|made| (made.entities, made.relations.len(), made.merges.len()))
            .map_err(|error| error.to_string());
        answers.push(answer);
        let proposals = merge_proposals(&f);
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        assert_eq!(proposals[0].0, "PROPOSED");
        assert_eq!(proposals[0].1, "INTERNAL");
    }
    assert_eq!(answers[0], Ok((2, 0, 1)));
    assert_eq!(answers[0], answers[1]);
}
