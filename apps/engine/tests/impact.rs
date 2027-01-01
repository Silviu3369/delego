//! W5's impact questions (M8 T8.8, gates Q26 and Q25), each as a real run of the first-party
//! skill `impact-analysis`: the runtime engine, the dispatcher with the built-in tools, the
//! skill pinned, and a scripted model that reads the chain with `graph.impact` and writes it as
//! its answer, as the skill says.
//!
//! The workspace holds W5's end state, made as a person makes it (`fixtures/w5/README.md`):
//! every document added at its class, its second versions later; the tables imported by code
//! with W5's maps (SOURCE); each prose relation proposed by a run of its document's class that
//! read the passages it rests on (INFERRED), and the person confirming those the truth says are
//! CONFIRMED; the person merging the two names of one supplier.
//!
//! - Q26: each of W5's 84 questions is answered exactly: the run's check by code finds nothing,
//!   and what Core computed is the truth's answer, with an overlap (Jaccard) of 1.0 for what is
//!   affected and the same listed entities, relations, relations apart, looks, gaps and steps.
//!   A model that moves an INFERRED relation into the chain is caught on the same data.
//!   A start known only from a proposal the person rejected is refused, as M8 T8.9's live run
//!   found: the model asks again with another kind, and an answer from it anyway fails its check.
//! - Q25: a run whose class keeps CONFIDENTIAL data from it is never given the CONFIDENTIAL
//!   documents' relations, their names or the documents themselves, in a tool's answer or in
//!   anything sent to its model. That is the run a REMOTE model gets when the policy keeps
//!   CONFIDENTIAL data LOCAL: a CONFIDENTIAL run never reaches a REMOTE provider (gate Q19,
//!   `providers.rs`), so the run that does is INTERNAL.

use delego_artifacts::store::{ContentStore, NewSource, ingest_source};
use delego_domain::document::Way;
use delego_domain::{
    Clock, DataClass, EntityMergeId, EventId, RunId, SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{
    EntityMerge, ImportMap, ImportRequest, PersonDecision, RelationStatus, Tier, confirm_relations,
    create_workspace, enable_knowledge_schema, import_rows, knowledge_entities,
    knowledge_entity_named, knowledge_relations, merge_entities, normalize_entity_name,
    reject_relation,
};
use delego_models::{FinishReason, ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_retrieval::{index_source, passages_of};
use delego_runtime::{Acceptance, Budgets, Drive, Engine, RunConfig, RunSpec, SkillPin, start_run};
use delego_skills::acceptance::{check_run, impact_receipts};
use delego_skills::package::hex;
use delego_skills::{Skill, read_package, validate};
use delego_storage::Database;
use delego_testkit::{MemoryCredentials, TestSealer};
use delego_tools::builtin::{Builtins, RecordedGraph};
use delego_tools::{Dispatcher, Limits, Registry};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

#[path = "common/unread.rs"]
mod unread;
use unread::ReadsNothing;

/// A clock that moves a millisecond each time it is read, and jumps when the test says so: the
/// order in which a person adds, imports and confirms is the order of the records' times.
struct TickClock(AtomicI64);

impl Clock for TickClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.fetch_add(1, Ordering::SeqCst))
    }
}

impl TickClock {
    fn jump(&self, millis: i64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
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

fn w5() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` in {value}"))
        .to_string()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("a list: {value}"))
        .iter()
        .map(|item| item.as_str().expect("a text").to_string())
        .collect()
}

/// How a summary differs from the one the skill asks for.
enum Said {
    Also(String),
    LeavingOut(String),
}

/// One model turn of a run.
enum Turn {
    /// Tool calls, each a tool and its arguments.
    Calls(Vec<(String, Value)>),
    /// `artifact.write` of the run's last `graph.impact` answer, copied as the skill says; with
    /// `true`, its INFERRED relations moved into the chain as if they were confirmed.
    CopyImpact(bool),
    /// The same copy, its summary followed by this text, or with one entity left out of it.
    CopyImpactSaying(Said),
    Text(String),
}

/// The scripted model: it plays the turns of the run being driven and keeps what it was sent.
struct Script {
    database: Arc<Database>,
    turns: Mutex<VecDeque<Turn>>,
    run: Mutex<Option<String>>,
    requests: Mutex<Vec<ModelRequest>>,
}

/// The answer the skill writes from a chain Core computed.
fn copied(computed: &Value, inferred_in_chain: bool) -> Value {
    let ids = |key: &str| -> Vec<Value> {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|item| item["id"].clone())
            .collect()
    };
    let step = |relation: &Value, tier: &Value| {
        json!({
            "relation": relation["id"],
            "tier": tier,
            "source_changed": relation["needs_look"],
        })
    };
    let mut chain: Vec<Value> = computed["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|relation| step(relation, &relation["tier"]))
        .collect();
    let mut apart = ids("inferred_apart");
    if inferred_in_chain {
        for relation in computed["inferred_apart"].as_array().expect("apart") {
            chain.push(step(relation, &json!("CONFIRMED")));
        }
        apart.clear();
    }
    json!({
        "start": computed["start"]["id"],
        "affected": ids("affected"),
        "listed": ids("listed"),
        "chain": chain,
        "inferred_apart": apart,
        "gaps": computed["gaps"],
        "summary": summary_of(computed),
    })
}

/// The answer in words, as the skill asks: every affected and listed entity by its first name.
fn summary_of(computed: &Value) -> String {
    let names = |key: &str| -> String {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|entity| strings(&entity["names"])[0].clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "What fails with {}, in steps: {}. The suppliers, contracts and people responsible: {}. \
         Some relations are only proposed, some rest on a source that changed, and some things \
         are not known.",
        strings(&computed["start"]["names"])[0],
        names("affected"),
        names("listed")
    )
}

impl Script {
    fn calls(calls: Vec<(String, Value)>, number: usize) -> Vec<StreamEvent> {
        let mut events = Vec::new();
        for (index, (tool, arguments)) in calls.into_iter().enumerate() {
            let call_id = format!("call_{number}_{index}");
            events.push(StreamEvent::ToolCallStart {
                call_id: call_id.clone(),
                name: tool,
            });
            events.push(StreamEvent::ToolCallArgsDelta {
                call_id: call_id.clone(),
                json_fragment: arguments.to_string(),
            });
            events.push(StreamEvent::ToolCallEnd { call_id });
        }
        events.push(StreamEvent::Finished(FinishReason::ToolCalls));
        events
    }

    fn play(&self, turn: Turn, number: usize) -> Vec<StreamEvent> {
        match turn {
            Turn::Text(text) => vec![
                StreamEvent::TextDelta(text),
                StreamEvent::Finished(FinishReason::Stop),
            ],
            Turn::Calls(calls) => Self::calls(calls, number),
            Turn::CopyImpact(_) | Turn::CopyImpactSaying(_) => {
                let run = self.run.lock().expect("lock").clone().expect("a run");
                let reader = self.database.reader().expect("reader");
                let computed = impact_receipts(&reader, &run)
                    .expect("receipts")
                    .pop()
                    .expect("a graph.impact answer");
                let mut answer = copied(&computed, matches!(turn, Turn::CopyImpact(true)));
                let summary = text_of(&answer, "summary");
                match turn {
                    Turn::CopyImpactSaying(Said::Also(text)) => {
                        answer["summary"] = json!(format!("{summary} {text}"));
                    }
                    Turn::CopyImpactSaying(Said::LeavingOut(name)) => {
                        assert!(summary.contains(&name), "`{name}` in `{summary}`");
                        answer["summary"] = json!(summary.replace(&name, "one more"));
                    }
                    _ => {}
                }
                Self::calls(
                    vec![(
                        "artifact.write".to_string(),
                        json!({
                            "path": "impact.json",
                            "media_type": "application/json",
                            "content": answer.to_string(),
                        }),
                    )],
                    number,
                )
            }
        }
    }
}

impl ModelGateway for Script {
    fn call(
        &self,
        request: ModelRequest,
    ) -> impl std::future::Future<Output = Result<Vec<StreamEvent>, ModelError>> + Send {
        let number = {
            let mut requests = self.requests.lock().expect("lock");
            requests.push(request);
            requests.len()
        };
        let turn = self.turns.lock().expect("lock").pop_front();
        let reply = match turn {
            Some(turn) => Ok(self.play(turn, number)),
            None => Err(ModelError::Unsupported("no turn left".to_string())),
        };
        std::future::ready(reply)
    }
}

fn skill_package(name: &str) -> Skill {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills")
        .join(name);
    validate(&read_package(&folder).expect("read the skill")).expect("the skill is valid")
}

/// W5's truth: its entities, relations and documents as the test reads them.
struct Truth {
    value: Value,
    /// Entity id → (kind, names).
    entities: BTreeMap<String, (String, Vec<String>)>,
    /// (kind, normalized name) → entity id.
    by_name: BTreeMap<(String, String), String>,
    /// Document id → class.
    classes: BTreeMap<String, String>,
    /// (kind, from, to) → (relation id, tier, class).
    relations: BTreeMap<(String, String, String), (String, String, String)>,
    /// The relations one of whose documents has a newer version they do not rest on.
    needs_look: BTreeSet<String>,
}

fn truth() -> Truth {
    let value: Value =
        serde_json::from_slice(&std::fs::read(w5().join("truth.json")).expect("truth"))
            .expect("the truth is JSON");
    let mut entities = BTreeMap::new();
    let mut by_name = BTreeMap::new();
    for entity in value["entities"].as_array().expect("entities") {
        let (id, kind) = (text_of(entity, "id"), text_of(entity, "kind"));
        let names = strings(&entity["names"]);
        for name in &names {
            by_name.insert((kind.clone(), normalize_entity_name(name)), id.clone());
        }
        entities.insert(id, (kind, names));
    }
    let classes: BTreeMap<String, String> = value["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|document| (text_of(document, "id"), text_of(document, "class")))
        .collect();
    let versions: BTreeMap<String, u64> = value["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|document| {
            (
                text_of(document, "id"),
                strings(&document["versions"]).len() as u64,
            )
        })
        .collect();
    let mut relations = BTreeMap::new();
    let mut needs_look = BTreeSet::new();
    for relation in value["relations"].as_array().expect("relations") {
        let rests_on: BTreeSet<(String, u64)> = relation["rests_on"]
            .as_array()
            .expect("rests_on")
            .iter()
            .map(|source| {
                (
                    text_of(source, "document"),
                    source["version"].as_u64().expect("v"),
                )
            })
            .collect();
        if rests_on
            .iter()
            .any(|(document, _)| !rests_on.contains(&(document.clone(), versions[document])))
        {
            needs_look.insert(text_of(relation, "id"));
        }
        let documents: BTreeSet<String> = relation["rests_on"]
            .as_array()
            .expect("rests_on")
            .iter()
            .map(|source| text_of(source, "document"))
            .collect();
        let class = if documents.iter().any(|d| classes[d] == "CONFIDENTIAL") {
            "CONFIDENTIAL"
        } else {
            "INTERNAL"
        };
        relations.insert(
            (
                text_of(relation, "kind"),
                text_of(relation, "from"),
                text_of(relation, "to"),
            ),
            (
                text_of(relation, "id"),
                text_of(relation, "tier"),
                class.to_string(),
            ),
        );
    }
    Truth {
        value,
        entities,
        by_name,
        classes,
        relations,
        needs_look,
    }
}

/// Whether a passage names `name` as a word of its own: a name in capitals only as written, any
/// other in any case (as `w5_fixtures.rs` reads it).
fn mentions(passage: &str, name: &str) -> bool {
    let exact = !name.chars().any(|c| c.is_ascii_lowercase());
    let (haystack, needle) = if exact {
        (passage.to_string(), name.to_string())
    } else {
        (passage.to_ascii_lowercase(), name.to_ascii_lowercase())
    };
    let bytes = haystack.as_bytes();
    let mut from = 0;
    while let Some(found) = haystack[from..].find(&needle) {
        let start = from + found;
        let end = start + needle.len();
        let before = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before && after {
            return true;
        }
        from = start + 1;
    }
    false
}

/// A document version added to the Library.
struct Added {
    source_id: String,
    text: String,
}

/// W5's end state in a workspace, and the engine its runs are driven by.
struct World {
    clock: Arc<TickClock>,
    database: Arc<Database>,
    dir: PathBuf,
    workspace: WorkspaceId,
    engine: Engine<Script>,
    truth: Truth,
    /// (document id, version) → the version as added.
    added: BTreeMap<(String, u64), Added>,
    /// Delego entity id → the truth's entity id (both names of the merged supplier included).
    entity_of: BTreeMap<String, String>,
}

impl World {
    fn script(&self) -> &Script {
        self.engine.gateway()
    }

    fn add(&mut self, document: &str, version: u64, file: &str) {
        let class = self.truth.classes[document].clone();
        let text = std::fs::read_to_string(w5().join("documents").join(file)).expect("text");
        let csv = file.ends_with(".csv");
        let store = ContentStore::new(&self.dir);
        let source = ingest_source(
            &store,
            &self.database,
            NewSource {
                workspace: self.workspace,
                origin: format!("file:{document}.{}", if csv { "csv" } else { "md" }),
                media_type: if csv { "text/csv" } else { "text/markdown" }.to_string(),
                way: Way::Added,
                data_class: DataClass::parse(&class).expect("a class"),
            },
            text.as_bytes(),
            self.clock.now(),
        )
        .expect("ingest");
        assert_eq!(u64::from(source.version), version, "{file}");
        if !csv {
            index_source(&self.database, &source.id, &text).expect("index");
        }
        self.added.insert(
            (document.to_string(), version),
            Added {
                source_id: source.id,
                text,
            },
        );
    }

    fn import(&self, document: &str, version: u64) {
        let maps: Vec<ImportMap> = self.truth.value["imports"]
            .as_array()
            .expect("imports")
            .iter()
            .filter(|import| import["document"] == document)
            .map(|import| {
                serde_json::from_value(json!({
                    "from": import["from"],
                    "to": import["to"],
                    "relation": import["relation"],
                }))
                .expect("a map")
            })
            .collect();
        let added = &self.added[&(document.to_string(), version)];
        import_rows(
            &self.database,
            ImportRequest {
                workspace: self.workspace,
                source_id: added.source_id.clone(),
                content: added.text.clone(),
                maps,
            },
            "silviu".to_string(),
            SystemIds,
            self.clock.now(),
        )
        .expect("import");
    }

    /// Drives one run of `skill` at `class` through `turns`.
    async fn run(
        &self,
        skill: &Skill,
        class: &str,
        goal: &str,
        turns: Vec<Turn>,
    ) -> (RunId, Drive) {
        let limits = &skill.limits;
        let config = RunConfig {
            tool_pins: None,
            system: Vec::new(),
            tools: skill.tools.clone(),
            max_class: "R2".to_string(),
            data_class: class.to_string(),
            connections: BTreeMap::new(),
            budgets: Budgets {
                model_calls: limits.model_calls.unwrap_or(16),
                tool_calls: limits.tool_calls.unwrap_or(24),
                total_tokens: limits.total_tokens.unwrap_or(400_000),
                max_output_tokens: limits.max_output_tokens.unwrap_or(8_000),
                model_attempts: 1,
            },
            ask_user: false,
            model: None,
            requires: skill
                .requires
                .iter()
                .map(|c| c.as_str().to_string())
                .collect(),
            model_script: None,
            approval_ttl_ms: None,
            skill: Some(SkillPin {
                id: skill.id.clone(),
                version: skill.version.clone(),
                digest: hex(&skill.digest),
                procedure: skill.procedure.clone(),
                files: Vec::new(),
                rubric: None,
            }),
            handover: None,
            agent: None,
            memory: Vec::new(),
            plan: None,
        };
        let run = start_run(
            &self.database,
            RunSpec {
                workspace: self.workspace,
                owner: "silviu".to_string(),
                goal: goal.to_string(),
                acceptance: Acceptance::default(),
                config,
                deadline_at: None,
            },
            self.clock.now(),
        )
        .expect("start");
        *self.script().run.lock().expect("lock") = Some(run.to_string());
        self.script().requests.lock().expect("lock").clear();
        *self.script().turns.lock().expect("lock") = turns.into_iter().collect();
        let drive = self.engine.drive(run).await.expect("drive");
        assert!(
            self.script().turns.lock().expect("lock").is_empty(),
            "every scripted turn was played"
        );
        (run, drive)
    }

    /// Each Delego entity read as the truth's, through its names (before any merge).
    fn map_entities(&mut self) {
        let reader = self.database.reader().expect("reader");
        for entity in
            knowledge_entities(&reader, self.workspace, DataClass::Confidential).expect("entities")
        {
            let truth_ids: BTreeSet<&String> = entity
                .names
                .iter()
                .filter_map(|name| {
                    self.truth
                        .by_name
                        .get(&(entity.kind.clone(), normalize_entity_name(&name.name)))
                })
                .collect();
            assert_eq!(truth_ids.len(), 1, "{entity:?}");
            let truth_id = truth_ids.into_iter().next().expect("one").clone();
            self.entity_of.insert(entity.id.clone(), truth_id);
        }
    }

    /// The Delego relation of the truth's (kind, from, to), as recorded now.
    fn recorded(&self, kind: &str, from: &str, to: &str) -> delego_ledger::EntityRelationRecord {
        let reader = self.database.reader().expect("reader");
        knowledge_relations(&reader, self.workspace, DataClass::Confidential, None)
            .expect("relations")
            .into_iter()
            .find(|r| {
                r.kind == kind && self.truth_of(&r.from) == from && self.truth_of(&r.to) == to
            })
            .unwrap_or_else(|| panic!("no {kind} {from} -> {to}"))
    }

    /// The person confirms each proposal the truth says is CONFIRMED.
    fn confirm(&self) {
        let reader = self.database.reader().expect("reader");
        let mut to_confirm = Vec::new();
        for relation in knowledge_relations(&reader, self.workspace, DataClass::Confidential, None)
            .expect("relations")
        {
            if relation.tier != Tier::Inferred {
                continue;
            }
            let key = (
                relation.kind.clone(),
                self.truth_of(&relation.from),
                self.truth_of(&relation.to),
            );
            if self.truth.relations[&key].1 == "CONFIRMED" {
                to_confirm.push(relation.id.clone());
            }
        }
        confirm_relations(
            &self.database,
            self.workspace,
            &to_confirm,
            SystemIds,
            by("silviu"),
            event(),
            self.clock.now(),
        )
        .expect("confirmed");
    }

    /// The person looks at `relations`, each needing a look for its document's newer version,
    /// and says each still holds (M8 T8.7).
    fn look_at(&self, relations: &[&Prose]) {
        let mut versions = Vec::new();
        let mut newer = BTreeSet::new();
        for relation in relations {
            let recorded = self.recorded(&relation.kind, &relation.from, &relation.to);
            assert!(recorded.needs_look, "{:?}", recorded);
            newer.extend(recorded.newer_versions.iter().cloned());
            versions.push(recorded.id);
        }
        delego_ledger::look_at_relations(
            &self.database,
            delego_ledger::RelationLook {
                workspace: self.workspace,
                versions,
                newer_versions: newer.into_iter().collect(),
                removals: Vec::new(),
                by: "silviu".to_string(),
            },
            event(),
            self.clock.now(),
        )
        .expect("looked");
    }

    /// The truth's id of a Delego entity, read through its names.
    fn truth_of(&self, id: &str) -> String {
        self.entity_of
            .get(id)
            .unwrap_or_else(|| panic!("no truth entity for {id}"))
            .clone()
    }
}

/// Every non-SOURCE relation's statements: each passage it rests on, by document version.
#[derive(Clone)]
struct Prose {
    kind: String,
    from: String,
    to: String,
    /// (document, version, passage), in the truth's order.
    sources: Vec<(String, u64, u64)>,
}

fn prose(truth: &Truth) -> Vec<Prose> {
    truth.value["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .filter(|relation| relation["tier"] != "SOURCE")
        .map(|relation| Prose {
            kind: text_of(relation, "kind"),
            from: text_of(relation, "from"),
            to: text_of(relation, "to"),
            sources: relation["rests_on"]
                .as_array()
                .expect("rests_on")
                .iter()
                .map(|source| {
                    (
                        text_of(source, "document"),
                        source["version"].as_u64().expect("version"),
                        source["passage"].as_u64().expect("a passage"),
                    )
                })
                .collect(),
        })
        .collect()
}

/// The one `relation.propose` call of a run that read `relations`' document versions: each
/// relation on all its passages, each end proposed as its first passage names it.
fn proposal(world: &World, relations: &[&Prose]) -> Value {
    let mut entities = Vec::new();
    let mut seen = BTreeSet::new();
    let mut proposed = Vec::new();
    for relation in relations {
        let (document, version, passage) = &relation.sources[0];
        let added = &world.added[&(document.clone(), *version)];
        let text = &passages_of(&added.text)[*passage as usize];
        let source = |document: &str, version: u64, passage: u64| {
            json!({
                "source_id": world.added[&(document.to_string(), version)].source_id,
                "passage": passage,
            })
        };
        let mut end = |entity: &str| {
            let (kind, names) = &world.truth.entities[entity];
            let name = names
                .iter()
                .filter(|name| mentions(text, name))
                .max_by_key(|name| name.len())
                .unwrap_or_else(|| panic!("no name of {entity} in `{text}`"))
                .clone();
            if seen.insert((kind.clone(), normalize_entity_name(&name))) {
                entities.push(json!({
                    "kind": kind,
                    "name": name,
                    "source": source(document, *version, *passage),
                }));
            }
            json!({"kind": kind, "name": name})
        };
        let from = end(&relation.from);
        let to = end(&relation.to);
        proposed.push(json!({
            "kind": relation.kind,
            "from": from,
            "to": to,
            "sources": relation
                .sources
                .iter()
                .map(|(d, v, p)| source(d, *v, *p))
                .collect::<Vec<_>>(),
        }));
    }
    json!({"entities": entities, "relations": proposed})
}

/// The runs that propose `relations`, one per document: each reads the versions its
/// relations rest on and proposes them in one call, at the document's class.
async fn propose(world: &World, skill: &Skill, relations: &[&Prose]) {
    let mut by_document: BTreeMap<String, Vec<&Prose>> = BTreeMap::new();
    for relation in relations {
        by_document
            .entry(relation.sources[0].0.clone())
            .or_default()
            .push(relation);
    }
    for (document, relations) in by_document {
        let versions: BTreeSet<u64> = relations
            .iter()
            .flat_map(|r| r.sources.iter().map(|(_, version, _)| *version))
            .collect();
        let reads = versions
            .iter()
            .map(|version| {
                (
                    "source.read".to_string(),
                    json!({
                        "source_id": world.added[&(document.clone(), *version)].source_id,
                        "start": 0,
                    }),
                )
            })
            .collect();
        let call = proposal(world, &relations);
        let class = world.truth.classes[&document].clone();
        let (run, drive) = world
            .run(
                skill,
                &class,
                &format!("Map what {document} says."),
                vec![
                    Turn::Calls(reads),
                    Turn::Calls(vec![("relation.propose".to_string(), call)]),
                    Turn::Text("Proposed for the person to confirm.".to_string()),
                ],
            )
            .await;
        assert_eq!(drive, Drive::Succeeded, "{document}");
        let reader = world.database.reader().expect("reader");
        let problems =
            check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
        if !problems.is_empty() {
            let sent = format!("{:?}", world.script().requests.lock().expect("lock").last());
            let messages = sent.split("tools:").next().unwrap_or_default();
            let tail: String = messages
                .chars()
                .rev()
                .take(2_500)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            panic!("{document}: {problems:?}\n{tail}");
        }
    }
}

/// W5's end state, as a person makes it.
async fn world() -> World {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("impact-w5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("inbox")).expect("dir");
    let clock = Arc::new(TickClock(AtomicI64::new(1_796_000_000_000)));
    let as_clock: Arc<dyn Clock> = clock.clone();
    let database =
        Arc::new(Database::open(&dir.join("delego.db"), as_clock.as_ref()).expect("open"));
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), clock.now()).expect("workspace");
    let schema = delego_ledger::add_knowledge_schema(
        &database,
        workspace,
        include_str!("../../../fixtures/w5/schema.json"),
        event(),
        clock.now(),
    )
    .expect("schema");
    enable_knowledge_schema(
        &database,
        workspace,
        &schema.digest,
        "silviu",
        event(),
        clock.now(),
    )
    .expect("enabled");

    let store = Arc::new(ContentStore::new(&dir));
    let builtins = Builtins {
        database: database.clone(),
        store,
        inbox: dir.join("inbox"),
        reads: Arc::new(ReadsNothing),
        clock: as_clock.clone(),
    };
    let mut registry = Registry::new();
    for tool in builtins.tools() {
        registry.register(tool).expect("register");
    }
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[])),
        as_clock.clone(),
        Limits::default(),
    );
    let script = Script {
        database: database.clone(),
        turns: Mutex::new(VecDeque::new()),
        run: Mutex::new(None),
        requests: Mutex::new(Vec::new()),
    };
    let engine = Engine::new(
        database.clone(),
        dispatcher,
        script,
        Arc::new(TestSealer),
        as_clock,
        "impact-worker",
        600_000,
    );
    let mut world = World {
        clock,
        database,
        dir,
        workspace,
        engine,
        truth: truth(),
        added: BTreeMap::new(),
        entity_of: BTreeMap::new(),
    };

    // Every document's first version, then the tables imported.
    let documents: Vec<(String, Vec<String>)> = world.truth.value["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|d| (text_of(d, "id"), strings(&d["versions"])))
        .collect();
    for (id, files) in &documents {
        world.add(id, 1, &files[0]);
        world.clock.jump(1_000);
    }
    let tables: Vec<String> = documents
        .iter()
        .filter(|(_, files)| files[0].ends_with(".csv"))
        .map(|(id, _)| id.clone())
        .collect();
    for table in &tables {
        world.import(table, 1);
    }
    // The prose relations on first versions, proposed from what those versions say before any
    // second version exists (a run reads only a document's newest version), and confirmed.
    let proposing = skill_package("propose-relations");
    let prose = prose(&world.truth);
    let on_version = |version: u64| -> Vec<Prose> {
        prose
            .iter()
            .filter_map(|relation| {
                let sources: Vec<(String, u64, u64)> = relation
                    .sources
                    .iter()
                    .filter(|(_, v, _)| *v == version)
                    .cloned()
                    .collect();
                (!sources.is_empty()).then(|| Prose {
                    kind: relation.kind.clone(),
                    from: relation.from.clone(),
                    to: relation.to.clone(),
                    sources,
                })
            })
            .collect()
    };
    let first = on_version(1);
    propose(&world, &proposing, &first.iter().collect::<Vec<_>>()).await;
    world.map_entities();
    world.clock.jump(3_600_000);
    world.confirm();

    // The second versions, a day later, the table's imported; the prose relations only a second
    // version states proposed from it and confirmed; and the person looks at each relation the
    // second version still states, from its first, and says it holds.
    world.clock.jump(86_400_000);
    for (id, files) in &documents {
        for (index, file) in files.iter().enumerate().skip(1) {
            world.add(id, index as u64 + 1, file);
            world.clock.jump(1_000);
            if file.ends_with(".csv") {
                world.import(id, index as u64 + 1);
            }
        }
    }
    let second: Vec<Prose> = on_version(2)
        .into_iter()
        .filter(|relation| {
            !first.iter().any(|r| {
                (&r.kind, &r.from, &r.to) == (&relation.kind, &relation.from, &relation.to)
            })
        })
        .collect();
    propose(&world, &proposing, &second.iter().collect::<Vec<_>>()).await;
    world.map_entities();
    world.clock.jump(3_600_000);
    world.confirm();
    let still_stated: Vec<&Prose> = on_version(2)
        .iter()
        .filter_map(|relation| {
            first.iter().find(|r| {
                (&r.kind, &r.from, &r.to) == (&relation.kind, &relation.from, &relation.to)
            })
        })
        .collect();
    world.look_at(&still_stated);
    let reader = world.database.reader().expect("reader");

    // The person merges the truth's merges: the first name's entity kept.
    for merge in world.truth.value["merges"]
        .as_array()
        .expect("merges")
        .clone()
    {
        let id = text_of(&merge, "entity");
        let kind = world.truth.entities[&id].0.clone();
        let names = strings(&merge["names"]);
        let named = |name: &str| {
            knowledge_entity_named(&reader, workspace, &kind, name, DataClass::Confidential)
                .expect("named")
                .unwrap_or_else(|| panic!("{name}"))
        };
        let kept = named(&names[0]);
        for name in &names[1..] {
            merge_entities(
                &world.database,
                EntityMerge {
                    workspace,
                    id: EntityMergeId::new(&mut SystemIds),
                    kept: kept.clone(),
                    merged: named(name),
                    by: "silviu".to_string(),
                    proposal: None,
                },
                event(),
                world.clock.now(),
            )
            .expect("merged");
        }
    }

    // The records are the truth: every relation at its tier, nothing else.
    let recorded: BTreeSet<(String, String, String, String)> =
        knowledge_relations(&reader, workspace, DataClass::Confidential, None)
            .expect("relations")
            .into_iter()
            .map(|r| {
                (
                    r.kind.clone(),
                    world.truth_of(&r.from),
                    world.truth_of(&r.to),
                    r.tier.as_str().to_string(),
                )
            })
            .collect();
    let expected: BTreeSet<(String, String, String, String)> = world
        .truth
        .relations
        .iter()
        .map(|((kind, from, to), (_, tier, _))| {
            (kind.clone(), from.clone(), to.clone(), tier.clone())
        })
        .collect();
    assert_eq!(recorded, expected, "W5's end state is the truth's");
    // And each relation needs a look exactly when the truth says: one of its documents has a
    // newer version it does not rest on.
    let looks: BTreeSet<String> =
        knowledge_relations(&reader, workspace, DataClass::Confidential, None)
            .expect("relations")
            .into_iter()
            .filter(|r| r.needs_look)
            .map(|r| {
                world.truth.relations[&(
                    r.kind.clone(),
                    world.truth_of(&r.from),
                    world.truth_of(&r.to),
                )]
                    .0
                    .clone()
            })
            .collect();
    assert_eq!(looks, world.truth.needs_look, "the looks are the truth's");
    drop(reader);
    world
}

/// What Core computed, in the truth's words: entities and relations by the truth's ids.
fn in_truths_words(world: &World, computed: &Value) -> Value {
    let by_kind = |key: &str| {
        let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for entity in computed[key].as_array().expect("entities") {
            groups
                .entry(text_of(entity, "kind"))
                .or_default()
                .insert(world.truth_of(&text_of(entity, "id")));
        }
        json!(groups)
    };
    let relation_of = |relation: &Value| -> String {
        let key = (
            text_of(relation, "kind"),
            world.truth_of(&text_of(relation, "from")),
            world.truth_of(&text_of(relation, "to")),
        );
        world
            .truth
            .relations
            .get(&key)
            .unwrap_or_else(|| panic!("a relation the truth lacks: {key:?}"))
            .0
            .clone()
    };
    let relations = |key: &str| -> BTreeSet<String> {
        computed[key]
            .as_array()
            .expect("relations")
            .iter()
            .map(relation_of)
            .collect()
    };
    let needs_look: BTreeSet<String> = computed["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .filter(|relation| relation["needs_look"] == true)
        .map(relation_of)
        .collect();
    let gaps: BTreeSet<(String, String)> = computed["gaps"]
        .as_array()
        .expect("gaps")
        .iter()
        .map(|gap| {
            (
                world.truth_of(&text_of(gap, "entity")),
                text_of(gap, "missing"),
            )
        })
        .collect();
    json!({
        "affected": by_kind("affected"),
        "listed": by_kind("listed"),
        "relations": relations("relations"),
        "inferred_apart": relations("inferred_apart"),
        "needs_look": needs_look,
        "gaps": gaps.iter().map(|(e, m)| json!({"entity": e, "missing": m})).collect::<Vec<_>>(),
        "steps": computed["steps"],
    })
}

/// The truth's answer with each list as a sorted set, as [`in_truths_words`] writes it.
fn truths_answer(answer: &Value) -> Value {
    let groups = |key: &str| {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (kind, ids) in answer[key].as_object().expect("groups") {
            out.insert(kind.clone(), strings(ids).into_iter().collect());
        }
        json!(out)
    };
    let set = |key: &str| json!(strings(&answer[key]).into_iter().collect::<BTreeSet<_>>());
    let gaps: BTreeSet<(String, String)> = answer["gaps"]
        .as_array()
        .expect("gaps")
        .iter()
        .map(|gap| (text_of(gap, "entity"), text_of(gap, "missing")))
        .collect();
    json!({
        "affected": groups("affected"),
        "listed": groups("listed"),
        "relations": set("relations"),
        "inferred_apart": set("inferred_apart"),
        "needs_look": set("needs_look"),
        "gaps": gaps.iter().map(|(e, m)| json!({"entity": e, "missing": m})).collect::<Vec<_>>(),
        "steps": answer["steps"],
    })
}

/// Every entity id of a by-kind answer.
fn all_ids(groups: &Value) -> BTreeSet<String> {
    groups
        .as_object()
        .expect("groups")
        .values()
        .flat_map(strings)
        .collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 1.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// M9 T9.1, note 4 (Silviu, 18 Dec 2026), on W5's end state: the summary is checked with the
/// names the ledger records. One that leaves out an affected entity, or names another one the
/// run may see, fails its check; a name only CONFIDENTIAL documents hold (`withheld`), which an
/// INTERNAL run could only guess, is not told by a failure.
async fn a_summary_names_the_answers_entities(
    world: &World,
    impact: &Skill,
    questions: &[Value],
    withheld: &BTreeSet<String>,
) {
    let question = questions
        .iter()
        .find(|q| {
            q["class"] == "INTERNAL"
                && text_of(q, "text").contains("HFX-APP02")
                && !q["answer"]["affected"]["APPLICATION"].is_null()
        })
        .expect("an INTERNAL question about HFX-APP02");
    let ask = json!({"name": "HFX-APP02"});
    let reader = world.database.reader().expect("reader");
    let secret_name = withheld
        .iter()
        .find(|name| {
            world.truth.by_name.iter().any(|((kind, _), _)| {
                let seen = |class| {
                    knowledge_entity_named(&reader, world.workspace, kind, name, class)
                        .expect("read")
                        .is_some()
                };
                seen(DataClass::Confidential) && !seen(DataClass::Internal)
            })
        })
        .expect("an entity only CONFIDENTIAL documents name")
        .clone();
    drop(reader);
    let app = {
        let affected = &question["answer"]["affected"]["APPLICATION"];
        world.truth.entities[&strings(affected)[0]].1[0].clone()
    };
    for (said, expected) in [
        (
            Said::LeavingOut(app),
            vec!["rubric: summary_leaves_out".to_string()],
        ),
        (
            Said::Also("HFX-APP01 fails too.".to_string()),
            vec!["rubric: summary_names_another".to_string()],
        ),
        (Said::Also(format!("{secret_name} too.")), Vec::new()),
    ] {
        let (run, drive) = world
            .run(
                impact,
                "INTERNAL",
                &text_of(question, "text"),
                vec![
                    Turn::Calls(vec![("graph.impact".to_string(), ask.clone())]),
                    Turn::CopyImpactSaying(said),
                    Turn::Text("The answer is in impact.json.".to_string()),
                ],
            )
            .await;
        assert_eq!(drive, Drive::Succeeded);
        let reader = world.database.reader().expect("reader");
        let problems =
            check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
        assert_eq!(problems, expected);
    }
}

/// M8 T8.9's live run (Silviu, 14 Dec 2026), on W5's end state: a model proposed "StockPilot
/// SUPPORTS Label Printing" with Label Printing as a PROCESS, and the person rejected it. Asked
/// "If Label Printing is down", the Analyst started from that PROCESS; its chain said nothing
/// was affected, and the answer's check accepted it. Now `graph.impact` refuses that start, with
/// the schema's kinds, and the model finds the application; an answer from the PROCESS anyway
/// fails its check by code, since no chain was computed from it.
async fn only_proposed_starts_are_refused(world: &World, impact: &Skill, questions: &[Value]) {
    let document = "it-application-dependencies".to_string();
    let added = &world.added[&(document.clone(), 1)];
    let passage = passages_of(&added.text)
        .iter()
        .position(|text| mentions(text, "StockPilot") && mentions(text, "Label Printing"))
        .expect("a passage naming both");
    let source = json!({"source_id": added.source_id, "passage": passage});
    let proposing = skill_package("propose-relations");
    let (run, drive) = world
        .run(
            &proposing,
            "INTERNAL",
            "Map what it-application-dependencies says.",
            vec![
                Turn::Calls(vec![(
                    "source.read".to_string(),
                    json!({"source_id": added.source_id, "start": 0}),
                )]),
                Turn::Calls(vec![(
                    "relation.propose".to_string(),
                    json!({
                        "entities": [
                            {"kind": "PROCESS", "name": "Label Printing", "source": source},
                        ],
                        "relations": [{
                            "kind": "SUPPORTS",
                            "from": {"kind": "APPLICATION", "name": "StockPilot"},
                            "to": {"kind": "PROCESS", "name": "Label Printing"},
                            "sources": [source],
                        }],
                    }),
                )]),
                Turn::Text("Proposed for the person to confirm.".to_string()),
            ],
        )
        .await;
    assert_eq!(drive, Drive::Succeeded);
    let reader = world.database.reader().expect("reader");
    let problems = check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
    assert!(problems.is_empty(), "{problems:?}");
    let process = knowledge_entity_named(
        &reader,
        world.workspace,
        "PROCESS",
        "Label Printing",
        DataClass::Internal,
    )
    .expect("read")
    .expect("the proposal's PROCESS");
    let wrong = knowledge_relations(
        &reader,
        world.workspace,
        DataClass::Internal,
        Some(&process),
    )
    .expect("relations")
    .into_iter()
    .find(|relation| relation.to == process && relation.status == RelationStatus::Current)
    .expect("the proposal");
    let question = questions
        .iter()
        .find(|q| text_of(q, "id") == "q042")
        .expect("q042");
    let from_the_process = json!({"kind": "process", "name": "Label Printing"});

    // M9 T9.1, note 5: while the person holds the relation confirmed, a chain may start from the
    // PROCESS, and the run that answered from it passes its check.
    let wrong = confirm_relations(
        &world.database,
        world.workspace,
        &[wrong.id],
        SystemIds,
        by("silviu"),
        event(),
        world.clock.now(),
    )
    .expect("confirmed")
    .pop()
    .expect("the confirmed version");
    let (old_run, drive) = world
        .run(
            impact,
            "INTERNAL",
            &text_of(question, "text"),
            vec![
                Turn::Calls(vec![("graph.impact".to_string(), from_the_process.clone())]),
                Turn::CopyImpact(false),
                Turn::Text("The answer is in impact.json.".to_string()),
            ],
        )
        .await;
    assert_eq!(drive, Drive::Succeeded);
    let old_check = || {
        let reader = world.database.reader().expect("reader");
        check_run(&reader, &world.dir, &old_run.to_string(), &RecordedGraph).expect("check")
    };
    assert_eq!(old_check(), Vec::<String>::new());
    reject_relation(
        &world.database,
        world.workspace,
        &wrong.id,
        "silviu",
        event(),
        world.clock.now(),
    )
    .expect("rejected");
    // Rejected, it is known only from proposals: the old run is judged under that rule too, from
    // the same recorded answer (Silviu, 18 Dec 2026).
    assert_eq!(old_check(), ["rubric: start_only_proposed"]);

    let refused = "no chain of impact starts from this PROCESS: no name of it that this reader \
                   may see was imported, and no relation of it that this reader may see is \
                   imported or confirmed now. The entity asked about may be of another kind (the \
                   entity kinds are SERVER, APPLICATION, PROCESS, DEPARTMENT, SUPPLIER, CONTRACT, \
                   PERSON)";
    // The model reads the refusal and asks again with another kind: the truth's answer.
    let (run, drive) = world
        .run(
            impact,
            "INTERNAL",
            &text_of(question, "text"),
            vec![
                Turn::Calls(vec![("graph.impact".to_string(), from_the_process.clone())]),
                Turn::Calls(vec![(
                    "graph.impact".to_string(),
                    json!({"kind": "APPLICATION", "name": "Label Printing"}),
                )]),
                Turn::CopyImpact(false),
                Turn::Text("The answer is in impact.json.".to_string()),
            ],
        )
        .await;
    assert_eq!(drive, Drive::Succeeded);
    let sent = format!("{:?}", world.script().requests.lock().expect("lock"));
    assert!(sent.contains(refused), "the model is told why");
    let reader = world.database.reader().expect("reader");
    assert!(
        check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph)
            .expect("check")
            .is_empty()
    );
    let computed = impact_receipts(&reader, &run.to_string())
        .expect("receipts")
        .pop()
        .expect("an answer");
    assert_eq!(
        in_truths_words(world, &computed),
        truths_answer(&question["answer"]),
        "q042: the answer is the truth's"
    );

    // A model that answers from the PROCESS anyway: its answer fails its check by code.
    let nothing = json!({
        "start": process,
        "affected": [],
        "listed": [],
        "chain": [],
        "inferred_apart": [],
        "gaps": [{"entity": process, "missing": "OWNED_BY"}],
        "summary": "Nothing fails with Label Printing.",
    });
    let (run, drive) = world
        .run(
            impact,
            "INTERNAL",
            &text_of(question, "text"),
            vec![
                Turn::Calls(vec![("graph.impact".to_string(), from_the_process)]),
                Turn::Calls(vec![(
                    "artifact.write".to_string(),
                    json!({
                        "path": "impact.json",
                        "media_type": "application/json",
                        "content": nothing.to_string(),
                    }),
                )]),
                Turn::Text("The answer is in impact.json.".to_string()),
            ],
        )
        .await;
    assert_eq!(drive, Drive::Succeeded);
    let reader = world.database.reader().expect("reader");
    let problems = check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
    assert!(
        problems.iter().any(|p| p == "rubric: impact_not_read"),
        "{problems:?}"
    );
}

#[tokio::test]
async fn q26_w5s_impact_questions_are_answered_exactly_and_q25_never_with_confidential_data() {
    let started = std::time::Instant::now();
    let world = world().await;
    let built = started.elapsed();
    let impact = skill_package("impact-analysis");

    // What only CONFIDENTIAL documents hold: their ids and file names, and the names of the
    // entities only they name.
    let confidential: BTreeSet<String> = world
        .truth
        .classes
        .iter()
        .filter(|(_, class)| *class == "CONFIDENTIAL")
        .map(|(document, _)| document.clone())
        .collect();
    let mut withheld: BTreeSet<String> = confidential.clone();
    for ((document, _), added) in &world.added {
        if confidential.contains(document) {
            withheld.insert(added.source_id.clone());
        }
    }
    let internal_text: String = world
        .added
        .iter()
        .filter(|((document, _), _)| !confidential.contains(document))
        .map(|(_, added)| added.text.to_ascii_lowercase())
        .collect();
    for (_, names) in world.truth.entities.values() {
        for name in names {
            if !internal_text.contains(&name.to_ascii_lowercase()) {
                withheld.insert(name.clone());
            }
        }
    }
    assert!(
        withheld.len() > confidential.len() * 2,
        "names only CONFIDENTIAL documents give: {withheld:?}"
    );

    let questions = world.truth.value["questions"]
        .as_array()
        .expect("questions")
        .clone();
    assert!(questions.len() >= 50, "{} questions", questions.len());
    let mut confidential_seen = 0;
    for question in &questions {
        let id = text_of(question, "id");
        let class = text_of(question, "class");
        let start = text_of(question, "start");
        let (kind, names) = &world.truth.entities[&start];
        let (run, drive) = world
            .run(
                &impact,
                &class,
                &text_of(question, "text"),
                vec![
                    Turn::Calls(vec![(
                        "graph.impact".to_string(),
                        json!({"kind": kind, "name": names[0]}),
                    )]),
                    Turn::CopyImpact(false),
                    Turn::Text("The answer is in impact.json.".to_string()),
                ],
            )
            .await;
        assert_eq!(drive, Drive::Succeeded, "{id}");
        let reader = world.database.reader().expect("reader");
        let problems =
            check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
        assert!(
            problems.is_empty(),
            "{id}: the run check finds nothing: {problems:?}"
        );
        let computed = impact_receipts(&reader, &run.to_string())
            .expect("receipts")
            .pop()
            .expect("an answer");
        let found = in_truths_words(&world, &computed);
        let expected = truths_answer(&question["answer"]);
        assert_eq!(
            jaccard(
                &all_ids(&found["affected"]),
                &all_ids(&expected["affected"])
            ),
            1.0,
            "{id}: what is affected"
        );
        assert_eq!(found, expected, "{id}: the answer is the truth's");

        // Q25: an INTERNAL run is told nothing only CONFIDENTIAL documents hold, neither by a
        // tool nor in what its model is sent.
        let sent = format!("{:?}", world.script().requests.lock().expect("lock"));
        let told = computed.to_string();
        let leaked: Vec<&String> = withheld
            .iter()
            .filter(|word| sent.contains(word.as_str()) || told.contains(word.as_str()))
            .collect();
        if class == "INTERNAL" {
            assert!(leaked.is_empty(), "{id}: {leaked:?}");
            for relation in computed["relations"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(computed["inferred_apart"].as_array().into_iter().flatten())
            {
                assert_ne!(
                    world.truth.relations[&(
                        text_of(relation, "kind"),
                        world.truth_of(&text_of(relation, "from")),
                        world.truth_of(&text_of(relation, "to")),
                    )]
                        .2,
                    "CONFIDENTIAL",
                    "{id}"
                );
            }
        } else if !leaked.is_empty() {
            confidential_seen += 1;
        }
    }
    assert!(
        confidential_seen > 0,
        "a CONFIDENTIAL run is given what its class may read"
    );

    // A model that moves INFERRED relations into the chain is caught on the same data.
    let with_apart = questions
        .iter()
        .find(|q| {
            !q["answer"]["inferred_apart"]
                .as_array()
                .expect("apart")
                .is_empty()
        })
        .expect("a question with relations apart");
    let start = text_of(with_apart, "start");
    let (kind, names) = &world.truth.entities[&start];
    let (run, drive) = world
        .run(
            &impact,
            &text_of(with_apart, "class"),
            &text_of(with_apart, "text"),
            vec![
                Turn::Calls(vec![(
                    "graph.impact".to_string(),
                    json!({"kind": kind, "name": names[0]}),
                )]),
                Turn::CopyImpact(true),
                Turn::Text("The answer is in impact.json.".to_string()),
            ],
        )
        .await;
    assert_eq!(drive, Drive::Succeeded);
    let reader = world.database.reader().expect("reader");
    let problems = check_run(&reader, &world.dir, &run.to_string(), &RecordedGraph).expect("check");
    for wanted in [
        "rubric: inferred_in_chain",
        "rubric: chain_not_as_recorded",
        "rubric: impact_differs",
    ] {
        assert!(
            problems.iter().any(|p| p == wanted),
            "{wanted}: {problems:?}"
        );
    }

    a_summary_names_the_answers_entities(&world, &impact, &questions, &withheld).await;
    only_proposed_starts_are_refused(&world, &impact, &questions).await;
    println!(
        "W5: end state built in {built:?}; {} questions answered in {:?}",
        questions.len(),
        started.elapsed() - built
    );
}
