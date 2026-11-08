//! Action digests (architecture.md §8.3, step 3).
//!
//! An approval authorises exactly one digest, once (ADR-012). So the digest must change whenever
//! anything about the action changes, and must not change when only the JSON layout of the
//! arguments does. It is SHA-256 over the RFC 8785 serialization of one object:
//!
//! ```text
//! { "d": "delego.action.v1", "tool_id": …, "tool_version": …, "schema_digest": "<hex>",
//!   "connection_id": "<uuid>" | null, "args": <arguments>, "artifacts": ["<hex>", … sorted] }
//! ```
//!
//! One canonical object makes field boundaries unambiguous; concatenated fields would not be
//! (`"ab" + "c"` and `"a" + "bc"` give the same bytes). The `d` tag keeps this digest apart from
//! every other hash Delego computes.

use delego_domain::ConnectionId;
use delego_domain::canonical::{CanonicalArgs, canonical_string_literal};
use sha2::{Digest, Sha256};
use std::fmt;

/// Domain-separation tag of the action digest. Changing it changes every digest.
pub const ACTION_DIGEST_TAG: &str = "delego.action.v1";

/// The SHA-256 action digest that approvals bind to.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionDigest([u8; 32]);

impl ActionDigest {
    /// The 32 digest bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hexadecimal, 64 characters.
    pub fn to_hex(&self) -> String {
        hex_lower(&self.0)
    }
}

impl fmt::Debug for ActionDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ActionDigest({})", self.to_hex())
    }
}

/// The digest of one exact action. `args` already satisfy the safe-number rule
/// ([`CanonicalArgs`]); the order of `artifact_hashes` does not matter.
pub fn action_digest(
    tool_id: &str,
    tool_version: &str,
    schema_digest: &[u8; 32],
    connection_id: Option<ConnectionId>,
    args: &CanonicalArgs,
    artifact_hashes: &[[u8; 32]],
) -> ActionDigest {
    let document = canonical_action_document(
        tool_id,
        tool_version,
        schema_digest,
        connection_id,
        args,
        artifact_hashes,
    );
    ActionDigest(Sha256::digest(document.as_bytes()).into())
}

/// The exact RFC 8785 document that [`action_digest`] hashes, for audit records.
///
/// Written member by member instead of through a generic serializer, so the hashed bytes are
/// visible here. RFC 8785 sorts members by name; all names are ASCII, so the order is:
/// `args`, `artifacts`, `connection_id`, `d`, `schema_digest`, `tool_id`, `tool_version`.
/// A test checks the result against the generic canonicalizer.
pub fn canonical_action_document(
    tool_id: &str,
    tool_version: &str,
    schema_digest: &[u8; 32],
    connection_id: Option<ConnectionId>,
    args: &CanonicalArgs,
    artifact_hashes: &[[u8; 32]],
) -> String {
    let mut artifacts: Vec<String> = artifact_hashes.iter().map(|h| hex_lower(h)).collect();
    artifacts.sort();

    let mut document = String::new();
    document.push_str("{\"args\":");
    document.push_str(args.canonical());
    document.push_str(",\"artifacts\":[");
    for (index, artifact) in artifacts.iter().enumerate() {
        if index > 0 {
            document.push(',');
        }
        document.push_str(&canonical_string_literal(artifact));
    }
    document.push_str("],\"connection_id\":");
    match connection_id {
        Some(id) => document.push_str(&canonical_string_literal(&id.to_string())),
        None => document.push_str("null"),
    }
    document.push_str(",\"d\":");
    document.push_str(&canonical_string_literal(ACTION_DIGEST_TAG));
    document.push_str(",\"schema_digest\":");
    document.push_str(&canonical_string_literal(&hex_lower(schema_digest)));
    document.push_str(",\"tool_id\":");
    document.push_str(&canonical_string_literal(tool_id));
    document.push_str(",\"tool_version\":");
    document.push_str(&canonical_string_literal(tool_version));
    document.push('}');
    document
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::canonical::MAX_SAFE_INTEGER;
    use delego_domain::canonical::to_canonical_string;
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn args(value: Value) -> CanonicalArgs {
        CanonicalArgs::new(value).expect("safe arguments")
    }

    fn connection(n: u8) -> ConnectionId {
        // A fixed version 7 UUID per n, built by hand so the test needs no id source.
        let text = format!("0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40{n:02x}");
        ConnectionId::try_from_uuid(text.parse().expect("uuid")).expect("version 7")
    }

    fn digest_of(
        tool_id: &str,
        tool_version: &str,
        connection_id: Option<ConnectionId>,
        arguments: &Value,
        artifacts: &[[u8; 32]],
    ) -> ActionDigest {
        action_digest(
            tool_id,
            tool_version,
            &[0xab; 32],
            connection_id,
            &args(arguments.clone()),
            artifacts,
        )
    }

    #[test]
    fn sha256_dependency_matches_the_published_example() {
        let hash: [u8; 32] = Sha256::digest(b"hello world").into();
        assert_eq!(
            hex_lower(&hash),
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }

    #[test]
    fn document_layout_is_written_out_here_exactly() {
        let document = canonical_action_document(
            "fake.write",
            "1.0.0",
            &[0x01; 32],
            Some(connection(1)),
            &args(json!({"to": "dest-1", "n": 2})),
            &[[0xff; 32], [0x00; 32]],
        );
        let expected = concat!(
            r#"{"args":{"n":2,"to":"dest-1"},"#,
            r#""artifacts":["0000000000000000000000000000000000000000000000000000000000000000","#,
            r#""ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"],"#,
            r#""connection_id":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001","#,
            r#""d":"delego.action.v1","#,
            r#""schema_digest":"0101010101010101010101010101010101010101010101010101010101010101","#,
            r#""tool_id":"fake.write","tool_version":"1.0.0"}"#
        );
        assert_eq!(document, expected);
        let hash: [u8; 32] = Sha256::digest(expected.as_bytes()).into();
        let digest = action_digest(
            "fake.write",
            "1.0.0",
            &[0x01; 32],
            Some(connection(1)),
            &args(json!({"to": "dest-1", "n": 2})),
            &[[0xff; 32], [0x00; 32]],
        );
        assert_eq!(digest.as_bytes(), &hash);
    }

    #[test]
    fn field_boundaries_cannot_be_shifted() {
        let a = digest_of("ab", "c", None, &json!({}), &[]);
        let b = digest_of("a", "bc", None, &json!({}), &[]);
        assert_ne!(a, b);
        // A field value that tries to forge the next field is just text inside one string.
        let forged = digest_of("x\",\"tool_version\":\"y", "", None, &json!({}), &[]);
        let honest = digest_of("x", "y", None, &json!({}), &[]);
        assert_ne!(forged, honest);
    }

    #[test]
    fn missing_and_present_connection_differ() {
        assert_ne!(
            digest_of("t", "1", None, &json!({}), &[]),
            digest_of("t", "1", Some(connection(1)), &json!({}), &[])
        );
    }

    #[test]
    fn debug_shows_hex() {
        let digest = digest_of("t", "1", None, &json!({}), &[]);
        assert_eq!(
            format!("{digest:?}"),
            format!("ActionDigest({})", digest.to_hex())
        );
        assert_eq!(digest.to_hex().len(), 64);
    }

    // ---- property tests ----

    fn safe_value() -> impl Strategy<Value = Value> {
        let max = MAX_SAFE_INTEGER as i64;
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            (-max..=max).prop_map(|n| json!(n)),
            (-1e12f64..1e12f64).prop_map(|f| json!(f)),
            any::<String>().prop_map(Value::String),
        ];
        leaf.prop_recursive(3, 32, 5, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
                prop::collection::btree_map(any::<String>(), inner, 0..5)
                    .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    /// Valid JSON for `value` with members in reverse order and extra whitespace.
    fn reordered_text(value: &Value) -> String {
        match value {
            Value::Array(items) => {
                let parts: Vec<String> = items.iter().map(reordered_text).collect();
                format!("[ {} ]", parts.join(" ,\n "))
            }
            Value::Object(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .rev()
                    .map(|(k, v)| {
                        format!(
                            "{} :\t{}",
                            serde_json::to_string(k).expect("key"),
                            reordered_text(v)
                        )
                    })
                    .collect();
                format!("{{\r\n {} }}", parts.join(" , "))
            }
            other => serde_json::to_string(other).expect("leaf"),
        }
    }

    /// A different value: every case changes the canonical form.
    fn mutated(value: &Value) -> Value {
        match value {
            Value::Null => json!(false),
            Value::Bool(b) => json!(!b),
            Value::Number(n) => {
                let float = n.as_f64().expect("finite");
                if float > 0.0 {
                    json!(float - 1.0)
                } else {
                    json!(float + 1.0)
                }
            }
            Value::String(s) => json!(format!("{s}x")),
            Value::Array(items) => {
                let mut items = items.clone();
                items.push(Value::Null);
                Value::Array(items)
            }
            Value::Object(map) => {
                let mut map = map.clone();
                let key = format!("{}~new", map.keys().map(String::as_str).collect::<String>());
                map.insert(key, Value::Null);
                Value::Object(map)
            }
        }
    }

    fn hash() -> impl Strategy<Value = [u8; 32]> {
        any::<[u8; 32]>()
    }

    proptest! {
        #[test]
        fn layout_of_the_arguments_does_not_change_the_digest(
            value in safe_value(),
            tool in "[a-z.]{1,12}",
            artifacts in prop::collection::vec(hash(), 0..4),
        ) {
            let reparsed: Value = serde_json::from_str(&reordered_text(&value)).expect("valid JSON");
            prop_assert_eq!(
                digest_of(&tool, "1", None, &value, &artifacts),
                digest_of(&tool, "1", None, &reparsed, &artifacts)
            );
        }

        #[test]
        fn artifact_order_does_not_change_the_digest(
            mut artifacts in prop::collection::vec(hash(), 0..6),
            seed in any::<u64>(),
        ) {
            let before = digest_of("t", "1", None, &json!({}), &artifacts);
            let shift = if artifacts.is_empty() { 0 } else { (seed as usize) % artifacts.len() };
            artifacts.rotate_left(shift);
            artifacts.reverse();
            prop_assert_eq!(before, digest_of("t", "1", None, &json!({}), &artifacts));
        }

        #[test]
        fn any_change_to_the_action_changes_the_digest(
            value in safe_value(),
            tool in "[a-z.]{1,12}",
            version in "[0-9.]{1,8}",
            artifacts in prop::collection::vec(hash(), 1..4),
            flip in any::<u8>(),
        ) {
            let base = action_digest(&tool, &version, &[7; 32], Some(connection(1)), &args(value.clone()), &artifacts);
            let mut changed_schema = [7u8; 32];
            changed_schema[usize::from(flip) % 32] ^= 1;
            let mut changed_artifacts = artifacts.clone();
            changed_artifacts[0][usize::from(flip) % 32] ^= 0x80;
            let variants = [
                action_digest(&format!("{tool}x"), &version, &[7; 32], Some(connection(1)), &args(value.clone()), &artifacts),
                action_digest(&tool, &format!("{version}1"), &[7; 32], Some(connection(1)), &args(value.clone()), &artifacts),
                action_digest(&tool, &version, &changed_schema, Some(connection(1)), &args(value.clone()), &artifacts),
                action_digest(&tool, &version, &[7; 32], Some(connection(2)), &args(value.clone()), &artifacts),
                action_digest(&tool, &version, &[7; 32], None, &args(value.clone()), &artifacts),
                action_digest(&tool, &version, &[7; 32], Some(connection(1)), &args(mutated(&value)), &artifacts),
                action_digest(&tool, &version, &[7; 32], Some(connection(1)), &args(value.clone()), &changed_artifacts),
                action_digest(&tool, &version, &[7; 32], Some(connection(1)), &args(value.clone()), &artifacts[1..]),
            ];
            for (index, variant) in variants.iter().enumerate() {
                prop_assert_ne!(*variant, base, "variant {} did not change the digest", index);
            }
        }

        #[test]
        fn hand_written_document_equals_the_generic_canonical_form(
            value in safe_value(),
            tool in any::<String>(),
            version in any::<String>(),
            artifacts in prop::collection::vec(hash(), 0..4),
        ) {
            let document = canonical_action_document(&tool, &version, &[9; 32], Some(connection(3)), &args(value.clone()), &artifacts);
            let mut hex: Vec<String> = artifacts.iter().map(|a| hex_lower(a)).collect();
            hex.sort();
            let generic = to_canonical_string(&json!({
                "d": ACTION_DIGEST_TAG,
                "tool_id": tool,
                "tool_version": version,
                "schema_digest": hex_lower(&[9; 32]),
                "connection_id": connection(3).to_string(),
                "args": value,
                "artifacts": hex,
            })).expect("canonical");
            prop_assert_eq!(document, generic);
        }
    }
}
