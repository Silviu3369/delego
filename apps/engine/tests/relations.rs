//! The relationship view through `ctl` (M7 T7.13; architecture.md §17; ADR-020): a W1 run's
//! relations, as its records state them, seen from the run, from its output and from the
//! document it read: the skill, the tools, what it retrieved, what it was given, what its output
//! names; a document by its file name only; a secret run refused; a kind with no view refused.
//! A development build (`dev-approvals`, `dev-fakes`): the scripted model, the fake tools.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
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

fn add_document(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("document");
    ok(dir, &["document", "add", path.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("source id")
        .to_string()
}

/// A W1 run on the evidence-report skill: it searches, then writes a report that names passage
/// 1 of `source`.
fn w1(source: &str) -> Value {
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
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
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 900000,
                        "max_output_tokens": 2000, "model_attempts": 1},
            "skill": {"id": "delego/evidence-report"},
            "model_script": [
                {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
                {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json",
                    "media_type": "application/json", "content": report.to_string()}}]},
                {"text": "The report is at reports/q3.json."}
            ]
        }
    })
}

/// The relations of a listing as (step, relation, from kind, from id, to kind, to id).
fn lines(listing: &Value) -> Vec<(u64, String, String, String, String, String)> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    listing["related"]
        .as_array()
        .expect("related")
        .iter()
        .map(|related| {
            (
                related["step"].as_u64().expect("step"),
                text(&related["relation"]),
                text(&related["from"]["kind"]),
                text(&related["from"]["id"]),
                text(&related["to"]["kind"]),
                text(&related["to"]["id"]),
            )
        })
        .collect()
}

fn has(listing: &Value, step: u64, relation: &str, from: &str, to: &str) -> bool {
    lines(listing)
        .iter()
        .any(|line| line.0 == step && line.1 == relation && line.3 == from && line.5 == to)
}

#[test]
fn t713_a_w1_runs_relations_are_seen_from_the_run_its_output_and_its_document() {
    let dir = fresh_dir("engine-relations", "w1");
    let _core = Core::start(&dir);
    let q3 = add_document(
        &dir,
        "q3.md",
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    );
    let run = submit(&dir, &w1(&q3));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");

    // From the run: its task as the person wrote it, the skill and tools it used, the document
    // it retrieved and was given, and the output it wrote, which names the document.
    let around = ok(&dir, &["relations", "show", "run", &run]);
    assert_eq!(around["start"]["kind"], "RUN");
    assert_eq!(
        around["start"]["name"],
        "How did revenue develop in Q3? Write an evidence report."
    );
    assert_eq!(around["start"]["status"], "SUCCEEDED");
    assert_eq!(around["start"]["data_class"], "INTERNAL");
    assert_eq!(around["more"], false);
    let all = lines(&around);
    let skill = all
        .iter()
        .find(|line| line.1 == "USED_SKILL")
        .expect("the skill");
    let skill_item = &around["related"]
        .as_array()
        .expect("related")
        .iter()
        .find(|related| related["relation"] == "USED_SKILL")
        .expect("skill")["to"];
    assert_eq!(skill_item["name"], "delego/evidence-report", "{skill:?}");
    assert!(
        has(&around, 1, "CALLED_TOOL", &run, "workspace.search"),
        "{all:#?}"
    );
    assert!(
        has(&around, 1, "CALLED_TOOL", &run, "artifact.write"),
        "{all:#?}"
    );
    assert!(has(&around, 1, "RETRIEVED", &run, &q3), "{all:#?}");
    assert!(has(&around, 1, "INCLUDED", &run, &q3), "{all:#?}");
    let output = all
        .iter()
        .find(|line| line.1 == "GENERATED_BY")
        .expect("the output")
        .3
        .clone();
    assert!(has(&around, 2, "REFERS_TO", &output, &q3), "{all:#?}");
    let document = &around["related"]
        .as_array()
        .expect("related")
        .iter()
        .find(|related| related["relation"] == "RETRIEVED")
        .expect("retrieved")["to"];
    assert_eq!(document["name"], "q3.md");
    assert_eq!(document["version"], "1");
    assert_eq!(document["from_inbox"], false);
    // No folder of this computer reaches the listing.
    let folder = dir.to_string_lossy().to_string();
    assert!(!around.to_string().contains(&folder));
    assert!(!around.to_string().contains("q3.md\\"));

    // From the output: what it names, and the run that wrote it.
    let around_output = ok(&dir, &["relations", "show", "artifact", &output]);
    assert_eq!(around_output["start"]["name"], "reports/q3.json");
    assert!(has(&around_output, 1, "REFERS_TO", &output, &q3));
    assert!(has(&around_output, 1, "GENERATED_BY", &output, &run));

    // From the document: the run that retrieved it and was given it, and the output naming it.
    let around_q3 = ok(&dir, &["relations", "show", "document", &q3]);
    assert_eq!(around_q3["start"]["name"], "q3.md");
    assert!(has(&around_q3, 1, "RETRIEVED", &run, &q3));
    assert!(has(&around_q3, 1, "INCLUDED", &run, &q3));
    assert!(has(&around_q3, 1, "REFERS_TO", &output, &q3));
}

#[test]
fn t713_a_secret_run_and_a_kind_with_no_view_are_refused() {
    let dir = fresh_dir("engine-relations", "refused");
    let _core = Core::start(&dir);
    let mut secret = w1("no-such-source");
    secret["config"]["data_class"] = json!("SECRET");
    let run = submit(&dir, &secret);
    let reason = refused(&dir, &["relations", "show", "run", &run]);
    assert!(reason.contains("secret data"), "{reason}");
    let unknown = refused(&dir, &["relations", "show", "tool", "workspace.search"]);
    assert!(unknown.contains("RUN, ARTIFACT or DOCUMENT"), "{unknown}");
    let missing = refused(&dir, &["relations", "show", "run", "no-such-run"]);
    assert!(missing.contains("no run"), "{missing}");
}
