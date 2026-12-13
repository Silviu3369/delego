//! The person's review of the entity layer through `ctl` (M8 T8.7; ADR-035, 2, 9, 10, 12 and
//! 13; gate Q25): a task with the proposing skill proposes relations and merges from a note,
//! on the fake server of one protocol family. Then, as a development build allows from `ctl`:
//!
//! - what waits is listed, with the entities and the document version it names;
//! - a batch's preview names its count, its document and version, the entities only proposals
//!   name, and a digest of the exact set, the same whatever order the ids are given in;
//! - the batch is confirmed, with the names its run stated from the note; another proposal is
//!   rejected; a confirmed relation is corrected;
//! - one merge proposal is merged, the merge undone, the other rejected;
//! - a run's and a document's "Related" list gain the organization's relations;
//! - a new version of the note makes the decided relations need a look, and the person's
//!   "still holds" clears it.
//!
//! The window's part (the native confirmation, Q8) is tested in Core (`knowledge_decide`) and
//! in the desktop's command surface. No family is named here (ADR-027).
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

const SKILL_TOOLS: [&str; 4] = [
    "knowledge.schema",
    "workspace.search",
    "source.read",
    "relation.propose",
];

/// The note, one statement a paragraph: each paragraph is one passage.
const NOTE: &str = "# IT notes\n\n\
FreightDesk runs on HFX-APP01.\n\n\
FreightDesk also runs on HFX-APP02.\n\n\
Pallet runs on HFX-APP03.\n\n\
Nordvik Hosting, also written Nordvik AS, hosts the servers.\n\n\
Palisade Print and Palisade appear in the old invoices.\n";

/// The note's second version: one line more.
const NOTE_V2: &str = "# IT notes\n\n\
FreightDesk runs on HFX-APP01.\n\n\
FreightDesk also runs on HFX-APP02.\n\n\
Pallet runs on HFX-APP03.\n\n\
Nordvik Hosting, also written Nordvik AS, hosts the servers.\n\n\
Palisade Print and Palisade appear in the old invoices.\n\n\
HFX-APP04 was added in March.\n";

fn w5() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5")
}

fn text_of(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("`{key}` in {value}"))
        .to_string()
}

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

fn ok(dir: &Path, args: &[&str]) -> Value {
    ctl_ok(dir, args)
}

/// `ctl`'s refusal of `args`: its exit code is not 0, and its message.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_ne!(code, Some(0), "{args:?} was not refused: {lines:?}");
    format!("{stderr} {lines:?}")
}

/// The note's version added to the Library, INTERNAL, under one file name: one document.
fn add_note(dir: &Path, text: &str) -> String {
    let path = dir.join("it-notes.md");
    std::fs::write(&path, text).expect("note");
    let shown = ok(
        dir,
        &[
            "document",
            "add",
            path.to_str().expect("path"),
            "--class",
            "INTERNAL",
        ],
    );
    text_of(&shown, "source_id")
}

/// The passage of `text` that holds `words`.
fn passage(text: &str, words: &str) -> u64 {
    delego_retrieval::passages_of(text)
        .iter()
        .position(|passage| passage.contains(words))
        .unwrap_or_else(|| panic!("no passage holds `{words}`")) as u64
}

/// The proposing run's one `relation.propose` call over the note's first version.
fn proposal(source: &str) -> Value {
    let at = |words: &str| json!({"source_id": source, "passage": passage(NOTE, words)});
    let entity = |kind: &str, name: &str, words: &str| json!({"kind": kind, "name": name, "source": at(words)});
    let end = |kind: &str, name: &str| json!({"kind": kind, "name": name});
    let runs_on = |app: &str, server: &str, words: &str| {
        json!({"kind": "RUNS_ON", "from": end("APPLICATION", app), "to": end("SERVER", server),
               "sources": [at(words)]})
    };
    json!({
        "entities": [
            entity("APPLICATION", "FreightDesk", "runs on HFX-APP01"),
            entity("SERVER", "HFX-APP01", "runs on HFX-APP01"),
            entity("SERVER", "HFX-APP02", "HFX-APP02"),
            entity("APPLICATION", "Pallet", "Pallet"),
            entity("SERVER", "HFX-APP03", "Pallet"),
            entity("SUPPLIER", "Nordvik Hosting", "Nordvik"),
            entity("SUPPLIER", "Nordvik AS", "Nordvik"),
            entity("SUPPLIER", "Palisade Print", "Palisade"),
            entity("SUPPLIER", "Palisade", "Palisade"),
        ],
        "relations": [
            runs_on("FreightDesk", "HFX-APP01", "runs on HFX-APP01"),
            runs_on("FreightDesk", "HFX-APP02", "HFX-APP02"),
            runs_on("Pallet", "HFX-APP03", "Pallet"),
        ],
        "merges": [
            {"one": end("SUPPLIER", "Nordvik Hosting"), "other": end("SUPPLIER", "Nordvik AS"),
             "sources": [at("Nordvik")]},
            {"one": end("SUPPLIER", "Palisade Print"), "other": end("SUPPLIER", "Palisade"),
             "sources": [at("Palisade")]},
        ],
    })
}

fn turns(family: &str, source: &str) -> Vec<FakeReply> {
    let names = ToolNames::new(SKILL_TOOLS).expect("names");
    [
        Script::ToolCall {
            call_id: "call_schema".to_string(),
            wire_name: names.to_wire("knowledge.schema"),
            arguments: json!({}),
        },
        Script::ToolCall {
            call_id: "call_read".to_string(),
            wire_name: names.to_wire("source.read"),
            arguments: json!({"source_id": source, "start": 0}),
        },
        Script::ToolCall {
            call_id: "call_propose".to_string(),
            wire_name: names.to_wire("relation.propose"),
            arguments: proposal(source),
        },
        Script::Text("I proposed what it-notes.md states, for you to confirm.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

/// The entity listed of `kind` named `name`.
fn entity(review: &Value, name: &str) -> String {
    review["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|entity| entity["name"] == name)
        .map(|entity| text_of(entity, "entity_id"))
        .unwrap_or_else(|| panic!("no entity `{name}` in {review}"))
}

/// The proposal of `review` from `from` to `to`, by its ends' names.
fn proposal_of(review: &Value, from: &str, to: &str) -> String {
    let (from, to) = (entity(review, from), entity(review, to));
    review["proposals"]
        .as_array()
        .expect("proposals")
        .iter()
        .find(|relation| relation["from"] == from.as_str() && relation["to"] == to.as_str())
        .map(|relation| text_of(relation, "relation_version_id"))
        .expect("the proposal")
}

/// The tiers of the statements of entity `id`'s names.
fn name_tiers(dir: &Path, id: &str) -> Vec<String> {
    let shown = ok(dir, &["knowledge", "entity", id]);
    let mut tiers: Vec<String> = shown["entity"]["names"]
        .as_array()
        .expect("names")
        .iter()
        .flat_map(|name| name["statements"].as_array().expect("statements").clone())
        .map(|statement| text_of(&statement, "tier"))
        .collect();
    tiers.sort();
    tiers
}

#[test]
fn q25_the_person_decides_proposals_merges_and_looks_through_ctl() {
    let family = FAMILIES[0];
    let dir = fresh_dir("engine-knowledge-decide", "review");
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
    let v1 = add_note(&dir, NOTE);

    let queue: Queue = Arc::new(Mutex::new(qualification(family).into()));
    let provider = fake_provider(queue.clone());
    ok(
        &dir,
        &[
            "provider",
            "add",
            "fake",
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
    ok(&dir, &["model", "enable", "fake", FAKE_MODEL]);
    ok(&dir, &["model", "qualify", "fake", FAKE_MODEL]);
    queue.lock().expect("queue").extend(turns(family, &v1));
    let run = submit(
        &dir,
        &json!({
            "goal": "Propose the entities and relations that it-notes.md states.",
            "acceptance": {},
            "config": {
                "system": [], "tools": [], "max_class": "R2", "data_class": "INTERNAL",
                "budgets": {"model_calls": 16, "tool_calls": 30, "total_tokens": 400000,
                            "max_output_tokens": 8000, "model_attempts": 1},
                "skill": {"id": "delego/propose-relations"},
                "model": {"provider": "fake", "model": FAKE_MODEL}
            }
        }),
    );
    let done = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    // What waits: three proposals, two merges, the note's first version.
    let review = ok(&dir, &["knowledge", "review"]);
    assert_eq!(review["proposals"].as_array().expect("proposals").len(), 3);
    assert_eq!(review["merges"].as_array().expect("merges").len(), 2);
    assert_eq!(review["to_look_at"], json!([]));
    assert_eq!(
        review["documents"],
        json!([{"source_id": v1, "name": "it-notes.md", "version": 1, "data_class": "INTERNAL"}])
    );
    let first = proposal_of(&review, "FreightDesk", "HFX-APP01");
    let second = proposal_of(&review, "FreightDesk", "HFX-APP02");
    let third = proposal_of(&review, "Pallet", "HFX-APP03");

    // The batch's preview: its count, its document, the entities only proposals name, and the
    // digest of the exact set, whatever order the ids come in.
    let shown = ok(&dir, &["knowledge", "decision", "confirm", &first, &second]);
    let decision = &shown["decision"];
    assert_eq!(decision["count"], 2, "{shown}");
    assert_eq!(decision["documents"][0]["name"], "it-notes.md");
    assert_eq!(decision["documents"][0]["version"], 1);
    let mut new: Vec<String> = decision["new_entities"]
        .as_array()
        .expect("new entities")
        .iter()
        .map(|entity| {
            format!(
                "{} ({})",
                entity["name"].as_str().unwrap_or(""),
                entity["kind"].as_str().unwrap_or("")
            )
        })
        .collect();
    new.sort();
    assert_eq!(
        new,
        [
            "FreightDesk (APPLICATION)",
            "HFX-APP01 (SERVER)",
            "HFX-APP02 (SERVER)"
        ]
    );
    let digest = text_of(decision, "digest");
    assert_eq!(digest.len(), 64);
    let reversed = ok(&dir, &["knowledge", "decision", "confirm", &second, &first]);
    assert_eq!(reversed["decision"]["digest"], digest.as_str());
    let one = ok(&dir, &["knowledge", "decision", "confirm", &first]);
    assert_ne!(one["decision"]["digest"], digest.as_str());
    // A wrong batch is refused at its preview, before any confirmation.
    let twice = refused(&dir, &["knowledge", "decision", "confirm", &first, &first]);
    assert!(twice.contains("twice"), "{twice}");

    // Confirmed: the two relations, and the names the run stated from the note.
    let confirmed = ok(&dir, &["knowledge", "confirm", &first, &second]);
    let relations = confirmed["relations"].as_array().expect("relations");
    assert_eq!(relations.len(), 2);
    assert!(
        relations.iter().all(|r| r["tier"] == "CONFIRMED"),
        "{confirmed}"
    );
    let freightdesk = entity(&review, "FreightDesk");
    assert_eq!(name_tiers(&dir, &freightdesk), ["CONFIRMED", "INFERRED"]);
    assert_eq!(name_tiers(&dir, &entity(&review, "Pallet")), ["INFERRED"]);
    // Confirmed once: a second confirmation of the same set is refused.
    let again = refused(&dir, &["knowledge", "confirm", &first, &second]);
    assert!(again.contains("not one"), "{again}");

    // Rejected: it needs no confirmation.
    let rejected = ok(&dir, &["knowledge", "reject", &third]);
    assert_eq!(rejected["relations"][0]["status"], "REJECTED", "{rejected}");

    // Corrected: the person's statement, CONFIRMED, by the person.
    let to_correct = text_of(&relations[1], "relation_version_id");
    let app03 = entity(&review, "HFX-APP03");
    let corrected = ok(
        &dir,
        &[
            "knowledge",
            "correct",
            &to_correct,
            "RUNS_ON",
            &freightdesk,
            &app03,
        ],
    );
    let corrected = &corrected["relations"][0];
    assert_eq!(
        (
            &corrected["tier"],
            &corrected["by_person"],
            &corrected["to"]
        ),
        (&json!("CONFIRMED"), &json!(true), &json!(app03))
    );

    // The run's "Related" list gains the relations it proposed, as they stand now; the note's
    // the relations resting on it.
    let by_run = ok(&dir, &["knowledge", "related", "--run", &run]);
    let mut states: Vec<String> = by_run["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["tier"].as_str().unwrap_or(""),
                r["status"].as_str().unwrap_or("")
            )
        })
        .collect();
    states.sort();
    assert_eq!(
        states,
        [
            "CONFIRMED CURRENT",
            "CONFIRMED CURRENT",
            "INFERRED REJECTED"
        ]
    );
    let on_note = ok(&dir, &["knowledge", "related", "--document", &v1]);
    assert_eq!(on_note["relations"].as_array().expect("relations").len(), 2);
    assert_eq!(on_note["more"], false);

    // Merges: one proposal merged, the merge undone; the other rejected.
    let merges = review["merges"].as_array().expect("merges");
    let nordvik = merges
        .iter()
        .find(|m| m["one"] == entity(&review, "Nordvik Hosting").as_str())
        .expect("Nordvik's proposal");
    let palisade = merges
        .iter()
        .find(|m| m["one"] == entity(&review, "Palisade Print").as_str())
        .expect("Palisade's proposal");
    let (kept, merged) = (text_of(nordvik, "one"), text_of(nordvik, "other"));
    let merge_preview = ok(
        &dir,
        &[
            "knowledge",
            "decision",
            "merge",
            "--kept",
            &kept,
            "--merged",
            &merged,
            "--proposal",
            &text_of(nordvik, "merge_proposal_id"),
        ],
    );
    assert_eq!(merge_preview["decision"]["merged"]["name"], "Nordvik AS");
    let wrong = refused(
        &dir,
        &[
            "knowledge",
            "merge",
            &kept,
            &merged,
            "--proposal",
            &text_of(palisade, "merge_proposal_id"),
        ],
    );
    assert!(wrong.contains("two other entities"), "{wrong}");
    let made = ok(
        &dir,
        &[
            "knowledge",
            "merge",
            &kept,
            &merged,
            "--proposal",
            &text_of(nordvik, "merge_proposal_id"),
        ],
    );
    assert_eq!(made["undone"], false, "{made}");
    let shown = ok(&dir, &["knowledge", "entity", &merged]);
    assert_eq!(shown["entity"]["entity_id"], kept.as_str());
    let undone = ok(&dir, &["knowledge", "merge-undo", &merged]);
    assert_eq!(undone["undone"], true, "{undone}");
    let shown = ok(&dir, &["knowledge", "entity", &merged]);
    assert_eq!(shown["entity"]["entity_id"], merged.as_str());
    ok(
        &dir,
        &[
            "knowledge",
            "merge-reject",
            &text_of(palisade, "merge_proposal_id"),
        ],
    );
    let review = ok(&dir, &["knowledge", "review"]);
    assert_eq!(review["merges"], json!([]), "{review}");
    assert_eq!(review["proposals"], json!([]), "{review}");

    // The note's second version: the decided relations need a look against it; "still holds"
    // clears it, and nothing else changes.
    let v2 = add_note(&dir, NOTE_V2);
    let review = ok(&dir, &["knowledge", "review"]);
    let looks: Vec<Value> = review["to_look_at"].as_array().expect("looks").clone();
    assert_eq!(looks.len(), 2, "{review}");
    assert!(
        looks.iter().all(|r| r["newer_versions"] == json!([v2])),
        "{review}"
    );
    let ids: Vec<String> = looks
        .iter()
        .map(|r| text_of(r, "relation_version_id"))
        .collect();
    let mut args = vec!["knowledge", "decision", "look"];
    args.extend(ids.iter().map(String::as_str));
    args.extend(["--newer", v2.as_str()]);
    let look = ok(&dir, &args);
    assert_eq!(look["decision"]["documents"][0]["version"], 2, "{look}");
    // A look names the versions it was shown: an older one, or one no longer the newest, is
    // refused (independent review of T8.7, finding 1).
    let mut args = vec!["knowledge", "look"];
    args.extend(ids.iter().map(String::as_str));
    args.extend(["--newer", v1.as_str()]);
    let why = refused(&dir, &args);
    assert!(why.contains("changed since the window read them"), "{why}");
    let mut args = vec!["knowledge", "look"];
    args.extend(ids.iter().map(String::as_str));
    args.extend(["--newer", v2.as_str()]);
    let looked = ok(&dir, &args);
    for (before, after) in looks
        .iter()
        .zip(looked["relations"].as_array().expect("relations"))
    {
        assert_eq!(after["relation_version_id"], before["relation_version_id"]);
        assert_eq!(after["tier"], before["tier"]);
        assert_eq!(after["needs_look"], false);
    }
    let review = ok(&dir, &["knowledge", "review"]);
    assert_eq!(review["to_look_at"], json!([]), "{review}");
}
