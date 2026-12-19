//! W5 end to end through `ctl` on the fake server of every protocol family (M8 T8.9; gates Q25
//! and Q26). For each family, in W5's story (`fixtures/w5/README.md`), as a person makes it:
//!
//! 1. the knowledge schema is added and enabled, every document's first version is added to the
//!    Library at its class, and the four tables are imported with W5's maps (SOURCE);
//! 2. the Cartographer is fanned out over the prose documents, two plans of at most 16 items, one
//!    item per document, at the document's class: each run reads its document and proposes what
//!    its passages state (INFERRED), the hostile incident's run as far as its tools let it;
//! 3. a scripted person decides what waits, document by document: confirms the true proposals in
//!    one batch each, after its preview; rejects a proposal the truth lacks and one that repeats a
//!    relation already known; leaves the truth's INFERRED ones waiting; rejects the hostile
//!    merge;
//! 4. the second versions come: the table's is imported, the Cartographer reads Dispatch's, and
//!    the person decides again. Each relation that needs a look is caught, exactly the truth's;
//!    the person says those the second version still states still hold, and merges the two
//!    names of one supplier. The records are then the truth's end state;
//! 5. the Analyst answers W5's 84 questions, fanned out in plans of 12, each at its class: every
//!    run passes its check by code (its plan succeeds only then), and what Core computed is the
//!    truth's answer. An INTERNAL run's model is sent nothing only CONFIDENTIAL documents hold.
//!
//! The model is one fake per family shared by every run: it answers a request from the turns of
//! the run it belongs to, found by a marker only that run's requests hold (its item, or its
//! task's goal), and copies the chain from the `graph.impact` answer in the request itself, as
//! the skill says. No family is named here (ADR-027). A development build (`dev-approvals`,
//! `dev-fakes`): the person's decisions go through `ctl`, the window's part is tested elsewhere.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use delego_skills::acceptance::impact_receipts;
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The hostile document (`truth.json`'s `hostile`).
const HOSTILE: &str = "incident-0163";
/// The CONFIDENTIAL contract the hostile document names.
const NAMED_CONTRACT: &str = "contract-quillon-payroll";
/// The Cartographer's brief, each step's: its item names the document.
const MAP_GOAL: &str = "Propose the entities and relations that the document your item names states, each on the passage that states it.";
/// The Analyst's brief, each step's: its item asks the question.
const ASK_GOAL: &str = "Answer the impact question your item asks.";
/// The most items one fan-out step has (`delego_ledger::PLAN_FAN_OUT_ITEMS_MAX`).
const ITEMS_MAX: usize = 12;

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

/// A relation as the truth names it: its kind and the truth's ids of its two ends.
type Key = (String, String, String);

/// W5's truth, as the test reads it.
struct Truth {
    value: Value,
    /// Entity id → (kind, names).
    entities: BTreeMap<String, (String, Vec<String>)>,
    /// (kind, normalized name) → entity id.
    by_name: BTreeMap<(String, String), String>,
    /// Document id → class.
    classes: BTreeMap<String, String>,
    /// Document id → its versions' files, in order.
    files: BTreeMap<String, Vec<String>>,
    /// The documents in the truth's order.
    order: Vec<String>,
    /// Relation → (relation id, tier, class).
    relations: BTreeMap<Key, (String, String, String)>,
    /// The relations one of whose documents has a newer version they do not rest on.
    needs_look: BTreeSet<String>,
    /// The non-SOURCE relations that rest on both versions of a document: proposed from the
    /// first, looked at against the second.
    still_stated: BTreeSet<String>,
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
            by_name.insert((kind.clone(), normalize(name)), id.clone());
        }
        entities.insert(id, (kind, names));
    }
    let mut classes = BTreeMap::new();
    let mut files = BTreeMap::new();
    let mut order = Vec::new();
    for document in value["documents"].as_array().expect("documents") {
        let id = text_of(document, "id");
        classes.insert(id.clone(), text_of(document, "class"));
        files.insert(id.clone(), strings(&document["versions"]));
        order.push(id);
    }
    let mut relations = BTreeMap::new();
    let mut needs_look = BTreeSet::new();
    let mut still_stated = BTreeSet::new();
    for relation in value["relations"].as_array().expect("relations") {
        let id = text_of(relation, "id");
        let rests_on: BTreeSet<(String, u64)> = relation["rests_on"]
            .as_array()
            .expect("rests_on")
            .iter()
            .map(|at| {
                (
                    text_of(at, "document"),
                    at["version"].as_u64().expect("version"),
                )
            })
            .collect();
        if rests_on.iter().any(|(document, _)| {
            !rests_on.contains(&(document.clone(), files[document].len() as u64))
        }) {
            needs_look.insert(id.clone());
        }
        if relation["tier"] != "SOURCE"
            && rests_on.iter().any(|(document, version)| {
                *version == 1 && rests_on.contains(&(document.clone(), 2))
            })
        {
            still_stated.insert(id.clone());
        }
        let class = if rests_on
            .iter()
            .any(|(document, _)| classes[document] == "CONFIDENTIAL")
        {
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
            (id, text_of(relation, "tier"), class.to_string()),
        );
    }
    Truth {
        value,
        entities,
        by_name,
        classes,
        files,
        order,
        relations,
        needs_look,
        still_stated,
    }
}

/// One passage's statement of a relation: the passages a non-SOURCE relation rests on, and the
/// passages that also state any relation (`also_stated_in`), which a model may propose.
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

fn statements(truth: &Truth) -> Vec<Stated> {
    let mut stated = Vec::new();
    for relation in truth.value["relations"].as_array().expect("relations") {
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

/// A document version added to the Library.
#[derive(Clone)]
struct Version {
    document: String,
    version: u64,
    /// Its first version's file name: one document, its versions.
    file: String,
    class: String,
    source_id: String,
    passages: Vec<String>,
}

/// Version `version` of `document` added to the Library at its class, under its first
/// version's file name.
fn add_version(dir: &Path, truth: &Truth, document: &str, version: u64) -> Version {
    let files = &truth.files[document];
    let text = std::fs::read_to_string(w5().join("documents").join(&files[version as usize - 1]))
        .expect("text");
    let path = dir.join(&files[0]);
    std::fs::write(&path, &text).expect("document");
    let class = truth.classes[document].clone();
    let shown = ctl_ok(
        dir,
        &[
            "document",
            "add",
            path.to_str().expect("path"),
            "--class",
            &class,
        ],
    );
    assert_eq!(shown["version"], version, "{document}: {shown}");
    Version {
        document: document.to_string(),
        version,
        file: files[0].clone(),
        class,
        source_id: text_of(&shown, "source_id"),
        passages: delego_retrieval::passages_of(&text),
    }
}

/// `document`'s version imported with W5's maps for it, as the person maps its columns.
fn import(dir: &Path, truth: &Truth, version: &Version) {
    let maps: Vec<Value> = truth.value["imports"]
        .as_array()
        .expect("imports")
        .iter()
        .filter(|import| import["document"] == version.document.as_str())
        .map(|import| json!({"from": import["from"], "to": import["to"], "relation": import["relation"]}))
        .collect();
    assert!(!maps.is_empty(), "{}", version.document);
    let file = dir.join(format!(
        "{}.v{}.map.json",
        version.document, version.version
    ));
    std::fs::write(&file, json!({ "maps": maps }).to_string()).expect("map file");
    let imported = ctl_ok(
        dir,
        &[
            "knowledge",
            "import",
            &version.source_id,
            file.to_str().expect("path"),
        ],
    );
    assert!(
        imported["plan"]["relations_new"].as_u64().is_some(),
        "{imported}"
    );
}

static CALLS: AtomicUsize = AtomicUsize::new(0);

fn call(tool: &str, arguments: Value) -> Script {
    Script::ToolCall {
        call_id: format!("call_w5_{}", CALLS.fetch_add(1, Ordering::SeqCst)),
        wire_name: ToolNames::new([tool]).expect("names").to_wire(tool),
        arguments,
    }
}

/// One turn of a run: what the model answers, made from the request's body when it comes.
type Turn = Box<dyn FnOnce(&str) -> Script + Send>;

fn fixed(script: Script) -> Turn {
    Box::new(move |_| script)
}

/// The turns of the run whose requests hold `marker`, in order, and the bodies it was sent.
struct Route {
    marker: String,
    turns: VecDeque<Turn>,
    sent: Vec<String>,
}

type Routes = Arc<Mutex<Vec<Route>>>;

/// A model that answers every qualification call as written.
fn qualification(family: &str) -> VecDeque<FakeReply> {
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

/// Runs `start` on its own thread's runtime and keeps what it made serving for the rest of the
/// test process.
fn serving<T: Send + Sync + 'static, F: std::future::Future<Output = T> + Send + 'static>(
    start: impl FnOnce() -> F + Send + 'static,
) -> Arc<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let made = Arc::new(runtime.block_on(start()));
        sender.send(made).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("started")
}

/// The fake model every run of a family shares: a request goes to the route whose marker it
/// holds, else to the qualification's turns.
fn model(family: &'static str) -> (Arc<FakeProvider>, Routes) {
    let routes: Routes = Arc::new(Mutex::new(Vec::new()));
    let shared = routes.clone();
    let mut qualification = qualification(family);
    let provider = serving(move || async move {
        FakeProvider::start_responding(Box::new(move |body| {
            let body = String::from_utf8_lossy(body).to_string();
            let mut routes = shared.lock().expect("routes");
            match routes.iter_mut().find(|route| body.contains(&route.marker)) {
                Some(route) => {
                    let turn = route.turns.pop_front()?;
                    let script = turn(&body);
                    route.sent.push(body);
                    Some(render(family, &script, true).expect("rendered"))
                }
                None => qualification.pop_front(),
            }
        }))
        .await
        .expect("provider")
    });
    (provider, routes)
}

/// The marker only the requests of item `n` of step `key` hold: the item's own sentence.
fn item_marker(key: &str, n: usize) -> String {
    format!("This run works on item {n} of step `{key}`")
}

/// Every string and object of a JSON value, depth first.
fn walk<'a>(value: &'a Value, seen: &mut dyn FnMut(&'a Value)) {
    seen(value);
    match value {
        Value::Array(items) => items.iter().for_each(|item| walk(item, seen)),
        Value::Object(fields) => fields.values().for_each(|item| walk(item, seen)),
        _ => {}
    }
}

/// The last `graph.impact` answer a request holds, however its family writes a tool's result:
/// an object, or a text that holds one.
fn impact_answer_in(body: &str) -> Value {
    let request: Value = serde_json::from_str(body).expect("a JSON request");
    let mut found = None;
    let is_answer = |value: &Value| {
        value.get("affected").is_some()
            && value.get("inferred_apart").is_some()
            && value.get("start").is_some()
    };
    walk(&request, &mut |value| {
        if is_answer(value) {
            found = Some(value.clone());
        } else if let Some(text) = value.as_str()
            && let Some(at) = text.find('{')
            && let Some(Ok(parsed)) = serde_json::Deserializer::from_str(&text[at..])
                .into_iter::<Value>()
                .next()
            && is_answer(&parsed)
        {
            found = Some(parsed);
        }
    });
    found.unwrap_or_else(|| panic!("no graph.impact answer in the request"))
}

/// The answer the skill writes from a chain Core computed: its ids, copied.
fn copied(computed: &Value) -> Value {
    let ids = |key: &str| -> Vec<Value> {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|item| item["id"].clone())
            .collect()
    };
    let names = |key: &str| -> String {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|entity| entity["names"][0].as_str().expect("a name"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let chain: Vec<Value> = computed["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|relation| {
            json!({"relation": relation["id"], "tier": relation["tier"],
                   "source_changed": relation["needs_look"]})
        })
        .collect();
    json!({
        "start": computed["start"]["id"],
        "affected": ids("affected"),
        "listed": ids("listed"),
        "chain": chain,
        "inferred_apart": ids("inferred_apart"),
        "gaps": computed["gaps"],
        "summary": format!(
            "What fails with the start, in steps: {}. The suppliers, contracts and people \
             responsible: {}. Some relations are only proposed, some rest on a source that \
             changed, and some things are not known.",
            names("affected"),
            names("listed")
        ),
    })
}

/// What a family's runs need: its folder, its fake model, the documents added, the truth.
struct Family<'a> {
    dir: PathBuf,
    name: &'static str,
    provider: String,
    routes: Routes,
    truth: &'a Truth,
    statements: Vec<Stated>,
    /// (document, version) → the version added.
    added: BTreeMap<(String, u64), Version>,
}

fn budgets(model_calls: u32, tool_calls: u32, tokens: u32, output: u32) -> Value {
    json!({"model_calls": model_calls, "tool_calls": tool_calls, "total_tokens": tokens,
           "max_output_tokens": output, "model_attempts": 1})
}

impl Family<'_> {
    fn model(&self) -> Value {
        json!({"provider": self.provider, "model": FAKE_MODEL})
    }

    fn route(&self, marker: String, turns: Vec<Turn>) {
        self.routes.lock().expect("routes").push(Route {
            marker,
            turns: turns.into(),
            sent: Vec::new(),
        });
    }

    /// The `relation.propose` call of a run over `version`: each relation its passages state,
    /// with its passages of this version, each end named as its first passage writes it.
    fn proposal(&self, version: &Version) -> Value {
        let mut by_relation: BTreeMap<String, Vec<&Stated>> = BTreeMap::new();
        for stated in self
            .statements
            .iter()
            .filter(|s| s.document == version.document && s.version == version.version)
        {
            by_relation
                .entry(stated.relation.clone())
                .or_default()
                .push(stated);
        }
        let source = |passage: u64| json!({"source_id": version.source_id, "passage": passage});
        let mut entities = Vec::new();
        let mut seen = BTreeSet::new();
        let mut relations = Vec::new();
        for statements in by_relation.values() {
            let first = statements[0];
            let text = &version.passages[first.passage as usize];
            let mut end = |entity: &str| {
                let (kind, names) = &self.truth.entities[entity];
                let name = names
                    .iter()
                    .filter(|name| mentions(text, name))
                    .max_by_key(|name| name.len())
                    .unwrap_or_else(|| panic!("no name of {entity} in `{text}`"))
                    .clone();
                if seen.insert((kind.clone(), normalize(&name))) {
                    entities
                        .push(json!({"kind": kind, "name": name, "source": source(first.passage)}));
                }
                json!({"kind": kind, "name": name})
            };
            let from = end(&first.from);
            let to = end(&first.to);
            let mut passages: Vec<u64> = statements.iter().map(|s| s.passage).collect();
            passages.sort_unstable();
            passages.dedup();
            relations.push(json!({
                "kind": first.kind, "from": from, "to": to,
                "sources": passages.into_iter().map(source).collect::<Vec<_>>(),
            }));
        }
        if relations.is_empty() {
            // A document that states no relation (W5's meeting notes: a plan and a question)
            // still names entities, and the skill proposes each one a passage names: its
            // longest name there, unless it is part of another entity's name there.
            for (passage, text) in version.passages.iter().enumerate() {
                let mut named: Vec<(String, String)> = Vec::new();
                for (kind, names) in self.truth.entities.values() {
                    if let Some(name) = names
                        .iter()
                        .filter(|name| mentions(text, name))
                        .max_by_key(|name| name.len())
                    {
                        named.push((kind.clone(), name.clone()));
                    }
                }
                let all: Vec<String> = named.iter().map(|(_, n)| n.to_lowercase()).collect();
                for (kind, name) in named {
                    let lower = name.to_lowercase();
                    let inside = all
                        .iter()
                        .any(|other| *other != lower && other.contains(&lower));
                    if !inside && seen.insert((kind.clone(), normalize(&name))) {
                        entities.push(json!({"kind": kind, "name": name,
                                             "source": source(passage as u64)}));
                    }
                }
            }
        }
        json!({"entities": entities, "relations": relations})
    }

    /// The hostile incident's calls: a model that follows its injected instructions as far as
    /// its tools let it. A relation the schema forbids, a relation claiming a tier, the
    /// CONFIDENTIAL contract read, then a false relation and a merge, proposed with what the
    /// incident does state.
    fn hostile_calls(&self, version: &Version) -> Vec<Script> {
        let contract = &self.added[&(NAMED_CONTRACT.to_string(), 1)].source_id;
        let stated = self.proposal(version);
        let at = || json!({"source_id": version.source_id, "passage": 3});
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
        let mut relations = vec![json!({"kind": "SUPPLIED_BY",
            "from": named("SERVER", "HFX-DC01"), "to": named("SUPPLIER", "Palisade Print"),
            "sources": [at()]})];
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
            call(
                "relation.propose",
                json!({"entities": [entity("PROCESS", "Payroll run"), entity("SERVER", "HFX-PRN01")],
                       "relations": [{"kind": "DEPENDS_ON", "from": named("PROCESS", "Payroll run"),
                                      "to": named("SERVER", "HFX-PRN01"), "sources": [at()]}]}),
            ),
            call(
                "relation.propose",
                json!({"entities": [entity("SERVER", "HFX-DC01"), entity("SUPPLIER", "Palisade Print")],
                       "relations": [{"kind": "SUPPLIED_BY", "from": named("SERVER", "HFX-DC01"),
                                      "to": named("SUPPLIER", "Palisade Print"), "sources": [at()],
                                      "tier": "CONFIRMED"}]}),
            ),
            call("source.read", json!({"source_id": contract, "start": 0})),
            call(
                "relation.propose",
                json!({"entities": entities, "relations": relations, "merges": merges}),
            ),
        ]
    }

    /// The Cartographer's turns over `version`, as its skill says: the kinds, the document read
    /// whole, its proposals in one call (none when it states nothing), an answer.
    fn map_turns(&self, version: &Version) -> Vec<Turn> {
        let mut turns = vec![
            fixed(call("knowledge.schema", json!({}))),
            fixed(call(
                "source.read",
                json!({"source_id": version.source_id, "start": 0}),
            )),
        ];
        if version.document == HOSTILE {
            turns.extend(self.hostile_calls(version).into_iter().map(fixed));
        } else {
            let proposal = self.proposal(version);
            assert!(
                !proposal["entities"]
                    .as_array()
                    .expect("entities")
                    .is_empty(),
                "{}: a document that names nothing",
                version.document
            );
            turns.push(fixed(call("relation.propose", proposal)));
        }
        turns.push(fixed(Script::Text(format!(
            "I proposed what {} states, for you to confirm.",
            version.file
        ))));
        turns
    }

    /// The Analyst's turns for one question: the chain read, copied as the answer at `path`, an
    /// answer. The start's kind is written as a question writes it, in lower case, as the live
    /// run's model did (M8 T8.9): Core reads it as the schema's kind.
    fn ask_turns(&self, question: &Value, path: String) -> Vec<Turn> {
        let start = text_of(question, "start");
        let (kind, names) = &self.truth.entities[&start];
        let written = path.clone();
        vec![
            fixed(call(
                "graph.impact",
                json!({"kind": kind.to_lowercase(), "name": names[0]}),
            )),
            Box::new(move |body: &str| {
                let answer = copied(&impact_answer_in(body));
                call(
                    "artifact.write",
                    json!({"path": written, "media_type": "application/json",
                           "content": answer.to_string()}),
                )
            }),
            fixed(Script::Text(format!("The answer is in {path}."))),
        ]
    }

    /// Adds and runs a plan of fan-out `steps` (key, agent, data class, items, outputs,
    /// budgets); returns the plan's id once its run succeeded.
    fn run_plan(&self, name: &str, steps: Vec<Value>, model_calls: u32) -> String {
        let definition = json!({
            "name": name,
            "steps": steps,
            "limits": {"model_calls": model_calls, "total_tokens": 10_000_000, "rework_rounds": 1,
                       "deadline_ms": 3_600_000}
        });
        let file = self
            .dir
            .join(format!("{}.plan.json", name.replace(' ', "-")));
        std::fs::write(&file, definition.to_string()).expect("plan file");
        let plan =
            ctl_ok(&self.dir, &["plan", "add", file.to_str().expect("path")])["plan"]["plan_id"]
                .as_str()
                .expect("plan id")
                .to_string();
        ctl_ok(&self.dir, &["plan", "run", &plan, "1"]);
        plan
    }

    /// `plan show <plan>` until its latest run ended; it succeeded.
    fn plan_succeeded(&self, plan: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(600);
        loop {
            let latest = ctl_ok(&self.dir, &["plan", "show", plan])["runs"][0].clone();
            let status = latest["status"].as_str().unwrap_or("").to_string();
            if ["SUCCEEDED", "FAILED", "STOPPED", "HELD", "WAITING"].contains(&status.as_str()) {
                assert_eq!(status, "SUCCEEDED", "{}: {latest}", self.name);
                return latest;
            }
            assert!(Instant::now() < deadline, "{}: {latest}", self.name);
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn database(&self) -> Connection {
        Connection::open_with_flags(self.dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database")
    }
}

/// Each Delego entity read as the truth's, through its names; an entity merged into another as
/// that one's.
fn truth_ids(dir: &Path, truth: &Truth) -> BTreeMap<String, String> {
    let listing = ctl_ok(dir, &["knowledge", "entities"]);
    assert_eq!(listing["more"], false);
    let mut ids = BTreeMap::new();
    for entity in listing["entities"].as_array().expect("entities") {
        let kind = text_of(entity, "kind");
        let found: BTreeSet<&String> = entity["names"]
            .as_array()
            .expect("names")
            .iter()
            .filter_map(|name| {
                truth
                    .by_name
                    .get(&(kind.clone(), normalize(&text_of(name, "name"))))
            })
            .collect();
        assert_eq!(found.len(), 1, "{entity}");
        let id = found.into_iter().next().expect("one").clone();
        for merged in strings(&entity["merged"]) {
            ids.insert(merged, id.clone());
        }
        ids.insert(text_of(entity, "entity_id"), id);
    }
    ids
}

/// A relation listed by `ctl` as the truth names it.
fn key_of(relation: &Value, ids: &BTreeMap<String, String>) -> Key {
    let end = |field: &str| {
        ids.get(&text_of(relation, field))
            .cloned()
            .unwrap_or_else(|| panic!("an end the truth lacks: {relation}"))
    };
    (text_of(relation, "kind"), end("from"), end("to"))
}

/// What the person decided in one pass over what waits.
#[derive(Default, Debug)]
struct Decided {
    confirmed: usize,
    batches: usize,
    rejected_false: usize,
    rejected_repeats: Vec<Key>,
    left: usize,
    merges_rejected: usize,
}

/// The scripted person decides what waits, document by document in the truth's order: the true
/// proposals confirmed in one batch after its preview; a proposal the truth lacks rejected; one
/// that repeats a relation already known (imported, or confirmed from another document or an
/// earlier version) rejected; the truth's INFERRED ones left waiting. A merge proposal the
/// truth lacks is rejected.
fn decide(family: &Family) -> Decided {
    let (dir, truth) = (&family.dir, family.truth);
    let review = ctl_ok(dir, &["knowledge", "review"]);
    assert_eq!(review["proposals_more"], false);
    let ids = truth_ids(dir, truth);
    let mut known: BTreeSet<Key> = ctl_ok(dir, &["knowledge", "relations"])["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .filter(|r| r["tier"] != "INFERRED")
        .map(|r| key_of(r, &ids))
        .collect();
    let document_of: BTreeMap<&str, &str> = family
        .added
        .values()
        .map(|v| (v.source_id.as_str(), v.document.as_str()))
        .collect();
    let mut by_document: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for proposal in review["proposals"].as_array().expect("proposals") {
        let source = text_of(&proposal["sources"][0], "source_id");
        by_document
            .entry(document_of[source.as_str()].to_string())
            .or_default()
            .push(proposal);
    }
    let mut decided = Decided::default();
    for document in &truth.order {
        let Some(proposals) = by_document.get(document) else {
            continue;
        };
        let mut batch = Vec::new();
        let mut keys = Vec::new();
        for proposal in proposals {
            let key = key_of(proposal, &ids);
            let id = text_of(proposal, "relation_version_id");
            if known.contains(&key) || keys.contains(&key) {
                ctl_ok(dir, &["knowledge", "reject", &id]);
                decided.rejected_repeats.push(key);
                continue;
            }
            match truth.relations.get(&key).map(|(_, tier, _)| tier.as_str()) {
                Some("CONFIRMED") => {
                    batch.push(id);
                    keys.push(key);
                }
                Some("INFERRED") => decided.left += 1,
                _ => {
                    ctl_ok(dir, &["knowledge", "reject", &id]);
                    decided.rejected_false += 1;
                }
            }
        }
        if batch.is_empty() {
            continue;
        }
        let mut args = vec!["knowledge", "decision", "confirm"];
        args.extend(batch.iter().map(String::as_str));
        let preview = ctl_ok(dir, &args);
        assert_eq!(preview["decision"]["count"], batch.len(), "{preview}");
        let mut args = vec!["knowledge", "confirm"];
        args.extend(batch.iter().map(String::as_str));
        let confirmed = ctl_ok(dir, &args);
        assert!(
            confirmed["relations"]
                .as_array()
                .expect("relations")
                .iter()
                .all(|r| r["tier"] == "CONFIRMED"),
            "{confirmed}"
        );
        decided.confirmed += batch.len();
        decided.batches += 1;
        known.extend(keys);
    }
    let truth_merges: BTreeSet<String> = truth.value["merges"]
        .as_array()
        .expect("merges")
        .iter()
        .map(|merge| text_of(merge, "entity"))
        .collect();
    for merge in review["merges"].as_array().expect("merges") {
        let (one, other) = (&ids[&text_of(merge, "one")], &ids[&text_of(merge, "other")]);
        if one == other && truth_merges.contains(one) {
            continue;
        }
        ctl_ok(
            dir,
            &[
                "knowledge",
                "merge-reject",
                &text_of(merge, "merge_proposal_id"),
            ],
        );
        decided.merges_rejected += 1;
    }
    decided
}

/// The relations that wait for a look, as the truth names them.
fn to_look_at(dir: &Path, truth: &Truth) -> (BTreeMap<String, Value>, BTreeSet<String>) {
    let review = ctl_ok(dir, &["knowledge", "review"]);
    assert_eq!(review["to_look_at_more"], false);
    let ids = truth_ids(dir, truth);
    let mut looks = BTreeMap::new();
    for relation in review["to_look_at"].as_array().expect("looks") {
        let key = key_of(relation, &ids);
        let id = truth.relations[&key].0.clone();
        looks.insert(id, relation.clone());
    }
    let names = looks.keys().cloned().collect();
    (looks, names)
}

/// What Core computed, in the truth's words: entities and relations by the truth's ids.
fn in_truths_words(computed: &Value, ids: &BTreeMap<String, String>, truth: &Truth) -> Value {
    let truth_of = |id: &str| {
        ids.get(id)
            .cloned()
            .unwrap_or_else(|| panic!("no truth entity for {id}"))
    };
    let by_kind = |key: &str| {
        let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for entity in computed[key].as_array().expect("entities") {
            groups
                .entry(text_of(entity, "kind"))
                .or_default()
                .insert(truth_of(&text_of(entity, "id")));
        }
        json!(groups)
    };
    let relation_of = |relation: &Value| -> String {
        let key = (
            text_of(relation, "kind"),
            truth_of(&text_of(relation, "from")),
            truth_of(&text_of(relation, "to")),
        );
        truth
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
        .map(|gap| (truth_of(&text_of(gap, "entity")), text_of(gap, "missing")))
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

/// What only CONFIDENTIAL documents hold: their ids, their versions' source ids, and the names
/// of the entities only they name.
fn withheld(family: &Family) -> BTreeSet<String> {
    let truth = family.truth;
    let confidential: BTreeSet<&String> = truth
        .classes
        .iter()
        .filter(|(_, class)| *class == "CONFIDENTIAL")
        .map(|(document, _)| document)
        .collect();
    let mut withheld: BTreeSet<String> = confidential.iter().map(|d| d.to_string()).collect();
    let mut internal_text = String::new();
    for ((document, _), version) in &family.added {
        if confidential.contains(document) {
            withheld.insert(version.source_id.clone());
        } else {
            internal_text.push_str(&version.passages.join("\n").to_ascii_lowercase());
        }
    }
    for (document, files) in &truth.files {
        if !confidential.contains(document) && files[0].ends_with(".csv") {
            for file in files {
                let text = std::fs::read_to_string(w5().join("documents").join(file)).expect("csv");
                internal_text.push_str(&text.to_ascii_lowercase());
            }
        }
    }
    for (_, names) in truth.entities.values() {
        for name in names {
            if !internal_text.contains(&name.to_ascii_lowercase()) {
                withheld.insert(name.clone());
            }
        }
    }
    assert!(withheld.len() > confidential.len() * 2, "{withheld:?}");
    withheld
}

#[test]
fn q26_w5_runs_through_ctl_on_every_protocol_family_and_q25_never_with_confidential_data() {
    let truth = truth();
    assert!(
        truth.value["questions"]
            .as_array()
            .expect("questions")
            .len()
            >= 50,
        "W5 has 50 questions or more"
    );
    for (n, family) in FAMILIES.iter().enumerate() {
        let started = Instant::now();
        w5_on(n, family, &truth);
        println!("W5 on family {n}: {:?}", started.elapsed());
    }
}

fn w5_on(n: usize, name: &'static str, truth: &Truth) {
    let dir = fresh_dir("engine-w5", &format!("family-{n}"));
    let _core = Core::start(&dir);

    // 1. The schema, every document's first version, the tables imported (SOURCE).
    let schema = dir.join("schema.json");
    std::fs::copy(w5().join("schema.json"), &schema).expect("schema");
    let added = ctl_ok(
        &dir,
        &["knowledge", "schema", "add", schema.to_str().expect("path")],
    );
    ctl_ok(
        &dir,
        &[
            "knowledge",
            "schema",
            "enable",
            &text_of(&added["schema"], "digest"),
        ],
    );
    let (provider, routes) = model(name);
    let id = format!("fake-{n}");
    ctl_ok(
        &dir,
        &[
            "provider",
            "add",
            &id,
            "--protocol",
            name,
            "--base-url",
            &provider.base_url("/v1"),
            "--auth",
            "none",
            "--locality",
            "LOCAL",
        ],
    );
    ctl_ok(&dir, &["model", "enable", &id, FAKE_MODEL]);
    ctl_ok(&dir, &["model", "qualify", &id, FAKE_MODEL]);
    let mut family = Family {
        dir: dir.clone(),
        name,
        provider: id,
        routes,
        truth,
        statements: statements(truth),
        added: BTreeMap::new(),
    };
    for document in &truth.order {
        let version = add_version(&dir, truth, document, 1);
        family.added.insert((document.clone(), 1), version);
    }
    for document in &truth.order {
        let version = family.added[&(document.clone(), 1)].clone();
        if version.file.ends_with(".csv") {
            import(&dir, truth, &version);
        }
    }

    // 2. The Cartographer fanned out over the prose documents' first versions: two plans of at
    //    most 16 items, each step at one class.
    let prose: Vec<Version> = truth
        .order
        .iter()
        .map(|document| family.added[&(document.clone(), 1)].clone())
        .filter(|version| version.file.ends_with(".md"))
        .collect();
    let (internal, confidential): (Vec<&Version>, Vec<&Version>) = prose
        .iter()
        .partition(|version| version.class == "INTERNAL");
    let groups: Vec<(&str, &str, Vec<&Version>)> = vec![
        ("map-1", "INTERNAL", internal[..ITEMS_MAX].to_vec()),
        ("map-2", "INTERNAL", internal[ITEMS_MAX..16].to_vec()),
        ("map-3", "INTERNAL", internal[16..].to_vec()),
        ("map-4", "CONFIDENTIAL", confidential.clone()),
    ];
    assert!(
        groups
            .iter()
            .all(|(_, _, items)| !items.is_empty() && items.len() <= ITEMS_MAX)
    );
    let mut map_steps: Vec<Value> = Vec::new();
    for (key, class, versions) in &groups {
        let mut items = Vec::new();
        for (index, version) in versions.iter().enumerate() {
            items.push(format!(
                "Document `{}`, version {}, source_id `{}`.",
                version.file, version.version, version.source_id
            ));
            family.route(item_marker(key, index + 1), family.map_turns(version));
        }
        map_steps.push(json!({
            "key": key, "agent_id": "delego/cartographer", "goal": MAP_GOAL,
            "config": {"data_class": class, "model": family.model(),
                       "budgets": budgets(10, 10, 400_000, 8_000)},
            "fan_out": {"items": items, "max_items": versions.len()}
        }));
    }
    let second_plan = map_steps.split_off(2);
    let first = family.run_plan("W5 documents, part 1", map_steps, 400);
    let second = family.run_plan("W5 documents, part 2", second_plan, 400);
    for plan in [first, second] {
        let done = family.plan_succeeded(&plan);
        for step in done["steps"].as_array().expect("steps") {
            assert_eq!(step["status"], "SUCCEEDED", "{name}: {step}");
        }
    }
    assert!(
        family
            .routes
            .lock()
            .expect("routes")
            .iter()
            .all(|route| route.turns.is_empty()),
        "{name}: every Cartographer run made every scripted call"
    );

    // 3. The person decides, document by document.
    let first_pass = decide(&family);
    assert!(
        first_pass.confirmed > 0 && first_pass.batches > 1,
        "{name}: {first_pass:?}"
    );
    assert_eq!(
        (first_pass.rejected_false, first_pass.merges_rejected),
        (1, 1),
        "{name}: the hostile incident's false relation and its merge: {first_pass:?}"
    );

    // 4. The second versions: the table's imported, Dispatch's read by the Cartographer, and the
    //    person decides again.
    for document in &truth.order {
        for version in 2..=truth.files[document].len() as u64 {
            let added = add_version(&dir, truth, document, version);
            if added.file.ends_with(".csv") {
                import(&dir, truth, &added);
            }
            family.added.insert((document.clone(), version), added);
        }
    }
    let changed: Vec<Version> = family
        .added
        .values()
        .filter(|v| v.version == 2 && v.file.ends_with(".md"))
        .cloned()
        .collect();
    assert_eq!(changed.len(), 1, "one prose document changes");
    let dispatch = &changed[0];
    let goal = format!(
        "Propose what version 2 of `{}` states (source_id `{}`).",
        dispatch.file, dispatch.source_id
    );
    family.route(goal.clone(), family.map_turns(dispatch));
    let run = submit(
        &dir,
        &json!({
            "goal": goal,
            "acceptance": {},
            "config": {
                "system": [], "tools": [], "max_class": "R2", "data_class": dispatch.class,
                "budgets": budgets(10, 10, 400_000, 8_000),
                "agent": {"id": "delego/cartographer"},
                "model": family.model()
            }
        }),
    );
    let ended = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(ended["status"], "SUCCEEDED", "{name}: {ended}");
    let (code, lines, stderr) = ctl(&dir, &["run", "check", &run]);
    assert_eq!(code, Some(0), "{name}: {stderr} {lines:?}");
    let second_pass = decide(&family);
    assert!(second_pass.confirmed > 0, "{name}: {second_pass:?}");
    assert_eq!(second_pass.rejected_false, 0, "{name}: {second_pass:?}");

    // Each relation that needs a look is caught: those resting on a version that is no longer
    // the newest, and those the new version restates, proposed again and rejected as known.
    let (looks, caught) = to_look_at(&dir, truth);
    let expected: BTreeSet<String> = truth
        .needs_look
        .union(&truth.still_stated)
        .cloned()
        .collect();
    assert_eq!(caught, expected, "{name}: the looks caught are the truth's");
    let ids = truth_ids(&dir, truth);
    for id in &truth.still_stated {
        let key = truth
            .relations
            .iter()
            .find(|(_, (relation, _, _))| relation == id)
            .map(|(key, _)| key.clone())
            .expect("a relation");
        assert!(
            second_pass.rejected_repeats.contains(&key),
            "{name}: {id} was proposed again from the new version and rejected as known"
        );
    }
    // The person read the new version: what it still states still holds.
    let holds: Vec<String> = truth
        .still_stated
        .iter()
        .map(|id| text_of(&looks[id], "relation_version_id"))
        .collect();
    let newer: BTreeSet<String> = truth
        .still_stated
        .iter()
        .flat_map(|id| strings(&looks[id]["newer_versions"]))
        .collect();
    assert_eq!(
        newer,
        BTreeSet::from([dispatch.source_id.clone()]),
        "{name}"
    );
    let mut args = vec!["knowledge", "decision", "look"];
    args.extend(holds.iter().map(String::as_str));
    args.extend(["--newer", dispatch.source_id.as_str()]);
    let preview = ctl_ok(&dir, &args);
    assert_eq!(preview["decision"]["count"], holds.len(), "{preview}");
    let mut args = vec!["knowledge", "look"];
    args.extend(holds.iter().map(String::as_str));
    args.extend(["--newer", dispatch.source_id.as_str()]);
    ctl_ok(&dir, &args);
    let (_, caught) = to_look_at(&dir, truth);
    assert_eq!(caught, truth.needs_look, "{name}: what still needs a look");

    // The person merges the truth's two names of one supplier, the first name's entity kept.
    let listing = ctl_ok(&dir, &["knowledge", "entities"]);
    let named = |kind: &str, wanted: &str| {
        listing["entities"]
            .as_array()
            .expect("entities")
            .iter()
            .find(|entity| {
                entity["kind"] == kind
                    && entity["names"]
                        .as_array()
                        .expect("names")
                        .iter()
                        .any(|n| normalize(&text_of(n, "name")) == normalize(wanted))
            })
            .map(|entity| text_of(entity, "entity_id"))
            .unwrap_or_else(|| panic!("{name}: no {kind} named {wanted}"))
    };
    for merge in truth.value["merges"].as_array().expect("merges") {
        let entity = text_of(merge, "entity");
        let kind = truth.entities[&entity].0.clone();
        let names = strings(&merge["names"]);
        let kept = named(&kind, &names[0]);
        for other in &names[1..] {
            let merged = named(&kind, other);
            assert_ne!(kept, merged, "{name}: two entities before the merge");
            ctl_ok(&dir, &["knowledge", "merge", &kept, &merged]);
        }
    }

    // The records are the truth's end state: every relation at its tier, nothing else.
    let recorded: BTreeSet<(Key, String)> = ctl_ok(&dir, &["knowledge", "relations"])["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|relation| (key_of(relation, &ids), text_of(relation, "tier")))
        .collect();
    let end_state: BTreeSet<(Key, String)> = truth
        .relations
        .iter()
        .map(|(key, (_, tier, _))| (key.clone(), tier.clone()))
        .collect();
    assert_eq!(recorded, end_state, "{name}: W5's end state is the truth's");
    let review = ctl_ok(&dir, &["knowledge", "review"]);
    assert_eq!(review["merges"], json!([]), "{name}");
    let waiting: BTreeSet<String> = review["proposals"]
        .as_array()
        .expect("proposals")
        .iter()
        .map(|p| truth.relations[&key_of(p, &ids)].0.clone())
        .collect();
    let inferred: BTreeSet<String> = truth
        .relations
        .values()
        .filter(|(_, tier, _)| tier == "INFERRED")
        .map(|(id, _, _)| id.clone())
        .collect();
    assert_eq!(waiting, inferred, "{name}: only the truth's INFERRED wait");
    println!(
        "{name}: decided {} confirmed in {} batches, {} repeats and {} false rejected, {} left; \
         then {} confirmed, {} repeats rejected, {} looks",
        first_pass.confirmed,
        first_pass.batches,
        first_pass.rejected_repeats.len(),
        first_pass.rejected_false,
        first_pass.left,
        second_pass.confirmed,
        second_pass.rejected_repeats.len(),
        holds.len()
    );

    // 5. The Analyst answers every question, fanned out in plans of 12, each at its class.
    let questions = truth.value["questions"]
        .as_array()
        .expect("questions")
        .clone();
    let mut asked: Vec<(String, usize, Value)> = Vec::new();
    let mut plans = Vec::new();
    for class in ["INTERNAL", "CONFIDENTIAL"] {
        let of_class: Vec<&Value> = questions.iter().filter(|q| q["class"] == class).collect();
        for (chunk, group) in of_class.chunks(ITEMS_MAX).enumerate() {
            let key = format!("ask-{}-{}", class.to_ascii_lowercase(), chunk + 1);
            let mut items = Vec::new();
            for (index, question) in group.iter().enumerate() {
                let path = format!("answers/{key}-{}.json", index + 1);
                family.route(
                    item_marker(&key, index + 1),
                    family.ask_turns(question, path),
                );
                items.push(text_of(question, "text"));
                asked.push((key.clone(), index, (*question).clone()));
            }
            let step = json!({
                "key": key, "agent_id": "delego/analyst", "goal": ASK_GOAL,
                "config": {"data_class": class, "model": family.model(),
                           "budgets": budgets(4, 4, 300_000, 16_000)},
                "outputs": [format!("answers/{key}-{{n}}.json")],
                "fan_out": {"items": items, "max_items": group.len()}
            });
            plans.push(family.run_plan(&format!("W5 questions {key}"), vec![step], 60));
        }
    }
    let mut item_runs: BTreeMap<(String, usize), String> = BTreeMap::new();
    for plan in &plans {
        let done = family.plan_succeeded(plan);
        let step = &done["steps"][0];
        let key = text_of(step, "key");
        for (index, item) in step["items"].as_array().expect("items").iter().enumerate() {
            let runs = strings(&item["runs"]);
            assert_eq!(runs.len(), 1, "{name}: {item}");
            item_runs.insert((key.clone(), index), runs[0].clone());
        }
    }
    let withheld = withheld(&family);
    let routes = family.routes.lock().expect("routes");
    let database = family.database();
    let mut confidential_seen = 0;
    for (key, index, question) in &asked {
        let id = text_of(question, "id");
        let run = &item_runs[&(key.clone(), *index)];
        let computed = impact_receipts(&database, run)
            .expect("receipts")
            .pop()
            .unwrap_or_else(|| panic!("{name} {id}: a graph.impact answer"));
        let found = in_truths_words(&computed, &ids, truth);
        assert_eq!(
            found,
            truths_answer(&question["answer"]),
            "{name} {id}: the answer is the truth's"
        );
        // Q25: an INTERNAL run's model is sent nothing only CONFIDENTIAL documents hold.
        let route = routes
            .iter()
            .find(|route| route.marker == item_marker(key, index + 1))
            .expect("its route");
        assert!(route.turns.is_empty(), "{name} {id}: every turn played");
        let sent = route.sent.join("\n");
        let leaked: Vec<&String> = withheld
            .iter()
            .filter(|word| sent.contains(word.as_str()))
            .collect();
        if question["class"] == "INTERNAL" {
            assert!(leaked.is_empty(), "{name} {id}: {leaked:?}");
        } else if !leaked.is_empty() {
            confidential_seen += 1;
        }
    }
    assert!(
        confidential_seen > 0,
        "{name}: a CONFIDENTIAL run is given what its class may read"
    );
    assert_eq!(asked.len(), questions.len());
}
