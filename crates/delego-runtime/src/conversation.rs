//! Model responses as stored receipts, and the conversation rebuilt from the ledger.
//!
//! The conversation is never stored as such. It is rebuilt on every step from the task goal,
//! the receipts of the model operations and the outcomes of the tool operations, so after a
//! crash or a wait the run continues from exactly what the ledger says happened.

use delego_models::{AssembledResponse, FinishReason, ProviderEnvelope, ToolCall, Usage};
use serde_json::{Value, json};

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

/// The receipt of a model operation.
pub(crate) fn response_to_json(response: &AssembledResponse) -> Value {
    json!({
        "text": response.text,
        "tool_calls": response.tool_calls.iter().map(|call| json!({
            "call_id": call.call_id,
            "name": call.name,
            "arguments": call.arguments,
        })).collect::<Vec<_>>(),
        "opaque": response.opaque.iter().map(|envelope| envelope.0.clone()).collect::<Vec<_>>(),
        "usage": response.usage.map(|usage| json!({
            "input_tokens": usage.input_tokens,
            "output_tokens": usage.output_tokens,
            "total_tokens": usage.total_tokens,
        })),
        "finish": finish_name(response.finish),
    })
}

pub(crate) fn response_from_json(value: &Value) -> Option<AssembledResponse> {
    let text = |v: &Value| v.as_str().map(str::to_string);
    let tool_calls = value["tool_calls"]
        .as_array()?
        .iter()
        .map(|call| {
            Some(ToolCall {
                call_id: text(&call["call_id"])?,
                name: text(&call["name"])?,
                arguments: text(&call["arguments"])?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let usage = match &value["usage"] {
        Value::Null => None,
        usage => Some(Usage {
            input_tokens: usage["input_tokens"].as_u64(),
            output_tokens: usage["output_tokens"].as_u64(),
            total_tokens: usage["total_tokens"].as_u64(),
        }),
    };
    Some(AssembledResponse {
        text: text(&value["text"])?,
        tool_calls,
        opaque: value["opaque"]
            .as_array()?
            .iter()
            .cloned()
            .map(ProviderEnvelope)
            .collect(),
        usage,
        finish: parse_finish(value["finish"].as_str()?)?,
    })
}

/// Tokens a response used, as reported; the total if given, else input plus output.
pub(crate) fn tokens_used(response: &AssembledResponse) -> u64 {
    response.usage.map_or(0, |usage| {
        usage
            .total_tokens
            .unwrap_or_else(|| usage.input_tokens.unwrap_or(0) + usage.output_tokens.unwrap_or(0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_round_trip_through_their_receipt() {
        let response = AssembledResponse {
            text: "Checking.".to_string(),
            tool_calls: vec![ToolCall {
                call_id: "c1".to_string(),
                name: "fake.read".to_string(),
                arguments: r#"{"path":"a"}"#.to_string(),
            }],
            opaque: vec![ProviderEnvelope(json!({"signature": "s"}))],
            usage: Some(Usage {
                input_tokens: Some(10),
                output_tokens: Some(2),
                total_tokens: None,
            }),
            finish: FinishReason::Stop,
        };
        let back = response_from_json(&response_to_json(&response)).expect("parse");
        assert_eq!(back, response);
        assert_eq!(tokens_used(&back), 12);
        assert!(response_from_json(&json!({"text": "x"})).is_none());
    }
}
