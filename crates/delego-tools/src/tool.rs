//! The tool interface (architecture.md §8.3).
//!
//! Anyone may implement [`Tool`], but only this crate can call [`Tool::invoke`] or
//! [`Tool::query`]: both take a [`DispatchToken`], which only the dispatcher can create (Q7).

use delego_domain::SideEffectClass;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

/// A boxed future, so that [`Tool`] can be used as a trait object in the registry.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Proof that the call comes from the dispatcher, after intent commit, policy and approval.
///
/// It has a private field and no public constructor, so code outside `delego-tools` cannot
/// obtain one. A tool cannot be invoked without it:
///
/// ```compile_fail
/// let token = delego_tools::DispatchToken { _private: () };
/// ```
///
/// ```compile_fail
/// let token = delego_tools::DispatchToken::new();
/// ```
#[derive(Debug)]
pub struct DispatchToken {
    _private: (),
}

impl DispatchToken {
    // Used by the dispatcher (T1.7).
    #[allow(dead_code)]
    pub(crate) fn new() -> Self {
        DispatchToken { _private: () }
    }
}

/// What the dispatcher needs to know about a tool before calling it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDescriptor {
    pub id: String,
    pub version: String,
    pub class: SideEffectClass,
    /// JSON Schema of the arguments.
    pub schema: Value,
    /// Repeating a call with the same idempotency key has no second effect.
    pub idempotent: bool,
    /// The tool can answer [`Tool::query`] for an outcome that was lost.
    pub queryable: bool,
}

/// One call, after validation and canonicalisation.
#[derive(Clone, Copy, Debug)]
pub struct ToolInvocation<'a> {
    pub arguments: &'a Value,
    /// Stable for the operation across attempts (`delego-op-<uuid>`).
    pub idempotency_key: &'a str,
}

/// A tool call that completed.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolOutcome {
    Done { receipt: Value },
}

/// A tool call that did not complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolFailure {
    /// The effect certainly did not happen.
    Definite(String),
    /// The effect may or may not have happened (the operation becomes `UNKNOWN`).
    Ambiguous(String),
    /// No answer in time; treated like `Ambiguous` for side-effecting tools.
    Timeout,
}

/// The answer to a reconciliation query.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryOutcome {
    Happened { receipt: Value },
    DidNotHappen,
    StillUnknown,
}

pub trait Tool: Send + Sync {
    fn descriptor(&self) -> ToolDescriptor;

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>>;

    /// Whether the call with this idempotency key took effect. Tools that cannot tell keep the
    /// default; the operation then waits for reconciliation.
    fn query<'a>(
        &'a self,
        _idempotency_key: &'a str,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, QueryOutcome> {
        Box::pin(async { QueryOutcome::StillUnknown })
    }
}
