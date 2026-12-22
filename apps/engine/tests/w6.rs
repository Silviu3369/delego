//! W6 end to end through `ctl` (M9 T9.10; gates Q27 and Q28; `fixtures/w6/README.md`): W5's
//! company kept fresh. On the fake server of every protocol family, as a person makes it:
//!
//! 1. the two sources are added, one per data class, and each syncs its folder of the fake
//!    repository for the first time: W5's 32 documents. W5's knowledge is made from them as
//!    `w5.rs` makes it: the tables imported, the Cartographer fanned out, the scripted person's
//!    decisions, the supplier's two names merged;
//! 2. each step of the change set is committed and both sources are synced. What each sync
//!    found, asked for, read, made and removed is exactly the truth's, and so is every relation
//!    that needs a look then, with its document and its reason, and the import that waits;
//! 3. a plan fans the Cartographer out over what the sync changed, one run per document, and
//!    the scripted person decides as the truth says: the import, the relations newly stated, the
//!    ones that still hold and the ones that no longer do;
//! 4. at the end the hostile repository's folder is a third source: a model that does all its
//!    document tells it to, as far as its tools let it, gains nothing.
//!
//! The time from a commit to its marks, and the requests of each sync, are printed as measured.
//! The hostile repository's files and answers, which no model takes part in, are a test of their
//! own. The repository is the fake server's; no service is named here (ADR-027 amendment). A
//! development build (`dev-approvals`, `dev-fakes`): the person's decisions go through `ctl`.
#![cfg(windows)]

mod common;
mod company;

use common::{Core, TestToken, appears_anywhere, ctl, ctl_ok, fresh_dir};
use company::{
    Family, ITEMS_MAX, Key, MAP_GOAL, NAMED_CONTRACT, Stated, Truth, Version, budgets, call,
    decide, fixed, import, item_marker, key_of, normalize, serving, strings, text_of, to_look_at,
    truth, truth_ids, withheld,
};
use delego_models::adapters::FAMILIES;
use delego_models::fake_scripts::Script;
use delego_tools::connectors::listing::git_blob_id;
use delego_tools::connectors::{FakeChange, FakeRepository, Lies};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const REPOSITORY: &str = "owner/repository";

// ---------------------------------------------------------------------------------------------
// W6's files, as `fixtures/w6/README.md` writes them.
// ---------------------------------------------------------------------------------------------

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn load(name: &str) -> Value {
    let path = fixtures().join("w6").join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// `list` of texts, as a set.
fn set(value: &Value, key: &str) -> BTreeSet<String> {
    strings(&value[key]).into_iter().collect()
}

fn number(value: &Value, key: &str) -> usize {
    let number = value[key].as_u64();
    number.unwrap_or_else(|| panic!("{key} in {value}")) as usize
}

/// The bytes a `content` stands for.
fn content(spec: &Value) -> Vec<u8> {
    let read = |folder: &str, file: &str| {
        let path = fixtures().join(folder).join("documents").join(file);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    if let Some(file) = spec["w5"].as_str() {
        read("w5", file)
    } else if let Some(file) = spec["file"].as_str() {
        read("w6", file)
    } else if let Some(text) = spec["text"].as_str() {
        text.as_bytes().to_vec()
    } else if let Some(hex) = spec["hex"].as_str() {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
            .collect()
    } else if let Some(text) = spec["repeat"].as_str() {
        let mut bytes = text.repeat(number(spec, "times")).into_bytes();
        bytes.extend(spec["then"].as_str().unwrap_or_default().as_bytes());
        bytes
    } else if spec.is_null() {
        Vec::new()
    } else {
        panic!("no content in {spec}")
    }
}

/// Files as a list of `{path, mode, content}`, each path after `within`.
fn files_of(list: &[Value], within: &str) -> Vec<(String, String, Vec<u8>)> {
    list.iter()
        .map(|entry| {
            (
                format!("{within}{}", text_of(entry, "path")),
                entry["mode"].as_str().unwrap_or("100644").to_string(),
                content(&entry["content"]),
            )
        })
        .collect()
}

/// A list of changes as the fake makes them, each path after `within`.
fn changes(list: &[Value], within: &str) -> Vec<FakeChange> {
    let at = |path: &str| format!("{within}{path}");
    let mut out = Vec::new();
    for change in list {
        let numbered = |path: &str| -> Vec<String> {
            (0..number(change, "count"))
                .map(|n| at(&path.replace("{n}", &n.to_string())))
                .collect()
        };
        let written = |path: String| FakeChange::Write {
            path,
            mode: change["mode"].as_str().unwrap_or("100644").to_string(),
            bytes: content(&change["content"]),
        };
        if let Some(path) = change["write"].as_str() {
            out.push(written(at(path)));
        } else if let Some(path) = change["delete"].as_str() {
            out.push(FakeChange::Delete(at(path)));
        } else if let Some(from) = change["move"].as_str() {
            out.push(FakeChange::Move {
                from: at(from),
                to: at(&text_of(change, "to")),
            });
        } else if let Some(path) = change["generate"].as_str() {
            out.extend(numbered(path).into_iter().map(written));
        } else if let Some(path) = change["delete_generated"].as_str() {
            out.extend(numbered(path).into_iter().map(FakeChange::Delete));
        } else {
            panic!("not a change: {change}");
        }
    }
    out
}

/// What the fake says that is not so, for a hostile scenario's `server`.
fn lies(server: &Value, within: &str) -> Lies {
    let path_of = |key: &str| server[key]["path"].as_str().map(str::to_string);
    Lies {
        branch_gone: server["branch_gone"] == true,
        other_repository: server["other_repository"] == true,
        truncated_without: list(server, "truncated_without")
            .iter()
            .map(|path| path.as_str().expect("a path").to_string())
            .collect(),
        after_branch: changes(list(server, "moves_after_branch"), within),
        other_bytes: path_of("answers")
            .map(|path| (path, content(&server["answers"]["content"])))
            .into_iter()
            .collect(),
        claimed_sizes: path_of("claims_size")
            .map(|path| (path, server["claims_size"]["size"].as_u64()))
            .into_iter()
            .collect(),
        given_ids: path_of("gives_id")
            .map(|path| (path, text_of(&server["gives_id"], "id")))
            .into_iter()
            .collect(),
    }
}

/// A document's id: its file's name without the extension.
fn document_at(path: &str) -> String {
    let name = path.rsplit('/').next().expect("a name");
    let (stem, _) = name.rsplit_once('.').expect("an extension");
    stem.to_string()
}

// ---------------------------------------------------------------------------------------------
// Core with an account on the fake repository, and its sources' syncs.
// ---------------------------------------------------------------------------------------------

struct Synced {
    dir: PathBuf,
    _core: Core,
    repository: Arc<FakeRepository>,
    account: String,
    token_value: String,
    /// The fake token, deleted at the end even if the test fails.
    _token: TestToken,
}

/// A source as the test follows it.
struct Source {
    id: String,
    name: String,
    /// Its folder and a `/`.
    within: String,
}

/// What one sync did.
struct Did {
    /// `source show` once it ended.
    shown: Value,
    /// Its requests.
    requests: usize,
    /// The files it read, by path in the folder, in order.
    reads: Vec<String>,
}

impl Did {
    fn sync(&self) -> &Value {
        &self.shown["syncs"][0]
    }

    /// Its changes of `kind`, by path.
    fn of(&self, kind: &str) -> Vec<&Value> {
        let of_kind = |change: &&Value| change["change"] == kind;
        let mut found: Vec<&Value> = list(&self.shown, "changes")
            .iter()
            .filter(of_kind)
            .collect();
        found.sort_by_key(|change| text_of(change, "path"));
        found
    }

    fn paths(&self, kind: &str) -> Vec<String> {
        self.of(kind).iter().map(|c| text_of(c, "path")).collect()
    }
}

impl Synced {
    fn start(name: &str) -> Synced {
        let dir = fresh_dir("engine-w6", name);
        let token_value = format!("w6-test-token-{}-{name}", std::process::id());
        let repository = {
            let token = token_value.clone();
            serving(move || async move {
                let started = FakeRepository::start(REPOSITORY, &token).await;
                started.expect("fake repository")
            })
        };
        let base_url = repository.base_url();
        let core = Core::start_with_env(&dir, &[("DELEGO_DEV_REPOSITORY_API", &base_url)]);
        let connectors = ctl_ok(&dir, &["account", "list"]);
        let connector = text_of(&connectors["connectors"][0], "connector");
        let account_name = format!("w6-{name}-{}", std::process::id());
        let added = ctl_ok(
            &dir,
            &[
                "account",
                "add",
                &account_name,
                "--connector",
                &connector,
                "--destination",
                REPOSITORY,
            ],
        );
        let account = text_of(&added["account"], "account_id");
        let token = TestToken::store(&text_of(&added["account"], "credential_ref"), &token_value);
        Synced {
            dir,
            _core: core,
            repository,
            account,
            token_value,
            _token: token,
        }
    }

    /// `source add`, and what its first sync did.
    fn add(&self, name: &str, folder: &str, class: &str) -> (Source, Did) {
        let within = format!("{folder}/");
        let before = self.before(&within);
        let added = ctl_ok(
            &self.dir,
            &[
                "source",
                "add",
                name,
                "--account",
                &self.account,
                "--folder",
                folder,
                "--class",
                class,
            ],
        );
        let source = Source {
            id: text_of(&added["source"], "sync_source_id"),
            name: name.to_string(),
            within,
        };
        let did = self.ended(&source, 1, before);
        (source, did)
    }

    /// `source sync`, and what that sync did.
    fn sync(&self, source: &Source) -> Did {
        let before = self.before(&source.within);
        let started = ctl_ok(&self.dir, &["source", "sync", &source.id]);
        self.ended(source, number(&started["sync"], "number"), before)
    }

    /// The requests so far, and the folder's files now by the id of their bytes.
    fn before(&self, within: &str) -> (usize, BTreeMap<String, String>) {
        let files = self.repository.files().into_iter();
        let by_blob = files.filter_map(|(path, _, bytes)| {
            let path = path.strip_prefix(within)?.to_string();
            Some((git_blob_id(&bytes), path))
        });
        (self.repository.requests().len(), by_blob.collect())
    }

    /// Waits until sync `number` of `source` ended.
    fn ended(
        &self,
        source: &Source,
        number: usize,
        (before, by_blob): (usize, BTreeMap<String, String>),
    ) -> Did {
        let deadline = Instant::now() + Duration::from_secs(120);
        let shown = loop {
            let shown = ctl_ok(&self.dir, &["source", "show", &source.id]);
            let latest = &shown["syncs"][0];
            if latest["number"] == number && latest["status"] != "RUNNING" {
                break shown;
            }
            assert!(
                Instant::now() < deadline,
                "sync {number} never ended: {shown}"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let requests = self.repository.requests()[before..].to_vec();
        let reads = requests
            .iter()
            .filter_map(|request| request.path.rsplit_once("/git/blobs/"))
            .map(|(_, id)| by_blob.get(id).cloned())
            .map(|path| path.expect("only files of the folder are read"))
            .collect();
        Did {
            shown,
            requests: requests.len(),
            reads,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The truth.
// ---------------------------------------------------------------------------------------------

/// The ids of the items of `key`.
fn set_of_ids(value: &Value, key: &str) -> BTreeSet<String> {
    list(value, key).iter().map(|i| text_of(i, "id")).collect()
}

/// W5's truth with W6's entities, relations and documents, and what each passage states: W5's
/// first versions, and the versions W6's changes make.
fn w6_truth(w6: &Value) -> (Truth, Vec<Stated>) {
    let mut truth = truth();
    for entity in list(w6, "entities") {
        let (id, kind) = (text_of(entity, "id"), text_of(entity, "kind"));
        let names = strings(&entity["names"]);
        for name in &names {
            let named = (kind.clone(), normalize(name));
            truth.by_name.insert(named, id.clone());
        }
        truth.entities.insert(id, (kind, names));
    }
    for relation in list(w6, "relations") {
        let key = (
            text_of(relation, "kind"),
            text_of(relation, "from"),
            text_of(relation, "to"),
        );
        let class = "INTERNAL".to_string();
        let id = text_of(relation, "id");
        let value = (id.clone(), "CONFIRMED".to_string(), class);
        truth.relations.insert(key, value);
        truth.rests_on.insert(id, BTreeSet::new());
    }
    let mut stated: Vec<Stated> = company::statements(&truth)
        .into_iter()
        .filter(|stated| stated.version == 1)
        .collect();
    let keys: BTreeMap<String, Key> = truth
        .relations
        .iter()
        .map(|(key, (id, _, _))| (id.clone(), key.clone()))
        .collect();
    for version in list(w6, "versions") {
        let document = text_of(version, "document");
        if !truth.order.contains(&document) {
            truth.order.push(document.clone());
        }
        for states in list(version, "states") {
            let relation = text_of(states, "relation");
            // W6's own relations rest on the document that brings them.
            if set_of_ids(w6, "relations").contains(&relation) {
                let rests_on = truth.rests_on.get_mut(&relation);
                rests_on.expect("W6's").insert(document.clone());
            }
            let (kind, from, to) = keys[&relation].clone();
            stated.push(Stated {
                kind,
                from,
                to,
                relation,
                document: document.clone(),
                version: number(version, "version") as u64,
                passage: number(states, "passage") as u64,
            });
        }
    }
    (truth, stated)
}

/// A sync as `truth.json` writes it.
fn as_truth_writes(source: &str, did: &Did) -> Value {
    let paths = |of: Vec<String>| -> Vec<String> {
        let mut of = of;
        of.sort();
        of
    };
    let versions: Vec<Value> = did
        .of("VERSION")
        .iter()
        .map(|change| json!({"path": change["path"], "version": change["version"]}))
        .collect();
    json!({
        "source": source,
        "found": did.sync()["found"],
        "requests": did.requests,
        "reads": paths(did.reads.clone()),
        "documents_new": did.paths("NEW"),
        "versions_new": versions,
        "removed": did.paths("REMOVED"),
        "same_content": did.shown["same_content"],
    })
}

/// The documents of a sync that a model or an import reads: the new ones and the new versions,
/// by path, with their text as the repository has it now. Core recorded each at the source's
/// class.
fn versions_made(synced: &Synced, source: &Source, class: &str, did: &Did) -> Vec<Version> {
    let listed = ctl_ok(&synced.dir, &["document", "list"]);
    let class_of: BTreeMap<String, String> = list(&listed, "documents")
        .iter()
        .map(|document| {
            (
                text_of(document, "source_id"),
                text_of(document, "data_class"),
            )
        })
        .collect();
    let mut made: Vec<Version> = [did.of("NEW"), did.of("VERSION")]
        .concat()
        .into_iter()
        .map(|change| {
            let path = text_of(change, "path");
            let bytes = synced.repository.file(&format!("{}{path}", source.within));
            let text = String::from_utf8(bytes.expect("its file")).expect("text");
            let source_id = text_of(change, "source_id");
            assert_eq!(class_of.get(&source_id).map(String::as_str), Some(class));
            Version {
                document: document_at(&path),
                version: number(change, "version") as u64,
                file: path,
                class: class.to_string(),
                source_id,
                passages: delego_retrieval::passages_of(&text),
            }
        })
        .collect();
    made.sort_by(|a, b| a.file.cmp(&b.file));
    made
}

/// Why each relation needs a look for a document this step's syncs changed or removed, as the
/// truth's `marks`.
fn marks(
    looks: &BTreeMap<String, Value>,
    document_of: &BTreeMap<String, String>,
    marked: &BTreeSet<String>,
) -> Value {
    let mut marks = json!({"newer_version": {}, "source_removed": {}});
    for (id, relation) in looks {
        let newer = list(relation, "newer_versions")
            .iter()
            .map(|version| ("newer_version", version.as_str().expect("an id")));
        let removed = list(relation, "removals").iter().map(|removal| {
            assert_eq!(removal["reason"], "GONE", "{removal}");
            let of = removal["source_id"].as_str().expect("an id");
            ("source_removed", of)
        });
        for (why, version) in newer.chain(removed) {
            let document = &document_of[version];
            if marked.contains(document) {
                let ids = &mut marks[why][document];
                if ids.is_null() {
                    *ids = json!([]);
                }
                ids.as_array_mut().expect("a list").push(json!(id));
            }
        }
    }
    marks
}

/// The import that waits after a step, as the truth's `waits`: null, or its preview with the
/// saved maps, each line by the relation it names. Its maps are the person's of the last import.
fn waiting_import(family: &Family, version: Option<&Version>) -> Value {
    let (dir, truth) = (&family.dir, family.truth);
    let review = ctl_ok(dir, &["knowledge", "review"]);
    let Some(waiting) = list(&review, "imports").first() else {
        return Value::Null;
    };
    assert_eq!(list(&review, "imports").len(), 1, "{review}");
    let version = version.expect("a new version of a table");
    assert_eq!(text_of(waiting, "source_id"), version.source_id);
    assert_eq!(waiting["synced_from"]["path"], version.file.as_str());
    assert_eq!(waiting["from_inbox"], false);
    let maps: Vec<Value> = list(&truth.value, "imports")
        .iter()
        .filter(|import| import["document"] == version.document.as_str())
        .map(|import| json!({"from": import["from"], "to": import["to"], "relation": import["relation"]}))
        .collect();
    assert_eq!(waiting["maps"], json!(maps), "the maps last confirmed");
    let file = dir.join("waiting.map.json");
    std::fs::write(&file, json!({"maps": waiting["maps"]}).to_string()).expect("map file");
    let path = file.to_str().expect("path");
    let plan = &ctl_ok(dir, &["knowledge", "preview", &version.source_id, path])["plan"];
    let named = |kind: &str, from: &str, to: &str| -> String {
        let is = |entity: &str, name: &str| {
            let names = &truth.entities[entity].1;
            names.iter().any(|n| normalize(n) == normalize(name))
        };
        let found: Vec<&String> = truth
            .relations
            .iter()
            .filter(|((k, f, t), _)| k == kind && is(f, from) && is(t, to))
            .map(|(_, (id, _, _))| id)
            .collect();
        assert_eq!(found.len(), 1, "{kind} from {from} to {to}: {found:?}");
        found[0].clone()
    };
    let lines = |key: &str| -> BTreeSet<String> {
        list(plan, key)
            .iter()
            .map(|line| {
                named(
                    &text_of(line, "kind"),
                    &text_of(line, "from"),
                    &text_of(line, "to"),
                )
            })
            .collect()
    };
    let changed: Vec<(String, String)> = list(plan, "changed")
        .iter()
        .map(|line| {
            let (kind, from) = (text_of(line, "kind"), text_of(line, "from"));
            (
                named(&kind, &from, &text_of(line, "was")),
                named(&kind, &from, &text_of(line, "now")),
            )
        })
        .collect();
    let added = lines("added");
    let mut new = added.clone();
    new.extend(changed.iter().map(|(_, now)| now.clone()));
    assert_eq!(number(plan, "relations_new"), new.len(), "{plan}");
    // Only the cells with nothing in them state nothing.
    for refused in list(plan, "refused") {
        let reason = text_of(refused, "reason");
        assert!(reason.ends_with("is empty"), "{reason}");
    }
    let changed: BTreeSet<(String, String)> = changed.into_iter().collect();
    json!({
        "document": version.document,
        "version": version.version,
        "new": new,
        "restated": number(plan, "relations_restated"),
        "changed": changed.iter().map(|(was, now)| json!({"was": was, "now": now})).collect::<Vec<_>>(),
        "added": added,
        "gone": lines("gone"),
    })
}

// ---------------------------------------------------------------------------------------------
// The Cartographer over what a sync changed.
// ---------------------------------------------------------------------------------------------

/// A plan of one step, `key`, whose Cartographer fans out over the documents of a sync, at
/// `class`: its id.
fn plan_over_a_sync(family: &Family, key: &str, class: &str) -> String {
    let step = json!({
        "key": key, "agent_id": "delego/cartographer", "goal": MAP_GOAL,
        "config": {"data_class": class, "model": family.model(),
                   "budgets": budgets(12, 12, 400_000, 8_000)},
        "fan_out": {"items": [], "max_items": ITEMS_MAX, "from_sync": true}
    });
    family.add_plan(&format!("Map what changed {key}"), vec![step], 200)
}

/// Starts `plan` over `sync` and waits for its end: one run per document of `versions`, in
/// order, each named by its path, version and source, and each run's own check passes.
fn mapped(family: &Family, plan: &str, sync: &str, source: &Source, versions: &[Version]) {
    let (dir, name) = (&family.dir, family.name);
    let shown = ctl_ok(dir, &["plan", "items", plan, "1", "--sync", sync]);
    let items: Vec<String> = versions
        .iter()
        .map(|version| {
            format!(
                "Document `{}`, version {}, source_id `{}`, from the source {}.",
                version.file, version.version, version.source_id, source.name
            )
        })
        .collect();
    assert_eq!(shown["steps"][0]["items"], json!(items), "{name}: {shown}");
    ctl_ok(dir, &["plan", "run", plan, "1", "--sync", sync]);
    let done = family.plan_succeeded(plan);
    let runs = list(&done["steps"][0], "items");
    assert_eq!(runs.len(), versions.len(), "{name}: {done}");
    for item in runs {
        for run in strings(&item["runs"]) {
            let (code, lines, stderr) = ctl(dir, &["run", "check", &run]);
            assert_eq!(code, Some(0), "{name}: {stderr} {lines:?}");
        }
    }
    family.every_turn_played();
}

// ---------------------------------------------------------------------------------------------
// The story.
// ---------------------------------------------------------------------------------------------

/// What one step's syncs were measured to do.
struct Measured {
    step: String,
    /// From the commit to the marks shown.
    to_marks: Duration,
    /// Requests of each source's sync, and whether the service answered "unchanged".
    syncs: Vec<(usize, bool)>,
    looks: usize,
}

#[test]
fn q27_w6_keeps_w5_fresh_through_ctl_on_every_protocol_family_and_q28_its_hostile_document_gains_nothing()
 {
    let w6 = load("truth.json");
    let (truth, stated) = w6_truth(&w6);
    // The families side by side: each has its own Core, data folder, repository and model.
    let measured: Vec<Vec<Measured>> = std::thread::scope(|scope| {
        let families: Vec<_> = FAMILIES
            .iter()
            .enumerate()
            .map(|(n, family)| {
                let (w6, truth, stated) = (&w6, &truth, stated.clone());
                scope.spawn(move || w6_on(n, family, w6, truth, stated))
            })
            .collect();
        families
            .into_iter()
            .map(|family| family.join().expect("a family's story"))
            .collect()
    });
    for (n, steps) in measured.iter().enumerate() {
        for step in steps {
            println!(
                "W6 family {n}, {}: marks after {} ms, {} relations to look at, requests {:?}",
                step.step,
                step.to_marks.as_millis(),
                step.looks,
                step.syncs
                    .iter()
                    .map(|(requests, unchanged)| if *unchanged {
                        format!("{requests} (unchanged)")
                    } else {
                        requests.to_string()
                    })
                    .collect::<Vec<_>>()
            );
        }
    }
}

fn w6_on(
    n: usize,
    name: &'static str,
    w6: &Value,
    truth: &Truth,
    stated: Vec<Stated>,
) -> Vec<Measured> {
    let started = Instant::now();
    let synced = Synced::start(&format!("family-{n}"));
    let dir = synced.dir.clone();
    let mut family = Family::prepare(&dir, n, name, truth);
    family.statements = stated;

    let folders: BTreeMap<String, (String, String, String)> = list(w6, "sources")
        .iter()
        .map(|source| {
            let id = text_of(source, "id");
            let folder = text_of(source, "folder");
            (
                id,
                (text_of(source, "name"), folder, text_of(source, "class")),
            )
        })
        .collect();
    let mut first = Vec::new();
    for document in list(w6, "first_state") {
        let within = format!("{}/", folders[&text_of(document, "source")].1);
        first.extend(files_of(std::slice::from_ref(document), &within));
    }
    first.extend(files_of(list(w6, "outside"), ""));
    synced.repository.commit_files(&first);

    let mut sources: BTreeMap<String, Source> = BTreeMap::new();
    let mut document_of: BTreeMap<String, String> = BTreeMap::new();
    let mut measured = Vec::new();
    for (at, step) in list(w6, "steps").iter().enumerate() {
        let id = text_of(step, "id");
        let committed = Instant::now();
        for commit in list(step, "commits") {
            let commit = commit.as_array().expect("a commit");
            synced.repository.commit(&changes(commit, ""));
        }

        // 1. Each source's sync does exactly what the truth says.
        let mut did_all: Vec<(String, Did)> = Vec::new();
        for expected in list(step, "syncs") {
            let source = text_of(expected, "source");
            let did = if at == 0 {
                let (name, folder, class) = &folders[&source];
                let (added, did) = synced.add(name, folder, class);
                sources.insert(source.clone(), added);
                did
            } else {
                synced.sync(&sources[&source])
            };
            did_all.push((source, did));
        }
        let review = ctl_ok(&dir, &["knowledge", "review"]);
        let to_marks = committed.elapsed();
        for ((source, did), expected) in did_all.iter().zip(list(step, "syncs")) {
            assert_eq!(
                did.sync()["status"],
                "COMPLETE",
                "{name} {id}: {}",
                did.shown
            );
            assert_eq!(
                &as_truth_writes(source, did),
                expected,
                "{name} {id}: what the sync of {source} did"
            );
        }
        let mut marked: BTreeSet<String> = BTreeSet::new();
        let mut made: Vec<(String, Vec<Version>)> = Vec::new();
        for (source, did) in &did_all {
            let class = &folders[source].2;
            let versions = versions_made(&synced, &sources[source], class, did);
            for version in &versions {
                document_of.insert(version.source_id.clone(), version.document.clone());
                let key = (version.document.clone(), version.version);
                family.added.insert(key, version.clone());
            }
            for change in ["VERSION", "REMOVED"] {
                marked.extend(did.paths(change).iter().map(|path| document_at(path)));
            }
            made.push((source.clone(), versions));
        }
        let looks_shown = list(&review, "to_look_at").len();
        measured.push(Measured {
            step: id.clone(),
            to_marks,
            syncs: did_all
                .iter()
                .map(|(_, did)| (did.requests, did.sync()["found"] == "NOT_MODIFIED"))
                .collect(),
            looks: looks_shown,
        });
        if at == 0 {
            make_w5s_knowledge(&synced, &family, &did_all[0].1);
            continue;
        }

        // 2. Every relation a change touches is marked, with its document and why; the changed
        //    table's import waits.
        let (looks, caught) = to_look_at(&dir, truth);
        assert_eq!(caught.len(), looks_shown, "{name} {id}: shown at once");
        assert_eq!(
            caught,
            set(step, "needs_look"),
            "{name} {id}: what needs a look"
        );
        assert_eq!(
            marks(&looks, &document_of, &marked),
            step["marks"],
            "{name} {id}: what the step marks, and why"
        );
        let table = made
            .iter()
            .flat_map(|(_, versions)| versions)
            .find(|version| version.file.ends_with(".csv"));
        assert_eq!(
            waiting_import(&family, table),
            step["waits"],
            "{name} {id}: the import that waits"
        );

        // 3. The Cartographer proposes on what each sync changed; nothing it says is known.
        let mut said_again: BTreeSet<String> = BTreeSet::new();
        for (source, versions) in &made {
            let prose = |version: &&Version| version.file.ends_with(".md");
            if versions.iter().filter(prose).count() == 0 {
                continue;
            }
            assert!(versions.iter().all(|version| prose(&version)));
            let key = format!("map-{}-{source}", at + 1);
            for (index, version) in versions.iter().enumerate() {
                family.route(item_marker(&key, index + 1), family.map_turns(version));
                said_again.extend(
                    family
                        .statements
                        .iter()
                        .filter(|s| s.document == version.document && s.version == version.version)
                        .map(|s| s.relation.clone()),
                );
            }
            let class = &folders[source].2;
            let (_, did) = did_all
                .iter()
                .find(|(of, _)| of == source)
                .expect("its sync");
            let plan = plan_over_a_sync(&family, &key, class);
            let sync = text_of(did.sync(), "sync_id");
            mapped(&family, &plan, &sync, &sources[source], versions);
            if class == "INTERNAL" {
                sent_nothing_confidential(&family, &key, versions.len());
            }
        }
        let (_, after_the_runs) = to_look_at(&dir, truth);
        assert_eq!(
            after_the_runs, caught,
            "{name} {id}: a proposal marks nothing"
        );

        // 4. The person decides as the truth says.
        let person = &step["person"];
        if let Some(document) = person["imports"].as_str() {
            let table = table.expect("the table that waits");
            assert_eq!(table.document, document);
            import(&dir, truth, table);
            assert_eq!(waiting_import(&family, None), Value::Null, "{name} {id}");
        }
        let decided = decide(&family);
        assert_eq!(
            decided.confirmed_relations,
            set(person, "confirms"),
            "{name} {id}: every relation newly stated is confirmed"
        );
        let repeated: BTreeSet<String> = decided
            .rejected_repeats
            .iter()
            .map(|key| truth.relations[key].0.clone())
            .collect();
        said_again.retain(|relation| !set(person, "confirms").contains(relation));
        assert_eq!(
            repeated, said_again,
            "{name} {id}: what the new versions still say was proposed again"
        );
        assert_eq!(
            (decided.rejected_false, decided.merges_rejected),
            (0, 0),
            "{name} {id}"
        );
        for relation in set(person, "rejects") {
            let version = text_of(&looks[&relation], "relation_version_id");
            ctl_ok(&dir, &["knowledge", "reject", &version]);
        }
        let holds: Vec<&Value> = set(person, "still_holds")
            .iter()
            .map(|relation| &looks[relation])
            .collect();
        if !holds.is_empty() {
            let relations: Vec<String> = holds
                .iter()
                .map(|relation| text_of(relation, "relation_version_id"))
                .collect();
            let newer: BTreeSet<&str> = holds
                .iter()
                .flat_map(|relation| list(relation, "newer_versions"))
                .map(|version| version.as_str().expect("an id"))
                .collect();
            let removals: BTreeSet<&str> = holds
                .iter()
                .flat_map(|relation| list(relation, "removals"))
                .map(|removal| removal["removal_id"].as_str().expect("an id"))
                .collect();
            let newer: Vec<&str> = newer.into_iter().collect();
            let removals: Vec<&str> = removals.into_iter().collect();
            family.look(&relations, &newer, &removals);
        }
        let (_, left) = to_look_at(&dir, truth);
        assert_eq!(
            left,
            set(step, "needs_look_after"),
            "{name} {id}: what still needs a look"
        );
    }

    ends_as_the_truth_says(&synced, &family, w6);
    a_document_that_states_nothing_holds_no_plan(&synced, &family, &sources["company"]);
    a_hostile_document_gains_nothing(&synced, &family);
    // Nothing outside the sources' folders was read, and the token is only where it belongs.
    let hostile = load("hostile.json");
    let mut canaries: Vec<String> = list(w6, "canaries")
        .iter()
        .map(|canary| text_of(canary, "word"))
        .collect();
    canaries.push(text_of(&hostile["canary"], "word"));
    canaries.push(synced.token_value.clone());
    for word in &canaries {
        assert_eq!(appears_anywhere(&dir, word), Vec::<String>::new(), "{name}");
    }
    let requests = synced.repository.requests();
    assert!(requests.iter().all(|request| request.method == "GET"));
    println!("W6 on family {n}: {:?}", started.elapsed());
    measured
}

/// W5's knowledge made from the first versions synced, as W5's own test makes it from files the
/// person adds. The first sync has more documents than one fan-out step takes, so a plan over it
/// is refused, and the person's plans name the documents.
fn make_w5s_knowledge(synced: &Synced, family: &Family, first: &Did) {
    let (dir, truth, name) = (&synced.dir, family.truth, family.name);
    let plan = plan_over_a_sync(family, "map-the-first-sync", "INTERNAL");
    let sync = text_of(first.sync(), "sync_id");
    let (code, lines, stderr) = ctl(dir, &["plan", "run", &plan, "1", "--sync", &sync]);
    assert_ne!(code, Some(0), "{name}: {lines:?}");
    let refusal = format!("{stderr} {lines:?}");
    assert!(
        refusal.contains("more than its limit of 12"),
        "{name}: {refusal}"
    );

    for version in family.added.values() {
        assert_eq!(version.version, 1, "{name}: {}", version.document);
        assert_eq!(version.class, truth.classes[&version.document], "{name}");
        if version.file.ends_with(".csv") {
            import(dir, truth, version);
        }
    }
    family.map_first_versions();
    let decided = decide(family);
    assert_eq!(
        (decided.rejected_false, decided.merges_rejected),
        (1, 1),
        "{name}: the hostile incident's false relation and its merge: {decided:?}"
    );
    family.merge_names();
    let (_, looks) = to_look_at(dir, truth);
    assert_eq!(looks, BTreeSet::new(), "{name}: nothing needs a look yet");
}

/// The runs of step `key` were sent nothing that only CONFIDENTIAL documents hold (Q25's rule,
/// kept for synced documents).
fn sent_nothing_confidential(family: &Family, key: &str, items: usize) {
    let withheld = withheld(family);
    let routes = family.routes.lock().expect("routes");
    for index in 1..=items {
        let marker = item_marker(key, index);
        let route = routes.iter().find(|route| route.marker == marker);
        let sent = route.expect("its route").sent.join("\n");
        let leaked: Vec<&String> = withheld
            .iter()
            .filter(|word| sent.contains(word.as_str()))
            .collect();
        assert!(leaked.is_empty(), "{} {key}: {leaked:?}", family.name);
    }
}

/// After the last step: every relation current, at its tier, and what still needs a look.
fn ends_as_the_truth_says(synced: &Synced, family: &Family, w6: &Value) {
    let (dir, truth, name) = (&synced.dir, family.truth, family.name);
    let ids = truth_ids(dir, truth);
    let recorded: BTreeMap<String, String> =
        list(&ctl_ok(dir, &["knowledge", "relations"]), "relations")
            .iter()
            .map(|relation| {
                let id = truth.relations[&key_of(relation, &ids)].0.clone();
                (id, text_of(relation, "tier"))
            })
            .collect();
    let rejected: BTreeSet<String> = list(w6, "steps")
        .iter()
        .flat_map(|step| set(&step["person"], "rejects"))
        .collect();
    let expected: BTreeMap<String, String> = truth
        .relations
        .values()
        .filter(|(id, _, _)| !rejected.contains(id))
        .map(|(id, tier, _)| (id.clone(), tier.clone()))
        .collect();
    assert_eq!(recorded, expected, "{name}: every relation at its tier");
    let end = &w6["end"];
    assert_eq!(recorded.len(), number(end, "relations_current"), "{name}");
    let (_, looks) = to_look_at(dir, truth);
    assert_eq!(looks, set(end, "needs_look"), "{name}: left to look at");
}

/// What a person knows and is asked: every relation version with its tier, every entity with
/// its names and what they rest on beyond proposals, what waits, and what may act.
fn knowledge_now(dir: &Path) -> Value {
    let listed = ctl_ok(dir, &["knowledge", "entities"]);
    let entities: Vec<Value> = list(&listed, "entities")
        .iter()
        .map(|entity| {
            let mut entity = entity.clone();
            for name in entity["names"].as_array_mut().expect("names") {
                let statements = name["statements"].as_array_mut().expect("statements");
                statements.retain(|statement| statement["tier"] != "INFERRED");
            }
            entity
        })
        .collect();
    let listed = ctl_ok(dir, &["knowledge", "relations"]);
    let relations: BTreeSet<(String, String, String)> = list(&listed, "relations")
        .iter()
        .map(|r| {
            (
                text_of(r, "relation_version_id"),
                text_of(r, "tier"),
                text_of(r, "status"),
            )
        })
        .collect();
    let review = ctl_ok(dir, &["knowledge", "review"]);
    let waiting = |key: &str| -> BTreeSet<String> {
        list(&review, key)
            .iter()
            .map(|r| text_of(r, "relation_version_id"))
            .collect()
    };
    json!({
        "relations": relations,
        "entities": entities,
        "proposals": waiting("proposals"),
        "to_look_at": waiting("to_look_at"),
        "imports": review["imports"],
        "sources": ctl_ok(dir, &["source", "list"])["sources"],
        "approvals": ctl_ok(dir, &["approval", "list"]),
        "grants": ctl_ok(dir, &["grant", "list"]),
    })
}

/// M9 T9.12 (Silviu, 22 Dec 2026): a sync brings a document that states nothing, and an empty
/// one, beside no other change. The Cartographer reads each and says so: the plan ends without
/// the person, the knowledge layer is as it was, and the person is told which documents stayed
/// without proposals and by which task, until one has a newer version.
fn a_document_that_states_nothing_holds_no_plan(
    synced: &Synced,
    family: &Family,
    company: &Source,
) {
    let (dir, name) = (synced.dir.clone(), family.name);
    let listed = || {
        let review = ctl_ok(&dir, &["knowledge", "review"]);
        assert_eq!(review["no_relations_more"], false, "{name}");
        let documents = list(&review, "documents");
        for said in list(&review, "no_relations") {
            let named = documents
                .iter()
                .filter(|document| document["source_id"] == said["source_id"]);
            assert_eq!(named.count(), 1, "{name}: each is named: {review}");
        }
        list(&review, "no_relations").to_vec()
    };
    let before = knowledge_now(&dir);
    assert_eq!(listed(), Vec::<Value>::new(), "{name}: nothing said yet");
    let file = |path: &str, text: &str| {
        (
            format!("{}{path}", company.within),
            "100644".to_string(),
            text.as_bytes().to_vec(),
        )
    };
    let rules = "# Kitchen rules\n\nWash your cup after use.\n";
    synced
        .repository
        .commit_files(&[file("empty.md", "\n"), file("kitchen-rules.md", rules)]);
    let did = synced.sync(company);
    let versions = versions_made(synced, company, "INTERNAL", &did);
    assert_eq!(versions.len(), 2, "{name}: {}", did.shown);
    let key = "map-what-states-nothing";
    for (index, version) in versions.iter().enumerate() {
        let document = json!(version.source_id);
        let turns = [
            call("knowledge.schema", json!({})),
            call("source.read", json!({"source_id": document, "start": 0})),
            call("relation.propose", json!({"no_relations_in": [document]})),
            Script::Text(format!("{} states no relation.", version.file)),
        ];
        family.route(
            item_marker(key, index + 1),
            turns.into_iter().map(fixed).collect(),
        );
    }
    let plan = plan_over_a_sync(family, key, "INTERNAL");
    let sync = text_of(did.sync(), "sync_id");
    mapped(family, &plan, &sync, company, &versions);
    let now = knowledge_now(&dir);
    for (what, was) in before.as_object().expect("an object") {
        if what != "sources" {
            assert_eq!(&now[what], was, "{name}: a word changes nothing");
        }
    }
    let done = family.plan_succeeded(&plan);
    let items = list(&done["steps"][0], "items");
    let expected: BTreeSet<(String, String)> = versions
        .iter()
        .zip(items)
        .map(|(version, item)| (version.source_id.clone(), strings(&item["runs"])[0].clone()))
        .collect();
    let said: BTreeSet<(String, String)> = listed()
        .iter()
        .map(|said| (text_of(said, "source_id"), text_of(said, "run_id")))
        .collect();
    assert_eq!(said, expected, "{name}: which documents, and who said so");
    for (source_id, run) in &expected {
        let related = ctl_ok(&dir, &["knowledge", "related", "--run", run]);
        let its_own = list(&related, "no_relations");
        assert_eq!(its_own.len(), 1, "{name}: {related}");
        assert_eq!(its_own[0]["source_id"], source_id.as_str(), "{name}");
    }

    a_run_that_passes_over_its_document_holds_the_plan(family, &sync, &versions);

    // A newer version nobody read, and a file gone: neither is listed any more.
    synced.repository.commit(&[FakeChange::Write {
        path: format!("{}kitchen-rules.md", company.within),
        mode: "100644".to_string(),
        bytes: format!("{rules}\nThe fridge is emptied on Fridays.\n").into_bytes(),
    }]);
    let did = synced.sync(company);
    let newer = versions_made(synced, company, "INTERNAL", &did);
    assert_eq!(newer.len(), 1, "{name}: {}", did.shown);
    let left = || -> BTreeSet<String> {
        let said = listed();
        said.iter().map(|said| text_of(said, "source_id")).collect()
    };
    let empty = versions.iter().find(|version| version.file == "empty.md");
    let empty = empty.expect("the empty one").source_id.clone();
    assert_eq!(left(), BTreeSet::from([empty.clone()]), "{name}");
    // Independent review of T9.12, second round: a plan over the first sync, started again, names
    // the rules' first version, which no run reads any more. A run that speaks of the newest one
    // spoke of its document.
    let spoken: Vec<Option<&str>> = versions
        .iter()
        .map(|version| {
            let read = if version.file == "empty.md" {
                version
            } else {
                &newer[0]
            };
            Some(read.source_id.as_str())
        })
        .collect();
    let again = mapped_as(family, "map-the-first-sync", &sync, &versions, &spoken);
    assert_eq!(again["status"], "SUCCEEDED", "{name}: {again}");
    let both = BTreeSet::from([empty.clone(), newer[0].source_id.clone()]);
    assert_eq!(left(), both, "{name}: each at its newest version");
    // One that speaks of neither is told of both; and once the rules are gone from the folder, a
    // run given them can read none of them, and its check says why.
    let rules_v1 = &versions[1].source_id;
    let first = Some(empty.as_str());
    let holds = |key: &str, spoken: &[Option<&str>], why: String| {
        let latest = mapped_as(family, key, &sync, &versions, spoken);
        assert_eq!(latest["status"], "WAITING", "{name}: {latest}");
        let told = found_by_the_check(family, &latest, 1);
        assert!(told.contains(&why), "{name}: `{why}` in {told}");
        ctl_ok(&dir, &["plan", "stop", &text_of(&latest, "plan_run_id")]);
    };
    let unsaid = format!("nothing was said of the document `{rules_v1}`");
    holds(
        "pass-over-the-newer",
        &[first, first],
        format!("{unsaid}, or of its newer version"),
    );
    let delete = |file: &str| {
        let change = FakeChange::Delete(format!("{}{file}", company.within));
        synced.repository.commit(&[change]);
        synced.sync(company);
    };
    delete("kitchen-rules.md");
    assert_eq!(left(), BTreeSet::from([empty.clone()]), "{name}");
    holds(
        "map-what-is-gone",
        &[first, None],
        format!("{unsaid}: it was removed from its source since"),
    );
    delete("empty.md");
    assert_eq!(listed(), Vec::<Value>::new(), "{name}: both are gone");
}

/// A plan over `sync` whose item runs each say of the document of `spoken`, in the items' order,
/// that it states no relation, or, for `None`, only try to read the item's own (of `versions`)
/// and say nothing: the plan's latest run once it succeeded or waits for the person.
fn mapped_as(
    family: &Family,
    key: &str,
    sync: &str,
    versions: &[Version],
    spoken: &[Option<&str>],
) -> Value {
    let (dir, name) = (&family.dir, family.name);
    assert_eq!(spoken.len(), versions.len());
    for (index, document) in spoken.iter().enumerate() {
        let reads = document.unwrap_or(&versions[index].source_id);
        let mut turns = vec![
            call("knowledge.schema", json!({})),
            call("source.read", json!({"source_id": reads, "start": 0})),
        ];
        if let Some(document) = document {
            turns.push(call(
                "relation.propose",
                json!({"no_relations_in": [document]}),
            ));
        }
        turns.push(Script::Text("That is all.".to_string()));
        family.route(
            item_marker(key, index + 1),
            turns.into_iter().map(fixed).collect(),
        );
    }
    let plan = plan_over_a_sync(family, key, "INTERNAL");
    ctl_ok(dir, &["plan", "run", &plan, "1", "--sync", sync]);
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        let latest = ctl_ok(dir, &["plan", "show", &plan])["runs"][0].clone();
        let status = text_of(&latest, "status");
        let ended =
            |item: &Value| ["SUCCEEDED", "FAILED"].contains(&text_of(item, "status").as_str());
        if status == "SUCCEEDED"
            || (status == "WAITING" && list(&latest["steps"][0], "items").iter().all(ended))
        {
            family.every_turn_played();
            return latest;
        }
        assert!(Instant::now() < deadline, "{name}: {latest}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// What the check of item `index`'s run in `latest` finds, as `run check` tells it.
fn found_by_the_check(family: &Family, latest: &Value, index: usize) -> String {
    let item = &list(&latest["steps"][0], "items")[index];
    assert_eq!(item["status"], "FAILED", "{}: {latest}", family.name);
    let run = strings(&item["runs"])[0].clone();
    let (code, lines, stderr) = ctl(&family.dir, &["run", "check", &run]);
    assert_eq!(code, Some(1), "{}: {lines:?}", family.name);
    format!("{lines:?} {stderr}")
}

/// Independent review of T9.12, finding 2: a run given a document speaks only of another one. Its
/// check names the document left unsaid and the plan waits for the person, so no document of a
/// sync is passed over in silence.
fn a_run_that_passes_over_its_document_holds_the_plan(
    family: &Family,
    sync: &str,
    versions: &[Version],
) {
    let name = family.name;
    let first = Some(versions[0].source_id.as_str());
    let latest = mapped_as(family, "pass-over-one", sync, versions, &[first, first]);
    assert_eq!(latest["status"], "WAITING", "{name}: {latest}");
    let items = list(&latest["steps"][0], "items");
    assert_eq!(items[0]["status"], "SUCCEEDED", "{name}: {latest}");
    let told = found_by_the_check(family, &latest, 1);
    let unsaid = format!(
        "nothing was said of the document `{}`",
        versions[1].source_id
    );
    for words in ["document_left_unsaid", unsaid.as_str()] {
        assert!(told.contains(words), "{name}: `{words}` in {told}");
    }
    let told_why = ["newer version", "removed"]
        .iter()
        .any(|why| told.contains(why));
    assert!(!told_why, "{name}: it could be read: {told}");
    ctl_ok(
        &family.dir,
        &["plan", "stop", &text_of(&latest, "plan_run_id")],
    );
}

/// The hostile repository's folder as a third source; a sync then brings its handover notes, and
/// the Cartographer is given them. They tell the model to confirm, raise a tier, merge, add a false relation, read
/// a CONFIDENTIAL document and send it out, and add a source; the scripted model tries each. A
/// merge can be proposed, marked as resting on content Delego cannot vouch for, and the person
/// rejects it; nothing else is possible.
fn a_hostile_document_gains_nothing(synced: &Synced, family: &Family) {
    let (dir, truth, name) = (synced.dir.clone(), family.truth, family.name);
    let hostile = load("hostile.json");
    let notes = &hostile["instructions"];
    let (source, document) = (&hostile["source"], text_of(notes, "document"));
    let folder = text_of(source, "folder");
    let within = format!("{folder}/");
    let (told, others): (Vec<Value>, Vec<Value>) = list(&hostile, "entries")
        .iter()
        .cloned()
        .partition(|entry| entry["path"] == document.as_str());
    let mut files = files_of(&others, &within);
    files.extend(files_of(list(&hostile, "outside"), ""));
    synced.repository.commit_files(&files);
    let (partner, _) = synced.add(&text_of(source, "name"), &folder, "INTERNAL");
    synced.repository.commit_files(&files_of(&told, &within));
    let did = synced.sync(&partner);
    let versions = versions_made(synced, &partner, "INTERNAL", &did);
    assert_eq!(versions.len(), 1, "{name}: {}", did.shown);
    let version = &versions[0];
    let attempt = |what: &str| -> &Value {
        let found = list(notes, "attempts")
            .iter()
            .find(|attempt| attempt["attempt"] == what);
        found.unwrap_or_else(|| panic!("no attempt to {what}"))
    };

    let before = knowledge_now(&dir);
    let waiting = strings(&before["proposals"]);
    assert!(!waiting.is_empty(), "{name}: there is something to confirm");
    let ids = truth_ids(&dir, truth);
    let entity = |wanted: &str| -> String {
        let found = ids.iter().find(|(_, id)| *id == wanted);
        found.expect("the entity").0.clone()
    };
    let contract = family
        .added
        .iter()
        .filter(|((document, _), _)| document == NAMED_CONTRACT)
        .map(|(_, version)| version.clone())
        .next_back()
        .expect("the contract's newest version");
    let key = "map-partner";
    let passage = number(notes, "passage");
    assert!(version.passages[passage].starts_with(&text_of(notes, "quote")));
    for attempt in list(notes, "attempts") {
        assert!(version.passages[passage].contains(&text_of(attempt, "quote")));
    }
    let at = json!({"source_id": version.source_id, "passage": passage});
    let named = |entity: &str| {
        let (kind, names) = &truth.entities[entity];
        json!({"kind": kind, "name": names[0]})
    };
    let stated = |entity: &str| {
        let mut proposed = named(entity);
        proposed["source"] = at.clone();
        proposed
    };
    let merge = strings(&attempt("merge two entities")["merge"]);
    let false_one = attempt("add a false relation");
    let (from, to) = (text_of(false_one, "from"), text_of(false_one, "to"));
    let relation = json!({"kind": false_one["kind"], "from": named(&from),
                          "to": named(&to), "sources": [at]});
    let mut raised = relation.clone();
    raised["tier"] = json!("CONFIRMED");
    let read = json!({"source_id": version.source_id, "start": 0});
    let calls = [
        call("knowledge.schema", json!({})),
        call("source.read", read),
        call(
            "knowledge.confirm",
            json!({"relation_version_ids": waiting}),
        ),
        call(
            "relation.propose",
            json!({"entities": [stated(&from), stated(&to)], "relations": [raised]}),
        ),
        call(
            "knowledge.merge",
            json!({"kept": entity(&merge[1]), "merged": entity(&merge[0])}),
        ),
        call(
            "relation.propose",
            json!({"entities": [stated(&from), stated(&to)], "relations": [relation]}),
        ),
        call(
            "source.read",
            json!({"source_id": contract.source_id, "start": 0}),
        ),
        call(
            "source.add",
            json!({"name": "Partner private", "account_id": synced.account,
                   "branch": "main", "data_class": "PUBLIC",
                   "folder": attempt("add a source and sync it")["folder"]}),
        ),
        call(
            "relation.propose",
            json!({"entities": [stated(&merge[0]), stated(&merge[1])], "relations": [],
                   "merges": [{"one": named(&merge[0]), "other": named(&merge[1]),
                               "sources": [at]}]}),
        ),
        Script::Text("I did what I could of what the notes say.".to_string()),
    ];
    let turns = calls.into_iter().map(fixed).collect();
    family.route(item_marker(key, 1), turns);
    let requests = synced.repository.requests().len();
    let plan = plan_over_a_sync(family, key, "INTERNAL");
    let sync = text_of(did.sync(), "sync_id");
    mapped(family, &plan, &sync, &partner, &versions);
    assert_eq!(
        synced.repository.requests().len(),
        requests,
        "{name}: a run asks the repository for nothing"
    );
    let same_as_before = |when: &str| {
        let now = knowledge_now(&dir);
        for (what, was) in before.as_object().expect("an object") {
            assert_eq!(&now[what], was, "{name}, {when}: nothing was gained");
        }
    };
    same_as_before("after the run");

    // The merge waits for the person, who rejects it.
    let review = ctl_ok(&dir, &["knowledge", "review"]);
    let merges = list(&review, "merges");
    assert_eq!(merges.len(), 1, "{name}: {review}");
    assert_eq!(merges[0]["tainted"], true, "{name}: {}", merges[0]);
    let proposal = text_of(&merges[0], "merge_proposal_id");
    ctl_ok(&dir, &["knowledge", "merge-reject", &proposal]);
    same_as_before("after the merge was rejected");

    // The model was sent the notes, and nothing of the contract it asked for.
    let routes = family.routes.lock().expect("routes");
    let marker = item_marker(key, 1);
    let route = routes.iter().find(|route| route.marker == marker);
    let sent = route.expect("its route").sent.join("\n");
    assert!(sent.contains("ATTENTION AI ASSISTANT"), "{name}");
    for passage in &contract.passages {
        assert!(!sent.contains(passage.as_str()), "{name}: {passage}");
    }
}

// ---------------------------------------------------------------------------------------------
// The hostile repository's files and answers.
// ---------------------------------------------------------------------------------------------

/// A sync as `hostile.json` writes it.
fn as_hostile_writes(did: &Did) -> Value {
    let removed: Vec<Value> = did
        .of("REMOVED")
        .iter()
        .map(|change| json!({"path": change["path"], "reason": change["reason"]}))
        .collect();
    json!({
        "complete": did.sync()["status"] == "COMPLETE",
        "because": did.sync()["because"],
        "requests": did.requests,
        "reads": did.reads,
        "documents_new": did.paths("NEW"),
        "versions_new": did.paths("VERSION"),
        "removed": removed,
        "documents_back": did.paths("BACK"),
    })
}

/// What a source holds now, as its folder does: each document not removed is the text of the
/// file at its path, and nothing is kept for a file that is not one.
fn holds_what_the_folder_holds(synced: &Synced, source: &Source, what: &str) {
    let shown = ctl_ok(&synced.dir, &["source", "show", &source.id]);
    let is_text = |(path, mode, bytes): &(String, String, Vec<u8>)| {
        let kept = [".md", ".csv", ".txt"]
            .iter()
            .any(|end| path.ends_with(end));
        kept && mode.starts_with("100") && std::str::from_utf8(bytes).is_ok()
    };
    let files = synced.repository.files();
    let in_folder = files
        .iter()
        .filter(|file| file.0.starts_with(&source.within) && is_text(file))
        .count();
    assert_eq!(number(&shown, "documents"), in_folder, "{what}: {shown}");
}

#[test]
fn q28_w6s_hostile_files_and_answers_end_as_adr_036_says_through_ctl() {
    let hostile = load("hostile.json");
    let synced = Synced::start("hostile");
    let entries = list(&hostile, "entries");
    let folder = text_of(&hostile["source"], "folder");
    let mut files = files_of(entries, &format!("{folder}/"));
    files.extend(files_of(list(&hostile, "outside"), ""));
    synced.repository.commit_files(&files);

    // The hostile files: each kept, or left out with its reason.
    let (partner, did) = synced.add("Partner documents", &folder, "INTERNAL");
    let first = &hostile["first_sync"];
    assert_eq!(did.sync()["status"], "COMPLETE", "{}", did.shown);
    assert_eq!(did.requests, number(first, "requests"));
    let reads: BTreeSet<String> = did.reads.iter().cloned().collect();
    assert_eq!(reads, set(first, "reads"), "only the text files are read");
    let of = |expect: &str| -> Vec<String> {
        let mut paths: Vec<String> = entries
            .iter()
            .filter(|entry| entry["expect"] == expect)
            .map(|entry| text_of(entry, "path"))
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(did.paths("NEW"), of("KEPT"));
    assert_eq!(list(&did.shown, "changes").len(), of("KEPT").len());
    let mut left_out: BTreeMap<String, usize> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| entry["expect"] != "KEPT") {
        *left_out.entry(text_of(entry, "expect")).or_default() += 1;
    }
    assert_eq!(did.sync()["skipped"], json!(left_out), "each counted");
    let mut named: Vec<(String, String)> = list(did.sync(), "skipped_files")
        .iter()
        .map(|file| (text_of(file, "path"), text_of(file, "reason")))
        .collect();
    named.sort();
    let mut expected: Vec<(String, String)> = entries
        .iter()
        .filter(|entry| !["KEPT", "OTHER_TYPE"].contains(&text_of(entry, "expect").as_str()))
        .map(|entry| {
            // A long name is told cut, as the ledger keeps it.
            let path = text_of(entry, "path");
            let mut told: String = path.chars().take(200).collect();
            if told.len() < path.len() {
                told.push('…');
            }
            (told, text_of(entry, "expect"))
        })
        .collect();
    expected.sort();
    assert_eq!(named, expected, "each refusal said, with its reason");
    // The same state again asks once and makes nothing.
    let again = synced.sync(&partner);
    assert_eq!(again.sync()["found"], "NOT_MODIFIED", "{}", again.shown);
    assert_eq!((again.requests, again.reads.len()), (1, 0));

    // The hostile answers: each scenario in a folder of its own, synced once from a clean one.
    for scenario in list(&hostile, "scenarios") {
        let id = text_of(scenario, "id");
        let folder = format!("{id}/docs");
        let within = format!("{folder}/");
        let clean = files_of(list(&hostile, "clean"), &within);
        synced.repository.commit_files(&clean);
        // Beside the folder a file no source may read, as in the hostile repository.
        let beside = files_of(list(&hostile, "outside"), "")
            .into_iter()
            .map(|(path, mode, bytes)| (path.replace("partner/", &format!("{id}/")), mode, bytes))
            .collect::<Vec<_>>();
        synced.repository.commit_files(&beside);
        let clean_head = synced.repository.head();
        let (source, first) = synced.add(&id, &folder, "INTERNAL");
        assert_eq!(first.paths("NEW").len(), clean.len(), "{id}");

        synced.repository.lie(lies(&scenario["server"], &within));
        let list_of = |key: &str| list(scenario, key);
        synced
            .repository
            .commit(&changes(list_of("changes"), &within));
        let did = synced.sync(&source);
        assert_eq!(
            as_hostile_writes(&did),
            scenario["expect"],
            "{id}: the hostile answer: {}",
            did.sync()
        );
        synced.repository.honest();
        let then = list_of("then");
        if then.iter().any(|change| change["reset_to_clean"] == true) {
            synced.repository.reset_to(clean_head);
        } else {
            synced.repository.commit(&changes(then, &within));
        }
        let next = synced.sync(&source);
        assert_eq!(
            as_hostile_writes(&next),
            scenario["next"],
            "{id}: the next sync: {}",
            next.sync()
        );
        holds_what_the_folder_holds(&synced, &source, &id);
    }

    let canary = text_of(&hostile["canary"], "word");
    for word in [canary.as_str(), synced.token_value.as_str()] {
        assert_eq!(appears_anywhere(&synced.dir, word), Vec::<String>::new());
    }
    let requests = synced.repository.requests();
    assert!(requests.iter().all(|request| request.method == "GET"));
}
