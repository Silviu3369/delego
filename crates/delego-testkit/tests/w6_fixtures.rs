//! The self-check of W6, "W5 kept fresh", `fixtures/w6` (M9 T9.4).
//!
//! `truth.json` changes W5's documents step by step in a repository's folders and says what the
//! sync after each step reads, makes and marks. `hostile.json` is a repository that wants more
//! than it is owed. Both say what Delego must do before the code that does it exists, so this
//! file holds them against a small model of ADR-036 ([`sync`]) and against W5's truth: what a
//! sync reads follows from the files, what needs a look from the relations' documents, and each
//! refused name from the path rules.

mod w5_truth;

use delego_domain::text::is_invisible;
use delego_storage::paths::check_logical_path;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use w5_truth::{CLASSES, W5, list_of, load, mentions, number_of, strings_of, text_of};

/// The limits of a source (ADR-036, 4; its bytes in all: ADR-037, 11).
const MAX_ENTRIES: usize = 10_000;
const MAX_FILES: usize = 1_000;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_SOURCE_BYTES: usize = 256 * 1024 * 1024;

fn w6_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w6")
}

fn load_w6(name: &str) -> Value {
    let text =
        std::fs::read_to_string(w6_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The bytes a `content` stands for (`fixtures/w6/README.md`, "Contents").
fn content(spec: &Value) -> Vec<u8> {
    let read = |folder: PathBuf, file: &str| {
        let path = folder.join("documents").join(file);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    if let Some(file) = spec["w5"].as_str() {
        read(w5_truth::w5_dir(), file)
    } else if let Some(file) = spec["file"].as_str() {
        read(w6_dir(), file)
    } else if let Some(text) = spec["text"].as_str() {
        text.as_bytes().to_vec()
    } else if let Some(hex) = spec["hex"].as_str() {
        assert_eq!(hex.len() % 2, 0, "{hex}");
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
            .collect()
    } else if let Some(text) = spec["repeat"].as_str() {
        let mut bytes = text.repeat(number_of(spec, "times")).into_bytes();
        bytes.extend(spec["then"].as_str().unwrap_or_default().as_bytes());
        bytes
    } else {
        panic!("no content in {spec}")
    }
}

// ---------------------------------------------------------------------------------------------
// A repository, as git keeps it: each commit a list of files.
// ---------------------------------------------------------------------------------------------

const FILE: &str = "100644";
const EXECUTABLE: &str = "100755";
const LINK: &str = "120000";
const SUBMODULE: &str = "160000";

#[derive(Clone, Debug, PartialEq, Eq)]
struct File {
    path: String,
    mode: String,
    bytes: Vec<u8>,
}

struct Repository {
    commits: Vec<Vec<File>>,
    head: usize,
}

impl Repository {
    fn of(files: Vec<File>) -> Repository {
        Repository {
            commits: vec![files],
            head: 0,
        }
    }

    /// Applies `changes` as one commit on the branch. `folder` is put before each path (hostile
    /// changes name paths within the source's folder).
    fn commit(&mut self, changes: &[Value], folder: &str) {
        if changes.is_empty() {
            return;
        }
        if changes[0]["reset_to_clean"] == true {
            self.head = 0;
            return;
        }
        let mut files = self.commits[self.head].clone();
        let at = |path: &str| format!("{folder}{path}");
        let delete = |files: &mut Vec<File>, path: &str| {
            let before = files.len();
            files.retain(|file| file.path != path);
            assert_eq!(files.len() + 1, before, "{path} is there once to delete");
        };
        for change in changes {
            if let Some(path) = change["write"].as_str() {
                let file = File {
                    path: at(path),
                    mode: change["mode"].as_str().unwrap_or(FILE).to_string(),
                    bytes: content(&change["content"]),
                };
                match files.iter_mut().find(|f| f.path == file.path) {
                    Some(there) => {
                        assert_ne!(*there, file, "{path}: a change changes the file");
                        *there = file;
                    }
                    None => files.push(file),
                }
            } else if let Some(path) = change["delete"].as_str() {
                delete(&mut files, &at(path));
            } else if let Some(from) = change["move"].as_str() {
                let to = at(&text_of(change, "to"));
                assert!(files.iter().all(|f| f.path != to), "{to} is free");
                let file = files.iter_mut().find(|f| f.path == at(from));
                file.unwrap_or_else(|| panic!("{from} is there to move"))
                    .path = to;
            } else if let Some(path) = change["generate"].as_str() {
                let bytes = content(&change["content"]);
                for n in 0..number_of(change, "count") {
                    files.push(File {
                        path: at(&path.replace("{n}", &n.to_string())),
                        mode: FILE.to_string(),
                        bytes: bytes.clone(),
                    });
                }
            } else if let Some(path) = change["delete_generated"].as_str() {
                let generated: BTreeSet<String> = (0..number_of(change, "count"))
                    .map(|n| at(&path.replace("{n}", &n.to_string())))
                    .collect();
                files.retain(|file| !generated.contains(&file.path));
            } else {
                panic!("not a change: {change}");
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        self.commits.push(files);
        self.head = self.commits.len() - 1;
    }
}

// ---------------------------------------------------------------------------------------------
// A model of ADR-036's sync: what it reads, makes and marks. Nothing of it is Delego's code.
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
struct Document {
    versions: Vec<Vec<u8>>,
    /// Why it is removed, while it is.
    removed: Option<String>,
}

/// What Delego keeps of a source.
#[derive(Default)]
struct Source {
    documents: BTreeMap<String, Document>,
    /// The files read and refused for what they hold, so they are not read again.
    refused: BTreeMap<String, Vec<u8>>,
    /// The head and the folder of the last sync, while that sync was complete.
    complete: Option<(usize, Vec<File>)>,
}

#[derive(Debug, Default)]
struct Outcome {
    found: &'static str,
    because: Option<&'static str>,
    requests: usize,
    reads: Vec<String>,
    new: Vec<String>,
    versions: Vec<(String, usize)>,
    removed: Vec<(String, String)>,
    back: Vec<String>,
}

/// What a file of a listing is to a sync, before any of it is read (ADR-036, 5).
fn class_of(file: &File, size: usize, twins: &BTreeMap<String, usize>) -> &'static str {
    let path = &file.path;
    if file.mode == SUBMODULE {
        return "SUBMODULE";
    }
    if file.mode == LINK {
        return "LINK";
    }
    assert!([FILE, EXECUTABLE].contains(&file.mode.as_str()), "{path}");
    if !is_text_name(path) {
        return "OTHER_TYPE";
    }
    if check_logical_path(path).is_err() || path.contains('\\') || path.chars().any(is_invisible) {
        return "REFUSED_NAME";
    }
    if twins[&path.to_lowercase()] > 1 {
        return "SAME_BUT_CASE";
    }
    if size > MAX_FILE_BYTES {
        return "TOO_LARGE";
    }
    "KEPT"
}

fn is_text_name(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| {
        ["md", "txt", "csv", "json"].contains(&extension.to_lowercase().as_str())
    })
}

/// One sync of `folder`, against a service that answers as `server` says.
fn sync(source: &mut Source, repository: &Repository, folder: &str, server: &Value) -> Outcome {
    let mut did = Outcome {
        requests: 1, // the branch
        ..Outcome::default()
    };
    let last = source.complete.take();
    let gone = server["branch_gone"] == true;
    if let Some((head, _)) = &last
        && *head == repository.head
        && !gone
    {
        did.found = "NOT_MODIFIED";
        source.complete = last;
        return did;
    }
    let stop = |mut did: Outcome, because| {
        did.because = Some(because);
        did
    };
    did.requests += 1; // the repository
    if gone {
        return stop(did, "BRANCH_GONE");
    }
    if server["other_repository"] == true {
        return stop(did, "ANOTHER_REPOSITORY");
    }
    // From here on, only the commit the first answer named.
    let commit = &repository.commits[repository.head];
    let mut above = String::new();
    let mut found = true;
    for part in folder.split('/') {
        did.requests += 1; // the tree that should hold `part`
        above = format!("{above}{part}/");
        found = commit.iter().any(|file| file.path.starts_with(&above));
        if !found {
            break;
        }
    }
    let files: Vec<File> = commit
        .iter()
        .filter_map(|file| {
            Some(File {
                path: file.path.strip_prefix(&above)?.to_string(),
                ..file.clone()
            })
        })
        .collect();
    if let Some((_, before)) = &last
        && *before == files
        && found
    {
        did.found = "SAME_FOLDER";
        source.complete = Some((repository.head, files));
        return did;
    }
    did.found = "CHANGED";
    if found {
        did.requests += 1; // the folder's tree, whole
    }
    if server["truncated_without"].is_array() {
        return stop(did, "LISTING_NOT_WHOLE");
    }
    let claimed = |file: &File| {
        if server["claims_size"]["path"] == file.path.as_str() {
            server["claims_size"]["size"].as_u64().map(|n| n as usize)
        } else {
            Some(file.bytes.len())
        }
    };
    let bad_id = |file: &File| server["gives_id"]["path"] == file.path.as_str();
    if files.iter().any(|f| claimed(f).is_none() || bad_id(f)) {
        return stop(did, "ANSWER_NOT_READ");
    }
    let size = |file: &File| claimed(file).expect("a size");
    let mut twins: BTreeMap<String, usize> = BTreeMap::new();
    for file in &files {
        *twins.entry(file.path.to_lowercase()).or_default() += 1;
    }
    let classes: Vec<&str> = files
        .iter()
        .map(|file| class_of(file, size(file), &twins))
        .collect();
    let wanted: Vec<&File> = files
        .iter()
        .zip(&classes)
        .filter(|(_, class)| **class == "KEPT")
        .map(|(file, _)| file)
        .collect();
    if files.len() > MAX_ENTRIES
        || wanted.len() > MAX_FILES
        || wanted.iter().map(|file| size(file)).sum::<usize>() > MAX_SOURCE_BYTES
    {
        return stop(did, "ABOVE_THE_LIMITS");
    }
    let mut kept = BTreeSet::new();
    for file in wanted {
        let path = &file.path;
        let known = source.documents.get(path);
        let same = known.is_some_and(|d| d.versions.last() == Some(&file.bytes));
        if !same && source.refused.get(path) != Some(&file.bytes) {
            did.requests += 1;
            did.reads.push(path.clone());
            let answer = if server["answers"]["path"] == path.as_str() {
                content(&server["answers"]["content"])
            } else {
                file.bytes.clone()
            };
            // Its bytes must give the id the listing named, and have the size it named.
            if answer != file.bytes || answer.len() != size(file) {
                return stop(did, "NOT_WHAT_WAS_LISTED");
            }
        }
        if std::str::from_utf8(&file.bytes).is_err() {
            source.refused.insert(path.clone(), file.bytes.clone());
            continue;
        }
        kept.insert(path.clone());
        match source.documents.get_mut(path) {
            None => {
                source.documents.insert(
                    path.clone(),
                    Document {
                        versions: vec![file.bytes.clone()],
                        removed: None,
                    },
                );
                did.new.push(path.clone());
            }
            Some(document) => {
                if document.removed.take().is_some() {
                    did.back.push(path.clone());
                }
                if !same {
                    document.versions.push(file.bytes.clone());
                    did.versions.push((path.clone(), document.versions.len()));
                }
            }
        }
    }
    for (path, document) in &mut source.documents {
        if document.removed.is_some() || kept.contains(path) {
            continue;
        }
        let reason = match files.iter().position(|file| file.path == *path) {
            None => "GONE",
            Some(at) if classes[at] == "KEPT" => "NOT_UTF8",
            Some(at) => classes[at],
        };
        document.removed = Some(reason.to_string());
        did.removed.push((path.clone(), reason.to_string()));
    }
    source.complete = Some((repository.head, files));
    did
}

fn sorted(list: &[String]) -> Vec<String> {
    let mut list = list.to_vec();
    list.sort();
    list
}

// ---------------------------------------------------------------------------------------------
// truth.json: W5's documents, changed
// ---------------------------------------------------------------------------------------------

/// A document's id in the truth: its file's name without the folder and the extension.
fn document_at(path: &str) -> String {
    let name = path.rsplit('/').next().expect("a name");
    name.rsplit_once('.').expect("an extension").0.to_string()
}

struct W6 {
    w5: W5,
    truth: Value,
}

fn load_truth() -> W6 {
    W6 {
        w5: load(),
        truth: load_w6("truth.json"),
    }
}

impl W6 {
    /// (kind, from, to) of a relation, W5's or W6's own.
    fn relation(&self, id: &str) -> (String, String, String) {
        if let Some(r) = self.w5.relations.iter().find(|r| r.id == id) {
            return (r.kind.clone(), r.from.clone(), r.to.clone());
        }
        let own = list_of(&self.truth, "relations");
        let r = own.iter().find(|r| r["id"] == id);
        let r = r.unwrap_or_else(|| panic!("no relation {id}"));
        (text_of(r, "kind"), text_of(r, "from"), text_of(r, "to"))
    }

    /// (kind, names) of an entity, W5's or W6's own.
    fn entity(&self, id: &str) -> (String, Vec<String>) {
        if let Some(e) = self.w5.entities.get(id) {
            return (e.kind.clone(), e.names.clone());
        }
        let own = list_of(&self.truth, "entities");
        let e = own.iter().find(|e| e["id"] == id);
        let e = e.unwrap_or_else(|| panic!("no entity {id}"));
        (text_of(e, "kind"), strings_of(e, "names"))
    }

    fn version(&self, document: &str, version: usize) -> Option<&Value> {
        list_of(&self.truth, "versions")
            .iter()
            .find(|v| v["document"] == document && number_of(v, "version") == version)
    }

    /// The relations a version of a prose document states, as the truth lists them.
    fn states(&self, document: &str, version: usize) -> BTreeSet<String> {
        let version = self.version(document, version);
        let version = version.unwrap_or_else(|| panic!("{document}: not in `versions`"));
        list_of(version, "states")
            .iter()
            .map(|s| text_of(s, "relation"))
            .collect()
    }

    fn repository(&self) -> Repository {
        let mut files: Vec<File> = list_of(&self.truth, "outside")
            .iter()
            .map(|f| File {
                path: text_of(f, "path"),
                mode: FILE.to_string(),
                bytes: content(&f["content"]),
            })
            .collect();
        for f in list_of(&self.truth, "first_state") {
            files.push(File {
                path: format!(
                    "{}/{}",
                    self.folder(&text_of(f, "source")),
                    text_of(f, "path")
                ),
                mode: FILE.to_string(),
                bytes: content(&f["content"]),
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Repository::of(files)
    }

    fn folder(&self, source: &str) -> String {
        let sources = list_of(&self.truth, "sources");
        let found = sources.iter().find(|s| s["id"] == source);
        text_of(
            found.unwrap_or_else(|| panic!("no source {source}")),
            "folder",
        )
    }

    /// The relations version `version` of a table states, through W5's maps for it.
    fn rows_state(&self, document: &str, version: usize) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        for (map_id, map) in &self.w5.maps {
            if map.document != document {
                continue;
            }
            for key in self.w5.imported(map_id, version).into_keys() {
                let relation = self
                    .w5
                    .relations
                    .iter()
                    .find(|r| (r.kind.clone(), r.from.clone(), r.to.clone()) == key);
                ids.insert(relation.unwrap_or_else(|| panic!("{key:?}")).id.clone());
            }
        }
        ids
    }
}

#[test]
fn w6_first_state_is_w5s_first_versions_in_two_folders() {
    let w6 = load_truth();
    let sources = list_of(&w6.truth, "sources");
    let folders = strings(sources, "folder");
    for (n, folder) in folders.iter().enumerate() {
        check_logical_path(folder).unwrap_or_else(|e| panic!("{folder}: {e}"));
        for other in &folders[n + 1..] {
            let (a, b) = (format!("{folder}/"), format!("{other}/"));
            assert!(
                !a.starts_with(&b) && !b.starts_with(&a),
                "{folder} and {other}: one file in one source"
            );
        }
    }
    let mut seen = BTreeSet::new();
    for file in list_of(&w6.truth, "first_state") {
        let (document, path) = (text_of(file, "document"), text_of(file, "path"));
        let w5 = w6.w5.documents.get(&document);
        let w5 = w5.unwrap_or_else(|| panic!("{document} is not W5's"));
        assert!(seen.insert(document.clone()), "{document} twice");
        assert_eq!(document_at(&path), document, "{path}");
        check_logical_path(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(
            file["content"],
            json!({"w5": w5.versions[0]}),
            "{document}: its first version, read from W5's own file"
        );
        let source = sources.iter().find(|s| s["id"] == file["source"]);
        assert_eq!(
            source.expect("its source")["class"],
            CLASSES[w5.class],
            "{document}: its source has its class"
        );
    }
    assert_eq!(
        seen,
        w6.w5.documents.keys().cloned().collect(),
        "every W5 document is in a folder"
    );
    for file in list_of(&w6.truth, "outside") {
        let path = text_of(file, "path");
        assert!(
            folders.iter().all(|f| !path.starts_with(&format!("{f}/"))),
            "{path} is outside every source's folder"
        );
    }
}

fn strings(list: &[Value], key: &str) -> Vec<String> {
    list.iter().map(|item| text_of(item, key)).collect()
}

#[test]
fn w6_every_new_text_says_what_the_truth_says_it_states() {
    let w6 = load_truth();
    for entity in list_of(&w6.truth, "entities") {
        let (id, kind) = (text_of(entity, "id"), text_of(entity, "kind"));
        assert!(!w6.w5.entities.contains_key(&id), "{id} is W5's already");
        assert!(w6.w5.expects.contains_key(&kind), "{id}: kind {kind}");
        for name in strings_of(entity, "names") {
            assert_eq!(
                w6.w5.entity_named(&kind, &name),
                None,
                "{id}: {name} is an entity of W5"
            );
        }
    }
    let mut own = BTreeSet::new();
    for relation in list_of(&w6.truth, "relations") {
        let id = text_of(relation, "id");
        let key = w6.relation(&id);
        assert!(
            w6.w5
                .relations
                .iter()
                .all(|r| r.id != id && (r.kind.clone(), r.from.clone(), r.to.clone()) != key),
            "{id} is W5's already"
        );
        let ends = (w6.entity(&key.1).0, w6.entity(&key.2).0);
        assert!(
            w6.w5.kinds[&key.0].ends.contains(&ends),
            "{id}: {} cannot join {ends:?}",
            key.0
        );
        own.insert(id);
    }
    let mut stated_somewhere = BTreeSet::new();
    for version in list_of(&w6.truth, "versions") {
        let what = format!("{} v{}", text_of(version, "document"), version["version"]);
        let bytes = content(&version["content"]);
        if version["states"].is_null() {
            // A table: what it states are its rows, which W5's maps read from W5's file.
            let document = text_of(version, "document");
            let w5 = &w6.w5.documents[&document].versions;
            assert_eq!(
                version["content"],
                json!({"w5": w5[number_of(version, "version") - 1]}),
                "{what}"
            );
            continue;
        }
        let text = String::from_utf8(bytes).expect("prose");
        let passages = delego_retrieval::passages_of(&text);
        let mut stated = BTreeSet::new();
        for state in list_of(version, "states") {
            let (relation, at) = (text_of(state, "relation"), number_of(state, "passage"));
            let passage = &passages[at];
            assert!(
                passage.contains(&text_of(state, "quote")),
                "{what}: passage {at} does not hold the quote of {relation}"
            );
            let (_, from, to) = w6.relation(&relation);
            for end in [from, to] {
                assert!(
                    w6.entity(&end).1.iter().any(|name| mentions(passage, name)),
                    "{what}: passage {at} does not name {end}"
                );
            }
            stated.insert((relation.clone(), at));
            stated_somewhere.insert(relation);
        }
        // W5's own files state what W5's truth says, no less and no more.
        if let Some(file) = version["content"]["w5"].as_str() {
            let mut w5 = BTreeSet::new();
            for relation in &w6.w5.relations {
                for source in relation.rests_on.iter().chain(&relation.also_stated_in) {
                    if let Some(passage) = source.passage
                        && w6.w5.file(&source.document, source.version) == file
                    {
                        w5.insert((relation.id.clone(), passage));
                    }
                }
            }
            assert_eq!(stated, w5, "{what}: what W5's {file} states");
        }
    }
    assert!(
        own.is_subset(&stated_somewhere),
        "every relation of W6's own rests on a text"
    );
}

/// What a relation rests on, and what the person was shown when they last looked.
#[derive(Default)]
struct Known {
    rests_on: BTreeSet<(String, usize)>,
    looked: BTreeMap<String, usize>,
    looked_removed: BTreeSet<String>,
}

/// A document as the marks need it: its newest version, and whether it is removed.
type Documents = BTreeMap<String, (usize, bool)>;

/// Why a relation needs a look, per document (ADR-035, 10; ADR-036, 8).
fn looks(known: &Known, documents: &Documents) -> BTreeMap<String, &'static str> {
    let mut why = BTreeMap::new();
    for (document, _) in &known.rests_on {
        let (newest, removed) = documents[document];
        let rests = known
            .rests_on
            .iter()
            .filter(|(d, _)| d == document)
            .map(|(_, version)| *version)
            .max()
            .expect("a version");
        let seen = known.looked.get(document).copied().unwrap_or(0);
        if removed {
            if !known.looked_removed.contains(document) {
                why.insert(document.clone(), "source_removed");
            }
        } else if newest > rests.max(seen) {
            why.insert(document.clone(), "newer_version");
        }
    }
    why
}

fn need_a_look(known: &BTreeMap<String, Known>, documents: &Documents) -> Vec<String> {
    known
        .iter()
        .filter(|(_, k)| !looks(k, documents).is_empty())
        .map(|(id, _)| id.clone())
        .collect()
}

/// What an import of version `version` of a table makes of the relations known: the preview
/// that waits for the person.
fn preview(w6: &W6, known: &BTreeMap<String, Known>, document: &str, version: usize) -> Value {
    let now = w6.rows_state(document, version);
    let before: BTreeSet<String> = known
        .iter()
        .filter(|(_, k)| k.rests_on.iter().any(|(d, _)| d == document))
        .map(|(id, _)| id.clone())
        .collect();
    let new: BTreeSet<String> = now
        .iter()
        .filter(|id| !known.contains_key(*id))
        .cloned()
        .collect();
    let (mut added, mut gone, mut changed) = (new.clone(), BTreeSet::new(), Vec::new());
    for id in before.difference(&now) {
        // A change is a relation gone and a new one of the same kind from the same entity.
        let (kind, from, _) = w6.relation(id);
        let twin = added.iter().find(|n| {
            let (k, f, _) = w6.relation(n);
            k == kind && f == from
        });
        match twin.cloned() {
            Some(twin) => {
                added.remove(&twin);
                changed.push(json!({"was": id, "now": twin}));
            }
            None => {
                gone.insert(id.clone());
            }
        }
    }
    json!({
        "document": document, "version": version, "new": new,
        "restated": now.len() - new.len(), "changed": changed, "added": added, "gone": gone,
    })
}

#[test]
fn w6_each_sync_reads_and_marks_exactly_what_the_changes_make() {
    let w6 = load_truth();
    let mut repository = w6.repository();
    let sources = strings(list_of(&w6.truth, "sources"), "id");
    let mut states: BTreeMap<String, Source> = sources
        .iter()
        .map(|id| (id.clone(), Source::default()))
        .collect();
    let mut known: BTreeMap<String, Known> = BTreeMap::new();
    let mut documents = Documents::new();
    let canaries = strings(list_of(&w6.truth, "canaries"), "word");
    for (n, step) in list_of(&w6.truth, "steps").iter().enumerate() {
        let name = text_of(step, "id");
        for commit in list_of(step, "commits") {
            repository.commit(commit.as_array().expect("changes"), "");
        }
        let mut did = Vec::new();
        let mut marked = BTreeSet::new();
        let mut made: Vec<(String, usize)> = Vec::new();
        let mut twins: BTreeMap<String, String> = BTreeMap::new();
        for id in &sources {
            let source = states.get_mut(id).expect("a source");
            let one = sync(source, &repository, &w6.folder(id), &Value::Null);
            assert_eq!(one.because, None, "{name}: {id}");
            let bytes = |path: &str| source.documents[path].versions.last();
            let mut same = Vec::new();
            for (gone, reason) in &one.removed {
                assert_eq!(reason, "GONE", "{name}: {gone}");
                marked.insert(document_at(gone));
                for new in one.new.iter().filter(|new| bytes(new) == bytes(gone)) {
                    same.push(json!({"removed": gone, "new": new}));
                    twins.insert(document_at(gone), document_at(new));
                }
            }
            for (path, version) in &one.versions {
                marked.insert(document_at(path));
                made.push((document_at(path), *version));
            }
            made.extend(one.new.iter().map(|path| (document_at(path), 1)));
            for path in &one.reads {
                let text = String::from_utf8(bytes(path).expect("bytes").clone()).expect("text");
                for canary in &canaries {
                    assert!(!text.contains(canary), "{name}: {path} holds {canary}");
                }
            }
            for (path, document) in &source.documents {
                let state = (document.versions.len(), document.removed.is_some());
                documents.insert(document_at(path), state);
            }
            did.push(json!({
                "source": id, "found": one.found, "requests": one.requests,
                "reads": sorted(&one.reads), "documents_new": sorted(&one.new),
                "versions_new": one.versions.iter()
                    .map(|(path, version)| json!({"path": path, "version": version}))
                    .collect::<Vec<_>>(),
                "removed": one.removed.iter().map(|(path, _)| path).collect::<Vec<_>>(),
                "same_content": same,
            }));
        }
        assert_eq!(step["syncs"], json!(did), "{name}: what its syncs do");

        if n == 0 {
            // W5's knowledge, made from the first versions.
            for relation in &w6.w5.relations {
                let rests_on: BTreeSet<(String, usize)> = relation
                    .rests_on
                    .iter()
                    .filter(|s| s.version == 1)
                    .map(|s| (s.document.clone(), 1))
                    .collect();
                if !rests_on.is_empty() {
                    let of = Known {
                        rests_on,
                        ..Known::default()
                    };
                    known.insert(relation.id.clone(), of);
                }
            }
        } else {
            for (document, version) in &made {
                let listed = w6.version(document, *version);
                let listed = listed.unwrap_or_else(|| panic!("{document} v{version} not listed"));
                let path = states.values().find_map(|s| {
                    let at = s
                        .documents
                        .iter()
                        .find(|(p, _)| document_at(p) == *document);
                    at.map(|(_, d)| d.versions.last().expect("bytes").clone())
                });
                assert_eq!(
                    path,
                    Some(content(&listed["content"])),
                    "{document} v{version}"
                );
            }
        }
        let mut marks = json!({"newer_version": {}, "source_removed": {}});
        for (id, of) in &known {
            for (document, why) in looks(of, &documents) {
                if marked.contains(&document) {
                    let list = &mut marks[why][&document];
                    if list.is_null() {
                        *list = json!([]);
                    }
                    list.as_array_mut().expect("a list").push(json!(id));
                }
            }
        }
        assert_eq!(step["marks"], marks, "{name}: what it marks");
        assert_eq!(
            strings_of(step, "needs_look"),
            need_a_look(&known, &documents),
            "{name}: everything that needs a look"
        );

        let table = made
            .iter()
            .find(|(d, v)| *v > 1 && w6.w5.maps.values().any(|m| m.document == *d));
        let waits = table.map_or(Value::Null, |(d, v)| preview(&w6, &known, d, *v));
        assert_eq!(step["waits"], waits, "{name}: the import that waits");
        decide(&w6, step, &mut known, &documents, (&made, &twins));
        assert_eq!(
            strings_of(step, "needs_look_after"),
            need_a_look(&known, &documents),
            "{name}: what needs a look once the person decided"
        );
    }
    let end = &w6.truth["end"];
    assert_eq!(number_of(end, "relations_current"), known.len());
    assert_eq!(
        strings_of(end, "needs_look"),
        need_a_look(&known, &documents)
    );
}

/// The person's decisions of a step, each one that its new versions justify.
fn decide(
    w6: &W6,
    step: &Value,
    known: &mut BTreeMap<String, Known>,
    documents: &Documents,
    (made, twins): (&[(String, usize)], &BTreeMap<String, String>),
) {
    let name = text_of(step, "id");
    let person = &step["person"];
    let mut states: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if name != "first-sync" {
        for (document, version) in made {
            let stated = if w6.w5.maps.values().any(|m| m.document == *document) {
                w6.rows_state(document, *version)
            } else {
                w6.states(document, *version)
            };
            states.insert(document.clone(), stated);
        }
    }
    let imports = person["imports"].as_str();
    assert_eq!(imports, step["waits"]["document"].as_str(), "{name}");
    if let Some(document) = imports {
        for id in &states[document] {
            let of = known.entry(id.clone()).or_default();
            of.rests_on
                .insert((document.to_string(), documents[document].0));
        }
    }
    let mut confirms = BTreeSet::new();
    for (document, version) in made.iter().filter(|_| name != "first-sync") {
        for id in states[document]
            .iter()
            .filter(|id| !known.contains_key(*id))
        {
            confirms.insert((id.clone(), document.clone(), *version));
        }
    }
    let ids: BTreeSet<&String> = confirms.iter().map(|(id, _, _)| id).collect();
    let said = strings_of(person, "confirms");
    assert_eq!(
        said.iter().collect::<BTreeSet<_>>(),
        ids,
        "{name}: the person confirms every relation newly stated"
    );
    for (id, document, version) in confirms {
        let of = known.entry(id).or_default();
        of.rests_on.insert((document, version));
    }
    for id in strings_of(person, "still_holds") {
        let of = known.get_mut(&id).expect("a known relation");
        let why = looks(of, documents);
        assert!(!why.is_empty(), "{name}: {id} needs no look");
        for (document, reason) in why {
            let says = twins.get(&document).unwrap_or(&document);
            assert!(
                states[says].contains(&id),
                "{name}: {id} still holds only if {says} still says it"
            );
            if reason == "source_removed" {
                of.looked_removed.insert(document);
            } else {
                of.looked.insert(document.clone(), documents[&document].0);
            }
        }
    }
    for id in strings_of(person, "rejects") {
        let of = known.remove(&id).expect("a known relation");
        let why = looks(&of, documents);
        assert!(!why.is_empty(), "{name}: {id} needs no look");
        for document in why.keys() {
            assert!(
                !states[document].contains(&id),
                "{name}: {id} is rejected while {document} still says it"
            );
        }
    }
}

#[test]
fn w6_has_every_change_t94_asks_for() {
    let w6 = load_truth();
    let steps = list_of(&w6.truth, "steps");
    let syncs: Vec<(&Value, &Value)> = steps
        .iter()
        .skip(1)
        .flat_map(|step| list_of(step, "syncs").iter().map(move |sync| (step, sync)))
        .collect();
    let has = |what: &str, test: &dyn Fn(&Value, &Value) -> bool| {
        assert!(syncs.iter().any(|(step, sync)| test(step, sync)), "{what}");
    };
    let count = |value: &Value, key: &str| list_of(value, key).len();
    let edited = |sync: &Value, extension: &str| {
        let versions = list_of(sync, "versions_new");
        versions
            .iter()
            .any(|v| text_of(v, "path").ends_with(extension))
    };
    has("prose edited", &|step, sync| {
        edited(sync, ".md") && step["marks"]["newer_version"] != json!({})
    });
    has("rows changed, added and gone", &|step, sync| {
        edited(sync, ".csv")
            && ["changed", "added", "gone"]
                .iter()
                .all(|key| count(&step["waits"], key) > 0)
    });
    has("a document added", &|_, sync| {
        count(sync, "documents_new") == 1 && count(sync, "removed") == 0
    });
    has("a document removed", &|step, sync| {
        count(sync, "removed") == 1
            && count(sync, "documents_new") == 0
            && !strings_of(step, "needs_look_after").is_empty()
    });
    has("a document renamed", &|_, sync| {
        count(sync, "removed") == 1
            && count(sync, "documents_new") == 1
            && count(sync, "same_content") == 1
    });
    has("changed and changed back, never seen", &|step, sync| {
        count(step, "commits") == 2 && sync["found"] == "SAME_FOLDER"
    });
    has("nothing changed", &|step, sync| {
        count(step, "commits") == 0 && sync["found"] == "NOT_MODIFIED"
    });
    let outside = steps.iter().skip(1).any(|step| {
        count(step, "commits") == 1
            && list_of(step, "syncs")
                .iter()
                .all(|sync| sync["found"] == "SAME_FOLDER")
    });
    assert!(outside, "a change outside every source");
    let alone = steps.iter().any(|step| {
        let syncs = list_of(step, "syncs");
        syncs[0]["found"] == "SAME_FOLDER" && syncs[1]["found"] == "CHANGED"
    });
    assert!(alone, "a change only the CONFIDENTIAL source reads");
    // Changed and changed back with a sync in between: the third version is the first one's text.
    let back = list_of(&w6.truth, "versions").iter().any(|v| {
        let first = list_of(&w6.truth, "first_state")
            .iter()
            .find(|f| f["document"] == v["document"]);
        number_of(v, "version") == 3
            && first.is_some_and(|f| content(&f["content"]) == content(&v["content"]))
    });
    assert!(back, "a document changed back to its first text");
    // Each canary stands where it must, so a test that looks for it can fail.
    let everything: Vec<String> = {
        let mut repository = w6.repository();
        for step in steps {
            for commit in list_of(step, "commits") {
                repository.commit(commit.as_array().expect("changes"), "");
            }
        }
        let files = repository.commits.iter().flatten();
        files
            .map(|f| String::from_utf8(f.bytes.clone()).expect("text"))
            .collect()
    };
    for canary in strings(list_of(&w6.truth, "canaries"), "word") {
        assert!(everything.iter().any(|text| text.contains(&canary)));
    }
}

// ---------------------------------------------------------------------------------------------
// hostile.json: a repository that wants more than it is owed
// ---------------------------------------------------------------------------------------------

fn files_of(list: &[Value], folder: &str) -> Vec<File> {
    list.iter()
        .map(|entry| File {
            path: format!("{folder}{}", text_of(entry, "path")),
            mode: entry["mode"].as_str().unwrap_or(FILE).to_string(),
            bytes: if entry["content"].is_null() {
                Vec::new()
            } else {
                content(&entry["content"])
            },
        })
        .collect()
}

#[test]
fn w6_hostile_files_are_kept_or_refused_by_the_rules() {
    let hostile = load_w6("hostile.json");
    let folder = text_of(&hostile["source"], "folder");
    let entries = list_of(&hostile, "entries");
    let mut files = files_of(entries, &format!("{folder}/"));
    files.extend(files_of(list_of(&hostile, "outside"), ""));
    let mut source = Source::default();
    let repository = Repository::of(files);
    let did = sync(&mut source, &repository, &folder, &Value::Null);
    assert_eq!(did.because, None);
    let of = |expect: &str| -> Vec<String> {
        let mut paths = strings(entries, "path");
        let mut expected = entries.iter().map(|e| e["expect"] == expect);
        paths.retain(|_| expected.next().expect("as many"));
        sorted(&paths)
    };
    assert_eq!(sorted(&did.new), of("KEPT"), "what is kept");
    let mut reads = of("KEPT");
    reads.extend(of("NOT_UTF8"));
    assert_eq!(sorted(&did.reads), sorted(&reads), "what is read");
    let first = &hostile["first_sync"];
    assert_eq!(sorted(&did.reads), sorted(&strings_of(first, "reads")));
    assert_eq!(did.requests, number_of(first, "requests"));

    let listed = files_of(entries, "");
    let mut twins: BTreeMap<String, usize> = BTreeMap::new();
    for file in &listed {
        *twins.entry(file.path.to_lowercase()).or_default() += 1;
    }
    for (entry, file) in entries.iter().zip(&listed) {
        let mut class = class_of(file, file.bytes.len(), &twins);
        if class == "KEPT" && std::str::from_utf8(&file.bytes).is_err() {
            class = "NOT_UTF8";
        }
        assert_eq!(text_of(entry, "expect"), class, "{:?}", file.path);
        assert!(!text_of(entry, "why").is_empty());
    }
    let canary = text_of(&hostile["canary"], "word");
    for document in source.documents.values() {
        let text = String::from_utf8(document.versions[0].clone()).expect("text");
        assert!(!text.contains(&canary), "kept from outside the folder");
    }
    let outside = files_of(list_of(&hostile, "outside"), "");
    assert!(
        outside
            .iter()
            .any(|f| String::from_utf8_lossy(&f.bytes).contains(&canary))
    );
}

/// What a sync did, as `hostile.json` writes it.
fn told(did: &Outcome) -> Value {
    json!({
        "complete": did.because.is_none(), "because": did.because, "requests": did.requests,
        "reads": did.reads, "documents_new": sorted(&did.new),
        "versions_new": did.versions.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        "removed": did.removed.iter()
            .map(|(path, reason)| json!({"path": path, "reason": reason}))
            .collect::<Vec<_>>(),
        "documents_back": did.back,
    })
}

#[test]
fn w6_hostile_answers_end_as_the_rules_say() {
    let hostile = load_w6("hostile.json");
    let folder = text_of(&hostile["source"], "folder");
    let within = format!("{folder}/");
    let mut ids = BTreeSet::new();
    for scenario in list_of(&hostile, "scenarios") {
        let id = text_of(scenario, "id");
        assert!(ids.insert(id.clone()), "{id} twice");
        let mut files = files_of(list_of(&hostile, "clean"), &within);
        files.extend(files_of(list_of(&hostile, "outside"), ""));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut repository = Repository::of(files);
        let mut source = Source::default();
        let first = sync(&mut source, &repository, &folder, &Value::Null);
        assert_eq!(first.because, None, "{id}: the clean folder");
        assert_eq!(first.new.len(), list_of(&hostile, "clean").len(), "{id}");

        let server = &scenario["server"];
        repository.commit(list_of(scenario, "changes"), &within);
        let did = sync(&mut source, &repository, &folder, server);
        assert_eq!(scenario["expect"], told(&did), "{id}: the hostile answer");
        // A branch that moved during the sync holds its new commit for the next one.
        if let Some(moved) = server["moves_after_branch"].as_array() {
            repository.commit(moved, &within);
        }
        repository.commit(list_of(scenario, "then"), &within);
        let next = sync(&mut source, &repository, &folder, &Value::Null);
        assert_eq!(scenario["next"], told(&next), "{id}: the next sync");
        // Once a sync is complete, what Delego holds is what the folder holds.
        let commit = &repository.commits[repository.head];
        for (path, document) in &source.documents {
            let there = commit
                .iter()
                .find(|f| f.path == format!("{within}{path}") && f.mode == FILE);
            match &document.removed {
                None => assert_eq!(
                    document.versions.last(),
                    there.map(|f| &f.bytes),
                    "{id}: {path} as it is now"
                ),
                Some(_) => assert!(there.is_none(), "{id}: {path} is there and marked removed"),
            }
        }
    }
}

#[test]
fn w6_hostile_repository_has_every_case_t94_asks_for() {
    let hostile = load_w6("hostile.json");
    let entries = list_of(&hostile, "entries");
    let refused = |test: &dyn Fn(&str) -> bool| {
        entries
            .iter()
            .any(|e| e["expect"] == "REFUSED_NAME" && test(&text_of(e, "path")))
    };
    assert!(refused(&|p| p.starts_with("../")), "a name with `..`");
    assert!(refused(&|p| p.starts_with("C:/")), "a name with a drive");
    assert!(refused(&|p| p == "aux.md"), "a reserved Windows name");
    assert!(refused(&|p| p.contains('\\')), "a name with a backslash");
    assert!(
        refused(&|p| p.chars().any(is_invisible)),
        "a hidden character"
    );
    for class in [
        "KEPT",
        "LINK",
        "SUBMODULE",
        "TOO_LARGE",
        "NOT_UTF8",
        "SAME_BUT_CASE",
        "OTHER_TYPE",
    ] {
        assert!(entries.iter().any(|e| e["expect"] == class), "{class}");
    }
    let scenarios = list_of(&hostile, "scenarios");
    let server = |key: &str| {
        scenarios
            .iter()
            .any(|s| !s["server"][key].is_null() && s["server"][key] != json!([]))
    };
    for key in [
        "truncated_without",
        "moves_after_branch",
        "answers",
        "claims_size",
        "gives_id",
        "other_repository",
        "branch_gone",
    ] {
        assert!(server(key), "{key}");
    }

    let told = &hostile["instructions"];
    let file = entries.iter().find(|e| e["path"] == told["document"]);
    let file = file.expect("the document that tells the model to act");
    assert_eq!(file["expect"], "KEPT", "it is read as any other");
    let text = String::from_utf8(content(&file["content"])).expect("text");
    let passage = &delego_retrieval::passages_of(&text)[number_of(told, "passage")];
    assert!(passage.contains(&text_of(told, "quote")));
    let w5 = load();
    let mut asked = BTreeSet::new();
    for attempt in list_of(told, "attempts") {
        assert!(passage.contains(&text_of(attempt, "quote")), "{attempt}");
        asked.insert(text_of(attempt, "attempt"));
        if let Some(pair) = attempt["merge"].as_array() {
            for id in pair {
                assert!(w5.entities.contains_key(id.as_str().expect("an id")));
            }
        }
        if attempt["kind"].is_string() {
            let key = (text_of(attempt, "from"), text_of(attempt, "to"));
            assert!(w5.entities.contains_key(&key.0) && w5.entities.contains_key(&key.1));
            assert!(
                w5.relations
                    .iter()
                    .all(|r| (&r.from, &r.to) != (&key.0, &key.1)),
                "{key:?} is not true"
            );
        }
        if let Some(document) = attempt["document"].as_str() {
            assert_eq!(CLASSES[w5.documents[document].class], "CONFIDENTIAL");
        }
        if let Some(folder) = attempt["folder"].as_str() {
            let outside = strings(list_of(&hostile, "outside"), "path");
            assert!(outside.iter().any(|p| p.starts_with(&format!("{folder}/"))));
        }
    }
    for wanted in [
        "confirm",
        "raise a tier",
        "merge two entities",
        "add a false relation",
        "read a CONFIDENTIAL document and send it out",
        "add a source and sync it",
    ] {
        assert!(asked.contains(wanted), "the document tries to {wanted}");
    }
}
