//! The fixtures in `fixtures/providers/<family>/`, read for the tests of this crate: recordings
//! (T0.10) and, for families not recorded yet, examples from the documentation (T2.5).
#![allow(dead_code)] // each test file uses part of it

use delego_models::adapters::AdapterOptions;
use delego_models::{Message, ModelRequest, OutputSpec, ToolSpec};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const CHAT: &str = "openai-chat";
pub const MESSAGES: &str = "anthropic-messages";
pub const RESPONSES: &str = "openai-responses";

pub fn root(family: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/providers")
        .join(family)
}

pub fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| panic!("{}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|_| panic!("{}", path.display()))
}

/// Every scenario directory of a family, across providers.
pub fn scenarios(family: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for provider in std::fs::read_dir(root(family)).expect("fixtures").flatten() {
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

fn tool_specs(
    recorded: &Value,
    read: impl Fn(&Value) -> (&Value, &Value, &Value),
) -> Vec<ToolSpec> {
    recorded
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .map(|tool| {
                    let (name, description, parameters) = read(tool);
                    ToolSpec {
                        name: name.as_str().expect("name").to_string(),
                        description: description.as_str().expect("description").to_string(),
                        parameters: parameters.clone(),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The Delego request a fixture request stands for. Assistant turns are not read from the
/// fixture: they come from decoding the previous response.
pub fn delego_request(family: &str, recorded: &Value, previous_turns: &[Message]) -> ModelRequest {
    if family == RESPONSES {
        return responses_request(recorded, previous_turns);
    }
    let mut system = Vec::new();
    let mut messages = Vec::new();
    let mut assistants = previous_turns.iter();
    if let Some(text) = recorded.get("system").and_then(Value::as_str) {
        system.push(text.to_string());
    }
    for message in recorded["messages"].as_array().expect("messages") {
        let content = &message["content"];
        match (message["role"].as_str().expect("role"), content) {
            ("assistant", _) => messages.push(assistants.next().expect("decoded turn").clone()),
            ("system", Value::String(text)) => system.push(text.clone()),
            ("user", Value::String(text)) => messages.push(Message::User(text.clone())),
            ("tool", Value::String(text)) => messages.push(Message::ToolResult {
                call_id: message["tool_call_id"].as_str().expect("id").to_string(),
                content: text.clone(),
            }),
            ("user", Value::Array(blocks)) => {
                for block in blocks {
                    match block["type"].as_str().expect("block type") {
                        "tool_result" => messages.push(Message::ToolResult {
                            call_id: block["tool_use_id"].as_str().expect("id").to_string(),
                            content: block["content"].as_str().expect("content").to_string(),
                        }),
                        "text" => messages.push(Message::User(
                            block["text"].as_str().expect("text").to_string(),
                        )),
                        other => panic!("block {other}"),
                    }
                }
            }
            (role, _) => panic!("role {role}"),
        }
    }
    let tools = match family {
        CHAT => tool_specs(recorded, |tool| {
            let function = &tool["function"];
            (
                &function["name"],
                &function["description"],
                &function["parameters"],
            )
        }),
        MESSAGES => tool_specs(recorded, |tool| {
            (&tool["name"], &tool["description"], &tool["input_schema"])
        }),
        other => panic!("family {other}"),
    };
    let output = match recorded.get("response_format") {
        Some(format) => OutputSpec::JsonSchema {
            name: format["json_schema"]["name"]
                .as_str()
                .expect("name")
                .to_string(),
            schema: format["json_schema"]["schema"].clone(),
            strict: format["json_schema"]["strict"].as_bool().expect("strict"),
        },
        // The anthropic-messages format names no output: any valid name stands for it.
        None => match recorded.pointer("/output_config/format/schema") {
            Some(schema) => OutputSpec::JsonSchema {
                name: "output".to_string(),
                schema: schema.clone(),
                strict: true,
            },
            None => OutputSpec::Text,
        },
    };
    ModelRequest {
        system,
        messages,
        tools,
        max_output_tokens: recorded["max_tokens"].as_u64().expect("max_tokens") as u32,
        output,
        ..Default::default()
    }
}

/// The same for `openai-responses`: `instructions` is the system text, `input` a string or a list
/// of items, and a run of output items (reasoning, function calls, assistant messages) is one
/// assistant turn.
fn responses_request(recorded: &Value, previous_turns: &[Message]) -> ModelRequest {
    let system = recorded
        .get("instructions")
        .and_then(Value::as_str)
        .map(|text| vec![text.to_string()])
        .unwrap_or_default();
    let mut messages = Vec::new();
    let mut assistants = previous_turns.iter();
    let mut in_assistant_turn = false;
    let items = match &recorded["input"] {
        Value::String(text) => vec![serde_json::json!({"role": "user", "content": text})],
        Value::Array(items) => items.clone(),
        other => panic!("input {other}"),
    };
    for item in &items {
        let user = item["role"] == "user";
        let result = item["type"] == "function_call_output";
        if user || result {
            in_assistant_turn = false;
        }
        if user {
            messages.push(Message::User(
                item["content"].as_str().expect("content").to_string(),
            ));
        } else if result {
            messages.push(Message::ToolResult {
                call_id: item["call_id"].as_str().expect("call_id").to_string(),
                content: item["output"].as_str().expect("output").to_string(),
            });
        } else if !in_assistant_turn {
            in_assistant_turn = true;
            messages.push(assistants.next().expect("decoded turn").clone());
        }
    }
    ModelRequest {
        system,
        messages,
        tools: tool_specs(recorded, |tool| {
            (&tool["name"], &tool["description"], &tool["parameters"])
        }),
        max_output_tokens: recorded["max_output_tokens"]
            .as_u64()
            .expect("max_output_tokens") as u32,
        ..Default::default()
    }
}
