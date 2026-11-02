//! A scripted model for development workers (feature `dev-fakes`, never in a release build:
//! architecture test, gate Q7).
//!
//! The reply is chosen by the turn: the number of assistant messages already in the request. So
//! a worker that restarts in the middle of a run, or resumes it after an approval, gets the same
//! reply for the same turn, without any state of its own.
//!
//! Script: a list of turns, each `{"text": "…"}` or `{"tool_calls": [{"name": "…",
//! "arguments": {…}}, …]}`, optionally with `"text"` too. Arguments may also be given as raw text.

use crate::message::{FinishReason, Message, ModelError, ModelGateway, ModelRequest, StreamEvent};
use serde_json::Value;
use std::future::Future;

#[derive(Clone, Debug, PartialEq)]
struct Turn {
    text: String,
    /// (name, raw argument text)
    calls: Vec<(String, String)>,
}

/// A model that answers turn `n` with the `n`-th entry of its script.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnScript {
    turns: Vec<Turn>,
}

impl TurnScript {
    pub fn from_json(script: &Value) -> Result<Self, String> {
        let entries = script
            .as_array()
            .ok_or("the script must be a list of turns")?;
        let mut turns = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let fields = entry
                .as_object()
                .ok_or_else(|| format!("turn {index} must be an object"))?;
            if let Some(unknown) = fields.keys().find(|k| *k != "text" && *k != "tool_calls") {
                return Err(format!("turn {index}: unknown field `{unknown}`"));
            }
            let text = match fields.get("text") {
                None => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(_) => return Err(format!("turn {index}: `text` must be text")),
            };
            let mut calls = Vec::new();
            for call in fields
                .get("tool_calls")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let name = call["name"]
                    .as_str()
                    .ok_or_else(|| format!("turn {index}: a tool call needs a `name`"))?;
                let arguments = match &call["arguments"] {
                    Value::String(raw) => raw.clone(),
                    Value::Null => "{}".to_string(),
                    value => value.to_string(),
                };
                calls.push((name.to_string(), arguments));
            }
            if text.is_empty() && calls.is_empty() {
                return Err(format!("turn {index} has neither text nor tool calls"));
            }
            turns.push(Turn { text, calls });
        }
        Ok(TurnScript { turns })
    }

    fn reply(&self, request: &ModelRequest) -> Result<Vec<StreamEvent>, ModelError> {
        let turn_number = request
            .messages
            .iter()
            .filter(|message| matches!(message, Message::Assistant { .. }))
            .count();
        let turn = self.turns.get(turn_number).ok_or_else(|| {
            ModelError::Unsupported(format!("the script has no turn {}", turn_number + 1))
        })?;
        let mut events = Vec::new();
        if !turn.text.is_empty() {
            events.push(StreamEvent::TextDelta(turn.text.clone()));
        }
        for (index, (name, arguments)) in turn.calls.iter().enumerate() {
            let call_id = format!("call-{}-{index}", turn_number + 1);
            events.push(StreamEvent::ToolCallStart {
                call_id: call_id.clone(),
                name: name.clone(),
            });
            events.push(StreamEvent::ToolCallArgsDelta {
                call_id: call_id.clone(),
                json_fragment: arguments.clone(),
            });
            events.push(StreamEvent::ToolCallEnd { call_id });
        }
        let finish = if turn.calls.is_empty() {
            FinishReason::Stop
        } else {
            FinishReason::ToolCalls
        };
        events.push(StreamEvent::Finished(finish));
        Ok(events)
    }
}

impl ModelGateway for TurnScript {
    fn call(
        &self,
        request: ModelRequest,
    ) -> impl Future<Output = Result<Vec<StreamEvent>, ModelError>> + Send {
        std::future::ready(self.reply(&request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::assemble;
    use serde_json::json;

    fn request(assistant_turns: usize) -> ModelRequest {
        let mut messages = vec![Message::User("goal".to_string())];
        for _ in 0..assistant_turns {
            messages.push(Message::Assistant {
                text: String::new(),
                tool_calls: Vec::new(),
                opaque: Vec::new(),
            });
        }
        ModelRequest {
            system: Vec::new(),
            messages,
            tools: Vec::new(),
            max_output_tokens: 10,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn the_reply_depends_only_on_the_turn() {
        let script = TurnScript::from_json(&json!([
            {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}]},
            {"text": "Done."}
        ]))
        .expect("script");
        let first = assemble(&script.call(request(0)).await.expect("turn 1")).expect("complete");
        assert_eq!(first.tool_calls[0].name, "fake.read");
        assert_eq!(first.tool_calls[0].arguments, r#"{"path":"q3.txt"}"#);
        assert_eq!(first.tool_calls[0].call_id, "call-1-0");
        let again = assemble(&script.call(request(0)).await.expect("turn 1")).expect("complete");
        assert_eq!(again, first, "the same turn, the same reply");
        let second = assemble(&script.call(request(1)).await.expect("turn 2")).expect("complete");
        assert_eq!(
            (second.text.as_str(), second.tool_calls.len()),
            ("Done.", 0)
        );
        assert!(matches!(
            script.call(request(2)).await,
            Err(ModelError::Unsupported(_))
        ));
    }

    #[test]
    fn malformed_scripts_are_refused() {
        for script in [
            json!({"text": "not a list"}),
            json!([{}]),
            json!([{"text": 3}]),
            json!([{"tool_calls": [{"arguments": {}}]}]),
            json!([{"text": "x", "tools": []}]),
        ] {
            assert!(TurnScript::from_json(&script).is_err(), "{script}");
        }
    }
}
