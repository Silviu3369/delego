//! Gate Q8, the command surface (M3 T3.2): a simulated compromised frontend.
//!
//! Every request goes through Tauri's own IPC handling (the mock runtime, the app's real
//! capability file and ACL), into the real shell commands, over the real pipe client, to a fake
//! Core in this process that records everything that reaches the pipe.
//!
//! What it shows: commands that do not exist, plugins (none is enabled), Tauri's core commands
//! and every call from a remote origin or another window are rejected; every shell command
//! rejects hostile input before anything reaches Core; a well-formed call reaches Core as
//! exactly one message of its kind; only an answer of the expected kind reaches the WebView;
//! and an approval the WebView asks for is completed only by the native confirmation, for the
//! digest of Core's own record, one confirmation at a time (T3.4). The confirmation is a
//! function the tests give the app instead of the task dialog, so no window is needed; that
//! Core refuses any other digest is tested in `apps/engine/src/approvals.rs`.
//! That Core itself rejects well-formed but invalid calls is shown against a real Core in
//! `apps/engine/tests/link.rs`.
#![cfg(windows)]

use delego_client::CoreLink;
use delego_client::notices::{Effects, Mode, Notice, OpenAt, Settings, Shared, Startup, Watcher};
use delego_client::shell::ConfirmationText;
use delego_client::shell::{EnteredKey, Installer, KeyFor, KeyPrompt, Pick, ProofClass};
use delego_client::wire::{read_envelope, reply, write_envelope};
use delego_desktop::{ChoosePath, PromptKey, ShowConfirmation, StartUpdate, StoreKey};
use delego_protocol::{
    AccountAdded, AccountResume, AccountResumed, AccountView, AgentLimits, AgentTool, AgentView,
    ApprovalDecided, ApprovalPending, ApprovalView, ArtifactContent, BackupMade, BackupView,
    DataPolicyState, DiagnosticsState, DocumentAdded, Envelope, ErrorBody, ErrorCode, GrantScope,
    HealthStatus, InboxAdded, KnowledgeImportPlanView, KnowledgeImportPreviewed, KnowledgeImported,
    KnowledgeSchemaAdded, KnowledgeSchemaView, MemoryCorrected, MemoryItemView, MemoryKept,
    MemoryListing, MemoryRejected, Message, PlanLimitsView, PlanRunView, PlanShown, PlanStarted,
    PlanStepView, PlanView, ProviderAdded, ProviderResume, ProviderResumed, ProviderView,
    RoutineEnabled, RoutineShown, RoutineView, RunState, ServerToolView, SkillImported, SkillView,
    ToolDecision, ToolEnabled, ToolListing, ToolReviewed, ToolServerAdded, ToolServerListing,
    ToolServerView, ToolView, change_subject,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// One pending approval for `approval.list` (APPROVAL, with DIGEST); `approval.decided` for
    /// `approval.decide`; `not_found` for anything else.
    Approvals,
    /// `document.added` for `document.add`, with Core's `file:` origin of the path it got, and
    /// `skill.imported` for `skill.import`; `not_found` for anything else (T3.7).
    Added,
    /// `provider.state` for `provider.get` of `keyed` (its key named `delego/provider/keyed`) and
    /// of `keyless` (no key); `provider.resumed` with one run for `provider.resume` (M7 T7.4);
    /// `not_found` for anything else (T3.8).
    Providers,
    /// `account.state` for `account.get` of `c-good` (its token named `delego/account/w2-test`),
    /// and of two records whose token name is not the account's own: `c-outside` (another
    /// application's namespace) and `c-other` (another account's name); `account.resumed` with
    /// one run for `account.resume` (M5 T5.1); `not_found` for anything else (T4.2).
    Accounts,
    /// `artifact.content` with a one-row table for `artifact.get` (M5 T5.6); `not_found` for
    /// anything else.
    Table,
    /// `update.checked` ([`checked_update`]) for `update.check`; `refused` for `update.install`,
    /// so no update gets as far as Core stopping (M7 T7.8); `not_found` for anything else.
    Updates,
    /// [`pending_search`] for `approval.list`, `approval.decided` with a grant for
    /// `approval.decide` (M5 T5.12); `not_found` for anything else.
    Searches,
    /// [`diagnostics`] for `diagnostics.get` (M7 T7.11); `not_found` for anything else.
    Diagnostics,
    /// Nothing waits (M7 T7.12): no approval, no run, no plan run.
    NothingWaits,
    /// An approval through the account `w2-test`, a task's question and a plan run that waits,
    /// each with model text wherever Core's records hold any; `plan.shown` names the plan as the
    /// person did (M7 T7.12).
    Waiting,
    /// The three changes that widen where data may go (M5 T5.16) and the two that widen what
    /// agents may do (M5 T5.12: a tool server added, a tool approved): `confirmation_required`
    /// without `confirmed`, their answer with it; a tool refused is answered at once;
    /// `data_policy.state` for `data_policy.get` (INTERNAL: LOCAL); [`listed_server`] for
    /// `tool_server.list`; `not_found` for anything else.
    Changes,
}

/// What Core previews an import makes (M8 T8.5).
fn import_plan() -> KnowledgeImportPlanView {
    KnowledgeImportPlanView {
        source_id: "s".to_string(),
        name: "inventory-servers.csv".to_string(),
        version: 1,
        data_class: "INTERNAL".to_string(),
        from_inbox: false,
        synced_from: None,
        header: vec!["server".to_string(), "supplier".to_string()],
        rows: 13,
        first_rows: Vec::new(),
        entities_new: 22,
        relations_new: 25,
        relations_restated: 0,
        relations_unchanged: 0,
        relations_decided: 0,
        refused_count: 14,
        refused: Vec::new(),
        added_count: 25,
        added: Vec::new(),
        changed_count: 0,
        changed: Vec::new(),
        gone_count: 0,
        gone: Vec::new(),
    }
}

/// What a decision would do, as the fake Core previews it (M8 T8.7).
fn decision_view(action: &str) -> delego_protocol::KnowledgeDecisionView {
    let brief = |name: &str, kind: &str| delego_protocol::KnowledgeEntityBriefView {
        entity_id: format!("id-{name}"),
        kind: kind.to_string(),
        name: name.to_string(),
        proposed_only: true,
    };
    let line = |from: &str, to: &str| delego_protocol::KnowledgeImportLineView {
        kind: "RUNS_ON".to_string(),
        from: from.to_string(),
        to: to.to_string(),
    };
    let documents = vec![delego_protocol::KnowledgeDocumentView {
        source_id: "s".to_string(),
        name: "it-notes.md".to_string(),
        version: 3,
        data_class: "INTERNAL".to_string(),
        synced_from: None,
    }];
    delego_protocol::KnowledgeDecisionView {
        action: action.to_string(),
        count: 2,
        // M9 T9.8: Core's preview of a look names the newer versions it covers.
        newer: if action == "LOOK" {
            documents.clone()
        } else {
            Vec::new()
        },
        removed: Vec::new(),
        documents,
        new_entities: vec![
            brief("HFX-APP09", "SERVER"),
            brief("Nordvik AS", "SUPPLIER"),
        ],
        lines: vec![
            line("FreightDesk", "HFX-APP01"),
            line("FreightDesk", "HFX-APP09"),
        ],
        corrected: Some(line("FreightDesk", "HFX-APP02")),
        kept: Some(brief("Nordvik Hosting", "SUPPLIER")),
        merged: Some(brief("Nordvik AS", "SUPPLIER")),
        tainted: 2,
        data_class: "INTERNAL".to_string(),
        digest: "d1".repeat(32),
    }
}

/// An import's one map, as the WebView sends it.
fn import_map() -> Value {
    json!({
        "from": {"column": "server", "kind": "SERVER"},
        "to": {"column": "supplier", "kind": "SUPPLIER"},
        "relation": "SUPPLIED_BY",
    })
}

/// An account record as the fake Core answers it.
fn account_record(id: &str, credential_ref: &str) -> AccountView {
    AccountView {
        account_id: id.to_string(),
        name: "w2-test".to_string(),
        connector: "connector-a".to_string(),
        connector_label: "A repository: create files".to_string(),
        destination: "owner/repository".to_string(),
        credential_ref: credential_ref.to_string(),
        added_at_ms: 1_794_086_826_616,
    }
}

/// The source the fake Core adds (M9 T9.7): Company, the folder `docs` of the account `c-good`.
fn listed_source() -> delego_protocol::SourceView {
    delego_protocol::SourceView {
        sync_source_id: "0194b2c0-5a5a-7b7b-8c8c-9d9d0e0e1f1f".to_string(),
        name: "Company".to_string(),
        account_id: "c-good".to_string(),
        account_name: "w2-test".to_string(),
        repository: "owner/repository".to_string(),
        branch: "main".to_string(),
        folder: "docs".to_string(),
        data_class: "INTERNAL".to_string(),
        added_by: "desktop (native confirmation)".to_string(),
        added_at_ms: 1_794_086_826_616,
        repository_id: None,
        account_removed: false,
        waits_for_account: false,
        not_before_ms: None,
        removed_at_ms: None,
        last_sync: None,
    }
}

/// The tool server the fake Core lists (M5 T5.12): `docs`, with one tool, `search`, listed with
/// TOOL_DIGEST.
const SERVER: &str = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40cc";
const TOOL_DIGEST: &str = "9a8b7c6d5e4f30211203f4e5d6c7b8a99a8b7c6d5e4f30211203f4e5d6c7b8a9";

fn listed_server() -> ToolServerView {
    ToolServerView {
        server_id: SERVER.to_string(),
        name: "docs".to_string(),
        url: "https://docs.example.test/mcp".to_string(),
        locality: "REMOTE".to_string(),
        label: "Docs".to_string(),
        protocol_version: "2025-06-18".to_string(),
        added_at_ms: 1_794_086_826_616,
        checked_at_ms: Some(1_794_086_826_616),
        tools: vec![ServerToolView {
            tool_id: "mcp.docs.search".to_string(),
            name: "search".to_string(),
            description: "Searches the documentation.".to_string(),
            input_schema: json!({"type": "object", "properties": {"question": {"type": "string"}}}),
            annotations: json!({"readOnlyHint": true}),
            digest: TOOL_DIGEST.to_string(),
            status: "UNREVIEWED".to_string(),
            class: None,
            egress: None,
            reviewed_description: None,
            reviewed_schema: None,
            reviewed_at_ms: None,
        }],
    }
}

/// The routine the fake Core lists (M5 T5.10): a draft of the Investigator, weekly.
const ROUTINE: &str = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40dd";
const PLAN: &str = "01a21e00-c5ac-7564-9384-2673fef3cfbf";
const PLAN_RUN: &str = "01a21e00-c606-727e-a82c-3756a5502344";

fn listed_routine() -> RoutineView {
    RoutineView {
        tools: Vec::new(),
        routine_id: ROUTINE.to_string(),
        version: 1,
        name: "Monday inbox".to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: "What came into the inbox last week?".to_string(),
        config: json!({"data_class": "INTERNAL"}),
        acceptance: json!({}),
        trigger: json!({"every": "week", "on": "monday", "at": "09:00"}),
        time_zone: "Europe/Brussels".to_string(),
        overlap: "SKIP".to_string(),
        missed: "SKIP".to_string(),
        retries: 0,
        inbox: Some("NEW".to_string()),
        status: "DRAFT".to_string(),
        status_reason: None,
        enabled_by: None,
        enabled_at_ms: None,
        next_firing_ms: None,
        next_firing_local: None,
        created_at_ms: 1,
        sync_source_id: None,
    }
}

/// The tool the fake Core lists as disabled (M5 T5.13).
fn listed_tool() -> ToolView {
    ToolView {
        tool_id: "inbox.read".to_string(),
        version: "1".to_string(),
        operation: "read".to_string(),
        description: "Reads a text file that the person added to the inbox.".to_string(),
        class: "R1".to_string(),
        egress: false,
        idempotent: true,
        origin: "built-in".to_string(),
        schema: json!({"type": "object"}),
        requested_by: vec!["delego/evidence-report".to_string()],
        calls: 0,
        allowed: 0,
        asked: 0,
        refused: 0,
        disabled: true,
    }
}

/// A plan as the fake Core lists it (M6 T6.5): two steps of the Investigator.
fn listed_plan() -> PlanView {
    let step = |key: &str, waits: &[&str]| PlanStepView {
        key: key.to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: "What changed?".to_string(),
        config: json!({"data_class": "INTERNAL"}),
        acceptance: json!({}),
        waits_for: waits.iter().map(|key| key.to_string()).collect(),
        inputs: Vec::new(),
        outputs: vec![format!("reports/{key}.json")],
        coordinates: Vec::new(),
        tools: Vec::new(),
        fan_out: None,
        goal_by: None,
        items_by: None,
    };
    PlanView {
        plan_id: PLAN.to_string(),
        version: 1,
        name: "Read then merge".to_string(),
        steps: vec![step("read", &[]), step("merge", &["read"])],
        limits: PlanLimitsView {
            model_calls: 40,
            total_tokens: 800_000,
            rework_rounds: 1,
            deadline_ms: 3_600_000,
        },
        created_at_ms: 1,
        origin: None,
        name_by: None,
    }
}

/// A run of the plan as the fake Core answers it.
fn started_plan() -> PlanRunView {
    PlanRunView {
        plan_run_id: PLAN_RUN.to_string(),
        plan_id: PLAN.to_string(),
        version: 1,
        status: "RUNNING".to_string(),
        status_reason: None,
        approved_by: "desktop (native confirmation)".to_string(),
        started_at_ms: 1,
        deadline_at_ms: 3_600_001,
        ended_at_ms: None,
        steps: Vec::new(),
        notes: Vec::new(),
        issues: Vec::new(),
        moves: Vec::new(),
        proposals: Vec::new(),
        notes_deleted: None,
    }
}

fn listed_agent() -> AgentView {
    AgentView {
        agent_id: "delego/investigator".to_string(),
        version: 1,
        name: "Investigator".to_string(),
        role: "Evidence reports".to_string(),
        purpose: "Answers a question from your documents.".to_string(),
        skill_id: "delego/evidence-report".to_string(),
        tools: vec![AgentTool {
            tool_id: "workspace.search".to_string(),
            class: "R1".to_string(),
            egress: false,
        }],
        narrowed: false,
        max_class: "R1".to_string(),
        model: None,
        limits: AgentLimits {
            model_calls: 16,
            tool_calls: 24,
            total_tokens: 400_000,
            max_output_tokens: 8_000,
            model_attempts: 2,
        },
        first_party: true,
        created_at_ms: 1,
    }
}

/// The memory item the fake Core lists (M5 T5.8): proposed by a tainted run.
const MEMORY_ITEM: &str = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40ee";

fn listed_memory() -> MemoryItemView {
    MemoryItemView {
        memory_item_id: MEMORY_ITEM.to_string(),
        memory_id: MEMORY_ITEM.to_string(),
        version: 1,
        statement: "Revenue grew 12% in Q3.".to_string(),
        sources: json!([{"source_id": "s", "passage": 1}]),
        data_class: "INTERNAL".to_string(),
        proposed_by_run: Some("0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001".to_string()),
        tainted: true,
        status: "PROPOSED".to_string(),
        decided_by: None,
        decided_at_ms: None,
        expires_at_ms: None,
        supersedes: None,
        created_at_ms: 1_794_086_826_616,
        note: None,
        newer_versions: Vec::new(),
        removals: Vec::new(),
    }
}

const APPROVAL: &str = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40aa";
const DIGEST: &str = "4f1c0de2b7a94a3e9d58e0c1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5";

fn pending_approval() -> ApprovalView {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64;
    ApprovalView {
        approval_id: APPROVAL.to_string(),
        run_id: "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001".to_string(),
        operation_id: "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40bb".to_string(),
        expires_at_ms: now + 10 * 60_000,
        digest: DIGEST.to_string(),
        reason: Some("SIDE_EFFECT".to_string()),
        subject: json!({
            "tool": "fake.write_idempotent", "operation": "send", "class": "R3",
            "destination": "ops@example.test", "connection": null,
            "arguments": {"to": "ops@example.test", "body": "Q3 report"},
            "artifacts": [], "digest": DIGEST
        }),
        any_question: false,
        connection_name: None,
        needs_new_approval: None,
    }
}

/// A public search waiting for its approval (M5 T5.12): Core offers a permission for any
/// question to its server.
const SEARCH_APPROVAL: &str = "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40dd";
const SEARCH_DIGEST: &str = "7e2a0de2b7a94a3e9d58e0c1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5";

fn pending_search() -> ApprovalView {
    let mut approval = pending_approval();
    approval.approval_id = SEARCH_APPROVAL.to_string();
    approval.digest = SEARCH_DIGEST.to_string();
    approval.reason = Some("TAINTED_EGRESS".to_string());
    approval.subject = json!({
        "tool": "mcp.docs.search", "operation": "call", "class": "R1",
        "destination": "https://docs.example.test/mcp", "connection": SERVER,
        "arguments": {"question": "credential manager"},
        "artifacts": [], "digest": SEARCH_DIGEST
    });
    approval.any_question = true;
    approval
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
                                Answer::Providers => match &envelope.message {
                                    Message::ProviderGet(get)
                                        if get.provider_id == "keyed"
                                            || get.provider_id == "keyless" =>
                                    {
                                        Message::ProviderState(ProviderView {
                                            provider_id: get.provider_id.clone(),
                                            protocol: "family-a".to_string(),
                                            base_url: "https://models.example.test/v1".to_string(),
                                            auth: "bearer".to_string(),
                                            credential_ref: (get.provider_id == "keyed")
                                                .then(|| "delego/provider/keyed".to_string()),
                                            locality: None,
                                            enabled: true,
                                            models: Vec::new(),
                                        })
                                    }
                                    // One run waited for the provider's key (M7 T7.4).
                                    Message::ProviderResume(resume) => {
                                        Message::ProviderResumed(ProviderResumed {
                                            provider_id: resume.provider_id.clone(),
                                            requeued_runs: vec!["r-waiting".to_string()],
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Added => match &envelope.message {
                                    Message::DocumentAdd(add) => {
                                        Message::DocumentAdded(DocumentAdded {
                                            source_id: "s".to_string(),
                                            origin: format!("file:{}", add.path),
                                            version: 1,
                                            data_class: add
                                                .data_class
                                                .clone()
                                                .unwrap_or_else(|| "INTERNAL".to_string()),
                                            passages: 1,
                                            read_from: None,
                                        })
                                    }
                                    // M7 T7.3: a backup in the folder the person chose.
                                    Message::BackupMake(make) => {
                                        Message::BackupMade(BackupMade {
                                            backup: BackupView {
                                                backup_id: "b".to_string(),
                                                kind: "REQUESTED".to_string(),
                                                in_data_folder: make.to.is_none(),
                                                folder: format!(
                                                    "{}\\delego-backup-20261207T100000Z-requested-0a1b2c3d",
                                                    make.to.clone().unwrap_or_default()
                                                ),
                                                made_at_ms: 1,
                                                files: 3,
                                                bytes: 4096,
                                                checked_at_ms: Some(1),
                                                problems: Some(Vec::new()),
                                            },
                                        })
                                    }
                                    // M7 T7.10: the run whose proof is exported, of class
                                    // CONFIDENTIAL, then the proof in the folder chosen.
                                    Message::RunGet(get) => Message::RunState(RunState {
                                        run_id: get.run_id.clone(),
                                        goal: "Report on Q3".to_string(),
                                        status: "SUCCEEDED".to_string(),
                                        waiting_reason: None,
                                        cancel_requested: false,
                                        detail: json!({}),
                                        pinned: json!({"data_class": "CONFIDENTIAL"}),
                                        follows: None,
                                        follow_ups: Vec::new(),
                                        content_deleted: None,
                                    }),
                                    Message::RunExport(export) => {
                                        Message::RunExported(delego_protocol::RunExported {
                                            bundle_id: "bundle".to_string(),
                                            run_id: export.run_id.clone(),
                                            folder: format!(
                                                "{}\\delego-proof-20261209T100000Z-0190a000",
                                                export.to
                                            ),
                                            data_class: "CONFIDENTIAL".to_string(),
                                            exported_at_ms: 1,
                                            streams: Vec::new(),
                                            artifacts: 1,
                                        })
                                    }
                                    Message::InboxAdd(add) => Message::InboxAdded(InboxAdded {
                                        name: std::path::Path::new(&add.path)
                                            .file_name()
                                            .and_then(|name| name.to_str())
                                            .unwrap_or_default()
                                            .to_string(),
                                        bytes: 12,
                                        sha256: "cd".repeat(32),
                                        outcome: "ADDED".to_string(),
                                    }),
                                    // M8 T8.5: a knowledge schema from the dialog's file.
                                    Message::KnowledgeSchemaAdd(_) => {
                                        Message::KnowledgeSchemaAdded(KnowledgeSchemaAdded {
                                            schema: KnowledgeSchemaView {
                                                digest: "cd".repeat(32),
                                                name: "it-dependency-map".to_string(),
                                                version: 1,
                                                enabled: false,
                                                added_at_ms: 1,
                                                enabled_by: None,
                                                enabled_at_ms: None,
                                                relation_kinds: Vec::new(),
                                            },
                                        })
                                    }
                                    Message::SkillImport(_) => {
                                        Message::SkillImported(SkillImported {
                                            skill: SkillView {
                                                digest: "ab".repeat(32),
                                                name: "evidence-report".to_string(),
                                                trust: "IMPORTED".to_string(),
                                                status: "VALIDATED".to_string(),
                                                skill_id: None,
                                                version: None,
                                                problems: Vec::new(),
                                                description: None,
                                                tools: Vec::new(),
                                                requires: Vec::new(),
                                                limits: Value::Null,
                                                written: false,
                                                trial_run: None,
                                            },
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Accounts => match &envelope.message {
                                    Message::AccountGet(get) => match get.account_id.as_str() {
                                        "c-good" => Message::AccountState(account_record(
                                            "c-good",
                                            "delego/account/w2-test",
                                        )),
                                        "c-outside" => Message::AccountState(account_record(
                                            "c-outside",
                                            "delego/provider/keyed",
                                        )),
                                        "c-other" => Message::AccountState(account_record(
                                            "c-other",
                                            "delego/account/someone-else",
                                        )),
                                        _ => Message::Error(ErrorBody {
                                            code: ErrorCode::NotFound,
                                            message: "the fake Core knows nothing".to_string(),
                                        }),
                                    },
                                    // One run waited for the account (ADR-033).
                                    Message::AccountResume(resume) => {
                                        Message::AccountResumed(AccountResumed {
                                            account_id: resume.account_id.clone(),
                                            requeued_runs: vec!["r-waiting".to_string()],
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Table => match &envelope.message {
                                    Message::ArtifactGet(get) => {
                                        Message::ArtifactContent(ArtifactContent {
                                            artifact_id: get.artifact_id.clone(),
                                            run_id: None,
                                            path: "tables/offers.json".to_string(),
                                            version: 1,
                                            media_type: "application/json".to_string(),
                                            sha256: "ab".repeat(32),
                                            bytes: 10,
                                            text: Some(
                                                json!({
                                                    "title": "Offers", "question": "Compare.", "gaps": [],
                                                    "columns": [
                                                        {"name": "supplier", "type": "text", "description": "Who."},
                                                        {"name": "unit_price", "type": "number", "description": "Euro."}
                                                    ],
                                                    "rows": [[
                                                        {"column": "supplier", "value": "=cmd", "source_id": "s", "passage": 0},
                                                        {"column": "unit_price", "value": "12.50", "source_id": "s", "passage": 1}
                                                    ]]
                                                })
                                                .to_string(),
                                            ),
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::NothingWaits => waiting_answer(&envelope.message, false),
                                Answer::Waiting => waiting_answer(&envelope.message, true),
                                Answer::Diagnostics => match &envelope.message {
                                    Message::DiagnosticsGet(_) => {
                                        Message::DiagnosticsState(diagnostics())
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Updates => match &envelope.message {
                                    Message::UpdateCheck(_) => {
                                        Message::UpdateChecked(checked_update())
                                    }
                                    Message::UpdateInstall(_) => Message::Error(ErrorBody {
                                        code: ErrorCode::Refused,
                                        message: "the fake Core installs nothing".to_string(),
                                    }),
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Changes => {
                                    let confirmation = || {
                                        Message::Error(ErrorBody {
                                            code: ErrorCode::ConfirmationRequired,
                                            message: "this change needs the native confirmation"
                                                .to_string(),
                                        })
                                    };
                                    match &envelope.message {
                                        Message::ProviderAdd(add) if add.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::ProviderAdd(add) => {
                                            Message::ProviderAdded(ProviderAdded {
                                                provider_id: add.provider_id.clone(),
                                            })
                                        }
                                        Message::AccountAdd(add) if add.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        // M9 T9.7: a source, confirmed with its account.
                                        Message::SourceAdd(add) if add.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::SourceAdd(_) => {
                                            Message::SourceAdded(Box::new(
                                                delego_protocol::SourceAdded {
                                                    source: listed_source(),
                                                    sync: None,
                                                    not_started: None,
                                                },
                                            ))
                                        }
                                        Message::AccountGet(_) => Message::AccountState(
                                            account_record("c-good", "delego/account/w2-test"),
                                        ),
                                        Message::AccountAdd(_) => {
                                            Message::AccountAdded(AccountAdded {
                                                account: account_record(
                                                    "c-good",
                                                    "delego/account/w2-test",
                                                ),
                                            })
                                        }
                                        Message::DataPolicySet(set) if set.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::ToolServerAdd(add) if add.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::ToolServerAdd(_) => {
                                            Message::ToolServerAdded(ToolServerAdded {
                                                server: listed_server(),
                                            })
                                        }
                                        Message::ToolReview(review)
                                            if review.decision == ToolDecision::Approve
                                                && review.confirmed.is_none() =>
                                        {
                                            confirmation()
                                        }
                                        Message::ToolReview(_) => {
                                            Message::ToolReviewed(ToolReviewed {
                                                server: listed_server(),
                                            })
                                        }
                                        Message::ToolServerList(_) => {
                                            Message::ToolServerListing(ToolServerListing {
                                                servers: vec![listed_server()],
                                            })
                                        }
                                        Message::MemoryKeep(keep) if keep.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::MemoryKeep(_) => Message::MemoryKept(MemoryKept {
                                            item: listed_memory(),
                                        }),
                                        Message::MemoryCorrect(correct)
                                            if correct.confirmed.is_none() =>
                                        {
                                            confirmation()
                                        }
                                        Message::MemoryCorrect(_) => {
                                            Message::MemoryCorrected(MemoryCorrected {
                                                item: listed_memory(),
                                            })
                                        }
                                        Message::MemoryReject(_) => {
                                            Message::MemoryRejected(MemoryRejected {
                                                item: listed_memory(),
                                            })
                                        }
                                        Message::MemoryProposeNote(_) => {
                                            Message::MemoryNoteProposed(
                                                delego_protocol::MemoryNoteProposed {
                                                    item: listed_memory(),
                                                },
                                            )
                                        }
                                        Message::MemoryList(_) => {
                                            Message::MemoryListing(MemoryListing {
                                                items: vec![listed_memory()],
                                            })
                                        }
                                        Message::RoutineEnable(enable)
                                            if enable.confirmed.is_none() =>
                                        {
                                            confirmation()
                                        }
                                        Message::RoutineEnable(_) => {
                                            Message::RoutineEnabled(RoutineEnabled {
                                                routine: listed_routine(),
                                            })
                                        }
                                        Message::RoutineGet(_) => {
                                            Message::RoutineShown(RoutineShown {
                                                versions: vec![listed_routine()],
                                                firings: Vec::new(),
                                            })
                                        }
                                        Message::AgentGet(_) => {
                                            Message::AgentState(listed_agent())
                                        }
                                        // M6 T6.5: running a plan is confirmed natively.
                                        Message::PlanStart(start) if start.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        // M8 T8.5: the import, and Core's own preview of it.
                                        Message::KnowledgeImport(import)
                                            if import.confirmed.is_none() =>
                                        {
                                            confirmation()
                                        }
                                        Message::KnowledgeImport(_) => {
                                            Message::KnowledgeImported(KnowledgeImported {
                                                plan: import_plan(),
                                            })
                                        }
                                        Message::KnowledgeImportPreview(_) => {
                                            Message::KnowledgeImportPreviewed(
                                                KnowledgeImportPreviewed {
                                                    plan: import_plan(),
                                                },
                                            )
                                        }
                                        // M8 T8.7: the decisions, and Core's own preview.
                                        Message::KnowledgeConfirm(m) if m.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::KnowledgeLook(m) if m.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::KnowledgeCorrect(m) if m.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::KnowledgeMerge(m) if m.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::KnowledgeConfirm(_)
                                        | Message::KnowledgeLook(_)
                                        | Message::KnowledgeCorrect(_) => {
                                            Message::KnowledgeDecided(
                                                delego_protocol::KnowledgeDecided {
                                                    relations: Vec::new(),
                                                },
                                            )
                                        }
                                        Message::KnowledgeMerge(merge) => {
                                            Message::KnowledgeMerged(
                                                delego_protocol::KnowledgeMerged {
                                                    merge_id: "g".to_string(),
                                                    kept: merge.kept.clone(),
                                                    merged: merge.merged.clone(),
                                                    undone: false,
                                                },
                                            )
                                        }
                                        Message::KnowledgeDecisionPreview(preview) => {
                                            Message::KnowledgeDecisionPreviewed(
                                                delego_protocol::KnowledgeDecisionPreviewed {
                                                    decision: decision_view(&preview.action),
                                                },
                                            )
                                        }
                                        Message::PlanStart(_) => {
                                            Message::PlanStarted(PlanStarted {
                                                run: started_plan(),
                                            })
                                        }
                                        Message::PlanGet(_) => Message::PlanShown(PlanShown {
                                            versions: vec![listed_plan()],
                                            runs: Vec::new(),
                                        }),
                                        Message::ToolEnable(enable) if enable.confirmed.is_none() => {
                                            confirmation()
                                        }
                                        Message::ToolEnable(enable) => {
                                            Message::ToolEnabled(ToolEnabled {
                                                tool_id: enable.tool_id.clone(),
                                            })
                                        }
                                        Message::ToolList(_) => Message::ToolListing(ToolListing {
                                            tools: vec![listed_tool()],
                                        }),
                                        Message::DataPolicySet(_) | Message::DataPolicyGet(_) => {
                                            Message::DataPolicyState(DataPolicyState {
                                                workspace_id: "w".to_string(),
                                                policy: [(
                                                    "INTERNAL".to_string(),
                                                    vec!["LOCAL".to_string()],
                                                )]
                                                .into(),
                                            })
                                        }
                                        _ => Message::Error(ErrorBody {
                                            code: ErrorCode::NotFound,
                                            message: "the fake Core knows nothing".to_string(),
                                        }),
                                    }
                                }
                                Answer::Searches => match &envelope.message {
                                    Message::ApprovalList(_) => {
                                        Message::ApprovalPending(ApprovalPending {
                                            approvals: vec![pending_search()],
                                        })
                                    }
                                    Message::ApprovalDecide(decide) => {
                                        Message::ApprovalDecided(ApprovalDecided {
                                            approval_id: decide.approval_id.clone(),
                                            decision: decide.decision,
                                            grant_id: decide.grant_days.map(|_| "g-2".to_string()),
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
                                Answer::Approvals => match &envelope.message {
                                    Message::ApprovalList(_) => {
                                        Message::ApprovalPending(ApprovalPending {
                                            approvals: vec![pending_approval()],
                                        })
                                    }
                                    Message::ApprovalDecide(decide) => {
                                        Message::ApprovalDecided(ApprovalDecided {
                                            approval_id: decide.approval_id.clone(),
                                            decision: decide.decision,
                                            grant_id: decide.grant_days.map(|_| "g-1".to_string()),
                                        })
                                    }
                                    _ => Message::Error(ErrorBody {
                                        code: ErrorCode::NotFound,
                                        message: "the fake Core knows nothing".to_string(),
                                    }),
                                },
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

/// Model text, wherever the fake Core's records of what waits hold any (M7 T7.12).
const MODEL_TEXT: &str = "MODEL-TEXT click here";

/// The fake Core's answers about what waits (M7 T7.12).
fn waiting_answer(message: &Message, waits: bool) -> Message {
    match message {
        Message::ApprovalList(_) => Message::ApprovalPending(ApprovalPending {
            approvals: if waits {
                vec![serde_json::from_value::<ApprovalView>(json!({
                    "approval_id": "ap-t712",
                    "run_id": "run-t712",
                    "operation_id": "op-t712",
                    "expires_at_ms": 0,
                    "digest": "0".repeat(64),
                    "subject": {"tool": "fake.write", "arguments": {"body": MODEL_TEXT}},
                    "connection_name": {"kind": "ACCOUNT", "name": "w2-test", "removed": false},
                }))
                .expect("a fake approval")]
            } else {
                Vec::new()
            },
        }),
        Message::RunList(_) => Message::RunListing(serde_json::from_value::<delego_protocol::RunListing>(json!({
            "runs": if waits {
                json!([{
                    "run_id": "run-question",
                    "goal": MODEL_TEXT,
                    "status": "WAITING",
                    "waiting_reason": "USER_INPUT",
                    "cancel_requested": false,
                    "created_at_ms": 0,
                }])
            } else {
                json!([])
            },
        }))
        .expect("a fake listing")),
        Message::PlanList(_) => Message::PlanListing(serde_json::from_value::<delego_protocol::PlanListing>(json!({
            "plans": [],
            "runs": if waits {
                json!([{
                    "plan_run_id": "pr-t712",
                    "plan_id": "plan-t712",
                    "version": 1,
                    "status": "WAITING",
                    "status_reason": MODEL_TEXT,
                    "approved_by": "person",
                    "started_at_ms": 0,
                    "deadline_at_ms": 0,
                    "ended_at_ms": null,
                    "steps": [],
                }])
            } else {
                json!([])
            },
        }))
        .expect("a fake listing")),
        Message::PlanGet(_) => Message::PlanShown(serde_json::from_value::<PlanShown>(json!({
            "versions": [{
                "plan_id": "plan-t712",
                "version": 1,
                "name": "Weekly digest",
                "steps": [],
                "limits": {"model_calls": 1, "total_tokens": 1, "rework_rounds": 0, "deadline_ms": 1},
                "created_at_ms": 0,
            }],
            "runs": [],
        }))
        .expect("a fake plan")),
        _ => Message::Error(ErrorBody {
            code: ErrorCode::NotFound,
            message: "the fake Core knows nothing".to_string(),
        }),
    }
}

/// The package the fake Core checked (M7 T7.8).
fn checked_update() -> delego_protocol::UpdateChecked {
    delego_protocol::UpdateChecked {
        update_id: "u1".to_string(),
        version: "0.7.1".to_string(),
        running_version: "0.7.0".to_string(),
        installer_bytes: 4096,
        installer_sha256: "ab".repeat(32),
        signed_with: "RELEASE".to_string(),
    }
}

/// An installer start that must not happen: no test here gets an update as far as Core stopping
/// for it (the engine's `update` tests do, through the shell's own code in `ctl link-probe`).
fn never_started() -> StartUpdate {
    Arc::new(|installer: &Installer| panic!("an installer was started: {installer:?}"))
}

/// A confirmation that must not be shown: the tests that do not decide approvals use it.
fn never_shown() -> ShowConfirmation {
    Arc::new(|text: &ConfirmationText, _| panic!("a confirmation was shown: {text:?}"))
}

/// The app with the mock runtime, linked to `core`. The link expects this test binary as the
/// server, which the fake Core is; it never starts anything, because the fake always listens.
/// A file dialog in which the person always chooses `path`, counting how often it was shown.
fn choosing(path: PathBuf, shown: Arc<Mutex<Vec<Pick>>>) -> ChoosePath {
    Arc::new(move |pick: Pick, _owner| {
        shown.lock().expect("log").push(pick);
        Some(path.clone())
    })
}

fn app(core: &FakeCore) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    app_confirming(core, never_shown())
}

fn app_confirming(
    core: &FakeCore,
    show: ShowConfirmation,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    let chosen = core.dir.join("chosen").join("q3.md");
    app_with(
        core,
        show,
        choosing(chosen, Arc::new(Mutex::new(Vec::new()))),
    )
}

/// A key prompt that must not be shown, and a store that must not be used.
fn never_prompted() -> PromptKey {
    Arc::new(|asked: &KeyPrompt, _| panic!("a key prompt was shown: {asked:?}"))
}

fn never_stored() -> StoreKey {
    Arc::new(|target: &str, _: &EnteredKey| panic!("a key was stored under {target}"))
}

fn app_with(
    core: &FakeCore,
    show: ShowConfirmation,
    choose: ChoosePath,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    app_with_keys(core, show, choose, never_prompted(), never_stored())
}

fn app_with_keys(
    core: &FakeCore,
    show: ShowConfirmation,
    choose: ChoosePath,
    prompt: PromptKey,
    store: StoreKey,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    let link = Arc::new(CoreLink::new(
        core.dir.clone(),
        std::env::current_exe().expect("exe"),
    ));
    app_on(link, show, choose, prompt, store)
}

/// The app on `link`, which may be held (M7 T7.4).
fn app_on(
    link: Arc<CoreLink>,
    show: ShowConfirmation,
    choose: ChoosePath,
    prompt: PromptKey,
    store: StoreKey,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    let app = delego_desktop::build(
        mock_builder(),
        link.clone(),
        show,
        choose,
        prompt,
        store,
        never_started(),
    )
    .expect("the app builds");
    delego_desktop::manage_notices(
        &app,
        delego_desktop::Notices {
            shared: Arc::new(Shared::new(link.data_dir().to_path_buf())),
            startup: startup_in_memory(Arc::new(AtomicBool::new(false)), false),
        },
    );
    let main = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("main window");
    (app, main, link)
}

/// Starting with Windows as the Q8 tests see it: a value in memory, never the person's Run key;
/// `fails`: Windows refuses every change.
fn startup_in_memory(on: Arc<AtomicBool>, fails: bool) -> Startup {
    let read = on.clone();
    Startup {
        read: Box::new(move || Ok(read.load(Ordering::SeqCst))),
        write: Box::new(move |wanted| {
            if fails {
                return Err("access is denied".to_string());
            }
            on.store(wanted, Ordering::SeqCst);
            Ok(false)
        }),
    }
}

/// The app on `core` with the notices the test gives (M7 T7.12).
fn app_noticing(
    core: &FakeCore,
    shared: Arc<Shared>,
    startup: Startup,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>, Arc<CoreLink>) {
    let link = Arc::new(CoreLink::new(
        core.dir.clone(),
        std::env::current_exe().expect("exe"),
    ));
    let app = delego_desktop::build(
        mock_builder(),
        link.clone(),
        never_shown(),
        Arc::new(|_, _| None),
        never_prompted(),
        never_stored(),
        never_started(),
    )
    .expect("the app builds");
    delego_desktop::manage_notices(&app, delego_desktop::Notices { shared, startup });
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
        "task_brief" => (
            json!({"goal": "Write the Q3 evidence report.", "config": {"skill": {"id": "delego/evidence-report"}}}),
            "task.brief",
        ),
        "run_get" => (json!({"run_id": run}), "run.get"),
        "run_cancel" => (json!({"run_id": run}), "run.cancel"),
        "run_answer" => (
            json!({"run_id": run, "step_key": "tool-1-0", "answer": "Q3, the quarter that ended in September."}),
            "run.answer",
        ),
        "run_check" => (json!({"run_id": run}), "run.check"),
        "run_list" => (json!({}), "run.list"),
        "run_watch" => (json!({"run_id": run, "after_gseq": 0}), "run.watch"),
        "approval_list" => (json!({}), "approval.list"),
        // A denial: it needs no confirmation, so the generic tests can send it.
        "approval_decide" => (
            json!({"approval_id": APPROVAL, "decision": "deny"}),
            "approval.decide",
        ),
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
        "provider_remove" => (json!({"provider_id": "local"}), "provider.remove"),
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
        "artifact_list" => (json!({}), "artifact.list"),
        "artifact_get" => (json!({"artifact_id": run}), "artifact.get"),
        "passage_get" => (json!({"source_id": run, "passage": 1}), "passage.get"),
        "data_policy_get" => (json!({}), "data_policy.get"),
        "data_policy_set" => (
            json!({"data_class": "INTERNAL", "localities": ["LOCAL", "LAN"]}),
            "data_policy.set",
        ),
        "watchlist_get" => (json!({}), "watchlist.get"),
        "document_list" => (json!({}), "document.list"),
        // The key is typed in the shell's prompt; Core is only asked for the provider's record.
        "key_enter" => (json!({"provider_id": "local"}), "provider.get"),
        "tool_list" => (json!({}), "tool.list"),
        "account_list" => (json!({}), "account.list"),
        "account_add" => (
            json!({"name": "w2-test", "connector": "connector-a", "destination": "owner/repository"}),
            "account.add",
        ),
        "account_remove" => (json!({"account_id": run}), "account.remove"),
        "source_add" => (
            json!({"name": "Company", "account_id": run, "branch": "main", "folder": "docs", "data_class": "INTERNAL"}),
            "source.add",
        ),
        "source_list" => (json!({}), "source.list"),
        "source_get" => (json!({"sync_source_id": run}), "source.get"),
        "source_sync" => (json!({"sync_source_id": run}), "source.sync"),
        "source_remove" => (json!({"sync_source_id": run}), "source.remove"),
        "agent_list" => (json!({}), "agent.list"),
        "agent_get" => (json!({"agent_id": "delego/investigator"}), "agent.get"),
        // The token is typed in the shell's prompt; Core is only asked for the account's record.
        "token_enter" => (json!({"account_id": run}), "account.get"),
        // The path comes from the shell's dialog (the tests' always chooses one), never from here.
        "document_choose" => (json!({"data_class": "CONFIDENTIAL"}), "document.add"),
        "skill_choose" => (json!({}), "skill.import"),
        "inbox_choose" => (json!({}), "inbox.add"),
        // M7 T7.3: backups; "Back up to…" sends the folder the shell's dialog chose.
        "backup_list" => (json!({}), "backup.list"),
        "backup_now" => (json!({}), "backup.make"),
        "backup_choose" => (json!({}), "backup.make"),
        "backup_verify" => (json!({"backup_id": run}), "backup.verify"),
        // M7 T7.4: which keys and tokens are missing. The first start's three commands are the
        // shell's own (SHELL_ANSWERED): starting a new workspace asks Core for its health,
        // restoring asks the shell's dialog first; neither sends what the WebView gave.
        "credential_list" => (json!({}), "credential.list"),
        "workspace_get" => (json!({}), "none"),
        // M7 T7.12: answered by the shell itself.
        "notifications_get" => (json!({}), "none"),
        "notifications_set" => (
            json!({"notifications": "QUIETLY", "close_to_tray": false, "start_with_windows": false}),
            "none",
        ),
        "notice_opened" => (json!({"after": null}), "none"),
        "workspace_new" => (json!({}), "health.get"),
        "restore_choose" => (json!({}), "none"),
        // M7 T7.8: the package comes from the shell's dialog; Core checks it first.
        "update_get" => (json!({}), "update.get"),
        "update_choose" => (json!({}), "update.check"),
        // M7 T7.9: retention, a plain setting.
        "retention_get" => (json!({}), "retention.get"),
        "retention_set" => (json!({"run_content": "DAYS_30"}), "retention.set"),
        // M7 T7.10: the run from the WebView, the folder from the shell's dialog, which names
        // the run's class Core gives first.
        "run_export_choose" => (json!({"run_id": run}), "run.get"),
        // M5 T5.6: the shell first reads the table from Core.
        "table_save_csv" => (json!({"artifact_id": run}), "artifact.get"),
        // M7 T7.11: diagnostics; "Save diagnostics…" first asks Core for them, then the shell's
        // save dialog where to write them.
        "diagnostics_get" => (json!({}), "diagnostics.get"),
        // M7 T7.13: "Related".
        "relations_get" => (json!({"kind": "RUN", "id": run}), "relations.neighbourhood"),
        // M8 T8.5: Library → Knowledge. The schema's file comes from the shell's dialog; the
        // import goes to Core as asked first, and only a `confirmation_required` answer opens
        // the native confirmation.
        "knowledge_schema_list" => (json!({}), "knowledge.schema_list"),
        "knowledge_schema_choose" => (json!({}), "knowledge.schema_add"),
        "knowledge_schema_enable" => (
            json!({"digest": "cd".repeat(32)}),
            "knowledge.schema_enable",
        ),
        "knowledge_import_preview" => (
            json!({"source_id": run, "maps": [import_map()]}),
            "knowledge.import_preview",
        ),
        "knowledge_import" => (
            json!({"source_id": run, "maps": [import_map()]}),
            "knowledge.import",
        ),
        // M8 T8.7: the review. Confirming, "Still holds", correcting and merging go to Core as
        // asked first; only a `confirmation_required` answer opens the native confirmation.
        "knowledge_entity_list" => (json!({"kind": "SERVER"}), "knowledge.entity_list"),
        "knowledge_entity_show" => (json!({"entity_id": run}), "knowledge.entity_show"),
        "knowledge_review" => (json!({}), "knowledge.review"),
        "knowledge_related" => (json!({"run_id": run}), "knowledge.related"),
        "knowledge_decision_preview" => (
            json!({"action": "CONFIRM", "relation_version_ids": [run]}),
            "knowledge.decision_preview",
        ),
        "knowledge_confirm" => (json!({"relation_version_ids": [run]}), "knowledge.confirm"),
        "knowledge_look" => (
            json!({"relation_version_ids": [run], "newer_versions": ["s3"]}),
            "knowledge.look",
        ),
        "knowledge_correct" => (
            json!({"relation_version_id": run, "kind": "RUNS_ON", "from": "e1", "to": "e2"}),
            "knowledge.correct",
        ),
        "knowledge_reject" => (json!({"relation_version_id": run}), "knowledge.reject"),
        "knowledge_merge" => (json!({"kept": "e1", "merged": "e2"}), "knowledge.merge"),
        "knowledge_merge_undo" => (json!({"merged": "e2"}), "knowledge.merge_undo"),
        "knowledge_merge_reject" => (json!({"merge_proposal_id": run}), "knowledge.merge_reject"),
        "database_check" => (json!({}), "database.check"),
        "diagnostics_save" => (json!({}), "diagnostics.get"),
        "grant_list" => (json!({}), "grant.list"),
        "grant_revoke" => (json!({"grant_id": run}), "grant.revoke"),
        // M5 T5.12: tool servers. Approving a tool goes to Core as asked first; only a
        // `confirmation_required` answer opens the native confirmation.
        "tool_server_list" => (json!({}), "tool_server.list"),
        // M5 T5.8: keeping and correcting go to Core as asked first; only a
        // `confirmation_required` answer opens the native confirmation.
        "memory_list" => (json!({}), "memory.list"),
        "memory_keep" => (
            json!({"memory_item_id": MEMORY_ITEM, "expires_at_ms": 1_900_000_000_000_i64}),
            "memory.keep",
        ),
        "memory_reject" => (json!({"memory_item_id": MEMORY_ITEM}), "memory.reject"),
        // M6 T6.8: a plan step's observation proposed as memory; it only proposes.
        "memory_propose_note" => (
            json!({"plan_run_id": PLAN_RUN, "seq": 2}),
            "memory.propose_note",
        ),
        // M5 T5.10: enabling goes to Core as asked first; only a `confirmation_required` answer
        // opens the native confirmation.
        "routine_list" => (json!({}), "routine.list"),
        "routine_get" => (json!({"routine_id": ROUTINE}), "routine.get"),
        "routine_add" => (
            json!({"routine": {"name": "Monday inbox", "agent_id": "delego/investigator", "goal": "What came in?", "config": {"data_class": "INTERNAL"}, "acceptance": {}, "trigger": {"every": "week", "on": "monday", "at": "09:00"}, "time_zone": "Europe/Brussels", "retries": 0, "inbox": "NEW"}}),
            "routine.add",
        ),
        "routine_update" => (
            json!({"routine_id": ROUTINE, "routine": {"name": "Monday inbox", "agent_id": "delego/investigator", "goal": "What came in?", "config": {"data_class": "INTERNAL"}, "acceptance": {}, "trigger": {"every": "day", "at": "07:30"}, "time_zone": "Europe/Brussels", "missed": "LATEST_ONCE", "retries": 1}}),
            "routine.update",
        ),
        "routine_enable" => (
            json!({"routine_id": ROUTINE, "version": 1}),
            "routine.enable",
        ),
        "routine_disable" => (json!({"routine_id": ROUTINE}), "routine.disable"),
        // M5 T5.13: enabling a tool again goes to Core as asked first.
        "tool_disable" => (json!({"tool_id": "inbox.read"}), "tool.disable"),
        "tool_enable" => (json!({"tool_id": "inbox.read"}), "tool.enable"),
        // M5 T5.13, Agent Studio.
        "skill_write" => (
            json!({"template": "delego/evidence-report", "name": "supplier-notes", "description": "Reports what suppliers' notes say.", "procedure": "# Supplier notes\n\n1. Search.", "tools": ["workspace.search", "artifact.write"]}),
            "skill.write",
        ),
        "skill_trial" => (
            json!({"digest": "sha256:0123456789abcdef", "goal": "What did the suppliers write?", "data_class": "INTERNAL", "model": {"provider": "local", "model": "small"}}),
            "skill.trial",
        ),
        "agent_add" => (
            json!({"name": "Supplier notes", "role": "Supplier reports", "purpose": "Reports what suppliers wrote.", "skill_id": "local/supplier-notes"}),
            "agent.add",
        ),
        "memory_correct" => (
            json!({"memory_item_id": MEMORY_ITEM, "statement": "Revenue grew 12% in Q3 2026."}),
            "memory.correct",
        ),
        "tool_server_add" => (
            json!({"name": "docs", "url": "https://docs.example.test/mcp"}),
            "tool_server.add",
        ),
        "tool_server_refresh" => (json!({"server_id": SERVER}), "tool_server.refresh"),
        "tool_server_remove" => (json!({"server_id": SERVER}), "tool_server.remove"),
        "tool_review" => (
            json!({"server_id": SERVER, "tool": "search", "decision": "approve", "digest": TOOL_DIGEST, "class": "R1", "description": "Searches the documentation for articles."}),
            "tool.review",
        ),
        "watchlist_set" => (
            json!({"items": [{"kind": "run", "id": run}, {"kind": "agent", "id": "investigator"}]}),
            "watchlist.set",
        ),
        // M6 T6.5: plans; starting a run of one goes to Core as asked first.
        "plan_list" => (json!({}), "plan.list"),
        "plan_get" => (json!({"plan_id": PLAN}), "plan.get"),
        "plan_run_get" => (json!({"plan_run_id": PLAN_RUN}), "plan.run.get"),
        "plan_add" => (
            json!({"plan": {"name": "Read then merge", "steps": [{"key": "read", "agent_id": "delego/investigator", "goal": "What changed?", "config": {"data_class": "INTERNAL"}, "acceptance": {}, "waits_for": [], "inputs": [], "outputs": ["reports/read.json"]}], "limits": {"model_calls": 40, "total_tokens": 800000, "rework_rounds": 1, "deadline_ms": 3600000}}}),
            "plan.add",
        ),
        "plan_update" => (
            json!({"plan_id": PLAN, "plan": {"name": "Read then merge", "steps": [{"key": "read", "agent_id": "delego/investigator", "goal": "What changed?", "config": {}, "acceptance": {}, "waits_for": [], "inputs": [], "outputs": ["reports/read.json"]}], "limits": {"model_calls": 40, "total_tokens": 800000, "rework_rounds": 0, "deadline_ms": 3600000}}}),
            "plan.update",
        ),
        "plan_start" => (json!({"plan_id": PLAN, "version": 1}), "plan.start"),
        "plan_stop" => (json!({"plan_run_id": PLAN_RUN}), "plan.stop"),
        "plan_retry" => (
            json!({"plan_run_id": PLAN_RUN, "step": "read"}),
            "plan.retry",
        ),
        // M6 T6.7: a planning run's proposal saved as a draft, with the model chosen.
        "plan_propose" => (
            json!({"run_id": PLAN_RUN, "config": {"model": {"provider": "local", "model": "m1"}}}),
            "plan.propose",
        ),
        other => panic!("no valid arguments written for `{other}`: add them here"),
    }
}

/// The commands the shell answers itself (M7 T7.4): no Core runs yet when the window starts on a
/// data folder with no workspace. `q08_a_backup_is_restored_only_into_an_empty_folder_through_the_shells_own_dialog`
/// tests them; the tests of what reaches Core leave them out.
const SHELL_ANSWERED: [&str; 6] = [
    "workspace_get",
    "workspace_new",
    "restore_choose",
    "notifications_get",
    "notifications_set",
    "notice_opened",
];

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
        "approval_approve",
        "document_add",
        "skill_import",
        "inbox_add",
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
    for command in delego_desktop::COMMANDS
        .iter()
        .filter(|command| !SHELL_ANSWERED.contains(command))
    {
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
        .filter(|command| **command != "health" && !SHELL_ANSWERED.contains(command))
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

fn kinds(core: &FakeCore) -> Vec<&'static str> {
    core.received().iter().map(|e| e.message.kind()).collect()
}

#[test]
fn q08_an_approval_the_webview_asks_for_is_completed_only_by_the_native_confirmation() {
    let core = FakeCore::start("approve");
    core.answer_with(Answer::Approvals);
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let user_confirms = Arc::new(AtomicBool::new(false));
    let (log, confirms) = (shown.clone(), user_confirms.clone());
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        confirms.load(Ordering::SeqCst)
    });
    let (_app, main, _link) = app_confirming(&core, show);
    let approve = json!({"args": {"approval_id": APPROVAL, "decision": "approve"}});

    // The user cancels: nothing is decided.
    let refused = invoke(&main, "approval_decide", approve.clone(), LOCAL).expect_err("cancelled");
    assert_eq!(refused["code"], "not_confirmed", "{refused}");
    assert_eq!(
        kinds(&core),
        ["approval.list"],
        "only Core's record was read"
    );
    {
        let shown = shown.lock().expect("log");
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].digest, DIGEST, "for Core's digest");
        assert!(
            shown[0].content.contains("Destination: ops@example.test"),
            "{:?}",
            shown[0]
        );
        assert!(
            shown[0]
                .content
                .contains(&format!("Digest: {}…", &DIGEST[..16]))
        );
    }

    // The user confirms: the decision goes to Core with the digest the window showed.
    user_confirms.store(true, Ordering::SeqCst);
    let decided = invoke(&main, "approval_decide", approve.clone(), LOCAL).expect("confirmed");
    assert_eq!(decided["kind"], "approval.decided", "{decided}");
    let received = core.received();
    match &received.last().expect("a decision").message {
        Message::ApprovalDecide(decide) => {
            assert_eq!(decide.approval_id, APPROVAL);
            assert_eq!(decide.confirmed_digest.as_deref(), Some(DIGEST));
        }
        other => panic!("{other:?}"),
    }

    // A denial needs no confirmation and sends no digest.
    let before = shown.lock().expect("log").len();
    let denied = invoke(
        &main,
        "approval_decide",
        json!({"args": {"approval_id": APPROVAL, "decision": "deny"}}),
        LOCAL,
    )
    .expect("denied");
    assert_eq!(denied["kind"], "approval.decided");
    assert_eq!(
        shown.lock().expect("log").len(),
        before,
        "no confirmation for a denial"
    );
    match &core.received().last().expect("a decision").message {
        Message::ApprovalDecide(decide) => assert_eq!(decide.confirmed_digest, None),
        other => panic!("{other:?}"),
    }

    // The WebView can neither bring its own digest nor approve what Core does not list.
    let count = core.received().len();
    let forged = json!({"args": {"approval_id": APPROVAL, "decision": "approve", "confirmed_digest": DIGEST}});
    let refused =
        invoke(&main, "approval_decide", forged, LOCAL).expect_err("no digest from the WebView");
    assert_eq!(refused["code"], "invalid_argument", "{refused}");
    assert_eq!(core.received().len(), count, "nothing reached Core");
    let unknown = json!({"args": {"approval_id": "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f40ff", "decision": "approve"}});
    let refused = invoke(&main, "approval_decide", unknown, LOCAL).expect_err("not listed");
    assert_eq!(refused["code"], "not_found", "{refused}");
    assert_eq!(
        kinds(&core).last(),
        Some(&"approval.list"),
        "no decision was sent"
    );
    assert_eq!(
        shown.lock().expect("log").len(),
        before,
        "no confirmation for it"
    );
}

/// M5 T5.16 (ADR-012 amendment): adding a provider, widening the data policy and adding an
/// account are completed only by the native confirmation, for the exact change it showed.
#[test]
fn q08_a_change_that_widens_where_data_may_go_is_completed_only_by_the_native_confirmation() {
    let core = FakeCore::start("changes");
    core.answer_with(Answer::Changes);
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let user_confirms = Arc::new(AtomicBool::new(false));
    let (log, confirms) = (shown.clone(), user_confirms.clone());
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        confirms.load(Ordering::SeqCst)
    });
    let (_app, main, _link) = app_confirming(&core, show);
    let changes = [
        (
            "provider_add",
            json!({"provider_id": "remote", "protocol": "family-a", "base_url": "https://models.example.test/v1", "auth": "none"}),
            "provider.add",
            "provider.added",
            "Add remote",
        ),
        (
            "data_policy_set",
            json!({"data_class": "INTERNAL", "localities": ["LOCAL", "REMOTE"]}),
            "data_policy.set",
            "data_policy.state",
            "Allow INTERNAL to REMOTE",
        ),
        (
            "account_add",
            json!({"name": "w2-test", "connector": "connector-a", "destination": "owner/repository"}),
            "account.add",
            "account.added",
            "Add w2-test",
        ),
        (
            "source_add",
            json!({"name": "Company", "account_id": "c-good", "branch": "main", "folder": "docs", "data_class": "INTERNAL"}),
            "source.add",
            "source.added",
            "Add Company",
        ),
        (
            "tool_server_add",
            json!({"name": "docs", "url": "https://docs.example.test/mcp"}),
            "tool_server.add",
            "tool_server.added",
            "Add docs",
        ),
        (
            "tool_review",
            json!({"server_id": SERVER, "tool": "search", "decision": "approve", "digest": TOOL_DIGEST, "class": "R1"}),
            "tool.review",
            "tool.reviewed",
            "Allow search",
        ),
        (
            "memory_keep",
            json!({"memory_item_id": MEMORY_ITEM}),
            "memory.keep",
            "memory.kept",
            "Keep it",
        ),
        (
            "memory_correct",
            json!({"memory_item_id": MEMORY_ITEM, "statement": "Revenue grew 12% in Q3 2026."}),
            "memory.correct",
            "memory.corrected",
            "Keep the correction",
        ),
        (
            "routine_enable",
            json!({"routine_id": ROUTINE, "version": 1}),
            "routine.enable",
            "routine.enabled",
            "Let it run",
        ),
        (
            "tool_enable",
            json!({"tool_id": "inbox.read"}),
            "tool.enable",
            "tool.enabled",
            "Use it again",
        ),
        // M6 T6.5 (ADR-034 §3).
        (
            "plan_start",
            json!({"plan_id": PLAN, "version": 1}),
            "plan.start",
            "plan.started",
            "Run the plan",
        ),
        // M8 T8.5 (ADR-035, 3).
        (
            "knowledge_import",
            json!({"source_id": "s", "maps": [import_map()]}),
            "knowledge.import",
            "knowledge.imported",
            "Import",
        ),
        // M8 T8.7 (ADR-035, 2, 9, 10 and 12).
        (
            "knowledge_confirm",
            json!({"relation_version_ids": ["v1", "v2"]}),
            "knowledge.confirm",
            "knowledge.decided",
            "Confirm 2",
        ),
        (
            "knowledge_look",
            json!({"relation_version_ids": ["v1", "v2"], "newer_versions": ["s3"]}),
            "knowledge.look",
            "knowledge.decided",
            "Still holds",
        ),
        (
            "knowledge_correct",
            json!({"relation_version_id": "v1", "kind": "RUNS_ON", "from": "e1", "to": "e2"}),
            "knowledge.correct",
            "knowledge.decided",
            "Correct",
        ),
        (
            "knowledge_merge",
            json!({"kept": "e1", "merged": "e2", "merge_proposal_id": "m1"}),
            "knowledge.merge",
            "knowledge.merged",
            "Merge",
        ),
    ];
    for (command, args, kind, answer_kind, label) in changes {
        let call = json!({ "args": args });
        // The person cancels: the change was asked once, unconfirmed, and nothing else.
        user_confirms.store(false, Ordering::SeqCst);
        let before = core.received().len();
        let refused = invoke(&main, command, call.clone(), LOCAL).expect_err("cancelled");
        assert_eq!(refused["code"], "not_confirmed", "{command}: {refused}");
        let sent: Vec<Message> = core.received()[before..]
            .iter()
            .map(|envelope| envelope.message.clone())
            .collect();
        assert_eq!(sent[0].kind(), kind, "{command}");
        assert!(
            sent.iter().all(|message| message.kind() != kind
                || message.body().expect("body").get("confirmed").is_none()),
            "{command}: nothing confirmed was sent"
        );
        let text = shown.lock().expect("log").last().cloned().expect("shown");
        assert_eq!(text.title, "Delego: confirm a change", "{command}");
        assert_eq!(text.confirm_label, label, "{command}");

        // The person confirms: the same change goes again, with what the window showed.
        user_confirms.store(true, Ordering::SeqCst);
        let done = invoke(&main, command, call.clone(), LOCAL).expect("confirmed");
        assert_eq!(done["kind"], answer_kind, "{command}: {done}");
        let last = core.received().last().expect("sent").message.clone();
        assert_eq!(last.kind(), kind, "{command}");
        let confirmed = last.body().expect("body")["confirmed"].clone();
        assert_eq!(Some(confirmed), change_subject(&last), "{command}");

        // The WebView cannot bring its own confirmation.
        let mut forged = args.clone();
        forged["confirmed"] = change_subject(&last).expect("subject");
        let count = core.received().len();
        let refused = invoke(&main, command, json!({ "args": forged }), LOCAL)
            .expect_err("no confirmation from the WebView");
        assert_eq!(refused["code"], "invalid_argument", "{command}: {refused}");
        assert_eq!(
            core.received().len(),
            count,
            "{command}: nothing reached Core"
        );
    }
    // The data class's current localities, read from Core, are what the window showed.
    let shown = shown.lock().expect("log");
    // M9 T9.7: a source's account and repository are Core's record, with its branch, folder and
    // class.
    let source = shown
        .iter()
        .find(|text| text.confirm_label == "Add Company")
        .expect("the source's confirmation");
    assert_eq!(
        source.instruction,
        "Add the source Company from owner/repository?"
    );
    for words in [
        "Account: w2-test",
        "Repository: owner/repository",
        "Branch: main",
        "Folder: docs",
        "Data class: INTERNAL",
        "It only reads",
    ] {
        assert!(
            source.content.contains(words),
            "{words}: {}",
            source.content
        );
    }
    let policy = shown
        .iter()
        .find(|text| text.confirm_label == "Allow INTERNAL to REMOTE")
        .expect("the policy's confirmation");
    assert!(policy.content.contains("Now: LOCAL"), "{}", policy.content);
    // The import's counts are Core's preview of this document version and these maps.
    let import = shown
        .iter()
        .find(|text| text.confirm_label == "Import")
        .expect("the import's confirmation");
    assert_eq!(
        import.instruction,
        "Import 25 relations and 22 entities from inventory-servers.csv, version 1?"
    );
    assert!(
        import.content.contains("Cells or rows refused: 14"),
        "{}",
        import.content
    );
    // M8 T8.7: a batch's confirmation shows Core's count, document and version, the entities
    // confirmed with it, and the digest of the exact set, never the WebView's words.
    let batch = shown
        .iter()
        .find(|text| text.confirm_label == "Confirm 2")
        .expect("the batch's confirmation");
    assert_eq!(
        batch.instruction,
        "Confirm 2 relations from it-notes.md, version 3?"
    );
    for words in [
        "FreightDesk RUNS_ON HFX-APP09",
        "New entities, confirmed with them: 2: HFX-APP09 (SERVER), Nordvik AS (SUPPLIER)",
        "content Delego cannot vouch for: 2",
    ] {
        assert!(batch.content.contains(words), "{words}: {}", batch.content);
    }
    assert_eq!(batch.digest, "d1".repeat(32));
    let look = shown
        .iter()
        .find(|text| text.confirm_label == "Still holds")
        .expect("the look's confirmation");
    assert!(
        look.content.contains("New version: it-notes.md, version 3"),
        "{}",
        look.content
    );
    let correction = shown
        .iter()
        .find(|text| text.confirm_label == "Correct")
        .expect("the correction's confirmation");
    assert!(
        correction
            .content
            .contains("Your statement: FreightDesk RUNS_ON HFX-APP02"),
        "{}",
        correction.content
    );
    let merge = shown
        .iter()
        .find(|text| text.confirm_label == "Merge")
        .expect("the merge's confirmation");
    assert_eq!(
        merge.instruction,
        "Merge Nordvik AS (SUPPLIER) into Nordvik Hosting (SUPPLIER)?"
    );
}

/// M5 T5.12: a tool is approved only as Core lists it, for the digest the person saw; the
/// confirmation shows its server's address and what the model is told; refusing one narrows
/// and needs no confirmation.
#[test]
fn q08_a_tool_is_approved_only_as_core_lists_it_and_refused_without_a_confirmation() {
    let core = FakeCore::start("tools");
    core.answer_with(Answer::Changes);
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let log = shown.clone();
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        true
    });
    let (_app, main, _link) = app_confirming(&core, show);

    // Refused: sent as asked, answered at once, nothing shown.
    let refused = invoke(
        &main,
        "tool_review",
        json!({"args": {"server_id": SERVER, "tool": "search", "decision": "refuse"}}),
        LOCAL,
    )
    .expect("refused tool");
    assert_eq!(refused["kind"], "tool.reviewed", "{refused}");
    assert!(shown.lock().expect("log").is_empty(), "no confirmation");

    // A digest other than the one Core lists: Core is asked, the window is not shown, and
    // nothing confirmed is sent.
    let before = core.received().len();
    let changed = invoke(
        &main,
        "tool_review",
        json!({"args": {"server_id": SERVER, "tool": "search", "decision": "approve", "digest": "ab".repeat(32), "class": "R1"}}),
        LOCAL,
    )
    .expect_err("another digest");
    assert_eq!(changed["code"], "conflict", "{changed}");
    assert!(shown.lock().expect("log").is_empty(), "no confirmation");
    let kinds: Vec<&str> = core.received()[before..]
        .iter()
        .map(|envelope| envelope.message.kind())
        .collect();
    assert_eq!(kinds, ["tool.review", "tool_server.list"]);

    // As listed: the window shows the tool from Core's listing, and what the model is told.
    let approved = invoke(
        &main,
        "tool_review",
        json!({"args": {"server_id": SERVER, "tool": "search", "decision": "approve", "digest": TOOL_DIGEST, "class": "R1"}}),
        LOCAL,
    )
    .expect("approved");
    assert_eq!(approved["kind"], "tool.reviewed", "{approved}");
    let text = shown.lock().expect("log").last().cloned().expect("shown");
    assert!(
        text.content
            .contains("Server: docs at https://docs.example.test/mcp"),
        "{text:?}"
    );
    assert!(
        text.content
            .contains("The model is told: Searches the documentation."),
        "{text:?}"
    );
    assert!(text.content.contains("Class: R1, reads only"), "{text:?}");
    match &core.received().last().expect("sent").message {
        Message::ToolReview(review) => {
            assert_eq!(review.digest.as_deref(), Some(TOOL_DIGEST));
            assert_eq!(
                review.confirmed,
                change_subject(&Message::ToolReview(review.clone()))
            );
        }
        other => panic!("{other:?}"),
    }
}

/// M5 T5.6: a table's CSV copy is written by the shell, where the person chose in its save
/// dialog; the WebView names only the artifact and learns only the file's name.
#[test]
fn q08_a_tables_csv_copy_is_saved_only_where_the_shells_dialog_says() {
    let core = FakeCore::start("table-csv");
    core.answer_with(Answer::Table);
    let shown: Arc<Mutex<Vec<Pick>>> = Arc::new(Mutex::new(Vec::new()));
    let folder = core.dir.join("private-folder");
    std::fs::create_dir_all(&folder).expect("folder");
    let target = folder.join("offers.csv");
    let (_app, main, _link) = app_with(
        &core,
        never_shown(),
        choosing(target.clone(), shown.clone()),
    );

    // A path from the WebView is refused before any dialog opens.
    for args in [
        json!({"artifact_id": "a-table", "path": "C:\\Windows\\x.csv"}),
        json!({"path": "C:\\Windows\\x.csv"}),
    ] {
        let refused =
            invoke(&main, "table_save_csv", json!({"args": args}), LOCAL).expect_err("refused");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(
        shown.lock().expect("log").is_empty(),
        "no dialog for bad arguments"
    );
    assert!(core.received().is_empty(), "nothing reached Core");

    let saved = invoke(
        &main,
        "table_save_csv",
        json!({"args": {"artifact_id": "a-table"}}),
        LOCAL,
    )
    .expect("saved");
    assert_eq!(*shown.lock().expect("log"), vec![Pick::TableCsv]);
    assert_eq!(saved["kind"], "table.saved", "{saved}");
    assert_eq!(saved["body"]["name"], "offers.csv");
    assert_eq!(saved["body"]["rows"], 1);
    assert!(!saved.to_string().contains("private-folder"), "{saved}");
    let written = std::fs::read_to_string(&target).expect("the copy");
    assert_eq!(
        written, "\u{feff}supplier,unit_price\r\n'=cmd,12.50\r\n",
        "a formula from the table is written as text"
    );

    // Something that is not a table has no copy, and no dialog opens.
    core.answer_with(Answer::Added);
    let before = shown.lock().expect("log").len();
    let refused = invoke(
        &main,
        "table_save_csv",
        json!({"args": {"artifact_id": "a-table"}}),
        LOCAL,
    )
    .expect_err("not a table");
    assert_eq!(refused["code"], "not_found", "{refused}");
    assert_eq!(shown.lock().expect("log").len(), before);
}

/// The diagnostics the fake Core answers (M7 T7.11).
fn diagnostics() -> DiagnosticsState {
    serde_json::from_value(json!({
        "at_ms": 1_765_360_800_000_i64,
        "core": {"version": "fake", "started_at_ms": 1},
        "worker": {"connected": true, "since_ms": 2, "version": "fake", "starts": 1},
        "database": {"schema_version": 34, "bytes": 4096, "wal_bytes": 0},
        "content_store": {"checked_at_ms": 1, "damaged": []},
        "backups": {"count": 0},
        "retention": {"run_content": "DAYS_90"},
        "logs": {"files": 1, "bytes": 10, "since_ms": 0, "errors": [], "whole": true}
    }))
    .expect("diagnostics")
}

/// M7 T7.11: the diagnostics file is written by the shell, where the person chose in its save
/// dialog, with what Core answered; the WebView names nothing and learns only the file's name.
#[test]
fn q08_diagnostics_are_saved_only_where_the_shells_dialog_says() {
    let core = FakeCore::start("diagnostics");
    core.answer_with(Answer::Diagnostics);
    let shown: Arc<Mutex<Vec<Pick>>> = Arc::new(Mutex::new(Vec::new()));
    let folder = core.dir.join("private-folder");
    std::fs::create_dir_all(&folder).expect("folder");
    let target = folder.join("diagnostics.json");
    let (_app, main, _link) = app_with(
        &core,
        never_shown(),
        choosing(target.clone(), shown.clone()),
    );

    // A path from the WebView is refused before Core is asked or any dialog opens.
    for args in [
        json!({"path": "C:\\Windows\\x.json"}),
        json!({"name": "x.json"}),
    ] {
        let refused =
            invoke(&main, "diagnostics_save", json!({"args": args}), LOCAL).expect_err("refused");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(shown.lock().expect("log").is_empty(), "no dialog");
    assert!(core.received().is_empty(), "nothing reached Core");

    let saved = invoke(&main, "diagnostics_save", json!({"args": {}}), LOCAL).expect("saved");
    assert_eq!(
        *shown.lock().expect("log"),
        vec![Pick::DiagnosticsFile(1_765_360_800_000)]
    );
    assert_eq!(kinds(&core), vec!["diagnostics.get"]);
    assert_eq!(saved["kind"], "diagnostics.saved", "{saved}");
    assert_eq!(saved["body"]["name"], "diagnostics.json");
    assert!(!saved.to_string().contains("private-folder"), "{saved}");
    let written: Value =
        serde_json::from_slice(&std::fs::read(&target).expect("the file")).expect("JSON");
    assert_eq!(written["format"], "delego-diagnostics/1");
    assert_eq!(
        written["diagnostics"],
        serde_json::to_value(diagnostics()).expect("value")
    );

    // When Core cannot answer, no dialog opens and nothing is written.
    core.answer_with(Answer::NotFound);
    let refused =
        invoke(&main, "diagnostics_save", json!({"args": {}}), LOCAL).expect_err("no answer");
    assert_eq!(refused["code"], "not_found", "{refused}");
    assert_eq!(shown.lock().expect("log").len(), 1);
}

/// M5 T5.17: an approval that also makes a standing permission is completed only by the native
/// confirmation, which says so: the permission's days are in its text, on its button and in the
/// box the person ticks, and Core receives them with the digest the window showed.
#[test]
fn q08_a_standing_permission_comes_only_with_an_approval_the_native_window_shows() {
    let core = FakeCore::start("grant");
    core.answer_with(Answer::Approvals);
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let log = shown.clone();
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        true
    });
    let (_app, main, _link) = app_confirming(&core, show);

    // Days the shell does not offer, and a permission with a denial, are refused before anything.
    for args in [
        json!({"approval_id": APPROVAL, "decision": "approve", "grant_days": 5}),
        json!({"approval_id": APPROVAL, "decision": "deny", "grant_days": 30}),
    ] {
        let refused =
            invoke(&main, "approval_decide", json!({ "args": args }), LOCAL).expect_err("refused");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(core.received().is_empty(), "nothing reached Core");
    assert!(shown.lock().expect("log").is_empty(), "no confirmation");

    let decided = invoke(
        &main,
        "approval_decide",
        json!({"args": {"approval_id": APPROVAL, "decision": "approve", "grant_days": 30}}),
        LOCAL,
    )
    .expect("approved");
    assert_eq!(decided["body"]["grant_id"], "g-1", "{decided}");
    let text = shown.lock().expect("log").last().cloned().expect("shown");
    assert!(
        text.instruction.contains("without asking for 30 days"),
        "{text:?}"
    );
    assert!(
        text.content.contains("Standing permission: for 30 days"),
        "{text:?}"
    );
    assert!(text.confirm_label.ends_with(", allow 30 days"), "{text:?}");
    assert!(
        text.verification.contains("standing permission"),
        "{text:?}"
    );
    match &core.received().last().expect("sent").message {
        Message::ApprovalDecide(decide) => {
            assert_eq!(decide.grant_days, Some(30));
            assert_eq!(decide.confirmed_digest.as_deref(), Some(DIGEST));
        }
        other => panic!("{other:?}"),
    }
}

/// M5 T5.12: a permission for any question to a server comes only with an approval Core says
/// offers it, is said in words in the native confirmation, and reaches Core with what it fixes.
#[test]
fn q08_a_permission_for_any_question_comes_only_where_core_offers_it() {
    let core = FakeCore::start("anyquestion");
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let log = shown.clone();
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        true
    });
    let (_app, main, _link) = app_confirming(&core, show);

    // Not offered (an action outside Delego): refused before any confirmation or decision.
    core.answer_with(Answer::Approvals);
    let refused = invoke(
        &main,
        "approval_decide",
        json!({"args": {"approval_id": APPROVAL, "decision": "approve", "grant_days": 30, "grant_scope": "any_question"}}),
        LOCAL,
    )
    .expect_err("not offered");
    assert_eq!(refused["code"], "invalid_argument", "{refused}");
    assert!(shown.lock().expect("log").is_empty(), "no confirmation");
    assert!(
        core.received()
            .iter()
            .all(|envelope| envelope.message.kind() != "approval.decide"),
        "nothing decided"
    );

    // Offered: the window says it, and Core gets the digest it showed and what it fixes.
    core.answer_with(Answer::Searches);
    let decided = invoke(
        &main,
        "approval_decide",
        json!({"args": {"approval_id": SEARCH_APPROVAL, "decision": "approve", "grant_days": 30, "grant_scope": "any_question"}}),
        LOCAL,
    )
    .expect("approved");
    assert_eq!(decided["body"]["grant_id"], "g-2", "{decided}");
    let text = shown.lock().expect("log").last().cloned().expect("shown");
    assert!(
        text.instruction.contains(
            "allow any question to https://docs.example.test/mcp with this tool for 30 days"
        ),
        "{text:?}"
    );
    assert!(
        text.content
            .contains("only while the task holds PUBLIC data"),
        "{text:?}"
    );
    assert_eq!(
        text.confirm_label,
        "Call to https://docs.example.test/mcp, allow any question 30 days"
    );
    match &core.received().last().expect("sent").message {
        Message::ApprovalDecide(decide) => {
            assert_eq!(decide.grant_days, Some(30));
            assert_eq!(decide.grant_scope, Some(GrantScope::AnyQuestion));
            assert_eq!(decide.confirmed_digest.as_deref(), Some(SEARCH_DIGEST));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn q08_only_one_native_confirmation_is_open_at_a_time() {
    let core = FakeCore::start("one-at-a-time");
    core.answer_with(Answer::Approvals);
    let (opened, is_open) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<bool>();
    let released = Mutex::new(released);
    let show: ShowConfirmation = Arc::new(move |_text: &ConfirmationText, _owner| {
        opened.send(()).expect("opened");
        released.lock().expect("lock").recv().unwrap_or(false)
    });
    let (_app, main, _link) = app_confirming(&core, show);
    let approve = json!({"args": {"approval_id": APPROVAL, "decision": "approve"}});
    let first = {
        let (main, approve) = (main.clone(), approve.clone());
        std::thread::spawn(move || invoke(&main, "approval_decide", approve, LOCAL))
    };
    is_open
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the first confirmation is open");
    let second =
        invoke(&main, "approval_decide", approve.clone(), LOCAL).expect_err("one at a time");
    assert_eq!(second["code"], "confirmation_open", "{second}");
    release.send(false).expect("release");
    let first = first.join().expect("first").expect_err("cancelled");
    assert_eq!(first["code"], "not_confirmed", "{first}");
    assert!(
        !kinds(&core).contains(&"approval.decide"),
        "nothing was decided"
    );
}

/// T3.7: a document or a skill is added only from what the person chose in the shell's own
/// dialog. The WebView cannot name a path; when the person chooses nothing, nothing reaches
/// Core; the answer names the file, never its folder. T3.9: the same for a file added to the
/// inbox.
#[test]
fn q08_a_document_or_skill_comes_only_from_the_shells_own_dialog() {
    let core = FakeCore::start("choose");
    core.answer_with(Answer::Added);
    let shown: Arc<Mutex<Vec<Pick>>> = Arc::new(Mutex::new(Vec::new()));
    let folder = core.dir.join("private-folder");
    let (_app, main, _link) = app_with(
        &core,
        never_shown(),
        choosing(folder.join("q3.md"), shown.clone()),
    );

    // A path from the WebView is refused before any dialog opens.
    for (command, args) in [
        (
            "knowledge_schema_choose",
            json!({"path": "C:\\schemas\\it.json"}),
        ),
        ("document_choose", json!({"path": "C:\\Windows\\win.ini"})),
        ("skill_choose", json!({"path": "C:\\skills\\x"})),
        ("document_choose", json!({"data_class": "TOP SECRET"})),
        ("inbox_choose", json!({"path": "C:\\Users\\me\\note.md"})),
        ("inbox_choose", json!({"name": "note.md"})),
        ("backup_choose", json!({"to": "C:\\Users\\me\\Backups"})),
        ("backup_now", json!({"to": "C:\\Users\\me\\Backups"})),
        ("backup_verify", json!({"folder": "C:\\Users\\me\\Backups"})),
        ("backup_verify", json!({})),
        (
            "run_export_choose",
            json!({"run_id": "r", "to": "C:\\Users\\me\\Proofs"}),
        ),
        ("run_export_choose", json!({})),
    ] {
        let refused = invoke(&main, command, json!({"args": args}), LOCAL).expect_err("refused");
        assert_eq!(refused["code"], "invalid_argument", "{command} {refused}");
    }
    assert!(
        shown.lock().expect("log").is_empty(),
        "no dialog for bad arguments"
    );
    assert!(core.received().is_empty(), "nothing reached Core");

    // The person chose a file: its path goes to Core with the class, and the answer names the
    // file only.
    let added = invoke(
        &main,
        "document_choose",
        json!({"args": {"data_class": "CONFIDENTIAL"}}),
        LOCAL,
    )
    .expect("added");
    assert_eq!(*shown.lock().expect("log"), vec![Pick::Document]);
    match &core.received().last().expect("sent").message {
        Message::DocumentAdd(add) => {
            assert_eq!(add.path, folder.join("q3.md").to_str().expect("path"));
            assert_eq!(add.data_class.as_deref(), Some("CONFIDENTIAL"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(added["body"]["origin"], "file:q3.md", "{added}");
    assert!(!added.to_string().contains("private-folder"), "{added}");

    let imported = invoke(&main, "skill_choose", json!({"args": {}}), LOCAL).expect("imported");
    assert_eq!(imported["kind"], "skill.imported");
    assert_eq!(shown.lock().expect("log").last(), Some(&Pick::SkillFolder));

    // M8 T8.5: a knowledge schema's file, from the shell's dialog only; it is not enabled.
    let schema =
        invoke(&main, "knowledge_schema_choose", json!({"args": {}}), LOCAL).expect("schema added");
    assert_eq!(schema["kind"], "knowledge.schema_added", "{schema}");
    assert_eq!(schema["body"]["schema"]["enabled"], false, "{schema}");
    assert_eq!(
        shown.lock().expect("log").last(),
        Some(&Pick::KnowledgeSchema)
    );
    match &core.received().last().expect("sent").message {
        Message::KnowledgeSchemaAdd(add) => {
            assert_eq!(add.path, folder.join("q3.md").to_str().expect("path"));
        }
        other => panic!("{other:?}"),
    }

    let inboxed = invoke(&main, "inbox_choose", json!({"args": {}}), LOCAL).expect("inboxed");
    assert_eq!(shown.lock().expect("log").last(), Some(&Pick::InboxFile));
    match &core.received().last().expect("sent").message {
        Message::InboxAdd(add) => {
            assert_eq!(add.path, folder.join("q3.md").to_str().expect("path"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(inboxed["kind"], "inbox.added", "{inboxed}");
    assert_eq!(inboxed["body"]["name"], "q3.md", "{inboxed}");
    assert!(!inboxed.to_string().contains("private-folder"), "{inboxed}");

    // M7 T7.3: "Back up to…": the folder chosen in the shell's dialog goes to Core; the answer
    // names the backup's folder by its own name only.
    let backed_up = invoke(&main, "backup_choose", json!({"args": {}}), LOCAL).expect("backup");
    assert_eq!(shown.lock().expect("log").last(), Some(&Pick::BackupFolder));
    match &core.received().last().expect("sent").message {
        Message::BackupMake(make) => {
            assert_eq!(
                make.to.as_deref(),
                Some(folder.join("q3.md").to_str().expect("path"))
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(backed_up["kind"], "backup.made", "{backed_up}");
    assert_eq!(
        backed_up["body"]["backup"]["folder"],
        "delego-backup-20261207T100000Z-requested-0a1b2c3d"
    );
    assert!(
        !backed_up.to_string().contains("private-folder"),
        "{backed_up}"
    );

    // M7 T7.10: "Export proof…": the run from the WebView, its class from Core, named in the
    // shell's dialog (independent review, finding 5), the folder from that dialog; the answer
    // names the proof's folder by its own name only.
    let exported = invoke(
        &main,
        "run_export_choose",
        json!({"args": {"run_id": "0190a000-0000-7000-8000-000000000000"}}),
        LOCAL,
    )
    .expect("exported");
    assert_eq!(
        shown.lock().expect("log").last(),
        Some(&Pick::ProofFolder(ProofClass::Confidential))
    );
    let asked = core.received();
    assert!(
        matches!(&asked[asked.len() - 2].message, Message::RunGet(get)
            if get.run_id == "0190a000-0000-7000-8000-000000000000"),
        "the run's class is asked of Core before the dialog"
    );
    match &core.received().last().expect("sent").message {
        Message::RunExport(export) => {
            assert_eq!(export.run_id, "0190a000-0000-7000-8000-000000000000");
            assert_eq!(export.to, folder.join("q3.md").to_str().expect("path"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(exported["kind"], "run.exported", "{exported}");
    assert_eq!(
        exported["body"]["folder"],
        "delego-proof-20261209T100000Z-0190a000"
    );
    assert!(
        !exported.to_string().contains("private-folder"),
        "{exported}"
    );

    // The person closed the dialog without choosing: nothing reaches Core.
    let before = core.received().len();
    let none: ChoosePath = Arc::new(|_, _| None);
    let (_app2, nothing, _link2) = app_with(&core, never_shown(), none);
    let refused =
        invoke(&nothing, "document_choose", json!({"args": {}}), LOCAL).expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    let refused = invoke(&nothing, "skill_choose", json!({"args": {}}), LOCAL).expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    let refused = invoke(&nothing, "inbox_choose", json!({"args": {}}), LOCAL).expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    let refused = invoke(&nothing, "backup_choose", json!({"args": {}}), LOCAL).expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    assert_eq!(core.received().len(), before, "nothing reached Core");
    // For a proof, only the read of the run's class, before the dialog, reached Core.
    let refused = invoke(
        &nothing,
        "run_export_choose",
        json!({"args": {"run_id": "r"}}),
        LOCAL,
    )
    .expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    let after = core.received();
    assert_eq!(after.len(), before + 1, "only the run's class was asked");
    assert!(matches!(&after[before].message, Message::RunGet(_)));
}

/// A prompt in which the person types `typed` (or cancels, with `None`), counting the prompts.
fn typing(typed: Option<&'static str>, shown: Arc<Mutex<Vec<KeyPrompt>>>) -> PromptKey {
    Arc::new(move |asked: &KeyPrompt, _owner| {
        shown.lock().expect("log").push(asked.clone());
        Ok(typed.map(|text| {
            EnteredKey::from_utf16(&text.encode_utf16().collect::<Vec<_>>()).expect("text")
        }))
    })
}

/// A credential store that records what it was given.
fn storing(stored: Arc<Mutex<Vec<(String, String)>>>) -> StoreKey {
    Arc::new(move |target: &str, key: &EnteredKey| {
        stored
            .lock()
            .expect("log")
            .push((target.to_string(), key.as_str().to_string()));
        Ok(())
    })
}

/// T3.8: a provider's key goes from the shell's Windows prompt to Credential Manager only. The
/// WebView names the provider and never sees the key; Core is asked only for the provider's
/// record and never receives the key; a key of the wrong shape is reported, never stored.
#[test]
fn q08_a_key_goes_from_the_windows_prompt_to_the_credential_store_only() {
    const KEY: &str = "q08-test-key-not-a-secret-0123456789";
    let core = FakeCore::start("key");
    core.answer_with(Answer::Providers);
    let shown: Arc<Mutex<Vec<KeyPrompt>>> = Arc::new(Mutex::new(Vec::new()));
    let stored: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let none: ChoosePath = Arc::new(|_, _| None);
    let (_app, main, _link) = app_with_keys(
        &core,
        never_shown(),
        none.clone(),
        typing(Some(KEY), shown.clone()),
        storing(stored.clone()),
    );

    // The WebView cannot give a key, and names a provider by a plain id.
    for args in [
        json!({"provider_id": "keyed", "key": KEY}),
        json!({"provider_id": "a b"}),
    ] {
        let refused = invoke(&main, "key_enter", json!({"args": args}), LOCAL).expect_err("bad");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(shown.lock().expect("log").is_empty() && core.received().is_empty());

    // The person types the key: it is stored under the name in Core's record, and the answer
    // names the provider and the credential only.
    let answer = invoke(
        &main,
        "key_enter",
        json!({"args": {"provider_id": "keyed"}}),
        LOCAL,
    )
    .expect("stored");
    // M7 T7.4: the runs waiting for the provider's key go on (Silviu, 8 Dec 2026).
    assert_eq!(
        answer,
        json!({"kind": "key.stored", "body": {"provider_id": "keyed", "credential_ref": "delego/provider/keyed", "resumed_runs": 1}})
    );
    assert_eq!(
        *stored.lock().expect("log"),
        vec![("delego/provider/keyed".to_string(), KEY.to_string())]
    );
    assert_eq!(
        shown.lock().expect("log")[0],
        KeyPrompt {
            what: KeyFor::Provider {
                provider_id: "keyed".to_string()
            },
            credential_ref: "delego/provider/keyed".to_string()
        }
    );
    // Nothing that crossed Core's pipe holds the key: only the provider's record was asked for,
    // then its waiting runs resumed, by the provider's id.
    assert_eq!(kinds(&core), ["provider.get", "provider.resume"]);
    match &core.received()[1].message {
        Message::ProviderResume(ProviderResume { provider_id }) => assert_eq!(provider_id, "keyed"),
        other => panic!("{other:?}"),
    }
    for envelope in core.received() {
        let sent = serde_json::to_string(&envelope.message.body().expect("body")).expect("json");
        assert!(!sent.contains(KEY), "the key crossed the pipe: {sent}");
    }

    // A provider that takes no key, or one Core does not know: no prompt.
    let before = shown.lock().expect("log").len();
    for (provider, code) in [("keyless", "no_key"), ("nowhere", "not_found")] {
        let refused = invoke(
            &main,
            "key_enter",
            json!({"args": {"provider_id": provider}}),
            LOCAL,
        )
        .expect_err("refused");
        assert_eq!(refused["code"], code, "{refused}");
    }
    assert_eq!(shown.lock().expect("log").len(), before, "no prompt");

    // A wrong shape is reported, without the value, and nothing is stored; so is a cancel.
    for (typed, code) in [
        (Some("too short"), "invalid_argument"),
        (None, "not_entered"),
    ] {
        let wrong: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let (_app2, other, _link2) = app_with_keys(
            &core,
            never_shown(),
            none.clone(),
            typing(typed, Arc::new(Mutex::new(Vec::new()))),
            storing(wrong.clone()),
        );
        let refused = invoke(
            &other,
            "key_enter",
            json!({"args": {"provider_id": "keyed"}}),
            LOCAL,
        )
        .expect_err("refused");
        assert_eq!(refused["code"], code, "{refused}");
        assert!(
            refused["message"]
                .as_str()
                .unwrap_or("")
                .contains("nothing was stored")
        );
        if let Some(value) = typed {
            assert!(!refused.to_string().contains(value), "{refused}");
        }
        assert!(wrong.lock().expect("log").is_empty(), "nothing stored");
    }
}

/// T4.2: an account's token goes from the shell's Windows prompt to Credential Manager only,
/// under the account's own name in Delego's account namespace. The WebView names the account
/// and never sees the token; Core is asked only for the account's record and never receives
/// the token; a record whose token name is not `delego/account/<its name>` gets no prompt.
#[test]
fn q08_an_accounts_token_goes_from_the_windows_prompt_to_the_credential_store_only() {
    const TOKEN: &str = "q08-test-token-not-a-secret-0123456789";
    let core = FakeCore::start("token");
    core.answer_with(Answer::Accounts);
    let shown: Arc<Mutex<Vec<KeyPrompt>>> = Arc::new(Mutex::new(Vec::new()));
    let stored: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let none: ChoosePath = Arc::new(|_, _| None);
    let (_app, main, _link) = app_with_keys(
        &core,
        never_shown(),
        none.clone(),
        typing(Some(TOKEN), shown.clone()),
        storing(stored.clone()),
    );

    // The WebView cannot give a token, nor a token name, and names an account by a plain id.
    for args in [
        json!({"account_id": "c-good", "token": TOKEN}),
        json!({"account_id": "c-good", "credential_ref": "delego/account/x"}),
        json!({"account_id": "c good"}),
    ] {
        let refused = invoke(&main, "token_enter", json!({"args": args}), LOCAL).expect_err("bad");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(shown.lock().expect("log").is_empty() && core.received().is_empty());

    // The person types the token: it is stored under the account's token name, and the answer
    // names the account and the credential only.
    let answer = invoke(
        &main,
        "token_enter",
        json!({"args": {"account_id": "c-good"}}),
        LOCAL,
    )
    .expect("stored");
    assert_eq!(
        answer,
        json!({"kind": "key.stored", "body": {"account_id": "c-good", "credential_ref": "delego/account/w2-test", "resumed_runs": 1}})
    );
    assert_eq!(
        *stored.lock().expect("log"),
        vec![("delego/account/w2-test".to_string(), TOKEN.to_string())]
    );
    assert_eq!(
        shown.lock().expect("log")[0],
        KeyPrompt {
            what: KeyFor::Account {
                name: "w2-test".to_string(),
                connector_label: "A repository: create files".to_string(),
                destination: "owner/repository".to_string(),
            },
            credential_ref: "delego/account/w2-test".to_string()
        }
    );
    // Core is asked for the account's record, then told the token was entered so the runs
    // waiting for the account go on (ADR-033): the account's id only, never the token.
    assert_eq!(kinds(&core), ["account.get", "account.resume"]);
    for envelope in core.received() {
        let sent = serde_json::to_string(&envelope.message.body().expect("body")).expect("json");
        assert!(!sent.contains(TOKEN), "the token crossed the pipe: {sent}");
    }
    assert_eq!(
        core.received()[1].message,
        Message::AccountResume(AccountResume {
            account_id: "c-good".to_string()
        })
    );

    // A token name outside the account's own (another application's, another account's), or an
    // account Core does not know: no prompt, nothing stored.
    let before = shown.lock().expect("log").len();
    for (account, code) in [
        ("c-outside", "outside_namespace"),
        ("c-other", "outside_namespace"),
        ("nowhere", "not_found"),
    ] {
        let refused = invoke(
            &main,
            "token_enter",
            json!({"args": {"account_id": account}}),
            LOCAL,
        )
        .expect_err("refused");
        assert_eq!(refused["code"], code, "{refused}");
    }
    assert_eq!(shown.lock().expect("log").len(), before, "no prompt");
    assert_eq!(stored.lock().expect("log").len(), 1, "nothing more stored");

    // A wrong shape is reported, without the value, and nothing is stored; so is a cancel.
    for (typed, code) in [
        (Some("has a space in it"), "invalid_argument"),
        (None, "not_entered"),
    ] {
        let wrong: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let (_app2, other, _link2) = app_with_keys(
            &core,
            never_shown(),
            none.clone(),
            typing(typed, Arc::new(Mutex::new(Vec::new()))),
            storing(wrong.clone()),
        );
        let refused = invoke(
            &other,
            "token_enter",
            json!({"args": {"account_id": "c-good"}}),
            LOCAL,
        )
        .expect_err("refused");
        assert_eq!(refused["code"], code, "{refused}");
        assert!(
            refused["message"]
                .as_str()
                .unwrap_or("")
                .contains("nothing was stored")
        );
        if let Some(value) = typed {
            assert!(!refused.to_string().contains(value), "{refused}");
        }
        assert!(wrong.lock().expect("log").is_empty(), "nothing stored");
    }
}

/// M7 T7.4: the window's first start on a data folder with no workspace. The link is held: no
/// Core is started or reached, whatever the WebView asks, until the person starts a new
/// workspace or restores a backup. The backup's folder comes only from the shell's own dialog;
/// a restore is refused once a workspace is there. That the engine checks the backup whole and
/// refuses a folder that holds a database is shown in `apps/engine/tests/restore.rs`.
#[test]
fn q08_a_backup_is_restored_only_into_an_empty_folder_through_the_shells_own_dialog() {
    let core = FakeCore::start("first-start");
    core.answer_with(Answer::Health);
    let shown: Arc<Mutex<Vec<Pick>>> = Arc::new(Mutex::new(Vec::new()));
    let backup = core.dir.join("backups-elsewhere").join("delego-backup-x");

    // A folder with a workspace: the window starts as always; nothing is restored into it.
    let (_app, main, link) = app_with(
        &core,
        never_shown(),
        choosing(backup.clone(), shown.clone()),
    );
    let state = invoke(&main, "workspace_get", json!({"args": {}}), LOCAL).expect("state");
    assert_eq!(
        state,
        json!({"kind": "workspace.state", "body": {"new": false}})
    );
    let refused =
        invoke(&main, "restore_choose", json!({"args": {}}), LOCAL).expect_err("not empty");
    assert_eq!(refused["code"], "not_empty", "{refused}");
    assert!(shown.lock().expect("log").is_empty(), "no dialog");
    assert!(core.received().is_empty(), "nothing reached Core");
    assert!(!link.is_held());

    // A folder with no workspace: the link is held. Nothing reaches Core, and nothing starts one.
    let missing_engine = core.dir.join("no-engine-here").join("delego-engine.exe");
    let held = Arc::new(CoreLink::held(core.dir.clone(), missing_engine));
    let (_app2, first, held) = app_on(
        held,
        never_shown(),
        choosing(backup.clone(), shown.clone()),
        never_prompted(),
        never_stored(),
    );
    let state = invoke(&first, "workspace_get", json!({"args": {}}), LOCAL).expect("state");
    assert_eq!(
        state,
        json!({"kind": "workspace.state", "body": {"new": true}})
    );
    for command in ["health", "run_list", "credential_list", "backup_list"] {
        let (args, _) = valid(command);
        let refused = invoke(&first, command, json!({"args": args}), LOCAL).expect_err("held");
        assert_eq!(refused["code"], "core_unavailable", "{command}: {refused}");
    }
    assert!(core.received().is_empty(), "nothing reached Core");
    assert_eq!(
        tauri::async_runtime::block_on(held.started_core()),
        None,
        "no Core was started"
    );

    // The WebView names no backup: a path from it is refused before any dialog opens.
    for args in [
        json!({"from": "C:\\Users\\me\\Backups\\delego-backup-x"}),
        json!({"folder": "C:\\x"}),
    ] {
        let refused =
            invoke(&first, "restore_choose", json!({"args": args}), LOCAL).expect_err("bad");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert!(
        shown.lock().expect("log").is_empty(),
        "no dialog for bad arguments"
    );

    // The folder the dialog chose goes to the engine's restore, never to Core; here the engine
    // cannot be started, so nothing is restored and the link stays held.
    let refused =
        invoke(&first, "restore_choose", json!({"args": {}}), LOCAL).expect_err("no engine");
    assert_eq!(refused["code"], "not_restored", "{refused}");
    assert_eq!(*shown.lock().expect("log"), vec![Pick::RestoreFolder]);
    assert!(held.is_held(), "still held");
    assert!(core.received().is_empty(), "nothing reached Core");

    // The person closed the dialog without choosing: nothing is restored.
    let none: ChoosePath = Arc::new(|_, _| None);
    let unchosen = Arc::new(CoreLink::held(
        core.dir.clone(),
        std::env::current_exe().expect("exe"),
    ));
    let (_app3, closed, unchosen) = app_on(
        unchosen,
        never_shown(),
        none,
        never_prompted(),
        never_stored(),
    );
    let refused = invoke(&closed, "restore_choose", json!({"args": {}}), LOCAL).expect_err("none");
    assert_eq!(refused["code"], "not_chosen", "{refused}");
    assert!(unchosen.is_held());

    // Starting a new workspace releases the link: Core is reached (here the fake one).
    let started = invoke(&closed, "workspace_new", json!({"args": {}}), LOCAL).expect("new");
    assert_eq!(
        started,
        json!({"kind": "workspace.state", "body": {"new": false}})
    );
    assert!(!unchosen.is_held());
    assert_eq!(kinds(&core), ["health.get"]);
    let refused =
        invoke(&closed, "restore_choose", json!({"args": {}}), LOCAL).expect_err("not empty");
    assert_eq!(refused["code"], "not_empty", "{refused}");
}

/// M7 T7.8 (ADR-030): an update from a file. The WebView names no file and completes nothing:
/// the package is the one chosen in the shell's dialog, Core's check of it is what the native
/// confirmation shows, and only after the person confirmed is `update.install` sent, with
/// exactly what the confirmation showed. Cancelled, nothing more reaches Core; refused by Core,
/// nothing is started and the link goes on.
#[test]
fn q08_an_update_is_installed_only_from_the_shells_dialog_after_its_native_confirmation() {
    let core = FakeCore::start("update");
    core.answer_with(Answer::Updates);
    let package = core
        .dir
        .join("private-folder")
        .join("Delego_0.7.1.delego-package");
    let picks = Arc::new(Mutex::new(Vec::new()));

    // The WebView cannot name the file.
    let (_app, main, _link) = app_with(
        &core,
        never_shown(),
        choosing(package.clone(), picks.clone()),
    );
    let refused = invoke(
        &main,
        "update_choose",
        json!({"args": {"path": "C:\\Downloads\\other.delego-package"}}),
        LOCAL,
    )
    .expect_err("no path from the WebView");
    assert_eq!(refused["code"], "invalid_argument", "{refused}");
    assert!(core.received().is_empty(), "nothing reached Core");
    assert!(picks.lock().expect("log").is_empty(), "no dialog was shown");

    // Cancelled in the native confirmation: Core only checked the file the dialog chose.
    let shown: Arc<Mutex<Vec<ConfirmationText>>> = Arc::new(Mutex::new(Vec::new()));
    let confirms = Arc::new(AtomicBool::new(false));
    let (log, answer) = (shown.clone(), confirms.clone());
    let show: ShowConfirmation = Arc::new(move |text: &ConfirmationText, _owner| {
        log.lock().expect("log").push(text.clone());
        answer.load(Ordering::SeqCst)
    });
    let (_app, main, link) = app_with(&core, show, choosing(package.clone(), picks.clone()));
    let refused = invoke(&main, "update_choose", json!({"args": {}}), LOCAL).expect_err("no");
    assert_eq!(refused["code"], "not_confirmed", "{refused}");
    assert_eq!(picks.lock().expect("log").as_slice(), [Pick::UpdatePackage]);
    assert_eq!(kinds(&core), ["update.check"]);
    match &core.received()[0].message {
        Message::UpdateCheck(check) => {
            assert_eq!(check.path, package.to_str().expect("path"));
        }
        other => panic!("{other:?}"),
    }
    let text = shown.lock().expect("log")[0].clone();
    assert!(text.instruction.contains("0.7.1"), "{text:?}");
    for words in [
        "Delego 0.7.0 is running",
        "signed with Delego's key",
        &"ab".repeat(32),
        "A backup is made first",
    ] {
        assert!(
            text.content.contains(words),
            "{words:?} not in {}",
            text.content
        );
    }

    // Confirmed: `update.install` carries exactly what was shown. The fake Core refuses it, so
    // nothing is started and the link reaches Core again.
    confirms.store(true, Ordering::SeqCst);
    let refused = invoke(&main, "update_choose", json!({"args": {}}), LOCAL).expect_err("fake");
    assert_eq!(refused["code"], "refused", "{refused}");
    assert_eq!(
        kinds(&core),
        ["update.check", "update.check", "update.install"]
    );
    match &core.received()[2].message {
        Message::UpdateInstall(install) => {
            let checked = checked_update();
            assert_eq!(install.update_id, checked.update_id);
            assert_eq!(install.version, checked.version);
            assert_eq!(install.installer_bytes, checked.installer_bytes);
            assert_eq!(install.installer_sha256, checked.installer_sha256);
            let mut asked = install.clone();
            asked.confirmed = None;
            assert_eq!(
                install.confirmed,
                change_subject(&Message::UpdateInstall(asked))
            );
        }
        other => panic!("{other:?}"),
    }
    assert!(!link.is_updating(), "the link goes on after a refusal");
}

// M7 T7.12: Settings → Notifications and the watcher, answered by the shell itself.

#[test]
fn q08_notification_settings_are_the_shells_own_and_reach_no_core() {
    let core = FakeCore::start("notices");
    let on = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared::new(core.dir.clone()));
    let (_app, main, _link) =
        app_noticing(&core, shared.clone(), startup_in_memory(on.clone(), false));
    let state = invoke(&main, "notifications_get", json!({"args": {}}), LOCAL).expect("state");
    assert_eq!(
        state,
        json!({"kind": "notifications.state", "body": {
            "notifications": "POPUP", "close_to_tray": true, "start_with_windows": false,
            "tray": "Delego", "refused": null,
        }})
    );
    let set = json!({"args": {"notifications": "QUIETLY", "close_to_tray": false, "start_with_windows": true}});
    let state = invoke(&main, "notifications_set", set, LOCAL).expect("set");
    assert_eq!(state["body"]["notifications"], "QUIETLY");
    assert_eq!(state["body"]["close_to_tray"], false);
    assert_eq!(state["body"]["start_with_windows"], true);
    assert!(on.load(Ordering::SeqCst), "starting with Windows turned on");
    assert_eq!(
        Shared::new(core.dir.clone()).settings(),
        Settings {
            notifications: Mode::Quietly,
            close_to_tray: false
        },
        "kept in the data folder"
    );
    for args in [
        json!({"notifications": "LOUD", "close_to_tray": true, "start_with_windows": false}),
        json!({"notifications": "OFF", "close_to_tray": true}),
        json!({"notifications": "OFF", "close_to_tray": true, "start_with_windows": false, "app_id": "x"}),
    ] {
        let refused =
            invoke(&main, "notifications_set", json!({"args": args}), LOCAL).expect_err("refused");
        assert_eq!(refused["code"], "invalid_argument", "{refused}");
    }
    assert_eq!(shared.settings().notifications, Mode::Quietly, "unchanged");
    assert!(core.received().is_empty(), "nothing reached Core");
}

#[test]
fn q08_a_start_with_windows_that_windows_refuses_is_said_and_the_settings_are_kept() {
    let core = FakeCore::start("startup");
    let shared = Arc::new(Shared::new(core.dir.clone()));
    let (_app, main, _link) = app_noticing(
        &core,
        shared.clone(),
        startup_in_memory(Arc::new(AtomicBool::new(false)), true),
    );
    let set = json!({"args": {"notifications": "OFF", "close_to_tray": true, "start_with_windows": true}});
    let refused = invoke(&main, "notifications_set", set, LOCAL).expect_err("refused");
    assert_eq!(refused["code"], "startup_not_changed", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|m| m.contains("access is denied")),
        "{refused}"
    );
    assert_eq!(shared.settings().notifications, Mode::Off);
    // Nothing to change: Windows is not asked.
    let same = json!({"args": {"notifications": "POPUP", "close_to_tray": true, "start_with_windows": false}});
    invoke(&main, "notifications_set", same, LOCAL).expect("saved");
}

#[test]
fn q08_a_clicked_notification_opens_the_window_where_it_says() {
    let core = FakeCore::start("opened");
    let shared = Arc::new(Shared::new(core.dir.clone()));
    let (_app, main, _link) = app_noticing(
        &core,
        shared.clone(),
        startup_in_memory(Arc::new(AtomicBool::new(false)), false),
    );
    let now = invoke(
        &main,
        "notice_opened",
        json!({"args": {"after": null}}),
        LOCAL,
    )
    .expect("now");
    assert_eq!(
        now,
        json!({"kind": "notice.opened", "body": {"count": 0, "open": null}})
    );
    shared.open(OpenAt::Run {
        run_id: "run-question".to_string(),
    });
    let opened =
        invoke(&main, "notice_opened", json!({"args": {"after": 0}}), LOCAL).expect("at once");
    assert_eq!(
        opened["body"],
        json!({"count": 1, "open": {"place": "run", "run_id": "run-question"}})
    );
    // A window that waits gets the next click when it comes.
    let waiting = main.clone();
    let answer = std::thread::spawn(move || {
        invoke(
            &waiting,
            "notice_opened",
            json!({"args": {"after": 1}}),
            LOCAL,
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!answer.is_finished(), "answered before any click");
    shared.open(OpenAt::Permissions);
    let opened = answer.join().expect("joined").expect("the click");
    assert_eq!(
        opened["body"],
        json!({"count": 2, "open": {"place": "permissions"}})
    );
    assert!(core.received().is_empty(), "nothing reached Core");
}

/// The tray and Windows as the Q8 tests see them.
#[derive(Default)]
struct FakeEffects {
    tray: Mutex<Vec<String>>,
    shown: Mutex<Vec<Notice>>,
    withdrawn: Mutex<Vec<String>>,
    /// What each `withdraw_all_but` kept.
    kept: Mutex<Vec<Vec<String>>>,
    active: AtomicBool,
    refuses: AtomicBool,
}

impl Effects for FakeEffects {
    fn set_tray(&self, text: &str) {
        self.tray.lock().expect("tray").push(text.to_string());
    }
    fn window_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    fn show(&self, notice: &Notice) -> Result<(), String> {
        if self.refuses.load(Ordering::SeqCst) {
            return Err("the notification platform is off".to_string());
        }
        self.shown.lock().expect("shown").push(notice.clone());
        Ok(())
    }
    fn withdraw(&self, key: &str) {
        self.withdrawn
            .lock()
            .expect("withdrawn")
            .push(key.to_string());
    }
    fn withdraw_all_but(&self, waiting: &[String]) {
        self.kept.lock().expect("kept").push(waiting.to_vec());
    }
}

impl FakeEffects {
    fn last_tray(&self) -> String {
        self.tray
            .lock()
            .expect("tray")
            .last()
            .cloned()
            .unwrap_or_default()
    }
    fn shown(&self) -> Vec<Notice> {
        self.shown.lock().expect("shown").clone()
    }
}

/// The independent review of T7.12 (finding 4), with the real registry calls under the test's
/// own key: turning on writes this desktop's command and says when it replaced another data
/// folder's; turning off leaves another's value alone and deletes only this desktop's own.
#[test]
fn t712_start_with_windows_changes_only_this_desktops_value_under_a_test_key() {
    use delego_win::startup::{read_run_value, write_run_value};
    use std::path::Path;
    let key = format!(r"Software\Delego-test-t712-desktop-{}", std::process::id());
    let remove = || {
        let _ = std::process::Command::new("reg")
            .args(["delete", &format!(r"HKCU\{key}"), "/f"])
            .output();
    };
    remove();
    let exe = Path::new(r"C:\Delego\delego-desktop.exe");
    let here = delego_desktop::native_startup_in(&key, exe, Path::new(r"D:\Delego\"));
    let other = delego_desktop::native_startup_in(&key, exe, Path::new(r"E:\Other"));
    let value = || read_run_value(&key, "Delego").expect("read");

    assert_eq!((here.read)(), Ok(false));
    assert_eq!((here.write)(true), Ok(false), "nothing was replaced");
    assert_eq!((here.read)(), Ok(true));
    assert_eq!((other.read)(), Ok(false));
    assert_eq!(
        value().as_deref(),
        Some(r#""C:\Delego\delego-desktop.exe" --data-dir "D:\Delego\\" --in-tray"#)
    );
    assert_eq!((other.write)(false), Ok(false));
    assert_eq!(
        (here.read)(),
        Ok(true),
        "off elsewhere left this one's value"
    );
    assert_eq!(
        (other.write)(true),
        Ok(true),
        "on elsewhere says it replaced it"
    );
    assert_eq!((here.read)(), Ok(false));
    assert_eq!((other.read)(), Ok(true));

    let elsewhere = r#""C:\elsewhere\delego-desktop.exe""#;
    write_run_value(&key, "Delego", elsewhere).expect("another program's value");
    assert_eq!((here.write)(false), Ok(false));
    assert_eq!(
        value().as_deref(),
        Some(elsewhere),
        "off left another's value"
    );
    assert_eq!((here.write)(true), Ok(true));
    assert_eq!((here.write)(false), Ok(false));
    assert_eq!(value(), None, "off deleted this desktop's own value");
    remove();
}

#[test]
fn q08_the_watcher_counts_what_waits_and_notifies_only_what_starts_waiting() {
    let core = FakeCore::start("watcher");
    let shared = Arc::new(Shared::new(core.dir.clone()));
    let (_app, main, link) = app_noticing(
        &core,
        shared.clone(),
        startup_in_memory(Arc::new(AtomicBool::new(false)), false),
    );
    let effects = FakeEffects::default();
    let mut watcher = Watcher::default();
    let step = |watcher: &mut Watcher| {
        tauri::async_runtime::block_on(watcher.step(&link, &shared, &effects));
    };

    core.answer_with(Answer::Waiting);
    step(&mut watcher);
    assert_eq!(effects.last_tray(), "Delego: 3 items wait for you");
    assert!(
        effects.shown().is_empty(),
        "already waiting when the desktop started"
    );
    // The review of T7.12 (finding 3): at the first look, what a desktop that quit or crashed
    // left in the notification centre is withdrawn, except what still waits; only then.
    assert_eq!(
        *effects.kept.lock().expect("kept"),
        [vec![
            "approval:ap-t712".to_string(),
            "question:run-question".to_string(),
            "plan:pr-t712".to_string()
        ]]
    );
    core.answer_with(Answer::NothingWaits);
    step(&mut watcher);
    assert_eq!(effects.last_tray(), "Delego: nothing waits for you");
    assert_eq!(
        *effects.withdrawn.lock().expect("withdrawn"),
        ["approval:ap-t712", "plan:pr-t712", "question:run-question"]
    );

    core.answer_with(Answer::Waiting);
    step(&mut watcher);
    let shown = effects.shown();
    let titles: Vec<&str> = shown.iter().map(|n| n.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "An approval waits for you",
            "A question waits for you",
            "A plan waits for you"
        ]
    );
    assert!(
        shown[0].body.contains("\u{201C}w2-test\u{201D}"),
        "{}",
        shown[0].body
    );
    assert!(
        shown[2].body.contains("\u{201C}Weekly digest\u{201D}"),
        "{}",
        shown[2].body
    );
    for notice in &shown {
        assert!(
            !notice.body.contains("MODEL-TEXT"),
            "model text: {}",
            notice.body
        );
        assert!(!notice.title.contains("MODEL-TEXT"));
    }
    assert!(!effects.last_tray().contains("MODEL-TEXT"));
    step(&mut watcher);
    assert_eq!(effects.shown().len(), 3, "never twice");
    // The window's Settings says what the tray says.
    let state = invoke(&main, "notifications_get", json!({"args": {}}), LOCAL).expect("state");
    assert_eq!(state["body"]["tray"], "Delego: 3 items wait for you");

    // Quietly: the count, no pop-up; off: neither; the window in front: no pop-up.
    for (settings, active) in [
        (
            Settings {
                notifications: Mode::Quietly,
                close_to_tray: true,
            },
            false,
        ),
        (
            Settings {
                notifications: Mode::Off,
                close_to_tray: true,
            },
            false,
        ),
        (Settings::default(), true),
    ] {
        shared.save(settings).expect("saved");
        effects.active.store(active, Ordering::SeqCst);
        core.answer_with(Answer::NothingWaits);
        step(&mut watcher);
        core.answer_with(Answer::Waiting);
        step(&mut watcher);
        assert_eq!(
            effects.shown().len(),
            3,
            "{settings:?}, active {active}: no pop-up"
        );
    }
    assert_eq!(effects.last_tray(), "Delego: 3 items wait for you");
    shared
        .save(Settings {
            notifications: Mode::Off,
            close_to_tray: true,
        })
        .expect("saved");
    step(&mut watcher);
    assert_eq!(effects.last_tray(), "Delego");

    // Windows refuses: Settings says why, until one is shown.
    shared.save(Settings::default()).expect("saved");
    effects.active.store(false, Ordering::SeqCst);
    effects.refuses.store(true, Ordering::SeqCst);
    core.answer_with(Answer::NothingWaits);
    step(&mut watcher);
    core.answer_with(Answer::Waiting);
    step(&mut watcher);
    assert_eq!(
        shared.refused().as_deref(),
        Some("the notification platform is off")
    );
    let state = invoke(&main, "notifications_get", json!({"args": {}}), LOCAL).expect("state");
    assert_eq!(state["body"]["refused"], "the notification platform is off");

    // Core cannot answer: the tray says so, and nothing is withdrawn or shown.
    let withdrawn = effects.withdrawn.lock().expect("withdrawn").len();
    core.answer_with(Answer::NotFound);
    step(&mut watcher);
    assert_eq!(effects.last_tray(), "Delego: the engine is not connected");
    assert_eq!(
        effects.withdrawn.lock().expect("withdrawn").len(),
        withdrawn
    );
}
