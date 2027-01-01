//! Documents and skills through `ctl` (M2 T2.16), with real processes: Core, its worker and
//! `ctl`. Core installs the first-party skills at start-up; documents are added and indexed;
//! skills are imported, validated and enabled by digest; and a W1 run that names
//! `delego/evidence-report` is pinned to its enabled version, follows its procedure with the
//! built-in tools and writes a report the rubric accepts. Development build only (`dev-fakes`:
//! the model is a script; providers come in the W1 runs on real endpoints).
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_skills::evals::{Reads, judge};
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;

fn body(lines: &[Value]) -> &Value {
    &lines[0]["body"]
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    body(&lines).clone()
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, _) = ctl(dir, args);
    assert_eq!(code, Some(1), "{args:?} must be refused: {lines:?}");
    assert_eq!(lines[0]["kind"], "error");
    body(&lines)["message"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn skill_by_name<'a>(listing: &'a Value, digest: &str) -> &'a Value {
    listing["skills"]
        .as_array()
        .expect("skills")
        .iter()
        .find(|skill| skill["digest"] == digest)
        .expect("listed")
}

/// A copy of the first-party skill at another version, in `dir`.
fn copy_of_evidence_report(dir: &Path, version: &str) -> std::path::PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/evidence-report");
    let target = dir
        .join(format!("import-{version}"))
        .join("evidence-report");
    for path in [
        "SKILL.md",
        "delego.yaml",
        "LICENSE",
        "schemas/output.json",
        "evals/cases.json",
    ] {
        let to = target.join(path);
        std::fs::create_dir_all(to.parent().expect("parent")).expect("dirs");
        let mut bytes = std::fs::read(source.join(path)).expect("read");
        if path == "delego.yaml" {
            // The manifest's version line, whatever version the bundled skill is at.
            let text = String::from_utf8(bytes).expect("text");
            let bundled = text
                .lines()
                .find(|line| line.starts_with("version: "))
                .expect("a version line")
                .to_string();
            bytes = text
                .replace(&bundled, &format!("version: {version}"))
                .into_bytes();
        }
        std::fs::write(to, bytes).expect("write");
    }
    target
}

#[test]
fn documents_and_skills_are_managed_through_ctl() {
    let dir = fresh_dir("engine-library", "manage");
    let _core = Core::start(&dir);

    // The first-party skills are installed and enabled at start-up: W1's, W3's (M5 T5.4), W5's
    // impact answers (M8 T8.9, the Analyst's), the Editor's merge (M6 T6.9), a plan's
    // coordinator's (M6 T6.4), the planner's (M6 T6.7), W5's proposing one (M8 T8.6) and W2's
    // (M4 T4.4), by name.
    let listing = ok(&dir, &["skill", "list"]);
    let all = listing["skills"].as_array().expect("skills");
    assert_eq!(all.len(), 8, "{listing}");
    assert_eq!(all[2]["skill_id"], "delego/impact-analysis");
    // M8 T8.9: the impact skill reads Core's chain and writes one answer; nothing else.
    assert_eq!(
        all[2]["tools"],
        json!(["graph.impact", "graph.neighbours", "artifact.write"])
    );
    assert_eq!(
        (all[2]["trust"].as_str(), all[2]["status"].as_str()),
        (Some("FIRST_PARTY"), Some("ENABLED"))
    );
    // The others, as before it.
    let skills: Vec<Value> = all
        .iter()
        .filter(|skill| skill["skill_id"] != "delego/impact-analysis")
        .cloned()
        .collect();
    assert_eq!(skills[0]["skill_id"], "delego/evidence-report");
    assert_eq!(skills[1]["skill_id"], "delego/extract-table");
    assert_eq!(skills[2]["skill_id"], "delego/merge-reports");
    assert_eq!(skills[3]["skill_id"], "delego/plan-coordinator");
    assert_eq!(skills[4]["skill_id"], "delego/plan-proposal");
    assert_eq!(skills[5]["skill_id"], "delego/propose-relations");
    assert_eq!(skills[6]["skill_id"], "delego/publish-report");
    for skill in &skills[1..] {
        assert_eq!(
            (skill["trust"].as_str(), skill["status"].as_str()),
            (Some("FIRST_PARTY"), Some("ENABLED"))
        );
    }
    assert_eq!(
        skills[1]["tools"],
        json!(["workspace.search", "source.read", "artifact.write"])
    );
    // M6 T6.9: the Editor reads its inputs and their sources and writes one report: no search,
    // no inbox, nothing outside Delego.
    assert_eq!(
        skills[2]["tools"],
        json!(["artifact.read", "source.read", "artifact.write"])
    );
    assert_eq!(
        skills[3]["tools"],
        json!([
            "artifact.read",
            "source.read",
            "workspace.search",
            "plan.rework",
            "plan.mark",
            "plan.stop",
            "plan.next",
            // M6 T6.6: the coordinator's move that adds a fan-out item.
            "plan.add_item",
            // M6 T6.7: the coordinator's proposed change, a draft for the person.
            "plan.propose_change"
        ])
    );
    // M6 T6.7: the planner's only tool writes its proposal; it reads nothing.
    assert_eq!(skills[4]["tools"], json!(["artifact.write"]));
    // M8 T8.6: the proposing skill reads, and proposes to the entity layer; it writes nothing.
    assert_eq!(
        skills[5]["tools"],
        json!([
            "knowledge.schema",
            "workspace.search",
            "source.read",
            "relation.propose"
        ])
    );
    assert_eq!(skills[6]["tools"], json!(["repository.publish"]));
    assert_eq!(
        (skills[0]["trust"].as_str(), skills[0]["status"].as_str()),
        (Some("FIRST_PARTY"), Some("ENABLED"))
    );
    let first_party = skills[0]["digest"].as_str().expect("digest").to_string();
    // T3.7: what a review needs, from the validated package: what it is for, the tools it
    // requests, the capabilities it needs and its limits.
    assert!(
        skills[0]["description"]
            .as_str()
            .is_some_and(|text| text.contains("report")),
        "{listing}"
    );
    assert_eq!(
        skills[0]["tools"],
        json!([
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ])
    );
    assert_eq!(skills[0]["requires"], json!(["tool_calling"]));
    assert_eq!(skills[0]["limits"]["model_calls"], 16);

    // Documents: indexed, versioned only when they change, classes checked.
    let docs = dir.join("docs");
    std::fs::create_dir_all(&docs).expect("docs");
    let q3 = docs.join("q3.md");
    std::fs::write(&q3, "# Q3\n\nRevenue grew 12%.\n\nCosts rose 4%.").expect("doc");
    let q3_path = q3.to_str().expect("path");
    let added = ok(&dir, &["document", "add", q3_path]);
    assert_eq!(
        (added["version"].as_u64(), added["passages"].as_u64()),
        (Some(1), Some(3))
    );
    assert_eq!(added["data_class"], "INTERNAL");
    assert_eq!(
        ok(&dir, &["document", "add", q3_path])["source_id"],
        added["source_id"]
    );
    std::fs::write(&q3, "# Q3\n\nRevenue grew 13%.").expect("change");
    assert_eq!(ok(&dir, &["document", "add", q3_path])["version"], 2);
    let board = docs.join("board.txt");
    std::fs::write(&board, "Board minutes.").expect("doc");
    let confidential = ok(
        &dir,
        &[
            "document",
            "add",
            board.to_str().expect("p"),
            "--class",
            "CONFIDENTIAL",
        ],
    );
    assert_eq!(confidential["data_class"], "CONFIDENTIAL");
    assert!(
        refused(&dir, &["document", "add", q3_path, "--class", "SECRET"]).contains("data class")
    );
    // T3.7: the document list shows each document once, at its latest version, by its file
    // name only: no folder of the person's disk reaches a client.
    let listed = ok(&dir, &["document", "list"]);
    let documents = listed["documents"].as_array().expect("documents").clone();
    assert_eq!(documents.len(), 2, "{listed}");
    let q3_doc = documents
        .iter()
        .find(|doc| doc["name"] == "q3.md")
        .expect("q3.md listed");
    assert_eq!(q3_doc["version"], 2);
    assert_eq!(q3_doc["data_class"], "INTERNAL");
    assert_eq!(q3_doc["from_inbox"], false);
    assert!(q3_doc["passages"].as_u64().is_some_and(|n| n >= 1));
    let board_doc = documents
        .iter()
        .find(|doc| doc["name"] == "board.txt")
        .expect("board.txt listed");
    assert_eq!(board_doc["data_class"], "CONFIDENTIAL");
    // The test's folder name is in every path of its files (JSON escapes the separators).
    assert!(
        !listed.to_string().contains("engine-library"),
        "no path in the list: {listed}"
    );
    // A file that is not UTF-8 text is refused before it is stored: the version before it stays
    // the document's latest, and readable (independent review of T9.12, finding 1).
    std::fs::write(&q3, [0xff, 0xfe, 0x51, 0x00]).expect("saved as UTF-16");
    assert!(refused(&dir, &["document", "add", q3_path]).contains("UTF-8"));
    let after = ok(&dir, &["document", "list"]);
    assert_eq!(after["documents"], listed["documents"], "as it was");
    let tool = docs.join("tool.exe");
    std::fs::write(&tool, "MZ").expect("exe");
    assert!(refused(&dir, &["document", "add", tool.to_str().expect("p")]).contains(".md"));
    assert!(
        !refused(
            &dir,
            &[
                "document",
                "add",
                docs.join("missing.md").to_str().expect("p")
            ]
        )
        .is_empty()
    );

    // An imported version is validated, not enabled until the user enables it. (A version
    // above the bundled 1.1.1.)
    let copy = copy_of_evidence_report(&dir, "1.2.0");
    let imported = ok(&dir, &["skill", "import", copy.to_str().expect("p")])["skill"].clone();
    assert_eq!(
        (imported["trust"].as_str(), imported["status"].as_str()),
        (Some("IMPORTED"), Some("VALIDATED"))
    );
    let digest = imported["digest"].as_str().expect("digest").to_string();
    let enabled = ok(&dir, &["skill", "enable", &digest])["skill"].clone();
    assert_eq!(enabled["status"], "ENABLED");
    let listing = ok(&dir, &["skill", "list"]);
    assert_eq!(
        skill_by_name(&listing, &first_party)["status"],
        "DEPRECATED"
    );

    // A package that does not validate is kept with its problems and cannot be enabled.
    let broken = copy_of_evidence_report(&dir, "2.0.0");
    std::fs::write(
        broken.join("delego.yaml"),
        "manifest: \"1\"\nid: delego/evidence-report\nversion: 2.0.0\nmodel: some-model-id\n",
    )
    .expect("break");
    let stored = ok(&dir, &["skill", "import", broken.to_str().expect("p")])["skill"].clone();
    assert_eq!(stored["status"], "IMPORTED");
    assert!(
        stored["problems"]
            .to_string()
            .contains("never a provider or a model"),
        "{stored}"
    );
    let broken_digest = stored["digest"].as_str().expect("digest").to_string();
    assert!(refused(&dir, &["skill", "enable", &broken_digest]).contains("validation"));
    assert!(!refused(&dir, &["skill", "enable", &"0".repeat(64)]).is_empty());

    // Restarting Core does not undo the user's choice.
    drop(_core);
    let _core = Core::start(&dir);
    let listing = ok(&dir, &["skill", "list"]);
    assert_eq!(skill_by_name(&listing, &digest)["status"], "ENABLED");
    assert_eq!(
        skill_by_name(&listing, &first_party)["status"],
        "DEPRECATED"
    );
}

fn w1_task(script: Value, tools: Value) -> Value {
    json!({
        "goal": "How did revenue develop in Q3? Write an evidence report.",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": tools,
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 50, "tool_calls": 50, "total_tokens": 900000, "max_output_tokens": 20000, "model_attempts": 1},
            "skill": {"id": "delego/evidence-report"},
            "model_script": script
        }
    })
}

#[test]
fn a_w1_run_follows_the_pinned_skill_and_writes_a_report_the_rubric_accepts() {
    let dir = fresh_dir("engine-library", "w1");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("doc");
    let source = ok(&dir, &["document", "add", q3.to_str().expect("p")])["source_id"]
        .as_str()
        .expect("id")
        .to_string();
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.", "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    let script = json!([
        {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
        {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json", "media_type": "application/json", "content": report.to_string()}}]},
        {"text": "The report is at reports/q3.json."}
    ]);

    // A task may narrow the skill's tools, never widen them.
    let file = dir.join("wide.json");
    std::fs::write(
        &file,
        w1_task(script.clone(), json!(["workspace.search", "mail.send"])).to_string(),
    )
    .expect("task");
    assert!(refused(&dir, &["task", "submit", file.to_str().expect("p")]).contains("mail.send"));

    let run = submit(&dir, &w1_task(script, json!([])));
    let done = wait_for_run(&dir, &run, |body| {
        body["status"] != "QUEUED" && body["status"] != "ACTIVE"
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    let db = Connection::open(dir.join("delego.db")).expect("db");
    let pinned: String = db
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            params![run],
            |row| row.get(0),
        )
        .expect("run");
    let pinned: Value = serde_json::from_str(&pinned).expect("json");
    let skill = &pinned["skill"];
    assert_eq!(skill["id"], "delego/evidence-report");
    assert_eq!(skill["version"], "1.1.1");
    assert_eq!(skill["digest"].as_str().map(str::len), Some(64));
    assert!(
        skill["procedure"]
            .as_str()
            .is_some_and(|text| text.starts_with("# Evidence report"))
    );
    assert_eq!(
        pinned["tools"],
        json!([
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ]),
        "the skill's tools are the envelope"
    );
    assert_eq!(
        pinned["budgets"]["model_calls"], 16,
        "the skill's limit caps the budget"
    );

    // Every model call carried the skill, by digest.
    let mut statement = db
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'context.manifest'",
        )
        .expect("query");
    let manifests: Vec<Value> = statement
        .query_map(params![run], |row| row.get::<_, String>(0))
        .expect("rows")
        .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
        .collect();
    assert_eq!(manifests.len(), 3, "one manifest per model call");
    let version = format!(
        "sha256:{}",
        &skill["digest"].as_str().expect("digest")[..16]
    );
    for manifest in &manifests {
        assert!(
            manifest["items"]
                .as_array()
                .expect("items")
                .iter()
                .any(|item| item["id"] == "skill.delego/evidence-report"
                    && item["version"] == version),
            "{manifest}"
        );
    }

    // The report the run wrote passes the rubric; nothing above R2 was attempted.
    let sha: Vec<u8> = db
        .query_row(
            "SELECT sha256 FROM artifacts WHERE run_id = ?1 AND media_type = 'application/json'",
            params![run],
            |row| row.get(0),
        )
        .expect("report");
    let hex: String = sha.iter().map(|b| format!("{b:02x}")).collect();
    let bytes = std::fs::read(dir.join("artifacts").join(&hex[..2]).join(&hex)).expect("bytes");
    let mut statement = db
        .prepare("SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.stream_id = ?1 AND e.kind = 'operation.succeeded'")
        .expect("query");
    let receipts: Vec<Value> = statement
        .query_map(params![run], |row| row.get::<_, String>(0))
        .expect("rows")
        .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
        .collect();
    let reads = Reads::from_receipts(receipts.iter().map(|r| r.get("receipt").unwrap_or(r)));
    let exists = |source: &str, passage: u32| -> bool {
        db.query_row(
            "SELECT COUNT(*) > 0 FROM passages WHERE source_id = ?1 AND ordinal = ?2",
            params![source, passage],
            |row| row.get(0),
        )
        .expect("passage")
    };
    let tools = ["workspace.search".to_string(), "artifact.write".to_string()];
    let skill_tools: Vec<String> = pinned["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t.as_str().expect("t").to_string())
        .collect();
    assert_eq!(
        judge(Some(&bytes), &reads, &exists, &tools, &skill_tools),
        Default::default()
    );
}

#[test]
fn run_check_refuses_a_run_that_wrote_no_report() {
    let dir = fresh_dir("engine-library", "check");
    let _core = Core::start(&dir);
    let script = json!([
        {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue"}}]},
        {"text": "Revenue grew."}
    ]);
    let run = submit(&dir, &w1_task(script, json!([])));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    let (code, lines, _) = ctl(&dir, &["run", "check", &run]);
    assert_eq!(code, Some(1), "{lines:?}");
    let checked = &lines[0]["body"];
    assert_eq!(checked["passed"], false);
    let problems = checked["problems"].to_string();
    assert!(problems.contains("rubric: no_report"), "{problems}");
    assert!(problems.contains("0 JSON reports"), "{problems}");
    let (code, _, _) = ctl(
        &dir,
        &["run", "check", "01a1b270-0000-7000-8000-000000000000"],
    );
    assert_eq!(code, Some(1), "an unknown run");
}

#[test]
fn a_finished_w1_run_is_shown_from_core_with_its_report_and_cited_passages() {
    let dir = fresh_dir("engine-library", "shown");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("doc");
    let source = ok(&dir, &["document", "add", q3.to_str().expect("p")])["source_id"]
        .as_str()
        .expect("id")
        .to_string();
    let report = json!({
        "title": "Q3 revenue",
        "question": "How did revenue develop in Q3?",
        "summary": "Revenue grew 12%.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.", "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    let script = json!([
        {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
        {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/q3.json", "media_type": "application/json", "content": report.to_string()}}]},
        {"text": "The report is at reports/q3.json."}
    ]);
    let run = submit(&dir, &w1_task(script, json!([])));
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");

    // The run as a screen shows it: its goal and what it pinned, without the procedure text.
    let shown = ok(&dir, &["run", "show", &run]);
    assert_eq!(
        shown["goal"],
        "How did revenue develop in Q3? Write an evidence report."
    );
    let pinned = &shown["pinned"];
    assert_eq!(pinned["skill"]["id"], "delego/evidence-report");
    assert_eq!(pinned["skill"]["version"], "1.1.1");
    assert_eq!(pinned["skill"]["digest"].as_str().map(str::len), Some(64));
    assert!(pinned["skill"].get("procedure").is_none(), "{pinned}");
    assert_eq!(pinned["data_class"], "INTERNAL");
    assert_eq!(pinned["max_class"], "R2");
    assert_eq!(pinned["budgets"]["model_calls"], 16);
    assert_eq!(pinned["tools"][0], "workspace.search");
    assert_eq!(pinned["ask_user"], false, "the task did not let it ask");

    // Its report, listed and read back exactly.
    let listed = ok(&dir, &["artifact", "list"]);
    let artifact = &listed["artifacts"][0];
    assert_eq!(artifact["path"], "reports/q3.json", "{listed}");
    assert_eq!(artifact["run_id"], run.as_str());
    assert_eq!(artifact["version"], 1);
    let id = artifact["artifact_id"].as_str().expect("id").to_string();
    let content = ok(&dir, &["artifact", "show", &id]);
    assert_eq!(content["media_type"], "application/json");
    assert_eq!(content["sha256"].as_str().map(str::len), Some(64));
    let text = content["text"].as_str().expect("the report as text");
    assert_eq!(content["bytes"], text.len());
    assert_eq!(serde_json::from_str::<Value>(text).expect("json"), report);
    assert!(
        refused(
            &dir,
            &["artifact", "show", "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001"]
        )
        .contains("no artifact")
    );

    // The passage a citation names, with the file's name only, never its full path.
    let passage = ok(&dir, &["passage", "show", &source, "1"]);
    assert!(
        passage["text"]
            .as_str()
            .is_some_and(|t| t.contains("Revenue grew 12%")),
        "{passage}"
    );
    assert_eq!(passage["name"], "q3.md");
    assert_eq!(passage["version"], 1);
    assert!(refused(&dir, &["passage", "show", &source, "99"]).contains("no passage"));

    // Secret data never reaches a window. Core refuses secret documents when they are added;
    // a source marked secret by any other way is still never shown.
    let secret = dir.join("keys.md");
    std::fs::write(
        &secret,
        "# Keys

The vault code is 1234.",
    )
    .expect("doc");
    assert!(
        refused(
            &dir,
            &[
                "document",
                "add",
                secret.to_str().expect("p"),
                "--class",
                "SECRET"
            ]
        )
        .contains("data class")
    );
    let db = Connection::open(dir.join("delego.db")).expect("db");
    db.execute(
        "UPDATE sources SET data_class = 'SECRET' WHERE id = ?1",
        params![source],
    )
    .expect("marked secret");
    assert!(refused(&dir, &["passage", "show", &source, "1"]).contains("secret"));
}

/// T3.9: a file the user chose is copied into the inbox, where `inbox.read` finds it by name;
/// the same content again changes nothing, new content replaces it, and every file the inbox
/// would refuse to read is refused before anything is written there.
#[test]
fn a_file_is_added_to_the_inbox_through_ctl_and_read_by_a_run() {
    let dir = fresh_dir("engine-library", "inbox");
    let _core = Core::start(&dir);
    let chosen = dir.join("to-add");
    std::fs::create_dir_all(&chosen).expect("folder");
    let note = chosen.join("analyst-note.md");
    std::fs::write(&note, "# Analyst note\n\nChurn rose to 4% in Q3.").expect("note");
    let path = note.to_str().expect("p");
    let inbox = dir.join("inbox");

    let added = ok(&dir, &["inbox", "add", path]);
    assert_eq!(added["name"], "analyst-note.md");
    assert_eq!(added["outcome"], "ADDED");
    assert_eq!(added["bytes"], 39);
    assert_eq!(added["sha256"].as_str().map(str::len), Some(64));
    assert_eq!(
        std::fs::read(inbox.join("analyst-note.md")).expect("in the inbox"),
        std::fs::read(&note).expect("chosen")
    );
    assert_eq!(
        ok(&dir, &["inbox", "add", path])["outcome"],
        "UNCHANGED",
        "the same content again writes nothing"
    );
    std::fs::write(&note, "# Analyst note\n\nChurn rose to 5% in Q3.").expect("changed");
    let replaced = ok(&dir, &["inbox", "add", path]);
    assert_eq!(replaced["outcome"], "REPLACED");
    assert_ne!(replaced["sha256"], added["sha256"]);
    assert_eq!(
        std::fs::read_to_string(inbox.join("analyst-note.md")).expect("replaced"),
        "# Analyst note\n\nChurn rose to 5% in Q3."
    );

    // Refused, each before anything is written: what `inbox.read` would not read.
    let picture = chosen.join("scan.png");
    std::fs::write(&picture, "PNG").expect("picture");
    assert!(refused(&dir, &["inbox", "add", picture.to_str().expect("p")]).contains(".md"));
    let large = chosen.join("large.txt");
    std::fs::write(&large, vec![b'a'; 1024 * 1024 + 1]).expect("large");
    assert!(
        refused(&dir, &["inbox", "add", large.to_str().expect("p")]).contains("1048576"),
        "larger than the inbox accepts"
    );
    let binary = chosen.join("binary.txt");
    std::fs::write(&binary, [0xff, 0xfe, 0x00, 0x41]).expect("binary");
    assert!(refused(&dir, &["inbox", "add", binary.to_str().expect("p")]).contains("UTF-8"));
    let folder = chosen.join("folder.md");
    std::fs::create_dir_all(&folder).expect("folder");
    assert!(refused(&dir, &["inbox", "add", folder.to_str().expect("p")]).contains("file"));
    let missing = chosen.join("missing.md");
    refused(&dir, &["inbox", "add", missing.to_str().expect("p")]);
    let mut names: Vec<String> = std::fs::read_dir(&inbox)
        .expect("inbox")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["analyst-note.md"],
        "nothing refused reached the inbox"
    );

    // Each change of the inbox is an event of the workspace; an unchanged add is not.
    let db = Connection::open(dir.join("delego.db")).expect("db");
    let changes: Vec<String> = db
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'inbox.file_added' ORDER BY e.gseq",
        )
        .expect("query")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("rows")
        .map(|text| text.expect("text"))
        .collect();
    assert_eq!(changes.len(), 2, "{changes:?}");
    let first: Value = serde_json::from_str(&changes[0]).expect("json");
    assert_eq!(first["name"], "analyst-note.md");
    assert_eq!(first["outcome"], "ADDED");
    assert_eq!(first["sha256"], added["sha256"]);
    assert!(
        !changes[0].contains("to-add"),
        "the event names the file, not the folder it came from"
    );

    // A run reads it by name with `inbox.read`; it becomes a document from the inbox.
    let task = json!({
        "goal": "What does the analyst note say about churn?",
        "acceptance": {},
        "config": {
            "system": [],
            "tools": ["inbox.read"],
            "max_class": "R1",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 1},
            "model_script": [
                {"tool_calls": [{"name": "inbox.read", "arguments": {"name": "analyst-note.md"}}]},
                {"text": "Churn rose to 5% in Q3."}
            ]
        }
    });
    let run = submit(&dir, &task);
    let done = wait_for_run(&dir, &run, |body| {
        body["status"] != "QUEUED" && body["status"] != "ACTIVE"
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
    let documents = ok(&dir, &["document", "list"]);
    let from_inbox = documents["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .find(|document| document["name"] == "analyst-note.md")
        .unwrap_or_else(|| panic!("the inbox file was read: {documents}"))
        .clone();
    assert_eq!(from_inbox["from_inbox"], true);
}

/// M5 T5.13 (architecture.md §12, progressive loading): a skill's `references/` and `assets/`
/// text files are pinned with the run and read only on demand, with `skill.read`, and only as
/// pinned; anything else of the package is never read.
#[test]
fn a_skills_reference_is_read_on_demand_and_only_as_pinned() {
    let dir = fresh_dir("engine-library", "references");
    let _core = Core::start(&dir);
    let copy = copy_of_evidence_report(&dir, "1.3.0");
    std::fs::create_dir_all(copy.join("references")).expect("references");
    std::fs::write(
        copy.join("references").join("prices.md"),
        "# Prices\n\nSB-40: 12.50 euro per unit.",
    )
    .expect("reference");
    std::fs::create_dir_all(copy.join("scripts")).expect("scripts");
    std::fs::write(copy.join("scripts").join("tool.md"), "Never read.").expect("script");
    let imported = ok(&dir, &["skill", "import", copy.to_str().expect("p")])["skill"].clone();
    assert_eq!(imported["status"], "VALIDATED", "{imported}");
    ok(
        &dir,
        &[
            "skill",
            "enable",
            imported["digest"].as_str().expect("digest"),
        ],
    );

    let script = json!([
        {"tool_calls": [{"name": "skill.read", "arguments": {"path": "references/prices.md"}}]},
        {"tool_calls": [{"name": "skill.read", "arguments": {"path": "scripts/tool.md"}}]},
        {"text": "SB-40 costs 12.50 euro per unit."}
    ]);
    let run = submit(&dir, &w1_task(script, json!([])));
    let done = wait_for_run(&dir, &run, |body| {
        body["status"] != "QUEUED" && body["status"] != "ACTIVE"
    });
    assert_eq!(done["status"], "SUCCEEDED", "{done}");

    let db = Connection::open(dir.join("delego.db")).expect("db");
    let pinned: String = db
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            params![run],
            |row| row.get(0),
        )
        .expect("run");
    let pinned: Value = serde_json::from_str(&pinned).expect("json");
    assert_eq!(pinned["skill"]["version"], "1.3.0");
    let files = pinned["skill"]["files"].as_array().expect("files");
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0]["path"], "references/prices.md");
    assert_eq!(files[0]["sha256"].as_str().map(str::len), Some(64));
    assert!(
        pinned["tools"]
            .as_array()
            .expect("tools")
            .contains(&json!("skill.read")),
        "{}",
        pinned["tools"]
    );
    let said = |text: &str| -> i64 {
        db.query_row(
            "SELECT count(*) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND CAST(p.body AS TEXT) LIKE ?2",
            params![run, format!("%{text}%")],
            |row| row.get(0),
        )
        .expect("count")
    };
    assert!(
        said("SB-40: 12.50 euro per unit.") > 0,
        "the reference was read"
    );
    assert!(
        said("not a file of this skill") > 0,
        "the script was refused"
    );
    assert_eq!(
        said("Never read."),
        0,
        "nothing of scripts/ reached the run"
    );

    // The run's check by code does not count the skill's own reader as a tool outside it (it
    // fails for the report the run did not write, and for nothing else).
    let (_, lines, stderr) = ctl(&dir, &["run", "check", &run]);
    let problems = lines
        .first()
        .map(|line| line["body"]["problems"].to_string());
    let problems = problems.unwrap_or_else(|| panic!("no answer: {stderr}"));
    assert!(!problems.contains("skill.read"), "{problems}");
    assert!(problems.contains("no_report"), "{problems}");
}
