//! The run engine (M1 T1.8) with the scripted model and the fake tools: the happy path,
//! waiting states, budgets, cancellation (Q11), completion checks (Q10) and resuming. Since
//! M2 T2.4 also with the HTTP gateway and the fake provider replaying a recording.

use delego_domain::{
    Clock, ConnectionId, EventId, RunId, RunStatus, SideEffectClass, SystemIds, Timestamp,
    WaitingReason, WorkspaceId,
};
use delego_ledger::{self as ledger, StreamId, verify_chain};
use delego_models::adapters::{AdapterOptions, adapter_for};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use delego_models::fake_provider::{FakeProvider, FakeReply, retarget_tool_call};
use delego_models::gateway::{Auth, CredentialRef, Endpoint, HttpGateway};
use delego_models::{
    EgressRecord, FinishReason, Message, ModelError, ModelGateway, ModelRequest, StateSealer,
    StreamEvent, Usage,
};
use delego_policy::ApprovalDecision;
use delego_runtime::{
    ASK_USER, Acceptance, Budgets, ConnectionConfig, Drive, Engine, EngineError, MemoryPin,
    RunConfig, RunSpec, SkillPin, answer_approval, start_run,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use delego_testkit::{
    EffectLog, FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent, Fault,
    MemoryCredentials, MovableSealer, Reply, ScriptedModel, TestSealer, scripts,
};
use delego_tools::{
    BoxFuture, DispatchToken, Dispatcher, Limits, Registry, Tool, ToolDescriptor, ToolFailure,
    ToolInvocation, ToolOutcome,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const START: i64 = 1_793_500_000_000;
const CREDENTIAL: &str = "delego/connection/test";
const WRITE: &str = r#"{"to":"ops@example.test","body":"Q3 report"}"#;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.load(Ordering::SeqCst))
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// R1, local: the user asks to cancel the run while this tool runs; it still completes.
struct CancelDuringCall {
    database: Arc<Database>,
    run: Mutex<Option<RunId>>,
}

impl Tool for CancelDuringCall {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.cancel_during_call".to_string(),
            version: "1".to_string(),
            operation: "work".to_string(),
            description:
                "Works while the person asks to cancel the run, then completes; a test tool."
                    .to_string(),
            class: SideEffectClass::R1,
            egress: false,
            destination_argument: None,
            schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            idempotent: true,
            queryable: false,
            artifact_arguments: Vec::new(),
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        _invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            let run = self.run.lock().expect("run").expect("run set");
            ledger::request_cancel(
                &self.database,
                run,
                event(),
                Timestamp::from_unix_millis(START),
            )
            .expect("cancel");
            Ok(ToolOutcome::Done {
                receipt: json!({"worked": true}),
            })
        })
    }
}

/// How long a "long" call takes on the test clock: 50 s, longer than the 30 s lease, in five
/// steps with a real pause after each, so the engine's lease renewal can run in between.
const LONG_CALL_STEPS: i64 = 5;
const LONG_CALL_STEP_MS: i64 = 10_000;

async fn take_long(clock: &TestClock) {
    for _ in 0..LONG_CALL_STEPS {
        clock.0.fetch_add(LONG_CALL_STEP_MS, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

/// R1, local: a call that takes longer than the lease (external audit F1).
struct LongCall {
    clock: Arc<TestClock>,
}

impl Tool for LongCall {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.long_call".to_string(),
            version: "1".to_string(),
            operation: "work".to_string(),
            description: "Works for longer than the worker's lease on the run; a test tool."
                .to_string(),
            class: SideEffectClass::R1,
            egress: false,
            destination_argument: None,
            schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            idempotent: true,
            queryable: false,
            artifact_arguments: Vec::new(),
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        _invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            take_long(&self.clock).await;
            Ok(ToolOutcome::Done {
                receipt: json!({"worked": "long"}),
            })
        })
    }
}

/// A provider whose first call takes longer than the lease (external audit F1). With
/// `taken`, another worker claims the run during that call, after the lease expired.
struct LongFirstCall {
    inner: ScriptedModel,
    clock: OnceLock<Arc<TestClock>>,
    taken: Option<(Arc<Database>, RunId)>,
    calls: AtomicUsize,
}

impl ModelGateway for LongFirstCall {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        let first = self.calls.fetch_add(1, Ordering::SeqCst) == 0;
        let clock = self.clock.get().expect("clock set").clone();
        let taken = self.taken.clone();
        let reply = self.inner.call(request);
        async move {
            if first {
                match taken {
                    None => take_long(&clock).await,
                    Some((database, run)) => {
                        // The lease expires with no chance to renew it, and worker-b claims
                        // the run; then the engine's renewal runs and finds it lost.
                        clock.0.fetch_add(31_000, Ordering::SeqCst);
                        let claimed =
                            ledger::claim(&database, run, "worker-b", clock.now(), 30_000, event())
                                .expect("claim");
                        assert!(claimed.is_some(), "worker-b takes the expired lease");
                        tokio::time::sleep(Duration::from_millis(40)).await;
                    }
                }
            }
            reply.await
        }
    }
}

/// The user asks to cancel while the first model call is in flight.
struct CancelDuringModelCall {
    inner: ScriptedModel,
    database: Arc<Database>,
    run: Mutex<Option<RunId>>,
}

impl ModelGateway for CancelDuringModelCall {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        if self.inner.requests().is_empty() {
            let run = self.run.lock().expect("run").expect("run set");
            ledger::request_cancel(
                &self.database,
                run,
                event(),
                Timestamp::from_unix_millis(START),
            )
            .expect("cancel");
        }
        self.inner.call(request)
    }
}

/// The provider of a pinned model, switched off and on by the test (T2.8).
struct Switchable {
    inner: ScriptedModel,
    available: AtomicBool,
}

impl ModelGateway for Switchable {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        self.inner.call(request)
    }

    fn availability(&self) -> Result<(), String> {
        if self.available.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err("the provider `p` is disabled".to_string())
        }
    }
}

/// A provider endpoint with a data-policy decision (T2.10).
struct Decided {
    inner: ScriptedModel,
    allowed: bool,
}

impl ModelGateway for Decided {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        self.inner.call(request)
    }

    fn egress(&self) -> Option<EgressRecord> {
        Some(EgressRecord {
            allowed: self.allowed,
            detail: json!({"data_class": "CONFIDENTIAL", "localities": if self.allowed { json!(["LOCAL"]) } else { json!([]) }}),
        })
    }
}

/// The first call never answers (the worker dies during it); later calls use the script.
struct HangOnce {
    inner: ScriptedModel,
    hung: AtomicBool,
}

impl ModelGateway for HangOnce {
    fn call(&self, request: ModelRequest) -> impl Future<Output = Reply> + Send {
        let reply = if self.hung.swap(true, Ordering::SeqCst) {
            Some(self.inner.call(request))
        } else {
            None
        };
        async move {
            match reply {
                Some(reply) => reply.await,
                None => std::future::pending().await,
            }
        }
    }
}

struct World<G> {
    database: Arc<Database>,
    path: PathBuf,
    clock: Arc<TestClock>,
    log: Arc<EffectLog>,
    read: Arc<FakeRead>,
    write_once: Arc<FakeWriteNonIdempotent>,
    engine: Engine<G>,
    run: RunId,
}

fn config() -> RunConfig {
    RunConfig {
        tool_pins: None,
        system: vec!["You are a careful assistant.".to_string()],
        tools: [
            "fake.read",
            "fake.write_idempotent",
            "fake.write_nonidempotent",
            "fake.slow",
            "test.cancel_during_call",
            "test.long_call",
        ]
        .map(str::to_string)
        .to_vec(),
        max_class: "R3".to_string(),
        data_class: "INTERNAL".to_string(),
        connections: BTreeMap::from([(
            "fake.write_idempotent".to_string(),
            ConnectionConfig {
                connection_id: ConnectionId::new(&mut SystemIds).to_string(),
                credential: CREDENTIAL.to_string(),
                destination: None,
            },
        )]),
        budgets: Budgets {
            model_calls: 10,
            tool_calls: 10,
            total_tokens: 100_000,
            max_output_tokens: 1_000,
            model_attempts: 3,
        },
        ask_user: true,
        model: None,
        requires: Vec::new(),
        model_script: None,
        approval_ttl_ms: None,
        skill: None,
        handover: None,
        agent: None,
        memory: Vec::new(),
        plan: None,
    }
}

/// A kept memory item, as Core pins it (M5 T5.7).
fn kept(n: usize, statement: &str, tainted_origin: bool) -> MemoryPin {
    MemoryPin {
        id: format!("item-{n}-v2"),
        memory_id: format!("item-{n}"),
        version: 2,
        statement: statement.to_string(),
        data_class: "INTERNAL".to_string(),
        kept_at_ms: 1_793_500_000_000,
        proposed_by_run: Some(format!("run-{n}")),
        origin_tainted: tainted_origin,
        from_note: None,
    }
}

fn manifests(w: &World<impl ModelGateway>) -> Vec<Value> {
    let raw = w.raw();
    let mut statement = raw
        .prepare("SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.kind = 'context.manifest' ORDER BY e.gseq")
        .expect("query");
    statement
        .query_map([], |r| r.get::<_, String>(0))
        .expect("rows")
        .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
        .collect()
}

/// M7 T7.13: a tool's result in a model call's manifest names the step of the operation that
/// returned it, so what a run's model calls included is found from its records (ADR-020): the
/// relationship view tells a document a run's model was given from one its tools only returned.
/// The model's own turns and the task's goal name no step.
#[tokio::test]
async fn t713_a_tool_result_in_the_manifest_names_its_operations_step() {
    let w = scripted(
        "t713-step",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":"b"}"#)),
            ok(scripts::text("Done.")),
        ],
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let manifests = manifests(&w);
    assert_eq!(manifests.len(), 3);
    let last = manifests[2]["items"].as_array().expect("items");
    let results: Vec<&Value> = last
        .iter()
        .filter(|item| item["provenance"] == "tool result")
        .collect();
    assert_eq!(results.len(), 2, "{last:?}");
    // The model gave both calls the same id: each result still names its own operation.
    assert_eq!(results[0]["step"], "tool-1-0", "{:?}", results[0]);
    assert_eq!(results[1]["step"], "tool-2-0", "{:?}", results[1]);
    for item in last
        .iter()
        .filter(|item| item["provenance"] != "tool result")
    {
        assert!(item.get("step").is_none(), "{item:?}");
    }
    let steps: Vec<String> = w
        .raw()
        .prepare(
            "SELECT step_key FROM operations WHERE kind = 'TOOL' ORDER BY created_at, step_key",
        )
        .expect("query")
        .query_map([], |r| r.get(0))
        .expect("rows")
        .map(|step| step.expect("step"))
        .collect();
    assert_eq!(steps, ["tool-1-0", "tool-2-0"]);
}

/// M5 T5.7 (ADR-017): the person's kept memory reaches the model in its own slot, as the
/// person's statement, listed in the manifest with its version and origin; it taints nothing.
/// Beyond the slot's budget the oldest are left out, and the manifest says so.
#[tokio::test]
async fn kept_memory_is_told_in_its_own_slot_and_listed_in_the_manifest() {
    let w = world(
        "memory",
        Acceptance::default(),
        |config, _| {
            config.memory = vec![
                kept(1, "Revenue grew 12% in Q3 2026.", true),
                kept(2, "Reports go to ops@example.test.", false),
            ];
        },
        |_, _| ScriptedModel::new([ok(scripts::text("Done."))]),
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let request = &w.engine.gateway().requests()[0];
    assert!(
        request
            .system
            .iter()
            .any(|text| text.contains("Revenue grew 12% in Q3 2026.")),
        "{:?}",
        request.system
    );
    let manifest = &manifests(&w)[0];
    let items = manifest["items"].as_array().expect("items");
    let memory: Vec<&Value> = items
        .iter()
        .filter(|item| item["slot"] == "memory")
        .collect();
    assert_eq!(memory.len(), 2);
    assert_eq!(memory[0]["id"], "memory.item-1");
    assert_eq!(memory[0]["version"], "v2 item-1-v2");
    assert_eq!(memory[0]["decision"], "included");
    assert_eq!(memory[0]["taint"], false, "the person's statement");
    assert!(
        memory[0]["provenance"]
            .as_str()
            .is_some_and(|p| p.contains("kept by the person") && p.contains("run-1 (tainted)")),
        "{}",
        memory[0]["provenance"]
    );
    assert_eq!(manifest["tainted"], false, "memory taints nothing");
}

/// M6 T6.8: a kept note names the note it comes from and the run whose model wrote it; once the
/// person corrected it, its words are the person's, and the manifest says so (independent
/// review of T6.8, finding 2).
#[tokio::test]
async fn a_kept_note_names_its_note_and_a_corrected_one_says_the_words_are_the_persons() {
    let note = |n: usize, version: u32| MemoryPin {
        version,
        from_note: Some(delego_runtime::MemoryNotePin {
            plan_run_id: "plan-run-1".to_string(),
            seq: 2,
            step: "read".to_string(),
        }),
        ..kept(n, "Revenue grew 12% in Q3 2026.", true)
    };
    let w = world(
        "memory-note",
        Acceptance::default(),
        |config, _| {
            config.memory = vec![note(1, 1), note(2, 2)];
        },
        |_, _| ScriptedModel::new([ok(scripts::text("Done."))]),
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let manifest = &manifests(&w)[0];
    let provenance: Vec<String> = manifest["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["slot"] == "memory")
        .map(|item| item["provenance"].as_str().expect("provenance").to_string())
        .collect();
    assert_eq!(
        provenance,
        vec![
            "memory kept by the person; from note 2 of step `read` in plan run plan-run-1, \
             written by run run-1 (tainted)"
                .to_string(),
            "memory corrected and kept by the person; first from note 2 of step `read` in plan \
             run plan-run-1, written by run run-2 (tainted)"
                .to_string(),
        ]
    );
}

#[tokio::test]
async fn memory_beyond_its_budget_is_left_out_and_said_so() {
    let long = "A fact the person kept. ".repeat(200);
    let w = world(
        "memory-budget",
        Acceptance::default(),
        |config, _| {
            config.memory = (0..4).map(|n| kept(n, &long, false)).collect();
        },
        |_, _| ScriptedModel::new([ok(scripts::text("Done."))]),
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let manifest = &manifests(&w)[0];
    let memory: Vec<&Value> = manifest["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["slot"] == "memory")
        .collect();
    assert_eq!(memory.len(), 4, "every pinned item is listed");
    let included = memory
        .iter()
        .filter(|item| item["decision"] == "included")
        .count();
    assert!((1..4).contains(&included), "{memory:?}");
    assert_eq!(memory[0]["decision"], "included", "the newest first");
    assert!(
        memory[3]["decision"]["dropped"].is_string(),
        "{}",
        memory[3]
    );
}

fn world<G: ModelGateway>(
    name: &str,
    acceptance: Acceptance,
    adjust: impl FnOnce(&mut RunConfig, &mut Option<Timestamp>),
    gateway: impl FnOnce(Arc<Database>, RunId) -> G,
) -> World<G> {
    world_sealed(name, acceptance, adjust, gateway, Arc::new(TestSealer))
}

/// A [`world`] whose engine seals provider state with `sealer` (M7 T7.4).
fn world_sealed<G: ModelGateway>(
    name: &str,
    acceptance: Acceptance,
    adjust: impl FnOnce(&mut RunConfig, &mut Option<Timestamp>),
    gateway: impl FnOnce(Arc<Database>, RunId) -> G,
    sealer: Arc<dyn StateSealer>,
) -> World<G> {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "engine-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let clock = Arc::new(TestClock(AtomicI64::new(START)));
    let database = Arc::new(Database::open(&path, clock.as_ref()).expect("open"));
    let workspace = WorkspaceId::new(&mut SystemIds);
    ledger::create_workspace(&database, workspace, "w", event(), clock.now()).expect("workspace");
    let mut run_config = config();
    let mut deadline = None;
    adjust(&mut run_config, &mut deadline);
    let run = start_run(
        &database,
        RunSpec {
            workspace,
            owner: "silviu".to_string(),
            goal: "Send the Q3 report to ops".to_string(),
            acceptance,
            config: run_config,
            deadline_at: deadline,
        },
        clock.now(),
    )
    .expect("start");

    let log = Arc::new(EffectLog::new(dir.join("effects.log")));
    let read = Arc::new(FakeRead::new(log.clone()));
    let write_once = Arc::new(FakeWriteNonIdempotent::new(log.clone()));
    let cancel_tool = Arc::new(CancelDuringCall {
        database: database.clone(),
        run: Mutex::new(Some(run)),
    });
    let mut registry = Registry::new();
    let tools: [Arc<dyn Tool>; 6] = [
        read.clone(),
        Arc::new(FakeWriteIdempotent::new(log.clone())),
        write_once.clone(),
        Arc::new(FakeSlow::new(log.clone())),
        cancel_tool,
        Arc::new(LongCall {
            clock: clock.clone(),
        }),
    ];
    for tool in tools {
        registry.register(tool).expect("register");
    }
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[(CREDENTIAL, "token")])),
        clock.clone(),
        Limits::default(),
    );
    let mut engine = Engine::new(
        database.clone(),
        dispatcher,
        gateway(database.clone(), run),
        sealer,
        clock.clone(),
        "worker-a",
        30_000,
    );
    // Real time is short in tests; a long call moves the test clock in steps (`take_long`).
    engine.renew_lease_every(Duration::from_millis(10));
    World {
        database,
        path,
        clock,
        log,
        read,
        write_once,
        engine,
        run,
    }
}

fn scripted(name: &str, acceptance: Acceptance, replies: Vec<Reply>) -> World<ScriptedModel> {
    world(
        name,
        acceptance,
        |_, _| {},
        |_, _| ScriptedModel::new(replies),
    )
}

fn receipts(tools: &[&str]) -> Acceptance {
    Acceptance {
        required_receipts: tools.iter().map(|t| t.to_string()).collect(),
        required_artifacts: Vec::new(),
    }
}

impl<G: ModelGateway> World<G> {
    fn raw(&self) -> Connection {
        Connection::open(&self.path).expect("raw")
    }

    fn count(&self, sql: &str) -> i64 {
        self.raw().query_row(sql, [], |r| r.get(0)).expect("count")
    }

    fn status(&self) -> RunStatus {
        ledger::run(&self.database.reader().expect("reader"), self.run)
            .expect("read")
            .expect("run")
            .status
    }

    fn effects(&self, tool: &str) -> usize {
        self.log.entries().iter().filter(|(t, _)| t == tool).count()
    }

    async fn drive(&self) -> Drive {
        self.engine.drive(self.run).await.expect("drive")
    }

    fn approve(&self, detail: &Value, decision: ApprovalDecision) {
        let approval = detail["approval"]
            .as_str()
            .expect("approval id")
            .parse()
            .expect("id");
        answer_approval(
            &self.database,
            self.run,
            approval,
            decision,
            "silviu",
            self.clock.now(),
        )
        .expect("answer");
    }
}

fn ok(events: Vec<StreamEvent>) -> Reply {
    Ok(events)
}

fn tool_results(request: &ModelRequest) -> Vec<String> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

// --- The happy path of the milestone: read → write with approval → done. ---

#[tokio::test]
async fn a_scripted_run_reads_then_writes_with_approval_and_succeeds() {
    let w = scripted(
        "happy",
        receipts(&["fake.write_idempotent"]),
        vec![
            ok(scripts::tool_call(
                "c1",
                "fake.read",
                r#"{"path":"q3.txt"}"#,
            )),
            ok(scripts::tool_call("c2", "fake.write_idempotent", WRITE)),
            ok(scripts::text("Done: the report was sent.")),
        ],
    );
    let Drive::Waiting {
        reason: WaitingReason::Approval,
        detail,
    } = w.drive().await
    else {
        panic!("the write waits for approval");
    };
    assert_eq!(
        (w.effects(FakeRead::ID), w.effects(FakeWriteIdempotent::ID)),
        (1, 0)
    );
    assert_eq!(w.status(), RunStatus::Waiting);

    w.approve(&detail, ApprovalDecision::Approved);
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(w.status(), RunStatus::Succeeded);
    assert_eq!(
        (w.effects(FakeRead::ID), w.effects(FakeWriteIdempotent::ID)),
        (1, 1)
    );

    let requests = w.engine.gateway().requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[0].messages,
        vec![Message::User("Send the Q3 report to ops".to_string())]
    );
    assert_eq!(
        requests[0].system,
        vec!["You are a careful assistant.".to_string()]
    );
    let names: Vec<&str> = requests[0].tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"fake.write_idempotent") && names.contains(&ASK_USER));
    assert_eq!(
        tool_results(&requests[1]),
        [r#"{"content":"contents of q3.txt"}"#]
    );
    assert!(tool_results(&requests[2])[1].contains("\"to\":\"ops@example.test\""));

    assert_eq!(
        w.count("SELECT count(*) FROM events WHERE kind = 'context.manifest'"),
        3
    );
    assert_eq!(
        w.count("SELECT taint FROM runs"),
        1,
        "model responses and tool output taint the run"
    );
    assert!(
        verify_chain(&w.raw(), &StreamId::Run(w.run))
            .expect("verify")
            .broken
            .is_none()
    );
    assert_eq!(
        w.drive().await,
        Drive::NotRunnable(RunStatus::Succeeded),
        "nothing more to do"
    );
}

// --- Completion checks (Q10). ---

/// M5 T5.18 (external audit F7): the model is told what each tool does, in the tool's own
/// description, never only its operation word.
#[tokio::test]
async fn a_model_request_carries_each_tools_description() {
    let w = scripted(
        "descriptions",
        receipts(&[]),
        vec![ok(scripts::text("Nothing to send."))],
    );
    w.drive().await;
    let expected: BTreeMap<String, ToolDescriptor> = [
        FakeRead::new(w.log.clone()).descriptor(),
        FakeWriteIdempotent::new(w.log.clone()).descriptor(),
        FakeWriteNonIdempotent::new(w.log.clone()).descriptor(),
        FakeSlow::new(w.log.clone()).descriptor(),
        CancelDuringCall {
            database: w.database.clone(),
            run: Mutex::new(None),
        }
        .descriptor(),
        LongCall {
            clock: w.clock.clone(),
        }
        .descriptor(),
    ]
    .into_iter()
    .map(|descriptor| (descriptor.id.clone(), descriptor))
    .collect();
    let requests = w.engine.gateway().requests();
    let offered = &requests[0].tools;
    assert_eq!(
        offered.len(),
        expected.len() + 1,
        "the run's tools and ask_user"
    );
    for spec in offered {
        if spec.name == ASK_USER {
            assert!(spec.description.ends_with('.'), "{}", spec.description);
            continue;
        }
        let descriptor = &expected[&spec.name];
        assert_eq!(spec.description, descriptor.description);
        assert_ne!(spec.description, descriptor.operation);
    }
}

#[tokio::test]
async fn q10_done_without_the_required_receipt_does_not_succeed() {
    let w = scripted(
        "q10-receipt",
        receipts(&["fake.write_idempotent"]),
        vec![ok(scripts::text("Done!"))],
    );
    let Drive::Failed { reason, .. } = w.drive().await else {
        panic!("not a success");
    };
    assert_eq!(reason, "completion_checks_failed");
    assert_eq!(w.status(), RunStatus::Failed);
    let payload: String = w
        .raw()
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.kind = 'run.failed'",
            [],
            |r| r.get(0),
        )
        .expect("failure recorded");
    assert!(
        payload.contains("no receipt from fake.write_idempotent"),
        "{payload}"
    );
    assert_eq!(
        w.count("SELECT taint FROM runs"),
        1,
        "a model response alone taints the run"
    );
}

#[tokio::test]
async fn q10_done_without_the_required_artifact_does_not_succeed() {
    let acceptance = Acceptance {
        required_receipts: vec!["fake.read".to_string()],
        required_artifacts: vec!["report.md".to_string()],
    };
    let w = scripted(
        "q10-artifact",
        acceptance,
        vec![
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
            ok(scripts::text("The report is attached.")),
        ],
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { reason, .. } if reason == "completion_checks_failed")
    );
    assert_eq!(w.status(), RunStatus::Failed);
}

// --- Cancellation (Q11). ---

#[tokio::test]
async fn q11_cancel_during_a_model_call_dispatches_nothing() {
    let w = world(
        "q11-model",
        Acceptance::default(),
        |_, _| {},
        |database, run| CancelDuringModelCall {
            inner: ScriptedModel::new([ok(scripts::tool_call(
                "c1",
                "fake.read",
                r#"{"path":"a"}"#,
            ))]),
            database,
            run: Mutex::new(Some(run)),
        },
    );
    assert_eq!(w.drive().await, Drive::Cancelled(Default::default()));
    assert_eq!(w.status(), RunStatus::Cancelled);
    assert_eq!(w.log.total(), 0, "the proposed call was never dispatched");
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE kind = 'TOOL'"),
        0
    );
}

#[tokio::test]
async fn q11_cancel_during_a_tool_call_lists_it_and_stops_before_the_next_step() {
    let w = scripted(
        "q11-tool",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "test.cancel_during_call", "{}")),
            ok(scripts::tool_call("c2", "fake.read", r#"{"path":"a"}"#)),
            ok(scripts::text("done")),
        ],
    );
    let Drive::Cancelled(summary) = w.drive().await else {
        panic!("cancelled");
    };
    let completed: Vec<&str> = summary.completed.iter().map(|e| e.tool.as_str()).collect();
    assert_eq!(
        completed,
        ["test.cancel_during_call"],
        "the completed effect is listed, not undone"
    );
    assert!(summary.unknown.is_empty() && summary.cancelled.is_empty());
    assert_eq!(w.effects(FakeRead::ID), 0);
    assert_eq!(
        w.engine.gateway().requests().len(),
        1,
        "no model call after the cancel"
    );
}

#[tokio::test]
async fn q11_cancel_while_waiting_cancels_the_waiting_operation() {
    let w = scripted(
        "q11-waiting",
        Acceptance::default(),
        vec![ok(scripts::tool_call("c1", "fake.write_idempotent", WRITE))],
    );
    let Drive::Waiting {
        reason: WaitingReason::Approval,
        detail,
    } = w.drive().await
    else {
        panic!("waiting");
    };
    let Drive::Cancelled(summary) = w.engine.cancel(w.run).await.expect("cancel") else {
        panic!("cancelled");
    };
    let cancelled: Vec<&str> = summary.cancelled.iter().map(|e| e.tool.as_str()).collect();
    assert_eq!(cancelled, ["fake.write_idempotent"]);
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE status = 'CANCELLED'"),
        1
    );
    // A late approval cannot revive it.
    let approval = detail["approval"]
        .as_str()
        .expect("id")
        .parse()
        .expect("id");
    assert!(
        answer_approval(
            &w.database,
            w.run,
            approval,
            ApprovalDecision::Approved,
            "silviu",
            w.clock.now()
        )
        .is_err()
    );
    assert_eq!(w.drive().await, Drive::NotRunnable(RunStatus::Cancelled));
    assert_eq!(w.log.total(), 0);
}

// --- Budgets (Q11). ---

#[tokio::test]
async fn q11_an_exhausted_model_call_budget_stops_the_run() {
    let w = world(
        "q11-model-calls",
        Acceptance::default(),
        |config, _| config.budgets.model_calls = 1,
        |_, _| {
            ScriptedModel::new([
                ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
                ok(scripts::text("done")),
            ])
        },
    );
    let Drive::Failed { reason, summary } = w.drive().await else {
        panic!("failed");
    };
    assert_eq!(reason, "budget_exhausted");
    assert_eq!(
        summary.completed.len(),
        1,
        "the read that happened is listed"
    );
    assert_eq!(w.engine.gateway().requests().len(), 1);
}

#[tokio::test]
async fn q11_an_exhausted_tool_call_budget_dispatches_nothing_more() {
    let w = world(
        "q11-tool-calls",
        Acceptance::default(),
        |config, _| config.budgets.tool_calls = 1,
        |_, _| {
            ScriptedModel::new([
                ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
                ok(scripts::tool_call("c2", "fake.read", r#"{"path":"b"}"#)),
                ok(scripts::text("done")),
            ])
        },
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { reason, .. } if reason == "budget_exhausted")
    );
    assert_eq!(w.effects(FakeRead::ID), 1);
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE kind = 'TOOL'"),
        1
    );
}

#[tokio::test]
async fn q11_an_exhausted_token_budget_stops_before_the_next_model_call() {
    let mut first = scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#);
    first.insert(
        first.len() - 1,
        StreamEvent::Usage(Usage {
            input_tokens: Some(40),
            output_tokens: Some(10),
            total_tokens: Some(50),
        }),
    );
    let w = world(
        "q11-tokens",
        Acceptance::default(),
        |config, _| config.budgets.total_tokens = 40,
        |_, _| ScriptedModel::new([ok(first), ok(scripts::text("done"))]),
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { reason, .. } if reason == "budget_exhausted")
    );
    assert_eq!(w.engine.gateway().requests().len(), 1);
}

#[tokio::test]
async fn q11_the_deadline_expires_the_run_and_lists_what_never_ran() {
    let w = world(
        "q11-deadline",
        Acceptance::default(),
        |_, deadline| *deadline = Some(Timestamp::from_unix_millis(START + 60_000)),
        |_, _| ScriptedModel::new([ok(scripts::tool_call("c1", "fake.write_idempotent", WRITE))]),
    );
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("waiting");
    };
    w.approve(&detail, ApprovalDecision::Approved);
    w.clock.0.fetch_add(61_000, Ordering::SeqCst);
    let Drive::Expired(summary) = w.drive().await else {
        panic!("expired");
    };
    assert_eq!(summary.cancelled.len(), 1, "the approved write never ran");
    assert_eq!(w.status(), RunStatus::Expired);
    assert_eq!(w.log.total(), 0);
}

// --- Other waiting states. ---

#[tokio::test]
async fn an_unknown_outcome_waits_for_reconciliation_then_the_run_continues() {
    let w = scripted(
        "reconcile",
        receipts(&["fake.write_nonidempotent"]),
        vec![
            ok(scripts::tool_call("c1", "fake.write_nonidempotent", WRITE)),
            ok(scripts::text("sent")),
        ],
    );
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("approval");
    };
    w.approve(&detail, ApprovalDecision::Approved);
    w.write_once.inject(Fault::LoseResponse);
    let Drive::Waiting { reason, .. } = w.drive().await else {
        panic!("waiting");
    };
    assert_eq!(reason, WaitingReason::Reconciliation);
    assert_eq!(
        w.drive().await,
        Drive::NotRunnable(RunStatus::Waiting),
        "no blind retry"
    );
    // Eleventh independent review, 30 Nov 2026: the reconciliation finds the outcome and queues
    // the run; it never goes on with the run's work, which its next drive does.
    assert_eq!(
        w.engine.reconcile(w.run).await.expect("reconcile"),
        Drive::Reconciled
    );
    let record = delego_ledger::run(&w.database.reader().expect("reader"), w.run)
        .expect("read")
        .expect("run");
    assert_eq!(record.status, RunStatus::Queued, "queued, not driven on");
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(w.effects(FakeWriteNonIdempotent::ID), 1);
}

/// Thirteenth independent review, 30 Nov 2026 (finding 4): the other two ways a reconciliation
/// ends. Of a run no longer waiting for one, it does nothing: no model call, the run left as it
/// is for its next drive. Of a run whose cancellation was asked for, it closes the run without
/// sending the write again; the unknown outcome stays for the person.
#[tokio::test]
async fn a_reconciliation_does_no_work_and_closes_a_cancelled_run() {
    let waiting_for_reconciliation = |name: &'static str| async move {
        let w = scripted(
            name,
            receipts(&["fake.write_nonidempotent"]),
            vec![
                ok(scripts::tool_call("c1", "fake.write_nonidempotent", WRITE)),
                ok(scripts::text("sent")),
            ],
        );
        let Drive::Waiting { detail, .. } = w.drive().await else {
            panic!("approval");
        };
        w.approve(&detail, ApprovalDecision::Approved);
        w.write_once.inject(Fault::LoseResponse);
        let Drive::Waiting { reason, .. } = w.drive().await else {
            panic!("waiting");
        };
        assert_eq!(reason, WaitingReason::Reconciliation);
        w
    };
    let models = "SELECT count(*) FROM operations WHERE kind = 'MODEL'";

    // No longer waiting for a reconciliation (queued again elsewhere): nothing is done.
    let w = waiting_for_reconciliation("reconcile-settled").await;
    ledger::requeue(&w.database, w.run, event(), w.clock.now()).expect("requeue");
    let before = w.count(models);
    assert_eq!(
        w.engine.reconcile(w.run).await.expect("reconcile"),
        Drive::NotRunnable(RunStatus::Queued)
    );
    assert_eq!(w.status(), RunStatus::Queued);
    assert_eq!(w.count(models), before, "no model call");
    assert_eq!(w.effects(FakeWriteNonIdempotent::ID), 1);

    // Its cancellation asked for: closed, the write not sent again.
    let w = waiting_for_reconciliation("reconcile-cancelled").await;
    ledger::request_cancel(&w.database, w.run, event(), w.clock.now()).expect("cancel");
    let before = w.count(models);
    let Drive::Cancelled(_) = w.engine.reconcile(w.run).await.expect("reconcile") else {
        panic!("closed as cancelled");
    };
    assert_eq!(w.status(), RunStatus::Cancelled);
    assert_eq!(w.count(models), before, "no model call");
    assert_eq!(w.effects(FakeWriteNonIdempotent::ID), 1);
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE kind = 'TOOL' AND status = 'UNKNOWN'"),
        1,
        "the unknown outcome stays for the person"
    );
}

#[tokio::test]
async fn a_transient_model_failure_waits_then_retries_the_same_call() {
    let w = scripted(
        "retry-delay",
        Acceptance::default(),
        vec![
            Err(ModelError::RateLimited {
                retry_after_ms: Some(5_000),
            }),
            ok(scripts::text("done")),
        ],
    );
    let Drive::Waiting {
        reason: WaitingReason::RetryDelay,
        detail,
    } = w.drive().await
    else {
        panic!("retry delay");
    };
    assert_eq!(detail["retry_after_ms"], 5_000);
    ledger::requeue(&w.database, w.run, event(), w.clock.now()).expect("requeue");
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(
        w.count("SELECT count(*) FROM attempts"),
        2,
        "one model operation, two attempts"
    );
    assert_eq!(w.count("SELECT count(*) FROM operations"), 1);
}

#[tokio::test]
async fn a_model_failure_that_retrying_cannot_fix_fails_the_run() {
    let w = scripted(
        "invalid",
        Acceptance::default(),
        vec![Err(ModelError::InvalidRequest("unknown field".to_string()))],
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { reason, .. } if reason == "model_error_invalid_request")
    );
}

/// model-gateway.md §9: a refused credential is never retried; the run waits with
/// PROVIDER_UNAVAILABLE until the user replaces the key and enables the provider again, which
/// queues the run, and then the same model call is made once more.
#[tokio::test]
async fn a_refused_credential_makes_the_run_wait_never_retry_and_never_fail() {
    let w = world(
        "auth",
        Acceptance::default(),
        |config, _| config.budgets.model_attempts = 1,
        |_, _| {
            ScriptedModel::new(vec![
                Err(ModelError::Auth),
                Err(ModelError::Auth),
                ok(scripts::text("done")),
            ])
        },
    );
    for round in 1..=2 {
        let Drive::Waiting {
            reason: WaitingReason::ProviderUnavailable,
            detail,
        } = w.drive().await
        else {
            panic!("round {round}: waits for the provider");
        };
        assert_eq!(detail["error_class"], "auth");
        // M7 T7.4 (Silviu, 8 Dec 2026): the key entered again goes on with the run.
        assert!(
            detail["reason"].as_str().is_some_and(|r| {
                r.contains("enter the key again") && r.contains("provider resume")
            }),
            "{detail}"
        );
        // Nothing runs again by itself: the run is not runnable until it is queued.
        assert_eq!(
            w.drive().await,
            Drive::NotRunnable(delego_domain::RunStatus::Waiting)
        );
        assert_eq!(
            w.engine.gateway().requests().len(),
            round,
            "one call per round"
        );
        ledger::requeue(&w.database, w.run, event(), w.clock.now()).expect("requeue");
    }
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(
        w.count("SELECT count(*) FROM operations"),
        1,
        "the same model call"
    );
    assert_eq!(w.count("SELECT count(*) FROM attempts"), 3);
}

#[tokio::test]
async fn the_model_can_ask_the_user_and_gets_the_answer() {
    let w = scripted(
        "ask",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call(
                "c1",
                ASK_USER,
                r#"{"question":"Which quarter?"}"#,
            )),
            ok(scripts::text("done")),
        ],
    );
    let Drive::Waiting {
        reason: WaitingReason::UserInput,
        detail,
    } = w.drive().await
    else {
        panic!("waits for the user");
    };
    assert_eq!(detail["question"], "Which quarter?");
    let step = detail["step_key"].as_str().expect("step");
    ledger::provide_input(&w.database, w.run, step, "Q3", event(), w.clock.now()).expect("input");
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(
        tool_results(&w.engine.gateway().requests()[1]),
        [r#"{"answer":"Q3"}"#]
    );
}

/// Sixth independent review, 29 Nov 2026 (finding 1): a call refused because its tool changed
/// since the run was created is refused for good. A later drive of the run tells the model the
/// same and never sends the call, even once the tool is again as the run pinned it.
#[tokio::test]
async fn a_call_refused_at_one_drive_is_never_sent_at_a_later_one() {
    let w = scripted(
        "refused-for-good",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a.txt"}"#)),
            ok(scripts::tool_call(
                "c2",
                ASK_USER,
                r#"{"question":"Go on?"}"#,
            )),
            ok(scripts::text("done")),
        ],
    );
    // The run pinned `fake.read` at a version the build no longer has.
    w.raw()
        .execute(
            "UPDATE runs SET pinned_config_json = json_set(pinned_config_json, '$.tool_pins',
                 json('[{\"tool_id\":\"fake.read\",\"version\":\"0-another\",\"class\":\"R1\",\"egress\":false}]'))",
            [],
        )
        .expect("pins");
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("waits for the user");
    };
    let refused = tool_results(&w.engine.gateway().requests()[1]);
    assert!(refused[0].contains("ToolChanged"), "{refused:?}");
    // The tool is as the run pinned it again (no pin is checked any more): the call is still not
    // sent at the next drive, and the model is told the same.
    w.raw()
        .execute(
            "UPDATE runs SET pinned_config_json = json_remove(pinned_config_json, '$.tool_pins')",
            [],
        )
        .expect("pins gone");
    let step = detail["step_key"].as_str().expect("step");
    ledger::provide_input(&w.database, w.run, step, "yes", event(), w.clock.now()).expect("input");
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(w.log.total(), 0, "the refused call was never sent");
    let told = tool_results(&w.engine.gateway().requests()[2]);
    assert_eq!(told[0], refused[0], "told the same");
}

/// Sixth independent review, 29 Nov 2026 (finding 4): a run Core created with no tool pinned
/// at all is not one from before pins existed: every tool call of it is refused as not pinned.
#[tokio::test]
async fn a_run_with_no_tool_pinned_calls_none() {
    let w = scripted(
        "none-pinned",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a.txt"}"#)),
            ok(scripts::text("done")),
        ],
    );
    w.raw()
        .execute(
            "UPDATE runs SET pinned_config_json = json_set(pinned_config_json, '$.tool_pins', json('[]'))",
            [],
        )
        .expect("no pin");
    assert_eq!(w.drive().await, Drive::Succeeded);
    let results = tool_results(&w.engine.gateway().requests()[1]);
    assert!(results[0].contains("ToolChanged"), "{results:?}");
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn a_rejected_call_is_reported_to_the_model_and_the_run_goes_on() {
    let w = scripted(
        "rejected",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "fake.read", r#"{"path":1}"#)),
            ok(scripts::text("done")),
        ],
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let results = tool_results(&w.engine.gateway().requests()[1]);
    assert!(results[0].contains("rejected"), "{results:?}");
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn a_denied_call_is_reported_to_the_model() {
    let w = scripted(
        "denied",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call("c1", "fake.write_idempotent", WRITE)),
            ok(scripts::text("ok")),
        ],
    );
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("approval");
    };
    w.approve(&detail, ApprovalDecision::Denied);
    assert_eq!(
        w.drive().await,
        Drive::Succeeded,
        "the task accepts no receipt, so a refusal is fine"
    );
    assert_eq!(
        tool_results(&w.engine.gateway().requests()[1]),
        [r#"{"denied":"user_denied"}"#]
    );
    assert_eq!(w.log.total(), 0);
}

// --- Leases and resuming. ---

#[tokio::test]
async fn a_run_leased_by_another_worker_is_left_alone() {
    let w = scripted(
        "busy",
        Acceptance::default(),
        vec![ok(scripts::text("done"))],
    );
    ledger::claim(
        &w.database,
        w.run,
        "worker-b",
        w.clock.now(),
        30_000,
        event(),
    )
    .expect("claim")
    .expect("free");
    assert_eq!(w.drive().await, Drive::Busy);
    assert!(w.engine.gateway().requests().is_empty());
}

#[tokio::test]
async fn a_worker_that_died_during_a_model_call_is_replaced_without_repeating_effects() {
    let w = world(
        "resume",
        receipts(&["fake.read"]),
        |_, _| {},
        |_, _| HangOnce {
            inner: ScriptedModel::new([
                ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
                ok(scripts::text("done")),
            ]),
            hung: AtomicBool::new(false),
        },
    );
    // The first worker dies during its first model call; its lease stays until it expires.
    let died = tokio::time::timeout(Duration::from_millis(50), w.engine.drive(w.run)).await;
    assert!(died.is_err());
    assert_eq!(
        w.drive().await,
        Drive::Busy,
        "the dead worker's lease is still valid"
    );
    w.clock.0.fetch_add(31_000, Ordering::SeqCst);
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(w.effects(FakeRead::ID), 1);
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE kind = 'MODEL'"),
        2
    );
    assert_eq!(
        w.count("SELECT count(*) FROM attempts a JOIN operations o ON o.id = a.operation_id WHERE o.step_key = 'model-1'"),
        1,
        "the interrupted call was repeated under its open attempt"
    );
}

#[tokio::test]
async fn a_finished_stream_that_ends_early_is_retried_as_incomplete() {
    let w = scripted(
        "incomplete",
        Acceptance::default(),
        vec![
            ok(scripts::no_terminal_event()),
            ok(vec![
                StreamEvent::TextDelta("ok".into()),
                StreamEvent::Finished(FinishReason::Stop),
            ]),
        ],
    );
    let Drive::Waiting {
        reason: WaitingReason::RetryDelay,
        detail,
    } = w.drive().await
    else {
        panic!("an incomplete stream is retried");
    };
    assert_eq!(detail["error_class"], "incomplete");
}

#[tokio::test]
async fn q10_an_unresolved_operation_blocks_success_even_if_the_conversation_never_reached_it() {
    // Defense in depth: the conversation stops at the first unresolved operation, so this needs
    // an operation outside it (left by a bug or an older version), planted through the ledger.
    let w = scripted(
        "q10-orphan",
        Acceptance::default(),
        vec![ok(scripts::text("done"))],
    );
    let lease = ledger::claim(
        &w.database,
        w.run,
        "planter",
        w.clock.now(),
        30_000,
        event(),
    )
    .expect("claim")
    .expect("free");
    ledger::propose(
        &w.database,
        lease.fence(),
        ledger::NewOperation {
            id: delego_domain::OperationId::new(&mut SystemIds),
            step_key: "orphan".to_string(),
            kind: ledger::OperationKind::Tool,
            digest: Some([3; 32]),
            tool: None,
        },
        event(),
        w.clock.now(),
    )
    .expect("plant");
    ledger::release(&w.database, &lease, w.clock.now(), event()).expect("release");
    assert!(
        matches!(w.drive().await, Drive::Failed { reason, .. } if reason == "completion_checks_failed")
    );
    assert_eq!(w.status(), RunStatus::Failed);
}

// --- Opaque provider state at rest (M2 T2.1). ---

fn with_opaque(mut events: Vec<StreamEvent>) -> Vec<StreamEvent> {
    events.insert(events.len() - 1, scripts::opaque());
    events
}

#[tokio::test]
async fn opaque_provider_state_is_sealed_at_rest_and_sent_back_unchanged() {
    let w = scripted(
        "sealed",
        Acceptance::default(),
        vec![
            ok(with_opaque(scripts::tool_call(
                "c1",
                "fake.read",
                r#"{"path":"a"}"#,
            ))),
            ok(scripts::text("done")),
        ],
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let in_clear = w.count(
        "SELECT count(*) FROM payloads WHERE instr(CAST(body AS TEXT), 'opaque provider state') > 0",
    );
    assert_eq!(in_clear, 0, "the provider state is never stored in clear");
    let second = &w.engine.gateway().requests()[1];
    let echoed = second.messages.iter().any(|message| {
        matches!(message, Message::Assistant { opaque, .. }
            if opaque.first().map(|e| e.0["placeholder"] == "opaque provider state") == Some(true))
    });
    assert!(
        echoed,
        "the next turn sends the provider's state back: {second:?}"
    );
}

#[tokio::test]
async fn a_changed_sealed_state_stops_the_run_instead_of_losing_it() {
    let w = scripted(
        "sealed-changed",
        Acceptance::default(),
        vec![
            ok(with_opaque(scripts::tool_call(
                "c1",
                "fake.write_idempotent",
                WRITE,
            ))),
            ok(scripts::text("done")),
        ],
    );
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("approval");
    };
    // Change one hex digit of the sealed state in the stored model receipt.
    let raw = w.raw();
    let (id, body): (String, String) = raw
        .query_row(
            "SELECT p.id, CAST(p.body AS TEXT) FROM payloads p JOIN events e ON e.id = p.id
             WHERE e.kind = 'operation.succeeded' AND instr(CAST(p.body AS TEXT), 'opaque_sealed') > 0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("model receipt");
    let mut payload: Value = serde_json::from_str(&body).expect("json");
    let hex = payload["receipt"]["opaque_sealed"]
        .as_str()
        .expect("sealed")
        .to_string();
    let flipped = format!(
        "{}{}",
        if hex.starts_with('a') { "b" } else { "a" },
        &hex[1..]
    );
    payload["receipt"]["opaque_sealed"] = Value::String(flipped);
    raw.execute(
        "UPDATE payloads SET body = ?1 WHERE id = ?2",
        delego_storage::rusqlite::params![payload.to_string().into_bytes(), id],
    )
    .expect("tamper");
    w.approve(&detail, ApprovalDecision::Approved);
    let error = w.engine.drive(w.run).await.expect_err("does not continue");
    assert!(error.to_string().contains("does not open"), "{error}");
    assert_eq!(
        w.log.total(),
        0,
        "nothing was dispatched on a broken conversation"
    );
}

// --- Provider state that does not open after a restore (M7 T7.4, gate Q15). ---

/// A run whose first model call's provider state was sealed on computer 0, waiting for its
/// approval; its next calls read, then finish.
async fn on_a_movable_computer(name: &str) -> (World<ScriptedModel>, Arc<MovableSealer>, Value) {
    let sealer = Arc::new(MovableSealer::default());
    let w = world_sealed(
        name,
        receipts(&["fake.write_idempotent"]),
        |_, _| {},
        |_, _| {
            ScriptedModel::new([
                ok(with_opaque(scripts::tool_call(
                    "c1",
                    "fake.write_idempotent",
                    WRITE,
                ))),
                ok(with_opaque(scripts::tool_call(
                    "c2",
                    "fake.read",
                    r#"{"path":"a"}"#,
                ))),
                ok(scripts::text("done")),
            ])
        },
        sealer.clone(),
    );
    let Drive::Waiting { detail, .. } = w.drive().await else {
        panic!("approval");
    };
    (w, sealer, detail)
}

/// What Core records when it starts on a restored data folder: operations created up to
/// `before_ms` were made on the computer the backup came from.
fn record_restore(w: &World<ScriptedModel>, before_ms: i64) {
    let workspace: WorkspaceId = w
        .raw()
        .query_row("SELECT id FROM workspaces", [], |r| r.get::<_, String>(0))
        .expect("workspace")
        .parse()
        .expect("id");
    ledger::record_workspace_event(
        &w.database,
        workspace,
        "workspace.restored",
        &json!({"backup_id": "b1", "sealed_before_ms": before_ms}),
        event(),
        w.clock.now(),
    )
    .expect("restored");
}

/// The provider state each assistant turn of `request` carries, by turn.
fn carried(request: &ModelRequest) -> Vec<usize> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::Assistant { opaque, .. } => Some(opaque.len()),
            _ => None,
        })
        .collect()
}

fn segment_events(w: &World<ScriptedModel>) -> Vec<Value> {
    let raw = w.raw();
    let mut statement = raw
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'model.segment_started' ORDER BY e.gseq",
        )
        .expect("query");
    statement
        .query_map([], |r| r.get::<_, String>(0))
        .expect("rows")
        .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
        .collect()
}

#[tokio::test]
async fn q15_provider_state_sealed_before_a_restore_that_does_not_open_starts_a_new_segment() {
    let (w, sealer, detail) = on_a_movable_computer("segment").await;
    // The data folder is restored on another computer.
    record_restore(&w, w.clock.now().unix_millis());
    w.clock.0.fetch_add(1_000, Ordering::SeqCst);
    sealer.move_to(1);
    w.approve(&detail, ApprovalDecision::Approved);
    assert_eq!(w.drive().await, Drive::Succeeded);

    let requests = w.engine.gateway().requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        carried(&requests[1]),
        [0],
        "nothing of the first call's state"
    );
    assert_eq!(
        carried(&requests[2]),
        [0, 1],
        "the new segment's own state is sent back"
    );
    let segments = segment_events(&w);
    assert_eq!(segments.len(), 1, "{segments:?}");
    assert_eq!(segments[0]["from_model_step"], 2);
    assert_eq!(segments[0]["error"], "sealed on another computer");
    assert!(
        segments[0]["reason"]
            .as_str()
            .is_some_and(|r| r.contains("cannot be opened on this computer")),
        "{}",
        segments[0]
    );
    assert_eq!(w.effects("fake.write_idempotent"), 1);
}

#[tokio::test]
async fn provider_state_that_does_not_open_without_a_restore_stops_the_run() {
    let (w, sealer, detail) = on_a_movable_computer("segment-none").await;
    sealer.move_to(1);
    w.approve(&detail, ApprovalDecision::Approved);
    let error = w.engine.drive(w.run).await.expect_err("does not continue");
    assert!(error.to_string().contains("does not open"), "{error}");
    assert_eq!(w.log.total(), 0, "nothing was dispatched");
    assert!(segment_events(&w).is_empty());
}

#[tokio::test]
async fn provider_state_sealed_after_a_restore_that_does_not_open_stops_the_run() {
    let (w, sealer, detail) = on_a_movable_computer("segment-after").await;
    // A restore recorded before the first call was made says nothing about its state.
    record_restore(&w, w.clock.now().unix_millis() - 60_000);
    sealer.move_to(1);
    w.approve(&detail, ApprovalDecision::Approved);
    let error = w.engine.drive(w.run).await.expect_err("does not continue");
    assert!(error.to_string().contains("does not open"), "{error}");
    assert!(segment_events(&w).is_empty());
}

/// Every fixture of these scenarios: `fixtures/providers/<family>/<provider>/<scenario>`, with
/// its family (recorded, or from the documentation for a family not recorded yet).
fn fixtures(scenarios: &[&str]) -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/providers");
    let mut found = Vec::new();
    for family in std::fs::read_dir(&root).expect("fixtures").flatten() {
        for provider in std::fs::read_dir(family.path()).expect("family").flatten() {
            for scenario in scenarios {
                let dir = provider.path().join(scenario);
                if dir.is_dir() {
                    found.push((family.file_name().to_string_lossy().to_string(), dir));
                }
            }
        }
    }
    found.sort();
    found
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read")).expect("json")
}

/// Every string inside a JSON value.
fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => into.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, into)),
        Value::Object(members) => members.values().for_each(|member| strings(member, into)),
        _ => {}
    }
}

/// The opaque provider state the adapter keeps from a whole response.
fn opaque_state_of(family: &str, response: &Value) -> Vec<Value> {
    let adapter = adapter_for(family).expect("adapter");
    let request = ModelRequest {
        system: Vec::new(),
        messages: vec![Message::User("x".into())],
        tools: Vec::new(),
        max_output_tokens: 1,
        ..Default::default()
    };
    let options = AdapterOptions {
        stream: false,
        ..AdapterOptions::default()
    };
    let wire = adapter
        .build_request("m", &request, &options)
        .expect("wire");
    let mut decoder = adapter.decoder(&wire);
    let mut events = decoder.feed(response.to_string().as_bytes()).expect("feed");
    events.extend(decoder.finish().expect("finish"));
    events
        .into_iter()
        .filter_map(|event| match event {
            StreamEvent::OpaqueState(envelope) => Some(envelope.0),
            _ => None,
        })
        .collect()
}

/// M2 T2.4 to T2.6: a tool round trip from the fixtures of every family, replayed by the fake
/// provider over loopback HTTP, drives a run with a fake tool to success. The tool call is
/// pointed at a fake tool; the provider's opaque state (thought signatures, thinking blocks,
/// reasoning items) is sealed in the ledger and comes back unchanged in the second request.
#[tokio::test]
async fn a_fixture_round_trip_over_http_drives_a_run_with_fake_tools() {
    const PROVIDER_CREDENTIAL: &str = "delego/provider/fake";
    const KEY: &str = "fake-provider-key-for-the-engine-test";
    let round_trips = fixtures(&[
        "tool_round_trip",
        "thinking_tool_round_trip",
        "reasoning_tool_round_trip",
    ]);
    let families: std::collections::BTreeSet<&String> =
        round_trips.iter().map(|(family, _)| family).collect();
    assert!(
        families.len() >= 3,
        "round trips of three families: {families:?}"
    );
    for (family, dir) in &round_trips {
        let model = read_json(&dir.join("1-request.json"))["model"]
            .as_str()
            .expect("model")
            .to_string();
        let mut first = read_json(&dir.join("1-response.json"));
        retarget_tool_call(family, &mut first, "fake_read", &json!({"path": "q3.txt"}))
            .expect("retarget");
        let opaque = opaque_state_of(family, &first);
        assert!(
            !opaque.is_empty(),
            "{}: the fixture carries opaque state",
            dir.display()
        );
        let provider = FakeProvider::start(vec![
            FakeReply::json(200, &first),
            FakeReply::recorded(dir, 2).expect("second reply"),
        ])
        .await
        .expect("fake provider");
        let base_url = provider.base_url("/v1");

        let w = world(
            "http-provider",
            receipts(&["fake.read"]),
            |_, _| {},
            |_, _| {
                let client = HttpClient::new(
                    EgressRules::loopback(),
                    EgressLimits::default(),
                    Arc::new(SystemLookup),
                )
                .expect("client");
                HttpGateway::new(
                    client,
                    adapter_for(family).expect("adapter"),
                    Endpoint {
                        base_url,
                        model,
                        auth: Auth::Bearer(CredentialRef::new(PROVIDER_CREDENTIAL)),
                        options: AdapterOptions::default(),
                    },
                    Arc::new(MemoryCredentials::new(&[(PROVIDER_CREDENTIAL, KEY)])),
                )
            },
        );
        let place = dir.display();
        assert_eq!(w.drive().await, Drive::Succeeded, "{place}");
        assert_eq!(w.status(), RunStatus::Succeeded, "{place}");
        assert_eq!(w.effects(FakeRead::ID), 1, "{place}");

        let received = provider.received();
        assert_eq!(received.len(), 2, "{place}: two model calls");
        for request in &received {
            assert_eq!(
                request.header("authorization"),
                Some(format!("Bearer {KEY}").as_str())
            );
        }
        let mut sent = Vec::new();
        strings(&received[1].json(), &mut sent);
        assert!(
            sent.iter()
                .any(|text| text == "You are a careful assistant.")
        );
        let mut kept = Vec::new();
        for envelope in &opaque {
            strings(envelope, &mut kept);
        }
        for text in kept.iter().filter(|text| text.as_str() != family.as_str()) {
            assert!(
                sent.contains(text),
                "{place}: opaque state `{text}` did not come back through the ledger"
            );
        }

        // The key went only into the request header: not into the database or its log.
        for file in [w.path.clone(), w.path.with_extension("db-wal")] {
            if let Ok(bytes) = std::fs::read(&file) {
                assert!(
                    !bytes
                        .windows(KEY.len())
                        .any(|window| window == KEY.as_bytes()),
                    "{}",
                    file.display()
                );
            }
        }
    }
}

/// M2 T2.8: a run whose provider is unavailable waits with PROVIDER_UNAVAILABLE before any
/// model operation; it never fails over to another model, and continues once the provider is
/// back.
#[tokio::test]
async fn an_unavailable_provider_makes_the_run_wait_and_never_switch() {
    let w = world(
        "provider-unavailable",
        Acceptance::default(),
        |_, _| {},
        |_, _| Switchable {
            inner: ScriptedModel::new(vec![ok(scripts::text("Done."))]),
            available: AtomicBool::new(false),
        },
    );
    let Drive::Waiting { reason, detail } = w.drive().await else {
        panic!("waits");
    };
    assert_eq!(reason, WaitingReason::ProviderUnavailable);
    assert_eq!(detail["reason"], "the provider `p` is disabled");
    assert_eq!(
        w.count("SELECT COUNT(*) FROM operations"),
        0,
        "no model operation"
    );
    assert!(
        w.engine.gateway().inner.requests().is_empty(),
        "the model was not called"
    );

    w.engine.gateway().available.store(true, Ordering::SeqCst);
    ledger::requeue(&w.database, w.run, event(), w.clock.now()).expect("requeue");
    assert_eq!(w.drive().await, Drive::Succeeded);
    assert_eq!(w.engine.gateway().inner.requests().len(), 1);
}

/// M2 T2.10 (Q19): the data policy's decision is recorded before every model call; a refusal
/// fails the run before any operation exists and the model is never called.
#[tokio::test]
async fn inference_is_egress_decided_and_recorded_before_every_call() {
    let event_payloads = |w: &World<Decided>, kind: &str| -> Vec<Value> {
        let raw = w.raw();
        let mut statement = raw
            .prepare("SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.kind = ?1 ORDER BY e.gseq")
            .expect("query");
        statement
            .query_map([kind], |r| r.get::<_, String>(0))
            .expect("rows")
            .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
            .collect()
    };
    let refused = world(
        "egress-refused",
        Acceptance::default(),
        |_, _| {},
        |_, _| Decided {
            inner: ScriptedModel::new(vec![ok(scripts::text("Done."))]),
            allowed: false,
        },
    );
    let Drive::Failed { reason, .. } = refused.drive().await else {
        panic!("refused");
    };
    assert_eq!(reason, "model_egress_refused");
    assert_eq!(refused.count("SELECT COUNT(*) FROM operations"), 0);
    assert!(
        refused.engine.gateway().inner.requests().is_empty(),
        "nothing was sent"
    );
    let recorded = event_payloads(&refused, "model.egress_refused");
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0]["decision"]["data_class"], "CONFIDENTIAL");

    let allowed = world(
        "egress-allowed",
        Acceptance::default(),
        |_, _| {},
        |_, _| Decided {
            inner: ScriptedModel::new(vec![ok(scripts::text("Done."))]),
            allowed: true,
        },
    );
    assert_eq!(allowed.drive().await, Drive::Succeeded);
    let recorded = event_payloads(&allowed, "model.egress_allowed");
    assert_eq!(recorded.len(), 1, "one decision per model call");
    assert_eq!(recorded[0]["decision"]["localities"], json!(["LOCAL"]));
    assert_eq!(recorded[0]["tainted"], false);
}

/// M2 T2.11: every model call writes a manifest naming each item the request carried, with its
/// slot, version, provenance, taint and data class; the request is built from those items.
#[tokio::test]
async fn every_model_call_writes_a_manifest_naming_each_included_item() {
    let w = scripted(
        "manifest",
        receipts(&["fake.read"]),
        vec![
            ok(scripts::tool_call(
                "c1",
                "fake.read",
                r#"{"path":"q3.txt"}"#,
            )),
            ok(scripts::text("Done: read.")),
        ],
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let raw = w.raw();
    let mut statement = raw
        .prepare("SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref WHERE e.kind = 'context.manifest' ORDER BY e.gseq")
        .expect("query");
    let manifests: Vec<Value> = statement
        .query_map([], |r| r.get::<_, String>(0))
        .expect("rows")
        .map(|text| serde_json::from_str(&text.expect("text")).expect("json"))
        .collect();
    let requests = w.engine.gateway().requests();
    assert_eq!(
        (manifests.len(), requests.len()),
        (2, 2),
        "one manifest per model call"
    );

    for (manifest, request) in manifests.iter().zip(&requests) {
        let items = manifest["items"].as_array().expect("items");
        let ids: Vec<&str> = items
            .iter()
            .map(|item| item["id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids[0], "task.goal", "slot order: the task first");
        assert!(ids.contains(&"agent.system.0"));
        assert!(ids.contains(&"tool.fake.read"));
        assert!(items.iter().all(|item| item["decision"] == "included"));
        assert!(items.iter().all(|item| item["data_class"] == "INTERNAL"));
        let tool = items
            .iter()
            .find(|item| item["id"] == "tool.fake.read")
            .expect("tool");
        assert_eq!(tool["version"], "1", "tools carry their registry version");
        let history = items
            .iter()
            .filter(|item| item["slot"] == "history")
            .count();
        assert_eq!(
            history + 1,
            request.messages.len(),
            "the goal and the history are the messages"
        );
        assert_eq!(
            items.iter().filter(|item| item["slot"] == "tools").count(),
            request.tools.len()
        );
        assert!(manifest["operation_id"].is_string());
        assert!(
            items
                .iter()
                .all(|item| item["version"].as_str().is_some_and(|v| !v.is_empty()))
        );
    }
    let second = manifests[1]["items"].as_array().expect("items");
    let model_turn = second
        .iter()
        .find(|item| item["provenance"] == "model")
        .expect("turn");
    assert_eq!(model_turn["taint"], true, "model output is untrusted");
    let result = second
        .iter()
        .find(|item| item["provenance"] == "tool result")
        .expect("result");
    assert_eq!(result["taint"], true);
    assert_eq!(manifests[1]["tainted"], true);
    assert_eq!(manifests[0]["tainted"], false);
    assert_eq!(manifests[1]["model_step"], 2);
}

#[tokio::test]
async fn a_pinned_skill_enters_every_model_call_after_the_agent_text() {
    let digest = "ab".repeat(32);
    let pin = SkillPin {
        id: "delego/demo-skill".to_string(),
        version: "1.2.3".to_string(),
        digest: digest.clone(),
        procedure: "# Demo

1. Read q3.txt.
"
        .to_string(),
        files: Vec::new(),
        rubric: None,
    };
    let pinned = pin.clone();
    let w = world(
        "skill",
        receipts(&["fake.read"]),
        move |config, _| config.skill = Some(pinned),
        |_, _| {
            ScriptedModel::new(vec![
                ok(scripts::tool_call(
                    "c1",
                    "fake.read",
                    r#"{"path":"q3.txt"}"#,
                )),
                ok(scripts::text("Done.")),
            ])
        },
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
    let requests = w.engine.gateway().requests();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(
            request.system,
            [
                "You are a careful assistant.".to_string(),
                pin.procedure.clone()
            ],
            "the agent text, then the skill's procedure"
        );
    }
    let raw = w.raw();
    let manifest: String = raw
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'context.manifest' ORDER BY e.gseq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("manifest");
    let manifest: Value = serde_json::from_str(&manifest).expect("json");
    let skill = manifest["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == "skill.delego/demo-skill")
        .expect("the skill is in the manifest")
        .clone();
    assert_eq!(skill["slot"], "skills");
    assert_eq!(skill["version"], format!("sha256:{}", &digest[..16]));
    assert_eq!(skill["provenance"], "skill delego/demo-skill@1.2.3");
    assert_eq!(skill["taint"], false);
}

#[tokio::test]
async fn the_reason_of_a_definite_tool_failure_reaches_the_model() {
    let w = scripted(
        "failure-reason",
        Acceptance::default(),
        vec![
            ok(scripts::tool_call(
                "c1",
                "fake.read",
                r#"{"path":"q3.txt"}"#,
            )),
            ok(scripts::text("done")),
        ],
    );
    w.read.inject(Fault::FailBeforeEffect);
    assert_eq!(w.drive().await, Drive::Succeeded);
    let requests = w.engine.gateway().requests();
    let result = requests[1]
        .messages
        .iter()
        .find_map(|message| match message {
            delego_models::Message::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the tool result was sent back");
    let result: Value = serde_json::from_str(&result).expect("json");
    assert_eq!(result["error"], "definite");
    assert_eq!(result["reason"], "injected failure before the effect");
}

/// ADR-033 (M5 T5.1): a tool bound to an account whose token is not stored makes the run wait
/// with CONNECTION_REQUIRED, naming the operation, its step, the account and why. Only the
/// person's new token (Core's `account_ready`) queues it again; the step then asks for a new
/// decision and, still without a token, waits for the account again. Nothing reaches the tool.
#[tokio::test]
async fn a_run_waits_for_its_account_and_asks_again_after_a_new_token() {
    let account = ConnectionId::new(&mut SystemIds);
    let w = world(
        "account",
        receipts(&["fake.write_idempotent"]),
        |config, _| {
            config.connections.insert(
                "fake.write_idempotent".to_string(),
                ConnectionConfig {
                    connection_id: account.to_string(),
                    credential: "delego/account/engine-test".to_string(),
                    destination: Some("owner/repository".to_string()),
                },
            );
        },
        |_, _| {
            ScriptedModel::new([
                ok(scripts::tool_call("c1", "fake.write_idempotent", WRITE)),
                ok(scripts::text("Done.")),
            ])
        },
    );
    let workspace: WorkspaceId = ledger::first_workspace(&w.database.reader().expect("reader"))
        .expect("read")
        .expect("workspace")
        .parse()
        .expect("id");
    ledger::add_account(
        &w.database,
        workspace,
        ledger::NewAccount {
            id: account,
            name: "engine-test".to_string(),
            connector: "connector-a".to_string(),
            destination: "owner/repository".to_string(),
        },
        event(),
        w.clock.now(),
    )
    .expect("account");

    let Drive::Waiting {
        reason: WaitingReason::Approval,
        detail,
    } = w.drive().await
    else {
        panic!("the write waits for approval");
    };
    w.approve(&detail, ApprovalDecision::Approved);
    let Drive::Waiting { reason, detail } = w.drive().await else {
        panic!("the run waits");
    };
    assert_eq!(reason, WaitingReason::ConnectionRequired);
    assert_eq!(detail["account"], account.to_string().as_str());
    assert_eq!(detail["step_key"], "tool-1-0");
    assert!(
        detail["reason"]
            .as_str()
            .unwrap_or("")
            .contains("not stored"),
        "{detail}"
    );
    assert_eq!(w.status(), RunStatus::Waiting);

    let operation = detail["operation"]
        .as_str()
        .expect("operation")
        .parse()
        .expect("id");
    ledger::account_ready(
        &w.database,
        w.run,
        operation,
        event(),
        event(),
        w.clock.now(),
    )
    .expect("the person's new token");
    let Drive::Waiting {
        reason: WaitingReason::Approval,
        detail,
    } = w.drive().await
    else {
        panic!("authority is decided again");
    };
    w.approve(&detail, ApprovalDecision::Approved);
    let Drive::Waiting { reason, .. } = w.drive().await else {
        panic!("still no token");
    };
    assert_eq!(reason, WaitingReason::ConnectionRequired);
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 0);
}

// --- External audit F1 (M5 T5.15): the lease is kept while a call is awaited. ---

fn lease_claims<G: ModelGateway>(w: &World<G>) -> i64 {
    w.count("SELECT count(*) FROM events WHERE kind = 'run.lease_claimed'")
}

fn set_clock(w: &World<LongFirstCall>) {
    assert!(
        w.engine.gateway().clock.set(w.clock.clone()).is_ok(),
        "the clock is set once"
    );
}

#[tokio::test]
async fn a_model_call_longer_than_the_lease_keeps_it() {
    let w = world(
        "long-model-call",
        Acceptance::default(),
        |_, _| {},
        |_, _| LongFirstCall {
            inner: ScriptedModel::new([ok(scripts::text("Done after a long think."))]),
            clock: OnceLock::new(),
            taken: None,
            calls: AtomicUsize::new(0),
        },
    );
    set_clock(&w);
    let result = w.engine.drive(w.run).await;
    assert!(
        matches!(result, Ok(Drive::Succeeded)),
        "the run goes on after a call of {} s: {result:?}",
        LONG_CALL_STEPS * LONG_CALL_STEP_MS / 1000
    );
    assert_eq!(lease_claims(&w), 1, "one claim, never taken again");
}

#[tokio::test]
async fn a_tool_call_longer_than_the_lease_keeps_it() {
    let w = scripted(
        "long-tool-call",
        receipts(&["test.long_call"]),
        vec![
            ok(scripts::tool_call("c1", "test.long_call", "{}")),
            ok(scripts::text("Done.")),
        ],
    );
    let result = w.engine.drive(w.run).await;
    assert!(
        matches!(result, Ok(Drive::Succeeded)),
        "the run goes on after a long tool call: {result:?}"
    );
    assert_eq!(lease_claims(&w), 1);
}

#[tokio::test]
async fn a_lease_lost_during_a_call_stops_the_run_before_any_new_dispatch() {
    let w = world(
        "lease-taken",
        Acceptance::default(),
        |_, _| {},
        |database, run| LongFirstCall {
            inner: ScriptedModel::new([
                ok(scripts::tool_call("c1", "fake.read", r#"{"path":"a"}"#)),
                ok(scripts::text("done")),
            ]),
            clock: OnceLock::new(),
            taken: Some((database, run)),
            calls: AtomicUsize::new(0),
        },
    );
    set_clock(&w);
    let result = w.engine.drive(w.run).await;
    assert!(
        matches!(
            result,
            Err(EngineError::Ledger(
                ledger::LedgerError::LeaseLost | ledger::LedgerError::StaleFence { .. }
            ))
        ),
        "worker-b owns the run now: {result:?}"
    );
    assert_eq!(
        w.effects(FakeRead::ID),
        0,
        "nothing dispatched after the loss"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE kind = 'TOOL'"),
        0
    );
    let holder = ledger::lease_holder(&w.raw(), w.run).expect("holder");
    assert_eq!(holder.map(|(owner, _)| owner).as_deref(), Some("worker-b"));
}

// --- External audit F5 (M5 T5.5): a call's context budget comes from the pinned model. ---

/// A model pin with a configured context window, for a scripted model.
fn pinned_with_window(window: Option<u32>) -> delego_runtime::ModelPin {
    delego_runtime::ModelPin {
        provider: "p".to_string(),
        model: "m".to_string(),
        protocol: None,
        adapter_version: None,
        profile_version: None,
        context_window: window,
    }
}

fn context_refusal(w: &World<ScriptedModel>) -> String {
    let raw = w.raw();
    raw.query_row(
        "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1 AND e.kind = 'context.too_long'",
        [w.run.to_string()],
        |r| r.get::<_, String>(0),
    )
    .expect("a context.too_long event")
}

#[tokio::test]
async fn a_call_over_the_pinned_models_context_window_fails_before_anything_is_sent() {
    // 1,500 tokens of window, 1,000 kept for the answer: 500 for the context.
    let w = world(
        "small-window",
        Acceptance::default(),
        |config, _| {
            config.model = Some(pinned_with_window(Some(1_500)));
            config.budgets.max_output_tokens = 1_000;
            config.system = vec!["Read the documents carefully. ".repeat(100)];
        },
        |_, _| ScriptedModel::new([ok(scripts::text("never asked"))]),
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { ref reason, .. } if reason == "context_too_long")
    );
    assert!(w.engine.gateway().requests().is_empty(), "nothing was sent");
    let refusal = context_refusal(&w);
    assert!(refusal.contains("budget is 500"), "{refusal}");
}

#[tokio::test]
async fn a_model_with_no_configured_window_gets_the_conservative_default() {
    // About 33,000 tokens of system text: within today's fixed 120,000, over the default window
    // of 32,000 (less the 1,000 kept for the answer).
    let w = world(
        "default-window",
        Acceptance::default(),
        |config, _| {
            config.model = Some(pinned_with_window(None));
            config.budgets.max_output_tokens = 1_000;
            config.system = vec!["x".repeat(132_000)];
        },
        |_, _| ScriptedModel::new([ok(scripts::text("never asked"))]),
    );
    assert!(
        matches!(w.drive().await, Drive::Failed { ref reason, .. } if reason == "context_too_long")
    );
    assert!(w.engine.gateway().requests().is_empty(), "nothing was sent");
    let refusal = context_refusal(&w);
    assert!(refusal.contains("budget is 31000"), "{refusal}");

    // A window configured larger lets the same call through.
    let w = world(
        "large-window",
        Acceptance::default(),
        |config, _| {
            config.model = Some(pinned_with_window(Some(128_000)));
            config.budgets.max_output_tokens = 1_000;
            config.system = vec!["x".repeat(132_000)];
        },
        |_, _| ScriptedModel::new([ok(scripts::text("Done."))]),
    );
    assert_eq!(w.drive().await, Drive::Succeeded);
}
