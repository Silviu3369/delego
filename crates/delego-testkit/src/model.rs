//! The scripted model double.

use delego_models::{ModelError, ModelGateway, ModelRequest, StreamEvent};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;

/// One reply: the stream of a successful call, or the error of a failed one.
pub type Reply = Result<Vec<StreamEvent>, ModelError>;

/// Answers the n-th call with the n-th reply and records every request. A call after the last
/// reply fails with `Unsupported`, so a test that under-scripts a run cannot pass by accident.
#[derive(Debug)]
pub struct ScriptedModel {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<ModelRequest>>,
}

impl ScriptedModel {
    pub fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        ScriptedModel {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Every request received so far, in order.
    pub fn requests(&self) -> Vec<ModelRequest> {
        self.requests.lock().expect("requests lock").clone()
    }

    /// Replies not used yet.
    pub fn remaining(&self) -> usize {
        self.replies.lock().expect("replies lock").len()
    }
}

impl ModelGateway for ScriptedModel {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        self.requests.lock().expect("requests lock").push(request);
        let reply = self
            .replies
            .lock()
            .expect("replies lock")
            .pop_front()
            .unwrap_or_else(|| {
                Err(ModelError::Unsupported(
                    "scripted model: no reply left".to_string(),
                ))
            });
        std::future::ready(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts;
    use delego_models::{Message, assemble};

    fn request(text: &str) -> ModelRequest {
        ModelRequest {
            system: vec!["system".to_string()],
            messages: vec![Message::User(text.to_string())],
            tools: Vec::new(),
            max_output_tokens: 100,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn replies_come_in_order_and_requests_are_recorded() {
        let model = ScriptedModel::new([
            Ok(scripts::text("first")),
            Err(ModelError::Overloaded),
            Ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
        ]);
        assert_eq!(
            assemble(&model.call(request("1")).await.expect("reply")).map(|r| r.text),
            Ok("first".to_string())
        );
        assert_eq!(model.call(request("2")).await, Err(ModelError::Overloaded));
        let third = assemble(&model.call(request("3")).await.expect("reply")).expect("complete");
        assert_eq!(third.tool_calls[0].name, "fake.read");
        assert_eq!(model.remaining(), 0);
        let seen: Vec<ModelRequest> = model.requests();
        assert_eq!(seen, vec![request("1"), request("2"), request("3")]);
    }

    #[tokio::test]
    async fn a_call_beyond_the_script_fails() {
        let model = ScriptedModel::new([]);
        assert!(matches!(
            model.call(request("x")).await,
            Err(ModelError::Unsupported(_))
        ));
        assert_eq!(model.requests().len(), 1);
    }
}
