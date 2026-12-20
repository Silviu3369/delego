//! W5's synthetic company and its ground truth, `fixtures/w5`, as the self-checks read it: W5's
//! own (`w5_fixtures.rs`, M8 T8.3) and W6's, which changes W5's documents (`w6_fixtures.rs`,
//! M9 T9.4). Each test binary uses its part.
#![allow(dead_code)]

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The data classes a W5 document may have, lowest first. SECRET is never one.
pub const CLASSES: [&str; 3] = ["PUBLIC", "INTERNAL", "CONFIDENTIAL"];

pub fn w5_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

pub fn load_json(name: &str) -> Value {
    let path = w5_dir().join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub fn document_text(file: &str) -> String {
    let path = w5_dir().join("documents").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` is not a string in {value}"))
        .to_string()
}

pub fn number_of(value: &Value, key: &str) -> usize {
    let number = value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("`{key}` is not a number in {value}"));
    usize::try_from(number).expect("a small number")
}

pub fn list_of<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key]
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` is not a list in {value}"))
}

pub fn strings_of(value: &Value, key: &str) -> Vec<String> {
    list_of(value, key)
        .iter()
        .map(|item| item.as_str().expect("a string").to_string())
        .collect()
}

/// How the import matches a cell to a name (ADR-035, 3), for ASCII names: trimmed, the spaces
/// between words as one, in lower case. W5's names are all ASCII, which
/// `w5_entities_have_schema_kinds_and_unambiguous_names` checks.
pub fn normalize(name: &str) -> String {
    name.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_ascii_lowercase()
}

/// Whether a passage mentions a name as a word of its own. A name in capitals only (HR,
/// HFX-DB01) is matched as written; any other in any case, since prose writes "order intake" too.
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
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    assert!(
        !text.contains('"'),
        "W5's tables are written without quotes"
    );
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split(',').map(str::to_string).collect())
        .collect()
}

pub struct Document {
    pub class: usize,
    pub versions: Vec<String>,
}

pub struct Entity {
    pub kind: String,
    pub names: Vec<String>,
}

pub struct Source {
    pub document: String,
    pub version: usize,
    pub row: Option<usize>,
    pub map: Option<String>,
    pub passage: Option<usize>,
    pub quote: Option<String>,
}

pub struct Relation {
    pub id: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub tier: String,
    pub rests_on: Vec<Source>,
    pub also_stated_in: Vec<Source>,
}

pub struct RelationKind {
    pub ends: Vec<(String, String)>,
    pub impact: Option<String>,
    pub answer_lists: Option<String>,
}

pub struct ImportMap {
    pub document: String,
    pub from_column: String,
    pub from_kind: String,
    pub to_column: String,
    pub to_kind: String,
    pub relation: String,
}

pub struct W5 {
    pub documents: BTreeMap<String, Document>,
    pub entities: BTreeMap<String, Entity>,
    pub relations: Vec<Relation>,
    pub kinds: BTreeMap<String, RelationKind>,
    pub expects: BTreeMap<String, Vec<String>>,
    pub maps: BTreeMap<String, ImportMap>,
    pub truth: Value,
}

pub fn source_of(value: &Value) -> Source {
    Source {
        document: text_of(value, "document"),
        version: number_of(value, "version"),
        row: value["row"].as_u64().map(|n| n as usize),
        map: value["map"].as_str().map(str::to_string),
        passage: value["passage"].as_u64().map(|n| n as usize),
        quote: value["quote"].as_str().map(str::to_string),
    }
}

pub fn load() -> W5 {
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
    pub fn file(&self, document: &str, version: usize) -> &str {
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

    pub fn passage(&self, document: &str, version: usize, ordinal: usize) -> String {
        let file = self.file(document, version);
        assert!(file.ends_with(".md"), "{file}: a passage comes from prose");
        let passages = delego_retrieval::passages_of(&document_text(file));
        passages
            .get(ordinal)
            .unwrap_or_else(|| panic!("{file} has no passage {ordinal}"))
            .clone()
    }

    /// The entity of a kind whose name is the cell's, after the import's normalization.
    pub fn entity_named(&self, kind: &str, cell: &str) -> Option<&str> {
        self.entities
            .iter()
            .find(|(_, e)| {
                e.kind == kind && e.names.iter().any(|n| normalize(n) == normalize(cell))
            })
            .map(|(id, _)| id.as_str())
    }

    pub fn mentions_entity(&self, passage: &str, entity: &str) -> bool {
        self.entities[entity]
            .names
            .iter()
            .any(|name| mentions(passage, name))
    }

    /// What a passage source of a relation must say: the quote, and both of its ends.
    pub fn check_passage(&self, what: &str, from: &str, to: &str, source: &Source) {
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
    pub fn imported(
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

    pub fn relation_class(&self, relation: &Relation) -> usize {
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
    pub fn needs_look(&self, relation: &Relation) -> bool {
        relation.rests_on.iter().any(|s| {
            let latest = self.documents[&s.document].versions.len();
            !relation
                .rests_on
                .iter()
                .any(|t| t.document == s.document && t.version == latest)
        })
    }
}
