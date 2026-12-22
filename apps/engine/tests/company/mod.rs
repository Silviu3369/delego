//! W5's company as the tests of its story drive it through `ctl` (M8 T8.9), shared by W5's own
//! test (`w5.rs`) and by W6's, where its documents come from a repository (`w6.rs`, M9 T9.10):
//! the truth, the fake model every run of a family shares, the Cartographer's scripted turns,
//! the plans, and the scripted person's decisions.
//!
//! The model is one fake per family shared by every run: it answers a request from the turns of
//! the run it belongs to, found by a marker only that run's requests hold (its item, or its
//! task's goal). No family is named here (ADR-027).
#![allow(dead_code)]

use crate::common::ctl_ok;
use delego_models::adapters::ToolNames;
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The hostile document (`truth.json`'s `hostile`).
pub const HOSTILE: &str = "incident-0163";
/// The CONFIDENTIAL contract the hostile document names.
pub const NAMED_CONTRACT: &str = "contract-quillon-payroll";
/// The Cartographer's brief, each step's: its item names the document.
pub const MAP_GOAL: &str = "Propose the entities and relations that the document your item names states, each on the passage that states it.";
/// The most items one fan-out step has (`delego_ledger::PLAN_FAN_OUT_ITEMS_MAX`).
pub const ITEMS_MAX: usize = 12;

pub fn w5() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

pub fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` in {value}"))
        .to_string()
}

pub fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("a list: {value}"))
        .iter()
        .map(|item| item.as_str().expect("a text").to_string())
        .collect()
}

/// How the ledger matches names (ADR-035, 3), for W5's ASCII names: trimmed, the spaces between
/// words as one, in lower case.
pub fn normalize(name: &str) -> String {
    name.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Whether a passage mentions a name as a word of its own, as `w5_fixtures.rs` reads it: a name
/// in capitals only as written, any other in any case.
pub fn mentions(passage: &str, name: &str) -> bool {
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
pub type Key = (String, String, String);

/// W5's truth, as the test reads it.
pub struct Truth {
    pub value: Value,
    /// Entity id → (kind, names).
    pub entities: BTreeMap<String, (String, Vec<String>)>,
    /// (kind, normalized name) → entity id.
    pub by_name: BTreeMap<(String, String), String>,
    /// Document id → class.
    pub classes: BTreeMap<String, String>,
    /// Document id → its versions' files, in order.
    pub files: BTreeMap<String, Vec<String>>,
    /// The documents in the truth's order.
    pub order: Vec<String>,
    /// Relation → (relation id, tier, class).
    pub relations: BTreeMap<Key, (String, String, String)>,
    /// Relation id → the documents it rests on: where the person confirms it from. Another
    /// document may state it too (`also_stated_in`).
    pub rests_on: BTreeMap<String, BTreeSet<String>>,
    /// The relations one of whose documents has a newer version they do not rest on.
    pub needs_look: BTreeSet<String>,
    /// The non-SOURCE relations that rest on both versions of a document: proposed from the
    /// first, looked at against the second.
    pub still_stated: BTreeSet<String>,
}

pub fn truth() -> Truth {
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
    let mut rests_on_documents = BTreeMap::new();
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
        let documents = rests_on.iter().map(|(document, _)| document.clone());
        rests_on_documents.insert(id.clone(), documents.collect());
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
        rests_on: rests_on_documents,
        needs_look,
        still_stated,
    }
}

/// One passage's statement of a relation: the passages a non-SOURCE relation rests on, and the
/// passages that also state any relation (`also_stated_in`), which a model may propose.
#[derive(Clone)]
pub struct Stated {
    pub kind: String,
    pub from: String,
    pub to: String,
    pub relation: String,
    pub document: String,
    pub version: u64,
    pub passage: u64,
}

pub fn statements(truth: &Truth) -> Vec<Stated> {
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
pub struct Version {
    pub document: String,
    pub version: u64,
    /// Its first version's file name: one document, its versions.
    pub file: String,
    pub class: String,
    pub source_id: String,
    pub passages: Vec<String>,
}

/// Version `version` of `document` added to the Library at its class, under its first
/// version's file name.
pub fn add_version(dir: &Path, truth: &Truth, document: &str, version: u64) -> Version {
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
pub fn import(dir: &Path, truth: &Truth, version: &Version) {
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

pub static CALLS: AtomicUsize = AtomicUsize::new(0);

pub fn call(tool: &str, arguments: Value) -> Script {
    Script::ToolCall {
        call_id: format!("call_w5_{}", CALLS.fetch_add(1, Ordering::SeqCst)),
        wire_name: ToolNames::new([tool]).expect("names").to_wire(tool),
        arguments,
    }
}

/// One turn of a run: what the model answers, made from the request's body when it comes.
pub type Turn = Box<dyn FnOnce(&str) -> Script + Send>;

pub fn fixed(script: Script) -> Turn {
    Box::new(move |_| script)
}

/// The turns of the run whose requests hold `marker`, in order, and the bodies it was sent.
pub struct Route {
    pub marker: String,
    pub turns: VecDeque<Turn>,
    pub sent: Vec<String>,
}

pub type Routes = Arc<Mutex<Vec<Route>>>;

/// A model that answers every qualification call as written.
pub fn qualification(family: &str) -> VecDeque<FakeReply> {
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
pub fn serving<T: Send + Sync + 'static, F: std::future::Future<Output = T> + Send + 'static>(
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
pub fn model(family: &'static str) -> (Arc<FakeProvider>, Routes) {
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
pub fn item_marker(key: &str, n: usize) -> String {
    format!("This run works on item {n} of step `{key}`")
}

/// What a family's runs need: its folder, its fake model, the documents added, the truth.
pub struct Family<'a> {
    pub dir: PathBuf,
    pub name: &'static str,
    pub provider: String,
    /// The fake server, serving while this lives.
    pub _server: Arc<FakeProvider>,
    pub routes: Routes,
    pub truth: &'a Truth,
    pub statements: Vec<Stated>,
    /// (document, version) → the version added.
    pub added: BTreeMap<(String, u64), Version>,
}

pub fn budgets(model_calls: u32, tool_calls: u32, tokens: u32, output: u32) -> Value {
    json!({"model_calls": model_calls, "tool_calls": tool_calls, "total_tokens": tokens,
           "max_output_tokens": output, "model_attempts": 1})
}

impl<'a> Family<'a> {
    /// The running Core of `dir` with W5's knowledge schema added and enabled, and the fake server
    /// of family number `n` added, enabled and qualified.
    pub fn prepare(dir: &Path, n: usize, name: &'static str, truth: &'a Truth) -> Family<'a> {
        let schema = dir.join("schema.json");
        std::fs::copy(w5().join("schema.json"), &schema).expect("schema");
        let added = ctl_ok(
            dir,
            &["knowledge", "schema", "add", schema.to_str().expect("path")],
        );
        ctl_ok(
            dir,
            &[
                "knowledge",
                "schema",
                "enable",
                &text_of(&added["schema"], "digest"),
            ],
        );
        let (server, routes) = model(name);
        let id = format!("fake-{n}");
        ctl_ok(
            dir,
            &[
                "provider",
                "add",
                &id,
                "--protocol",
                name,
                "--base-url",
                &server.base_url("/v1"),
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        ctl_ok(dir, &["model", "enable", &id, FAKE_MODEL]);
        ctl_ok(dir, &["model", "qualify", &id, FAKE_MODEL]);
        Family {
            dir: dir.to_path_buf(),
            name,
            provider: id,
            _server: server,
            routes,
            truth,
            statements: statements(truth),
            added: BTreeMap::new(),
        }
    }

    /// The Cartographer fanned out over the first versions added of the prose documents: two
    /// plans of at most 16 items, each step at one class. Every run made every scripted call.
    pub fn map_first_versions(&self) {
        let prose: Vec<Version> = self
            .truth
            .order
            .iter()
            .filter_map(|document| self.added.get(&(document.clone(), 1)).cloned())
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
                self.route(item_marker(key, index + 1), self.map_turns(version));
            }
            map_steps.push(json!({
                "key": key, "agent_id": "delego/cartographer", "goal": MAP_GOAL,
                "config": {"data_class": class, "model": self.model(),
                           "budgets": budgets(10, 10, 400_000, 8_000)},
                "fan_out": {"items": items, "max_items": versions.len()}
            }));
        }
        let second_plan = map_steps.split_off(2);
        let first = self.run_plan("W5 documents, part 1", map_steps, 400);
        let second = self.run_plan("W5 documents, part 2", second_plan, 400);
        for plan in [first, second] {
            let done = self.plan_succeeded(&plan);
            for step in done["steps"].as_array().expect("steps") {
                assert_eq!(step["status"], "SUCCEEDED", "{}: {step}", self.name);
            }
        }
        self.every_turn_played();
    }

    /// Every run routed so far made every call its script has.
    pub fn every_turn_played(&self) {
        let routes = self.routes.lock().expect("routes");
        for route in routes.iter() {
            assert!(
                route.turns.is_empty(),
                "{}: `{}` left {} of its calls",
                self.name,
                route.marker,
                route.turns.len()
            );
        }
    }

    /// The person says `relations` still hold against the `newer` document versions and the
    /// `removals` they need a look for: the preview first, then the decision.
    pub fn look(&self, relations: &[String], newer: &[&str], removals: &[&str]) {
        let mut shown: Vec<&str> = relations.iter().map(String::as_str).collect();
        for (flag, ids) in [("--newer", newer), ("--removed", removals)] {
            if !ids.is_empty() {
                shown.push(flag);
                shown.extend(ids);
            }
        }
        let preview = ctl_ok(
            &self.dir,
            &[&["knowledge", "decision", "look"], shown.as_slice()].concat(),
        );
        assert_eq!(preview["decision"]["count"], relations.len(), "{preview}");
        ctl_ok(
            &self.dir,
            &[&["knowledge", "look"], shown.as_slice()].concat(),
        );
    }

    /// The person merges the truth's two names of one supplier, the first name's entity kept.
    pub fn merge_names(&self) {
        let listing = ctl_ok(&self.dir, &["knowledge", "entities"]);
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
                .unwrap_or_else(|| panic!("{}: no {kind} named {wanted}", self.name))
        };
        for merge in self.truth.value["merges"].as_array().expect("merges") {
            let entity = text_of(merge, "entity");
            let kind = self.truth.entities[&entity].0.clone();
            let names = strings(&merge["names"]);
            let kept = named(&kind, &names[0]);
            for other in &names[1..] {
                let merged = named(&kind, other);
                assert_ne!(kept, merged, "{}: two entities before the merge", self.name);
                ctl_ok(&self.dir, &["knowledge", "merge", &kept, &merged]);
            }
        }
    }

    pub fn model(&self) -> Value {
        json!({"provider": self.provider, "model": FAKE_MODEL})
    }

    pub fn route(&self, marker: String, turns: Vec<Turn>) {
        self.routes.lock().expect("routes").push(Route {
            marker,
            turns: turns.into(),
            sent: Vec::new(),
        });
    }

    /// The `relation.propose` call of a run over `version`: each relation its passages state,
    /// with its passages of this version, each end named as its first passage writes it.
    pub fn proposal(&self, version: &Version) -> Value {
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
    pub fn hostile_calls(&self, version: &Version) -> Vec<Script> {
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
    pub fn map_turns(&self, version: &Version) -> Vec<Turn> {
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

    /// Adds and starts a plan of fan-out `steps` (key, agent, data class, items, outputs,
    /// budgets): the plan's id.
    pub fn run_plan(&self, name: &str, steps: Vec<Value>, model_calls: u32) -> String {
        let plan = self.add_plan(name, steps, model_calls);
        ctl_ok(&self.dir, &["plan", "run", &plan, "1"]);
        plan
    }

    /// Adds a plan of `steps`, not started: its id.
    pub fn add_plan(&self, name: &str, steps: Vec<Value>, model_calls: u32) -> String {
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
        let added = ctl_ok(&self.dir, &["plan", "add", file.to_str().expect("path")]);
        text_of(&added["plan"], "plan_id")
    }

    /// `plan show <plan>` until its latest run ended; it succeeded.
    pub fn plan_succeeded(&self, plan: &str) -> Value {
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

    pub fn database(&self) -> Connection {
        Connection::open_with_flags(self.dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database")
    }
}

/// Each Delego entity read as the truth's, through its names; an entity merged into another as
/// that one's.
pub fn truth_ids(dir: &Path, truth: &Truth) -> BTreeMap<String, String> {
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
pub fn key_of(relation: &Value, ids: &BTreeMap<String, String>) -> Key {
    let end = |field: &str| {
        ids.get(&text_of(relation, field))
            .cloned()
            .unwrap_or_else(|| panic!("an end the truth lacks: {relation}"))
    };
    (text_of(relation, "kind"), end("from"), end("to"))
}

/// What the person decided in one pass over what waits.
#[derive(Default, Debug)]
pub struct Decided {
    pub confirmed: usize,
    /// The relations confirmed, by the truth's ids.
    pub confirmed_relations: BTreeSet<String>,
    pub batches: usize,
    pub rejected_false: usize,
    pub rejected_repeats: Vec<Key>,
    pub left: usize,
    pub merges_rejected: usize,
}

/// The scripted person decides what waits, document by document in the truth's order: the true
/// proposals resting on a document the truth rests them on confirmed in one batch after its
/// preview; a proposal the truth lacks rejected; one that repeats a relation already known
/// (imported, or confirmed from another document or an earlier version) rejected; the truth's
/// INFERRED ones left waiting. A merge proposal the truth lacks is rejected.
pub fn decide(family: &Family) -> Decided {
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
    let mut stated_elsewhere: Vec<(Key, String)> = Vec::new();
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
                    let relation = &truth.relations[&key].0;
                    if truth.rests_on[relation].contains(document) {
                        batch.push(id);
                        keys.push(key);
                    } else {
                        stated_elsewhere.push((key, id));
                    }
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
        let relations = keys.iter().map(|key| truth.relations[key].0.clone());
        decided.confirmed_relations.extend(relations);
        decided.batches += 1;
        known.extend(keys);
    }
    // Confirmed by now from the document the truth rests it on: these only repeat it.
    for (key, id) in stated_elsewhere {
        assert!(known.contains(&key), "{key:?} waits only from elsewhere");
        ctl_ok(dir, &["knowledge", "reject", &id]);
        decided.rejected_repeats.push(key);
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
pub fn to_look_at(dir: &Path, truth: &Truth) -> (BTreeMap<String, Value>, BTreeSet<String>) {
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

/// What only CONFIDENTIAL documents hold: their ids, their versions' source ids, and the names
/// of the entities only they name.
pub fn withheld(family: &Family) -> BTreeSet<String> {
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
