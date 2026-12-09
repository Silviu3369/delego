//! Fake tools for dispatcher, engine and recovery tests, and for development workers.
//!
//! Like every tool, a fake tool can only be called through [`Tool::invoke`] and
//! [`Tool::query`], which need the dispatcher's [`DispatchToken`]; the module's own tests call
//! the private `perform` and `lookup` directly.
//!
//! Faults, either injected in-process with `inject` or set across processes with failpoints
//! (`<tool id>.before_effect`, `<tool id>.after_effect`):
//!
//! | Where | `abort` | `error` | `drop` |
//! | --- | --- | --- | --- |
//! | before the effect | crash, no effect | `Definite`, no effect | `Ambiguous`, no effect |
//! | after the effect | crash, effect made | `Ambiguous`, effect made | `Ambiguous`, effect made |
//!
//! `Fault::Unavailable` (in-process only) answers `Transient`, with no effect.

use super::EffectLog;
use crate::tool::{
    BoxFuture, DispatchToken, QueryOutcome, Tool, ToolDescriptor, ToolFailure, ToolInvocation,
    ToolOutcome,
};
use delego_domain::SideEffectClass;
use delego_observability::failpoint::{self, Action};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The failpoint just before a fake tool makes its effect.
pub fn before_effect(tool_id: &str) -> String {
    format!("{tool_id}.before_effect")
}

/// The failpoint just after a fake tool made its effect, before it answers.
pub fn after_effect(tool_id: &str) -> String {
    format!("{tool_id}.after_effect")
}

/// A fault for the next call of one fake tool, injected in-process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A definite error; no effect.
    FailBeforeEffect,
    /// Busy: a transient error; no effect.
    Unavailable,
    /// The request is lost: no effect, but the caller cannot know that.
    LoseRequest,
    /// The effect is made, then the response is lost.
    LoseResponse,
}

#[derive(Debug)]
struct Core {
    id: &'static str,
    log: Arc<EffectLog>,
    faults: Mutex<VecDeque<Fault>>,
}

impl Core {
    fn new(id: &'static str, log: Arc<EffectLog>) -> Self {
        Core {
            id,
            log,
            faults: Mutex::new(VecDeque::new()),
        }
    }

    fn inject(&self, fault: Fault) {
        self.faults.lock().expect("faults lock").push_back(fault);
    }

    fn record(&self, key: &str) -> Result<(), ToolFailure> {
        self.log
            .record(self.id, key)
            .map_err(|error| ToolFailure::Definite(format!("effect not recorded: {error}")))
    }

    /// One call around `effect`, which makes the effect (or not) and returns the receipt.
    fn run(
        &self,
        effect: impl FnOnce() -> Result<Value, ToolFailure>,
    ) -> Result<ToolOutcome, ToolFailure> {
        let fault = self.faults.lock().expect("faults lock").pop_front();
        let before = failpoint::hit(&before_effect(self.id));
        if fault == Some(Fault::FailBeforeEffect) || before == Action::Error {
            return Err(ToolFailure::Definite(
                "injected failure before the effect".to_string(),
            ));
        }
        if fault == Some(Fault::Unavailable) {
            return Err(ToolFailure::Transient("busy".to_string()));
        }
        if fault == Some(Fault::LoseRequest) || before == Action::DropResponse {
            return Err(ToolFailure::Ambiguous("request lost".to_string()));
        }
        let receipt = effect()?;
        let after = failpoint::hit(&after_effect(self.id));
        if fault == Some(Fault::LoseResponse) || after != Action::Continue {
            return Err(ToolFailure::Ambiguous(
                "response lost after the effect".to_string(),
            ));
        }
        Ok(ToolOutcome::Done { receipt })
    }
}

/// The environment variable a test sets to play a newer build whose fake tools changed their
/// contract (M7 T7.8): their version, `1` otherwise. Core and the worker it starts read the same.
pub const FAKE_TOOL_VERSION_ENV: &str = "DELEGO_DEV_FAKE_TOOL_VERSION";

/// The fake tools' version: [`FAKE_TOOL_VERSION_ENV`] when it holds one to eight ASCII digits,
/// else `1`.
fn fake_version() -> String {
    std::env::var(FAKE_TOOL_VERSION_ENV)
        .ok()
        .filter(|version| {
            (1..=8).contains(&version.len()) && version.bytes().all(|byte| byte.is_ascii_digit())
        })
        .unwrap_or_else(|| "1".to_string())
}

/// A local, idempotent, not queryable tool; each fake overrides what differs.
fn descriptor(
    id: &str,
    operation: &str,
    description: &str,
    class: SideEffectClass,
    schema: Value,
) -> ToolDescriptor {
    ToolDescriptor {
        id: id.to_string(),
        version: fake_version(),
        operation: operation.to_string(),
        description: description.to_string(),
        class,
        egress: false,
        destination_argument: None,
        schema,
        idempotent: true,
        queryable: false,
        artifact_arguments: Vec::new(),
        artifact_path_argument: None,
    }
}

fn write_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"to": {"type": "string"}, "body": {"type": "string"}},
        "required": ["to", "body"],
        "additionalProperties": false
    })
}

fn string_arg<'a>(invocation: &ToolInvocation<'a>, name: &str) -> Result<&'a str, ToolFailure> {
    invocation
        .arguments
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolFailure::Definite(format!("missing string argument `{name}`")))
}

/// `fake.read` (R1): returns made-up content; every call is counted.
#[derive(Debug)]
pub struct FakeRead(Core);

impl FakeRead {
    pub const ID: &'static str = "fake.read";

    pub fn new(log: Arc<EffectLog>) -> Self {
        FakeRead(Core::new(Self::ID, log))
    }

    pub fn inject(&self, fault: Fault) {
        self.0.inject(fault);
    }

    pub(crate) fn perform(
        &self,
        invocation: ToolInvocation<'_>,
    ) -> Result<ToolOutcome, ToolFailure> {
        let path = string_arg(&invocation, "path")?;
        self.0.run(|| {
            self.0.record(invocation.idempotency_key)?;
            Ok(json!({ "content": format!("contents of {path}") }))
        })
    }
}

impl Tool for FakeRead {
    fn descriptor(&self) -> ToolDescriptor {
        let schema = json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"],
            "additionalProperties": false
        });
        ToolDescriptor {
            destination_argument: Some("path".to_string()),
            ..descriptor(
                Self::ID,
                "read",
                "Reads a file of a development build's fake store by its path and answers its \
                 contents. It exists only to test Delego.",
                SideEffectClass::R1,
                schema,
            )
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move { self.perform(invocation) })
    }
}

/// `fake.write_idempotent` (R3): a second call with the same idempotency key makes no second
/// effect and returns the first receipt.
#[derive(Debug)]
pub struct FakeWriteIdempotent(Core);

impl FakeWriteIdempotent {
    pub const ID: &'static str = "fake.write_idempotent";

    pub fn new(log: Arc<EffectLog>) -> Self {
        FakeWriteIdempotent(Core::new(Self::ID, log))
    }

    pub fn inject(&self, fault: Fault) {
        self.0.inject(fault);
    }

    pub(crate) fn perform(
        &self,
        invocation: ToolInvocation<'_>,
    ) -> Result<ToolOutcome, ToolFailure> {
        let to = string_arg(&invocation, "to")?;
        string_arg(&invocation, "body")?;
        let key = invocation.idempotency_key;
        self.0.run(|| {
            if self.0.log.count(Self::ID, key) == 0 {
                self.0.record(key)?;
            }
            Ok(json!({ "tool": Self::ID, "key": key, "to": to }))
        })
    }
}

impl Tool for FakeWriteIdempotent {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            egress: true,
            destination_argument: Some("to".to_string()),
            ..descriptor(
                Self::ID,
                "write",
                "Sends a message with `body` to the address `to` through a development build's \
                 fake service; a repeated call makes no second message. It exists only to test \
                 Delego.",
                SideEffectClass::R3,
                write_schema(),
            )
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move { self.perform(invocation) })
    }
}

/// `fake.write_nonidempotent` (R3): every call makes an effect. It can say, by idempotency key,
/// whether a call took effect (`fake.write_query`), which reconciliation uses.
#[derive(Debug)]
pub struct FakeWriteNonIdempotent(Core);

impl FakeWriteNonIdempotent {
    pub const ID: &'static str = "fake.write_nonidempotent";

    pub fn new(log: Arc<EffectLog>) -> Self {
        FakeWriteNonIdempotent(Core::new(Self::ID, log))
    }

    pub fn inject(&self, fault: Fault) {
        self.0.inject(fault);
    }

    pub(crate) fn perform(
        &self,
        invocation: ToolInvocation<'_>,
    ) -> Result<ToolOutcome, ToolFailure> {
        string_arg(&invocation, "to")?;
        string_arg(&invocation, "body")?;
        let key = invocation.idempotency_key;
        self.0.run(|| {
            self.0.record(key)?;
            let effects = self.0.log.count(Self::ID, key);
            Ok(json!({ "tool": Self::ID, "key": key, "effect": effects }))
        })
    }

    /// Reads the durable effect log, so it answers correctly after a crash.
    pub(crate) fn lookup(&self, key: &str) -> QueryOutcome {
        match self.0.log.count(Self::ID, key) {
            0 => QueryOutcome::DidNotHappen,
            effects => QueryOutcome::Happened {
                receipt: json!({ "tool": Self::ID, "key": key, "effect": effects }),
            },
        }
    }
}

impl Tool for FakeWriteNonIdempotent {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            egress: true,
            destination_argument: Some("to".to_string()),
            idempotent: false,
            queryable: true,
            ..descriptor(
                Self::ID,
                "write",
                "Sends a message with `body` to the address `to` through a development build's \
                 fake service, with no protection against a repeated call. It exists only to \
                 test Delego.",
                SideEffectClass::R3,
                write_schema(),
            )
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move { self.perform(invocation) })
    }

    fn query<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, QueryOutcome> {
        Box::pin(async move { self.lookup(invocation.idempotency_key) })
    }
}

/// `fake.slow` (R1): sleeps `ms` milliseconds, then counts the call. Dropping the future while
/// it sleeps (cancellation, timeout) leaves no effect.
#[derive(Debug)]
pub struct FakeSlow(Core);

impl FakeSlow {
    pub const ID: &'static str = "fake.slow";

    pub fn new(log: Arc<EffectLog>) -> Self {
        FakeSlow(Core::new(Self::ID, log))
    }

    pub fn inject(&self, fault: Fault) {
        self.0.inject(fault);
    }

    pub(crate) async fn perform(
        &self,
        invocation: ToolInvocation<'_>,
    ) -> Result<ToolOutcome, ToolFailure> {
        let ms = invocation
            .arguments
            .get("ms")
            .and_then(Value::as_u64)
            .ok_or_else(|| ToolFailure::Definite("missing integer argument `ms`".to_string()))?;
        tokio::time::sleep(Duration::from_millis(ms)).await;
        self.0.run(|| {
            self.0.record(invocation.idempotency_key)?;
            Ok(json!({ "slept_ms": ms }))
        })
    }
}

impl Tool for FakeSlow {
    fn descriptor(&self) -> ToolDescriptor {
        let schema = json!({
            "type": "object",
            "properties": {"ms": {"type": "integer", "minimum": 0}},
            "required": ["ms"],
            "additionalProperties": false
        });
        descriptor(
            Self::ID,
            "sleep",
            "Waits `ms` milliseconds, then answers how long it waited. It exists only to test \
             Delego.",
            SideEffectClass::R1,
            schema,
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(self.perform(invocation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn failpoint_spec(entries: &[(&str, &str)]) -> String {
        entries
            .iter()
            .map(|(point, action)| format!("{point}={action}"))
            .collect::<Vec<_>>()
            .join(",")
    }
    use std::time::Instant;

    fn log(name: &str) -> Arc<EffectLog> {
        let dir = std::env::temp_dir().join("delego-testkit");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("{name}-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Arc::new(EffectLog::new(path))
    }

    fn call<'a>(arguments: &'a Value, key: &'a str) -> ToolInvocation<'a> {
        ToolInvocation {
            run: crate::ToolRun {
                run: delego_domain::RunId::new(&mut delego_domain::SystemIds),
                workspace: delego_domain::WorkspaceId::new(&mut delego_domain::SystemIds),
                data_class: delego_domain::DataClass::Internal,
                tainted: false,
            },
            arguments,
            idempotency_key: key,
            connection: None,
            credential: None,
            destination: None,
            artifacts: &[],
        }
    }

    fn write_args() -> Value {
        json!({"to": "ops@example.test", "body": "hi"})
    }

    #[test]
    fn descriptors_state_class_and_recovery_options() {
        let log = log("descriptors");
        let table: Vec<(String, SideEffectClass, bool, bool, bool, Option<String>)> = [
            FakeRead::new(log.clone()).descriptor(),
            FakeWriteIdempotent::new(log.clone()).descriptor(),
            FakeWriteNonIdempotent::new(log.clone()).descriptor(),
            FakeSlow::new(log).descriptor(),
        ]
        .into_iter()
        .map(|d| {
            (
                d.id,
                d.class,
                d.idempotent,
                d.queryable,
                d.egress,
                d.destination_argument,
            )
        })
        .collect();
        use SideEffectClass::{R1, R3};
        assert_eq!(
            table,
            [
                (
                    "fake.read".to_string(),
                    R1,
                    true,
                    false,
                    false,
                    Some("path".to_string())
                ),
                (
                    "fake.write_idempotent".to_string(),
                    R3,
                    true,
                    false,
                    true,
                    Some("to".to_string())
                ),
                (
                    "fake.write_nonidempotent".to_string(),
                    R3,
                    false,
                    true,
                    true,
                    Some("to".to_string())
                ),
                ("fake.slow".to_string(), R1, true, false, false, None),
            ]
        );
    }

    #[test]
    fn read_counts_every_call_and_needs_a_path() {
        let log = log("read");
        let tool = FakeRead::new(log.clone());
        let args = json!({"path": "a.txt"});
        assert_eq!(
            tool.perform(call(&args, "k")),
            Ok(ToolOutcome::Done {
                receipt: json!({"content": "contents of a.txt"})
            })
        );
        tool.perform(call(&args, "k")).expect("second read");
        assert_eq!(log.count(FakeRead::ID, "k"), 2);
        assert!(matches!(
            tool.perform(call(&json!({}), "k")),
            Err(ToolFailure::Definite(_))
        ));
        assert_eq!(
            log.count(FakeRead::ID, "k"),
            2,
            "a rejected call makes no effect"
        );
    }

    #[test]
    fn idempotent_write_makes_one_effect_per_key() {
        let log = log("idempotent");
        let tool = FakeWriteIdempotent::new(log.clone());
        let args = write_args();
        let first = tool.perform(call(&args, "k1")).expect("first");
        let again = tool.perform(call(&args, "k1")).expect("again");
        assert_eq!(first, again, "the same receipt");
        assert_eq!(log.count(FakeWriteIdempotent::ID, "k1"), 1);
        tool.perform(call(&args, "k2")).expect("other key");
        assert_eq!(log.count(FakeWriteIdempotent::ID, "k2"), 1);
        assert_eq!(
            FakeWriteIdempotent::new(log.clone())
                .perform(call(&args, "k1"))
                .expect("new instance"),
            first,
            "deduplication survives a restart: it reads the durable log"
        );
        assert_eq!(log.count(FakeWriteIdempotent::ID, "k1"), 1);
    }

    #[test]
    fn nonidempotent_write_repeats_and_can_be_queried() {
        let log = log("nonidempotent");
        let tool = FakeWriteNonIdempotent::new(log.clone());
        let args = write_args();
        assert_eq!(tool.lookup("k"), QueryOutcome::DidNotHappen);
        tool.perform(call(&args, "k")).expect("first");
        tool.perform(call(&args, "k")).expect("second");
        assert_eq!(
            log.count(FakeWriteNonIdempotent::ID, "k"),
            2,
            "no deduplication"
        );
        assert!(matches!(tool.lookup("k"), QueryOutcome::Happened { .. }));
        assert_eq!(tool.lookup("other"), QueryOutcome::DidNotHappen);
    }

    #[test]
    fn injected_faults_apply_to_the_next_call_only() {
        let log = log("faults");
        let tool = FakeWriteNonIdempotent::new(log.clone());
        let args = write_args();
        let id = FakeWriteNonIdempotent::ID;

        tool.inject(Fault::FailBeforeEffect);
        assert!(matches!(
            tool.perform(call(&args, "a")),
            Err(ToolFailure::Definite(_))
        ));
        assert_eq!(log.count(id, "a"), 0);

        tool.inject(Fault::Unavailable);
        assert!(matches!(
            tool.perform(call(&args, "u")),
            Err(ToolFailure::Transient(_))
        ));
        assert_eq!(log.count(id, "u"), 0);

        tool.inject(Fault::LoseRequest);
        assert!(matches!(
            tool.perform(call(&args, "b")),
            Err(ToolFailure::Ambiguous(_))
        ));
        assert_eq!(log.count(id, "b"), 0, "lost request: no effect");

        tool.inject(Fault::LoseResponse);
        assert!(matches!(
            tool.perform(call(&args, "c")),
            Err(ToolFailure::Ambiguous(_))
        ));
        assert_eq!(log.count(id, "c"), 1, "lost response: the effect was made");
        assert!(matches!(tool.lookup("c"), QueryOutcome::Happened { .. }));

        assert!(tool.perform(call(&args, "d")).is_ok(), "faults are used up");
    }

    #[tokio::test]
    async fn slow_tool_cancelled_while_sleeping_makes_no_effect() {
        let log = log("slow");
        let tool = FakeSlow::new(log.clone());
        let long = json!({"ms": 10_000});
        let started = Instant::now();
        let cancelled =
            tokio::time::timeout(Duration::from_millis(20), tool.perform(call(&long, "k"))).await;
        assert!(cancelled.is_err(), "timed out");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(log.count(FakeSlow::ID, "k"), 0);

        let short = json!({"ms": 1});
        tool.perform(call(&short, "k")).await.expect("short sleep");
        assert_eq!(log.count(FakeSlow::ID, "k"), 1);
    }

    // --- Crash tests: this test binary runs itself as a child process. ---

    const CHILD_LOG: &str = "DELEGO_TESTKIT_CHILD_LOG";
    const CHILD_KEY: &str = "DELEGO_TESTKIT_CHILD_KEY";

    /// Does nothing unless started by `run_child`. Then it makes one non-idempotent write and
    /// prints the outcome; a failpoint set by the parent may abort it first.
    #[test]
    fn child_process() {
        let (Ok(path), Ok(key)) = (std::env::var(CHILD_LOG), std::env::var(CHILD_KEY)) else {
            return;
        };
        let tool = FakeWriteNonIdempotent::new(Arc::new(EffectLog::new(path)));
        let args = write_args();
        println!("outcome: {:?}", tool.perform(call(&args, &key)));
    }

    /// Runs `child_process` with `failpoints`; returns whether it exited normally and its output.
    fn run_child(log: &EffectLog, key: &str, failpoints: &str) -> (bool, String) {
        run_child_with_state(log, key, failpoints, None)
    }

    fn run_child_with_state(
        log: &EffectLog,
        key: &str,
        failpoints: &str,
        state: Option<&std::path::Path>,
    ) -> (bool, String) {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        if let Some(state) = state {
            command.env(failpoint::STATE_ENV, state);
        }
        let mut child = command
            .args([
                "dev_fakes::tools::tests::child_process",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_LOG, log.path())
            .env(CHILD_KEY, key)
            .env(failpoint::ENV, failpoints)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn child");
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait().expect("wait") {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                panic!("child did not exit within 60 s");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut output = String::new();
        std::io::Read::read_to_string(&mut child.stdout.take().expect("stdout"), &mut output)
            .expect("read output");
        (status.success(), output)
    }

    #[test]
    fn abort_once_crashes_only_the_first_process_that_gets_there() {
        let log = log("abort-once");
        let state = std::env::temp_dir().join(format!("delego-abort-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).expect("state dir");
        let point = after_effect(FakeWriteNonIdempotent::ID);
        let spec = failpoint_spec(&[(&point, "abort-once")]);
        let (first, _) = run_child_with_state(&log, "k", &spec, Some(&state));
        assert!(!first, "the first process aborts");
        assert!(state.join(format!("{point}.hit")).exists());
        let (second, output) = run_child_with_state(&log, "k", &spec, Some(&state));
        assert!(second, "the restarted process passes: {output}");
        assert!(output.contains("outcome: Ok(Done"), "{output}");
        assert_eq!(
            log.count(FakeWriteNonIdempotent::ID, "k"),
            2,
            "one effect per process"
        );
        let (without_state, _) = run_child_with_state(&log, "k2", &spec, None);
        assert!(
            without_state,
            "without a state directory abort-once does nothing"
        );
    }

    #[test]
    fn crash_before_the_effect_leaves_no_effect() {
        let log = log("crash-before");
        let point = before_effect(FakeWriteNonIdempotent::ID);
        let (exited, output) = run_child(&log, "k", &failpoint_spec(&[(&point, "abort")]));
        assert!(!exited, "the child aborted");
        assert!(!output.contains("outcome:"), "{output}");
        assert_eq!(log.total(), 0);
        let after_restart = FakeWriteNonIdempotent::new(log.clone());
        assert_eq!(after_restart.lookup("k"), QueryOutcome::DidNotHappen);
    }

    #[test]
    fn crash_after_the_effect_is_visible_after_restart() {
        let log = log("crash-after");
        let point = after_effect(FakeWriteNonIdempotent::ID);
        let (exited, output) = run_child(&log, "k", &failpoint_spec(&[(&point, "abort")]));
        assert!(!exited, "the child aborted");
        assert!(!output.contains("outcome:"), "{output}");
        assert_eq!(log.count(FakeWriteNonIdempotent::ID, "k"), 1);
        let after_restart = FakeWriteNonIdempotent::new(log.clone());
        assert!(matches!(
            after_restart.lookup("k"),
            QueryOutcome::Happened { .. }
        ));
    }

    #[test]
    fn failpoints_from_the_environment_return_errors_and_lose_responses() {
        let before = before_effect(FakeWriteNonIdempotent::ID);
        let after = after_effect(FakeWriteNonIdempotent::ID);
        for (point, action, expected, effects) in [
            (&before, "error", "outcome: Err(Definite(", 0),
            (&before, "drop", "outcome: Err(Ambiguous(", 0),
            (&after, "drop", "outcome: Err(Ambiguous(", 1),
            (&after, "error", "outcome: Err(Ambiguous(", 1),
            (&after, "unknown-action", "outcome: Ok(Done", 1),
        ] {
            let log = log(&format!("env-{action}-{}", point.len()));
            let (exited, output) = run_child(&log, "k", &failpoint_spec(&[(point, action)]));
            assert!(exited, "{point}={action}: {output}");
            assert!(output.contains(expected), "{point}={action}: {output}");
            assert_eq!(log.total(), effects, "{point}={action}");
        }
    }
}
