//! The entity layer's records (M8 T8.4; ADR-035; gate Q25): entities, their names and the
//! relations between them, in three tiers. A relation is SOURCE only from an import the person
//! confirmed and CONFIRMED only from the person; a model's proposal is INFERRED, never more.
//! Every item rests on its sources and has their data class; nothing SECRET is ever stored or
//! read, and another workspace's items are never read. Every change is an event on the
//! workspace stream.
//!
//! The kinds here are W5's (`fixtures/w5/schema.json`): data, read from the schema the person
//! enabled. The core crates hold none of them (gate Q22).

use delego_domain::{
    AttemptId, Clock, DataClass, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId,
    OperationId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    At, AttemptResult, EntityMerge, EntityRelationRecord, EntityStatement, Fence, KnowledgeSource,
    LedgerError, NewOperation, NewRun, OperationKind, PersonDecision, RelationCorrection,
    RelationStatement, RelationStatus, Statement, StreamId, Tier, ToolIdentity, activate,
    add_knowledge_schema, begin_attempt, check_entity_name, claim, confirm_relations,
    correct_relation, create_run, create_workspace, enable_knowledge_schema, end_attempt,
    knowledge_entities, knowledge_entity, knowledge_relation_versions, knowledge_relations,
    knowledge_schemas, merge_entities, normalize_entity_name, parse_knowledge_schema, propose,
    reject_relation, state_entity, state_relation, stream_events, taint, undo_merge, verify_chain,
};
use delego_policy::{Basis, Decision, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::json;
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
    /// Another workspace, with its own document and run.
    other: WorkspaceId,
    internal_run: RunId,
    confidential_run: RunId,
    secret_run: RunId,
    other_run: RunId,
    /// Each run's fence: the runs are claimed and active, as a worker holds them.
    fences: BTreeMap<RunId, Fence>,
    steps: AtomicUsize,
}

impl Fixture {
    fn reader(&self) -> Connection {
        self.database.reader().expect("reader")
    }

    /// Records that `source.read` returned each passage of `sources` to `run`, as a run's own
    /// read tool does before it proposes (ADR-035, 6; M8 T8.6). Rows are left alone.
    fn read(&self, run: RunId, sources: &[KnowledgeSource]) {
        let fence = self.fences[&run];
        for source in sources {
            let At::Passage(passage) = source.at else {
                continue;
            };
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
                    receipt: json!({
                        "source_id": source.source_id,
                        "start": passage,
                        "next": passage + 1
                    }),
                },
                event(),
                NOW,
            )
            .expect("receipt");
        }
    }
}

/// A workspace with W5's schema enabled, its documents and three runs (INTERNAL, CONFIDENTIAL,
/// SECRET), and another workspace with one document and one run.
///
/// - `servers-v1`: `file:servers.csv` version 1, INTERNAL (a table: rows).
/// - `notes-v1`: `file:it-notes.md` version 1, INTERNAL (passages 0 to 3).
/// - `contract-v1`: `file:contract.md` version 1, CONFIDENTIAL (passages 0 to 3).
/// - `secret-v1`: `file:keys.md` version 1, SECRET.
/// - `other-v1`: the other workspace's `file:servers.csv` version 1, INTERNAL.
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "knowledge-{name}-{}-{}",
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
    let documents = [
        (workspace, "servers-v1", "file:servers.csv", "INTERNAL"),
        (workspace, "notes-v1", "file:it-notes.md", "INTERNAL"),
        (workspace, "contract-v1", "file:contract.md", "CONFIDENTIAL"),
        (workspace, "secret-v1", "file:keys.md", "SECRET"),
        (other, "other-v1", "file:servers.csv", "INTERNAL"),
    ];
    for (owner, id, origin, class) in documents {
        add_source(&database, owner, id, origin, 1, class, NOW);
    }
    let mut fences = BTreeMap::new();
    let mut run_of = |owner: WorkspaceId, class: &str| {
        let fence = new_run(&database, owner, class);
        fences.insert(fence.run, fence);
        fence.run
    };
    let internal_run = run_of(workspace, "INTERNAL");
    let confidential_run = run_of(workspace, "CONFIDENTIAL");
    let secret_run = run_of(workspace, "SECRET");
    let other_run = run_of(other, "INTERNAL");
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
        internal_run,
        confidential_run,
        secret_run,
        other_run,
        fences,
        steps: AtomicUsize::new(0),
    }
}

/// A run of `workspace` with data class `class`, claimed and active; its fence.
fn new_run(database: &Database, workspace: WorkspaceId, class: &str) -> Fence {
    let run = RunId::new(&mut SystemIds);
    create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run,
            owner: "silviu".to_string(),
            goal: "Which applications depend on which servers?".to_string(),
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

/// A document version with four passages, as retrieval stores them.
fn add_source(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    origin: &str,
    version: i64,
    class: &str,
    at: Timestamp,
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
                    at.unix_millis(),
                    class
                ],
            )?;
            for ordinal in 0..4 {
                tx.execute(
                    "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'text')",
                    params![id, ordinal],
                )?;
            }
            Ok(())
        })
        .expect("source");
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

fn imported(sources: Vec<KnowledgeSource>) -> Statement {
    Statement::Imported {
        by: "silviu".to_string(),
        sources,
    }
}

/// A proposal by `run` on `sources`, each of which the run's `source.read` returned to it first.
fn proposed(f: &Fixture, run: RunId, sources: Vec<KnowledgeSource>) -> Statement {
    f.read(run, &sources);
    Statement::Proposed { run, sources }
}

/// States an entity of `kind` named `name`, as `statement` (one source), and answers its id.
fn entity(
    f: &Fixture,
    workspace: WorkspaceId,
    kind: &str,
    name: &str,
    statement: Statement,
) -> String {
    state_entity(
        &f.database,
        EntityStatement {
            workspace,
            entity: EntityId::new(&mut SystemIds),
            name_id: EntityNameId::new(&mut SystemIds),
            kind: kind.to_string(),
            name: name.to_string(),
            statement,
        },
        event(),
        NOW,
    )
    .expect("entity")
    .entity_id
}

/// A server and an application named in rows 2 of `servers-v1` and `apps` (the same table here).
fn server_and_application(f: &Fixture) -> (String, String) {
    let server = entity(
        f,
        f.workspace,
        "SERVER",
        "HFX-APP01",
        imported(vec![row("servers-v1", 2)]),
    );
    let application = entity(
        f,
        f.workspace,
        "APPLICATION",
        "Route Planner",
        imported(vec![row("servers-v1", 3)]),
    );
    (server, application)
}

fn relation(
    f: &Fixture,
    kind: &str,
    from: &str,
    to: &str,
    statement: Statement,
    key: Option<&str>,
) -> Result<EntityRelationRecord, LedgerError> {
    state_relation(
        &f.database,
        RelationStatement {
            workspace: f.workspace,
            id: EntityRelationId::new(&mut SystemIds),
            kind: kind.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            statement,
            key: key.map(str::to_string),
        },
        event(),
        NOW,
    )
}

fn refused<T: std::fmt::Debug>(result: Result<T, LedgerError>, words: &str) {
    match result {
        Err(LedgerError::InvalidOperation(reason)) => {
            assert!(
                reason.contains(words),
                "refused for another reason: {reason}"
            )
        }
        other => panic!("expected a refusal containing `{words}`, got {other:?}"),
    }
}

fn workspace_kinds(f: &Fixture) -> Vec<String> {
    stream_events(&f.reader(), &StreamId::Workspace(f.workspace), 0)
        .expect("events")
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

#[test]
fn q25_every_change_is_an_event_on_the_workspace_chain() {
    let f = fixture("events");
    let before = workspace_kinds(&f).len();
    let (server, application) = server_and_application(&f);
    // The same name written another way adds a name to the same entity.
    let again = entity(
        &f,
        f.workspace,
        "SERVER",
        " hfx-app01 ",
        imported(vec![row("servers-v1", 4)]),
    );
    assert_eq!(again, server);
    let source = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE relation");
    let other_server = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-APP02",
        proposed(&f, f.internal_run, vec![passage("notes-v1", 1)]),
    );
    let inferred = relation(
        &f,
        "RUNS_ON",
        &application,
        &other_server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 1)]),
        Some("op-1:0"),
    )
    .expect("INFERRED relation");
    let confirmed = confirm_relations(
        &f.database,
        f.workspace,
        std::slice::from_ref(&inferred.id),
        SystemIds,
        by("silviu"),
        event(),
        NOW,
    )
    .expect("confirmed");
    correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: source.id.clone(),
            id: EntityRelationId::new(&mut SystemIds),
            kind: "RUNS_ON".to_string(),
            from: application.clone(),
            to: other_server.clone(),
            by: "silviu".to_string(),
            removals: Vec::new(),
            newer_versions: Vec::new(),
        },
        event(),
        NOW,
    )
    .expect("corrected");
    reject_relation(
        &f.database,
        f.workspace,
        &confirmed[0].id,
        "silviu",
        event(),
        NOW,
    )
    .expect("rejected");
    let merge = merge_entities(
        &f.database,
        EntityMerge {
            workspace: f.workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: server.clone(),
            merged: other_server.clone(),
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        NOW,
    )
    .expect("merged");
    undo_merge(&f.database, f.workspace, &merge.id, "silviu", event(), NOW).expect("undone");

    let kinds = workspace_kinds(&f);
    assert_eq!(
        kinds[before..],
        [
            "knowledge.entity_created",
            "knowledge.entity_created",
            "knowledge.name_added",
            "knowledge.relation_imported",
            "knowledge.entity_created",
            "knowledge.relation_proposed",
            "knowledge.relations_confirmed",
            "knowledge.relation_corrected",
            "knowledge.relation_rejected",
            "knowledge.entities_merged",
            "knowledge.merge_undone",
        ]
    );
    // Adding and enabling the schema were events too, before them.
    assert!(kinds[..before].contains(&"knowledge.schema_added".to_string()));
    assert!(kinds[..before].contains(&"knowledge.schema_enabled".to_string()));
    let chain = verify_chain(&f.reader(), &StreamId::Workspace(f.workspace)).expect("chain");
    assert!(chain.broken.is_none(), "{chain:?}");
}

#[test]
fn q25_a_source_relation_rests_only_on_rows_of_a_table_the_person_imported() {
    let f = fixture("source");
    let (server, application) = server_and_application(&f);
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    assert_eq!(made.tier, Tier::Source);
    assert_eq!(made.decided_by.as_deref(), Some("silviu"));
    assert_eq!(made.sources, vec![row("servers-v1", 3)]);
    assert!(made.proposed_by_run.is_none());
    // The same rows again make nothing new, and no event.
    let events = workspace_kinds(&f).len();
    let again = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("again");
    assert_eq!(again.id, made.id);
    assert_eq!(workspace_kinds(&f).len(), events);

    let cases = [
        (vec![passage("notes-v1", 0)], "rests on rows"),
        (Vec::new(), "at least one source"),
        (
            (2..13).map(|n| row("servers-v1", n)).collect(),
            "at most 10 sources",
        ),
        (vec![row("servers-v1", 1)], "row 1"),
        (vec![row("secret-v1", 2)], "SECRET"),
        (vec![row("other-v1", 2)], "not a document of this workspace"),
        (
            vec![row("no-such-document", 2)],
            "not a document of this workspace",
        ),
        (vec![row("servers-v1", 3), row("servers-v1", 3)], "twice"),
    ];
    for (sources, words) in cases {
        refused(
            relation(
                &f,
                "RUNS_ON",
                &application,
                &server,
                imported(sources),
                None,
            ),
            words,
        );
    }
    // An import is the person's: it names who confirmed it, and no proposal key.
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &server,
            Statement::Imported {
                by: "  ".to_string(),
                sources: vec![row("servers-v1", 3)],
            },
            None,
        ),
        "who confirmed",
    );
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &server,
            imported(vec![row("servers-v1", 5)]),
            Some("k"),
        ),
        "proposal key",
    );
}

#[test]
fn q25_an_inferred_relation_rests_only_on_passages_its_run_could_read() {
    let f = fixture("inferred");
    let (server, application) = server_and_application(&f);
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 2)]),
        Some("op-2:0"),
    )
    .expect("INFERRED");
    assert_eq!(made.tier, Tier::Inferred);
    assert_eq!(
        made.proposed_by_run.as_deref(),
        Some(f.internal_run.to_string().as_str())
    );
    assert!(made.decided_by.is_none());
    // The same operation's proposal sent again is the same proposal.
    let again = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 2)]),
        Some("op-2:0"),
    )
    .expect("again");
    assert_eq!(again.id, made.id);

    let cases = [
        (
            f.internal_run,
            vec![row("servers-v1", 3)],
            "rests on passages",
        ),
        (
            f.internal_run,
            vec![passage("notes-v1", 9)],
            "not one this run could read",
        ),
        (
            f.internal_run,
            vec![passage("contract-v1", 0)],
            "not one this run could read",
        ),
        (
            f.internal_run,
            vec![passage("other-v1", 0)],
            "not one this run could read",
        ),
        (f.secret_run, vec![passage("notes-v1", 0)], "SECRET"),
        (
            f.other_run,
            vec![passage("other-v1", 0)],
            "another workspace",
        ),
    ];
    for (n, (run, sources, words)) in cases.into_iter().enumerate() {
        refused(
            relation(
                &f,
                "RUNS_ON",
                &application,
                &server,
                proposed(&f, run, sources),
                Some(&format!("op-3:{n}")),
            ),
            words,
        );
    }
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &server,
            proposed(&f, f.internal_run, vec![passage("notes-v1", 0)]),
            None,
        ),
        "proposal key",
    );
    // A run that read untrusted content makes tainted proposals, read from its record.
    taint(
        &f.database,
        f.fences[&f.internal_run],
        "a tool result",
        event(),
        NOW,
    )
    .expect("taint");
    let tainted = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 3)]),
        Some("op-4:0"),
    )
    .expect("tainted");
    assert!(tainted.tainted);
    assert!(!made.tainted);
}

#[test]
fn q25_no_tier_rises_by_itself() {
    let f = fixture("tiers");
    let (server, application) = server_and_application(&f);
    let source = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    let inferred = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.confidential_run, vec![passage("notes-v1", 1)]),
        Some("op-1:0"),
    )
    .expect("INFERRED");
    let confirm = |versions: &[String]| {
        confirm_relations(
            &f.database,
            f.workspace,
            versions,
            SystemIds,
            by("silviu"),
            event(),
            NOW,
        )
    };
    // Only the person's confirmation of a current INFERRED version makes a CONFIRMED one.
    refused(confirm(std::slice::from_ref(&source.id)), "only a proposal");
    refused(confirm(&[]), "at least one");
    refused(
        confirm(&[inferred.id.clone(), inferred.id.clone()]),
        "twice",
    );
    let confirmed = confirm(std::slice::from_ref(&inferred.id)).expect("confirmed");
    let confirmed = &confirmed[0];
    assert_eq!(confirmed.tier, Tier::Confirmed);
    assert_eq!(confirmed.relation_id, inferred.relation_id);
    assert_eq!(confirmed.version, 2);
    assert_eq!(confirmed.supersedes.as_deref(), Some(inferred.id.as_str()));
    assert_eq!(confirmed.sources, inferred.sources);
    assert_eq!(confirmed.proposed_by_run, inferred.proposed_by_run);
    assert_eq!(confirmed.data_class, inferred.data_class);
    assert!(!confirmed.by_person);
    assert_eq!(confirmed.decided_by.as_deref(), Some("silviu"));
    let versions = knowledge_relation_versions(
        &f.reader(),
        f.workspace,
        &inferred.relation_id,
        DataClass::Confidential,
    )
    .expect("versions");
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].status, RelationStatus::Superseded);
    assert_eq!(versions[0].tier, Tier::Inferred);
    assert_eq!(versions[1].status, RelationStatus::Current);
    // The superseded version is decided; it is confirmed only once.
    refused(
        confirm(std::slice::from_ref(&inferred.id)),
        "only a proposal",
    );
    refused(
        confirm(std::slice::from_ref(&confirmed.id)),
        "only a proposal",
    );
    // A rejected proposal is not confirmed later.
    let other = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &entity(
            &f,
            f.workspace,
            "SUPPLIER",
            "Nordvik Hosting",
            proposed(&f, f.internal_run, vec![passage("notes-v1", 0)]),
        ),
        proposed(&f, f.internal_run, vec![passage("notes-v1", 0)]),
        Some("op-5:0"),
    )
    .expect("another proposal");
    reject_relation(&f.database, f.workspace, &other.id, "silviu", event(), NOW).expect("rejected");
    refused(confirm(std::slice::from_ref(&other.id)), "only a proposal");
    // Another workspace's proposal is not confirmed here.
    let theirs_server = entity(
        &f,
        f.other,
        "SERVER",
        "X1",
        proposed(&f, f.other_run, vec![passage("other-v1", 0)]),
    );
    let theirs_app = entity(
        &f,
        f.other,
        "APPLICATION",
        "Y1",
        proposed(&f, f.other_run, vec![passage("other-v1", 0)]),
    );
    let theirs = state_relation(
        &f.database,
        RelationStatement {
            workspace: f.other,
            id: EntityRelationId::new(&mut SystemIds),
            kind: "RUNS_ON".to_string(),
            from: theirs_app,
            to: theirs_server,
            statement: proposed(&f, f.other_run, vec![passage("other-v1", 0)]),
            key: Some("op-6:0".to_string()),
        },
        event(),
        NOW,
    )
    .expect("their proposal");
    refused(confirm(std::slice::from_ref(&theirs.id)), "no relation");
}

#[test]
fn q25_kinds_and_ends_come_from_the_enabled_schema() {
    let f = fixture("kinds");
    let (server, application) = server_and_application(&f);
    refused(
        relation(
            &f,
            "HOSTS",
            &server,
            &application,
            imported(vec![row("servers-v1", 3)]),
            None,
        ),
        "not a relation kind",
    );
    refused(
        relation(
            &f,
            "RUNS_ON",
            &server,
            &application,
            imported(vec![row("servers-v1", 3)]),
            None,
        ),
        "does not join",
    );
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &application,
            imported(vec![row("servers-v1", 3)]),
            None,
        ),
        "joins two entities",
    );
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            "no-such-entity",
            imported(vec![row("servers-v1", 3)]),
            None,
        ),
        "no entity",
    );
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: f.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SPACESHIP".to_string(),
                name: "Nostromo".to_string(),
                statement: imported(vec![row("servers-v1", 2)]),
            },
            event(),
            NOW,
        ),
        "not an entity kind",
    );
    // A name rests on exactly one source.
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: f.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SERVER".to_string(),
                name: "HFX-DB01".to_string(),
                statement: imported(vec![row("servers-v1", 2), row("servers-v1", 3)]),
            },
            event(),
            NOW,
        ),
        "exactly one source",
    );
    // Another workspace's entity is not an end here.
    let theirs = entity(
        &f,
        f.other,
        "SERVER",
        "HFX-APP01",
        imported(vec![row("other-v1", 2)]),
    );
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &theirs,
            imported(vec![row("servers-v1", 3)]),
            None,
        ),
        "no entity",
    );
    // With no schema enabled, nothing is recorded.
    let bare = WorkspaceId::new(&mut SystemIds);
    create_workspace(&f.database, bare, "bare", event(), NOW).expect("bare workspace");
    add_source(
        &f.database,
        bare,
        "bare-v1",
        "file:servers.csv",
        1,
        "INTERNAL",
        NOW,
    );
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: bare,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SERVER".to_string(),
                name: "HFX-APP01".to_string(),
                statement: imported(vec![row("bare-v1", 2)]),
            },
            event(),
            NOW,
        ),
        "no knowledge schema is enabled",
    );
}

#[test]
fn q25_an_items_data_class_comes_from_its_sources() {
    let f = fixture("classes");
    let (server, application) = server_and_application(&f);
    let read =
        |ceiling| knowledge_relations(&f.reader(), f.workspace, ceiling, None).expect("relations");
    let source = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    assert_eq!(source.data_class, DataClass::Internal);
    // An INFERRED relation is at least its run's class, though its passage is INTERNAL.
    let contract = entity(
        &f,
        f.workspace,
        "CONTRACT",
        "HOST-2024-11",
        proposed(&f, f.confidential_run, vec![passage("contract-v1", 0)]),
    );
    let covered = relation(
        &f,
        "COVERED_BY",
        &server,
        &contract,
        proposed(&f, f.confidential_run, vec![passage("notes-v1", 0)]),
        Some("op-1:0"),
    )
    .expect("INFERRED");
    assert_eq!(covered.data_class, DataClass::Confidential);
    // The highest class of its sources.
    let both = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &entity(
            &f,
            f.workspace,
            "SUPPLIER",
            "Nordvik Hosting",
            imported(vec![row("servers-v1", 2)]),
        ),
        proposed(
            &f,
            f.confidential_run,
            vec![passage("notes-v1", 0), passage("contract-v1", 1)],
        ),
        Some("op-1:1"),
    )
    .expect("two sources");
    assert_eq!(both.data_class, DataClass::Confidential);

    // An INTERNAL run sees the INTERNAL relation only; the server stays visible through its
    // INTERNAL name, and the contract, named only by a CONFIDENTIAL statement, does not.
    let internal: Vec<String> = read(DataClass::Internal)
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(internal, vec![source.id.clone()]);
    let mut confidential: Vec<String> = read(DataClass::Confidential)
        .into_iter()
        .map(|r| r.id)
        .collect();
    confidential.sort();
    let mut expected = vec![source.id.clone(), covered.id.clone(), both.id.clone()];
    expected.sort();
    assert_eq!(confidential, expected);
    let entities = |ceiling| {
        knowledge_entities(&f.reader(), f.workspace, ceiling)
            .expect("entities")
            .into_iter()
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    assert!(entities(DataClass::Internal).contains(&server));
    assert!(!entities(DataClass::Internal).contains(&contract));
    assert!(entities(DataClass::Confidential).contains(&contract));
    assert!(
        knowledge_entity(&f.reader(), f.workspace, &contract, DataClass::Internal)
            .expect("read")
            .is_none()
    );

    // A name has the class of the source that states it, the lowest when several do: the
    // server named by a CONFIDENTIAL passage too is seen by an INTERNAL run through its row only.
    entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-APP01",
        proposed(&f, f.confidential_run, vec![passage("contract-v1", 2)]),
    );
    let seen = knowledge_entity(&f.reader(), f.workspace, &server, DataClass::Internal)
        .expect("read")
        .expect("visible");
    assert_eq!(seen.names.len(), 1);
    assert_eq!(seen.names[0].data_class, DataClass::Internal);
    assert!(
        seen.names[0]
            .statements
            .iter()
            .all(|statement| statement.source.source_id == "servers-v1")
    );
    let all = knowledge_entity(&f.reader(), f.workspace, &server, DataClass::Confidential)
        .expect("read")
        .expect("visible");
    assert_eq!(all.names[0].statements.len(), 2);
    assert_eq!(all.names[0].data_class, DataClass::Internal);
}

#[test]
fn q25_secret_is_never_stored_or_read_and_another_workspace_is_never_read() {
    let f = fixture("secret");
    let (server, application) = server_and_application(&f);
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    // Nothing SECRET is ever an entity, a name or a relation.
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: f.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SERVER".to_string(),
                name: "HFX-VAULT".to_string(),
                statement: imported(vec![row("secret-v1", 2)]),
            },
            event(),
            NOW,
        ),
        "SECRET",
    );
    refused(
        state_entity(
            &f.database,
            EntityStatement {
                workspace: f.workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: "SERVER".to_string(),
                name: "HFX-VAULT".to_string(),
                statement: proposed(&f, f.secret_run, vec![passage("notes-v1", 0)]),
            },
            event(),
            NOW,
        ),
        "SECRET",
    );
    // The records cannot hold it either: the database refuses a SECRET class.
    let version = made.id.clone();
    let written = f.database.writer().write(move |tx| {
        tx.execute(
            "UPDATE entity_relations SET data_class = 'SECRET' WHERE id = ?1",
            params![version],
        )?;
        Ok(())
    });
    assert!(written.is_err(), "a SECRET class was stored");
    // A SECRET ceiling reads what a CONFIDENTIAL one does, never more.
    let secret =
        knowledge_relations(&f.reader(), f.workspace, DataClass::Secret, None).expect("read");
    let confidential =
        knowledge_relations(&f.reader(), f.workspace, DataClass::Confidential, None).expect("read");
    assert_eq!(secret.len(), confidential.len());
    // Another workspace's records are never read, and its reads never show ours.
    let theirs = entity(
        &f,
        f.other,
        "SERVER",
        "HFX-APP01",
        imported(vec![row("other-v1", 2)]),
    );
    assert!(
        knowledge_entity(&f.reader(), f.workspace, &theirs, DataClass::Confidential)
            .expect("read")
            .is_none()
    );
    assert!(
        knowledge_entity(&f.reader(), f.other, &server, DataClass::Confidential)
            .expect("read")
            .is_none()
    );
    let ours: Vec<String> = knowledge_entities(&f.reader(), f.workspace, DataClass::Confidential)
        .expect("read")
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert!(!ours.contains(&theirs));
    assert!(
        knowledge_relations(&f.reader(), f.other, DataClass::Confidential, None)
            .expect("read")
            .is_empty()
    );
    assert!(
        knowledge_relation_versions(
            &f.reader(),
            f.other,
            &made.relation_id,
            DataClass::Confidential
        )
        .expect("read")
        .is_empty()
    );
    refused(
        reject_relation(&f.database, f.other, &made.id, "silviu", event(), NOW),
        "no relation",
    );
}

#[test]
fn q25_names_match_after_normalization_and_two_spellings_stay_two() {
    let f = fixture("names");
    let db = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-DB01",
        imported(vec![row("servers-v1", 2)]),
    );
    let events = workspace_kinds(&f).len();
    // The same statement again makes nothing new.
    assert_eq!(
        entity(
            &f,
            f.workspace,
            "SERVER",
            "HFX-DB01",
            imported(vec![row("servers-v1", 2)])
        ),
        db
    );
    assert_eq!(workspace_kinds(&f).len(), events);
    // Trimmed and in lower case, the same entity, with a name of its own.
    assert_eq!(
        entity(
            &f,
            f.workspace,
            "SERVER",
            "  hfx-db01\t",
            imported(vec![row("servers-v1", 5)])
        ),
        db
    );
    // The same name of another kind is another entity.
    let application = entity(
        &f,
        f.workspace,
        "APPLICATION",
        "HFX-DB01",
        imported(vec![row("servers-v1", 5)]),
    );
    assert_ne!(application, db);
    // Two spellings stay two entities until the person merges them.
    let nordvik = entity(
        &f,
        f.workspace,
        "SUPPLIER",
        "Nordvik Hosting",
        imported(vec![row("servers-v1", 6)]),
    );
    let ltd = entity(
        &f,
        f.workspace,
        "SUPPLIER",
        "Nordvik Hosting Ltd.",
        proposed(&f, f.internal_run, vec![passage("notes-v1", 0)]),
    );
    assert_ne!(nordvik, ltd);
    // Unicode NFC: a composed and a decomposed é are one name.
    let composed = entity(
        &f,
        f.workspace,
        "PERSON",
        "Ren\u{e9} Dubois",
        imported(vec![row("servers-v1", 7)]),
    );
    let decomposed = entity(
        &f,
        f.workspace,
        "PERSON",
        "RENE\u{301} DUBOIS",
        imported(vec![row("servers-v1", 8)]),
    );
    assert_eq!(composed, decomposed);
    assert_eq!(
        normalize_entity_name(" Ren\u{e9} DUBOIS "),
        normalize_entity_name("rene\u{301} dubois")
    );
    let seen = knowledge_entity(&f.reader(), f.workspace, &db, DataClass::Internal)
        .expect("read")
        .expect("visible");
    let names: Vec<&str> = seen.names.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["HFX-DB01", "hfx-db01"]);
}

#[test]
fn entity_names_are_one_line_of_visible_text() {
    assert_eq!(check_entity_name("  HFX-DB01 "), Ok("HFX-DB01".to_string()));
    for name in [
        "",
        "   ",
        "HFX\nDB01",
        "HFX\u{7}DB01",
        "HFX\u{202E}10BD",
        "HFX\u{200B}DB01",
        // Blank space other than one space between words reads as a space or as nothing
        // (independent review of T8.4, finding 3).
        "HFX-APP01\u{2800}",
        "HFX\u{A0}APP01",
        "HFX\u{3000}APP01",
        "HFX\u{2028}APP01",
        "HFX\u{2029}APP01",
        "HFX\tAPP01",
    ] {
        assert!(check_entity_name(name).is_err(), "{name:?}");
    }
    // Spaces between words count as one: names that read the same match.
    assert_eq!(
        check_entity_name("HFX  APP01"),
        Ok("HFX  APP01".to_string())
    );
    assert_eq!(
        normalize_entity_name("HFX   APP01"),
        normalize_entity_name("hfx app01")
    );
    assert!(check_entity_name(&"x".repeat(200)).is_ok());
    assert!(check_entity_name(&"x".repeat(201)).is_err());
}

#[test]
fn q25_a_correction_supersedes_and_the_words_are_the_persons() {
    let f = fixture("correct");
    let (server, application) = server_and_application(&f);
    let other = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-APP02",
        imported(vec![row("servers-v1", 4)]),
    );
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    let correction = |version: &str, kind: &str, from: &str, to: &str| RelationCorrection {
        workspace: f.workspace,
        version: version.to_string(),
        id: EntityRelationId::new(&mut SystemIds),
        kind: kind.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        by: "silviu".to_string(),
        removals: Vec::new(),
        newer_versions: Vec::new(),
    };
    refused(
        correct_relation(
            &f.database,
            correction(&made.id, "RUNS_ON", &application, &server),
            event(),
            NOW,
        ),
        "changes",
    );
    refused(
        correct_relation(
            &f.database,
            correction(&made.id, "RUNS_ON", &other, &application),
            event(),
            NOW,
        ),
        "does not join",
    );
    // An entity already read as another is never an end the person states: the confirmation
    // names the one kept (independent review of T8.7, finding 3).
    let twin = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-APP02B",
        imported(vec![row("servers-v1", 5)]),
    );
    merge_entities(
        &f.database,
        EntityMerge {
            workspace: f.workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: other.clone(),
            merged: twin.clone(),
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        NOW,
    )
    .expect("merged");
    refused(
        correct_relation(
            &f.database,
            correction(&made.id, "RUNS_ON", &application, &twin),
            event(),
            NOW,
        ),
        "merged into another",
    );
    let corrected = correct_relation(
        &f.database,
        correction(&made.id, "RUNS_ON", &application, &other),
        event(),
        NOW,
    )
    .expect("corrected");
    assert_eq!(corrected.tier, Tier::Confirmed);
    assert!(corrected.by_person);
    assert_eq!(corrected.relation_id, made.relation_id);
    assert_eq!(corrected.version, 2);
    assert_eq!(corrected.to, other);
    assert_eq!(corrected.sources, made.sources);
    assert_eq!(corrected.data_class, made.data_class);
    let versions = knowledge_relation_versions(
        &f.reader(),
        f.workspace,
        &made.relation_id,
        DataClass::Internal,
    )
    .expect("versions");
    assert_eq!(versions[0].status, RelationStatus::Superseded);
    assert_eq!(versions[0].to, server);
    refused(
        correct_relation(
            &f.database,
            correction(&made.id, "RUNS_ON", &application, &other),
            event(),
            NOW,
        ),
        "latest version",
    );
}

#[test]
fn q25_a_rejection_narrows_and_needs_no_confirmation() {
    let f = fixture("reject");
    let (server, application) = server_and_application(&f);
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 1)]),
        Some("op-1:0"),
    )
    .expect("INFERRED");
    let rejected = reject_relation(&f.database, f.workspace, &made.id, "silviu", event(), NOW)
        .expect("rejected");
    assert_eq!(rejected.status, RelationStatus::Rejected);
    assert_eq!(rejected.decided_by.as_deref(), Some("silviu"));
    assert!(
        knowledge_relations(&f.reader(), f.workspace, DataClass::Confidential, None)
            .expect("read")
            .is_empty()
    );
    refused(
        reject_relation(&f.database, f.workspace, &made.id, "silviu", event(), NOW),
        "was rejected",
    );
}

#[test]
fn q25_only_the_person_merges_and_a_merge_can_be_undone() {
    let f = fixture("merge");
    let server = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-WEB01",
        imported(vec![row("servers-v1", 2)]),
    );
    let nordvik = entity(
        &f,
        f.workspace,
        "SUPPLIER",
        "Nordvik Hosting",
        imported(vec![row("servers-v1", 2)]),
    );
    let ltd = entity(
        &f,
        f.workspace,
        "SUPPLIER",
        "Nordvik Hosting Ltd.",
        imported(vec![row("servers-v1", 3)]),
    );
    let supplied = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &ltd,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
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
    };
    refused(merge(&nordvik, &nordvik), "itself");
    refused(merge(&nordvik, &server), "same kind");
    let made = merge(&nordvik, &ltd).expect("merged");
    // After a merge, the relations and names of both are read as the kept one's.
    let read = knowledge_relations(
        &f.reader(),
        f.workspace,
        DataClass::Internal,
        Some(&nordvik),
    )
    .expect("read");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].id, supplied.id);
    assert_eq!(read[0].to, nordvik);
    let kept = knowledge_entity(&f.reader(), f.workspace, &ltd, DataClass::Internal)
        .expect("read")
        .expect("visible");
    assert_eq!(kept.id, nordvik);
    assert_eq!(kept.merged, vec![ltd.clone()]);
    assert_eq!(kept.names.len(), 2);
    let listed: Vec<String> = knowledge_entities(&f.reader(), f.workspace, DataClass::Internal)
        .expect("read")
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert!(listed.contains(&nordvik) && !listed.contains(&ltd));
    // A new statement of the merged spelling reaches the entity that holds that name, read as
    // the kept one.
    let stated = state_entity(
        &f.database,
        EntityStatement {
            workspace: f.workspace,
            entity: EntityId::new(&mut SystemIds),
            name_id: EntityNameId::new(&mut SystemIds),
            kind: "SUPPLIER".to_string(),
            name: "nordvik hosting ltd.".to_string(),
            statement: imported(vec![row("servers-v1", 9)]),
        },
        event(),
        NOW,
    )
    .expect("stated");
    assert_eq!(stated.entity_id, ltd);
    assert_eq!(stated.read_as, nordvik);
    // The same rows again, naming the merged spelling, make nothing new.
    let again = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &ltd,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("the same");
    assert_eq!(
        (again.id.as_str(), again.version),
        (supplied.id.as_str(), 1)
    );
    // A row naming the kept spelling makes a relation of its own, so that undoing the merge
    // leaves each row on the entity it named (independent review of T8.4, finding 6b).
    let to_kept = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &nordvik,
        imported(vec![row("servers-v1", 5)]),
        None,
    )
    .expect("a relation of its own");
    assert_ne!(to_kept.relation_id, supplied.relation_id);
    // An entity merged away is neither merged again nor merged into.
    let third = entity(
        &f,
        f.workspace,
        "SUPPLIER",
        "Palisade Print",
        imported(vec![row("servers-v1", 4)]),
    );
    refused(merge(&third, &ltd), "already merged");
    refused(merge(&ltd, &third), "already merged");
    // Undone, both are read apart again; a merge is undone once.
    let undone =
        undo_merge(&f.database, f.workspace, &made.id, "silviu", event(), NOW).expect("undone");
    assert_eq!(undone.undone_by.as_deref(), Some("silviu"));
    let read = knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, Some(&ltd))
        .expect("read");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].to, ltd);
    assert_eq!(read[0].sources, vec![row("servers-v1", 3)]);
    let read = knowledge_relations(
        &f.reader(),
        f.workspace,
        DataClass::Internal,
        Some(&nordvik),
    )
    .expect("read");
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].relation_id, to_kept.relation_id);
    assert_eq!(read[0].sources, vec![row("servers-v1", 5)]);
    refused(
        undo_merge(&f.database, f.workspace, &made.id, "silviu", event(), NOW),
        "already undone",
    );
    // Another workspace's entities are not merged here.
    let theirs = entity(
        &f,
        f.other,
        "SUPPLIER",
        "Nordvik",
        imported(vec![row("other-v1", 2)]),
    );
    refused(merge(&nordvik, &theirs), "no entity");
    // Two entities a current relation joins are not merged: the relation would join one with
    // itself (independent review of T8.4, finding 6a). Rejected, it no longer holds them apart.
    let planner = entity(
        &f,
        f.workspace,
        "APPLICATION",
        "Route Planner",
        imported(vec![row("servers-v1", 6)]),
    );
    let planner_two = entity(
        &f,
        f.workspace,
        "APPLICATION",
        "Route Planner 2",
        imported(vec![row("servers-v1", 7)]),
    );
    let joins = relation(
        &f,
        "DEPENDS_ON",
        &planner,
        &planner_two,
        imported(vec![row("servers-v1", 7)]),
        None,
    )
    .expect("SOURCE");
    refused(
        merge(&planner, &planner_two),
        "a current relation joins them",
    );
    refused(
        merge(&planner_two, &planner),
        "a current relation joins them",
    );
    reject_relation(&f.database, f.workspace, &joins.id, "silviu", event(), NOW).expect("rejected");
    merge(&planner, &planner_two).expect("merged once nothing joins them");
}

#[test]
fn q25_a_long_chain_of_merges_reads_as_its_last_entity() {
    // Independent review of T8.4, finding 1: the person merges spellings one at a time, each
    // time keeping the newer one; every read still reaches the last.
    let f = fixture("chain");
    let server = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-WEB01",
        imported(vec![row("servers-v1", 2)]),
    );
    let suppliers: Vec<String> = (0..70)
        .map(|n| {
            entity(
                &f,
                f.workspace,
                "SUPPLIER",
                &format!("Supplier {n}"),
                imported(vec![row("servers-v1", 2)]),
            )
        })
        .collect();
    let supplied = relation(
        &f,
        "SUPPLIED_BY",
        &server,
        &suppliers[0],
        imported(vec![row("servers-v1", 2)]),
        None,
    )
    .expect("SOURCE");
    for pair in suppliers.windows(2) {
        merge_entities(
            &f.database,
            EntityMerge {
                workspace: f.workspace,
                id: EntityMergeId::new(&mut SystemIds),
                kept: pair[1].clone(),
                merged: pair[0].clone(),
                by: "silviu".to_string(),
                proposal: None,
            },
            event(),
            NOW,
        )
        .expect("merged");
    }
    let last = suppliers.last().expect("last").clone();
    let read = knowledge_entity(&f.reader(), f.workspace, &suppliers[0], DataClass::Internal)
        .expect("read")
        .expect("visible");
    assert_eq!(read.id, last);
    assert_eq!(read.merged.len(), 69);
    let relations =
        knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, None).expect("read");
    assert_eq!(relations.len(), 1);
    assert_eq!(relations[0].id, supplied.id);
    assert_eq!(relations[0].to, last);
    let stated = state_entity(
        &f.database,
        EntityStatement {
            workspace: f.workspace,
            entity: EntityId::new(&mut SystemIds),
            name_id: EntityNameId::new(&mut SystemIds),
            kind: "SUPPLIER".to_string(),
            name: "Supplier 0".to_string(),
            statement: imported(vec![row("servers-v1", 3)]),
        },
        event(),
        NOW,
    )
    .expect("stated");
    assert_eq!(stated.entity_id, suppliers[0]);
    assert_eq!(stated.read_as, last);
}

#[test]
fn q25_a_decided_source_relation_is_not_brought_back_by_its_rows() {
    // Independent review of T8.4, finding 2: importing a table again does not undo what the
    // person rejected or corrected.
    let f = fixture("decided");
    let (server, application) = server_and_application(&f);
    let rejected = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    reject_relation(
        &f.database,
        f.workspace,
        &rejected.id,
        "silviu",
        event(),
        NOW,
    )
    .expect("rejected");
    let before = workspace_kinds(&f).len();
    add_source(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(60_000),
    );
    for rows in [vec![row("servers-v1", 3)], vec![row("servers-v2", 3)]] {
        let again =
            relation(&f, "RUNS_ON", &application, &server, imported(rows), None).expect("answered");
        assert_eq!(again.id, rejected.id);
        assert_eq!(again.status, RelationStatus::Rejected);
    }
    assert_eq!(workspace_kinds(&f).len(), before);
    assert!(
        knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, None)
            .expect("read")
            .is_empty()
    );
    // Corrected by the person: the same rows answer the correction.
    let tracker = entity(
        &f,
        f.workspace,
        "APPLICATION",
        "Fleet Tracker",
        imported(vec![row("servers-v1", 5)]),
    );
    let other = entity(
        &f,
        f.workspace,
        "SERVER",
        "HFX-APP02",
        imported(vec![row("servers-v1", 6)]),
    );
    let made = relation(
        &f,
        "RUNS_ON",
        &tracker,
        &server,
        imported(vec![row("servers-v1", 5)]),
        None,
    )
    .expect("SOURCE");
    let corrected = correct_relation(
        &f.database,
        RelationCorrection {
            workspace: f.workspace,
            version: made.id.clone(),
            id: EntityRelationId::new(&mut SystemIds),
            kind: "RUNS_ON".to_string(),
            from: tracker.clone(),
            to: other.clone(),
            by: "silviu".to_string(),
            removals: Vec::new(),
            newer_versions: Vec::new(),
        },
        event(),
        NOW,
    )
    .expect("corrected");
    let before = workspace_kinds(&f).len();
    let again = relation(
        &f,
        "RUNS_ON",
        &tracker,
        &server,
        imported(vec![row("servers-v1", 5)]),
        None,
    )
    .expect("answered");
    assert_eq!(again.id, corrected.id);
    assert!(again.by_person);
    assert_eq!(workspace_kinds(&f).len(), before);
    let current: Vec<String> = knowledge_relations(
        &f.reader(),
        f.workspace,
        DataClass::Internal,
        Some(&tracker),
    )
    .expect("read")
    .into_iter()
    .map(|relation| relation.id)
    .collect();
    assert_eq!(current, vec![corrected.id]);
}

#[test]
fn q25_a_proposal_names_only_what_its_run_may_see_and_its_own_key() {
    // Independent review of T8.4, finding 7.
    let f = fixture("proposal-ends");
    let (server, application) = server_and_application(&f);
    // A contract known only from a CONFIDENTIAL passage: an INTERNAL run may not name it.
    let contract = entity(
        &f,
        f.workspace,
        "CONTRACT",
        "ORION-2026",
        proposed(&f, f.confidential_run, vec![passage("contract-v1", 1)]),
    );
    refused(
        relation(
            &f,
            "COVERED_BY",
            &server,
            &contract,
            proposed(&f, f.internal_run, vec![passage("notes-v1", 1)]),
            Some("op-7:0"),
        ),
        "no entity",
    );
    relation(
        &f,
        "COVERED_BY",
        &server,
        &contract,
        proposed(&f, f.confidential_run, vec![passage("notes-v1", 1)]),
        Some("op-8:0"),
    )
    .expect("the CONFIDENTIAL run may");
    // A proposal key answers only its own run's proposal.
    relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 2)]),
        Some("op-9:0"),
    )
    .expect("proposed");
    refused(
        relation(
            &f,
            "RUNS_ON",
            &application,
            &server,
            proposed(&f, f.confidential_run, vec![passage("notes-v1", 2)]),
            Some("op-9:0"),
        ),
        "another run",
    );
}

#[test]
fn q25_a_confirmation_needs_its_kind_in_the_enabled_schema() {
    // Independent review of T8.4, finding 4: a proposal made under one schema is confirmed only
    // if the schema enabled now still declares its kind between its ends' kinds.
    let f = fixture("confirm-schema");
    let (server, application) = server_and_application(&f);
    let proposal = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        proposed(&f, f.internal_run, vec![passage("notes-v1", 1)]),
        Some("op-1:0"),
    )
    .expect("INFERRED");
    let mut next: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    next["version"] = json!(2);
    next["relation_kinds"]
        .as_array_mut()
        .expect("relation kinds")
        .retain(|kind| kind["kind"] != "RUNS_ON");
    let schema = add_knowledge_schema(&f.database, f.workspace, &next.to_string(), event(), NOW)
        .expect("version 2");
    enable_knowledge_schema(
        &f.database,
        f.workspace,
        &schema.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    refused(
        confirm_relations(
            &f.database,
            f.workspace,
            std::slice::from_ref(&proposal.id),
            SystemIds,
            by("silviu"),
            event(),
            NOW,
        ),
        "not a relation kind of the enabled schema",
    );
    // A schema that keeps the kind but no longer between these ends' kinds: refused too.
    let mut moved: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    moved["version"] = json!(3);
    for kind in moved["relation_kinds"]
        .as_array_mut()
        .expect("relation kinds")
    {
        if kind["kind"] == "RUNS_ON" {
            kind["ends"] = json!([["PROCESS", "SERVER"]]);
        }
    }
    let schema = add_knowledge_schema(&f.database, f.workspace, &moved.to_string(), event(), NOW)
        .expect("version 3");
    enable_knowledge_schema(
        &f.database,
        f.workspace,
        &schema.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    refused(
        confirm_relations(
            &f.database,
            f.workspace,
            std::slice::from_ref(&proposal.id),
            SystemIds,
            by("silviu"),
            event(),
            NOW,
        ),
        "does not join",
    );
}

#[test]
fn q25_a_relation_whose_document_changed_needs_a_look() {
    let f = fixture("look");
    let (server, application) = server_and_application(&f);
    let made = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v1", 3)]),
        None,
    )
    .expect("SOURCE");
    assert!(!made.needs_look);
    // A newer version of its document, added after it was decided: it needs a look, and stays
    // current.
    add_source(
        &f.database,
        f.workspace,
        "servers-v2",
        "file:servers.csv",
        2,
        "INTERNAL",
        at(60_000),
    );
    let read =
        knowledge_relations(&f.reader(), f.workspace, DataClass::Internal, None).expect("read");
    assert_eq!(read.len(), 1);
    assert!(read[0].needs_look);
    assert_eq!(read[0].status, RelationStatus::Current);
    // Stated again by the new version, it rests on it too and needs no look.
    let restated = relation(
        &f,
        "RUNS_ON",
        &application,
        &server,
        imported(vec![row("servers-v2", 3)]),
        None,
    )
    .expect("restated");
    assert_eq!(restated.relation_id, made.relation_id);
    assert_eq!(restated.version, 2);
    assert_eq!(
        restated.sources,
        vec![row("servers-v1", 3), row("servers-v2", 3)]
    );
    assert!(!restated.needs_look);
    // Each of its documents counts on its own (ADR-035, 10; independent review of T8.4, finding
    // 5): resting on an unchanged table too does not hide that the other one changed.
    add_source(
        &f.database,
        f.workspace,
        "people-v1",
        "file:people.csv",
        1,
        "INTERNAL",
        NOW,
    );
    let lena = entity(
        &f,
        f.workspace,
        "PERSON",
        "Lena Holm",
        imported(vec![row("people-v1", 2)]),
    );
    let stale = relation(
        &f,
        "MANAGED_BY",
        &server,
        &lena,
        imported(vec![row("servers-v1", 4)]),
        None,
    )
    .expect("old version only");
    assert!(stale.needs_look);
    let anchored = relation(
        &f,
        "MANAGED_BY",
        &application,
        &lena,
        imported(vec![row("servers-v1", 5), row("people-v1", 2)]),
        None,
    )
    .expect("an old version and an unchanged table");
    assert!(anchored.needs_look);
    let both_latest = relation(
        &f,
        "MANAGED_BY",
        &application,
        &lena,
        imported(vec![row("servers-v2", 5)]),
        None,
    )
    .expect("restated by the new version");
    assert_eq!(both_latest.relation_id, anchored.relation_id);
    assert!(!both_latest.needs_look);
    // A newer version added before the relation was decided does not send it back: the person
    // decided with it there.
    add_source(
        &f.database,
        f.workspace,
        "racks-v1",
        "file:racks.csv",
        1,
        "INTERNAL",
        at(-120_000),
    );
    add_source(
        &f.database,
        f.workspace,
        "racks-v2",
        "file:racks.csv",
        2,
        "INTERNAL",
        at(-60_000),
    );
    let decided_after = relation(
        &f,
        "MANAGED_BY",
        &application,
        &entity(
            &f,
            f.workspace,
            "PERSON",
            "Maren Solberg",
            imported(vec![row("people-v1", 3)]),
        ),
        imported(vec![row("racks-v1", 2)]),
        None,
    )
    .expect("decided after the newer version");
    assert!(!decided_after.needs_look);
}

#[test]
fn knowledge_schemas_are_checked_when_added_and_one_is_enabled_at_a_time() {
    let f = fixture("schemas");
    // A refusal never echoes the file's text unchecked (independent review of T8.4, finding 9).
    let mut hostile: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    hostile["entity_kinds"][0]["kind"] = json!(format!("SER\u{202E}VER{}", "\u{7}".repeat(5000)));
    let reason = parse_knowledge_schema(&hostile.to_string()).expect_err("refused");
    assert!(
        reason.chars().count() <= 300,
        "{} characters",
        reason.chars().count()
    );
    assert!(
        !reason.chars().any(|c| c.is_control() || c == '\u{202E}'),
        "{reason:?}"
    );
    let mut field: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    field["own\u{202E}er"] = json!("x");
    let reason = parse_knowledge_schema(&field.to_string()).expect_err("refused");
    assert!(!reason.contains('\u{202E}'), "{reason:?}");
    let mut twice: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    twice["entity_kinds"][0]["expects"] = json!(["MANAGED_BY", "MANAGED_BY"]);
    let reason = parse_knowledge_schema(&twice.to_string()).expect_err("refused");
    assert!(reason.contains("twice"), "{reason}");
    let schema = parse_knowledge_schema(W5_SCHEMA).expect("W5's schema");
    assert_eq!(schema.name, "it-dependency-map");
    assert_eq!(schema.entity_kinds.len(), 7);
    assert_eq!(schema.relation_kinds.len(), 10);
    let base: serde_json::Value = serde_json::from_str(W5_SCHEMA).expect("json");
    /// A change that breaks the schema file.
    type Change = Box<dyn Fn(&mut serde_json::Value)>;
    let broken = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut value = base.clone();
        change(&mut value);
        parse_knowledge_schema(&value.to_string())
    };
    let cases: Vec<(&str, Change)> = vec![
        ("unknown field", Box::new(|v| v["owner"] = json!("x"))),
        (
            "kind",
            Box::new(|v| v["entity_kinds"][0]["kind"] = json!("server")),
        ),
        (
            "twice",
            Box::new(|v| v["entity_kinds"][1]["kind"] = json!("SERVER")),
        ),
        (
            "not an entity kind",
            Box::new(|v| v["relation_kinds"][0]["ends"] = json!([["APPLICATION", "ROBOT"]])),
        ),
        (
            "not a relation kind",
            Box::new(|v| v["entity_kinds"][0]["expects"] = json!(["OWNS"])),
        ),
        (
            "never joins",
            Box::new(|v| v["entity_kinds"][0]["expects"] = json!(["OWNED_BY"])),
        ),
        (
            "both",
            Box::new(|v| v["relation_kinds"][0]["answer_lists"] = json!("to")),
        ),
        (
            "impact",
            Box::new(|v| v["relation_kinds"][0]["impact"] = json!("sideways")),
        ),
        (
            "ends",
            Box::new(|v| v["relation_kinds"][0]["ends"] = json!([])),
        ),
        ("version", Box::new(|v| v["version"] = json!(0))),
        ("name", Box::new(|v| v["name"] = json!("IT map!"))),
        (
            "control",
            Box::new(|v| v["relation_kinds"][0]["says"] = json!("runs\u{202E}on")),
        ),
    ];
    for (words, change) in cases {
        let refused = broken(change.as_ref()).expect_err(words);
        assert!(refused.contains(words), "{words}: {refused}");
    }
    assert!(parse_knowledge_schema(&" ".repeat(70_000)).is_err());

    // Added once; enabling another version leaves one enabled.
    let first = knowledge_schemas(&f.reader(), f.workspace).expect("schemas");
    assert_eq!(first.len(), 1);
    assert!(first[0].enabled);
    let again =
        add_knowledge_schema(&f.database, f.workspace, W5_SCHEMA, event(), NOW).expect("again");
    assert_eq!(again.digest, first[0].digest);
    let mut next = base.clone();
    next["version"] = json!(2);
    let second = add_knowledge_schema(&f.database, f.workspace, &next.to_string(), event(), NOW)
        .expect("version 2");
    assert!(!second.enabled);
    enable_knowledge_schema(
        &f.database,
        f.workspace,
        &second.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    let enabled: Vec<u32> = knowledge_schemas(&f.reader(), f.workspace)
        .expect("schemas")
        .into_iter()
        .filter(|schema| schema.enabled)
        .map(|schema| schema.version)
        .collect();
    assert_eq!(enabled, vec![2]);
    refused(
        add_knowledge_schema(&f.database, f.workspace, "{}", event(), NOW),
        "schema",
    );
    refused(
        enable_knowledge_schema(
            &f.database,
            f.workspace,
            &"0".repeat(64),
            "silviu",
            event(),
            NOW,
        ),
        "no knowledge schema",
    );
    // Another workspace's schema is not enabled here.
    let theirs = knowledge_schemas(&f.reader(), f.other).expect("theirs");
    let mut other = base.clone();
    other["version"] = json!(3);
    let theirs_new = add_knowledge_schema(&f.database, f.other, &other.to_string(), event(), NOW)
        .expect("their version 3");
    refused(
        enable_knowledge_schema(
            &f.database,
            f.workspace,
            &theirs_new.digest,
            "silviu",
            event(),
            NOW,
        ),
        "no knowledge schema",
    );
    assert_eq!(theirs.len(), 1);
}
