//! PDF, Word and Excel files through Core, the worker and the reader they start (M10 T10.7;
//! ADR-037; gates Q29 and Q30), on W7's files.
#![cfg(windows)]

mod common;
#[path = "common/read_by.rs"]
mod read_by;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags};
use read_by::{reader_beside_core, w7};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::path::Path;
use std::time::{Duration, Instant};

fn add(dir: &Path, name: &str) -> Value {
    let path = w7("files", name);
    ctl_ok(dir, &["document", "add", path.to_str().expect("path")])
}

/// What Core says when it refuses; nothing else may come of it.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, _) = ctl(dir, args);
    assert_ne!(code, Some(0), "{args:?}");
    lines[0]["body"]["message"]
        .as_str()
        .unwrap_or_else(|| panic!("a refusal: {lines:?}"))
        .to_string()
}

fn sha256_of(path: &Path) -> String {
    Sha256::digest(std::fs::read(path).expect("file"))
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn count(dir: &Path, table: &str) -> i64 {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
    Connection::open_with_flags(dir.join("delego.db"), flags)
        .expect("database")
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect(table)
}

/// The passage of `source` that holds `words`, as `passage show` gives it.
fn passage_with(dir: &Path, source: &Value, words: &str) -> Value {
    let source_id = source["source_id"].as_str().expect("id");
    let passages = source["passages"].as_u64().expect("passages");
    (0..passages)
        .map(|n| ctl_ok(dir, &["passage", "show", source_id, &n.to_string()]))
        .find(|passage| passage["text"].as_str().expect("text").contains(words))
        .unwrap_or_else(|| panic!("no passage says `{words}`"))
}

fn finished(body: &Value) -> bool {
    body["status"] != "QUEUED" && body["status"] != "ACTIVE"
}

fn task(tools: Value, script: Value) -> Value {
    json!({
        "goal": "Which server does the contract name?",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": tools,
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 6, "tool_calls": 6, "total_tokens": 900000,
                        "max_output_tokens": 1000, "model_attempts": 1},
            "model_script": script
        }
    })
}

#[test]
fn q29_files_are_added_listed_and_shown_with_the_place_of_each_passage() {
    reader_beside_core();
    let dir = fresh_dir("engine-read-files", "added");
    let _core = Core::start(&dir);
    let pdf = add(&dir, "contract-nordvik-hosting.pdf");
    assert_eq!(
        pdf["read_from"],
        json!({"format": "PDF", "unread": "1 picture"})
    );
    let passage = passage_with(&dir, &pdf, "HFX-APP01");
    assert_eq!(passage["place"], "page 1");
    assert_eq!(passage["read_from"], pdf["read_from"]);
    let word = add(&dir, "process-dispatch.docx");
    assert_eq!(word["read_from"], json!({"format": "WORD"}));
    let passage = passage_with(&dir, &word, "Fleet Tracker");
    assert_eq!(passage["place"], "paragraph 4, under “Dispatch”");
    assert_eq!(passage.get("marks"), None);
    let excel = add(&dir, "inventory-servers.xlsx");
    let passage = passage_with(&dir, &excel, "HFX-ERP01");
    assert!(
        passage["place"]
            .as_str()
            .is_some_and(|place| place.starts_with("sheet “Servers”, row")),
        "{passage}"
    );
    // The same file again is the same version, and no one reads it a second time.
    assert_eq!(add(&dir, "process-dispatch.docx"), word);
    let listed = ctl_ok(&dir, &["document", "list"]);
    let documents = listed["documents"].as_array().expect("documents");
    assert_eq!(documents.len(), 3);
    for document in documents {
        assert_eq!(document["from_inbox"], false);
        assert!(document["read_from"].is_object(), "{document}");
    }
    assert_eq!((count(&dir, "sources"), count(&dir, "readings")), (3, 3));
    // Asked to read it again, this reader finds what it found.
    let id = word["source_id"].as_str().expect("id");
    let again = ctl_ok(&dir, &["document", "read-again", id]);
    assert_eq!(again, json!({"document": word, "changed": false}));
    let text = dir.join("notes.md");
    std::fs::write(&text, "a text").expect("text");
    let text = ctl_ok(&dir, &["document", "add", text.to_str().expect("path")]);
    assert_eq!(text.get("read_from"), None);
    let id = text["source_id"].as_str().expect("id");
    assert!(refused(&dir, &["document", "read-again", id]).contains("PDF, Word or Excel"));
}

#[test]
fn q29_a_refused_file_leaves_nothing_and_its_reason_is_said() {
    reader_beside_core();
    let dir = fresh_dir("engine-read-files", "refused");
    let _core = Core::start(&dir);
    for (name, why) in [
        ("contract-password.pdf", "it needs a password"),
        ("contract-password.docx", "it needs a password"),
        ("contract-scan.pdf", "scan"),
        ("notes-macro.docx", "macros"),
        ("stock-old.xlsx", "not"),
    ] {
        let path = w7("refused", name);
        let path = path.to_str().expect("path");
        for way in ["document", "inbox"] {
            let said = refused(&dir, &[way, "add", path]);
            assert!(said.contains(why), "{way} {name}: {said}");
        }
    }
    for table in ["sources", "readings", "passages"] {
        assert_eq!(count(&dir, table), 0, "{table}");
    }
    let inbox = std::fs::read_dir(dir.join("inbox")).expect("inbox");
    assert_eq!(inbox.count(), 0, "nothing refused reached the inbox");
}

/// Only the worker's reader reads what a run asks for, and the run is told where each passage
/// stands; its proof names the original by its hash and does not hold it (ADR-037, 9).
#[test]
fn q29_a_run_reads_a_pdf_from_the_inbox_and_cites_its_page() {
    reader_beside_core();
    let dir = fresh_dir("engine-read-files", "run");
    let _core = Core::start(&dir);
    let original = w7("files", "contract-nordvik-hosting.pdf");
    let path = original.to_str().expect("path");
    assert_eq!(ctl_ok(&dir, &["inbox", "add", path])["outcome"], "ADDED");
    assert_eq!(count(&dir, "sources"), 0, "only looked at until a run asks");
    let script = json!([
        {"tool_calls": [{"name": "inbox.read", "arguments": {"name": "contract-nordvik-hosting.pdf"}}]},
        {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "HFX-APP01 hosts"}}]},
        {"text": "HFX-APP01, on page 1."}
    ]);
    let run = submit(
        &dir,
        &task(json!(["inbox.read", "workspace.search"]), script),
    );
    let done = wait_for_run(&dir, &run, finished);
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let document = ctl_ok(&dir, &["document", "list"])["documents"][0].clone();
    assert_eq!(document["from_inbox"], true);
    assert_eq!(document["read_from"]["format"], "PDF");

    let to = fresh_dir("engine-read-files", "proofs");
    let proof = ctl_ok(&dir, &["run", "export", &run, to.to_str().expect("path")]);
    let folder = Path::new(proof["folder"].as_str().expect("folder")).to_path_buf();
    let sha256 = sha256_of(&original);
    let (mut named, mut placed) = (false, false);
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("proof") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            assert_ne!(sha256_of(&path), sha256, "the original is not in the proof");
            let text = String::from_utf8_lossy(&std::fs::read(&path).expect("file")).into_owned();
            named |= text.contains(&sha256);
            placed |= text.contains("page 1");
        }
    }
    assert!(named, "the proof names the original by its SHA-256");
    assert!(placed, "and where each passage stands");
}

/// Files are read in turns, each waiting on a thread of its own: Core answers meanwhile.
#[test]
fn q30_core_answers_while_a_file_waits_to_be_read() {
    reader_beside_core();
    let dir = fresh_dir("engine-read-files", "waits");
    let _core = Core::start(&dir);
    // As a reading that must have nothing beside it holds it.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("reading.lock"))
        .expect("the lock's file");
    lock.lock().expect("locked");
    std::thread::scope(|scope| {
        let adding = scope.spawn(|| add(&dir, "process-dispatch.docx"));
        let asked = Instant::now();
        while asked.elapsed() < Duration::from_secs(3) {
            let listed = ctl_ok(&dir, &["document", "list"]);
            assert_eq!(listed["documents"], json!([]));
        }
        assert!(!adding.is_finished(), "it waits for its turn");
        lock.unlock().expect("free");
        assert_eq!(adding.join().expect("added")["read_from"]["format"], "WORD");
    });
}

/// A backup copies the original and its reading, and a restored Delego shows and reads again
/// what the first did (ADR-037, 9).
#[test]
fn q29_a_backup_holds_the_original_and_its_reading() {
    reader_beside_core();
    let dir = fresh_dir("engine-read-files", "backup");
    let core = Core::start(&dir);
    let word = add(&dir, "process-dispatch.docx");
    let shown = passage_with(&dir, &word, "Fleet Tracker");
    let backup = ctl_ok(&dir, &["backup", "now"])["backup"].clone();
    assert_eq!(backup["problems"], json!([]), "{backup}");
    let folder = backup["folder"].as_str().expect("folder").to_string();
    let original = sha256_of(&w7("files", "process-dispatch.docx"));
    let copied = Path::new(&folder).join("sources").join(&original[..2]);
    assert_eq!(sha256_of(&copied.join(&original)), original);
    let kept = std::fs::read_dir(Path::new(&folder).join("readings")).expect("readings");
    assert_eq!(kept.count(), 1);
    drop(core);

    let into = fresh_dir("engine-read-files", "restored");
    let restored = common::engine()
        .args(["--role", "restore", "--from", &folder])
        .args(common::dir_args(&into))
        .status()
        .expect("restore");
    assert!(restored.success());
    let _core = Core::start(&into);
    assert_eq!(passage_with(&into, &word, "Fleet Tracker"), shown);
    let id = word["source_id"].as_str().expect("id");
    let again = ctl_ok(&into, &["document", "read-again", id]);
    assert_eq!(again["changed"], false, "{again}");
}
