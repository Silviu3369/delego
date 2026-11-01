//! Tool dispatcher, tool registry and built-in tools: the only path to a side effect.
//!
//! M1 (T1.6): the [`Tool`] interface and the [`DispatchToken`] that only this crate can create.
//! The dispatcher arrives in T1.7.

mod tool;

pub use tool::{
    BoxFuture, DispatchToken, QueryOutcome, Tool, ToolDescriptor, ToolFailure, ToolInvocation,
    ToolOutcome,
};
