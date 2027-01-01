//! The tool interface (architecture.md §8.3).
//!
//! Anyone may implement [`Tool`], but only this crate can call [`Tool::invoke`] or
//! [`Tool::query`]: both take a [`DispatchToken`], which only the dispatcher can create (Q7).

use delego_artifacts::store::ArtifactRecord;
use delego_domain::{DataClass, RunId, SideEffectClass, WorkspaceId};
use delego_secrets::Secret;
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
    pub(crate) fn new() -> Self {
        DispatchToken { _private: () }
    }
}

/// What the dispatcher needs to know about a tool before calling it.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDescriptor {
    pub id: String,
    pub version: String,
    /// What the tool does, as grants name it (security.md §5.1), for example `send`.
    pub operation: String,
    /// What the tool does, told to the model as the tool's description (M5 T5.18): written by
    /// Delego for its own tools; for an MCP tool, the text the person accepted at review, never
    /// the server's live one (T5.11). The registry refuses a tool without one.
    pub description: String,
    pub class: SideEffectClass,
    /// The request itself leaves the machine (security.md §4.3).
    pub egress: bool,
    /// The argument that holds the destination (address, URL, path), if any; grants and
    /// approvals show and bound it.
    pub destination_argument: Option<String>,
    /// JSON Schema of the arguments, in the subset `delego-tools` validates.
    pub schema: Value,
    /// Repeating a call with the same idempotency key has no second effect.
    pub idempotent: bool,
    /// The tool can answer [`Tool::query`] for an outcome that was lost.
    pub queryable: bool,
    /// Arguments that name artifacts by id (a string, or a list of strings). The dispatcher
    /// resolves each in the run's workspace; their SHA-256 enters the action digest and the
    /// approval subject, so an approval binds the exact bytes (M2 lesson 7).
    pub artifact_arguments: Vec<String>,
    /// The argument that holds the path of the Delego artifact the tool writes, if it writes
    /// one (M6 T6.2, ADR-034 §5). A run that is a plan step may write only the paths its step
    /// owns: the dispatcher refuses any other before an operation exists.
    pub artifact_path_argument: Option<String>,
}

/// The run a call belongs to, from the dispatcher's run context, never from the model. A
/// tool that reads or writes Delego data stays inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolRun {
    pub run: RunId,
    pub workspace: WorkspaceId,
    /// The highest data class the run may read (its pinned configuration).
    pub data_class: DataClass,
    /// The run has incorporated untrusted content; what it writes is untrusted too.
    pub tainted: bool,
}

/// One call, after validation and canonicalisation.
#[derive(Clone, Copy, Debug)]
pub struct ToolInvocation<'a> {
    pub run: ToolRun,
    pub arguments: &'a Value,
    /// Stable for the operation across attempts (`delego-op-<uuid>`).
    pub idempotency_key: &'a str,
    /// The credential of the run's connection for this tool, resolved by the dispatcher right
    /// before the call; never in model context.
    pub credential: Option<&'a Secret>,
    /// Where the action goes, exactly as the policy and the approval saw it: the destination
    /// argument's value, or, for a tool without one, its account's one destination (M4 T4.3).
    /// A tool that acts on an account writes only there.
    pub destination: Option<&'a str>,
    /// The artifacts the arguments name, at the exact versions whose hashes the action digest
    /// binds (M2 lesson 7): a tool that publishes an artifact sends these bytes and no others.
    pub artifacts: &'a [ArtifactRecord],
    /// The account or tool server the run's connection for this tool names, as Core pinned it:
    /// a tool that acts on one acts only on its own (fifth independent review, 28 Nov 2026).
    pub connection: Option<delego_domain::ConnectionId>,
}

/// A tool call that completed.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolOutcome {
    Done { receipt: Value },
}

/// A tool call that did not complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolFailure {
    /// The effect certainly did not happen, and the same call will not succeed. The text is
    /// recorded and shown to the model so it can correct the call: never a secret.
    Definite(String),
    /// The effect certainly did not happen; the same call may succeed later (busy, rate limited).
    Transient(String),
    /// The effect may or may not have happened (the operation becomes `UNKNOWN`). A call that
    /// does not answer in time is treated the same way by the dispatcher.
    Ambiguous(String),
    /// The effect certainly did not happen, and the account the call used must be fixed: the
    /// service refused its token (expired or revoked), the token lacks a permission, or the
    /// destination is not visible to it. For a tool bound to an account the operation waits for
    /// the person's new token (ADR-033); otherwise it fails like `Definite`. Never for an
    /// answer that may follow a write. The text is the tool's words, never a secret.
    Account(String),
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

    /// Whether a call with these arguments may take minutes: it reads a file, which waits for its
    /// turn (M10 T10.7). Its time limit is then [`crate::Limits::long_call_timeout`].
    fn may_take_long(&self, _arguments: &Value) -> bool {
        false
    }

    /// Whether the call with this invocation's idempotency key took effect. It is given the same
    /// invocation as [`Tool::invoke`] (arguments, destination, artifacts, credential), so a tool
    /// can look the effect up where it would have made it. Tools that cannot tell keep the
    /// default; the operation then waits for reconciliation.
    fn query<'a>(
        &'a self,
        _invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, QueryOutcome> {
        Box::pin(async { QueryOutcome::StillUnknown })
    }
}
