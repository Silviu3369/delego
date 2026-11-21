//! Tool servers through Core (M5 T5.11; `security.md` §10; ADR-014): `tool_server.add`,
//! `tool_server.list`, `tool_server.refresh`, `tool_server.remove` and `tool.review`.
//!
//! - Adding a server discovers it at once, over Delego's egress client (`delego-mcp`), with no
//!   database transaction open; only then is it recorded, with every tool waiting for review.
//! - Addresses: `https://` to a server on the network or the internet. A server on this
//!   computer is not available yet (ADR-028), except the fake server of development builds
//!   (`http://` on loopback, `dev-fakes`).
//! - What a server says (its name, its tools' text, schemas and annotations) is stored as data;
//!   its name is a label, never its identity.
//! - A review approves one tool for the digest it is listed with now: with the class the
//!   person chose (R1 to R3, never from the server's annotations), as sending data off the
//!   machine (every call sends its arguments to the server), with its schema closed
//!   (`delego_tools::close_for_review`) and the description the model will be told, checked as
//!   every tool's is (`delego_tools::check_description`).
//! - Adding a server and approving a tool widen what agents may do: Core's `widening` lets them
//!   through only with the native confirmation (or `ctl` in development builds). Refusing a
//!   tool and removing a server narrow, and need neither.
//! - Checked before the confirmation is asked for (M5 T5.12, found live): a server's name and
//!   address ([`check_add`]), and a tool's whole approval ([`decision`]), so the person confirms
//!   only a change Core will make. Live, a name typed `Learn` was refused only after the person
//!   had confirmed it.
//! - Unless the person writes it, the model is told the server's own description on one line
//!   ([`told`]), as the confirmation shows it: every description the first real server listed
//!   had line breaks, which a tool's description may not hold.

use delego_domain::{
    ConnectionId, EventId, Locality, SideEffectClass, SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{
    self as ledger, LedgerError, ListedTool, NewToolServer, ReviewDecision, ToolApproval,
    ToolServerRecord,
};
use delego_mcp::{Discovery, McpLimits};
use delego_models::egress::{EgressLimits, HttpClient, SystemLookup};
use delego_protocol::{
    ErrorCode, Message, ServerToolView, ToolDecision, ToolReview, ToolReviewed, ToolServerAdd,
    ToolServerAdded, ToolServerListing, ToolServerRefresh, ToolServerRefreshed, ToolServerRemove,
    ToolServerRemoved, ToolServerView,
};
use delego_storage::Database;
use std::sync::Arc;

pub type Refusal = (ErrorCode, String);

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::UnknownToolServer | LedgerError::UnknownTool => {
            (ErrorCode::NotFound, error.to_string())
        }
        LedgerError::ToolServerExists | LedgerError::ToolChanged => {
            (ErrorCode::Refused, error.to_string())
        }
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        other => internal(other),
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// Finds out what the server at `url` is, and where it is.
async fn discover(url: &str) -> Result<(Discovery, Locality), Refusal> {
    let http = Arc::new(
        HttpClient::new(
            delego_tools::mcp::egress_rules(url).map_err(invalid)?,
            EgressLimits::default(),
            Arc::new(SystemLookup),
        )
        .map_err(|error| invalid(error.to_string()))?,
    );
    let refused = |reason: String| (ErrorCode::Refused, reason);
    let addresses = http
        .describe(url)
        .await
        .map_err(|error| refused(format!("the tool server is unreachable: {error}")))?;
    let locality = addresses
        .iter()
        .filter_map(|(_, locality)| locality.as_ref().ok().copied())
        .max()
        .ok_or_else(|| refused(format!("no address of `{url}` may be reached")))?;
    let discovery = delego_mcp::discover(http, url, &McpLimits::default())
        .await
        .map_err(|error| refused(error.to_string()))?;
    Ok((discovery, locality))
}

fn listed(discovery: &Discovery) -> Vec<ListedTool> {
    discovery
        .tools
        .iter()
        .map(|tool| ListedTool {
            name: tool.name.clone(),
            description: tool.description.clone(),
            input_schema: tool.input_schema.clone(),
            annotations: tool.annotations.clone(),
            digest: tool.digest.clone(),
        })
        .collect()
}

fn class_name(class: SideEffectClass) -> &'static str {
    match class {
        SideEffectClass::R0 => "R0",
        SideEffectClass::R1 => "R1",
        SideEffectClass::R2 => "R2",
        SideEffectClass::R3 => "R3",
        SideEffectClass::R4 => "R4",
    }
}

/// A tool server as clients see it.
pub fn view(server: &ToolServerRecord) -> ToolServerView {
    ToolServerView {
        server_id: server.id.clone(),
        name: server.name.clone(),
        url: server.url.clone(),
        locality: server.locality.as_str().to_string(),
        label: server.label.clone(),
        protocol_version: server.protocol_version.clone(),
        added_at_ms: server.created_at.unix_millis(),
        checked_at_ms: server.checked_at.map(|at| at.unix_millis()),
        tools: server
            .tools
            .iter()
            .map(|tool| ServerToolView {
                tool_id: ledger::mcp_tool_id(&server.name, &tool.name),
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
                annotations: tool.annotations.clone(),
                digest: tool.digest.clone(),
                status: tool.status.as_str().to_string(),
                class: tool
                    .approval
                    .as_ref()
                    .map(|approval| class_name(approval.class).to_string()),
                egress: tool.approval.as_ref().map(|approval| approval.egress),
                reviewed_description: tool
                    .approval
                    .as_ref()
                    .map(|approval| approval.description.clone()),
                reviewed_schema: tool
                    .approval
                    .as_ref()
                    .map(|approval| approval.schema.clone()),
                reviewed_at_ms: tool.reviewed_at.map(|at| at.unix_millis()),
            })
            .collect(),
    }
}

/// What adding `add` needs before anything is asked of the person or sent anywhere: a valid
/// name, an address this build may connect to, and a name no active server has.
pub fn check_add(database: &Database, add: &ToolServerAdd) -> Result<(), Refusal> {
    ledger::check_tool_server_name(&add.name).map_err(invalid)?;
    delego_tools::mcp::egress_rules(&add.url).map_err(invalid)?;
    let reader = database.reader().map_err(internal)?;
    let taken = ledger::tool_servers(&reader)
        .map_err(refusal)?
        .iter()
        .any(|server| server.name == add.name && server.removed_at.is_none());
    if taken {
        return Err(refusal(LedgerError::ToolServerExists));
    }
    Ok(())
}

/// Adds a tool server: discovered first, then recorded with its tools unreviewed.
pub async fn add(
    database: &Database,
    workspace: WorkspaceId,
    add: &ToolServerAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    ledger::check_tool_server_name(&add.name).map_err(invalid)?;
    let (discovery, locality) = discover(&add.url).await?;
    let record = ledger::add_tool_server(
        database,
        workspace,
        NewToolServer {
            id: ConnectionId::new(&mut SystemIds),
            name: add.name.clone(),
            url: add.url.clone(),
            locality,
            label: discovery.server_name.clone(),
            protocol_version: discovery.protocol_version.clone(),
            tools: listed(&discovery),
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::ToolServerAdded(ToolServerAdded {
        server: view(&record),
    }))
}

/// Lists an active server's tools again: a changed tool is blocked until reviewed again.
pub async fn refresh(
    database: &Database,
    workspace: WorkspaceId,
    refresh: &ToolServerRefresh,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let server = {
        let reader = database.reader().map_err(internal)?;
        ledger::tool_server(&reader, &refresh.server_id)
            .map_err(refusal)?
            .filter(|server| server.removed_at.is_none())
            .ok_or_else(|| refusal(LedgerError::UnknownToolServer))?
    };
    let (discovery, _) = discover(&server.url).await?;
    let record = ledger::refresh_tool_server(
        database,
        workspace,
        &server.id,
        &discovery.protocol_version,
        &discovery.server_name,
        listed(&discovery),
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::ToolServerRefreshed(ToolServerRefreshed {
        server: view(&record),
    }))
}

pub fn list(database: &Database) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let servers = ledger::tool_servers(&reader).map_err(refusal)?;
    Ok(Message::ToolServerListing(ToolServerListing {
        servers: servers.iter().map(view).collect(),
    }))
}

pub fn remove(
    database: &Database,
    workspace: WorkspaceId,
    remove: &ToolServerRemove,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::remove_tool_server(database, workspace, &remove.server_id, event(), now)
        .map_err(refusal)?;
    Ok(Message::ToolServerRemoved(ToolServerRemoved {
        server_id: record.id,
        name: record.name,
    }))
}

fn review_class(name: Option<&str>) -> Result<SideEffectClass, Refusal> {
    match name {
        Some("R1") => Ok(SideEffectClass::R1),
        Some("R2") => Ok(SideEffectClass::R2),
        Some("R3") => Ok(SideEffectClass::R3),
        Some(other) => Err(invalid(format!(
            "a tool server's tool is R1 (reads only), R2 (writes inside Delego) or R3 (acts outside Delego), not {other}"
        ))),
        None => Err(invalid("approving a tool names its class: R1, R2 or R3")),
    }
}

/// The connection each MCP tool of `config` acts on (M5 T5.11): its server, with the server's
/// address as its destination and no credential. Refused for a tool that is not an approved
/// tool of an active server, and for a task that names a connection for one: Core pins it.
pub fn server_bindings(
    database: &Database,
    config: &delego_runtime::RunConfig,
) -> Result<std::collections::BTreeMap<String, delego_runtime::ConnectionConfig>, Refusal> {
    let mut bindings = std::collections::BTreeMap::new();
    let mcp: Vec<&String> = config
        .tools
        .iter()
        .filter(|id| id.starts_with(delego_tools::mcp::ID_PREFIX))
        .collect();
    if mcp.is_empty() {
        return Ok(bindings);
    }
    let reader = database.reader().map_err(internal)?;
    let approved = ledger::approved_tools(&reader).map_err(refusal)?;
    for id in mcp {
        if config.connections.contains_key(id) {
            return Err(invalid(format!(
                "a task never names the server of `{id}`: Core pins it"
            )));
        }
        let (server, _) = approved
            .iter()
            .find(|(server, tool)| ledger::mcp_tool_id(&server.name, &tool.name) == *id)
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("`{id}` is not an approved tool of an active tool server"),
                )
            })?;
        bindings.insert(
            id.clone(),
            delego_runtime::ConnectionConfig {
                connection_id: server.id.clone(),
                credential: String::new(),
                destination: Some(server.url.clone()),
            },
        );
    }
    Ok(bindings)
}

/// What the model is told a tool does when the person writes nothing: the server's own text,
/// every run of white space (line breaks, tabs) made one space, as the native confirmation
/// shows it. Any other control character stays, and `delego_tools::check_description` refuses
/// it.
pub fn told(description: &str) -> String {
    description.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The person's review of one tool, checked whole: for an approval, the tool listed now with
/// the digest the person saw, a class, a schema Delego can close and a description the model
/// may be told. Called before the native confirmation is asked for.
pub fn decision(database: &Database, review: &ToolReview) -> Result<ReviewDecision, Refusal> {
    let decision = match review.decision {
        ToolDecision::Refuse => ReviewDecision::Refuse,
        ToolDecision::Approve => {
            let digest = review
                .digest
                .clone()
                .ok_or_else(|| invalid("approving a tool names the digest it was listed with"))?;
            let class = review_class(review.class.as_deref())?;
            let tool = {
                let reader = database.reader().map_err(internal)?;
                ledger::tool_server(&reader, &review.server_id)
                    .map_err(refusal)?
                    .filter(|server| server.removed_at.is_none())
                    .ok_or_else(|| refusal(LedgerError::UnknownToolServer))?
                    .tools
                    .into_iter()
                    .find(|tool| tool.name == review.tool)
                    .ok_or_else(|| refusal(LedgerError::UnknownTool))?
            };
            if digest != tool.digest {
                return Err(refusal(LedgerError::ToolChanged));
            }
            let schema = delego_tools::close_for_review(&tool.input_schema).map_err(|reason| {
                (
                    ErrorCode::Refused,
                    format!("the tool `{}` cannot be approved: {reason}", review.tool),
                )
            })?;
            let description = review
                .description
                .clone()
                .unwrap_or_else(|| told(&tool.description));
            delego_tools::check_description(&review.tool, &description).map_err(|reason| {
                (
                    ErrorCode::Refused,
                    format!(
                        "{reason}; write the description the model is told (in the window, \
                         \"What the model is told\"; with ctl, --description)"
                    ),
                )
            })?;
            ReviewDecision::Approve(ToolApproval {
                digest,
                class,
                // Every call sends its arguments to the server, and only servers off this
                // computer are available (ADR-028).
                egress: true,
                schema,
                description,
            })
        }
    };
    Ok(decision)
}

/// Records the person's review of one tool, as [`decision`] checked it.
pub fn review(
    database: &Database,
    workspace: WorkspaceId,
    review: &ToolReview,
    decision: ReviewDecision,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::review_tool(
        database,
        workspace,
        &review.server_id,
        &review.tool,
        decision,
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::ToolReviewed(ToolReviewed {
        server: view(&record),
    }))
}
