//! Plans through Core (M6 T6.1; ADR-034; ledger rules in `delego_ledger::plans`).
//!
//! - A plan names an agent for each step, and each step's task is resolved as `task.submit` from
//!   the desktop would resolve it: its tools, system texts and highest class come from the agent
//!   and its skill, the person's choices (model, data class, lower limits) from the step
//!   ([`TaskMaker`], as routines do).
//! - A version is checked when it is written: the ledger's rules ([`ledger::check_plan`]), each
//!   step's agent and task, and no step given an input above its own data class.
//! - A run of a plan is approved by the person: in the desktop's native confirmation, or `ctl` in
//!   development builds (Core's `widening`, ADR-034 §3). It approves no action.
//! - The executor ([`tick`]) closes the steps whose run ended (succeeded only when the run's
//!   check by code passed and it wrote each output the step owns) and starts the next ready
//!   step, one at a time in this task (M6 T6.1). The ledger creates each step's task once.
//! - The plan's limits are shared by its steps' runs: each run is given at most what the plan has
//!   not given its other steps' runs (their budgets are reserved, not measured), so the plan
//!   never spends more than its limits. When nothing is left, the plan waits for the person.
//! - A later step is given an earlier step's output as its exact version (path, version,
//!   SHA-256), pinned in its run as M4's hand-over is, and named in its system texts.

use crate::approvals::Client;
use crate::routines::{Made, Refusal, TaskMaker};
use delego_domain::WorkspaceId;
use delego_domain::{DataClass, EventId, PlanId, PlanRunId, RunId, SystemIds, TaskId, Timestamp};
use delego_ledger::{
    self as ledger, LedgerError, NewRun, PlanFields, PlanLimits, PlanRecord, PlanRunRecord,
    PlanRunStatus, PlanStep, StepClose, StepInput, StepOutput, StepStatus, StreamId,
};
use delego_observability::failpoint;
use delego_protocol::{
    ErrorCode, Message, PlanAdd, PlanAdded, PlanDefinition, PlanGet, PlanInput, PlanLimitsView,
    PlanListing, PlanOutputView, PlanRetried, PlanRetry, PlanRunStepView, PlanRunView, PlanShown,
    PlanStart, PlanStarted, PlanStepView, PlanStop, PlanStopped, PlanUpdate, PlanUpdated, PlanView,
};
use delego_runtime::{Handover, PlanPin};
use delego_storage::Database;
use delego_tools::ToolDescriptor;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

type Tools = BTreeMap<String, ToolDescriptor>;

/// Failpoints of the recovery tests (gate Q23): Core stops just before or just after it records
/// a step's start, which creates the step's task.
pub mod failpoints {
    pub const BEFORE_STEP: &str = "plan.before_step";
    pub const AFTER_STEP: &str = "plan.after_step";
}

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

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn decider(client: Client) -> &'static str {
    match client {
        Client::Engine => "ctl (dev-approvals)",
        Client::Desktop => "desktop (native confirmation)",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// ---- Views ---------------------------------------------------------------------------------

fn limits_view(limits: &PlanLimits) -> PlanLimitsView {
    PlanLimitsView {
        model_calls: limits.model_calls,
        total_tokens: limits.total_tokens,
        rework_rounds: limits.rework_rounds,
        deadline_ms: limits.deadline_ms,
    }
}

/// A version as clients see it.
pub fn view(record: &PlanRecord) -> PlanView {
    PlanView {
        plan_id: record.id.clone(),
        version: record.version,
        name: record.fields.name.clone(),
        steps: record
            .fields
            .steps
            .iter()
            .map(|step| PlanStepView {
                key: step.key.clone(),
                agent_id: step.agent_id.clone(),
                agent_version: step.agent_version,
                goal: step.goal.clone(),
                config: step.task["config"].clone(),
                acceptance: step.task["acceptance"].clone(),
                waits_for: step.waits_for.clone(),
                inputs: step
                    .inputs
                    .iter()
                    .map(|input| PlanInput {
                        step: input.step.clone(),
                        path: input.path.clone(),
                    })
                    .collect(),
                outputs: step.outputs.clone(),
            })
            .collect(),
        limits: limits_view(&record.fields.limits),
        created_at_ms: record.created_at.unix_millis(),
    }
}

/// A plan run as clients see it.
pub fn run_view(record: &PlanRunRecord) -> PlanRunView {
    PlanRunView {
        plan_run_id: record.id.clone(),
        plan_id: record.plan_id.clone(),
        version: record.version,
        status: record.status.as_str().to_string(),
        status_reason: record.status_reason.clone(),
        approved_by: record.approved_by.clone(),
        started_at_ms: record.started_at,
        deadline_at_ms: record.deadline_at,
        ended_at_ms: record.ended_at,
        steps: record
            .steps
            .iter()
            .map(|step| PlanRunStepView {
                key: step.key.clone(),
                status: step.status.as_str().to_string(),
                reason: step.reason.clone(),
                task_id: step.task_id.clone(),
                acts_outside: step.acts_outside,
                outputs: step
                    .outputs
                    .iter()
                    .map(|output| PlanOutputView {
                        path: output.path.clone(),
                        artifact_id: output.artifact_id.clone(),
                        version: output.version,
                        sha256: output.sha256.clone(),
                        data_class: output.data_class.clone(),
                    })
                    .collect(),
                runs: step.runs.clone(),
                latest_run_status: step.latest_run_status.clone(),
            })
            .collect(),
    }
}

// ---- Definitions ---------------------------------------------------------------------------

/// A step's task configuration: the person's choices, naming the step's agent.
fn with_agent(config: &Value, agent_id: &str) -> Value {
    let mut config = config.clone();
    if let Some(fields) = config.as_object_mut() {
        fields.insert("agent".to_string(), json!({"id": agent_id}));
    }
    config
}

/// The task a step's run would get, as Core resolves it now.
fn step_task(maker: &dyn TaskMaker, step: &PlanStep) -> Result<Made, Refusal> {
    let config = with_agent(&step.task["config"], &step.agent_id);
    maker.make(&step.goal, &config, &step.task["acceptance"])
}

fn data_class_of(made: &Made) -> Result<DataClass, Refusal> {
    let name = made.pinned_config["data_class"]
        .as_str()
        .unwrap_or_default();
    DataClass::parse(name).ok_or_else(|| invalid(format!("unknown data class `{name}`")))
}

fn step_of(definition: &delego_protocol::PlanStepDefinition, agent: (String, u32)) -> PlanStep {
    PlanStep {
        key: definition.key.clone(),
        agent_id: agent.0,
        agent_version: agent.1,
        goal: definition.goal.clone(),
        task: json!({"config": definition.config, "acceptance": definition.acceptance}),
        waits_for: definition.waits_for.clone(),
        inputs: definition
            .inputs
            .iter()
            .map(|input| StepInput {
                step: input.step.clone(),
                path: input.path.clone(),
            })
            .collect(),
        outputs: definition.outputs.clone(),
    }
}

/// A plan definition as the ledger stores it, checked whole: the ledger's rules first, then each
/// step's agent and task as Core resolves them now, and no input above its step's data class.
fn fields_of(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    definition: &PlanDefinition,
) -> Result<PlanFields, Refusal> {
    let mut steps = Vec::new();
    for step in &definition.steps {
        let mut step = step.clone();
        match &step.config {
            Value::Null => step.config = json!({}),
            Value::Object(fields) if fields.contains_key("agent") => {
                return Err(invalid(format!(
                    "step `{}` names its agent in `agent_id`, not in `config`",
                    step.key
                )));
            }
            Value::Object(_) => {}
            _ => {
                return Err(invalid(format!(
                    "step `{}`'s `config` is an object",
                    step.key
                )));
            }
        }
        let agent = crate::agents::current(database, workspace, tools, &step.agent_id)?;
        steps.push(step_of(&step, (agent.agent_id, agent.version)));
    }
    let limits = &definition.limits;
    let fields = PlanFields {
        name: definition.name.clone(),
        steps,
        limits: PlanLimits {
            model_calls: limits.model_calls,
            total_tokens: limits.total_tokens,
            rework_rounds: limits.rework_rounds,
            deadline_ms: limits.deadline_ms,
        },
    };
    ledger::check_plan(&fields).map_err(refusal)?;
    let mut classes: BTreeMap<String, DataClass> = BTreeMap::new();
    for step in &fields.steps {
        let made = step_task(maker, step)
            .map_err(|(code, reason)| (code, format!("step `{}`: {reason}", step.key)))?;
        classes.insert(step.key.clone(), data_class_of(&made)?);
    }
    for step in &fields.steps {
        for input in &step.inputs {
            let (from, own) = (classes[&input.step], classes[&step.key]);
            if from > own {
                return Err(invalid(format!(
                    "step `{}` takes `{}` from `{}`, whose data class {} is above its own {}",
                    step.key,
                    input.path,
                    input.step,
                    from.as_str(),
                    own.as_str()
                )));
            }
        }
    }
    Ok(fields)
}

fn versions(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Vec<PlanRecord>, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let versions = ledger::plan_versions(&reader, workspace, id).map_err(refusal)?;
    if versions.is_empty() {
        return Err((ErrorCode::NotFound, format!("no plan `{id}`")));
    }
    Ok(versions)
}

/// `plan.add`: version 1. Nothing runs until the person approves a run of it.
pub fn add(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    add: &PlanAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let fields = fields_of(database, workspace, tools, maker, &add.plan)?;
    let id = PlanId::new(&mut SystemIds);
    let record =
        ledger::add_plan(database, workspace, id, fields, event(), now).map_err(refusal)?;
    Ok(Message::PlanAdded(PlanAdded {
        plan: view(&record),
    }))
}

/// `plan.update`: the next version; a run of an earlier version goes on as it was approved.
pub fn update(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    update: &PlanUpdate,
    now: Timestamp,
) -> Result<Message, Refusal> {
    versions(database, workspace, &update.plan_id)?;
    let fields = fields_of(database, workspace, tools, maker, &update.plan)?;
    let record = ledger::update_plan(database, workspace, &update.plan_id, fields, event(), now)
        .map_err(refusal)?;
    Ok(Message::PlanUpdated(PlanUpdated {
        plan: view(&record),
    }))
}

/// `plan.list`: the latest version of every plan, and every plan run, newest first.
pub fn list(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let plans = ledger::plans(&reader, workspace).map_err(refusal)?;
    let runs = ledger::plan_runs(&reader, workspace).map_err(refusal)?;
    Ok(Message::PlanListing(PlanListing {
        plans: plans.iter().map(view).collect(),
        runs: runs.iter().map(run_view).collect(),
    }))
}

/// `plan.get`: every version of one plan and its runs, newest first.
pub fn show(
    database: &Database,
    workspace: WorkspaceId,
    get: &PlanGet,
) -> Result<Message, Refusal> {
    let versions = versions(database, workspace, &get.plan_id)?;
    let reader = database.reader().map_err(internal)?;
    let runs = ledger::plan_runs(&reader, workspace).map_err(refusal)?;
    Ok(Message::PlanShown(PlanShown {
        versions: versions.iter().map(view).collect(),
        runs: runs
            .iter()
            .filter(|run| run.plan_id == get.plan_id)
            .map(run_view)
            .collect(),
    }))
}

fn agent_changed(step: &PlanStep, now: u32) -> String {
    format!(
        "the agent `{}` of step `{}` changed since this plan was written (version {}, now {}): \
         look at it, then write the plan again",
        step.agent_id, step.key, step.agent_version, now
    )
}

/// Whether a run of the latest version may start, checked whole before the native confirmation
/// is asked for: it is the latest, each step's agent is the version the person saw, and each
/// step's task is one Core accepts now.
pub fn check_start(
    database: &Database,
    workspace: WorkspaceId,
    tools: &Tools,
    maker: &dyn TaskMaker,
    start: &PlanStart,
) -> Result<(), Refusal> {
    let versions = versions(database, workspace, &start.plan_id)?;
    let latest = versions.last().ok_or_else(|| internal("no version"))?;
    if latest.version != start.version {
        return Err((
            ErrorCode::Conflict,
            format!(
                "only the latest version of a plan runs: version {}",
                latest.version
            ),
        ));
    }
    for step in &latest.fields.steps {
        let agent = crate::agents::current(database, workspace, tools, &step.agent_id)?;
        if agent.version != step.agent_version {
            return Err((ErrorCode::Conflict, agent_changed(step, agent.version)));
        }
        step_task(maker, step)
            .map_err(|(code, reason)| (code, format!("step `{}`: {reason}", step.key)))?;
    }
    Ok(())
}

/// `plan.start`, after [`check_start`] and Core's `widening`: a run of the version, every step
/// pending; the executor starts them.
pub fn start(
    database: &Database,
    workspace: WorkspaceId,
    start: &PlanStart,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let run = PlanRunId::new(&mut SystemIds);
    let record = ledger::start_plan_run(
        database,
        workspace,
        &start.plan_id,
        start.version,
        decider(client),
        run,
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::PlanStarted(PlanStarted {
        run: run_view(&record),
    }))
}

fn plan_run_id(text: &str) -> Result<PlanRunId, Refusal> {
    text.parse()
        .map_err(|_| invalid(format!("`{text}` is not a plan run id")))
}

fn plan_run_of(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<PlanRunRecord, Refusal> {
    let reader = database.reader().map_err(internal)?;
    ledger::plan_run(&reader, workspace, run)
        .map_err(refusal)?
        .ok_or_else(|| (ErrorCode::NotFound, format!("no plan run `{run}`")))
}

/// Asks for the cancellation of `runs`, the unfinished runs of a stopped plan's steps.
fn cancel(database: &Database, runs: &[String], now: Timestamp) {
    for text in runs {
        let Ok(run) = text.parse::<RunId>() else {
            continue;
        };
        if let Err(error) = ledger::request_cancel(database, run, event(), now) {
            tracing::warn!(%run, %error, "a stopped plan's step run was not cancelled");
        }
    }
}

/// `plan.stop`: stops a plan run and asks for its steps' runs to be cancelled. Stopping is always
/// allowed, from any client (ADR-034 §3).
pub fn stop(
    database: &Database,
    workspace: WorkspaceId,
    stop: &PlanStop,
    client: Client,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let run = plan_run_id(&stop.plan_run_id)?;
    plan_run_of(database, workspace, run)?;
    let reason = format!("stopped by the person ({})", decider_short(client));
    let to_cancel = ledger::stop_plan_run(
        database,
        workspace,
        run,
        decider(client),
        &reason,
        event(),
        now,
    )
    .map_err(refusal)?;
    cancel(database, &to_cancel, now);
    Ok(Message::PlanStopped(PlanStopped {
        run: run_view(&plan_run_of(database, workspace, run)?),
    }))
}

fn decider_short(client: Client) -> &'static str {
    match client {
        Client::Engine => "ctl",
        Client::Desktop => "desktop",
    }
}

// ---- Limits --------------------------------------------------------------------------------

/// What a plan run has not yet given its steps' runs.
struct Left {
    model_calls: u64,
    total_tokens: u64,
}

/// The plan's limits less the budgets pinned by every run of its steps so far.
fn left(database: &Database, record: &PlanRunRecord, limits: &PlanLimits) -> Result<Left, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let (mut calls, mut tokens) = (0_u64, 0_u64);
    for step in &record.steps {
        for text in &step.runs {
            let run: RunId = text.parse().map_err(|_| "a stored run id".to_string())?;
            let Some(stored) = ledger::run(&reader, run).map_err(|error| error.to_string())? else {
                continue;
            };
            let budgets = &stored.pinned_config["budgets"];
            calls += budgets["model_calls"].as_u64().unwrap_or(0);
            tokens += budgets["total_tokens"].as_u64().unwrap_or(0);
        }
    }
    Ok(Left {
        model_calls: u64::from(limits.model_calls).saturating_sub(calls),
        total_tokens: limits.total_tokens.saturating_sub(tokens),
    })
}

/// Why nothing more may start, if a limit is spent.
fn spent(left: &Left, limits: &PlanLimits) -> Option<String> {
    if left.model_calls == 0 {
        return Some(format!(
            "the plan's model calls are spent: its steps' runs were given all {}",
            limits.model_calls
        ));
    }
    if left.total_tokens == 0 {
        return Some(format!(
            "the plan's tokens are spent: its steps' runs were given all {}",
            limits.total_tokens
        ));
    }
    None
}

/// Lowers a run's budgets to what the plan has left.
fn fit(pinned: &mut Value, left: &Left) {
    let budgets = &mut pinned["budgets"];
    let lower = |value: &Value, most: u64| json!(value.as_u64().unwrap_or(most).min(most));
    budgets["model_calls"] = lower(&budgets["model_calls"], left.model_calls);
    budgets["total_tokens"] = lower(&budgets["total_tokens"], left.total_tokens);
    let tokens = budgets["total_tokens"].as_u64().unwrap_or(0);
    budgets["max_output_tokens"] = lower(&budgets["max_output_tokens"], tokens);
}

/// `plan.retry`: tries a failed step again, in a plan run that waits: a new run of the step's own
/// task, with the configuration of its last run and what the plan has left.
pub fn retry(
    database: &Database,
    workspace: WorkspaceId,
    retry: &PlanRetry,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let run = plan_run_id(&retry.plan_run_id)?;
    let record = plan_run_of(database, workspace, run)?;
    let step = record
        .steps
        .iter()
        .find(|step| step.key == retry.step)
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("the plan has no step `{}`", retry.step),
            )
        })?;
    if record.status != PlanRunStatus::Waiting || step.status != StepStatus::Failed {
        return Err((
            ErrorCode::Conflict,
            format!(
                "step `{}` has not failed in a plan run that waits",
                retry.step
            ),
        ));
    }
    let plan = versions(database, workspace, &record.plan_id)?
        .into_iter()
        .find(|plan| plan.version == record.version)
        .ok_or_else(|| internal("the plan run's version"))?;
    let last: RunId = step
        .runs
        .last()
        .ok_or_else(|| internal("a started step has a run"))?
        .parse()
        .map_err(|_| internal("a stored run id"))?;
    let reader = database.reader().map_err(internal)?;
    let mut pinned = ledger::run(&reader, last)
        .map_err(refusal)?
        .ok_or_else(|| internal("the step's last run"))?
        .pinned_config;
    drop(reader);
    let left = left(database, &record, &plan.fields.limits).map_err(internal)?;
    if let Some(reason) = spent(&left, &plan.fields.limits) {
        return Err((ErrorCode::Refused, reason));
    }
    fit(&mut pinned, &left);
    let again = RunId::new(&mut SystemIds);
    let made = ledger::retry_step(
        database,
        workspace,
        run,
        &retry.step,
        again,
        pinned,
        [event(), event()],
        now,
    )
    .map_err(refusal)?;
    if !made {
        return Err((
            ErrorCode::Conflict,
            format!("step `{}`'s last run has not ended", retry.step),
        ));
    }
    Ok(Message::PlanRetried(PlanRetried {
        run: run_view(&plan_run_of(database, workspace, run)?),
    }))
}

// ---- The executor --------------------------------------------------------------------------

/// The artifact versions a run's `artifact.write` calls recorded, by path, the last of each:
/// read from the receipts of its tool operations, so a write that found the same bytes already
/// stored (and kept that version) still counts.
fn written_by(
    reader: &delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    run: RunId,
) -> Result<BTreeMap<String, delego_artifacts::store::ArtifactRecord>, String> {
    let tools: Vec<String> = ledger::operations_of(reader, run)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|operation| operation.kind == "TOOL")
        .map(|operation| operation.id)
        .collect();
    let mut written = BTreeMap::new();
    for event in
        ledger::stream_events(reader, &StreamId::Run(run), 0).map_err(|error| error.to_string())?
    {
        if event.kind != "operation.succeeded" {
            continue;
        }
        let Some(payload) = event.payload else {
            continue;
        };
        let of_a_tool = payload["operation_id"]
            .as_str()
            .is_some_and(|operation| tools.iter().any(|tool| tool == operation));
        if !of_a_tool {
            continue;
        }
        let receipt = payload.get("receipt").unwrap_or(&payload);
        let Some(id) = receipt["artifact_id"].as_str() else {
            continue;
        };
        let found = delego_artifacts::store::artifact(reader, id)
            .map_err(|error| error.to_string())?
            .filter(|artifact| artifact.workspace_id == workspace.to_string());
        if let Some(artifact) = found {
            written.insert(artifact.path_id.clone(), artifact);
        }
    }
    Ok(written)
}

/// How a step whose run succeeded ends: its check by code must pass, and its run must have
/// written each output the step owns.
fn close_of(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    step: &PlanStep,
    run: RunId,
) -> Result<StepClose, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let problems = delego_skills::acceptance::check_run(&reader, data_dir, &run.to_string())?;
    if !problems.is_empty() {
        return Ok(StepClose::Failed(format!(
            "its check did not pass: {}",
            problems.join("; ")
        )));
    }
    let class = ledger::run(&reader, run)
        .map_err(|error| error.to_string())?
        .map(|record| {
            record.pinned_config["data_class"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    let written = written_by(&reader, workspace, run)?;
    let mut outputs = Vec::new();
    for path in &step.outputs {
        let Some(artifact) = written.get(path) else {
            return Ok(StepClose::Failed(format!(
                "its run did not write `{path}`, an output the step owns"
            )));
        };
        outputs.push(StepOutput {
            path: path.clone(),
            artifact_id: artifact.id.clone(),
            version: artifact.version,
            sha256: hex(&artifact.sha256),
            data_class: class.clone(),
        });
    }
    Ok(StepClose::Succeeded(outputs))
}

/// Closes each running step whose run ended. Returns whether one was closed.
fn close_ended(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    plan: &PlanRecord,
    record: &PlanRunRecord,
    run_id: PlanRunId,
    now: Timestamp,
) -> Result<bool, String> {
    let mut closed = false;
    for step in record
        .steps
        .iter()
        .filter(|step| step.status == StepStatus::Running)
    {
        let (Some(last), Some(status)) = (step.runs.last(), step.latest_run_status.as_deref())
        else {
            continue;
        };
        let last: RunId = last.parse().map_err(|_| "a stored run id".to_string())?;
        let definition = plan
            .fields
            .steps
            .iter()
            .find(|definition| definition.key == step.key)
            .ok_or_else(|| format!("the plan has no step `{}`", step.key))?;
        let close = match status {
            "SUCCEEDED" => close_of(database, workspace, data_dir, definition, last)?,
            "FAILED" | "CANCELLED" | "EXPIRED" => {
                StepClose::Failed(format!("its run {last} ended {status}"))
            }
            _ => continue,
        };
        closed |= ledger::close_step(
            database,
            workspace,
            run_id,
            &step.key,
            close,
            [event(), event()],
            now,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(closed)
}

/// The step that may start next: the first pending one, in the version's order, whose waits all
/// succeeded. None while a step runs (one at a time in M6 T6.1).
fn next_ready<'a>(plan: &'a PlanRecord, record: &PlanRunRecord) -> Option<&'a PlanStep> {
    let status = |key: &str| {
        record
            .steps
            .iter()
            .find(|step| step.key == key)
            .map(|step| step.status)
    };
    if record
        .steps
        .iter()
        .any(|step| step.status == StepStatus::Running)
    {
        return None;
    }
    plan.fields.steps.iter().find(|step| {
        status(&step.key) == Some(StepStatus::Pending)
            && step
                .waits_for
                .iter()
                .all(|waited| status(waited) == Some(StepStatus::Succeeded))
    })
}

/// The exact versions a step takes, from what its earlier steps recorded.
fn inputs_of(step: &PlanStep, record: &PlanRunRecord) -> Result<Vec<Handover>, String> {
    let mut inputs = Vec::new();
    for input in &step.inputs {
        let output = record
            .steps
            .iter()
            .find(|earlier| earlier.key == input.step)
            .and_then(|earlier| {
                earlier
                    .outputs
                    .iter()
                    .find(|output| output.path == input.path)
            })
            .ok_or_else(|| {
                format!(
                    "step `{}` takes `{}` from `{}`, which recorded no such output",
                    step.key, input.path, input.step
                )
            })?;
        inputs.push(Handover {
            artifact_id: output.artifact_id.clone(),
            path: output.path.clone(),
            version: output.version,
            sha256: output.sha256.clone(),
        });
    }
    Ok(inputs)
}

/// Pins the plan step in a run's configuration, and names its inputs in its system texts.
fn pin_step(
    pinned: &mut Value,
    run: PlanRunId,
    step: &PlanStep,
    inputs: Vec<Handover>,
) -> Result<(), String> {
    let mut lines: Vec<Value> = pinned["system"].as_array().cloned().unwrap_or_default();
    for (input, handed) in step.inputs.iter().zip(&inputs) {
        lines.push(json!(format!(
            "Delego gives this step of a plan the output `{}` of its step `{}`: artifact `{}` \
             (version {}, SHA-256 {}…).",
            handed.path,
            input.step,
            handed.artifact_id,
            handed.version,
            &handed.sha256[..16.min(handed.sha256.len())]
        )));
    }
    pinned["system"] = Value::Array(lines);
    let pin = PlanPin {
        plan_run_id: run.to_string(),
        step: step.key.clone(),
        outputs: step.outputs.clone(),
        inputs,
    };
    pinned["plan"] = serde_json::to_value(pin).map_err(|error| error.to_string())?;
    Ok(())
}

/// Starts `step`: its task resolved now, its budgets within what the plan has left, its inputs
/// pinned. Holds the plan, with the reason, when the step cannot start. Returns whether a task
/// was created.
#[allow(clippy::too_many_arguments)]
fn start_next(
    database: &Database,
    workspace: WorkspaceId,
    maker: &dyn TaskMaker,
    plan: &PlanRecord,
    record: &PlanRunRecord,
    run_id: PlanRunId,
    step: &PlanStep,
    now: Timestamp,
) -> Result<bool, String> {
    let hold = |reason: String| {
        ledger::hold_plan_run(database, workspace, run_id, &reason, event(), now)
            .map(|_| false)
            .map_err(|error| error.to_string())
    };
    let left = left(database, record, &plan.fields.limits)?;
    if let Some(reason) = spent(&left, &plan.fields.limits) {
        return hold(reason);
    }
    let made = match step_task(maker, step) {
        Ok(made) => made,
        Err((_, reason)) => return hold(format!("step `{}` cannot start: {reason}", step.key)),
    };
    if made.agent_version != Some(step.agent_version) {
        return hold(agent_changed(step, made.agent_version.unwrap_or_default()));
    }
    let inputs = match inputs_of(step, record) {
        Ok(inputs) => inputs,
        Err(reason) => return hold(reason),
    };
    let mut pinned = made.pinned_config;
    fit(&mut pinned, &left);
    pin_step(&mut pinned, run_id, step, inputs)?;
    let acts_outside = matches!(made.max_class.as_str(), "R3" | "R4");
    let new_run = NewRun {
        workspace,
        task: TaskId::new(&mut SystemIds),
        run: RunId::new(&mut SystemIds),
        owner: "plan".to_string(),
        goal: step.goal.clone(),
        acceptance: made.acceptance,
        pinned_config: pinned,
        deadline_at: Some(Timestamp::from_unix_millis(record.deadline_at)),
        follows: None,
    };
    failpoint::hit(failpoints::BEFORE_STEP);
    let started = ledger::start_step(
        database,
        workspace,
        run_id,
        &step.key,
        acts_outside,
        new_run,
        [event(), event()],
        now,
    )
    .map_err(|error| error.to_string())?;
    failpoint::hit(failpoints::AFTER_STEP);
    Ok(started)
}

/// One look at one running plan run: close the steps whose run ended, then start the next ready
/// step. Returns whether a task was created.
#[allow(clippy::too_many_arguments)]
fn advance(
    database: &Database,
    workspace: WorkspaceId,
    maker: &dyn TaskMaker,
    data_dir: &Path,
    plans: &[PlanRecord],
    record: &PlanRunRecord,
    now: Timestamp,
) -> Result<bool, String> {
    let run_id: PlanRunId = record
        .id
        .parse()
        .map_err(|_| "a stored plan run id".to_string())?;
    let plan = plans
        .iter()
        .find(|plan| plan.id == record.plan_id && plan.version == record.version)
        .ok_or_else(|| format!("plan run {} has no plan version", record.id))?;
    let mut record = record.clone();
    if close_ended(database, workspace, data_dir, plan, &record, run_id, now)? {
        let reader = database.reader().map_err(|error| error.to_string())?;
        match ledger::plan_run(&reader, workspace, run_id).map_err(|error| error.to_string())? {
            Some(again) => record = again,
            None => return Ok(false),
        }
    }
    if record.status != PlanRunStatus::Running {
        return Ok(false);
    }
    if now.unix_millis() >= record.deadline_at {
        ledger::hold_plan_run(
            database,
            workspace,
            run_id,
            "the plan's deadline passed",
            event(),
            now,
        )
        .map_err(|error| error.to_string())?;
        return Ok(false);
    }
    match next_ready(plan, &record) {
        Some(step) => start_next(database, workspace, maker, plan, &record, run_id, step, now),
        None => Ok(false),
    }
}

/// Cancels what a stopped plan run's steps still run: the stop asks for it at once, and this
/// asks again after a restart in between.
fn cancel_leftovers(
    database: &Database,
    record: &PlanRunRecord,
    now: Timestamp,
) -> Result<(), String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let mut leftover = Vec::new();
    for step in &record.steps {
        for text in &step.runs {
            let run: RunId = text.parse().map_err(|_| "a stored run id".to_string())?;
            let Some(stored) = ledger::run(&reader, run).map_err(|error| error.to_string())? else {
                continue;
            };
            if !stored.status.is_terminal() && !stored.cancel_requested {
                leftover.push(text.clone());
            }
        }
    }
    drop(reader);
    cancel(database, &leftover, now);
    Ok(())
}

/// One look of the executor at the workspace's plan runs. Returns whether a task was created.
pub fn tick(
    database: &Database,
    workspace: WorkspaceId,
    maker: &dyn TaskMaker,
    data_dir: &Path,
    now: Timestamp,
) -> Result<bool, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let runs = ledger::plan_runs(&reader, workspace).map_err(|error| error.to_string())?;
    let mut plans: Vec<PlanRecord> = Vec::new();
    for record in &runs {
        if !plans.iter().any(|plan| plan.id == record.plan_id) {
            plans.extend(
                ledger::plan_versions(&reader, workspace, &record.plan_id)
                    .map_err(|error| error.to_string())?,
            );
        }
    }
    drop(reader);
    let mut created = false;
    for record in &runs {
        let looked = match record.status {
            PlanRunStatus::Running => {
                advance(database, workspace, maker, data_dir, &plans, record, now)
            }
            PlanRunStatus::Stopped => cancel_leftovers(database, record, now).map(|()| false),
            PlanRunStatus::Waiting | PlanRunStatus::Succeeded => Ok(false),
        };
        match looked {
            Ok(made) => created |= made,
            Err(error) => tracing::warn!(plan_run = %record.id, %error, "plan run not advanced"),
        }
    }
    Ok(created)
}
