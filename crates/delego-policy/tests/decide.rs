//! Table-driven tests of the policy decision (M1 T1.3), one or more cases per rule of
//! security.md §3 (taint), §4 (classes) and §5 (grants and approvals).
//!
//! Each case starts from a plain, untainted, in-scope action and changes only what it tests.

use delego_domain::{
    ApprovalId, ConnectionId, DataClass, GrantId, SideEffectClass, SystemIds, Taint, Timestamp,
    WorkspaceId,
};
use delego_policy::{
    Action, ApprovalDecision, ApprovalRecord, Basis, BoundRule, Decision, DenyReason, Envelope,
    Grant, POLICY_VERSION, ParamBound, ParamValue, PolicyInput, decide,
};
use std::collections::BTreeMap;

const NOW: i64 = 1_793_500_000_000;

/// One named change to a case: to the grant, the input, or both.
type GrantCase = (&'static str, Box<dyn Fn(&mut Grant, &mut PolicyInput)>);
type GrantLoosening = (&'static str, fn(&mut Grant));
type ApprovalCase = (&'static str, fn(&mut ApprovalRecord));
const DIGEST: [u8; 32] = [7; 32];
const OTHER_DIGEST: [u8; 32] = [8; 32];

struct World {
    workspace: WorkspaceId,
    connection: ConnectionId,
    other_connection: ConnectionId,
}

fn world() -> World {
    World {
        workspace: WorkspaceId::new(&mut SystemIds),
        connection: ConnectionId::new(&mut SystemIds),
        other_connection: ConnectionId::new(&mut SystemIds),
    }
}

fn params(entries: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// An untainted R3 action that sends a report to a fixed address with a fixed account.
fn send_input(w: &World) -> PolicyInput {
    PolicyInput {
        now: Timestamp::from_unix_millis(NOW),
        run_workspace: w.workspace,
        run_taint: Taint::CLEAN,
        envelope: Envelope {
            tools: vec![
                "mail.send".to_string(),
                "docs.read".to_string(),
                "docs.summarise".to_string(),
                "files.delete_all".to_string(),
                "web.fetch".to_string(),
            ],
            max_class: SideEffectClass::R4,
        },
        tool_calls_remaining: 10,
        action: Action {
            workspace: w.workspace,
            tool_id: "mail.send".to_string(),
            operation: "send".to_string(),
            class: SideEffectClass::R3,
            connection: Some(w.connection),
            destination: Some("team@example.test".to_string()),
            egress: true,
            data_class: DataClass::Internal,
            params: params(&[
                ("recipients", ParamValue::Int(1)),
                ("subject", ParamValue::Text("Report".into())),
            ]),
            digest: DIGEST,
        },
        grants: Vec::new(),
        approvals: Vec::new(),
        tool_disabled: false,
    }
}

/// A grant that covers `send_input` exactly: fixed account, destination and parameter bounds.
fn exact_grant(w: &World) -> Grant {
    Grant {
        id: GrantId::new(&mut SystemIds),
        workspace: w.workspace,
        tool_id: "mail.send".to_string(),
        operation: "send".to_string(),
        connection: Some(w.connection),
        destination: Some("team@example.test".to_string()),
        param_bounds: vec![ParamBound {
            name: "recipients".to_string(),
            rule: BoundRule::AtMost(1),
        }],
        data_class: DataClass::Internal,
        expires_at: Timestamp::from_unix_millis(NOW + 60_000),
        revoked_at: None,
    }
}

fn approval(decision: Option<ApprovalDecision>, digest: [u8; 32]) -> ApprovalRecord {
    ApprovalRecord {
        id: ApprovalId::new(&mut SystemIds),
        digest,
        policy_version: POLICY_VERSION.to_string(),
        decision,
        expires_at: Timestamp::from_unix_millis(NOW + 60_000),
        consumed_at: None,
    }
}

fn with_class(mut input: PolicyInput, class: SideEffectClass, egress: bool) -> PolicyInput {
    input.action.class = class;
    input.action.egress = egress;
    if !egress {
        input.action.destination = None;
        input.action.connection = None;
    }
    input
}

fn is_allow(decision: &Decision) -> bool {
    matches!(decision, Decision::Allow { .. })
}
fn is_approval_required(decision: &Decision) -> bool {
    matches!(decision, Decision::RequireApproval { .. })
}
fn deny_reason(decision: &Decision) -> Option<DenyReason> {
    match decision {
        Decision::Deny { reason, .. } => Some(*reason),
        _ => None,
    }
}

// ---- side-effect classes (security.md §4.3) ----

#[test]
fn r0_r1_r2_are_allowed_in_scope() {
    let w = world();
    for class in [
        SideEffectClass::R0,
        SideEffectClass::R1,
        SideEffectClass::R2,
    ] {
        let decision = decide(&with_class(send_input(&w), class, false));
        assert!(
            matches!(
                decision,
                Decision::Allow {
                    basis: Basis::ClassDefault,
                    ..
                }
            ),
            "{class:?}: {decision:?}"
        );
    }
}

#[test]
fn r3_needs_approval_by_default() {
    let w = world();
    assert!(is_approval_required(&decide(&send_input(&w))));
}

#[test]
fn r4_is_denied_even_with_an_approval_and_a_grant() {
    let w = world();
    let mut input = with_class(send_input(&w), SideEffectClass::R4, true);
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST));
    input.grants.push(exact_grant(&w));
    assert_eq!(
        deny_reason(&decide(&input)),
        Some(DenyReason::DestructiveAction)
    );
}

// ---- scope and envelope (security.md §4.2) ----

#[test]
fn an_action_in_another_workspace_is_denied() {
    let w = world();
    let mut input = with_class(send_input(&w), SideEffectClass::R1, false);
    input.action.workspace = WorkspaceId::new(&mut SystemIds); // forged workspace id
    assert_eq!(
        deny_reason(&decide(&input)),
        Some(DenyReason::OutsideWorkspace)
    );
}

/// M5 T5.13: a tool the person disabled in the catalogue runs for no call: no grant, no
/// approval of the exact action and no class lifts it.
#[test]
fn a_disabled_tool_is_denied_whatever_grant_or_approval_says() {
    let w = world();
    for class in [
        SideEffectClass::R1,
        SideEffectClass::R2,
        SideEffectClass::R3,
    ] {
        let mut input = with_class(send_input(&w), class, true);
        input.grants = vec![exact_grant(&w)];
        input.approvals = vec![approval(Some(ApprovalDecision::Approved), DIGEST)];
        input.tool_disabled = true;
        assert_eq!(
            deny_reason(&decide(&input)),
            Some(DenyReason::ToolDisabled),
            "{class:?}"
        );
        input.tool_disabled = false;
        assert!(
            is_allow(&decide(&input)),
            "{class:?}: enabled again, it runs"
        );
    }
}

#[test]
fn a_tool_outside_the_envelope_is_denied() {
    let w = world();
    let mut input = with_class(send_input(&w), SideEffectClass::R1, false);
    input.action.tool_id = "shell.run".to_string();
    assert_eq!(
        deny_reason(&decide(&input)),
        Some(DenyReason::OutsideEnvelope)
    );
}

#[test]
fn a_class_above_the_envelope_is_denied_even_with_an_approval() {
    let w = world();
    let mut input = send_input(&w);
    input.envelope.max_class = SideEffectClass::R2;
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST));
    assert_eq!(
        deny_reason(&decide(&input)),
        Some(DenyReason::OutsideEnvelope)
    );
}

#[test]
fn an_exhausted_budget_is_denied_for_every_class() {
    let w = world();
    for class in [
        SideEffectClass::R0,
        SideEffectClass::R1,
        SideEffectClass::R2,
        SideEffectClass::R3,
    ] {
        let mut input = with_class(send_input(&w), class, class == SideEffectClass::R3);
        input.tool_calls_remaining = 0;
        input
            .approvals
            .push(approval(Some(ApprovalDecision::Approved), DIGEST));
        assert_eq!(
            deny_reason(&decide(&input)),
            Some(DenyReason::BudgetExhausted),
            "{class:?}"
        );
    }
}

#[test]
fn secret_data_never_leaves_even_with_an_approval_or_grant() {
    let w = world();
    let mut input = send_input(&w);
    input.action.data_class = DataClass::Secret;
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST));
    let mut grant = exact_grant(&w);
    grant.data_class = DataClass::Secret;
    input.grants.push(grant);
    assert_eq!(deny_reason(&decide(&input)), Some(DenyReason::SecretData));
}

#[test]
fn secret_data_in_a_local_side_effect_is_denied_but_a_local_read_is_allowed() {
    let w = world();
    // An R3 action that does not leave the machine still may not carry secret data.
    let mut local_write = send_input(&w);
    local_write.action.egress = false;
    local_write.action.data_class = DataClass::Secret;
    assert_eq!(
        deny_reason(&decide(&local_write)),
        Some(DenyReason::SecretData)
    );
    // Reading secret-class data locally sends it nowhere.
    let mut local_read = with_class(send_input(&w), SideEffectClass::R1, false);
    local_read.action.tool_id = "docs.read".to_string();
    local_read.action.data_class = DataClass::Secret;
    assert!(is_allow(&decide(&local_read)));
}

// ---- standing grants (security.md §5.1) ----

#[test]
fn r3_is_allowed_by_a_matching_grant() {
    let w = world();
    let mut input = send_input(&w);
    let grant = exact_grant(&w);
    let id = grant.id;
    input.grants.push(grant);
    assert_eq!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Grant(id),
            policy_version: POLICY_VERSION
        }
    );
}

#[test]
fn a_grant_that_does_not_match_leaves_the_action_needing_approval() {
    let w = world();
    let cases: Vec<GrantCase> = vec![
        (
            "other tool",
            Box::new(|g, _| g.tool_id = "mail.draft".into()),
        ),
        (
            "other operation",
            Box::new(|g, _| g.operation = "reply".into()),
        ),
        (
            "other destination",
            Box::new(|g, _| g.destination = Some("boss@example.test".into())),
        ),
        (
            "other account",
            Box::new(|g, _| g.connection = Some(ConnectionId::new(&mut SystemIds))),
        ),
        (
            "parameter over the bound",
            Box::new(|_, i| {
                i.action
                    .params
                    .insert("recipients".into(), ParamValue::Int(5));
            }),
        ),
        (
            "bounded parameter missing",
            Box::new(|_, i| {
                i.action.params.remove("recipients");
            }),
        ),
        (
            "bounded parameter of the wrong type",
            Box::new(|_, i| {
                i.action
                    .params
                    .insert("recipients".into(), ParamValue::Text("5".into()));
            }),
        ),
        (
            "exact bound not met",
            Box::new(|g, _| {
                g.param_bounds.push(ParamBound {
                    name: "subject".into(),
                    rule: BoundRule::Equals("Weekly".into()),
                })
            }),
        ),
        (
            "data class above the grant",
            Box::new(|_, i| i.action.data_class = DataClass::Confidential),
        ),
        (
            "expired",
            Box::new(|g, _| g.expires_at = Timestamp::from_unix_millis(NOW)),
        ),
        (
            "grant of another workspace",
            Box::new(|g, _| g.workspace = WorkspaceId::new(&mut SystemIds)),
        ),
    ];
    for (what, change) in cases {
        let mut input = send_input(&w);
        let mut grant = exact_grant(&w);
        change(&mut grant, &mut input);
        input.grants.push(grant);
        let decision = decide(&input);
        assert!(is_approval_required(&decision), "{what}: {decision:?}");
    }
}

#[test]
fn a_grant_without_a_fixed_destination_covers_an_untainted_run() {
    let w = world();
    let mut input = send_input(&w);
    let mut grant = exact_grant(&w);
    grant.destination = None; // any destination
    input.grants.push(grant);
    assert!(is_allow(&decide(&input)));
}

#[test]
/// M5 T5.17 (Silviu, 15 Nov 2026): revoking a grant withdraws the standing permission. The
/// actions it covered need again what they need without it, here an approval; it is never a
/// standing prohibition, so the person's approval and a new grant still allow them.
fn revoking_a_grant_withdraws_it_and_the_action_asks_again() {
    let w = world();
    let mut input = send_input(&w);
    let mut revoked = exact_grant(&w);
    revoked.revoked_at = Some(Timestamp::from_unix_millis(NOW - 1));
    input.grants.push(revoked);
    assert!(
        matches!(decide(&input), Decision::RequireApproval { .. }),
        "the revoked grant no longer allows it"
    );
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST));
    assert!(
        matches!(
            decide(&input),
            Decision::Allow {
                basis: Basis::Approval(_),
                ..
            }
        ),
        "the person's approval still allows it"
    );
    input.approvals.clear();
    let fresh = exact_grant(&w);
    let id = fresh.id;
    input.grants.push(fresh);
    assert_eq!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Grant(id),
            policy_version: POLICY_VERSION
        },
        "a new grant allows it again"
    );
}

// ---- taint (security.md §3) ----

#[test]
fn a_tainted_run_may_use_a_grant_that_fixes_destination_account_and_bounds() {
    let w = world();
    let mut input = send_input(&w);
    input.run_taint = Taint::UNTRUSTED;
    let grant = exact_grant(&w);
    let id = grant.id;
    input.grants.push(grant);
    assert_eq!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Grant(id),
            policy_version: POLICY_VERSION
        }
    );
}

#[test]
fn a_tainted_run_needs_approval_when_the_grant_does_not_fix_everything() {
    let w = world();
    let loosen: Vec<GrantLoosening> = vec![
        ("no fixed destination", |g| g.destination = None),
        ("no fixed account", |g| g.connection = None),
        ("no parameter bounds", |g| g.param_bounds.clear()),
    ];
    for (what, change) in loosen {
        let mut input = send_input(&w);
        input.run_taint = Taint::UNTRUSTED;
        let mut grant = exact_grant(&w);
        change(&mut grant);
        input.grants.push(grant);
        assert!(is_approval_required(&decide(&input)), "{what}");
    }
}

#[test]
fn a_tainted_read_that_leaves_the_machine_needs_approval() {
    let w = world();
    let mut input = with_class(send_input(&w), SideEffectClass::R1, true);
    input.action.tool_id = "web.fetch".to_string();
    input.action.destination = Some("https://example.test/search?q=data".to_string());
    input.run_taint = Taint::UNTRUSTED;
    assert!(is_approval_required(&decide(&input)));
    input.run_taint = Taint::CLEAN;
    assert!(
        is_allow(&decide(&input)),
        "untainted reads are allowed in scope"
    );
}

/// A documentation search on a reviewed tool server: R1, its query leaves the machine, in a
/// tainted run that may read only public data.
fn public_search(w: &World) -> PolicyInput {
    let mut input = with_class(send_input(w), SideEffectClass::R1, true);
    input.action.tool_id = "mcp.docs.search".to_string();
    input.action.operation = "call".to_string();
    input.action.destination = Some("https://docs.example.test/mcp".to_string());
    input.action.data_class = DataClass::Public;
    input.action.params = params(&[("query", ParamValue::Text("any question".into()))]);
    input.envelope.tools.push("mcp.docs.search".to_string());
    input.run_taint = Taint::UNTRUSTED;
    input
}

/// A grant that fixes the search's tool, its server (the connection) and its destination, and
/// bounds no argument: no bound can fix a free-text query.
fn server_grant(w: &World) -> Grant {
    Grant {
        tool_id: "mcp.docs.search".to_string(),
        operation: "call".to_string(),
        destination: Some("https://docs.example.test/mcp".to_string()),
        param_bounds: Vec::new(),
        data_class: DataClass::Public,
        ..exact_grant(w)
    }
}

/// M5 T5.0 (`security.md` §3, refinement 3, Silviu, 14 Nov 2026): a read tool that sends a
/// query off the machine may run in a tainted run under a grant that fixes its tool, its server
/// and its destination, while the run may read nothing above `PUBLIC`.
#[test]
fn a_public_read_that_leaves_the_machine_runs_under_a_grant_that_fixes_its_server() {
    let w = world();
    let mut input = public_search(&w);
    assert!(is_approval_required(&decide(&input)), "no grant: asks");
    let grant = server_grant(&w);
    input.grants = vec![grant.clone()];
    assert_eq!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Grant(grant.id),
            policy_version: POLICY_VERSION,
        }
    );
}

/// The exception holds for nothing else: every other egress from a tainted run keeps the rule,
/// and an R3 action never uses it.
#[test]
fn the_public_read_exception_holds_for_nothing_else() {
    let w = world();
    let cases: Vec<GrantCase> = vec![
        (
            "the run may read internal data",
            Box::new(|_, input| input.action.data_class = DataClass::Internal),
        ),
        (
            "the grant lets internal data through",
            Box::new(|grant, _| grant.data_class = DataClass::Internal),
        ),
        (
            "another destination",
            Box::new(|_, input| {
                input.action.destination = Some("https://elsewhere.example.test/mcp".to_string())
            }),
        ),
        (
            "another server",
            Box::new(|_, input| input.action.connection = Some(ConnectionId::new(&mut SystemIds))),
        ),
        (
            "a grant that fixes no server",
            Box::new(|grant, _| grant.connection = None),
        ),
        (
            "a grant that fixes no destination",
            Box::new(|grant, _| grant.destination = None),
        ),
        (
            "an R3 action",
            Box::new(|_, input| input.action.class = SideEffectClass::R3),
        ),
        (
            "an R2 action that egresses",
            Box::new(|_, input| input.action.class = SideEffectClass::R2),
        ),
    ];
    for (why, change) in cases {
        let mut input = public_search(&w);
        let mut grant = server_grant(&w);
        change(&mut grant, &mut input);
        input.grants = vec![grant];
        assert!(is_approval_required(&decide(&input)), "{why}: must ask");
    }
}

#[test]
fn a_tainted_local_read_is_allowed() {
    let w = world();
    let mut input = with_class(send_input(&w), SideEffectClass::R1, false);
    input.action.tool_id = "docs.read".to_string();
    input.run_taint = Taint::UNTRUSTED;
    assert!(is_allow(&decide(&input)));
}

// ---- approvals (security.md §5.2) ----

#[test]
fn r3_is_allowed_by_an_approval_for_this_exact_digest() {
    let w = world();
    let mut input = send_input(&w);
    let record = approval(Some(ApprovalDecision::Approved), DIGEST);
    let id = record.id;
    input.approvals.push(record);
    assert_eq!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Approval(id),
            policy_version: POLICY_VERSION
        }
    );
}

#[test]
fn an_approval_for_another_digest_is_not_accepted() {
    let w = world();
    let mut input = send_input(&w);
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), OTHER_DIGEST));
    assert!(is_approval_required(&decide(&input)));
}

#[test]
fn expired_consumed_undecided_or_outdated_approvals_are_not_accepted() {
    let w = world();
    let changes: Vec<ApprovalCase> = vec![
        ("expired", |a| {
            a.expires_at = Timestamp::from_unix_millis(NOW)
        }),
        ("consumed", |a| {
            a.consumed_at = Some(Timestamp::from_unix_millis(NOW - 1))
        }),
        ("not decided yet", |a| a.decision = None),
        ("other policy version", |a| {
            a.policy_version = "delego.policy.v0".to_string()
        }),
    ];
    for (what, change) in changes {
        let mut input = send_input(&w);
        let mut record = approval(Some(ApprovalDecision::Approved), DIGEST);
        change(&mut record);
        input.approvals.push(record);
        assert!(is_approval_required(&decide(&input)), "{what}");
    }
}

#[test]
fn a_denied_approval_denies_this_digest() {
    let w = world();
    let mut input = send_input(&w);
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Denied), DIGEST));
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST)); // denial wins
    assert_eq!(deny_reason(&decide(&input)), Some(DenyReason::UserDenied));
}

#[test]
fn every_decision_carries_the_policy_version() {
    let w = world();
    for decision in [
        decide(&send_input(&w)),
        decide(&with_class(send_input(&w), SideEffectClass::R1, false)),
        decide(&with_class(send_input(&w), SideEffectClass::R4, true)),
    ] {
        let version = match decision {
            Decision::Allow { policy_version, .. }
            | Decision::RequireApproval { policy_version, .. }
            | Decision::Deny { policy_version, .. } => policy_version,
        };
        assert_eq!(version, POLICY_VERSION);
    }
}

#[test]
fn the_decision_does_not_depend_on_the_order_of_grants_or_approvals() {
    let w = world();
    let mut input = send_input(&w);
    let mut loose = exact_grant(&w);
    loose.destination = Some("other@example.test".into());
    let good = exact_grant(&w);
    input.grants = vec![loose.clone(), good.clone()];
    let forward = decide(&input);
    input.grants = vec![good, loose];
    assert_eq!(decide(&input), forward);
    let _ = w.other_connection;
}

/// M5 T5.17: an action the person approved uses that approval even when a grant now covers it
/// too: an operation waiting for approval is dispatched only with its own approval (the grant
/// may have been made together with it), and the person's decision on this exact action comes
/// first. The grant allows the next ones.
#[test]
fn the_persons_approval_of_this_exact_action_comes_before_a_grant() {
    let w = world();
    let mut input = send_input(&w);
    input.grants.push(exact_grant(&w));
    input
        .approvals
        .push(approval(Some(ApprovalDecision::Approved), DIGEST));
    assert!(matches!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Approval(_),
            ..
        }
    ));
    input.approvals.clear();
    assert!(matches!(
        decide(&input),
        Decision::Allow {
            basis: Basis::Grant(_),
            ..
        }
    ));
}
