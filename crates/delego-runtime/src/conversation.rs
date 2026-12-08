//! Model responses as stored receipts, and the conversation rebuilt from the ledger.
//!
//! The conversation is never stored as such. It is rebuilt on every step from the task goal,
//! the receipts of the model operations and the outcomes of the tool operations, so after a
//! crash or a wait the run continues from exactly what the ledger says happened.
//!
//! Receipt format, version 1 (M2 T2.1; a later change is a new version, read alongside):
//! `{"v": 1, "text", "tool_calls": [{"call_id", "name", "arguments"}], "opaque_sealed": <hex> |
//! null, "usage": {...} | null, "finish"}`. The provider's opaque state is sealed
//! ([`StateSealer`]) before it is stored and opened when the conversation is rebuilt.

use delego_models::{
    AssembledResponse, FinishReason, ProviderEnvelope, StateSealer, ToolCall, Usage,
};
use serde_json::{Value, json};

/// The receipt format this build writes and reads.
pub(crate) const RECEIPT_VERSION: u64 = 1;

fn finish_name(finish: FinishReason) -> &'static str {
    match finish {
        FinishReason::Stop => "STOP",
        FinishReason::ToolCalls => "TOOL_CALLS",
        FinishReason::Length => "LENGTH",
        FinishReason::ContentFilter => "CONTENT_FILTER",
    }
}

fn parse_finish(name: &str) -> Option<FinishReason> {
    [
        FinishReason::Stop,
        FinishReason::ToolCalls,
        FinishReason::Length,
        FinishReason::ContentFilter,
    ]
    .into_iter()
    .find(|finish| finish_name(*finish) == name)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The receipt of a model operation, with the opaque state sealed.
pub(crate) fn response_to_json(
    response: &AssembledResponse,
    sealer: &dyn StateSealer,
) -> Result<Value, String> {
    let opaque_sealed = if response.opaque.is_empty() {
        Value::Null
    } else {
        let plain: Vec<Value> = response
            .opaque
            .iter()
            .map(|envelope| envelope.0.clone())
            .collect();
        let bytes = serde_json::to_vec(&plain).map_err(|error| error.to_string())?;
        Value::String(to_hex(&sealer.seal(&bytes)?))
    };
    Ok(json!({
        "v": RECEIPT_VERSION,
        "text": response.text,
        "tool_calls": response.tool_calls.iter().map(|call| json!({
            "call_id": call.call_id,
            "name": call.name,
            "arguments": call.arguments,
        })).collect::<Vec<_>>(),
        "opaque_sealed": opaque_sealed,
        "usage": response.usage.map(|usage| json!({
            "input_tokens": usage.input_tokens,
            "output_tokens": usage.output_tokens,
            "total_tokens": usage.total_tokens,
        })),
        "finish": finish_name(response.finish),
    }))
}

/// Reads a receipt back; a receipt of another format, or sealed state that does not open, is an
/// error, never a response with something missing. The engine reads with [`read_receipt`],
/// which says which (M7 T7.4).
#[cfg(test)]
pub(crate) fn response_from_json(
    value: &Value,
    sealer: &dyn StateSealer,
) -> Result<AssembledResponse, String> {
    let read = read_receipt(value, ProviderState::Open(sealer))?;
    match read.unopened {
        Some(error) => Err(format!("provider state does not open: {error}")),
        None => Ok(read.response),
    }
}

/// What a receipt's sealed provider state is read as (M7 T7.4, model-gateway.md §7).
pub(crate) enum ProviderState<'a> {
    /// Opened with this sealer, to be sent back to the provider.
    Open(&'a dyn StateSealer),
    /// Left sealed and out of the response: the state of an earlier model segment, which never
    /// crosses into a later one.
    Leave,
}

/// A receipt read back, and why its sealed provider state did not open, when it did not. Then the
/// response holds no provider state at all; whether the run may go on without it is the
/// caller's decision.
pub(crate) struct ReadReceipt {
    pub response: AssembledResponse,
    pub unopened: Option<String>,
}

/// Reads a receipt back. A receipt of another format, or one that is not well formed, is an
/// error; sealed state that does not open is reported in [`ReadReceipt::unopened`].
pub(crate) fn read_receipt(value: &Value, state: ProviderState) -> Result<ReadReceipt, String> {
    let malformed = || "malformed model receipt".to_string();
    if value["v"].as_u64() != Some(RECEIPT_VERSION) {
        return Err(format!(
            "unsupported model receipt format {} (this build reads {RECEIPT_VERSION})",
            value["v"]
        ));
    }
    let text = |v: &Value| v.as_str().map(str::to_string);
    let tool_calls = value["tool_calls"]
        .as_array()
        .ok_or_else(malformed)?
        .iter()
        .map(|call| {
            Some(ToolCall {
                call_id: text(&call["call_id"])?,
                name: text(&call["name"])?,
                arguments: text(&call["arguments"])?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(malformed)?;
    let mut unopened = None;
    let opaque = match (&value["opaque_sealed"], state) {
        (Value::Null, _) => Vec::new(),
        (Value::String(hex), state) => {
            let sealed = from_hex(hex).ok_or_else(malformed)?;
            match state {
                ProviderState::Leave => Vec::new(),
                ProviderState::Open(sealer) => match sealer.open(&sealed) {
                    Ok(plain) => {
                        let items: Vec<Value> =
                            serde_json::from_slice(&plain).map_err(|_| malformed())?;
                        items.into_iter().map(ProviderEnvelope).collect()
                    }
                    Err(error) => {
                        unopened = Some(error);
                        Vec::new()
                    }
                },
            }
        }
        _ => return Err(malformed()),
    };
    let usage = usage_of(&value["usage"]);
    Ok(ReadReceipt {
        response: AssembledResponse {
            text: text(&value["text"]).ok_or_else(malformed)?,
            tool_calls,
            opaque,
            usage,
            finish: value["finish"]
                .as_str()
                .and_then(parse_finish)
                .ok_or_else(malformed)?,
        },
        unopened,
    })
}

/// A receipt's `usage`, as stored.
fn usage_of(value: &Value) -> Option<Usage> {
    match value {
        Value::Null => None,
        usage => Some(Usage {
            input_tokens: usage["input_tokens"].as_u64(),
            output_tokens: usage["output_tokens"].as_u64(),
            total_tokens: usage["total_tokens"].as_u64(),
        }),
    }
}

/// Tokens of a usage, as reported; the total if given, else input plus output.
fn tokens_of(usage: Option<Usage>) -> u64 {
    usage.map_or(0, |usage| {
        usage.total_tokens.unwrap_or_else(|| {
            usage
                .input_tokens
                .unwrap_or(0)
                .saturating_add(usage.output_tokens.unwrap_or(0))
        })
    })
}

/// Tokens a response used, as reported: what a run's budget counts.
pub(crate) fn tokens_used(response: &AssembledResponse) -> u64 {
    tokens_of(response.usage)
}

/// Tokens a model operation's receipt reports, counted as [`tokens_used`] counts its response,
/// from `usage` alone: the sealed provider state is never opened. A plan counts with it what a
/// run that ended used (Silviu, 6 Dec 2026, found in W4 live).
pub fn tokens_in_receipt(receipt: &Value) -> u64 {
    tokens_of(usage_of(&receipt["usage"]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reverses the bytes and appends their sum: not secret, but not plain either, and a
    /// change makes it fail to open.
    struct Reverse;

    impl StateSealer for Reverse {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
            let mut sealed: Vec<u8> = plain.iter().rev().copied().collect();
            sealed.push(plain.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
            Ok(sealed)
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String> {
            let (sum, body) = sealed.split_last().ok_or("empty")?;
            let plain: Vec<u8> = body.iter().rev().copied().collect();
            if plain.iter().fold(0u8, |s, b| s.wrapping_add(*b)) != *sum {
                return Err("changed".to_string());
            }
            Ok(plain)
        }
    }

    fn response() -> AssembledResponse {
        AssembledResponse {
            text: "Checking.".to_string(),
            tool_calls: vec![ToolCall {
                call_id: "c1".to_string(),
                name: "fake.read".to_string(),
                arguments: r#"{"path":"a"}"#.to_string(),
            }],
            opaque: vec![ProviderEnvelope(json!({"signature": "secret-ish-state"}))],
            usage: Some(Usage {
                input_tokens: Some(10),
                output_tokens: Some(2),
                total_tokens: None,
            }),
            finish: FinishReason::Stop,
        }
    }

    #[test]
    fn responses_round_trip_with_the_opaque_state_sealed() {
        let receipt = response_to_json(&response(), &Reverse).expect("seal");
        assert_eq!(receipt["v"], 1);
        assert!(
            !receipt.to_string().contains("secret-ish-state"),
            "{receipt}"
        );
        let back = response_from_json(&receipt, &Reverse).expect("parse");
        assert_eq!(back, response());
        assert_eq!(tokens_used(&back), 12);
    }

    #[test]
    fn without_opaque_state_nothing_is_sealed() {
        let mut plain = response();
        plain.opaque.clear();
        let receipt = response_to_json(&plain, &Reverse).expect("seal");
        assert_eq!(receipt["opaque_sealed"], Value::Null);
        assert_eq!(
            response_from_json(&receipt, &Reverse).expect("parse"),
            plain
        );
    }

    #[test]
    fn changed_sealed_state_and_other_formats_are_errors() {
        let mut receipt = response_to_json(&response(), &Reverse).expect("seal");
        let hex = receipt["opaque_sealed"].as_str().expect("hex").to_string();
        let flipped = format!(
            "{}{}",
            if hex.starts_with('0') { "1" } else { "0" },
            &hex[1..]
        );
        receipt["opaque_sealed"] = Value::String(flipped);
        let error = response_from_json(&receipt, &Reverse).expect_err("changed");
        assert!(error.contains("does not open"), "{error}");

        let mut old = response_to_json(&response(), &Reverse).expect("seal");
        old.as_object_mut().expect("object").remove("v");
        assert!(
            response_from_json(&old, &Reverse)
                .expect_err("no version")
                .contains("format")
        );
        assert!(response_from_json(&json!({"v": 1, "text": "x"}), &Reverse).is_err());
    }

    /// M7 T7.4: sealed state that does not open is reported, and the response read without it;
    /// state left to an earlier segment is never opened.
    #[test]
    fn state_that_does_not_open_is_reported_and_left_state_is_never_opened() {
        struct Refuses;
        impl StateSealer for Refuses {
            fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
                Ok(plain.to_vec())
            }
            fn open(&self, _sealed: &[u8]) -> Result<Vec<u8>, String> {
                Err("sealed on another computer".to_string())
            }
        }
        let receipt = response_to_json(&response(), &Reverse).expect("seal");
        let mut without = response();
        without.opaque.clear();

        let read = read_receipt(&receipt, ProviderState::Open(&Refuses)).expect("read");
        assert_eq!(read.unopened.as_deref(), Some("sealed on another computer"));
        assert_eq!(read.response, without);

        let left = read_receipt(&receipt, ProviderState::Leave).expect("read");
        assert_eq!(left.unopened, None, "never opened");
        assert_eq!(left.response, without);

        let opened = read_receipt(&receipt, ProviderState::Open(&Reverse)).expect("read");
        assert_eq!((opened.unopened, opened.response), (None, response()));

        // A receipt that is not well formed is still an error, whatever is done with its state.
        let mut broken = receipt.clone();
        broken["opaque_sealed"] = json!("not hex");
        assert!(read_receipt(&broken, ProviderState::Leave).is_err());
    }

    /// Silviu, 6 Dec 2026 (found in W4 live): a plan counts the tokens an ended run used, as the
    /// run's own budget counted them, from its receipts alone: the same number, without opening
    /// the sealed provider state.
    #[test]
    fn a_receipts_tokens_are_the_tokens_its_response_used() {
        let usages = [
            None,
            Some(Usage {
                input_tokens: Some(10),
                output_tokens: Some(2),
                total_tokens: None,
            }),
            Some(Usage {
                input_tokens: Some(10),
                output_tokens: Some(2),
                total_tokens: Some(15),
            }),
            Some(Usage {
                input_tokens: None,
                output_tokens: Some(7),
                total_tokens: None,
            }),
            Some(Usage {
                input_tokens: None,
                output_tokens: None,
                total_tokens: None,
            }),
        ];
        for usage in usages {
            let response = AssembledResponse {
                usage,
                ..response()
            };
            let receipt = response_to_json(&response, &Reverse).expect("seal");
            assert_eq!(
                tokens_in_receipt(&receipt),
                tokens_used(&response),
                "{receipt}"
            );
        }
        // Its sealed state is never opened: a changed one still answers its tokens.
        let mut receipt = response_to_json(&response(), &Reverse).expect("seal");
        receipt["opaque_sealed"] = json!("00");
        assert_eq!(tokens_in_receipt(&receipt), 12);
        // Anything else is no usage.
        assert_eq!(tokens_in_receipt(&json!({"usage": "many"})), 0);
        assert_eq!(tokens_in_receipt(&json!({})), 0);
    }
}
