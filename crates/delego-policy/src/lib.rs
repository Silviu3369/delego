//! The policy decision (architecture.md §5.4; security.md §3, §4, §5).
//!
//! [`decide`] is a pure function: no I/O, no clock (the time is an input), no randomness, no
//! model. For one fully resolved action it answers Allow, RequireApproval or Deny, and says why.
//!
//! The rules are checked in this fixed order. A Deny always wins over anything a grant or an
//! approval would allow (security.md §4.2):
//!
//! 1. Platform prohibition: R4 (destructive, bulk, privilege-changing) is denied in the pilot.
//! 2. Scope: the action must be in the run's workspace.
//! 3. Envelope: the tool, and its side-effect class, must be inside the run's envelope.
//! 4. Budget: with no tool calls left, everything is denied.
//! 5. Secret data never leaves the machine.
//! 6. A user's denial of this exact action digest denies it.
//! 7. Actions that need no authority are allowed: R0, R2, local reads, and reads that leave the
//!    machine from an untainted run.
//! 8. Everything else (R3, or a tainted run whose request leaves the machine) is allowed by an
//!    approval of this exact digest, else by a usable standing grant, else it needs approval.
//!    The person's decision on this exact action comes first (M5 T5.17): an operation waiting
//!    for approval is dispatched only with its own approval, also when a grant made with it
//!    now covers it.
//!
//! A revoked grant is simply not usable: revoking withdraws the standing permission, and the
//! actions it covered need again what they need without it (Silviu, 15 Nov 2026; M5 T5.17).
//! Until then a revoked grant denied every action in its scope for ever.
//!
//! A tainted run uses only a grant that fixes the destination, the account and the arguments,
//! with one exception (Silviu, 14 Nov 2026, M5 T5.0; built at T5.11): a read (R1) whose request
//! leaves the machine, under a grant that fixes its server and destination, while the run's
//! data and the grant are both `PUBLIC` (`covers_public_read`).

use delego_domain::{
    ApprovalId, ConnectionId, DataClass, GrantId, Locality, SideEffectClass, Taint, Timestamp,
    WorkspaceId,
};
use std::collections::{BTreeMap, BTreeSet};

/// Recorded with every decision and every approval. An approval is valid only under the policy
/// version it was given for.
pub const POLICY_VERSION: &str = "delego.policy.v1";

/// Everything the decision needs, fully resolved by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyInput {
    pub now: Timestamp,
    pub run_workspace: WorkspaceId,
    pub run_taint: Taint,
    /// What the run may do at most: the intersection of agent and run envelopes.
    pub envelope: Envelope,
    pub tool_calls_remaining: u32,
    pub action: Action,
    /// Grants of the run's workspace that may apply; expired and revoked ones included.
    pub grants: Vec<Grant>,
    /// Approval records of this operation.
    pub approvals: Vec<ApprovalRecord>,
    /// The person disabled the action's tool in the catalogue (M5 T5.13): no call of it runs.
    pub tool_disabled: bool,
}

/// The run's envelope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub tools: Vec<String>,
    pub max_class: SideEffectClass,
}

/// One proposed tool action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub workspace: WorkspaceId,
    pub tool_id: String,
    pub operation: String,
    pub class: SideEffectClass,
    pub connection: Option<ConnectionId>,
    /// The resolved destination (address, URL, path), if the action has one.
    pub destination: Option<String>,
    /// True when the request itself leaves the machine (security.md §4.3: R1 includes the egress
    /// of the request).
    pub egress: bool,
    /// The highest data class among the data the action carries.
    pub data_class: DataClass,
    /// The parameters a grant can bound.
    pub params: BTreeMap<String, ParamValue>,
    /// The action digest (architecture.md §8.3); approvals bind to it.
    pub digest: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamValue {
    Text(String),
    Int(i64),
}

/// Standing, scoped, expiring authority (security.md §5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub id: GrantId,
    pub workspace: WorkspaceId,
    pub tool_id: String,
    pub operation: String,
    /// `None` means any account.
    pub connection: Option<ConnectionId>,
    /// `None` means any destination.
    pub destination: Option<String>,
    /// Every bound must hold for the grant to apply.
    pub param_bounds: Vec<ParamBound>,
    /// The highest data class the grant lets through.
    pub data_class: DataClass,
    pub expires_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamBound {
    pub name: String,
    pub rule: BoundRule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundRule {
    /// The parameter is text equal to this value.
    Equals(String),
    /// The parameter is an integer no greater than this value.
    AtMost(i64),
}

/// One approval record of the operation (security.md §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub id: ApprovalId,
    pub digest: [u8; 32],
    pub policy_version: String,
    /// `None` while the user has not decided.
    pub decision: Option<ApprovalDecision>,
    pub expires_at: Timestamp,
    pub consumed_at: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approved,
    Denied,
}

/// The decision, with the policy version it was made under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow {
        basis: Basis,
        policy_version: &'static str,
    },
    RequireApproval {
        reason: ApprovalReason,
        policy_version: &'static str,
    },
    Deny {
        reason: DenyReason,
        policy_version: &'static str,
    },
}

/// What an Allow rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// The action needs no authority (rule 8).
    ClassDefault,
    Grant(GrantId),
    /// The approval to consume, atomically, at dispatch.
    Approval(ApprovalId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalReason {
    /// An external side effect (R3).
    SideEffect,
    /// A run that read untrusted content wants to send a request off the machine.
    TaintedEgress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenyReason {
    DestructiveAction,
    OutsideWorkspace,
    OutsideEnvelope,
    BudgetExhausted,
    SecretData,
    /// No longer decided since M5 T5.17 (revoking withdraws a grant); kept so that decisions
    /// recorded before still read.
    Revoked,
    UserDenied,
    /// The person disabled the tool in the catalogue (M5 T5.13).
    ToolDisabled,
    /// Not decided by the policy: the dispatcher closes with it an operation waiting to run
    /// whose tool changed since its run was created (sixth independent review, 29 Nov 2026).
    ToolChanged,
}

fn allow(basis: Basis) -> Decision {
    Decision::Allow {
        basis,
        policy_version: POLICY_VERSION,
    }
}

fn deny(reason: DenyReason) -> Decision {
    Decision::Deny {
        reason,
        policy_version: POLICY_VERSION,
    }
}

fn require_approval(reason: ApprovalReason) -> Decision {
    Decision::RequireApproval {
        reason,
        policy_version: POLICY_VERSION,
    }
}

/// The decision for one action. See the crate documentation for the order of the rules.
pub fn decide(input: &PolicyInput) -> Decision {
    let action = &input.action;

    // 1. Platform prohibition. No grant or approval can lift it.
    if action.class == SideEffectClass::R4 {
        return deny(DenyReason::DestructiveAction);
    }
    // 2. Scope: the action's workspace comes from Core, but a forged id must still fail here.
    if action.workspace != input.run_workspace {
        return deny(DenyReason::OutsideWorkspace);
    }
    // 2b. The person disabled the tool (M5 T5.13): no grant or approval lifts it.
    if input.tool_disabled {
        return deny(DenyReason::ToolDisabled);
    }
    // 3. Envelope: an approval cannot widen it.
    if !input.envelope.tools.contains(&action.tool_id) || action.class > input.envelope.max_class {
        return deny(DenyReason::OutsideEnvelope);
    }
    // 4. Budget.
    if input.tool_calls_remaining == 0 {
        return deny(DenyReason::BudgetExhausted);
    }
    // 5. Secret data (credentials) never leaves the machine.
    if action.data_class == DataClass::Secret
        && (action.egress || action.class == SideEffectClass::R3)
    {
        return deny(DenyReason::SecretData);
    }
    // 6. The user said no to this exact action.
    if input.approvals.iter().any(|record| {
        record.digest == action.digest && record.decision == Some(ApprovalDecision::Denied)
    }) {
        return deny(DenyReason::UserDenied);
    }

    // 7. Actions that need no authority.
    let tainted_egress = input.run_taint.is_tainted() && action.egress;
    let needs_authority = action.class == SideEffectClass::R3 || tainted_egress;
    if !needs_authority {
        return allow(Basis::ClassDefault);
    }

    // 8. An approval of this exact digest, else a usable grant, else ask. A revoked or expired
    // grant is not usable (`usable_grants`).
    if let Some(record) = usable_approvals(input).min_by_key(|record| record.id) {
        return allow(Basis::Approval(record.id));
    }
    if let Some(grant) = usable_grants(input).min_by_key(|grant| grant.id) {
        return allow(Basis::Grant(grant.id));
    }
    if action.class == SideEffectClass::R3 {
        require_approval(ApprovalReason::SideEffect)
    } else {
        require_approval(ApprovalReason::TaintedEgress)
    }
}

/// Whether the grant's scope (workspace, tool, operation, account, destination) covers the
/// action. Expiry, bounds and data class are checked separately in [`usable_grants`].
fn grant_scope_matches(grant: &Grant, input: &PolicyInput) -> bool {
    let action = &input.action;
    grant.workspace == input.run_workspace
        && grant.tool_id == action.tool_id
        && grant.operation == action.operation
        && grant
            .connection
            .is_none_or(|fixed| action.connection == Some(fixed))
        && grant
            .destination
            .as_ref()
            .is_none_or(|fixed| action.destination.as_ref() == Some(fixed))
}

fn bound_holds(bound: &ParamBound, params: &BTreeMap<String, ParamValue>) -> bool {
    match (&bound.rule, params.get(&bound.name)) {
        (BoundRule::Equals(expected), Some(ParamValue::Text(value))) => value == expected,
        (BoundRule::AtMost(limit), Some(ParamValue::Int(value))) => value <= limit,
        _ => false, // missing parameter or wrong type: the bound does not hold
    }
}

/// Whether `grant` may cover a public read that leaves the machine without bounding its query
/// (security.md §3, refinement 3, its one exception; Silviu, 14 Nov 2026, M5 T5.0): the action
/// only reads (R1) and sends its request off the machine, the grant fixes the tool's server (the
/// connection) and its destination, and both the run's data and the grant are `PUBLIC`, so the
/// query can hold nothing private and still goes only where the grant says. An R2 or R3 action
/// never qualifies.
fn covers_public_read(grant: &Grant, action: &Action) -> bool {
    action.class == SideEffectClass::R1
        && action.egress
        && grant.connection.is_some()
        && grant.destination.is_some()
        && action.data_class == DataClass::Public
        && grant.data_class == DataClass::Public
}

/// Grants that allow this action now.
///
/// Invariant (security.md §3, refinement 3): for a tainted run, only a grant that fixes the
/// destination, the account and the parameter bounds is usable, so text injected into the run
/// cannot choose where data goes. The one exception is a public read ([`covers_public_read`]):
/// its destination is still fixed, and the run holds nothing private to send.
fn usable_grants(input: &PolicyInput) -> impl Iterator<Item = &Grant> {
    let action = &input.action;
    let tainted = input.run_taint.is_tainted();
    input.grants.iter().filter(move |grant| {
        let fixes_everything = grant.destination.is_some()
            && grant.connection.is_some()
            && !grant.param_bounds.is_empty();
        grant.revoked_at.is_none()
            && input.now < grant.expires_at
            && grant_scope_matches(grant, input)
            && grant
                .param_bounds
                .iter()
                .all(|bound| bound_holds(bound, &action.params))
            && action.data_class <= grant.data_class
            && (!tainted || fixes_everything || covers_public_read(grant, action))
    })
}

/// Approvals that allow this action now: approved, for this exact digest, under this policy
/// version, not expired, not consumed. Consumption itself happens at dispatch, atomically with
/// the transition to DISPATCHING (ADR-012).
fn usable_approvals(input: &PolicyInput) -> impl Iterator<Item = &ApprovalRecord> {
    input.approvals.iter().filter(move |record| {
        record.decision == Some(ApprovalDecision::Approved)
            && record.digest == input.action.digest
            && record.policy_version == POLICY_VERSION
            && record.consumed_at.is_none()
            && input.now < record.expires_at
    })
}

// ---------------------------------------------------------------------------------------------
// Inference as egress (security.md §3 rule 4, §9; M2 T2.10).
//
// Invariants protected here:
// - Secret data is never sent to any model, whatever a workspace configures.
// - A model call may connect only to a locality both the workspace data policy (for the run's
//   data class) and the provider's endpoint permit; with none left, the call is refused before
//   anything is sent. The address actually connected to is checked against the result at
//   connect time (security.md §11), never a name or an earlier lookup.
// - A locality the user declares for a provider only makes things stricter, both ways: the
//   data goes only if the policy allows the declared place (a loopback tunnel declared REMOTE
//   gets no confidential data), and the connection may not end up farther than declared (a
//   provider declared LOCAL that resolves to a public address is refused).
// ---------------------------------------------------------------------------------------------

/// A workspace data policy: for each data class, the provider localities its data may go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPolicy {
    allowed: BTreeMap<DataClass, BTreeSet<Locality>>,
}

impl Default for DataPolicy {
    /// The defaults of security.md §9: public and internal data anywhere, confidential data on
    /// this machine only, secret data never.
    fn default() -> Self {
        use Locality::{Lan, Local, Remote};
        let anywhere: BTreeSet<Locality> = [Local, Lan, Remote].into();
        DataPolicy {
            allowed: [
                (DataClass::Public, anywhere.clone()),
                (DataClass::Internal, anywhere),
                (DataClass::Confidential, [Local].into()),
                (DataClass::Secret, BTreeSet::new()),
            ]
            .into(),
        }
    }
}

impl DataPolicy {
    /// The policy with `class` allowed to go to `localities`. Secret data can be allowed nowhere.
    pub fn with(
        mut self,
        class: DataClass,
        localities: BTreeSet<Locality>,
    ) -> Result<DataPolicy, String> {
        if class == DataClass::Secret && !localities.is_empty() {
            return Err("secret data is never sent to any model".to_string());
        }
        self.allowed.insert(class, localities);
        Ok(self)
    }

    pub fn localities(&self, class: DataClass) -> BTreeSet<Locality> {
        self.allowed.get(&class).cloned().unwrap_or_default()
    }

    /// The stored form: every class by name, with the names of its localities.
    pub fn to_names(&self) -> BTreeMap<String, Vec<String>> {
        DataClass::ALL
            .iter()
            .map(|class| {
                let localities = self
                    .localities(*class)
                    .iter()
                    .map(|locality| locality.as_str().to_string())
                    .collect();
                (class.as_str().to_string(), localities)
            })
            .collect()
    }

    /// Reads the stored form; classes not named keep their defaults.
    pub fn from_names(names: &BTreeMap<String, Vec<String>>) -> Result<DataPolicy, String> {
        let mut policy = DataPolicy::default();
        for (class_name, locality_names) in names {
            let class = DataClass::parse(class_name)
                .ok_or_else(|| format!("unknown data class `{class_name}`"))?;
            let mut localities = BTreeSet::new();
            for name in locality_names {
                localities.insert(
                    Locality::parse(name).ok_or_else(|| format!("unknown locality `{name}`"))?,
                );
            }
            policy = policy.with(class, localities)?;
        }
        Ok(policy)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InferenceDecision {
    /// The call may connect to these localities only.
    Allow {
        localities: BTreeSet<Locality>,
    },
    Deny {
        reason: InferenceDenial,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InferenceDenial {
    /// Secret data never goes to a model.
    SecretData,
    /// Neither the policy and the endpoint have a locality in common.
    NoLocalityAllowed,
}

/// Whether context of `class` may be sent to a provider whose endpoint permits `endpoint`
/// localities and whose locality the user may have `declared`, and where to.
pub fn decide_inference(
    policy: &DataPolicy,
    class: DataClass,
    endpoint: &BTreeSet<Locality>,
    declared: Option<Locality>,
) -> InferenceDecision {
    if class == DataClass::Secret {
        return InferenceDecision::Deny {
            reason: InferenceDenial::SecretData,
        };
    }
    let allowed = policy.localities(class);
    let localities: BTreeSet<Locality> = match declared {
        // The provider is where the user says, or farther away than the data may go: the place
        // must be allowed, and the connection may not end up farther than that place.
        Some(place) if allowed.contains(&place) => endpoint
            .iter()
            .filter(|locality| **locality <= place)
            .copied()
            .collect(),
        Some(_) => BTreeSet::new(),
        None => allowed.intersection(endpoint).copied().collect(),
    };
    if localities.is_empty() {
        InferenceDecision::Deny {
            reason: InferenceDenial::NoLocalityAllowed,
        }
    } else {
        InferenceDecision::Allow { localities }
    }
}
