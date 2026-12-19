//! Plans proposed by an agent (M6 T6.7; ADR-034 §1; Silviu, 5 Dec 2026).
//!
//! - A planning agent's run proposes a plan from the person's goal before it reads anything:
//!   its only tool writes the proposal, it is given no memory and no hand-over, and Core writes
//!   the list of agents a plan may use into its system texts ([`prepare`]).
//! - The person saves the proposal (`plan.propose`): Core checks that the run was a planning
//!   run whose check by code passed, reads the one plan it wrote, applies the person's choice of
//!   model to its steps, and checks it as any version the person writes (`plans::fields_of`).
//!   The ledger saves it once, as a draft, only from a run that succeeded and could read nothing
//!   (`delego_ledger::add_proposed_plan`), and the version records the run.
//! - Nothing runs until the person approves a run of it in the native confirmation.

use crate::routines::{Refusal, TaskMaker};
use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::{EventId, PlanId, RunId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{self as ledger, LedgerError, StreamId};
use delego_protocol::{AgentListing, ErrorCode, Message, PlanAdded, PlanDefinition, PlanPropose};
use delego_runtime::RunConfig;
use delego_storage::Database;
use delego_tools::ToolDescriptor;
use delego_tools::builtin::RecordedGraph;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

type Tools = BTreeMap<String, ToolDescriptor>;

/// The first-party planning skill: a run of it proposes a plan and reads nothing.
pub const PLANNING_SKILL: &str = delego_skills::evals::PLAN_SKILL;

/// The sentence before the list of agents in a planning run's system texts.
pub const AGENTS_LINE: &str = "Delego lists the agents a plan may use, from its record. Name a \
                               step's agent only by one of these ids:";

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        other => internal(other),
    }
}

/// Whether a run follows the planning skill.
pub fn is_planning(config: &RunConfig) -> bool {
    config
        .skill
        .as_ref()
        .is_some_and(|skill| skill.id == PLANNING_SKILL)
}

/// One agent of the list, in Delego's words, from its record.
fn agent_line(agent: &delego_protocol::AgentView) -> String {
    let tools: Vec<String> = agent
        .tools
        .iter()
        .map(|tool| format!("{} ({})", tool.tool_id, tool.class))
        .collect();
    format!(
        "- `{}`: {} (version {}), {}. {} May use: {}. Each run of it at most {} model calls and \
         {} tokens.",
        agent.agent_id,
        agent.name,
        agent.version,
        agent.role,
        agent.purpose,
        if tools.is_empty() {
            "no tool".to_string()
        } else {
            tools.join(", ")
        },
        agent.limits.model_calls,
        agent.limits.total_tokens
    )
}

/// Makes a planning run read nothing (M6 T6.7; Silviu, 5 Dec 2026: only the person's goal).
/// Invariant: its only tool writes its proposal ([`ledger::PROPOSAL_TOOL`]), it is handed no
/// artifact and pinned no memory, and its system texts gain the list of agents a plan may use,
/// written by Core from the agents' records (never a planning agent itself). Called instead of
/// pinning the person's kept memory.
pub fn prepare(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    config: &mut RunConfig,
) -> Result<(), Refusal> {
    if let Some(tool) = config
        .tools
        .iter()
        .find(|tool| tool.as_str() != ledger::PROPOSAL_TOOL)
    {
        return Err(invalid(format!(
            "a planning run reads nothing: its only tool writes its proposal, not `{tool}`"
        )));
    }
    if config.handover.is_some() {
        return Err(invalid(
            "a planning run reads nothing: it is handed no artifact",
        ));
    }
    if !config.memory.is_empty() {
        return Err(invalid(
            "a task never names memory: Core pins what the person kept",
        ));
    }
    // Independent review of T6.7 (finding 7): this workspace's agents only.
    let Message::AgentListing(AgentListing { agents }) =
        crate::agents::list_in(database, workspace, tools)?
    else {
        return Err(internal("not a list of agents"));
    };
    let mut lines = vec![AGENTS_LINE.to_string()];
    lines.extend(
        agents
            .iter()
            .filter(|agent| agent.skill_id != PLANNING_SKILL)
            .map(agent_line),
    );
    config.system.push(lines.join("\n"));
    Ok(())
}

/// The person's choices for every step of a proposal that names none: a model, and in
/// development builds a model script. Anything else is refused.
fn choices(config: &Value) -> Result<serde_json::Map<String, Value>, Refusal> {
    let chosen = match config {
        Value::Null => return Ok(serde_json::Map::new()),
        Value::Object(fields) => fields.clone(),
        _ => return Err(invalid("`config` is an object")),
    };
    for key in chosen.keys() {
        let allowed = key == "model" || (cfg!(feature = "dev-fakes") && key == "model_script");
        if !allowed {
            return Err(invalid(format!(
                "only a model is chosen when a proposal is saved, not `{key}`"
            )));
        }
    }
    Ok(chosen)
}

/// The most characters of a path a proposal names.
const PROPOSED_PATH_MAX_CHARS: usize = 200;

/// Refuses a proposal whose names cannot be shown as Delego's own (independent review of T6.7,
/// findings 2 and 5): it must have the planner's shape (a step names its data class and none
/// of what only its agent gives: tools, system texts, a skill, memory, an account, a hand-over,
/// a plan), and each path it names is plain (lower-case letters, digits, `.`, `_`, `-` and `/`,
/// and `{n}` for a fan-out's item), so the work board, which holds no text a model wrote, lists
/// a proposed version's paths and keys as names only.
fn check_proposal_shape(definition: &str) -> Result<(), Refusal> {
    if let Some(problem) =
        delego_skills::evals::shape_problem(PLANNING_SKILL, definition.as_bytes())
    {
        return Err(invalid(format!(
            "it does not have a plan's shape: {problem}"
        )));
    }
    let plan: Value =
        serde_json::from_str(definition).map_err(|_| invalid("it is not a plan Delego reads"))?;
    let steps = plan["steps"].as_array().cloned().unwrap_or_default();
    for step in &steps {
        let inputs = step["inputs"].as_array().cloned().unwrap_or_default();
        let outputs = step["outputs"].as_array().cloned().unwrap_or_default();
        let paths = inputs
            .iter()
            .map(|input| &input["path"])
            .chain(outputs.iter())
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>();
        for path in paths {
            let plain = path.replace(ledger::ITEM_MARK, "");
            let allowed = plain.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-' | '/')
            });
            if !allowed || path.chars().count() > PROPOSED_PATH_MAX_CHARS {
                return Err(invalid(format!(
                    "a proposed path is at most {PROPOSED_PATH_MAX_CHARS} lower-case letters, \
                     digits, `.`, `_`, `-` and `/`"
                )));
            }
        }
    }
    Ok(())
}

/// The one plan a planning run wrote, as Delego stored it.
fn proposal_of(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    run: RunId,
) -> Result<Vec<u8>, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let written = crate::plans::written_by(&reader, workspace, run).map_err(internal)?;
    let json: Vec<_> = written
        .values()
        .filter(|artifact| artifact.media_type == "application/json")
        .collect();
    let [proposal] = json.as_slice() else {
        return Err(invalid(format!(
            "run `{run}` wrote {} plans, not one",
            json.len()
        )));
    };
    ContentStore::new(data_dir)
        .read(Kind::Artifact, &proposal.sha256)
        .map_err(internal)
}

/// Completes a proposal's steps with the person's choices (`chosen`, for a step that names
/// none) and, for a step that names no limits, its agent's own, as the form gives them; each
/// run is then given at most what the plan has left. An unknown agent is refused here.
fn complete(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    chosen: &serde_json::Map<String, Value>,
    definition: &mut PlanDefinition,
) -> Result<(), Refusal> {
    for step in &mut definition.steps {
        if step.config.is_null() {
            step.config = Value::Object(serde_json::Map::new());
        }
        let limits = crate::agents::current(database, workspace, tools, &step.agent_id)?.limits;
        let Some(fields) = step.config.as_object_mut() else {
            return Err(invalid(format!(
                "step `{}`'s `config` is an object",
                step.key
            )));
        };
        let names_a_model = fields.contains_key("model") || fields.contains_key("model_script");
        if !names_a_model {
            for (key, value) in chosen {
                fields.insert(key.clone(), value.clone());
            }
        }
        if !fields.contains_key("budgets") {
            fields.insert(
                "budgets".to_string(),
                serde_json::to_value(limits).map_err(internal)?,
            );
        }
    }
    Ok(())
}

/// The model the person chose for a plan version: the first step's that names one (the form
/// gives every step the same), as `{"model": …}` or, in development builds, `{"model_script": …}`.
fn model_of(version: &ledger::PlanRecord) -> serde_json::Map<String, Value> {
    let mut chosen = serde_json::Map::new();
    let config = version
        .fields
        .steps
        .iter()
        .map(|step| &step.task["config"])
        .find(|config| !config["model"].is_null() || !config["model_script"].is_null());
    if let Some(config) = config {
        for key in ["model", "model_script"] {
            if !config[key].is_null() {
                chosen.insert(key.to_string(), config[key].clone());
            }
        }
    }
    chosen
}

/// A coordinator's proposal checked as any version (M6 T6.7): read as a plan, its steps
/// completed with the model the person chose for the version the run follows, then Core's
/// checks (`plans::fields_of`).
fn check_proposal(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    proposal: &ledger::ProposalRecord,
) -> Result<ledger::PlanFields, Refusal> {
    check_proposal_shape(&proposal.definition)?;
    let mut definition: PlanDefinition = serde_json::from_str(&proposal.definition)
        .map_err(|error| invalid(format!("it is not a plan Delego reads: {error}")))?;
    let run: delego_domain::PlanRunId = proposal
        .plan_run_id
        .parse()
        .map_err(|_| internal("a stored plan run id"))?;
    let reader = database.reader().map_err(internal)?;
    let record = ledger::plan_run(&reader, workspace, run)
        .map_err(refusal)?
        .ok_or_else(|| internal("a proposal without its plan run"))?;
    let version = ledger::plan_versions(&reader, workspace, &record.plan_id)
        .map_err(refusal)?
        .into_iter()
        .find(|version| version.version == record.version)
        .ok_or_else(|| internal("a plan run without its version"))?;
    drop(reader);
    complete(
        database,
        workspace,
        tools,
        &model_of(&version),
        &mut definition,
    )?;
    let fields = crate::plans::fields_of(database, workspace, tools, maker, &definition)?;
    // Finding 1 (critical): never below the class of the run that proposed it.
    ledger::check_classes_at_least(&fields, &proposal.data_class).map_err(refusal)?;
    Ok(fields)
}

/// Settles the coordinators' proposed changes Core has not checked yet (M6 T6.7): each saved as
/// its plan's next version, a draft, or refused with the reason. A plan run is never changed.
/// Returns whether one was settled.
pub fn settle_proposals(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    now: Timestamp,
) -> Result<bool, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let pending =
        ledger::pending_proposals(&reader, workspace).map_err(|error| error.to_string())?;
    drop(reader);
    let mut settled = false;
    for proposal in &pending {
        let run: delego_domain::PlanRunId = proposal
            .plan_run_id
            .parse()
            .map_err(|_| "a stored plan run id".to_string())?;
        let outcome = check_proposal(database, workspace, tools, maker, proposal);
        let refuse = |reason: &str| {
            ledger::refuse_proposal(
                database,
                workspace,
                run,
                proposal.seq,
                reason,
                EventId::new(&mut SystemIds),
                now,
            )
        };
        let written = match outcome {
            Ok(fields) => match ledger::save_proposal(
                database,
                workspace,
                run,
                proposal.seq,
                fields,
                [EventId::new(&mut SystemIds), EventId::new(&mut SystemIds)],
                now,
            ) {
                Ok(_) => Ok(()),
                // What the ledger refuses is recorded as refused, never left pending.
                Err(LedgerError::InvalidOperation(reason)) => refuse(&reason),
                Err(other) => Err(other),
            },
            Err((_, reason)) => refuse(&reason),
        };
        written.map_err(|error| error.to_string())?;
        settled = true;
    }
    Ok(settled)
}

/// `plan.propose`: the person saves a planning run's proposal as a new plan, a draft.
pub fn propose(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    data_dir: &Path,
    propose: &PlanPropose,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let run: RunId = propose
        .run_id
        .parse()
        .map_err(|_| invalid(format!("`{}` is not a run id", propose.run_id)))?;
    let chosen = choices(&propose.config)?;
    let reader = database.reader().map_err(internal)?;
    let record = ledger::run(&reader, run)
        .map_err(refusal)?
        .filter(|record| record.workspace_id == workspace.to_string())
        .ok_or_else(|| (ErrorCode::NotFound, format!("no run `{run}`")))?;
    if record.pinned_config["skill"]["id"] != PLANNING_SKILL {
        return Err(invalid(format!(
            "run `{run}` is not a planning agent's run: only such a run's proposal is saved as a \
             plan"
        )));
    }
    // M7 T7.9: what the run wrote, and its check by code, are read from its tools' receipts,
    // which retention deletes; the refusal says so before any check (independent review,
    // finding 6).
    if ledger::retention::content_deleted(&reader, &StreamId::Run(run))
        .map_err(internal)?
        .is_some()
    {
        return Err((
            ErrorCode::Conflict,
            format!(
                "run `{run}`'s content was deleted under retention: its plan can no longer be \
                 read; ask the planning agent again"
            ),
        ));
    }
    let problems =
        delego_skills::acceptance::check_run(&reader, data_dir, &run.to_string(), &RecordedGraph)
            .map_err(internal)?;
    drop(reader);
    if !problems.is_empty() {
        return Err(invalid(format!(
            "run `{run}`'s check by code did not pass ({} problems): open its task to see why",
            problems.len()
        )));
    }
    let bytes = proposal_of(database, workspace, data_dir, run)?;
    let mut definition: PlanDefinition = serde_json::from_slice(&bytes)
        .map_err(|error| invalid(format!("the proposal is not a plan Delego reads: {error}")))?;
    check_proposal_shape(&String::from_utf8_lossy(&bytes))?;
    complete(database, workspace, tools, &chosen, &mut definition)?;
    let fields = crate::plans::fields_of(database, workspace, tools, maker, &definition)?;
    let record = ledger::add_proposed_plan(
        database,
        workspace,
        PlanId::new(&mut SystemIds),
        fields,
        run,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::PlanAdded(PlanAdded {
        plan: crate::plans::view(&record, &crate::plans::Writers::of(&[])),
    }))
}
