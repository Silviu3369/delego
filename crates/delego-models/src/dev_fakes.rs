//! A scripted model for development workers (feature `dev-fakes`, never in a release build:
//! architecture test, gate Q7).
//!
//! The reply is chosen by the turn: the number of assistant messages already in the request. So
//! a worker that restarts in the middle of a run, or resumes it after an approval, gets the same
//! reply for the same turn, without any state of its own.
//!
//! Script: a list of turns, each `{"text": "…"}` or `{"tool_calls": [{"name": "…",
//! "arguments": {…}}, …]}`, optionally with `"text"` too. Arguments may also be given as raw text.
//! A turn may also say `"delay_ms": n`: the model answers it only after `n` milliseconds, as a slow
//! model would (M5 T5.19: a run in a long model call beside others, at most ten minutes).
//!
//! Provider state (M7 T7.4): `"opaque": [ … ]` answers the turn with these opaque provider state
//! envelopes, as a provider's reasoning signatures come; `"expects_opaque": [ … ]` answers the
//! turn only if the request carries exactly that provider state, every earlier assistant turn's
//! in order, and fails it as an invalid request otherwise, as a provider that checks its own
//! signatures would. So a run shows by finishing that its provider state was, or was not, sent
//! back.

use crate::message::{
    FinishReason, Message, ModelError, ModelGateway, ModelRequest, ProviderEnvelope, StreamEvent,
};
use serde_json::Value;
use std::future::Future;
use std::time::Duration;

/// The longest a scripted turn may take.
const MAX_DELAY_MS: u64 = 600_000;

#[derive(Clone, Debug, PartialEq)]
struct Turn {
    text: String,
    /// (name, raw argument text)
    calls: Vec<(String, String)>,
    /// How long the model takes to answer this turn.
    delay: Duration,
    /// The provider state this turn answers with.
    opaque: Vec<Value>,
    /// The provider state the request must carry, if the turn checks it.
    expects_opaque: Option<Vec<Value>>,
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
            if let Some(unknown) = fields.keys().find(|k| {
                !["text", "tool_calls", "delay_ms", "opaque", "expects_opaque"]
                    .contains(&k.as_str())
            }) {
                return Err(format!("turn {index}: unknown field `{unknown}`"));
            }
            let delay = match fields.get("delay_ms") {
                None => Duration::ZERO,
                Some(value) => match value.as_u64() {
                    Some(ms) if ms <= MAX_DELAY_MS => Duration::from_millis(ms),
                    _ => {
                        return Err(format!(
                            "turn {index}: `delay_ms` must be a whole number of milliseconds, at most {MAX_DELAY_MS}"
                        ));
                    }
                },
            };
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
            let list = |name: &str| -> Result<Option<Vec<Value>>, String> {
                match fields.get(name) {
                    None => Ok(None),
                    Some(Value::Array(items)) => Ok(Some(items.clone())),
                    Some(_) => Err(format!("turn {index}: `{name}` must be a list")),
                }
            };
            let opaque = list("opaque")?.unwrap_or_default();
            let expects_opaque = list("expects_opaque")?;
            turns.push(Turn {
                text,
                calls,
                delay,
                opaque,
                expects_opaque,
            });
        }
        Ok(TurnScript { turns })
    }

    /// The turn a request asks for: the number of assistant messages already in it.
    fn turn_number(request: &ModelRequest) -> usize {
        request
            .messages
            .iter()
            .filter(|message| matches!(message, Message::Assistant { .. }))
            .count()
    }

    fn reply(&self, request: &ModelRequest) -> Result<Vec<StreamEvent>, ModelError> {
        let turn_number = Self::turn_number(request);
        let turn = self.turns.get(turn_number).ok_or_else(|| {
            ModelError::Unsupported(format!("the script has no turn {}", turn_number + 1))
        })?;
        if let Some(expected) = &turn.expects_opaque {
            let carried: Vec<Value> = request
                .messages
                .iter()
                .flat_map(|message| match message {
                    Message::Assistant { opaque, .. } => opaque.clone(),
                    _ => Vec::new(),
                })
                .map(|envelope| envelope.0)
                .collect();
            if &carried != expected {
                return Err(ModelError::InvalidRequest(format!(
                    "turn {}: the request carries the provider state {carried:?}, not {expected:?}",
                    turn_number + 1
                )));
            }
        }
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
        for envelope in &turn.opaque {
            events.push(StreamEvent::OpaqueState(ProviderEnvelope(envelope.clone())));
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
        let delay = self
            .turns
            .get(Self::turn_number(&request))
            .map_or(Duration::ZERO, |turn| turn.delay);
        let reply = self.reply(&request);
        async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            reply
        }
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
            json!([{"text": "x", "delay_ms": -1}]),
            json!([{"text": "x", "delay_ms": 1.5}]),
            json!([{"text": "x", "delay_ms": "1"}]),
            json!([{"text": "x", "delay_ms": 600_001}]),
            json!([{"text": "x", "opaque": {"signature": "s"}}]),
            json!([{"text": "x", "expects_opaque": "none"}]),
        ] {
            assert!(TurnScript::from_json(&script).is_err(), "{script}");
        }
    }

    /// M7 T7.4: a turn answers with provider state, and a later turn checks what came back.
    #[tokio::test]
    async fn a_turn_answers_with_provider_state_and_checks_what_the_request_carries() {
        let script = TurnScript::from_json(&json!([
            {"text": "First.", "opaque": [{"signature": "sig-1"}]},
            {"text": "Second.", "expects_opaque": [{"signature": "sig-1"}]},
            {"text": "Third.", "expects_opaque": []}
        ]))
        .expect("script");
        let first = assemble(&script.call(request(0)).await.expect("turn 1")).expect("complete");
        assert_eq!(
            first.opaque,
            vec![ProviderEnvelope(json!({"signature": "sig-1"}))]
        );

        let mut carrying = request(1);
        carrying.messages[1] = Message::Assistant {
            text: "First.".to_string(),
            tool_calls: Vec::new(),
            opaque: first.opaque.clone(),
        };
        let second = assemble(&script.call(carrying.clone()).await.expect("turn 2"));
        assert_eq!(second.map(|reply| reply.text), Ok("Second.".to_string()));
        assert!(
            matches!(
                script.call(request(1)).await,
                Err(ModelError::InvalidRequest(_))
            ),
            "turn 2 without the state is refused"
        );

        carrying.messages.push(Message::Assistant {
            text: "Second.".to_string(),
            tool_calls: Vec::new(),
            opaque: Vec::new(),
        });
        assert!(
            matches!(
                script.call(carrying).await,
                Err(ModelError::InvalidRequest(_))
            ),
            "turn 3 with state is refused"
        );
        let third = assemble(&script.call(request(2)).await.expect("turn 3")).expect("complete");
        assert_eq!(third.text, "Third.");
    }

    #[tokio::test]
    async fn a_turn_may_take_its_time_as_a_slow_model_would() {
        let script = TurnScript::from_json(&json!([
            {"text": "Slow.", "delay_ms": 300},
            {"text": "Quick."}
        ]))
        .expect("script");
        let started = std::time::Instant::now();
        let slow = assemble(&script.call(request(0)).await.expect("turn 1")).expect("complete");
        assert_eq!(slow.text, "Slow.");
        assert!(started.elapsed() >= Duration::from_millis(300));
        let quick = assemble(&script.call(request(1)).await.expect("turn 2")).expect("complete");
        assert_eq!(quick.text, "Quick.");
    }
}
