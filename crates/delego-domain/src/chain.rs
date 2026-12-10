//! The event hash chain's documents (architecture.md §15.1; gate Q21).
//!
//! Each event's hash is SHA-256 over an RFC 8785 document of its fields and the previous event's
//! hash; a stream's first event links to its genesis hash. The ledger hashes events with these
//! functions when it writes them and when it checks a stream, and a run bundle's verifier
//! (`delego-bundle`, M7 T7.10) recomputes the same hashes from an exported bundle with nothing
//! else of Delego: one definition, so the two can never disagree.

use crate::canonical::canonical_string_literal;
use sha2::{Digest, Sha256};

/// Domain-separation tag of an event's hash.
pub const EVENT_HASH_TAG: &str = "delego.event.v1";
/// Domain-separation tag of a stream's genesis hash.
pub const GENESIS_HASH_TAG: &str = "delego.event.genesis.v1";

/// The fields an event's hash covers. `gseq` and `payload_ref` are not covered: `gseq` is checked
/// by order instead, and a payload may be deleted under retention while its `payload_hash` stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainFields<'a> {
    pub id: &'a str,
    pub stream_id: &'a str,
    pub seq: i64,
    pub kind: &'a str,
    pub schema_version: i64,
    pub causation_id: Option<&'a str>,
    pub correlation_id: Option<&'a str>,
    pub payload_hash: Option<&'a [u8]>,
    pub prev_hash: &'a [u8],
    pub created_at: i64,
}

/// Lowercase hexadecimal, as the chain's documents write hashes.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn optional_literal(value: Option<&str>) -> String {
    value.map_or_else(|| "null".to_string(), canonical_string_literal)
}

/// The RFC 8785 document an event's hash covers. Members in RFC 8785 order (sorted names, all
/// ASCII); hashes as lowercase hexadecimal strings; integers as JSON numbers.
pub fn event_document(event: &ChainFields<'_>) -> String {
    format!(
        "{{\"causation_id\":{},\"correlation_id\":{},\"created_at\":{},\"d\":{},\"id\":{},\"kind\":{},\"payload_hash\":{},\"prev_hash\":{},\"schema_version\":{},\"seq\":{},\"stream_id\":{}}}",
        optional_literal(event.causation_id),
        optional_literal(event.correlation_id),
        event.created_at,
        canonical_string_literal(EVENT_HASH_TAG),
        canonical_string_literal(event.id),
        canonical_string_literal(event.kind),
        optional_literal(event.payload_hash.map(hex).as_deref()),
        canonical_string_literal(&hex(event.prev_hash)),
        event.schema_version,
        event.seq,
        canonical_string_literal(event.stream_id),
    )
}

/// An event's hash: SHA-256 of [`event_document`].
pub fn event_hash(event: &ChainFields<'_>) -> [u8; 32] {
    Sha256::digest(event_document(event).as_bytes()).into()
}

/// The `prev_hash` of a stream's first event.
pub fn genesis_hash(stream_id: &str) -> [u8; 32] {
    let document = format!(
        "{{\"d\":{},\"stream_id\":{}}}",
        canonical_string_literal(GENESIS_HASH_TAG),
        canonical_string_literal(stream_id)
    );
    Sha256::digest(document.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields<'a>(prev: &'a [u8], payload: Option<&'a [u8]>) -> ChainFields<'a> {
        ChainFields {
            id: "0190a000-0000-7000-8000-000000000001",
            stream_id: "0190a000-0000-7000-8000-0000000000aa",
            seq: 1,
            kind: "run.created",
            schema_version: 1,
            causation_id: None,
            correlation_id: Some("0190a000-0000-7000-8000-000000000002"),
            payload_hash: payload,
            prev_hash: prev,
            created_at: 1_700_000_000_000,
        }
    }

    #[test]
    fn the_document_lists_every_covered_field_in_rfc_8785_order() {
        let prev = [0xabu8; 32];
        let payload = [0x01u8; 32];
        let document = event_document(&fields(&prev, Some(&payload)));
        assert_eq!(
            document,
            format!(
                "{{\"causation_id\":null,\"correlation_id\":\"0190a000-0000-7000-8000-000000000002\",\
                 \"created_at\":1700000000000,\"d\":\"delego.event.v1\",\
                 \"id\":\"0190a000-0000-7000-8000-000000000001\",\"kind\":\"run.created\",\
                 \"payload_hash\":\"{}\",\"prev_hash\":\"{}\",\"schema_version\":1,\"seq\":1,\
                 \"stream_id\":\"0190a000-0000-7000-8000-0000000000aa\"}}",
                "01".repeat(32),
                "ab".repeat(32)
            )
        );
        let parsed: serde_json::Value = serde_json::from_str(&document).expect("JSON");
        assert_eq!(
            crate::canonical::to_canonical_string(&parsed).expect("canonical"),
            document,
            "the hand-written document is its own RFC 8785 form"
        );
    }

    #[test]
    fn every_covered_field_changes_the_hash() {
        let prev = [0u8; 32];
        let base = fields(&prev, None);
        let other_prev = [1u8; 32];
        let payload = [2u8; 32];
        let changed = [
            ChainFields { id: "x", ..base },
            ChainFields {
                stream_id: "x",
                ..base
            },
            ChainFields { seq: 2, ..base },
            ChainFields { kind: "x", ..base },
            ChainFields {
                schema_version: 2,
                ..base
            },
            ChainFields {
                causation_id: Some("x"),
                ..base
            },
            ChainFields {
                correlation_id: None,
                ..base
            },
            ChainFields {
                payload_hash: Some(&payload),
                ..base
            },
            ChainFields {
                prev_hash: &other_prev,
                ..base
            },
            ChainFields {
                created_at: 1,
                ..base
            },
        ];
        for event in changed {
            assert_ne!(event_hash(&event), event_hash(&base), "{event:?}");
        }
    }

    #[test]
    fn the_genesis_hash_names_its_stream() {
        assert_ne!(genesis_hash("a"), genesis_hash("b"));
        assert_eq!(hex(&[0x00, 0x0f, 0xf0, 0xff]), "000ff0ff");
    }
}
