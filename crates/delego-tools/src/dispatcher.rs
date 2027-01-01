//! The dispatcher: the only code that calls a tool (architecture.md §8.3 steps 2–13, §8.5).
//!
//! [`Dispatcher::dispatch`] takes one tool call the model proposed for one step of a run and
//! moves it as far as it can go: validation, canonical arguments and digest, intent commit,
//! policy, approval, the call itself and its receipt. It is safe to call again for the same
//! step after a crash, after the user decided on an approval, or after a lost lease was
//! regained: the step's operation is found again by its key and continues from its stored
//! status, and a finished operation returns its stored outcome without a second call.
//!
//! Rules this module keeps:
//! - Nothing reaches a tool before its intent is committed and policy allowed the exact action.
//! - Policy runs again immediately before every attempt; a revocation or an exhausted budget
//!   stops the call even after approval.
//! - A lost response, a timeout or a crash during a call makes the operation UNKNOWN. It is
//!   never retried blindly: [`Dispatcher::reconcile`] asks the tool if it can answer, re-sends
//!   with the same idempotency key if the tool honours keys, and otherwise leaves it for the
//!   user.
//! - Only definite, transient failures are retried, as new attempts with the same key.
//! - Credentials are resolved here, right before each call, and never returned.
//!
//! Ledger writes are blocking SQLite transactions on the writer thread; they are short and no
//! transaction is held across a tool call.

use crate::json::parse_strict;
use crate::registry::{Registered, Registry};
use crate::tool::{
    DispatchToken, QueryOutcome, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome, ToolRun,
};
use delego_artifacts::store::{ArtifactRecord, artifact};
use delego_domain::canonical::CanonicalArgs;
use delego_domain::{
    ApprovalId, AttemptId, Clock, ConnectionId, DataClass, EventId, OperationId, OperationStatus,
    SystemIds, Taint, Timestamp, WorkspaceId,
};
use delego_ledger::digest::{ActionDigest, action_digest};
use delego_ledger::{
    self as ledger, AttemptResult, Fence, LedgerError, NewApproval, NewOperation, OperationKind,
    OperationRecord, Settlement, ToolIdentity,
};
use delego_observability::failpoint::{self, Action as Failpoint};
use delego_policy::{
    Action, Basis, Decision, DenyReason, Envelope, ParamValue, PolicyInput, decide,
};
use delego_secrets::{CredentialRef, CredentialStore, Secret};
use delego_storage::Database;
use delego_storage::paths::check_logical_path;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// The longest reason of a definite tool failure that is kept and shown to the model.
pub const MAX_FAILURE_REASON_CHARS: usize = 500;

/// Why an operation waits when its account's token cannot be read (ADR-033).
const TOKEN_NOT_STORED: &str =
    "the account's token is not stored on this computer: enter it in Connections, Accounts";

/// Whether `binding` is one of Delego's accounts (its token in the account namespace), the only
/// kind of connection a person can fix by entering a new token (ADR-033).
fn is_account(binding: &ConnectionBinding) -> bool {
    binding.credential.as_ref().is_some_and(|credential| {
        credential
            .name()
            .starts_with(ledger::ACCOUNT_CREDENTIAL_PREFIX)
    })
}

/// At most [`MAX_FAILURE_REASON_CHARS`] characters of a tool's words.
fn kept_reason(text: &str) -> String {
    let mut kept: String = text.chars().take(MAX_FAILURE_REASON_CHARS).collect();
    if kept.len() < text.len() {
        kept.push('…');
    }
    kept
}

/// Failpoints at the boundaries of architecture.md §8.5, for the recovery tests (gate Q1).
/// `abort` stops the process there; at [`failpoints::AFTER_INVOKE`], `error` and `drop` also
/// lose the tool's response.
pub mod failpoints {
    pub const BEFORE_INTENT: &str = "dispatch.before_intent";
    pub const AFTER_INTENT: &str = "dispatch.after_intent";
    pub const BEFORE_INVOKE: &str = "dispatch.before_invoke";
    pub const AFTER_INVOKE: &str = "dispatch.after_invoke";
    pub const AFTER_RECEIPT: &str = "dispatch.after_receipt";
    /// Just after an attempt ended with "the account must be fixed" was committed, before the
    /// run records its wait (ADR-033).
    pub const AFTER_ACCOUNT_WAIT: &str = "dispatch.after_account_wait";
}

/// The account a tool uses in this run, from the run's pinned configuration. Model output never
/// chooses it (security.md §8.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionBinding {
    pub id: ConnectionId,
    /// The connection's credential; `None` for a connection that uses none (an MCP tool server,
    /// M5 T5.11): its calls carry no credential at all.
    pub credential: Option<CredentialRef>,
    /// The one destination the account may write to (M4 T4.2), fixed when the account was
    /// added. A tool without a destination argument acts there ([`destination`]).
    pub destination: Option<String>,
}

/// What the dispatcher needs to know about the run.
#[derive(Clone, Debug)]
pub struct RunContext {
    pub fence: Fence,
    pub workspace: WorkspaceId,
    pub taint: Taint,
    pub envelope: Envelope,
    pub tool_calls_remaining: u32,
    /// The highest data class the run has read; any of it may travel with the action.
    pub data_class: DataClass,
    /// Tool id → the account it uses.
    pub connections: BTreeMap<String, ConnectionBinding>,
    /// For a run that is a plan step (M6 T6.2, ADR-034 §5): the artifact paths its step owns,
    /// the only ones it may write. `None` for any other run.
    pub owned_outputs: Option<Vec<String>>,
    /// Each tool of the run as it was when Core created the run, by id (fifth independent
    /// review, 28 Nov 2026). `None` for a run created before Delego pinned them.
    pub pinned_tools: Option<BTreeMap<String, PinnedTool>>,
}

/// A tool as a run pinned it: which version it is (an MCP tool's reviewed digest), its class,
/// and whether its request leaves this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedTool {
    pub version: String,
    pub class: delego_domain::SideEffectClass,
    pub egress: bool,
}

/// One tool call as the model proposed it, for one step of the run.
#[derive(Clone, Copy, Debug)]
pub struct ProposedCall<'a> {
    /// Stable for the step across replays, so the step finds its operation again.
    pub step_key: &'a str,
    pub tool: &'a str,
    /// The raw argument text, exactly as the model produced it.
    pub arguments: &'a str,
}

#[derive(Clone, Debug)]
pub struct Limits {
    /// How long one call may take before its outcome counts as unknown.
    pub call_timeout: Duration,
    /// The same for a call whose tool says it may take long ([`crate::Tool::may_take_long`]).
    pub long_call_timeout: Duration,
    /// Attempts per operation for transient failures, the first one included.
    pub max_attempts: u32,
    pub retry_delay: Duration,
    /// A larger receipt is replaced by its size and hash.
    pub max_receipt_bytes: usize,
    /// How long the user has to decide on an approval.
    pub approval_ttl: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            call_timeout: Duration::from_secs(30),
            // A file is read in at most a minute, perhaps twice, after others have been.
            long_call_timeout: Duration::from_secs(5 * 60),
            max_attempts: 3,
            retry_delay: Duration::from_millis(200),
            max_receipt_bytes: 256 * 1024,
            approval_ttl: Duration::from_secs(24 * 60 * 60),
        }
    }
}

/// Why a call was refused before any operation existed. It goes back to the model as the
/// tool result; nothing was recorded or executed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    UnknownTool(String),
    InvalidJson(String),
    InvalidArguments(Vec<String>),
    /// A number outside ±(2^53 − 1) or not finite: large ids and amounts are text.
    UnsafeNumber(String),
    /// An argument names an artifact that does not exist in the run's workspace.
    UnknownArtifact(String),
    /// A plan step's run writes an artifact at a path its step does not own (M6 T6.2): the
    /// sentence says which paths it may write. Recorded as `tool.refused` on the run's stream.
    NotOwned(String),
    /// The tool is not the one the run pinned when Core created it: another version, class or
    /// egress (a re-review, or another server's tool under the same id). Recorded as
    /// `tool.refused` on the run's stream.
    ToolChanged(String),
    /// The store could not be read while the call was checked: no refusal of the call. The
    /// drive fails and the run is driven again (eighth independent review, 30 Nov 2026).
    Storage(String),
}

/// Where the step's operation stands after this call.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Rejected(CallError),
    /// The run waits for the user's decision on `approval` (WAITING(APPROVAL)).
    AwaitingApproval {
        operation: OperationId,
        approval: ApprovalId,
    },
    Denied {
        operation: OperationId,
        reason: String,
    },
    /// The receipt is untrusted data; the run updates its taint (step 14).
    Succeeded {
        operation: OperationId,
        receipt: Value,
    },
    Failed {
        operation: OperationId,
        error_class: String,
    },
    /// The effect may or may not have happened; the run waits with RECONCILIATION.
    Unknown {
        operation: OperationId,
    },
    /// The run was cancelled before this operation was dispatched.
    Cancelled {
        operation: OperationId,
    },
    /// The effect certainly did not happen and the account must be fixed: the run waits with
    /// CONNECTION_REQUIRED until the person enters a new token (ADR-033). `reason` is the
    /// tool's words or what Delego found, never a secret.
    AwaitingAccount {
        operation: OperationId,
        reason: String,
    },
}

#[derive(Debug)]
pub enum DispatchError {
    /// Includes `StaleFence`: another worker owns the run now, so this one must stop.
    Ledger(LedgerError),
    /// A stored value could not be read back.
    Corrupt(String),
}

impl From<LedgerError> for DispatchError {
    fn from(error: LedgerError) -> Self {
        DispatchError::Ledger(error)
    }
}

impl From<delego_storage::StorageError> for DispatchError {
    fn from(error: delego_storage::StorageError) -> Self {
        DispatchError::Ledger(LedgerError::Storage(error))
    }
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DispatchError::Ledger(error) => write!(f, "{error}"),
            DispatchError::Corrupt(what) => write!(f, "stored value unreadable: {what}"),
        }
    }
}

impl std::error::Error for DispatchError {}

/// A call that passed steps 2–3.
struct Checked<'r> {
    entry: &'r Registered,
    arguments: CanonicalArgs,
    digest: ActionDigest,
    connection: Option<ConnectionBinding>,
    /// The artifacts the arguments name, resolved in the run's workspace.
    artifacts: Vec<ArtifactRecord>,
}

fn event_id() -> EventId {
    EventId::new(&mut SystemIds)
}

/// Invariant (M6 T6.2, ADR-034 §5): a run that is a plan step writes a Delego artifact only at a
/// path its step owns. The path is compared as the content store will name it (`/` between its
/// parts); a path the store would refuse anyway is left to the tool. Any other run, and any tool
/// that writes no artifact, is not concerned.
fn check_owned(
    run: &RunContext,
    descriptor: &crate::tool::ToolDescriptor,
    arguments: &Value,
) -> Result<(), CallError> {
    let (Some(owned), Some(argument)) = (&run.owned_outputs, &descriptor.artifact_path_argument)
    else {
        return Ok(());
    };
    let Some(path) = arguments.get(argument).and_then(Value::as_str) else {
        return Ok(());
    };
    let Ok(named) = check_logical_path(path) else {
        return Ok(());
    };
    if owned.iter().any(|own| own == named.as_str()) {
        return Ok(());
    }
    let allowed: Vec<String> = owned.iter().map(|own| format!("`{own}`")).collect();
    Err(CallError::NotOwned(format!(
        "this run is a step of a plan and writes only the outputs its step owns ({}); `{}` is \
         not one of them",
        allowed.join(", "),
        named.as_str()
    )))
}

/// Invariant (fifth independent review, 28 Nov 2026): a run calls a tool only as it was when
/// Core created the run, which is what the person saw when approving a plan's run or enabling a
/// routine: the same version (an MCP tool's reviewed digest), class and egress. Any other tool
/// under that id is refused before an operation exists. A tool outside the run's envelope is
/// left to the policy, which denies it with its operation recorded. A run created before Delego
/// pinned its tools is not concerned.
fn check_pinned(
    run: &RunContext,
    descriptor: &crate::tool::ToolDescriptor,
) -> Result<(), CallError> {
    let Some(pinned) = &run.pinned_tools else {
        return Ok(());
    };
    let Some(pin) = pinned.get(&descriptor.id) else {
        // A tool outside the run's envelope is the policy's to deny (OUTSIDE_ENVELOPE), with
        // its operation recorded; one inside it that the run did not pin (it was not in this
        // build then) is refused here.
        if !run.envelope.tools.iter().any(|tool| tool == &descriptor.id) {
            return Ok(());
        }
        return Err(CallError::ToolChanged(format!(
            "`{}` is not a tool this run was created with",
            descriptor.id
        )));
    };
    let same = pin.version == descriptor.version
        && pin.class == descriptor.class
        && pin.egress == descriptor.egress;
    if same {
        return Ok(());
    }
    Err(CallError::ToolChanged(format!(
        "`{}` changed since this run was created (it was version {}, {:?}{}; it is now version \
         {}, {:?}{}): nothing was done",
        descriptor.id,
        pin.version,
        pin.class,
        if pin.egress {
            ", off this computer"
        } else {
            ""
        },
        descriptor.version,
        descriptor.class,
        if descriptor.egress {
            ", off this computer"
        } else {
            ""
        },
    )))
}

fn deny_reason(reason: DenyReason) -> &'static str {
    match reason {
        DenyReason::DestructiveAction => "destructive_action",
        DenyReason::OutsideWorkspace => "outside_workspace",
        DenyReason::OutsideEnvelope => "outside_envelope",
        DenyReason::BudgetExhausted => "budget_exhausted",
        DenyReason::SecretData => "secret_data",
        DenyReason::Revoked => "revoked",
        DenyReason::UserDenied => "user_denied",
        DenyReason::ToolDisabled => "tool_disabled",
        DenyReason::ToolChanged => "tool_changed",
    }
}

/// Where the action goes: the destination argument's value if the tool has one; otherwise, for
/// a tool bound to an account, the account's one destination (M4 T4.3). The model names a
/// destination only through an argument, never the account's; the approval, the policy and the
/// tool all use this one value.
fn destination(checked: &Checked<'_>) -> Option<String> {
    match &checked.entry.descriptor.destination_argument {
        Some(name) => checked
            .arguments
            .value()
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_string),
        None => checked
            .connection
            .as_ref()
            .and_then(|binding| binding.destination.clone()),
    }
}

/// What an approval of this call authorises, as the approval screen shows it (§8.3 step 7).
fn subject(checked: &Checked<'_>) -> Value {
    let descriptor = &checked.entry.descriptor;
    json!({
        "tool": descriptor.id,
        "version": descriptor.version,
        "operation": descriptor.operation,
        "class": format!("{:?}", descriptor.class),
        "egress": descriptor.egress,
        "destination": destination(checked),
        "connection": checked.connection.as_ref().map(|binding| binding.id.to_string()),
        "arguments": checked.arguments.value(),
        "artifacts": checked.artifacts.iter().map(|artifact| json!({
            "id": artifact.id,
            "path_id": artifact.path_id,
            "version": artifact.version,
            "media_type": artifact.media_type,
            "sha256": hex(&artifact.sha256),
        })).collect::<Vec<_>>(),
        "digest": checked.digest.to_hex(),
    })
}

/// The artifact ids the arguments name, from the descriptor's artifact arguments.
fn artifact_ids(descriptor: &ToolDescriptor, arguments: &Value) -> Vec<String> {
    let mut ids = Vec::new();
    for name in &descriptor.artifact_arguments {
        match arguments.get(name) {
            Some(Value::String(id)) => ids.push(id.clone()),
            Some(Value::Array(items)) => {
                ids.extend(items.iter().filter_map(Value::as_str).map(str::to_string))
            }
            _ => {}
        }
    }
    ids
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a tool is given for `checked`, by invoke and by query alike: the run, the canonical
/// arguments, the operation's idempotency key, the resolved credential, the destination the
/// policy decided on, and the artifacts the digest binds.
fn invocation<'a>(
    run: &RunContext,
    checked: &'a Checked<'_>,
    key: &'a str,
    credential: Option<&'a Secret>,
    destination: Option<&'a str>,
) -> ToolInvocation<'a> {
    ToolInvocation {
        run: ToolRun {
            run: run.fence.run,
            workspace: run.workspace,
            data_class: run.data_class,
            tainted: run.taint == Taint::UNTRUSTED,
        },
        arguments: checked.arguments.value(),
        idempotency_key: key,
        credential,
        destination,
        artifacts: &checked.artifacts,
        connection: checked.connection.as_ref().map(|binding| binding.id),
    }
}

pub struct Dispatcher {
    database: Arc<Database>,
    registry: Registry,
    credentials: Arc<dyn CredentialStore>,
    clock: Arc<dyn Clock>,
    limits: Limits,
}

impl Dispatcher {
    pub fn new(
        database: Arc<Database>,
        registry: Registry,
        credentials: Arc<dyn CredentialStore>,
        clock: Arc<dyn Clock>,
        limits: Limits,
    ) -> Self {
        Dispatcher {
            database,
            registry,
            credentials,
            clock,
            limits,
        }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// Steps 2–3: known tool, strict JSON, schema, safe numbers, canonical form, digest.
    fn check(&self, run: &RunContext, call: ProposedCall<'_>) -> Result<Checked<'_>, CallError> {
        let entry = self
            .registry
            .get(call.tool)
            .ok_or_else(|| CallError::UnknownTool(call.tool.to_string()))?;
        check_pinned(run, &entry.descriptor)?;
        let value = parse_strict(call.arguments).map_err(CallError::InvalidJson)?;
        entry
            .schema
            .validate(&value)
            .map_err(CallError::InvalidArguments)?;
        let arguments = CanonicalArgs::new(value)
            .map_err(|error| CallError::UnsafeNumber(error.to_string()))?;
        check_owned(run, &entry.descriptor, arguments.value())?;
        let connection = run.connections.get(call.tool).cloned();
        // Artifacts are resolved in the run's own workspace only; their hashes bind the
        // digest, so an approval covers these exact bytes (M2 lesson 7).
        let mut artifacts = Vec::new();
        for id in artifact_ids(&entry.descriptor, arguments.value()) {
            let found = self
                .database
                .reader()
                .map_err(|error| error.to_string())
                .and_then(|reader| artifact(&reader, &id).map_err(|error| error.to_string()));
            match found {
                Ok(Some(record)) if record.workspace_id == run.workspace.to_string() => {
                    artifacts.push(record)
                }
                Ok(_) => return Err(CallError::UnknownArtifact(id)),
                Err(reason) => return Err(CallError::Storage(format!("{id}: {reason}"))),
            }
        }
        let hashes: Vec<[u8; 32]> = artifacts.iter().map(|artifact| artifact.sha256).collect();
        let digest = action_digest(
            &entry.descriptor.id,
            &entry.descriptor.version,
            &entry.schema_digest,
            connection.as_ref().map(|binding| binding.id),
            &arguments,
            &hashes,
        );
        Ok(Checked {
            entry,
            arguments,
            digest,
            connection,
            artifacts,
        })
    }

    /// Step 5 (and 9): the policy decision for this exact action, now.
    fn decide(
        &self,
        run: &RunContext,
        checked: &Checked<'_>,
        operation: OperationId,
    ) -> Result<Decision, DispatchError> {
        let reader = self.database.reader()?;
        let descriptor = &checked.entry.descriptor;
        let arguments = checked.arguments.value();
        let params = arguments
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| {
                let value = match value {
                    Value::String(text) => ParamValue::Text(text.clone()),
                    Value::Number(number) => ParamValue::Int(number.as_i64()?),
                    _ => return None,
                };
                Some((name.clone(), value))
            })
            .collect();
        let action = Action {
            workspace: run.workspace,
            tool_id: descriptor.id.clone(),
            operation: descriptor.operation.clone(),
            class: descriptor.class,
            connection: checked.connection.as_ref().map(|binding| binding.id),
            destination: destination(checked),
            egress: descriptor.egress,
            data_class: run.data_class,
            params,
            digest: *checked.digest.as_bytes(),
        };
        Ok(decide(&PolicyInput {
            now: self.now(),
            run_workspace: run.workspace,
            run_taint: run.taint,
            envelope: run.envelope.clone(),
            tool_calls_remaining: run.tool_calls_remaining,
            action,
            grants: ledger::grants_of(&reader, run.workspace)?,
            approvals: ledger::approvals_of(&reader, operation)?,
            // M5 T5.13: the person disabled the tool in the catalogue; read now, at each
            // decision, so a call after the change is refused in a run already going.
            tool_disabled: ledger::tool_disabled(&reader, run.workspace, &descriptor.id)?,
        }))
    }

    /// Steps 2–13 for one proposed call. See the module documentation.
    pub async fn dispatch(
        &self,
        run: &RunContext,
        call: ProposedCall<'_>,
    ) -> Result<Outcome, DispatchError> {
        let checked = match self.check(run, call) {
            Ok(checked) => checked,
            Err(error) => return self.refused(run, call, error),
        };
        let (operation, record) = self.intent(run, call, &checked)?;
        match record.status {
            OperationStatus::Proposed | OperationStatus::AwaitingApproval => {
                self.authorise_and_call(run, &checked, operation, record.status)
                    .await
            }
            OperationStatus::AwaitingAccount => {
                self.still_awaiting_account(run, &checked, operation)
            }
            _ => self.settled_outcome(run, operation, &record),
        }
    }

    /// A call [`Self::check`] refused. Invariant (sixth independent review, 29 Nov 2026): a
    /// refusal that depends on when it is asked, not on the call (its tool changed or vanished
    /// since the run was created), never rewrites what the step's operation already is. One
    /// that may have run keeps its outcome (UNKNOWN stays for the person to reconcile); one
    /// waiting to run (PROPOSED, AWAITING_APPROVAL) is closed for good as DENIED (TOOL_CHANGED),
    /// so its approval is no longer pending. Only a step with no operation is refused, and the
    /// refusal is recorded (`tool.refused`) with what the model is told, so a later drive of the
    /// run tells it the same and never sends the call.
    fn refused(
        &self,
        run: &RunContext,
        call: ProposedCall<'_>,
        error: CallError,
    ) -> Result<Outcome, DispatchError> {
        // A store that could not be read decides nothing about the call: no operation is
        // closed and nothing is recorded; the drive fails and the run is driven again.
        if let CallError::Storage(reason) = &error {
            return Err(DispatchError::Corrupt(format!(
                "the store could not be read while checking the call: {reason}"
            )));
        }
        // A tool the run was created with that has vanished (a server removed, a review
        // withdrawn) may come back; a name the run never had is refused alike at every drive.
        let vanished = matches!(error, CallError::UnknownTool(_))
            && run
                .pinned_tools
                .as_ref()
                .is_some_and(|pinned| pinned.contains_key(call.tool));
        // An operation exists only once a call was checked, so any later refusal of its step
        // depends on when it is asked: whatever the refusal, the operation answers (seventh
        // independent review, 30 Nov 2026).
        {
            let reader = self.database.reader()?;
            let existing = ledger::operations_of(&reader, run.fence.run)?
                .into_iter()
                .find(|operation| operation.step_key == call.step_key);
            drop(reader);
            if let Some(record) = existing {
                let operation: OperationId = record
                    .id
                    .parse()
                    .map_err(|_| DispatchError::Corrupt("operation id".to_string()))?;
                return match record.status {
                    OperationStatus::Proposed | OperationStatus::AwaitingApproval => {
                        // The denial's reason is TOOL_CHANGED for every such refusal; its record
                        // keeps the refusal itself (eighth independent review, 30 Nov 2026).
                        ledger::deny_refused(
                            &self.database,
                            run.fence,
                            operation,
                            &format!("{error:?}"),
                            event_id(),
                            self.now(),
                        )?;
                        Ok(Outcome::Denied {
                            operation,
                            reason: deny_reason(DenyReason::ToolChanged).to_string(),
                        })
                    }
                    _ => self.settled_outcome(run, operation, &record),
                };
            }
        }
        let reason = match &error {
            CallError::NotOwned(reason) | CallError::ToolChanged(reason) => Some(reason.clone()),
            CallError::UnknownTool(reason) if vanished => Some(reason.clone()),
            _ => None,
        };
        if let Some(reason) = reason {
            ledger::record_run_event(
                &self.database,
                run.fence,
                "tool.refused",
                json!({"tool": call.tool, "step_key": call.step_key, "reason": reason,
                       "shown": format!("{error:?}")}),
                event_id(),
                self.now(),
            )?;
        }
        Ok(Outcome::Rejected(error))
    }

    /// An operation found waiting for its account (ADR-033). Invariant: it is never dispatched
    /// from here: only the person's new token moves it back to PROPOSED (Core,
    /// `ledger::account_ready`). If its account was removed or changed meanwhile, a new token
    /// cannot help, so it fails.
    fn still_awaiting_account(
        &self,
        run: &RunContext,
        checked: &Checked<'_>,
        operation: OperationId,
    ) -> Result<Outcome, DispatchError> {
        if let Some(binding) = checked.connection.as_ref().filter(|b| is_account(b))
            && self.account_in_force(binding).is_err()
        {
            ledger::fail_awaiting_account(
                &self.database,
                run.fence,
                operation,
                "account_unavailable",
                event_id(),
                self.now(),
            )?;
            return Ok(Outcome::Failed {
                operation,
                error_class: "account_unavailable".to_string(),
            });
        }
        let reader = self.database.reader()?;
        Ok(Outcome::AwaitingAccount {
            operation,
            reason: Self::account_reason(&reader, operation)?,
        })
    }

    /// What the operation's wait for its account says: the tool's words, else its class.
    fn account_reason(
        reader: &delego_storage::rusqlite::Connection,
        operation: OperationId,
    ) -> Result<String, DispatchError> {
        let payload = ledger::last_payload_of(reader, operation, "operation.awaiting_account")?;
        Ok(payload
            .and_then(|p| {
                p["reason"]
                    .as_str()
                    .or_else(|| p["error_class"].as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "the account must be fixed".to_string()))
    }

    /// Ends the open attempt with "nothing happened, the account must be fixed": the
    /// operation waits for its account (ADR-033).
    fn wait_for_account(
        &self,
        run: &RunContext,
        operation: OperationId,
        attempt: AttemptId,
        error_class: &str,
        reason: &str,
    ) -> Result<Outcome, DispatchError> {
        let reason = kept_reason(reason);
        self.end(
            run,
            operation,
            attempt,
            AttemptResult::AccountRequired {
                error_class: error_class.to_string(),
                reason: Some(reason.clone()),
            },
        )?;
        failpoint::hit(failpoints::AFTER_ACCOUNT_WAIT);
        Ok(Outcome::AwaitingAccount { operation, reason })
    }

    /// Step 4: the step's operation, created in PROPOSED the first time.
    fn intent(
        &self,
        run: &RunContext,
        call: ProposedCall<'_>,
        checked: &Checked<'_>,
    ) -> Result<(OperationId, OperationRecord), DispatchError> {
        failpoint::hit(failpoints::BEFORE_INTENT);
        let proposal = ledger::propose(
            &self.database,
            run.fence,
            NewOperation {
                id: OperationId::new(&mut SystemIds),
                step_key: call.step_key.to_string(),
                kind: OperationKind::Tool,
                digest: Some(*checked.digest.as_bytes()),
                tool: Some(ToolIdentity {
                    id: checked.entry.descriptor.id.clone(),
                    version: checked.entry.descriptor.version.clone(),
                    class: checked.entry.descriptor.class,
                }),
            },
            event_id(),
            self.now(),
        )?;
        failpoint::hit(failpoints::AFTER_INTENT);
        let operation = proposal
            .operation
            .id
            .parse()
            .map_err(|_| DispatchError::Corrupt("operation id".to_string()))?;
        Ok((operation, proposal.operation))
    }

    /// The outcome of an operation that is past authorisation. A DISPATCHING operation always
    /// has an open attempt; finding one here means the process stopped during the call, so the
    /// outcome is unknown.
    fn settled_outcome(
        &self,
        run: &RunContext,
        operation: OperationId,
        record: &OperationRecord,
    ) -> Result<Outcome, DispatchError> {
        let reader = self.database.reader()?;
        Ok(match record.status {
            OperationStatus::Succeeded => Outcome::Succeeded {
                operation,
                receipt: ledger::receipt_of(&reader, operation)?.unwrap_or(Value::Null),
            },
            OperationStatus::Failed => Outcome::Failed {
                operation,
                error_class: ledger::last_payload_of(&reader, operation, "operation.failed")?
                    .and_then(|payload| payload["error_class"].as_str().map(str::to_string))
                    .unwrap_or_else(|| "failed".to_string()),
            },
            OperationStatus::Denied => Outcome::Denied {
                operation,
                reason: ledger::last_payload_of(&reader, operation, "operation.denied")?
                    .and_then(|payload| payload["reason"].as_str().map(str::to_lowercase))
                    .unwrap_or_else(|| "denied".to_string()),
            },
            OperationStatus::Cancelled => Outcome::Cancelled { operation },
            OperationStatus::Unknown => Outcome::Unknown { operation },
            OperationStatus::AwaitingAccount => Outcome::AwaitingAccount {
                operation,
                reason: Self::account_reason(&reader, operation)?,
            },
            OperationStatus::Dispatching => {
                let open = ledger::attempts_of(&reader, operation)?
                    .into_iter()
                    .find(|attempt| attempt.ended_at.is_none())
                    .ok_or_else(|| {
                        DispatchError::Corrupt("dispatching without an attempt".to_string())
                    })?;
                let attempt = open
                    .id
                    .parse()
                    .map_err(|_| DispatchError::Corrupt("attempt id".to_string()))?;
                self.end(
                    run,
                    operation,
                    attempt,
                    AttemptResult::Unknown {
                        error_class: "interrupted".to_string(),
                    },
                )?;
                Outcome::Unknown { operation }
            }
            OperationStatus::Proposed | OperationStatus::AwaitingApproval => {
                return Err(DispatchError::Corrupt("not yet authorised".to_string()));
            }
        })
    }

    /// Steps 5–10, then the call.
    async fn authorise_and_call(
        &self,
        run: &RunContext,
        checked: &Checked<'_>,
        operation: OperationId,
        status: OperationStatus,
    ) -> Result<Outcome, DispatchError> {
        let decision = self.decide(run, checked, operation)?;
        match (&decision, status) {
            (Decision::Deny { reason, .. }, _) => {
                let reason = deny_reason(*reason).to_string();
                ledger::record_decision(
                    &self.database,
                    run.fence,
                    operation,
                    decision,
                    None,
                    event_id(),
                    self.now(),
                )?;
                Ok(Outcome::Denied { operation, reason })
            }
            (Decision::RequireApproval { .. }, OperationStatus::Proposed) => {
                let approval = ApprovalId::new(&mut SystemIds);
                let ttl = i64::try_from(self.limits.approval_ttl.as_millis()).unwrap_or(i64::MAX);
                let expires_at =
                    Timestamp::from_unix_millis(self.now().unix_millis().saturating_add(ttl));
                ledger::record_decision(
                    &self.database,
                    run.fence,
                    operation,
                    decision,
                    Some(NewApproval {
                        id: approval,
                        expires_at,
                        subject: subject(checked),
                    }),
                    event_id(),
                    self.now(),
                )?;
                Ok(Outcome::AwaitingApproval {
                    operation,
                    approval,
                })
            }
            (Decision::RequireApproval { .. }, _) => {
                // Waiting already: either the user has not decided yet, or the approval can no
                // longer be used (expired before it was used).
                let now = self.now();
                let reader = self.database.reader()?;
                let pending =
                    ledger::approvals_of(&reader, operation)?
                        .into_iter()
                        .find(|record| {
                            record.decision.is_none()
                                && record.consumed_at.is_none()
                                && record.expires_at > now
                        });
                match pending {
                    Some(record) => Ok(Outcome::AwaitingApproval {
                        operation,
                        approval: record.id,
                    }),
                    None => {
                        ledger::close_unapproved(
                            &self.database,
                            run.fence,
                            operation,
                            "APPROVAL_EXPIRED",
                            event_id(),
                            now,
                        )?;
                        Ok(Outcome::Denied {
                            operation,
                            reason: "approval_expired".to_string(),
                        })
                    }
                }
            }
            (Decision::Allow { .. }, _) => {
                let approved = matches!(
                    decision,
                    Decision::Allow {
                        basis: Basis::Approval(_),
                        ..
                    }
                );
                let attempt = AttemptId::new(&mut SystemIds);
                ledger::begin_attempt(
                    &self.database,
                    run.fence,
                    operation,
                    decision,
                    attempt,
                    event_id(),
                    self.now(),
                )?;
                self.call(run, checked, operation, attempt, approved).await
            }
        }
    }

    fn end(
        &self,
        run: &RunContext,
        operation: OperationId,
        attempt: AttemptId,
        result: AttemptResult,
    ) -> Result<OperationRecord, DispatchError> {
        Ok(ledger::end_attempt(
            &self.database,
            run.fence,
            operation,
            attempt,
            result,
            event_id(),
            self.now(),
        )?)
    }

    /// A receipt as it is stored and returned: unchanged, or its size and hash if too large.
    fn bounded(&self, receipt: Value) -> Value {
        let text = receipt.to_string();
        if text.len() <= self.limits.max_receipt_bytes {
            return receipt;
        }
        json!({ "delego_receipt_too_large": {
            "bytes": text.len(),
            "sha256": hex(&Sha256::digest(text.as_bytes())),
        }})
    }

    /// The credential of the call's connection, resolved now; `Err` names the failure class.
    /// A token in Delego's account namespace is resolved only while its account is in force
    /// ([`Dispatcher::account_in_force`]).
    fn credential(&self, checked: &Checked<'_>) -> Result<Option<Secret>, &'static str> {
        let Some(binding) = &checked.connection else {
            return Ok(None);
        };
        let Some(credential) = &binding.credential else {
            return Ok(None);
        };
        if is_account(binding) {
            self.account_in_force(binding)?;
        }
        self.credentials
            .resolve(credential)
            .map(Some)
            .map_err(|_| "credential_unavailable")
    }

    /// Invariant (M4 T4.4): an account binding is honoured only while the account it names is
    /// active with the token name and destination the run pinned. A removed account, or another
    /// account added since under the same name (and so the same token name), is never used.
    fn account_in_force(&self, binding: &ConnectionBinding) -> Result<(), &'static str> {
        let reader = self.database.reader().map_err(|_| "account_unavailable")?;
        let account = ledger::account(&reader, &binding.id.to_string())
            .map_err(|_| "account_unavailable")?
            .ok_or("account_unavailable")?;
        let unchanged = account.removed_at.is_none()
            && binding
                .credential
                .as_ref()
                .is_some_and(|credential| credential.name() == account.credential_ref)
            && binding.destination.as_deref() == Some(account.destination.as_str());
        if unchanged {
            Ok(())
        } else {
            Err("account_unavailable")
        }
    }

    /// One tool call with timeout, without ledger writes.
    async fn invoke(
        &self,
        run: &RunContext,
        checked: &Checked<'_>,
        operation: OperationId,
        credential: Option<&Secret>,
    ) -> Result<ToolOutcome, ToolFailure> {
        let key = ledger::idempotency_key(operation);
        let token = DispatchToken::new();
        let destination = destination(checked);
        let invocation = invocation(run, checked, &key, credential, destination.as_deref());
        failpoint::hit(failpoints::BEFORE_INVOKE);
        let time_limit = match checked.entry.tool.may_take_long(checked.arguments.value()) {
            true => self.limits.long_call_timeout,
            false => self.limits.call_timeout,
        };
        let result =
            match tokio::time::timeout(time_limit, checked.entry.tool.invoke(invocation, &token))
                .await
            {
                Ok(result) => result,
                Err(_) => Err(ToolFailure::Ambiguous("no answer in time".to_string())),
            };
        if failpoint::hit(failpoints::AFTER_INVOKE) != Failpoint::Continue {
            return Err(ToolFailure::Ambiguous("response dropped".to_string()));
        }
        result
    }

    /// Steps 11–13 from an open attempt: credential, call, receipt; transient failures retried.
    /// `approved`: the attempt was allowed by the person's approval, which covers its retries.
    async fn call(
        &self,
        run: &RunContext,
        checked: &Checked<'_>,
        operation: OperationId,
        mut attempt: AttemptId,
        approved: bool,
    ) -> Result<Outcome, DispatchError> {
        let mut number = 1;
        loop {
            let credential = match self.credential(checked) {
                Ok(credential) => credential,
                // ADR-033: an account whose token is not stored waits for the person's token;
                // nothing was sent.
                Err("credential_unavailable")
                    if checked.connection.as_ref().is_some_and(is_account) =>
                {
                    return self.wait_for_account(
                        run,
                        operation,
                        attempt,
                        "credential_unavailable",
                        TOKEN_NOT_STORED,
                    );
                }
                Err(class) => {
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Failed {
                            error_class: class.to_string(),
                            reason: None,
                        },
                    )?;
                    return Ok(Outcome::Failed {
                        operation,
                        error_class: class.to_string(),
                    });
                }
            };
            let result = self
                .invoke(run, checked, operation, credential.as_ref())
                .await;
            drop(credential);
            match result {
                Ok(ToolOutcome::Done { receipt }) => {
                    let receipt = self.bounded(receipt);
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Succeeded {
                            receipt: receipt.clone(),
                        },
                    )?;
                    failpoint::hit(failpoints::AFTER_RECEIPT);
                    return Ok(Outcome::Succeeded { operation, receipt });
                }
                Err(ToolFailure::Definite(reason)) => {
                    return self.fail(run, operation, attempt, "definite", Some(&reason));
                }
                // ADR-033: nothing happened and the account must be fixed. Only an account can
                // be fixed by the person's new token; any other connection fails for good.
                Err(ToolFailure::Account(reason)) => {
                    if checked.connection.as_ref().is_some_and(is_account) {
                        return self.wait_for_account(
                            run,
                            operation,
                            attempt,
                            "account_refused",
                            &reason,
                        );
                    }
                    return self.fail(run, operation, attempt, "account_refused", Some(&reason));
                }
                Err(ToolFailure::Ambiguous(_)) => {
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Unknown {
                            error_class: "ambiguous".to_string(),
                        },
                    )?;
                    return Ok(Outcome::Unknown { operation });
                }
                Err(ToolFailure::Transient(_)) if number >= self.limits.max_attempts => {
                    return self.fail(
                        run,
                        operation,
                        attempt,
                        "transient_attempts_exhausted",
                        None,
                    );
                }
                Err(ToolFailure::Transient(_)) => {
                    // Step 9 again before the next attempt. Invariant: a retry is the same
                    // action under the same authority. A revocation stops it. The person's
                    // approval, once consumed, still covers it; a grant or the class default
                    // must still allow it, so a grant that expired meanwhile stops it too
                    // (M5 T5.15, external audit F9).
                    match self.decide(run, checked, operation)? {
                        Decision::Deny { reason, .. } => {
                            let class = format!("denied_before_retry_{}", deny_reason(reason));
                            return self.fail(run, operation, attempt, &class, None);
                        }
                        Decision::RequireApproval { .. } if !approved => {
                            let class = "approval_needed_before_retry";
                            return self.fail(run, operation, attempt, class, None);
                        }
                        _ => {}
                    }
                    tokio::time::sleep(self.limits.retry_delay).await;
                    let next = AttemptId::new(&mut SystemIds);
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Retry {
                            error_class: "transient".to_string(),
                            next,
                        },
                    )?;
                    attempt = next;
                    number += 1;
                }
            }
        }
    }

    /// Closes the operation as FAILED. A tool's reason is kept, at most
    /// [`MAX_FAILURE_REASON_CHARS`] characters, so the model learns why its call was refused.
    fn fail(
        &self,
        run: &RunContext,
        operation: OperationId,
        attempt: AttemptId,
        error_class: &str,
        reason: Option<&str>,
    ) -> Result<Outcome, DispatchError> {
        let reason = reason.map(kept_reason);
        self.end(
            run,
            operation,
            attempt,
            AttemptResult::Failed {
                error_class: error_class.to_string(),
                reason,
            },
        )?;
        Ok(Outcome::Failed {
            operation,
            error_class: error_class.to_string(),
        })
    }

    /// Resolves an UNKNOWN operation if it can be resolved without guessing: by asking a tool
    /// that can answer, else by re-sending with the same idempotency key to a tool that honours
    /// keys. Otherwise it stays UNKNOWN for the user. Any other status returns its outcome.
    pub async fn reconcile(
        &self,
        run: &RunContext,
        call: ProposedCall<'_>,
    ) -> Result<Outcome, DispatchError> {
        let checked = match self.check(run, call) {
            Ok(checked) => checked,
            Err(error) => return self.refused(run, call, error),
        };
        let (operation, record) = self.intent(run, call, &checked)?;
        match record.status {
            OperationStatus::Unknown => {}
            OperationStatus::Proposed | OperationStatus::AwaitingApproval => {
                return self
                    .authorise_and_call(run, &checked, operation, record.status)
                    .await;
            }
            _ => {
                let outcome = self.settled_outcome(run, operation, &record)?;
                if outcome != (Outcome::Unknown { operation }) {
                    return Ok(outcome);
                }
            }
        }
        let descriptor = &checked.entry.descriptor;
        if descriptor.queryable {
            let key = ledger::idempotency_key(operation);
            let token = DispatchToken::new();
            // A credential that cannot be read now leaves the outcome unknown, to ask again.
            let Ok(credential) = self.credential(&checked) else {
                return Ok(Outcome::Unknown { operation });
            };
            let destination = destination(&checked);
            let asked = invocation(
                run,
                &checked,
                &key,
                credential.as_ref(),
                destination.as_deref(),
            );
            let answer = tokio::time::timeout(
                self.limits.call_timeout,
                checked.entry.tool.query(asked, &token),
            )
            .await
            .unwrap_or(QueryOutcome::StillUnknown);
            drop(credential);
            let settlement = match answer {
                QueryOutcome::Happened { receipt } => Settlement::Happened {
                    receipt: self.bounded(receipt),
                },
                QueryOutcome::DidNotHappen => Settlement::DidNotHappen,
                QueryOutcome::StillUnknown => return Ok(Outcome::Unknown { operation }),
            };
            let record = ledger::settle(
                &self.database,
                run.fence,
                operation,
                settlement,
                event_id(),
                self.now(),
            )?;
            return self.settled_outcome(run, operation, &record);
        }
        if descriptor.idempotent {
            let decision = self.decide(run, &checked, operation)?;
            if matches!(decision, Decision::Deny { .. }) {
                return Ok(Outcome::Unknown { operation });
            }
            let attempt = AttemptId::new(&mut SystemIds);
            ledger::begin_attempt(
                &self.database,
                run.fence,
                operation,
                decision,
                attempt,
                event_id(),
                self.now(),
            )?;
            let credential = match self.credential(&checked) {
                Ok(credential) => credential,
                Err(class) => {
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Unknown {
                            error_class: class.to_string(),
                        },
                    )?;
                    return Ok(Outcome::Unknown { operation });
                }
            };
            let result = self
                .invoke(run, &checked, operation, credential.as_ref())
                .await;
            drop(credential);
            return match result {
                Ok(ToolOutcome::Done { receipt }) => {
                    let receipt = self.bounded(receipt);
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Succeeded {
                            receipt: receipt.clone(),
                        },
                    )?;
                    Ok(Outcome::Succeeded { operation, receipt })
                }
                Err(ToolFailure::Definite(reason)) => {
                    self.fail(run, operation, attempt, "definite", Some(&reason))
                }
                // A refused account while re-sending says nothing about the first attempt:
                // the outcome stays unknown (ADR-033).
                Err(
                    ToolFailure::Transient(_) | ToolFailure::Ambiguous(_) | ToolFailure::Account(_),
                ) => {
                    self.end(
                        run,
                        operation,
                        attempt,
                        AttemptResult::Unknown {
                            error_class: "resend_inconclusive".to_string(),
                        },
                    )?;
                    Ok(Outcome::Unknown { operation })
                }
            };
        }
        Ok(Outcome::Unknown { operation })
    }
}
