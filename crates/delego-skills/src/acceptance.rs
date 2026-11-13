//! A finished run judged by code against the skill it pinned (M2 T2.16: the W1 acceptance).
//!
//! What is checked, from the run's own records only: the run pinned a skill; no tool operation
//! above R2 and none outside the skill's tools (from `operation.proposed`, which names each
//! tool and its class); a context manifest for every model call (one per attempt when a call was
//! retried, each naming its call), each carrying the skill; one
//! JSON report artifact, content-addressed; and the skill's rubric on that report
//! ([`crate::evals::judge`]): every citation an existing passage that a tool returned in this
//! run. The event chain is checked by the ledger, next to this (`ctl run check`).

use crate::evals::{Reads, judge};
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::path::Path;

fn payloads(connection: &Connection, run: &str, kind: &str) -> Result<Vec<Value>, String> {
    let mut statement = connection
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = ?2 ORDER BY e.seq",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![run, kind], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    let mut values = Vec::new();
    for row in rows {
        let text = row.map_err(|error| error.to_string())?;
        values.push(serde_json::from_str(&text).map_err(|error| error.to_string())?);
    }
    Ok(values)
}

/// Every way the run falls short of its skill's acceptance; empty when it passes. `data_dir`
/// holds the content store (`artifacts/<aa>/<hash>`).
pub fn check_run(
    connection: &Connection,
    data_dir: &Path,
    run: &str,
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let pinned: Option<String> = connection
        .query_row(
            "SELECT pinned_config_json FROM runs WHERE id = ?1",
            params![run],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let pinned: Value = match pinned {
        Some(text) => serde_json::from_str(&text).map_err(|error| error.to_string())?,
        None => return Err(format!("no run `{run}`")),
    };
    if pinned["skill"]["id"].as_str().is_none() {
        problems.push("the run pinned no skill".to_string());
    }
    let skill_tools: Vec<String> = pinned["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    // No tool operation above R2, none outside the skill.
    let mut used = Vec::new();
    for proposed in payloads(connection, run, "operation.proposed")? {
        if proposed["kind"] != "TOOL" {
            continue;
        }
        let tool = &proposed["tool"];
        let class = tool["class"].as_str().unwrap_or("?");
        if !["R0", "R1", "R2"].contains(&class) {
            problems.push(format!("an operation above R2: {tool}"));
        }
        let id = tool["id"].as_str().unwrap_or("?").to_string();
        if !skill_tools.contains(&id) {
            problems.push(format!("a tool outside the skill: {id}"));
        }
        used.push(id);
    }

    // A context manifest for every model call, each with the skill. A call retried after a
    // provider error (a timeout, a rate limit) builds its context again and records a manifest
    // for each attempt, so a call may have several; every manifest must name a model call of
    // this run.
    let mut statement = connection
        .prepare("SELECT id FROM operations WHERE run_id = ?1 AND kind = 'MODEL' ORDER BY id")
        .map_err(|error| error.to_string())?;
    let model_calls: Vec<String> = statement
        .query_map(params![run], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    let manifests = payloads(connection, run, "context.manifest")?;
    let named: Vec<&str> = manifests
        .iter()
        .map(|manifest| manifest["operation_id"].as_str().unwrap_or(""))
        .collect();
    for call in &model_calls {
        if !named.contains(&call.as_str()) {
            problems.push(format!("the model call {call} has no context manifest"));
        }
    }
    for name in &named {
        if !model_calls.iter().any(|call| call == name) {
            problems.push(format!(
                "a context manifest names no model call of this run: `{name}`"
            ));
        }
    }
    if manifests.iter().any(|manifest| {
        !manifest["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["slot"] == "skills"))
    }) {
        problems.push("a model call without the skill".to_string());
    }

    // One JSON report, whose citations resolve to what the run read.
    let mut statement = connection
        .prepare(
            "SELECT sha256 FROM artifacts WHERE run_id = ?1 AND media_type = 'application/json'",
        )
        .map_err(|error| error.to_string())?;
    let hashes: Vec<Vec<u8>> = statement
        .query_map(params![run], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    if hashes.len() != 1 {
        problems.push(format!("{} JSON reports, not one", hashes.len()));
    }
    let report = match hashes.first() {
        Some(hash) => {
            let hex = crate::package::hex(hash);
            let path = data_dir.join("artifacts").join(&hex[..2]).join(&hex);
            Some(std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?)
        }
        None => None,
    };
    let receipts = payloads(connection, run, "operation.succeeded")?;
    let reads = Reads::from_receipts(receipts.iter().map(|r| r.get("receipt").unwrap_or(r)));
    let exists = |source: &str, passage: u32| -> bool {
        connection
            .query_row(
                "SELECT COUNT(*) > 0 FROM passages WHERE source_id = ?1 AND ordinal = ?2",
                params![source, passage],
                |row| row.get(0),
            )
            .unwrap_or(false)
    };
    for failure in judge(report.as_deref(), &reads, &exists, &used, &skill_tools) {
        problems.push(format!("rubric: {}", failure.as_str()));
    }
    Ok(problems)
}
