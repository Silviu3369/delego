//! The import by code through `ctl` (M8 T8.5; ADR-035, 3; gate Q26's part): a knowledge schema
//! added and enabled, a CSV document's import previewed and then made through Core. `ctl` makes an
//! import only in development builds (`approvals::may_change`); release builds make one only in
//! the desktop's native confirmation, which the shell's own tests check.
//!
//! Checked: what the preview shows is what the import makes; the relations read back rest on the
//! document version and its rows; the same import twice makes nothing new; a plan names the
//! document by its file name only; a wrong import is refused whole, with its reason, and makes
//! nothing.
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn w5(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/w5")
        .join(path)
}

fn truth() -> Value {
    let text = std::fs::read_to_string(w5("truth.json")).expect("truth");
    serde_json::from_str(&text).expect("truth parses")
}

/// The ground truth's maps for one of W5's documents, as an import's map file holds them.
fn maps_of(truth: &Value, document: &str) -> Value {
    let maps: Vec<Value> = truth["imports"]
        .as_array()
        .expect("imports")
        .iter()
        .filter(|import| import["document"] == document)
        .map(|import| {
            json!({
                "from": import["from"],
                "to": import["to"],
                "relation": import["relation"],
            })
        })
        .collect();
    assert!(!maps.is_empty(), "no map for {document}");
    json!({ "maps": maps })
}

/// The ground truth's SOURCE relations resting on `document`, and the entities they join.
fn source_relations_of(truth: &Value, document: &str) -> (usize, usize) {
    let relations: Vec<&Value> = truth["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .filter(|relation| relation["tier"] == "SOURCE")
        .filter(|relation| {
            relation["rests_on"]
                .as_array()
                .expect("rests on")
                .iter()
                .any(|at| at["document"] == document)
        })
        .collect();
    let mut entities = BTreeSet::new();
    for relation in &relations {
        entities.insert(relation["from"].as_str().expect("from").to_string());
        entities.insert(relation["to"].as_str().expect("to").to_string());
    }
    (relations.len(), entities.len())
}

fn write_json(dir: &Path, name: &str, value: &Value) -> String {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_string_pretty(value).expect("json")).expect("file");
    path.to_str().expect("path").to_string()
}

/// Adds one of W5's documents through `ctl`, from a copy in `dir`; returns its source id.
fn add_document(dir: &Path, file: &str, class: &str) -> String {
    let copy = dir.join(file);
    std::fs::copy(w5(&format!("documents/{file}")), &copy).expect("copy");
    ctl_ok(
        dir,
        &[
            "document",
            "add",
            copy.to_str().expect("path"),
            "--class",
            class,
        ],
    )["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

/// Adds W5's schema through `ctl` and enables it; returns its digest.
fn enabled_schema(dir: &Path) -> String {
    let schema = w5("schema.json");
    let added = ctl_ok(
        dir,
        &["knowledge", "schema", "add", schema.to_str().expect("path")],
    );
    let digest = added["schema"]["digest"]
        .as_str()
        .expect("digest")
        .to_string();
    assert_eq!(added["schema"]["enabled"], false);
    let listing = ctl_ok(dir, &["knowledge", "schema", "enable", &digest]);
    let schemas = listing["schemas"].as_array().expect("schemas");
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0]["enabled"], true);
    assert_eq!(schemas[0]["enabled_by"], "ctl");
    // What an import's maps may make: the schema's relation kinds and the kinds they join.
    let supplied = schemas[0]["relation_kinds"]
        .as_array()
        .expect("relation kinds")
        .iter()
        .find(|kind| kind["kind"] == "SUPPLIED_BY")
        .expect("SUPPLIED_BY")
        .clone();
    assert_eq!(
        supplied["ends"][0],
        json!({"from": "SERVER", "to": "SUPPLIER"})
    );
    digest
}

/// The error a refused command answered with.
fn refused(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, _) = ctl(dir, args);
    assert_eq!(code, Some(1), "{args:?} should be refused: {lines:?}");
    lines[0]["body"].clone()
}

fn count(plan: &Value, field: &str) -> u64 {
    plan[field]
        .as_u64()
        .unwrap_or_else(|| panic!("{field}: {plan}"))
}

#[test]
fn q26_an_import_through_ctl_makes_what_its_preview_showed() {
    let dir = fresh_dir("knowledge-import", "makes");
    let _core = Core::start(&dir);
    let truth = truth();
    let source = add_document(&dir, "inventory-servers.csv", "INTERNAL");
    let map_file = write_json(
        &dir,
        "servers.map.json",
        &maps_of(&truth, "inventory-servers"),
    );

    // Before a schema is enabled, an import is refused, and its preview too.
    let error = refused(&dir, &["knowledge", "preview", &source, &map_file]);
    assert_eq!(error["code"], "invalid_body", "{error}");
    assert!(
        error["message"]
            .as_str()
            .expect("message")
            .contains("no knowledge schema is enabled"),
        "{error}"
    );
    enabled_schema(&dir);

    // With no map, the preview gives the header and the first rows to map.
    let header = ctl_ok(&dir, &["knowledge", "preview", &source])["plan"].clone();
    assert_eq!(
        header["header"],
        json!([
            "server",
            "role",
            "location",
            "supplier",
            "managed_by",
            "contract"
        ])
    );
    assert_eq!(count(&header, "rows"), 13);
    let first = header["first_rows"].as_array().expect("first rows");
    assert_eq!(first.len(), 5);
    assert_eq!(first[0]["row"], 2);
    assert_eq!(first[0]["cells"][0], "HFX-DC01");
    assert_eq!(header["name"], "inventory-servers.csv");
    assert_eq!(header["version"], 1);
    assert_eq!(header["data_class"], "INTERNAL");
    assert_eq!(count(&header, "relations_new"), 0);

    // The preview with the maps is what the import makes.
    let (relations, entities) = source_relations_of(&truth, "inventory-servers");
    let previewed = ctl_ok(&dir, &["knowledge", "preview", &source, &map_file])["plan"].clone();
    assert_eq!(count(&previewed, "relations_new") as usize, relations);
    assert_eq!(count(&previewed, "entities_new") as usize, entities);
    // A server with no supplier, contract or manager has an empty cell there: the preview says
    // so, and that row makes no such relation.
    assert_eq!(count(&previewed, "refused_count"), 14, "{previewed}");
    for refusal in previewed["refused"].as_array().expect("refused") {
        let reason = refusal["reason"].as_str().expect("reason");
        assert!(reason.ends_with("is empty"), "{reason}");
    }
    let (code, lines, _) = ctl(&dir, &["knowledge", "import", &source, &map_file]);
    assert_eq!(code, Some(0), "{lines:?}");
    let imported = lines[0]["body"]["plan"].clone();
    assert_eq!(imported, previewed);
    // A plan names the document by its file name, never by where it was.
    let printed = serde_json::to_string(&lines).expect("lines");
    let folder = dir.to_str().expect("dir").replace('\\', "\\\\");
    assert!(!printed.contains(&folder), "a path in {printed}");

    // Read back: SOURCE relations, each on this document version and its rows.
    let listing = ctl_ok(&dir, &["knowledge", "relations"]);
    let listed = listing["relations"].as_array().expect("relations");
    assert_eq!(listed.len(), relations);
    for relation in listed {
        assert_eq!(relation["tier"], "SOURCE", "{relation}");
        assert_eq!(relation["data_class"], "INTERNAL", "{relation}");
        let sources = relation["sources"].as_array().expect("sources");
        assert!(!sources.is_empty(), "{relation}");
        for at in sources {
            assert_eq!(at["source_id"], source.as_str(), "{relation}");
            let row = at["row"].as_u64().expect("row");
            assert!((2..=14).contains(&row), "{relation}");
        }
    }

    // The same import twice makes nothing new.
    let again = ctl_ok(&dir, &["knowledge", "import", &source, &map_file])["plan"].clone();
    assert_eq!(count(&again, "relations_new"), 0, "{again}");
    assert_eq!(count(&again, "entities_new"), 0, "{again}");
    assert_eq!(count(&again, "relations_restated"), 0, "{again}");
    assert_eq!(count(&again, "relations_unchanged") as usize, relations);
    let listing = ctl_ok(&dir, &["knowledge", "relations"]);
    assert_eq!(
        listing["relations"].as_array().expect("relations").len(),
        relations
    );
}

#[test]
fn q26_an_import_through_ctl_is_refused_whole_with_its_reason() {
    let dir = fresh_dir("knowledge-import", "refused");
    let _core = Core::start(&dir);
    let truth = truth();

    // A schema is a file.
    let error = refused(
        &dir,
        &["knowledge", "schema", "add", dir.to_str().expect("dir")],
    );
    assert_eq!(error["code"], "invalid_body", "{error}");
    enabled_schema(&dir);

    let source = add_document(&dir, "inventory-servers.csv", "INTERNAL");
    let prose = add_document(&dir, "process-dispatch.md", "INTERNAL");
    let good = maps_of(&truth, "inventory-servers");
    let good_file = write_json(&dir, "good.map.json", &good);
    let mut unknown = good.clone();
    unknown["maps"][1]["relation"] = json!("OWNS_EVERYTHING");
    let unknown_file = write_json(&dir, "unknown.map.json", &unknown);
    let empty_file = write_json(&dir, "empty.map.json", &json!({ "maps": [] }));

    let cases: [(&str, &str, &str, &str); 4] = [
        (
            &source,
            &unknown_file,
            "invalid_body",
            "`OWNS_EVERYTHING` is not a relation kind of the enabled schema",
        ),
        (
            &source,
            &empty_file,
            "invalid_body",
            "an import maps at least one relation",
        ),
        (
            &prose,
            &good_file,
            "invalid_body",
            "only a CSV document is imported",
        ),
        (
            "no-such-document",
            &good_file,
            "not_found",
            "no document `no-such-document` in this workspace",
        ),
    ];
    for (document, map, code, reason) in cases {
        let error = refused(&dir, &["knowledge", "import", document, map]);
        assert_eq!(error["code"], code, "{document} {map}: {error}");
        let message = error["message"].as_str().expect("message");
        assert!(message.contains(reason), "{document} {map}: {message}");
    }
    // Nothing was made.
    let listing = ctl_ok(&dir, &["knowledge", "relations"]);
    assert_eq!(listing["relations"], json!([]));
    let listing = ctl_ok(&dir, &["knowledge", "entities"]);
    assert_eq!(listing["entities"], json!([]));
}
