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
use delego_ledger::{self as ledger, LedgerError};
use delego_protocol::{AgentListing, ErrorCode, Message, PlanAdded, PlanDefinition, PlanPropose};
use delego_runtime::RunConfig;
use delego_storage::Database;
use delego_tools::ToolDescriptor;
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
pub fn prepare(database: &Database, tools: &Tools, config: &mut RunConfig) -> Result<(), Refusal> {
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
    let Message::AgentListing(AgentListing { agents }) = crate::agents::list(database, tools)?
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
    let problems = delego_skills::acceptance::check_run(&reader, data_dir, &run.to_string())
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
    for step in &mut definition.steps {
        if step.config.is_null() {
            step.config = Value::Object(serde_json::Map::new());
        }
        // A step that names no limits gets its agent's own, as the form gives them; the run is
        // then given at most what the plan has left.
        let limits = crate::agents::current(database, workspace, tools, &step.agent_id)?.limits;
        if let Some(fields) = step.config.as_object_mut() {
            for (key, value) in &chosen {
                fields.entry(key.clone()).or_insert_with(|| value.clone());
            }
            if !fields.contains_key("budgets") {
                fields.insert(
                    "budgets".to_string(),
                    serde_json::to_value(limits).map_err(internal)?,
                );
            }
        }
    }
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
        plan: crate::plans::view(&record),
    }))
}
