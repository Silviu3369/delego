//! A finished run judged by code against the skill it pinned (M2 T2.16: the W1 acceptance;
//! M4 T4.4: the W2 acceptance of [`PUBLISH_SKILL`], in [`check_publication`]; M5 T5.4: the W3
//! acceptance of [`crate::evals::TABLE_SKILL`], the same checks with the table's rubric).
//!
//! What is checked for W1, from the run's own records only: the run pinned a skill; no tool operation
//! above R2 and none outside the skill's tools (from `operation.proposed`, which names each
//! tool and its class); a context manifest for every model call (one per attempt when a call was
//! retried, each naming its call), each carrying the skill; one
//! JSON report artifact, content-addressed; and the skill's rubric on that report
//! ([`crate::evals::judge`]): every citation an existing passage that a tool returned in this
//! run, or (M5 T5.12) an address a tool's answer in this run held, as written there. The event
//! chain is checked by the ledger, next to this (`ctl run check`).

use crate::evals::{
    Failure, IMPACT_SKILL, ImpactRecord, PLAN_SKILL, PROPOSE_SKILL, Reads, RecordedName,
    RecordedRelation, TABLE_SKILL, judge_impact, judge_output, judge_proposals, shape_problem,
};
use delego_domain::DataClass;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The W2 skill: it publishes the artifact version handed over to its run (M4 T4.4).
pub const PUBLISH_SKILL: &str = "delego/publish-report";
/// The tool W2 publishes with.
const PUBLISH_TOOL: &str = "repository.publish";
/// A plan's coordinator (M6 T6.4): it writes no output of its own, so it is checked only for
/// what any run is (its tools, their classes, its context manifests); its moves are checked by
/// the ledger when they are made.
pub const COORDINATOR_SKILL: &str = "delego/plan-coordinator";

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

/// The receipts of the run's tool operations: what its tools answered. A model call's receipt
/// holds what the model wrote, its tool calls' arguments included, so it is never evidence of
/// what the run read (M5 T5.12: an address the model wrote is not an address a tool returned).
fn tool_receipts(connection: &Connection, run: &str) -> Result<Vec<Value>, String> {
    let mut statement = connection
        .prepare("SELECT id FROM operations WHERE run_id = ?1 AND kind = 'TOOL'")
        .map_err(|error| error.to_string())?;
    let tools: std::collections::BTreeSet<String> = statement
        .query_map(params![run], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    Ok(payloads(connection, run, "operation.succeeded")?
        .into_iter()
        .filter(|payload| {
            payload["operation_id"]
                .as_str()
                .is_some_and(|operation| tools.contains(operation))
        })
        .collect())
}

/// The SHA-256 of each JSON artifact version the run's `artifact.write` calls recorded, each
/// once, from their receipts. A write that found the same bytes already stored keeps that
/// version, written by another run (M6 T6.2: a plan run again writes what the last one wrote),
/// so the artifacts' own `run_id` would miss it; the run's receipts never do.
fn json_written(connection: &Connection, run: &str) -> Result<Vec<Vec<u8>>, String> {
    let mut writes = std::collections::BTreeSet::new();
    for proposed in payloads(connection, run, "operation.proposed")? {
        if proposed["kind"] == "TOOL"
            && proposed["tool"]["id"] == "artifact.write"
            && let Some(operation) = proposed["operation_id"].as_str()
        {
            writes.insert(operation.to_string());
        }
    }
    let mut ids = Vec::new();
    for payload in payloads(connection, run, "operation.succeeded")? {
        let of_a_write = payload["operation_id"]
            .as_str()
            .is_some_and(|operation| writes.contains(operation));
        let receipt = payload.get("receipt").unwrap_or(&payload);
        if let (true, Some(id)) = (of_a_write, receipt["artifact_id"].as_str())
            && !ids.iter().any(|known: &String| known == id)
        {
            ids.push(id.to_string());
        }
    }
    let mut hashes = Vec::new();
    for id in ids {
        let found: Option<Vec<u8>> = connection
            .query_row(
                "SELECT sha256 FROM artifacts WHERE id = ?1 AND media_type = 'application/json'",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        hashes.extend(found);
    }
    Ok(hashes)
}

/// What the entity layer records now, as run `run` may read it: its workspace, at most its data
/// class. This crate does not depend on the ledger, which holds those rules (architecture.md
/// §6); `delego_tools::builtin::RecordedGraph` reads it through the same functions the run's
/// graph tools do (M9 T9.1).
pub trait EntityLayer {
    /// Whether the run knows entity `id` by more than proposals, so that a chain of impact may
    /// start from it.
    fn known(&self, connection: &Connection, run: &str, id: &str) -> Result<bool, String>;

    /// Every entity's name the run may see.
    fn names(&self, connection: &Connection, run: &str) -> Result<Vec<RecordedName>, String>;
}

/// The ledger as [`judge_impact`] reads it for one run.
pub struct RunRecord<'a> {
    pub connection: &'a Connection,
    pub run: &'a str,
    pub layer: &'a dyn EntityLayer,
}

impl ImpactRecord for RunRecord<'_> {
    fn relation(&self, id: &str) -> Result<Option<RecordedRelation>, String> {
        recorded_relation(self.connection, self.run, id)
    }

    fn known(&self, id: &str) -> Result<bool, String> {
        self.layer.known(self.connection, self.run, id)
    }

    fn names(&self) -> Result<Vec<RecordedName>, String> {
        self.layer.names(self.connection, self.run)
    }
}

/// Every way the run falls short of its skill's acceptance; empty when it passes. `data_dir`
/// holds the content store (`artifacts/<aa>/<hash>`); `layer` reads the entity layer for an
/// impact run.
///
/// The result is computed each time it is asked for, under the rules of this build and from the
/// ledger as it is now: an old run is judged as a new one would be (Silviu, 18 Dec 2026, M9
/// T9.1). The run's events are never changed by it.
pub fn check_run(
    connection: &Connection,
    data_dir: &Path,
    run: &str,
    layer: &dyn EntityLayer,
) -> Result<Vec<String>, String> {
    // One read transaction: what a check compares is one instant's, as a graph tool's answer is.
    let snapshot = connection
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    let connection: &Connection = &snapshot;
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
    if pinned["skill"]["id"] == PUBLISH_SKILL {
        problems.extend(check_publication(connection, run, &pinned, &skill_tools)?);
        problems.extend(manifest_problems(connection, run)?);
        return Ok(problems);
    }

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

    problems.extend(manifest_problems(connection, run)?);
    if pinned["skill"]["id"] == COORDINATOR_SKILL {
        return Ok(problems);
    }
    // A skill written in Agent Studio is judged by its template's rubric (M5 T5.13), which Core
    // pinned; any other by its own.
    let rubric = pinned["skill"]["rubric"]
        .as_str()
        .or_else(|| pinned["skill"]["id"].as_str())
        .unwrap_or("");
    // M8 T8.6: a proposing run writes no output; its rubric judges its calls of the proposing
    // tool, each recorded or refused by the ledger.
    if rubric == PROPOSE_SKILL {
        let calls = proposal_calls(connection, run)?;
        let unsaid = documents_left_unsaid(connection, run)?;
        for failure in judge_proposals(&calls, &unsaid, &used, &skill_tools) {
            problems.push(format!("rubric: {}", failure.as_str()));
        }
        for document in unsaid {
            problems.push(format!("nothing was said of the document {document}"));
        }
        return Ok(problems);
    }
    // M8 T8.8: an impact answer is judged against the chain Core computed for the run and the
    // relations as the ledger records them.
    if rubric == IMPACT_SKILL {
        problems.extend(impact_problems(
            connection,
            data_dir,
            run,
            &used,
            &skill_tools,
            layer,
        )?);
        return Ok(problems);
    }
    // M6 T6.9: the inputs a plan step was given, as exact versions, for a merge's rubric.
    let inputs: Vec<String> = pinned["plan"]["inputs"]
        .as_array()
        .map(|inputs| {
            inputs
                .iter()
                .filter_map(|input| input["artifact_id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    problems.extend(output_problems(
        connection,
        data_dir,
        run,
        rubric,
        &used,
        &skill_tools,
        &inputs,
    )?);
    Ok(problems)
}

/// The length of an id Core gives, a UUID as text (`delego_domain::ids`).
const ID_CHARS: usize = 36;

/// The tool a proposing run proposes through (M8 T8.6).
const PROPOSE_TOOL: &str = "relation.propose";
/// The tool an impact run reads Core's chain through (M8 T8.8).
const IMPACT_TOOL: &str = "graph.impact";

/// The answers of the run's `graph.impact` calls that succeeded, in the order they were
/// recorded: the chains Core computed for the run.
pub fn impact_receipts(connection: &Connection, run: &str) -> Result<Vec<Value>, String> {
    let mut impact_calls = std::collections::BTreeSet::new();
    for proposed in payloads(connection, run, "operation.proposed")? {
        if proposed["kind"] == "TOOL"
            && proposed["tool"]["id"] == IMPACT_TOOL
            && let Some(operation) = proposed["operation_id"].as_str()
        {
            impact_calls.insert(operation.to_string());
        }
    }
    Ok(tool_receipts(connection, run)?
        .into_iter()
        .filter(|payload| {
            payload["operation_id"]
                .as_str()
                .is_some_and(|operation| impact_calls.contains(operation))
        })
        .map(|payload| payload.get("receipt").cloned().unwrap_or(payload))
        .collect())
}

/// Relation version `id` as the ledger records it, for an impact answer's check: its tier, and
/// whether it is a current relation of the workspace of run `run`.
pub fn recorded_relation(
    connection: &Connection,
    run: &str,
    id: &str,
) -> Result<Option<RecordedRelation>, String> {
    connection
        .query_row(
            "SELECT r.tier, r.status = 'CURRENT' AND r.workspace_id = t.workspace_id
             FROM entity_relations r, runs u JOIN tasks t ON t.id = u.task_id
             WHERE r.id = ?1 AND u.id = ?2",
            params![id, run],
            |row| {
                Ok(RecordedRelation {
                    tier: row.get(0)?,
                    current_in_workspace: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(|error| error.to_string())
}

/// Who added an item of a plan's own list, as the ledger records it (`ITEMS_OF_THE_PLAN` in
/// `delego-ledger`, where no step may take this key): any other item a coordinator's model added.
/// This crate does not depend on the ledger; a unit test of `apps/engine/src/first_party.rs`
/// keeps the two equal (independent review of T8.9, note 4).
pub const ITEMS_OF_THE_PLAN: &str = "plan";

/// What stands between the goal and an item in [`question_of`]: no name runs across it, since a
/// name is matched as words and none holds a full stop between spaces (independent review of
/// T8.9, note 3).
const BETWEEN_GOAL_AND_ITEM: &str = "\n.\n";

/// The question an impact answer must start from (M8 T8.9): the task's `goal` and, for a run of
/// an item of a fan-out from the plan's own list, that item's text, which reaches the run only as
/// data. Both come from the plan version the person approved in the native confirmation,
/// whoever first wrote them: a version a model proposed shows its goals and items as that
/// model's words (`goal_by`, `items_by`; independent review of T8.9, finding 2), as the goal
/// already could before T8.9. An item a coordinator added while the plan ran was never
/// approved, and is left out; so is an item of a sync, which names a repository's document
/// (M9 T9.8). Either way the answer must equal the chain Core computed.
pub fn question_of(goal: &str, pinned: &Value) -> String {
    let item = &pinned["plan"]["item"];
    match (item["added_by"].as_str(), item["text"].as_str()) {
        (Some(ITEMS_OF_THE_PLAN), Some(text)) => format!("{goal}{BETWEEN_GOAL_AND_ITEM}{text}"),
        _ => goal.to_string(),
    }
}

/// The question run `run` answers, as Core recorded it: its task's goal, with its plan item's
/// text when [`question_of`] takes it.
fn run_question(connection: &Connection, run: &str) -> Result<String, String> {
    let (goal, pinned) = task_of(connection, run)?;
    Ok(question_of(&goal, &pinned))
}

/// The goal of run `run`'s task, and what Core pinned for the run.
fn task_of(connection: &Connection, run: &str) -> Result<(String, Value), String> {
    let (goal, pinned): (String, String) = connection
        .query_row(
            "SELECT t.goal, u.pinned_config_json FROM runs u JOIN tasks t ON t.id = u.task_id
             WHERE u.id = ?1",
            params![run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| error.to_string())?;
    let pinned: Value = serde_json::from_str(&pinned).map_err(|error| error.to_string())?;
    Ok((goal, pinned))
}

/// M8 T8.8: an impact run's one JSON answer, judged by [`judge_impact`] against the run's
/// `graph.impact` answers and the ledger's relations.
fn impact_problems(
    connection: &Connection,
    data_dir: &Path,
    run: &str,
    used: &[String],
    skill_tools: &[String],
    layer: &dyn EntityLayer,
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let hashes = json_written(connection, run)?;
    if hashes.len() != 1 {
        problems.push(format!("{} JSON impact answers, not one", hashes.len()));
    }
    let answer = match hashes.first() {
        Some(hash) => {
            let hex = crate::package::hex(hash);
            let path = data_dir.join("artifacts").join(&hex[..2]).join(&hex);
            Some(std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?)
        }
        None => None,
    };
    let computed = impact_receipts(connection, run)?;
    let question = run_question(connection, run)?;
    let record = RunRecord {
        connection,
        run,
        layer,
    };
    let failures = judge_impact(
        answer.as_deref(),
        &question,
        &computed,
        &record,
        used,
        skill_tools,
    )?;
    for failure in &failures {
        problems.push(format!("rubric: {}", failure.as_str()));
    }
    if failures.contains(&Failure::NotAnImpactAnswer)
        && let Some(why) = answer
            .as_deref()
            .and_then(|bytes| shape_problem(IMPACT_SKILL, bytes))
    {
        problems.push(format!("the impact answer's shape: {why}"));
    }
    Ok(problems)
}

/// The run's calls of `relation.propose` that became operations, in the order proposed: each
/// `true` when it succeeded (the ledger recorded it), else `false` (refused, denied or never
/// answered).
pub fn proposal_calls(connection: &Connection, run: &str) -> Result<Vec<bool>, String> {
    let mut calls = Vec::new();
    for proposed in payloads(connection, run, "operation.proposed")? {
        if proposed["kind"] != "TOOL" || proposed["tool"]["id"] != PROPOSE_TOOL {
            continue;
        }
        let operation = proposed["operation_id"].as_str().unwrap_or_default();
        let status: Option<String> = connection
            .query_row(
                "SELECT status FROM operations WHERE id = ?1 AND run_id = ?2",
                params![operation, run],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        calls.push(status.as_deref() == Some("SUCCEEDED"));
    }
    Ok(calls)
}

/// The documents run `run` was given, by their source ids, and said nothing of (M9 T9.12,
/// independent review, finding 2): each document version of its workspace that its task's goal or
/// its plan item names, on which no entity, relation or merge it proposed rests, and which it did
/// not say states no relation. Whoever wrote the item, the run was given that document. What it
/// said of a newer version of the document counts: a run reads only the newest one. Each is its
/// id, with why the run may have been unable to read it: for the person, never for a model.
///
/// Its limits: a document named only by its path, or by an id written another way than Delego
/// writes it, is not looked for; and one the goal names only to leave it out counts as given.
pub fn documents_left_unsaid(connection: &Connection, run: &str) -> Result<Vec<String>, String> {
    let (goal, pinned) = task_of(connection, run)?;
    let item = pinned["plan"]["item"]["text"].as_str().unwrap_or("");
    let run_class = pinned["data_class"].as_str().and_then(DataClass::parse);
    let mut statement = connection
        .prepare(
            "WITH given AS (
               SELECT * FROM sources WHERE id = ?1 AND workspace_id = (
                 SELECT t.workspace_id FROM runs u JOIN tasks t ON t.id = u.task_id
                 WHERE u.id = ?2)),
             read_as AS (
               SELECT v.id FROM sources v JOIN given g
                 ON v.workspace_id = g.workspace_id AND v.origin = g.origin
               WHERE v.version >= g.version)
             SELECT EXISTS (SELECT 1 FROM entity_names
                            WHERE source_id IN read_as AND proposed_by_run = ?2)
                 OR EXISTS (SELECT 1 FROM entity_relation_sources s
                            JOIN entity_relations r ON r.id = s.relation_version
                            WHERE s.source_id IN read_as AND r.proposed_by_run = ?2)
                 OR EXISTS (SELECT 1 FROM merge_proposal_sources s
                            JOIN merge_proposals m ON m.id = s.proposal_id
                            WHERE s.source_id IN read_as AND m.proposed_by_run = ?2)
                 OR EXISTS (SELECT 1 FROM no_relations_found
                            WHERE source_id IN read_as AND run_id = ?2),
               EXISTS (SELECT 1 FROM document_removals gone
                       WHERE gone.workspace_id = g.workspace_id AND gone.origin = g.origin
                         AND gone.returned_at IS NULL),
               (SELECT v.data_class FROM sources v
                WHERE v.id IN read_as AND v.version > g.version
                ORDER BY v.version DESC LIMIT 1)
             FROM given g",
        )
        .map_err(|error| error.to_string())?;
    let mut unsaid = Vec::new();
    for id in ids_named(&goal).union(&ids_named(item)) {
        let found: Option<(bool, bool, Option<String>)> = statement
            .query_row(params![id, run], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((false, removed, newest)) = found else {
            continue;
        };
        let readable = |class: &str| DataClass::parse(class) <= run_class;
        unsaid.push(match newest.as_deref() {
            _ if removed => format!("`{id}`: it was removed from its source since"),
            None => format!("`{id}`"),
            Some(class) if readable(class) => format!("`{id}`, or of its newer version"),
            Some(_) => {
                format!("`{id}`: it has a newer version since, of a class this task may not read")
            }
        });
    }
    Ok(unsaid)
}

/// The words of `text` that may be ids: letters, digits and `-`, the length of one.
fn ids_named(text: &str) -> std::collections::BTreeSet<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .filter(|word| word.len() == ID_CHARS)
        .collect()
}

/// A context manifest for every model call, each with the skill. A call retried after a
/// provider error (a timeout, a rate limit) builds its context again and records a manifest for
/// each attempt, so a call may have several; every manifest must name a model call of this run.
fn manifest_problems(connection: &Connection, run: &str) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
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
    Ok(problems)
}

/// W1 and W3: one JSON output (a report, a table), judged by its skill's rubric: every citation
/// resolves to what the run read.
fn output_problems(
    connection: &Connection,
    data_dir: &Path,
    run: &str,
    skill_id: &str,
    used: &[String],
    skill_tools: &[String],
    inputs: &[String],
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let hashes = json_written(connection, run)?;
    if hashes.len() != 1 {
        problems.push(format!(
            "{} JSON {}s, not one",
            hashes.len(),
            output_noun(skill_id)
        ));
    }
    let report = match hashes.first() {
        Some(hash) => {
            let hex = crate::package::hex(hash);
            let path = data_dir.join("artifacts").join(&hex[..2]).join(&hex);
            Some(std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?)
        }
        None => None,
    };
    let receipts = tool_receipts(connection, run)?;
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
    let failures = judge_output(
        skill_id,
        report.as_deref(),
        &reads,
        &exists,
        used,
        skill_tools,
        inputs,
    );
    for failure in &failures {
        problems.push(format!("rubric: {}", failure.as_str()));
    }
    // M5 T5.13: what broke the shape, in plain words, next to the rubric's word for it.
    let shape_refused = failures.contains(&Failure::NotAReport)
        || failures.contains(&Failure::NotATable)
        || failures.contains(&Failure::NotAPlan);
    if shape_refused
        && let Some(why) = report
            .as_deref()
            .and_then(|bytes| shape_problem(skill_id, bytes))
    {
        problems.push(format!("the {}'s shape: {why}", output_noun(skill_id)));
    }
    Ok(problems)
}

/// What a skill's one JSON output is called in a problem's words.
fn output_noun(skill_id: &str) -> &'static str {
    if skill_id == TABLE_SKILL {
        "table"
    } else if skill_id == PLAN_SKILL {
        "plan"
    } else {
        "report"
    }
}

/// The one artifact version Core handed the run to publish, as its id and SHA-256: a task's
/// hand-over (M4 T4.4), or a plan step's one input, pinned as its exact version (M6 T6.9;
/// Silviu, 6 Dec 2026). None, several, or one without a whole hash: the run was handed nothing
/// it may publish.
fn handed_version(pinned: &Value) -> Result<(String, String), String> {
    let mut given: Vec<&Value> = Vec::new();
    if !pinned["handover"].is_null() {
        given.push(&pinned["handover"]);
    }
    if let Some(inputs) = pinned["plan"]["inputs"].as_array() {
        given.extend(inputs);
    }
    let [version] = given.as_slice() else {
        return Err(format!(
            "the run was handed {} artifact versions, not one",
            given.len()
        ));
    };
    match (
        version["artifact_id"].as_str(),
        version["sha256"].as_str().filter(|hash| hash.len() == 64),
    ) {
        (Some(artifact), Some(sha256)) => Ok((artifact.to_string(), sha256.to_string())),
        _ => Err("the run was handed no whole artifact version".to_string()),
    }
}

/// W2 (M4 T4.4): exactly one publication, of exactly the handed-over version (its receipt, in
/// the run's events, names that artifact and its hash, at a path Delego derived), and no other
/// effect outside Delego: no other tool operation above R2 succeeded or was left unknown, and
/// none outside the skill was proposed. Since M6 T6.9 the version may be a plan step's one
/// input ([`handed_version`]).
fn check_publication(
    connection: &Connection,
    run: &str,
    pinned: &Value,
    skill_tools: &[String],
) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    let (artifact, sha256) = match handed_version(pinned) {
        Ok(version) => version,
        Err(problem) => {
            problems.push(problem);
            return Ok(problems);
        }
    };
    let (artifact, sha256) = (artifact.as_str(), sha256.as_str());

    // What each tool operation was, from `operation.proposed`.
    let mut tools = BTreeMap::new();
    for proposed in payloads(connection, run, "operation.proposed")? {
        if proposed["kind"] != "TOOL" {
            continue;
        }
        let id = proposed["tool"]["id"].as_str().unwrap_or("?").to_string();
        if !skill_tools.contains(&id) {
            problems.push(format!("a tool outside the skill: {id}"));
        }
        let class = proposed["tool"]["class"]
            .as_str()
            .unwrap_or("?")
            .to_string();
        let operation = proposed["operation_id"].as_str().unwrap_or("").to_string();
        tools.insert(operation, (id, class));
    }

    // Effects outside Delego, done or possibly done.
    let mut statement = connection
        .prepare(
            "SELECT id, status FROM operations WHERE run_id = ?1 AND kind = 'TOOL'
             AND status IN ('SUCCEEDED', 'UNKNOWN', 'DISPATCHING') ORDER BY created_at",
        )
        .map_err(|error| error.to_string())?;
    let rows: Vec<(String, String)> = statement
        .query_map(params![run], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    let mut publications = Vec::new();
    for (operation, status) in rows {
        let (tool, class) = tools
            .get(&operation)
            .cloned()
            .unwrap_or_else(|| ("?".to_string(), "?".to_string()));
        if ["R0", "R1", "R2"].contains(&class.as_str()) {
            continue;
        }
        if tool == PUBLISH_TOOL && status == "SUCCEEDED" {
            publications.push(operation);
        } else {
            problems.push(format!(
                "another effect outside Delego: {tool} ({class}), {status}"
            ));
        }
    }
    if publications.len() != 1 {
        problems.push(format!("{} publications, not one", publications.len()));
    }

    // Its receipt, from the run's events: the handed-over artifact and its exact bytes.
    let receipts = payloads(connection, run, "operation.succeeded")?;
    for operation in &publications {
        let receipt = receipts
            .iter()
            .find(|payload| payload["operation_id"] == operation.as_str())
            .map(|payload| payload.get("receipt").unwrap_or(payload));
        let Some(receipt) = receipt else {
            problems.push(format!(
                "the publication {operation} has no receipt in the run's events"
            ));
            continue;
        };
        if receipt["artifact_id"] != artifact {
            problems.push(format!(
                "published another artifact than the handed-over `{artifact}`: {}",
                receipt["artifact_id"]
            ));
        }
        if receipt["artifact_sha256"] != sha256 {
            problems.push(format!(
                "the published bytes are not the handed-over version (SHA-256 {}…)",
                &sha256[..16]
            ));
        }
        if !receipt["path"]
            .as_str()
            .is_some_and(|path| path.starts_with("delego/"))
        {
            problems.push(format!("the publication's path: {}", receipt["path"]));
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::{handed_version, ids_named, question_of};
    use serde_json::json;

    /// M8 T8.9: an impact run's question is its task's goal and, for an item of a fan-out from
    /// the plan's own list, the item's text: the person's words, in the plan they approved. An
    /// item a coordinator added is its model's text and is never the question.
    #[test]
    fn an_impact_question_is_the_goal_and_an_item_of_the_plans_own_list() {
        let goal = "Answer the impact question this run's item asks.";
        let item = |added_by: &str| {
            json!({"plan": {"step": "ask", "item": {
                "n": 2, "text": "If server HFX-APP01 fails, what is affected?", "added_by": added_by
            }}})
        };
        let asked = question_of(goal, &item("plan"));
        assert!(asked.starts_with(goal) && asked.ends_with("what is affected?"));
        assert!(crate::evals::names_the_start(&asked, &json!(["HFX-APP01"])));
        assert_eq!(question_of(goal, &item("check")), goal);
        // Independent review of T9.8, finding 1: a sync's item is a repository's path.
        assert_eq!(question_of(goal, &item("sync:y1")), goal);
        // Independent review of T8.9, note 3: a name never runs from the goal into the item.
        let joint = json!({"plan": {"item": {"n": 1, "text": "Corp fails: what is affected?",
                                             "added_by": "plan"}}});
        let asked = question_of("Answer about Acme", &joint);
        assert!(
            !crate::evals::names_the_start(&asked, &json!(["Acme Corp"])),
            "{asked}"
        );
        assert!(
            crate::evals::names_the_start(&asked, &json!(["Acme"])),
            "{asked}"
        );
        assert_eq!(question_of(goal, &json!({})), goal);
        assert_eq!(question_of(goal, &json!({"plan": {"step": "ask"}})), goal);
        let no_text = json!({"plan": {"item": {"n": 1, "added_by": "plan"}}});
        assert_eq!(question_of(goal, &no_text), goal);
    }

    /// M9 T9.12: the ids a goal or an item names, however they are written there.
    #[test]
    fn the_ids_a_text_names_are_found_however_they_are_written() {
        let (one, other) = (
            "01a2b3c4-0000-7000-8000-000000000001",
            "01a2b3c4-0000-7000-8000-000000000002",
        );
        let item = format!("Document `docs/a-b.md`, version 2, source_id `{one}`, from Handbook.");
        assert_eq!(Vec::from_iter(ids_named(&item)), [one]);
        let goal = format!("Map {other}, then {one} ({one}).");
        assert_eq!(Vec::from_iter(ids_named(&goal)), [one, other]);
        for none in [
            "",
            "Map what the kitchen rules say.",
            &format!("x{one}"),
            &one[1..],
        ] {
            assert!(ids_named(none).is_empty(), "{none}");
        }
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// M6 T6.9: the version a publication must publish is the one Core handed over: a task's
    /// hand-over, or a plan step's one input. None, several, or a hash that is not one, and the
    /// run was handed nothing it may publish.
    #[test]
    fn a_publication_is_handed_one_version_by_a_task_or_by_its_plan_steps_one_input() {
        let given = |id: &str| json!({"artifact_id": id, "sha256": HASH, "path": "r.json"});
        assert_eq!(
            handed_version(&json!({"handover": given("a1")})),
            Ok(("a1".to_string(), HASH.to_string()))
        );
        assert_eq!(
            handed_version(&json!({"plan": {"inputs": [given("a2")]}})),
            Ok(("a2".to_string(), HASH.to_string()))
        );
        for pinned in [
            json!({}),
            json!({"plan": {"inputs": []}}),
            json!({"plan": {"inputs": [given("a2"), given("a3")]}}),
            json!({"handover": given("a1"), "plan": {"inputs": [given("a2")]}}),
            json!({"handover": {"artifact_id": "a1", "sha256": "short"}}),
            json!({"plan": {"inputs": [{"artifact_id": "a2"}]}}),
        ] {
            assert!(handed_version(&pinned).is_err(), "{pinned}");
        }
    }
}
