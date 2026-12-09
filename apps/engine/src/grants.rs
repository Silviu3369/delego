//! Standing grants through Core (M5 T5.17; security.md §5.1, ux.md §4.8): the person sees them,
//! makes one from an approval, and revokes one.
//!
//! - A grant is made only together with an approval the person confirmed in the native
//!   confirmation, and it fixes exactly what that approval fixed: the tool and operation, the
//!   account, the destination, and each argument (text equal to it, a whole number at most it),
//!   for a time the person chose (7, 30 or 90 days). Nothing about it comes from the WebView but
//!   the number of days.
//! - Every run is tainted from its first model answer, and a tainted run may use only a grant
//!   that fixes the account, the destination and the arguments (security.md §3). An approval
//!   that fixes none of them would make a grant no run could use, so none is made.
//! - One exception (M5 T5.12; Silviu, 21 Nov 2026; security.md §3, refinement 3): for a read
//!   (R1) whose request leaves the machine, in a run that holds only `PUBLIC` data, the person
//!   may allow any question to the same server: the grant fixes the tool, the operation, the
//!   server and its address, and no argument, and only a `PUBLIC` run may use it
//!   (`delego_policy`'s `covers_public_read`). Core offers it only where the policy could use it.
//! - Revoking withdraws the standing permission (Silviu, 15 Nov 2026): the actions it covered
//!   need again what they need without it. It narrows what may run, so it needs no native
//!   confirmation.

use delego_domain::{
    ConnectionId, DataClass, EventId, GrantId, SideEffectClass, SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{self as ledger, LedgerError};
use delego_policy::{BoundRule, Grant, ParamBound};
use delego_protocol::{
    ErrorCode, GrantListing, GrantRevoke, GrantRevoked, GrantScope, GrantView, Message,
};
use delego_storage::Database;
use serde_json::{Value, json};

pub type Refusal = (ErrorCode, String);

/// The lifetimes a grant may be given, in days.
pub const GRANT_DAYS: [u32; 3] = [7, 30, 90];

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => (ErrorCode::NotFound, reason),
        other => internal(other),
    }
}

fn data_class_name(class: DataClass) -> &'static str {
    class.as_str()
}

fn bounds_view(bounds: &[ParamBound]) -> Value {
    Value::Array(
        bounds
            .iter()
            .map(|bound| match &bound.rule {
                BoundRule::Equals(text) => json!({"name": bound.name, "equals": text}),
                BoundRule::AtMost(limit) => json!({"name": bound.name, "at_most": limit}),
            })
            .collect(),
    )
}

/// Every grant of the workspace, active, expired or revoked, with its uses.
pub fn list(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let records = ledger::grant_records(&reader, workspace).map_err(internal)?;
    let grants = records
        .into_iter()
        .map(|record| GrantView {
            grant_id: record.grant.id.to_string(),
            tool_id: record.grant.tool_id,
            operation: record.grant.operation,
            connection_id: record.grant.connection.map(|id| id.to_string()),
            destination: record.grant.destination,
            bounds: bounds_view(&record.grant.param_bounds),
            data_class: data_class_name(record.grant.data_class).to_string(),
            created_at_ms: record.created_at.unix_millis(),
            expires_at_ms: record.grant.expires_at.unix_millis(),
            revoked_at_ms: record.grant.revoked_at.map(|at| at.unix_millis()),
            uses: record.uses,
        })
        .collect();
    Ok(Message::GrantListing(GrantListing { grants }))
}

/// Revokes a grant of the workspace (`grant.revoked` on the workspace stream).
pub fn revoke(
    database: &Database,
    workspace: WorkspaceId,
    revoke: &GrantRevoke,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let id: GrantId = revoke.grant_id.parse().map_err(|_| {
        (
            ErrorCode::NotFound,
            format!("no grant `{}`", revoke.grant_id),
        )
    })?;
    let reader = database.reader().map_err(internal)?;
    let ours = ledger::grants_of(&reader, workspace)
        .map_err(internal)?
        .iter()
        .any(|grant| grant.id == id && grant.revoked_at.is_none());
    drop(reader);
    if !ours {
        return Err((
            ErrorCode::NotFound,
            format!("no active grant `{}`", revoke.grant_id),
        ));
    }
    ledger::revoke_grant(database, id, EventId::new(&mut SystemIds), now).map_err(refusal)?;
    Ok(Message::GrantRevoked(GrantRevoked {
        grant_id: revoke.grant_id.clone(),
    }))
}

/// Whether the tool an approval was asked for is still the tool as registered now: the same
/// version (an MCP tool's reviewed digest), class and egress. Invariant (seventh independent
/// review, 30 Nov 2026): a standing permission is made only for the tool the person looked at,
/// never for one approved again as another since. A tool no longer registered is not the same.
pub fn same_tool_now(subject: &Value, now: Option<&delego_tools::ToolDescriptor>) -> bool {
    let Some(descriptor) = now else {
        return false;
    };
    subject["version"].as_str() == Some(descriptor.version.as_str())
        && subject["class"].as_str() == Some(format!("{:?}", descriptor.class).as_str())
        && subject["egress"].as_bool() == Some(descriptor.egress)
}

/// Why approving an action would not run it (M7 T7.8): the tool it was asked for is no longer
/// the tool as registered now (another version, class or egress, after an update say, or no
/// longer registered), so the dispatcher would refuse the call as changed. The approval is not
/// dropped: the window shows this, approving it is refused with it, and denying it closes it.
/// `None` when it is the same tool, or when the subject names no tool.
pub fn needs_new_approval(
    subject: &Value,
    now: Option<&delego_tools::ToolDescriptor>,
) -> Option<String> {
    let tool = subject["tool"].as_str()?;
    if same_tool_now(subject, now) {
        return None;
    }
    let after = "Approving it would not run it, so it needs a new approval: deny this one, then \
                 give the task again";
    let Some(descriptor) = now else {
        return Some(format!(
            "`{tool}` is no longer in Delego, so this action cannot run as it was asked for. \
             {after} if it is still needed."
        ));
    };
    let mut changes = Vec::new();
    if subject["version"].as_str() != Some(descriptor.version.as_str()) {
        changes.push(format!(
            "version {} then, version {} now",
            subject["version"].as_str().unwrap_or("unknown"),
            descriptor.version
        ));
    }
    let class_now = format!("{:?}", descriptor.class);
    if subject["class"].as_str() != Some(class_now.as_str()) {
        changes.push(format!(
            "class {} then, {class_now} now",
            subject["class"].as_str().unwrap_or("unknown")
        ));
    }
    if subject["egress"].as_bool() != Some(descriptor.egress) {
        changes.push(if descriptor.egress {
            "it now sends its request off this computer".to_string()
        } else {
            "it no longer sends its request off this computer".to_string()
        });
    }
    if changes.is_empty() {
        changes.push("it is not recorded as it was then".to_string());
    }
    Some(format!(
        "`{tool}` changed since this action was asked for ({}). {after} to do it with the tool \
         as it is now.",
        changes.join("; ")
    ))
}

/// Whether an approval may make a standing permission for any question (M5 T5.12): its tool
/// only reads (R1) and sends its request off the machine (`tool`, the tool as this build
/// registers it now), the run holds only `PUBLIC` data, and the approval fixes the tool's
/// server and its address. Only such a grant can ever be used (`delego_policy`'s
/// `covers_public_read`), so nothing else is offered.
pub fn offers_any_question(
    subject: &Value,
    data_class: DataClass,
    tool: Option<&delego_tools::ToolDescriptor>,
) -> bool {
    let fixed = |key: &str| subject[key].as_str().is_some_and(|text| !text.is_empty());
    data_class == DataClass::Public
        && tool.is_some_and(|tool| tool.class == SideEffectClass::R1 && tool.egress)
        && subject["class"] == "R1"
        && fixed("connection")
        && fixed("destination")
}

/// The grant an approval's record makes, for `days` from `now` (M5 T5.17). `subject` is the
/// approval's subject as Core recorded it; `data_class` is the run's. With
/// [`GrantScope::AnyQuestion`] (M5 T5.12) it fixes no argument and is `PUBLIC`, and it is made
/// only when `any_question` ([`offers_any_question`]) says the approval offers it.
pub fn from_approval(
    subject: &Value,
    workspace: WorkspaceId,
    data_class: DataClass,
    days: u32,
    scope: GrantScope,
    any_question: bool,
    now: Timestamp,
) -> Result<Grant, Refusal> {
    if !GRANT_DAYS.contains(&days) {
        return Err(invalid(format!(
            "a standing permission lasts 7, 30 or 90 days, not {days}"
        )));
    }
    let text = |key: &str| subject[key].as_str().filter(|text| !text.is_empty());
    let tool = text("tool").ok_or_else(|| internal("the approval names no tool"))?;
    let operation = text("operation").ok_or_else(|| internal("the approval names no operation"))?;
    let connection: Option<ConnectionId> = match text("connection") {
        None => None,
        Some(id) => Some(
            id.parse()
                .map_err(|_| internal("the approval's account id"))?,
        ),
    };
    let destination = text("destination").map(str::to_string);
    if scope == GrantScope::AnyQuestion {
        if !any_question {
            return Err((
                ErrorCode::Refused,
                "a permission for any question is only for a read that leaves this computer, \
                 in a task that holds only PUBLIC data, to a fixed server; approve it each time"
                    .to_string(),
            ));
        }
        let expires_at = now
            .checked_add_millis(i64::from(days) * 86_400_000)
            .ok_or_else(|| internal("the expiry overflows"))?;
        return Ok(Grant {
            id: GrantId::new(&mut SystemIds),
            workspace,
            tool_id: tool.to_string(),
            operation: operation.to_string(),
            connection,
            destination,
            // No argument is fixed: the question is free, its server and address are not.
            param_bounds: Vec::new(),
            data_class: DataClass::Public,
            expires_at,
            revoked_at: None,
        });
    }
    let mut param_bounds = Vec::new();
    for (name, value) in subject["arguments"].as_object().into_iter().flatten() {
        let rule = match value {
            Value::String(fixed) => BoundRule::Equals(fixed.clone()),
            Value::Number(number) if number.is_i64() => {
                BoundRule::AtMost(number.as_i64().unwrap_or(i64::MIN))
            }
            _ => {
                return Err((
                    ErrorCode::Refused,
                    format!(
                        "the argument `{name}` of this action cannot be fixed by a standing \
                         permission; approve the action each time"
                    ),
                ));
            }
        };
        param_bounds.push(ParamBound {
            name: name.clone(),
            rule,
        });
    }
    if connection.is_none() || destination.is_none() || param_bounds.is_empty() {
        return Err((
            ErrorCode::Refused,
            "this action fixes no account, destination or arguments, so a standing permission \
             could not fix where it goes and no run could use it; approve it each time"
                .to_string(),
        ));
    }
    let expires_at = now
        .checked_add_millis(i64::from(days) * 86_400_000)
        .ok_or_else(|| internal("the expiry overflows"))?;
    Ok(Grant {
        id: GrantId::new(&mut SystemIds),
        workspace,
        tool_id: tool.to_string(),
        operation: operation.to_string(),
        connection,
        destination,
        param_bounds,
        data_class,
        expires_at,
        revoked_at: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seventh independent review, 30 Nov 2026 (finding 1): a standing permission is made only
    /// for the tool the approval was asked for, as it is registered now.
    #[test]
    fn a_grant_is_made_only_for_the_tool_as_it_was_when_the_action_was_asked_for() {
        let asked =
            json!({"tool": "mcp.docs.post", "version": "d1", "class": "R2", "egress": true});
        let now =
            |version: &str, class: SideEffectClass, egress: bool| delego_tools::ToolDescriptor {
                id: "mcp.docs.post".to_string(),
                version: version.to_string(),
                operation: "call".to_string(),
                description: "Posts a note.".to_string(),
                class,
                egress,
                destination_argument: None,
                schema: json!({"type": "object"}),
                idempotent: false,
                queryable: false,
                artifact_arguments: Vec::new(),
                artifact_path_argument: None,
            };
        assert!(same_tool_now(
            &asked,
            Some(&now("d1", SideEffectClass::R2, true))
        ));
        for changed in [
            now("d2", SideEffectClass::R2, true),
            now("d1", SideEffectClass::R3, true),
            now("d1", SideEffectClass::R2, false),
        ] {
            assert!(!same_tool_now(&asked, Some(&changed)), "{changed:?}");
        }
        assert!(!same_tool_now(&asked, None), "a tool no longer there");

        // M7 T7.8: the window says why such an approval needs a new one, and only then.
        assert_eq!(
            needs_new_approval(&asked, Some(&now("d1", SideEffectClass::R2, true))),
            None
        );
        let why = needs_new_approval(&asked, Some(&now("d2", SideEffectClass::R3, false)))
            .expect("changed");
        for words in [
            "`mcp.docs.post` changed",
            "version d1 then, version d2 now",
            "class R2 then, R3 now",
            "no longer sends its request off this computer",
            "new approval",
        ] {
            assert!(why.contains(words), "{words:?} not in {why}");
        }
        let why = needs_new_approval(&asked, Some(&now("d1", SideEffectClass::R3, true)))
            .expect("changed");
        assert!(!why.contains("version"), "only what changed: {why}");
        let gone = needs_new_approval(&asked, None).expect("gone");
        assert!(
            gone.contains("no longer in Delego") && gone.contains("new approval"),
            "{gone}"
        );
        assert_eq!(needs_new_approval(&json!({"question": "?"}), None), None);
    }

    fn subject() -> Value {
        json!({
            "tool": "fake.write_idempotent", "operation": "send", "class": "R3",
            "connection": "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4011",
            "destination": "ops@example.test",
            "arguments": {"to": "ops@example.test", "body": "Q3 report", "copies": 2}
        })
    }

    #[test]
    fn a_grant_fixes_exactly_what_its_approval_fixed() {
        let now = Timestamp::from_unix_millis(1_793_500_000_000);
        let workspace = WorkspaceId::new(&mut SystemIds);
        let grant = from_approval(
            &subject(),
            workspace,
            DataClass::Internal,
            30,
            GrantScope::SameAction,
            false,
            now,
        )
        .expect("grant");
        assert_eq!(grant.tool_id, "fake.write_idempotent");
        assert_eq!(grant.operation, "send");
        assert_eq!(grant.destination.as_deref(), Some("ops@example.test"));
        assert!(grant.connection.is_some());
        assert_eq!(grant.data_class, DataClass::Internal);
        assert_eq!(
            grant.expires_at.unix_millis(),
            now.unix_millis() + 30 * 86_400_000
        );
        let rules: Vec<(String, BoundRule)> = grant
            .param_bounds
            .into_iter()
            .map(|bound| (bound.name, bound.rule))
            .collect();
        assert!(rules.contains(&(
            "to".to_string(),
            BoundRule::Equals("ops@example.test".to_string())
        )));
        assert!(rules.contains(&(
            "body".to_string(),
            BoundRule::Equals("Q3 report".to_string())
        )));
        assert!(rules.contains(&("copies".to_string(), BoundRule::AtMost(2))));
    }

    #[test]
    fn no_grant_for_what_a_run_could_not_use_or_a_lifetime_not_offered() {
        let now = Timestamp::from_unix_millis(1_793_500_000_000);
        let workspace = WorkspaceId::new(&mut SystemIds);
        let make = |subject: &Value, days| {
            from_approval(
                subject,
                workspace,
                DataClass::Internal,
                days,
                GrantScope::SameAction,
                false,
                now,
            )
        };
        for days in [0, 1, 31, 365] {
            assert_eq!(
                make(&subject(), days).expect_err("days").0,
                ErrorCode::InvalidBody
            );
        }
        let mut no_account = subject();
        no_account["connection"] = Value::Null;
        assert_eq!(
            make(&no_account, 30).expect_err("account").0,
            ErrorCode::Refused
        );
        let mut no_destination = subject();
        no_destination["destination"] = Value::Null;
        assert_eq!(
            make(&no_destination, 30).expect_err("destination").0,
            ErrorCode::Refused
        );
        let mut nested = subject();
        nested["arguments"]["attachments"] = json!(["a", "b"]);
        assert_eq!(make(&nested, 30).expect_err("nested").0, ErrorCode::Refused);
    }

    fn search() -> Value {
        json!({
            "tool": "mcp.docs.docs_search", "operation": "call", "class": "R1",
            "connection": "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4012",
            "destination": "https://docs.example.test/mcp",
            "arguments": {"query": "credential manager"}
        })
    }

    fn descriptor(class: SideEffectClass, egress: bool) -> delego_tools::ToolDescriptor {
        delego_tools::ToolDescriptor {
            id: "mcp.docs.docs_search".to_string(),
            version: "d".repeat(64),
            operation: "call".to_string(),
            description: "Searches public documentation for a query.".to_string(),
            class,
            idempotent: true,
            egress,
            destination_argument: None,
            schema: json!({"type": "object"}),
            queryable: false,
            artifact_arguments: Vec::new(),
            artifact_path_argument: None,
        }
    }

    #[test]
    fn any_question_is_offered_only_for_a_public_read_that_leaves_to_a_fixed_server() {
        let read = descriptor(SideEffectClass::R1, true);
        assert!(offers_any_question(
            &search(),
            DataClass::Public,
            Some(&read)
        ));
        // Data that is not public, a tool that writes or stays here, a tool no longer
        // registered, and an approval without its server or address: never.
        assert!(!offers_any_question(
            &search(),
            DataClass::Internal,
            Some(&read)
        ));
        assert!(!offers_any_question(
            &search(),
            DataClass::Public,
            Some(&descriptor(SideEffectClass::R3, true))
        ));
        assert!(!offers_any_question(
            &search(),
            DataClass::Public,
            Some(&descriptor(SideEffectClass::R1, false))
        ));
        assert!(!offers_any_question(&search(), DataClass::Public, None));
        for key in ["connection", "destination"] {
            let mut missing = search();
            missing[key] = Value::Null;
            assert!(
                !offers_any_question(&missing, DataClass::Public, Some(&read)),
                "{key}"
            );
        }
        let mut written = search();
        written["class"] = json!("R3");
        assert!(!offers_any_question(
            &written,
            DataClass::Public,
            Some(&read)
        ));
    }

    #[test]
    fn any_question_fixes_the_server_and_its_address_and_no_argument_and_is_public() {
        let now = Timestamp::from_unix_millis(1_793_500_000_000);
        let workspace = WorkspaceId::new(&mut SystemIds);
        let grant = from_approval(
            &search(),
            workspace,
            DataClass::Public,
            90,
            GrantScope::AnyQuestion,
            true,
            now,
        )
        .expect("grant");
        assert_eq!(grant.tool_id, "mcp.docs.docs_search");
        assert_eq!(grant.operation, "call");
        assert_eq!(
            grant.connection.map(|id| id.to_string()).as_deref(),
            Some("0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4012")
        );
        assert_eq!(
            grant.destination.as_deref(),
            Some("https://docs.example.test/mcp")
        );
        assert!(grant.param_bounds.is_empty());
        assert_eq!(grant.data_class, DataClass::Public);
        assert_eq!(
            grant.expires_at.unix_millis(),
            now.unix_millis() + 90 * 86_400_000
        );
        // Not offered: refused, whatever the WebView or ctl asked; the lifetimes still hold.
        let refused = from_approval(
            &search(),
            workspace,
            DataClass::Public,
            30,
            GrantScope::AnyQuestion,
            false,
            now,
        )
        .expect_err("not offered");
        assert_eq!(refused.0, ErrorCode::Refused);
        let days = from_approval(
            &search(),
            workspace,
            DataClass::Public,
            5,
            GrantScope::AnyQuestion,
            true,
            now,
        )
        .expect_err("days");
        assert_eq!(days.0, ErrorCode::InvalidBody);
    }
}
