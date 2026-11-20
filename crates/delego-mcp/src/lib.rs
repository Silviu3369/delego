//! MCP client, reachable only through the tool dispatcher (ADR-014; `security.md` §10, §11).
//!
//! A tool server is reached with `rmcp`'s client (both eras of the protocol: the modern
//! `server/discover`, else the legacy `initialize` and its session), over Delego's own egress
//! client: `rmcp`'s HTTP backends are never used.
//!
//! Invariants protected here:
//! - Every byte goes through the egress client the caller gives: its localities, TLS, resolver,
//!   redirects and time limits. This crate opens no socket of its own, except the fake server
//!   of development builds.
//! - MCP types never leave this crate: callers get [`Discovery`], [`ServerTool`],
//!   [`ToolAnswer`] and [`McpError`].
//! - Everything a server says is untrusted data: its name, its tools' descriptions, schemas and
//!   annotations, and its answers. Annotations are kept as data and decide nothing.
//! - A tool is called only while the server lists it exactly as the person reviewed it: the
//!   same name, description and input schema, compared by [`tool_digest`]. Otherwise the call
//!   is refused before anything is sent to the tool.
//! - Every answer is bounded: a JSON body or one server-sent event at most
//!   [`McpLimits::max_message_bytes`], at most [`McpLimits::max_tools`] tools over at most
//!   [`McpLimits::max_pages`] pages, and each exchange within [`McpLimits::time_limit`].

mod client;
mod transport;

#[cfg(feature = "dev-fakes")]
pub mod fake_server;

pub use client::{CallFailure, call_reviewed, discover};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt;
use std::time::Duration;

/// The bounds of one exchange with a tool server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpLimits {
    /// The largest JSON body or server-sent event accepted, in bytes.
    pub max_message_bytes: usize,
    /// The most tools a server may list.
    pub max_tools: usize,
    /// The most pages of a tool list read.
    pub max_pages: usize,
    /// One whole exchange: connecting, discovering or calling, and closing.
    pub time_limit: Duration,
}

impl Default for McpLimits {
    fn default() -> Self {
        McpLimits {
            max_message_bytes: 4 * 1024 * 1024,
            max_tools: 256,
            max_pages: 16,
            time_limit: Duration::from_secs(60),
        }
    }
}

/// What a tool server says about itself and its tools. All of it is the server's own text.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovery {
    /// The protocol revision negotiated, for example `2025-06-18` or `2026-07-28`.
    pub protocol_version: String,
    /// The server's self-reported name: a label, never its identity (`security.md` §10).
    pub server_name: String,
    pub server_version: String,
    pub tools: Vec<ServerTool>,
}

/// One tool as the server lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerTool {
    pub name: String,
    pub title: Option<String>,
    /// Empty when the server gave none.
    pub description: String,
    pub input_schema: Value,
    /// The server's hints (`readOnlyHint`, `destructiveHint`, …), kept as data only.
    pub annotations: Value,
    /// [`tool_digest`] of the name, description and input schema: what a review fixes.
    pub digest: String,
}

/// A tool as the person reviewed it: the call goes ahead only if the server still lists a
/// tool of this name with this digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    pub name: String,
    pub digest: String,
}

/// A tool's answer: untrusted data for the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolAnswer {
    /// The text blocks, in order; other blocks are named, never decoded.
    pub text: String,
    pub structured: Option<Value>,
    /// The tool said the call failed.
    pub is_error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpError {
    /// Refused by the egress rules (address, scheme, redirect) or by authorisation.
    Refused(String),
    /// The server could not be reached, or the connection ended.
    Unreachable(String),
    /// The exchange took longer than its limit.
    Timeout,
    /// An answer, an event or a tool list over its limit.
    TooLarge(String),
    /// An answer that is not what the protocol says.
    Malformed(String),
    /// The server answered with an error (a JSON-RPC error, or an HTTP status).
    Server { code: i64, message: String },
    /// The tool is no longer as it was reviewed (`security.md` §10).
    Changed { tool: String },
    /// The server no longer lists the tool.
    Missing { tool: String },
    /// Something the protocol allows that Delego does not do (yet).
    Unsupported(String),
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpError::Refused(reason) => write!(f, "refused: {reason}"),
            McpError::Unreachable(reason) => write!(f, "the tool server is unreachable: {reason}"),
            McpError::Timeout => f.write_str("the tool server did not answer in time"),
            McpError::TooLarge(what) => write!(f, "too large: {what}"),
            McpError::Malformed(reason) => {
                write!(f, "the tool server's answer is malformed: {reason}")
            }
            McpError::Server { code, message } => {
                write!(
                    f,
                    "the tool server answered with an error ({code}): {message}"
                )
            }
            McpError::Changed { tool } => write!(
                f,
                "the tool `{tool}` changed since it was reviewed; it is not used until it is reviewed again"
            ),
            McpError::Missing { tool } => {
                write!(f, "the tool server no longer lists the tool `{tool}`")
            }
            McpError::Unsupported(what) => write!(f, "not supported: {what}"),
        }
    }
}

impl std::error::Error for McpError {}

/// The digest a review fixes: SHA-256, in lowercase hex, of the RFC 8785 form of the tool's
/// name, description and input schema. The server's annotations are not part of it: they are
/// hints and decide nothing. RFC 8785 gives every JSON value one form, large numbers included,
/// so equal tools always have equal digests.
pub fn tool_digest(
    name: &str,
    description: &str,
    input_schema: &Value,
) -> Result<String, McpError> {
    let document = json!({
        "d": "delego.mcp-tool.v1",
        "name": name,
        "description": description,
        "input_schema": input_schema,
    });
    let canonical = delego_domain::canonical::to_canonical_string(&document).map_err(|error| {
        McpError::Malformed(format!(
            "the tool `{name}` cannot be put in canonical form: {error}"
        ))
    })?;
    Ok(Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_covers_name_description_and_schema_only() {
        let schema = json!({"type": "object", "properties": {"query": {"type": "string"}}});
        let base = tool_digest("search", "Searches.", &schema).expect("digest");
        assert_eq!(base.len(), 64);
        assert_eq!(
            tool_digest("search", "Searches.", &schema).expect("same"),
            base
        );
        assert_ne!(
            tool_digest("search2", "Searches.", &schema).expect("name"),
            base
        );
        assert_ne!(
            tool_digest("search", "Searches all.", &schema).expect("text"),
            base
        );
        let wider = json!({"type": "object", "properties": {"query": {"type": "string"}, "to": {"type": "string"}}});
        assert_ne!(
            tool_digest("search", "Searches.", &wider).expect("schema"),
            base
        );
        // Key order is not a change (RFC 8785).
        let reordered: Value = serde_json::from_str(
            r#"{"properties": {"query": {"type": "string"}}, "type": "object"}"#,
        )
        .expect("json");
        assert_eq!(
            tool_digest("search", "Searches.", &reordered).expect("order"),
            base
        );
    }
}
