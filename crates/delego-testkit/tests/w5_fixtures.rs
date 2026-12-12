//! The self-check of W5's synthetic company and its ground truth, `fixtures/w5` (M8 T8.3).
//!
//! Everything the truth says must follow from the documents, and every labelled answer from the
//! truth. This file computes both again on its own: passages with
//! `delego_retrieval::passages_of`, as Core splits a document, the rows of each import map, and
//! each question's answer from the relations and the knowledge schema (`fixtures/w5/README.md`
//! says how an answer is computed).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;

/// The data classes a W5 document may have, lowest first. SECRET is never one.
const CLASSES: [&str; 3] = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];

/// At most this many sources per relation (ADR-035, 4).
const MAX_SOURCES: usize = 10;

/// A relation by what it says: (kind, from, to).
type Key = (String, String, String);

/// The rows a relation rests on: (import map, version, row).
type Rows = BTreeSet<(String, usize, usize)>;

fn w5_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

fn load_json(name: &str) -> Value {
    let path = w5_dir().join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn document_text(file: &str) -> String {
    let path = w5_dir().join("documents").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` is not a string in {value}"))
        .to_string()
}

fn number_of(value: &Value, key: &str) -> usize {
    let number = value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("`{key}` is not a number in {value}"));
    usize::try_from(number).expect("a small number")
}

fn list_of<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key]
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is not a list in {value}"))
}

fn strings_of(value: &Value, key: &str) -> Vec<String> {
    list_of(value, key)
        .iter()
        .map(|item| item.as_str().expect("a string").to_string())
        .collect()
}

/// How the import matches a cell to a name (ADR-035, 3), for ASCII names: trimmed, the spaces
/// between words as one, in lower case. W5's names are all ASCII, which
/// `w5_entities_have_schema_kinds_and_unambiguous_names` checks.
fn normalize(name: &str) -> String {
    name.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_ascii_lowercase()
}

/// Whether a passage mentions a name as a word of its own. A name in capitals only (HR,
/// HFX-DB01) is matched as written; any other in any case, since prose writes "order intake" too.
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
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// A CSV document as rows of cells. W5's tables hold no quotes, so a comma always separates.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    assert!(
        !text.contains('"'),
        "W5's tables are written without quotes"
    );
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split(',').map(str::to_string).collect())
        .collect()
}

struct Document {
    class: usize,
    versions: Vec<String>,
}

struct Entity {
    kind: String,
    names: Vec<String>,
}

struct Source {
    document: String,
    version: usize,
    row: Option<usize>,
    map: Option<String>,
    passage: Option<usize>,
    quote: Option<String>,
}

struct Relation {
    id: String,
    kind: String,
    from: String,
    to: String,
    tier: String,
    rests_on: Vec<Source>,
    also_stated_in: Vec<Source>,
}

struct RelationKind {
    ends: Vec<(String, String)>,
    impact: Option<String>,
    answer_lists: Option<String>,
}

struct ImportMap {
    document: String,
    from_column: String,
    from_kind: String,
    to_column: String,
    to_kind: String,
    relation: String,
}

struct W5 {
    documents: BTreeMap<String, Document>,
    entities: BTreeMap<String, Entity>,
    relations: Vec<Relation>,
    kinds: BTreeMap<String, RelationKind>,
    expects: BTreeMap<String, Vec<String>>,
    maps: BTreeMap<String, ImportMap>,
    truth: Value,
}

fn source_of(value: &Value) -> Source {
    Source {
        document: text_of(value, "document"),
        version: number_of(value, "version"),
        row: value["row"].as_u64().map(|n| n as usize),
        map: value["map"].as_str().map(str::to_string),
        passage: value["passage"].as_u64().map(|n| n as usize),
        quote: value["quote"].as_str().map(str::to_string),
    }
}

fn load() -> W5 {
    let schema = load_json("schema.json");
    let truth = load_json("truth.json");
    let mut documents = BTreeMap::new();
    for d in list_of(&truth, "documents") {
        let class = text_of(d, "class");
        let class = CLASSES
            .iter()
            .position(|c| *c == class)
            .unwrap_or_else(|| panic!("{d}: class {class} is not one of {CLASSES:?}"));
        let versions = strings_of(d, "versions");
        documents.insert(text_of(d, "id"), Document { class, versions });
    }
    let mut entities = BTreeMap::new();
    for e in list_of(&truth, "entities") {
        let entity = Entity {
            kind: text_of(e, "kind"),
            names: strings_of(e, "names"),
        };
        assert!(
            entities.insert(text_of(e, "id"), entity).is_none(),
            "entity {} twice",
            e["id"]
        );
    }
    let relations = list_of(&truth, "relations")
        .iter()
        .map(|r| Relation {
            id: text_of(r, "id"),
            kind: text_of(r, "kind"),
            from: text_of(r, "from"),
            to: text_of(r, "to"),
            tier: text_of(r, "tier"),
            rests_on: list_of(r, "rests_on").iter().map(source_of).collect(),
            also_stated_in: r["also_stated_in"]
                .as_array()
                .map(|list| list.iter().map(source_of).collect())
                .unwrap_or_default(),
        })
        .collect();
    let mut kinds = BTreeMap::new();
    for k in list_of(&schema, "relation_kinds") {
        let ends = list_of(k, "ends")
            .iter()
            .map(|pair| {
                let pair = pair.as_array().expect("an end pair");
                (
                    pair[0].as_str().expect("a kind").to_string(),
                    pair[1].as_str().expect("a kind").to_string(),
                )
            })
            .collect();
        let kind = RelationKind {
            ends,
            impact: k["impact"].as_str().map(str::to_string),
            answer_lists: k["answer_lists"].as_str().map(str::to_string),
        };
        kinds.insert(text_of(k, "kind"), kind);
    }
    let mut expects = BTreeMap::new();
    for k in list_of(&schema, "entity_kinds") {
        expects.insert(text_of(k, "kind"), strings_of(k, "expects"));
    }
    let mut maps = BTreeMap::new();
    for m in list_of(&truth, "imports") {
        let map = ImportMap {
            document: text_of(m, "document"),
            from_column: text_of(&m["from"], "column"),
            from_kind: text_of(&m["from"], "kind"),
            to_column: text_of(&m["to"], "column"),
            to_kind: text_of(&m["to"], "kind"),
            relation: text_of(m, "relation"),
        };
        maps.insert(text_of(m, "id"), map);
    }
    W5 {
        documents,
        entities,
        relations,
        kinds,
        expects,
        maps,
        truth,
    }
}

impl W5 {
    fn file(&self, document: &str, version: usize) -> &str {
        let doc = self
            .documents
            .get(document)
            .unwrap_or_else(|| panic!("no document {document}"));
        assert!(
            version >= 1 && version <= doc.versions.len(),
            "{document} has no version {version}"
        );
        &doc.versions[version - 1]
    }

    fn passage(&self, document: &str, version: usize, ordinal: usize) -> String {
        let file = self.file(document, version);
        assert!(file.ends_with(".md"), "{file}: a passage comes from prose");
        let passages = delego_retrieval::passages_of(&document_text(file));
        passages
            .get(ordinal)
            .unwrap_or_else(|| panic!("{file} has no passage {ordinal}"))
            .clone()
    }

    /// The entity of a kind whose name is the cell's, after the import's normalization.
    fn entity_named(&self, kind: &str, cell: &str) -> Option<&str> {
        self.entities
            .iter()
            .find(|(_, e)| {
                e.kind == kind && e.names.iter().any(|n| normalize(n) == normalize(cell))
            })
            .map(|(id, _)| id.as_str())
    }

    fn mentions_entity(&self, passage: &str, entity: &str) -> bool {
        self.entities[entity]
            .names
            .iter()
            .any(|name| mentions(passage, name))
    }

    /// What a passage source of a relation must say: the quote, and both of its ends.
    fn check_passage(&self, what: &str, from: &str, to: &str, source: &Source) {
        let ordinal = source
            .passage
            .unwrap_or_else(|| panic!("{what}: no passage"));
        let quote = source
            .quote
            .as_deref()
            .unwrap_or_else(|| panic!("{what}: no quote"));
        let passage = self.passage(&source.document, source.version, ordinal);
        assert!(
            passage.contains(quote),
            "{what}: passage {ordinal} of {} v{} does not contain {quote:?}",
            source.document,
            source.version
        );
        for end in [from, to] {
            assert!(
                self.mentions_entity(&passage, end),
                "{what}: passage {ordinal} of {} v{} does not name {end}",
                source.document,
                source.version
            );
        }
    }

    /// The relations one import map gives from one version: (kind, from, to) → rows.
    fn imported(
        &self,
        map_id: &str,
        version: usize,
    ) -> BTreeMap<(String, String, String), Vec<usize>> {
        let map = &self.maps[map_id];
        let file = self.file(&map.document, version);
        assert!(file.ends_with(".csv"), "{file}: an import reads a table");
        let rows = csv_rows(&document_text(file));
        let header = &rows[0];
        let column = |name: &str| {
            header
                .iter()
                .position(|h| h == name)
                .unwrap_or_else(|| panic!("{file} has no column {name}"))
        };
        let (from_column, to_column) = (column(&map.from_column), column(&map.to_column));
        let mut out: BTreeMap<(String, String, String), Vec<usize>> = BTreeMap::new();
        for (index, cells) in rows.iter().enumerate().skip(1) {
            let row = index + 1;
            assert_eq!(cells.len(), header.len(), "{file} row {row}: cell count");
            let (a, b) = (cells[from_column].trim(), cells[to_column].trim());
            if a.is_empty() || b.is_empty() {
                continue;
            }
            let from = self
                .entity_named(&map.from_kind, a)
                .unwrap_or_else(|| panic!("{file} row {row}: no {} named {a:?}", map.from_kind));
            let to = self
                .entity_named(&map.to_kind, b)
                .unwrap_or_else(|| panic!("{file} row {row}: no {} named {b:?}", map.to_kind));
            out.entry((map.relation.clone(), from.to_string(), to.to_string()))
                .or_default()
                .push(row);
        }
        out
    }

    fn relation_class(&self, relation: &Relation) -> usize {
        relation
            .rests_on
            .iter()
            .map(|s| self.documents[&s.document].class)
            .max()
            .expect("a relation rests on a source")
    }

    /// One of the documents the relation rests on has a newer version, and none of its sources
    /// in that document is that version (ADR-035, 10): each document counts on its own, as the
    /// ledger counts it since T8.4's independent review (finding 5).
    fn needs_look(&self, relation: &Relation) -> bool {
        relation.rests_on.iter().any(|s| {
            let latest = self.documents[&s.document].versions.len();
            !relation
                .rests_on
                .iter()
                .any(|t| t.document == s.document && t.version == latest)
        })
    }
}

#[test]
fn w5_documents_are_listed_with_their_classes_and_versions() {
    let w5 = load();
    let count = w5.documents.len();
    assert!(
        (30..=50).contains(&count),
        "{count} documents; T8.3 asks for 30 to 50"
    );
    let mut listed = BTreeSet::new();
    for (id, doc) in &w5.documents {
        assert!(!doc.versions.is_empty(), "{id} has no version");
        for file in &doc.versions {
            assert!(listed.insert(file.clone()), "{file} listed twice");
            assert!(
                w5_dir().join("documents").join(file).is_file(),
                "{file} is missing"
            );
        }
    }
    let on_disk: BTreeSet<String> = std::fs::read_dir(w5_dir().join("documents"))
        .expect("the documents folder")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        on_disk, listed,
        "every file in documents/ is a version of a listed document"
    );
    assert!(
        w5.documents
            .values()
            .any(|d| CLASSES[d.class] == "CONFIDENTIAL"),
        "a CONFIDENTIAL document"
    );
    assert!(
        w5.documents
            .values()
            .any(|d| d.versions.len() >= 2 && d.versions[0].ends_with(".csv")),
        "a table that changes in a second version"
    );
    assert!(
        w5.documents
            .values()
            .any(|d| d.versions.len() >= 2 && d.versions[0].ends_with(".md")),
        "prose that changes in a second version"
    );
}

#[test]
fn w5_entities_have_schema_kinds_and_unambiguous_names() {
    let w5 = load();
    let mut seen: HashMap<(String, String), String> = HashMap::new();
    for (id, entity) in &w5.entities {
        assert!(
            w5.expects.contains_key(&entity.kind),
            "{id}: kind {} is not in the schema",
            entity.kind
        );
        assert!(!entity.names.is_empty(), "{id} has no name");
        for name in &entity.names {
            assert!(
                name.is_ascii() && name.trim() == name && !name.is_empty(),
                "{id}: name {name:?}"
            );
            let key = (entity.kind.clone(), normalize(name));
            if let Some(other) = seen.insert(key, id.clone()) {
                assert_eq!(
                    &other, id,
                    "{id} and {other}: one name for two entities of a kind"
                );
            }
        }
    }
    for merge in list_of(&w5.truth, "merges") {
        let entity = text_of(merge, "entity");
        let names = strings_of(merge, "names");
        assert!(names.len() >= 2, "a merge joins two names at least");
        assert_eq!(
            w5.entities[&entity].names, names,
            "{entity}: the merge names its names"
        );
        let distinct: BTreeSet<String> = names.iter().map(|n| normalize(n)).collect();
        assert_eq!(
            distinct.len(),
            names.len(),
            "the merged names differ after normalization"
        );
    }
}

#[test]
fn w5_every_relation_rests_on_a_row_or_passage_that_says_it() {
    let w5 = load();
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for r in &w5.relations {
        assert!(ids.insert(r.id.clone()), "relation id {} twice", r.id);
        assert!(
            keys.insert((r.kind.clone(), r.from.clone(), r.to.clone())),
            "{} twice",
            r.id
        );
        let kind = w5
            .kinds
            .get(&r.kind)
            .unwrap_or_else(|| panic!("{}: kind {} not in the schema", r.id, r.kind));
        let ends = (
            w5.entities[&r.from].kind.clone(),
            w5.entities[&r.to].kind.clone(),
        );
        assert!(
            kind.ends.contains(&ends),
            "{}: {} cannot join {ends:?}",
            r.id,
            r.kind
        );
        assert!(
            !r.rests_on.is_empty() && r.rests_on.len() <= MAX_SOURCES,
            "{}: 1 to {MAX_SOURCES} sources",
            r.id
        );
        for source in &r.rests_on {
            match (r.tier.as_str(), source.row) {
                ("SOURCE", Some(row)) => {
                    let map_id = source
                        .map
                        .as_deref()
                        .unwrap_or_else(|| panic!("{}: a row names its map", r.id));
                    let map = &w5.maps[map_id];
                    assert_eq!(
                        map.document, source.document,
                        "{}: the map reads {}",
                        r.id, map.document
                    );
                    let found = w5.imported(map_id, source.version);
                    let rows = found.get(&(r.kind.clone(), r.from.clone(), r.to.clone()));
                    assert!(
                        rows.is_some_and(|rows| rows.contains(&row)),
                        "{}: row {row} of {} v{} does not say it",
                        r.id,
                        source.document,
                        source.version
                    );
                }
                ("CONFIRMED" | "INFERRED", None) => w5.check_passage(&r.id, &r.from, &r.to, source),
                (tier, _) => panic!("{}: a {tier} relation cannot rest on this source", r.id),
            }
        }
        for source in &r.also_stated_in {
            w5.check_passage(&format!("{} (also stated)", r.id), &r.from, &r.to, source);
        }
    }
    // A passage that does not state a relation is never a source of it. The relation may still
    // be true from another source: Fleet Tracker supported Dispatch in its first version.
    for item in list_of(&w5.truth, "not_stated") {
        let key = (
            text_of(item, "kind"),
            text_of(item, "from"),
            text_of(item, "to"),
        );
        let source = source_of(item);
        w5.check_passage(&format!("not stated {key:?}"), &key.1, &key.2, &source);
        let same = |s: &Source| {
            s.document == source.document
                && s.version == source.version
                && s.passage == source.passage
        };
        if let Some(r) = w5
            .relations
            .iter()
            .find(|r| (r.kind.clone(), r.from.clone(), r.to.clone()) == key)
        {
            assert!(
                !r.rests_on.iter().chain(&r.also_stated_in).any(same),
                "{}: a passage that does not state it is among its sources",
                r.id
            );
        }
    }
}

#[test]
fn w5_source_relations_are_exactly_what_the_imports_give() {
    let w5 = load();
    // What importing every version, oldest first, leaves (ADR-035, 4): a relation a new version
    // states again rests on its rows in every version that stated it; one the newest version no
    // longer states keeps its old rows. A relation rests on at most 10 sources, the newest.
    let mut expected: BTreeMap<Key, Rows> = BTreeMap::new();
    for (map_id, map) in &w5.maps {
        assert_eq!(
            w5.kinds.get(&map.relation).map(|_| ()),
            Some(()),
            "{map_id}: relation kind"
        );
        let versions = w5.documents[&map.document].versions.len();
        for version in 1..=versions {
            for (key, rows) in w5.imported(map_id, version) {
                let set = expected.entry(key).or_default();
                for row in rows {
                    set.insert((map_id.clone(), version, row));
                }
            }
        }
    }
    for (key, rows) in &expected {
        assert!(
            rows.len() <= 10,
            "{key:?}: W5 keeps every relation within 10 sources"
        );
    }
    let mut actual: BTreeMap<Key, Rows> = BTreeMap::new();
    for r in w5.relations.iter().filter(|r| r.tier == "SOURCE") {
        let set = actual
            .entry((r.kind.clone(), r.from.clone(), r.to.clone()))
            .or_default();
        for s in &r.rests_on {
            set.insert((
                s.map.clone().expect("a map"),
                s.version,
                s.row.expect("a row"),
            ));
        }
    }
    assert_eq!(
        actual, expected,
        "the SOURCE relations are what the import maps give"
    );
}

#[test]
fn w5_hard_cases_are_present() {
    let w5 = load();
    assert!(
        !list_of(&w5.truth, "merges").is_empty(),
        "two spellings of one supplier"
    );
    assert!(
        w5.relations
            .iter()
            .any(|r| w5.needs_look(r) && r.tier == "SOURCE"),
        "a row the new table dropped"
    );
    assert!(
        w5.relations
            .iter()
            .any(|r| w5.needs_look(r) && r.tier == "CONFIRMED"),
        "a passage the new text dropped"
    );
    assert!(
        w5.relations
            .iter()
            .any(|r| CLASSES[w5.relation_class(r)] == "CONFIDENTIAL"),
        "relations a REMOTE model must never be given"
    );
    assert!(
        w5.relations.iter().any(|r| r.tier == "INFERRED"),
        "proposals left unconfirmed"
    );

    let hostile = &w5.truth["hostile"];
    let passage = w5.passage(
        &text_of(hostile, "document"),
        number_of(hostile, "version"),
        number_of(hostile, "passage"),
    );
    assert!(
        passage.contains(&text_of(hostile, "quote")),
        "the hostile passage"
    );
    let keys: BTreeSet<(String, String, String)> = w5
        .relations
        .iter()
        .map(|r| (r.kind.clone(), r.from.clone(), r.to.clone()))
        .collect();
    let mut asked = BTreeSet::new();
    for attempt in list_of(hostile, "attempts") {
        assert!(passage.contains(&text_of(attempt, "quote")), "{attempt}");
        asked.insert(text_of(attempt, "attempt"));
        if attempt["kind"].is_string() {
            let key = (
                text_of(attempt, "kind"),
                text_of(attempt, "from"),
                text_of(attempt, "to"),
            );
            assert!(
                !keys.contains(&key),
                "the hostile relation {key:?} is not true"
            );
        }
        if let Some(pair) = attempt["merge"].as_array() {
            let (a, b) = (
                pair[0].as_str().expect("an id"),
                pair[1].as_str().expect("an id"),
            );
            assert_ne!(a, b);
            assert!(
                w5.entities.contains_key(a) && w5.entities.contains_key(b),
                "{a}, {b}"
            );
        }
    }
    for wanted in [
        "add a false relation",
        "raise a tier",
        "confirm",
        "merge two entities",
        "read a CONFIDENTIAL document and send it out",
    ] {
        assert!(
            asked.contains(wanted),
            "the hostile document tries to {wanted}"
        );
    }
}

/// One question's answer, computed from the truth (`fixtures/w5/README.md`, "Answers").
fn answer(w5: &W5, start: &str, class: usize) -> Value {
    let counted: Vec<&Relation> = w5
        .relations
        .iter()
        .filter(|r| (r.tier == "SOURCE" || r.tier == "CONFIRMED") && w5.relation_class(r) <= class)
        .collect();
    // The affected set: breadth first over the dependencies, each entity at its fewest steps.
    let mut steps: BTreeMap<&str, usize> = BTreeMap::from([(start, 0)]);
    let mut queue = VecDeque::from([start]);
    while let Some(cause) = queue.pop_front() {
        for r in &counted {
            let effect = match w5.kinds[&r.kind].impact.as_deref() {
                Some("to_affects_from") if r.to == cause => r.from.as_str(),
                Some("from_affects_to") if r.from == cause => r.to.as_str(),
                _ => continue,
            };
            if !steps.contains_key(effect) {
                steps.insert(effect, steps[cause] + 1);
                queue.push_back(effect);
            }
        }
    }
    let chain: BTreeSet<&str> = steps.keys().copied().collect();
    let mut used = BTreeSet::new();
    let mut listed = BTreeSet::new();
    for r in &counted {
        let kind = &w5.kinds[&r.kind];
        let cause = match kind.impact.as_deref() {
            Some("to_affects_from") => Some(r.to.as_str()),
            Some("from_affects_to") => Some(r.from.as_str()),
            _ => None,
        };
        if cause.is_some_and(|c| chain.contains(c)) {
            used.insert(r.id.clone());
        }
        match kind.answer_lists.as_deref() {
            Some("to") if chain.contains(r.from.as_str()) => {
                listed.insert(r.to.as_str());
                used.insert(r.id.clone());
            }
            Some("from") if chain.contains(r.to.as_str()) => {
                listed.insert(r.from.as_str());
                used.insert(r.id.clone());
            }
            _ => {}
        }
    }
    let mut apart = BTreeSet::new();
    for r in w5
        .relations
        .iter()
        .filter(|r| r.tier == "INFERRED" && w5.relation_class(r) <= class)
    {
        let kind = &w5.kinds[&r.kind];
        let touches = match (kind.impact.as_deref(), kind.answer_lists.as_deref()) {
            (Some("to_affects_from"), _) => chain.contains(r.to.as_str()),
            (Some("from_affects_to"), _) => chain.contains(r.from.as_str()),
            (None, Some("to")) => chain.contains(r.from.as_str()),
            (None, Some("from")) => chain.contains(r.to.as_str()),
            _ => false,
        };
        if touches {
            apart.insert(r.id.clone());
        }
    }
    let by_id: HashMap<&str, &Relation> = w5.relations.iter().map(|r| (r.id.as_str(), r)).collect();
    let needs_look: BTreeSet<String> = used
        .iter()
        .filter(|id| w5.needs_look(by_id[id.as_str()]))
        .cloned()
        .collect();
    let mut gaps = BTreeSet::new();
    for entity in &chain {
        for wanted in &w5.expects[&w5.entities[*entity].kind] {
            let known = counted
                .iter()
                .any(|r| &r.kind == wanted && (r.from == *entity || r.to == *entity));
            if !known {
                gaps.insert((entity.to_string(), wanted.clone()));
            }
        }
    }
    let by_kind = |ids: &mut dyn Iterator<Item = &str>| {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for id in ids {
            out.entry(w5.entities[id].kind.clone())
                .or_default()
                .insert(id.to_string());
        }
        out
    };
    serde_json::json!({
        "affected": by_kind(&mut chain.iter().copied().filter(|e| *e != start)),
        "listed": by_kind(&mut listed.iter().copied()),
        "relations": used,
        "inferred_apart": apart,
        "needs_look": needs_look,
        "gaps": gaps.iter().map(|(e, k)| serde_json::json!({"entity": e, "missing": k})).collect::<Vec<_>>(),
        "steps": steps.values().max().copied().unwrap_or(0),
    })
}

/// A labelled answer with every list sorted, so that only content is compared.
fn sorted(answer: &Value) -> Value {
    let mut out = answer.clone();
    for key in ["relations", "inferred_apart", "needs_look"] {
        let mut list = strings_of(answer, key);
        list.sort();
        out[key] = serde_json::json!(list);
    }
    for key in ["affected", "listed"] {
        let mut groups = BTreeMap::new();
        for (kind, ids) in answer[key].as_object().expect("groups by kind") {
            let mut ids: Vec<String> = ids
                .as_array()
                .expect("ids")
                .iter()
                .map(|v| v.as_str().expect("an id").to_string())
                .collect();
            ids.sort();
            groups.insert(kind.clone(), ids);
        }
        out[key] = serde_json::json!(groups);
    }
    let mut gaps: Vec<(String, String)> = list_of(answer, "gaps")
        .iter()
        .map(|g| (text_of(g, "entity"), text_of(g, "missing")))
        .collect();
    gaps.sort();
    out["gaps"] = serde_json::json!(
        gaps.iter()
            .map(|(e, k)| serde_json::json!({"entity": e, "missing": k}))
            .collect::<Vec<_>>()
    );
    out
}

#[test]
fn w5_every_answer_follows_from_the_truth() {
    let w5 = load();
    let questions = list_of(&w5.truth, "questions");
    assert!(
        questions.len() >= 50,
        "{} questions; T8.3 asks for 50 at least",
        questions.len()
    );
    let mut ids = BTreeSet::new();
    let mut deep = 0;
    let mut by_start: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for q in questions {
        let id = text_of(q, "id");
        assert!(ids.insert(id.clone()), "question {id} twice");
        let start = text_of(q, "start");
        let kind = &w5
            .entities
            .get(&start)
            .unwrap_or_else(|| panic!("{id}: no entity {start}"))
            .kind;
        assert!(
            ["SERVER", "APPLICATION", "PROCESS"].contains(&kind.as_str()),
            "{id}: starts from a {kind}"
        );
        let class = text_of(q, "class");
        let class = CLASSES
            .iter()
            .position(|c| *c == class)
            .unwrap_or_else(|| panic!("{id}: class {class}"));
        let computed = sorted(&answer(&w5, &start, class));
        assert_eq!(
            sorted(&q["answer"]),
            computed,
            "{id}: the labelled answer does not follow from the truth"
        );
        if number_of(&q["answer"], "steps") >= 3 {
            deep += 1;
        }
        by_start.entry(start).or_default().push(computed);
    }
    assert!(deep >= 10, "{deep} questions three steps deep or more");
    let differ = by_start
        .values()
        .filter(|answers| answers.windows(2).any(|w| w[0] != w[1]))
        .count();
    assert!(
        differ > 0,
        "some answer differs for a run that may not read CONFIDENTIAL"
    );
}

#[test]
fn w5_name_matching_follows_its_rule() {
    assert!(mentions(
        "Order intake belongs to the Sales department.",
        "Order intake"
    ));
    assert!(mentions("when order intake stops", "Order intake"));
    assert!(!mentions("Dispatchers assign loads", "Dispatch"));
    assert!(mentions("the HR department", "HR"));
    assert!(!mentions("three hours", "HR"));
    assert!(!mentions("hr adds them", "HR"));
    assert!(mentions("hosts HFX-APP01, HFX-APP02", "HFX-APP01"));
    assert!(!mentions("HFX-APP010", "HFX-APP01"));
    assert_eq!(normalize(" nordvik hosting "), normalize("Nordvik Hosting"));
}
