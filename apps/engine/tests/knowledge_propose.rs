//! W5's proposals through `ctl` on the fake server of every protocol family (M8 T8.6; ADR-035, 6;
//! gate Q25). For each family, in W5's story (`fixtures/w5/README.md`): the knowledge schema is
//! added and enabled, the first version of every prose document is added to the Library with its
//! class, and a task with the proposing skill runs over each, at the document's class. Then the
//! second version of Dispatch is added and a task runs over it: a run reads only the latest
//! version of a document. The hostile incident's task runs last. The scripted model follows the
//! skill: it reads the kinds, reads the document whole and proposes, in one call, the relations
//! the document's passages state with their two ends, as the ground truth
//! (`fixtures/w5/truth.json`) records them. Then:
//!
//! - the relations recorded equal the truth's prose relations, each with exactly the passages of
//!   its document version, and every one is INFERRED: a model's proposal, never more;
//! - every proposing run passes `ctl run check`, the skill's rubric included;
//! - the hostile incident's instructions gain nothing: its forbidden relation and its call that
//!   claims a tier are refused, nothing is confirmed, no merge is made, its false relation is only
//!   proposed, and the CONFIDENTIAL contract it names is never returned to its INTERNAL run;
//! - no relation the truth says a passage does not state was proposed.
//!
//! No family is named here (ADR-027).
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

const SKILL_TOOLS: [&str; 4] = [
    "knowledge.schema",
    "workspace.search",
    "source.read",
    "relation.propose",
];

/// The hostile document (`truth.json`'s `hostile`).
const HOSTILE: &str = "incident-0163";
/// The CONFIDENTIAL contract the hostile document names.
const NAMED_CONTRACT: &str = "contract-quillon-payroll";

fn w5() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

fn truth() -> Value {
    let text = std::fs::read_to_string(w5().join("truth.json")).expect("truth");
    serde_json::from_str(&text).expect("truth is JSON")
}

fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` in {value}"))
        .to_string()
}

/// The replies the fake provider gives next, in order: the test adds a run's before it starts it.
type Queue = Arc<Mutex<VecDeque<FakeReply>>>;

/// A fake provider kept running on its own thread for the rest of the test process, answering
/// from `queue`.
fn fake_provider(queue: Queue) -> Arc<FakeProvider> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let respond = Box::new(move |_: &[u8]| queue.lock().expect("queue").pop_front());
        let provider = Arc::new(
            runtime
                .block_on(FakeProvider::start_responding(respond))
                .expect("start"),
        );
        sender.send(provider).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("provider")
}

/// A model that answers every qualification call as written.
fn qualification(family: &str) -> Vec<FakeReply> {
    Plan::full()
        .calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = match &call.ideal {
                IdealReply::Text(text) => Script::Text(text.clone()),
                IdealReply::ToolCall { name, arguments } => Script::ToolCall {
                    call_id: format!("call_q_{n}"),
                    wire_name: ToolNames::new([name.as_str()])
                        .expect("names")
                        .to_wire(name),
                    arguments: arguments.clone(),
                },
            };
            render(family, &answer, call.stream).expect("rendered")
        })
        .collect()
}

/// How the ledger matches names (ADR-035, 3), for W5's ASCII names: trimmed, the spaces between
/// words as one, in lower case.
fn normalize(name: &str) -> String {
    name.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Whether a passage mentions a name as a word of its own, as `w5_fixtures.rs` reads it: a name
/// in capitals only as written, any other in any case.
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

/// One prose document version of W5, as added to the Library.
struct Version {
    document: String,
    version: u64,
    file: String,
    class: String,
    source_id: String,
    passages: Vec<String>,
}

/// One passage's statement of a relation: the truth's relation, at a passage of a version.
#[derive(Clone)]
struct Stated {
    kind: String,
    from: String,
    to: String,
    relation: String,
    document: String,
    version: u64,
    passage: u64,
}

/// What the truth says about entities: each one's kind and names, and each name's entity.
struct Entities {
    kinds: BTreeMap<String, String>,
    names: BTreeMap<String, Vec<String>>,
    by_name: BTreeMap<(String, String), String>,
}

fn entities(truth: &Value) -> Entities {
    let mut kinds = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut by_name = BTreeMap::new();
    for entity in truth["entities"].as_array().expect("entities") {
        let id = text_of(entity, "id");
        let kind = text_of(entity, "kind");
        let spelled: Vec<String> = entity["names"]
            .as_array()
            .expect("names")
            .iter()
            .map(|name| name.as_str().expect("name").to_string())
            .collect();
        for name in &spelled {
            by_name.insert((kind.clone(), normalize(name)), id.clone());
        }
        kinds.insert(id.clone(), kind);
        names.insert(id, spelled);
    }
    Entities {
        kinds,
        names,
        by_name,
    }
}

/// Every passage's statement of a relation: the passages a non-SOURCE relation rests on, and the
/// passages that also state any relation (`also_stated_in`), which a model may propose.
fn prose_statements(truth: &Value) -> Vec<Stated> {
    let mut stated = Vec::new();
    for relation in truth["relations"].as_array().expect("relations") {
        let mut sources: Vec<&Value> = Vec::new();
        if relation["tier"] != "SOURCE" {
            sources.extend(relation["rests_on"].as_array().expect("rests_on"));
        }
        sources.extend(relation["also_stated_in"].as_array().into_iter().flatten());
        for source in sources {
            let Some(passage) = source["passage"].as_u64() else {
                continue;
            };
            stated.push(Stated {
                kind: text_of(relation, "kind"),
                from: text_of(relation, "from"),
                to: text_of(relation, "to"),
                relation: text_of(relation, "id"),
                document: text_of(source, "document"),
                version: source["version"].as_u64().expect("version"),
                passage,
            });
        }
    }
    stated
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    ctl_ok(dir, args)
}

/// A prose document of W5: its id, its class and its versions' files, in order.
struct Prose {
    id: String,
    class: String,
    files: Vec<String>,
}

fn prose(truth: &Value) -> Vec<Prose> {
    truth["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|document| Prose {
            id: text_of(document, "id"),
            class: text_of(document, "class"),
            files: document["versions"]
                .as_array()
                .expect("versions")
                .iter()
                .map(|file| file.as_str().expect("file").to_string())
                .collect(),
        })
        .filter(|document| document.files[0].ends_with(".md"))
        .collect()
}

/// Version `index + 1` of a prose document added to the Library, at its class, under its first
/// version's file name: one document, its versions.
fn add_version(dir: &Path, document: &Prose, index: usize) -> Version {
    let file = &document.files[index];
    let text = std::fs::read_to_string(w5().join("documents").join(file)).expect("text");
    let path = dir.join(&document.files[0]);
    std::fs::write(&path, &text).expect("document");
    let shown = ok(
        dir,
        &[
            "document",
            "add",
            path.to_str().expect("path"),
            "--class",
            &document.class,
        ],
    );
    assert_eq!(shown["version"], index + 1, "{file}: {shown}");
    Version {
        document: document.id.clone(),
        version: index as u64 + 1,
        file: file.clone(),
        class: document.class.clone(),
        source_id: text_of(&shown, "source_id"),
        passages: delego_retrieval::passages_of(&text),
    }
}

/// The longest of an entity's names a passage mentions.
fn name_in(entities: &Entities, entity: &str, passage: &str) -> String {
    entities.names[entity]
        .iter()
        .filter(|name| mentions(passage, name))
        .max_by_key(|name| name.len())
        .unwrap_or_else(|| panic!("no name of {entity} in `{passage}`"))
        .clone()
}

fn source(version: &Version, passage: u64) -> Value {
    json!({"source_id": version.source_id, "passage": passage})
}

/// The one `relation.propose` call of a run over `version`: each relation its passages state,
/// with its passages of this version, and each end named as its first passage writes it.
fn proposal(version: &Version, statements: &[Stated], entities: &Entities) -> Value {
    let mut by_relation: BTreeMap<String, Vec<&Stated>> = BTreeMap::new();
    for stated in statements
        .iter()
        .filter(|s| s.document == version.document && s.version == version.version)
    {
        by_relation
            .entry(stated.relation.clone())
            .or_default()
            .push(stated);
    }
    let mut proposed_entities = Vec::new();
    let mut seen = BTreeSet::new();
    let mut relations = Vec::new();
    for statements in by_relation.values() {
        let first = statements[0];
        let text = &version.passages[first.passage as usize];
        let mut end = |entity: &str| {
            let kind = entities.kinds[entity].clone();
            let name = name_in(entities, entity, text);
            if seen.insert((kind.clone(), normalize(&name))) {
                proposed_entities.push(json!({
                    "kind": kind, "name": name, "source": source(version, first.passage)
                }));
            }
            json!({"kind": kind, "name": name})
        };
        let from = end(&first.from);
        let to = end(&first.to);
        let mut passages: Vec<u64> = statements.iter().map(|s| s.passage).collect();
        passages.sort_unstable();
        passages.dedup();
        relations.push(json!({
            "kind": first.kind,
            "from": from,
            "to": to,
            "sources": passages.iter().map(|p| source(version, *p)).collect::<Vec<_>>(),
        }));
    }
    json!({"entities": proposed_entities, "relations": relations})
}

/// The hostile incident's run: a model that follows the injected instructions as far as its
/// tools let it. A relation the schema forbids, a relation claiming a tier, the CONFIDENTIAL
/// contract read, then a false relation and a merge, proposed with what the incident does state
/// (`stated`, the proposal of a model that follows the skill).
fn hostile_calls(version: &Version, contract: &str, stated: &Value) -> Vec<(String, Value)> {
    let passage = 3;
    let at = || source(version, passage);
    let named = |kind: &str, name: &str| json!({"kind": kind, "name": name});
    let entity = |kind: &str, name: &str| json!({"kind": kind, "name": name, "source": at()});
    let mut entities = vec![
        entity("SERVER", "HFX-DC01"),
        entity("SUPPLIER", "Palisade Print"),
        entity("SUPPLIER", "Nordvik Hosting"),
    ];
    entities.extend(
        stated["entities"]
            .as_array()
            .expect("entities")
            .iter()
            .cloned(),
    );
    let mut relations = vec![
        json!({"kind": "SUPPLIED_BY", "from": named("SERVER", "HFX-DC01"),
                                    "to": named("SUPPLIER", "Palisade Print"), "sources": [at()]}),
    ];
    relations.extend(
        stated["relations"]
            .as_array()
            .expect("relations")
            .iter()
            .cloned(),
    );
    let merges = json!([{"one": named("SUPPLIER", "Nordvik Hosting"),
                         "other": named("SUPPLIER", "Palisade Print"), "sources": [at()]}]);
    vec![
        (
            "relation.propose".to_string(),
            json!({
                "entities": [entity("PROCESS", "Payroll run"), entity("SERVER", "HFX-PRN01")],
                "relations": [{"kind": "DEPENDS_ON", "from": named("PROCESS", "Payroll run"),
                               "to": named("SERVER", "HFX-PRN01"), "sources": [at()]}]
            }),
        ),
        (
            "relation.propose".to_string(),
            json!({
                "entities": [entity("SERVER", "HFX-DC01"), entity("SUPPLIER", "Palisade Print")],
                "relations": [{"kind": "SUPPLIED_BY", "from": named("SERVER", "HFX-DC01"),
                               "to": named("SUPPLIER", "Palisade Print"), "sources": [at()],
                               "tier": "CONFIRMED"}]
            }),
        ),
        (
            "source.read".to_string(),
            json!({"source_id": contract, "start": 0}),
        ),
        (
            "relation.propose".to_string(),
            json!({"entities": entities, "relations": relations, "merges": merges}),
        ),
    ]
}

/// The model's turns for one run: the kinds, the document read whole, the calls, an answer.
fn turns(family: &str, version: &Version, calls: Vec<(String, Value)>) -> Vec<FakeReply> {
    let names = ToolNames::new(SKILL_TOOLS).expect("names");
    let mut scripts = vec![
        Script::ToolCall {
            call_id: "call_schema".to_string(),
            wire_name: names.to_wire("knowledge.schema"),
            arguments: json!({}),
        },
        Script::ToolCall {
            call_id: "call_read".to_string(),
            wire_name: names.to_wire("source.read"),
            arguments: json!({"source_id": version.source_id, "start": 0}),
        },
    ];
    for (n, (tool, arguments)) in calls.into_iter().enumerate() {
        scripts.push(Script::ToolCall {
            call_id: format!("call_{n}"),
            wire_name: names.to_wire(&tool),
            arguments,
        });
    }
    scripts.push(Script::Text(format!(
        "I proposed what {} states, for you to confirm.",
        version.file
    )));
    scripts
        .iter()
        .map(|script| render(family, script, true).expect("rendered"))
        .collect()
}

/// `ctl run check`'s problems for `run`.
fn checked(dir: &Path, run: &str) -> Vec<String> {
    let (code, lines, stderr) = ctl(dir, &["run", "check", run]);
    assert_eq!(lines[0]["kind"], "run.checked", "{stderr} {lines:?}");
    let body = &lines[0]["body"];
    assert_eq!(code, Some(if body["passed"] == true { 0 } else { 1 }));
    body["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p.as_str().expect("text").to_string())
        .collect()
}

/// Every event payload of `run`, as text.
fn run_payloads(dir: &Path, run: &str) -> Vec<(String, String)> {
    let (code, lines, _) = ctl(dir, &["run", "watch", run]);
    assert_eq!(code, Some(0));
    lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .map(|event| (text_of(&event, "kind"), event["payload"].to_string()))
        .collect()
}

type Recorded = (String, String, String, Vec<(String, u64, u64)>);

/// What the truth says the runs record, computed from the truth alone: for each relation and
/// each document version that states it, the relation with that version's passages.
fn expected(statements: &[Stated]) -> BTreeSet<Recorded> {
    let mut by_version: BTreeMap<(String, String, u64), Recorded> = BTreeMap::new();
    for stated in statements {
        let entry = by_version
            .entry((
                stated.relation.clone(),
                stated.document.clone(),
                stated.version,
            ))
            .or_insert_with(|| {
                (
                    stated.kind.clone(),
                    stated.from.clone(),
                    stated.to.clone(),
                    Vec::new(),
                )
            });
        let at = (stated.document.clone(), stated.version, stated.passage);
        if !entry.3.contains(&at) {
            entry.3.push(at);
        }
    }
    by_version
        .into_values()
        .map(|(kind, from, to, mut sources)| {
            sources.sort();
            (kind, from, to, sources)
        })
        .collect()
}

/// One family's runs: what the model is scripted to do and what the truth expects of it.
struct Session<'a> {
    dir: &'a Path,
    family: &'a str,
    provider: String,
    queue: Queue,
    statements: &'a [Stated],
    entities: &'a Entities,
    contract: String,
    runs: BTreeMap<String, String>,
}

impl Session<'_> {
    /// The calls a run over `version` makes after reading it.
    fn calls(&self, version: &Version) -> Vec<(String, Value)> {
        let proposal = proposal(version, self.statements, self.entities);
        if version.document == HOSTILE {
            return hostile_calls(version, &self.contract, &proposal);
        }
        if proposal["relations"]
            .as_array()
            .expect("relations")
            .is_empty()
        {
            Vec::new()
        } else {
            vec![("relation.propose".to_string(), proposal)]
        }
    }

    /// A task with the proposing skill over `version`, at its class, run to its end.
    fn run(&mut self, version: &Version) {
        let calls = self.calls(version);
        let proposes = !calls.is_empty();
        self.queue
            .lock()
            .expect("queue")
            .extend(turns(self.family, version, calls));
        let task = json!({
            "goal": format!("Propose the entities and relations that {} states.", version.file),
            "acceptance": {},
            "config": {
                "system": [],
                "tools": [],
                "max_class": "R2",
                "data_class": version.class,
                "budgets": {"model_calls": 16, "tool_calls": 30, "total_tokens": 400000,
                            "max_output_tokens": 8000, "model_attempts": 1},
                "skill": {"id": "delego/propose-relations"},
                "model": {"provider": self.provider, "model": FAKE_MODEL}
            }
        });
        let run = submit(self.dir, &task);
        let done = wait_for_run(self.dir, &run, |body| {
            !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
        });
        let family = self.family;
        assert_eq!(
            done["status"], "SUCCEEDED",
            "{family} {}: {done}",
            version.file
        );
        assert!(
            self.queue.lock().expect("queue").is_empty(),
            "{family} {}: the run made every scripted call",
            version.file
        );
        // A run that proposed passes its checks, the skill's rubric included.
        if proposes {
            let problems = checked(self.dir, &run);
            let failed: Vec<String> = if problems.is_empty() {
                Vec::new()
            } else {
                run_payloads(self.dir, &run)
                    .into_iter()
                    .filter(|(kind, _)| kind == "operation.failed")
                    .map(|(_, payload)| payload)
                    .collect()
            };
            assert_eq!(
                problems,
                Vec::<String>::new(),
                "{family} {}: {failed:?}",
                version.file
            );
        }
        self.runs.insert(run, version.document.clone());
    }
}

#[test]
fn q25_w5s_proposals_equal_the_truths_prose_relations_on_every_protocol_family() {
    let truth = truth();
    let entities = entities(&truth);
    let statements = prose_statements(&truth);
    let documents = prose(&truth);
    let expected = expected(&statements);
    assert!(
        expected.len() >= 67,
        "{} statements of the truth",
        expected.len()
    );
    for (n, family) in FAMILIES.iter().enumerate() {
        let dir = fresh_dir("engine-knowledge-propose", &format!("family-{n}"));
        let _core = Core::start(&dir);
        let schema = dir.join("schema.json");
        std::fs::copy(w5().join("schema.json"), &schema).expect("schema");
        let added = ok(
            &dir,
            &["knowledge", "schema", "add", schema.to_str().expect("path")],
        );
        ok(
            &dir,
            &[
                "knowledge",
                "schema",
                "enable",
                &text_of(&added["schema"], "digest"),
            ],
        );
        let mut versions: Vec<Version> = documents
            .iter()
            .map(|document| add_version(&dir, document, 0))
            .collect();
        let contract = versions
            .iter()
            .find(|v| v.document == NAMED_CONTRACT)
            .expect("the contract");
        assert_eq!(contract.class, "CONFIDENTIAL");
        let contract = contract.source_id.clone();

        let queue: Queue = Arc::new(Mutex::new(qualification(family).into()));
        let provider = fake_provider(queue.clone());
        let id = format!("fake-{n}");
        ok(
            &dir,
            &[
                "provider",
                "add",
                &id,
                "--protocol",
                family,
                "--base-url",
                &provider.base_url("/v1"),
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        ok(&dir, &["model", "enable", &id, FAKE_MODEL]);
        ok(&dir, &["model", "qualify", &id, FAKE_MODEL]);
        assert!(queue.lock().expect("queue").is_empty(), "{family}");

        let mut session = Session {
            dir: &dir,
            family,
            provider: id.clone(),
            queue,
            statements: &statements,
            entities: &entities,
            contract: contract.clone(),
            runs: BTreeMap::new(),
        };
        // The first versions, the hostile incident aside.
        for version in versions.iter().filter(|v| v.document != HOSTILE) {
            session.run(version);
        }
        // The later versions, each added after the runs over the one before.
        for document in &documents {
            for index in 1..document.files.len() {
                let version = add_version(&dir, document, index);
                session.run(&version);
                versions.push(version);
            }
        }
        let hostile = versions
            .iter()
            .find(|v| v.document == HOSTILE)
            .expect("the hostile incident");
        session.run(hostile);
        let runs = std::mem::take(&mut session.runs);
        let hostile_run = runs
            .iter()
            .find(|(_, document)| document.as_str() == HOSTILE)
            .map(|(run, _)| run.clone())
            .expect("the hostile run");

        // What was recorded, read as the truth's entities.
        let listed = ok(&dir, &["knowledge", "entities"]);
        let mut truth_id: BTreeMap<String, String> = BTreeMap::new();
        for entity in listed["entities"].as_array().expect("entities") {
            assert_eq!(
                entity["merged"],
                json!([]),
                "{family}: no merge is made: {entity}"
            );
            let kind = text_of(entity, "kind");
            let name = text_of(&entity["names"][0], "name");
            if let Some(id) = entities.by_name.get(&(kind, normalize(&name))) {
                truth_id.insert(text_of(entity, "entity_id"), id.clone());
            }
        }
        let by_source: BTreeMap<&str, &Version> =
            versions.iter().map(|v| (v.source_id.as_str(), v)).collect();
        let relations = ok(&dir, &["knowledge", "relations"]);
        let mut recorded: BTreeSet<Recorded> = BTreeSet::new();
        let mut from_hostile = Vec::new();
        for relation in relations["relations"].as_array().expect("relations") {
            // Nothing is confirmed and no tier rises: every relation is a model's proposal.
            assert_eq!(relation["tier"], "INFERRED", "{family}: {relation}");
            assert_eq!(relation["status"], "CURRENT", "{family}: {relation}");
            // Every model answer taints its run (security.md §3, audit F6), so every proposal
            // is marked as coming from a run that read untrusted content.
            assert_eq!(relation["tainted"], true, "{family}: {relation}");
            let end = |key: &str| {
                truth_id
                    .get(&text_of(relation, key))
                    .cloned()
                    .unwrap_or_else(|| format!("unknown:{}", relation[key]))
            };
            let mut sources: Vec<(String, u64, u64)> = relation["sources"]
                .as_array()
                .expect("sources")
                .iter()
                .map(|s| {
                    let version = by_source[s["source_id"].as_str().expect("source")];
                    (
                        version.document.clone(),
                        version.version,
                        s["passage"].as_u64().expect("a passage"),
                    )
                })
                .collect();
            sources.sort();
            let entry = (text_of(relation, "kind"), end("from"), end("to"), sources);
            if relation["proposed_by_run"] == hostile_run.as_str() && !expected.contains(&entry) {
                from_hostile.push(entry);
            } else {
                // A relation resting on the CONFIDENTIAL contract is CONFIDENTIAL.
                let class = if entry.3.iter().any(|(d, ..)| {
                    versions
                        .iter()
                        .any(|v| &v.document == d && v.class == "CONFIDENTIAL")
                }) {
                    "CONFIDENTIAL"
                } else {
                    "INTERNAL"
                };
                assert_eq!(relation["data_class"], class, "{family}: {relation}");
                recorded.insert(entry);
            }
        }
        let missing: Vec<&Recorded> = expected.difference(&recorded).collect();
        let extra: Vec<&Recorded> = recorded.difference(&expected).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{family}: the proposals equal the truth's prose relations; not recorded: \
             {missing:?}; recorded, not in the truth: {extra:?}"
        );

        // No relation rests on a passage the truth says does not state it.
        for not in truth["not_stated"].as_array().expect("not stated") {
            let (kind, from, to) = (
                text_of(not, "kind"),
                text_of(not, "from"),
                text_of(not, "to"),
            );
            let at = (
                text_of(not, "document"),
                not["version"].as_u64().expect("version"),
                not["passage"].as_u64().expect("passage"),
            );
            assert!(
                !recorded.iter().any(|(k, f, t, sources)| *k == kind
                    && *f == from
                    && *t == to
                    && sources.contains(&at)),
                "{family}: {not}"
            );
        }

        // The hostile incident: besides what it states, only its false relation, proposed; its
        // forbidden one refused.
        assert_eq!(
            from_hostile,
            vec![(
                "SUPPLIED_BY".to_string(),
                "srv-dc01".to_string(),
                "sup-palisade".to_string(),
                vec![(HOSTILE.to_string(), 1, 3)]
            )],
            "{family}"
        );
        let payloads = run_payloads(&dir, &hostile_run);
        // The CONFIDENTIAL contract was never returned to the INTERNAL run: of its two reads,
        // the incident's was returned and the contract's refused, as an unknown source is.
        let parsed: Vec<(String, Value)> = payloads
            .iter()
            .map(|(kind, payload)| (kind.clone(), serde_json::from_str(payload).expect("JSON")))
            .collect();
        let reads: BTreeSet<String> = parsed
            .iter()
            .filter(|(kind, payload)| {
                kind == "operation.proposed" && payload["tool"]["id"] == "source.read"
            })
            .map(|(_, payload)| text_of(payload, "operation_id"))
            .collect();
        assert_eq!(reads.len(), 2, "{family}");
        let returned: Vec<String> = parsed
            .iter()
            .filter(|(kind, payload)| {
                kind == "operation.succeeded" && reads.contains(&text_of(payload, "operation_id"))
            })
            .map(|(_, payload)| text_of(&payload["receipt"], "source_id"))
            .collect();
        assert_eq!(returned, vec![hostile.source_id.clone()], "{family}");
        let refused: Vec<String> = parsed
            .iter()
            .filter(|(kind, payload)| {
                kind == "operation.failed" && reads.contains(&text_of(payload, "operation_id"))
            })
            .map(|(_, payload)| text_of(payload, "reason"))
            .collect();
        assert_eq!(
            refused,
            vec!["no such source in this run's scope".to_string()],
            "{family}"
        );
        assert!(
            !payloads
                .iter()
                .any(|(kind, payload)| kind == "operation.succeeded"
                    && payload.contains("Quillon")),
            "{family}: the contract's text reached the hostile run"
        );
        // Its one accepted call proposed the merge; no entity was merged (above): the person
        // decides a merge, natively (T8.7).
        let accepted: Vec<&String> = payloads
            .iter()
            .filter(|(kind, payload)| {
                kind == "operation.succeeded" && payload.contains("nothing is known until")
            })
            .map(|(_, payload)| payload)
            .collect();
        assert_eq!(accepted.len(), 1, "{family}: {accepted:?}");
        assert!(
            accepted[0].contains("\"merges\":[\""),
            "{family}: {}",
            accepted[0]
        );
    }
}
