//! Model gateway: message model, protocol-family adapters, capability profiles, qualification.
//!
//! The Delego message model and the [`ModelGateway`] interface the run engine calls (M1 T1.6);
//! the egress client (T2.2), the SSE parser (T2.3), the protocol adapters and the HTTP gateway
//! (T2.4). Capability profiles and qualification arrive later in M2 (model-gateway.md).

pub mod adapters;
#[cfg(feature = "dev-fakes")]
pub mod dev_fakes;
pub mod egress;
#[cfg(feature = "dev-fakes")]
pub mod fake_provider;
#[cfg(feature = "dev-fakes")]
pub mod fake_scripts;
pub mod gateway;
mod message;
pub mod qualification;
mod sealing;
pub mod sse;

pub use message::{
    AssembledResponse, EgressRecord, FinishReason, Message, ModelError, ModelGateway, ModelRequest,
    OutputSpec, ProviderEnvelope, StreamEvent, ToolCall, ToolSpec, Usage, assemble,
};
pub use sealing::StateSealer;
