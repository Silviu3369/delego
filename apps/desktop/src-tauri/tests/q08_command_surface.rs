//! Gate Q8, the command surface (M3 T3.2): a simulated compromised frontend.
//!
//! Every request goes through Tauri's own IPC handling (the mock runtime, the app's real
//! capability file and ACL), into the real shell commands, over the real pipe client, to a fake
//! Core in this process that records everything that reaches the pipe.
//!
//! What it shows: commands that do not exist, plugins (none is enabled), Tauri's core commands
//! and every call from a remote origin or another window are rejected; every shell command
//! rejects hostile input before anything reaches Core; a well-formed call reaches Core as
//! exactly one message of its kind; and only an answer of the expected kind reaches the WebView.
//! That Core itself rejects well-formed but invalid calls is shown against a real Core in
//! `apps/engine/tests/link.rs`.
#![cfg(windows)]

use delego_client::CoreLink;
use delego_client::wire::{read_envelope, reply, write_envelope};
use delego_protocol::{Envelope, ErrorBody, ErrorCode, HealthStatus, Message};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
use tauri::webview::InvokeRequest;
use tauri::{App, WebviewWindow, WebviewWindowBuilder};

const LOCAL: &str = "http://tauri.localhost";

/// What the fake Core answers to every request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// `not_found`, as Core answers an id it does not know.
    NotFound,
    /// `health.status`, whatever was asked.
    Health,
}

/// A pipe server in this process, at the name written in its data directory, that records
/// every envelope it receives.
struct FakeCore {
    dir: PathBuf,
    received: Arc<Mutex<Vec<Envelope>>>,
    answer: Arc<Mutex<Answer>>,
}

impl FakeCore {
    fn start(name: &str) -> FakeCore {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("q08")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).expect("run dir");
        let pipe = format!(r"\\.\pipe\delego-q08-test-{name}-{}", std::process::id());
        std::fs::write(dir.join("run").join("pipe-name"), &pipe).expect("pipe name");
        let received = Arc::new(Mutex::new(Vec::new()));
        let answer = Arc::new(Mutex::new(Answer::NotFound));
        let (ready, listening) = std::sync::mpsc::channel();
        let (log, mode) = (received.clone(), answer.clone());
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime");
            runtime.block_on(async move {
                let mut server = delego_win::create_pipe_server(&pipe, true).expect("serve");
                ready.send(()).expect("ready");
                loop {
                    if server.connect().await.is_err() {
                        return;
                    }
                    let mut connected = server;
                    server = delego_win::create_pipe_server(&pipe, false).expect("next");
                    let (log, mode) = (log.clone(), mode.clone());
                    tokio::spawn(async move {
                        while let Ok(Some(envelope)) = read_envelope(&mut connected).await {
                            log.lock().expect("log").push(envelope.clone());
                            let message = match *mode.lock().expect("mode") {
                                Answer::NotFound => Message::Error(ErrorBody {
                                    code: ErrorCode::NotFound,
                                    message: "the fake Core knows nothing".to_string(),
                                }),
                                Answer::Health => Message::HealthStatus(HealthStatus {
                                    version: "fake".to_string(),
                                }),
                            };
                            if write_envelope(&mut connected, &reply(&envelope, message))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    });
                }
            });
        });
        listening.recv().expect("the fake Core listens");
        FakeCore {
            dir,
            received,
            answer,
        }
    }

    fn answer_with(&self, answer: Answer) {
        *self.answer.lock().expect("mode") = answer;
    }

    fn received(&self) -> Vec<Envelope> {
        self.received.lock().expect("log").clone()
    }
}

/// The app with the mock runtime, linked to `core`. The link expects this test binary as the
/// server, which the fake Core is; it never starts anything, because the fake always listens.
fn app(core: &FakeCore) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    let link = Arc::new(CoreLink::new(
        core.dir.clone(),
        std::env::current_exe().expect("exe"),
    ));
    let app = delego_desktop::build(mock_builder(), link.clone()).expect("the app builds");
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("main window");
    (app, main, link)
}

fn invoke(
    webview: &WebviewWindow<MockRuntime>,
    command: &str,
    body: Value,
    url: &str,
) -> Result<Value, Value> {
    // `run_watch` also takes the channel its events go to, as `@tauri-apps/api` sends it.
    let mut body = body;
    if command == "run_watch"
        && let Some(object) = body.as_object_mut()
        && !object.contains_key("events")
    {
        object.insert("events".to_string(), json!("__CHANNEL__:1"));
    }
    get_ipc_response(
        webview,
        InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().expect("url"),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map(|body| body.deserialize::<Value>().expect("a JSON answer"))
}

/// The request was refused by Tauri's ACL itself, not by the command it named: every ACL
/// refusal says "not allowed" (debug builds explain why, release builds say "not allowed by
/// ACL"), which no command's own error does.
fn assert_refused_by_acl(answer: Result<Value, Value>, what: &str) {
    let error = answer.expect_err(what);
    let text = error.as_str().unwrap_or_default();
    assert!(
        text.contains("not allowed"),
        "{what}: refused, but not by the ACL: {error}"
    );
}

/// Well-formed arguments for each shell command, and the kind of the message it sends.
fn valid(command: &str) -> (Value, &'static str) {
    let run = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001";
    match command {
        "health" => (json!({}), "health.get"),
        "task_submit" => (
            json!({"goal": "Write the Q3 evidence report.\nCite every claim.", "config": {"skill": "delego/evidence-report"}}),
            "task.submit",
        ),
        "run_get" => (json!({"run_id": run}), "run.get"),
        "run_cancel" => (json!({"run_id": run}), "run.cancel"),
        "run_check" => (json!({"run_id": run}), "run.check"),
        "run_list" => (json!({}), "run.list"),
        "run_watch" => (json!({"run_id": run, "after_gseq": 0}), "run.watch"),
        "approval_list" => (json!({}), "approval.list"),
        "events_verify" => (json!({"stream": run}), "events.verify"),
        "provider_list" => (json!({}), "provider.list"),
        "provider_add" => (
            json!({"provider_id": "local", "protocol": "family-x", "base_url": "http://127.0.0.1:8080/v1", "auth": "bearer", "credential_ref": "delego/provider/local", "locality": "LOCAL"}),
            "provider.add",
        ),
        "provider_set_enabled" => (
            json!({"provider_id": "local", "enabled": false}),
            "provider.set_enabled",
        ),
        "provider_models" => (json!({"provider_id": "local"}), "provider.models"),
        "provider_test" => (
            json!({"provider_id": "local", "model_id": "model-a"}),
            "provider.test",
        ),
        "model_enable" => (
            json!({"provider_id": "local", "model_id": "model-a"}),
            "model.enable",
        ),
        "model_qualify" => (
            json!({"provider_id": "local", "model_id": "model-a", "runs": 2, "pause_ms": 100}),
            "model.qualify",
        ),
        "skill_list" => (json!({}), "skill.list"),
        "skill_enable" => (json!({"digest": "sha256:0123456789abcdef"}), "skill.enable"),
        "data_policy_get" => (json!({}), "data_policy.get"),
        "data_policy_set" => (
            json!({"data_class": "INTERNAL", "localities": ["LOCAL", "LAN"]}),
            "data_policy.set",
        ),
        other => panic!("no valid arguments written for `{other}`: add them here"),
    }
}

/// The same value of another JSON type.
fn wrong_type(value: &Value) -> Value {
    match value {
        Value::String(_) => json!(7),
        Value::Number(_) => json!("7"),
        Value::Bool(_) => json!("yes"),
        Value::Array(_) => json!({"not": "a list"}),
        Value::Object(_) => json!("not an object"),
        Value::Null => json!([]),
    }
}

/// Hostile variants of a command's well-formed arguments; each must be rejected.
fn hostile(args: &Value) -> Vec<(String, Value)> {
    let mut cases = vec![
        ("no arguments".to_string(), json!({})),
        ("null".to_string(), json!({"args": null})),
        ("a string".to_string(), json!({"args": "health"})),
        ("a number".to_string(), json!({"args": 42})),
        ("a list".to_string(), json!({"args": [args.clone()]})),
    ];
    let fields = args.as_object().expect("arguments are an object");
    let mut extra = fields.clone();
    extra.insert("also".to_string(), json!("this"));
    cases.push(("an unknown field".to_string(), json!({ "args": extra })));
    let mut huge = fields.clone();
    huge.insert(
        "padding_that_no_command_has".to_string(),
        json!("x".repeat(300_000)),
    );
    cases.push(("300 KB of arguments".to_string(), json!({ "args": huge })));
    for (name, value) in fields {
        let mut changed = fields.clone();
        changed.insert(name.clone(), wrong_type(value));
        cases.push((
            format!("{name} of the wrong type"),
            json!({ "args": changed }),
        ));
        if value.is_number() {
            for bad in [json!(-1), json!(1.5)] {
                let mut changed = fields.clone();
                changed.insert(name.clone(), bad.clone());
                cases.push((format!("{name} = {bad}"), json!({ "args": changed })));
            }
        }
        if value.is_object() {
            let mut changed = fields.clone();
            changed.insert(name.clone(), json!({"padding": "z".repeat(300_000)}));
            cases.push((format!("{name} holding 300 KB"), json!({ "args": changed })));
        }
        if value.is_array() {
            for (label, bad) in [
                ("with NUL", json!(["LOCAL", "a\u{0}b"])),
                ("of 1000 items", json!(vec!["LOCAL"; 1000])),
            ] {
                let mut changed = fields.clone();
                changed.insert(name.clone(), bad);
                cases.push((format!("{name} {label}"), json!({ "args": changed })));
            }
        }
        if value.is_string() {
            for (label, bad) in [
                ("empty", String::new()),
                ("with NUL", "a\u{0}b".to_string()),
                ("with an escape sequence", "a\u{1b}[2Jb".to_string()),
                ("with a C1 control", "a\u{85}b".to_string()),
                ("200 KB long", "y".repeat(200_000)),
            ] {
                let mut changed = fields.clone();
                changed.insert(name.clone(), json!(bad));
                cases.push((format!("{name} {label}"), json!({ "args": changed })));
            }
        }
    }
    cases
}

#[test]
fn q08_the_capability_grants_exactly_the_shell_commands_and_nothing_else() {
    assert_eq!(
        delego_desktop::COMMANDS,
        delego_client::shell::COMMANDS,
        "the shell registers exactly the commands of the surface"
    );
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let files: Vec<String> = std::fs::read_dir(&dir)
        .expect("capabilities")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(files, ["default.json"], "one capability file, no other");
    let capability: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("default.json")).expect("read"))
            .expect("JSON");
    assert_eq!(capability["windows"], json!(["main"]));
    assert!(capability.get("webviews").is_none(), "{capability}");
    assert!(
        capability.get("remote").is_none(),
        "no remote origin: {capability}"
    );
    let mut granted: Vec<String> = capability["permissions"]
        .as_array()
        .expect("permissions")
        .iter()
        .map(|p| p.as_str().expect("a plain permission").to_string())
        .collect();
    granted.sort();
    let mut expected: Vec<String> = delego_desktop::COMMANDS
        .iter()
        .map(|command| format!("allow-{}", command.replace('_', "-")))
        .collect();
    expected.sort();
    assert_eq!(granted, expected);
}

#[test]
fn q08_unknown_commands_plugins_core_commands_remote_origins_and_other_windows_are_rejected() {
    let core = FakeCore::start("acl");
    let (app, main, link) = app(&core);
    let denied = [
        "does_not_exist",
        "approval_decide",
        "document_add",
        "skill_import",
        "plugin:fs|read_file",
        "plugin:fs|write_file",
        "plugin:shell|execute",
        "plugin:shell|open",
        "plugin:opener|open_url",
        "plugin:opener|open_path",
        "plugin:http|fetch",
        "plugin:dialog|open",
        "plugin:event|listen",
        "plugin:event|emit",
        "plugin:window|close",
        "plugin:window|set_title",
        "plugin:webview|create_webview_window",
        "plugin:path|resolve_directory",
        "plugin:app|version",
        "plugin:resources|close",
        "plugin:menu|new",
        "plugin:image|new",
    ];
    for command in denied {
        let answer = invoke(&main, command, json!({"args": {}}), LOCAL);
        assert_refused_by_acl(answer, command);
    }
    for command in delego_desktop::COMMANDS {
        let (args, _) = valid(command);
        for url in ["https://evil.example/", "http://localhost:9999/"] {
            let answer = invoke(&main, command, json!({ "args": args }), url);
            assert_refused_by_acl(answer, &format!("{command} from {url}"));
        }
    }
    let other = WebviewWindowBuilder::new(&app, "other", Default::default())
        .build()
        .expect("another window");
    for command in delego_desktop::COMMANDS {
        let (args, _) = valid(command);
        let answer = invoke(&other, command, json!({ "args": args }), LOCAL);
        assert_refused_by_acl(answer, &format!("{command} from another window"));
    }
    assert!(core.received().is_empty(), "something reached Core");
    let started = tauri::async_runtime::block_on(link.started_core());
    assert_eq!(started, None, "the link started nothing");
}

#[test]
fn q08_every_command_rejects_hostile_input_before_it_reaches_core() {
    let core = FakeCore::start("hostile");
    let (_app, main, _link) = app(&core);
    let mut tried = 0;
    for command in delego_desktop::COMMANDS {
        let (args, _) = valid(command);
        let mut cases = hostile(&args);
        if *command == "run_watch" {
            for channel in [json!("not a channel"), json!(7), json!("__CHANNEL__:x")] {
                cases.push((
                    format!("events = {channel}"),
                    json!({"args": args, "events": channel}),
                ));
            }
        }
        for (case, body) in cases {
            let answer = invoke(&main, command, body, LOCAL);
            assert!(answer.is_err(), "{command}, {case}: accepted {answer:?}");
            tried += 1;
        }
    }
    assert!(tried > 200, "{tried} hostile calls");
    let received = core.received();
    assert!(
        received.is_empty(),
        "hostile input reached Core: {:?}",
        received
            .iter()
            .map(|e| e.message.kind())
            .collect::<Vec<_>>()
    );
}

#[test]
fn q08_a_well_formed_call_reaches_core_as_exactly_one_message_of_its_kind() {
    let core = FakeCore::start("forwarded");
    let (_app, main, _link) = app(&core);
    for command in delego_desktop::COMMANDS {
        let (args, kind) = valid(command);
        let before = core.received().len();
        let answer = invoke(&main, command, json!({ "args": args }), LOCAL);
        // The fake Core knows nothing: its typed error reaches the WebView as a rejection.
        let rejection = answer.expect_err("the fake answers not_found");
        assert_eq!(rejection["code"], "not_found", "{command}: {rejection}");
        let received = core.received();
        assert_eq!(received.len(), before + 1, "{command}: one message");
        let message = &received[before].message;
        assert_eq!(message.kind(), kind, "{command}");
        let body = message.body().expect("body");
        for (field, value) in args.as_object().expect("object") {
            assert_eq!(&body[field], value, "{command}: {field} arrives unchanged");
        }
    }
}

#[test]
fn q08_only_an_answer_of_the_expected_kind_reaches_the_webview() {
    let core = FakeCore::start("answers");
    let (_app, main, _link) = app(&core);
    core.answer_with(Answer::Health);
    let health = invoke(&main, "health", json!({"args": {}}), LOCAL).expect("health");
    assert_eq!(
        health,
        json!({"kind": "health.status", "body": {"version": "fake"}})
    );
    for command in delego_desktop::COMMANDS
        .iter()
        .filter(|command| **command != "health")
    {
        let (args, _) = valid(command);
        let answer = invoke(&main, command, json!({ "args": args }), LOCAL);
        let rejection = answer.expect_err("health.status answers nothing else");
        assert_eq!(
            rejection["code"], "unexpected_answer",
            "{command}: {rejection}"
        );
    }
}
