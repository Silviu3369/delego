//! What a run pins at start (architecture.md §8.2) and what its task accepts as done (§8.9).

use delego_domain::{DataClass, SideEffectClass};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The run's pinned configuration, stored as `runs.pinned_config_json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunConfig {
    pub system: Vec<String>,
    /// The run's envelope: the tools it may use.
    pub tools: Vec<String>,
    /// The highest side-effect class allowed, `R0`…`R4`.
    pub max_class: String,
    /// The highest data class the run reads, `PUBLIC`…`SECRET`.
    pub data_class: String,
    /// Tool id → the account it uses.
    #[serde(default)]
    pub connections: BTreeMap<String, ConnectionConfig>,
    /// Each tool as it was when Core created the run (fifth independent review, 28 Nov 2026):
    /// the dispatcher refuses a call to a tool that is no longer this one. `None` only for a run
    /// created before Delego pinned them; `Some([])` when Core pinned none (sixth independent
    /// review, 29 Nov 2026), so every tool of that run is refused as not pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_pins: Option<Vec<ToolPin>>,
    pub budgets: Budgets,
    /// Whether the model may ask the user a question (`delego.ask_user`).
    #[serde(default)]
    pub ask_user: bool,
    /// The provider and model the run uses (M2 T2.8). The task names them; Core pins the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelPin>,
    /// Capabilities the run's model must have qualified NATIVE (model-gateway.md §5.3), by
    /// name (`tool_calling`, `structured_output`, ...). Core refuses a model that does not; a
    /// skill declares them from T2.15 on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// A model script (`delego_models::dev_fakes::TurnScript`), honoured only by development
    /// workers built with `dev-fakes`; any other worker refuses the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_script: Option<serde_json::Value>,
    /// How long the user has to decide on an approval, in milliseconds; default 24 hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval_ttl_ms: Option<u64>,
    /// The skill the run follows (M2 T2.15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillPin>,
    /// The artifact version handed over to the run (M4 T4.4, W2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<Handover>,
    /// The agent the run follows (M5 T5.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentPin>,
    /// The person's kept memory the run is told (M5 T5.7, ADR-017), pinned by Core when it
    /// creates the run, newest kept first; a task never names it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub memory: Vec<MemoryPin>,
    /// The plan step the run is (M6 T6.1, ADR-034), pinned by Core when it starts the step; a
    /// task never names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanPin>,
}

/// The plan step a run is (M6 T6.1): its plan run, its step, the outputs it owns and the exact
/// versions it takes from earlier steps, each recorded from the artifact's record when Core
/// started the step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanPin {
    pub plan_run_id: String,
    pub step: String,
    /// The artifact paths the step owns (enforced from M6 T6.2).
    pub outputs: Vec<String>,
    pub inputs: Vec<Handover>,
    /// The work board as Core wrote it when the step started (M6 T6.3): names, versions and
    /// statuses only, never text a model wrote. Fixed for the run, so no slot changes from call
    /// to call.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub board: String,
    /// The notes the plan's other steps had posted when the step started (M6 T6.3), shown to
    /// the model only as data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<NotePin>,
    /// The issues a coordinator found (M6 T6.4): a reworked step's own, or a coordinator's on
    /// the steps it checks. Text a model wrote, shown only as data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<IssuePin>,
    /// The item of a fan-out step the run works on (M6 T6.6): its outputs are then that item's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemPin>,
    /// Who wrote the step's task, when an agent proposed its plan version (M6 T6.7; independent
    /// review, finding 2): the person approved it, but its words are a model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_by: Option<String>,
}

/// The item of a fan-out step a run works on (M6 T6.6, ADR-034). Its text is the plan's, or a
/// coordinator's model wrote it: it reaches the model only as data, never inside the brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemPin {
    /// Its number, from 1.
    pub n: u32,
    pub text: String,
    /// `plan`, or the key of the coordinator step that added it.
    pub added_by: String,
}

/// An issue a coordinator found, as a step's run is shown it (M6 T6.4). `text` is absent for
/// an issue above the run's data class (independent review, 27 Nov 2026): the run learns only
/// that it exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssuePin {
    /// `<step>-<round>-<n>`.
    pub id: String,
    pub step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub resolved: bool,
    pub data_class: String,
}

/// A note of another step of the plan, as a step's run is shown it (M6 T6.3). `text` is absent
/// for a note above the run's data class: the run learns only that a note exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotePin {
    pub seq: i64,
    pub step: String,
    /// `observation`, `question` or `blocker`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<serde_json::Value>,
    pub data_class: String,
}

/// One kept memory item, as a run is told it (M5 T5.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryPin {
    /// The kept version's id.
    pub id: String,
    /// The item, across its versions.
    pub memory_id: String,
    pub version: u32,
    /// Exactly what the person kept.
    pub statement: String,
    pub data_class: String,
    pub kept_at_ms: i64,
    /// The run that proposed it, if a model did, and whether that run was tainted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by_run: Option<String>,
    #[serde(default)]
    pub origin_tainted: bool,
    /// The plan step's note it comes from, when the person proposed one (M6 T6.8): then
    /// `proposed_by_run` is the run that wrote the note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_note: Option<MemoryNotePin>,
}

/// The note a kept memory item comes from (M6 T6.8): its plan run, its number and its step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryNotePin {
    pub plan_run_id: String,
    pub seq: i64,
    pub step: String,
}

/// The agent a run follows (M5 T5.3). A task names `id`; when Core creates the run it pins the
/// agent's latest active version and records its version and name, whatever the task said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentPin {
    pub id: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub name: String,
}

/// The artifact version a task hands over to its run (M4 T4.4, W2: the report a W1 run wrote,
/// to publish). A task names `artifact_id`; when Core creates the run it checks the artifact is
/// of the run's workspace and records the rest from the artifact's record, replacing whatever
/// the task said. The run's check by code requires exactly this version to be published.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handover {
    pub artifact_id: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub version: u32,
    /// Hex SHA-256 of the artifact's bytes.
    #[serde(default)]
    pub sha256: String,
}

/// A skill pinned for one run (architecture.md §8.2, §12): the exact version and procedure the
/// run uses, whatever version is enabled later. The procedure enters every model call of the
/// run in the skills slot; the skill's tools and limits are the run's envelope and budgets,
/// set when the run is created. A task names only `id`; Core fills the rest from the enabled
/// version, replacing whatever the task said (T2.16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillPin {
    /// `<namespace>/<name>`.
    pub id: String,
    #[serde(default)]
    pub version: String,
    /// Hex SHA-256 of the package (`delego_skills::Package::digest`).
    #[serde(default)]
    pub digest: String,
    /// The body of the skill's `SKILL.md`.
    #[serde(default)]
    pub procedure: String,
    /// The files of the version a run may read on demand with `skill.read` (M5 T5.13): its
    /// `references/` and `assets/` text files, each with its SHA-256. Core fills them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SkillFilePin>,
    /// The skill whose check by code judges the run's output, when it is not this one: a skill
    /// written in Agent Studio is judged by its template's rubric (M5 T5.13). Core fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rubric: Option<String>,
}

/// A file of the pinned skill a run may read on demand (M5 T5.13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillFilePin {
    /// Its path in the package, as `references/prices.md`.
    pub path: String,
    /// Hex SHA-256 of its bytes: what `skill.read` checks before it answers.
    pub sha256: String,
    pub bytes: u64,
}

/// The provider and model a run is pinned to (architecture.md §8.2). A task gives `provider`
/// and `model`; when Core creates the run it checks both are enabled and records the rest, and
/// whatever the task said about the rest is replaced. The run uses exactly this or waits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPin {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_version: Option<u32>,
    /// The model's context window in tokens, as configured for its profile when the run was
    /// created; `None`: not configured, so the engine's conservative default applies (M5
    /// T5.5, external audit F5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionConfig {
    /// The account (M4): a task names only this; Core fills the token's name and the
    /// destination from the active account and refuses a task that names others.
    pub connection_id: String,
    #[serde(default)]
    pub credential: String,
    /// The account's one destination (M4), pinned with the account when the run is created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
}

/// A tool as a run pinned it: its id, its version (an MCP tool's reviewed digest), its class
/// (`R0`…`R4`) and whether its request leaves this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolPin {
    pub tool_id: String,
    pub version: String,
    pub class: String,
    pub egress: bool,
}

/// Budgets enforced before each model call and each dispatch (§8.7). Wall-clock time is the
/// run's deadline. Monetary cost arrives with providers that report it (M2); operations run
/// one at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budgets {
    pub model_calls: u32,
    pub tool_calls: u32,
    pub total_tokens: u64,
    pub max_output_tokens: u32,
    /// Attempts per model call, the first one included.
    pub model_attempts: u32,
}

/// What code checks before a run may succeed, stored as `tasks.acceptance_json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acceptance {
    /// Tools that must have a successful operation (a receipt) in the run.
    #[serde(default)]
    pub required_receipts: Vec<String>,
    /// Artifacts (by path id) the run must have produced.
    #[serde(default)]
    pub required_artifacts: Vec<String>,
}

pub(crate) fn side_effect_class(name: &str) -> Option<SideEffectClass> {
    use SideEffectClass::*;
    [R0, R1, R2, R3, R4]
        .into_iter()
        .find(|class| format!("{class:?}") == name)
}

pub(crate) fn data_class(name: &str) -> Option<DataClass> {
    use DataClass::*;
    [Public, Internal, Confidential, Secret]
        .into_iter()
        .find(|class| format!("{class:?}").to_ascii_uppercase() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_parse_and_unknown_names_do_not() {
        assert_eq!(side_effect_class("R3"), Some(SideEffectClass::R3));
        assert_eq!(side_effect_class("r3"), None);
        assert_eq!(data_class("CONFIDENTIAL"), Some(DataClass::Confidential));
        assert_eq!(data_class("Confidential"), None);
    }

    /// Fourth independent review, 28 Nov 2026 (finding 5b): the shell reads a plan step's
    /// accounts and hand-over from these names (`delego_client::shell::account_ids`,
    /// `handover_id`) to show them in the native confirmation; Core binds them by the same.
    #[test]
    fn a_tasks_accounts_and_hand_over_are_named_as_the_shell_reads_them() {
        let config: RunConfig = serde_json::from_value(serde_json::json!({
            "system": [], "tools": ["repository.publish"], "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 1, "tool_calls": 1, "total_tokens": 1, "max_output_tokens": 1,
                        "model_attempts": 1},
            "connections": {"repository.publish": {"connection_id": "acc-1"}},
            "handover": {"artifact_id": "art-1"}
        }))
        .expect("a task's choices");
        assert_eq!(
            config.connections["repository.publish"].connection_id,
            "acc-1"
        );
        assert_eq!(
            config.handover.map(|handover| handover.artifact_id),
            Some("art-1".to_string())
        );
    }

    #[test]
    fn unknown_configuration_fields_are_refused() {
        let text = r#"{"required_receipts": [], "required_artefacts": ["typo"]}"#;
        assert!(serde_json::from_str::<Acceptance>(text).is_err());
    }
}
