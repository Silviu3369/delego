//! Agent definitions through Core (M5 T5.3; ux.md §4.4, architecture.md §7): `agent.add`,
//! `agent.list`, `agent.get`, `agent.update` and `agent.retire`, the first-party agents
//! installed at start-up, and the pin of a task's agent.
//!
//! - Authority is derived, never given: an agent's tools are its skill's, narrowed by the
//!   person, never more; its limits stay within the skill's. A message carries choices only.
//! - A task names an agent by id. Core pins its latest active version and applies it: the
//!   agent's skill, its tools, its limits (the task may lower them, never raise them) and its
//!   default model, unless the task chose another (Silviu's choice, 14 Nov 2026).
//! - Investigator and Courier come with Delego without a model (no model name is written in
//!   code). They are added once; a person's changes are new versions, which start-up never
//!   overwrites (Silviu's choice, 14 Nov 2026).

use crate::library::enabled_skill;
use delego_domain::{EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{self as ledger, AgentFields, AgentRecord, LedgerError};
use delego_protocol::{
    AgentAdd, AgentAdded, AgentGet, AgentLimits, AgentListing, AgentModel, AgentRetire,
    AgentRetired, AgentTool, AgentUpdate, AgentUpdated, AgentView, ErrorCode, Message,
};
use delego_runtime::{AgentPin, Budgets, ModelPin, RunConfig, SkillPin};
use delego_skills::Skill;
use delego_storage::Database;
use delego_tools::ToolDescriptor;
use serde_json::Value;
use std::collections::BTreeMap;

pub type Refusal = (ErrorCode, String);

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => invalid(reason),
        LedgerError::UnknownAgent => (ErrorCode::NotFound, error.to_string()),
        LedgerError::AgentExists => (ErrorCode::Conflict, error.to_string()),
        other => internal(other),
    }
}

/// An agent that comes with Delego.
struct FirstParty {
    id: &'static str,
    name: &'static str,
    role: &'static str,
    purpose: &'static str,
    skill_id: &'static str,
    limits: AgentLimits,
}

fn first_party() -> [FirstParty; 2] {
    [
        FirstParty {
            id: "delego/investigator",
            name: "Investigator",
            role: "Evidence reports",
            purpose: "Answers a question from your documents and the files you add, with a citation for every claim.",
            skill_id: "delego/evidence-report",
            limits: AgentLimits {
                model_calls: 16,
                tool_calls: 24,
                total_tokens: 400_000,
                max_output_tokens: 8_000,
                model_attempts: 2,
            },
        },
        FirstParty {
            id: "delego/courier",
            name: "Courier",
            role: "Publishes an exact version",
            purpose: "Publishes a checked report to an account's repository, exactly the version you saw, once you approve.",
            skill_id: "delego/publish-report",
            limits: AgentLimits {
                model_calls: 4,
                tool_calls: 2,
                total_tokens: 60_000,
                max_output_tokens: 2_000,
                model_attempts: 2,
            },
        },
    ]
}

fn limits_json(limits: &AgentLimits) -> Value {
    serde_json::to_value(limits).unwrap_or(Value::Null)
}

fn limits_of(record: &AgentRecord) -> Result<AgentLimits, Refusal> {
    serde_json::from_value(record.fields.budgets.clone())
        .map_err(|error| internal(format!("an agent's stored limits: {error}")))
}

fn model_view(model: &Option<ledger::AgentModel>) -> Option<AgentModel> {
    model.as_ref().map(|m| AgentModel {
        provider_id: m.provider.clone(),
        model_id: m.model.clone(),
    })
}

fn model_record(model: &Option<AgentModel>) -> Option<ledger::AgentModel> {
    model.as_ref().map(|m| ledger::AgentModel {
        provider: m.provider_id.clone(),
        model: m.model_id.clone(),
    })
}

/// The limits of the skill, as an agent's: what a task of it starts with when the person gave
/// none.
fn skill_limits(skill: &Skill, attempts: u32) -> AgentLimits {
    AgentLimits {
        model_calls: skill.limits.model_calls.unwrap_or(16),
        tool_calls: skill.limits.tool_calls.unwrap_or(24),
        total_tokens: skill.limits.total_tokens.unwrap_or(400_000),
        max_output_tokens: skill.limits.max_output_tokens.unwrap_or(8_000),
        model_attempts: attempts,
    }
}

/// Invariant: an agent only narrows its skill. Its tools are some of the skill's (at least one,
/// each once); its limits are positive and within the skill's.
fn check_choices(
    skill: &Skill,
    tools: &Option<Vec<String>>,
    limits: &AgentLimits,
) -> Result<(), Refusal> {
    if let Some(tools) = tools {
        if tools.is_empty() {
            return Err(invalid("an agent needs at least one of its skill's tools"));
        }
        for (index, tool) in tools.iter().enumerate() {
            if !skill.tools.contains(tool) {
                return Err(invalid(format!(
                    "tool `{tool}` is not one the skill `{}` requests: an agent only narrows its skill's tools",
                    skill.id
                )));
            }
            if tools[..index].contains(tool) {
                return Err(invalid(format!("tool `{tool}` is named twice")));
            }
        }
    }
    let above = |name: &str, given: u64, limit: Option<u64>| -> Result<(), Refusal> {
        if given == 0 {
            return Err(invalid(format!("an agent's `{name}` must be at least 1")));
        }
        match limit {
            Some(limit) if given > limit => Err(invalid(format!(
                "an agent's `{name}` ({given}) is above its skill's ({limit})"
            ))),
            _ => Ok(()),
        }
    };
    above(
        "model_calls",
        limits.model_calls.into(),
        skill.limits.model_calls.map(u64::from),
    )?;
    above(
        "tool_calls",
        limits.tool_calls.into(),
        skill.limits.tool_calls.map(u64::from),
    )?;
    above(
        "total_tokens",
        limits.total_tokens,
        skill.limits.total_tokens,
    )?;
    above(
        "max_output_tokens",
        limits.max_output_tokens.into(),
        skill.limits.max_output_tokens.map(u64::from),
    )?;
    above("model_attempts", limits.model_attempts.into(), None)?;
    Ok(())
}

/// A default model must be an enabled model of an enabled provider now; whether it has the
/// skill's capabilities is checked when a task pins it.
fn check_model(database: &Database, model: &Option<AgentModel>) -> Result<(), Refusal> {
    let Some(model) = model else {
        return Ok(());
    };
    let reader = database.reader().map_err(internal)?;
    let provider = ledger::provider(&reader, &model.provider_id)
        .map_err(internal)?
        .filter(|provider| provider.enabled)
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no enabled provider `{}`", model.provider_id),
            )
        })?;
    ledger::model_profile(&reader, &provider.id, &model.model_id)
        .map_err(internal)?
        .filter(|profile| profile.enabled)
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!(
                    "the model `{}` is not enabled for `{}`",
                    model.model_id, provider.id
                ),
            )
        })?;
    Ok(())
}

/// An agent as clients see it, with the authority Core derives: its tools, each with its class
/// and whether it sends data off the machine, and the highest class among them.
fn view(
    database: &Database,
    tools: &BTreeMap<String, ToolDescriptor>,
    record: AgentRecord,
) -> Result<AgentView, Refusal> {
    let limits = limits_of(&record)?;
    let narrowed = record.fields.tools.is_some();
    let ids = match &record.fields.tools {
        Some(ids) => ids.clone(),
        // A skill disabled since: its tools are not known here, so none are shown.
        None => enabled_skill(database, &record.fields.skill_id)
            .map(|(skill, _)| skill.tools)
            .unwrap_or_default(),
    };
    let described: Vec<AgentTool> = ids
        .iter()
        .map(|id| match tools.get(id) {
            Some(descriptor) => AgentTool {
                tool_id: id.clone(),
                class: format!("{:?}", descriptor.class),
                egress: descriptor.egress,
            },
            None => AgentTool {
                tool_id: id.clone(),
                class: "unknown".to_string(),
                egress: true,
            },
        })
        .collect();
    let max_class = described
        .iter()
        .map(|tool| tool.class.clone())
        .filter(|class| class.starts_with('R'))
        .max()
        .unwrap_or_else(|| "R0".to_string());
    Ok(AgentView {
        agent_id: record.id,
        version: u32::try_from(record.version).map_err(internal)?,
        name: record.fields.name,
        role: record.fields.role,
        purpose: record.fields.purpose,
        skill_id: record.fields.skill_id,
        tools: described,
        narrowed,
        max_class,
        model: model_view(&record.fields.model),
        limits,
        first_party: record.first_party,
        created_at_ms: record.created_at.unix_millis(),
    })
}

/// Adds each first-party agent that was never added; one already there, changed or retired by
/// the person, stays as it is. A problem is logged and leaves that agent out; Core still starts.
pub fn install(database: &Database, workspace: WorkspaceId, now: Timestamp) {
    for agent in first_party() {
        let result = database
            .reader()
            .map_err(|error| error.to_string())
            .and_then(|reader| ledger::agent(&reader, agent.id).map_err(|e| e.to_string()));
        match result {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(error) => {
                tracing::error!(agent = agent.id, %error, "first-party agent not read");
                continue;
            }
        }
        let fields = AgentFields {
            name: agent.name.to_string(),
            role: agent.role.to_string(),
            purpose: agent.purpose.to_string(),
            skill_id: agent.skill_id.to_string(),
            tools: None,
            model: None,
            budgets: limits_json(&agent.limits),
        };
        if let Err(error) = ledger::add_agent(
            database,
            workspace,
            agent.id,
            fields,
            true,
            EventId::new(&mut SystemIds),
            now,
        ) {
            tracing::error!(agent = agent.id, %error, "first-party agent not installed");
        }
    }
}

/// `agent.add`: a person's agent for an enabled skill, narrowing it.
pub fn add(
    database: &Database,
    workspace: WorkspaceId,
    tools: &BTreeMap<String, ToolDescriptor>,
    add: &AgentAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let (skill, _) = enabled_skill(database, &add.skill_id)?;
    let limits = add
        .limits
        .clone()
        .unwrap_or_else(|| skill_limits(&skill, 2));
    check_choices(&skill, &add.tools, &limits)?;
    check_model(database, &add.model)?;
    let fields = AgentFields {
        name: add.name.clone(),
        role: add.role.clone(),
        purpose: add.purpose.clone(),
        skill_id: skill.id.clone(),
        tools: add.tools.clone(),
        model: model_record(&add.model),
        budgets: limits_json(&limits),
    };
    let id = uuid::Uuid::now_v7().to_string();
    let record = ledger::add_agent(
        database,
        workspace,
        &id,
        fields,
        false,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::AgentAdded(AgentAdded {
        agent: view(database, tools, record)?,
    }))
}

pub fn list(
    database: &Database,
    tools: &BTreeMap<String, ToolDescriptor>,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let records = ledger::agents(&reader).map_err(refusal)?;
    drop(reader);
    let mut agents = Vec::new();
    for record in records {
        agents.push(view(database, tools, record)?);
    }
    Ok(Message::AgentListing(AgentListing { agents }))
}

pub fn get(
    database: &Database,
    tools: &BTreeMap<String, ToolDescriptor>,
    get: &AgentGet,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let record = ledger::agent(&reader, &get.agent_id)
        .map_err(refusal)?
        .filter(|agent| agent.retired_at.is_none())
        .ok_or_else(|| (ErrorCode::NotFound, format!("no agent `{}`", get.agent_id)))?;
    drop(reader);
    Ok(Message::AgentState(view(database, tools, record)?))
}

/// `agent.update`: the next version, with what is given changed and checked as for a new
/// agent; the skill stays.
pub fn update(
    database: &Database,
    workspace: WorkspaceId,
    tools: &BTreeMap<String, ToolDescriptor>,
    update: &AgentUpdate,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let current = ledger::agent(&reader, &update.agent_id)
        .map_err(refusal)?
        .filter(|agent| agent.retired_at.is_none())
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no agent `{}`", update.agent_id),
            )
        })?;
    drop(reader);
    if update.all_tools && update.tools.is_some() {
        return Err(invalid("give either `tools` or `all_tools`, not both"));
    }
    if update.clear_model && update.model.is_some() {
        return Err(invalid("give either `model` or `clear_model`, not both"));
    }
    let (skill, _) = enabled_skill(database, &current.fields.skill_id)?;
    let mut fields = current.fields.clone();
    if let Some(name) = &update.name {
        fields.name = name.clone();
    }
    if let Some(role) = &update.role {
        fields.role = role.clone();
    }
    if let Some(purpose) = &update.purpose {
        fields.purpose = purpose.clone();
    }
    if update.all_tools {
        fields.tools = None;
    } else if update.tools.is_some() {
        fields.tools = update.tools.clone();
    }
    if update.clear_model {
        fields.model = None;
    } else if update.model.is_some() {
        check_model(database, &update.model)?;
        fields.model = model_record(&update.model);
    }
    let limits = match &update.limits {
        Some(limits) => limits.clone(),
        None => limits_of(&current)?,
    };
    check_choices(&skill, &fields.tools, &limits)?;
    fields.budgets = limits_json(&limits);
    let record = ledger::update_agent(
        database,
        workspace,
        &update.agent_id,
        fields,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::AgentUpdated(AgentUpdated {
        agent: view(database, tools, record)?,
    }))
}

pub fn retire(
    database: &Database,
    workspace: WorkspaceId,
    retire: &AgentRetire,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::retire_agent(
        database,
        workspace,
        &retire.agent_id,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::AgentRetired(AgentRetired {
        agent_id: record.id,
        name: record.fields.name,
    }))
}

/// The agent a task's run follows (M5 T5.3), as Core pins it: the latest active version of the
/// agent the task names, of this workspace. Applied before the skill is pinned:
/// - the skill is the agent's (a task naming another is refused);
/// - the tools are the agent's narrowing (a task may narrow them further, never widen them);
/// - each limit is the task's, at most the agent's;
/// - the model is the task's choice, else the agent's default.
pub fn pin_agent(
    database: &Database,
    workspace: WorkspaceId,
    config: &mut RunConfig,
) -> Result<(), Refusal> {
    let Some(requested) = &config.agent else {
        return Ok(());
    };
    let reader = database.reader().map_err(internal)?;
    let record = ledger::agent(&reader, &requested.id)
        .map_err(refusal)?
        .filter(|agent| agent.retired_at.is_none() && agent.workspace_id == workspace.to_string())
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no active agent `{}`", requested.id),
            )
        })?;
    drop(reader);
    if let Some(skill) = &config.skill
        && skill.id != record.fields.skill_id
    {
        return Err(invalid(format!(
            "the agent `{}` follows the skill `{}`, not `{}`",
            record.fields.name, record.fields.skill_id, skill.id
        )));
    }
    config.skill = Some(SkillPin {
        id: record.fields.skill_id.clone(),
        version: String::new(),
        digest: String::new(),
        procedure: String::new(),
    });
    if let Some(agent_tools) = &record.fields.tools {
        if config.tools.is_empty() {
            config.tools = agent_tools.clone();
        } else if let Some(extra) = config.tools.iter().find(|tool| !agent_tools.contains(tool)) {
            return Err(invalid(format!(
                "tool `{extra}` is not one the agent `{}` may use",
                record.fields.name
            )));
        }
    }
    let limits = limits_of(&record)?;
    let budgets: &mut Budgets = &mut config.budgets;
    budgets.model_calls = budgets.model_calls.min(limits.model_calls);
    budgets.tool_calls = budgets.tool_calls.min(limits.tool_calls);
    budgets.total_tokens = budgets.total_tokens.min(limits.total_tokens);
    budgets.max_output_tokens = budgets.max_output_tokens.min(limits.max_output_tokens);
    budgets.model_attempts = budgets.model_attempts.min(limits.model_attempts);
    if config.model.is_none()
        && config.model_script.is_none()
        && let Some(model) = &record.fields.model
    {
        config.model = Some(ModelPin {
            provider: model.provider.clone(),
            model: model.model.clone(),
            protocol: None,
            adapter_version: None,
            profile_version: None,
        });
    }
    config.agent = Some(AgentPin {
        id: record.id,
        version: u32::try_from(record.version).map_err(internal)?,
        name: record.fields.name,
    });
    Ok(())
}
