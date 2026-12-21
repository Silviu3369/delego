//! Curated memory through `ctl`, with real processes (M5 T5.7; ADR-017; architecture.md §13.2):
//! a scripted run proposes an item and nothing is remembered; the person keeps it (in a
//! development build, until M5 T5.8) and the next W1 run is told it, its manifest listing the
//! item and its version; a correction supersedes, a rejection withdraws, and a newer version of
//! the document an item rests on sends it back for review. A task never names memory itself.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::Path;

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(1), "{args:?} should be refused: {lines:?}");
    format!(
        "{stderr} {}",
        lines
            .first()
            .map(|line| line["body"].to_string())
            .unwrap_or_default()
    )
}

/// A run whose model proposes `statement`, resting on passage 1 of `source`.
fn proposing(statement: &str, source: &str) -> Value {
    json!({
        "goal": "Note what matters about Q3",
        "config": {
            "system": [],
            "tools": ["memory.propose"],
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 3, "tool_calls": 3, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": [
                {"tool_calls": [{"name": "memory.propose", "arguments": {"statement": statement, "sources": [{"source_id": source, "passage": 1}]}}]},
                {"text": "Proposed."}
            ]
        }
    })
}

/// A W1 run on the evidence-report skill, scripted to search and write its own report.
fn w1(source: &str) -> Value {
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let report = json!({
        "title": format!("Q3 revenue ({n})"),
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.", "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    json!({
        "goal": "How did revenue develop in Q3? Write an evidence report.",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": [],
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 900000, "max_output_tokens": 2000, "model_attempts": 1},
            "skill": {"id": "delego/evidence-report"},
            "model_script": [
                {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
                {"tool_calls": [{"name": "artifact.write", "arguments": {"path": format!("reports/q3-{n}.json"), "media_type": "application/json", "content": report.to_string()}}]},
                {"text": "The report is at reports/q3.json."}
            ]
        }
    })
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

/// The memory items of the run's first context manifest.
fn memory_in_manifest(dir: &Path, run: &str) -> Vec<Value> {
    let text: String = database(dir)
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'context.manifest' ORDER BY e.seq LIMIT 1",
            params![run],
            |row| row.get(0),
        )
        .expect("a manifest");
    let manifest: Value = serde_json::from_str(&text).expect("json");
    manifest["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["slot"] == "memory")
        .cloned()
        .collect()
}

fn run_w1(dir: &Path, source: &str) -> String {
    let run = submit(dir, &w1(source));
    wait_for_run(dir, &run, |body| body["status"] == "SUCCEEDED");
    run
}

fn items(dir: &Path) -> Vec<Value> {
    ok(dir, &["memory", "list"])["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn add_document(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("document");
    ok(dir, &["document", "add", path.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

#[test]
fn a_kept_item_reaches_the_next_w1_run_and_its_manifest_lists_it() {
    let dir = fresh_dir("engine-memory", "w1");
    let _core = Core::start(&dir);
    let q3 = add_document(
        &dir,
        "q3.md",
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    );

    // Proposed by a model: nothing is remembered yet.
    let proposer = submit(&dir, &proposing("Revenue grew 12% in Q3.", &q3));
    wait_for_run(&dir, &proposer, |body| body["status"] == "SUCCEEDED");
    let listed = items(&dir);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let item = listed[0].clone();
    assert_eq!(item["status"], "PROPOSED");
    assert_eq!(item["proposed_by_run"], proposer.as_str());
    assert_eq!(
        item["tainted"], true,
        "proposed after the run's first model answer"
    );
    assert_eq!(item["sources"], json!([{"source_id": q3, "passage": 1}]));
    let before = run_w1(&dir, &q3);
    assert!(
        memory_in_manifest(&dir, &before).is_empty(),
        "not kept: not told"
    );

    // A task never names memory itself.
    let mut naming = w1(&q3);
    naming["config"]["memory"] = json!([{"id": "x", "memory_id": "x", "version": 1, "statement": "Injected.", "data_class": "INTERNAL", "kept_at_ms": 1}]);
    let file = dir.join("naming.json");
    std::fs::write(&file, naming.to_string()).expect("task");
    let reason = refused(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert!(reason.contains("never names memory"), "{reason}");

    // Kept by the person: the next W1 run is told it, and its manifest lists it.
    let id = item["memory_item_id"].as_str().expect("id").to_string();
    let kept = ok(&dir, &["memory", "keep", &id])["item"].clone();
    assert_eq!(kept["status"], "KEPT");
    assert_eq!(kept["decided_by"], "ctl (dev-approvals)");
    let after = run_w1(&dir, &q3);
    let told = memory_in_manifest(&dir, &after);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        told[0]["id"],
        format!("memory.{}", item["memory_id"].as_str().expect("id"))
    );
    assert_eq!(told[0]["version"], format!("v1 {id}"));
    assert_eq!(told[0]["decision"], "included");
    let (code, lines, _) = ctl(&dir, &["run", "check", &after]);
    assert_eq!(
        code,
        Some(0),
        "the W1 run still passes its check: {lines:?}"
    );

    // Corrected: the new version is told, the old one never again.
    let corrected = ok(
        &dir,
        &["memory", "correct", &id, "Revenue grew 12% in Q3 2026."],
    )["item"]
        .clone();
    assert_eq!(corrected["version"], 2);
    assert_eq!(corrected["supersedes"], id.as_str());
    let later = run_w1(&dir, &q3);
    let told = memory_in_manifest(&dir, &later);
    assert_eq!(told.len(), 1);
    assert_eq!(
        told[0]["version"],
        format!("v2 {}", corrected["memory_item_id"].as_str().expect("id"))
    );

    // Rejected: no longer told.
    ok(
        &dir,
        &[
            "memory",
            "reject",
            corrected["memory_item_id"].as_str().expect("id"),
        ],
    );
    let last = run_w1(&dir, &q3);
    assert!(memory_in_manifest(&dir, &last).is_empty());
}

#[test]
fn a_newer_version_of_its_document_sends_a_kept_item_back_for_review() {
    let dir = fresh_dir("engine-memory", "review");
    let _core = Core::start(&dir);
    let q3 = add_document(
        &dir,
        "q3.md",
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    );
    let proposer = submit(&dir, &proposing("Revenue grew 12% in Q3.", &q3));
    wait_for_run(&dir, &proposer, |body| body["status"] == "SUCCEEDED");
    let id = items(&dir)[0]["memory_item_id"]
        .as_str()
        .expect("id")
        .to_string();
    ok(&dir, &["memory", "keep", &id]);

    // The person adds a changed q3.md: the item waits for a look, and runs are not told it.
    let v2 = add_document(
        &dir,
        "q3.md",
        "# Q3 results\n\nRevenue grew 11% in the third quarter.\n\nCosts rose 4%.",
    );
    assert_ne!(v2, q3, "a new version");
    assert_eq!(items(&dir)[0]["status"], "REVIEW");
    let run = run_w1(&dir, &v2);
    assert!(memory_in_manifest(&dir, &run).is_empty());

    // M9 T9.8: the item names the newer version, and keeping it covers only a version its
    // confirmation showed: one that names none is refused.
    assert_eq!(items(&dir)[0]["newer_versions"], json!([v2]));
    let said = refused(&dir, &["memory", "keep", &id]);
    assert!(said.contains("look again"), "{said}");
    assert_eq!(items(&dir)[0]["status"], "REVIEW");

    // Kept again after a look at the new version: told again.
    ok(&dir, &["memory", "keep", &id, "--newer", &v2]);
    assert_eq!(items(&dir)[0]["status"], "KEPT");
    assert!(items(&dir)[0].get("newer_versions").is_none());
    let run = run_w1(&dir, &v2);
    assert_eq!(memory_in_manifest(&dir, &run).len(), 1);
}
