//! MCP tools (M5 T5.11; `security.md` §10; ADR-014): each tool the person approved on an active
//! tool server, as a Delego tool behind the dispatcher.
//!
//! Invariants protected here:
//! - A tool exists here only while its review holds: approved, its server active, and listed
//!   with the approved digest (`delego_ledger::approved_tools`). The worker builds its tools for
//!   every run, so a review, a refresh or a removal takes effect at the next run.
//! - Everything about it that decides comes from the review, never from the server: its class,
//!   that it sends data off the machine, its closed schema, the description the model is told,
//!   and its version, which is the approved digest, so an approval binds the reviewed tool.
//! - It acts only on its own server: the destination the dispatcher gives it (Core pins the
//!   server for every run that uses the tool) must be the server's address.
//! - Before each call the server must still list the tool with the approved digest
//!   (`delego_mcp::call_reviewed`); otherwise nothing is sent to the tool.
//! - Its answer is the server's text, bounded, and reaches the model as data.
//! - A failure before the call was sent proves nothing happened. Once sent, the outcome is
//!   unknown, unless the tool only reads (R1, as the person reviewed it), which can be repeated.

use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{Locality, SideEffectClass};
use delego_ledger::{ServerToolRecord, ToolServerRecord, ToolStatus, mcp_tool_id};
use delego_mcp::{CallFailure, McpError, McpLimits, Reviewed};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// The start of every MCP tool's id: `mcp.<server>.<tool>`.
pub const ID_PREFIX: &str = "mcp.";

/// The operation every MCP tool performs, as grants name it.
pub const OPERATION: &str = "call";

/// The most of an answer's text (and of its structured content) given to the model.
pub const ANSWER_MAX_BYTES: usize = 16 * 1024;

/// One exchange with the server, shorter than the dispatcher's own limit on a call, so a slow
/// server is classified here (`Limits::call_timeout` is 30 s by default).
const EXCHANGE_TIME_LIMIT: Duration = Duration::from_secs(25);

/// Where a tool server at `url` may be reached from this build: `https://` on the network or
/// the internet; in development builds also `http://` on loopback, for the fake server. A server
/// on this computer is not available otherwise (ADR-028).
pub fn egress_rules(url: &str) -> Result<EgressRules, String> {
    if url.starts_with("https://") {
        return Ok(EgressRules::https(&[Locality::Lan, Locality::Remote]));
    }
    #[cfg(feature = "dev-fakes")]
    if url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:") {
        return Ok(EgressRules::loopback());
    }
    Err(format!(
        "a tool server's address must be an `https://` URL, not `{url}`"
    ))
}

/// The descriptor of an approved tool, from its review.
pub fn descriptor(
    server: &ToolServerRecord,
    tool: &ServerToolRecord,
) -> Result<ToolDescriptor, String> {
    let approval = match (tool.status, &tool.approval) {
        (ToolStatus::Approved, Some(approval)) if server.removed_at.is_none() => approval,
        _ => {
            return Err(format!(
                "the tool `{}` of `{}` is not approved as listed now",
                tool.name, server.name
            ));
        }
    };
    Ok(ToolDescriptor {
        id: mcp_tool_id(&server.name, &tool.name),
        version: approval.digest.clone(),
        operation: OPERATION.to_string(),
        description: approval.description.clone(),
        class: approval.class,
        egress: approval.egress,
        // The destination is the server's address, pinned by Core; never an argument.
        destination_argument: None,
        schema: approval.schema.clone(),
        // Repeating a read has no effect; repeating anything else might.
        idempotent: approval.class == SideEffectClass::R1,
        queryable: false,
        artifact_arguments: Vec::new(),
        artifact_path_argument: None,
    })
}

pub struct McpTool {
    descriptor: ToolDescriptor,
    /// Its server's connection id.
    server: String,
    url: String,
    reviewed: Reviewed,
    http: Arc<HttpClient>,
}

impl McpTool {
    pub fn new(server: &ToolServerRecord, tool: &ServerToolRecord) -> Result<McpTool, String> {
        let descriptor = descriptor(server, tool)?;
        let http = HttpClient::new(
            egress_rules(&server.url)?,
            EgressLimits::default(),
            Arc::new(SystemLookup),
        )
        .map_err(|error| error.to_string())?;
        Ok(McpTool {
            reviewed: Reviewed {
                name: tool.name.clone(),
                digest: descriptor.version.clone(),
            },
            descriptor,
            server: server.id.clone(),
            url: server.url.clone(),
            http: Arc::new(http),
        })
    }
}

/// At most [`ANSWER_MAX_BYTES`] of `text`, cut at a character boundary and said so.
fn bounded(text: &str) -> String {
    if text.len() <= ANSWER_MAX_BYTES {
        return text.to_string();
    }
    let mut end = ANSWER_MAX_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[the answer was cut at {} KiB]",
        &text[..end],
        ANSWER_MAX_BYTES / 1024
    )
}

/// What a failed call means for the dispatcher (see the module's invariants).
fn classify(failure: CallFailure, class: SideEffectClass) -> ToolFailure {
    let text = failure.error.to_string();
    let retryable = matches!(failure.error, McpError::Unreachable(_) | McpError::Timeout);
    match failure.error {
        // Refused before anything was sent, or a protocol error to the call itself: no effect.
        McpError::Changed { .. } | McpError::Missing { .. } | McpError::Refused(_) => {
            ToolFailure::Definite(text)
        }
        McpError::Server { .. } if failure.sent => ToolFailure::Definite(text),
        _ if !failure.sent && retryable => ToolFailure::Transient(text),
        _ if !failure.sent => ToolFailure::Definite(text),
        _ if class == SideEffectClass::R1 && retryable => ToolFailure::Transient(text),
        _ if class == SideEffectClass::R1 => ToolFailure::Definite(text),
        _ => ToolFailure::Ambiguous(text),
    }
}

impl Tool for McpTool {
    fn descriptor(&self) -> ToolDescriptor {
        self.descriptor.clone()
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            // Its own server by address and by id (fifth independent review, 28 Nov 2026):
            // a server removed and added again under the same name and address is another.
            let own_server =
                invocation.connection.map(|id| id.to_string()) == Some(self.server.clone());
            if invocation.destination != Some(self.url.as_str()) || !own_server {
                return Err(ToolFailure::Definite(
                    "this tool acts only on its own tool server".to_string(),
                ));
            }
            let arguments = invocation
                .arguments
                .as_object()
                .cloned()
                .unwrap_or_default();
            let limits = McpLimits {
                time_limit: EXCHANGE_TIME_LIMIT,
                ..McpLimits::default()
            };
            match delego_mcp::call_reviewed(
                self.http.clone(),
                &self.url,
                &self.reviewed,
                arguments,
                &limits,
            )
            .await
            {
                Ok(answer) if answer.is_error => Err(ToolFailure::Definite(format!(
                    "the tool answered with an error: {}",
                    answer.text
                ))),
                Ok(answer) => {
                    let structured = answer
                        .structured
                        .filter(|value| value.to_string().len() <= ANSWER_MAX_BYTES)
                        .unwrap_or(Value::Null);
                    Ok(ToolOutcome::Done {
                        receipt: json!({
                            "tool": self.descriptor.id,
                            "text": bounded(&answer.text),
                            "structured": structured,
                        }),
                    })
                }
                Err(failure) => Err(classify(failure, self.descriptor.class)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(error: McpError, sent: bool) -> CallFailure {
        CallFailure { error, sent }
    }

    #[test]
    fn a_failure_is_unknown_only_once_a_call_that_may_act_was_sent() {
        use SideEffectClass::*;
        let gone = || McpError::Unreachable("closed".to_string());
        // Nothing sent: nothing happened.
        assert!(matches!(
            classify(failure(gone(), false), R3),
            ToolFailure::Transient(_)
        ));
        assert!(matches!(
            classify(failure(McpError::Changed { tool: "t".into() }, false), R3),
            ToolFailure::Definite(_)
        ));
        assert!(matches!(
            classify(failure(McpError::Malformed("x".into()), false), R3),
            ToolFailure::Definite(_)
        ));
        // Sent: a read may be repeated; anything else may have acted.
        assert!(matches!(
            classify(failure(gone(), true), R1),
            ToolFailure::Transient(_)
        ));
        assert!(matches!(
            classify(failure(gone(), true), R3),
            ToolFailure::Ambiguous(_)
        ));
        assert!(matches!(
            classify(failure(McpError::Timeout, true), R2),
            ToolFailure::Ambiguous(_)
        ));
        assert!(matches!(
            classify(failure(McpError::Malformed("x".into()), true), R3),
            ToolFailure::Ambiguous(_)
        ));
        // The server refused the call itself: no effect.
        assert!(matches!(
            classify(
                failure(
                    McpError::Server {
                        code: -32602,
                        message: "bad".into()
                    },
                    true
                ),
                R3
            ),
            ToolFailure::Definite(_)
        ));
    }

    #[test]
    fn an_answer_is_cut_at_its_limit_on_a_character_boundary() {
        let short = "a".repeat(10);
        assert_eq!(bounded(&short), short);
        let long = "é".repeat(ANSWER_MAX_BYTES);
        let cut = bounded(&long);
        assert!(cut.len() < ANSWER_MAX_BYTES + 64);
        assert!(cut.ends_with("KiB]"));
    }
}
