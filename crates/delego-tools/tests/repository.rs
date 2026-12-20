//! The repository connector's contract (M4 T4.3), through the real dispatcher against a fake
//! repository server on loopback: creation, a file already at the path with the same or with
//! other bytes, every error class, a response lost after the write, reconciliation by reading
//! the path in each case, and the egress rules (another host, a redirect, proxies, sizes and
//! times). The repository and the path never come from the model: the account gives the one,
//! the operation the other. Nothing here leaves the machine; the token is a test value.
//!
//! No service is named here (ADR-027 amendment): the connector is `repository.publish`.
//!
//! The read side a sync uses (M9 T9.6) has its contract in `repository/read.rs`.

#[path = "repository/read.rs"]
mod read;

use delego_artifacts::store::{ArtifactRecord, ContentStore, NewArtifact, create_artifact};
use delego_domain::{
    ArtifactId, Clock, ConnectionId, DataClass, EventId, GrantId, OperationId, RunId,
    SideEffectClass, SystemIds, Taint, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    Fence, Ledger, NewAccount, NewEvent, StreamId, add_account, idempotency_key, insert_grant,
    last_payload_of,
};
use delego_models::egress::{EgressLimits, EgressRules, SystemLookup};
use delego_policy::{Envelope, Grant};
use delego_secrets::CredentialRef;
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use delego_testkit::MemoryCredentials;
use delego_tools::connectors::{
    FakeRepository, REPOSITORY_PUBLISH, RepositoryFault, RepositoryPublish, connector_limits,
};
use delego_tools::{
    ConnectionBinding, Dispatcher, Limits, Outcome, ProposedCall, Registry, RunContext,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const START: i64 = 1_793_500_000_000;
const TOKEN: &str = "test-token-for-the-fake-repository";
const CREDENTIAL: &str = "delego/account/w2-test";
const REPOSITORY: &str = "owner/repository";
const REPORT: &[u8] = br#"{"title":"Q3 revenue","summary":"Revenue grew 12%."}"#;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(START)
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A run that may publish to the account's repository under a standing grant, an artifact to
/// publish, and the fake repository.
struct Bench {
    path: PathBuf,
    dispatcher: Dispatcher,
    run: RunContext,
    report: ArtifactRecord,
    fake: FakeRepository,
    store: Arc<ContentStore>,
    database: Arc<Database>,
}

/// The connector against the fake, as `with_api` builds it: loopback only, with `limits`.
fn connector(store: &Arc<ContentStore>, api: &str, limits: EgressLimits) -> RepositoryPublish {
    RepositoryPublish::with_api(
        store.clone(),
        api,
        EgressRules::loopback(),
        limits,
        Arc::new(SystemLookup),
    )
    .expect("connector")
}

async fn bench(name: &str) -> Bench {
    bench_with(name, connector_limits(), None).await
}

/// A bench whose connector has `limits`, and calls `api` instead of the fake when given.
async fn bench_with(name: &str, limits: EgressLimits, api: Option<&str>) -> Bench {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "repository-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Arc::new(Database::open(&path, &FixedClock).expect("open"));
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
    let store = Arc::new(ContentStore::new(&dir));
    let report = create_artifact(
        &store,
        &database,
        NewArtifact {
            id: ArtifactId::new(&mut SystemIds),
            workspace,
            run: Some(run),
            path_id: "reports/q3.json".to_string(),
            media_type: "application/json".to_string(),
            taint: false,
        },
        REPORT,
        Timestamp::from_unix_millis(START),
    )
    .expect("artifact");
    let fake = FakeRepository::start(REPOSITORY, TOKEN)
        .await
        .expect("fake repository");
    let api = api.map_or_else(|| fake.base_url(), str::to_string);
    let mut registry = Registry::new();
    registry
        .register(Arc::new(connector(&store, &api, limits)))
        .expect("register");
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[(CREDENTIAL, TOKEN)])),
        Arc::new(FixedClock),
        Limits {
            retry_delay: Duration::from_millis(10),
            ..Limits::default()
        },
    );
    // The account the run is bound to, as Core pins it (M4 T4.4): the dispatcher uses the
    // binding only while this account is active with this token name and repository.
    let added = add_account(
        &database,
        workspace,
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: "w2-test".to_string(),
            connector: delego_tools::connectors::connectors()[0].id.to_string(),
            destination: REPOSITORY.to_string(),
        },
        event(),
        Timestamp::from_unix_millis(START),
    )
    .expect("account");
    assert_eq!(added.credential_ref, CREDENTIAL);
    let account = ConnectionBinding {
        id: added.id.parse().expect("id"),
        credential: Some(CredentialRef::new(CREDENTIAL)),
        destination: Some(REPOSITORY.to_string()),
    };
    // A standing grant fixed to the account and its repository: the tests decide nothing.
    insert_grant(
        &database,
        Grant {
            id: GrantId::new(&mut SystemIds),
            workspace,
            tool_id: REPOSITORY_PUBLISH.to_string(),
            operation: "publish".to_string(),
            connection: Some(account.id),
            destination: Some(REPOSITORY.to_string()),
            param_bounds: Vec::new(),
            data_class: DataClass::Internal,
            expires_at: Timestamp::from_unix_millis(START + 3_600_000),
            revoked_at: None,
        },
        event(),
        Timestamp::from_unix_millis(START),
    )
    .expect("grant");
    let run = RunContext {
        fence: Fence { run, value: 1 },
        workspace,
        taint: Taint::CLEAN,
        envelope: Envelope {
            tools: vec![REPOSITORY_PUBLISH.to_string()],
            max_class: SideEffectClass::R3,
        },
        tool_calls_remaining: 10,
        data_class: DataClass::Internal,
        connections: [(REPOSITORY_PUBLISH.to_string(), account)]
            .into_iter()
            .collect(),
        owned_outputs: None,
        pinned_tools: None,
    };
    Bench {
        path,
        dispatcher,
        run,
        report,
        fake,
        store,
        database,
    }
}

impl Bench {
    fn call(&self) -> String {
        json!({"artifact": self.report.id}).to_string()
    }

    async fn publish(&self, step: &str) -> Outcome {
        let arguments = self.call();
        self.dispatcher
            .dispatch(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool: REPOSITORY_PUBLISH,
                    arguments: &arguments,
                },
            )
            .await
            .expect("dispatch")
    }

    async fn reconcile(&self, step: &str) -> Outcome {
        let arguments = self.call();
        self.dispatcher
            .reconcile(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool: REPOSITORY_PUBLISH,
                    arguments: &arguments,
                },
            )
            .await
            .expect("reconcile")
    }

    /// Where the operation's file goes.
    fn file_of(&self, operation: OperationId) -> String {
        format!("delego/{}/q3.json", idempotency_key(operation))
    }

    /// The requests the fake received, as `METHOD path`.
    fn requests(&self) -> Vec<String> {
        self.fake
            .requests()
            .iter()
            .map(|request| format!("{} {}", request.method, request.path))
            .collect()
    }

    /// Why the operation failed, as recorded.
    fn failure(&self, operation: OperationId) -> Value {
        let reader = self.database.reader().expect("reader");
        last_payload_of(&reader, operation, "operation.failed")
            .expect("payload")
            .unwrap_or(Value::Null)
    }

    /// Every payload recorded, as text.
    fn recorded_text(&self) -> String {
        let raw = Connection::open(&self.path).expect("raw");
        let mut statement = raw.prepare("SELECT body FROM payloads").expect("query");
        let rows: Vec<Vec<u8>> = statement
            .query_map([], |row| row.get(0))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("bodies");
        rows.iter()
            .map(|body| String::from_utf8_lossy(body).to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn put_of(path: &str) -> String {
    format!("PUT /repos/{REPOSITORY}/contents/{path}")
}

fn get_of(path: &str) -> String {
    format!("GET /repos/{REPOSITORY}/contents/{path}")
}

fn succeeded(outcome: &Outcome) -> (OperationId, Value) {
    match outcome {
        Outcome::Succeeded { operation, receipt } => (*operation, receipt.clone()),
        other => panic!("expected success, got {other:?}"),
    }
}

fn failed(outcome: &Outcome) -> (OperationId, String) {
    match outcome {
        Outcome::Failed {
            operation,
            error_class,
        } => (*operation, error_class.clone()),
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn unknown(outcome: &Outcome) -> OperationId {
    match outcome {
        Outcome::Unknown { operation } => *operation,
        other => panic!("expected an unknown outcome, got {other:?}"),
    }
}

fn answer(status: u16, body: Value) -> RepositoryFault {
    RepositoryFault::Answer {
        status,
        headers: Vec::new(),
        body,
    }
}

#[tokio::test]
async fn a_publication_creates_the_artifacts_exact_bytes_at_the_operations_path_once() {
    let b = bench("create").await;
    let (operation, receipt) = succeeded(&b.publish("publish").await);
    let path = b.file_of(operation);
    assert_eq!(b.fake.paths(), std::slice::from_ref(&path));
    assert_eq!(b.fake.file(&path).as_deref(), Some(REPORT));
    let sha256: String = b.report.sha256.iter().map(|x| format!("{x:02x}")).collect();
    assert_eq!(receipt["repository"], REPOSITORY);
    assert_eq!(receipt["path"], path.as_str());
    assert_eq!(receipt["artifact_id"], b.report.id.as_str());
    assert_eq!(receipt["artifact_version"], 1);
    assert_eq!(receipt["artifact_sha256"], sha256.as_str());
    assert_eq!(receipt["size"], REPORT.len());
    assert_eq!(receipt["found_by"], "create");
    assert!(receipt["commit"].as_str().is_some_and(|c| !c.is_empty()));
    assert!(receipt["blob"].as_str().is_some_and(|c| !c.is_empty()));
    assert!(
        receipt["address"]
            .as_str()
            .is_some_and(|a| a.ends_with(&path))
    );

    // One request, as the API asks for it, with the account's token.
    let requests = b.fake.requests();
    assert_eq!(b.requests(), [put_of(&path)]);
    let sent = &requests[0];
    // The fake also refuses a request without the API's media type and version headers.
    assert_eq!(sent.headers["authorization"], format!("Bearer {TOKEN}"));
    let body: Value = serde_json::from_slice(&sent.body).expect("json body");
    assert!(body.get("sha").is_none(), "a create never sends sha");
    assert!(
        body["message"]
            .as_str()
            .is_some_and(|m| m.contains("reports/q3.json"))
    );

    // The token is in no record; replaying the step sends nothing.
    assert!(!b.recorded_text().contains(TOKEN));
    assert_eq!(
        b.publish("publish").await,
        Outcome::Succeeded { operation, receipt }
    );
    assert_eq!(b.fake.requests().len(), 1);
}

#[tokio::test]
async fn a_file_already_at_the_path_with_the_same_bytes_is_found_not_written_again() {
    let b = bench("same").await;
    // The first attempt writes, then is answered with a rate limit: retried with the same key,
    // the create is refused because the file is there, and the file is read back.
    b.fake.inject(RepositoryFault::WriteThenAnswer {
        status: 429,
        body: json!({"message": "API rate limit exceeded"}),
    });
    let (operation, receipt) = succeeded(&b.publish("publish").await);
    let path = b.file_of(operation);
    assert_eq!(receipt["found_by"], "lookup");
    assert_eq!(receipt["path"], path.as_str());
    assert_eq!(b.fake.paths(), std::slice::from_ref(&path));
    assert_eq!(b.fake.file(&path).as_deref(), Some(REPORT));
    assert_eq!(b.requests(), [put_of(&path), put_of(&path), get_of(&path)]);
}

#[tokio::test]
async fn a_different_file_at_the_path_is_never_overwritten() {
    let b = bench("other").await;
    b.fake
        .inject(RepositoryFault::PlaceOther(b"someone else's file".to_vec()));
    let (operation, class) = failed(&b.publish("publish").await);
    assert_eq!(class, "definite");
    let path = b.file_of(operation);
    assert!(
        b.failure(operation)["reason"]
            .as_str()
            .is_some_and(|r| r.contains("nothing was overwritten")),
        "{}",
        b.failure(operation)
    );
    assert_eq!(
        b.fake.file(&path).as_deref(),
        Some(&b"someone else's file"[..])
    );
    assert_eq!(b.requests(), [put_of(&path), get_of(&path)]);
}

/// ADR-033 (M5 T5.1): a refusal a new token can fix (the token refused, lacking the
/// permission, or not seeing the repository) makes the operation wait for its account; it says
/// why, writes nothing and is not retried.
#[tokio::test]
async fn a_refused_token_waits_for_the_account_says_why_and_writes_nothing() {
    for (status, says) in [
        (401, "token"),
        (403, "Contents: Read and write"),
        (404, "does not show the repository"),
    ] {
        let b = bench(&format!("account-{status}")).await;
        b.fake
            .inject(answer(status, json!({"message": "refused by the fake"})));
        let outcome = b.publish("publish").await;
        let Outcome::AwaitingAccount { operation, reason } = &outcome else {
            panic!("{status}: expected to wait for the account, got {outcome:?}");
        };
        assert!(reason.contains(says), "{status}: {reason}");
        assert!(!reason.contains(TOKEN), "{status}: {reason}");
        assert!(b.fake.paths().is_empty(), "{status}: nothing written");
        assert_eq!(
            b.requests(),
            vec![put_of(&b.file_of(*operation))],
            "{status}: not retried"
        );
    }
}

#[tokio::test]
async fn every_refusal_is_definite_says_why_and_writes_nothing() {
    for (status, says) in [
        (409, "refused the file (409)"),
        (400, "refused the file (400)"),
        (422, "refused the file (422)"),
    ] {
        let b = bench(&format!("refused-{status}")).await;
        b.fake
            .inject(answer(status, json!({"message": "refused by the fake"})));
        let (operation, class) = failed(&b.publish("publish").await);
        assert_eq!(class, "definite", "{status}");
        let reason = b.failure(operation)["reason"]
            .as_str()
            .unwrap_or("")
            .to_string();
        assert!(reason.contains(says), "{status}: {reason}");
        assert!(!reason.contains(TOKEN), "{status}: {reason}");
        assert!(b.fake.paths().is_empty(), "{status}: nothing written");
        // Only a 422 is looked up (the path, then the repository); no refusal is retried.
        let put = put_of(&b.file_of(operation));
        let expected = if status == 422 {
            vec![
                put,
                get_of(&b.file_of(operation)),
                format!("GET /repos/{REPOSITORY}"),
            ]
        } else {
            vec![put]
        };
        assert_eq!(b.requests(), expected, "{status}");
    }
}

#[tokio::test]
async fn a_rate_limit_is_retried_with_the_same_path_and_writes_once() {
    for limited in [
        RepositoryFault::Answer {
            status: 403,
            headers: vec![("x-ratelimit-remaining".to_string(), "0".to_string())],
            body: json!({"message": "API rate limit exceeded"}),
        },
        RepositoryFault::Answer {
            status: 403,
            headers: vec![("retry-after".to_string(), "1".to_string())],
            body: json!({"message": "You have exceeded a secondary rate limit"}),
        },
        answer(429, json!({"message": "Too many requests"})),
    ] {
        let b = bench("rate-limit").await;
        b.fake.inject(limited.clone());
        let (operation, receipt) = succeeded(&b.publish("publish").await);
        let path = b.file_of(operation);
        assert_eq!(receipt["found_by"], "create", "{limited:?}");
        assert_eq!(b.requests(), [put_of(&path), put_of(&path)], "{limited:?}");
        assert_eq!(b.fake.paths(), [path]);
    }
}

#[tokio::test]
async fn q03_a_response_lost_after_the_write_is_unknown_and_reconciliation_finds_it() {
    let b = bench("lost").await;
    b.fake.inject(RepositoryFault::DropAfterWrite);
    let operation = unknown(&b.publish("publish").await);
    let path = b.file_of(operation);
    assert_eq!(
        b.fake.paths(),
        std::slice::from_ref(&path),
        "the write did happen"
    );
    // Never sent again: replaying the step keeps it unknown.
    assert_eq!(b.publish("publish").await, Outcome::Unknown { operation });
    assert_eq!(b.requests(), [put_of(&path)]);

    // Reconciliation reads the path: the artifact's bytes are there, so it happened.
    let (settled, receipt) = succeeded(&b.reconcile("publish").await);
    assert_eq!(settled, operation);
    assert_eq!(receipt["found_by"], "lookup");
    assert_eq!(receipt["path"], path.as_str());
    assert_eq!(b.requests(), [put_of(&path), get_of(&path)]);
    assert_eq!(b.fake.paths(), [path], "exactly one file");
}

#[tokio::test]
async fn a_server_error_or_no_answer_is_unknown_and_reconciliation_finds_nothing_written() {
    let mut limits = connector_limits();
    limits.first_byte = Duration::from_millis(400);
    for (name, fault) in [
        (
            "server-error",
            answer(502, json!({"message": "Bad Gateway"})),
        ),
        ("no-answer", RepositoryFault::Hang),
        ("unreadable", RepositoryFault::Oversized(9 * 1024 * 1024)),
    ] {
        let b = bench_with(name, limits.clone(), None).await;
        b.fake.inject(fault);
        let operation = unknown(&b.publish("publish").await);
        let path = b.file_of(operation);
        // The path holds nothing and the repository is visible: it did not happen.
        let (settled, class) = failed(&b.reconcile("publish").await);
        assert_eq!(settled, operation, "{name}");
        assert_eq!(class, "reconciled_did_not_happen", "{name}");
        assert!(b.fake.paths().is_empty(), "{name}");
        assert_eq!(
            b.requests(),
            [
                put_of(&path),
                get_of(&path),
                format!("GET /repos/{REPOSITORY}")
            ],
            "{name}"
        );
    }
}

#[tokio::test]
async fn reconciliation_that_cannot_tell_leaves_the_outcome_unknown() {
    // A lookup the service fails to answer; other bytes at the path; a repository the token no
    // longer sees: none of them says whether the publication happened.
    let cases: [(&str, Vec<RepositoryFault>); 3] = [
        (
            "lookup-error",
            vec![answer(500, json!({"message": "Server Error"}))],
        ),
        (
            "other-bytes",
            vec![RepositoryFault::PlaceOther(b"other".to_vec())],
        ),
        (
            "repository-hidden",
            vec![
                answer(404, json!({"message": "Not Found"})),
                answer(404, json!({"message": "Not Found"})),
            ],
        ),
    ];
    for (name, lookups) in cases {
        let b = bench(name).await;
        b.fake
            .inject(answer(503, json!({"message": "Service Unavailable"})));
        let operation = unknown(&b.publish("publish").await);
        for fault in lookups {
            b.fake.inject(fault);
        }
        assert_eq!(
            b.reconcile("publish").await,
            Outcome::Unknown { operation },
            "{name}"
        );
        assert!(
            b.fake
                .requests()
                .iter()
                .skip(1)
                .all(|request| request.method == "GET"),
            "{name}: reconciliation only reads"
        );
    }
}

#[tokio::test]
async fn the_connector_reaches_only_its_api_address_under_the_egress_rules() {
    // Another host than loopback, under loopback rules: refused before any connection.
    let b = bench_with("elsewhere", connector_limits(), Some("http://10.255.255.1")).await;
    let (operation, class) = failed(&b.publish("publish").await);
    assert_eq!(class, "definite");
    assert!(
        b.failure(operation)["reason"]
            .as_str()
            .is_some_and(|r| r.contains("egress")),
        "{}",
        b.failure(operation)
    );
    assert!(b.fake.requests().is_empty());

    // A redirect to another origin: refused, nothing written.
    let b = bench("redirect").await;
    let port = b.fake.port();
    b.fake.inject(RepositoryFault::Redirect(format!(
        "http://other.example.test:{port}/elsewhere"
    )));
    let (_, class) = failed(&b.publish("publish").await);
    assert_eq!(class, "definite");
    assert!(b.fake.paths().is_empty());
    assert_eq!(b.fake.requests().len(), 1, "the redirect was not followed");

    // A file larger than a request may be: refused before sending.
    let mut small = connector_limits();
    small.max_request_bytes = 64;
    let b = bench_with("too-large", small, None).await;
    let (operation, class) = failed(&b.publish("publish").await);
    assert_eq!(class, "definite");
    assert!(
        b.failure(operation)["reason"]
            .as_str()
            .is_some_and(|r| r.contains("too large")),
        "{}",
        b.failure(operation)
    );
    assert!(b.fake.requests().is_empty());
}

// --- Proxies from the environment are never used (the child process gets them). ---

const PROXY_CHILD: &str = "DELEGO_CONNECTOR_PROXY_CHILD";

/// Does nothing unless started by the test below, with proxy variables in its environment.
#[tokio::test]
async fn proxy_child() {
    if std::env::var_os(PROXY_CHILD).is_none() {
        return;
    }
    let b = bench("proxy").await;
    let (operation, _) = succeeded(&b.publish("publish").await);
    assert_eq!(b.fake.paths(), [b.file_of(operation)]);
    println!("published directly");
}

#[tokio::test]
async fn proxies_from_the_environment_are_never_used() {
    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy");
    let proxy_url = format!(
        "http://127.0.0.1:{}",
        proxy.local_addr().expect("addr").port()
    );
    let used = Arc::new(AtomicUsize::new(0));
    let counted = used.clone();
    tokio::spawn(async move {
        while proxy.accept().await.is_ok() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    let output = tokio::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["proxy_child", "--exact", "--nocapture", "--test-threads=1"])
        .env(PROXY_CHILD, "1")
        .env("HTTP_PROXY", &proxy_url)
        .env("HTTPS_PROXY", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env("http_proxy", &proxy_url)
        .env("https_proxy", &proxy_url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .await
        .expect("child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("published directly"), "{stdout}");
    assert_eq!(
        used.load(Ordering::SeqCst),
        0,
        "the proxy got no connection"
    );
}

#[tokio::test]
async fn the_bytes_published_are_the_stored_artifacts_never_changed_ones() {
    // Bytes changed behind the artifact's hash (only same-user code could): the store refuses
    // them, and nothing is sent.
    let b = bench("changed").await;
    let stored = b
        .store
        .path_of(delego_artifacts::store::Kind::Artifact, &b.report.sha256);
    std::fs::write(&stored, b"tampered").expect("tamper");
    let (operation, class) = failed(&b.publish("publish").await);
    assert_eq!(class, "definite");
    assert!(
        b.failure(operation)["reason"]
            .as_str()
            .is_some_and(|r| r.contains("cannot be read")),
        "{}",
        b.failure(operation)
    );
    assert!(b.fake.requests().is_empty());
}
