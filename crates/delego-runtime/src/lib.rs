//! The run engine: leases, steps, budgets, cancellation and completion checks.
//!
//! M1 (T1.8): [`Engine`] drives one run at a time through model calls and tool calls, with the
//! waiting states of architecture.md §8.1. The model is any [`delego_models::ModelGateway`];
//! tools go through the [`delego_tools::Dispatcher`].

mod config;
mod conversation;
mod engine;

pub use config::{
    Acceptance, AgentPin, Budgets, ConnectionConfig, Handover, IssuePin, ItemPin, MemoryNotePin,
    MemoryPin, ModelPin, NotePin, PlanPin, RunConfig, SkillFilePin, SkillPin, ToolPin,
};
pub use conversation::tokens_in_receipt;
pub use engine::{
    ASK_USER, Drive, Effect, Engine, EngineError, RunSpec, Summary, answer_approval, failpoints,
    start_run,
};
