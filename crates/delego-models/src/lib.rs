//! Model gateway: message model, protocol-family adapters, capability profiles, qualification.
//!
//! M1 (T1.6): only the Delego message model, the [`ModelGateway`] interface the run engine calls,
//! and [`assemble`], which turns a stream of events into one response. No adapter, no network:
//! the protocol adapters arrive in M2 (model-gateway.md).

pub mod adapters;
#[cfg(feature = "dev-fakes")]
pub mod dev_fakes;
pub mod egress;
mod message;
mod sealing;
pub mod sse;

pub use message::{
    AssembledResponse, FinishReason, Message, ModelError, ModelGateway, ModelRequest,
    ProviderEnvelope, StreamEvent, ToolCall, ToolSpec, Usage, assemble,
};
pub use sealing::StateSealer;
