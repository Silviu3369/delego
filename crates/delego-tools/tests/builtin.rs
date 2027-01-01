//! The built-in tools of W1 (M2 T2.14) through the dispatcher, like the fake tools in M1: the
//! run's scope, size limits, time limits and refused destinations.

#[path = "common/pages.rs"]
mod pages;

use delego_artifacts::store::{ContentStore, NewSource, Step, ingest_source};
use delego_domain::document::Way;
use delego_domain::{
    Clock, DataClass, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId, RunId,
    SideEffectClass, SystemIds, Taint, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    At, EntityMerge, EntityStatement, Fence, KnowledgeSource, Ledger, NewEvent, RelationStatement,
    Statement, StreamId, add_knowledge_schema, enable_knowledge_schema, knowledge_entity_named,
    last_payload_of, merge_entities, state_entity, state_relation,
};
use delego_policy::Envelope;
use delego_retrieval::index_source;
use delego_skills::acceptance::EntityLayer;
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use delego_testkit::MemoryCredentials;
use delego_tools::builtin::{
    ArtifactRead, ArtifactWrite, Builtins, GraphImpact, GraphNeighbours, InboxRead,
    KnowledgeSchemaRead, READ_MAX_BYTES, RecordedGraph, RelationPropose, SourceRead,
    WorkspaceSearch,
};
use delego_tools::{
    CallError, Dispatcher, Limits, Outcome, PinnedTool, ProposedCall, Registry, RunContext,
};
use pages::Pages;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

/// How long the first write is held after its bytes are in place, and the time limit of the
/// calls in the tests that use it. The hold is far longer than the limit, so the first call
/// always runs out of time; the limit is long enough for the second call to finish under load
/// (a new file, fsync and a SQLite commit; 200 ms was too short under `check-all`, T3.5).
const HELD_FIRST_WRITE: Duration = Duration::from_millis(3_000);
const TIME_LIMIT: Duration = Duration::from_millis(1_000);

/// What the content store's hook does: optionally hold the first write after its bytes are in
/// place (a write that outlives the time limit), and count finished writes.
#[derive(Default)]
struct Hold {
    first: AtomicBool,
    recorded: AtomicUsize,
}

struct World {
    dir: PathBuf,
    database: Arc<Database>,
    dispatcher: Dispatcher,
    run: RunContext,
    other: WorkspaceId,
    hold: Arc<Hold>,
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn world(name: &str, limits: Limits, hold_first_write: bool) -> World {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "builtin-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("inbox")).expect("inbox");
    let database = Arc::new(Database::open(&dir.join("delego.db"), &FixedClock).expect("open"));
    let (workspace, other) = (
        WorkspaceId::new(&mut SystemIds),
        WorkspaceId::new(&mut SystemIds),
    );
    let (task, run) = (TaskId::new(&mut SystemIds), RunId::new(&mut SystemIds));
    let (w, o, t, r) = (
        workspace.to_string(),
        other.to_string(),
        task.to_string(),
        run.to_string(),
    );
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
                created_at: NOW,
            },
            move |tx| {
                for id in [&w, &o] {
                    tx.execute(
                        "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 1)",
                        params![id],
                    )?;
                }
                tx.execute(
                    "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
                     VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
                    params![t, w],
                )?;
                tx.execute(
                    "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, fence,
                                       lease_owner, lease_expires_at, created_at)
                     VALUES (?1, ?2, 'ACTIVE', 'ACTING', '{\"data_class\":\"INTERNAL\"}', 0, 1,
                             'worker-a', ?3, 1)",
                    params![r, t, NOW.unix_millis() + 600_000],
                )?;
                Ok(())
            },
        )
        .expect("run created");

    let hold = Arc::new(Hold::default());
    hold.first.store(hold_first_write, Ordering::SeqCst);
    let hook = hold.clone();
    let store = ContentStore::new(&dir).with_hook(move |step| match step {
        Step::Renamed if hook.first.swap(false, Ordering::SeqCst) => {
            std::thread::sleep(HELD_FIRST_WRITE);
        }
        Step::Recorded => {
            hook.recorded.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    });
    let builtins = Builtins {
        database: database.clone(),
        store: Arc::new(store),
        inbox: dir.join("inbox"),
        reads: Arc::new(Pages {
            version: "1.10.0".to_string(),
            ..Pages::default()
        }),
        clock: Arc::new(FixedClock),
    };
    let mut registry = Registry::new();
    for tool in builtins.tools() {
        registry.register(tool).expect("register");
    }
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[])),
        Arc::new(FixedClock),
        limits,
    );
    let run = RunContext {
        fence: Fence { run, value: 1 },
        workspace,
        taint: Taint::CLEAN,
        envelope: Envelope {
            tools: dispatcher.registry().ids().map(str::to_string).collect(),
            max_class: SideEffectClass::R2,
        },
        tool_calls_remaining: 100,
        data_class: DataClass::Internal,
        connections: BTreeMap::new(),
        owned_outputs: None,
        pinned_tools: None,
    };
    World {
        dir,
        database,
        dispatcher,
        run,
        other,
        hold,
    }
}

impl World {
    /// A workspace document, ingested and indexed as Core does it.
    fn document(
        &self,
        workspace: WorkspaceId,
        origin: &str,
        class: DataClass,
        text: &str,
    ) -> String {
        let store = ContentStore::new(&self.dir);
        let source = ingest_source(
            &store,
            &self.database,
            NewSource {
                workspace,
                origin: origin.to_string(),
                media_type: "text/markdown".to_string(),
                way: Way::Added,
                data_class: class,
            },
            text.as_bytes(),
            NOW,
        )
        .expect("ingest");
        index_source(&self.database, &source.id, text).expect("index");
        source.id
    }

    fn count(&self, sql: &str) -> i64 {
        Connection::open(self.dir.join("delego.db"))
            .expect("raw")
            .query_row(sql, [], |row| row.get(0))
            .expect("count")
    }

    /// Why the last definite failure was one, as recorded with it (and shown to the model by the
    /// engine).
    fn last_reason(&self) -> String {
        let failed: String = Connection::open(self.dir.join("delego.db"))
            .expect("raw")
            .query_row(
                "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
                 WHERE e.kind = 'operation.failed' ORDER BY e.gseq DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .expect("event");
        let failed: Value = serde_json::from_str(&failed).expect("json");
        assert_eq!(failed["error_class"], "definite");
        failed["reason"].as_str().expect("a reason").to_string()
    }

    async fn dispatch(&self, step: &str, tool: &str, arguments: &Value) -> Outcome {
        let arguments = arguments.to_string();
        self.dispatcher
            .dispatch(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool,
                    arguments: &arguments,
                },
            )
            .await
            .expect("dispatch")
    }

    async fn reconcile(&self, step: &str, tool: &str, arguments: &Value) -> Outcome {
        let arguments = arguments.to_string();
        self.dispatcher
            .reconcile(
                &self.run,
                ProposedCall {
                    step_key: step,
                    tool,
                    arguments: &arguments,
                },
            )
            .await
            .expect("reconcile")
    }
}

fn receipt(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Succeeded { receipt, .. } => receipt,
        other => panic!("expected success, got {other:?}"),
    }
}

fn failed_definitely(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Failed { error_class, .. } if error_class == "definite")
}

fn rejected_arguments(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Rejected(CallError::InvalidArguments(_)))
}

/// Id, class, egress, destination argument, idempotent, queryable.
type Row<'a> = (&'a str, SideEffectClass, bool, Option<&'a str>, bool, bool);

#[test]
fn descriptors_state_class_destination_and_recovery() {
    let world = world("descriptors", Limits::default(), false);
    let registry = world.dispatcher.registry();
    let table: Vec<Row> = [
        WorkspaceSearch::ID,
        SourceRead::ID,
        InboxRead::ID,
        ArtifactWrite::ID,
    ]
    .iter()
    .map(|id| {
        let d = registry.descriptor(id).expect("registered");
        (
            *id,
            d.class,
            d.egress,
            d.destination_argument.as_deref(),
            d.idempotent,
            d.queryable,
        )
    })
    .collect();
    use SideEffectClass::*;
    assert_eq!(
        table,
        [
            ("workspace.search", R1, false, None, true, false),
            ("source.read", R1, false, None, true, false),
            ("inbox.read", R1, false, Some("name"), true, false),
            ("artifact.write", R2, false, Some("path"), true, false),
        ]
    );
}

#[tokio::test]
async fn workspace_search_returns_only_the_runs_scope_within_its_budget() {
    let world = world("search", Limits::default(), false);
    let mine = world.run.workspace;
    let allowed = world.document(mine, "file:a.md", DataClass::Internal, "Revenue grew.");
    world.document(
        mine,
        "file:board.md",
        DataClass::Confidential,
        "revenue revenue",
    );
    world.document(
        mine,
        "file:keys.md",
        DataClass::Secret,
        "revenue revenue revenue",
    );
    world.document(
        world.other,
        "file:a.md",
        DataClass::Public,
        "revenue revenue",
    );

    let found = receipt(
        world
            .dispatch("s1", WorkspaceSearch::ID, &json!({"query": "revenue"}))
            .await,
    );
    let passages = found["passages"].as_array().expect("passages");
    assert_eq!(passages.len(), 1, "{found}");
    assert_eq!(passages[0]["source_id"], allowed.as_str());
    assert_eq!(passages[0]["text"], "Revenue grew.");
    assert_eq!(passages[0]["data_class"], "INTERNAL");

    // The audit trail names the tool and its class (T2.16).
    let proposed: String = Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'operation.proposed' ORDER BY e.gseq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("event");
    let proposed: Value = serde_json::from_str(&proposed).expect("json");
    assert_eq!(
        proposed["tool"],
        json!({"id": "workspace.search", "version": "1", "class": "R1"})
    );

    // Many matching passages: the answer stays within the token budget (about 4 bytes each).
    let long = (0..200)
        .map(|n| format!("revenue line {n} {}", "y".repeat(300)))
        .collect::<Vec<_>>()
        .join("\n\n");
    world.document(mine, "file:long.md", DataClass::Internal, &long);
    let many = receipt(
        world
            .dispatch(
                "s2",
                WorkspaceSearch::ID,
                &json!({"query": "revenue", "limit": 20}),
            )
            .await,
    );
    let text: usize = many["passages"]
        .as_array()
        .expect("passages")
        .iter()
        .map(|p| p["text"].as_str().expect("text").len())
        .sum();
    assert!(text <= 4 * 4_000, "{text} bytes");

    // Arguments outside the schema are refused before anything is recorded.
    let before = world.count("SELECT COUNT(*) FROM operations");
    for bad in [
        json!({"query": "x".repeat(501)}),
        json!({"query": ""}),
        json!({"query": "revenue", "limit": 21}),
        json!({"query": "revenue", "workspace": world.other.to_string()}),
    ] {
        assert!(
            rejected_arguments(&world.dispatch("s3", WorkspaceSearch::ID, &bad).await),
            "{bad}"
        );
    }
    assert_eq!(world.count("SELECT COUNT(*) FROM operations"), before);
}

#[tokio::test]
async fn source_read_is_bounded_and_refuses_what_the_run_may_not_read() {
    let world = world("source", Limits::default(), false);
    let mine = world.run.workspace;
    let text = (0..60)
        .map(|n| format!("paragraph {n} {}", "z".repeat(1_000)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let id = world.document(mine, "file:long.md", DataClass::Internal, &text);

    // Read in bounded parts until the end; together they are the whole text.
    let (mut parts, mut start, mut step) = (Vec::new(), json!(0), 0);
    while !start.is_null() {
        step += 1;
        let part = receipt(
            world
                .dispatch(
                    &format!("r{step}"),
                    SourceRead::ID,
                    &json!({"source_id": id, "start": start}),
                )
                .await,
        );
        let chunk = part["text"].as_str().expect("text").to_string();
        assert!(chunk.len() <= READ_MAX_BYTES, "{} bytes", chunk.len());
        parts.push(chunk);
        start = part["next"].clone();
    }
    assert!(step > 3, "a long source takes several reads");
    assert_eq!(parts.join("\n\n"), text);

    // Unknown, foreign, too high a class, secret: the same definite failure, recorded.
    let confidential = world.document(mine, "file:c.md", DataClass::Confidential, "c");
    let secret = world.document(mine, "file:s.md", DataClass::Secret, "s");
    let foreign = world.document(world.other, "file:f.md", DataClass::Public, "f");
    for (n, refused) in [confidential, secret, foreign, "src_unknown".to_string()]
        .iter()
        .enumerate()
    {
        let outcome = world
            .dispatch(
                &format!("x{n}"),
                SourceRead::ID,
                &json!({"source_id": refused}),
            )
            .await;
        assert!(failed_definitely(&outcome), "{refused}: {outcome:?}");
    }
    assert!(rejected_arguments(
        &world
            .dispatch("x9", SourceRead::ID, &json!({"source_id": id, "start": -1}))
            .await
    ));
}

#[tokio::test]
async fn inbox_read_ingests_an_untrusted_file_and_refuses_names_outside_the_inbox() {
    let mut world = world("inbox", Limits::default(), false);
    let inbox = world.dir.join("inbox");
    std::fs::write(inbox.join("notes.md"), "Market share rose to 31%.").expect("file");

    let read = receipt(
        world
            .dispatch("i1", InboxRead::ID, &json!({"name": "notes.md"}))
            .await,
    );
    assert_eq!(read["text"], "Market share rose to 31%.");
    assert_eq!(read["data_class"], "INTERNAL");
    let source = read["source_id"].as_str().expect("id").to_string();
    assert_eq!(
        world.count(&format!(
            "SELECT COUNT(*) FROM sources WHERE id = '{source}' AND taint = 1 AND data_class = 'INTERNAL'"
        )),
        1,
        "ingested as untrusted"
    );
    // Searchable afterwards, and reading it again gives the same version.
    let found = receipt(
        world
            .dispatch("i2", WorkspaceSearch::ID, &json!({"query": "market"}))
            .await,
    );
    assert_eq!(found["passages"][0]["source_id"], source.as_str());
    let again = receipt(
        world
            .dispatch("i3", InboxRead::ID, &json!({"name": "notes.md"}))
            .await,
    );
    assert_eq!(again["source_id"], source.as_str());

    // Refused destinations: nothing outside the inbox is read, nothing new is ingested.
    std::fs::write(world.dir.join("outside.md"), "secret plans").expect("outside");
    std::fs::write(inbox.join("big.md"), vec![b'x'; 1024 * 1024 + 1]).expect("big");
    std::fs::write(inbox.join("binary.txt"), [0xff, 0xfe, 0x00]).expect("binary");
    std::fs::write(inbox.join("tool.exe"), "MZ").expect("exe");
    let link = inbox.join("link");
    let made = std::os::windows::fs::symlink_dir(&world.dir, &link).is_ok()
        || std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&world.dir)
            .output()
            .is_ok_and(|output| output.status.success());
    assert!(made, "a link or junction out of the inbox");
    let sources = world.count("SELECT COUNT(*) FROM sources");
    let names = [
        "../outside.md",
        "sub/../../outside.md",
        "link/outside.md",
        r"C:\Windows\win.ini",
        "notes.md:stream",
        "NUL.md",
        "missing.md",
        "big.md",
        "binary.txt",
        "tool.exe",
    ];
    for (n, name) in names.iter().enumerate() {
        let outcome = world
            .dispatch(&format!("bad{n}"), InboxRead::ID, &json!({"name": name}))
            .await;
        assert!(failed_definitely(&outcome), "{name}: {outcome:?}");
    }
    assert_eq!(
        world.last_reason(),
        "only .md, .txt, .csv, .json, .pdf, .docx and .xlsx files are read"
    );

    // None of them became a document: a file that is not text is refused before it is stored, so
    // it never stands as a version nobody can read (independent review of T9.12, finding 1).
    assert_eq!(world.count("SELECT COUNT(*) FROM sources"), sources);

    // A run allowed only public data cannot read inbox files.
    world.run.data_class = DataClass::Public;
    let outcome = world
        .dispatch("p1", InboxRead::ID, &json!({"name": "notes.md"}))
        .await;
    assert!(failed_definitely(&outcome), "{outcome:?}");
}

/// M10 T10.7 (ADR-037, 9): what a run is given of a PDF, Word or Excel file names, beside the
/// text and never in it, where each passage stands, how a person sees it, the file, and what in
/// it was not read.
#[tokio::test]
async fn q29_a_run_is_told_where_the_text_of_a_file_stands() {
    let world = world("read-file", Limits::default(), false);
    let inbox = world.dir.join("inbox");
    let bytes = "Backups run at night.\x0c-Restores are tried monthly.\x0cKeys rotate yearly.";
    std::fs::write(inbox.join("policy.PDF"), bytes).expect("inbox file");
    let name = json!({"name": "policy.PDF"});
    let read = receipt(world.dispatch("i1", InboxRead::ID, &name).await);
    assert_eq!(
        read["text"],
        "Backups run at night.\n\n-Restores are tried monthly.\n\nKeys rotate yearly."
    );
    assert_eq!(
        read["places"],
        json!([
            {"first": 0, "last": 0, "place": "page 1"},
            {"first": 1, "last": 1, "place": "page 2", "marks": ["white"]},
            {"first": 2, "last": 2, "place": "page 3"},
        ])
    );
    let sha256 = Sha256::digest(bytes);
    let sha256: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        read["file"],
        json!({"kind": "PDF", "sha256": sha256, "not_read": "2 comments"})
    );
    assert_eq!(
        world.count("SELECT COUNT(*) FROM sources WHERE taint = 1 AND way = 'INBOX'"),
        1
    );

    // Read on, what was not read is not said again.
    let source = read["source_id"].as_str().expect("id");
    let from = json!({"source_id": source, "start": 2});
    let rest = receipt(world.dispatch("s1", SourceRead::ID, &from).await);
    assert_eq!(rest["text"], "Keys rotate yearly.");
    assert_eq!(
        rest["places"],
        json!([{"first": 2, "last": 2, "place": "page 3"}])
    );
    assert_eq!(rest["file"], json!({"kind": "PDF", "sha256": sha256}));

    // A passage found names the same.
    let query = json!({"query": "restores"});
    let found = receipt(world.dispatch("w1", WorkspaceSearch::ID, &query).await);
    let hit = &found["passages"][0];
    assert_eq!(hit["place"], "page 2");
    assert_eq!(hit["marks"], json!(["white"]));
    assert_eq!(hit["file"]["sha256"], read["file"]["sha256"]);

    // Of a text nothing is added.
    std::fs::write(inbox.join("notes.md"), "Restores are tried.").expect("inbox file");
    let text = receipt(
        world
            .dispatch("i2", InboxRead::ID, &json!({"name": "notes.md"}))
            .await,
    );
    for key in ["places", "file"] {
        assert_eq!(text.get(key), None, "{key}");
    }
}

/// M10 T10.7: a refused file says why, and nothing of it is kept. A file's reading may take longer
/// than another call: it waits for its turn.
#[tokio::test]
async fn q29_a_file_that_is_not_read_says_why_and_one_read_slowly_is_waited_for() {
    let limits = Limits {
        call_timeout: TIME_LIMIT,
        ..Limits::default()
    };
    let world = world("refused-file", limits, false);
    let inbox = world.dir.join("inbox");
    for (step, name, bytes, why) in [
        (
            "r1",
            "locked.docx",
            "!",
            "the file was not read: it needs a password",
        ),
        (
            "r2",
            "later.xlsx",
            "?try again later",
            "the file was not read: try again later",
        ),
    ] {
        std::fs::write(inbox.join(name), bytes).expect("inbox file");
        let outcome = world
            .dispatch(step, InboxRead::ID, &json!({"name": name}))
            .await;
        assert!(failed_definitely(&outcome), "{name}: {outcome:?}");
        assert_eq!(world.last_reason(), why);
    }
    assert_eq!(world.count("SELECT COUNT(*) FROM sources"), 0);
    assert!(pages::SLOW > TIME_LIMIT);
    std::fs::write(inbox.join("slow.pdf"), "~Read at last.").expect("inbox file");
    let slow = json!({"name": "slow.pdf"});
    let read = receipt(world.dispatch("s1", InboxRead::ID, &slow).await);
    assert_eq!(read["text"], "~Read at last.");
}

/// M7 T7.2 (found in W4 live): an Investigator called `inbox.read` with the name of a document
/// already in the workspace, twice, before it searched. The tool's description and its refusal
/// say that it reads only the files the person added to the inbox, and what reads a document
/// instead, without naming another tool: a run is offered only some tools (M5 T5.18).
#[tokio::test]
async fn inbox_read_says_a_workspace_document_is_not_an_inbox_file() {
    let world = world("inbox-document", Limits::default(), false);
    let description = world
        .dispatcher
        .registry()
        .descriptor(InboxRead::ID)
        .expect("registered")
        .description
        .clone();
    let outcome = world
        .dispatch("d1", InboxRead::ID, &json!({"name": "north.md"}))
        .await;
    assert!(failed_definitely(&outcome), "{outcome:?}");
    let reason: String = Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .query_row(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.kind = 'operation.failed' ORDER BY e.gseq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .expect("event");
    let reason: Value = serde_json::from_str(&reason).expect("json");
    let reason = reason["reason"].as_str().expect("reason").to_string();
    for text in [&description, &reason] {
        assert!(
            text.contains("only files the person added to the inbox"),
            "{text}"
        );
        assert!(
            text.contains("a document already in the workspace is not one of them"),
            "{text}"
        );
        assert!(text.contains("search the workspace"), "{text}");
        for other in ["workspace.search", "source.read", "artifact.read"] {
            assert!(!text.contains(other), "{other} named in: {text}");
        }
    }
    assert!(reason.starts_with("no such file in the inbox"), "{reason}");
}

#[tokio::test]
async fn artifact_write_records_versions_in_the_runs_workspace_and_refuses_bad_paths() {
    let mut world = world("artifact", Limits::default(), false);
    let write = |content: &str| json!({"path": "reports/q3.md", "media_type": "text/markdown", "content": content});
    let first = receipt(
        world
            .dispatch("a1", ArtifactWrite::ID, &write("# Q3"))
            .await,
    );
    assert_eq!(
        (first["path"].as_str(), first["version"].as_u64()),
        (Some("reports/q3.md"), Some(1))
    );
    let id = first["artifact_id"].as_str().expect("id").to_string();
    let (workspace, run) = (
        world.run.workspace.to_string(),
        world.run.fence.run.to_string(),
    );
    assert_eq!(
        world.count(&format!(
            "SELECT COUNT(*) FROM artifacts WHERE id = '{id}' AND workspace_id = '{workspace}'
             AND run_id = '{run}' AND taint = 0"
        )),
        1
    );
    let same = receipt(
        world
            .dispatch("a2", ArtifactWrite::ID, &write("# Q3"))
            .await,
    );
    assert_eq!(
        same["artifact_id"],
        id.as_str(),
        "unchanged bytes: no new version"
    );
    let changed = receipt(
        world
            .dispatch("a3", ArtifactWrite::ID, &write("# Q3, revised"))
            .await,
    );
    assert_eq!(changed["version"], 2);

    // A tainted run writes tainted artifacts.
    world.run.taint = Taint::UNTRUSTED;
    let tainted = receipt(
        world
            .dispatch("a4", ArtifactWrite::ID, &write("from the web"))
            .await,
    );
    let tainted_id = tainted["artifact_id"].as_str().expect("id");
    assert_eq!(
        world.count(&format!(
            "SELECT taint FROM artifacts WHERE id = '{tainted_id}'"
        )),
        1
    );

    // Too large or an unknown media type: refused before any record.
    let operations = world.count("SELECT COUNT(*) FROM operations");
    let huge =
        json!({"path": "x.md", "media_type": "text/markdown", "content": "x".repeat(1_000_001)});
    assert!(rejected_arguments(
        &world.dispatch("b1", ArtifactWrite::ID, &huge).await
    ));
    let odd = json!({"path": "x.html", "media_type": "text/html", "content": "<p>"});
    assert!(rejected_arguments(
        &world.dispatch("b2", ArtifactWrite::ID, &odd).await
    ));
    assert_eq!(world.count("SELECT COUNT(*) FROM operations"), operations);

    // Refused destinations: a definite failure, and no artifact.
    let artifacts = world.count("SELECT COUNT(*) FROM artifacts");
    for (n, path) in [
        "../outside.md",
        r"C:\Windows\x.md",
        "a.md:stream",
        "CON.md",
        "dir/",
    ]
    .iter()
    .enumerate()
    {
        let bad = json!({"path": path, "media_type": "text/plain", "content": "x"});
        let outcome = world
            .dispatch(&format!("c{n}"), ArtifactWrite::ID, &bad)
            .await;
        assert!(failed_definitely(&outcome), "{path}: {outcome:?}");
    }
    assert_eq!(world.count("SELECT COUNT(*) FROM artifacts"), artifacts);

    // The envelope still decides: a run limited to R1 cannot write.
    world.run.envelope.max_class = SideEffectClass::R1;
    let outcome = world
        .dispatch("d1", ArtifactWrite::ID, &write("blocked"))
        .await;
    assert!(matches!(outcome, Outcome::Denied { .. }), "{outcome:?}");
}

#[tokio::test]
async fn a_write_past_the_time_limit_is_unknown_and_reconciling_it_leaves_one_version() {
    let limits = Limits {
        call_timeout: TIME_LIMIT,
        ..Limits::default()
    };
    let world = world("timeout", limits, true);
    let write = json!({"path": "report.md", "media_type": "text/markdown", "content": "# Report"});

    // The first write is held after its bytes are in place: no answer in time.
    let outcome = world.dispatch("w1", ArtifactWrite::ID, &write).await;
    assert!(matches!(outcome, Outcome::Unknown { .. }), "{outcome:?}");
    // Re-sent with the same key while the first write is still under way: one version either way.
    let settled = receipt(world.reconcile("w1", ArtifactWrite::ID, &write).await);
    assert_eq!(settled["version"], 1);
    for _ in 0..200 {
        if world.hold.recorded.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        world.hold.recorded.load(Ordering::SeqCst),
        2,
        "both writes finished"
    );
    assert_eq!(world.count("SELECT COUNT(*) FROM artifacts"), 1);
    assert_eq!(
        world.count("SELECT COUNT(*) FROM operations WHERE status = 'SUCCEEDED'"),
        1
    );
}

#[tokio::test]
async fn an_inbox_read_past_the_time_limit_is_reconciled_by_reading_again() {
    let limits = Limits {
        call_timeout: TIME_LIMIT,
        ..Limits::default()
    };
    let world = world("inbox-timeout", limits, true);
    std::fs::write(world.dir.join("inbox").join("notes.md"), "slow disk").expect("file");
    let name = json!({"name": "notes.md"});
    let outcome = world.dispatch("t1", InboxRead::ID, &name).await;
    assert!(matches!(outcome, Outcome::Unknown { .. }), "{outcome:?}");
    let read = receipt(world.reconcile("t1", InboxRead::ID, &name).await);
    assert_eq!(read["text"], "slow disk");
    for _ in 0..200 {
        if world.hold.recorded.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        world.count("SELECT COUNT(*) FROM sources"),
        1,
        "ingested once"
    );
}

/// M9 T9.7 (ADR-036, 7): a synced document's origin is `sync:<source id>/<path>`; a model is
/// told the source's name and the path in its folder instead, never the id or anything of this
/// computer, by search and by reading alike. The local record keeps the id.
#[tokio::test]
async fn q27_a_model_is_told_a_synced_documents_source_name_and_path() {
    let world = world("synced-names", Limits::default(), false);
    let mine = world.run.workspace;
    let account = delego_ledger::add_account(
        &world.database,
        mine,
        delego_ledger::NewAccount {
            id: delego_domain::ConnectionId::new(&mut SystemIds),
            name: "company-docs".to_string(),
            connector: "repository".to_string(),
            destination: "owner/repository".to_string(),
        },
        EventId::new(&mut SystemIds),
        NOW,
    )
    .expect("account");
    let source = delego_ledger::sync_sources::add_sync_source(
        &world.database,
        mine,
        delego_ledger::sync_sources::NewSyncSource {
            id: delego_domain::SyncSourceId::new(&mut SystemIds),
            name: "Company handbook".to_string(),
            account_id: account.id,
            branch: "main".to_string(),
            folder: "docs".to_string(),
            data_class: DataClass::Internal,
            by: "the person".to_string(),
        },
        EventId::new(&mut SystemIds),
        NOW,
    )
    .expect("source");
    let origin = format!("sync:{}/notes/policy.md", source.id);
    let synced = world.document(
        mine,
        &origin,
        DataClass::Internal,
        "Every invoice is approved by finance.",
    );

    let found = receipt(
        world
            .dispatch("s1", WorkspaceSearch::ID, &json!({"query": "invoice"}))
            .await,
    );
    let told: Vec<&Value> = found["passages"]
        .as_array()
        .expect("passages")
        .iter()
        .filter(|p| p["source_id"] == synced.as_str())
        .map(|p| &p["origin"])
        .collect();
    assert_eq!(
        told,
        [&json!("sync:Company handbook/notes/policy.md")],
        "{found}"
    );
    let read = receipt(
        world
            .dispatch("s2", SourceRead::ID, &json!({"source_id": synced}))
            .await,
    );
    assert_eq!(
        read["origin"], "sync:Company handbook/notes/policy.md",
        "{read}"
    );
    for told in [&found, &read] {
        assert!(!told.to_string().contains(&source.id), "{told}");
    }
    assert_eq!(
        world.count(&format!(
            "SELECT COUNT(*) FROM sources WHERE id = '{synced}' AND origin = '{origin}'"
        )),
        1
    );
}

/// No local path reaches a model (Silviu, 25 Nov 2026): a document's `file:` origin is given in
/// a tool's answer by its file name only, as the WebView gets it, so neither the folders nor the
/// Windows user name in them leave the computer with a model call. Other origins are unchanged.
/// The full path stays in the local record of the source.
#[tokio::test]
async fn a_model_is_told_a_files_name_never_its_local_path() {
    let world = world("names", Limits::default(), false);
    let mine = world.run.workspace;
    let windows = world.document(
        mine,
        "file:C:\\Users\\someone\\Documents\\Board\\q3 results.md",
        DataClass::Internal,
        "Revenue grew 12%.",
    );
    let slashes = world.document(
        mine,
        "file:/home/someone/notes/costs.md",
        DataClass::Internal,
        "Revenue costs rose 4%.",
    );
    let web = world.document(
        mine,
        "web:https://docs.example.test/revenue",
        DataClass::Internal,
        "Revenue guidance.",
    );

    let found = receipt(
        world
            .dispatch("n1", WorkspaceSearch::ID, &json!({"query": "revenue"}))
            .await,
    );
    let origins: BTreeMap<String, String> = found["passages"]
        .as_array()
        .expect("passages")
        .iter()
        .map(|p| {
            (
                p["source_id"].as_str().expect("id").to_string(),
                p["origin"].as_str().expect("origin").to_string(),
            )
        })
        .collect();
    assert_eq!(origins[&windows], "file:q3 results.md", "{found}");
    assert_eq!(origins[&slashes], "file:costs.md", "{found}");
    assert_eq!(
        origins[&web], "web:https://docs.example.test/revenue",
        "{found}"
    );

    let read = receipt(
        world
            .dispatch("n2", SourceRead::ID, &json!({"source_id": windows}))
            .await,
    );
    assert_eq!(read["origin"], "file:q3 results.md", "{read}");

    // A file of the inbox: its name, never the data folder's path.
    std::fs::write(world.dir.join("inbox").join("note.md"), "Churn rose.").expect("file");
    let inbox = receipt(
        world
            .dispatch("n3", InboxRead::ID, &json!({"name": "note.md"}))
            .await,
    );
    assert_eq!(inbox["origin"], "file:note.md", "{inbox}");

    // Nothing the model was told holds a folder; the local record keeps the full path.
    for told in [&found, &read, &inbox] {
        let text = told.to_string();
        assert!(!text.contains("someone"), "{text}");
        assert!(
            !text.contains("inbox\\\\") && !text.contains("inbox/"),
            "{text}"
        );
    }
    assert_eq!(
        world.count(&format!(
            "SELECT COUNT(*) FROM sources WHERE id = '{windows}' AND origin = 'file:C:\\Users\\someone\\Documents\\Board\\q3 results.md'"
        )),
        1
    );
}

// ---- M6 T6.2 (ADR-034 §5): a plan step's owned outputs, and `artifact.read` (gate Q24) ----

fn write_of(path: &str, content: &str) -> Value {
    json!({"path": path, "media_type": "text/markdown", "content": content})
}

#[tokio::test]
async fn q24_a_plan_steps_write_outside_its_outputs_is_refused_recorded_and_stores_nothing() {
    let mut world = world("owned", Limits::default(), false);
    world.run.owned_outputs = Some(vec!["notes/a.md".to_string()]);
    for (step, path) in [
        ("s1", "notes/b.md"),
        ("s2", "Notes/A.md"),
        ("s3", "notes/a.md.bak"),
    ] {
        let outcome = world
            .dispatch(step, ArtifactWrite::ID, &write_of(path, "x"))
            .await;
        match &outcome {
            Outcome::Rejected(CallError::NotOwned(reason)) => {
                assert!(reason.contains("`notes/a.md`"), "{reason}");
                assert!(reason.contains(&format!("`{path}`")), "{reason}");
            }
            other => panic!("{path}: expected a refusal, got {other:?}"),
        }
    }
    assert_eq!(
        world.count("SELECT count(*) FROM artifacts"),
        0,
        "nothing stored"
    );
    assert_eq!(
        world.count("SELECT count(*) FROM operations"),
        0,
        "refused before any operation exists"
    );
    assert_eq!(
        world.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        3,
        "each refusal is in the run's record"
    );

    // Its own output, also written with `\`: as the store names it.
    let written = receipt(
        world
            .dispatch("s4", ArtifactWrite::ID, &write_of(r"notes\a.md", "x"))
            .await,
    );
    assert_eq!(written["path"], "notes/a.md");

    // A run that is not a plan step writes as before.
    world.run.owned_outputs = None;
    receipt(
        world
            .dispatch("s5", ArtifactWrite::ID, &write_of("notes/b.md", "y"))
            .await,
    );
}

/// A run of `class` in the world's workspace that wrote an artifact at `path`; its id.
fn artifact_by_run_of_class(
    world: &World,
    workspace: WorkspaceId,
    class: &str,
    path: &str,
) -> String {
    let (task, run) = (TaskId::new(&mut SystemIds), RunId::new(&mut SystemIds));
    let raw = Connection::open(world.dir.join("delego.db")).expect("raw");
    raw.execute(
        "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
         VALUES (?1, ?2, 'silviu', 'g', '{}', 1)",
        params![task.to_string(), workspace.to_string()],
    )
    .expect("task");
    raw.execute(
        "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at)
         VALUES (?1, ?2, 'SUCCEEDED', 'FINALISING', ?3, 0, 1)",
        params![
            run.to_string(),
            task.to_string(),
            json!({"data_class": class}).to_string()
        ],
    )
    .expect("run");
    let store = ContentStore::new(&world.dir);
    delego_artifacts::store::create_artifact(
        &store,
        &world.database,
        delego_artifacts::store::NewArtifact {
            id: delego_domain::ArtifactId::new(&mut SystemIds),
            workspace,
            run: Some(run),
            path_id: path.to_string(),
            media_type: "text/markdown".to_string(),
            taint: false,
        },
        b"Board minutes.",
        NOW,
    )
    .expect("artifact")
    .id
}

#[tokio::test]
async fn q24_artifact_read_reads_an_exact_version_only_in_the_runs_workspace_and_class() {
    let world = world("artifact-read", Limits::default(), false);
    let written = receipt(
        world
            .dispatch(
                "w",
                ArtifactWrite::ID,
                &write_of("notes/read.md", "Revenue grew 12%."),
            )
            .await,
    );
    let id = written["artifact_id"].as_str().expect("id").to_string();
    // The world's own run wrote it: set its class, as Core pins it.
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute(
            "UPDATE runs SET pinned_config_json = ?1",
            params![json!({"data_class": "INTERNAL"}).to_string()],
        )
        .expect("class");

    let read = receipt(
        world
            .dispatch("r1", ArtifactRead::ID, &json!({"artifact_id": id}))
            .await,
    );
    assert_eq!(read["text"], "Revenue grew 12%.");
    assert_eq!(read["path"], "notes/read.md");
    assert_eq!(read["version"], 1);
    assert_eq!(read["sha256"], written["sha256"]);
    assert_eq!(read["data_class"], "INTERNAL");
    assert_eq!(read["next"], Value::Null);

    // Unknown, or of another workspace: refused before any operation, as any artifact argument.
    let other = artifact_by_run_of_class(&world, world.other, "INTERNAL", "notes/theirs.md");
    for (step, artifact) in [("r2", "nope".to_string()), ("r3", other)] {
        let outcome = world
            .dispatch(step, ArtifactRead::ID, &json!({"artifact_id": artifact}))
            .await;
        assert!(
            matches!(outcome, Outcome::Rejected(CallError::UnknownArtifact(_))),
            "{outcome:?}"
        );
    }

    // Above the run's class: an output it may not read, with nothing of its content.
    let board = artifact_by_run_of_class(
        &world,
        world.run.workspace,
        "CONFIDENTIAL",
        "notes/board.md",
    );
    let outcome = world
        .dispatch("r4", ArtifactRead::ID, &json!({"artifact_id": board}))
        .await;
    assert!(failed_definitely(&outcome), "{outcome:?}");
    let text: String = Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .query_row(
            "SELECT group_concat(CAST(p.body AS TEXT), ' ') FROM events e
             JOIN payloads p ON p.id = e.payload_ref WHERE e.kind LIKE 'operation.%'",
            [],
            |row| row.get(0),
        )
        .expect("payloads");
    assert!(text.contains("an output you may not read"), "{text}");
    assert!(!text.contains("Board minutes"), "nothing of its content");
}

/// The task of the run that wrote `artifact`.
fn task_of_artifact(world: &World, artifact: &str) -> String {
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .query_row(
            "SELECT r.task_id FROM artifacts a JOIN runs r ON r.id = a.run_id WHERE a.id = ?1",
            params![artifact],
            |row| row.get(0),
        )
        .expect("task")
}

/// Third independent review, 28 Nov 2026 (finding 4): a run of a plan step reads nothing a step
/// of its own plan run wrote that its coordinator has not checked yet, unless it waits for that
/// coordinator: the board hides the id, and an id passed on in a note is refused here.
#[tokio::test]
async fn q24_artifact_read_refuses_an_output_its_coordinator_has_not_checked_yet() {
    let world = world("artifact-unchecked", Limits::default(), false);
    let workspace = world.run.workspace;
    let step = |key: &str, waits_for: &[&str], outputs: &[&str]| delego_ledger::PlanStep {
        key: key.to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: format!("Do the {key} part."),
        task: json!({"config": {"data_class": "INTERNAL"}, "acceptance": {}}),
        waits_for: waits_for.iter().map(|key| key.to_string()).collect(),
        inputs: Vec::new(),
        outputs: outputs.iter().map(|path| path.to_string()).collect(),
        coordinates: Vec::new(),
        tools: Vec::new(),
        fan_out: None,
    };
    // `read`; `check`, its coordinator; `side`, which waits for nothing: the world's run.
    let mut check = step("check", &["read"], &[]);
    check.coordinates = vec!["read".to_string()];
    let fields = delego_ledger::PlanFields {
        name: "Read, check, side".to_string(),
        steps: vec![
            step("read", &[], &["notes/read.md"]),
            check,
            step("side", &[], &[]),
        ],
        limits: delego_ledger::PlanLimits {
            model_calls: 10,
            total_tokens: 10_000,
            rework_rounds: 1,
            deadline_ms: 3_600_000,
        },
    };
    let plan = delego_ledger::add_plan(
        &world.database,
        workspace,
        delego_domain::PlanId::new(&mut SystemIds),
        fields,
        event(),
        NOW,
    )
    .expect("plan");
    let plan_run = delego_domain::PlanRunId::new(&mut SystemIds);
    delego_ledger::start_plan_run(
        &world.database,
        workspace,
        &plan.id,
        1,
        "test",
        plan_run,
        event(),
        NOW,
    )
    .expect("plan run");
    let written = artifact_by_run_of_class(&world, workspace, "INTERNAL", "notes/read.md");
    let raw = Connection::open(world.dir.join("delego.db")).expect("raw");
    let set_step = |key: &str, status: &str, task: &str| {
        raw.execute(
            "UPDATE plan_run_steps SET status = ?3, task_id = ?4, started_at = 1
             WHERE plan_run_id = ?1 AND step_key = ?2",
            params![plan_run.to_string(), key, status, task],
        )
        .expect("step");
    };
    set_step("read", "SUCCEEDED", &task_of_artifact(&world, &written));
    // `read` wrote a second version with the same run, and recorded that one when it succeeded.
    let read_run: String = raw
        .query_row(
            "SELECT run_id FROM artifacts WHERE id = ?1",
            params![written],
            |row| row.get(0),
        )
        .expect("read's run");
    let store = ContentStore::new(&world.dir);
    let recorded = delego_artifacts::store::create_artifact(
        &store,
        &world.database,
        delego_artifacts::store::NewArtifact {
            id: delego_domain::ArtifactId::new(&mut SystemIds),
            workspace,
            run: Some(read_run.parse().expect("run id")),
            path_id: "notes/read.md".to_string(),
            media_type: "text/markdown".to_string(),
            taint: false,
        },
        b"Board minutes, checked.",
        NOW,
    )
    .expect("the recorded version");
    raw.execute(
        "UPDATE plan_run_steps SET outputs_json = ?2 WHERE plan_run_id = ?1 AND step_key = 'read'",
        params![
            plan_run.to_string(),
            json!([{"path": "notes/read.md", "artifact_id": recorded.id, "version": recorded.version,
                    "sha256": "ab".repeat(32), "data_class": "INTERNAL"}])
            .to_string()
        ],
    )
    .expect("outputs");
    let own_task: String = raw
        .query_row(
            "SELECT task_id FROM runs WHERE status = 'ACTIVE'",
            [],
            |row| row.get(0),
        )
        .expect("the world's task");
    set_step("side", "RUNNING", &own_task);

    // `check` has not run: `side` may not read what `read` wrote, whatever told it the id.
    let outcome = world
        .dispatch("u1", ArtifactRead::ID, &json!({"artifact_id": written}))
        .await;
    assert!(failed_definitely(&outcome), "{outcome:?}");
    let text: String = raw
        .query_row(
            "SELECT group_concat(CAST(p.body AS TEXT), ' ') FROM events e
             JOIN payloads p ON p.id = e.payload_ref WHERE e.kind LIKE 'operation.%'",
            [],
            |row| row.get(0),
        )
        .expect("payloads");
    assert!(text.contains("has not checked yet"), "{text}");
    assert!(!text.contains("Board minutes"), "nothing of its content");

    // Once `check` succeeded, it reads the version `read` recorded, and only that one (fourth
    // independent review, 28 Nov 2026, finding 3): never the one written before it, which its
    // coordinator may have sent back.
    let checker = artifact_by_run_of_class(&world, workspace, "INTERNAL", "notes/check.md");
    set_step("check", "SUCCEEDED", &task_of_artifact(&world, &checker));
    let read = receipt(
        world
            .dispatch("u2", ArtifactRead::ID, &json!({"artifact_id": recorded.id}))
            .await,
    );
    assert_eq!(read["text"], "Board minutes, checked.");
    let outcome = world
        .dispatch("u3", ArtifactRead::ID, &json!({"artifact_id": written}))
        .await;
    assert!(failed_definitely(&outcome), "{outcome:?}");
}

/// Fifth independent review, 28 Nov 2026 (finding 1): a run calls a tool only as it was when
/// Core created the run (its version, class and egress). Another tool under the same id (a
/// re-review, another server's tool) or a tool the run was not created with is refused before
/// any operation exists, and the refusal is in the run's record.
#[tokio::test]
async fn a_run_calls_a_tool_only_as_it_was_pinned_when_the_run_was_created() {
    let mut world = world("pinned", Limits::default(), false);
    let descriptor = world
        .dispatcher
        .registry()
        .descriptor(ArtifactWrite::ID)
        .expect("artifact.write")
        .clone();
    let pin = |version: &str, class: SideEffectClass, egress: bool| {
        Some(BTreeMap::from([(
            ArtifactWrite::ID.to_string(),
            PinnedTool {
                version: version.to_string(),
                class,
                egress,
            },
        )]))
    };
    // As pinned: it runs.
    world.run.pinned_tools = pin(&descriptor.version, descriptor.class, descriptor.egress);
    receipt(
        world
            .dispatch("p1", ArtifactWrite::ID, &write_of("notes/a.md", "x"))
            .await,
    );
    let operations = world.count("SELECT count(*) FROM operations");
    // Another version, class or egress under the same id; a tool the run was not created with.
    for (step, pinned) in [
        ("p2", pin("0-another", descriptor.class, descriptor.egress)),
        (
            "p3",
            pin(&descriptor.version, SideEffectClass::R1, descriptor.egress),
        ),
        (
            "p4",
            pin(&descriptor.version, descriptor.class, !descriptor.egress),
        ),
        ("p5", Some(BTreeMap::new())),
    ] {
        world.run.pinned_tools = pinned;
        let outcome = world
            .dispatch(step, ArtifactWrite::ID, &write_of("notes/b.md", "y"))
            .await;
        assert!(
            matches!(&outcome, Outcome::Rejected(CallError::ToolChanged(_))),
            "{step}: {outcome:?}"
        );
    }
    assert_eq!(
        world.count("SELECT count(*) FROM operations"),
        operations,
        "refused before any operation exists"
    );
    assert_eq!(
        world.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        4,
        "each refusal is in the run's record"
    );
    assert_eq!(
        world.count("SELECT count(*) FROM artifacts WHERE path_id = 'notes/b.md'"),
        0
    );
    // A run created before Delego pinned its tools is not concerned.
    world.run.pinned_tools = None;
    receipt(
        world
            .dispatch("p6", ArtifactWrite::ID, &write_of("notes/b.md", "y"))
            .await,
    );
    // A tool outside the run's envelope is the policy's to deny, its operation recorded: the
    // pins do not hide it from the audit.
    world.run.pinned_tools = Some(BTreeMap::new());
    world
        .run
        .envelope
        .tools
        .retain(|tool| tool != ArtifactWrite::ID);
    let outcome = world
        .dispatch("p7", ArtifactWrite::ID, &write_of("notes/c.md", "z"))
        .await;
    assert!(matches!(outcome, Outcome::Denied { .. }), "{outcome:?}");
    assert_eq!(
        world.count("SELECT count(*) FROM operations WHERE status = 'DENIED'"),
        1
    );
}

/// Eighth independent review, 30 Nov 2026 (finding 3): a storage error while checking a call is
/// no refusal of it: the drive fails and is driven again, nothing is recorded as refused, and
/// no operation is closed for it.
#[tokio::test]
async fn a_storage_error_while_checking_a_call_is_not_a_refusal() {
    let world = world("storage-error", Limits::default(), false);
    let written = receipt(
        world
            .dispatch("w", ArtifactWrite::ID, &write_of("notes/a.md", "x"))
            .await,
    );
    let id = written["artifact_id"].as_str().expect("id").to_string();
    let operations = world.count("SELECT count(*) FROM operations");
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute("ALTER TABLE artifacts RENAME TO artifacts_unreadable", [])
        .expect("break the store");
    let arguments = json!({"artifact_id": id}).to_string();
    let result = world
        .dispatcher
        .dispatch(
            &world.run,
            ProposedCall {
                step_key: "r",
                tool: ArtifactRead::ID,
                arguments: &arguments,
            },
        )
        .await;
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute("ALTER TABLE artifacts_unreadable RENAME TO artifacts", [])
        .expect("mend the store");
    assert!(result.is_err(), "{result:?}");
    assert_eq!(world.count("SELECT count(*) FROM operations"), operations);
    assert_eq!(
        world.count("SELECT count(*) FROM events WHERE kind = 'tool.refused'"),
        0
    );
}

/// M8 T8.6: `knowledge.schema` answers the kinds of the schema the person enabled, and only that
/// schema is read: another stored one that no longer parses (as after an update whose parser
/// refuses it) does not stop the read, and a read never ends UNKNOWN (independent review of
/// T8.6, finding 4).
#[tokio::test]
async fn knowledge_schema_answers_the_enabled_schemas_kinds_and_reads_no_other() {
    let world = world("knowledge-schema", Limits::default(), false);
    let workspace = world.run.workspace;
    let none = world
        .dispatch("k0", KnowledgeSchemaRead::ID, &json!({}))
        .await;
    assert!(failed_definitely(&none), "{none:?}");

    let schema = |version: u32| {
        json!({
            "name": "map",
            "version": version,
            "description": "Servers and the applications on them.",
            "entity_kinds": [
                {"kind": "HOST", "expects": []},
                {"kind": "SERVICE", "expects": ["HOSTED_ON"]}
            ],
            "relation_kinds": [{
                "kind": "HOSTED_ON",
                "ends": [["SERVICE", "HOST"]],
                "impact": "to_affects_from",
                "says": "the service runs on the host"
            }]
        })
        .to_string()
    };
    let enabled = add_knowledge_schema(&world.database, workspace, &schema(1), event(), NOW)
        .expect("schema 1");
    let other = add_knowledge_schema(&world.database, workspace, &schema(2), event(), NOW)
        .expect("schema 2");
    enable_knowledge_schema(
        &world.database,
        workspace,
        &enabled.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute(
            "UPDATE knowledge_schemas SET content = 'not a schema' WHERE digest = ?1",
            params![other.digest],
        )
        .expect("damaged");

    let answer = receipt(
        world
            .dispatch("k1", KnowledgeSchemaRead::ID, &json!({}))
            .await,
    );
    assert_eq!(answer["version"], 1);
    assert_eq!(
        answer["entity_kinds"],
        json!([{"kind": "HOST", "expects": []}, {"kind": "SERVICE", "expects": ["HOSTED_ON"]}])
    );
    assert_eq!(
        answer["relation_kinds"],
        json!([{"kind": "HOSTED_ON", "joins": [{"from": "SERVICE", "to": "HOST"}],
                "says": "the service runs on the host"}])
    );
    assert!(rejected_arguments(
        &world
            .dispatch(
                "k2",
                KnowledgeSchemaRead::ID,
                &json!({"workspace": "another"})
            )
            .await
    ));
}

/// A SOURCE relation of a table's row of `workspace`, with its two ends stated from that row.
fn imported_relation(
    world: &World,
    workspace: WorkspaceId,
    kind: &str,
    from: (&str, &str),
    to: (&str, &str),
    table: &str,
    row: u32,
) -> String {
    let source = || {
        vec![KnowledgeSource {
            source_id: table.to_string(),
            at: At::Row(row),
        }]
    };
    let mut ends = Vec::new();
    for (end_kind, name) in [from, to] {
        let stated = state_entity(
            &world.database,
            EntityStatement {
                workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: end_kind.to_string(),
                name: name.to_string(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: source(),
                },
            },
            event(),
            NOW,
        )
        .expect("entity");
        ends.push(stated.entity_id);
    }
    state_relation(
        &world.database,
        RelationStatement {
            workspace,
            id: EntityRelationId::new(&mut SystemIds),
            kind: kind.to_string(),
            from: ends[0].clone(),
            to: ends[1].clone(),
            statement: Statement::Imported {
                by: "silviu".to_string(),
                sources: source(),
            },
            key: None,
        },
        event(),
        NOW,
    )
    .expect("relation")
    .id
}

/// M8 T8.8 (gate Q25): `graph.neighbours` and `graph.impact` read only the run's workspace, at
/// most the run's class and never SECRET, find an entity by its id or by a name the run may
/// see, name the documents a relation rests on by file name and version, never a local path,
/// and refuse a call they cannot answer as one the model may correct.
#[tokio::test]
async fn q25_the_graph_tools_read_within_the_runs_workspace_and_class() {
    let mut world = world("graph", Limits::default(), false);
    let workspace = world.run.workspace;
    let schema = json!({
        "name": "map",
        "version": 1,
        "description": "Services, the hosts they run on and who runs them.",
        "entity_kinds": [
            {"kind": "HOST", "expects": []},
            {"kind": "SERVICE", "expects": ["RUN_BY"]},
            {"kind": "OWNER", "expects": []}
        ],
        "relation_kinds": [
            {"kind": "HOSTED_ON", "ends": [["SERVICE", "HOST"]], "impact": "to_affects_from",
             "says": "the service runs on the host"},
            {"kind": "RUN_BY", "ends": [["SERVICE", "OWNER"]], "answer_lists": "to",
             "says": "the owner runs the service"}
        ]
    })
    .to_string();
    for owner in [workspace, world.other] {
        let added =
            add_knowledge_schema(&world.database, owner, &schema, event(), NOW).expect("schema");
        enable_knowledge_schema(
            &world.database,
            owner,
            &added.digest,
            "silviu",
            event(),
            NOW,
        )
        .expect("enabled");
    }
    let hosts = world.document(
        workspace,
        "file:C:\\Users\\silviu\\Documents\\hosts.csv",
        DataClass::Internal,
        "service,host,owner\nWeb shop,h1,Ana\n",
    );
    let payroll = world.document(
        workspace,
        "file:C:\\Users\\silviu\\Documents\\payroll.csv",
        DataClass::Confidential,
        "service,host\nPayroll,h1\n",
    );
    let theirs = world.document(
        world.other,
        "file:theirs.csv",
        DataClass::Internal,
        "a,b\nx,y\n",
    );
    imported_relation(
        &world,
        workspace,
        "HOSTED_ON",
        ("SERVICE", "Web shop"),
        ("HOST", "h1"),
        &hosts,
        2,
    );
    imported_relation(
        &world,
        workspace,
        "RUN_BY",
        ("SERVICE", "Web shop"),
        ("OWNER", "Ana"),
        &hosts,
        2,
    );
    imported_relation(
        &world,
        workspace,
        "HOSTED_ON",
        ("SERVICE", "Payroll"),
        ("HOST", "h1"),
        &payroll,
        2,
    );
    imported_relation(
        &world,
        world.other,
        "HOSTED_ON",
        ("SERVICE", "x"),
        ("HOST", "h9"),
        &theirs,
        2,
    );

    // An INTERNAL run: the payroll table's relation and its service are not there.
    let around = receipt(
        world
            .dispatch(
                "g1",
                GraphNeighbours::ID,
                &json!({"kind": "HOST", "name": " H1 "}),
            )
            .await,
    );
    assert_eq!(around["start"]["names"], json!(["h1"]));
    let relations = around["relations"].as_array().expect("relations");
    assert_eq!(relations.len(), 2, "{around}");
    assert!(
        relations
            .iter()
            .all(|r| r["tier"] == "SOURCE" && r["status"] == "CURRENT")
    );
    let text = around.to_string();
    assert!(
        !text.contains("Payroll") && !text.contains("payroll"),
        "{text}"
    );
    assert!(
        !text.contains("Users") && !text.contains("silviu"),
        "no local path: {text}"
    );
    let hosted = relations
        .iter()
        .find(|r| r["kind"] == "HOSTED_ON")
        .expect("hosted on");
    assert_eq!(
        hosted["sources"],
        json!([{"source_id": hosts, "document": "file:hosts.csv", "version": 1, "row": 2}])
    );
    assert_eq!(hosted["steps"], 1);
    let ana = relations
        .iter()
        .find(|r| r["kind"] == "RUN_BY")
        .expect("run by");
    assert_eq!(ana["steps"], 2);
    assert_eq!(around["more"], false);

    let impact = receipt(
        world
            .dispatch(
                "g2",
                GraphImpact::ID,
                &json!({"kind": "HOST", "name": "h1"}),
            )
            .await,
    );
    let names = |list: &Value| -> Vec<Value> {
        list.as_array()
            .expect("a list")
            .iter()
            .map(|entity| entity["names"][0].clone())
            .collect()
    };
    assert_eq!(names(&impact["affected"]), vec![json!("Web shop")]);
    assert_eq!(impact["affected"][0]["steps"], 1);
    assert_eq!(names(&impact["listed"]), vec![json!("Ana")]);
    assert_eq!(impact["relations"].as_array().expect("relations").len(), 2);
    assert_eq!(impact["gaps"], json!([]));
    assert_eq!(impact["steps"], 1);
    let hosted = impact["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .find(|r| r["kind"] == "HOSTED_ON")
        .expect("hosted on");
    assert_eq!(hosted["affects"], impact["affected"][0]["id"]);
    assert!(!impact.to_string().contains("Payroll"));

    // An entity the run may not see, another workspace's, or one named twice is refused as one
    // the model may correct; so are a kind the schema lacks and too many steps.
    let other_entity: String = Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .query_row(
            "SELECT id FROM entities WHERE workspace_id = ?1 AND kind = 'HOST'",
            params![world.other.to_string()],
            |row| row.get(0),
        )
        .expect("their host");
    for (step, tool, arguments) in [
        (
            "r1",
            GraphNeighbours::ID,
            json!({"kind": "SERVICE", "name": "Payroll"}),
        ),
        (
            "r2",
            GraphImpact::ID,
            json!({"kind": "SERVICE", "name": "Payroll"}),
        ),
        (
            "r3",
            GraphNeighbours::ID,
            json!({"entity_id": other_entity}),
        ),
        ("r4", GraphImpact::ID, json!({"entity_id": other_entity})),
        (
            "r5",
            GraphNeighbours::ID,
            json!({"kind": "HOST", "name": "h9"}),
        ),
        (
            "r6",
            GraphNeighbours::ID,
            json!({"entity_id": hosted["from"], "kind": "HOST", "name": "h1"}),
        ),
        ("r7", GraphImpact::ID, json!({})),
        (
            "r8",
            GraphNeighbours::ID,
            json!({"kind": "HOST", "name": "h1", "relation_kinds": ["RUNS"]}),
        ),
    ] {
        let outcome = world.dispatch(step, tool, &arguments).await;
        assert!(failed_definitely(&outcome), "{step}: {outcome:?}");
    }
    assert!(rejected_arguments(
        &world
            .dispatch(
                "r9",
                GraphNeighbours::ID,
                &json!({"kind": "HOST", "name": "h1", "steps": 4})
            )
            .await
    ));
    assert!(rejected_arguments(
        &world
            .dispatch(
                "r10",
                GraphNeighbours::ID,
                &json!({"kind": "HOST", "name": "h1", "tiers": ["GUESSED"]})
            )
            .await
    ));

    // A CONFIDENTIAL run reads the payroll table's relation; a SECRET one no more than that.
    world.run.data_class = DataClass::Confidential;
    let confidential = receipt(
        world
            .dispatch(
                "c1",
                GraphImpact::ID,
                &json!({"kind": "HOST", "name": "h1"}),
            )
            .await,
    );
    let mut affected = names(&confidential["affected"]);
    affected.sort_by_key(|name| name.to_string());
    assert_eq!(affected, vec![json!("Payroll"), json!("Web shop")]);
    assert_eq!(
        confidential["gaps"],
        json!([{"entity": confidential["affected"].as_array().unwrap().iter()
            .find(|e| e["names"][0] == "Payroll").unwrap()["id"], "missing": "RUN_BY"}])
    );
    world.run.data_class = DataClass::Secret;
    let secret = receipt(
        world
            .dispatch(
                "s1",
                GraphImpact::ID,
                &json!({"kind": "HOST", "name": "h1"}),
            )
            .await,
    );
    assert_eq!(secret["affected"], confidential["affected"]);

    // A newer version of the hosts table, CONFIDENTIAL (independent review of T8.8, finding 2):
    // an INTERNAL run is not told that it exists, nor its id; a CONFIDENTIAL run is told that
    // the relations resting on the older version need a look.
    let text = "service,host,owner\nWeb shop,h2,Ana\n";
    let newer = ingest_source(
        &ContentStore::new(&world.dir),
        &world.database,
        NewSource {
            workspace,
            origin: "file:C:\\Users\\silviu\\Documents\\hosts.csv".to_string(),
            media_type: "text/markdown".to_string(),
            way: Way::Added,
            data_class: DataClass::Confidential,
        },
        text.as_bytes(),
        Timestamp::from_unix_millis(NOW.unix_millis() + 1_000),
    )
    .expect("ingest")
    .id;
    let looks = |answer: &Value| -> Vec<Value> {
        answer["relations"]
            .as_array()
            .expect("relations")
            .iter()
            .filter(|r| r["needs_look"] == true)
            .map(|r| r["newer_versions"].clone())
            .collect()
    };
    world.run.data_class = DataClass::Internal;
    for (step, tool) in [("v1", GraphNeighbours::ID), ("v2", GraphImpact::ID)] {
        let answer = receipt(
            world
                .dispatch(step, tool, &json!({"kind": "HOST", "name": "h1"}))
                .await,
        );
        assert_eq!(looks(&answer), Vec::<Value>::new(), "{step}: {answer}");
        assert!(!answer.to_string().contains(&newer), "{step}: {answer}");
    }
    world.run.data_class = DataClass::Confidential;
    let newer_named = json!([{"source_id": newer, "document": "file:hosts.csv", "version": 2}]);
    for (step, tool) in [("v3", GraphNeighbours::ID), ("v4", GraphImpact::ID)] {
        let answer = receipt(
            world
                .dispatch(step, tool, &json!({"kind": "HOST", "name": "h1"}))
                .await,
        );
        assert_eq!(
            looks(&answer),
            vec![newer_named.clone(), newer_named.clone()],
            "{step}: {answer}"
        );
    }

    let registry = world.dispatcher.registry();
    for id in [GraphNeighbours::ID, GraphImpact::ID] {
        let d = registry.descriptor(id).expect("registered");
        assert_eq!(
            (d.class, d.egress, d.destination_argument.as_deref()),
            (SideEffectClass::R1, false, None),
            "{id}"
        );
    }
}

/// M8 T8.9's live run (gate Q25): a model names an entity's kind as the question writes it
/// ("server" for SERVER). The graph tools read it as the enabled schema's kind, which is
/// upper-case only, so a kind in another case can mean no other. A kind the schema lacks, a
/// name not found, or a call that names the entity neither by its id alone nor by a kind and a
/// name, is refused with the schema's entity kinds, and never sends the model to a tool its run
/// may not have.
#[tokio::test]
async fn q25_the_graph_tools_read_a_kind_in_any_case_and_refuse_with_the_schemas_kinds() {
    // A second world, whose workspace never has a schema enabled.
    let bare = world("graph-no-schema", Limits::default(), false);
    let world = world("graph-kinds", Limits::default(), false);
    let workspace = world.run.workspace;
    let schema = json!({
        "name": "map",
        "version": 1,
        "description": "Services, the hosts they run on and who runs them.",
        "entity_kinds": [
            {"kind": "HOST", "expects": []},
            {"kind": "SERVICE", "expects": []},
            {"kind": "OWNER", "expects": []}
        ],
        "relation_kinds": [
            {"kind": "HOSTED_ON", "ends": [["SERVICE", "HOST"]], "impact": "to_affects_from",
             "says": "the service runs on the host"}
        ]
    })
    .to_string();
    let added =
        add_knowledge_schema(&world.database, workspace, &schema, event(), NOW).expect("schema");
    enable_knowledge_schema(
        &world.database,
        workspace,
        &added.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
    let hosts = world.document(
        workspace,
        "file:hosts.csv",
        DataClass::Internal,
        "service,host\nWeb shop,h1\n",
    );
    imported_relation(
        &world,
        workspace,
        "HOSTED_ON",
        ("SERVICE", "Web shop"),
        ("HOST", "h1"),
        &hosts,
        2,
    );

    let upper = receipt(
        world
            .dispatch(
                "k1",
                GraphImpact::ID,
                &json!({"kind": "HOST", "name": "h1"}),
            )
            .await,
    );
    for (step, kind) in [("k2", "host"), ("k3", "Host")] {
        let read = receipt(
            world
                .dispatch(step, GraphImpact::ID, &json!({"kind": kind, "name": "h1"}))
                .await,
        );
        assert_eq!(read["start"], upper["start"], "{step}: {read}");
        assert_eq!(read["affected"], upper["affected"], "{step}: {read}");
    }
    let around = receipt(
        world
            .dispatch(
                "k4",
                GraphNeighbours::ID,
                &json!({"kind": "service", "name": "web shop"}),
            )
            .await,
    );
    assert_eq!(around["start"]["names"], json!(["Web shop"]));

    let reason = |outcome: Outcome| -> String {
        match outcome {
            Outcome::Failed {
                operation,
                error_class,
            } => {
                assert_eq!(error_class, "definite");
                let reader = world.database.reader().expect("reader");
                last_payload_of(&reader, operation, "operation.failed")
                    .expect("read")
                    .expect("the failure")["reason"]
                    .as_str()
                    .expect("a reason")
                    .to_string()
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    };
    let not_a_kind = reason(
        world
            .dispatch(
                "k5",
                GraphImpact::ID,
                &json!({"kind": "server", "name": "h1"}),
            )
            .await,
    );
    assert!(
        not_a_kind.contains("`server`") && not_a_kind.contains("HOST, SERVICE, OWNER"),
        "{not_a_kind}"
    );
    let not_found = reason(
        world
            .dispatch(
                "k6",
                GraphNeighbours::ID,
                &json!({"kind": "host", "name": "h9"}),
            )
            .await,
    );
    assert!(
        not_found.contains("no HOST named `h9`") && not_found.contains("HOST, SERVICE, OWNER"),
        "{not_found}"
    );
    // Only ASCII letters change case: a kind written with a letter that some Unicode rule
    // upper-cases to one of the schema's (the long s, the dotless i) is not that kind
    // (independent review of this change, note 2).
    let mut refusals = vec![not_a_kind, not_found];
    for (step, kind) in [("k7", "hoſt"), ("k8", "ſervice"), ("k9", "Hıst")] {
        let refused = reason(
            world
                .dispatch(step, GraphImpact::ID, &json!({"kind": kind, "name": "h1"}))
                .await,
        );
        assert!(
            refused.contains(&format!("`{kind}` is not an entity kind")),
            "{step}: {refused}"
        );
        refusals.push(refused);
    }
    // A call that names the entity by its name alone, as a model does when the question writes
    // no kind ("If Backup Manager is down", the live run's second batch), finds it among the
    // schema's kinds (Silviu, 18 Dec 2026, M9 T9.1: until then it was refused).
    let alone = receipt(
        world
            .dispatch("m1", GraphImpact::ID, &json!({"name": "h1"}))
            .await,
    );
    assert_eq!(alone["start"], upper["start"]);
    assert_eq!(alone["affected"], upper["affected"]);
    let alone = receipt(
        world
            .dispatch("m2", GraphNeighbours::ID, &json!({"name": "web shop"}))
            .await,
    );
    assert_eq!(alone["start"], around["start"]);
    // A call that names the entity neither by its id alone nor by a name, with or without its
    // kind, is refused with the schema's entity kinds. The text is exactly that, whatever id or
    // name the call gives and whether that id exists: it tells nothing about any entity
    // (independent review of this change, finding 1).
    let how = "name the entity by `entity_id`, by `name`, or by `kind` and `name`";
    let with_kinds = format!("{how} (the entity kinds are HOST, SERVICE, OWNER)");
    let known = upper["start"]["id"].as_str().expect("an id").to_string();
    for (step, tool, arguments) in [
        ("m3", GraphImpact::ID, json!({"kind": "host"})),
        ("m4", GraphImpact::ID, json!({})),
        (
            "m5",
            GraphNeighbours::ID,
            json!({"entity_id": "e1", "kind": "HOST", "name": "h1"}),
        ),
        (
            "m6",
            GraphImpact::ID,
            json!({"entity_id": known, "kind": "HOST", "name": "h1"}),
        ),
        (
            "m7",
            GraphImpact::ID,
            json!({"entity_id": known, "kind": "HOST"}),
        ),
        (
            "m8",
            GraphNeighbours::ID,
            json!({"entity_id": known, "name": "h1"}),
        ),
    ] {
        let refused = reason(world.dispatch(step, tool, &arguments).await);
        assert_eq!(refused, with_kinds, "{step}");
        refusals.push(refused);
    }
    for text in &refusals {
        assert!(!text.contains("workspace.search"), "{text}");
    }

    // A call that cannot succeed is refused definitely even when the schema cannot be read
    // just now, only without the kinds (independent review of this change, note 5).
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute(
            "ALTER TABLE knowledge_schemas RENAME TO knowledge_schemas_unreadable",
            [],
        )
        .expect("break the store");
    let unread = world
        .dispatch("m9", GraphImpact::ID, &json!({"kind": "host"}))
        .await;
    // A name alone can be found once the schema is read again: it is not refused definitely.
    let later = world
        .dispatch("m10", GraphImpact::ID, &json!({"name": "h1"}))
        .await;
    Connection::open(world.dir.join("delego.db"))
        .expect("raw")
        .execute(
            "ALTER TABLE knowledge_schemas_unreadable RENAME TO knowledge_schemas",
            [],
        )
        .expect("mend the store");
    assert_eq!(reason(unread), how);
    assert!(
        matches!(&later, Outcome::Failed { error_class, .. } if error_class != "definite"),
        "{later:?}"
    );

    // Another workspace of the same database has a schema enabled; this run's has none. Its
    // kinds are never told (independent review of this change, finding 2).
    let foreign = schema.replace("\"OWNER\"", "\"VAULT\"");
    let theirs =
        add_knowledge_schema(&bare.database, bare.other, &foreign, event(), NOW).expect("schema");
    enable_knowledge_schema(
        &bare.database,
        bare.other,
        &theirs.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");

    // With no schema enabled, a call by kind and name is refused before anything is read.
    let outcome = bare
        .dispatch(
            "n1",
            GraphImpact::ID,
            &json!({"kind": "HOST", "name": "h1"}),
        )
        .await;
    let Outcome::Failed {
        operation,
        error_class,
    } = outcome
    else {
        panic!("expected a refusal, got {outcome:?}");
    };
    assert_eq!(error_class, "definite");
    let reader = bare.database.reader().expect("reader");
    let failure = last_payload_of(&reader, operation, "operation.failed")
        .expect("read")
        .expect("the failure");
    assert_eq!(
        failure["reason"],
        "no knowledge schema is enabled in this workspace"
    );
    // And so is a call that names the entity by neither form: there are no kinds to name.
    let outcome = bare
        .dispatch("n2", GraphImpact::ID, &json!({"name": "h1"}))
        .await;
    let Outcome::Failed {
        operation,
        error_class,
    } = outcome
    else {
        panic!("expected a refusal, got {outcome:?}");
    };
    assert_eq!(error_class, "definite");
    let failure = last_payload_of(&reader, operation, "operation.failed")
        .expect("read")
        .expect("the failure");
    assert_eq!(
        failure["reason"],
        "no knowledge schema is enabled in this workspace"
    );
}

/// The reason the run keeps of a call refused definitely.
fn kept_reason(world: &World, outcome: Outcome) -> String {
    match outcome {
        Outcome::Failed {
            operation,
            error_class,
        } => {
            assert_eq!(error_class, "definite");
            let reader = world.database.reader().expect("reader");
            last_payload_of(&reader, operation, "operation.failed")
                .expect("read")
                .expect("the failure")["reason"]
                .as_str()
                .expect("a reason")
                .to_string()
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// `schema` added and enabled in the world's workspace.
fn enabled(world: &World, schema: &str) {
    let added = add_knowledge_schema(&world.database, world.run.workspace, schema, event(), NOW)
        .expect("schema");
    enable_knowledge_schema(
        &world.database,
        world.run.workspace,
        &added.digest,
        "silviu",
        event(),
        NOW,
    )
    .expect("enabled");
}

/// Systems and processes, which may have the same name, and what one needs.
fn systems_and_processes() -> String {
    json!({
        "name": "map",
        "version": 1,
        "description": "Systems, processes and teams.",
        "entity_kinds": [
            {"kind": "PROCESS", "expects": []},
            {"kind": "SYSTEM", "expects": []},
            {"kind": "TEAM", "expects": []}
        ],
        "relation_kinds": [
            {"kind": "NEEDS", "ends": [["PROCESS", "SYSTEM"], ["SYSTEM", "SYSTEM"]],
             "impact": "to_affects_from", "says": "the first needs the second"},
            {"kind": "RUN_BY", "ends": [["PROCESS", "TEAM"]], "answer_lists": "to",
             "says": "the team runs the process"}
        ]
    })
    .to_string()
}

/// M9 T9.1, note 3 (gate Q25; Silviu, 18 Dec 2026): an entity named by its name alone is found
/// among the kinds of the enabled schema, only as the run may see it. A name two kinds hold is
/// refused naming those kinds, for the model to ask again with one; a kind that holds the name
/// only above the run's class is never told, and a name the run may not see is refused as one
/// that does not exist.
#[tokio::test]
async fn q25_an_entity_named_by_its_name_alone_is_found_among_the_kinds_the_run_may_see() {
    let world = world("graph-name-alone", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    let systems = world.document(
        workspace,
        "file:systems.csv",
        DataClass::Internal,
        "process,system\nPicking,Scanner\nLabels,Scanner\nPicking,Labels\n",
    );
    let secrets = world.document(
        workspace,
        "file:audit.csv",
        DataClass::Confidential,
        "process,system\nScanner,Vault\n",
    );
    let needs = [
        (("PROCESS", "Picking"), ("SYSTEM", "Scanner"), &systems, 2),
        (("PROCESS", "Labels"), ("SYSTEM", "Scanner"), &systems, 3),
        (("PROCESS", "Picking"), ("SYSTEM", "Labels"), &systems, 4),
        (("PROCESS", "Scanner"), ("SYSTEM", "Vault"), &secrets, 2),
    ];
    for (from, to, table, row) in needs {
        imported_relation(&world, workspace, "NEEDS", from, to, table, row);
    }

    // One kind the run may see holds the name: the PROCESS of that name, known only from a
    // CONFIDENTIAL document, changes nothing and is not told.
    let by_kind = receipt(
        world
            .dispatch(
                "a1",
                GraphImpact::ID,
                &json!({"kind": "SYSTEM", "name": "Scanner"}),
            )
            .await,
    );
    let by_name = receipt(
        world
            .dispatch("a2", GraphImpact::ID, &json!({"name": " scanner "}))
            .await,
    );
    assert_eq!(by_name, by_kind);
    assert_eq!(by_name["start"]["kind"], "SYSTEM");
    let around = receipt(
        world
            .dispatch("a3", GraphNeighbours::ID, &json!({"name": "Picking"}))
            .await,
    );
    assert_eq!(around["start"]["kind"], "PROCESS");

    // Two kinds hold it: refused, naming both and no other, and each then answers by its kind.
    for (step, tool) in [("b1", GraphImpact::ID), ("b2", GraphNeighbours::ID)] {
        let refused = kept_reason(
            &world,
            world.dispatch(step, tool, &json!({"name": "labels"})).await,
        );
        assert_eq!(
            refused,
            "entities of several kinds that this task may read are named `labels`: name its \
             `kind` too, one of PROCESS, SYSTEM"
        );
    }
    for (step, kind) in [("b3", "process"), ("b4", "system")] {
        let read = receipt(
            world
                .dispatch(
                    step,
                    GraphImpact::ID,
                    &json!({"kind": kind, "name": "labels"}),
                )
                .await,
        );
        assert_eq!(read["start"]["kind"], kind.to_ascii_uppercase());
    }

    // No kind holds it, or only above the run's class: the same words.
    let words = |name: &str| {
        format!(
            "no entity named `{name}` that this task may read: check the name (the entity kinds \
             are PROCESS, SYSTEM, TEAM)"
        )
    };
    for (step, name) in [("c1", "Vault"), ("c2", "No such thing")] {
        let refused = kept_reason(
            &world,
            world
                .dispatch(step, GraphImpact::ID, &json!({"name": name}))
                .await,
        );
        assert_eq!(refused, words(name));
    }

    // Two names of one entity, merged by the person, are one entity, not two.
    let reader = world.database.reader().expect("reader");
    let id = |kind: &str, name: &str| {
        knowledge_entity_named(&reader, workspace, kind, name, DataClass::Internal)
            .expect("read")
            .expect("an entity")
    };
    merge_entities(
        &world.database,
        EntityMerge {
            workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: id("PROCESS", "Picking"),
            merged: id("PROCESS", "Labels"),
            by: "silviu".to_string(),
            proposal: None,
        },
        event(),
        NOW,
    )
    .expect("merged");
    let kept = receipt(
        world
            .dispatch(
                "d1",
                GraphNeighbours::ID,
                &json!({"kind": "PROCESS", "name": "Labels"}),
            )
            .await,
    );
    assert_eq!(kept["start"]["id"], around["start"]["id"]);
}

/// M9 T9.1, note 1 (gate Q25): `graph.neighbours` reads a relation kind in any ASCII case, and
/// refuses one the schema does not declare with the schema's relation kinds.
#[tokio::test]
async fn q25_neighbours_reads_a_relation_kind_in_any_case_and_refuses_with_the_schemas_kinds() {
    let world = world("graph-relation-kinds", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    let systems = world.document(
        workspace,
        "file:systems.csv",
        DataClass::Internal,
        "process,system,team\nPicking,Scanner,Floor\n",
    );
    imported_relation(
        &world,
        workspace,
        "NEEDS",
        ("PROCESS", "Picking"),
        ("SYSTEM", "Scanner"),
        &systems,
        2,
    );
    imported_relation(
        &world,
        workspace,
        "RUN_BY",
        ("PROCESS", "Picking"),
        ("TEAM", "Floor"),
        &systems,
        2,
    );
    for (step, kinds) in [
        ("r1", json!(["RUN_BY"])),
        ("r2", json!(["run_by"])),
        ("r3", json!(["Run_By", "RUN_BY"])),
    ] {
        let read = receipt(
            world
                .dispatch(
                    step,
                    GraphNeighbours::ID,
                    &json!({"name": "Picking", "relation_kinds": kinds}),
                )
                .await,
        );
        let found = read["relations"].as_array().expect("relations");
        assert_eq!(found.len(), 1, "{step}: {read}");
        assert_eq!(found[0]["kind"], "RUN_BY", "{step}");
    }
    // Only ASCII letters change case: the long s is no `S`.
    for (step, kind) in [("r4", "owns"), ("r5", "needſ"), ("r6", "run by")] {
        let refused = kept_reason(
            &world,
            world
                .dispatch(
                    step,
                    GraphNeighbours::ID,
                    &json!({"name": "Picking", "relation_kinds": ["NEEDS", kind]}),
                )
                .await,
        );
        assert_eq!(
            refused,
            format!(
                "`{kind}` is not a relation kind of the enabled knowledge schema: its relation \
                 kinds are NEEDS, RUN_BY"
            )
        );
    }
}

/// The kinds a refusal names after `words`, and how many more it says there are.
fn kinds_after(text: &str, words: &str) -> (Vec<String>, usize) {
    let rest = text
        .split_once(words)
        .unwrap_or_else(|| panic!("`{words}` in `{text}`"))
        .1;
    let rest = rest.split(')').next().expect("a list");
    let (kinds, more) = match rest.split_once(" and ") {
        Some((kinds, more)) => (
            kinds,
            more.split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("how many more: `{text}`")),
        ),
        None => (rest, 0),
    };
    (kinds.split(", ").map(str::to_string).collect(), more)
}

/// M9 T9.1, note 2 (gate Q25): a run keeps at most 500 characters of a refusal, so one that
/// names a schema's kinds names as many whole kinds as fit and says how many more there are,
/// also with the largest schema (50 entity kinds and 100 relation kinds of 48 characters), the
/// longest kind and the longest name a call may give.
#[tokio::test]
async fn q25_a_refusal_names_whole_kinds_within_what_the_run_keeps() {
    let world = world("graph-many-kinds", Limits::default(), false);
    let workspace = world.run.workspace;
    let long = |prefix: &str, n: usize| format!("{prefix}{n:03}_{}", "K".repeat(48 - 5));
    let entity_kinds: Vec<String> = (0..50).map(|n| long("E", n)).collect();
    let relation_kinds: Vec<String> = (0..100).map(|n| long("R", n)).collect();
    assert!(entity_kinds.iter().all(|kind| kind.chars().count() == 48));
    enabled(
        &world,
        &json!({
            "name": "many",
            "version": 1,
            "description": "As many kinds, as long, as a schema may declare.",
            "entity_kinds": entity_kinds.iter()
                .map(|kind| json!({"kind": kind, "expects": []})).collect::<Vec<_>>(),
            "relation_kinds": relation_kinds.iter().map(|kind| json!({
                "kind": kind,
                "ends": [[entity_kinds[0], entity_kinds[1]]],
                "impact": "to_affects_from",
                "says": "x",
            })).collect::<Vec<_>>(),
        })
        .to_string(),
    );
    let table = world.document(
        workspace,
        "file:t.csv",
        DataClass::Internal,
        "from,to\na,b\n",
    );
    imported_relation(
        &world,
        workspace,
        &relation_kinds[0],
        (&entity_kinds[0], "a"),
        (&entity_kinds[1], "b"),
        &table,
        2,
    );
    let (name, kind) = ("n".repeat(200), "q".repeat(100));
    let mut step = 0;
    for (tool, arguments, words, all) in [
        (
            GraphImpact::ID,
            json!({"kind": kind, "name": "a"}),
            "entity kinds are ",
            &entity_kinds,
        ),
        (
            GraphImpact::ID,
            json!({"kind": entity_kinds[3], "name": name}),
            "entity kinds are ",
            &entity_kinds,
        ),
        (
            GraphImpact::ID,
            json!({"name": name}),
            "entity kinds are ",
            &entity_kinds,
        ),
        (
            GraphImpact::ID,
            json!({}),
            "entity kinds are ",
            &entity_kinds,
        ),
        (
            GraphNeighbours::ID,
            json!({"name": "a", "relation_kinds": [kind]}),
            "relation kinds are ",
            &relation_kinds,
        ),
    ] {
        step += 1;
        let refused = kept_reason(
            &world,
            world.dispatch(&format!("f{step}"), tool, &arguments).await,
        );
        assert!(
            refused.chars().count() <= 500 && !refused.ends_with('…'),
            "{step}: {} characters: {refused}",
            refused.chars().count()
        );
        let (named, more) = kinds_after(&refused, words);
        // What the call gave is repeated short enough to leave the kinds their room.
        assert!(named.len() >= 4, "{step}: {refused}");
        assert_eq!(named, all[..named.len()], "{step}: whole kinds: {refused}");
        assert_eq!(named.len() + more, all.len(), "{step}: {refused}");
    }
}

/// T9.1's second review, finding 1: a proposal that writes a known entity's name in another case
/// gives it no second name: not to a model, nor to the check of an impact answer, which would
/// otherwise read "it" in a summary as the department IT.
#[tokio::test]
async fn q25_a_proposed_spelling_of_a_known_name_is_told_to_no_run() {
    let world = world("propose-spelling", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    let systems = world.document(
        workspace,
        "file:systems.csv",
        DataClass::Internal,
        "process,system\nPicking,IT\n",
    );
    imported_relation(
        &world,
        workspace,
        "NEEDS",
        ("PROCESS", "Picking"),
        ("SYSTEM", "IT"),
        &systems,
        2,
    );
    let notes = world.document(
        workspace,
        "file:notes.md",
        DataClass::Internal,
        "Picking needs it. The Reader too.\n",
    );
    receipt(
        world
            .dispatch(
                "p0",
                SourceRead::ID,
                &json!({"source_id": notes, "start": 0}),
            )
            .await,
    );
    let source = json!({"source_id": notes, "passage": 0});
    receipt(
        world
            .dispatch(
                "p1",
                RelationPropose::ID,
                &json!({"entities": [
                    {"kind": "SYSTEM", "name": "it", "source": source},
                    {"kind": "SYSTEM", "name": "Reader", "source": source}
                ]}),
            )
            .await,
    );
    let read = receipt(
        world
            .dispatch("p2", GraphImpact::ID, &json!({"name": "it"}))
            .await,
    );
    assert_eq!(read["start"]["names"], json!(["IT"]));
    let reader = world.database.reader().expect("reader");
    let names: Vec<String> = RecordedGraph
        .names(&reader, &world.run.fence.run.to_string())
        .expect("names")
        .into_iter()
        .map(|read| read.name)
        .collect();
    for (name, told) in [("IT", true), ("it", false), ("Reader", true)] {
        assert_eq!(names.contains(&name.to_string()), told, "{name}");
    }
}

/// M9 T9.1, note 1 (gate Q25): `relation.propose` reads its kinds in any ASCII case, an
/// entity's, a relation's and both ends', and records them as the schema writes them; a kind
/// the schema does not declare is refused with the schema's kinds, and nothing is recorded.
#[tokio::test]
async fn q25_a_proposals_kinds_are_read_in_any_case_and_refused_with_the_schemas_kinds() {
    let world = world("propose-kinds", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    let notes = world.document(
        workspace,
        "file:notes.md",
        DataClass::Internal,
        "Picking needs the Scanner. The Scanner is also called the Reader.\n",
    );
    receipt(
        world
            .dispatch(
                "p0",
                SourceRead::ID,
                &json!({"source_id": notes, "start": 0}),
            )
            .await,
    );
    let source = json!({"source_id": notes, "passage": 0});
    let call = |process: &str, system: &str, needs: &str| {
        json!({
            "entities": [
                {"kind": process, "name": "Picking", "source": source},
                {"kind": "System", "name": "Scanner", "source": source},
                {"kind": "SYSTEM", "name": "Reader", "source": source}
            ],
            "relations": [{
                "kind": needs,
                "from": {"kind": "PROCESS", "name": "Picking"},
                "to": {"kind": system, "name": "Scanner"},
                "sources": [source]
            }],
            "merges": [{
                "one": {"kind": system, "name": "Scanner"},
                "other": {"kind": "system", "name": "Reader"},
                "sources": [source]
            }]
        })
    };
    let refused = kept_reason(
        &world,
        world
            .dispatch(
                "p1",
                RelationPropose::ID,
                &call("workflow", "system", "uses"),
            )
            .await,
    );
    for words in [
        "entity 1: `WORKFLOW` is not an entity kind of the enabled schema (entity kinds: \
         PROCESS, SYSTEM, TEAM)",
        "relation 1: `USES` is not a relation kind of the enabled schema (relation kinds: \
         NEEDS, RUN_BY)",
    ] {
        assert!(refused.contains(words), "`{words}` in `{refused}`");
    }
    assert_eq!(world.count("SELECT COUNT(*) FROM entities"), 0);
    let done = receipt(
        world
            .dispatch(
                "p2",
                RelationPropose::ID,
                &call("process", "system", "Needs"),
            )
            .await,
    );
    assert_eq!(done["entities"], 3);
    assert_eq!(done["merges"].as_array().expect("merges").len(), 1);
    assert_eq!(
        world.count("SELECT COUNT(*) FROM entities WHERE kind IN ('PROCESS', 'SYSTEM')"),
        3
    );
    assert_eq!(
        world.count("SELECT COUNT(*) FROM entity_relations WHERE kind = 'NEEDS'"),
        1
    );
}

/// M9 T9.12 (gate Q27): a run names in `no_relations_in` the documents it read to their end that
/// state no relation. A long document is refused until its last part was read, and the refusal
/// says which passage to read on from; a document no read returned is refused; the word is
/// recorded and makes no entity and no relation.
#[tokio::test]
async fn q27_a_document_read_to_its_end_is_said_to_state_no_relation_through_the_tool() {
    let world = world("no-relations-in", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    // More than one answer of `source.read` holds.
    let paragraph = "The kitchen is open to everyone. ".repeat(20);
    let long = format!("{paragraph}\n\n").repeat(3 * READ_MAX_BYTES / paragraph.len());
    let notes = world.document(workspace, "file:notes.md", DataClass::Internal, &long);
    let unread = world.document(
        workspace,
        "file:other.md",
        DataClass::Internal,
        "Welcome.\n",
    );
    let read = receipt(
        world
            .dispatch(
                "p0",
                SourceRead::ID,
                &json!({"source_id": notes, "start": 0}),
            )
            .await,
    );
    let next = read["next"].as_u64().expect("it goes on");
    let say = |documents: Value| json!({"no_relations_in": documents});
    let refused = kept_reason(
        &world,
        world
            .dispatch("p1", RelationPropose::ID, &say(json!([notes, unread])))
            .await,
    );
    for words in [
        format!("document 1: passage {next} of `{notes}`"),
        format!("document 2: passage 0 of `{unread}`"),
    ] {
        assert!(refused.contains(&words), "`{words}` in `{refused}`");
    }
    let (mut start, mut step) = (next, 2);
    loop {
        let arguments = json!({"source_id": notes, "start": start});
        let read = receipt(
            world
                .dispatch(&format!("p{step}"), SourceRead::ID, &arguments)
                .await,
        );
        step += 1;
        match read["next"].as_u64() {
            Some(next) => start = next,
            None => break,
        }
    }
    assert_eq!(world.count("SELECT COUNT(*) FROM no_relations_found"), 0);
    let done = receipt(
        world
            .dispatch(
                &format!("p{step}"),
                RelationPropose::ID,
                &say(json!([notes])),
            )
            .await,
    );
    assert_eq!(done["no_relations_in"], json!([notes]));
    assert_eq!(world.count("SELECT COUNT(*) FROM no_relations_found"), 1);
    assert_eq!(world.count("SELECT COUNT(*) FROM entities"), 0);
    assert_eq!(world.count("SELECT COUNT(*) FROM entity_relations"), 0);
}

/// Independent review of T9.12, finding 1: a version stored without its passages (its file was
/// not text, or Core stopped before they were stored) is not one that holds nothing. Reading it
/// fails, so no run can say that it states no relation; a document that is really empty reads as
/// empty, and a run can.
#[tokio::test]
async fn q27_a_document_whose_text_is_not_stored_never_reads_as_empty() {
    let world = world("no-passages", Limits::default(), false);
    let workspace = world.run.workspace;
    enabled(&world, &systems_and_processes());
    let stored = |origin: &str, bytes: &[u8]| {
        let store = ContentStore::new(&world.dir);
        let new = NewSource {
            workspace,
            origin: origin.to_string(),
            media_type: "text/markdown".to_string(),
            way: Way::Added,
            data_class: DataClass::Internal,
        };
        ingest_source(&store, &world.database, new, bytes, NOW)
            .expect("ingest")
            .id
    };
    let utf_16 = stored("file:utf-16.md", &[0xff, 0xfe, 0x41, 0x00]);
    let cut_off = stored("file:cut-off.md", b"FreightDesk runs on HFX-APP01.");
    let blank = stored("file:blank.md", b" \r\n\n");
    for (n, source) in [&utf_16, &cut_off].into_iter().enumerate() {
        let read = world
            .dispatch(
                &format!("r{n}"),
                SourceRead::ID,
                &json!({"source_id": source}),
            )
            .await;
        assert!(failed_definitely(&read), "{read:?}");
        assert!(
            kept_reason(&world, read).contains("the text of this document is not stored"),
            "why"
        );
        let said = world
            .dispatch(
                &format!("s{n}"),
                RelationPropose::ID,
                &json!({"no_relations_in": [source]}),
            )
            .await;
        assert!(
            kept_reason(&world, said).contains("passage 0 of"),
            "nothing of it was read"
        );
    }
    let read = receipt(
        world
            .dispatch("b0", SourceRead::ID, &json!({"source_id": blank}))
            .await,
    );
    assert_eq!((&read["text"], &read["next"]), (&json!(""), &Value::Null));
    let done = receipt(
        world
            .dispatch(
                "b1",
                RelationPropose::ID,
                &json!({"no_relations_in": [blank]}),
            )
            .await,
    );
    assert_eq!(done["no_relations_in"], json!([blank]));
}
