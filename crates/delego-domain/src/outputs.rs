//! What a run's receipt says it wrote (M7 T7.10).
//!
//! The receipt of an output's write names the output and nothing else: its id, logical path,
//! version, media type, SHA-256 (lowercase hex) and size. It holds no content, so retention keeps
//! it when it deletes a run's content (Silviu, 10 Dec 2026), and it is what ties each output in a
//! run bundle to the run's event chain. The ledger's retention and export and the bundle verifier
//! (`delego-bundle`) recognise it with [`written_output`]: one definition, so they cannot disagree.

use serde_json::Value;

/// The tool whose receipts are output write receipts (`delego-tools`, `builtin::artifact`).
/// Retention keeps such a receipt only for an operation proposed for this tool, and the bundle
/// verifier refuses a bundle that says one was deleted.
pub const OUTPUT_WRITE_TOOL: &str = "artifact.write";

/// The members of an output's write receipt, exactly.
pub const OUTPUT_RECEIPT_FIELDS: [&str; 6] = [
    "artifact_id",
    "path",
    "version",
    "media_type",
    "sha256",
    "bytes",
];

/// An output a receipt says the run wrote: every member of the receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenOutput {
    pub artifact_id: String,
    /// Its logical path among the workspace's outputs (`reports/q3.json`).
    pub path: String,
    pub version: i64,
    pub media_type: String,
    /// Lowercase hexadecimal, 64 digits.
    pub sha256: String,
    pub bytes: u64,
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The output an `operation.succeeded` payload's receipt says was written, when the receipt is an
/// output's write receipt: an object with exactly [`OUTPUT_RECEIPT_FIELDS`], a non-empty
/// `artifact_id` and `path`, a `version` of at least 1, a `media_type`, a SHA-256 in lowercase hex
/// and a size in bytes. Anything else (a tool's answer, a model's answer, an output read back with
/// its text) is `None`.
pub fn written_output(payload: &Value) -> Option<WrittenOutput> {
    let receipt = payload.get("receipt")?.as_object()?;
    if receipt.len() != OUTPUT_RECEIPT_FIELDS.len()
        || !OUTPUT_RECEIPT_FIELDS
            .iter()
            .all(|field| receipt.contains_key(*field))
    {
        return None;
    }
    let artifact_id = receipt["artifact_id"].as_str()?;
    let path = receipt["path"].as_str()?;
    let version = receipt["version"].as_i64()?;
    let media_type = receipt["media_type"].as_str()?;
    let sha256 = receipt["sha256"].as_str()?;
    let bytes = receipt["bytes"].as_u64()?;
    if artifact_id.is_empty() || path.is_empty() || version < 1 || !is_sha256_hex(sha256) {
        return None;
    }
    Some(WrittenOutput {
        artifact_id: artifact_id.to_string(),
        path: path.to_string(),
        version,
        media_type: media_type.to_string(),
        sha256: sha256.to_string(),
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn receipt() -> Value {
        json!({"operation_id": "op", "receipt": {
            "artifact_id": "a1", "path": "reports/q3.json", "version": 1,
            "media_type": "application/json", "sha256": "ab".repeat(32), "bytes": 44}})
    }

    #[test]
    fn an_outputs_write_receipt_names_the_output() {
        assert_eq!(
            written_output(&receipt()),
            Some(WrittenOutput {
                artifact_id: "a1".to_string(),
                path: "reports/q3.json".to_string(),
                version: 1,
                media_type: "application/json".to_string(),
                sha256: "ab".repeat(32),
                bytes: 44,
            })
        );
    }

    #[test]
    fn anything_else_names_no_output() {
        // An output read back carries its text: content, not a write receipt.
        let mut read = receipt();
        read["receipt"]["text"] = json!("Revenue grew 12%.");
        assert_eq!(written_output(&read), None);
        let mut missing = receipt();
        missing["receipt"]
            .as_object_mut()
            .expect("object")
            .remove("bytes");
        assert_eq!(written_output(&missing), None);
        for (field, value) in [
            ("sha256", json!("AB".repeat(32))),
            ("artifact_id", json!("")),
            ("path", json!("")),
            ("version", json!(0)),
            ("version", json!("1")),
            ("media_type", json!(7)),
            ("bytes", json!(-1)),
        ] {
            let mut changed = receipt();
            changed["receipt"][field] = value;
            assert_eq!(written_output(&changed), None, "{field}");
        }
        assert_eq!(written_output(&json!({"receipt": "text"})), None);
        assert_eq!(written_output(&json!({"text": "no receipt"})), None);
    }
}
