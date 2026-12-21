//! Plans and their runs (M6 T6.1; ADR-034).
//!
//! Invariants protected here:
//! - A version never changes: a change is a new version. Only the latest version runs.
//! - A version whose steps cannot work together is refused when it is written ([`check_plan`]):
//!   unique step keys, waits only for steps it names, no cycle, an input only from a step it
//!   waits for (directly or through others) and only an output that step owns, and no output
//!   owned by two steps that may run at once.
//! - A step's task is created once: in the transaction that records the step's start, only while
//!   the plan run is RUNNING, the step PENDING and every step it waits for SUCCEEDED. A second
//!   start of the same step writes nothing.
//! - At most [`PLAN_PARALLEL_MAX`] steps of a plan run are RUNNING at once, and a step that may
//!   act outside Delego (`acts_outside`) runs only when no other step of its plan runs, and no
//!   other step starts while it runs.
//! - A step succeeds only with an exact version of each output it owns, and nothing else.
//! - A failed step makes the plan run wait for the person; trying it again is a new run of the
//!   step's own task. A held, stopped or ended plan run starts no step.
//! - Every change of a plan is an event on the workspace stream, and every change of a plan run
//!   is an event on the plan run's own stream, in the same transaction.
//!
//! Core decides the rest before it writes: the agents exist at the versions named, their tools
//! and classes allow the inputs, a step's run budget fits what the plan has left.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::runs::{NewRun, insert_run};
use delego_domain::{DataClass, EventId, PlanId, PlanRunId, RunId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::paths::check_logical_path;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The most steps one plan version may have.
pub const PLAN_STEPS_MAX: usize = 12;

/// The most steps of one plan run that run at once (Silviu, 27 Nov 2026, ADR-034).
pub const PLAN_PARALLEL_MAX: usize = 3;

/// The most items one fan-out has, those its coordinator adds included (M6 T6.6).
pub const PLAN_FAN_OUT_ITEMS_MAX: usize = 12;

/// The most outputs the items of all a plan's fan-out steps own together: each one's outputs
/// times its limit of items (independent review of M6 T6.6), an item that owns none counting as
/// one (M8 T8.9). So it also bounds a plan's items, and one plan run's record stays within half
/// of one frame.
pub const PLAN_FAN_OUT_OUTPUTS_MAX: usize = 16;

/// The longest item of a fan-out, in characters.
pub const FAN_OUT_ITEM_MAX_CHARS: usize = 500;

/// How a fan-out step's outputs name their item: each item owns them with this as its number.
pub const ITEM_MARK: &str = "{n}";

/// The longest plan name, in characters.
pub const PLAN_NAME_MAX_CHARS: usize = 80;

/// The longest goal a step's task may have, in characters.
pub const STEP_GOAL_MAX_CHARS: usize = 4000;

/// The most outputs one step may own, and the most inputs it may take.
pub const STEP_OUTPUTS_MAX: usize = 8;
pub const STEP_INPUTS_MAX: usize = 16;

/// The highest limits a plan may set across its steps.
pub const PLAN_MODEL_CALLS_MAX: u32 = 1_000;
pub const PLAN_TOKENS_MAX: u64 = 10_000_000;
pub const PLAN_REWORK_ROUNDS_MAX: u32 = 3;
pub const PLAN_DEADLINE_MAX_MS: i64 = 7 * 24 * 3_600_000;

/// The most bytes a plan version's steps take, as JSON (sixth independent review, 29 Nov
/// 2026): a plan as people write them is a few KiB.
pub const PLAN_VERSION_MAX_BYTES: usize = 256 * 1024;

/// The longest reason a step or plan run records, in characters.
const REASON_MAX_CHARS: usize = 1_000;

/// One step of a plan version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanStep {
    /// Lower-case letters, digits and `-`, 1 to 40 characters, unique in the plan.
    pub key: String,
    pub agent_id: String,
    /// The agent's version the person saw when this version was written.
    pub agent_version: u32,
    /// The goal of the step's task.
    pub goal: String,
    /// `{"config": {...}, "acceptance": ...}`: the person's choices for the step's task.
    pub task: Value,
    /// The steps that must succeed before this one starts.
    pub waits_for: Vec<String>,
    /// The outputs it takes from earlier steps, each as the exact version that step wrote.
    pub inputs: Vec<StepInput>,
    /// The artifact paths it owns: the only ones its run may write (M6 T6.2).
    pub outputs: Vec<String>,
    /// The steps it checks, as their coordinator (M6 T6.4): each one it waits for directly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coordinates: Vec<String>,
    /// The tools its task resolved to when this version was written, each with its class: what
    /// the native confirmation of a run shows. Core holds a step whose task resolves to other
    /// tools when it starts (third independent review, 28 Nov 2026).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<StepTool>,
    /// When the step fans out (M6 T6.6): its items, each its own task and runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_out: Option<FanOut>,
}

/// A fan-out (M6 T6.6; ADR-034 §4; Silviu, 5 Dec 2026): the step's brief over each item of a list
/// (one per document, one per question), each item its own task and runs. An item reaches its
/// run only as data, never inside the brief, as its coordinator may add one. Each item owns the
/// step's outputs with `{n}` as its number, so no two items own one output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FanOut {
    /// The items, in order: item n is the n-th.
    pub items: Vec<String>,
    /// The most items it may have, those its coordinator adds included.
    pub max_items: u32,
    /// Its items are the documents a sync added or changed, the sync named when the plan starts
    /// (M9 T9.8; Silviu, 21 Dec 2026); the version lists none. A version that does not say so
    /// reads, and is digested, as before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_sync: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// The paths item `item` of a fan-out step owns: the step's outputs with `{n}` as its number.
pub fn item_outputs(step: &PlanStep, item: u32) -> Vec<String> {
    step.outputs
        .iter()
        .map(|path| path.replace(ITEM_MARK, &item.to_string()))
        .collect()
}

/// A tool a step's task may use, as recorded in a plan version: which tool it is, what it may
/// do and where it acts (fourth independent review, 28 Nov 2026: an id alone could name another
/// server's tool once a server's name was free again).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepTool {
    pub tool_id: String,
    /// Its version: a built-in's own, an MCP tool's reviewed digest. Empty in a version written
    /// before Delego recorded it (fifth independent review, 28 Nov 2026): such a version still
    /// reads, and since no tool resolved now has an empty version, Core holds its steps.
    #[serde(default)]
    pub version: String,
    /// `R0` to `R4`.
    pub class: String,
    /// Its request leaves this computer.
    #[serde(default)]
    pub egress: bool,
    /// The account or tool server it acts on, by id, as Core pins it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<String>,
    /// That account's or server's one destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
}

/// An output a step takes from an earlier step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepInput {
    /// The step that owns it.
    pub step: String,
    /// The path that step owns.
    pub path: String,
}

/// A plan's limits, across all its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanLimits {
    pub model_calls: u32,
    pub total_tokens: u64,
    /// How many times the coordinator may send a step back (M6 T6.4).
    pub rework_rounds: u32,
    /// How long a run of the plan may take, from its start.
    pub deadline_ms: i64,
}

/// What one version of a plan says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanFields {
    pub name: String,
    pub steps: Vec<PlanStep>,
    pub limits: PlanLimits,
}

/// One version of a plan, as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRecord {
    pub id: String,
    pub version: u32,
    pub workspace_id: String,
    pub fields: PlanFields,
    pub created_at: Timestamp,
    /// Who proposed this version (M6 T6.7).
    pub origin: PlanOrigin,
}

/// Who proposed a plan version (M6 T6.7; ADR-034 §1). Every version is a draft until the person
/// approves a run of it in the native confirmation, whoever proposed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanOrigin {
    /// The person wrote it (Workflows, or a file through `ctl`).
    Person,
    /// A planning agent's run proposed it from the person's goal, and the person saved it. The
    /// run succeeded and could read nothing ([`add_proposed_plan`]).
    Planner { run_id: String },
    /// A coordinator step proposed it as a change, in a run of an earlier version.
    Coordinator {
        plan_run_id: String,
        step: String,
        run_id: String,
    },
}

impl PlanOrigin {
    fn kind(&self) -> &'static str {
        match self {
            PlanOrigin::Person => "PERSON",
            PlanOrigin::Planner { .. } => "PLANNER",
            PlanOrigin::Coordinator { .. } => "COORDINATOR",
        }
    }

    fn json(&self) -> Value {
        match self {
            PlanOrigin::Person => json!({"by": "PERSON"}),
            PlanOrigin::Planner { run_id } => json!({"by": "PLANNER", "run_id": run_id}),
            PlanOrigin::Coordinator {
                plan_run_id,
                step,
                run_id,
            } => json!({"by": "COORDINATOR", "plan_run_id": plan_run_id, "step": step,
                         "run_id": run_id}),
        }
    }
}

/// A plan run's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanRunStatus {
    /// Core starts its steps.
    Running,
    /// A step failed or a limit was spent: the person decides (try the step again, or stop).
    Waiting,
    /// Stopped by the person or by Core.
    Stopped,
    /// Every step succeeded.
    Succeeded,
}

impl PlanRunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanRunStatus::Running => "RUNNING",
            PlanRunStatus::Waiting => "WAITING",
            PlanRunStatus::Stopped => "STOPPED",
            PlanRunStatus::Succeeded => "SUCCEEDED",
        }
    }

    fn parse(text: &str) -> Option<PlanRunStatus> {
        [
            PlanRunStatus::Running,
            PlanRunStatus::Waiting,
            PlanRunStatus::Stopped,
            PlanRunStatus::Succeeded,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }

    /// Whether the plan run has ended.
    pub fn ended(self) -> bool {
        matches!(self, PlanRunStatus::Stopped | PlanRunStatus::Succeeded)
    }
}

/// A step's status in a plan run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Stopped,
    /// Sent back by its coordinator: its next run has not started (M6 T6.4).
    Rework,
    /// A coordinator whose run ended after sending work back: it runs again once that work
    /// succeeded (M6 T6.4).
    Again,
}

impl StepStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            StepStatus::Pending => "PENDING",
            StepStatus::Running => "RUNNING",
            StepStatus::Succeeded => "SUCCEEDED",
            StepStatus::Failed => "FAILED",
            StepStatus::Stopped => "STOPPED",
            StepStatus::Rework => "REWORK",
            StepStatus::Again => "AGAIN",
        }
    }

    fn parse(text: &str) -> Option<StepStatus> {
        [
            StepStatus::Pending,
            StepStatus::Running,
            StepStatus::Succeeded,
            StepStatus::Failed,
            StepStatus::Stopped,
            StepStatus::Rework,
            StepStatus::Again,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

/// The exact version of an output a step owns, recorded when it succeeds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepOutput {
    pub path: String,
    pub artifact_id: String,
    pub version: u32,
    /// Hex SHA-256 of the artifact's bytes.
    pub sha256: String,
    pub data_class: String,
}

/// How a step ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepClose {
    /// Its run succeeded and its checks passed, with the exact version of each output it owns.
    Succeeded(Vec<StepOutput>),
    /// Its run did not succeed, or its checks did not pass; the reason says which.
    Failed(String),
}

/// A step of a plan run, as stored, with its task's runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRecord {
    pub key: String,
    pub status: StepStatus,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    pub acts_outside: bool,
    pub outputs: Vec<StepOutput>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// Its task's runs, oldest first; a fan-out step's items' runs, item after item.
    pub runs: Vec<String>,
    /// The status of the latest of them (none for a fan-out step: each item has its own).
    pub latest_run_status: Option<String>,
    /// Whether it fans out (M6 T6.6): it has no task of its own then; its items do.
    pub fan_out: bool,
    /// A fan-out step's items, in order.
    pub items: Vec<ItemRecord>,
}

/// An item of a fan-out step of a plan run, as stored, with its task's runs (M6 T6.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRecord {
    /// Its number, from 1.
    pub item: u32,
    /// What it is about, shown to its run only as data.
    pub text: String,
    /// `plan`, or the key of the coordinator step that added it.
    pub added_by: String,
    pub status: StepStatus,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    pub outputs: Vec<StepOutput>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// Its task's runs, oldest first.
    pub runs: Vec<String>,
    /// The status of the latest of them.
    pub latest_run_status: Option<String>,
}

/// A plan run, as stored, with its steps in the version's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRunRecord {
    pub id: String,
    pub workspace_id: String,
    pub plan_id: String,
    pub version: u32,
    pub status: PlanRunStatus,
    pub status_reason: Option<String>,
    pub approved_by: String,
    pub started_at: i64,
    pub deadline_at: i64,
    pub ended_at: Option<i64>,
    /// The ready step its coordinator chose to start next, until it starts (M6 T6.4).
    pub next_step: Option<String>,
    pub steps: Vec<StepRecord>,
}

fn invalid(reason: impl Into<String>) -> LedgerError {
    LedgerError::InvalidOperation(reason.into())
}

// ---- Checking a version -------------------------------------------------------------------

fn text_field(what: &str, value: &str, max: usize, lines: bool) -> Result<(), LedgerError> {
    if value.trim().is_empty() {
        return Err(invalid(format!("a plan needs a {what}")));
    }
    let controls = value
        .chars()
        .any(|c| c.is_control() && !(lines && c == '\n'));
    if value.chars().count() > max || controls {
        return Err(invalid(format!(
            "a plan's {what}: at most {max} characters, no control characters"
        )));
    }
    Ok(())
}

fn check_key(key: &str) -> Result<(), LedgerError> {
    let shaped = (1..=40).contains(&key.len())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !shaped {
        return Err(invalid(format!(
            "a step's key is 1 to 40 lower-case letters, digits or `-`: `{key}`"
        )));
    }
    // Invariant (M8 T8.9): an item records `plan` as who added it when it comes from the plan's
    // own list, else the key of the coordinator step that added it. No step takes that name, so
    // a coordinator's item (its model's text) is never read as one the person wrote.
    if key == ITEMS_OF_THE_PLAN {
        return Err(invalid(
            "a step's key is never `plan`: `plan` names the plan's own list of items",
        ));
    }
    Ok(())
}

/// Who added an item of the plan's own list (`plan_run_items.added_by`); a coordinator's item
/// names its step.
pub const ITEMS_OF_THE_PLAN: &str = "plan";

/// How an item a sync gave a fan-out names who added it (M9 T9.8): this, then the sync's id.
/// Invariant (independent review of T9.8, finding 1): a sync's item is a repository's text, so
/// it is never recorded as the plan's own list, and no step's key holds a `:`, so it is never
/// read as a coordinator's either.
pub const ITEMS_OF_A_SYNC: &str = "sync:";

/// Who added the items sync `sync` gave a fan-out (`plan_run_items.added_by`).
pub fn items_of_a_sync(sync: &str) -> String {
    format!("{ITEMS_OF_A_SYNC}{sync}")
}

fn check_output_path(step: &str, path: &str) -> Result<(), LedgerError> {
    let checked = check_logical_path(path)
        .map_err(|error| invalid(format!("step `{step}`'s output `{path}`: {error}")))?;
    if checked.as_str() != path {
        return Err(invalid(format!(
            "step `{step}`'s output `{path}` is written with `/` between its parts"
        )));
    }
    Ok(())
}

fn check_limits(limits: &PlanLimits) -> Result<(), LedgerError> {
    if !(1..=PLAN_MODEL_CALLS_MAX).contains(&limits.model_calls) {
        return Err(invalid(format!(
            "a plan's model calls are 1 to {PLAN_MODEL_CALLS_MAX}"
        )));
    }
    if !(1..=PLAN_TOKENS_MAX).contains(&limits.total_tokens) {
        return Err(invalid(format!(
            "a plan's total tokens are 1 to {PLAN_TOKENS_MAX}"
        )));
    }
    if limits.rework_rounds > PLAN_REWORK_ROUNDS_MAX {
        return Err(invalid(format!(
            "a plan's rework rounds are 0 to {PLAN_REWORK_ROUNDS_MAX}"
        )));
    }
    if !(60_000..=PLAN_DEADLINE_MAX_MS).contains(&limits.deadline_ms) {
        return Err(invalid(
            "a plan's deadline is one minute to seven days after its start",
        ));
    }
    Ok(())
}

fn check_step_fields(step: &PlanStep) -> Result<(), LedgerError> {
    check_key(&step.key)?;
    text_field("step's agent", &step.agent_id, 128, false)?;
    if step.agent_version == 0 {
        return Err(invalid(format!(
            "step `{}` names its agent's version, from 1",
            step.key
        )));
    }
    text_field("step's goal", &step.goal, STEP_GOAL_MAX_CHARS, true)?;
    if !step.task.get("config").is_some_and(Value::is_object) {
        return Err(invalid(format!(
            "step `{}`'s task has a `config` object",
            step.key
        )));
    }
    if step.outputs.len() > STEP_OUTPUTS_MAX || step.inputs.len() > STEP_INPUTS_MAX {
        return Err(invalid(format!(
            "step `{}`: at most {STEP_OUTPUTS_MAX} outputs and {STEP_INPUTS_MAX} inputs",
            step.key
        )));
    }
    let mut owned = BTreeSet::new();
    for path in &step.outputs {
        let marks = path.matches(ITEM_MARK).count();
        match (&step.fan_out, marks) {
            (Some(_), 1) => check_output_path(&step.key, &path.replace(ITEM_MARK, "1"))?,
            (Some(_), _) => {
                return Err(invalid(format!(
                    "step `{}` fans out: each of its outputs names its item with `{ITEM_MARK}` \
                     once: `{path}`",
                    step.key
                )));
            }
            (None, 0) => check_output_path(&step.key, path)?,
            (None, _) => {
                return Err(invalid(format!(
                    "only a fan-out step's outputs name `{ITEM_MARK}`: step `{}` owns `{path}`",
                    step.key
                )));
            }
        }
        if !owned.insert(path.to_lowercase()) {
            return Err(invalid(format!("step `{}` owns `{path}` twice", step.key)));
        }
    }
    if let Some(fan_out) = &step.fan_out {
        check_fan_out(step, fan_out)?;
    }
    Ok(())
}

/// A fan-out (M6 T6.6; ADR-034 §4): from 1 item to its limit, a limit of at most
/// [`PLAN_FAN_OUT_ITEMS_MAX`]; each item plain text; outputs for each item to own, or none (M8
/// T8.9). Invariant: its tools stay up to R2, as only such steps run beside others; it
/// coordinates nothing, and takes no fan-out's items' outputs (only a step after a fan-out
/// merges them).
fn check_fan_out(step: &PlanStep, fan_out: &FanOut) -> Result<(), LedgerError> {
    if fan_out.max_items == 0 || fan_out.max_items as usize > PLAN_FAN_OUT_ITEMS_MAX {
        return Err(invalid(format!(
            "step `{}` fans out over at least 1 item and at most {PLAN_FAN_OUT_ITEMS_MAX}",
            step.key
        )));
    }
    // M9 T9.8: a fan-out over a sync's documents lists none; they are named when it starts.
    if fan_out.from_sync && !fan_out.items.is_empty() {
        return Err(invalid(format!(
            "step `{}` takes its items from a sync: it lists none",
            step.key
        )));
    }
    if !fan_out.from_sync && fan_out.items.is_empty() {
        return Err(invalid(format!(
            "step `{}` fans out: it has from 1 item to its limit",
            step.key
        )));
    }
    if fan_out.items.len() > fan_out.max_items as usize {
        return Err(invalid(format!(
            "step `{}` lists more items than its limit of {}",
            step.key, fan_out.max_items
        )));
    }
    for item in &fan_out.items {
        text_field("fan-out item", item, FAN_OUT_ITEM_MAX_CHARS, false)?;
    }
    // A fan-out may own no output (M8 T8.9; Silviu, 13 Dec 2026): its runs' work is then what
    // they record, such as proposals for the person, and no later step can take anything from
    // it, as a step takes only outputs another owns. Its items still count in the plan's bound.
    // Independent review of T6.6 (finding 1): two outputs can give two items, or one item
    // twice, the same path (`notes/{n}.md` and `notes/1{n}.md` both give `notes/11.md`).
    // Invariant: no path is owned twice in the step, compared without case as Windows does.
    let mut owned: BTreeSet<String> = BTreeSet::new();
    for path in owned_paths(step) {
        if !owned.insert(path.to_lowercase()) {
            return Err(invalid(format!(
                "step `{}`'s items would own `{path}` twice: each item's outputs must differ \
                 from every other item's",
                step.key
            )));
        }
    }
    if let Some(tool) = step
        .tools
        .iter()
        .find(|tool| !matches!(tool.class.as_str(), "R0" | "R1" | "R2"))
    {
        return Err(invalid(format!(
            "a fan-out step's tools stay up to R2: step `{}` may use `{}` ({})",
            step.key, tool.tool_id, tool.class
        )));
    }
    if !step.coordinates.is_empty() {
        return Err(invalid(format!(
            "a fan-out step coordinates nothing: step `{}`",
            step.key
        )));
    }
    if step
        .inputs
        .iter()
        .any(|input| input.path.contains(ITEM_MARK))
    {
        return Err(invalid(format!(
            "a fan-out step takes no fan-out's outputs: step `{}`",
            step.key
        )));
    }
    Ok(())
}

/// Every step a step waits for, directly or through others. Assumes no cycle.
fn ancestors<'a>(key: &str, waits: &BTreeMap<&'a str, Vec<&'a str>>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut next: Vec<&str> = waits.get(key).cloned().unwrap_or_default();
    while let Some(step) = next.pop() {
        if found.insert(step) {
            next.extend(waits.get(step).cloned().unwrap_or_default());
        }
    }
    found
}

/// Refuses a cycle: Kahn's order must reach every step.
fn check_no_cycle(waits: &BTreeMap<&str, Vec<&str>>) -> Result<(), LedgerError> {
    let mut left: BTreeMap<&str, usize> = waits.iter().map(|(k, w)| (*k, w.len())).collect();
    let mut ready: Vec<&str> = left
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut ordered = 0;
    while let Some(done) = ready.pop() {
        ordered += 1;
        for (key, waited) in waits {
            if waited.contains(&done) {
                let count = left.get_mut(key).expect("every key counted");
                *count -= 1;
                if *count == 0 {
                    ready.push(key);
                }
            }
        }
    }
    if ordered != waits.len() {
        return Err(invalid("the plan's steps wait for each other in a cycle"));
    }
    Ok(())
}

/// Checks that a version's steps can work together (ADR-034 §1). Pure: Core calls it too, to
/// explain a refusal before it writes.
pub fn check_plan(fields: &PlanFields) -> Result<(), LedgerError> {
    text_field("name", &fields.name, PLAN_NAME_MAX_CHARS, false)?;
    // Sixth independent review, 29 Nov 2026 (finding B): its answers stay far below one
    // message's limit, whatever its steps say.
    let size = serde_json::to_vec(&fields.steps)
        .map_err(|_| invalid("a plan's steps"))?
        .len();
    if size > PLAN_VERSION_MAX_BYTES {
        return Err(invalid(format!(
            "a plan version is at most {} KiB of steps, not {} KiB",
            PLAN_VERSION_MAX_BYTES / 1024,
            size.div_ceil(1024)
        )));
    }
    check_limits(&fields.limits)?;
    if fields.steps.is_empty() {
        return Err(invalid("a plan has at least one step"));
    }
    if fields.steps.len() > PLAN_STEPS_MAX {
        return Err(invalid(format!(
            "a plan has at most {PLAN_STEPS_MAX} steps"
        )));
    }
    let mut by_key: BTreeMap<&str, &PlanStep> = BTreeMap::new();
    for step in &fields.steps {
        check_step_fields(step)?;
        if by_key.insert(step.key.as_str(), step).is_some() {
            return Err(invalid(format!("two steps named `{}`", step.key)));
        }
    }
    // Invariant: one plan run's record stays bounded. Each item counts once for each output it
    // owns, and once when it owns none (M8 T8.9), so the bound holds the items as before.
    let item_outputs: usize = fields
        .steps
        .iter()
        .filter_map(|step| {
            step.fan_out
                .as_ref()
                .map(|fan_out| step.outputs.len().max(1) * fan_out.max_items as usize)
        })
        .sum();
    if item_outputs > PLAN_FAN_OUT_OUTPUTS_MAX {
        return Err(invalid(format!(
            "a plan's fan-out items own at most {PLAN_FAN_OUT_OUTPUTS_MAX} outputs together, \
             an item that owns none counting as one (each fan-out step's outputs, at least 1, \
             times its limit of items), not {item_outputs}"
        )));
    }
    let mut waits: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for step in &fields.steps {
        let mut named = BTreeSet::new();
        for waited in &step.waits_for {
            if waited == &step.key {
                return Err(invalid(format!("step `{}` waits for itself", step.key)));
            }
            if !by_key.contains_key(waited.as_str()) {
                return Err(invalid(format!(
                    "step `{}` waits for no step `{waited}`",
                    step.key
                )));
            }
            if !named.insert(waited.as_str()) {
                return Err(invalid(format!(
                    "step `{}` names `{waited}` twice",
                    step.key
                )));
            }
        }
        waits.insert(step.key.as_str(), named.into_iter().collect());
    }
    check_no_cycle(&waits)?;
    check_coordinators(&fields.steps, &by_key)?;
    let before: BTreeMap<&str, BTreeSet<&str>> = waits
        .keys()
        .map(|key| (*key, ancestors(key, &waits)))
        .collect();
    for step in &fields.steps {
        check_inputs(step, &by_key, &before[step.key.as_str()])?;
    }
    check_users_wait_for_coordinators(&fields.steps, &before)?;
    check_owners(&fields.steps, &before)
}

/// A coordinator checks only steps it waits for directly, never itself nor another
/// coordinator, and each step has at most one coordinator (M6 T6.4).
fn check_coordinators(
    steps: &[PlanStep],
    by_key: &BTreeMap<&str, &PlanStep>,
) -> Result<(), LedgerError> {
    let coordinators: BTreeSet<&str> = steps
        .iter()
        .filter(|step| !step.coordinates.is_empty())
        .map(|step| step.key.as_str())
        .collect();
    let mut coordinated_by: BTreeMap<&str, &str> = BTreeMap::new();
    for step in steps.iter().filter(|step| !step.coordinates.is_empty()) {
        for target in &step.coordinates {
            if target == &step.key {
                return Err(invalid(format!("step `{}` coordinates itself", step.key)));
            }
            if !by_key.contains_key(target.as_str()) {
                return Err(invalid(format!(
                    "step `{}` coordinates no step `{target}`",
                    step.key
                )));
            }
            if !step.waits_for.contains(target) {
                return Err(invalid(format!(
                    "step `{}` coordinates only steps it waits for: `{target}` is not one",
                    step.key
                )));
            }
            if coordinators.contains(target.as_str()) {
                return Err(invalid(format!(
                    "a coordinator is not coordinated: `{target}` coordinates other steps"
                )));
            }
            if let Some(other) = coordinated_by.insert(target.as_str(), step.key.as_str()) {
                return Err(invalid(format!(
                    "`{target}` has two coordinators: `{other}` and `{}`",
                    step.key
                )));
            }
        }
    }
    Ok(())
}

/// Invariant (independent review, 27 Nov 2026, finding 4): a step that uses a coordinated step
/// (waits for it, directly or through others, or takes its output) also waits for that step's
/// coordinator, so it never starts on a version the coordinator may still send back.
fn check_users_wait_for_coordinators(
    steps: &[PlanStep],
    before: &BTreeMap<&str, BTreeSet<&str>>,
) -> Result<(), LedgerError> {
    for coordinator in steps.iter().filter(|step| !step.coordinates.is_empty()) {
        for checked in &coordinator.coordinates {
            for user in steps {
                if user.key == coordinator.key {
                    continue;
                }
                let ancestors = &before[user.key.as_str()];
                if ancestors.contains(checked.as_str())
                    && !ancestors.contains(coordinator.key.as_str())
                {
                    return Err(invalid(format!(
                        "step `{}` uses `{checked}`, which `{}` checks: it must wait for `{}` too",
                        user.key, coordinator.key, coordinator.key
                    )));
                }
            }
        }
    }
    Ok(())
}

fn check_inputs(
    step: &PlanStep,
    by_key: &BTreeMap<&str, &PlanStep>,
    before: &BTreeSet<&str>,
) -> Result<(), LedgerError> {
    for input in &step.inputs {
        let Some(owner) = by_key.get(input.step.as_str()) else {
            return Err(invalid(format!(
                "step `{}` takes an output of no step `{}`",
                step.key, input.step
            )));
        };
        if !before.contains(input.step.as_str()) {
            return Err(invalid(format!(
                "step `{}` takes an output of `{}`, which it does not wait for",
                step.key, input.step
            )));
        }
        if !owner.outputs.contains(&input.path) {
            return Err(invalid(format!(
                "step `{}` takes `{}` from `{}`, but `{}` does not own `{}`",
                step.key, input.path, input.step, input.step, input.path
            )));
        }
    }
    Ok(())
}

/// The paths a step may own in a run: a fan-out step's for each item up to its limit.
fn owned_paths(step: &PlanStep) -> Vec<String> {
    match &step.fan_out {
        Some(fan_out) => (1..=fan_out.max_items)
            .flat_map(|item| item_outputs(step, item))
            .collect(),
        None => step.outputs.clone(),
    }
}

/// Two steps may run at once when neither waits for the other, directly or through others; they
/// never own the same output (compared without case, as Windows compares file names).
fn check_owners(
    steps: &[PlanStep],
    before: &BTreeMap<&str, BTreeSet<&str>>,
) -> Result<(), LedgerError> {
    for (index, first) in steps.iter().enumerate() {
        for second in &steps[index + 1..] {
            let ordered = before[second.key.as_str()].contains(first.key.as_str())
                || before[first.key.as_str()].contains(second.key.as_str());
            if ordered {
                continue;
            }
            let theirs = owned_paths(second);
            for path in &owned_paths(first) {
                let shared = theirs
                    .iter()
                    .any(|other| other.to_lowercase() == path.to_lowercase());
                if shared {
                    return Err(invalid(format!(
                        "steps `{}` and `{}` may run at once and both own `{path}`",
                        first.key, second.key
                    )));
                }
            }
        }
    }
    Ok(())
}

// ---- Plans ---------------------------------------------------------------------------------

const PLAN_COLUMNS: &str = "id, version, workspace_id, name, steps_json, limits_json, created_at, \
                            origin, origin_run_id, origin_plan_run_id, origin_step";

fn bad(what: &str) -> delego_storage::rusqlite::Error {
    delego_storage::rusqlite::Error::InvalidColumnType(
        0,
        what.to_string(),
        delego_storage::rusqlite::types::Type::Text,
    )
}

fn read_origin(row: &Row<'_>) -> Result<PlanOrigin, delego_storage::rusqlite::Error> {
    let kind: String = row.get(7)?;
    let run: Option<String> = row.get(8)?;
    let plan_run: Option<String> = row.get(9)?;
    let step: Option<String> = row.get(10)?;
    Ok(match (kind.as_str(), run, plan_run, step) {
        ("PERSON", None, None, None) => PlanOrigin::Person,
        ("PLANNER", Some(run_id), None, None) => PlanOrigin::Planner { run_id },
        ("COORDINATOR", Some(run_id), Some(plan_run_id), Some(step)) => PlanOrigin::Coordinator {
            plan_run_id,
            step,
            run_id,
        },
        _ => return Err(bad("origin")),
    })
}

fn read_plan(row: &Row<'_>) -> Result<PlanRecord, delego_storage::rusqlite::Error> {
    let steps: String = row.get(4)?;
    let limits: String = row.get(5)?;
    Ok(PlanRecord {
        id: row.get(0)?,
        version: row.get(1)?,
        workspace_id: row.get(2)?,
        fields: PlanFields {
            name: row.get(3)?,
            steps: serde_json::from_str(&steps).map_err(|_| bad("steps_json"))?,
            limits: serde_json::from_str(&limits).map_err(|_| bad("limits_json"))?,
        },
        created_at: Timestamp::from_unix_millis(row.get(6)?),
        origin: read_origin(row)?,
    })
}

fn plan_version_in(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
) -> Result<Option<PlanRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {PLAN_COLUMNS} FROM plans
                 WHERE id = ?1 AND version = ?2 AND workspace_id = ?3"
            ),
            params![id, version, workspace.to_string()],
            read_plan,
        )
        .optional()?)
}

fn latest_plan_in(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<PlanRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT {PLAN_COLUMNS} FROM plans WHERE id = ?1 AND workspace_id = ?2
                 ORDER BY version DESC LIMIT 1"
            ),
            params![id, workspace.to_string()],
            read_plan,
        )
        .optional()?)
}

fn no_plan(id: &str) -> LedgerError {
    invalid(format!("no plan `{id}`"))
}

fn steps_json(steps: &[PlanStep]) -> Result<String, LedgerError> {
    serde_json::to_string(steps).map_err(|error| invalid(format!("a plan's steps: {error}")))
}

fn limits_json(limits: &PlanLimits) -> Result<String, LedgerError> {
    serde_json::to_string(limits).map_err(|error| invalid(format!("a plan's limits: {error}")))
}

/// What the events of a version say.
fn plan_payload(record: &PlanRecord) -> Value {
    json!({
        "plan_id": record.id,
        "version": record.version,
        "name": record.fields.name,
        "steps": record.fields.steps,
        "limits": record.fields.limits,
        "origin": record.origin.json(),
    })
}

fn insert_plan(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    id: &str,
    version: u32,
    fields: &PlanFields,
    origin: &PlanOrigin,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let (run, plan_run, step) = match origin {
        PlanOrigin::Person => (None, None, None),
        PlanOrigin::Planner { run_id } => (Some(run_id.as_str()), None, None),
        PlanOrigin::Coordinator {
            plan_run_id,
            step,
            run_id,
        } => (
            Some(run_id.as_str()),
            Some(plan_run_id.as_str()),
            Some(step.as_str()),
        ),
    };
    tx.execute(
        "INSERT INTO plans (id, version, workspace_id, name, steps_json, limits_json, created_at,
                            origin, origin_run_id, origin_plan_run_id, origin_step)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            version,
            workspace.to_string(),
            fields.name,
            steps_json(&fields.steps)?,
            limits_json(&fields.limits)?,
            now.unix_millis(),
            origin.kind(),
            run,
            plan_run,
            step
        ],
    )?;
    Ok(())
}

/// Adds a plan as version 1, with the event `plan.added`.
pub fn add_plan(
    database: &Database,
    workspace: WorkspaceId,
    id: PlanId,
    fields: PlanFields,
    event_id: EventId,
    now: Timestamp,
) -> Result<PlanRecord, LedgerError> {
    check_plan(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM plans WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if taken {
            return Err(invalid(format!("a plan `{id}` exists")));
        }
        insert_plan(tx, workspace, &id, 1, &fields, &PlanOrigin::Person, now)?;
        let record = latest_plan_in(tx, workspace, &id)?.ok_or_else(|| no_plan(&id))?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "plan.added",
            &plan_payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// The owner of a task the person gave (the desktop or `ctl`), as Core records it.
pub const PERSON_OWNER: &str = "user";

/// The one tool a planning run may have: it writes the run's proposal and reads nothing.
pub const PROPOSAL_TOOL: &str = "artifact.write";

/// What a run could have read besides the person's goal and what Core wrote for it, if anything
/// (M6 T6.7): a tool other than [`PROPOSAL_TOOL`], the person's kept memory, a handed-over
/// artifact or a plan's board and notes. None for a planning run.
fn could_read(pinned: &Value) -> Option<&'static str> {
    let only_writes = pinned["tools"].as_array().is_none_or(|tools| {
        tools
            .iter()
            .all(|tool| tool.as_str() == Some(PROPOSAL_TOOL))
    });
    if !only_writes {
        return Some("through a tool other than `artifact.write`");
    }
    if pinned["memory"]
        .as_array()
        .is_some_and(|kept| !kept.is_empty())
    {
        return Some("the person's kept memory");
    }
    if !pinned["handover"].is_null() {
        return Some("a handed-over artifact");
    }
    if !pinned["plan"].is_null() {
        return Some("a plan's board and notes");
    }
    None
}

/// Saves a planning run's proposal as version 1 of a new plan, a draft, with `plan.added`
/// (M6 T6.7; Silviu, 5 Dec 2026: the person saves it). Invariants: `run` is a run of this
/// workspace that SUCCEEDED, no plan step, and could read nothing but the person's goal and what
/// Core wrote for it ([`could_read`]), so the proposal was made before any untrusted data was
/// read; one plan per run; the version records the run that proposed it. Core checks the steps
/// as for any version before; nothing runs until the person approves a run of it.
pub fn add_proposed_plan(
    database: &Database,
    workspace: WorkspaceId,
    id: PlanId,
    fields: PlanFields,
    run: RunId,
    event_id: EventId,
    now: Timestamp,
) -> Result<PlanRecord, LedgerError> {
    check_plan(&fields)?;
    let id = id.to_string();
    let run = run.to_string();
    database.writer().transact(move |tx| {
        let found: Option<(String, String, String)> = tx
            .query_row(
                "SELECT r.status, r.pinned_config_json, t.owner FROM runs r
                 JOIN tasks t ON t.id = r.task_id
                 WHERE r.id = ?1 AND t.workspace_id = ?2",
                params![run, workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((status, pinned, owner)) = found else {
            return Err(invalid(format!("no run `{run}` in this workspace")));
        };
        if status != "SUCCEEDED" {
            return Err(invalid(format!(
                "run `{run}` has not succeeded: only a finished proposal is saved"
            )));
        }
        let in_plan: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM plan_run_tasks v JOIN runs r ON r.task_id = v.task_id
                            WHERE r.id = ?1)",
            params![run],
            |row| row.get(0),
        )?;
        if in_plan {
            return Err(invalid(format!(
                "run `{run}` is a plan step: only a planning run's proposal is saved"
            )));
        }
        // Independent review of T6.7 (finding 4): a routine's firing names files that came from
        // outside in its goal; only the person's own task proposes a plan.
        if owner != PERSON_OWNER {
            return Err(invalid(format!(
                "run `{run}` is not the person's own task: only that proposes a plan"
            )));
        }
        let pinned: Value =
            serde_json::from_str(&pinned).map_err(|_| invalid("a run's stored configuration"))?;
        if let Some(what) = could_read(&pinned) {
            return Err(invalid(format!(
                "run `{run}` could read {what}: a plan is proposed only before anything \
                 untrusted is read"
            )));
        }
        check_classes_at_least(&fields, pinned["data_class"].as_str().unwrap_or(""))?;
        let saved: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM plans WHERE origin = 'PLANNER' AND origin_run_id = ?1)",
            params![run],
            |row| row.get(0),
        )?;
        if saved {
            return Err(invalid(format!("run `{run}`'s proposal is already saved")));
        }
        let taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM plans WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if taken {
            return Err(invalid(format!("a plan `{id}` exists")));
        }
        let origin = PlanOrigin::Planner {
            run_id: run.clone(),
        };
        insert_plan(tx, workspace, &id, 1, &fields, &origin, now)?;
        let record = latest_plan_in(tx, workspace, &id)?.ok_or_else(|| no_plan(&id))?;
        append_with_payload(
            tx,
            event_id,
            StreamId::Workspace(workspace),
            "plan.added",
            &plan_payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// A change a coordinator proposed to its plan (M6 T6.7), as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalRecord {
    pub plan_run_id: String,
    pub seq: i64,
    /// The coordinator step that proposed it.
    pub by_step: String,
    pub run_id: String,
    /// The plan its model wrote, as JSON text: data, never instructions.
    pub definition: String,
    /// The class of the coordinator's run that proposed it: no step is saved below it.
    pub data_class: String,
    /// `PENDING`, `SAVED` or `REFUSED`.
    pub status: String,
    /// The version it became.
    pub version: Option<u32>,
    /// Why Core refused it.
    pub reason: Option<String>,
    pub created_at: i64,
}

const PROPOSAL_COLUMNS: &str = "x.plan_run_id, x.seq, x.by_step, x.run_id, x.definition_json, \
                                x.status, x.version, x.reason, x.created_at, x.data_class";

fn read_proposal(row: &Row<'_>) -> Result<ProposalRecord, delego_storage::rusqlite::Error> {
    Ok(ProposalRecord {
        plan_run_id: row.get(0)?,
        seq: row.get(1)?,
        by_step: row.get(2)?,
        run_id: row.get(3)?,
        definition: row.get(4)?,
        status: row.get(5)?,
        version: row.get(6)?,
        reason: row.get(7)?,
        created_at: row.get(8)?,
        data_class: row.get(9)?,
    })
}

/// The changes the coordinators of a plan run of the workspace proposed, in order.
pub fn plan_proposals(
    connection: &Connection,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<Vec<ProposalRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PROPOSAL_COLUMNS} FROM plan_proposals x JOIN plan_runs p ON p.id = x.plan_run_id
         WHERE x.plan_run_id = ?1 AND p.workspace_id = ?2 ORDER BY x.seq"
    ))?;
    let rows = statement.query_map(
        params![run.to_string(), workspace.to_string()],
        read_proposal,
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every proposed change of the workspace that Core has not checked yet, oldest first.
pub fn pending_proposals(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<ProposalRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PROPOSAL_COLUMNS} FROM plan_proposals x JOIN plan_runs p ON p.id = x.plan_run_id
         WHERE x.status = 'PENDING' AND p.workspace_id = ?1 ORDER BY x.created_at, x.seq"
    ))?;
    let rows = statement.query_map(params![workspace.to_string()], read_proposal)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Refuses a proposed version with a step below `floor`, the class of the run that proposed it
/// (independent review of T6.7, finding 1; Silviu, 5 Dec 2026: refused). Invariant: what that
/// run read, which its model may have written into a step's task, never reaches a step whose
/// data may go further (a lower class may go to more models and be read by more steps).
pub fn check_classes_at_least(fields: &PlanFields, floor: &str) -> Result<(), LedgerError> {
    let floor_class =
        DataClass::parse(floor).ok_or_else(|| invalid(format!("unknown data class `{floor}`")))?;
    for step in &fields.steps {
        let named = step.task["config"]["data_class"].as_str().unwrap_or("");
        let class = DataClass::parse(named)
            .ok_or_else(|| invalid(format!("step `{}` names no data class", step.key)))?;
        if class < floor_class {
            return Err(invalid(format!(
                "step `{}`'s data class {} is below {}, the class of the run that proposed it: \
                 a proposal never moves what that run read to a lower class",
                step.key,
                class.as_str(),
                floor_class.as_str()
            )));
        }
    }
    Ok(())
}

/// A PENDING proposal of the workspace, in `tx`: its record and its plan run's plan.
fn pending_in(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    seq: i64,
) -> Result<(ProposalRecord, String), LedgerError> {
    let found: Option<(ProposalRecord, String)> = tx
        .query_row(
            &format!(
                "SELECT {PROPOSAL_COLUMNS}, p.plan_id FROM plan_proposals x
                 JOIN plan_runs p ON p.id = x.plan_run_id
                 WHERE x.plan_run_id = ?1 AND x.seq = ?2 AND p.workspace_id = ?3"
            ),
            params![run, seq, workspace.to_string()],
            |row| Ok((read_proposal(row)?, row.get(10)?)),
        )
        .optional()?;
    let (proposal, plan) =
        found.ok_or_else(|| invalid(format!("no proposal {seq} in plan run `{run}`")))?;
    if proposal.status != "PENDING" {
        return Err(invalid(format!(
            "proposal {seq} of plan run `{run}` was already {}",
            proposal.status.to_lowercase()
        )));
    }
    Ok((proposal, plan))
}

/// Saves a coordinator's proposed change, which Core checked, as the plan's next version, a
/// draft that records who proposed it, with `plan.updated` and `plan.proposal_saved` (M6 T6.7).
/// Invariants: only a PENDING proposal of the workspace, once; the plan run that proposed it is
/// never changed.
pub fn save_proposal(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    seq: i64,
    fields: PlanFields,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<PlanRecord, LedgerError> {
    check_plan(&fields)?;
    let run_text = run.to_string();
    let [updated_event, saved_event] = events;
    database.writer().transact(move |tx| {
        let (proposal, plan_id) = pending_in(tx, workspace, &run_text, seq)?;
        check_classes_at_least(&fields, &proposal.data_class)?;
        let current = latest_plan_in(tx, workspace, &plan_id)?.ok_or_else(|| no_plan(&plan_id))?;
        let version = current.version + 1;
        let origin = PlanOrigin::Coordinator {
            plan_run_id: run_text.clone(),
            step: proposal.by_step.clone(),
            run_id: proposal.run_id.clone(),
        };
        insert_plan(tx, workspace, &plan_id, version, &fields, &origin, now)?;
        tx.execute(
            "UPDATE plan_proposals SET status = 'SAVED', version = ?3, decided_at = ?4
             WHERE plan_run_id = ?1 AND seq = ?2",
            params![run_text, seq, version, now.unix_millis()],
        )?;
        let record = latest_plan_in(tx, workspace, &plan_id)?.ok_or_else(|| no_plan(&plan_id))?;
        append_with_payload(
            tx,
            updated_event,
            StreamId::Workspace(workspace),
            "plan.updated",
            &plan_payload(&record),
            now,
        )?;
        append_with_payload(
            tx,
            saved_event,
            StreamId::Plan(run),
            "plan.proposal_saved",
            &json!({"proposal": seq, "version": version}),
            now,
        )?;
        Ok(record)
    })
}

/// Refuses a coordinator's proposed change with Core's reason, with `plan.proposal_refused`
/// (M6 T6.7). Only a PENDING proposal of the workspace, once.
pub fn refuse_proposal(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    seq: i64,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let reason = short(reason);
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        pending_in(tx, workspace, &run_text, seq)?;
        tx.execute(
            "UPDATE plan_proposals SET status = 'REFUSED', reason = ?3, decided_at = ?4
             WHERE plan_run_id = ?1 AND seq = ?2",
            params![run_text, seq, reason, now.unix_millis()],
        )?;
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(run),
            "plan.proposal_refused",
            &json!({"proposal": seq, "reason": reason}),
            now,
        )?;
        Ok(())
    })
}

/// Writes the next version of a plan, with the event `plan.updated`. A plan run of an earlier
/// version goes on as it was approved.
pub fn update_plan(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    fields: PlanFields,
    event_id: EventId,
    now: Timestamp,
) -> Result<PlanRecord, LedgerError> {
    check_plan(&fields)?;
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = latest_plan_in(tx, workspace, &id)?.ok_or_else(|| no_plan(&id))?;
        insert_plan(
            tx,
            workspace,
            &id,
            current.version + 1,
            &fields,
            &PlanOrigin::Person,
            now,
        )?;
        let record = latest_plan_in(tx, workspace, &id)?.ok_or_else(|| no_plan(&id))?;
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "plan.updated",
            &plan_payload(&record),
            now,
        )?;
        Ok(record)
    })
}

/// Every version of one plan of the workspace, oldest first; none for an unknown id.
pub fn plan_versions(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Vec<PlanRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PLAN_COLUMNS} FROM plans WHERE id = ?1 AND workspace_id = ?2 ORDER BY version"
    ))?;
    let rows = statement.query_map(params![id, workspace.to_string()], read_plan)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The latest version of every plan of the workspace, by id.
pub fn plans(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<PlanRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PLAN_COLUMNS} FROM plans p WHERE workspace_id = ?1
           AND version = (SELECT MAX(version) FROM plans q WHERE q.id = p.id)
         ORDER BY id"
    ))?;
    let rows = statement.query_map(params![workspace.to_string()], read_plan)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---- Plan runs -----------------------------------------------------------------------------

fn short(reason: &str) -> String {
    reason
        .chars()
        .filter(|c| !c.is_control())
        .take(REASON_MAX_CHARS)
        .collect()
}

fn read_run_row(row: &Row<'_>) -> Result<PlanRunRecord, delego_storage::rusqlite::Error> {
    let status: String = row.get(4)?;
    Ok(PlanRunRecord {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        plan_id: row.get(2)?,
        version: row.get(3)?,
        status: PlanRunStatus::parse(&status).ok_or_else(|| bad("status"))?,
        status_reason: row.get(5)?,
        approved_by: row.get(6)?,
        started_at: row.get(7)?,
        deadline_at: row.get(8)?,
        ended_at: row.get(9)?,
        next_step: row.get(10)?,
        steps: Vec::new(),
    })
}

const RUN_COLUMNS: &str = "id, workspace_id, plan_id, version, status, status_reason, \
                           approved_by, started_at, deadline_at, ended_at, next_step";

fn runs_of(connection: &Connection, task: &str) -> Result<Vec<(String, String)>, LedgerError> {
    let mut statement =
        connection.prepare("SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid")?;
    let rows = statement.query_map(params![task], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn steps_of(connection: &Connection, plan_run: &str) -> Result<Vec<StepRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT step_key, status, reason, task_id, acts_outside, outputs_json, started_at,
                ended_at, fan_out
         FROM plan_run_steps WHERE plan_run_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map(params![plan_run], |row| {
        let status: String = row.get(1)?;
        let outputs: String = row.get(5)?;
        Ok(StepRecord {
            key: row.get(0)?,
            status: StepStatus::parse(&status).ok_or_else(|| bad("step status"))?,
            reason: row.get(2)?,
            task_id: row.get(3)?,
            acts_outside: row.get::<_, i64>(4)? == 1,
            outputs: serde_json::from_str(&outputs).map_err(|_| bad("outputs_json"))?,
            started_at: row.get(6)?,
            ended_at: row.get(7)?,
            runs: Vec::new(),
            latest_run_status: None,
            fan_out: row.get::<_, i64>(8)? == 1,
            items: Vec::new(),
        })
    })?;
    let mut steps: Vec<StepRecord> = rows.collect::<Result<_, _>>()?;
    for step in &mut steps {
        if let Some(task) = &step.task_id {
            let runs = runs_of(connection, task)?;
            step.latest_run_status = runs.last().map(|(_, status)| status.clone());
            step.runs = runs.into_iter().map(|(id, _)| id).collect();
        }
        if step.fan_out {
            step.items = items_of(connection, plan_run, &step.key)?;
            step.runs = step
                .items
                .iter()
                .flat_map(|item| item.runs.iter().cloned())
                .collect();
        }
    }
    Ok(steps)
}

/// A fan-out step's items, in order, with their tasks' runs.
fn items_of(
    connection: &Connection,
    plan_run: &str,
    key: &str,
) -> Result<Vec<ItemRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT item, text, added_by, status, reason, task_id, outputs_json, started_at, ended_at
         FROM plan_run_items WHERE plan_run_id = ?1 AND step_key = ?2 ORDER BY item",
    )?;
    let rows = statement.query_map(params![plan_run, key], |row| {
        let status: String = row.get(3)?;
        let outputs: String = row.get(6)?;
        Ok(ItemRecord {
            item: row.get(0)?,
            text: row.get(1)?,
            added_by: row.get(2)?,
            status: StepStatus::parse(&status).ok_or_else(|| bad("item status"))?,
            reason: row.get(4)?,
            task_id: row.get(5)?,
            outputs: serde_json::from_str(&outputs).map_err(|_| bad("outputs_json"))?,
            started_at: row.get(7)?,
            ended_at: row.get(8)?,
            runs: Vec::new(),
            latest_run_status: None,
        })
    })?;
    let mut items: Vec<ItemRecord> = rows.collect::<Result<_, _>>()?;
    for item in &mut items {
        if let Some(task) = &item.task_id {
            let runs = runs_of(connection, task)?;
            item.latest_run_status = runs.last().map(|(_, status)| status.clone());
            item.runs = runs.into_iter().map(|(id, _)| id).collect();
        }
    }
    Ok(items)
}

fn plan_run_in(
    connection: &Connection,
    workspace: WorkspaceId,
    run: &str,
) -> Result<Option<PlanRunRecord>, LedgerError> {
    let found = connection
        .query_row(
            &format!("SELECT {RUN_COLUMNS} FROM plan_runs WHERE id = ?1 AND workspace_id = ?2"),
            params![run, workspace.to_string()],
            read_run_row,
        )
        .optional()?;
    match found {
        Some(mut record) => {
            record.steps = steps_of(connection, run)?;
            Ok(Some(record))
        }
        None => Ok(None),
    }
}

fn no_plan_run(run: &str) -> LedgerError {
    invalid(format!("no plan run `{run}`"))
}

/// One plan run of the workspace, with its steps; none for another workspace's.
pub fn plan_run(
    connection: &Connection,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<Option<PlanRunRecord>, LedgerError> {
    plan_run_in(connection, workspace, &run.to_string())
}

/// Every plan run of the workspace, newest first, with its steps.
pub fn plan_runs(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<PlanRunRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {RUN_COLUMNS} FROM plan_runs WHERE workspace_id = ?1
         ORDER BY started_at DESC, id DESC"
    ))?;
    let rows = statement.query_map(params![workspace.to_string()], read_run_row)?;
    let mut found: Vec<PlanRunRecord> = rows.collect::<Result<_, _>>()?;
    for record in &mut found {
        record.steps = steps_of(connection, &record.id)?;
    }
    Ok(found)
}

/// The version `version` of a plan, if a run may start from it (independent review of T6.7,
/// finding 3; Silviu, 5 Dec 2026): the latest version the person wrote or saved, or a change a
/// coordinator proposed after it. Invariant: a proposal never stops the person's own version
/// from running, and a version the person writes later takes over from both.
pub fn runnable_version(
    connection: &Connection,
    workspace: WorkspaceId,
    plan_id: &str,
    version: u32,
) -> Result<PlanRecord, LedgerError> {
    let versions = plan_versions(connection, workspace, plan_id)?;
    let base = versions
        .iter()
        .rev()
        .find(|candidate| !matches!(candidate.origin, PlanOrigin::Coordinator { .. }))
        .map(|candidate| candidate.version)
        .ok_or_else(|| no_plan(plan_id))?;
    let chosen = versions
        .into_iter()
        .find(|candidate| candidate.version == version)
        .ok_or_else(|| invalid(format!("plan `{plan_id}` has no version {version}")))?;
    let proposed_after =
        chosen.version > base && matches!(chosen.origin, PlanOrigin::Coordinator { .. });
    if chosen.version != base && !proposed_after {
        return Err(invalid(format!(
            "version {version} does not run: your latest version is {base}, and only it or a \
             change proposed after it runs"
        )));
    }
    Ok(chosen)
}

/// The items a plan's start takes from a sync (M9 T9.8; Silviu, 21 Dec 2026): for each step whose
/// fan-out takes them from one, an item per document `sync` added or changed, by path, as
/// [`crate::sync_documents`] lists them. Refused with its reason: no sync named for such a step,
/// a sync named for a plan with none, a sync of another workspace or still running, one that
/// added or changed no document, a source of a class above the step's (its documents never
/// reach a step that may send them further), and more documents than the step's limit.
/// Invariant: what a step fans out over is exactly the sync's list, checked as any item is.
pub fn items_from_sync(
    connection: &Connection,
    workspace: WorkspaceId,
    fields: &PlanFields,
    sync: Option<&str>,
) -> Result<BTreeMap<String, Vec<String>>, LedgerError> {
    let takes: Vec<&PlanStep> = fields
        .steps
        .iter()
        .filter(|step| {
            step.fan_out
                .as_ref()
                .is_some_and(|fan_out| fan_out.from_sync)
        })
        .collect();
    let Some(sync) = sync else {
        if let Some(step) = takes.first() {
            return Err(invalid(format!(
                "step `{}` fans out over the documents a sync added or changed: name the sync",
                step.key
            )));
        }
        return Ok(BTreeMap::new());
    };
    if takes.is_empty() {
        return Err(invalid(
            "this plan takes nothing from a sync: start it without one",
        ));
    }
    let synced = crate::sync_sources::sync_documents(connection, workspace, sync)?;
    let source = &synced.source;
    if synced.documents.is_empty() {
        return Err(invalid(format!(
            "sync {} of the source {} added or changed no document: there is nothing to fan \
             out over",
            synced.sync.number, source.name
        )));
    }
    let mut items = Vec::new();
    for document in &synced.documents {
        let item = format!(
            "Document `{}`, version {}, source_id `{}`, from the source {}.",
            document.path, document.version, document.source_id, source.name
        );
        text_field("fan-out item", &item, FAN_OUT_ITEM_MAX_CHARS, false)?;
        items.push(item);
    }
    let mut by_step = BTreeMap::new();
    for step in takes {
        let named = step.task["config"]["data_class"].as_str().unwrap_or("");
        let class = DataClass::parse(named)
            .ok_or_else(|| invalid(format!("step `{}` names no data class", step.key)))?;
        if source.data_class > class {
            return Err(invalid(format!(
                "the source {} is {}, above step `{}`'s {}: its documents never reach a step \
                 of a lower class",
                source.name,
                source.data_class.as_str(),
                step.key,
                class.as_str()
            )));
        }
        let limit = step.fan_out.as_ref().map_or(0, |fan_out| fan_out.max_items);
        if items.len() > limit as usize {
            return Err(invalid(format!(
                "sync {} of the source {} added or changed {} documents, more than its limit of \
                 {limit} for step `{}`",
                synced.sync.number,
                source.name,
                items.len(),
                step.key
            )));
        }
        by_step.insert(step.key.clone(), items.clone());
    }
    Ok(by_step)
}

/// A plan run to start: a version of a plan that may run (`runnable_version`), approved by `by`,
/// with the sync its fan-outs take their items from, if any (M9 T9.8).
#[derive(Clone, Debug)]
pub struct PlanRunStart {
    pub workspace: WorkspaceId,
    pub plan_id: String,
    pub version: u32,
    pub sync: Option<String>,
    pub by: String,
    pub run: PlanRunId,
}

/// Starts a run of a version of a plan that may run (`runnable_version`), approved by `by`, with the event
/// `plan.run_started` on the new plan run's stream. Every step starts PENDING; the deadline is
/// the plan's, from now. A plan with a fan-out over a sync's documents starts with
/// [`start_plan_run_with`].
#[allow(clippy::too_many_arguments)]
pub fn start_plan_run(
    database: &Database,
    workspace: WorkspaceId,
    plan_id: &str,
    version: u32,
    by: &str,
    run: PlanRunId,
    event_id: EventId,
    now: Timestamp,
) -> Result<PlanRunRecord, LedgerError> {
    let start = PlanRunStart {
        workspace,
        plan_id: plan_id.to_string(),
        version,
        sync: None,
        by: by.to_string(),
        run,
    };
    start_plan_run_with(database, start, event_id, now)
}

/// Starts a plan run as [`start_plan_run`] does, its fan-outs over a sync's documents given an
/// item each, as [`items_from_sync`] lists them in the same transaction (M9 T9.8). The event
/// names the sync.
pub fn start_plan_run_with(
    database: &Database,
    start: PlanRunStart,
    event_id: EventId,
    now: Timestamp,
) -> Result<PlanRunRecord, LedgerError> {
    let PlanRunStart {
        workspace,
        plan_id,
        version,
        sync,
        by,
        run,
    } = start;
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        let latest = runnable_version(tx, workspace, &plan_id, version)?;
        let from_sync = items_from_sync(tx, workspace, &latest.fields, sync.as_deref())?;
        let deadline = now.unix_millis() + latest.fields.limits.deadline_ms;
        tx.execute(
            "INSERT INTO plan_runs (id, workspace_id, plan_id, version, status, approved_by,
                                    started_at, deadline_at)
             VALUES (?1, ?2, ?3, ?4, 'RUNNING', ?5, ?6, ?7)",
            params![
                run_text,
                workspace.to_string(),
                plan_id,
                version,
                by,
                now.unix_millis(),
                deadline
            ],
        )?;
        for (position, step) in latest.fields.steps.iter().enumerate() {
            tx.execute(
                "INSERT INTO plan_run_steps (plan_run_id, step_key, position, status, fan_out)
                 VALUES (?1, ?2, ?3, 'PENDING', ?4)",
                params![
                    run_text,
                    step.key,
                    position as i64,
                    i64::from(step.fan_out.is_some())
                ],
            )?;
            // M6 T6.6: each item of a fan-out, pending, as the version lists it; M9 T9.8: or as
            // the sync named lists its documents, recorded as the sync's.
            let (listed, added_by) = match (from_sync.get(&step.key), &sync) {
                (Some(items), Some(sync)) => (items.as_slice(), items_of_a_sync(sync)),
                _ => (
                    step.fan_out
                        .as_ref()
                        .map_or(&[][..], |fan_out| fan_out.items.as_slice()),
                    ITEMS_OF_THE_PLAN.to_string(),
                ),
            };
            for (index, text) in listed.iter().enumerate() {
                tx.execute(
                    "INSERT INTO plan_run_items (plan_run_id, step_key, item, text, added_by,
                                                 status)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'PENDING')",
                    params![run_text, step.key, index as i64 + 1, text, added_by],
                )?;
            }
        }
        let mut body = json!({
            "plan_id": plan_id,
            "version": version,
            "by": by,
            "deadline_at": deadline,
        });
        if let Some(sync) = &sync {
            body["sync_id"] = json!(sync);
        }
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(run),
            "plan.run_started",
            &body,
            now,
        )?;
        plan_run_in(tx, workspace, &run_text)?.ok_or_else(|| no_plan_run(&run_text))
    })
}

/// The plan run's status, checked to be of `workspace`.
fn run_status(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
) -> Result<PlanRunStatus, LedgerError> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM plan_runs WHERE id = ?1 AND workspace_id = ?2",
            params![run, workspace.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    let status = status.ok_or_else(|| no_plan_run(run))?;
    PlanRunStatus::parse(&status).ok_or_else(|| invalid("a stored plan run status"))
}

/// The step of the plan run's version named `key`.
fn version_step(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    key: &str,
) -> Result<PlanStep, LedgerError> {
    let (plan_id, version): (String, u32) = tx.query_row(
        "SELECT plan_id, version FROM plan_runs WHERE id = ?1",
        params![run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let plan =
        plan_version_in(tx, workspace, &plan_id, version)?.ok_or_else(|| no_plan(&plan_id))?;
    plan.fields
        .steps
        .into_iter()
        .find(|step| step.key == key)
        .ok_or_else(|| invalid(format!("the plan has no step `{key}`")))
}

fn step_status(tx: &Transaction<'_>, run: &str, key: &str) -> Result<StepStatus, LedgerError> {
    let status: String = tx.query_row(
        "SELECT status FROM plan_run_steps WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, key],
        |row| row.get(0),
    )?;
    StepStatus::parse(&status).ok_or_else(|| invalid("a stored step status"))
}

/// Whether a started step's run may act outside Delego, as recorded when it first started.
/// Invariant (independent review, 27 Nov 2026, finding 5): a step that runs again is checked for
/// room as it was the first time, so one that may act outside Delego still runs alone.
fn stored_acts_outside(tx: &Transaction<'_>, run: &str, key: &str) -> Result<bool, LedgerError> {
    let outside: i64 = tx.query_row(
        "SELECT acts_outside FROM plan_run_steps WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, key],
        |row| row.get(0),
    )?;
    Ok(outside == 1)
}

/// Refuses a start that would break the plan's parallel rules (ADR-034 §4).
fn check_room(tx: &Transaction<'_>, run: &str, acts_outside: bool) -> Result<(), LedgerError> {
    // A fan-out step's own row runs no task; each of its running items does (M6 T6.6).
    let (running, outside): (i64, i64) = tx.query_row(
        "SELECT (SELECT COUNT(*) FROM plan_run_steps
                 WHERE plan_run_id = ?1 AND status = 'RUNNING' AND fan_out = 0)
              + (SELECT COUNT(*) FROM plan_run_items
                 WHERE plan_run_id = ?1 AND status = 'RUNNING'),
                (SELECT COALESCE(SUM(acts_outside), 0) FROM plan_run_steps
                 WHERE plan_run_id = ?1 AND status = 'RUNNING')",
        params![run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if outside > 0 || (acts_outside && running > 0) {
        return Err(invalid(
            "a step that may act outside Delego runs alone: another step of the plan is running",
        ));
    }
    if running as usize >= PLAN_PARALLEL_MAX {
        return Err(invalid(format!(
            "at most {PLAN_PARALLEL_MAX} steps of a plan run at once"
        )));
    }
    Ok(())
}

/// Starts a step: creates `new_run` (its task and first run) with the event `run.created` on the
/// run's stream, and records the start with `plan.step_started` on the plan run's stream, in one
/// transaction. Only while the plan run is RUNNING, the step PENDING and every step it waits for
/// SUCCEEDED, within the plan's parallel rules. Returns `false`, writing nothing, when the step
/// was started before.
#[allow(clippy::too_many_arguments)]
pub fn start_step(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    acts_outside: bool,
    new_run: NewRun,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    if new_run.workspace != workspace {
        return Err(invalid("a step's task is created in its plan's workspace"));
    }
    let key = key.to_string();
    let run_text = run.to_string();
    let [run_event, started_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Err(invalid(format!("plan run `{run_text}` is not running")));
        }
        let step = version_step(tx, workspace, &run_text, &key)?;
        if step.fan_out.is_some() {
            return Err(invalid(format!("step `{key}` fans out: start its items")));
        }
        if step_status(tx, &run_text, &key)? != StepStatus::Pending {
            return Ok(false);
        }
        for waited in &step.waits_for {
            if step_status(tx, &run_text, waited)? != StepStatus::Succeeded {
                return Err(invalid(format!(
                    "step `{key}` waits for `{waited}`, which has not succeeded"
                )));
            }
        }
        check_room(tx, &run_text, acts_outside)?;
        insert_run(tx, &new_run, run_event, now)?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'RUNNING', task_id = ?3, acts_outside = ?4,
                                       started_at = ?5
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![
                run_text,
                key,
                new_run.task.to_string(),
                i64::from(acts_outside),
                now.unix_millis()
            ],
        )?;
        tx.execute(
            "UPDATE plan_runs SET next_step = NULL WHERE id = ?1 AND next_step = ?2",
            params![run_text, key],
        )?;
        moves_again(tx, &run_text)?;
        let body = json!({
            "step": key,
            "task_id": new_run.task.to_string(),
            "run_id": new_run.run.to_string(),
            "acts_outside": acts_outside,
        });
        append_with_payload(
            tx,
            started_event,
            StreamId::Plan(run),
            "plan.step_started",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// Refuses outputs that are not exactly one version of each path the step owns.
fn check_outputs(step: &PlanStep, outputs: &[StepOutput]) -> Result<(), LedgerError> {
    for output in outputs {
        if !step.outputs.contains(&output.path) {
            return Err(invalid(format!(
                "step `{}` does not own `{}`",
                step.key, output.path
            )));
        }
    }
    for path in &step.outputs {
        let versions = outputs.iter().filter(|output| &output.path == path).count();
        if versions != 1 {
            return Err(invalid(format!(
                "step `{}` succeeds with one version of `{path}`, its own output",
                step.key
            )));
        }
    }
    Ok(())
}

/// Closes a RUNNING step, with `plan.step_closed` on the plan run's stream. A success records the
/// exact version of each output the step owns, and the plan run SUCCEEDS (`plan.succeeded`) when
/// it was the last step; a failure makes the plan run wait for the person, with the reason.
/// Returns `false`, writing nothing, when the step is not running or the plan run has ended.
#[allow(clippy::too_many_arguments)]
pub fn close_step(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    close: StepClose,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let key = key.to_string();
    let run_text = run.to_string();
    let [closed_event, succeeded_event] = events;
    database.writer().transact(move |tx| {
        let status = run_status(tx, workspace, &run_text)?;
        let step = version_step(tx, workspace, &run_text, &key)?;
        if step.fan_out.is_some() {
            return Err(invalid(format!("step `{key}` fans out: close its items")));
        }
        if status.ended() {
            return Ok(false);
        }
        match step_status(tx, &run_text, &key)? {
            StepStatus::Running => {}
            StepStatus::Pending => return Err(invalid(format!("step `{key}` is not running"))),
            // Closed before: a second close writes nothing.
            StepStatus::Succeeded
            | StepStatus::Failed
            | StepStatus::Stopped
            | StepStatus::Rework
            | StepStatus::Again => return Ok(false),
        }
        let body = match &close {
            StepClose::Succeeded(outputs) => {
                check_outputs(&step, outputs)?;
                let recorded = serde_json::to_string(outputs)
                    .map_err(|error| invalid(format!("a step's outputs: {error}")))?;
                // M6 T6.4: a coordinator that sent a step back runs again after it.
                let mut sent_back = false;
                for target in &step.coordinates {
                    sent_back |= step_status(tx, &run_text, target)? == StepStatus::Rework;
                }
                let outcome = if sent_back { "AGAIN" } else { "SUCCEEDED" };
                tx.execute(
                    "UPDATE plan_run_steps SET status = ?5, reason = NULL,
                                               outputs_json = ?3, ended_at = ?4
                     WHERE plan_run_id = ?1 AND step_key = ?2",
                    params![run_text, key, recorded, now.unix_millis(), outcome],
                )?;
                json!({"step": key, "outcome": outcome, "outputs": outputs})
            }
            StepClose::Failed(reason) => {
                let reason = short(reason);
                tx.execute(
                    "UPDATE plan_run_steps SET status = 'FAILED', reason = ?3, ended_at = ?4
                     WHERE plan_run_id = ?1 AND step_key = ?2",
                    params![run_text, key, reason, now.unix_millis()],
                )?;
                tx.execute(
                    "UPDATE plan_runs SET status = 'WAITING', status_reason = ?2 WHERE id = ?1",
                    params![run_text, short(&format!("step `{key}` failed: {reason}"))],
                )?;
                json!({"step": key, "outcome": "FAILED", "reason": reason})
            }
        };
        append_with_payload(
            tx,
            closed_event,
            StreamId::Plan(run),
            "plan.step_closed",
            &body,
            now,
        )?;
        let unfinished: i64 = tx.query_row(
            "SELECT COUNT(*) FROM plan_run_steps
             WHERE plan_run_id = ?1 AND status <> 'SUCCEEDED'",
            params![run_text],
            |row| row.get(0),
        )?;
        if unfinished == 0 {
            tx.execute(
                "UPDATE plan_runs SET status = 'SUCCEEDED', status_reason = NULL, ended_at = ?2
                 WHERE id = ?1",
                params![run_text, now.unix_millis()],
            )?;
            append_with_payload(
                tx,
                succeeded_event,
                StreamId::Plan(run),
                "plan.succeeded",
                &json!({}),
                now,
            )?;
        }
        Ok(true)
    })
}

/// The status of item `item` of step `key`, or a refusal naming no such item.
fn item_status(
    tx: &Transaction<'_>,
    run: &str,
    key: &str,
    item: u32,
) -> Result<StepStatus, LedgerError> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM plan_run_items
             WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
            params![run, key, item],
            |row| row.get(0),
        )
        .optional()?;
    let status = status.ok_or_else(|| invalid(format!("step `{key}` has no item {item}")))?;
    StepStatus::parse(&status).ok_or_else(|| invalid("a stored item status"))
}

/// Starts item `item` of a fan-out step (M6 T6.6): creates `new_run` (its task and first run)
/// with `run.created` on the run's stream, and records the start with `plan.item_started` on the
/// plan run's stream, in one transaction; the step is RUNNING from its first item on. Only while
/// the plan run is RUNNING, the item PENDING and every step its step waits for SUCCEEDED, within
/// the plan's parallel rules: an item never acts outside Delego, as its step's tools stay up to
/// R2. Invariant: each item's task is created once, also across a crash. Returns `false`,
/// writing nothing, when the item was started before.
#[allow(clippy::too_many_arguments)]
pub fn start_item(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    item: u32,
    new_run: NewRun,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    if new_run.workspace != workspace {
        return Err(invalid("an item's task is created in its plan's workspace"));
    }
    let key = key.to_string();
    let run_text = run.to_string();
    let [run_event, started_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Err(invalid(format!("plan run `{run_text}` is not running")));
        }
        let step = version_step(tx, workspace, &run_text, &key)?;
        if step.fan_out.is_none() {
            return Err(invalid(format!("step `{key}` does not fan out")));
        }
        if item_status(tx, &run_text, &key, item)? != StepStatus::Pending {
            return Ok(false);
        }
        for waited in &step.waits_for {
            if step_status(tx, &run_text, waited)? != StepStatus::Succeeded {
                return Err(invalid(format!(
                    "step `{key}` waits for `{waited}`, which has not succeeded"
                )));
            }
        }
        match step_status(tx, &run_text, &key)? {
            StepStatus::Pending | StepStatus::Running => {}
            // An item its coordinator added starts once the coordinator's run ended.
            StepStatus::Rework => coordinator_done(tx, workspace, &run_text, &key)?,
            _ => return Err(invalid(format!("step `{key}` is not running"))),
        }
        check_room(tx, &run_text, false)?;
        insert_run(tx, &new_run, run_event, now)?;
        tx.execute(
            "UPDATE plan_run_items SET status = 'RUNNING', task_id = ?4, started_at = ?5
             WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
            params![
                run_text,
                key,
                item,
                new_run.task.to_string(),
                now.unix_millis()
            ],
        )?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'RUNNING', started_at = COALESCE(started_at, ?3)
             WHERE plan_run_id = ?1 AND step_key = ?2 AND status IN ('PENDING', 'REWORK')",
            params![run_text, key, now.unix_millis()],
        )?;
        tx.execute(
            "UPDATE plan_runs SET next_step = NULL WHERE id = ?1 AND next_step = ?2",
            params![run_text, key],
        )?;
        moves_again(tx, &run_text)?;
        let body = json!({
            "step": key,
            "item": item,
            "task_id": new_run.task.to_string(),
            "run_id": new_run.run.to_string(),
        });
        append_with_payload(
            tx,
            started_event,
            StreamId::Plan(run),
            "plan.item_started",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// Refuses outputs other than exactly one version of each path item `item` owns.
fn check_item_outputs(
    step: &PlanStep,
    item: u32,
    outputs: &[StepOutput],
) -> Result<(), LedgerError> {
    let owned = item_outputs(step, item);
    for output in outputs {
        if !owned.contains(&output.path) {
            return Err(invalid(format!(
                "step `{}` item {item} does not own `{}`",
                step.key, output.path
            )));
        }
    }
    for path in &owned {
        let versions = outputs.iter().filter(|output| &output.path == path).count();
        if versions != 1 {
            return Err(invalid(format!(
                "step `{}` item {item} succeeds with one version of `{path}`, its own output",
                step.key
            )));
        }
    }
    Ok(())
}

/// Closes a RUNNING item of a fan-out step (M6 T6.6), with `plan.item_closed` on the plan run's
/// stream. A success records the exact version of each output the item owns; once every item
/// succeeded, the step succeeds with all of them in item order (`plan.step_closed`), and the plan
/// run SUCCEEDS (`plan.succeeded`) when it was the last step. A failure fails the step and makes
/// the plan run wait for the person, with the reason. Returns `false`, writing nothing, when the
/// item is not running or the plan run has ended.
#[allow(clippy::too_many_arguments)]
pub fn close_item(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    item: u32,
    close: StepClose,
    events: [EventId; 3],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let key = key.to_string();
    let run_text = run.to_string();
    let [item_event, step_event, succeeded_event] = events;
    database.writer().transact(move |tx| {
        let status = run_status(tx, workspace, &run_text)?;
        let step = version_step(tx, workspace, &run_text, &key)?;
        if step.fan_out.is_none() {
            return Err(invalid(format!("step `{key}` does not fan out")));
        }
        if status.ended() {
            return Ok(false);
        }
        match item_status(tx, &run_text, &key, item)? {
            StepStatus::Running => {}
            StepStatus::Pending => {
                return Err(invalid(format!(
                    "item {item} of step `{key}` is not running"
                )));
            }
            // Closed before: a second close writes nothing.
            _ => return Ok(false),
        }
        let body = match &close {
            StepClose::Succeeded(outputs) => {
                check_item_outputs(&step, item, outputs)?;
                let recorded = serde_json::to_string(outputs)
                    .map_err(|error| invalid(format!("an item's outputs: {error}")))?;
                tx.execute(
                    "UPDATE plan_run_items SET status = 'SUCCEEDED', reason = NULL,
                                               outputs_json = ?4, ended_at = ?5
                     WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
                    params![run_text, key, item, recorded, now.unix_millis()],
                )?;
                json!({"step": key, "item": item, "outcome": "SUCCEEDED", "outputs": outputs})
            }
            StepClose::Failed(reason) => {
                let reason = short(reason);
                tx.execute(
                    "UPDATE plan_run_items SET status = 'FAILED', reason = ?4, ended_at = ?5
                     WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
                    params![run_text, key, item, reason, now.unix_millis()],
                )?;
                let failed = short(&format!("item {item} failed: {reason}"));
                tx.execute(
                    "UPDATE plan_run_steps SET status = 'FAILED', reason = ?3, ended_at = ?4
                     WHERE plan_run_id = ?1 AND step_key = ?2",
                    params![run_text, key, failed, now.unix_millis()],
                )?;
                tx.execute(
                    "UPDATE plan_runs SET status = 'WAITING', status_reason = ?2 WHERE id = ?1",
                    params![run_text, short(&format!("step `{key}` {failed}"))],
                )?;
                json!({"step": key, "item": item, "outcome": "FAILED", "reason": reason})
            }
        };
        append_with_payload(
            tx,
            item_event,
            StreamId::Plan(run),
            "plan.item_closed",
            &body,
            now,
        )?;
        if matches!(close, StepClose::Failed(_)) {
            return Ok(true);
        }
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM plan_run_items
             WHERE plan_run_id = ?1 AND step_key = ?2 AND status <> 'SUCCEEDED'",
            params![run_text, key],
            |row| row.get(0),
        )?;
        if open > 0 {
            return Ok(true);
        }
        // Every item succeeded: the step, with each item's outputs in item order.
        let mut outputs: Vec<StepOutput> = Vec::new();
        for record in items_of(tx, &run_text, &key)? {
            outputs.extend(record.outputs);
        }
        let recorded = serde_json::to_string(&outputs)
            .map_err(|error| invalid(format!("a step's outputs: {error}")))?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'SUCCEEDED', reason = NULL, outputs_json = ?3,
                                       ended_at = ?4
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![run_text, key, recorded, now.unix_millis()],
        )?;
        let body = json!({"step": key, "outcome": "SUCCEEDED", "outputs": outputs});
        append_with_payload(
            tx,
            step_event,
            StreamId::Plan(run),
            "plan.step_closed",
            &body,
            now,
        )?;
        let unfinished: i64 = tx.query_row(
            "SELECT COUNT(*) FROM plan_run_steps
             WHERE plan_run_id = ?1 AND status <> 'SUCCEEDED'",
            params![run_text],
            |row| row.get(0),
        )?;
        if unfinished == 0 {
            tx.execute(
                "UPDATE plan_runs SET status = 'SUCCEEDED', status_reason = NULL, ended_at = ?2
                 WHERE id = ?1",
                params![run_text, now.unix_millis()],
            )?;
            append_with_payload(
                tx,
                succeeded_event,
                StreamId::Plan(run),
                "plan.succeeded",
                &json!({}),
                now,
            )?;
        }
        Ok(true)
    })
}

/// Tries a FAILED step again while its plan run waits: `again`, a new run of the step's own task
/// with `pinned_config` (Core's, from the step's last run and what the plan has left), with
/// `run.created` and `plan.step_retried`. The step and the plan run are RUNNING again. Returns
/// `false`, writing nothing, when the step's latest run has not ended.
#[allow(clippy::too_many_arguments)]
pub fn retry_step(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    again: RunId,
    pinned_config: Value,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let key = key.to_string();
    let run_text = run.to_string();
    let [run_event, retried_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Waiting
            || step_status(tx, &run_text, &key)? != StepStatus::Failed
        {
            return Err(invalid(format!(
                "step `{key}` has not failed in a plan run that waits"
            )));
        }
        // M6 T6.6: a fan-out step has no task of its own; its failed items are tried again.
        if version_step(tx, workspace, &run_text, &key)?
            .fan_out
            .is_some()
        {
            return Err(invalid(format!(
                "step `{key}` fans out: its failed items are tried again"
            )));
        }
        let task: String = tx.query_row(
            "SELECT task_id FROM plan_run_steps WHERE plan_run_id = ?1 AND step_key = ?2",
            params![run_text, key],
            |row| row.get(0),
        )?;
        let latest: Option<(String, String)> = tx
            .query_row(
                "SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid DESC LIMIT 1",
                params![task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((previous, status)) = latest else {
            return Ok(false);
        };
        if ["QUEUED", "ACTIVE", "WAITING"].contains(&status.as_str()) {
            return Ok(false);
        }
        check_room(tx, &run_text, stored_acts_outside(tx, &run_text, &key)?)?;
        // Independent review, 27 Nov 2026 (finding 3): it keeps the plan run's deadline.
        tx.execute(
            "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at,
                               deadline_at)
             VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4,
                     (SELECT deadline_at FROM plan_runs WHERE id = ?5))",
            params![
                again.to_string(),
                task,
                pinned_config.to_string(),
                now.unix_millis(),
                run_text
            ],
        )?;
        let created = json!({
            "task_id": task,
            "workspace_id": workspace.to_string(),
            "retry_of": previous,
        });
        append_with_payload(
            tx,
            run_event,
            StreamId::Run(again),
            "run.created",
            &created,
            now,
        )?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'RUNNING', reason = NULL, ended_at = NULL
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![run_text, key],
        )?;
        resume_unless_failed(tx, &run_text)?;
        let body = json!({"step": key, "task_id": task, "run_id": again.to_string()});
        append_with_payload(
            tx,
            retried_event,
            StreamId::Plan(run),
            "plan.step_retried",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// After a retry: the plan run is RUNNING again only when no step of it failed; otherwise it
/// keeps waiting, for that step (second independent review, 27 Nov 2026, minor 1).
fn resume_unless_failed(tx: &Transaction<'_>, run_text: &str) -> Result<(), LedgerError> {
    let other_failed: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT step_key, reason FROM plan_run_steps
             WHERE plan_run_id = ?1 AND status = 'FAILED' ORDER BY position LIMIT 1",
            params![run_text],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match other_failed {
        None => {
            tx.execute(
                "UPDATE plan_runs SET status = 'RUNNING', status_reason = NULL WHERE id = ?1",
                params![run_text],
            )?;
        }
        Some((failed, reason)) => {
            let reason = short(&format!(
                "step `{failed}` failed: {}",
                reason.unwrap_or_default()
            ));
            tx.execute(
                "UPDATE plan_runs SET status_reason = ?2 WHERE id = ?1",
                params![run_text, reason],
            )?;
        }
    }
    Ok(())
}

/// A new run of a failed item's own task, as [`retry_items`] makes it (M6 T6.6): Core's
/// configuration, from the item's last run and what the plan has left.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemAgain {
    pub item: u32,
    pub run: RunId,
    pub pinned_config: Value,
    /// The id of its `run.created` event.
    pub event: EventId,
}

/// Tries a FAILED fan-out step again while its plan run waits (M6 T6.6): a new run of each
/// failed item's own task, in one transaction, with `run.created` for each and
/// `plan.items_retried`. Invariants: every failed item is named, each once, and no other item;
/// no item gets a second task; the items that succeeded keep their outputs; at most
/// [`PLAN_PARALLEL_MAX`] runs of the plan at once. The step and the plan run are RUNNING again.
/// Returns `false`, writing nothing, while a failed item's latest run has not ended.
#[allow(clippy::too_many_arguments)]
pub fn retry_items(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    agains: Vec<ItemAgain>,
    retried_event: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let key = key.to_string();
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Waiting
            || step_status(tx, &run_text, &key)? != StepStatus::Failed
        {
            return Err(invalid(format!(
                "step `{key}` has not failed in a plan run that waits"
            )));
        }
        if version_step(tx, workspace, &run_text, &key)?
            .fan_out
            .is_none()
        {
            return Err(invalid(format!("step `{key}` does not fan out")));
        }
        let failed: Vec<u32> = items_of(tx, &run_text, &key)?
            .into_iter()
            .filter(|item| item.status == StepStatus::Failed)
            .map(|item| item.item)
            .collect();
        let mut named: Vec<u32> = agains.iter().map(|again| again.item).collect();
        named.sort_unstable();
        if named.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid("each failed item is tried again once"));
        }
        if let Some(item) = named.iter().find(|item| !failed.contains(item)) {
            return Err(invalid(format!(
                "item {item} of step `{key}` has not failed"
            )));
        }
        if named.len() != failed.len() {
            let all: Vec<String> = failed.iter().map(u32::to_string).collect();
            return Err(invalid(format!(
                "each failed item of step `{key}` is tried again together: items {}",
                all.join(", ")
            )));
        }
        // Every failed item's latest run has ended before anything is written.
        let mut previous = Vec::new();
        for again in &agains {
            let task: String = tx.query_row(
                "SELECT task_id FROM plan_run_items
                 WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
                params![run_text, key, again.item],
                |row| row.get(0),
            )?;
            let latest: Option<(String, String)> = tx
                .query_row(
                    "SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid DESC LIMIT 1",
                    params![task],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((last, status)) = latest else {
                return Ok(false);
            };
            if ["QUEUED", "ACTIVE", "WAITING"].contains(&status.as_str()) {
                return Ok(false);
            }
            previous.push((task, last));
        }
        let mut retried = Vec::new();
        for (again, (task, last)) in agains.iter().zip(previous) {
            check_room(tx, &run_text, false)?;
            // It keeps the plan run's deadline, as a step tried again does.
            tx.execute(
                "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint,
                                   created_at, deadline_at)
                 VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4,
                         (SELECT deadline_at FROM plan_runs WHERE id = ?5))",
                params![
                    again.run.to_string(),
                    task,
                    again.pinned_config.to_string(),
                    now.unix_millis(),
                    run_text
                ],
            )?;
            let created = json!({
                "task_id": task,
                "workspace_id": workspace.to_string(),
                "retry_of": last,
            });
            append_with_payload(
                tx,
                again.event,
                StreamId::Run(again.run),
                "run.created",
                &created,
                now,
            )?;
            tx.execute(
                "UPDATE plan_run_items SET status = 'RUNNING', reason = NULL, ended_at = NULL
                 WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
                params![run_text, key, again.item],
            )?;
            retried.push(
                json!({"item": again.item, "task_id": task, "run_id": again.run.to_string()}),
            );
        }
        tx.execute(
            "UPDATE plan_run_steps SET status = 'RUNNING', reason = NULL, ended_at = NULL
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![run_text, key],
        )?;
        resume_unless_failed(tx, &run_text)?;
        append_with_payload(
            tx,
            retried_event,
            StreamId::Plan(run),
            "plan.items_retried",
            &json!({"step": key, "items": retried}),
            now,
        )?;
        Ok(true)
    })
}

/// Makes a RUNNING plan run wait for the person, with the reason (a limit spent), with
/// `plan.held`. Returns `false` when it was not running.
pub fn hold_plan_run(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let reason = short(reason);
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Ok(false);
        }
        tx.execute(
            "UPDATE plan_runs SET status = 'WAITING', status_reason = ?2 WHERE id = ?1",
            params![run_text, reason],
        )?;
        let body = json!({"reason": reason});
        append_with_payload(tx, event_id, StreamId::Plan(run), "plan.held", &body, now)?;
        Ok(true)
    })
}

/// Shows why a RUNNING plan run makes no progress now, with `plan.delayed`: a step whose task
/// cannot be made for a while (a provider disabled). The plan run stays RUNNING and its
/// executor tries the step again at each look; its next step started clears the reason.
/// Invariant (eighth independent review, 30 Nov 2026): a cause that passes never ends a plan
/// run's progress, and one that does not pass is shown, never silent; the deadline still ends
/// it. Returns `false`, writing nothing, when the plan run is not running or already shows
/// this reason.
pub fn delay_plan_run(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let reason = short(reason);
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Ok(false);
        }
        let shown: Option<String> = tx.query_row(
            "SELECT status_reason FROM plan_runs WHERE id = ?1",
            params![run_text],
            |row| row.get(0),
        )?;
        if shown.as_deref() == Some(reason.as_str()) {
            return Ok(false);
        }
        tx.execute(
            "UPDATE plan_runs SET status_reason = ?2 WHERE id = ?1",
            params![run_text, reason],
        )?;
        let body = json!({"reason": reason});
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(run),
            "plan.delayed",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// A step of the RUNNING plan run `run` started: whatever delayed it (`delay_plan_run`) no
/// longer shows. A RUNNING plan run has a reason only while it is delayed.
fn moves_again(tx: &Transaction<'_>, run: &str) -> Result<(), LedgerError> {
    tx.execute(
        "UPDATE plan_runs SET status_reason = NULL WHERE id = ?1 AND status = 'RUNNING'",
        params![run],
    )?;
    Ok(())
}

/// Stops a plan run that has not ended, for `by`, with the reason and `plan.stopped`: its running
/// steps are STOPPED and its pending steps never start. Stopping is always allowed (ADR-034 §3).
/// Returns the runs of its steps that have not ended, for Core to cancel.
#[allow(clippy::too_many_arguments)]
pub fn stop_plan_run(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    by: &str,
    reason: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let by = by.to_string();
    let reason = short(reason);
    let run_text = run.to_string();
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)?.ended() {
            return Err(invalid(format!("plan run `{run_text}` has ended")));
        }
        let to_cancel = unfinished_runs(tx, &run_text)?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'STOPPED', ended_at = ?2
             WHERE plan_run_id = ?1 AND status = 'RUNNING'",
            params![run_text, now.unix_millis()],
        )?;
        tx.execute(
            "UPDATE plan_run_items SET status = 'STOPPED', ended_at = ?2
             WHERE plan_run_id = ?1 AND status = 'RUNNING'",
            params![run_text, now.unix_millis()],
        )?;
        tx.execute(
            "UPDATE plan_runs SET status = 'STOPPED', status_reason = ?2, ended_at = ?3
             WHERE id = ?1",
            params![run_text, reason, now.unix_millis()],
        )?;
        let body = json!({"by": by, "reason": reason, "runs_to_cancel": to_cancel});
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(run),
            "plan.stopped",
            &body,
            now,
        )?;
        Ok(to_cancel)
    })
}

/// The runs of a plan run's steps that have not ended.
fn unfinished_runs(connection: &Connection, run: &str) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT r.id FROM plan_run_tasks s JOIN runs r ON r.task_id = s.task_id
         WHERE s.plan_run_id = ?1 AND r.status IN ('QUEUED', 'ACTIVE', 'WAITING')
         ORDER BY r.rowid",
    )?;
    let rows = statement.query_map(params![run], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---- Notes (M6 T6.3; ADR-034 §7) -----------------------------------------------------------

/// The longest note, in characters.
pub const NOTE_MAX_CHARS: usize = 1_000;

/// The most notes one step of a plan run posts.
pub const NOTES_PER_STEP_MAX: i64 = 20;

/// What a note is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Something the step saw, with the passage it rests on if any.
    Observation,
    /// A question for the other steps or the coordinator; never an instruction.
    Question,
    /// What stops the step.
    Blocker,
}

impl NoteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Observation => "OBSERVATION",
            NoteKind::Question => "QUESTION",
            NoteKind::Blocker => "BLOCKER",
        }
    }

    pub fn parse(text: &str) -> Option<NoteKind> {
        [NoteKind::Observation, NoteKind::Question, NoteKind::Blocker]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// A note a step's run posts. `run` comes from the dispatcher's run context, never the model.
#[derive(Clone, Debug, PartialEq)]
pub struct NewNote {
    pub run: RunId,
    pub kind: NoteKind,
    pub text: String,
    /// `{"source_id", "passage"}`, for an observation that rests on one.
    pub passage: Option<Value>,
    /// The posting run's data class.
    pub data_class: String,
    /// The posting operation's: the same call re-sent is the same note.
    pub idempotency_key: String,
}

/// A note as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRecord {
    pub plan_run_id: String,
    pub seq: i64,
    pub step_key: String,
    pub run_id: String,
    pub kind: NoteKind,
    pub text: String,
    pub passage: Option<Value>,
    pub data_class: String,
    pub created_at: i64,
}

fn check_note(note: &NewNote) -> Result<(), LedgerError> {
    let controls = note.text.chars().any(|c| c.is_control() && c != '\n');
    if note.text.trim().is_empty() || note.text.chars().count() > NOTE_MAX_CHARS || controls {
        return Err(invalid(format!(
            "a note is 1 to {NOTE_MAX_CHARS} characters of text, no control characters"
        )));
    }
    if let Some(passage) = &note.passage {
        let shaped = passage["source_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
            && passage["passage"].as_u64().is_some()
            && passage.as_object().is_some_and(|fields| fields.len() == 2);
        if !shaped {
            return Err(invalid(
                "a note's passage is {\"source_id\", \"passage\"} and nothing else",
            ));
        }
    }
    Ok(())
}

/// Posts a note for the plan step whose running run is `note.run`, with `plan.note_posted` on
/// the plan run's stream. Invariant: only the latest run of a RUNNING step of a RUNNING (or
/// WAITING) plan run of this workspace posts, as its own step, at most [`NOTES_PER_STEP_MAX`]
/// notes. A note with an idempotency key already recorded is that note, returned as it was:
/// nothing is written.
pub fn post_note(
    database: &Database,
    workspace: WorkspaceId,
    note: NewNote,
    event_id: EventId,
    now: Timestamp,
) -> Result<NoteRecord, LedgerError> {
    check_note(&note)?;
    let run_text = note.run.to_string();
    database.writer().transact(move |tx| {
        if let Some(existing) = note_with_key(tx, &note.idempotency_key)? {
            return Ok(existing);
        }
        let found: Option<(String, String, String, String)> = tx
            .query_row(
                "SELECT s.plan_run_id, s.step_key, s.status, p.status
                 FROM runs r JOIN plan_run_tasks s ON s.task_id = r.task_id
                 JOIN plan_runs p ON p.id = s.plan_run_id
                 WHERE r.id = ?1 AND p.workspace_id = ?2",
                params![run_text, workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((plan_run, step, step_status, plan_status)) = found else {
            return Err(invalid("only a step of a plan posts notes"));
        };
        let latest: String = tx.query_row(
            "SELECT id FROM runs WHERE task_id = (SELECT task_id FROM runs WHERE id = ?1)
             ORDER BY rowid DESC LIMIT 1",
            params![run_text],
            |row| row.get(0),
        )?;
        // A step runs on while its plan waits for the person (third independent review, 28 Nov
        // 2026): its notes are recorded as in a running plan; a stopped or ended plan takes none.
        if step_status != "RUNNING" || !plan_open(&plan_status) || latest != run_text {
            return Err(invalid(format!(
                "step `{step}` is not running: it posts no note"
            )));
        }
        let (posted, last): (i64, i64) = tx.query_row(
            "SELECT
                 (SELECT COUNT(*) FROM plan_notes WHERE plan_run_id = ?1 AND step_key = ?2),
                 (SELECT COALESCE(MAX(seq), 0) FROM plan_notes WHERE plan_run_id = ?1)",
            params![plan_run, step],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if posted >= NOTES_PER_STEP_MAX {
            return Err(invalid(format!(
                "step `{step}` posts at most {NOTES_PER_STEP_MAX} notes"
            )));
        }
        let record = NoteRecord {
            plan_run_id: plan_run.clone(),
            seq: last + 1,
            step_key: step,
            run_id: run_text.clone(),
            kind: note.kind,
            text: note.text.clone(),
            passage: note.passage.clone(),
            data_class: note.data_class.clone(),
            created_at: now.unix_millis(),
        };
        tx.execute(
            "INSERT INTO plan_notes (plan_run_id, seq, step_key, run_id, kind, text, passage_json,
                                     data_class, idempotency_key, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                record.plan_run_id,
                record.seq,
                record.step_key,
                record.run_id,
                record.kind.as_str(),
                record.text,
                record.passage.as_ref().map(Value::to_string),
                record.data_class,
                note.idempotency_key,
                record.created_at
            ],
        )?;
        let body = json!({
            "seq": record.seq,
            "step": record.step_key,
            "run_id": record.run_id,
            "kind": record.kind.as_str(),
            "text": record.text,
            "passage": record.passage,
            "data_class": record.data_class,
        });
        let stream: PlanRunId = plan_run
            .parse()
            .map_err(|_| invalid("a stored plan run id"))?;
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(stream),
            "plan.note_posted",
            &body,
            now,
        )?;
        Ok(record)
    })
}

const NOTE_COLUMNS: &str = "n.plan_run_id, n.seq, n.step_key, n.run_id, n.kind, n.text, \
                            n.passage_json, n.data_class, n.created_at";

fn read_note(row: &Row<'_>) -> Result<NoteRecord, delego_storage::rusqlite::Error> {
    let kind: String = row.get(4)?;
    let passage: Option<String> = row.get(6)?;
    Ok(NoteRecord {
        plan_run_id: row.get(0)?,
        seq: row.get(1)?,
        step_key: row.get(2)?,
        run_id: row.get(3)?,
        kind: NoteKind::parse(&kind).ok_or_else(|| bad("note kind"))?,
        text: row.get(5)?,
        passage: match passage {
            Some(text) => Some(serde_json::from_str(&text).map_err(|_| bad("passage_json"))?),
            None => None,
        },
        data_class: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn note_with_key(connection: &Connection, key: &str) -> Result<Option<NoteRecord>, LedgerError> {
    Ok(connection
        .query_row(
            &format!("SELECT {NOTE_COLUMNS} FROM plan_notes n WHERE n.idempotency_key = ?1"),
            params![key],
            read_note,
        )
        .optional()?)
}

/// Every note of a plan run of the workspace, in the order they were posted.
pub fn plan_notes(
    connection: &Connection,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<Vec<NoteRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {NOTE_COLUMNS} FROM plan_notes n JOIN plan_runs p ON p.id = n.plan_run_id
         WHERE n.plan_run_id = ?1 AND p.workspace_id = ?2 ORDER BY n.seq"
    ))?;
    let rows = statement.query_map(params![run.to_string(), workspace.to_string()], read_note)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---- The coordinator's moves (M6 T6.4; ADR-034 §8) ----------------------------------------

/// The most moves one plan run records (fifth independent review, 28 Nov 2026): every rework
/// round of every coordinated step, each of its issues marked once and room to spare. With
/// fan-out (M6 T6.6) items have rounds of their own; their issues are bounded by
/// [`PLAN_ISSUES_MAX`]. A move
/// that changes nothing is refused, so its record stays bounded whatever a model tries. A stop
/// is never refused by it and ends the run, so a run holds at most one more.
pub const PLAN_MOVES_MAX: usize = 400;

/// The most issues one rework names, and the longest issue, in characters.
pub const REWORK_ISSUES_MAX: usize = 10;
pub const ISSUE_MAX_CHARS: usize = 500;

/// The most issues one plan run records (independent review of M6 T6.6, finding 2): as many as
/// the largest plan without fan-out could (every step but its coordinator sent back in every
/// round, each time with the most issues). Items have rework rounds of their own, so without it
/// a plan run's issues were bounded only by its moves, and its record no longer fit one frame.
pub const PLAN_ISSUES_MAX: usize =
    (PLAN_STEPS_MAX - 1) * PLAN_REWORK_ROUNDS_MAX as usize * REWORK_ISSUES_MAX;

/// A move from the coordinator's closed list (the first five built in M6 T6.4, adding a fan-out
/// item in T6.6; proposing a plan change comes with T6.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Send a step it coordinates back, with the issues it found.
    Rework { step: String, issues: Vec<String> },
    /// Send one item of a fan-out step it coordinates back, with the issues it found (M6 T6.6):
    /// only that item runs again.
    ReworkItem {
        step: String,
        item: u32,
        issues: Vec<String>,
    },
    /// Mark one of the issues it found resolved, or open again.
    Mark { issue: String, resolved: bool },
    /// Recommend stopping: the plan run stops at once.
    Stop { reason: String },
    /// Choose which ready step starts next.
    Next { step: String },
    /// Add an item to a fan-out step it coordinates, within the step's limit (M6 T6.6). Its text
    /// is the coordinator's model's: it reaches the item's run only as data.
    AddItem { step: String, text: String },
    /// Propose a change to the plan (M6 T6.7): the whole plan, as JSON text its model wrote.
    /// Core checks it as any version and saves it as the plan's next version, a draft the
    /// person may approve a run of; the plan run in progress never changes.
    ProposeChange { plan: String },
}

impl Move {
    fn kind(&self) -> &'static str {
        match self {
            Move::Rework { .. } | Move::ReworkItem { .. } => "REWORK",
            Move::Mark { .. } => "MARK",
            Move::Stop { .. } => "STOP",
            Move::Next { .. } => "NEXT",
            Move::AddItem { .. } => "ADD_ITEM",
            Move::ProposeChange { .. } => "PROPOSE",
        }
    }
}

/// A move a coordinator's run makes. `run` comes from the dispatcher's run context, never the
/// model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMove {
    pub run: RunId,
    pub action: Move,
    /// The move's operation's: the same call re-sent is the same move.
    pub idempotency_key: String,
    /// The moving run's data class, from the dispatcher's run context: the class of the issues
    /// a rework records.
    pub data_class: String,
}

/// A move as recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveRecord {
    pub plan_run_id: String,
    pub seq: i64,
    pub by_step: String,
    pub kind: String,
    pub target: Option<String>,
    pub detail: Value,
    /// For a stop: the runs of the plan's steps that had not ended, for Core to cancel.
    pub to_cancel: Vec<String>,
}

/// An issue a coordinator found, as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRecord {
    /// `<step>-<round>-<n>`, or `<step>.<item>-<round>-<n>` for an item's.
    pub id: String,
    pub step_key: String,
    /// The item of a fan-out step it concerns (M6 T6.6); none for a step's.
    pub item: Option<u32>,
    pub round: i64,
    pub text: String,
    pub resolved: bool,
    /// The class of the coordinator's run that wrote it (independent review, 27 Nov 2026).
    pub data_class: String,
}

fn plain_text(what: &str, text: &str, max: usize) -> Result<(), LedgerError> {
    let controls = text.chars().any(|c| c.is_control() && c != '\n');
    if text.trim().is_empty() || text.chars().count() > max || controls {
        return Err(invalid(format!(
            "{what} is 1 to {max} characters of text, no control characters"
        )));
    }
    Ok(())
}

fn check_issues(issues: &[String]) -> Result<(), LedgerError> {
    if issues.is_empty() || issues.len() > REWORK_ISSUES_MAX {
        return Err(invalid(format!(
            "a rework names 1 to {REWORK_ISSUES_MAX} issues"
        )));
    }
    for issue in issues {
        plain_text("an issue", issue, ISSUE_MAX_CHARS)?;
    }
    Ok(())
}

fn check_move(action: &Move) -> Result<(), LedgerError> {
    match action {
        Move::Rework { issues, .. } => check_issues(issues),
        Move::ReworkItem { item, issues, .. } => {
            if *item == 0 {
                return Err(invalid("an item's number is 1 or more"));
            }
            check_issues(issues)
        }
        Move::Stop { reason } => plain_text("a reason to stop", reason, REASON_MAX_CHARS),
        Move::Mark { issue, .. } => plain_text("an issue's id", issue, 128),
        Move::Next { step } => plain_text("a step's key", step, 40),
        // As the plan's own items (`check_fan_out`): one line of text.
        Move::AddItem { step, text } => {
            plain_text("a step's key", step, 40)?;
            text_field("fan-out item", text, FAN_OUT_ITEM_MAX_CHARS, false)
        }
        // A whole plan, at most a version's size; Core checks what it says.
        Move::ProposeChange { plan } => {
            if plan.len() > PLAN_VERSION_MAX_BYTES {
                return Err(invalid(format!(
                    "a proposed plan is at most {} KiB",
                    PLAN_VERSION_MAX_BYTES / 1024
                )));
            }
            match serde_json::from_str::<Value>(plan) {
                Ok(Value::Object(_)) => Ok(()),
                _ => Err(invalid("a proposed plan is a JSON object")),
            }
        }
    }
}

/// The most changes the coordinators of one plan run propose (M6 T6.7): each is a whole plan,
/// so a plan run's record stays bounded.
pub const PLAN_PROPOSALS_MAX: usize = 3;

/// Records a coordinator's proposed change, PENDING, for Core to check (M6 T6.7). Returns its
/// number in the plan run.
fn apply_propose(
    tx: &Transaction<'_>,
    run: &str,
    coordinator: &PlanStep,
    moving_run: &str,
    plan: &str,
    data_class: &str,
    now: Timestamp,
) -> Result<i64, LedgerError> {
    if DataClass::parse(data_class).is_none() {
        return Err(invalid(format!("unknown data class `{data_class}`")));
    }
    let proposed: i64 = tx.query_row(
        "SELECT COUNT(*) FROM plan_proposals WHERE plan_run_id = ?1",
        params![run],
        |row| row.get(0),
    )?;
    if usize::try_from(proposed).unwrap_or(usize::MAX) >= PLAN_PROPOSALS_MAX {
        return Err(invalid(format!(
            "a plan run's coordinators propose at most {PLAN_PROPOSALS_MAX} changes"
        )));
    }
    let seq = proposed + 1;
    tx.execute(
        "INSERT INTO plan_proposals (plan_run_id, seq, by_step, run_id, definition_json,
                                     data_class, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'PENDING', ?7)",
        params![
            run,
            seq,
            coordinator.key,
            moving_run,
            plan,
            data_class,
            now.unix_millis()
        ],
    )?;
    Ok(seq)
}

fn move_with_key(tx: &Transaction<'_>, key: &str) -> Result<Option<MoveRecord>, LedgerError> {
    let found: Option<(String, i64, String, String, Option<String>, String)> = tx
        .query_row(
            "SELECT plan_run_id, seq, by_step, kind, target, detail_json FROM plan_moves
             WHERE idempotency_key = ?1",
            params![key],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?;
    let Some((plan_run_id, seq, by_step, kind, target, detail)) = found else {
        return Ok(None);
    };
    Ok(Some(MoveRecord {
        plan_run_id,
        seq,
        by_step,
        kind,
        target,
        detail: serde_json::from_str(&detail).map_err(|_| invalid("a stored move"))?,
        to_cancel: Vec::new(),
    }))
}

/// Whether a plan run's status lets its running steps post notes and move: RUNNING, or WAITING
/// for the person while they run on. Nothing new starts while it waits.
fn plan_open(status: &str) -> bool {
    matches!(status, "RUNNING" | "WAITING")
}

/// The coordinator step a run is the latest run of, in a running or waiting plan run of the
/// workspace: (plan run, its step). Invariant: found from the run's task, never from a model's
/// words.
fn moving_step(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
) -> Result<(String, PlanStep), LedgerError> {
    let found: Option<(String, String, String, String)> = tx
        .query_row(
            "SELECT s.plan_run_id, s.step_key, s.status, p.status
             FROM runs r JOIN plan_run_steps s ON s.task_id = r.task_id
             JOIN plan_runs p ON p.id = s.plan_run_id
             WHERE r.id = ?1 AND p.workspace_id = ?2",
            params![run, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let not_a_coordinator = || invalid("only a coordinator step moves");
    let Some((plan_run, key, step_status, plan_status)) = found else {
        return Err(not_a_coordinator());
    };
    let step = version_step(tx, workspace, &plan_run, &key)?;
    if step.coordinates.is_empty() {
        return Err(not_a_coordinator());
    }
    let latest: String = tx.query_row(
        "SELECT id FROM runs WHERE task_id = (SELECT task_id FROM runs WHERE id = ?1)
         ORDER BY rowid DESC LIMIT 1",
        params![run],
        |row| row.get(0),
    )?;
    // As for notes: a coordinator that runs on while its plan waits still moves, or the steps
    // it checks would count as checked without it (third independent review, 28 Nov 2026).
    if step_status != "RUNNING" || !plan_open(&plan_status) || latest != run {
        return Err(invalid(format!(
            "step `{key}` is not running: it moves nothing"
        )));
    }
    Ok((plan_run, step))
}

fn plan_limits_of(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
) -> Result<PlanLimits, LedgerError> {
    let (plan_id, version): (String, u32) = tx.query_row(
        "SELECT plan_id, version FROM plan_runs WHERE id = ?1",
        params![run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let plan =
        plan_version_in(tx, workspace, &plan_id, version)?.ok_or_else(|| no_plan(&plan_id))?;
    Ok(plan.fields.limits)
}

/// Refuses issues past [`PLAN_ISSUES_MAX`] for the plan run (independent review of T6.6,
/// finding 2): its record, the coordinator's next context and the window's answer stay bounded.
fn check_issue_room(tx: &Transaction<'_>, run: &str, more: usize) -> Result<(), LedgerError> {
    let recorded: i64 = tx.query_row(
        "SELECT COUNT(*) FROM plan_issues WHERE plan_run_id = ?1",
        params![run],
        |row| row.get(0),
    )?;
    let recorded = usize::try_from(recorded).unwrap_or(usize::MAX);
    if recorded.saturating_add(more) > PLAN_ISSUES_MAX {
        return Err(invalid(format!(
            "a plan run records at most {PLAN_ISSUES_MAX} issues: {recorded} are recorded"
        )));
    }
    Ok(())
}

/// Applies a rework: the step goes back (REWORK) with its issues recorded, each with the
/// coordinator's class. Returns the issues' ids.
#[allow(clippy::too_many_arguments)]
fn apply_rework(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    coordinator: &PlanStep,
    step: &str,
    issues: &[String],
    data_class: &str,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    if !coordinator.coordinates.iter().any(|key| key == step) {
        return Err(invalid(format!(
            "step `{}` does not coordinate `{step}`",
            coordinator.key
        )));
    }
    // M6 T6.6 (Silviu, 5 Dec 2026): a fan-out is sent back item by item.
    if version_step(tx, workspace, run, step)?.fan_out.is_some() {
        return Err(invalid(format!(
            "step `{step}` fans out: send back the item that needs it"
        )));
    }
    if step_status(tx, run, step)? != StepStatus::Succeeded {
        return Err(invalid(format!(
            "step `{step}` has not succeeded: there is nothing to send back"
        )));
    }
    let rounds: i64 = tx.query_row(
        "SELECT COUNT(*) FROM plan_moves WHERE plan_run_id = ?1 AND kind = 'REWORK' AND target = ?2",
        params![run, step],
        |row| row.get(0),
    )?;
    let allowed = i64::from(plan_limits_of(tx, workspace, run)?.rework_rounds);
    if rounds >= allowed {
        return Err(invalid(format!(
            "no rework round left for `{step}`: the plan allows {allowed}"
        )));
    }
    check_issue_room(tx, run, issues.len())?;
    let round = rounds + 1;
    let mut ids = Vec::new();
    for (index, issue) in issues.iter().enumerate() {
        let id = format!("{step}-{round}-{}", index + 1);
        tx.execute(
            "INSERT INTO plan_issues (plan_run_id, id, step_key, round, text, data_class,
                                      created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![run, id, step, round, issue, data_class, now.unix_millis()],
        )?;
        ids.push(id);
    }
    tx.execute(
        "UPDATE plan_run_steps SET status = 'REWORK' WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
    )?;
    Ok(ids)
}

/// The fan-out step `step` a coordinator acts on (M6 T6.6): one it coordinates, that fans out,
/// whose items all ran (SUCCEEDED), or that this coordinator's run already sent back (REWORK).
fn coordinated_fan_out(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    coordinator: &PlanStep,
    step: &str,
) -> Result<PlanStep, LedgerError> {
    if !coordinator.coordinates.iter().any(|key| key == step) {
        return Err(invalid(format!(
            "step `{}` does not coordinate `{step}`",
            coordinator.key
        )));
    }
    let definition = version_step(tx, workspace, run, step)?;
    if definition.fan_out.is_none() {
        return Err(invalid(format!("step `{step}` does not fan out")));
    }
    if !matches!(
        step_status(tx, run, step)?,
        StepStatus::Succeeded | StepStatus::Rework
    ) {
        return Err(invalid(format!(
            "step `{step}` has not succeeded: its items have not all run"
        )));
    }
    Ok(definition)
}

/// Applies the rework of one item (M6 T6.6): the item goes back (REWORK), and its step with it,
/// with its issues recorded on the item, each with the coordinator's class, within the plan's
/// rework rounds for that item. Returns the issues' ids, `<step>.<item>-<round>-<n>` (a step's
/// key has no `.`).
#[allow(clippy::too_many_arguments)]
fn apply_rework_item(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    coordinator: &PlanStep,
    step: &str,
    item: u32,
    issues: &[String],
    data_class: &str,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    coordinated_fan_out(tx, workspace, run, coordinator, step)?;
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM plan_run_items
             WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
            params![run, step, item],
            |row| row.get(0),
        )
        .optional()?;
    match status.as_deref() {
        None => return Err(invalid(format!("step `{step}` has no item {item}"))),
        Some("SUCCEEDED") => {}
        Some(_) => {
            return Err(invalid(format!(
                "item {item} of step `{step}` has not succeeded: there is nothing to send back"
            )));
        }
    }
    let rounds: i64 = tx.query_row(
        "SELECT COUNT(DISTINCT round) FROM plan_issues
         WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
        params![run, step, item],
        |row| row.get(0),
    )?;
    let allowed = i64::from(plan_limits_of(tx, workspace, run)?.rework_rounds);
    if rounds >= allowed {
        return Err(invalid(format!(
            "no rework round left for item {item} of `{step}`: the plan allows {allowed}"
        )));
    }
    check_issue_room(tx, run, issues.len())?;
    let round = rounds + 1;
    let mut ids = Vec::new();
    for (index, issue) in issues.iter().enumerate() {
        let id = format!("{step}.{item}-{round}-{}", index + 1);
        tx.execute(
            "INSERT INTO plan_issues (plan_run_id, id, step_key, item, round, text, data_class,
                                      created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                run,
                id,
                step,
                item,
                round,
                issue,
                data_class,
                now.unix_millis()
            ],
        )?;
        ids.push(id);
    }
    tx.execute(
        "UPDATE plan_run_items SET status = 'REWORK'
         WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
        params![run, step, item],
    )?;
    tx.execute(
        "UPDATE plan_run_steps SET status = 'REWORK' WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
    )?;
    Ok(ids)
}

/// The highest data class of the runs of a fan-out step's items, as pinned when each started.
fn items_class(tx: &Transaction<'_>, run: &str, step: &str) -> Result<DataClass, LedgerError> {
    let mut statement = tx.prepare(
        "SELECT r.pinned_config_json FROM runs r
         JOIN plan_run_items i ON i.task_id = r.task_id
         WHERE i.plan_run_id = ?1 AND i.step_key = ?2",
    )?;
    let pinned: Vec<String> = statement
        .query_map(params![run, step], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut highest: Option<DataClass> = None;
    for text in pinned {
        let value: Value =
            serde_json::from_str(&text).map_err(|_| invalid("a run's stored configuration"))?;
        let class = value["data_class"]
            .as_str()
            .and_then(DataClass::parse)
            .ok_or_else(|| invalid("an item's run without its data class"))?;
        highest = Some(highest.map_or(class, |known| known.max(class)));
    }
    highest.ok_or_else(|| invalid(format!("step `{step}` has no item that ran")))
}

/// Applies the addition of an item (M6 T6.6): item `n` (after the last), PENDING, `added_by` the
/// coordinator, and its step back (REWORK) so that it runs, and the coordinator after it.
/// Invariants: within the step's limit of items; the coordinator's class (`data_class`, the
/// moving run's) never above the class its items' runs had, as the text reaches the new item's
/// run, which is no higher, as its data. Returns the item's number.
fn apply_add_item(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    coordinator: &PlanStep,
    step: &str,
    text: &str,
    data_class: &str,
) -> Result<u32, LedgerError> {
    // Invariant (M8 T8.9; independent review, finding 1): an item a coordinator adds is
    // recorded with its key, and an item recorded with `plan` is the plan's own, the text the
    // person approved. No version written since has a step keyed `plan` (`check_key`), but one
    // written before may, and it still runs: its coordinator adds nothing.
    if coordinator.key == ITEMS_OF_THE_PLAN {
        return Err(invalid(format!(
            "step `{}` is keyed `plan`, which names the plan's own list of items: it adds no \
             item (rename the step in a new version of the plan)",
            coordinator.key
        )));
    }
    let definition = coordinated_fan_out(tx, workspace, run, coordinator, step)?;
    let limit = definition
        .fan_out
        .as_ref()
        .map(|fan_out| fan_out.max_items)
        .unwrap_or(0);
    let count: u32 = tx.query_row(
        "SELECT COUNT(*) FROM plan_run_items WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
        |row| row.get(0),
    )?;
    if count >= limit {
        return Err(invalid(format!(
            "step `{step}` has its limit of {limit} items: no item is added"
        )));
    }
    let mover = DataClass::parse(data_class)
        .ok_or_else(|| invalid(format!("unknown data class `{data_class}`")))?;
    let items = items_class(tx, run, step)?;
    if mover > items {
        return Err(invalid(format!(
            "an item is added only by a coordinator whose class is no higher than its step's \
             runs: {} is above {}",
            mover.as_str(),
            items.as_str()
        )));
    }
    let n = count + 1;
    tx.execute(
        "INSERT INTO plan_run_items (plan_run_id, step_key, item, text, added_by, status)
         VALUES (?1, ?2, ?3, ?4, ?5, 'PENDING')",
        params![run, step, n, text, coordinator.key],
    )?;
    tx.execute(
        "UPDATE plan_run_steps SET status = 'REWORK' WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
    )?;
    Ok(n)
}

fn apply_mark(
    tx: &Transaction<'_>,
    run: &str,
    coordinator: &PlanStep,
    issue: &str,
    resolved: bool,
) -> Result<(), LedgerError> {
    let found: Option<(String, i64)> = tx
        .query_row(
            "SELECT step_key, resolved FROM plan_issues WHERE plan_run_id = ?1 AND id = ?2",
            params![run, issue],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (step, now_resolved) =
        found.ok_or_else(|| invalid(format!("no issue `{issue}` in this plan run")))?;
    if !coordinator.coordinates.contains(&step) {
        return Err(invalid(format!(
            "step `{}` does not coordinate `{step}`",
            coordinator.key
        )));
    }
    // A mark that changes nothing is refused (fifth independent review, 28 Nov 2026).
    if (now_resolved == 1) == resolved {
        return Err(invalid(format!(
            "issue `{issue}` is already {}: nothing to mark",
            if resolved { "resolved" } else { "open" }
        )));
    }
    tx.execute(
        "UPDATE plan_issues SET resolved = ?3 WHERE plan_run_id = ?1 AND id = ?2",
        params![run, issue, i64::from(resolved)],
    )?;
    Ok(())
}

fn apply_next(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    step: &str,
) -> Result<(), LedgerError> {
    let not_ready = || invalid(format!("`{step}` is not ready: it starts in its turn"));
    let chosen: Option<String> = tx.query_row(
        "SELECT next_step FROM plan_runs WHERE id = ?1",
        params![run],
        |row| row.get(0),
    )?;
    // A choice that changes nothing is refused (fifth independent review, 28 Nov 2026).
    if chosen.as_deref() == Some(step) {
        return Err(invalid(format!(
            "`{step}` is already chosen to start next: nothing to choose"
        )));
    }
    let definition = version_step(tx, workspace, run, step).map_err(|_| not_ready())?;
    if step_status(tx, run, step)? != StepStatus::Pending {
        return Err(not_ready());
    }
    for waited in &definition.waits_for {
        if step_status(tx, run, waited)? != StepStatus::Succeeded {
            return Err(not_ready());
        }
    }
    tx.execute(
        "UPDATE plan_runs SET next_step = ?2 WHERE id = ?1",
        params![run, step],
    )?;
    Ok(())
}

/// Stops the plan run in `tx`: its running steps STOPPED, the run STOPPED with `reason` (Core's
/// words). Returns the runs of its steps that had not ended.
fn stop_in(
    tx: &Transaction<'_>,
    run: &str,
    reason: &str,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let to_cancel = unfinished_runs(tx, run)?;
    tx.execute(
        "UPDATE plan_run_steps SET status = 'STOPPED', ended_at = ?2
         WHERE plan_run_id = ?1 AND status = 'RUNNING'",
        params![run, now.unix_millis()],
    )?;
    tx.execute(
        "UPDATE plan_run_items SET status = 'STOPPED', ended_at = ?2
         WHERE plan_run_id = ?1 AND status = 'RUNNING'",
        params![run, now.unix_millis()],
    )?;
    tx.execute(
        "UPDATE plan_runs SET status = 'STOPPED', status_reason = ?2, ended_at = ?3 WHERE id = ?1",
        params![run, reason, now.unix_millis()],
    )?;
    Ok(to_cancel)
}

/// Records a coordinator's move after checking it against the plan, and applies it, in one
/// transaction, with `plan.moved` on the plan run's stream. Invariant: only the latest run of a
/// running coordinator step of a running plan run of this workspace moves; a rework only sends
/// back a step it coordinates that succeeded, within the plan's rework rounds; a mark only
/// concerns its own steps' issues; a next only names a ready step; a stop stops at once, with
/// Core's words as the plan run's reason (the model's are kept in the move). A move with an
/// idempotency key already recorded is that move: nothing is written.
pub fn record_move(
    database: &Database,
    workspace: WorkspaceId,
    new: NewMove,
    event_id: EventId,
    now: Timestamp,
) -> Result<MoveRecord, LedgerError> {
    check_move(&new.action)?;
    let run_text = new.run.to_string();
    database.writer().transact(move |tx| {
        if let Some(existing) = move_with_key(tx, &new.idempotency_key)? {
            return Ok(existing);
        }
        let (plan_run, coordinator) = moving_step(tx, workspace, &run_text)?;
        let recorded: i64 = tx.query_row(
            "SELECT COUNT(*) FROM plan_moves WHERE plan_run_id = ?1",
            params![plan_run],
            |row| row.get(0),
        )?;
        // A stop is never refused by the bound (sixth independent review, 29 Nov 2026): it ends
        // the plan run, so no move is recorded after it and the bound is at most one more.
        let stops = matches!(new.action, Move::Stop { .. });
        if !stops && usize::try_from(recorded).unwrap_or(usize::MAX) >= PLAN_MOVES_MAX {
            return Err(invalid(format!(
                "a plan run records at most {PLAN_MOVES_MAX} moves"
            )));
        }
        let mut to_cancel = Vec::new();
        let (target, detail) = match &new.action {
            Move::Rework { step, issues } => {
                let ids = apply_rework(
                    tx,
                    workspace,
                    &plan_run,
                    &coordinator,
                    step,
                    issues,
                    &new.data_class,
                    now,
                )?;
                (Some(step.clone()), json!({"issues": ids}))
            }
            Move::ReworkItem { step, item, issues } => {
                let ids = apply_rework_item(
                    tx,
                    workspace,
                    &plan_run,
                    &coordinator,
                    step,
                    *item,
                    issues,
                    &new.data_class,
                    now,
                )?;
                (Some(step.clone()), json!({"item": item, "issues": ids}))
            }
            Move::ProposeChange { plan } => {
                let proposal = apply_propose(
                    tx,
                    &plan_run,
                    &coordinator,
                    &run_text,
                    plan,
                    &new.data_class,
                    now,
                )?;
                // Its text is on the event chain by its hash (independent review of T6.7).
                let sha256: String = Sha256::digest(plan.as_bytes())
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                (None, json!({"proposal": proposal, "sha256": sha256}))
            }
            Move::AddItem { step, text } => {
                let item = apply_add_item(
                    tx,
                    workspace,
                    &plan_run,
                    &coordinator,
                    step,
                    text,
                    &new.data_class,
                )?;
                (Some(step.clone()), json!({"item": item, "text": text}))
            }
            Move::Mark { issue, resolved } => {
                apply_mark(tx, &plan_run, &coordinator, issue, *resolved)?;
                (Some(issue.clone()), json!({"resolved": resolved}))
            }
            Move::Stop { reason } => {
                let core_reason = format!(
                    "the coordinator step `{}` recommended stopping",
                    coordinator.key
                );
                to_cancel = stop_in(tx, &plan_run, &core_reason, now)?;
                (None, json!({"reason": reason, "runs_to_cancel": to_cancel}))
            }
            Move::Next { step } => {
                apply_next(tx, workspace, &plan_run, step)?;
                (Some(step.clone()), json!({}))
            }
        };
        let last: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM plan_moves WHERE plan_run_id = ?1",
            params![plan_run],
            |row| row.get(0),
        )?;
        let record = MoveRecord {
            plan_run_id: plan_run.clone(),
            seq: last + 1,
            by_step: coordinator.key.clone(),
            kind: new.action.kind().to_string(),
            target,
            detail,
            to_cancel,
        };
        tx.execute(
            "INSERT INTO plan_moves (plan_run_id, seq, by_step, run_id, kind, target, detail_json,
                                     idempotency_key, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.plan_run_id,
                record.seq,
                record.by_step,
                run_text,
                record.kind,
                record.target,
                record.detail.to_string(),
                new.idempotency_key,
                now.unix_millis()
            ],
        )?;
        let body = json!({
            "seq": record.seq,
            "by_step": record.by_step,
            "run_id": run_text,
            "kind": record.kind,
            "target": record.target,
            "detail": record.detail,
        });
        let stream: PlanRunId = plan_run
            .parse()
            .map_err(|_| invalid("a stored plan run id"))?;
        append_with_payload(
            tx,
            event_id,
            StreamId::Plan(stream),
            "plan.moved",
            &body,
            now,
        )?;
        Ok(record)
    })
}

/// A new run `again` of the task of `step` with `pinned_config`, after its latest run ended, with
/// `run.created`. Returns `false`, writing nothing, when its latest run has not ended.
#[allow(clippy::too_many_arguments)]
fn new_run_of_step(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    step: &str,
    again: RunId,
    pinned_config: &Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let task: String = tx.query_row(
        "SELECT task_id FROM plan_run_steps WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
        |row| row.get(0),
    )?;
    let latest: Option<(String, String)> = tx
        .query_row(
            "SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid DESC LIMIT 1",
            params![task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((previous, status)) = latest else {
        return Ok(false);
    };
    if ["QUEUED", "ACTIVE", "WAITING"].contains(&status.as_str()) {
        return Ok(false);
    }
    // Independent review, 27 Nov 2026 (finding 3): it keeps the plan run's deadline, as the
    // step's first run does.
    tx.execute(
        "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at,
                           deadline_at)
         VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4,
                 (SELECT deadline_at FROM plan_runs WHERE id = ?5))",
        params![
            again.to_string(),
            task,
            pinned_config.to_string(),
            now.unix_millis(),
            run
        ],
    )?;
    let created = json!({
        "task_id": task,
        "workspace_id": workspace.to_string(),
        "retry_of": previous,
    });
    append_with_payload(
        tx,
        event_id,
        StreamId::Run(again),
        "run.created",
        &created,
        now,
    )?;
    tx.execute(
        "UPDATE plan_run_steps SET status = 'RUNNING', reason = NULL, ended_at = NULL
         WHERE plan_run_id = ?1 AND step_key = ?2",
        params![run, step],
    )?;
    moves_again(tx, run)?;
    Ok(true)
}

/// The coordinator of `step` in the plan run's version, if it has one.
fn coordinator_of(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    step: &str,
) -> Result<Option<PlanStep>, LedgerError> {
    let (plan_id, version): (String, u32) = tx.query_row(
        "SELECT plan_id, version FROM plan_runs WHERE id = ?1",
        params![run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let plan =
        plan_version_in(tx, workspace, &plan_id, version)?.ok_or_else(|| no_plan(&plan_id))?;
    Ok(plan
        .fields
        .steps
        .into_iter()
        .find(|candidate| candidate.coordinates.iter().any(|key| key == step)))
}

/// Starts the new run of a step its coordinator sent back (REWORK → RUNNING), a new run of its
/// own task with `pinned_config`, with `plan.step_reworked`. Only once the coordinator's run
/// ended (its step is AGAIN) and the step's last run ended; `false` when the latter has not.
#[allow(clippy::too_many_arguments)]
pub fn rework_step(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    step: &str,
    again: RunId,
    pinned_config: Value,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let step = step.to_string();
    let run_text = run.to_string();
    let [run_event, reworked_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Err(invalid(format!("plan run `{run_text}` is not running")));
        }
        if step_status(tx, &run_text, &step)? != StepStatus::Rework {
            return Err(invalid(format!("step `{step}` was not sent back")));
        }
        let coordinator = coordinator_of(tx, workspace, &run_text, &step)?
            .ok_or_else(|| invalid(format!("step `{step}` has no coordinator")))?;
        if step_status(tx, &run_text, &coordinator.key)? != StepStatus::Again {
            return Err(invalid(format!(
                "step `{step}` waits: its coordinator still runs"
            )));
        }
        check_room(tx, &run_text, stored_acts_outside(tx, &run_text, &step)?)?;
        if !new_run_of_step(
            tx,
            workspace,
            &run_text,
            &step,
            again,
            &pinned_config,
            run_event,
            now,
        )? {
            return Ok(false);
        }
        let body = json!({"step": step, "run_id": again.to_string()});
        append_with_payload(
            tx,
            reworked_event,
            StreamId::Plan(run),
            "plan.step_reworked",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// Refuses while the coordinator of `step` still runs: a step it sent back, or its items, start
/// once its run ended (its step AGAIN).
fn coordinator_done(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    run: &str,
    step: &str,
) -> Result<(), LedgerError> {
    let coordinator = coordinator_of(tx, workspace, run, step)?
        .ok_or_else(|| invalid(format!("step `{step}` has no coordinator")))?;
    if step_status(tx, run, &coordinator.key)? != StepStatus::Again {
        return Err(invalid(format!(
            "step `{step}` waits: its coordinator still runs"
        )));
    }
    Ok(())
}

/// Starts the new run of an item its coordinator sent back (M6 T6.6; REWORK → RUNNING), a new run
/// of the item's own task with `pinned_config`, with `run.created` and `plan.item_reworked`. Only
/// once the coordinator's run ended and the item's last run ended (`false`, writing nothing, when
/// the latter has not), within the plan's runs at once.
#[allow(clippy::too_many_arguments)]
pub fn rework_item(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    key: &str,
    item: u32,
    again: RunId,
    pinned_config: Value,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let key = key.to_string();
    let run_text = run.to_string();
    let [run_event, reworked_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Err(invalid(format!("plan run `{run_text}` is not running")));
        }
        if item_status(tx, &run_text, &key, item)? != StepStatus::Rework {
            return Err(invalid(format!(
                "item {item} of step `{key}` was not sent back"
            )));
        }
        coordinator_done(tx, workspace, &run_text, &key)?;
        check_room(tx, &run_text, false)?;
        let task: String = tx.query_row(
            "SELECT task_id FROM plan_run_items
             WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
            params![run_text, key, item],
            |row| row.get(0),
        )?;
        let latest: Option<(String, String)> = tx
            .query_row(
                "SELECT id, status FROM runs WHERE task_id = ?1 ORDER BY rowid DESC LIMIT 1",
                params![task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((previous, status)) = latest else {
            return Ok(false);
        };
        if ["QUEUED", "ACTIVE", "WAITING"].contains(&status.as_str()) {
            return Ok(false);
        }
        // It keeps the plan run's deadline, as every run of the plan does.
        tx.execute(
            "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at,
                               deadline_at)
             VALUES (?1, ?2, 'QUEUED', 'PREPARING', ?3, 0, ?4,
                     (SELECT deadline_at FROM plan_runs WHERE id = ?5))",
            params![
                again.to_string(),
                task,
                pinned_config.to_string(),
                now.unix_millis(),
                run_text
            ],
        )?;
        let created = json!({
            "task_id": task,
            "workspace_id": workspace.to_string(),
            "retry_of": previous,
        });
        append_with_payload(
            tx,
            run_event,
            StreamId::Run(again),
            "run.created",
            &created,
            now,
        )?;
        tx.execute(
            "UPDATE plan_run_items SET status = 'RUNNING', reason = NULL, ended_at = NULL
             WHERE plan_run_id = ?1 AND step_key = ?2 AND item = ?3",
            params![run_text, key, item],
        )?;
        tx.execute(
            "UPDATE plan_run_steps SET status = 'RUNNING', reason = NULL, ended_at = NULL
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![run_text, key],
        )?;
        moves_again(tx, &run_text)?;
        let body = json!({"step": key, "item": item, "run_id": again.to_string()});
        append_with_payload(
            tx,
            reworked_event,
            StreamId::Plan(run),
            "plan.item_reworked",
            &body,
            now,
        )?;
        Ok(true)
    })
}

/// Starts a coordinator again (AGAIN → RUNNING), a new run of its own task with
/// `pinned_config`, with `plan.coordinator_again`: only once every step it coordinates
/// succeeded.
#[allow(clippy::too_many_arguments)]
pub fn run_coordinator_again(
    database: &Database,
    workspace: WorkspaceId,
    run: PlanRunId,
    step: &str,
    again: RunId,
    pinned_config: Value,
    events: [EventId; 2],
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let step = step.to_string();
    let run_text = run.to_string();
    let [run_event, again_event] = events;
    database.writer().transact(move |tx| {
        if run_status(tx, workspace, &run_text)? != PlanRunStatus::Running {
            return Err(invalid(format!("plan run `{run_text}` is not running")));
        }
        if step_status(tx, &run_text, &step)? != StepStatus::Again {
            return Err(invalid(format!("step `{step}` does not wait to run again")));
        }
        let coordinator = version_step(tx, workspace, &run_text, &step)?;
        for target in &coordinator.coordinates {
            if step_status(tx, &run_text, target)? != StepStatus::Succeeded {
                return Err(invalid(format!("step `{step}` waits for `{target}`")));
            }
        }
        check_room(tx, &run_text, stored_acts_outside(tx, &run_text, &step)?)?;
        if !new_run_of_step(
            tx,
            workspace,
            &run_text,
            &step,
            again,
            &pinned_config,
            run_event,
            now,
        )? {
            return Ok(false);
        }
        let body = json!({"step": step, "run_id": again.to_string()});
        append_with_payload(
            tx,
            again_event,
            StreamId::Plan(run),
            "plan.coordinator_again",
            &body,
            now,
        )?;
        Ok(true)
    })
}

// ---- What a step may not read yet (second and third independent reviews) -----------------

/// The steps `key` waits for in a version's `steps`, directly or through others.
pub fn ancestors_of(steps: &[PlanStep], key: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut next: Vec<String> = steps
        .iter()
        .find(|step| step.key == key)
        .map(|step| step.waits_for.clone())
        .unwrap_or_default();
    while let Some(waited) = next.pop() {
        if found.contains(&waited) {
            continue;
        }
        if let Some(step) = steps.iter().find(|step| step.key == waited) {
            next.extend(step.waits_for.iter().cloned());
        }
        found.push(waited);
    }
    found
}

/// The step of a version's `steps` that coordinates `key`, if any (`check_plan`: at most one).
pub fn coordinator_in<'a>(steps: &'a [PlanStep], key: &str) -> Option<&'a PlanStep> {
    steps
        .iter()
        .find(|step| step.coordinates.iter().any(|target| target == key))
}

/// Whether what the step `owner` wrote is hidden from the step `reader` of the same plan run.
/// Invariant: `owner` has a coordinator that has not succeeded, and `reader` is neither `owner`
/// nor that coordinator, nor waits for it: such a reader would build on a version the
/// coordinator may still send back. A coordinator is never coordinated, so once it succeeded its
/// check is final.
pub fn unchecked_for(steps: &[PlanStep], stored: &[StepRecord], owner: &str, reader: &str) -> bool {
    let Some(coordinator) = coordinator_in(steps, owner) else {
        return false;
    };
    let checked = stored
        .iter()
        .any(|step| step.key == coordinator.key && step.status == StepStatus::Succeeded);
    if checked || reader == owner || reader == coordinator.key {
        return false;
    }
    !ancestors_of(steps, reader).contains(&coordinator.key)
}

/// The plan run and step whose task the run `run` belongs to, in the workspace.
fn step_of_run(
    connection: &Connection,
    workspace: WorkspaceId,
    run: &str,
) -> Result<Option<(String, String)>, LedgerError> {
    Ok(connection
        .query_row(
            "SELECT s.plan_run_id, s.step_key
             FROM runs r JOIN plan_run_tasks s ON s.task_id = r.task_id
             JOIN plan_runs p ON p.id = s.plan_run_id
             WHERE r.id = ?1 AND p.workspace_id = ?2",
            params![run, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// Whether the run `reader` may not read the artifact version `artifact` the run `writer` wrote
/// (`artifact.read`; third and fourth independent reviews, 28 Nov 2026). Invariant: when both
/// are runs of steps of one plan run of the workspace, and the writer's step has a coordinator,
/// a reader that is neither that step nor its coordinator reads nothing [`unchecked_for`] hides,
/// and afterwards only a version the step recorded when it succeeded: never one its coordinator
/// sent back, nor one it wrote before its last. A run that is no plan step, or a writer of
/// another plan run, hides nothing here; the data class is checked apart.
pub fn hidden_from_run(
    connection: &Connection,
    workspace: WorkspaceId,
    reader: RunId,
    writer: &str,
    artifact: &str,
) -> Result<bool, LedgerError> {
    let (Some((plan_run, reading)), Some((written_in, owner))) = (
        step_of_run(connection, workspace, &reader.to_string())?,
        step_of_run(connection, workspace, writer)?,
    ) else {
        return Ok(false);
    };
    if plan_run != written_in {
        return Ok(false);
    }
    let record = plan_run_in(connection, workspace, &plan_run)?
        .ok_or_else(|| invalid("a plan run step without its plan run"))?;
    let version = plan_versions(connection, workspace, &record.plan_id)?
        .into_iter()
        .find(|version| version.version == record.version)
        .ok_or_else(|| invalid("a plan run without its version"))?;
    let steps = &version.fields.steps;
    let Some(coordinator) = coordinator_in(steps, &owner) else {
        return Ok(false);
    };
    if reading == owner || reading == coordinator.key {
        return Ok(false);
    }
    if unchecked_for(steps, &record.steps, &owner, &reading) {
        return Ok(true);
    }
    let recorded = record
        .steps
        .iter()
        .find(|step| step.key == owner)
        .is_some_and(|step| {
            step.outputs
                .iter()
                .any(|output| output.artifact_id == artifact)
        });
    Ok(!recorded)
}

/// Every move of a plan run of the workspace, in the order they were made (M6 T6.5: the window
/// shows them). Read only; `to_cancel` is left empty (it is the stop's own answer, kept in its
/// detail).
pub fn plan_moves(
    connection: &Connection,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<Vec<MoveRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT m.plan_run_id, m.seq, m.by_step, m.kind, m.target, m.detail_json
         FROM plan_moves m JOIN plan_runs p ON p.id = m.plan_run_id
         WHERE m.plan_run_id = ?1 AND p.workspace_id = ?2 ORDER BY m.seq",
    )?;
    let rows = statement.query_map(params![run.to_string(), workspace.to_string()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    let mut moves = Vec::new();
    for row in rows {
        let (plan_run_id, seq, by_step, kind, target, detail) = row?;
        moves.push(MoveRecord {
            plan_run_id,
            seq,
            by_step,
            kind,
            target,
            detail: serde_json::from_str(&detail).map_err(|_| invalid("a stored move"))?,
            to_cancel: Vec::new(),
        });
    }
    Ok(moves)
}

/// Every issue of a plan run of the workspace, in the order they were found.
pub fn plan_issues(
    connection: &Connection,
    workspace: WorkspaceId,
    run: PlanRunId,
) -> Result<Vec<IssueRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT i.id, i.step_key, i.round, i.text, i.resolved, i.data_class, i.item
         FROM plan_issues i JOIN plan_runs p ON p.id = i.plan_run_id
         WHERE i.plan_run_id = ?1 AND p.workspace_id = ?2 ORDER BY i.rowid",
    )?;
    let rows = statement.query_map(params![run.to_string(), workspace.to_string()], |row| {
        Ok(IssueRecord {
            id: row.get(0)?,
            step_key: row.get(1)?,
            item: row.get(6)?,
            round: row.get(2)?,
            text: row.get(3)?,
            resolved: row.get::<_, i64>(4)? == 1,
            data_class: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
