//! Skills written in Agent Studio, through ctl (M5 T5.13; ux.md §4.4, §5.3): a skill written
//! from a template becomes a version like an imported one (pinned by digest, validated), is
//! enabled only after a trial task of that version passed its check by code (judged with its
//! template's rubric), and an agent the person makes with it runs. Tools come only from the
//! person's choice among the template's. A development build (`dev-approvals`, `dev-fakes`).
#![cfg(windows)]

mod common;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use delego_storage::rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::path::Path;

/// `ctl` with a JSON file holding `body`: exit code and the answer's body.
fn with_file(dir: &Path, args: &[&str], name: &str, body: &Value) -> (Option<i32>, Value) {
    let file = dir.join(format!("{name}.json"));
    std::fs::write(&file, body.to_string()).expect("file");
    let mut all: Vec<&str> = args.to_vec();
    let path = file.to_string_lossy().into_owned();
    all.push(&path);
    let (code, lines, stderr) = ctl(dir, &all);
    let body = lines
        .first()
        .map(|line| line["body"].clone())
        .unwrap_or_else(|| panic!("{args:?}: no answer: {stderr}"));
    (code, body)
}

fn write_body(name: &str, procedure: &str, tools: Value) -> Value {
    json!({
        "template": "delego/evidence-report",
        "name": name,
        "description": "Reports what the suppliers' notes say: prices, dates and what needs attention.",
        "procedure": procedure,
        "tools": tools
    })
}

fn trial_body(digest: &str, script: Value) -> Value {
    json!({
        "digest": digest,
        "goal": "What do the documents say about Q3 revenue? Write an evidence report.",
        "data_class": "INTERNAL",
        "model_script": script
    })
}

/// A model that searches, writes its report at `path` and answers. Each run writes its own path:
/// the same bytes at the same path make no new artifact version, so a run would have no report.
fn report_script(source: &str, path: &str) -> Value {
    let report = json!({
        "title": "Q3 revenue",
        "question": "What do the documents say about Q3 revenue?",
        "summary": "Revenue grew 12% in the third quarter.",
        "findings": [{"claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    json!([
        {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
        {"tool_calls": [{"name": "artifact.write", "arguments": {"path": path, "media_type": "application/json", "content": report.to_string()}}]},
        {"text": "The report is written."}
    ])
}

fn finished(dir: &Path, run: &str) -> Value {
    wait_for_run(dir, run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    })
}

fn pinned(dir: &Path, run: &str) -> Value {
    let db = Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("db");
    let text: String = db
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            params![run],
            |row| row.get(0),
        )
        .expect("run");
    serde_json::from_str(&text).expect("json")
}

#[test]
fn a_written_skill_is_enabled_only_after_its_trial_passed_and_an_agent_uses_it() {
    let dir = fresh_dir("engine-studio", "written");
    let _core = Core::start(&dir);
    let q3 = dir.join("q3.md");
    std::fs::write(
        &q3,
        "# Q3 results\n\nRevenue grew 12% in the third quarter.\n\nCosts rose 4%.",
    )
    .expect("doc");
    let source = ctl_ok(&dir, &["document", "add", q3.to_str().expect("p")])["source_id"]
        .as_str()
        .expect("id")
        .to_string();
    let procedure = "# Supplier notes\n\n1. Search the documents for what the question names.\n2. Write the report with a citation for every claim.";
    let tools = json!(["workspace.search", "source.read", "artifact.write"]);

    // What a written skill may not be.
    for (what, body) in [
        (
            "another template",
            json!({"template": "delego/publish-report", "name": "x", "description": "D.", "procedure": "P.", "tools": ["repository.publish"]}),
        ),
        (
            "a name with spaces",
            write_body("Supplier Notes", procedure, tools.clone()),
        ),
        (
            "a tool outside the template",
            write_body("notes", procedure, json!(["workspace.search", "fake.read"])),
        ),
        ("no tool", write_body("notes", procedure, json!([]))),
        (
            "a tool named twice",
            write_body(
                "notes",
                procedure,
                json!(["workspace.search", "workspace.search"]),
            ),
        ),
        (
            "an empty procedure",
            write_body("notes", " ", tools.clone()),
        ),
    ] {
        let (code, body) = with_file(&dir, &["skill", "write"], "wrong", &body);
        assert_eq!(code, Some(1), "{what}: {body}");
        assert_eq!(body["code"], "invalid_body", "{what}: {body}");
    }

    // Written: a validated version of `local/supplier-notes`, not enabled.
    let (code, written) = with_file(
        &dir,
        &["skill", "write"],
        "write",
        &write_body("supplier-notes", procedure, tools.clone()),
    );
    assert_eq!(code, Some(0), "{written}");
    let skill = &written["skill"];
    assert_eq!(skill["status"], "VALIDATED", "{skill}");
    assert_eq!(skill["skill_id"], "local/supplier-notes");
    assert_eq!(skill["version"], "1.0.0");
    assert_eq!(skill["written"], true);
    assert_eq!(skill["tools"], tools);
    assert_eq!(skill["trial_run"], Value::Null);
    let digest = skill["digest"].as_str().expect("digest").to_string();

    // A folder cannot bring the `local/` namespace.
    let folder = dir.join("import").join("x");
    std::fs::create_dir_all(&folder).expect("folder");
    std::fs::write(
        folder.join("SKILL.md"),
        "---\nname: x\ndescription: X.\n---\n\nDo it.\n",
    )
    .expect("skill");
    std::fs::write(
        folder.join("delego.yaml"),
        "manifest: \"1\"\nid: local/x\nversion: 1.0.0\n",
    )
    .expect("manifest");
    let (code, lines, _) = ctl(&dir, &["skill", "import", folder.to_str().expect("p")]);
    assert_eq!(code, Some(1));
    assert!(
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("local/"),
        "{lines:?}"
    );

    // Not enabled before a trial, nor after one that failed its check.
    let (code, lines, _) = ctl(&dir, &["skill", "enable", &digest]);
    assert_eq!(code, Some(1));
    assert!(
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("trial"),
        "{lines:?}"
    );
    let (code, started) = with_file(
        &dir,
        &["skill", "trial"],
        "trial-1",
        &trial_body(&digest, json!([{"text": "Nothing to report."}])),
    );
    assert_eq!(code, Some(0), "{started}");
    let failing = started["run_id"].as_str().expect("run").to_string();
    finished(&dir, &failing);
    let (code, lines, _) = ctl(&dir, &["skill", "enable", &digest]);
    assert_eq!(code, Some(1), "{lines:?}");
    assert!(
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or("")
            .contains(&failing),
        "{lines:?}"
    );

    // A trial whose report has a field the report's shape does not have (a model added a
    // `date` to its finding in Silviu's try, 25 Nov 2026): the check says so in plain words,
    // and the version is still not enabled.
    let dated = json!({
        "title": "Q3 revenue",
        "question": "What do the documents say about Q3 revenue?",
        "summary": "Revenue grew 12% in the third quarter.",
        "findings": [{"date": "2026-09-30", "claim": "Revenue grew 12% in the third quarter.",
                      "citations": [{"source_id": source, "passage": 1}]}],
        "gaps": []
    });
    let (_, started) = with_file(
        &dir,
        &["skill", "trial"],
        "trial-dated",
        &trial_body(
            &digest,
            json!([
                {"tool_calls": [{"name": "workspace.search", "arguments": {"query": "revenue third quarter"}}]},
                {"tool_calls": [{"name": "artifact.write", "arguments": {"path": "reports/dated.json", "media_type": "application/json", "content": dated.to_string()}}]},
                {"text": "The report is written."}
            ]),
        ),
    );
    let dated_run = started["run_id"].as_str().expect("run").to_string();
    assert_eq!(finished(&dir, &dated_run)["status"], "SUCCEEDED");
    let (code, lines, _) = ctl(&dir, &["run", "check", &dated_run]);
    assert_eq!(code, Some(1), "{lines:?}");
    let checked = &lines[0]["body"];
    assert_eq!(checked["passed"], false, "{checked}");
    assert_eq!(
        checked["problems"],
        json!([
            "rubric: not_a_report",
            "the report's shape: finding 1 has a field the report does not have: date"
        ]),
        "{checked}"
    );
    let (code, _, _) = ctl(&dir, &["skill", "enable", &digest]);
    assert_eq!(
        code,
        Some(1),
        "a trial that failed its check enables nothing"
    );

    // A trial that passes its check: then it is enabled.
    let (_, started) = with_file(
        &dir,
        &["skill", "trial"],
        "trial-2",
        &trial_body(&digest, report_script(&source, "reports/trial.json")),
    );
    let passing = started["run_id"].as_str().expect("run").to_string();
    assert_eq!(finished(&dir, &passing)["status"], "SUCCEEDED");
    assert_eq!(ctl_ok(&dir, &["run", "check", &passing])["passed"], true);
    let trial = pinned(&dir, &passing);
    assert_eq!(trial["skill"]["id"], "local/supplier-notes");
    assert_eq!(trial["skill"]["digest"], digest.as_str());
    assert_eq!(trial["skill"]["rubric"], "delego/evidence-report");
    assert_eq!(
        trial["tools"], tools,
        "the skill's tools, chosen by the person"
    );
    assert_eq!(trial["max_class"], "R2");
    let listed = ctl_ok(&dir, &["skill", "list"]);
    let mine = listed["skills"]
        .as_array()
        .expect("skills")
        .iter()
        .find(|skill| skill["digest"] == digest.as_str())
        .expect("listed")
        .clone();
    assert_eq!(mine["trial_run"], passing.as_str());
    let enabled = ctl_ok(&dir, &["skill", "enable", &digest])["skill"].clone();
    assert_eq!(enabled["status"], "ENABLED", "{enabled}");

    // A new version needs its own trial.
    let (_, again) = with_file(
        &dir,
        &["skill", "write"],
        "write-2",
        &write_body(
            "supplier-notes",
            &format!("{procedure}\n3. Name what is missing."),
            tools.clone(),
        ),
    );
    assert_eq!(again["skill"]["version"], "1.0.1", "{again}");
    let (code, _, _) = ctl(
        &dir,
        &[
            "skill",
            "enable",
            again["skill"]["digest"].as_str().expect("digest"),
        ],
    );
    assert_eq!(code, Some(1), "no trial of 1.0.1 yet");

    // An agent the person makes with it: its tasks follow the enabled version.
    let agent = ctl_ok(
        &dir,
        &[
            "agent",
            "add",
            "Supplier notes",
            "--skill",
            "local/supplier-notes",
        ],
    )["agent"]
        .clone();
    let agent_id = agent["agent_id"].as_str().expect("agent").to_string();
    let run = submit(
        &dir,
        &json!({
            "goal": "What do the documents say about Q3 revenue? Write an evidence report.",
            "acceptance": {},
            "config": {
                "agent": {"id": agent_id},
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 8, "tool_calls": 8, "total_tokens": 100000, "max_output_tokens": 4000, "model_attempts": 1},
                "system": [], "tools": [], "max_class": "",
                "model_script": report_script(&source, "reports/agent.json")
            }
        }),
    );
    assert_eq!(finished(&dir, &run)["status"], "SUCCEEDED");
    let task = pinned(&dir, &run);
    assert_eq!(task["skill"]["id"], "local/supplier-notes");
    assert_eq!(
        task["skill"]["digest"],
        digest.as_str(),
        "the enabled version"
    );
    assert_eq!(ctl_ok(&dir, &["run", "check", &run])["passed"], true);
}
