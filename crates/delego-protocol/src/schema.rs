//! JSON Schemas for protocol version 1, generated from the Rust types.
//!
//! The committed files in `schemas/protocol/v1/` must equal [`schemas`]; a test fails when they
//! drift. Regenerate them with `DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol`.

use crate::message::{ErrorBody, HealthGet, HealthStatus};
use schemars::{JsonSchema, schema_for};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

/// Directory of the committed schemas, relative to the workspace root.
pub const SCHEMA_DIR: &str = "schemas/protocol/v1";

/// The envelope, for the schema only. Decoding uses an internal type with `kind` as free text so
/// that an unknown kind gets its own typed error.
#[derive(Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "Envelope")]
#[allow(dead_code)]
struct EnvelopeSchema {
    /// Protocol version; always 1.
    #[schemars(range(min = 1, max = 1))]
    v: u64,
    /// Unique message id.
    id: Uuid,
    /// The id of the request this message answers, or its own id.
    corr: Uuid,
    kind: Kind,
    /// The body for `kind`; see the schema file of that kind.
    body: Value,
}

/// Message kinds of version 1.
#[derive(Serialize, JsonSchema)]
#[allow(dead_code)]
enum Kind {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "health.get")]
    HealthGet,
    #[serde(rename = "health.status")]
    HealthStatus,
}

/// Every schema file as (file name, schema), in a fixed order.
pub fn schemas() -> Vec<(&'static str, Value)> {
    fn value(schema: schemars::Schema) -> Value {
        serde_json::to_value(schema).expect("a schema is plain JSON")
    }
    vec![
        ("envelope.json", value(schema_for!(EnvelopeSchema))),
        ("error.json", value(schema_for!(ErrorBody))),
        ("health.get.json", value(schema_for!(HealthGet))),
        ("health.status.json", value(schema_for!(HealthStatus))),
    ]
}
