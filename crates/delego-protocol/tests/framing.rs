//! Framing and validation tests (M0 T0.6): empty, exact limit, over limit, truncated,
//! invalid UTF-8, unknown kind, unknown version, plus envelope and body checks.

use delego_protocol::*;
use proptest::prelude::*;
use std::io::{Cursor, Read};
use uuid::Uuid;

const ID: Uuid = Uuid::from_u128(0x0190a2b3_c4d5_7e6f_8a9b_0c1d2e3f4001);
const CORR: Uuid = Uuid::from_u128(0x0190a2b3_c4d5_7e6f_8a9b_0c1d2e3f4002);

fn frame_of(payload: &[u8]) -> Vec<u8> {
    let mut frame = (payload.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(payload);
    frame
}

fn health_get() -> Envelope {
    Envelope {
        id: ID,
        corr: ID,
        message: Message::HealthGet(HealthGet {}),
    }
}

fn payload(json: &str) -> Vec<u8> {
    json.as_bytes().to_vec()
}

const GOOD: &str = r#"{"v":1,"id":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001","corr":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001","kind":"health.get","body":{}}"#;

/// A reader that panics if asked for more than `allowed` bytes in total: proves that a frame
/// is rejected from its prefix alone.
struct Budgeted<'a> {
    inner: &'a [u8],
    allowed: usize,
}

impl Read for Budgeted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.inner.len());
        assert!(
            n <= self.allowed,
            "reader asked for payload bytes after the prefix"
        );
        self.allowed -= n;
        buf[..n].copy_from_slice(&self.inner[..n]);
        self.inner = &self.inner[n..];
        Ok(n)
    }
}

fn update_checked() -> UpdateChecked {
    UpdateChecked {
        update_id: "u1".to_string(),
        version: "0.7.1".to_string(),
        running_version: "0.7.0".to_string(),
        installer_bytes: 4096,
        installer_sha256: "ab".repeat(32),
        signed_with: "RELEASE".to_string(),
    }
}

fn account_view() -> AccountView {
    AccountView {
        account_id: "c".to_string(),
        name: "w2-test".to_string(),
        connector: "connector-a".to_string(),
        connector_label: "A repository: create files".to_string(),
        destination: "owner/repository".to_string(),
        credential_ref: "delego/account/w2-test".to_string(),
        added_at_ms: 1_794_086_826_616,
    }
}

fn sync_view() -> SyncView {
    SyncView {
        sync_id: "y".to_string(),
        number: 2,
        started_by: "ON_DEMAND".to_string(),
        status: "COMPLETE".to_string(),
        found: Some("CHANGED".to_string()),
        because: None,
        detail: None,
        commit_id: Some("a".repeat(40)),
        changes: [("NEW".to_string(), 1)].into_iter().collect(),
        skipped: [("LINK".to_string(), 1)].into_iter().collect(),
        skipped_files: vec![SkippedFileView {
            path: "link.md".to_string(),
            reason: "LINK".to_string(),
            refusal: None,
        }],
        started_at_ms: 1,
        ended_at_ms: Some(2),
    }
}

fn source_view() -> SourceView {
    SourceView {
        sync_source_id: "s".to_string(),
        name: "Company".to_string(),
        account_id: "a".to_string(),
        account_name: "docs".to_string(),
        repository: "owner/name".to_string(),
        branch: "main".to_string(),
        folder: "docs".to_string(),
        data_class: "INTERNAL".to_string(),
        added_by: "person".to_string(),
        added_at_ms: 1,
        repository_id: Some("7".to_string()),
        account_removed: false,
        waits_for_account: false,
        not_before_ms: None,
        removed_at_ms: None,
        last_sync: Some(sync_view()),
    }
}

#[test]
fn round_trip_of_every_message_kind() {
    let messages = [
        Message::Error(ErrorBody {
            code: ErrorCode::UnknownKind,
            message: "unknown message kind `x`".to_string(),
        }),
        Message::HealthGet(HealthGet {}),
        Message::HealthStatus(HealthStatus {
            version: "0.0.0".to_string(),
        }),
        Message::TaskSubmit(TaskSubmit {
            goal: "Send the report".to_string(),
            acceptance: serde_json::json!({"required_receipts": ["fake.write_idempotent"]}),
            config: serde_json::json!({"tools": ["fake.read"]}),
            deadline_at_ms: Some(1_793_500_000_000),
            follows: Some("r0".to_string()),
        }),
        Message::TaskSubmitted(TaskSubmitted {
            run_id: "r".to_string(),
        }),
        Message::TaskBrief(TaskBrief {
            goal: "Send the report".to_string(),
            acceptance: serde_json::Value::Null,
            config: serde_json::json!({"tools": ["fake.read"]}),
            deadline_at_ms: None,
            follows: None,
        }),
        Message::TaskBriefed(Box::new(TaskBriefed {
            goal: "Send the report".to_string(),
            data_class: "INTERNAL".to_string(),
            data_localities: vec!["LOCAL".to_string()],
            model: Some(BriefModel {
                scripted: false,
                provider_id: Some("local".to_string()),
                model_id: Some("model-a".to_string()),
                declared_locality: None,
                localities: vec!["LOCAL".to_string()],
                refused: None,
            }),
            skill: Some(BriefSkill {
                id: "delego/evidence-report".to_string(),
                version: "1.0.0".to_string(),
                digest: "ab".repeat(32),
            }),
            max_class: "R2".to_string(),
            tools: vec![BriefTool {
                tool_id: "workspace.search".to_string(),
                version: Some("1".to_string()),
                operation: Some("search".to_string()),
                class: Some("R1".to_string()),
                egress: false,
                decision: Some(serde_json::json!({"decision": "ALLOW"})),
                decision_untrusted: Some(serde_json::json!({"decision": "ALLOW"})),
            }],
            asks_user: false,
            acceptance: serde_json::json!({}),
            budgets: serde_json::json!({"model_calls": 5}),
            deadline_at_ms: None,
            follows: Some("r0".to_string()),
        })),
        Message::RunGet(RunGet {
            run_id: "r".to_string(),
        }),
        Message::RunState(RunState {
            run_id: "r".to_string(),
            goal: "Send the report".to_string(),
            status: "WAITING".to_string(),
            waiting_reason: Some("APPROVAL".to_string()),
            cancel_requested: false,
            detail: serde_json::json!({"approval": "a"}),
            pinned: serde_json::json!({"data_class": "INTERNAL"}),
            follows: Some("r0".to_string()),
            follow_ups: vec!["r2".to_string()],
            content_deleted: Some(ContentDeletedView {
                deleted_at_ms: 9,
                rule_days: 90,
            }),
        }),
        Message::RunWatch(RunWatch {
            run_id: "r".to_string(),
            after_gseq: 7,
        }),
        Message::RunEvents(RunEvents {
            run_id: "r".to_string(),
            events: vec![EventView {
                gseq: 8,
                seq: 2,
                kind: "run.activated".to_string(),
                payload: None,
            }],
            finished: false,
        }),
        Message::RunCancel(RunCancel {
            run_id: "r".to_string(),
        }),
        Message::RunCancelRequested(RunCancelRequested {
            run_id: "r".to_string(),
        }),
        Message::RunAnswer(RunAnswer {
            run_id: "r".to_string(),
            step_key: "t-2-0".to_string(),
            answer: "Use the Q3 numbers".to_string(),
        }),
        Message::RunAnswered(RunAnswered {
            run_id: "r".to_string(),
        }),
        Message::ApprovalList(ApprovalList {}),
        Message::ApprovalPending(ApprovalPending {
            approvals: vec![ApprovalView {
                digest: "4f1c".repeat(16),
                reason: Some("SIDE_EFFECT".to_string()),
                approval_id: "a".to_string(),
                run_id: "r".to_string(),
                operation_id: "o".to_string(),
                expires_at_ms: 1,
                subject: serde_json::json!({"tool": "fake.write_idempotent"}),
                any_question: false,
                connection_name: Some(delego_protocol::ConnectionNameView {
                    kind: "ACCOUNT".to_string(),
                    name: "w2-test".to_string(),
                    removed: false,
                }),
                needs_new_approval: Some(
                    "`fake.write_idempotent` changed since this action was asked for".to_string(),
                ),
            }],
        }),
        Message::ApprovalDecide(ApprovalDecide {
            confirmed_digest: Some("4f1c".repeat(16)),
            approval_id: "a".to_string(),
            decision: ApprovalAnswer::Approve,
            grant_days: Some(30),
            grant_scope: Some(GrantScope::AnyQuestion),
        }),
        Message::ApprovalDecided(ApprovalDecided {
            approval_id: "a".to_string(),
            decision: ApprovalAnswer::Deny,
            grant_id: None,
        }),
        Message::EventsVerify(EventsVerify {
            stream: "r".to_string(),
            head: Some(ChainHead {
                seq: 7,
                hash: "ab".repeat(32),
            }),
        }),
        Message::EventsVerified(EventsVerified {
            stream: "r".to_string(),
            events: 3,
            broken: None,
            head_seq: Some(7),
        }),
        Message::WorkerHello(WorkerHello {
            version: "0.7.0".to_string(),
        }),
        Message::WorkerWake(WorkerWake {}),
        Message::ProviderAdd(ProviderAdd {
            provider_id: "local".to_string(),
            protocol: "family-a".to_string(),
            base_url: "http://127.0.0.1:11434/v1".to_string(),
            auth: "none".to_string(),
            credential_ref: None,
            locality: Some("LOCAL".to_string()),
            confirmed: None,
        }),
        Message::ProviderAdded(ProviderAdded {
            provider_id: "local".to_string(),
        }),
        Message::ProviderList(ProviderList {}),
        Message::ProviderListing(ProviderListing {
            providers: vec![ProviderView {
                provider_id: "hosted".to_string(),
                protocol: "family-a".to_string(),
                base_url: "https://models.example.test/v1".to_string(),
                auth: "bearer".to_string(),
                credential_ref: Some("delego/provider/hosted".to_string()),
                locality: None,
                enabled: true,
                models: vec![ModelView {
                    model_id: "model-x".to_string(),
                    enabled: true,
                    profile_version: 1,
                    adapter_version: "1".to_string(),
                    qualification: serde_json::json!({"capabilities": {"text": {"level": "NATIVE", "passed": 5, "runs": 5}}}),
                    paused: Some(QualificationPause {
                        calls_done: 44,
                        calls_planned: 90,
                        started_at_ms: 1_794_086_826_616,
                        continue_until_ms: 1_794_691_626_616,
                    }),
                    context_window: Some(128_000),
                }],
            }],
            protocols: vec!["family-a".to_string()],
        }),
        Message::ProviderGet(ProviderGet {
            provider_id: "hosted".to_string(),
        }),
        Message::ProviderState(ProviderView {
            provider_id: "hosted".to_string(),
            protocol: "family-a".to_string(),
            base_url: "https://models.example.test/v1".to_string(),
            auth: "bearer".to_string(),
            credential_ref: Some("delego/provider/hosted".to_string()),
            locality: Some("REMOTE".to_string()),
            enabled: true,
            models: Vec::new(),
        }),
        Message::ProviderSetEnabled(ProviderSetEnabled {
            provider_id: "hosted".to_string(),
            enabled: false,
        }),
        Message::ProviderUpdated(ProviderUpdated {
            provider_id: "hosted".to_string(),
            enabled: true,
            requeued_runs: vec!["r".to_string()],
        }),
        Message::ProviderRemove(ProviderRemove {
            provider_id: "local".to_string(),
        }),
        Message::ProviderRemoved(ProviderRemoved {
            provider_id: "local".to_string(),
            key_deleted: true,
            key_problem: None,
        }),
        Message::ProviderTest(ProviderTest {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
        }),
        Message::ProviderTested(ProviderTested {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
            ok: true,
            answer: Some("pong".to_string()),
            reported_model: Some("model-x".to_string()),
            connected: Some("[::1]:443".to_string()),
            locality: Some("LOCAL".to_string()),
            streamed: Some(true),
            error: None,
        }),
        Message::ModelEnable(ModelEnable {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
            context_window: Some(128_000),
        }),
        Message::ModelEnabled(ModelEnabled {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
            profile_version: 1,
            adapter_version: "1".to_string(),
        }),
        Message::ModelQualify(ModelQualify {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
            runs: Some(1),
            pause_ms: Some(4000),
        }),
        Message::ModelQualified(ModelQualified {
            provider_id: "hosted".to_string(),
            model_id: "model-x".to_string(),
            profile_version: 2,
            report: serde_json::json!({"model_identity": "model-x"}),
        }),
        Message::DocumentAdd(DocumentAdd {
            path: r"C:\docs\q3.md".to_string(),
            data_class: Some("INTERNAL".to_string()),
        }),
        Message::DocumentAdded(DocumentAdded {
            source_id: "s".to_string(),
            origin: r"file:C:\docs\q3.md".to_string(),
            version: 1,
            data_class: "INTERNAL".to_string(),
            passages: 4,
            read_from: None,
        }),
        Message::DocumentReadAgain(DocumentReadAgain {
            source_id: "s".to_string(),
        }),
        Message::DocumentRead(DocumentRead {
            document: DocumentAdded {
                source_id: "s2".to_string(),
                origin: r"file:C:\docs\q3.pdf".to_string(),
                version: 2,
                data_class: "INTERNAL".to_string(),
                passages: 4,
                read_from: Some(read_from()),
            },
            changed: true,
        }),
        Message::InboxAdd(InboxAdd {
            path: r"C:\docs\analyst-note.md".to_string(),
        }),
        Message::InboxAdded(InboxAdded {
            name: "analyst-note.md".to_string(),
            bytes: 812,
            sha256: "ab".repeat(32),
            outcome: "ADDED".to_string(),
        }),
        Message::DocumentList(DocumentList {}),
        Message::DocumentListing(DocumentListing {
            documents: vec![DocumentView {
                source_id: "s".to_string(),
                name: "q3.md".to_string(),
                data_class: "INTERNAL".to_string(),
                version: 2,
                passages: 4,
                media_type: "text/markdown".to_string(),
                bytes: 120,
                added_at_ms: 1_794_086_826_616,
                from_inbox: false,
                synced_from: Some(synced_from()),
                read_from: Some(read_from()),
                removed: Some(DocumentRemovedView {
                    reason: "NOT_READ".to_string(),
                    refusal: Some("it needs a password".to_string()),
                    at_ms: 1_797_929_647_859,
                }),
            }],
        }),
        Message::SkillImport(SkillImport {
            path: r"C:\skills\evidence-report".to_string(),
        }),
        Message::SkillImported(SkillImported {
            skill: skill_view(),
        }),
        Message::SkillList(SkillList {}),
        Message::SkillListing(SkillListing {
            skills: vec![skill_view()],
        }),
        Message::SkillEnable(SkillEnable {
            digest: "ab".repeat(32),
        }),
        Message::SkillEnabled(SkillEnabled {
            skill: skill_view(),
        }),
        Message::DataPolicyGet(DataPolicyGet {}),
        Message::DataPolicySet(DataPolicySet {
            data_class: "CONFIDENTIAL".to_string(),
            localities: vec!["LOCAL".to_string(), "LAN".to_string()],
            confirmed: Some(
                serde_json::json!({"change": "data_policy.set", "data_class": "CONFIDENTIAL", "localities": ["LOCAL", "LAN"]}),
            ),
        }),
        Message::DataPolicyState(DataPolicyState {
            workspace_id: "w".to_string(),
            policy: [("SECRET".to_string(), Vec::new())].into(),
        }),
        Message::WatchlistGet(WatchlistGet {}),
        Message::WatchlistSet(WatchlistSet {
            items: vec![WatchedItem {
                kind: "run".to_string(),
                id: "r".to_string(),
            }],
        }),
        Message::WatchlistState(WatchlistState { items: Vec::new() }),
        Message::ToolList(ToolList {}),
        Message::ToolListing(ToolListing {
            tools: vec![ToolView {
                tool_id: "workspace.search".to_string(),
                version: "1".to_string(),
                operation: "search".to_string(),
                description: "Searches the workspace for passages.".to_string(),
                class: "R1".to_string(),
                egress: false,
                idempotent: true,
                origin: "built-in".to_string(),
                schema: serde_json::json!({"type": "object"}),
                requested_by: vec!["delego/evidence-report".to_string()],
                calls: 3,
                allowed: 3,
                asked: 0,
                refused: 0,
                disabled: true,
            }],
        }),
        Message::ProviderModels(ProviderModels {
            provider_id: "hosted".to_string(),
        }),
        Message::ProviderModelList(ProviderModelList {
            provider_id: "hosted".to_string(),
            models: vec!["model-x".to_string()],
            error: None,
        }),
        Message::RunCheck(RunCheck {
            run_id: "r".to_string(),
        }),
        Message::RunChecked(RunChecked {
            run_id: "r".to_string(),
            passed: false,
            problems: vec!["rubric: citation_not_read".to_string()],
        }),
        Message::RunList(RunList {}),
        Message::RunListing(RunListing {
            runs: vec![RunSummary {
                run_id: "r".to_string(),
                goal: "Write the Q3 report".to_string(),
                status: "WAITING".to_string(),
                waiting_reason: Some("APPROVAL".to_string()),
                cancel_requested: false,
                created_at_ms: 1_794_086_826_616,
                follows: None,
                phase: "ACTING".to_string(),
                last_event_kind: Some("operation.awaiting_approval".to_string()),
                last_activity_at_ms: Some(1_794_086_827_000),
                model_calls: 2,
                tool_calls: 1,
                model_call_limit: Some(5),
                tool_call_limit: Some(5),
                skill_id: Some("delego/evidence-report".to_string()),
            }],
        }),
        Message::ArtifactList(ArtifactList {}),
        Message::ArtifactListing(ArtifactListing {
            artifacts: vec![ArtifactSummary {
                artifact_id: "a".to_string(),
                run_id: Some("r".to_string()),
                path: "reports/q3.json".to_string(),
                version: 1,
                media_type: "application/json".to_string(),
                created_at_ms: 1_794_086_826_616,
            }],
        }),
        Message::ArtifactGet(ArtifactGet {
            artifact_id: "a".to_string(),
        }),
        Message::ArtifactContent(ArtifactContent {
            artifact_id: "a".to_string(),
            run_id: None,
            path: "reports/q3.json".to_string(),
            version: 1,
            media_type: "application/json".to_string(),
            sha256: "4f1c".repeat(16),
            bytes: 2,
            text: Some("{}".to_string()),
        }),
        Message::PassageGet(PassageGet {
            source_id: "s".to_string(),
            passage: 1,
        }),
        Message::PassageText(PassageText {
            source_id: "s".to_string(),
            version: 1,
            passage: 1,
            name: "q3.md".to_string(),
            synced_from: Some(synced_from()),
            read_from: Some(read_from()),
            place: Some("page 2".to_string()),
            marks: vec!["white".to_string()],
            text: "Revenue grew 12%.".to_string(),
        }),
        Message::AccountAdd(AccountAdd {
            name: "w2-test".to_string(),
            connector: "connector-a".to_string(),
            destination: "owner/repository".to_string(),
            confirmed: None,
        }),
        Message::AccountAdded(AccountAdded {
            account: account_view(),
        }),
        Message::AccountList(AccountList {}),
        Message::AccountListing(AccountListing {
            accounts: vec![account_view()],
            connectors: vec![ConnectorView {
                connector: "connector-a".to_string(),
                label: "A repository: create files".to_string(),
                destination_label: "Repository (owner/name)".to_string(),
                tool: "repository.publish".to_string(),
            }],
        }),
        Message::AccountGet(AccountGet {
            account_id: "c".to_string(),
        }),
        Message::AccountState(account_view()),
        Message::AccountRemove(AccountRemove {
            account_id: "c".to_string(),
        }),
        Message::AccountRemoved(AccountRemoved {
            account_id: "c".to_string(),
            name: "w2-test".to_string(),
            token_deleted: true,
            token_problem: None,
        }),
        Message::AccountResume(AccountResume {
            account_id: "c".to_string(),
        }),
        Message::AccountResumed(AccountResumed {
            account_id: "c".to_string(),
            requeued_runs: vec!["r".to_string()],
        }),
        Message::AgentAdd(AgentAdd {
            name: "Reader".to_string(),
            role: "r".to_string(),
            purpose: "p".to_string(),
            skill_id: "delego/evidence-report".to_string(),
            tools: Some(vec!["workspace.search".to_string()]),
            model: Some(AgentModel {
                provider_id: "local".to_string(),
                model_id: "m".to_string(),
            }),
            limits: None,
        }),
        Message::AgentAdded(AgentAdded {
            agent: AgentView {
                agent_id: "delego/investigator".to_string(),
                version: 1,
                name: "Investigator".to_string(),
                role: "Evidence reports".to_string(),
                purpose: "p".to_string(),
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
                    total_tokens: 400000,
                    max_output_tokens: 8000,
                    model_attempts: 2,
                },
                first_party: true,
                created_at_ms: 1,
            },
        }),
        Message::AgentList(AgentList {}),
        Message::AgentListing(AgentListing { agents: vec![] }),
        Message::AgentGet(AgentGet {
            agent_id: "delego/investigator".to_string(),
        }),
        Message::AgentState(AgentView {
            agent_id: "delego/investigator".to_string(),
            version: 1,
            name: "Investigator".to_string(),
            role: "Evidence reports".to_string(),
            purpose: "p".to_string(),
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
                total_tokens: 400000,
                max_output_tokens: 8000,
                model_attempts: 2,
            },
            first_party: true,
            created_at_ms: 1,
        }),
        Message::AgentUpdate(AgentUpdate {
            agent_id: "delego/investigator".to_string(),
            name: None,
            role: None,
            purpose: None,
            tools: None,
            all_tools: false,
            model: None,
            clear_model: true,
            limits: None,
        }),
        Message::AgentUpdated(AgentUpdated {
            agent: AgentView {
                agent_id: "delego/investigator".to_string(),
                version: 1,
                name: "Investigator".to_string(),
                role: "Evidence reports".to_string(),
                purpose: "p".to_string(),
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
                    total_tokens: 400000,
                    max_output_tokens: 8000,
                    model_attempts: 2,
                },
                first_party: true,
                created_at_ms: 1,
            },
        }),
        Message::AgentRetire(AgentRetire {
            agent_id: "a".to_string(),
        }),
        Message::AgentRetired(AgentRetired {
            agent_id: "a".to_string(),
            name: "Reader".to_string(),
        }),
        Message::GrantList(GrantList {}),
        Message::GrantListing(GrantListing {
            grants: vec![GrantView {
                grant_id: "g".to_string(),
                tool_id: "fake.write_idempotent".to_string(),
                operation: "send".to_string(),
                connection_id: Some("c".to_string()),
                destination: Some("ops@example.test".to_string()),
                bounds: serde_json::json!([{"name": "to", "equals": "ops@example.test"}]),
                data_class: "INTERNAL".to_string(),
                created_at_ms: 1,
                expires_at_ms: 2,
                revoked_at_ms: None,
                uses: 3,
            }],
        }),
        Message::GrantRevoke(GrantRevoke {
            grant_id: "g".to_string(),
        }),
        Message::GrantRevoked(GrantRevoked {
            grant_id: "g".to_string(),
        }),
        Message::ToolServerAdd(ToolServerAdd {
            name: "docs".to_string(),
            url: "https://tools.example.test/mcp".to_string(),
            confirmed: None,
        }),
        Message::ToolServerAdded(ToolServerAdded {
            server: ToolServerView {
                server_id: "s".to_string(),
                name: "docs".to_string(),
                url: "https://tools.example.test/mcp".to_string(),
                locality: "REMOTE".to_string(),
                label: "Example docs".to_string(),
                protocol_version: "2025-06-18".to_string(),
                added_at_ms: 1,
                checked_at_ms: Some(2),
                tools: vec![ServerToolView {
                    tool_id: "mcp.docs.search".to_string(),
                    name: "search".to_string(),
                    description: "Searches.".to_string(),
                    input_schema: serde_json::json!({"type": "object"}),
                    annotations: serde_json::json!({"readOnlyHint": true}),
                    digest: "d1".to_string(),
                    status: "APPROVED".to_string(),
                    class: Some("R1".to_string()),
                    egress: Some(true),
                    reviewed_description: Some("Searches.".to_string()),
                    reviewed_schema: Some(
                        serde_json::json!({"type": "object", "additionalProperties": false}),
                    ),
                    reviewed_at_ms: Some(2),
                }],
            },
        }),
        Message::ToolServerList(ToolServerList {}),
        Message::ToolServerListing(ToolServerListing {
            servers: vec![ToolServerView {
                server_id: "s".to_string(),
                name: "docs".to_string(),
                url: "https://tools.example.test/mcp".to_string(),
                locality: "REMOTE".to_string(),
                label: "Example docs".to_string(),
                protocol_version: "2025-06-18".to_string(),
                added_at_ms: 1,
                checked_at_ms: Some(2),
                tools: vec![ServerToolView {
                    tool_id: "mcp.docs.search".to_string(),
                    name: "search".to_string(),
                    description: "Searches.".to_string(),
                    input_schema: serde_json::json!({"type": "object"}),
                    annotations: serde_json::json!({"readOnlyHint": true}),
                    digest: "d1".to_string(),
                    status: "APPROVED".to_string(),
                    class: Some("R1".to_string()),
                    egress: Some(true),
                    reviewed_description: Some("Searches.".to_string()),
                    reviewed_schema: Some(
                        serde_json::json!({"type": "object", "additionalProperties": false}),
                    ),
                    reviewed_at_ms: Some(2),
                }],
            }],
        }),
        Message::ToolServerRefresh(ToolServerRefresh {
            server_id: "s".to_string(),
        }),
        Message::ToolServerRefreshed(ToolServerRefreshed {
            server: ToolServerView {
                server_id: "s".to_string(),
                name: "docs".to_string(),
                url: "https://tools.example.test/mcp".to_string(),
                locality: "REMOTE".to_string(),
                label: "Example docs".to_string(),
                protocol_version: "2025-06-18".to_string(),
                added_at_ms: 1,
                checked_at_ms: Some(2),
                tools: vec![ServerToolView {
                    tool_id: "mcp.docs.search".to_string(),
                    name: "search".to_string(),
                    description: "Searches.".to_string(),
                    input_schema: serde_json::json!({"type": "object"}),
                    annotations: serde_json::json!({"readOnlyHint": true}),
                    digest: "d1".to_string(),
                    status: "APPROVED".to_string(),
                    class: Some("R1".to_string()),
                    egress: Some(true),
                    reviewed_description: Some("Searches.".to_string()),
                    reviewed_schema: Some(
                        serde_json::json!({"type": "object", "additionalProperties": false}),
                    ),
                    reviewed_at_ms: Some(2),
                }],
            },
        }),
        Message::ToolServerRemove(ToolServerRemove {
            server_id: "s".to_string(),
        }),
        Message::ToolServerRemoved(ToolServerRemoved {
            server_id: "s".to_string(),
            name: "docs".to_string(),
        }),
        Message::ToolReview(ToolReview {
            server_id: "s".to_string(),
            tool: "search".to_string(),
            decision: ToolDecision::Approve,
            digest: Some("d1".to_string()),
            class: Some("R1".to_string()),
            description: None,
            confirmed: None,
        }),
        Message::ToolReviewed(ToolReviewed {
            server: ToolServerView {
                server_id: "s".to_string(),
                name: "docs".to_string(),
                url: "https://tools.example.test/mcp".to_string(),
                locality: "REMOTE".to_string(),
                label: "Example docs".to_string(),
                protocol_version: "2025-06-18".to_string(),
                added_at_ms: 1,
                checked_at_ms: Some(2),
                tools: vec![ServerToolView {
                    tool_id: "mcp.docs.search".to_string(),
                    name: "search".to_string(),
                    description: "Searches.".to_string(),
                    input_schema: serde_json::json!({"type": "object"}),
                    annotations: serde_json::json!({"readOnlyHint": true}),
                    digest: "d1".to_string(),
                    status: "APPROVED".to_string(),
                    class: Some("R1".to_string()),
                    egress: Some(true),
                    reviewed_description: Some("Searches.".to_string()),
                    reviewed_schema: Some(
                        serde_json::json!({"type": "object", "additionalProperties": false}),
                    ),
                    reviewed_at_ms: Some(2),
                }],
            },
        }),
        Message::MemoryList(MemoryList {}),
        Message::MemoryListing(MemoryListing {
            items: vec![memory_item()],
        }),
        Message::MemoryKeep(MemoryKeep {
            memory_item_id: "m".to_string(),
            expires_at_ms: Some(9),
            newer_versions: vec!["s2".to_string()],
            removals: vec!["r1".to_string()],
            confirmed: Some(serde_json::json!({"change": "memory.keep"})),
        }),
        Message::MemoryKept(MemoryKept {
            item: memory_item(),
        }),
        Message::MemoryReject(MemoryReject {
            memory_item_id: "m".to_string(),
        }),
        Message::MemoryRejected(MemoryRejected {
            item: memory_item(),
        }),
        Message::MemoryCorrect(MemoryCorrect {
            memory_item_id: "m".to_string(),
            statement: "Revenue grew 12% in Q3 2026.".to_string(),
            expires_at_ms: None,
            newer_versions: Vec::new(),
            removals: vec!["r1".to_string()],
            confirmed: None,
        }),
        Message::MemoryCorrected(MemoryCorrected {
            item: memory_item(),
        }),
        Message::MemoryProposeNote(delego_protocol::MemoryProposeNote {
            plan_run_id: "p".to_string(),
            seq: 2,
        }),
        Message::MemoryNoteProposed(delego_protocol::MemoryNoteProposed {
            item: memory_item(),
        }),
        Message::RoutineAdd(RoutineAdd {
            routine: routine_definition(),
        }),
        Message::RoutineAdded(RoutineAdded {
            routine: routine_view(),
        }),
        Message::RoutineUpdate(RoutineUpdate {
            routine_id: "r".to_string(),
            routine: routine_definition(),
        }),
        Message::RoutineUpdated(RoutineUpdated {
            routine: routine_view(),
        }),
        Message::RoutineEnable(RoutineEnable {
            routine_id: "r".to_string(),
            version: 2,
            confirmed: Some(serde_json::json!({"change": "routine.enable"})),
        }),
        Message::RoutineEnabled(RoutineEnabled {
            routine: routine_view(),
        }),
        Message::RoutineDisable(RoutineDisable {
            routine_id: "r".to_string(),
        }),
        Message::RoutineDisabled(RoutineDisabled {
            routine: routine_view(),
        }),
        Message::RoutineList(RoutineList {}),
        Message::RoutineListing(RoutineListing {
            routines: vec![routine_view()],
        }),
        Message::RoutineGet(RoutineGet {
            routine_id: "r".to_string(),
        }),
        Message::RoutineShown(RoutineShown {
            versions: vec![routine_view()],
            firings: vec![FiringView {
                routine_id: "r".to_string(),
                version: 1,
                scheduled_at_ms: 1_796_025_600_000,
                local_time: "2026-11-30T09:00:00+01:00[Europe/Brussels]".to_string(),
                outcome: "ON_TIME".to_string(),
                reason: None,
                inputs: vec!["notes.md".to_string()],
                task_id: Some("t".to_string()),
                runs: vec!["run".to_string()],
                latest_run_status: Some("SUCCEEDED".to_string()),
                attempts: 1,
                retry_at_ms: None,
                decided_at_ms: 1_796_025_601_000,
                sync_id: None,
            }],
        }),
        Message::ToolDisable(ToolDisable {
            tool_id: "inbox.read".to_string(),
        }),
        Message::ToolDisabled(ToolDisabled {
            tool_id: "inbox.read".to_string(),
        }),
        Message::ToolEnable(ToolEnable {
            tool_id: "inbox.read".to_string(),
            confirmed: Some(serde_json::json!({"change": "tool.enable"})),
        }),
        Message::ToolEnabled(ToolEnabled {
            tool_id: "inbox.read".to_string(),
        }),
        Message::SkillWrite(SkillWrite {
            template: "delego/evidence-report".to_string(),
            name: "supplier-notes".to_string(),
            description: "Reports what suppliers' notes say.".to_string(),
            procedure: "# Supplier notes\n\n1. Search.".to_string(),
            tools: vec!["workspace.search".to_string(), "artifact.write".to_string()],
        }),
        Message::SkillWritten(SkillWritten {
            skill: skill_view(),
        }),
        Message::SkillTrial(SkillTrial {
            digest: "ab".repeat(32),
            goal: "What did the suppliers write?".to_string(),
            data_class: "INTERNAL".to_string(),
            model: Some(SkillTrialModel {
                provider: "local".to_string(),
                model: "small".to_string(),
            }),
            model_script: None,
        }),
        Message::PlanAdd(PlanAdd {
            plan: plan_definition(),
        }),
        Message::PlanAdded(PlanAdded { plan: plan_view() }),
        Message::PlanUpdate(PlanUpdate {
            plan_id: "p".to_string(),
            plan: plan_definition(),
        }),
        Message::PlanUpdated(PlanUpdated { plan: plan_view() }),
        Message::PlanList(PlanList {}),
        Message::PlanListing(PlanListing {
            plans: vec![PlanSummaryView {
                plan_id: "p".to_string(),
                version: 1,
                name: "Read then merge".to_string(),
                steps: 1,
                created_at_ms: 1_796_025_600_000,
            }],
            runs: vec![plan_run_view()],
        }),
        Message::PlanGet(PlanGet {
            plan_id: "p".to_string(),
        }),
        Message::PlanShown(PlanShown {
            versions: vec![plan_view()],
            runs: vec![plan_run_view()],
        }),
        Message::PlanStart(PlanStart {
            plan_id: "p".to_string(),
            version: 1,
            sync_id: Some("y".to_string()),
            confirmed: Some(serde_json::json!({"change": "plan.start"})),
        }),
        Message::PlanStarted(PlanStarted {
            run: plan_run_view(),
        }),
        Message::PlanItemsPreview(delego_protocol::PlanItemsPreview {
            plan_id: "p".to_string(),
            version: 1,
            sync_id: "y".to_string(),
        }),
        Message::PlanItemsPreviewed(delego_protocol::PlanItemsPreviewed {
            sync: delego_protocol::PlanSyncView {
                sync_id: "y".to_string(),
                number: 2,
                source: "Company".to_string(),
                data_class: "INTERNAL".to_string(),
                ended_at_ms: 4,
            },
            steps: vec![delego_protocol::PlanStepItemsView {
                step: "read".to_string(),
                items: vec!["Document `a.md`, version 2, source_id `s`.".to_string()],
            }],
        }),
        Message::PlanStop(PlanStop {
            plan_run_id: "r".to_string(),
        }),
        Message::PlanStopped(PlanStopped {
            run: plan_run_view(),
        }),
        Message::PlanRetry(PlanRetry {
            plan_run_id: "r".to_string(),
            step: "read".to_string(),
        }),
        Message::PlanRetried(PlanRetried {
            run: plan_run_view(),
        }),
        Message::PlanRunGet(PlanRunGet {
            plan_run_id: "r".to_string(),
        }),
        Message::PlanRunShown(PlanRunShown {
            run: plan_run_view(),
        }),
        Message::PlanPropose(PlanPropose {
            run_id: "run".to_string(),
            config: serde_json::json!({"model": {"provider": "local", "model": "m"}}),
        }),
        Message::BackupMake(BackupMake {
            to: Some(r"D:\Backups".to_string()),
        }),
        Message::BackupMade(BackupMade {
            backup: backup_view(),
        }),
        Message::BackupList(BackupList {}),
        Message::BackupListing(BackupListing {
            backups: vec![backup_view()],
            last_failure: Some(BackupFailure {
                at_ms: 2,
                reason: "the disk is full".to_string(),
            }),
        }),
        Message::BackupVerify(BackupVerify {
            backup_id: Some("b".to_string()),
            folder: None,
        }),
        Message::BackupVerified(BackupVerified {
            ok: false,
            problems: vec!["missing: delego.db".to_string()],
            files: 3,
            bytes: 4096,
            backup: Some(backup_view()),
        }),
        Message::ProviderResume(ProviderResume {
            provider_id: "hosted".to_string(),
        }),
        Message::ProviderResumed(ProviderResumed {
            provider_id: "hosted".to_string(),
            requeued_runs: vec!["run".to_string()],
        }),
        Message::CredentialList(CredentialList {}),
        Message::CredentialListing(CredentialListing {
            credentials: vec![CredentialView {
                kind: "PROVIDER".to_string(),
                id: "hosted".to_string(),
                name: "hosted".to_string(),
                credential_ref: "delego/provider/hosted".to_string(),
                status: "MISSING".to_string(),
            }],
        }),
        Message::UpdateCheck(UpdateCheck {
            path: r"C:\Downloads\Delego_0.7.1.delego-package".to_string(),
        }),
        Message::UpdateChecked(update_checked()),
        Message::UpdateInstall(UpdateInstall {
            update_id: "u1".to_string(),
            version: "0.7.1".to_string(),
            installer_bytes: 4096,
            installer_sha256: "ab".repeat(32),
            confirmed: Some(serde_json::json!({"change": "update.install"})),
        }),
        Message::UpdateReady(UpdateReady {
            update_id: "u1".to_string(),
            version: "0.7.1".to_string(),
            from_version: "0.7.0".to_string(),
            installer: "Delego_0.7.1_setup.exe".to_string(),
            installer_bytes: 4096,
            installer_sha256: "ab".repeat(32),
            backup_id: "b1".to_string(),
        }),
        Message::UpdateGet(UpdateGet {}),
        Message::UpdateState(UpdateState {
            running_version: "0.7.0".to_string(),
            trusted_key: "RELEASE".to_string(),
            checked: Some(update_checked()),
            last: Some(UpdateOutcome {
                update_id: "u0".to_string(),
                from_version: "0.6.9".to_string(),
                to_version: "0.7.0".to_string(),
                outcome: "INSTALLED".to_string(),
                at_ms: 1,
                backup_id: Some("b0".to_string()),
                reason: None,
            }),
        }),
        Message::RetentionGet(RetentionGet {}),
        Message::RetentionSet(RetentionSet {
            run_content: "DAYS_30".to_string(),
        }),
        Message::RetentionState(RetentionState {
            run_content: "DAYS_90".to_string(),
            choices: vec![
                "DAYS_30".to_string(),
                "DAYS_90".to_string(),
                "DAYS_365".to_string(),
                "NEVER".to_string(),
            ],
            logs_days: 30,
            last_sweep: Some(RetentionSweep {
                at_ms: 5,
                run_content: "DAYS_90".to_string(),
                runs: 2,
                payloads: 9,
                plan_runs: 1,
                notes: 3,
                logs: 4,
                failed: 1,
            }),
        }),
        Message::RunExport(RunExport {
            run_id: "r".to_string(),
            to: r"C:\Proofs".to_string(),
        }),
        Message::RunExported(RunExported {
            bundle_id: "b".to_string(),
            run_id: "r".to_string(),
            folder: "delego-proof-20261209T120000Z-r".to_string(),
            data_class: "INTERNAL".to_string(),
            exported_at_ms: 9,
            streams: vec![BundleStreamView {
                stream: "RUN".to_string(),
                stream_id: "r".to_string(),
                events: 7,
                head_seq: 7,
                head_hash: "cd".repeat(32),
                payloads: 5,
                payloads_deleted: 1,
                payloads_left_out: 0,
            }],
            artifacts: 1,
        }),
        Message::DiagnosticsGet(DiagnosticsGet {}),
        Message::DiagnosticsState(DiagnosticsState {
            at_ms: 12,
            core: CoreRunning {
                version: "0.7.0".to_string(),
                started_at_ms: 1,
            },
            worker: WorkerRunning {
                connected: true,
                since_ms: Some(2),
                version: Some("0.7.0".to_string()),
                starts: 1,
            },
            database: DatabaseState {
                schema_version: Some(34),
                bytes: 4096,
                wal_bytes: 0,
                last_check: Some(DatabaseChecked {
                    at_ms: 11,
                    ok: false,
                    problems: vec!["row 1 missing from index backups_by_time".to_string()],
                }),
            },
            content_store: ContentStoreState {
                checked_at_ms: 1,
                damaged: vec![DamagedFile {
                    kind: "sources".to_string(),
                    sha256_start: "ab".repeat(6),
                }],
            },
            backups: Some(BackupsState {
                count: 2,
                newest_at_ms: Some(3),
                newest_kind: Some("DAILY".to_string()),
                newest_verified: Some(true),
                last_failure_at_ms: None,
            }),
            retention: Some(RetentionNow {
                run_content: "DAYS_90".to_string(),
                last_sweep: None,
            }),
            logs: LogsState {
                files: 3,
                bytes: 900,
                since_ms: 0,
                errors: vec![ErrorKind {
                    role: "worker".to_string(),
                    level: "WARN".to_string(),
                    source: "delego".to_string(),
                    message: Some("run not driven".to_string()),
                    count: 2,
                    last_at_ms: 10,
                }],
                whole: true,
            },
        }),
        Message::DatabaseCheck(DatabaseCheck {}),
        Message::DatabaseChecked(DatabaseChecked {
            at_ms: 11,
            ok: false,
            problems: vec!["row 1 missing from index backups_by_time".to_string()],
        }),
        Message::RelationsNeighbourhood(RelationsNeighbourhood {
            kind: "RUN".to_string(),
            id: "r".to_string(),
        }),
        Message::RelationsListing(RelationsListing {
            start: RelatedItemView {
                kind: "RUN".to_string(),
                id: "r".to_string(),
                name: Some("Summarise Q3".to_string()),
                version: None,
                data_class: Some("INTERNAL".to_string()),
                status: Some("SUCCEEDED".to_string()),
                by_agent: false,
                from_inbox: false,
                synced_from: None,
                read_from: None,
            },
            related: vec![RelatedView {
                relation: "RETRIEVED".to_string(),
                from: RelatedItemView {
                    kind: "RUN".to_string(),
                    id: "r".to_string(),
                    name: None,
                    version: None,
                    data_class: Some("INTERNAL".to_string()),
                    status: None,
                    by_agent: true,
                    from_inbox: false,
                    synced_from: None,
                    read_from: None,
                },
                to: RelatedItemView {
                    kind: "DOCUMENT".to_string(),
                    id: "s".to_string(),
                    name: Some("q3.md".to_string()),
                    version: Some("1".to_string()),
                    data_class: Some("INTERNAL".to_string()),
                    status: None,
                    by_agent: false,
                    from_inbox: false,
                    synced_from: Some(synced_from()),
                    read_from: Some(read_from()),
                },
                via: None,
                step: 2,
                through: None,
                at_ms: 3,
            }],
            more: true,
        }),
        Message::KnowledgeEntityList(KnowledgeEntityList {
            kind: Some("SERVER".to_string()),
            offset: 500,
        }),
        Message::KnowledgeEntityListing(KnowledgeEntityListing {
            entities: vec![entity_view()],
            more: false,
        }),
        Message::KnowledgeEntityShow(KnowledgeEntityShow {
            entity_id: "e".to_string(),
        }),
        Message::KnowledgeEntityShown(KnowledgeEntityShown {
            entity: entity_view(),
            relations: vec![relation_view()],
            more: false,
            entities: vec![entity_brief()],
            documents: vec![document_view()],
        }),
        Message::KnowledgeRelationList(KnowledgeRelationList {
            entity_id: Some("e".to_string()),
        }),
        Message::KnowledgeRelationListing(KnowledgeRelationListing {
            relations: vec![relation_view()],
            more: true,
        }),
        Message::KnowledgeRelationShow(KnowledgeRelationShow {
            relation_id: "r".to_string(),
        }),
        Message::KnowledgeRelationShown(KnowledgeRelationShown {
            versions: vec![relation_view()],
        }),
        Message::KnowledgeSchemaList(KnowledgeSchemaList {}),
        Message::KnowledgeSchemaListing(KnowledgeSchemaListing {
            schemas: vec![KnowledgeSchemaView {
                digest: "ab".repeat(32),
                name: "it-dependency-map".to_string(),
                version: 1,
                enabled: true,
                added_at_ms: 1,
                enabled_by: Some("silviu".to_string()),
                enabled_at_ms: Some(2),
                relation_kinds: vec![KnowledgeRelationKindView {
                    kind: "SUPPLIED_BY".to_string(),
                    ends: vec![KnowledgeKindPairView {
                        from: "SERVER".to_string(),
                        to: "SUPPLIER".to_string(),
                    }],
                    says: "the supplier provides or hosts it".to_string(),
                }],
            }],
        }),
        Message::KnowledgeSchemaAdd(KnowledgeSchemaAdd {
            path: "C:\\schemas\\it.json".to_string(),
        }),
        Message::KnowledgeSchemaAdded(KnowledgeSchemaAdded {
            schema: KnowledgeSchemaView {
                digest: "ab".repeat(32),
                name: "it-dependency-map".to_string(),
                version: 1,
                enabled: false,
                added_at_ms: 1,
                enabled_by: None,
                enabled_at_ms: None,
                relation_kinds: Vec::new(),
            },
        }),
        Message::KnowledgeSchemaEnable(KnowledgeSchemaEnable {
            digest: "ab".repeat(32),
        }),
        Message::KnowledgeImportPreview(KnowledgeImportPreview {
            source_id: "s".to_string(),
            maps: vec![import_map()],
        }),
        Message::KnowledgeImportPreviewed(KnowledgeImportPreviewed {
            plan: import_plan(),
        }),
        Message::KnowledgeImport(KnowledgeImport {
            source_id: "s".to_string(),
            maps: vec![import_map()],
            confirmed: Some(serde_json::json!({"change": "knowledge.import"})),
        }),
        Message::KnowledgeImported(KnowledgeImported {
            plan: import_plan(),
        }),
        Message::KnowledgeReview(KnowledgeReview {}),
        Message::KnowledgeReviewListing(KnowledgeReviewListing {
            proposals: vec![relation_view()],
            proposals_more: false,
            to_look_at: vec![relation_view()],
            to_look_at_more: true,
            merges: vec![KnowledgeMergeProposalView {
                merge_proposal_id: "m".to_string(),
                one: "e1".to_string(),
                other: "e2".to_string(),
                data_class: "INTERNAL".to_string(),
                sources: vec![KnowledgeSourceView {
                    source_id: "s".to_string(),
                    row: None,
                    passage: Some(2),
                }],
                proposed_by_run: "r".to_string(),
                tainted: true,
                status: "PROPOSED".to_string(),
                already_one: false,
                created_at_ms: 1,
            }],
            merges_more: false,
            entities: vec![entity_brief()],
            documents: vec![document_view()],
            imports: vec![delego_protocol::KnowledgeImportWaitingView {
                source_id: "s3".to_string(),
                name: "servers.csv".to_string(),
                version: 3,
                data_class: "INTERNAL".to_string(),
                from_inbox: false,
                synced_from: Some(delego_protocol::SyncedFromView {
                    source: "halvren-docs".to_string(),
                    path: "inventories/servers.csv".to_string(),
                }),
                imported_source_id: "s2".to_string(),
                imported_version: 2,
                maps: vec![KnowledgeImportMap {
                    from: KnowledgeImportEnd {
                        column: "server".to_string(),
                        kind: "SERVER".to_string(),
                    },
                    to: KnowledgeImportEnd {
                        column: "supplier".to_string(),
                        kind: "SUPPLIER".to_string(),
                    },
                    relation: "SUPPLIED_BY".to_string(),
                }],
            }],
            imports_more: true,
            no_relations: vec![no_relations_view()],
            no_relations_more: true,
        }),
        Message::KnowledgeDecisionPreview(KnowledgeDecisionPreview {
            action: "CORRECT".to_string(),
            relation_version_ids: vec!["v".to_string()],
            newer_versions: vec!["s2".to_string()],
            removals: vec!["r1".to_string()],
            kind: Some("RUNS_ON".to_string()),
            from: Some("e1".to_string()),
            to: Some("e2".to_string()),
            kept: None,
            merged: None,
            merge_proposal_id: None,
        }),
        Message::KnowledgeDecisionPreviewed(KnowledgeDecisionPreviewed {
            decision: KnowledgeDecisionView {
                action: "CONFIRM".to_string(),
                count: 2,
                documents: vec![document_view()],
                new_entities: vec![entity_brief()],
                lines: vec![KnowledgeImportLineView {
                    kind: "RUNS_ON".to_string(),
                    from: "FreightDesk".to_string(),
                    to: "HFX-APP01".to_string(),
                }],
                corrected: None,
                kept: None,
                merged: Some(entity_brief()),
                tainted: 1,
                data_class: "INTERNAL".to_string(),
                newer: vec![document_view()],
                removed: vec![delego_protocol::KnowledgeRemovedView {
                    removal_id: "r1".to_string(),
                    reason: "GONE".to_string(),
                    document: document_view(),
                }],
                digest: "ab".repeat(32),
            },
        }),
        Message::KnowledgeConfirm(KnowledgeConfirm {
            relation_version_ids: vec!["v1".to_string(), "v2".to_string()],
            newer_versions: vec!["s2".to_string()],
            removals: Vec::new(),
            confirmed: Some(serde_json::json!({"change": "knowledge.confirm"})),
        }),
        Message::KnowledgeLook(KnowledgeLook {
            relation_version_ids: vec!["v1".to_string()],
            newer_versions: vec!["d2".to_string()],
            removals: vec!["r1".to_string()],
            confirmed: None,
        }),
        Message::KnowledgeCorrect(KnowledgeCorrect {
            relation_version_id: "v".to_string(),
            kind: "RUNS_ON".to_string(),
            from: "e1".to_string(),
            to: "e2".to_string(),
            newer_versions: Vec::new(),
            removals: vec!["r1".to_string()],
            confirmed: None,
        }),
        Message::KnowledgeReject(KnowledgeReject {
            relation_version_id: "v".to_string(),
        }),
        Message::KnowledgeDecided(KnowledgeDecided {
            relations: vec![relation_view()],
        }),
        Message::KnowledgeMerge(KnowledgeMerge {
            kept: "e1".to_string(),
            merged: "e2".to_string(),
            merge_proposal_id: Some("m".to_string()),
            confirmed: None,
        }),
        Message::KnowledgeMergeUndo(KnowledgeMergeUndo {
            merged: "e2".to_string(),
        }),
        Message::KnowledgeMerged(KnowledgeMerged {
            merge_id: "g".to_string(),
            kept: "e1".to_string(),
            merged: "e2".to_string(),
            undone: true,
        }),
        Message::KnowledgeMergeReject(KnowledgeMergeReject {
            merge_proposal_id: "m".to_string(),
        }),
        Message::KnowledgeMergeProposalRejected(KnowledgeMergeProposalRejected {
            merge_proposal_id: "m".to_string(),
        }),
        Message::KnowledgeRelated(KnowledgeRelated {
            source_id: Some("s".to_string()),
            run_id: None,
        }),
        Message::KnowledgeRelatedListing(KnowledgeRelatedListing {
            relations: vec![relation_view()],
            more: true,
            entities: vec![entity_brief()],
            documents: vec![document_view()],
            no_relations: vec![no_relations_view()],
            no_relations_more: true,
        }),
        Message::SourceAdd(SourceAdd {
            name: "Company".to_string(),
            account_id: "a".to_string(),
            branch: "main".to_string(),
            folder: "docs".to_string(),
            data_class: "INTERNAL".to_string(),
            confirmed: None,
        }),
        Message::SourceAdded(Box::new(SourceAdded {
            source: source_view(),
            sync: Some(sync_view()),
            not_started: None,
        })),
        Message::SourceList(SourceList {}),
        Message::SourceListing(SourceListing {
            sources: vec![source_view()],
        }),
        Message::SourceGet(SourceGet {
            sync_source_id: "s".to_string(),
        }),
        Message::SourceShown(Box::new(SourceShown {
            source: source_view(),
            syncs: vec![sync_view()],
            changes: vec![SyncChangeView {
                path: "policy.md".to_string(),
                change: "REMOVED".to_string(),
                source_id: "v".to_string(),
                version: 2,
                removal_id: Some("r".to_string()),
                reason: Some("NOT_READ".to_string()),
                refusal: Some("it needs a password".to_string()),
            }],
            same_content: vec![SameContentView {
                removed: "old.md".to_string(),
                new: "new.md".to_string(),
            }],
            documents: 3,
            removed_documents: 1,
        })),
        Message::SourceSync(SourceSync {
            sync_source_id: "s".to_string(),
        }),
        Message::SourceSyncStarted(SourceSyncStarted { sync: sync_view() }),
        Message::SourceRemove(SourceRemove {
            sync_source_id: "s".to_string(),
        }),
        Message::SourceRemoved(SourceRemoved {
            source: source_view(),
            documents: 3,
        }),
    ];
    let kinds: Vec<&str> = messages.iter().map(Message::kind).collect();
    assert_eq!(kinds, Message::KINDS);
    for message in messages {
        let envelope = Envelope {
            id: ID,
            corr: CORR,
            message,
        };
        let frame = encode_frame(&envelope).expect("encodes");
        let (decoded, used) = decode_frame(&frame).expect("decodes");
        assert_eq!(decoded, envelope);
        assert_eq!(used, frame.len());
        assert_eq!(
            read_frame(&mut Cursor::new(&frame)).expect("reads"),
            envelope
        );
    }
}

/// M9 T9.7: a routine that syncs a source, and a firing that began its sync, round-trip with
/// the agent's fields empty.
#[test]
fn a_routine_that_syncs_a_source_round_trips() {
    let messages = vec![
        Message::RoutineAdd(RoutineAdd {
            routine: RoutineDefinition {
                name: "Company documents each morning".to_string(),
                agent_id: String::new(),
                goal: String::new(),
                config: serde_json::Value::Null,
                acceptance: serde_json::Value::Null,
                trigger: serde_json::json!({"every": "day", "at": "07:00"}),
                time_zone: "Europe/Brussels".to_string(),
                missed: None,
                retries: 0,
                inbox: None,
                sync_source_id: Some("01a3c0de-5a5a-7b7b-8c8c-9d9d0e0e1f1f".to_string()),
            },
        }),
        Message::RoutineShown(RoutineShown {
            versions: vec![RoutineView {
                agent_id: String::new(),
                agent_version: 0,
                goal: String::new(),
                config: serde_json::Value::Null,
                acceptance: serde_json::Value::Null,
                tools: Vec::new(),
                sync_source_id: Some("01a3c0de-5a5a-7b7b-8c8c-9d9d0e0e1f1f".to_string()),
                ..routine_view()
            }],
            firings: vec![FiringView {
                routine_id: "r".to_string(),
                version: 1,
                scheduled_at_ms: 1_796_025_600_000,
                local_time: "2026-11-30T09:00:00+01:00[Europe/Brussels]".to_string(),
                outcome: "ON_TIME".to_string(),
                reason: None,
                inputs: Vec::new(),
                task_id: None,
                runs: Vec::new(),
                latest_run_status: None,
                attempts: 0,
                retry_at_ms: None,
                decided_at_ms: 1_796_025_601_000,
                sync_id: Some("01a3c0de-6b6b-7c7c-8d8d-9e9e0f0f1a1a".to_string()),
            }],
        }),
    ];
    for message in messages {
        let envelope = Envelope {
            id: ID,
            corr: CORR,
            message,
        };
        let frame = encode_frame(&envelope).expect("encodes");
        let (decoded, used) = decode_frame(&frame).expect("decodes");
        assert_eq!(decoded, envelope);
        assert_eq!(used, frame.len());
    }
}

#[test]
fn encoded_frame_has_little_endian_length_and_the_documented_envelope() {
    let frame = encode_frame(&health_get()).expect("encodes");
    let len = u32::from_le_bytes(frame[..4].try_into().expect("4 bytes")) as usize;
    assert_eq!(len, frame.len() - HEADER_BYTES);
    let value: serde_json::Value = serde_json::from_slice(&frame[4..]).expect("JSON");
    assert_eq!(
        value,
        serde_json::from_str::<serde_json::Value>(GOOD).expect("JSON")
    );
}

#[test]
fn empty_frame_is_rejected() {
    assert!(matches!(
        payload_len([0; 4]),
        Err(ProtocolError::EmptyFrame)
    ));
    assert!(matches!(
        decode_frame(&[0, 0, 0, 0]),
        Err(ProtocolError::EmptyFrame)
    ));
    assert!(matches!(
        read_frame(&mut Cursor::new([0u8, 0, 0, 0])),
        Err(ProtocolError::EmptyFrame)
    ));
}

#[test]
fn payload_of_exactly_the_limit_is_accepted() {
    let mut body = payload(GOOD);
    body.resize(MAX_PAYLOAD_BYTES, b' '); // JSON allows trailing whitespace
    assert_eq!(body.len(), MAX_PAYLOAD_BYTES);
    let frame = frame_of(&body);
    assert_eq!(
        payload_len(frame[..4].try_into().expect("4 bytes")).expect("ok"),
        MAX_PAYLOAD_BYTES
    );
    assert_eq!(
        read_frame(&mut Cursor::new(&frame)).expect("accepted"),
        health_get()
    );
}

#[test]
fn payload_over_the_limit_is_rejected_from_the_prefix_alone() {
    let header = ((MAX_PAYLOAD_BYTES + 1) as u32).to_le_bytes();
    assert!(matches!(
        payload_len(header),
        Err(ProtocolError::FrameTooLarge { len }) if len == MAX_PAYLOAD_BYTES + 1
    ));
    let huge = u32::MAX.to_le_bytes();
    assert!(matches!(
        payload_len(huge),
        Err(ProtocolError::FrameTooLarge { .. })
    ));
    // The reader may hand out the 4 prefix bytes and nothing more.
    let stream = [header.as_slice(), &[b' '; 64]].concat();
    let mut reader = Budgeted {
        inner: &stream,
        allowed: HEADER_BYTES,
    };
    assert!(matches!(
        read_frame(&mut reader),
        Err(ProtocolError::FrameTooLarge { .. })
    ));
}

#[test]
fn encoding_refuses_a_message_over_the_limit() {
    let envelope = Envelope {
        id: ID,
        corr: ID,
        message: Message::HealthStatus(HealthStatus {
            version: "x".repeat(MAX_PAYLOAD_BYTES),
        }),
    };
    assert!(matches!(
        encode_frame(&envelope),
        Err(ProtocolError::FrameTooLarge { .. })
    ));
}

#[test]
fn truncated_frames_are_rejected() {
    let frame = encode_frame(&health_get()).expect("encodes");
    for cut in [1, 2, 3, 4, 5, frame.len() - 1] {
        assert!(
            matches!(decode_frame(&frame[..cut]), Err(ProtocolError::Truncated)),
            "cut at {cut}"
        );
        assert!(
            matches!(
                read_frame(&mut Cursor::new(&frame[..cut])),
                Err(ProtocolError::Truncated)
            ),
            "cut at {cut}"
        );
    }
    assert!(matches!(
        read_frame(&mut Cursor::new(Vec::<u8>::new())),
        Err(ProtocolError::Closed)
    ));
}

#[test]
fn invalid_utf8_is_rejected() {
    let mut bytes = payload(GOOD);
    bytes[30] = 0xff;
    assert!(matches!(
        decode_payload(&bytes),
        Err(ProtocolError::InvalidUtf8)
    ));
    assert!(matches!(
        decode_frame(&frame_of(&[0xc3, 0x28])),
        Err(ProtocolError::InvalidUtf8)
    ));
}

#[test]
fn invalid_json_is_rejected() {
    for text in ["{", "nope", "{\"v\":1,}", "[1,2"] {
        assert!(
            matches!(
                decode_payload(text.as_bytes()),
                Err(ProtocolError::InvalidJson(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn unknown_version_is_rejected_before_anything_else() {
    // Version 2 may have another shape; the envelope fields are not even looked at.
    let text = r#"{"v":2,"anything":"else"}"#;
    assert!(matches!(
        decode_payload(text.as_bytes()),
        Err(ProtocolError::UnsupportedVersion { v: 2 })
    ));
    let zero = GOOD.replace(r#""v":1"#, r#""v":0"#);
    assert!(matches!(
        decode_payload(zero.as_bytes()),
        Err(ProtocolError::UnsupportedVersion { v: 0 })
    ));
    for bad in [r#""v":"1""#, r#""v":-1"#, r#""v":1.5"#] {
        let text = GOOD.replace(r#""v":1"#, bad);
        assert!(
            matches!(
                decode_payload(text.as_bytes()),
                Err(ProtocolError::InvalidEnvelope(_))
            ),
            "{bad}"
        );
    }
    let missing = r#"{"id":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001"}"#;
    assert!(matches!(
        decode_payload(missing.as_bytes()),
        Err(ProtocolError::InvalidEnvelope(_))
    ));
}

#[test]
fn unknown_kind_is_rejected() {
    let text = GOOD.replace("health.get", "approval.forge");
    match decode_payload(text.as_bytes()) {
        Err(ProtocolError::UnknownKind { kind }) => assert_eq!(kind, "approval.forge"),
        other => panic!("expected UnknownKind, got {other:?}"),
    }
}

#[test]
fn envelope_with_extra_missing_or_mistyped_fields_is_rejected() {
    let cases = [
        GOOD.replace(r#""body":{}"#, r#""body":{},"extra":true"#),
        GOOD.replace(r#","corr":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001""#, ""),
        GOOD.replace(
            r#""id":"0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001""#,
            r#""id":"not-a-uuid""#,
        ),
        GOOD.replace(r#""kind":"health.get""#, r#""kind":7"#),
    ];
    for text in cases {
        assert!(
            matches!(
                decode_payload(text.as_bytes()),
                Err(ProtocolError::InvalidEnvelope(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn body_with_unknown_or_missing_fields_is_rejected() {
    let extra = GOOD.replace(r#""body":{}"#, r#""body":{"admin":true}"#);
    assert!(matches!(
        decode_payload(extra.as_bytes()),
        Err(ProtocolError::InvalidBody {
            kind: "health.get",
            ..
        })
    ));
    let status = GOOD
        .replace("health.get", "health.status")
        .replace(r#""body":{}"#, r#""body":{"version":1}"#);
    assert!(matches!(
        decode_payload(status.as_bytes()),
        Err(ProtocolError::InvalidBody {
            kind: "health.status",
            ..
        })
    ));
}

#[test]
fn every_rejection_maps_to_a_typed_error_body() {
    let cases: Vec<(ProtocolError, ErrorCode)> = vec![
        (ProtocolError::EmptyFrame, ErrorCode::EmptyFrame),
        (
            ProtocolError::FrameTooLarge { len: 9 },
            ErrorCode::FrameTooLarge,
        ),
        (ProtocolError::Truncated, ErrorCode::Truncated),
        (ProtocolError::InvalidUtf8, ErrorCode::InvalidUtf8),
        (
            ProtocolError::InvalidJson("x".into()),
            ErrorCode::InvalidJson,
        ),
        (
            ProtocolError::InvalidEnvelope("x".into()),
            ErrorCode::InvalidEnvelope,
        ),
        (
            ProtocolError::UnsupportedVersion { v: 9 },
            ErrorCode::UnsupportedVersion,
        ),
        (
            ProtocolError::UnknownKind { kind: "x".into() },
            ErrorCode::UnknownKind,
        ),
        (
            ProtocolError::InvalidBody {
                kind: "error",
                reason: "x".into(),
            },
            ErrorCode::InvalidBody,
        ),
        (ProtocolError::Encode("x".into()), ErrorCode::Internal),
    ];
    for (error, code) in cases {
        let body = error.to_error_body().expect("answerable");
        assert_eq!(body.code, code);
        assert_eq!(body.message, error.to_string());
    }
    assert!(ProtocolError::Closed.to_error_body().is_none());
}

#[test]
fn echoed_client_input_is_truncated() {
    let kind = "k".repeat(10_000);
    let message = ProtocolError::UnknownKind { kind }.to_string();
    assert!(message.len() < 200, "{} bytes", message.len());
}

proptest! {
    /// A cheap fuzz run in CI: arbitrary bytes never panic the decoder.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = decode_frame(&bytes);
        let _ = read_frame(&mut Cursor::new(&bytes));
    }

    /// Arbitrary bytes after a valid prefix never panic either.
    #[test]
    fn arbitrary_payloads_never_panic(bytes in prop::collection::vec(any::<u8>(), 1..512)) {
        let _ = decode_frame(&frame_of(&bytes));
    }

    /// Any status text survives a round trip.
    #[test]
    fn health_status_round_trips(version in any::<String>()) {
        let envelope = Envelope { id: ID, corr: CORR, message: Message::HealthStatus(HealthStatus { version }) };
        let frame = encode_frame(&envelope).expect("encodes");
        prop_assert_eq!(decode_frame(&frame).expect("decodes").0, envelope);
    }
}

fn skill_view() -> SkillView {
    SkillView {
        digest: "ab".repeat(32),
        name: "evidence-report".to_string(),
        trust: "FIRST_PARTY".to_string(),
        status: "ENABLED".to_string(),
        skill_id: Some("delego/evidence-report".to_string()),
        version: Some("1.0.0".to_string()),
        problems: Vec::new(),
        description: Some("Writes an evidence report.".to_string()),
        tools: vec!["workspace.search".to_string()],
        requires: vec!["tool_calling".to_string()],
        limits: serde_json::json!({"model_calls": 16}),
        written: false,
        trial_run: None,
    }
}

/// A memory item as Core lists it (M5 T5.7).
fn plan_definition() -> PlanDefinition {
    PlanDefinition {
        name: "Read then merge".to_string(),
        steps: vec![PlanStepDefinition {
            key: "read".to_string(),
            agent_id: "delego/investigator".to_string(),
            goal: "What changed?".to_string(),
            config: serde_json::json!({"data_class": "INTERNAL"}),
            acceptance: serde_json::json!({}),
            waits_for: vec![],
            inputs: vec![],
            outputs: vec!["notes/read-{n}.md".to_string()],
            coordinates: vec![],
            fan_out: Some(PlanFanOut {
                items: vec!["The March notes".to_string(), "The April notes".to_string()],
                max_items: 3,
                from_sync: false,
            }),
        }],
        limits: PlanLimitsView {
            model_calls: 20,
            total_tokens: 400_000,
            rework_rounds: 1,
            deadline_ms: 3_600_000,
        },
    }
}

fn plan_view() -> PlanView {
    PlanView {
        plan_id: "p".to_string(),
        version: 1,
        name: "Read then merge".to_string(),
        steps: vec![PlanStepView {
            key: "merge".to_string(),
            agent_id: "delego/investigator".to_string(),
            agent_version: 1,
            goal: "Merge.".to_string(),
            config: serde_json::json!({"data_class": "INTERNAL"}),
            acceptance: serde_json::json!({}),
            waits_for: vec!["read".to_string()],
            inputs: vec![PlanInput {
                step: "read".to_string(),
                path: "notes/read.md".to_string(),
            }],
            outputs: vec!["notes/merged.md".to_string()],
            coordinates: vec!["read".to_string()],
            tools: vec![PlanToolView {
                tool_id: "mcp.docs.search".to_string(),
                version: "ab".repeat(32),
                class: "R1".to_string(),
                egress: true,
                destination: Some("https://docs.example.test/mcp".to_string()),
            }],
            fan_out: None,
            // T7.2's independent review (finding 2): whose words its task and name are.
            goal_by: Some(PlanOriginView {
                by: "PLANNER".to_string(),
                run_id: "planner-run".to_string(),
                plan_run_id: None,
                step: None,
            }),
            items_by: None,
        }],
        limits: plan_definition().limits,
        created_at_ms: 1_796_025_600_000,
        origin: Some(PlanOriginView {
            by: "COORDINATOR".to_string(),
            run_id: "run".to_string(),
            plan_run_id: Some("r".to_string()),
            step: Some("check".to_string()),
        }),
        name_by: Some(PlanOriginView {
            by: "COORDINATOR".to_string(),
            run_id: "run".to_string(),
            plan_run_id: Some("r".to_string()),
            step: Some("check".to_string()),
        }),
    }
}

fn backup_view() -> BackupView {
    BackupView {
        backup_id: "b".to_string(),
        kind: "REQUESTED".to_string(),
        in_data_folder: true,
        folder: r"C:\Data\backups\delego-backup-20261207T100000Z-requested-0a1b2c3d".to_string(),
        made_at_ms: 1,
        files: 3,
        bytes: 4096,
        checked_at_ms: Some(1),
        problems: Some(Vec::new()),
    }
}

fn plan_run_view() -> PlanRunView {
    PlanRunView {
        plan_run_id: "r".to_string(),
        plan_id: "p".to_string(),
        version: 1,
        status: "RUNNING".to_string(),
        status_reason: None,
        approved_by: "desktop (native confirmation)".to_string(),
        started_at_ms: 1_796_025_600_000,
        deadline_at_ms: 1_796_029_200_000,
        ended_at_ms: None,
        steps: vec![PlanRunStepView {
            key: "read".to_string(),
            status: "SUCCEEDED".to_string(),
            reason: None,
            task_id: Some("t".to_string()),
            acts_outside: false,
            outputs: vec![PlanOutputView {
                path: "notes/read.md".to_string(),
                artifact_id: "a".to_string(),
                version: 1,
                sha256: "ab".repeat(32),
                data_class: "INTERNAL".to_string(),
            }],
            runs: vec!["run".to_string()],
            latest_run_status: Some("SUCCEEDED".to_string()),
            items: vec![PlanItemView {
                item: 1,
                text: "The March notes".to_string(),
                added_by: "plan".to_string(),
                status: "SUCCEEDED".to_string(),
                reason: None,
                task_id: Some("t".to_string()),
                outputs: Vec::new(),
                runs: vec!["run".to_string()],
                latest_run_status: Some("SUCCEEDED".to_string()),
            }],
        }],
        notes: vec![PlanNoteView {
            seq: 1,
            step: "read".to_string(),
            run_id: "run".to_string(),
            kind: "OBSERVATION".to_string(),
            text: "The notes disagree on Q3.".to_string(),
            passage: Some(serde_json::json!({"source_id": "s", "passage": 2})),
            data_class: "INTERNAL".to_string(),
            created_at_ms: 1_796_025_600_000,
        }],
        issues: vec![PlanIssueView {
            id: "read.2-1-1".to_string(),
            step: "read".to_string(),
            item: Some(2),
            round: 1,
            text: "Cite the passage.".to_string(),
            resolved: false,
            data_class: "INTERNAL".to_string(),
        }],
        moves: vec![PlanMoveView {
            seq: 1,
            by_step: "check".to_string(),
            kind: "REWORK".to_string(),
            target: Some("read".to_string()),
            detail: serde_json::json!({"issues": ["read-1-1"]}),
        }],
        proposals: vec![PlanProposalView {
            seq: 1,
            by_step: "check".to_string(),
            run_id: "run".to_string(),
            status: "SAVED".to_string(),
            version: Some(2),
            reason: None,
        }],
        notes_deleted: Some(ContentDeletedView {
            deleted_at_ms: 9,
            rule_days: 90,
        }),
    }
}

fn routine_definition() -> RoutineDefinition {
    RoutineDefinition {
        name: "Monday inbox".to_string(),
        agent_id: "delego/investigator".to_string(),
        goal: "What came into the inbox last week?".to_string(),
        config: serde_json::json!({"data_class": "INTERNAL"}),
        acceptance: serde_json::Value::Null,
        trigger: serde_json::json!({"every": "week", "on": "monday", "at": "09:00"}),
        time_zone: "Europe/Brussels".to_string(),
        missed: Some("LATEST_ONCE".to_string()),
        retries: 1,
        inbox: Some("NEW".to_string()),
        sync_source_id: None,
    }
}

fn routine_view() -> RoutineView {
    RoutineView {
        tools: vec![PlanToolView {
            tool_id: "workspace.search".to_string(),
            version: "1".to_string(),
            class: "R1".to_string(),
            egress: false,
            destination: None,
        }],
        routine_id: "r".to_string(),
        version: 1,
        name: "Monday inbox".to_string(),
        agent_id: "delego/investigator".to_string(),
        agent_version: 1,
        goal: "What came into the inbox last week?".to_string(),
        config: serde_json::json!({"data_class": "INTERNAL"}),
        acceptance: serde_json::json!({}),
        trigger: serde_json::json!({"every": "week", "on": "monday", "at": "09:00"}),
        time_zone: "Europe/Brussels".to_string(),
        overlap: "SKIP".to_string(),
        missed: "SKIP".to_string(),
        retries: 0,
        inbox: None,
        status: "ENABLED".to_string(),
        status_reason: None,
        enabled_by: Some("desktop".to_string()),
        enabled_at_ms: Some(1),
        next_firing_ms: Some(1_796_025_600_000),
        next_firing_local: Some("2026-11-30T09:00:00+01:00[Europe/Brussels]".to_string()),
        created_at_ms: 1,
        sync_source_id: None,
    }
}

fn memory_item() -> MemoryItemView {
    MemoryItemView {
        memory_item_id: "m".to_string(),
        memory_id: "m".to_string(),
        version: 1,
        statement: "Revenue grew 12% in Q3.".to_string(),
        sources: serde_json::json!([{"source_id": "s", "passage": 1}]),
        data_class: "INTERNAL".to_string(),
        proposed_by_run: Some("r".to_string()),
        tainted: true,
        status: "KEPT".to_string(),
        decided_by: Some("ctl".to_string()),
        decided_at_ms: Some(2),
        expires_at_ms: None,
        supersedes: None,
        created_at_ms: 1,
        note: Some(delego_protocol::MemoryNoteView {
            plan_run_id: "p".to_string(),
            seq: 2,
            step: "read".to_string(),
            source_deleted: true,
        }),
        newer_versions: vec!["s2".to_string()],
        removals: vec![removal_view()],
    }
}

fn removal_view() -> delego_protocol::DocumentRemovalView {
    delego_protocol::DocumentRemovalView {
        removal_id: "r1".to_string(),
        source_id: "s3".to_string(),
        reason: "GONE".to_string(),
        removed_at_ms: 4,
    }
}

fn entity_view() -> KnowledgeEntityView {
    KnowledgeEntityView {
        entity_id: "e".to_string(),
        kind: "K".to_string(),
        names: vec![KnowledgeNameView {
            name: "HFX-APP01".to_string(),
            data_class: "INTERNAL".to_string(),
            statements: vec![KnowledgeNameStatementView {
                name_statement_id: "n".to_string(),
                entity_id: "e".to_string(),
                tier: "SOURCE".to_string(),
                data_class: "INTERNAL".to_string(),
                source: KnowledgeSourceView {
                    source_id: "s".to_string(),
                    row: Some(2),
                    passage: None,
                },
                proposed_by_run: None,
                tainted: false,
                created_at_ms: 1,
            }],
        }],
        merged: vec!["m".to_string()],
        schema_digest: "ab".repeat(32),
        created_at_ms: 1,
    }
}

fn relation_view() -> KnowledgeRelationView {
    KnowledgeRelationView {
        relation_version_id: "v".to_string(),
        relation_id: "r".to_string(),
        version: 2,
        kind: "J".to_string(),
        from: "e".to_string(),
        to: "f".to_string(),
        tier: "CONFIRMED".to_string(),
        status: "CURRENT".to_string(),
        data_class: "CONFIDENTIAL".to_string(),
        sources: vec![KnowledgeSourceView {
            source_id: "s".to_string(),
            row: None,
            passage: Some(3),
        }],
        proposed_by_run: Some("run".to_string()),
        tainted: true,
        by_person: false,
        decided_by: Some("silviu".to_string()),
        decided_at_ms: Some(2),
        supersedes: Some("u".to_string()),
        schema_digest: "ab".repeat(32),
        created_at_ms: 2,
        needs_look: true,
        newer_versions: vec!["s2".to_string()],
        removals: vec![removal_view()],
    }
}

fn no_relations_view() -> delego_protocol::KnowledgeNoRelationsView {
    delego_protocol::KnowledgeNoRelationsView {
        source_id: "s".to_string(),
        run_id: "r".to_string(),
        data_class: "INTERNAL".to_string(),
        created_at_ms: 1,
    }
}

fn entity_brief() -> KnowledgeEntityBriefView {
    KnowledgeEntityBriefView {
        entity_id: "e2".to_string(),
        kind: "SERVER".to_string(),
        name: "HFX-APP01".to_string(),
        proposed_only: true,
    }
}

fn synced_from() -> SyncedFromView {
    SyncedFromView {
        source: "Company".to_string(),
        path: "finance/q3.md".to_string(),
    }
}

fn read_from() -> ReadFromView {
    ReadFromView {
        format: "PDF".to_string(),
        unread: Some("2 comments".to_string()),
    }
}

fn document_view() -> KnowledgeDocumentView {
    KnowledgeDocumentView {
        source_id: "s".to_string(),
        name: "it-notes.md".to_string(),
        version: 2,
        data_class: "INTERNAL".to_string(),
        synced_from: Some(synced_from()),
    }
}

fn import_map() -> KnowledgeImportMap {
    KnowledgeImportMap {
        from: KnowledgeImportEnd {
            column: "server".to_string(),
            kind: "SERVER".to_string(),
        },
        to: KnowledgeImportEnd {
            column: "supplier".to_string(),
            kind: "SUPPLIER".to_string(),
        },
        relation: "SUPPLIED_BY".to_string(),
    }
}

fn import_plan() -> KnowledgeImportPlanView {
    KnowledgeImportPlanView {
        source_id: "s".to_string(),
        name: "servers.csv".to_string(),
        version: 2,
        data_class: "INTERNAL".to_string(),
        from_inbox: false,
        synced_from: Some(delego_protocol::SyncedFromView {
            source: "halvren-docs".to_string(),
            path: "inventories/servers.csv".to_string(),
        }),
        header: vec!["server".to_string(), "supplier".to_string()],
        rows: 2,
        first_rows: vec![KnowledgeImportRowView {
            row: 2,
            cells: vec!["HFX-APP01".to_string(), "Nordvik Hosting".to_string()],
        }],
        entities_new: 2,
        relations_new: 1,
        relations_restated: 0,
        relations_unchanged: 0,
        relations_decided: 0,
        refused_count: 1,
        refused: vec![KnowledgeRefusedRowView {
            row: 3,
            reason: "SUPPLIED_BY: the cell `supplier` is empty".to_string(),
        }],
        added_count: 0,
        added: vec![],
        changed_count: 1,
        changed: vec![KnowledgeChangedLineView {
            kind: "SUPPLIED_BY".to_string(),
            from: "HFX-APP01".to_string(),
            was: "Merrow Systems".to_string(),
            now: "Nordvik Hosting".to_string(),
        }],
        gone_count: 1,
        gone: vec![KnowledgeImportLineView {
            kind: "SUPPLIED_BY".to_string(),
            from: "HFX-APP02".to_string(),
            to: "Nordvik Hosting".to_string(),
        }],
    }
}
