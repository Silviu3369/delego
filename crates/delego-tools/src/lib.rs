//! Tool dispatcher, tool registry and built-in tools: the only path to a side effect.
//!
//! M1 (T1.7): the [`Tool`] interface and the [`DispatchToken`] that only this crate can create,
//! strict argument parsing, the argument-schema subset, the [`Registry`] and the
//! [`Dispatcher`]. M2 (T2.14): the [`builtin`] tools of W1.

pub mod builtin;
pub mod connectors;
#[cfg(feature = "dev-fakes")]
pub mod dev_fakes;
mod dispatcher;
pub mod documents;
mod json;
pub mod mcp;
mod registry;
mod schema;
mod tool;

/// Re-exported so the run engine can bind a tool to its account without depending on
/// `delego-secrets` (architecture.md §6).
pub use delego_secrets::CredentialRef;
pub use dispatcher::{
    CallError, ConnectionBinding, DispatchError, Dispatcher, Limits, Outcome, PinnedTool,
    ProposedCall, RunContext, failpoints,
};
pub use json::parse_strict;
pub use registry::{DESCRIPTION_MAX_CHARS, Registry, check_description};
pub use schema::{ArgumentSchema, close_for_review};
pub use tool::{
    BoxFuture, DispatchToken, QueryOutcome, Tool, ToolDescriptor, ToolFailure, ToolInvocation,
    ToolOutcome, ToolRun,
};
