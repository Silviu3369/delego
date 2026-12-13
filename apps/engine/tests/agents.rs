//! Agent definitions through `ctl` (M5 T5.3): the first-party agents installed by Core, a
//! person's agent narrowing its skill, versions, retiring, and a task that names an agent.
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit};
use delego_models::adapters::FAMILIES;
use serde_json::{Value, json};
use std::path::Path;

fn answered(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// The refusal's code and message.
fn refused(dir: &Path, args: &[&str]) -> (String, String) {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(
        code,
        Some(1),
        "{args:?} should be refused: {stderr} {lines:?}"
    );
    (
        lines[0]["body"]["code"].as_str().unwrap_or("").to_string(),
        lines[0]["body"]["message"]
            .as_str()
            .unwrap_or("")
            .to_string(),
    )
}

fn agent<'a>(listing: &'a Value, id: &str) -> &'a Value {
    listing["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .find(|agent| agent["agent_id"] == id)
        .unwrap_or_else(|| panic!("no agent {id} in {listing}"))
}

fn tool_ids(agent: &Value) -> Vec<String> {
    agent["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["tool_id"].as_str().expect("id").to_string())
        .collect()
}

/// A task of `agent` with a model script, so no provider is needed.
fn task_of(agent: &str, tools: &[&str], budgets: Value) -> Value {
    json!({
        "goal": "How did revenue develop in Q3?",
        "config": {
            "system": [],
            "tools": tools,
            "max_class": "R2",
            "data_class": "INTERNAL",
            "budgets": budgets,
            "agent": {"id": agent},
            "model_script": [{"text": "Nothing to report."}]
        }
    })
}

fn generous() -> Value {
    json!({"model_calls": 50, "tool_calls": 50, "total_tokens": 900000, "max_output_tokens": 9000, "model_attempts": 5})
}

#[test]
fn the_first_party_agents_come_with_core_and_their_authority_is_derived() {
    let dir = fresh_dir("agents", "first-party");
    let _core = Core::start(&dir);
    let listing = answered(&dir, &["agent", "list"]);
    let investigator = agent(&listing, "delego/investigator");
    assert_eq!(investigator["name"], "Investigator");
    assert_eq!(investigator["version"], 1);
    assert_eq!(investigator["first_party"], true);
    assert_eq!(investigator["skill_id"], "delego/evidence-report");
    assert_eq!(investigator["model"], Value::Null, "no model name in code");
    assert_eq!(investigator["narrowed"], false);
    assert_eq!(
        tool_ids(investigator),
        [
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ]
    );
    assert_eq!(investigator["max_class"], "R2");
    assert_eq!(investigator["limits"]["model_calls"], 16);
    let courier = agent(&listing, "delego/courier");
    assert_eq!(tool_ids(courier), ["repository.publish"]);
    assert_eq!(courier["tools"][0]["class"], "R3");
    assert_eq!(courier["tools"][0]["egress"], true);
    assert_eq!(courier["max_class"], "R3");
    // W3 (M5 T5.4): Collator follows the table skill, which only reads and writes in Delego.
    let collator = agent(&listing, "delego/collator");
    assert_eq!(collator["skill_id"], "delego/extract-table");
    assert_eq!(
        tool_ids(collator),
        ["workspace.search", "source.read", "artifact.write"]
    );
    assert_eq!(collator["max_class"], "R2");
    assert_eq!(collator["model"], Value::Null, "no model name in code");
}

#[test]
fn a_persons_agent_only_narrows_its_skill() {
    let dir = fresh_dir("agents", "narrow");
    let _core = Core::start(&dir);
    let added = answered(
        &dir,
        &[
            "agent",
            "add",
            "Reader",
            "--skill",
            "delego/evidence-report",
            "--role",
            "Reads only",
            "--tools",
            "workspace.search,source.read",
        ],
    )["agent"]
        .clone();
    assert_eq!(added["version"], 1);
    assert_eq!(added["first_party"], false);
    assert_eq!(added["narrowed"], true);
    assert_eq!(tool_ids(&added), ["workspace.search", "source.read"]);
    assert_eq!(added["max_class"], "R1");
    assert_eq!(
        added["limits"]["model_calls"], 16,
        "the skill's limits by default"
    );

    // A tool the skill does not request cannot be added, nor limits above the skill's.
    let (code, message) = refused(
        &dir,
        &[
            "agent",
            "add",
            "Wider",
            "--skill",
            "delego/evidence-report",
            "--tools",
            "workspace.search,repository.publish",
        ],
    );
    assert_eq!(code, "invalid_body");
    assert!(message.contains("repository.publish"), "{message}");
    let (code, message) = refused(
        &dir,
        &[
            "agent",
            "add",
            "Greedy",
            "--skill",
            "delego/evidence-report",
            "--model-calls",
            "99",
            "--tool-calls",
            "24",
            "--total-tokens",
            "400000",
            "--max-output-tokens",
            "8000",
            "--model-attempts",
            "2",
        ],
    );
    assert_eq!(code, "invalid_body");
    assert!(message.contains("model_calls"), "{message}");
    let (code, _) = refused(&dir, &["agent", "add", "Lost", "--skill", "delego/nothing"]);
    assert_eq!(code, "invalid_body");
    let names: Vec<String> = answered(&dir, &["agent", "list"])["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .map(|agent| agent["name"].as_str().expect("name").to_string())
        .collect();
    assert_eq!(
        names,
        [
            // M8 T8.9: the first-party agents of W5.
            "Analyst",
            "Cartographer",
            "Collator",
            "Coordinator",
            "Courier",
            // M6 T6.9: the first-party merging agent.
            "Editor",
            "Investigator",
            // M6 T6.7: the first-party planning agent.
            "Planner",
            "Reader"
        ],
        "nothing else was added"
    );
}

#[test]
fn a_task_names_an_agent_and_its_run_pins_that_version() {
    let dir = fresh_dir("agents", "pin");
    let _core = Core::start(&dir);
    let reader = answered(
        &dir,
        &[
            "agent",
            "add",
            "Reader",
            "--skill",
            "delego/evidence-report",
            "--tools",
            "workspace.search,source.read",
            "--model-calls",
            "6",
            "--tool-calls",
            "8",
            "--total-tokens",
            "100000",
            "--max-output-tokens",
            "4000",
            "--model-attempts",
            "2",
        ],
    )["agent"]["agent_id"]
        .as_str()
        .expect("id")
        .to_string();

    // The agent's skill, its narrowed tools and its limits; the task's higher limits are capped.
    let first = submit(&dir, &task_of(&reader, &[], generous()));
    let pinned = answered(&dir, &["run", "show", &first])["pinned"].clone();
    assert_eq!(pinned["agent"]["id"], reader.as_str());
    assert_eq!(pinned["agent"]["version"], 1);
    assert_eq!(pinned["agent"]["name"], "Reader");
    assert_eq!(pinned["skill"]["id"], "delego/evidence-report");
    assert_eq!(pinned["tools"], json!(["workspace.search", "source.read"]));
    assert_eq!(pinned["budgets"]["model_calls"], 6);
    assert_eq!(pinned["budgets"]["total_tokens"], 100000);
    assert_eq!(
        pinned["max_class"], "R1",
        "the task's R2, capped at the highest class of the agent's tools"
    );

    // A tool the agent narrowed away, or another skill, is refused.
    let (code, message) = refused_task(&dir, &task_of(&reader, &["inbox.read"], generous()));
    assert_eq!(code, "invalid_body");
    assert!(message.contains("inbox.read"), "{message}");
    let mut other_skill = task_of(&reader, &[], generous());
    other_skill["config"]["skill"] = json!({"id": "delego/publish-report"});
    let (code, _) = refused_task(&dir, &other_skill);
    assert_eq!(code, "invalid_body");

    // A change is a new version: the next run pins it, the first keeps its own.
    let updated = answered(&dir, &["agent", "update", &reader, "--all-tools"])["agent"].clone();
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["narrowed"], false);
    let second = submit(&dir, &task_of(&reader, &[], generous()));
    let pinned_second = answered(&dir, &["run", "show", &second])["pinned"].clone();
    assert_eq!(pinned_second["agent"]["version"], 2);
    assert_eq!(pinned_second["max_class"], "R2", "artifact.write is R2");
    assert_eq!(
        pinned_second["tools"],
        json!([
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ])
    );
    assert_eq!(
        answered(&dir, &["run", "show", &first])["pinned"]["agent"]["version"],
        1
    );

    // Retired: no new task follows it; its runs still name it.
    let retired = answered(&dir, &["agent", "retire", &reader]);
    assert_eq!(retired["name"], "Reader");
    let (code, _) = refused_task(&dir, &task_of(&reader, &[], generous()));
    assert_eq!(code, "not_found");
    assert_eq!(
        answered(&dir, &["run", "show", &second])["pinned"]["agent"]["name"],
        "Reader"
    );
    assert!(
        answered(&dir, &["agent", "list"])["agents"]
            .as_array()
            .expect("agents")
            .iter()
            .all(|agent| agent["agent_id"] != reader.as_str())
    );
}

#[test]
fn an_agents_default_model_is_used_unless_the_task_chooses_another() {
    let dir = fresh_dir("agents", "model");
    let _core = Core::start(&dir);
    for provider in ["local", "other"] {
        answered(
            &dir,
            &[
                "provider",
                "add",
                provider,
                "--protocol",
                FAMILIES[0],
                "--base-url",
                "http://127.0.0.1:9/v1",
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        answered(&dir, &["model", "enable", provider, "small-model"]);
    }
    let (code, _) = refused(
        &dir,
        &[
            "agent",
            "update",
            "delego/investigator",
            "--provider",
            "nowhere",
            "--model",
            "small-model",
        ],
    );
    assert_eq!(code, "not_found", "a default model must be enabled");
    let updated = answered(
        &dir,
        &[
            "agent",
            "update",
            "delego/investigator",
            "--provider",
            "local",
            "--model",
            "small-model",
        ],
    )["agent"]
        .clone();
    assert_eq!(updated["version"], 2);
    assert_eq!(updated["first_party"], true);
    assert_eq!(updated["model"]["provider_id"], "local");

    // The agent's default model is pinned for a task that chose none; the model was never
    // qualified, so the pin is refused, naming that model.
    let mut task = task_of("delego/investigator", &[], generous());
    task["config"]
        .as_object_mut()
        .expect("config")
        .remove("model_script");
    let brief = |task: &Value| {
        let file = dir.join("brief.json");
        std::fs::write(&file, task.to_string()).expect("task file");
        let (_, lines, _) = ctl(&dir, &["task", "brief", file.to_str().expect("path")]);
        lines[0]["body"].to_string()
    };
    let without = brief(&task);
    assert!(without.contains("local"), "{without}");
    task["config"]["model"] = json!({"provider": "other", "model": "small-model"});
    let chosen = brief(&task);
    assert!(chosen.contains("other"), "the task's choice: {chosen}");
    assert!(!chosen.contains("`local`"), "{chosen}");

    // Restarting Core does not overwrite the person's version of a first-party agent.
    drop(_core);
    let _again = Core::start(&dir);
    let listing = answered(&dir, &["agent", "list"]);
    assert_eq!(agent(&listing, "delego/investigator")["version"], 2);
}

/// A task Core refuses: its code and message.
fn refused_task(dir: &Path, task: &Value) -> (String, String) {
    let file = dir.join("refused-task.json");
    std::fs::write(&file, task.to_string()).expect("task file");
    refused(dir, &["task", "submit", file.to_str().expect("path")])
}
