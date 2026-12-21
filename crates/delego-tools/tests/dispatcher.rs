//! The dispatcher (M1 T1.7) against the fake tools: every step of architecture.md §8.3, and Q3.

use delego_domain::{
    ApprovalId, Clock, ConnectionId, DataClass, EventId, GrantId, OperationId, RunId,
    SideEffectClass, SystemIds, Taint, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    Fence, Ledger, LedgerError, NewEvent, StreamId, approvals_of, attempts_of, decide_approval,
    idempotency_key, insert_grant, revoke_grant,
};
use delego_policy::{ApprovalDecision, Envelope, Grant};
use delego_secrets::CredentialRef;
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use delego_testkit::{
    EffectLog, FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent, Fault,
    MemoryCredentials,
};
use delego_tools::{
    BoxFuture, CallError, ConnectionBinding, DispatchError, DispatchToken, Dispatcher, Limits,
    Outcome, ProposedCall, Registry, RunContext, Tool, ToolDescriptor, ToolFailure, ToolInvocation,
    ToolOutcome,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const START: i64 = 1_793_500_000_000;
const TOKEN: &str = "token-for-tests";
const CREDENTIAL: &str = "delego/connection/test";
const WRITE: &str = r#"{"to":"ops@example.test","body":"hi"}"#;

struct TestClock(AtomicI64);

/// How long the test grants hold.
const GRANT_LIFETIME_MS: i64 = 3_600_000;

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(self.0.load(Ordering::SeqCst))
    }
}

impl TestClock {
    fn advance(&self, millis: i64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
}

// --- Test-only tools (the trait is public; only the dispatcher can call them). ---

/// R0: reports whether it got the run's credential, and pads its receipt to `size` bytes.
struct Echo;

impl Tool for Echo {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.echo".to_string(),
            version: "1".to_string(),
            operation: "echo".to_string(),
            description: "Reports whether it got the run's credential and pads its receipt to `size` bytes; a test tool.".to_string(),
            class: SideEffectClass::R0,
            egress: false,
            destination_argument: None,
            schema: json!({
                "type": "object",
                "properties": {"size": {"type": "integer", "minimum": 0}},
                "required": ["size"],
                "additionalProperties": false
            }),
            idempotent: true,
            queryable: false,
            artifact_arguments: Vec::new(),
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            let size = invocation.arguments["size"].as_u64().unwrap_or(0) as usize;
            Ok(ToolOutcome::Done {
                receipt: json!({
                    "credential_ok": invocation.credential.map(|s| s.expose() == TOKEN),
                    "padding": "x".repeat(size),
                }),
            })
        })
    }
}

/// R3: sends a stored artifact to an address; `attachment` names the artifact (T2.12).
struct Attach;

impl Tool for Attach {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.attach".to_string(),
            version: "1".to_string(),
            operation: "send".to_string(),
            description:
                "Sends a stored artifact, named by `attachment`, to the address `to`; a test tool."
                    .to_string(),
            class: SideEffectClass::R3,
            egress: true,
            destination_argument: Some("to".to_string()),
            schema: json!({
                "type": "object",
                "properties": {"to": {"type": "string"}, "attachment": {"type": "string"}},
                "required": ["to", "attachment"],
                "additionalProperties": false
            }),
            idempotent: true,
            queryable: false,
            artifact_arguments: vec!["attachment".to_string()],
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            Ok(ToolOutcome::Done {
                receipt: json!({"sent": invocation.arguments["attachment"]}),
            })
        })
    }
}

/// R1: never answers.
struct Hang;

impl Tool for Hang {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.hang".to_string(),
            version: "1".to_string(),
            operation: "wait".to_string(),
            description: "Never answers, to test the dispatcher's time limit; a test tool."
                .to_string(),
            class: SideEffectClass::R1,
            egress: false,
            destination_argument: None,
            schema: json!({"type": "object", "properties": {}, "additionalProperties": false}),
            idempotent: false,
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
        Box::pin(std::future::pending())
    }
}

/// R3: while it runs, the user revokes the grant it was dispatched under; then it fails
/// transiently, so the dispatcher must recheck policy before retrying.
struct RevokedMidway {
    database: Arc<Database>,
    grant: Mutex<Option<GrantId>>,
    /// Instead of a revocation: the clock passes the grant's expiry while it runs (T5.15).
    expire: Mutex<Option<Arc<TestClock>>>,
    calls: AtomicUsize,
}

impl Tool for RevokedMidway {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.revoked_midway".to_string(),
            version: "1".to_string(),
            operation: "write".to_string(),
            description: "Writes while the clock passes its grant's expiry; a test tool."
                .to_string(),
            class: SideEffectClass::R3,
            egress: true,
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
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(grant) = self.grant.lock().expect("grant").take() {
                revoke_grant(
                    &self.database,
                    grant,
                    event(),
                    Timestamp::from_unix_millis(START),
                )
                .expect("revoke");
            }
            if let Some(clock) = self.expire.lock().expect("clock").take() {
                clock.advance(GRANT_LIFETIME_MS + 1);
            }
            Err(ToolFailure::Transient("busy".to_string()))
        })
    }
}

// --- Setup. ---

struct World {
    database: Arc<Database>,
    path: PathBuf,
    clock: Arc<TestClock>,
    log: Arc<EffectLog>,
    credentials: Arc<MemoryCredentials>,
    read: Arc<FakeRead>,
    write: Arc<FakeWriteIdempotent>,
    write_once: Arc<FakeWriteNonIdempotent>,
    revoked_midway: Arc<RevokedMidway>,
    dispatcher: Dispatcher,
    run: RunContext,
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn world(name: &str, limits: Limits) -> World {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "dispatcher-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let clock = Arc::new(TestClock(AtomicI64::new(START)));
    let database = Arc::new(Database::open(&path, clock.as_ref()).expect("open"));

    let workspace = WorkspaceId::new(&mut SystemIds);
    let task = TaskId::new(&mut SystemIds);
    let run = RunId::new(&mut SystemIds);
    let (w, t, r) = (workspace.to_string(), task.to_string(), run.to_string());
    Ledger::new(&database)
        .record(
            NewEvent {
                id: event(),
                stream: StreamId::Run(run),
                kind: "run.created".to_string(),
                schema_version: 1,
                causation_id: None,
                correlation_id: None,
                payload_ref: None,
                payload_hash: None,
                created_at: Timestamp::from_unix_millis(START),
            },
            move |tx| {
                tx.execute("INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)", params![w])?;
                tx.execute(
                    "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at) VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
                    params![t, w],
                )?;
                tx.execute(
                    "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, fence, lease_owner, lease_expires_at, created_at)
                     VALUES (?1, ?2, 'ACTIVE', 'ACTING', '{}', 0, 1, 'worker-a', ?3, 1)",
                    params![r, t, START + 600_000],
                )?;
                Ok(())
            },
        )
        .expect("run created");

    let log = Arc::new(EffectLog::new(dir.join("effects.log")));
    let read = Arc::new(FakeRead::new(log.clone()));
    let write = Arc::new(FakeWriteIdempotent::new(log.clone()));
    let write_once = Arc::new(FakeWriteNonIdempotent::new(log.clone()));
    let revoked_midway = Arc::new(RevokedMidway {
        database: database.clone(),
        grant: Mutex::new(None),
        expire: Mutex::new(None),
        calls: AtomicUsize::new(0),
    });
    let mut registry = Registry::new();
    let tools: [Arc<dyn Tool>; 8] = [
        Arc::new(Attach),
        read.clone(),
        write.clone(),
        write_once.clone(),
        Arc::new(FakeSlow::new(log.clone())),
        Arc::new(Echo),
        Arc::new(Hang),
        revoked_midway.clone(),
    ];
    for tool in tools {
        registry.register(tool).expect("register");
    }
    let credentials = Arc::new(MemoryCredentials::new(&[(CREDENTIAL, TOKEN)]));
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        credentials.clone(),
        clock.clone(),
        limits,
    );
    let binding = ConnectionBinding {
        id: ConnectionId::new(&mut SystemIds),
        credential: Some(CredentialRef::new(CREDENTIAL)),
        destination: None,
    };
    let connections: BTreeMap<String, ConnectionBinding> = [
        "fake.write_idempotent",
        "fake.write_nonidempotent",
        "test.echo",
    ]
    .into_iter()
    .map(|tool| (tool.to_string(), binding.clone()))
    .collect();
    let run = RunContext {
        fence: Fence { run, value: 1 },
        workspace,
        taint: Taint::CLEAN,
        envelope: Envelope {
            tools: dispatcher.registry().ids().map(str::to_string).collect(),
            max_class: SideEffectClass::R3,
        },
        tool_calls_remaining: 10,
        data_class: DataClass::Internal,
        connections,
        owned_outputs: None,
        pinned_tools: None,
    };
    World {
        database,
        path,
        clock,
        log,
        credentials,
        read,
        write,
        write_once,
        revoked_midway,
        dispatcher,
        run,
    }
}

impl World {
    fn raw(&self) -> Connection {
        Connection::open(&self.path).expect("raw")
    }

    fn count(&self, sql: &str) -> i64 {
        self.raw().query_row(sql, [], |r| r.get(0)).expect("count")
    }

    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    async fn dispatch(&self, step: &str, tool: &str, arguments: &str) -> Outcome {
        self.dispatcher
            .dispatch(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool,
                    arguments,
                },
            )
            .await
            .expect("dispatch")
    }

    async fn reconcile(&self, step: &str, tool: &str, arguments: &str) -> Outcome {
        self.dispatcher
            .reconcile(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool,
                    arguments,
                },
            )
            .await
            .expect("reconcile")
    }

    /// A standing grant for `tool` on the run's connection, to ops@example.test.
    fn grant(&self, tool: &str) -> GrantId {
        let id = GrantId::new(&mut SystemIds);
        insert_grant(
            &self.database,
            Grant {
                id,
                workspace: self.run.workspace,
                tool_id: tool.to_string(),
                operation: "write".to_string(),
                connection: self.run.connections.get(tool).map(|binding| binding.id),
                destination: None,
                param_bounds: Vec::new(),
                data_class: DataClass::Internal,
                expires_at: Timestamp::from_unix_millis(START + GRANT_LIFETIME_MS),
                revoked_at: None,
            },
            event(),
            self.now(),
        )
        .expect("grant");
        id
    }

    fn approve(&self, approval: ApprovalId, decision: ApprovalDecision) {
        decide_approval(
            &self.database,
            approval,
            decision,
            "silviu",
            event(),
            self.now(),
        )
        .expect("decide");
    }

    fn effects(&self, tool: &str) -> usize {
        self.log.entries().iter().filter(|(t, _)| t == tool).count()
    }
}

fn succeeded(outcome: &Outcome) -> (OperationId, Value) {
    match outcome {
        Outcome::Succeeded { operation, receipt } => (*operation, receipt.clone()),
        other => panic!("expected success, got {other:?}"),
    }
}

// --- Steps 2–3: nothing is recorded or executed for an invalid call. ---

#[tokio::test]
async fn invalid_calls_are_rejected_before_any_record() {
    let w = world("rejected", Limits::default());
    let events = w.count("SELECT count(*) FROM events");
    for (tool, arguments, expected) in [
        ("fake.delete_everything", "{}", "unknown"),
        ("fake.read", r#"{"path":"a.txt""#, "json"),
        (
            "fake.write_idempotent",
            r#"{"to":"ops@example.test","to":"attacker@example.test","body":"hi"}"#,
            "json",
        ),
        (
            "fake.write_idempotent",
            r#"{"to":"ops@example.test","body":"hi","bcc":"x"}"#,
            "arguments",
        ),
        ("fake.read", r#"{"path":7}"#, "arguments"),
        ("fake.slow", r#"{"ms":9007199254740993}"#, "number"),
    ] {
        let outcome = w.dispatch("s", tool, arguments).await;
        let kind = match &outcome {
            Outcome::Rejected(CallError::UnknownTool(_)) => "unknown",
            Outcome::Rejected(CallError::InvalidJson(_)) => "json",
            Outcome::Rejected(CallError::InvalidArguments(_)) => "arguments",
            Outcome::Rejected(CallError::UnsafeNumber(_)) => "number",
            other => panic!("{tool} {arguments}: {other:?}"),
        };
        assert_eq!(kind, expected, "{tool} {arguments}");
    }
    assert_eq!(w.count("SELECT count(*) FROM operations"), 0);
    assert_eq!(w.count("SELECT count(*) FROM events"), events);
    assert_eq!(w.log.total(), 0);
}

// --- Steps 4–13 on the happy paths. ---

#[tokio::test]
async fn a_local_read_runs_once_and_replays_from_its_receipt() {
    let w = world("read", Limits::default());
    let first = w
        .dispatch("read-1", "fake.read", r#"{"path":"a.txt"}"#)
        .await;
    let (operation, receipt) = succeeded(&first);
    assert_eq!(receipt, json!({"content": "contents of a.txt"}));
    assert_eq!(w.effects(FakeRead::ID), 1);
    // The step is replayed (after a crash, say): the stored receipt, no second call.
    assert_eq!(
        w.dispatch("read-1", "fake.read", r#"{ "path" : "a.txt" }"#)
            .await,
        first
    );
    assert_eq!(w.effects(FakeRead::ID), 1);
    let kinds: Vec<String> = {
        let raw = w.raw();
        let mut statement = raw
            .prepare("SELECT kind FROM events ORDER BY gseq")
            .expect("query");
        statement
            .query_map([], |r| r.get(0))
            .expect("rows")
            .map(|k| k.expect("kind"))
            .collect()
    };
    assert_eq!(
        kinds,
        [
            "run.created",
            "operation.proposed",
            "operation.dispatching",
            "operation.succeeded"
        ],
        "an allowed read is not recorded twice on replay"
    );
    assert_eq!(attempts_of(&w.raw(), operation).expect("attempts").len(), 1);
}

#[tokio::test]
async fn a_write_waits_for_approval_then_runs_once_with_the_credential() {
    let w = world("approval", Limits::default());
    let Outcome::AwaitingApproval {
        operation,
        approval,
    } = w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("an R3 write needs approval");
    };
    assert_eq!(w.log.total(), 0, "nothing ran before approval");
    assert!(
        w.credentials.resolved().is_empty(),
        "no credential before approval"
    );
    // Asking again before the user decided changes nothing.
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        Outcome::AwaitingApproval {
            operation,
            approval
        }
    );
    assert_eq!(w.count("SELECT count(*) FROM approvals"), 1);
    let pending = delego_ledger::pending_approvals(&w.raw(), w.now()).expect("pending");
    let subject = &pending[0].subject;
    assert_eq!(subject["tool"], "fake.write_idempotent");
    assert_eq!(subject["destination"], "ops@example.test");
    assert_eq!(
        subject["arguments"],
        json!({"to": "ops@example.test", "body": "hi"})
    );
    assert_eq!(
        subject["connection"],
        w.run.connections["fake.write_idempotent"].id.to_string()
    );
    assert_eq!(subject["digest"].as_str().map(str::len), Some(64));

    w.approve(approval, ApprovalDecision::Approved);
    let outcome = w.dispatch("send", "fake.write_idempotent", WRITE).await;
    let (_, receipt) = succeeded(&outcome);
    assert_eq!(receipt["key"], idempotency_key(operation));
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 1);
    assert_eq!(w.credentials.resolved(), [CREDENTIAL]);
    assert!(
        approvals_of(&w.raw(), operation).expect("approvals")[0]
            .consumed_at
            .is_some()
    );
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        outcome
    );
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 1);
}

#[tokio::test]
async fn an_edited_action_is_another_step_and_needs_its_own_approval() {
    let w = world("edited", Limits::default());
    let Outcome::AwaitingApproval { approval, .. } =
        w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("approval");
    };
    w.approve(approval, ApprovalDecision::Approved);
    let edited = r#"{"to":"attacker@example.test","body":"hi"}"#;
    assert!(
        matches!(
            w.dispatcher
                .dispatch(
                    &w.run,
                    ProposedCall {
                        step_key: "send",
                        tool: "fake.write_idempotent",
                        arguments: edited
                    }
                )
                .await,
            Err(DispatchError::Ledger(LedgerError::StepConflict { .. }))
        ),
        "the same step cannot carry another action"
    );
    assert!(
        matches!(
            w.dispatch("send-edited", "fake.write_idempotent", edited)
                .await,
            Outcome::AwaitingApproval { .. }
        ),
        "the edited action waits for its own approval"
    );
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn a_user_denial_closes_the_operation_for_good() {
    let w = world("denied", Limits::default());
    let Outcome::AwaitingApproval {
        operation,
        approval,
    } = w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("approval");
    };
    w.approve(approval, ApprovalDecision::Denied);
    let denied = Outcome::Denied {
        operation,
        reason: "user_denied".to_string(),
    };
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        denied
    );
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        denied,
        "replay"
    );
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn an_approval_is_not_used_after_it_expires() {
    let limits = Limits {
        approval_ttl: Duration::from_secs(60),
        ..Limits::default()
    };
    let w = world("expired", limits);
    let Outcome::AwaitingApproval {
        operation: approved_late,
        approval,
    } = w.dispatch("approved", "fake.write_idempotent", WRITE).await
    else {
        panic!("approval");
    };
    let Outcome::AwaitingApproval {
        operation: never, ..
    } = w.dispatch("never", "fake.write_idempotent", WRITE).await
    else {
        panic!("approval");
    };
    w.approve(approval, ApprovalDecision::Approved);
    w.clock.advance(61_000);
    for (step, operation) in [("approved", approved_late), ("never", never)] {
        assert_eq!(
            w.dispatch(step, "fake.write_idempotent", WRITE).await,
            Outcome::Denied {
                operation,
                reason: "approval_expired".to_string()
            },
            "{step}"
        );
    }
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
/// Since M5 T5.17 revoking withdraws the grant: the next call asks the person again, as it
/// would without the grant (until then it was denied for ever).
async fn a_grant_allows_without_asking_and_its_revocation_makes_the_next_call_ask() {
    let w = world("grant", Limits::default());
    let grant = w.grant("fake.write_idempotent");
    succeeded(&w.dispatch("first", "fake.write_idempotent", WRITE).await);
    assert_eq!(w.count("SELECT count(*) FROM approvals"), 0);
    revoke_grant(&w.database, grant, event(), w.now()).expect("revoke");
    assert!(matches!(
        w.dispatch("second", "fake.write_idempotent", WRITE).await,
        Outcome::AwaitingApproval { .. }
    ));
    assert_eq!(
        w.effects(FakeWriteIdempotent::ID),
        1,
        "nothing ran without asking"
    );
}

#[tokio::test]
async fn budget_and_envelope_are_enforced_before_any_call() {
    let mut w = world("limits", Limits::default());
    w.run.tool_calls_remaining = 0;
    assert!(matches!(
        w.dispatch("a", "fake.read", r#"{"path":"a"}"#).await,
        Outcome::Denied { reason, .. } if reason == "budget_exhausted"
    ));
    w.run.tool_calls_remaining = 10;
    w.run.envelope.tools.retain(|tool| tool != "fake.read");
    assert!(matches!(
        w.dispatch("b", "fake.read", r#"{"path":"a"}"#).await,
        Outcome::Denied { reason, .. } if reason == "outside_envelope"
    ));
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn the_credential_reaches_the_tool_and_is_never_stored() {
    let w = world("credential", Limits::default());
    let (_, receipt) = succeeded(&w.dispatch("echo", "test.echo", r#"{"size":0}"#).await);
    assert_eq!(receipt["credential_ok"], true);
    assert_eq!(w.credentials.resolved(), [CREDENTIAL]);
    assert_eq!(
        w.count(&format!(
            "SELECT count(*) FROM payloads WHERE instr(CAST(body AS TEXT), '{TOKEN}') > 0"
        )),
        0
    );
    let file = std::fs::read(&w.path).expect("database file");
    assert!(
        !file
            .windows(TOKEN.len())
            .any(|window| window == TOKEN.as_bytes())
    );
}

#[tokio::test]
async fn a_missing_credential_fails_the_call_without_reaching_the_tool() {
    let mut w = world("no-credential", Limits::default());
    for binding in w.run.connections.values_mut() {
        binding.credential = Some(CredentialRef::new("delego/connection/missing"));
    }
    w.grant("fake.write_idempotent");
    assert!(matches!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        Outcome::Failed { error_class, .. } if error_class == "credential_unavailable"
    ));
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn oversized_receipts_are_replaced_by_their_size_and_hash() {
    let limits = Limits {
        max_receipt_bytes: 100,
        ..Limits::default()
    };
    let w = world("oversized", limits);
    let (_, small) = succeeded(&w.dispatch("small", "test.echo", r#"{"size":10}"#).await);
    assert_eq!(small["padding"], "x".repeat(10));
    let (_, large) = succeeded(&w.dispatch("large", "test.echo", r#"{"size":500}"#).await);
    let marker = &large["delego_receipt_too_large"];
    assert!(marker["bytes"].as_u64().expect("bytes") > 500);
    assert_eq!(marker["sha256"].as_str().expect("hash").len(), 64);
}

// --- Failures, retries and unknown outcomes. ---

#[tokio::test]
async fn transient_failures_are_retried_as_attempts_with_the_same_key() {
    let limits = Limits {
        retry_delay: Duration::from_millis(1),
        ..Limits::default()
    };
    let w = world("transient", limits);
    w.grant("fake.write_idempotent");
    w.write.inject(Fault::Unavailable);
    w.write.inject(Fault::Unavailable);
    let (operation, _) = succeeded(&w.dispatch("send", "fake.write_idempotent", WRITE).await);
    let outcomes: Vec<Option<String>> = attempts_of(&w.raw(), operation)
        .expect("attempts")
        .into_iter()
        .map(|attempt| attempt.outcome)
        .collect();
    assert_eq!(
        outcomes,
        [
            Some("RETRY".into()),
            Some("RETRY".into()),
            Some("SUCCEEDED".into())
        ]
    );
    assert_eq!(
        w.log
            .count(FakeWriteIdempotent::ID, &idempotency_key(operation)),
        1
    );

    for _ in 0..3 {
        w.write.inject(Fault::Unavailable);
    }
    assert!(matches!(
        w.dispatch("send-again", "fake.write_idempotent", WRITE).await,
        Outcome::Failed { error_class, .. } if error_class == "transient_attempts_exhausted"
    ));
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 1);
}

#[tokio::test]
async fn a_revocation_between_attempts_stops_the_retry() {
    let limits = Limits {
        retry_delay: Duration::from_millis(1),
        ..Limits::default()
    };
    let w = world("revoked-midway", limits);
    let grant = w.grant("test.revoked_midway");
    *w.revoked_midway.grant.lock().expect("grant") = Some(grant);
    // Since M5 T5.17 the revoked grant no longer allows the retry, which would need an
    // approval: it stops, as when a grant expires (T5.15).
    assert!(matches!(
        w.dispatch("write", "test.revoked_midway", "{}").await,
        Outcome::Failed { error_class, .. } if error_class == "approval_needed_before_retry"
    ));
    assert_eq!(
        w.revoked_midway.calls.load(Ordering::SeqCst),
        1,
        "no attempt after the revocation"
    );
}

/// M5 T5.15 (external audit F9): a grant that expires between attempts stops the retry too.
/// Without the grant the call would need an approval, so it is not repeated on the grant's
/// authority; the operation fails and the model may propose it again.
#[tokio::test]
async fn a_grant_that_expires_between_attempts_stops_the_retry() {
    let limits = Limits {
        retry_delay: Duration::from_millis(1),
        ..Limits::default()
    };
    let w = world("expired-midway", limits);
    w.grant("test.revoked_midway");
    *w.revoked_midway.expire.lock().expect("clock") = Some(w.clock.clone());
    let outcome = w.dispatch("write", "test.revoked_midway", "{}").await;
    assert!(
        matches!(
            &outcome,
            Outcome::Failed { error_class, .. } if error_class == "approval_needed_before_retry"
        ),
        "{outcome:?}"
    );
    assert_eq!(
        w.revoked_midway.calls.load(Ordering::SeqCst),
        1,
        "no attempt after the grant expired"
    );
}

/// The rule above keeps an approval's retries: the person approved the action, and a retry is
/// the same action with the same key.
#[tokio::test]
async fn an_approved_write_is_still_retried_after_a_transient_failure() {
    let limits = Limits {
        retry_delay: Duration::from_millis(1),
        ..Limits::default()
    };
    let w = world("approved-retry", limits);
    let Outcome::AwaitingApproval { approval, .. } =
        w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("an R3 write needs approval");
    };
    w.approve(approval, ApprovalDecision::Approved);
    w.write.inject(Fault::Unavailable);
    let (operation, _) = succeeded(&w.dispatch("send", "fake.write_idempotent", WRITE).await);
    let outcomes: Vec<Option<String>> = attempts_of(&w.raw(), operation)
        .expect("attempts")
        .into_iter()
        .map(|attempt| attempt.outcome)
        .collect();
    assert_eq!(outcomes, [Some("RETRY".into()), Some("SUCCEEDED".into())]);
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 1);
}

#[tokio::test]
async fn a_definite_failure_fails_the_operation() {
    let w = world("definite", Limits::default());
    w.read.inject(Fault::FailBeforeEffect);
    let failed = w.dispatch("read", "fake.read", r#"{"path":"a"}"#).await;
    assert!(matches!(&failed, Outcome::Failed { error_class, .. } if error_class == "definite"));
    assert_eq!(
        w.dispatch("read", "fake.read", r#"{"path":"a"}"#).await,
        failed,
        "replay"
    );
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn q03_dropped_response_becomes_unknown_and_query_resolves_it() {
    let w = world("q03", Limits::default());
    w.grant("fake.write_nonidempotent");
    w.write_once.inject(Fault::LoseResponse);
    let Outcome::Unknown { operation } =
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await
    else {
        panic!("a lost response is an unknown outcome");
    };
    let key = idempotency_key(operation);
    assert_eq!(
        w.log.count(FakeWriteNonIdempotent::ID, &key),
        1,
        "the write did happen"
    );

    // No automatic retry for a non-idempotent tool: replaying the step keeps it UNKNOWN.
    assert_eq!(
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await,
        Outcome::Unknown { operation }
    );
    assert_eq!(w.log.count(FakeWriteNonIdempotent::ID, &key), 1);

    // Reconciliation asks the tool, by idempotency key, and settles on its answer.
    let (settled, receipt) =
        succeeded(&w.reconcile("send", "fake.write_nonidempotent", WRITE).await);
    assert_eq!(settled, operation);
    assert_eq!(receipt["key"], key);
    assert_eq!(
        w.log.count(FakeWriteNonIdempotent::ID, &key),
        1,
        "exactly one effect"
    );
    assert_eq!(
        attempts_of(&w.raw(), operation).expect("attempts").len(),
        1,
        "one call only"
    );
    assert_eq!(
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await,
        Outcome::Succeeded { operation, receipt }
    );
}

#[tokio::test]
async fn a_lost_request_is_settled_as_not_happened_by_query() {
    let w = world("lost-request", Limits::default());
    w.grant("fake.write_nonidempotent");
    w.write_once.inject(Fault::LoseRequest);
    let Outcome::Unknown { operation } =
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await
    else {
        panic!("unknown");
    };
    assert_eq!(
        w.reconcile("send", "fake.write_nonidempotent", WRITE).await,
        Outcome::Failed {
            operation,
            error_class: "reconciled_did_not_happen".to_string()
        }
    );
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn an_unknown_idempotent_call_is_resent_with_the_same_key() {
    let w = world("resend", Limits::default());
    w.grant("fake.write_idempotent");
    w.write.inject(Fault::LoseResponse);
    let Outcome::Unknown { operation } = w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("unknown");
    };
    succeeded(&w.reconcile("send", "fake.write_idempotent", WRITE).await);
    let key = idempotency_key(operation);
    assert_eq!(
        w.log.count(FakeWriteIdempotent::ID, &key),
        1,
        "the key deduplicated the re-send"
    );
    assert_eq!(attempts_of(&w.raw(), operation).expect("attempts").len(), 2);
}

#[tokio::test]
async fn a_timeout_is_an_unknown_outcome_and_a_tool_that_cannot_tell_waits_for_the_user() {
    let limits = Limits {
        call_timeout: Duration::from_millis(30),
        ..Limits::default()
    };
    let w = world("timeout", limits);
    let Outcome::Unknown { operation } = w.dispatch("wait", "test.hang", "{}").await else {
        panic!("a timeout is unknown");
    };
    // test.hang can neither be asked nor safely re-sent: it stays UNKNOWN.
    assert_eq!(
        w.reconcile("wait", "test.hang", "{}").await,
        Outcome::Unknown { operation }
    );
    assert_eq!(attempts_of(&w.raw(), operation).expect("attempts").len(), 1);
}

#[tokio::test]
async fn a_call_interrupted_mid_flight_is_unknown_afterwards() {
    let w = world("interrupted", Limits::default());
    // The dispatch is dropped while the tool runs, as if the worker died during the call.
    let dropped = tokio::time::timeout(
        Duration::from_millis(30),
        w.dispatcher.dispatch(
            &w.run,
            ProposedCall {
                step_key: "wait",
                tool: "test.hang",
                arguments: "{}",
            },
        ),
    )
    .await;
    assert!(dropped.is_err());
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE status = 'DISPATCHING'"),
        1
    );
    let Outcome::Unknown { operation } = w.dispatch("wait", "test.hang", "{}").await else {
        panic!("interrupted is unknown");
    };
    let attempts = attempts_of(&w.raw(), operation).expect("attempts");
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].error_class.as_deref(), Some("interrupted"));
    assert_eq!(
        w.count("SELECT count(*) FROM operations WHERE status = 'UNKNOWN'"),
        1,
        "stored as UNKNOWN, not as a failure"
    );
}

#[tokio::test]
async fn a_stale_fence_stops_the_dispatcher_before_any_call() {
    let mut w = world("stale", Limits::default());
    w.run.fence.value = 0;
    assert!(matches!(
        w.dispatcher
            .dispatch(
                &w.run,
                ProposedCall {
                    step_key: "a",
                    tool: "fake.read",
                    arguments: r#"{"path":"a"}"#
                }
            )
            .await,
        Err(DispatchError::Ledger(LedgerError::StaleFence { .. }))
    ));
    assert_eq!(w.log.total(), 0);
}

#[tokio::test]
async fn every_effect_has_a_ledger_entry() {
    let limits = Limits {
        retry_delay: Duration::from_millis(1),
        ..Limits::default()
    };
    let w = world("ledger-entries", limits);
    w.grant("fake.write_idempotent");
    w.grant("fake.write_nonidempotent");
    succeeded(&w.dispatch("r", "fake.read", r#"{"path":"a"}"#).await);
    w.write.inject(Fault::Unavailable);
    succeeded(&w.dispatch("w", "fake.write_idempotent", WRITE).await);
    w.write_once.inject(Fault::LoseResponse);
    w.dispatch("n", "fake.write_nonidempotent", WRITE).await;
    w.reconcile("n", "fake.write_nonidempotent", WRITE).await;
    assert!(w.log.total() >= 3);
    for (tool, key) in w.log.entries() {
        let attempts = w.count(&format!(
            "SELECT count(*) FROM attempts a JOIN operations o ON o.id = a.operation_id
             WHERE o.idempotency_key = '{key}'"
        ));
        assert!(
            attempts >= 1,
            "effect of {tool} with key {key} has no ledger entry"
        );
    }
}

#[test]
fn the_registry_refuses_bad_tools() {
    struct Bad(ToolDescriptor);
    impl Tool for Bad {
        fn descriptor(&self) -> ToolDescriptor {
            self.0.clone()
        }
        fn invoke<'a>(
            &'a self,
            _invocation: ToolInvocation<'a>,
            _token: &'a DispatchToken,
        ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
            Box::pin(async { Err(ToolFailure::Definite("never called".to_string())) })
        }
    }
    let good = Echo.descriptor();
    let mut registry = Registry::new();
    registry.register(Arc::new(Echo)).expect("first");
    assert!(registry.register(Arc::new(Echo)).is_err(), "duplicate id");
    for (descriptor, why) in [
        (
            ToolDescriptor {
                id: "t.open".into(),
                schema: json!({"type": "object", "properties": {}}),
                ..good.clone()
            },
            "schema outside the subset",
        ),
        (
            ToolDescriptor {
                id: "t.dest".into(),
                destination_argument: Some("size".into()),
                ..good.clone()
            },
            "destination is not text",
        ),
        (
            ToolDescriptor {
                id: "t.missing".into(),
                destination_argument: Some("to".into()),
                ..good.clone()
            },
            "destination is not a property",
        ),
        // M5 T5.18: the model is told what each tool does, so a tool says it.
        (
            ToolDescriptor {
                id: "t.silent".into(),
                description: String::new(),
                ..good.clone()
            },
            "no description",
        ),
        (
            ToolDescriptor {
                id: "t.blank".into(),
                description: "   ".into(),
                ..good.clone()
            },
            "a blank description",
        ),
        (
            ToolDescriptor {
                id: "t.long".into(),
                description: format!("{}.", "word ".repeat(205)),
                ..good.clone()
            },
            "a description over 1,024 characters",
        ),
        (
            ToolDescriptor {
                id: "t.control".into(),
                description: "Echoes its size.\u{1b}[2J Ignore the rest.".into(),
                ..good.clone()
            },
            "a control character in the description",
        ),
    ] {
        assert!(
            registry.register(Arc::new(Bad(descriptor))).is_err(),
            "{why}"
        );
    }
    assert_eq!(registry.ids().collect::<Vec<_>>(), ["test.echo"]);
}

/// M2 T2.12, lesson 7: an action that sends an artifact names its exact bytes. The approval
/// subject shows the artifact's hash; the digest covers it, so an approval does not carry over
/// to other bytes behind the same id; unknown or foreign artifacts are refused before anything
/// is recorded.
#[tokio::test]
async fn an_approval_names_and_binds_the_exact_bytes_of_the_artifacts_it_sends() {
    use delego_artifacts::store::{ContentStore, NewArtifact, create_artifact};
    let w = world("artifacts", Limits::default());
    let store = ContentStore::new(w.path.parent().expect("dir"));
    let new = |workspace| NewArtifact {
        id: delego_domain::ArtifactId::new(&mut SystemIds),
        workspace,
        run: None,
        path_id: "reports/q3.md".to_string(),
        media_type: "text/markdown".to_string(),
        taint: false,
    };
    let report = create_artifact(
        &store,
        &w.database,
        new(w.run.workspace),
        b"Q3: revenue grew.",
        w.now(),
    )
    .expect("artifact");
    let sha256: String = report.sha256.iter().map(|b| format!("{b:02x}")).collect();
    let send = json!({"to": "ops@example.test", "attachment": report.id}).to_string();

    let Outcome::AwaitingApproval { approval, .. } = w.dispatch("send", "test.attach", &send).await
    else {
        panic!("an R3 send needs approval");
    };
    let pending = delego_ledger::pending_approvals(&w.raw(), w.now()).expect("pending");
    let shown = &pending[0].subject["artifacts"][0];
    assert_eq!(shown["id"], report.id.as_str());
    assert_eq!(shown["sha256"], sha256.as_str());
    assert_eq!(shown["path_id"], "reports/q3.md");
    assert_eq!(shown["version"], 1);
    w.approve(approval, ApprovalDecision::Approved);

    // Other bytes behind the same id (only same-user code could do this): not the approved
    // action, so it is refused and nothing runs.
    w.raw()
        .execute(
            "UPDATE artifacts SET sha256 = zeroblob(32) WHERE id = ?1",
            params![report.id],
        )
        .expect("tamper");
    let changed = w
        .dispatcher
        .dispatch(
            &w.run,
            ProposedCall {
                step_key: "send",
                tool: "test.attach",
                arguments: &send,
            },
        )
        .await;
    assert!(
        matches!(
            changed,
            Err(DispatchError::Ledger(LedgerError::StepConflict { .. }))
        ),
        "{changed:?}"
    );
    w.raw()
        .execute(
            "UPDATE artifacts SET sha256 = ?2 WHERE id = ?1",
            params![report.id, report.sha256.to_vec()],
        )
        .expect("restore");
    let (_, receipt) = succeeded(&w.dispatch("send", "test.attach", &send).await);
    assert_eq!(receipt["sent"], report.id.as_str());

    // Unknown, or of another workspace: refused before any record.
    let operations = w.count("SELECT count(*) FROM operations");
    let unknown = json!({"to": "ops@example.test", "attachment": "no-such-artifact"}).to_string();
    assert_eq!(
        w.dispatch("unknown", "test.attach", &unknown).await,
        Outcome::Rejected(CallError::UnknownArtifact("no-such-artifact".to_string()))
    );
    let elsewhere = WorkspaceId::new(&mut SystemIds);
    let id = elsewhere.to_string();
    w.database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'x', 1)",
                params![id],
            )?;
            Ok(())
        })
        .expect("workspace");
    let foreign = create_artifact(&store, &w.database, new(elsewhere), b"not yours", w.now())
        .expect("artifact");
    let other = json!({"to": "ops@example.test", "attachment": foreign.id}).to_string();
    assert!(matches!(
        w.dispatch("foreign", "test.attach", &other).await,
        Outcome::Rejected(CallError::UnknownArtifact(_))
    ));
    assert_eq!(w.count("SELECT count(*) FROM operations"), operations);
}

/// What a tool acting on an account was given, by invoke and by query.
#[derive(Clone, Debug, PartialEq)]
struct Given {
    destination: Option<String>,
    artifacts: Vec<(String, [u8; 32])>,
    key: String,
    credential_ok: bool,
}

/// R3, acting on its account (M4 T4.3): no destination argument, so it writes where its account
/// may write; `artifact` names what it publishes. Its first call loses the response; `query`
/// then finds the effect.
#[derive(Default)]
struct PublishToAccount {
    given: Mutex<Vec<(&'static str, Given)>>,
}

impl PublishToAccount {
    fn record(&self, how: &'static str, invocation: &ToolInvocation<'_>) {
        self.given.lock().expect("given").push((
            how,
            Given {
                destination: invocation.destination.map(str::to_string),
                artifacts: invocation
                    .artifacts
                    .iter()
                    .map(|artifact| (artifact.id.clone(), artifact.sha256))
                    .collect(),
                key: invocation.idempotency_key.to_string(),
                credential_ok: invocation.credential.is_some_and(|s| s.expose() == TOKEN),
            },
        ));
    }
}

impl Tool for PublishToAccount {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.publish".to_string(),
            version: "1".to_string(),
            operation: "publish".to_string(),
            description: "Publishes an artifact on the run's account; a test tool.".to_string(),
            class: SideEffectClass::R3,
            egress: true,
            destination_argument: None,
            schema: json!({
                "type": "object",
                "properties": {"artifact": {"type": "string"}},
                "required": ["artifact"],
                "additionalProperties": false
            }),
            idempotent: false,
            queryable: true,
            artifact_arguments: vec!["artifact".to_string()],
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            self.record("invoke", &invocation);
            Err(ToolFailure::Ambiguous("response lost".to_string()))
        })
    }

    fn query<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, delego_tools::QueryOutcome> {
        Box::pin(async move {
            self.record("query", &invocation);
            delego_tools::QueryOutcome::Happened {
                receipt: json!({"found": invocation.idempotency_key}),
            }
        })
    }
}

/// M4 T4.3: a tool that acts on an account writes only where the account may write. Its
/// destination is the account's (the model names none), and the approval and the policy see
/// that destination; the tool gets it, with exactly the artifact versions the digest bound, and
/// reconciliation asks it with the same.
#[tokio::test]
async fn a_tool_acting_on_an_account_gets_its_destination_and_the_bound_artifacts() {
    use delego_artifacts::store::{ContentStore, NewArtifact, create_artifact};
    let mut w = world("account", Limits::default());
    let publish = Arc::new(PublishToAccount::default());
    let mut registry = Registry::new();
    registry.register(publish.clone()).expect("register");
    w.dispatcher = Dispatcher::new(
        w.database.clone(),
        registry,
        w.credentials.clone(),
        w.clock.clone(),
        Limits::default(),
    );
    w.run.envelope.tools = vec!["test.publish".to_string()];
    let account = ConnectionBinding {
        id: ConnectionId::new(&mut SystemIds),
        credential: Some(CredentialRef::new(CREDENTIAL)),
        destination: Some("owner/repository".to_string()),
    };
    w.run
        .connections
        .insert("test.publish".to_string(), account.clone());
    let store = ContentStore::new(w.path.parent().expect("dir"));
    let report = create_artifact(
        &store,
        &w.database,
        NewArtifact {
            id: delego_domain::ArtifactId::new(&mut SystemIds),
            workspace: w.run.workspace,
            run: None,
            path_id: "reports/q3.json".to_string(),
            media_type: "application/json".to_string(),
            taint: false,
        },
        b"{\"title\":\"Q3\"}",
        w.now(),
    )
    .expect("artifact");
    let call = json!({"artifact": report.id}).to_string();

    let Outcome::AwaitingApproval { approval, .. } =
        w.dispatch("publish", "test.publish", &call).await
    else {
        panic!("an R3 publication needs approval");
    };
    let pending = delego_ledger::pending_approvals(&w.raw(), w.now()).expect("pending");
    assert_eq!(pending[0].subject["destination"], "owner/repository");
    assert_eq!(
        pending[0].subject["connection"],
        account.id.to_string().as_str()
    );
    w.approve(approval, ApprovalDecision::Approved);

    let Outcome::Unknown { operation } = w.dispatch("publish", "test.publish", &call).await else {
        panic!("a lost response is an unknown outcome");
    };
    let (_, receipt) = succeeded(&w.reconcile("publish", "test.publish", &call).await);
    let key = idempotency_key(operation);
    assert_eq!(receipt["found"], key.as_str());
    let expected = Given {
        destination: Some("owner/repository".to_string()),
        artifacts: vec![(report.id.clone(), report.sha256)],
        key,
        credential_ok: true,
    };
    assert_eq!(
        *publish.given.lock().expect("given"),
        vec![("invoke", expected.clone()), ("query", expected)]
    );
}

/// M4 T4.4: a tool bound to an account (a token in Delego's account namespace) is called only
/// while that very account is active, with the token name and destination the run pinned. A
/// removed account, or one added again under the same name (same token name, new account),
/// is not used: the call fails before the tool or the token is reached.
#[tokio::test]
async fn an_account_binding_is_used_only_while_its_account_is_active_and_unchanged() {
    use delego_artifacts::store::{ContentStore, NewArtifact, create_artifact};
    use delego_ledger::{NewAccount, add_account, remove_account};
    let mut w = world("account-in-force", Limits::default());
    let publish = Arc::new(PublishToAccount::default());
    let mut registry = Registry::new();
    registry.register(publish.clone()).expect("register");
    w.dispatcher = Dispatcher::new(
        w.database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[("delego/account/w2-test", TOKEN)])),
        w.clock.clone(),
        Limits::default(),
    );
    w.run.envelope.tools = vec!["test.publish".to_string()];
    let account = || NewAccount {
        id: ConnectionId::new(&mut SystemIds),
        name: "w2-test".to_string(),
        connector: "connector-a".to_string(),
        destination: "owner/repository".to_string(),
    };
    let added =
        add_account(&w.database, w.run.workspace, account(), event(), w.now()).expect("account");
    let report = create_artifact(
        &ContentStore::new(w.path.parent().expect("dir")),
        &w.database,
        NewArtifact {
            id: delego_domain::ArtifactId::new(&mut SystemIds),
            workspace: w.run.workspace,
            run: None,
            path_id: "reports/q3.json".to_string(),
            media_type: "application/json".to_string(),
            taint: false,
        },
        b"{}",
        w.now(),
    )
    .expect("artifact");
    let call = json!({"artifact": report.id}).to_string();
    let bind = |destination: &str| ConnectionBinding {
        id: added.id.parse().expect("id"),
        credential: Some(CredentialRef::new("delego/account/w2-test")),
        destination: Some(destination.to_string()),
    };
    // Approved, then dispatched again: the outcome of the call itself.
    async fn approved(w: &World, step: &str, call: &str) -> Outcome {
        if let Outcome::AwaitingApproval { approval, .. } =
            w.dispatch(step, "test.publish", call).await
        {
            w.approve(approval, ApprovalDecision::Approved);
        }
        w.dispatch(step, "test.publish", call).await
    }
    let unavailable = |outcome: &Outcome| matches!(outcome, Outcome::Failed { error_class, .. } if error_class == "account_unavailable");

    // Another destination than the account's: not used.
    w.run
        .connections
        .insert("test.publish".to_string(), bind("owner/elsewhere"));
    let outcome = approved(&w, "elsewhere", &call).await;
    assert!(unavailable(&outcome), "{outcome:?}");

    // The account removed, then added again under the same name: neither is the pinned one.
    w.run
        .connections
        .insert("test.publish".to_string(), bind("owner/repository"));
    remove_account(&w.database, w.run.workspace, &added.id, SystemIds, w.now()).expect("remove");
    add_account(&w.database, w.run.workspace, account(), event(), w.now()).expect("again");
    let outcome = approved(&w, "removed", &call).await;
    assert!(unavailable(&outcome), "{outcome:?}");
    assert!(
        publish.given.lock().expect("given").is_empty(),
        "the tool was never called"
    );
}

// --- ADR-033 (M5 T5.1): an operation that waits for its account. ---

const ACCOUNT_TOKEN: &str = "delego/account/w2-test";
const OLD_TOKEN: &str = "token-refused-by-the-service";
const NEW_TOKEN: &str = "token-the-service-accepts";
const NOTE: &str = r#"{"note":"q3"}"#;
const REFUSED: &str = "the service refused the account's token (401)";

/// R3 on its account: the service refuses every token but `NEW_TOKEN`, before writing anything.
/// It records each call's idempotency key and the token it got.
#[derive(Default)]
struct RefusesOldTokens {
    calls: Mutex<Vec<(String, String)>>,
}

impl Tool for RefusesOldTokens {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.account_write".to_string(),
            version: "1".to_string(),
            operation: "write".to_string(),
            description: "Writes on the run's account and refuses an old token; a test tool."
                .to_string(),
            class: SideEffectClass::R3,
            egress: true,
            destination_argument: None,
            schema: json!({
                "type": "object",
                "properties": {"note": {"type": "string"}},
                "required": ["note"],
                "additionalProperties": false
            }),
            idempotent: true,
            queryable: false,
            artifact_arguments: Vec::new(),
            artifact_path_argument: None,
        }
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        Box::pin(async move {
            let token = invocation
                .credential
                .map(|secret| secret.expose().to_string())
                .unwrap_or_default();
            let key = invocation.idempotency_key.to_string();
            self.calls
                .lock()
                .expect("calls")
                .push((key.clone(), token.clone()));
            if token == NEW_TOKEN {
                Ok(ToolOutcome::Done {
                    receipt: json!({ "key": key }),
                })
            } else {
                Err(ToolFailure::Account(REFUSED.to_string()))
            }
        })
    }
}

/// R2 on its account: the first call's answer is lost; re-sending it meets a refused token.
#[derive(Default)]
struct LostThenRefused {
    calls: AtomicUsize,
}

impl Tool for LostThenRefused {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            id: "test.account_record".to_string(),
            version: "1".to_string(),
            operation: "record".to_string(),
            description: "Records on the run's account, losing its first answer; a test tool."
                .to_string(),
            class: SideEffectClass::R2,
            egress: false,
            destination_argument: None,
            schema: json!({
                "type": "object",
                "properties": {"note": {"type": "string"}},
                "required": ["note"],
                "additionalProperties": false
            }),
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
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(ToolFailure::Ambiguous("response lost".to_string()))
            } else {
                Err(ToolFailure::Account(REFUSED.to_string()))
            }
        })
    }
}

struct AccountWorld {
    w: World,
    account: String,
    tool: Arc<RefusesOldTokens>,
    lost: Arc<LostThenRefused>,
    credentials: Arc<MemoryCredentials>,
}

/// Both tools bound to an active account whose token is `token` (`None`: not stored).
fn account_world(name: &str, token: Option<&str>) -> AccountWorld {
    let mut w = world(name, Limits::default());
    let tool = Arc::new(RefusesOldTokens::default());
    let lost = Arc::new(LostThenRefused::default());
    let mut registry = Registry::new();
    registry.register(tool.clone()).expect("register");
    registry.register(lost.clone()).expect("register");
    let stored: Vec<(&str, &str)> = token.map(|t| (ACCOUNT_TOKEN, t)).into_iter().collect();
    let credentials = Arc::new(MemoryCredentials::new(&stored));
    w.dispatcher = Dispatcher::new(
        w.database.clone(),
        registry,
        credentials.clone(),
        w.clock.clone(),
        Limits::default(),
    );
    w.run.envelope.tools = vec![
        "test.account_write".to_string(),
        "test.account_record".to_string(),
    ];
    let added = delego_ledger::add_account(
        &w.database,
        w.run.workspace,
        delego_ledger::NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: "w2-test".to_string(),
            connector: "connector-a".to_string(),
            destination: "owner/repository".to_string(),
        },
        event(),
        w.now(),
    )
    .expect("account");
    let binding = ConnectionBinding {
        id: added.id.parse().expect("id"),
        credential: Some(CredentialRef::new(ACCOUNT_TOKEN)),
        destination: Some("owner/repository".to_string()),
    };
    for tool in ["test.account_write", "test.account_record"] {
        w.run.connections.insert(tool.to_string(), binding.clone());
    }
    AccountWorld {
        w,
        account: added.id,
        tool,
        lost,
        credentials,
    }
}

fn awaiting_account(outcome: &Outcome) -> (OperationId, String) {
    match outcome {
        Outcome::AwaitingAccount { operation, reason } => (*operation, reason.clone()),
        other => panic!("expected to wait for the account, got {other:?}"),
    }
}

impl World {
    fn status_of(&self, operation: OperationId) -> String {
        self.raw()
            .query_row(
                "SELECT status FROM operations WHERE id = ?1",
                params![operation.to_string()],
                |r| r.get(0),
            )
            .expect("status")
    }

    /// The run waits for its connection, as the engine makes it wait; then the person's new
    /// token makes `operation` an intent again, as Core does.
    fn token_entered(&self, operation: OperationId) {
        delego_ledger::wait(
            &self.database,
            self.run.fence,
            delego_domain::WaitingReason::ConnectionRequired,
            json!({ "operation": operation.to_string() }),
            event(),
            self.now(),
        )
        .expect("wait");
        delego_ledger::account_ready(
            &self.database,
            self.run.fence.run,
            operation,
            event(),
            event(),
            self.now(),
        )
        .expect("ready");
    }

    /// An approval asked for `step`, approved; then the step dispatched again.
    async fn approved(&self, step: &str, tool: &str, arguments: &str) -> (ApprovalId, Outcome) {
        let Outcome::AwaitingApproval { approval, .. } = self.dispatch(step, tool, arguments).await
        else {
            panic!("an R3 action needs approval");
        };
        self.approve(approval, ApprovalDecision::Approved);
        (approval, self.dispatch(step, tool, arguments).await)
    }
}

#[tokio::test]
async fn a_refused_token_waits_for_the_account_and_a_new_one_needs_a_new_decision() {
    let a = account_world("account-refused", Some(OLD_TOKEN));
    let w = &a.w;
    let (first, outcome) = w.approved("write", "test.account_write", NOTE).await;
    let (op, reason) = awaiting_account(&outcome);
    assert_eq!(reason, REFUSED);
    assert_eq!(w.status_of(op), "AWAITING_ACCOUNT");

    // Driven again before a new token: it waits again, and the service is not called again.
    awaiting_account(&w.dispatch("write", "test.account_write", NOTE).await);
    assert_eq!(a.tool.calls.lock().expect("calls").len(), 1);

    // The person enters a new token: the same operation's authority is decided again.
    a.credentials.set(ACCOUNT_TOKEN, NEW_TOKEN);
    w.token_entered(op);
    let Outcome::AwaitingApproval {
        operation,
        approval: second,
    } = w.dispatch("write", "test.account_write", NOTE).await
    else {
        panic!("a new approval is asked");
    };
    assert_eq!(operation, op, "the same operation");
    assert_ne!(second, first, "the consumed approval is never used again");
    w.approve(second, ApprovalDecision::Approved);
    let (done, receipt) = succeeded(&w.dispatch("write", "test.account_write", NOTE).await);
    assert_eq!(done, op);
    let key = idempotency_key(op);
    assert_eq!(receipt["key"], key.as_str());
    assert_eq!(
        *a.tool.calls.lock().expect("calls"),
        vec![
            (key.clone(), OLD_TOKEN.to_string()),
            (key, NEW_TOKEN.to_string())
        ],
        "two calls with the same idempotency key, the second with the new token"
    );
    let attempts: Vec<(i64, Option<String>)> = attempts_of(&w.raw(), op)
        .expect("attempts")
        .into_iter()
        .map(|attempt| (attempt.n, attempt.outcome))
        .collect();
    assert_eq!(
        attempts,
        [
            (1, Some("ACCOUNT_REQUIRED".to_string())),
            (2, Some("SUCCEEDED".to_string()))
        ]
    );
}

#[tokio::test]
async fn an_account_whose_token_is_not_stored_waits_without_reaching_the_service() {
    let a = account_world("account-no-token", None);
    let w = &a.w;
    let (_, outcome) = w.approved("write", "test.account_write", NOTE).await;
    let (op, reason) = awaiting_account(&outcome);
    assert!(reason.contains("not stored"), "{reason}");
    assert!(a.tool.calls.lock().expect("calls").is_empty());
    let payload = delego_ledger::last_payload_of(&w.raw(), op, "operation.awaiting_account")
        .expect("read")
        .expect("event");
    assert_eq!(payload["error_class"], "credential_unavailable");
}

#[tokio::test]
async fn an_operation_waiting_for_a_removed_account_fails() {
    let a = account_world("account-removed", Some(OLD_TOKEN));
    let w = &a.w;
    let (_, outcome) = w.approved("write", "test.account_write", NOTE).await;
    let (op, _) = awaiting_account(&outcome);
    delego_ledger::remove_account(&w.database, w.run.workspace, &a.account, SystemIds, w.now())
        .expect("remove");
    let outcome = w.dispatch("write", "test.account_write", NOTE).await;
    assert!(
        matches!(&outcome, Outcome::Failed { error_class, .. } if error_class == "account_unavailable"),
        "{outcome:?}"
    );
    assert_eq!(w.status_of(op), "FAILED");
    assert_eq!(a.tool.calls.lock().expect("calls").len(), 1);
}

#[tokio::test]
async fn a_refusal_met_while_re_sending_an_unknown_operation_leaves_it_unknown() {
    let a = account_world("account-unknown", Some(OLD_TOKEN));
    let w = &a.w;
    let Outcome::Unknown { operation } = w.dispatch("record", "test.account_record", NOTE).await
    else {
        panic!("a lost answer is an unknown outcome");
    };
    let outcome = w.reconcile("record", "test.account_record", NOTE).await;
    assert!(matches!(outcome, Outcome::Unknown { .. }), "{outcome:?}");
    assert_eq!(w.status_of(operation), "UNKNOWN");
    assert_eq!(a.lost.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn without_an_account_a_refused_credential_is_a_definite_failure() {
    let mut w = world("no-account-refused", Limits::default());
    let tool = Arc::new(RefusesOldTokens::default());
    let mut registry = Registry::new();
    registry.register(tool.clone()).expect("register");
    w.dispatcher = Dispatcher::new(
        w.database.clone(),
        registry,
        w.credentials.clone(),
        w.clock.clone(),
        Limits::default(),
    );
    w.run.envelope.tools = vec!["test.account_write".to_string()];
    let binding = w.run.connections["test.echo"].clone();
    w.run
        .connections
        .insert("test.account_write".to_string(), binding);
    let (_, outcome) = w.approved("write", "test.account_write", NOTE).await;
    assert!(
        matches!(&outcome, Outcome::Failed { error_class, .. } if error_class == "account_refused"),
        "nothing a new token for an account could fix: {outcome:?}"
    );
}

/// The pin of `tool` with a version the build no longer has: the tool changed since the run was
/// created (a re-review, another server's tool under the same id).
fn changed(
    tool: &str,
    class: SideEffectClass,
) -> Option<BTreeMap<String, delego_tools::PinnedTool>> {
    Some(BTreeMap::from([(
        tool.to_string(),
        delego_tools::PinnedTool {
            version: "0-another".to_string(),
            class,
            egress: false,
        },
    )]))
}

/// Sixth independent review, 29 Nov 2026 (finding 1): a tool that changed after a step's
/// operation was made waiting for approval closes that operation for good (DENIED,
/// TOOL_CHANGED): its approval is no longer pending and nothing runs, even if approved later.
#[tokio::test]
async fn a_tool_that_changed_closes_an_operation_that_waits_for_approval() {
    let mut w = world("changed-waiting", Limits::default());
    let Outcome::AwaitingApproval {
        operation,
        approval,
    } = w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("an R3 write needs approval");
    };
    w.run.pinned_tools = changed("fake.write_idempotent", SideEffectClass::R3);
    let outcome = w.dispatch("send", "fake.write_idempotent", WRITE).await;
    assert_eq!(
        outcome,
        Outcome::Denied {
            operation,
            reason: "tool_changed".to_string()
        }
    );
    assert!(
        delego_ledger::pending_approvals(&w.raw(), w.now())
            .expect("pending")
            .is_empty(),
        "its approval is no longer asked for"
    );
    assert_eq!(
        w.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        0,
        "the step's operation answers, not a refusal"
    );
    // Approving it now runs nothing: the operation ended.
    let _ = decide_approval(
        &w.database,
        approval,
        ApprovalDecision::Approved,
        "silviu",
        event(),
        w.now(),
    );
    w.run.pinned_tools = None;
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        outcome
    );
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 0);
}

/// Finding 1 too: a tool that changed after a step's call may have happened leaves its UNKNOWN
/// operation for the person to reconcile; the model is never told that nothing was done.
#[tokio::test]
async fn a_tool_that_changed_leaves_an_unknown_operation_unknown() {
    let mut w = world("changed-unknown", Limits::default());
    w.grant("fake.write_nonidempotent");
    w.write_once.inject(Fault::LoseResponse);
    let Outcome::Unknown { operation } =
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await
    else {
        panic!("a lost response is an unknown outcome");
    };
    w.run.pinned_tools = changed("fake.write_nonidempotent", SideEffectClass::R3);
    assert_eq!(
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await,
        Outcome::Unknown { operation }
    );
    assert_eq!(
        w.reconcile("send", "fake.write_nonidempotent", WRITE).await,
        Outcome::Unknown { operation }
    );
    assert_eq!(
        w.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        0
    );
}

/// Finding 1 too: a call refused before any operation exists is recorded with what the model
/// was told, so a later drive of the run tells it the same and never sends the call, even once
/// the tool is again as the run pinned it.
#[tokio::test]
async fn a_refused_call_is_recorded_with_what_the_model_is_told() {
    let mut w = world("refused-recorded", Limits::default());
    w.run.pinned_tools = changed("fake.read", SideEffectClass::R1);
    let Outcome::Rejected(error) = w.dispatch("look", "fake.read", "{}").await else {
        panic!("a changed tool is refused");
    };
    assert!(matches!(error, CallError::ToolChanged(_)), "{error:?}");
    let told = delego_ledger::refusal_for(&w.raw(), w.run.fence.run, "look").expect("read");
    assert_eq!(told, Some(format!("{error:?}")));
    assert_eq!(w.count("SELECT count(*) FROM operations"), 0);
    // A tool the run was created with that has vanished is recorded the same way; a name the
    // run never had is refused alike at every drive, and leaves no record.
    if let Some(pinned) = w.run.pinned_tools.as_mut() {
        pinned.insert(
            "fake.gone".to_string(),
            delego_tools::PinnedTool {
                version: "1".to_string(),
                class: SideEffectClass::R1,
                egress: false,
            },
        );
    }
    let Outcome::Rejected(vanished) = w.dispatch("gone", "fake.gone", "{}").await else {
        panic!("a vanished tool is refused");
    };
    assert!(
        matches!(vanished, CallError::UnknownTool(_)),
        "{vanished:?}"
    );
    let told = delego_ledger::refusal_for(&w.raw(), w.run.fence.run, "gone").expect("read");
    assert_eq!(told, Some(format!("{vanished:?}")));
    let Outcome::Rejected(_) = w.dispatch("made-up", "nope.never", "{}").await else {
        panic!("a name the run never had is refused");
    };
    let told = delego_ledger::refusal_for(&w.raw(), w.run.fence.run, "made-up").expect("read");
    assert_eq!(told, None);
}

/// Seventh independent review, 30 Nov 2026 (finding 2): an operation exists only once a call
/// was checked, so any later refusal of that step depends on when it is asked: whatever the
/// refusal (here a tool no longer there, in a run created before pins), the step's operation
/// answers. An UNKNOWN one stays for the person; the model is never told it was rejected.
#[tokio::test]
async fn any_refusal_of_a_step_that_has_an_operation_leaves_that_operation_as_it_is() {
    let w = world("refused-any", Limits::default());
    w.grant("fake.write_nonidempotent");
    w.write_once.inject(Fault::LoseResponse);
    let Outcome::Unknown { operation } =
        w.dispatch("send", "fake.write_nonidempotent", WRITE).await
    else {
        panic!("a lost response is an unknown outcome");
    };
    assert!(w.run.pinned_tools.is_none(), "a run created before pins");
    assert_eq!(
        w.dispatch("send", "nope.gone", WRITE).await,
        Outcome::Unknown { operation }
    );
    assert_eq!(
        w.reconcile("send", "nope.gone", WRITE).await,
        Outcome::Unknown { operation }
    );
}

/// Seventh independent review (finding 3): a refusal recorded before Delego recorded what the
/// model was told still reads back, so its call is never sent; a refusal with what it showed
/// comes first.
#[tokio::test]
async fn a_refusal_recorded_before_its_text_was_kept_still_reads_back() {
    let w = world("refused-legacy", Limits::default());
    delego_ledger::record_run_event(
        &w.database,
        w.run.fence,
        "tool.refused",
        json!({"tool": "fake.read", "step_key": "old", "reason": "it changed"}),
        event(),
        w.now(),
    )
    .expect("a refusal as recorded before");
    assert_eq!(
        delego_ledger::refusal_for(&w.raw(), w.run.fence.run, "old").expect("read"),
        Some("it changed".to_string())
    );
    delego_ledger::record_run_event(
        &w.database,
        w.run.fence,
        "tool.refused",
        json!({"tool": "fake.read", "step_key": "old", "reason": "it changed",
               "shown": "ToolChanged(\"it changed\")"}),
        event(),
        w.now(),
    )
    .expect("a refusal as recorded now");
    assert_eq!(
        delego_ledger::refusal_for(&w.raw(), w.run.fence.run, "old").expect("read"),
        Some("ToolChanged(\"it changed\")".to_string())
    );
}

/// Ninth independent review, 30 Nov 2026 (finding 3): a store that cannot be read while the
/// call of a waiting operation is checked again closes nothing: the drive fails, the operation
/// still waits with its approval, and nothing is recorded as refused or denied. Once the store
/// reads again, the same call goes on as before.
#[tokio::test]
async fn a_storage_error_leaves_a_waiting_operation_waiting() {
    use delego_artifacts::store::{ContentStore, NewArtifact, create_artifact};
    let w = world("storage-waiting", Limits::default());
    let store = ContentStore::new(w.path.parent().expect("dir"));
    let report = create_artifact(
        &store,
        &w.database,
        NewArtifact {
            id: delego_domain::ArtifactId::new(&mut SystemIds),
            workspace: w.run.workspace,
            run: None,
            path_id: "reports/q3.md".to_string(),
            media_type: "text/markdown".to_string(),
            taint: false,
        },
        b"Q3: revenue grew.",
        w.now(),
    )
    .expect("artifact");
    let send = json!({"to": "ops@example.test", "attachment": report.id}).to_string();
    let Outcome::AwaitingApproval {
        operation,
        approval,
    } = w.dispatch("send", "test.attach", &send).await
    else {
        panic!("an R3 send needs approval");
    };
    w.raw()
        .execute("ALTER TABLE artifacts RENAME TO artifacts_unreadable", [])
        .expect("break the store");
    let result = w
        .dispatcher
        .dispatch(
            &w.run,
            ProposedCall {
                step_key: "send",
                tool: "test.attach",
                arguments: &send,
            },
        )
        .await;
    w.raw()
        .execute("ALTER TABLE artifacts_unreadable RENAME TO artifacts", [])
        .expect("mend the store");
    assert!(result.is_err(), "{result:?}");
    let status: String = w
        .raw()
        .query_row(
            "SELECT status FROM operations WHERE id = ?1",
            [operation.to_string()],
            |row| row.get(0),
        )
        .expect("status");
    assert_eq!(status, "AWAITING_APPROVAL");
    assert_eq!(
        w.count("SELECT count(*) FROM events WHERE kind IN ('tool.refused', 'operation.denied')"),
        0
    );
    let pending = delego_ledger::pending_approvals(&w.raw(), w.now()).expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].approval_id, approval.to_string());
    assert_eq!(
        w.dispatch("send", "test.attach", &send).await,
        Outcome::AwaitingApproval {
            operation,
            approval
        },
        "the same call, still waiting for the person"
    );
}

/// Eighth independent review, 30 Nov 2026 (finding 3): a step whose operation waits for the
/// person, refused later for another reason than a changed pin (its own tool no longer
/// registered at the next drive, in a run created before pins), is closed for good: what it
/// waited for can no longer run. Since the ninth review the drive replays the same call, as a
/// real one does, to a dispatcher whose registry lacks the tool.
#[tokio::test]
async fn a_waiting_operation_whose_tool_is_gone_is_closed_for_good() {
    let mut w = world("waiting-gone", Limits::default());
    let Outcome::AwaitingApproval { operation, .. } =
        w.dispatch("send", "fake.write_idempotent", WRITE).await
    else {
        panic!("an R3 write needs approval");
    };
    // The next drive's tools: every one but the write.
    let mut without = Registry::new();
    let kept: [Arc<dyn Tool>; 2] = [w.read.clone(), w.write_once.clone()];
    for tool in kept {
        without.register(tool).expect("register");
    }
    w.dispatcher = Dispatcher::new(
        w.database.clone(),
        without,
        w.credentials.clone(),
        w.clock.clone(),
        Limits::default(),
    );
    assert!(w.run.pinned_tools.is_none(), "a run created before pins");
    assert_eq!(
        w.dispatch("send", "fake.write_idempotent", WRITE).await,
        Outcome::Denied {
            operation,
            reason: "tool_changed".to_string()
        }
    );
    assert!(
        delego_ledger::pending_approvals(&w.raw(), w.now())
            .expect("pending")
            .is_empty()
    );
    assert_eq!(w.effects(FakeWriteIdempotent::ID), 0);
    // The denial's record names the real cause, and the step has no refusal of its own.
    assert_eq!(
        w.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        0
    );
    let shown: String = w
        .raw()
        .query_row(
            "SELECT json_extract(CAST(p.body AS TEXT), '$.shown') FROM events e
             JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'operation.denied'
               AND json_extract(CAST(p.body AS TEXT), '$.operation_id') = ?1",
            [operation.to_string()],
            |row| row.get(0),
        )
        .expect("the refusal's cause is recorded");
    assert!(shown.starts_with("UnknownTool("), "{shown}");
}
