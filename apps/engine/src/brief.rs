//! A task's brief (M3 T3.6b, ux.md §2.3): what Core would make of a task, without creating it.
//!
//! The task is first resolved exactly as `task.submit` resolves it (`CoreState::resolve`); this
//! module only reads Core's records and asks the same rules a run meets:
//! - the workspace data policy, for where the context of the run's model calls may go
//!   (`delego_policy::decide_inference`, as the worker asks it before every call);
//! - the policy decision (`delego_policy::decide`), for each tool of the run's envelope, as the
//!   dispatcher asks it before every call, here with no destination fixed yet, once for a run
//!   that has read only content Delego can vouch for and once for a tainted one.
//!
//! A brief shows authority, not a plan of steps: the model chooses its steps as it works, and
//! the dispatcher decides each one again when it is proposed, with its real destination and
//! arguments. Nothing here is recorded, and no tool is called.

use delego_domain::{DataClass, Locality, SideEffectClass, Taint, Timestamp, WorkspaceId};
use delego_ledger as ledger;
use delego_models::gateway::egress_rules_for;
use delego_policy::{Action, Envelope, InferenceDecision, PolicyInput, decide, decide_inference};
use delego_protocol::{BriefModel, BriefSkill, BriefTool, ErrorCode, TaskBriefed};
use delego_runtime::{Acceptance, RunConfig};
use delego_storage::rusqlite::Connection;
use delego_tools::ToolDescriptor;
use std::collections::{BTreeMap, BTreeSet};

type Refusal = (ErrorCode, String);

/// A task as `CoreState::resolve` returned it.
pub struct Task<'a> {
    pub goal: &'a str,
    pub config: &'a RunConfig,
    pub acceptance: &'a Acceptance,
    pub deadline_at_ms: Option<i64>,
    pub follows: Option<String>,
}

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn side_effect_class(name: &str) -> Option<SideEffectClass> {
    use SideEffectClass::*;
    [R0, R1, R2, R3, R4]
        .into_iter()
        .find(|class| format!("{class:?}") == name)
}

fn names(localities: &BTreeSet<Locality>) -> Vec<String> {
    localities
        .iter()
        .map(|locality| locality.as_str().to_string())
        .collect()
}

/// The brief of a resolved task.
pub fn compose(
    reader: &Connection,
    workspace: WorkspaceId,
    now: Timestamp,
    tools: &BTreeMap<String, ToolDescriptor>,
    task: Task<'_>,
) -> Result<TaskBriefed, Refusal> {
    let config = task.config;
    let data_class = DataClass::parse(&config.data_class)
        .ok_or_else(|| invalid(format!("unknown data class `{}`", config.data_class)))?;
    let max_class = side_effect_class(&config.max_class)
        .ok_or_else(|| invalid(format!("unknown side-effect class `{}`", config.max_class)))?;
    let policy = ledger::data_policy(reader, workspace).map_err(internal)?;
    let model = model_line(reader, config, &policy, data_class)?;
    let grants = ledger::grants_of(reader, workspace).map_err(internal)?;
    // M5 T5.13: a tool disabled in the catalogue is shown as the policy decides it: refused.
    let disabled = ledger::disabled_tools(reader, workspace).map_err(internal)?;
    let envelope = Envelope {
        tools: config.tools.clone(),
        max_class,
    };
    let lines = config
        .tools
        .iter()
        .map(|id| {
            let descriptor = tools.get(id);
            let call = |taint: Taint| {
                descriptor.map(|descriptor| {
                    let input = PolicyInput {
                        now,
                        run_workspace: workspace,
                        run_taint: taint,
                        envelope: envelope.clone(),
                        tool_calls_remaining: config.budgets.tool_calls,
                        action: action(workspace, descriptor, config, data_class),
                        grants: grants.clone(),
                        approvals: Vec::new(),
                        tool_disabled: disabled.contains(id),
                    };
                    ledger::decision_json(&decide(&input))
                })
            };
            BriefTool {
                tool_id: id.clone(),
                version: descriptor.map(|d| d.version.clone()),
                operation: descriptor.map(|d| d.operation.clone()),
                class: descriptor.map(|d| format!("{:?}", d.class)),
                egress: descriptor.is_some_and(|d| d.egress),
                decision: call(Taint::CLEAN),
                decision_untrusted: call(Taint::UNTRUSTED),
            }
        })
        .collect();
    Ok(TaskBriefed {
        goal: task.goal.to_string(),
        data_class: data_class.as_str().to_string(),
        data_localities: names(&policy.localities(data_class)),
        model,
        skill: config.skill.as_ref().map(|skill| BriefSkill {
            id: skill.id.clone(),
            version: skill.version.clone(),
            digest: skill.digest.clone(),
        }),
        max_class: config.max_class.clone(),
        tools: lines,
        asks_user: config.ask_user,
        acceptance: serde_json::to_value(task.acceptance).map_err(internal)?,
        budgets: serde_json::to_value(&config.budgets).map_err(internal)?,
        deadline_at_ms: task.deadline_at_ms,
        follows: task.follows,
    })
}

/// A call of `descriptor` as the dispatcher would describe it before the model has chosen a
/// destination or arguments: no destination, no parameters, no digest. A grant that fixes a
/// destination therefore does not show as covering it; the brief never shows more authority
/// than a real call could get.
fn action(
    workspace: WorkspaceId,
    descriptor: &ToolDescriptor,
    config: &RunConfig,
    data_class: DataClass,
) -> Action {
    let connection = config
        .connections
        .get(&descriptor.id)
        .and_then(|binding| binding.connection_id.parse().ok());
    Action {
        workspace,
        tool_id: descriptor.id.clone(),
        operation: descriptor.operation.clone(),
        class: descriptor.class,
        connection,
        destination: None,
        egress: descriptor.egress,
        data_class,
        params: BTreeMap::new(),
        digest: [0; 32],
    }
}

/// Where the context of the run's model calls may go, as the worker decides it before every call.
fn model_line(
    reader: &Connection,
    config: &RunConfig,
    policy: &delego_policy::DataPolicy,
    data_class: DataClass,
) -> Result<Option<BriefModel>, Refusal> {
    if config.model_script.is_some() {
        return Ok(Some(BriefModel {
            scripted: true,
            provider_id: None,
            model_id: None,
            declared_locality: None,
            localities: Vec::new(),
            refused: None,
        }));
    }
    let Some(pin) = &config.model else {
        return Ok(None);
    };
    // `resolve` pinned it, so the provider exists and is enabled.
    let provider = ledger::provider(reader, &pin.provider)
        .map_err(internal)?
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no provider `{}`", pin.provider),
            )
        })?;
    let endpoint = egress_rules_for(&provider.base_url, provider.locality).map_err(invalid)?;
    let (localities, refused) =
        match decide_inference(policy, data_class, &endpoint.allowed, provider.locality) {
            InferenceDecision::Allow { localities } => (names(&localities), None),
            InferenceDecision::Deny { reason } => (Vec::new(), Some(format!("{reason:?}"))),
        };
    Ok(Some(BriefModel {
        scripted: false,
        provider_id: Some(provider.id),
        model_id: Some(pin.model.clone()),
        declared_locality: provider
            .locality
            .map(|locality| locality.as_str().to_string()),
        localities,
        refused,
    }))
}
