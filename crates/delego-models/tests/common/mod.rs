//! The recordings in `fixtures/providers/openai-chat/`, read for the tests of this crate.
#![allow(dead_code)] // each test file uses part of it

use delego_models::adapters::AdapterOptions;
use delego_models::{Message, ModelRequest, ToolSpec};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/providers/openai-chat")
}

pub fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("{}", path.display()))
}

/// Every recorded scenario directory, across providers.
pub fn scenarios() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for provider in std::fs::read_dir(root()).expect("fixtures").flatten() {
        for scenario in std::fs::read_dir(provider.path())
            .expect("provider")
            .flatten()
        {
            found.push(scenario.path());
        }
    }
    found.sort();
    found
}

pub struct Step {
    pub request: Value,
    pub status: u16,
    pub body: Vec<u8>,
}

pub fn step(dir: &Path, n: u32) -> Option<Step> {
    let request = dir.join(format!("{n}-request.json"));
    if !request.exists() {
        return None;
    }
    let meta = read_json(&dir.join(format!("{n}-response-meta.json")));
    let json = dir.join(format!("{n}-response.json"));
    let sse = dir.join(format!("{n}-response.sse"));
    let body = std::fs::read(if json.exists() { json } else { sse }).expect("response");
    Some(Step {
        request: read_json(&request),
        status: meta["status"].as_u64().expect("status") as u16,
        body,
    })
}

pub fn options_of(recorded: &Value) -> AdapterOptions {
    AdapterOptions {
        stream: recorded["stream"].as_bool().expect("stream"),
        stream_with_tools: true,
        stream_usage: recorded.get("stream_options").is_some(),
    }
}

/// The Delego request a recorded request stands for. Assistant turns are not read from the
/// recording: they come from decoding the previous response.
pub fn delego_request(recorded: &Value, previous_turns: &[Message]) -> ModelRequest {
    let mut system = Vec::new();
    let mut messages = Vec::new();
    let mut assistants = previous_turns.iter();
    for message in recorded["messages"].as_array().expect("messages") {
        let text = || message["content"].as_str().expect("content").to_string();
        match message["role"].as_str().expect("role") {
            "system" => system.push(text()),
            "user" => messages.push(Message::User(text())),
            "assistant" => messages.push(assistants.next().expect("decoded turn").clone()),
            "tool" => messages.push(Message::ToolResult {
                call_id: message["tool_call_id"].as_str().expect("id").to_string(),
                content: text(),
            }),
            other => panic!("role {other}"),
        }
    }
    let tools = recorded
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .map(|tool| ToolSpec {
                    name: tool["function"]["name"].as_str().expect("name").to_string(),
                    description: tool["function"]["description"]
                        .as_str()
                        .expect("description")
                        .to_string(),
                    parameters: tool["function"]["parameters"].clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    ModelRequest {
        system,
        messages,
        tools,
        max_output_tokens: recorded["max_tokens"].as_u64().expect("max_tokens") as u32,
    }
}
