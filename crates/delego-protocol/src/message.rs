//! Envelope and message types.

use crate::error::ProtocolError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// The only envelope version this build speaks. Anything else is rejected with
/// [`ErrorCode::UnsupportedVersion`].
pub const PROTOCOL_VERSION: u64 = 1;

/// One decoded and validated message.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// Unique per message. State-changing commands are idempotent by this id.
    pub id: Uuid,
    /// Correlation id: a response carries the `id` of its request.
    pub corr: Uuid,
    pub message: Message,
}

/// Every message kind of protocol version 1.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A typed error response.
    Error(ErrorBody),
    /// Asks Core for its health.
    HealthGet(HealthGet),
    /// Core's answer to `health.get`.
    HealthStatus(HealthStatus),
}

impl Message {
    /// The `kind` names, in the order of the variants.
    pub const KINDS: [&'static str; 3] = ["error", "health.get", "health.status"];

    /// The `kind` field for this message.
    pub fn kind(&self) -> &'static str {
        match self {
            Message::Error(_) => "error",
            Message::HealthGet(_) => "health.get",
            Message::HealthStatus(_) => "health.status",
        }
    }

    pub(crate) fn body(&self) -> Result<Value, ProtocolError> {
        let body = match self {
            Message::Error(body) => serde_json::to_value(body),
            Message::HealthGet(body) => serde_json::to_value(body),
            Message::HealthStatus(body) => serde_json::to_value(body),
        };
        body.map_err(|error| ProtocolError::Encode(error.to_string()))
    }

    /// Decodes the body of a known kind; every body rejects unknown fields.
    pub(crate) fn from_kind_and_body(kind: &str, body: Value) -> Result<Message, ProtocolError> {
        fn parse<T: for<'de> Deserialize<'de>>(
            kind: &'static str,
            body: Value,
        ) -> Result<T, ProtocolError> {
            serde_json::from_value(body).map_err(|error| ProtocolError::InvalidBody {
                kind,
                reason: error.to_string(),
            })
        }
        match kind {
            "error" => parse("error", body).map(Message::Error),
            "health.get" => parse("health.get", body).map(Message::HealthGet),
            "health.status" => parse("health.status", body).map(Message::HealthStatus),
            other => Err(ProtocolError::UnknownKind {
                kind: other.to_string(),
            }),
        }
    }
}

/// Body of `health.get`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealthGet {}

/// Body of `health.status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealthStatus {
    /// Version of the engine that answered.
    pub version: String,
}

/// Body of `error`: what went wrong with a request, as a stable code plus a short text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorBody {
    pub code: ErrorCode,
    /// Human-readable detail. Never contains secrets; echoed input is truncated.
    pub message: String,
}

/// Stable error codes of protocol version 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    EmptyFrame,
    FrameTooLarge,
    Truncated,
    InvalidUtf8,
    InvalidJson,
    InvalidEnvelope,
    UnsupportedVersion,
    UnknownKind,
    InvalidBody,
    Internal,
}

/// The envelope as it appears on the wire. Decoding goes through this type after the version
/// has been checked, so unknown envelope fields are rejected.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireEnvelope {
    pub(crate) v: u64,
    pub(crate) id: Uuid,
    pub(crate) corr: Uuid,
    pub(crate) kind: String,
    pub(crate) body: Value,
}
