//! Envelope and message types.

use crate::error::ProtocolError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// The only envelope version this build speaks. Anything else is rejected with
/// [`ErrorCode::UnsupportedVersion`].
pub const PROTOCOL_VERSION: u64 = 1;

/// One decoded and validated message.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// Unique per message. State-changing commands are idempotent by this id.
    pub id: Uuid,
    /// Correlation id: a response carries the `id` of its request.
    pub corr: Uuid,
    pub message: Message,
}

/// Every message kind of protocol version 1.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A typed error response.
    Error(ErrorBody),
    /// Asks Core for its health.
    HealthGet(HealthGet),
    /// Core's answer to `health.get`.
    HealthStatus(HealthStatus),
    /// Submits a task; Core creates its run. Idempotent by envelope id.
    TaskSubmit(TaskSubmit),
    /// The run created for a submitted task.
    TaskSubmitted(TaskSubmitted),
    /// Asks what Core would make of a task, without creating it (M3 T3.6b).
    TaskBrief(TaskBrief),
    /// The brief: where the task's data may go, what its tools may do, its limits. Boxed: it
    /// is the largest body by far.
    TaskBriefed(Box<TaskBriefed>),
    /// Asks for the state of a run.
    RunGet(RunGet),
    /// The state of a run.
    RunState(RunState),
    /// Subscribes to the events of a run until it finishes.
    RunWatch(RunWatch),
    /// Events of a watched run, pushed as they are recorded.
    RunEvents(RunEvents),
    /// Asks to cancel a run. Idempotent.
    RunCancel(RunCancel),
    /// The cancel request was recorded.
    RunCancelRequested(RunCancelRequested),
    /// The person's answer to the question a run waits for (M3 T3.6b).
    RunAnswer(RunAnswer),
    /// The answer was recorded and the run queued again.
    RunAnswered(RunAnswered),
    /// Asks for the approvals waiting for the user.
    ApprovalList(ApprovalList),
    /// The approvals waiting for the user, with what each authorises.
    ApprovalPending(ApprovalPending),
    /// Decides an approval. Accepted only by development builds (`dev-approvals`, ADR-012).
    ApprovalDecide(ApprovalDecide),
    /// The decision was recorded.
    ApprovalDecided(ApprovalDecided),
    /// Asks Core to verify the hash chain of one stream.
    EventsVerify(EventsVerify),
    /// The result of a chain verification.
    EventsVerified(EventsVerified),
    /// The worker announces itself and waits for wake-ups.
    WorkerHello(WorkerHello),
    /// Core tells the worker that something may be runnable.
    WorkerWake(WorkerWake),
    /// Adds a provider. Its endpoint never changes once added. Idempotent by envelope id.
    ProviderAdd(ProviderAdd),
    /// The provider was added.
    ProviderAdded(ProviderAdded),
    /// Asks for the providers and their models.
    ProviderList(ProviderList),
    /// The providers, their models, and the protocol families this build implements.
    ProviderListing(ProviderListing),
    /// Asks for one provider's record (M3 T3.8).
    ProviderGet(ProviderGet),
    /// One provider's record: it names its key, never holds it.
    ProviderState(ProviderView),
    /// Enables or disables a provider. Idempotent by envelope id.
    ProviderSetEnabled(ProviderSetEnabled),
    /// The provider's new state.
    ProviderUpdated(ProviderUpdated),
    ProviderRemove(ProviderRemove),
    ProviderRemoved(ProviderRemoved),
    /// Asks Core to make one short call to a provider's model.
    ProviderTest(ProviderTest),
    /// What the test call returned.
    ProviderTested(ProviderTested),
    /// Enables a model of a provider by the id the user gives. Idempotent by envelope id.
    ModelEnable(ModelEnable),
    /// The model's profile.
    ModelEnabled(ModelEnabled),
    /// Runs the qualification scenarios live against one model. Long-running.
    ModelQualify(ModelQualify),
    /// The stored report and the profile's new version.
    ModelQualified(ModelQualified),
    /// Ingests a document the user chose into the workspace. Idempotent by envelope id.
    DocumentAdd(DocumentAdd),
    /// The document's source version and how many passages were indexed.
    DocumentAdded(DocumentAdded),
    /// Reads a PDF, Word or Excel document's file again, with the reader Delego has now (M10
    /// T10.7). Idempotent by envelope id.
    DocumentReadAgain(DocumentReadAgain),
    /// The document's latest version, a new one when its file now reads differently.
    DocumentRead(DocumentRead),
    /// Copies a file the user chose into the inbox, where `inbox.read` finds it (M3 T3.9).
    InboxAdd(InboxAdd),
    /// The file's name in the inbox, its size and hash, and whether it was new, replaced or
    /// unchanged.
    InboxAdded(InboxAdded),
    /// Asks for the workspace's documents (M3 T3.7).
    DocumentList(DocumentList),
    /// Each document once, at its latest version.
    DocumentListing(DocumentListing),
    /// Imports a skill package from a folder and validates it. Idempotent by envelope id.
    SkillImport(SkillImport),
    /// The stored package: digest, status and any problems.
    SkillImported(SkillImported),
    /// Asks for the stored skill packages.
    SkillList(SkillList),
    /// The stored skill packages.
    SkillListing(SkillListing),
    /// Enables a validated package; the skill's previous version is deprecated. Idempotent by envelope id.
    SkillEnable(SkillEnable),
    /// The enabled package.
    SkillEnabled(SkillEnabled),
    /// Asks for the workspace's data policy.
    DataPolicyGet(DataPolicyGet),
    /// Sets where one data class may be sent for inference. Idempotent by envelope id.
    DataPolicySet(DataPolicySet),
    /// The workspace's data policy, every class.
    DataPolicyState(DataPolicyState),
    /// Asks for the workspace's watchlist (M3 T3.6b).
    WatchlistGet(WatchlistGet),
    /// Replaces the watchlist as a whole. Idempotent by envelope id.
    WatchlistSet(WatchlistSet),
    /// The watchlist, in its order.
    WatchlistState(WatchlistState),
    /// Asks for the tool catalogue (M3 T3.7).
    ToolList(ToolList),
    /// This build's tools, what each may do, which skills request it and its use.
    ToolListing(ToolListing),
    /// Asks a provider for the models it lists, with its credential.
    ProviderModels(ProviderModels),
    /// The model ids the provider listed, or why it could not.
    ProviderModelList(ProviderModelList),
    /// Judges a finished run by code against the skill it pinned (the W1 acceptance).
    RunCheck(RunCheck),
    /// Whether the run passed, and every problem found.
    RunChecked(RunChecked),
    /// Asks for the runs a window shows: every unfinished run and the latest finished ones.
    RunList(RunList),
    /// Those runs, newest first.
    RunListing(RunListing),
    /// Asks for the latest artifacts (reports) of the workspace.
    ArtifactList(ArtifactList),
    /// Those artifacts, newest first.
    ArtifactListing(ArtifactListing),
    /// Asks for one artifact's content.
    ArtifactGet(ArtifactGet),
    /// The artifact, with its text when it is text.
    ArtifactContent(ArtifactContent),
    /// Asks for one passage of a source, as a citation names it.
    PassageGet(PassageGet),
    /// The passage's text.
    PassageText(PassageText),
    /// Adds an account for a connector (M4 T4.2). Never carries a token. Idempotent by envelope
    /// id.
    AccountAdd(AccountAdd),
    /// The account was added.
    AccountAdded(AccountAdded),
    /// Asks for the active accounts and the connectors of this build.
    AccountList(AccountList),
    /// The active accounts and the connectors.
    AccountListing(AccountListing),
    /// Asks for one account's record: what the shell reads before it asks for its token.
    AccountGet(AccountGet),
    /// One account's record: it names its token, never holds it.
    AccountState(AccountView),
    /// Removes an account: Delego stops using it and deletes its token from this computer.
    /// Idempotent by envelope id.
    AccountRemove(AccountRemove),
    /// The account was removed.
    AccountRemoved(AccountRemoved),
    /// The person entered a new token for the account (ADR-033): every operation waiting for
    /// it becomes an intent again, whose authority is decided again, and its run is queued.
    /// Sent by the shell once it stored the token, or by `ctl account resume`.
    AccountResume(AccountResume),
    /// The runs queued again.
    AccountResumed(AccountResumed),
    /// Adds an agent (M5 T5.3): a person's choices only; Core derives its authority from its
    /// skill's tools, narrowed.
    AgentAdd(AgentAdd),
    AgentAdded(AgentAdded),
    /// The active agents, each at its latest version.
    AgentList(AgentList),
    AgentListing(AgentListing),
    AgentGet(AgentGet),
    /// One agent at its latest version, with the authority Core derives for it.
    AgentState(AgentView),
    /// Writes the next version of an agent: what is given changes, the rest stays.
    AgentUpdate(AgentUpdate),
    AgentUpdated(AgentUpdated),
    /// Retires an agent: no new task follows it; its versions stay for the runs that pinned them.
    AgentRetire(AgentRetire),
    AgentRetired(AgentRetired),
    GrantList(GrantList),
    GrantListing(GrantListing),
    GrantRevoke(GrantRevoke),
    GrantRevoked(GrantRevoked),
    ToolServerAdd(ToolServerAdd),
    ToolServerAdded(ToolServerAdded),
    ToolServerList(ToolServerList),
    ToolServerListing(ToolServerListing),
    ToolServerRefresh(ToolServerRefresh),
    ToolServerRefreshed(ToolServerRefreshed),
    ToolServerRemove(ToolServerRemove),
    ToolServerRemoved(ToolServerRemoved),
    ToolReview(ToolReview),
    ToolReviewed(ToolReviewed),
    /// Curated memory (M5 T5.7, ADR-017): what models proposed and the person decided.
    MemoryList(MemoryList),
    MemoryListing(MemoryListing),
    MemoryKeep(MemoryKeep),
    MemoryKept(MemoryKept),
    MemoryReject(MemoryReject),
    MemoryRejected(MemoryRejected),
    MemoryCorrect(MemoryCorrect),
    MemoryCorrected(MemoryCorrected),
    MemoryProposeNote(MemoryProposeNote),
    MemoryNoteProposed(MemoryNoteProposed),
    RoutineAdd(RoutineAdd),
    RoutineAdded(RoutineAdded),
    RoutineUpdate(RoutineUpdate),
    RoutineUpdated(RoutineUpdated),
    RoutineEnable(RoutineEnable),
    RoutineEnabled(RoutineEnabled),
    RoutineDisable(RoutineDisable),
    RoutineDisabled(RoutineDisabled),
    RoutineList(RoutineList),
    RoutineListing(RoutineListing),
    RoutineGet(RoutineGet),
    RoutineShown(RoutineShown),
    ToolDisable(ToolDisable),
    ToolDisabled(ToolDisabled),
    ToolEnable(ToolEnable),
    ToolEnabled(ToolEnabled),
    SkillWrite(SkillWrite),
    SkillWritten(SkillWritten),
    SkillTrial(SkillTrial),
    PlanAdd(PlanAdd),
    PlanAdded(PlanAdded),
    PlanUpdate(PlanUpdate),
    PlanUpdated(PlanUpdated),
    PlanList(PlanList),
    PlanListing(PlanListing),
    PlanGet(PlanGet),
    PlanShown(PlanShown),
    PlanStart(PlanStart),
    PlanStarted(PlanStarted),
    PlanItemsPreview(PlanItemsPreview),
    PlanItemsPreviewed(PlanItemsPreviewed),
    PlanStop(PlanStop),
    PlanStopped(PlanStopped),
    PlanRetry(PlanRetry),
    PlanRetried(PlanRetried),
    PlanRunGet(PlanRunGet),
    PlanRunShown(PlanRunShown),
    PlanPropose(PlanPropose),
    BackupMake(BackupMake),
    BackupMade(BackupMade),
    BackupList(BackupList),
    BackupListing(BackupListing),
    BackupVerify(BackupVerify),
    BackupVerified(BackupVerified),
    ProviderResume(ProviderResume),
    ProviderResumed(ProviderResumed),
    CredentialList(CredentialList),
    CredentialListing(CredentialListing),
    // M7 T7.8 (ADR-030): updates from a file.
    UpdateCheck(UpdateCheck),
    UpdateChecked(UpdateChecked),
    UpdateInstall(UpdateInstall),
    UpdateReady(UpdateReady),
    UpdateGet(UpdateGet),
    UpdateState(UpdateState),
    // M7 T7.9: retention.
    RetentionGet(RetentionGet),
    RetentionSet(RetentionSet),
    RetentionState(RetentionState),
    // M7 T7.10: run bundles.
    RunExport(RunExport),
    RunExported(RunExported),
    // M7 T7.11: diagnostics.
    DiagnosticsGet(DiagnosticsGet),
    DiagnosticsState(DiagnosticsState),
    DatabaseCheck(DatabaseCheck),
    DatabaseChecked(DatabaseChecked),
    // M7 T7.13: the relationship view.
    RelationsNeighbourhood(RelationsNeighbourhood),
    RelationsListing(RelationsListing),
    // M8 T8.4: the entity layer, read only.
    KnowledgeEntityList(KnowledgeEntityList),
    KnowledgeEntityListing(KnowledgeEntityListing),
    KnowledgeEntityShow(KnowledgeEntityShow),
    KnowledgeEntityShown(KnowledgeEntityShown),
    KnowledgeRelationList(KnowledgeRelationList),
    KnowledgeRelationListing(KnowledgeRelationListing),
    KnowledgeRelationShow(KnowledgeRelationShow),
    KnowledgeRelationShown(KnowledgeRelationShown),
    KnowledgeSchemaList(KnowledgeSchemaList),
    KnowledgeSchemaListing(KnowledgeSchemaListing),
    // M8 T8.5: knowledge schemas added and enabled, and the import by code.
    KnowledgeSchemaAdd(KnowledgeSchemaAdd),
    KnowledgeSchemaAdded(KnowledgeSchemaAdded),
    KnowledgeSchemaEnable(KnowledgeSchemaEnable),
    KnowledgeImportPreview(KnowledgeImportPreview),
    KnowledgeImportPreviewed(KnowledgeImportPreviewed),
    KnowledgeImport(KnowledgeImport),
    KnowledgeImported(KnowledgeImported),
    KnowledgeReview(KnowledgeReview),
    KnowledgeReviewListing(KnowledgeReviewListing),
    KnowledgeDecisionPreview(KnowledgeDecisionPreview),
    KnowledgeDecisionPreviewed(KnowledgeDecisionPreviewed),
    KnowledgeConfirm(KnowledgeConfirm),
    KnowledgeLook(KnowledgeLook),
    KnowledgeCorrect(KnowledgeCorrect),
    KnowledgeReject(KnowledgeReject),
    KnowledgeDecided(KnowledgeDecided),
    KnowledgeMerge(KnowledgeMerge),
    KnowledgeMergeUndo(KnowledgeMergeUndo),
    KnowledgeMerged(KnowledgeMerged),
    KnowledgeMergeReject(KnowledgeMergeReject),
    KnowledgeMergeProposalRejected(KnowledgeMergeProposalRejected),
    KnowledgeRelated(KnowledgeRelated),
    KnowledgeRelatedListing(KnowledgeRelatedListing),
    SourceAdd(SourceAdd),
    /// Boxed, as `SourceShown`: a source's and its sync's views are the largest bodies.
    SourceAdded(Box<SourceAdded>),
    SourceList(SourceList),
    SourceListing(SourceListing),
    SourceGet(SourceGet),
    SourceShown(Box<SourceShown>),
    SourceSync(SourceSync),
    SourceSyncStarted(SourceSyncStarted),
    SourceRemove(SourceRemove),
    SourceRemoved(SourceRemoved),
}

impl Message {
    /// The `kind` names, in the order of the variants.
    pub const KINDS: [&'static str; 225] = [
        "error",
        "health.get",
        "health.status",
        "task.submit",
        "task.submitted",
        "task.brief",
        "task.briefed",
        "run.get",
        "run.state",
        "run.watch",
        "run.events",
        "run.cancel",
        "run.cancel_requested",
        "run.answer",
        "run.answered",
        "approval.list",
        "approval.pending",
        "approval.decide",
        "approval.decided",
        "events.verify",
        "events.verified",
        "worker.hello",
        "worker.wake",
        "provider.add",
        "provider.added",
        "provider.list",
        "provider.listing",
        "provider.get",
        "provider.state",
        "provider.set_enabled",
        "provider.updated",
        "provider.remove",
        "provider.removed",
        "provider.test",
        "provider.tested",
        "model.enable",
        "model.enabled",
        "model.qualify",
        "model.qualified",
        "document.add",
        "document.added",
        "document.read_again",
        "document.read",
        "inbox.add",
        "inbox.added",
        "document.list",
        "document.listing",
        "skill.import",
        "skill.imported",
        "skill.list",
        "skill.listing",
        "skill.enable",
        "skill.enabled",
        "data_policy.get",
        "data_policy.set",
        "data_policy.state",
        "watchlist.get",
        "watchlist.set",
        "watchlist.state",
        "tool.list",
        "tool.listing",
        "provider.models",
        "provider.model_list",
        "run.check",
        "run.checked",
        "run.list",
        "run.listing",
        "artifact.list",
        "artifact.listing",
        "artifact.get",
        "artifact.content",
        "passage.get",
        "passage.text",
        "account.add",
        "account.added",
        "account.list",
        "account.listing",
        "account.get",
        "account.state",
        "account.remove",
        "account.removed",
        "account.resume",
        "account.resumed",
        "agent.add",
        "agent.added",
        "agent.list",
        "agent.listing",
        "agent.get",
        "agent.state",
        "agent.update",
        "agent.updated",
        "agent.retire",
        "agent.retired",
        "grant.list",
        "grant.listing",
        "grant.revoke",
        "grant.revoked",
        "tool_server.add",
        "tool_server.added",
        "tool_server.list",
        "tool_server.listing",
        "tool_server.refresh",
        "tool_server.refreshed",
        "tool_server.remove",
        "tool_server.removed",
        "tool.review",
        "tool.reviewed",
        "memory.list",
        "memory.listing",
        "memory.keep",
        "memory.kept",
        "memory.reject",
        "memory.rejected",
        "memory.correct",
        "memory.corrected",
        "memory.propose_note",
        "memory.note_proposed",
        "routine.add",
        "routine.added",
        "routine.update",
        "routine.updated",
        "routine.enable",
        "routine.enabled",
        "routine.disable",
        "routine.disabled",
        "routine.list",
        "routine.listing",
        "routine.get",
        "routine.shown",
        "tool.disable",
        "tool.disabled",
        "tool.enable",
        "tool.enabled",
        "skill.write",
        "skill.written",
        "skill.trial",
        "plan.add",
        "plan.added",
        "plan.update",
        "plan.updated",
        "plan.list",
        "plan.listing",
        "plan.get",
        "plan.shown",
        "plan.start",
        "plan.started",
        "plan.items_preview",
        "plan.items_previewed",
        "plan.stop",
        "plan.stopped",
        "plan.retry",
        "plan.retried",
        "plan.run.get",
        "plan.run.shown",
        "plan.propose",
        "backup.make",
        "backup.made",
        "backup.list",
        "backup.listing",
        "backup.verify",
        "backup.verified",
        "provider.resume",
        "provider.resumed",
        "credential.list",
        "credential.listing",
        "update.check",
        "update.checked",
        "update.install",
        "update.ready",
        "update.get",
        "update.state",
        "retention.get",
        "retention.set",
        "retention.state",
        "run.export",
        "run.exported",
        "diagnostics.get",
        "diagnostics.state",
        "database.check",
        "database.checked",
        "relations.neighbourhood",
        "relations.listing",
        "knowledge.entity_list",
        "knowledge.entity_listing",
        "knowledge.entity_show",
        "knowledge.entity_shown",
        "knowledge.relation_list",
        "knowledge.relation_listing",
        "knowledge.relation_show",
        "knowledge.relation_shown",
        "knowledge.schema_list",
        "knowledge.schema_listing",
        "knowledge.schema_add",
        "knowledge.schema_added",
        "knowledge.schema_enable",
        "knowledge.import_preview",
        "knowledge.import_previewed",
        "knowledge.import",
        "knowledge.imported",
        "knowledge.review",
        "knowledge.review_listing",
        "knowledge.decision_preview",
        "knowledge.decision_previewed",
        "knowledge.confirm",
        "knowledge.look",
        "knowledge.correct",
        "knowledge.reject",
        "knowledge.decided",
        "knowledge.merge",
        "knowledge.merge_undo",
        "knowledge.merged",
        "knowledge.merge_reject",
        "knowledge.merge_proposal_rejected",
        "knowledge.related",
        "knowledge.related_listing",
        "source.add",
        "source.added",
        "source.list",
        "source.listing",
        "source.get",
        "source.shown",
        "source.sync",
        "source.sync_started",
        "source.remove",
        "source.removed",
    ];

    /// The `kind` field for this message.
    pub fn kind(&self) -> &'static str {
        match self {
            Message::Error(_) => "error",
            Message::HealthGet(_) => "health.get",
            Message::HealthStatus(_) => "health.status",
            Message::TaskSubmit(_) => "task.submit",
            Message::TaskSubmitted(_) => "task.submitted",
            Message::TaskBrief(_) => "task.brief",
            Message::TaskBriefed(_) => "task.briefed",
            Message::RunGet(_) => "run.get",
            Message::RunState(_) => "run.state",
            Message::RunWatch(_) => "run.watch",
            Message::RunEvents(_) => "run.events",
            Message::RunCancel(_) => "run.cancel",
            Message::RunCancelRequested(_) => "run.cancel_requested",
            Message::RunAnswer(_) => "run.answer",
            Message::RunAnswered(_) => "run.answered",
            Message::ApprovalList(_) => "approval.list",
            Message::ApprovalPending(_) => "approval.pending",
            Message::ApprovalDecide(_) => "approval.decide",
            Message::ApprovalDecided(_) => "approval.decided",
            Message::EventsVerify(_) => "events.verify",
            Message::EventsVerified(_) => "events.verified",
            Message::WorkerHello(_) => "worker.hello",
            Message::WorkerWake(_) => "worker.wake",
            Message::ProviderAdd(_) => "provider.add",
            Message::ProviderAdded(_) => "provider.added",
            Message::ProviderList(_) => "provider.list",
            Message::ProviderListing(_) => "provider.listing",
            Message::ProviderGet(_) => "provider.get",
            Message::ProviderState(_) => "provider.state",
            Message::ProviderSetEnabled(_) => "provider.set_enabled",
            Message::ProviderUpdated(_) => "provider.updated",
            Message::ProviderRemove(_) => "provider.remove",
            Message::ProviderRemoved(_) => "provider.removed",
            Message::ProviderTest(_) => "provider.test",
            Message::ProviderTested(_) => "provider.tested",
            Message::ModelEnable(_) => "model.enable",
            Message::ModelEnabled(_) => "model.enabled",
            Message::ModelQualify(_) => "model.qualify",
            Message::ModelQualified(_) => "model.qualified",
            Message::DocumentAdd(_) => "document.add",
            Message::DocumentAdded(_) => "document.added",
            Message::DocumentReadAgain(_) => "document.read_again",
            Message::DocumentRead(_) => "document.read",
            Message::InboxAdd(_) => "inbox.add",
            Message::InboxAdded(_) => "inbox.added",
            Message::DocumentList(_) => "document.list",
            Message::DocumentListing(_) => "document.listing",
            Message::SkillImport(_) => "skill.import",
            Message::SkillImported(_) => "skill.imported",
            Message::SkillList(_) => "skill.list",
            Message::SkillListing(_) => "skill.listing",
            Message::SkillEnable(_) => "skill.enable",
            Message::SkillEnabled(_) => "skill.enabled",
            Message::DataPolicyGet(_) => "data_policy.get",
            Message::DataPolicySet(_) => "data_policy.set",
            Message::DataPolicyState(_) => "data_policy.state",
            Message::WatchlistGet(_) => "watchlist.get",
            Message::WatchlistSet(_) => "watchlist.set",
            Message::WatchlistState(_) => "watchlist.state",
            Message::ToolList(_) => "tool.list",
            Message::ToolListing(_) => "tool.listing",
            Message::ProviderModels(_) => "provider.models",
            Message::ProviderModelList(_) => "provider.model_list",
            Message::RunCheck(_) => "run.check",
            Message::RunChecked(_) => "run.checked",
            Message::RunList(_) => "run.list",
            Message::RunListing(_) => "run.listing",
            Message::ArtifactList(_) => "artifact.list",
            Message::ArtifactListing(_) => "artifact.listing",
            Message::ArtifactGet(_) => "artifact.get",
            Message::ArtifactContent(_) => "artifact.content",
            Message::PassageGet(_) => "passage.get",
            Message::PassageText(_) => "passage.text",
            Message::AccountAdd(_) => "account.add",
            Message::AccountAdded(_) => "account.added",
            Message::AccountList(_) => "account.list",
            Message::AccountListing(_) => "account.listing",
            Message::AccountGet(_) => "account.get",
            Message::AccountState(_) => "account.state",
            Message::AccountRemove(_) => "account.remove",
            Message::AccountRemoved(_) => "account.removed",
            Message::AccountResume(_) => "account.resume",
            Message::AccountResumed(_) => "account.resumed",
            Message::AgentAdd(_) => "agent.add",
            Message::AgentAdded(_) => "agent.added",
            Message::AgentList(_) => "agent.list",
            Message::AgentListing(_) => "agent.listing",
            Message::AgentGet(_) => "agent.get",
            Message::AgentState(_) => "agent.state",
            Message::AgentUpdate(_) => "agent.update",
            Message::AgentUpdated(_) => "agent.updated",
            Message::AgentRetire(_) => "agent.retire",
            Message::AgentRetired(_) => "agent.retired",
            Message::GrantList(_) => "grant.list",
            Message::GrantListing(_) => "grant.listing",
            Message::GrantRevoke(_) => "grant.revoke",
            Message::GrantRevoked(_) => "grant.revoked",
            Message::ToolServerAdd(_) => "tool_server.add",
            Message::ToolServerAdded(_) => "tool_server.added",
            Message::ToolServerList(_) => "tool_server.list",
            Message::ToolServerListing(_) => "tool_server.listing",
            Message::ToolServerRefresh(_) => "tool_server.refresh",
            Message::ToolServerRefreshed(_) => "tool_server.refreshed",
            Message::ToolServerRemove(_) => "tool_server.remove",
            Message::ToolServerRemoved(_) => "tool_server.removed",
            Message::ToolReview(_) => "tool.review",
            Message::ToolReviewed(_) => "tool.reviewed",
            Message::MemoryList(_) => "memory.list",
            Message::MemoryListing(_) => "memory.listing",
            Message::MemoryKeep(_) => "memory.keep",
            Message::MemoryKept(_) => "memory.kept",
            Message::MemoryReject(_) => "memory.reject",
            Message::MemoryRejected(_) => "memory.rejected",
            Message::MemoryCorrect(_) => "memory.correct",
            Message::MemoryCorrected(_) => "memory.corrected",
            Message::MemoryProposeNote(_) => "memory.propose_note",
            Message::MemoryNoteProposed(_) => "memory.note_proposed",
            Message::RoutineAdd(_) => "routine.add",
            Message::RoutineAdded(_) => "routine.added",
            Message::RoutineUpdate(_) => "routine.update",
            Message::RoutineUpdated(_) => "routine.updated",
            Message::RoutineEnable(_) => "routine.enable",
            Message::RoutineEnabled(_) => "routine.enabled",
            Message::RoutineDisable(_) => "routine.disable",
            Message::RoutineDisabled(_) => "routine.disabled",
            Message::RoutineList(_) => "routine.list",
            Message::RoutineListing(_) => "routine.listing",
            Message::RoutineGet(_) => "routine.get",
            Message::RoutineShown(_) => "routine.shown",
            Message::ToolDisable(_) => "tool.disable",
            Message::ToolDisabled(_) => "tool.disabled",
            Message::ToolEnable(_) => "tool.enable",
            Message::ToolEnabled(_) => "tool.enabled",
            Message::SkillWrite(_) => "skill.write",
            Message::SkillWritten(_) => "skill.written",
            Message::SkillTrial(_) => "skill.trial",
            Message::PlanAdd(_) => "plan.add",
            Message::PlanAdded(_) => "plan.added",
            Message::PlanUpdate(_) => "plan.update",
            Message::PlanUpdated(_) => "plan.updated",
            Message::PlanList(_) => "plan.list",
            Message::PlanListing(_) => "plan.listing",
            Message::PlanGet(_) => "plan.get",
            Message::PlanShown(_) => "plan.shown",
            Message::PlanStart(_) => "plan.start",
            Message::PlanStarted(_) => "plan.started",
            Message::PlanItemsPreview(_) => "plan.items_preview",
            Message::PlanItemsPreviewed(_) => "plan.items_previewed",
            Message::PlanStop(_) => "plan.stop",
            Message::PlanStopped(_) => "plan.stopped",
            Message::PlanRetry(_) => "plan.retry",
            Message::PlanPropose(_) => "plan.propose",
            Message::PlanRetried(_) => "plan.retried",
            Message::PlanRunGet(_) => "plan.run.get",
            Message::PlanRunShown(_) => "plan.run.shown",
            Message::BackupMake(_) => "backup.make",
            Message::BackupMade(_) => "backup.made",
            Message::BackupList(_) => "backup.list",
            Message::BackupListing(_) => "backup.listing",
            Message::BackupVerify(_) => "backup.verify",
            Message::BackupVerified(_) => "backup.verified",
            Message::ProviderResume(_) => "provider.resume",
            Message::ProviderResumed(_) => "provider.resumed",
            Message::CredentialList(_) => "credential.list",
            Message::CredentialListing(_) => "credential.listing",
            Message::UpdateCheck(_) => "update.check",
            Message::UpdateChecked(_) => "update.checked",
            Message::UpdateInstall(_) => "update.install",
            Message::UpdateReady(_) => "update.ready",
            Message::UpdateGet(_) => "update.get",
            Message::UpdateState(_) => "update.state",
            Message::RetentionGet(_) => "retention.get",
            Message::RetentionSet(_) => "retention.set",
            Message::RetentionState(_) => "retention.state",
            Message::RunExport(_) => "run.export",
            Message::RunExported(_) => "run.exported",
            Message::DiagnosticsGet(_) => "diagnostics.get",
            Message::DiagnosticsState(_) => "diagnostics.state",
            Message::DatabaseCheck(_) => "database.check",
            Message::DatabaseChecked(_) => "database.checked",
            Message::RelationsNeighbourhood(_) => "relations.neighbourhood",
            Message::RelationsListing(_) => "relations.listing",
            Message::KnowledgeEntityList(_) => "knowledge.entity_list",
            Message::KnowledgeEntityListing(_) => "knowledge.entity_listing",
            Message::KnowledgeEntityShow(_) => "knowledge.entity_show",
            Message::KnowledgeEntityShown(_) => "knowledge.entity_shown",
            Message::KnowledgeRelationList(_) => "knowledge.relation_list",
            Message::KnowledgeRelationListing(_) => "knowledge.relation_listing",
            Message::KnowledgeRelationShow(_) => "knowledge.relation_show",
            Message::KnowledgeRelationShown(_) => "knowledge.relation_shown",
            Message::KnowledgeSchemaList(_) => "knowledge.schema_list",
            Message::KnowledgeSchemaListing(_) => "knowledge.schema_listing",
            Message::KnowledgeSchemaAdd(_) => "knowledge.schema_add",
            Message::KnowledgeSchemaAdded(_) => "knowledge.schema_added",
            Message::KnowledgeSchemaEnable(_) => "knowledge.schema_enable",
            Message::KnowledgeImportPreview(_) => "knowledge.import_preview",
            Message::KnowledgeImportPreviewed(_) => "knowledge.import_previewed",
            Message::KnowledgeImport(_) => "knowledge.import",
            Message::KnowledgeImported(_) => "knowledge.imported",
            Message::KnowledgeReview(_) => "knowledge.review",
            Message::KnowledgeReviewListing(_) => "knowledge.review_listing",
            Message::KnowledgeDecisionPreview(_) => "knowledge.decision_preview",
            Message::KnowledgeDecisionPreviewed(_) => "knowledge.decision_previewed",
            Message::KnowledgeConfirm(_) => "knowledge.confirm",
            Message::KnowledgeLook(_) => "knowledge.look",
            Message::KnowledgeCorrect(_) => "knowledge.correct",
            Message::KnowledgeReject(_) => "knowledge.reject",
            Message::KnowledgeDecided(_) => "knowledge.decided",
            Message::KnowledgeMerge(_) => "knowledge.merge",
            Message::KnowledgeMergeUndo(_) => "knowledge.merge_undo",
            Message::KnowledgeMerged(_) => "knowledge.merged",
            Message::KnowledgeMergeReject(_) => "knowledge.merge_reject",
            Message::KnowledgeMergeProposalRejected(_) => "knowledge.merge_proposal_rejected",
            Message::KnowledgeRelated(_) => "knowledge.related",
            Message::KnowledgeRelatedListing(_) => "knowledge.related_listing",
            Message::SourceAdd(_) => "source.add",
            Message::SourceAdded(_) => "source.added",
            Message::SourceList(_) => "source.list",
            Message::SourceListing(_) => "source.listing",
            Message::SourceGet(_) => "source.get",
            Message::SourceShown(_) => "source.shown",
            Message::SourceSync(_) => "source.sync",
            Message::SourceSyncStarted(_) => "source.sync_started",
            Message::SourceRemove(_) => "source.remove",
            Message::SourceRemoved(_) => "source.removed",
        }
    }

    /// The body as JSON, as it is sent after `kind`.
    pub fn body(&self) -> Result<Value, ProtocolError> {
        let body = match self {
            Message::Error(body) => serde_json::to_value(body),
            Message::HealthGet(body) => serde_json::to_value(body),
            Message::HealthStatus(body) => serde_json::to_value(body),
            Message::TaskSubmit(body) => serde_json::to_value(body),
            Message::TaskSubmitted(body) => serde_json::to_value(body),
            Message::TaskBrief(body) => serde_json::to_value(body),
            Message::TaskBriefed(body) => serde_json::to_value(body),
            Message::RunGet(body) => serde_json::to_value(body),
            Message::RunState(body) => serde_json::to_value(body),
            Message::RunWatch(body) => serde_json::to_value(body),
            Message::RunEvents(body) => serde_json::to_value(body),
            Message::RunCancel(body) => serde_json::to_value(body),
            Message::RunCancelRequested(body) => serde_json::to_value(body),
            Message::RunAnswer(body) => serde_json::to_value(body),
            Message::RunAnswered(body) => serde_json::to_value(body),
            Message::ApprovalList(body) => serde_json::to_value(body),
            Message::ApprovalPending(body) => serde_json::to_value(body),
            Message::ApprovalDecide(body) => serde_json::to_value(body),
            Message::ApprovalDecided(body) => serde_json::to_value(body),
            Message::EventsVerify(body) => serde_json::to_value(body),
            Message::EventsVerified(body) => serde_json::to_value(body),
            Message::WorkerHello(body) => serde_json::to_value(body),
            Message::WorkerWake(body) => serde_json::to_value(body),
            Message::ProviderAdd(body) => serde_json::to_value(body),
            Message::ProviderAdded(body) => serde_json::to_value(body),
            Message::ProviderList(body) => serde_json::to_value(body),
            Message::ProviderListing(body) => serde_json::to_value(body),
            Message::ProviderGet(body) => serde_json::to_value(body),
            Message::ProviderState(body) => serde_json::to_value(body),
            Message::ProviderSetEnabled(body) => serde_json::to_value(body),
            Message::ProviderUpdated(body) => serde_json::to_value(body),
            Message::ProviderRemove(body) => serde_json::to_value(body),
            Message::ProviderRemoved(body) => serde_json::to_value(body),
            Message::ProviderTest(body) => serde_json::to_value(body),
            Message::ProviderTested(body) => serde_json::to_value(body),
            Message::ModelEnable(body) => serde_json::to_value(body),
            Message::ModelEnabled(body) => serde_json::to_value(body),
            Message::ModelQualify(body) => serde_json::to_value(body),
            Message::ModelQualified(body) => serde_json::to_value(body),
            Message::DocumentAdd(body) => serde_json::to_value(body),
            Message::DocumentAdded(body) => serde_json::to_value(body),
            Message::DocumentReadAgain(body) => serde_json::to_value(body),
            Message::DocumentRead(body) => serde_json::to_value(body),
            Message::InboxAdd(body) => serde_json::to_value(body),
            Message::InboxAdded(body) => serde_json::to_value(body),
            Message::DocumentList(body) => serde_json::to_value(body),
            Message::DocumentListing(body) => serde_json::to_value(body),
            Message::SkillImport(body) => serde_json::to_value(body),
            Message::SkillImported(body) => serde_json::to_value(body),
            Message::SkillList(body) => serde_json::to_value(body),
            Message::SkillListing(body) => serde_json::to_value(body),
            Message::SkillEnable(body) => serde_json::to_value(body),
            Message::SkillEnabled(body) => serde_json::to_value(body),
            Message::DataPolicyGet(body) => serde_json::to_value(body),
            Message::DataPolicySet(body) => serde_json::to_value(body),
            Message::DataPolicyState(body) => serde_json::to_value(body),
            Message::WatchlistGet(body) => serde_json::to_value(body),
            Message::WatchlistSet(body) => serde_json::to_value(body),
            Message::WatchlistState(body) => serde_json::to_value(body),
            Message::ToolList(body) => serde_json::to_value(body),
            Message::ToolListing(body) => serde_json::to_value(body),
            Message::ProviderModels(body) => serde_json::to_value(body),
            Message::ProviderModelList(body) => serde_json::to_value(body),
            Message::RunCheck(body) => serde_json::to_value(body),
            Message::RunChecked(body) => serde_json::to_value(body),
            Message::RunList(body) => serde_json::to_value(body),
            Message::RunListing(body) => serde_json::to_value(body),
            Message::ArtifactList(body) => serde_json::to_value(body),
            Message::ArtifactListing(body) => serde_json::to_value(body),
            Message::ArtifactGet(body) => serde_json::to_value(body),
            Message::ArtifactContent(body) => serde_json::to_value(body),
            Message::PassageGet(body) => serde_json::to_value(body),
            Message::PassageText(body) => serde_json::to_value(body),
            Message::AccountAdd(body) => serde_json::to_value(body),
            Message::AccountAdded(body) => serde_json::to_value(body),
            Message::AccountList(body) => serde_json::to_value(body),
            Message::AccountListing(body) => serde_json::to_value(body),
            Message::AccountGet(body) => serde_json::to_value(body),
            Message::AccountState(body) => serde_json::to_value(body),
            Message::AccountRemove(body) => serde_json::to_value(body),
            Message::AccountRemoved(body) => serde_json::to_value(body),
            Message::AccountResume(body) => serde_json::to_value(body),
            Message::AccountResumed(body) => serde_json::to_value(body),
            Message::AgentAdd(body) => serde_json::to_value(body),
            Message::AgentAdded(body) => serde_json::to_value(body),
            Message::AgentList(body) => serde_json::to_value(body),
            Message::AgentListing(body) => serde_json::to_value(body),
            Message::AgentGet(body) => serde_json::to_value(body),
            Message::AgentState(body) => serde_json::to_value(body),
            Message::AgentUpdate(body) => serde_json::to_value(body),
            Message::AgentUpdated(body) => serde_json::to_value(body),
            Message::AgentRetire(body) => serde_json::to_value(body),
            Message::AgentRetired(body) => serde_json::to_value(body),
            Message::GrantList(body) => serde_json::to_value(body),
            Message::GrantListing(body) => serde_json::to_value(body),
            Message::GrantRevoke(body) => serde_json::to_value(body),
            Message::GrantRevoked(body) => serde_json::to_value(body),
            Message::ToolServerAdd(body) => serde_json::to_value(body),
            Message::ToolServerAdded(body) => serde_json::to_value(body),
            Message::ToolServerList(body) => serde_json::to_value(body),
            Message::ToolServerListing(body) => serde_json::to_value(body),
            Message::ToolServerRefresh(body) => serde_json::to_value(body),
            Message::ToolServerRefreshed(body) => serde_json::to_value(body),
            Message::ToolServerRemove(body) => serde_json::to_value(body),
            Message::ToolServerRemoved(body) => serde_json::to_value(body),
            Message::ToolReview(body) => serde_json::to_value(body),
            Message::ToolReviewed(body) => serde_json::to_value(body),
            Message::MemoryList(body) => serde_json::to_value(body),
            Message::MemoryListing(body) => serde_json::to_value(body),
            Message::MemoryKeep(body) => serde_json::to_value(body),
            Message::MemoryKept(body) => serde_json::to_value(body),
            Message::MemoryReject(body) => serde_json::to_value(body),
            Message::MemoryRejected(body) => serde_json::to_value(body),
            Message::MemoryCorrect(body) => serde_json::to_value(body),
            Message::MemoryCorrected(body) => serde_json::to_value(body),
            Message::MemoryProposeNote(body) => serde_json::to_value(body),
            Message::MemoryNoteProposed(body) => serde_json::to_value(body),
            Message::RoutineAdd(body) => serde_json::to_value(body),
            Message::RoutineAdded(body) => serde_json::to_value(body),
            Message::RoutineUpdate(body) => serde_json::to_value(body),
            Message::RoutineUpdated(body) => serde_json::to_value(body),
            Message::RoutineEnable(body) => serde_json::to_value(body),
            Message::RoutineEnabled(body) => serde_json::to_value(body),
            Message::RoutineDisable(body) => serde_json::to_value(body),
            Message::RoutineDisabled(body) => serde_json::to_value(body),
            Message::RoutineList(body) => serde_json::to_value(body),
            Message::RoutineListing(body) => serde_json::to_value(body),
            Message::RoutineGet(body) => serde_json::to_value(body),
            Message::RoutineShown(body) => serde_json::to_value(body),
            Message::ToolDisable(body) => serde_json::to_value(body),
            Message::ToolDisabled(body) => serde_json::to_value(body),
            Message::ToolEnable(body) => serde_json::to_value(body),
            Message::ToolEnabled(body) => serde_json::to_value(body),
            Message::SkillWrite(body) => serde_json::to_value(body),
            Message::SkillWritten(body) => serde_json::to_value(body),
            Message::SkillTrial(body) => serde_json::to_value(body),
            Message::PlanAdd(body) => serde_json::to_value(body),
            Message::PlanAdded(body) => serde_json::to_value(body),
            Message::PlanUpdate(body) => serde_json::to_value(body),
            Message::PlanUpdated(body) => serde_json::to_value(body),
            Message::PlanList(body) => serde_json::to_value(body),
            Message::PlanListing(body) => serde_json::to_value(body),
            Message::PlanGet(body) => serde_json::to_value(body),
            Message::PlanShown(body) => serde_json::to_value(body),
            Message::PlanStart(body) => serde_json::to_value(body),
            Message::PlanStarted(body) => serde_json::to_value(body),
            Message::PlanItemsPreview(body) => serde_json::to_value(body),
            Message::PlanItemsPreviewed(body) => serde_json::to_value(body),
            Message::PlanStop(body) => serde_json::to_value(body),
            Message::PlanStopped(body) => serde_json::to_value(body),
            Message::PlanRetry(body) => serde_json::to_value(body),
            Message::PlanPropose(body) => serde_json::to_value(body),
            Message::PlanRetried(body) => serde_json::to_value(body),
            Message::PlanRunGet(body) => serde_json::to_value(body),
            Message::PlanRunShown(body) => serde_json::to_value(body),
            Message::BackupMake(body) => serde_json::to_value(body),
            Message::BackupMade(body) => serde_json::to_value(body),
            Message::BackupList(body) => serde_json::to_value(body),
            Message::BackupListing(body) => serde_json::to_value(body),
            Message::BackupVerify(body) => serde_json::to_value(body),
            Message::BackupVerified(body) => serde_json::to_value(body),
            Message::ProviderResume(body) => serde_json::to_value(body),
            Message::ProviderResumed(body) => serde_json::to_value(body),
            Message::CredentialList(body) => serde_json::to_value(body),
            Message::CredentialListing(body) => serde_json::to_value(body),
            Message::UpdateCheck(body) => serde_json::to_value(body),
            Message::UpdateChecked(body) => serde_json::to_value(body),
            Message::UpdateInstall(body) => serde_json::to_value(body),
            Message::UpdateReady(body) => serde_json::to_value(body),
            Message::UpdateGet(body) => serde_json::to_value(body),
            Message::UpdateState(body) => serde_json::to_value(body),
            Message::RetentionGet(body) => serde_json::to_value(body),
            Message::RetentionSet(body) => serde_json::to_value(body),
            Message::RetentionState(body) => serde_json::to_value(body),
            Message::RunExport(body) => serde_json::to_value(body),
            Message::RunExported(body) => serde_json::to_value(body),
            Message::DiagnosticsGet(body) => serde_json::to_value(body),
            Message::DiagnosticsState(body) => serde_json::to_value(body),
            Message::DatabaseCheck(body) => serde_json::to_value(body),
            Message::RelationsNeighbourhood(body) => serde_json::to_value(body),
            Message::RelationsListing(body) => serde_json::to_value(body),
            Message::KnowledgeEntityList(body) => serde_json::to_value(body),
            Message::KnowledgeEntityListing(body) => serde_json::to_value(body),
            Message::KnowledgeEntityShow(body) => serde_json::to_value(body),
            Message::KnowledgeEntityShown(body) => serde_json::to_value(body),
            Message::KnowledgeRelationList(body) => serde_json::to_value(body),
            Message::KnowledgeRelationListing(body) => serde_json::to_value(body),
            Message::KnowledgeRelationShow(body) => serde_json::to_value(body),
            Message::KnowledgeRelationShown(body) => serde_json::to_value(body),
            Message::KnowledgeSchemaList(body) => serde_json::to_value(body),
            Message::KnowledgeSchemaListing(body) => serde_json::to_value(body),
            Message::KnowledgeSchemaAdd(body) => serde_json::to_value(body),
            Message::KnowledgeSchemaAdded(body) => serde_json::to_value(body),
            Message::KnowledgeSchemaEnable(body) => serde_json::to_value(body),
            Message::KnowledgeImportPreview(body) => serde_json::to_value(body),
            Message::KnowledgeImportPreviewed(body) => serde_json::to_value(body),
            Message::KnowledgeImport(body) => serde_json::to_value(body),
            Message::KnowledgeImported(body) => serde_json::to_value(body),
            Message::KnowledgeReview(body) => serde_json::to_value(body),
            Message::KnowledgeReviewListing(body) => serde_json::to_value(body),
            Message::KnowledgeDecisionPreview(body) => serde_json::to_value(body),
            Message::KnowledgeDecisionPreviewed(body) => serde_json::to_value(body),
            Message::KnowledgeConfirm(body) => serde_json::to_value(body),
            Message::KnowledgeLook(body) => serde_json::to_value(body),
            Message::KnowledgeCorrect(body) => serde_json::to_value(body),
            Message::KnowledgeReject(body) => serde_json::to_value(body),
            Message::KnowledgeDecided(body) => serde_json::to_value(body),
            Message::KnowledgeMerge(body) => serde_json::to_value(body),
            Message::KnowledgeMergeUndo(body) => serde_json::to_value(body),
            Message::KnowledgeMerged(body) => serde_json::to_value(body),
            Message::KnowledgeMergeReject(body) => serde_json::to_value(body),
            Message::KnowledgeMergeProposalRejected(body) => serde_json::to_value(body),
            Message::KnowledgeRelated(body) => serde_json::to_value(body),
            Message::KnowledgeRelatedListing(body) => serde_json::to_value(body),
            Message::SourceAdd(body) => serde_json::to_value(body),
            Message::SourceAdded(body) => serde_json::to_value(body),
            Message::SourceList(body) => serde_json::to_value(body),
            Message::SourceListing(body) => serde_json::to_value(body),
            Message::SourceGet(body) => serde_json::to_value(body),
            Message::SourceShown(body) => serde_json::to_value(body),
            Message::SourceSync(body) => serde_json::to_value(body),
            Message::SourceSyncStarted(body) => serde_json::to_value(body),
            Message::SourceRemove(body) => serde_json::to_value(body),
            Message::SourceRemoved(body) => serde_json::to_value(body),
            Message::DatabaseChecked(body) => serde_json::to_value(body),
        };
        body.map_err(|error| ProtocolError::Encode(error.to_string()))
    }

    /// Decodes the body of a known kind; every body rejects unknown fields.
    pub(crate) fn from_kind_and_body(kind: &str, body: Value) -> Result<Message, ProtocolError> {
        fn parse<T: for<'de> Deserialize<'de>>(
            kind: &'static str,
            body: Value,
        ) -> Result<T, ProtocolError> {
            serde_json::from_value(body).map_err(|error| ProtocolError::InvalidBody {
                kind,
                reason: error.to_string(),
            })
        }
        match kind {
            "error" => parse("error", body).map(Message::Error),
            "health.get" => parse("health.get", body).map(Message::HealthGet),
            "health.status" => parse("health.status", body).map(Message::HealthStatus),
            "task.submit" => parse("task.submit", body).map(Message::TaskSubmit),
            "task.submitted" => parse("task.submitted", body).map(Message::TaskSubmitted),
            "task.brief" => parse("task.brief", body).map(Message::TaskBrief),
            "task.briefed" => {
                parse("task.briefed", body).map(|b| Message::TaskBriefed(Box::new(b)))
            }
            "run.get" => parse("run.get", body).map(Message::RunGet),
            "run.state" => parse("run.state", body).map(Message::RunState),
            "run.watch" => parse("run.watch", body).map(Message::RunWatch),
            "run.events" => parse("run.events", body).map(Message::RunEvents),
            "run.cancel" => parse("run.cancel", body).map(Message::RunCancel),
            "run.cancel_requested" => {
                parse("run.cancel_requested", body).map(Message::RunCancelRequested)
            }
            "run.answer" => parse("run.answer", body).map(Message::RunAnswer),
            "run.answered" => parse("run.answered", body).map(Message::RunAnswered),
            "approval.list" => parse("approval.list", body).map(Message::ApprovalList),
            "approval.pending" => parse("approval.pending", body).map(Message::ApprovalPending),
            "approval.decide" => parse("approval.decide", body).map(Message::ApprovalDecide),
            "approval.decided" => parse("approval.decided", body).map(Message::ApprovalDecided),
            "events.verify" => parse("events.verify", body).map(Message::EventsVerify),
            "events.verified" => parse("events.verified", body).map(Message::EventsVerified),
            "worker.hello" => parse("worker.hello", body).map(Message::WorkerHello),
            "worker.wake" => parse("worker.wake", body).map(Message::WorkerWake),
            "provider.add" => parse("provider.add", body).map(Message::ProviderAdd),
            "provider.added" => parse("provider.added", body).map(Message::ProviderAdded),
            "provider.list" => parse("provider.list", body).map(Message::ProviderList),
            "provider.listing" => parse("provider.listing", body).map(Message::ProviderListing),
            "provider.get" => parse("provider.get", body).map(Message::ProviderGet),
            "provider.state" => parse("provider.state", body).map(Message::ProviderState),
            "provider.set_enabled" => {
                parse("provider.set_enabled", body).map(Message::ProviderSetEnabled)
            }
            "provider.updated" => parse("provider.updated", body).map(Message::ProviderUpdated),
            "provider.remove" => parse("provider.remove", body).map(Message::ProviderRemove),
            "provider.removed" => parse("provider.removed", body).map(Message::ProviderRemoved),
            "provider.test" => parse("provider.test", body).map(Message::ProviderTest),
            "provider.tested" => parse("provider.tested", body).map(Message::ProviderTested),
            "model.enable" => parse("model.enable", body).map(Message::ModelEnable),
            "model.enabled" => parse("model.enabled", body).map(Message::ModelEnabled),
            "model.qualify" => parse("model.qualify", body).map(Message::ModelQualify),
            "model.qualified" => parse("model.qualified", body).map(Message::ModelQualified),
            "document.add" => parse("document.add", body).map(Message::DocumentAdd),
            "document.added" => parse("document.added", body).map(Message::DocumentAdded),
            "document.read_again" => {
                parse("document.read_again", body).map(Message::DocumentReadAgain)
            }
            "document.read" => parse("document.read", body).map(Message::DocumentRead),
            "inbox.add" => parse("inbox.add", body).map(Message::InboxAdd),
            "inbox.added" => parse("inbox.added", body).map(Message::InboxAdded),
            "document.list" => parse("document.list", body).map(Message::DocumentList),
            "document.listing" => parse("document.listing", body).map(Message::DocumentListing),
            "skill.import" => parse("skill.import", body).map(Message::SkillImport),
            "skill.imported" => parse("skill.imported", body).map(Message::SkillImported),
            "skill.list" => parse("skill.list", body).map(Message::SkillList),
            "skill.listing" => parse("skill.listing", body).map(Message::SkillListing),
            "skill.enable" => parse("skill.enable", body).map(Message::SkillEnable),
            "skill.enabled" => parse("skill.enabled", body).map(Message::SkillEnabled),
            "data_policy.get" => parse("data_policy.get", body).map(Message::DataPolicyGet),
            "data_policy.set" => parse("data_policy.set", body).map(Message::DataPolicySet),
            "data_policy.state" => parse("data_policy.state", body).map(Message::DataPolicyState),
            "watchlist.get" => parse("watchlist.get", body).map(Message::WatchlistGet),
            "watchlist.set" => parse("watchlist.set", body).map(Message::WatchlistSet),
            "watchlist.state" => parse("watchlist.state", body).map(Message::WatchlistState),
            "tool.list" => parse("tool.list", body).map(Message::ToolList),
            "tool.listing" => parse("tool.listing", body).map(Message::ToolListing),
            "provider.models" => parse("provider.models", body).map(Message::ProviderModels),
            "provider.model_list" => {
                parse("provider.model_list", body).map(Message::ProviderModelList)
            }
            "run.check" => parse("run.check", body).map(Message::RunCheck),
            "run.checked" => parse("run.checked", body).map(Message::RunChecked),
            "run.list" => parse("run.list", body).map(Message::RunList),
            "run.listing" => parse("run.listing", body).map(Message::RunListing),
            "artifact.list" => parse("artifact.list", body).map(Message::ArtifactList),
            "artifact.listing" => parse("artifact.listing", body).map(Message::ArtifactListing),
            "artifact.get" => parse("artifact.get", body).map(Message::ArtifactGet),
            "artifact.content" => parse("artifact.content", body).map(Message::ArtifactContent),
            "passage.get" => parse("passage.get", body).map(Message::PassageGet),
            "passage.text" => parse("passage.text", body).map(Message::PassageText),
            "account.add" => parse("account.add", body).map(Message::AccountAdd),
            "account.added" => parse("account.added", body).map(Message::AccountAdded),
            "account.list" => parse("account.list", body).map(Message::AccountList),
            "account.listing" => parse("account.listing", body).map(Message::AccountListing),
            "account.get" => parse("account.get", body).map(Message::AccountGet),
            "account.state" => parse("account.state", body).map(Message::AccountState),
            "account.remove" => parse("account.remove", body).map(Message::AccountRemove),
            "account.removed" => parse("account.removed", body).map(Message::AccountRemoved),
            "account.resume" => parse("account.resume", body).map(Message::AccountResume),
            "account.resumed" => parse("account.resumed", body).map(Message::AccountResumed),
            "agent.add" => parse("agent.add", body).map(Message::AgentAdd),
            "agent.added" => parse("agent.added", body).map(Message::AgentAdded),
            "agent.list" => parse("agent.list", body).map(Message::AgentList),
            "agent.listing" => parse("agent.listing", body).map(Message::AgentListing),
            "agent.get" => parse("agent.get", body).map(Message::AgentGet),
            "agent.state" => parse("agent.state", body).map(Message::AgentState),
            "agent.update" => parse("agent.update", body).map(Message::AgentUpdate),
            "agent.updated" => parse("agent.updated", body).map(Message::AgentUpdated),
            "agent.retire" => parse("agent.retire", body).map(Message::AgentRetire),
            "agent.retired" => parse("agent.retired", body).map(Message::AgentRetired),
            "grant.list" => parse("grant.list", body).map(Message::GrantList),
            "grant.listing" => parse("grant.listing", body).map(Message::GrantListing),
            "grant.revoke" => parse("grant.revoke", body).map(Message::GrantRevoke),
            "grant.revoked" => parse("grant.revoked", body).map(Message::GrantRevoked),
            "tool_server.add" => parse("tool_server.add", body).map(Message::ToolServerAdd),
            "tool_server.added" => parse("tool_server.added", body).map(Message::ToolServerAdded),
            "tool_server.list" => parse("tool_server.list", body).map(Message::ToolServerList),
            "tool_server.listing" => {
                parse("tool_server.listing", body).map(Message::ToolServerListing)
            }
            "tool_server.refresh" => {
                parse("tool_server.refresh", body).map(Message::ToolServerRefresh)
            }
            "tool_server.refreshed" => {
                parse("tool_server.refreshed", body).map(Message::ToolServerRefreshed)
            }
            "tool_server.remove" => {
                parse("tool_server.remove", body).map(Message::ToolServerRemove)
            }
            "tool_server.removed" => {
                parse("tool_server.removed", body).map(Message::ToolServerRemoved)
            }
            "tool.review" => parse("tool.review", body).map(Message::ToolReview),
            "tool.reviewed" => parse("tool.reviewed", body).map(Message::ToolReviewed),
            "memory.list" => parse("memory.list", body).map(Message::MemoryList),
            "memory.listing" => parse("memory.listing", body).map(Message::MemoryListing),
            "memory.keep" => parse("memory.keep", body).map(Message::MemoryKeep),
            "memory.kept" => parse("memory.kept", body).map(Message::MemoryKept),
            "memory.reject" => parse("memory.reject", body).map(Message::MemoryReject),
            "memory.rejected" => parse("memory.rejected", body).map(Message::MemoryRejected),
            "memory.correct" => parse("memory.correct", body).map(Message::MemoryCorrect),
            "memory.corrected" => parse("memory.corrected", body).map(Message::MemoryCorrected),
            "memory.propose_note" => {
                parse("memory.propose_note", body).map(Message::MemoryProposeNote)
            }
            "memory.note_proposed" => {
                parse("memory.note_proposed", body).map(Message::MemoryNoteProposed)
            }
            "routine.add" => parse("routine.add", body).map(Message::RoutineAdd),
            "routine.added" => parse("routine.added", body).map(Message::RoutineAdded),
            "routine.update" => parse("routine.update", body).map(Message::RoutineUpdate),
            "routine.updated" => parse("routine.updated", body).map(Message::RoutineUpdated),
            "routine.enable" => parse("routine.enable", body).map(Message::RoutineEnable),
            "routine.enabled" => parse("routine.enabled", body).map(Message::RoutineEnabled),
            "routine.disable" => parse("routine.disable", body).map(Message::RoutineDisable),
            "routine.disabled" => parse("routine.disabled", body).map(Message::RoutineDisabled),
            "routine.list" => parse("routine.list", body).map(Message::RoutineList),
            "routine.listing" => parse("routine.listing", body).map(Message::RoutineListing),
            "routine.get" => parse("routine.get", body).map(Message::RoutineGet),
            "routine.shown" => parse("routine.shown", body).map(Message::RoutineShown),
            "tool.disable" => parse("tool.disable", body).map(Message::ToolDisable),
            "tool.disabled" => parse("tool.disabled", body).map(Message::ToolDisabled),
            "tool.enable" => parse("tool.enable", body).map(Message::ToolEnable),
            "tool.enabled" => parse("tool.enabled", body).map(Message::ToolEnabled),
            "skill.write" => parse("skill.write", body).map(Message::SkillWrite),
            "skill.written" => parse("skill.written", body).map(Message::SkillWritten),
            "skill.trial" => parse("skill.trial", body).map(Message::SkillTrial),
            "plan.add" => parse("plan.add", body).map(Message::PlanAdd),
            "plan.added" => parse("plan.added", body).map(Message::PlanAdded),
            "plan.update" => parse("plan.update", body).map(Message::PlanUpdate),
            "plan.updated" => parse("plan.updated", body).map(Message::PlanUpdated),
            "plan.list" => parse("plan.list", body).map(Message::PlanList),
            "plan.listing" => parse("plan.listing", body).map(Message::PlanListing),
            "plan.get" => parse("plan.get", body).map(Message::PlanGet),
            "plan.shown" => parse("plan.shown", body).map(Message::PlanShown),
            "plan.start" => parse("plan.start", body).map(Message::PlanStart),
            "plan.started" => parse("plan.started", body).map(Message::PlanStarted),
            "plan.items_preview" => {
                parse("plan.items_preview", body).map(Message::PlanItemsPreview)
            }
            "plan.items_previewed" => {
                parse("plan.items_previewed", body).map(Message::PlanItemsPreviewed)
            }
            "plan.stop" => parse("plan.stop", body).map(Message::PlanStop),
            "plan.stopped" => parse("plan.stopped", body).map(Message::PlanStopped),
            "plan.retry" => parse("plan.retry", body).map(Message::PlanRetry),
            "plan.propose" => parse("plan.propose", body).map(Message::PlanPropose),
            "plan.retried" => parse("plan.retried", body).map(Message::PlanRetried),
            "plan.run.get" => parse("plan.run.get", body).map(Message::PlanRunGet),
            "plan.run.shown" => parse("plan.run.shown", body).map(Message::PlanRunShown),
            "backup.make" => parse("backup.make", body).map(Message::BackupMake),
            "backup.made" => parse("backup.made", body).map(Message::BackupMade),
            "backup.list" => parse("backup.list", body).map(Message::BackupList),
            "backup.listing" => parse("backup.listing", body).map(Message::BackupListing),
            "backup.verify" => parse("backup.verify", body).map(Message::BackupVerify),
            "backup.verified" => parse("backup.verified", body).map(Message::BackupVerified),
            "provider.resume" => parse("provider.resume", body).map(Message::ProviderResume),
            "provider.resumed" => parse("provider.resumed", body).map(Message::ProviderResumed),
            "credential.list" => parse("credential.list", body).map(Message::CredentialList),
            "credential.listing" => {
                parse("credential.listing", body).map(Message::CredentialListing)
            }
            "update.check" => parse("update.check", body).map(Message::UpdateCheck),
            "update.checked" => parse("update.checked", body).map(Message::UpdateChecked),
            "update.install" => parse("update.install", body).map(Message::UpdateInstall),
            "update.ready" => parse("update.ready", body).map(Message::UpdateReady),
            "update.get" => parse("update.get", body).map(Message::UpdateGet),
            "update.state" => parse("update.state", body).map(Message::UpdateState),
            "retention.get" => parse("retention.get", body).map(Message::RetentionGet),
            "retention.set" => parse("retention.set", body).map(Message::RetentionSet),
            "retention.state" => parse("retention.state", body).map(Message::RetentionState),
            "run.export" => parse("run.export", body).map(Message::RunExport),
            "run.exported" => parse("run.exported", body).map(Message::RunExported),
            "diagnostics.get" => parse("diagnostics.get", body).map(Message::DiagnosticsGet),
            "diagnostics.state" => parse("diagnostics.state", body).map(Message::DiagnosticsState),
            "database.check" => parse("database.check", body).map(Message::DatabaseCheck),
            "database.checked" => parse("database.checked", body).map(Message::DatabaseChecked),
            "relations.neighbourhood" => {
                parse("relations.neighbourhood", body).map(Message::RelationsNeighbourhood)
            }
            "relations.listing" => parse("relations.listing", body).map(Message::RelationsListing),
            "knowledge.entity_list" => {
                parse("knowledge.entity_list", body).map(Message::KnowledgeEntityList)
            }
            "knowledge.entity_listing" => {
                parse("knowledge.entity_listing", body).map(Message::KnowledgeEntityListing)
            }
            "knowledge.entity_show" => {
                parse("knowledge.entity_show", body).map(Message::KnowledgeEntityShow)
            }
            "knowledge.entity_shown" => {
                parse("knowledge.entity_shown", body).map(Message::KnowledgeEntityShown)
            }
            "knowledge.relation_list" => {
                parse("knowledge.relation_list", body).map(Message::KnowledgeRelationList)
            }
            "knowledge.relation_listing" => {
                parse("knowledge.relation_listing", body).map(Message::KnowledgeRelationListing)
            }
            "knowledge.relation_show" => {
                parse("knowledge.relation_show", body).map(Message::KnowledgeRelationShow)
            }
            "knowledge.relation_shown" => {
                parse("knowledge.relation_shown", body).map(Message::KnowledgeRelationShown)
            }
            "knowledge.schema_list" => {
                parse("knowledge.schema_list", body).map(Message::KnowledgeSchemaList)
            }
            "knowledge.schema_listing" => {
                parse("knowledge.schema_listing", body).map(Message::KnowledgeSchemaListing)
            }
            "knowledge.schema_add" => {
                parse("knowledge.schema_add", body).map(Message::KnowledgeSchemaAdd)
            }
            "knowledge.schema_added" => {
                parse("knowledge.schema_added", body).map(Message::KnowledgeSchemaAdded)
            }
            "knowledge.schema_enable" => {
                parse("knowledge.schema_enable", body).map(Message::KnowledgeSchemaEnable)
            }
            "knowledge.import_preview" => {
                parse("knowledge.import_preview", body).map(Message::KnowledgeImportPreview)
            }
            "knowledge.import_previewed" => {
                parse("knowledge.import_previewed", body).map(Message::KnowledgeImportPreviewed)
            }
            "knowledge.import" => parse("knowledge.import", body).map(Message::KnowledgeImport),
            "knowledge.imported" => {
                parse("knowledge.imported", body).map(Message::KnowledgeImported)
            }
            "knowledge.review" => parse("knowledge.review", body).map(Message::KnowledgeReview),
            "knowledge.review_listing" => {
                parse("knowledge.review_listing", body).map(Message::KnowledgeReviewListing)
            }
            "knowledge.decision_preview" => {
                parse("knowledge.decision_preview", body).map(Message::KnowledgeDecisionPreview)
            }
            "knowledge.decision_previewed" => {
                parse("knowledge.decision_previewed", body).map(Message::KnowledgeDecisionPreviewed)
            }
            "knowledge.confirm" => parse("knowledge.confirm", body).map(Message::KnowledgeConfirm),
            "knowledge.look" => parse("knowledge.look", body).map(Message::KnowledgeLook),
            "knowledge.correct" => parse("knowledge.correct", body).map(Message::KnowledgeCorrect),
            "knowledge.reject" => parse("knowledge.reject", body).map(Message::KnowledgeReject),
            "knowledge.decided" => parse("knowledge.decided", body).map(Message::KnowledgeDecided),
            "knowledge.merge" => parse("knowledge.merge", body).map(Message::KnowledgeMerge),
            "knowledge.merge_undo" => {
                parse("knowledge.merge_undo", body).map(Message::KnowledgeMergeUndo)
            }
            "knowledge.merged" => parse("knowledge.merged", body).map(Message::KnowledgeMerged),
            "knowledge.merge_reject" => {
                parse("knowledge.merge_reject", body).map(Message::KnowledgeMergeReject)
            }
            "knowledge.merge_proposal_rejected" => parse("knowledge.merge_proposal_rejected", body)
                .map(Message::KnowledgeMergeProposalRejected),
            "knowledge.related" => parse("knowledge.related", body).map(Message::KnowledgeRelated),
            "knowledge.related_listing" => {
                parse("knowledge.related_listing", body).map(Message::KnowledgeRelatedListing)
            }
            "source.add" => parse("source.add", body).map(Message::SourceAdd),
            "source.added" => {
                parse("source.added", body).map(|b| Message::SourceAdded(Box::new(b)))
            }
            "source.list" => parse("source.list", body).map(Message::SourceList),
            "source.listing" => parse("source.listing", body).map(Message::SourceListing),
            "source.get" => parse("source.get", body).map(Message::SourceGet),
            "source.shown" => {
                parse("source.shown", body).map(|b| Message::SourceShown(Box::new(b)))
            }
            "source.sync" => parse("source.sync", body).map(Message::SourceSync),
            "source.sync_started" => {
                parse("source.sync_started", body).map(Message::SourceSyncStarted)
            }
            "source.remove" => parse("source.remove", body).map(Message::SourceRemove),
            "source.removed" => parse("source.removed", body).map(Message::SourceRemoved),
            other => Err(ProtocolError::UnknownKind {
                kind: other.to_string(),
            }),
        }
    }
}

/// Body of `health.get`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealthGet {}

/// Body of `health.status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HealthStatus {
    /// Version of the engine that answered.
    pub version: String,
}

/// Body of `task.submit`: a task as `ctl task submit` reads it from a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskSubmit {
    pub goal: String,
    /// What code checks before the run may succeed (`required_receipts`, `required_artifacts`).
    #[serde(default)]
    pub acceptance: Value,
    /// The run configuration to pin (tools, classes, budgets, ...).
    pub config: Value,
    /// Unix milliseconds after which the run expires.
    #[serde(default)]
    pub deadline_at_ms: Option<i64>,
    /// The run this task follows up (T3.6b): a question about its work, or a new instruction
    /// in the same conversation. It must exist in the same workspace.
    #[serde(default)]
    pub follows: Option<String>,
}

/// Body of `task.submitted`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskSubmitted {
    pub run_id: String,
}

/// Body of `task.brief`: a task exactly as `task.submit` takes it. Core composes the brief from
/// it and from its own records; nothing is created (M3 T3.6b, ux.md §2.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskBrief {
    pub goal: String,
    #[serde(default)]
    pub acceptance: Value,
    pub config: Value,
    #[serde(default)]
    pub deadline_at_ms: Option<i64>,
    #[serde(default)]
    pub follows: Option<String>,
}

/// Body of `task.briefed`: what Core would make of the task if it were submitted now. Every
/// verdict comes from the rules a run meets (the data policy, the policy decision); it shows
/// authority, not a plan of steps: the model chooses its steps, and each is decided again when
/// it is proposed. A task Core would refuse gets the same error `task.submit` would give.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskBriefed {
    pub goal: String,
    /// The highest data class the run reads, `PUBLIC`…`SECRET`.
    pub data_class: String,
    /// Where data of that class may go under the workspace's data policy (`LOCAL`, `LAN`,
    /// `REMOTE`); empty for nowhere.
    pub data_localities: Vec<String>,
    /// The model the run would be pinned to, or `None` when the task names none.
    pub model: Option<BriefModel>,
    /// The skill the run would follow, as Core would pin it.
    pub skill: Option<BriefSkill>,
    /// The highest side-effect class the run may use, `R0`…`R4`.
    pub max_class: String,
    /// Each tool of the run's envelope, with the policy's decision for a call of it.
    pub tools: Vec<BriefTool>,
    /// Whether the agent may ask the person questions (`delego.ask_user`).
    pub asks_user: bool,
    /// What code checks before the run may succeed, as Core would store it.
    pub acceptance: Value,
    /// The limits the run would have (after the skill's caps).
    pub budgets: Value,
    pub deadline_at_ms: Option<i64>,
    /// The run the task would follow up, checked like `task.submit` checks it.
    pub follows: Option<String>,
}

/// The model of a brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefModel {
    /// A model script of a development build, which sends nothing anywhere.
    pub scripted: bool,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    /// The locality the user declared for the provider, if any.
    pub declared_locality: Option<String>,
    /// Where the context of its calls may go: the data policy and the provider's endpoint
    /// together. Empty when the calls would be refused.
    pub localities: Vec<String>,
    /// Why the calls would be refused (`SecretData`, `NoLocalityAllowed`), if they would.
    pub refused: Option<String>,
}

/// The skill of a brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefSkill {
    pub id: String,
    pub version: String,
    pub digest: String,
}

/// One tool of a brief's envelope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefTool {
    pub tool_id: String,
    /// `None` (with the fields below) when this build has no such tool: the model is not
    /// offered it.
    pub version: Option<String>,
    pub operation: Option<String>,
    /// `R0`…`R4`.
    pub class: Option<String>,
    /// The request itself leaves the machine.
    pub egress: bool,
    /// The policy decision for a call of this tool with no destination fixed yet, as runs
    /// record it (`decision` `ALLOW`, `REQUIRE_APPROVAL` or `DENY`, with its basis or reason),
    /// while the run has read only content Delego can vouch for.
    pub decision: Option<Value>,
    /// The same once the run has read content Delego cannot vouch for (it is tainted).
    pub decision_untrusted: Option<Value>,
}

/// Body of `run.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunGet {
    pub run_id: String,
}

/// Body of `run.state`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunState {
    pub run_id: String,
    /// The task's goal, as the user wrote it (T3.6).
    #[serde(default)]
    pub goal: String,
    pub status: String,
    pub waiting_reason: Option<String>,
    pub cancel_requested: bool,
    /// The payload of the run's latest status event: what it waits for, or how it ended.
    pub detail: Value,
    /// What the run pinned when it was created, as a screen shows it (T3.6): `skill` (`id`,
    /// `version`, `digest`; never the procedure text), `model` (`provider`, `model`,
    /// `protocol`), `data_class`, `max_class`, `tools`, `budgets`, `ask_user` (whether the
    /// agent may ask the person questions, T3.6b).
    #[serde(default)]
    pub pinned: Value,
    /// The run this run's task follows up, if any (T3.6b).
    #[serde(default)]
    pub follows: Option<String>,
    /// The runs whose tasks follow this one up, oldest first.
    #[serde(default)]
    pub follow_ups: Vec<String>,
    /// Whether its content (model answers, tool results, its questions and the person's answers)
    /// was deleted under retention (M7 T7.9); its events stay, without those payloads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_deleted: Option<ContentDeletedView>,
}

/// Body of `run.watch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunWatch {
    pub run_id: String,
    /// Only events after this global sequence number.
    #[serde(default)]
    pub after_gseq: i64,
}

/// One event as clients see it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventView {
    pub gseq: i64,
    pub seq: i64,
    pub kind: String,
    /// The payload, if still stored. Never contains secrets.
    pub payload: Option<Value>,
}

/// Body of `run.events`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunEvents {
    pub run_id: String,
    pub events: Vec<EventView>,
    /// True on the last message: the run finished.
    pub finished: bool,
}

/// Body of `run.cancel`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCancel {
    pub run_id: String,
}

/// Body of `run.cancel_requested`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCancelRequested {
    pub run_id: String,
}

/// Body of `run.answer`: the person's answer to the question of step `step_key`, the step the
/// run waits for (its `run.waiting` detail). Core records it only for that step (T3.6b).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunAnswer {
    pub run_id: String,
    pub step_key: String,
    pub answer: String,
}

/// Body of `run.answered`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunAnswered {
    pub run_id: String,
}

/// Body of `approval.list`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalList {}

/// One approval waiting for the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalView {
    pub approval_id: String,
    pub run_id: String,
    pub operation_id: String,
    pub expires_at_ms: i64,
    /// The action digest the approval binds to, from the approval's own record: 64 lowercase
    /// hexadecimal characters (M3 T3.4).
    pub digest: String,
    /// Why the policy asks for this approval: `SIDE_EFFECT` or `TAINTED_EGRESS` (T3.6).
    #[serde(default)]
    pub reason: Option<String>,
    /// Exactly what the approval authorises: tool, operation, class, destination, account,
    /// canonical arguments and action digest.
    pub subject: Value,
    /// Whether approving may also make a standing permission for any question this tool sends
    /// to its server (M5 T5.12; `security.md` §3, refinement 3, its one exception). Core sets
    /// it only for a read (R1) whose request leaves the machine, in a run that holds only
    /// `PUBLIC` data, with its server and address fixed.
    #[serde(default)]
    pub any_question: bool,
    /// The account or tool server the subject's `connection` names, as Core's records name it
    /// (M7 T7.2), so a confirmation names it as the person does. Core reads it by the subject's
    /// exact id, which it never gives to another account or server; `None` when the subject
    /// names none, names an id Core has no record of, or Core cannot read it now (the card and
    /// the confirmation then show the id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_name: Option<ConnectionNameView>,
    /// Why approving this would not run the action, so it needs a new approval (M7 T7.8): the
    /// tool it was asked for changed since (another version, class or egress; after an update,
    /// say). Core refuses to approve it; denying it closes it. `None` when it can be approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_new_approval: Option<String>,
}

/// An account or a tool server by the name the person gave it (M7 T7.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectionNameView {
    /// `ACCOUNT` or `TOOL_SERVER`.
    pub kind: String,
    pub name: String,
    /// The person has removed it, before or after the approval was asked for. A name is unique
    /// only among the active ones, so a removed one is said to be removed.
    pub removed: bool,
}

/// Body of `approval.pending`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPending {
    pub approvals: Vec<ApprovalView>,
}

/// The user's answer to an approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalAnswer {
    Approve,
    Deny,
}

/// Body of `approval.decide`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalDecide {
    pub approval_id: String,
    /// The digest the desktop's native confirmation showed for this approval (ADR-012, M3
    /// T3.4). An approval is recorded only when it equals the approval's digest; a denial needs
    /// none. Absent from `ctl` in development builds.
    #[serde(default)]
    pub confirmed_digest: Option<String>,
    pub decision: ApprovalAnswer,
    /// With approve: also allow the same action without asking for this many days (7, 30 or
    /// 90), a standing grant made from the approval's record (M5 T5.17). The native
    /// confirmation shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_days: Option<u32>,
    /// With `grant_days`: what the standing permission fixes. Absent, the same action, every
    /// argument as approved (T5.17). `any_question` (M5 T5.12): the same tool, server and
    /// address, no argument fixed, usable only while a run holds `PUBLIC` data; Core makes it
    /// only for an approval that offers it ([`ApprovalView::any_question`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_scope: Option<GrantScope>,
}

/// What a standing permission made with an approval fixes (M5 T5.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrantScope {
    /// The same action: tool, operation, account, destination and every argument (T5.17).
    SameAction,
    /// Any question to the same server: tool, operation, server and address; no argument is
    /// fixed, and only a run that holds `PUBLIC` data may use it.
    AnyQuestion,
}

/// Body of `approval.decided`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalDecided {
    pub approval_id: String,
    pub decision: ApprovalAnswer,
    /// The standing grant made with the approval, if one was asked for (M5 T5.17).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_id: Option<String>,
}

/// Body of `grant.list` (M5 T5.17): no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantList {}

/// A standing grant as the person sees it (M5 T5.17): what it lets run without asking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantView {
    pub grant_id: String,
    pub tool_id: String,
    pub operation: String,
    /// The account it is fixed to, if any.
    #[serde(default)]
    pub connection_id: Option<String>,
    /// The destination it is fixed to, if any.
    #[serde(default)]
    pub destination: Option<String>,
    /// Each fixed argument: `{"name", "equals"}` or `{"name", "at_most"}`.
    pub bounds: Value,
    /// The highest data class it covers.
    pub data_class: String,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    #[serde(default)]
    pub revoked_at_ms: Option<i64>,
    /// How many dispatches it allowed.
    pub uses: u32,
}

/// Body of `grant.listing`: every grant of the workspace, active, expired or revoked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantListing {
    pub grants: Vec<GrantView>,
}

/// Body of `grant.revoke`: only the grant. Revoking withdraws the standing permission; it
/// narrows what may run, so it needs no native confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantRevoke {
    pub grant_id: String,
}

/// Body of `grant.revoked`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantRevoked {
    pub grant_id: String,
}

/// Body of `tool_server.add` (M5 T5.11; `security.md` §10): a person adds a remote MCP tool
/// server by its address; Core discovers it at once and lists its tools for review. It widens
/// where workspace data may go, so the desktop's native confirmation completes it (ADR-012
/// amendment); `ctl` adds one only in development builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerAdd {
    /// Chosen by the person: lowercase letters, digits and `-`, at most 16; part of tool ids.
    pub name: String,
    /// The server's MCP endpoint: `https://`.
    pub url: String,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// One tool of a tool server, as listed and as reviewed. The description, schema and
/// annotations are the server's own: untrusted data, never instructions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ServerToolView {
    /// `mcp.<server name>.<tool name>`.
    pub tool_id: String,
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
    /// What a review fixes: the tool's name, description and input schema.
    pub digest: String,
    /// `UNREVIEWED`, `APPROVED` (usable), `REFUSED`, `CHANGED` (approved for another digest)
    /// or `GONE` (no longer listed).
    pub status: String,
    /// From the person's approval: `R1`, `R2` or `R3`.
    pub class: Option<String>,
    pub egress: Option<bool>,
    /// What the model is told the tool does.
    pub reviewed_description: Option<String>,
    /// The closed schema Delego validates arguments with.
    pub reviewed_schema: Option<Value>,
    pub reviewed_at_ms: Option<i64>,
}

/// A tool server: the connection the person added, and what the server says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerView {
    pub server_id: String,
    pub name: String,
    pub url: String,
    /// `LOCAL`, `LAN` or `REMOTE`, from the address connected to.
    pub locality: String,
    /// The server's self-reported name: a label, never its identity.
    pub label: String,
    pub protocol_version: String,
    pub added_at_ms: i64,
    pub checked_at_ms: Option<i64>,
    pub tools: Vec<ServerToolView>,
}

/// Body of `tool_server.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerAdded {
    pub server: ToolServerView,
}

/// Body of `tool_server.list`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerList {}

/// Body of `tool_server.listing`: the active tool servers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerListing {
    pub servers: Vec<ToolServerView>,
}

/// Body of `tool_server.refresh`: lists the server's tools again; a changed tool is blocked
/// until it is reviewed again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerRefresh {
    pub server_id: String,
}

/// Body of `tool_server.refreshed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerRefreshed {
    pub server: ToolServerView,
}

/// Body of `tool_server.remove`: it narrows, so it needs no confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerRemove {
    pub server_id: String,
}

/// Body of `tool_server.removed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolServerRemoved {
    pub server_id: String,
    pub name: String,
}

/// A person's decision on one tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolDecision {
    Approve,
    Refuse,
}

/// Body of `tool.review` (M5 T5.11). Approving names the digest the person saw and the class
/// they chose; it widens what agents may do, so the desktop's native confirmation completes it.
/// Refusing narrows and needs neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolReview {
    pub server_id: String,
    pub tool: String,
    pub decision: ToolDecision,
    /// With approve: the digest of the tool as the person saw it listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// With approve: `R1` (reads only), `R2` (writes inside Delego) or `R3` (acts outside
    /// Delego). Never taken from the server's annotations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// With approve: what the model is told, in place of the server's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `tool.reviewed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolReviewed {
    pub server: ToolServerView,
}

/// One version of a curated memory item (M5 T5.7, ADR-017; architecture.md §13.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryItemView {
    /// This version's id.
    pub memory_item_id: String,
    /// The item, across its versions.
    pub memory_id: String,
    pub version: u32,
    /// Exactly what was proposed, or what the person corrected it to.
    pub statement: String,
    /// The passages it rests on: `{"source_id", "passage"}`.
    pub sources: Value,
    pub data_class: String,
    /// The run whose model proposed it.
    pub proposed_by_run: Option<String>,
    /// Whether that run was tainted when it proposed it.
    pub tainted: bool,
    /// `PROPOSED`, `KEPT`, `REJECTED`, `SUPERSEDED`, `EXPIRED` (a kept item past its expiry) or
    /// `REVIEW` (a kept item resting on a document that has a newer version, or is removed,
    /// which no decision on it was shown).
    pub status: String,
    pub decided_by: Option<String>,
    pub decided_at_ms: Option<i64>,
    pub expires_at_ms: Option<i64>,
    /// The version this one corrected.
    pub supersedes: Option<String>,
    pub created_at_ms: i64,
    /// The plan step's note it comes from, when the person proposed one (M6 T6.8): its words
    /// are that step's model's, and `proposed_by_run` is the run that wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<MemoryNoteView>,
    /// A proposed or kept item (M9 T9.8): for each document it rests on that has a newer version
    /// no decision on it was shown, that newest version. A kept one is then in `REVIEW`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    /// A proposed or kept item (M9 T9.8): each document it rests on removed now, unseen by the
    /// person for it. A kept one is then in `REVIEW`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<DocumentRemovalView>,
}

/// The note a memory item comes from (M6 T6.8): its plan run, its number there and its step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryNoteView {
    pub plan_run_id: String,
    pub seq: i64,
    pub step: String,
    /// Whether the note itself was deleted under retention (M7 T7.9): the item keeps its words.
    #[serde(default)]
    pub source_deleted: bool,
}

/// Body of `memory.list`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryList {}

/// Body of `memory.listing`: every version of every item of the workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryListing {
    pub items: Vec<MemoryItemView>,
}

/// Body of `memory.keep`: the person keeps an item (proposed, or kept again after a review),
/// optionally until a time. It reaches later model calls as the person's statement, so the
/// desktop's native confirmation completes it (M5 T5.8; Silviu, 21 Nov 2026); `ctl` keeps one
/// only in development builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryKeep {
    pub memory_item_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    /// The newer document versions and the removals the confirmation showed (the item's
    /// `newer_versions` and `removals`): the decision covers these and no other (M9 T9.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `memory.kept`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryKept {
    pub item: MemoryItemView,
}

/// Body of `memory.reject`: it narrows what later runs are told, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryReject {
    pub memory_item_id: String,
}

/// Body of `memory.rejected`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryRejected {
    pub item: MemoryItemView,
}

/// Body of `memory.correct`: a new version with the person's statement, kept; the old version
/// is superseded. The same rule as [`MemoryKeep`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryCorrect {
    pub memory_item_id: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    /// The newer document versions and the removals the confirmation showed (the item's
    /// `newer_versions` and `removals`): the decision covers these and no other (M9 T9.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `memory.corrected`: the new version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryCorrected {
    pub item: MemoryItemView,
}

/// Body of `memory.propose_note` (M6 T6.8; Silviu, 6 Dec 2026): the person proposes a plan
/// step's observation as a memory candidate, with exactly its text. It only proposes: the item
/// is kept only through `memory.keep`, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryProposeNote {
    pub plan_run_id: String,
    /// The note's number in its plan run.
    pub seq: i64,
}

/// Body of `memory.note_proposed`: the candidate, PROPOSED (or the one the note already became).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryNoteProposed {
    pub item: MemoryItemView,
}

/// What one version of a routine says (M5 T5.9; architecture.md §14): the task each firing
/// creates, when it fires and its policies. The authority comes from the agent, as for a task
/// from the desktop: `config` holds the person's choices only (model, data class, lower limits).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineDefinition {
    pub name: String,
    /// The agent each firing's task follows, at its current version. Empty, with no goal, config
    /// or acceptance, for a routine that syncs a source.
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub goal: String,
    /// The person's choices for each firing's task, as `task.submit` takes them from the
    /// desktop, without `agent` (the routine names it).
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub acceptance: Value,
    /// `{"every": "day", "at": "HH:MM"}` or `{"every": "week", "on": "monday", "at": "HH:MM"}`.
    pub trigger: Value,
    /// An IANA time zone name, as `Europe/Brussels`.
    pub time_zone: String,
    /// `SKIP` (the default: a missed firing is recorded, nothing runs) or `LATEST_ONCE` (the
    /// latest missed firing runs once, late).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed: Option<String>,
    /// How many times a failed task is tried again, 15 minutes apart: 0 (the default) to 3.
    #[serde(default)]
    pub retries: u32,
    /// `NEW`: each firing names the inbox files new since the routine was enabled or last named
    /// files, up to 20, and creates no task when none is new (M5 T5.10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbox: Option<String>,
    /// The source each firing syncs instead of creating a task (M9 T9.7; ADR-036, 10). Such a
    /// routine names no agent, goal, config or acceptance, retries nothing and reads no inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_source_id: Option<String>,
}

/// One version of a routine as clients see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineView {
    pub routine_id: String,
    pub version: u32,
    pub name: String,
    pub agent_id: String,
    /// The agent's version this routine version was written with.
    pub agent_version: u32,
    pub goal: String,
    pub config: Value,
    pub acceptance: Value,
    pub trigger: Value,
    pub time_zone: String,
    /// `SKIP`: a firing while the routine's previous task runs creates none.
    pub overlap: String,
    pub missed: String,
    pub retries: u32,
    /// `NEW`: it reads the inbox's new files.
    pub inbox: Option<String>,
    /// `DRAFT`, `ENABLED`, `PAUSED`, `NEEDS_REVIEW` (its agent changed after it was enabled)
    /// or `SUPERSEDED`.
    pub status: String,
    pub status_reason: Option<String>,
    pub enabled_by: Option<String>,
    pub enabled_at_ms: Option<i64>,
    /// For the enabled version: its next firing, UTC.
    pub next_firing_ms: Option<i64>,
    /// The same instant in the routine's zone, RFC 9557.
    pub next_firing_local: Option<String>,
    pub created_at_ms: i64,
    /// The tools its task resolved to when this version was written (fourth independent
    /// review, 28 Nov 2026): what enabling it shows, and all a firing may use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<PlanToolView>,
    /// The source each firing syncs instead of creating a task (M9 T9.7): its agent is then
    /// empty, at version 0, and its goal empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_source_id: Option<String>,
}

/// One firing: what became of one scheduled instant of one version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FiringView {
    pub routine_id: String,
    pub version: u32,
    pub scheduled_at_ms: i64,
    /// The instant in the routine's zone, RFC 9557.
    pub local_time: String,
    /// `ON_TIME`, `LATE` (a missed firing run once, late), `MISSED`, `OVERLAP`, `REFUSED` or
    /// `NOTHING_NEW` (no new inbox file to read).
    pub outcome: String,
    pub reason: Option<String>,
    /// The inbox files it named.
    pub inputs: Vec<String>,
    pub task_id: Option<String>,
    /// The task's runs, oldest first: the first, then each retry.
    pub runs: Vec<String>,
    pub latest_run_status: Option<String>,
    pub attempts: u32,
    pub retry_at_ms: Option<i64>,
    pub decided_at_ms: i64,
    /// The sync it began, for a routine that syncs a source (M9 T9.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_id: Option<String>,
}

/// Body of `routine.add`: version 1, a draft. Nothing fires until it is enabled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineAdd {
    pub routine: RoutineDefinition,
}

/// Body of `routine.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineAdded {
    pub routine: RoutineView,
}

/// Body of `routine.update`: the next version, a draft; the version running goes on until the
/// new one is enabled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineUpdate {
    pub routine_id: String,
    pub routine: RoutineDefinition,
}

/// Body of `routine.updated`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineUpdated {
    pub routine: RoutineView,
}

/// Body of `routine.enable`: the person lets the latest version run unattended. Its tasks send
/// workspace data to the agent's model with no one watching, so the desktop's native
/// confirmation completes it (Silviu, 21 Nov 2026); `ctl` enables only in development builds.
/// Read-only only in M5: an agent whose tools go above R2 cannot be enabled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineEnable {
    pub routine_id: String,
    pub version: u32,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `routine.enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineEnabled {
    pub routine: RoutineView,
}

/// Body of `routine.disable`: pauses the routine. It narrows, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineDisable {
    pub routine_id: String,
}

/// Body of `routine.disabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineDisabled {
    pub routine: RoutineView,
}

/// Body of `routine.list`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineList {}

/// Body of `routine.listing`: every version of every routine of the workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineListing {
    pub routines: Vec<RoutineView>,
}

/// Body of `routine.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineGet {
    pub routine_id: String,
}

/// Body of `routine.shown`: every version, and the latest firings, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineShown {
    pub versions: Vec<RoutineView>,
    pub firings: Vec<FiringView>,
}

/// One step of a plan as the person writes it (M6 T6.1; ADR-034). The authority comes from the
/// agent, as for a task from the desktop: `config` holds the person's choices only (model, data
/// class, lower limits), never tools, an agent or a plan step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStepDefinition {
    /// Lower-case letters, digits and `-`, unique in the plan.
    pub key: String,
    /// The agent the step's task follows, at its current version.
    pub agent_id: String,
    pub goal: String,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub acceptance: Value,
    /// The steps that must succeed before this one starts.
    #[serde(default)]
    pub waits_for: Vec<String>,
    /// The outputs it takes from earlier steps, each given as the exact version that step wrote.
    #[serde(default)]
    pub inputs: Vec<PlanInput>,
    /// The artifact paths it owns.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// The steps it checks, as their coordinator (M6 T6.4): each one it waits for directly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coordinates: Vec<String>,
    /// Its brief runs over each of these items, each item its own task (M6 T6.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_out: Option<PlanFanOut>,
}

/// A step's fan-out (M6 T6.6): the same brief over each item, each item its own task and runs,
/// at most three at once. An item reaches its run only as data, never inside the brief. Each
/// item owns the step's outputs with `{n}` as its number; a step that waits for the fan-out
/// takes an output with `{n}` from every item, in item order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanFanOut {
    /// The items, in order: item n is the n-th.
    pub items: Vec<String>,
    /// The most items it may have, those its coordinator adds included.
    pub max_items: u32,
    /// Its items are the documents a sync added or changed, the sync named when the plan starts
    /// (M9 T9.8); the version lists none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_sync: bool,
}

/// An output a step takes from an earlier step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub step: String,
    pub path: String,
}

/// A plan's limits across all its steps' runs. Each step's run is given at most what the plan
/// has not yet given its other steps' runs, so the plan never spends more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanLimitsView {
    pub model_calls: u32,
    pub total_tokens: u64,
    pub rework_rounds: u32,
    pub deadline_ms: i64,
}

/// What one version of a plan says, as the person writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanDefinition {
    pub name: String,
    pub steps: Vec<PlanStepDefinition>,
    pub limits: PlanLimitsView,
}

/// A tool a plan step may use, as its version recorded it: its version, its class, whether its
/// request leaves this computer, and the one destination of the account or server it acts on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanToolView {
    pub tool_id: String,
    pub version: String,
    pub class: String,
    pub egress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
}

/// One step of a plan version as clients see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStepView {
    pub key: String,
    pub agent_id: String,
    /// The agent's version this plan version was written with.
    pub agent_version: u32,
    pub goal: String,
    pub config: Value,
    pub acceptance: Value,
    pub waits_for: Vec<String>,
    pub inputs: Vec<PlanInput>,
    pub outputs: Vec<String>,
    /// The steps it checks, as their coordinator (M6 T6.4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coordinates: Vec<String>,
    /// The tools its task resolved to when this version was written, each with its class: what
    /// a run's native confirmation shows, and all a run of this version lets the step use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<PlanToolView>,
    /// Its brief runs over each of these items, each item its own task (M6 T6.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_out: Option<PlanFanOut>,
    /// Who wrote its task, when an agent did (T7.2's independent review, finding 2): the
    /// version's proposer, or, in the person's own version, the agent whose proposal had this
    /// task word for word. `None`: the person's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_by: Option<PlanOriginView>,
    /// Who wrote one of its fan-out items, when an agent did, as `goal_by`: they reach a run
    /// only as data, but the window shows them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_by: Option<PlanOriginView>,
}

/// One version of a plan as clients see it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanView {
    pub plan_id: String,
    pub version: u32,
    pub name: String,
    pub steps: Vec<PlanStepView>,
    pub limits: PlanLimitsView,
    pub created_at_ms: i64,
    /// Who proposed it, when it was not the person (M6 T6.7). Its goals are then a model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PlanOriginView>,
    /// Who wrote its name, when an agent did (T7.2's independent review, finding 2): as each
    /// step's `goal_by`. A version the person saved from a proposed one keeps the proposer's
    /// words where they were left word for word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_by: Option<PlanOriginView>,
}

/// Who proposed a plan version other than the person (M6 T6.7): a planning agent's run, from
/// the person's goal (`PLANNER`, `run_id`), or a coordinator step, as a change, in a run of an
/// earlier version (`COORDINATOR`, `plan_run_id`, `step`, `run_id`). It is a draft like any
/// version: nothing runs until the person approves a run of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanOriginView {
    /// `PLANNER` or `COORDINATOR`.
    pub by: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
}

/// Body of `plan.propose` (M6 T6.7; Silviu, 5 Dec 2026): the person saves a planning agent's
/// run's proposal as a new plan, a draft, checked by Core as any version. Answered with
/// `plan.added`. `config` holds the person's choices for every step that names none: a
/// `model` (`{"provider", "model"}`), and in development builds a `model_script`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanPropose {
    pub run_id: String,
    #[serde(default)]
    pub config: Value,
}

/// The exact version of an output a step owns, recorded when the step succeeded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanOutputView {
    pub path: String,
    pub artifact_id: String,
    pub version: u32,
    pub sha256: String,
    pub data_class: String,
}

/// A step of a plan run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRunStepView {
    pub key: String,
    /// `PENDING`, `RUNNING`, `SUCCEEDED`, `FAILED` or `STOPPED`.
    pub status: String,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    /// Its run may act outside Delego: it runs alone.
    pub acts_outside: bool,
    pub outputs: Vec<PlanOutputView>,
    /// Its task's runs, oldest first: the first, then each try again. A fan-out step's are its
    /// items' runs, item after item.
    pub runs: Vec<String>,
    pub latest_run_status: Option<String>,
    /// A fan-out step's items, in order (M6 T6.6); none for any other step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PlanItemView>,
}

/// An item of a plan run's fan-out step (M6 T6.6). Its text is the plan's; or, given by a sync
/// (M9 T9.8), it names a document of a repository, path included; or, when a coordinator added it
/// (`added_by` is that step's key), text the coordinator's model wrote. Only the plan's is the
/// person's text: the window shows the others in the untrusted voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanItemView {
    pub item: u32,
    pub text: String,
    /// `plan`; `sync:<sync id>` for a document a sync gave (M9 T9.8); or the key of the
    /// coordinator step that added it.
    pub added_by: String,
    /// `PENDING`, `RUNNING`, `SUCCEEDED`, `FAILED`, `STOPPED` or `REWORK`.
    pub status: String,
    pub reason: Option<String>,
    pub task_id: Option<String>,
    pub outputs: Vec<PlanOutputView>,
    /// Its task's runs, oldest first.
    pub runs: Vec<String>,
    pub latest_run_status: Option<String>,
}

/// A note a step's run posted (M6 T6.3), as clients see it: text the run's model wrote,
/// information for the other steps, never an instruction. The window shows it in the untrusted
/// voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanNoteView {
    pub seq: i64,
    pub step: String,
    pub run_id: String,
    /// `OBSERVATION`, `QUESTION` or `BLOCKER`.
    pub kind: String,
    pub text: String,
    /// `{"source_id", "passage"}`, for an observation that rests on one.
    pub passage: Option<Value>,
    pub data_class: String,
    pub created_at_ms: i64,
}

/// An issue a coordinator found (M6 T6.4): text its model wrote, shown in the untrusted voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanIssueView {
    /// `<step>-<round>-<n>`, or `<step>.<item>-<round>-<n>` for an item's (M6 T6.6).
    pub id: String,
    pub step: String,
    /// The item of a fan-out step it concerns (M6 T6.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    pub round: i64,
    pub text: String,
    pub resolved: bool,
    /// The class of the coordinator's run that wrote it.
    pub data_class: String,
}

/// A coordinator's move (M6 T6.4), as Core recorded it once the ledger had checked it against
/// the plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanMoveView {
    pub seq: i64,
    /// The coordinator step that made it.
    pub by_step: String,
    /// `REWORK`, `MARK`, `STOP`, `NEXT`, `ADD_ITEM` (M6 T6.6) or `PROPOSE` (M6 T6.7).
    pub kind: String,
    /// The step or the issue it concerns.
    pub target: Option<String>,
    /// For a rework, the issues' ids (and the item, for a fan-out's); for a mark, `resolved`;
    /// for a stop, its model's reason and the runs it cancelled; for an added item, its number
    /// and its text, which its model wrote.
    pub detail: Value,
}

/// A change a coordinator proposed to its plan (M6 T6.7): `PENDING` until Core checked it, then
/// `SAVED` as the plan's next `version` (a draft) or `REFUSED` with Core's `reason`, which may
/// quote the text its model wrote. The run it was proposed in never changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanProposalView {
    pub seq: i64,
    pub by_step: String,
    pub run_id: String,
    pub status: String,
    pub version: Option<u32>,
    pub reason: Option<String>,
}

/// A run of a plan version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRunView {
    pub plan_run_id: String,
    pub plan_id: String,
    pub version: u32,
    /// `RUNNING`, `WAITING` (a step failed or a limit was spent: the person decides),
    /// `STOPPED` or `SUCCEEDED`.
    pub status: String,
    pub status_reason: Option<String>,
    pub approved_by: String,
    pub started_at_ms: i64,
    pub deadline_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub steps: Vec<PlanRunStepView>,
    /// Its notes, in the order they were posted (M6 T6.5): given by `plan.run.shown` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<PlanNoteView>,
    /// The issues its coordinators found, in order: given by `plan.run.shown` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<PlanIssueView>,
    /// Its coordinators' moves, in order: given by `plan.run.shown` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<PlanMoveView>,
    /// The changes its coordinators proposed (M6 T6.7), in order: given by `plan.run.shown` only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposals: Vec<PlanProposalView>,
    /// Whether its notes were deleted under retention (M7 T7.9): given by `plan.run.shown` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes_deleted: Option<ContentDeletedView>,
}

/// Body of `plan.add`: version 1. Nothing runs until the person approves a run of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanAdd {
    pub plan: PlanDefinition,
}

/// Body of `plan.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanAdded {
    pub plan: PlanView,
}

/// Body of `plan.update`: the next version; a run of an earlier version goes on as approved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanUpdate {
    pub plan_id: String,
    pub plan: PlanDefinition,
}

/// Body of `plan.updated`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanUpdated {
    pub plan: PlanView,
}

/// Body of `plan.list`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanList {}

/// Body of `plan.listing`: every plan's summary, and the latest plan runs, newest first, as
/// many as fit far below one message's limit (fifth and sixth independent reviews).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanListing {
    pub plans: Vec<PlanSummaryView>,
    pub runs: Vec<PlanRunView>,
}

/// A plan as the list of plans names it (sixth independent review, 29 Nov 2026): its latest
/// version's number, name and number of steps; its steps come with `plan.get`, so the list stays
/// small however many plans there are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanSummaryView {
    pub plan_id: String,
    pub version: u32,
    pub name: String,
    pub steps: u32,
    pub created_at_ms: i64,
}

/// Body of `plan.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanGet {
    pub plan_id: String,
}

/// Body of `plan.shown`: the plan's latest versions, oldest first, and its latest runs, newest
/// first, as many as fit far below one message's limit (its latest version and latest run
/// always); a run's notes, issues and moves come with `plan.run.get`, which reads any run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanShown {
    pub versions: Vec<PlanView>,
    pub runs: Vec<PlanRunView>,
}

/// Body of `plan.start`: the person approves a run of the latest version (ADR-034). Its steps'
/// tasks send workspace data to their agents' models, so the desktop's native confirmation
/// completes it; `ctl` starts one only in development builds. It approves no action: each
/// step's actions are decided by the policy as for any run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStart {
    pub plan_id: String,
    pub version: u32,
    /// The sync whose added and changed documents its fan-outs over a sync take as items (M9
    /// T9.8); none for a plan without such a fan-out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_id: Option<String>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `plan.started`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStarted {
    pub run: PlanRunView,
}

/// Body of `plan.items_preview` (M9 T9.8): the items a start of this version with this sync would
/// give its fan-outs over a sync, as the native confirmation shows them. Starts nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanItemsPreview {
    pub plan_id: String,
    pub version: u32,
    pub sync_id: String,
}

/// Body of `plan.items_previewed`: the sync, and each step's items from it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanItemsPreviewed {
    pub sync: PlanSyncView,
    pub steps: Vec<PlanStepItemsView>,
}

/// A sync a plan's fan-out takes its items from (M9 T9.8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanSyncView {
    pub sync_id: String,
    /// Of its source, from 1.
    pub number: u32,
    /// Its source's name, the person's words.
    pub source: String,
    pub data_class: String,
    pub ended_at_ms: i64,
}

/// A step's items from a sync, in order: one per document it added or changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStepItemsView {
    pub step: String,
    pub items: Vec<String>,
}

/// Body of `plan.stop`: stops a plan run and cancels its steps' runs. Stopping is always
/// allowed, from any client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStop {
    pub plan_run_id: String,
}

/// Body of `plan.stopped`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanStopped {
    pub run: PlanRunView,
}

/// Body of `plan.retry`: the person tries a failed step again, in a plan run that waits: a new
/// run of the step's own task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRetry {
    pub plan_run_id: String,
    pub step: String,
}

/// Body of `plan.retried`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRetried {
    pub run: PlanRunView,
}

/// Body of `plan.run.get` (M6 T6.5; fourth independent review, 28 Nov 2026): one run of a plan,
/// with its notes, the issues its coordinators found and their moves. One run's answer fits a
/// frame: the ledger bounds its notes and issues; `plan.get` gives the runs without them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRunGet {
    pub plan_run_id: String,
}

/// Body of `plan.run.shown`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanRunShown {
    pub run: PlanRunView,
}

/// One backup (M7 T7.3, architecture.md §11.4): when it was made, where, its size, and whether
/// it verified against its manifest when last checked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupView {
    pub backup_id: String,
    /// `DAILY`, `REQUESTED`, `BEFORE_UPDATE` or `BEFORE_MIGRATION`.
    pub kind: String,
    /// In Delego's data folder (`backups`), or in a folder the person chose ("Back up to…"),
    /// where it holds the documents in clear.
    pub in_data_folder: bool,
    /// Its folder. The desktop's WebView is given only the folder's own name, never a path
    /// (security.md §7).
    pub folder: String,
    pub made_at_ms: i64,
    /// The files it holds, its manifest included.
    pub files: u64,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at_ms: Option<i64>,
    /// What differed from its manifest when it was last checked; empty: it verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problems: Option<Vec<String>>,
}

/// Body of `backup.make`: a backup now (M7 T7.3), in the data folder, or in the folder `to`
/// names (a full path, outside the data folder). The desktop's shell sends `to` from the
/// Windows folder dialog; the WebView never names a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupMake {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Body of `backup.made`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupMade {
    pub backup: BackupView,
}

/// Body of `backup.list`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupList {}

/// An automatic backup that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupFailure {
    pub at_ms: i64,
    pub reason: String,
}

/// Body of `backup.listing`: the backups not removed, newest first (at most 50), and the last
/// automatic one that failed, until one succeeds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupListing {
    pub backups: Vec<BackupView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_failure: Option<BackupFailure>,
}

/// Body of `backup.verify`: checks a backup against its manifest, by its id (one Delego made) or
/// by its folder (a full path; `ctl` only). Exactly one of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupVerify {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// Body of `backup.verified`: whether every file the manifest lists is there, unchanged, and
/// nothing else is; what differs; and the backup as now recorded, when Delego made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupVerified {
    pub ok: bool,
    pub problems: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<BackupView>,
}

/// Body of `provider.resume` (M7 T7.4): the person stored the provider's key again, so the runs
/// waiting for it (`PROVIDER_UNAVAILABLE`, the provider refused its key or it was not stored) go
/// on. The key itself never crosses the pipe. A disabled provider's runs stay waiting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderResume {
    pub provider_id: String,
}

/// Body of `provider.resumed`: the runs queued again, each to make the same model call once more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderResumed {
    pub provider_id: String,
    pub requeued_runs: Vec<String>,
}

/// Body of `credential.list` (M7 T7.4): which keys and tokens Delego needs, and whether each is
/// stored on this computer (after a restore on another one, none is: Q15).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialList {}

/// One key or token Delego needs: never its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialView {
    /// `PROVIDER` (a model provider's key) or `ACCOUNT` (an account's token).
    pub kind: String,
    /// The provider's or the account's id.
    pub id: String,
    /// The name the person gave it.
    pub name: String,
    /// The name it is stored under in Credential Manager.
    pub credential_ref: String,
    /// `STORED`, `MISSING`, or `UNREADABLE` (Credential Manager could not be read).
    pub status: String,
}

/// Body of `credential.listing`: providers first, then accounts, each by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CredentialListing {
    pub credentials: Vec<CredentialView>,
}

/// Body of `update.check` (M7 T7.8, ADR-030): Core copies the file at `path` (a full path, from
/// the shell's Windows open dialog; the WebView never names one) into `<data folder>\updates`,
/// checks the copy (`delego_package::check_package`) against the key this build trusts and the
/// version it runs, and takes the installer out of it. Only the copy is ever used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateCheck {
    pub path: String,
}

/// Body of `update.checked`: the package was accepted. Everything here is from its signed
/// manifest or from the running build, never from the file's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateChecked {
    /// Names this check: `update.install` installs only what it accepted.
    pub update_id: String,
    /// The version the package holds.
    pub version: String,
    /// The version Core runs.
    pub running_version: String,
    pub installer_bytes: u64,
    /// SHA-256 of the installer, lowercase hex.
    pub installer_sha256: String,
    /// The key the package's signature verified with: `RELEASE` (Delego's) or `TEST` (a
    /// development build's test key).
    pub signed_with: String,
}

/// Body of `update.install`: installs what `update.check` accepted, exactly: the same id,
/// version, size and SHA-256, which the native confirmation showed. Core then records the
/// intent, makes a backup, stops its worker, answers `update.ready` and stops.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInstall {
    pub update_id: String,
    pub version: String,
    pub installer_bytes: u64,
    pub installer_sha256: String,
    /// What the shell's native confirmation showed (`change_subject`); from the desktop the
    /// install completes only with it (ADR-012).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `update.ready`: Core is stopping. The installer is `installer` in
/// `<data folder>\updates`, a file name only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateReady {
    pub update_id: String,
    pub version: String,
    pub from_version: String,
    pub installer: String,
    pub installer_bytes: u64,
    pub installer_sha256: String,
    /// The backup made before the update.
    pub backup_id: String,
}

/// Body of `update.get`: no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateGet {}

/// How the last update ended, as the start after it found it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateOutcome {
    pub update_id: String,
    pub from_version: String,
    pub to_version: String,
    /// `INSTALLED`, `NOT_INSTALLED` (Core stopped for it, and the same version started again),
    /// `NOT_STARTED` (it ended before Core stopped: its backup failed, or Core stopped first) or
    /// `RESTORED` (the workspace was restored from a backup made during it, which cannot say how
    /// it ended).
    pub outcome: String,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Body of `update.state`: the version Core runs, the key it trusts, the package it checked and
/// not yet installed, and how the last update ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateState {
    pub running_version: String,
    /// `RELEASE` or `TEST`, as in `update.checked`.
    pub trusted_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<UpdateChecked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<UpdateOutcome>,
}

/// Body of `retention.get` (M7 T7.9): no fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionGet {}

/// Body of `retention.set` (M7 T7.9): how long a run's content is kept after the run ends,
/// `DAYS_30`, `DAYS_90`, `DAYS_365` or `NEVER` (always kept). A plain setting that widens nothing:
/// any client may send it. Answered with `retention.state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionSet {
    pub run_content: String,
}

/// One sweep: when, under which rule, and what it deleted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionSweep {
    pub at_ms: i64,
    /// The rule it applied, as in `retention.set`.
    pub run_content: String,
    /// Runs whose content it deleted, and how many payloads.
    pub runs: u64,
    pub payloads: u64,
    /// Plan runs whose notes it deleted, and how many notes.
    pub plan_runs: u64,
    pub notes: u64,
    /// Log files it deleted.
    pub logs: u64,
    /// Runs and plan runs whose content it could not delete now; the next sweep tries them again.
    #[serde(default)]
    pub failed: u64,
}

/// Body of `run.export` (M7 T7.10, architecture.md §15.1): writes the run's bundle, its proof,
/// into a new folder inside `to`, a full path to an existing folder outside Delego's data folder.
/// The desktop's shell sends `to` from the Windows folder dialog; the WebView never names a path.
/// A bundle holds the run's content in clear, at its data class: the window says so before the
/// person chooses where it goes. Answered with `run.exported`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunExport {
    pub run_id: String,
    pub to: String,
}

/// One stream of an exported bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BundleStreamView {
    /// `RUN`, or `PLAN` for the plan run the run was a step of.
    pub stream: String,
    pub stream_id: String,
    pub events: u64,
    /// The head: its last event's `seq` and hash.
    pub head_seq: i64,
    pub head_hash: String,
    /// Payloads in the bundle; deleted under retention before the export; left out (notes
    /// other tasks of the plan posted).
    pub payloads: u64,
    pub payloads_deleted: u64,
    pub payloads_left_out: u64,
}

/// Body of `run.exported`: the bundle, which verified before its folder got its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunExported {
    pub bundle_id: String,
    pub run_id: String,
    /// Its folder. The desktop's WebView is given only the folder's own name, never a path
    /// (security.md §7).
    pub folder: String,
    /// The data class of what it holds: the run's.
    pub data_class: String,
    pub exported_at_ms: i64,
    pub streams: Vec<BundleStreamView>,
    pub artifacts: u64,
}

/// Body of `retention.state`: the rule, the choices Settings offers, how many days logs are
/// kept, and the last sweep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionState {
    /// As in `retention.set`.
    pub run_content: String,
    pub choices: Vec<String>,
    pub logs_days: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sweep: Option<RetentionSweep>,
}

/// Body of `diagnostics.get` (M7 T7.11): no fields. Answered with `diagnostics.state`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsGet {}

/// Core, as Settings → Engine shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoreRunning {
    pub version: String,
    pub started_at_ms: i64,
}

/// The worker Core supervises: connected to Core or not, since when, the version it announced,
/// and how many times Core started it since Core started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerRunning {
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub starts: u64,
}

/// What "Check the database" found (`PRAGMA integrity_check`, at most 20 problems), when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DatabaseChecked {
    pub at_ms: i64,
    pub ok: bool,
    /// SQLite's words for each problem: which table, index or page; never a row's values.
    pub problems: Vec<String>,
}

/// The database: the last migration applied (absent when it could not be read), its file's size
/// and its write-ahead log's, and the last check since Core started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DatabaseState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u32>,
    pub bytes: u64,
    pub wal_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<DatabaseChecked>,
}

/// A stored file whose bytes are missing or no longer match their row: `sources` (a document)
/// or `artifacts` (an output), and the first 12 hexadecimal digits of its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DamagedFile {
    pub kind: String,
    pub sha256_start: String,
}

/// The content store, as reconciliation found it when Core started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentStoreState {
    pub checked_at_ms: i64,
    pub damaged: Vec<DamagedFile>,
}

/// The backups: how many, the newest one's time, kind and whether it verified when last checked,
/// and when the last automatic one failed, until one succeeds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupsState {
    pub count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_failure_at_ms: Option<i64>,
}

/// Retention: the rule and the last sweep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RetentionNow {
    pub run_content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sweep: Option<RetentionSweep>,
}

/// One kind of warning or error in the logs, and how many times it was logged. `source` is
/// `delego` for Delego's own code, or the library's name; `message` is one of the fixed messages
/// Delego's code logs, `null` for another library's or one Delego never writes. Nothing else of
/// a log line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorKind {
    /// The process that logged it: `core`, `worker`, `ctl`, `restore`, or `other`.
    pub role: String,
    /// `WARN` or `ERROR`.
    pub level: String,
    pub source: String,
    pub message: Option<String>,
    pub count: u64,
    pub last_at_ms: i64,
}

/// The logs folder (`logs` in the data folder, or `--log-dir`): its files and their size, and the warnings and
/// errors logged since `since_ms` (7 days), by kind. `whole` is false when the reading stopped at
/// its limit before the last line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogsState {
    pub files: u64,
    pub bytes: u64,
    pub since_ms: i64,
    pub errors: Vec<ErrorKind>,
    pub whole: bool,
}

/// Body of `diagnostics.state` (M7 T7.11): what Settings → Engine shows and "Save diagnostics…"
/// writes. Facts and error kinds only: no log line, key, token, document content, payload, model
/// text or folder path. A part that could not be read is absent (`backups`, `retention`, the
/// database's `schema_version`): diagnostics answer most when something is wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsState {
    pub at_ms: i64,
    pub core: CoreRunning,
    pub worker: WorkerRunning,
    pub database: DatabaseState,
    pub content_store: ContentStoreState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backups: Option<BackupsState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<RetentionNow>,
    pub logs: LogsState,
}

/// Body of `database.check` (M7 T7.11): "Check the database", on request. Answered with
/// `database.checked`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DatabaseCheck {}

/// Body of `relations.neighbourhood` (M7 T7.13, ADR-020): the relations of a run, an output or
/// a document, at most two steps away, as Delego's records state them. Answered with
/// `relations.listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelationsNeighbourhood {
    /// `RUN`, `ARTIFACT` or `DOCUMENT`.
    pub kind: String,
    /// The run's or the output's id; for a document, the id of one of its versions (all its
    /// versions are its relations' start).
    pub id: String,
}

/// An end of a relation as a window shows it (M7 T7.13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelatedItemView {
    /// `RUN`, `ARTIFACT`, `DOCUMENT`, `SKILL`, `TOOL`, `MODEL`, `ROUTINE` or `PLAN_RUN`.
    pub kind: String,
    /// A run's, an output's, a document version's, a routine's or a plan run's id; a skill
    /// version's digest; a tool's id; a model's provider.
    pub id: String,
    /// What it is called: a run's task as the person wrote it, an output's path, a document's
    /// file name (never its folder), a skill's id, a tool's id, a provider's model, a routine's
    /// or a plan's name. `None` when those words are an agent's (`by_agent`) or unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its version, for an output, a document, a skill and a tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Its data class, for a run, an output and a document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_class: Option<String>,
    /// A run's status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Its name is words an agent wrote (a plan step's task, a proposed plan's name), so none
    /// is given: a model's words are never shown as the person's.
    #[serde(default)]
    pub by_agent: bool,
    /// A document added through the inbox: content Delego cannot vouch for.
    #[serde(default)]
    pub from_inbox: bool,
    /// A document synced from a source (M9 T9.9), as untrusted as the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
    /// A document read from a PDF, Word or Excel file (M10 T10.7), as untrusted as the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_from: Option<ReadFromView>,
}

/// One relation of a neighbourhood (M7 T7.13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelatedView {
    /// `USED_SKILL`, `CALLED_TOOL`, `USED_MODEL`, `RETRIEVED`, `INCLUDED`, `REFERS_TO`,
    /// `GENERATED_BY`, `TRIGGERED` or `HAD_STEP`, from `from` to `to`.
    pub relation: String,
    pub from: RelatedItemView,
    pub to: RelatedItemView,
    /// The account or tool server a tool was called through, by its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// 1: a relation of the start itself; 2: of an item one step away (`through`).
    pub step: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through: Option<RelatedItemView>,
    /// When the record that states it was made, Unix milliseconds.
    pub at_ms: i64,
}

/// Body of `relations.listing` (M7 T7.13): at most 50 relations, those of the start first, none
/// with an end above what a window may show (`SECRET`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelationsListing {
    pub start: RelatedItemView,
    pub related: Vec<RelatedView>,
    /// Whether there were more than these.
    pub more: bool,
}

/// Body of `knowledge.entity_list` (M8 T8.4, ADR-035): every entity of the workspace a window
/// may see; since M8 T8.7 only those of `kind`, from the `offset`-th, in pages of at most 500.
/// Answered with `knowledge.entity_listing`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityList {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "offset_is_zero")]
    pub offset: u32,
}

fn offset_is_zero(offset: &u32) -> bool {
    *offset == 0
}

/// Where in a document version a statement of the entity layer is (M8 T8.4): a row of a table
/// (row 1 is its header) or a passage, never both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSourceView {
    pub source_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage: Option<u32>,
}

/// One statement of an entity's name (M8 T8.4): the source it rests on and how it came.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeNameStatementView {
    pub name_statement_id: String,
    /// The entity it was recorded on: another one's, when that one is merged into this.
    pub entity_id: String,
    /// `SOURCE`, `INFERRED` or `CONFIRMED`.
    pub tier: String,
    pub data_class: String,
    pub source: KnowledgeSourceView,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by_run: Option<String>,
    /// Whether that run had read untrusted content when it proposed it.
    pub tainted: bool,
    pub created_at_ms: i64,
}

/// A name of an entity (M8 T8.4): its text as its sources state it, words from documents, never
/// instructions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeNameView {
    pub name: String,
    /// The lowest class among its statements shown.
    pub data_class: String,
    pub statements: Vec<KnowledgeNameStatementView>,
}

/// An entity as a window may see it (M8 T8.4): only the statements of its names below `SECRET`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityView {
    pub entity_id: String,
    /// A kind of the knowledge schema it was recorded under.
    pub kind: String,
    pub names: Vec<KnowledgeNameView>,
    /// The entities the person merged into this one; they are read as it.
    pub merged: Vec<String>,
    pub schema_digest: String,
    pub created_at_ms: i64,
}

/// Body of `knowledge.entity_listing` (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityListing {
    /// At most 500.
    pub entities: Vec<KnowledgeEntityView>,
    /// Whether there were more than these.
    pub more: bool,
}

/// Body of `knowledge.entity_show` (M8 T8.4): one entity and its current relations. An entity
/// merged into another is shown as the one kept. Answered with `knowledge.entity_shown`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityShow {
    pub entity_id: String,
}

/// A version of a relation as a window may see it (M8 T8.4): its ends as the entities they are
/// read as now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationView {
    /// This version's id.
    pub relation_version_id: String,
    /// The relation, across its versions.
    pub relation_id: String,
    pub version: u32,
    /// A kind of the knowledge schema.
    pub kind: String,
    pub from: String,
    pub to: String,
    /// `SOURCE`, `INFERRED` or `CONFIRMED`.
    pub tier: String,
    /// `CURRENT`, `REJECTED` or `SUPERSEDED`.
    pub status: String,
    pub data_class: String,
    pub sources: Vec<KnowledgeSourceView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by_run: Option<String>,
    pub tainted: bool,
    /// A correction: its kind and ends are the person's words.
    pub by_person: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    pub schema_digest: String,
    pub created_at_ms: i64,
    /// A current version whose document has a newer version since it was last decided.
    pub needs_look: bool,
    /// The newest version of each such document (M8 T8.7): what a look is against.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    /// Each document it rests on that is removed now, unseen by the person for it (M9 T9.8;
    /// ADR-036, 8): what a look, a confirmation or a correction is against too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<DocumentRemovalView>,
}

/// A document a relation or a memory item rests on that is removed now, and that the person has
/// not seen removed for it (M9 T9.8; ADR-036, 8). A decision on the item shows it and covers it
/// only when its confirmation showed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentRemovalView {
    pub removal_id: String,
    /// The newest version of the document the item rests on.
    pub source_id: String,
    /// Why: `GONE` (no longer in its source), `TOO_LARGE`, `NOT_UTF8`, `LINK`, `SUBMODULE`,
    /// `REFUSED_NAME`, `SAME_BUT_CASE`, or `SOURCE_REMOVED` (the person removed the source from
    /// Delego).
    pub reason: String,
    pub removed_at_ms: i64,
}

/// Body of `knowledge.entity_shown` (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityShown {
    pub entity: KnowledgeEntityView,
    /// At most 500.
    pub relations: Vec<KnowledgeRelationView>,
    /// Whether there were more than these.
    pub more: bool,
    /// The entities its relations join it to, and the document versions they rest on, once
    /// each (M8 T8.7).
    #[serde(default)]
    pub entities: Vec<KnowledgeEntityBriefView>,
    #[serde(default)]
    pub documents: Vec<KnowledgeDocumentView>,
}

/// Body of `knowledge.relation_list` (M8 T8.4): the current relations a window may see; with
/// `entity_id`, only that entity's. Answered with `knowledge.relation_listing`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationList {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
}

/// Body of `knowledge.relation_listing` (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationListing {
    /// At most 500.
    pub relations: Vec<KnowledgeRelationView>,
    /// Whether there were more than these.
    pub more: bool,
}

/// Body of `knowledge.relation_show` (M8 T8.4): every version of one relation a window may see,
/// oldest first. Answered with `knowledge.relation_shown`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationShow {
    pub relation_id: String,
}

/// Body of `knowledge.relation_shown` (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationShown {
    pub versions: Vec<KnowledgeRelationView>,
}

/// Body of `knowledge.schema_list` (M8 T8.4): the workspace's knowledge schemas. Answered with
/// `knowledge.schema_listing`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaList {}

/// A knowledge schema of the workspace (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaView {
    /// SHA-256 of its file, lower-case hex.
    pub digest: String,
    pub name: String,
    pub version: u32,
    /// At most one schema of a workspace is enabled.
    pub enabled: bool,
    pub added_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_at_ms: Option<i64>,
    /// The relation kinds it declares (M8 T8.5): what an import's maps may make.
    pub relation_kinds: Vec<KnowledgeRelationKindView>,
}

/// A relation kind a knowledge schema declares (M8 T8.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelationKindView {
    pub kind: String,
    /// The pairs of entity kinds it joins, from first.
    pub ends: Vec<KnowledgeKindPairView>,
    /// What it means, in the schema's words.
    pub says: String,
}

/// One pair of entity kinds a relation kind joins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeKindPairView {
    pub from: String,
    pub to: String,
}

/// Body of `knowledge.schema_listing` (M8 T8.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaListing {
    pub schemas: Vec<KnowledgeSchemaView>,
}

/// Body of `knowledge.schema_add` (M8 T8.5): a knowledge schema's file the person chose, which
/// Core reads and records, not yet enabled (ADR-035, 11).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaAdd {
    pub path: String,
}

/// Body of `knowledge.schema_added` (M8 T8.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaAdded {
    pub schema: KnowledgeSchemaView,
}

/// Body of `knowledge.schema_enable` (M8 T8.5): enables the workspace's schema of `digest`, and
/// no other. Answered with `knowledge.schema_listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeSchemaEnable {
    pub digest: String,
}

/// One end of an import's map (M8 T8.5): the column whose cells name an entity, and its kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportEnd {
    pub column: String,
    pub kind: String,
}

/// What each row of an import makes (M8 T8.5): a relation of kind `relation` from the entity
/// `from` names to the one `to` names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportMap {
    pub from: KnowledgeImportEnd,
    pub to: KnowledgeImportEnd,
    pub relation: String,
}

/// Body of `knowledge.import_preview` (M8 T8.5): what importing CSV document version
/// `source_id` with `maps` would make. With no map, its header and first rows, to map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportPreview {
    pub source_id: String,
    #[serde(default)]
    pub maps: Vec<KnowledgeImportMap>,
}

/// Body of `knowledge.import` (M8 T8.5): imports CSV document version `source_id` with `maps`
/// (ADR-035, 3). The desktop's native confirmation completes it; `ctl` makes it only in
/// development builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImport {
    pub source_id: String,
    pub maps: Vec<KnowledgeImportMap>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// A row of a CSV document as Core read it: its number (the header is 1) and its cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportRowView {
    pub row: u32,
    pub cells: Vec<String>,
}

/// A row, or one of its maps, an import refuses, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRefusedRowView {
    pub row: u32,
    pub reason: String,
}

/// A relation by the names of its ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportLineView {
    pub kind: String,
    pub from: String,
    pub to: String,
}

/// A relation an earlier version stated whose other end this version names differently.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeChangedLineView {
    pub kind: String,
    pub from: String,
    pub was: String,
    pub now: String,
}

/// What an import of a CSV document version makes, refuses and no longer states (M8 T8.5).
/// Lists hold at most 100 items; the counts count them all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportPlanView {
    pub source_id: String,
    /// The document's file name, without its folder.
    pub name: String,
    pub version: u32,
    /// `PUBLIC`, `INTERNAL` or `CONFIDENTIAL`: the class of what it makes.
    pub data_class: String,
    /// Added through the inbox: content Delego cannot vouch for. What the import makes from it
    /// is marked tainted (M8 T8.5).
    pub from_inbox: bool,
    /// Synced from a source (M9 T9.8; T9.7's independent review, finding 4): content Delego
    /// cannot vouch for, as from the inbox; what the import makes from it is marked tainted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
    pub header: Vec<String>,
    /// Rows of data read.
    pub rows: u32,
    pub first_rows: Vec<KnowledgeImportRowView>,
    pub entities_new: u32,
    pub relations_new: u32,
    /// Already known: they rest on these rows from now on too.
    pub relations_restated: u32,
    /// They rest on these rows already.
    pub relations_unchanged: u32,
    /// The person rejected or corrected them: they stay as decided.
    pub relations_decided: u32,
    pub refused_count: u32,
    pub refused: Vec<KnowledgeRefusedRowView>,
    pub added_count: u32,
    pub added: Vec<KnowledgeImportLineView>,
    pub changed_count: u32,
    pub changed: Vec<KnowledgeChangedLineView>,
    /// What an earlier version of the document stated that this one does not.
    pub gone_count: u32,
    pub gone: Vec<KnowledgeImportLineView>,
}

/// Body of `knowledge.import_previewed` (M8 T8.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportPreviewed {
    pub plan: KnowledgeImportPlanView,
}

/// Body of `knowledge.imported` (M8 T8.5): what the import made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImported {
    pub plan: KnowledgeImportPlanView,
}

/// A document version a knowledge record rests on, as a window names it (M8 T8.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeDocumentView {
    pub source_id: String,
    /// Its file name, without its folder.
    pub name: String,
    pub version: u32,
    pub data_class: String,
    /// Synced from a source (M9 T9.9): two files of one name are told apart by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
}

/// An entity as a list names it (M8 T8.7): its kind and the first of its names a window may
/// see, words from documents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeEntityBriefView {
    pub entity_id: String,
    pub kind: String,
    pub name: String,
    /// Only proposals name it: no import and no decision of the person yet.
    pub proposed_only: bool,
}

/// A merge a run proposed (M8 T8.7; ADR-035, 9): its two entities as they are read now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMergeProposalView {
    pub merge_proposal_id: String,
    pub one: String,
    pub other: String,
    pub data_class: String,
    pub sources: Vec<KnowledgeSourceView>,
    pub proposed_by_run: String,
    /// Whether that run had read untrusted content when it proposed it.
    pub tainted: bool,
    /// `PROPOSED`, `MERGED` or `REJECTED`.
    pub status: String,
    /// The person already merged the two: there is nothing left to merge.
    pub already_one: bool,
    pub created_at_ms: i64,
}

/// Body of `knowledge.review` (M8 T8.7): what waits for the person in Library → Knowledge.
/// Answered with `knowledge.review_listing`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeReview {}

/// Body of `knowledge.review_listing` (M8 T8.7). Each list holds at most 500, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeReviewListing {
    /// Proposals waiting for the person's yes.
    pub proposals: Vec<KnowledgeRelationView>,
    pub proposals_more: bool,
    /// Decided relations whose document has a newer version since (`newer_versions`).
    pub to_look_at: Vec<KnowledgeRelationView>,
    pub to_look_at_more: bool,
    /// Merges runs proposed that the person has not decided.
    pub merges: Vec<KnowledgeMergeProposalView>,
    pub merges_more: bool,
    /// The entities these name, once each.
    pub entities: Vec<KnowledgeEntityBriefView>,
    /// The document versions they rest on, and the newer ones, once each.
    pub documents: Vec<KnowledgeDocumentView>,
    /// Imports waiting with their saved maps (M9 T9.8), oldest change first.
    #[serde(default)]
    pub imports: Vec<KnowledgeImportWaitingView>,
    #[serde(default)]
    pub imports_more: bool,
    /// The documents that stayed without proposals because a run said they state no relation (M9
    /// T9.12), oldest first.
    #[serde(default)]
    pub no_relations: Vec<KnowledgeNoRelationsView>,
    #[serde(default)]
    pub no_relations_more: bool,
}

/// A document version a run read whole and said states no relation (M9 T9.12): a model's word.
/// Delego checked only that the run read the whole document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeNoRelationsView {
    pub source_id: String,
    /// The run that said so; the last one, when several did.
    pub run_id: String,
    pub data_class: String,
    pub created_at_ms: i64,
}

/// Where a synced document comes from (M9 T9.8): its source's name and its path there, words
/// of the person and of the repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncedFromView {
    pub source: String,
    pub path: String,
}

/// A CSV document whose newest version is newer than the one the person last imported (M9
/// T9.8; Silviu, 21 Dec 2026): it waits with the maps of that import, to preview (by code, as
/// any import) and confirm natively. Waiting imports nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeImportWaitingView {
    /// The newest version, to import.
    pub source_id: String,
    /// Its file name, without its folder.
    pub name: String,
    pub version: u32,
    pub data_class: String,
    /// Added through the inbox: content Delego cannot vouch for.
    pub from_inbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
    /// The version last imported, and the maps the person confirmed it with.
    pub imported_source_id: String,
    pub imported_version: u32,
    pub maps: Vec<KnowledgeImportMap>,
}

/// Body of `knowledge.decision_preview` (M8 T8.7): what a decision completed in the native
/// confirmation would do, from Core's record. It writes nothing; a decision it refuses is
/// refused the same way. Answered with `knowledge.decision_previewed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeDecisionPreview {
    /// `CONFIRM` (proposals), `LOOK` (decided relations still hold), `CORRECT` (one relation)
    /// or `MERGE` (two entities).
    pub action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relation_version_ids: Vec<String>,
    /// `CONFIRM`, `LOOK`, `CORRECT`: the newer document versions, and the removals, the person
    /// is shown the relations against (M9 T9.8): exactly those they need a look for now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    /// `CORRECT`: the person's statement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// `MERGE`: the entity kept, the one read as it from then on, and the run's proposal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_proposal_id: Option<String>,
}

/// What a decision would do (M8 T8.7), as the native confirmation shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeDecisionView {
    pub action: String,
    /// The relations decided (`MERGE`: those of the two entities).
    pub count: u32,
    /// The document versions they rest on; for `LOOK`, the newer versions the person says they
    /// still hold against; for `MERGE`, those its run's proposal rests on.
    pub documents: Vec<KnowledgeDocumentView>,
    /// `CONFIRM`: the entities only proposals name, whose names are confirmed with them.
    pub new_entities: Vec<KnowledgeEntityBriefView>,
    /// At most 10 of the relations, by the names of their ends, in Core's order: those a run
    /// that had read untrusted content proposed first.
    pub lines: Vec<KnowledgeImportLineView>,
    /// `CORRECT`: the person's statement, in place of `lines[0]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<KnowledgeImportLineView>,
    /// `MERGE`: the entity kept and the one read as it from then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<KnowledgeEntityBriefView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<KnowledgeEntityBriefView>,
    /// How many of them a run that had read untrusted content proposed; for `MERGE`, 1 when
    /// its run's proposal is such a run's.
    pub tainted: u32,
    /// The highest class among them (`MERGE`: and its run's proposal).
    pub data_class: String,
    /// `CONFIRM`, `LOOK`, `CORRECT` (M9 T9.8): the newer versions of their documents the
    /// decision covers, and the documents removed it covers, each with its reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer: Vec<KnowledgeDocumentView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<KnowledgeRemovedView>,
    /// SHA-256 of the decision's [`crate::change_subject`] as JSON, lower-case hex: the exact
    /// set the confirmation binds.
    pub digest: String,
}

/// A document removed that a decision covers (M9 T9.8): the version the relations rest on, and
/// why it is removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRemovedView {
    pub removal_id: String,
    pub reason: String,
    pub document: KnowledgeDocumentView,
}

/// Body of `knowledge.decision_previewed` (M8 T8.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeDecisionPreviewed {
    pub decision: KnowledgeDecisionView,
}

/// Body of `knowledge.confirm` (M8 T8.7; ADR-035, 2): the person confirms the proposals
/// `relation_version_ids`, and with them the names their runs stated from the same documents.
/// The desktop's native confirmation completes it; `ctl` only in development builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeConfirm {
    pub relation_version_ids: Vec<String>,
    /// The newer document versions and the removals the confirmation showed them against (M9
    /// T9.8): exactly those they need a look for. The decision covers these and no other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `knowledge.look` (M8 T8.7; ADR-035, 10): the person says the decided relations
/// `relation_version_ids` still hold against their documents' newer versions. Completed as
/// `knowledge.confirm` is (Silviu, 13 Dec 2026).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeLook {
    pub relation_version_ids: Vec<String>,
    /// The newer document versions the person was shown them against: for each document they
    /// need a look for, its newest version. The look holds for these only (independent review
    /// of T8.7, finding 1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    /// The removals it was shown them against (M9 T9.8): each document they rest on removed
    /// now. A look names at least one newer version or removal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `knowledge.correct` (M8 T8.7; ADR-035, 2): the person's own statement in place of
/// relation version `relation_version_id`: a kind of the enabled schema between two existing
/// entities (Silviu, 13 Dec 2026). Completed as `knowledge.confirm` is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeCorrect {
    pub relation_version_id: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    /// As [`KnowledgeConfirm`]'s (M9 T9.8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub newer_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `knowledge.reject` (M8 T8.7): the person rejects a relation's current version. It
/// narrows, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeReject {
    pub relation_version_id: String,
}

/// Body of `knowledge.decided` (M8 T8.7): the relation versions a decision made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeDecided {
    pub relations: Vec<KnowledgeRelationView>,
}

/// Body of `knowledge.merge` (M8 T8.7; ADR-035, 9): the person merges entity `merged` into
/// `kept`, perhaps as run proposal `merge_proposal_id` said. Completed as `knowledge.confirm`
/// is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMerge {
    pub kept: String,
    pub merged: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_proposal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `knowledge.merge_undo` (M8 T8.7): the person undoes the merge that made entity
/// `merged` read as another. Both are read apart again: it narrows, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMergeUndo {
    pub merged: String,
}

/// Body of `knowledge.merged` (M8 T8.7): a merge made or undone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMerged {
    pub merge_id: String,
    pub kept: String,
    pub merged: String,
    pub undone: bool,
}

/// Body of `knowledge.merge_reject` (M8 T8.7): the person rejects a run's merge proposal. It
/// narrows, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMergeReject {
    pub merge_proposal_id: String,
}

/// Body of `knowledge.merge_proposal_rejected` (M8 T8.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeMergeProposalRejected {
    pub merge_proposal_id: String,
}

/// Body of `knowledge.related` (M8 T8.7; ADR-035, 13): the organization's relations resting on
/// document version `source_id`, or those run `run_id` proposed, as they stand now; exactly one
/// of the two. Answered with `knowledge.related_listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelated {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// Body of `knowledge.related_listing` (M8 T8.7): at most 50 relations, as the relationship
/// view's lists, none above what a window may show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRelatedListing {
    pub relations: Vec<KnowledgeRelationView>,
    /// Whether there were more than these.
    pub more: bool,
    pub entities: Vec<KnowledgeEntityBriefView>,
    pub documents: Vec<KnowledgeDocumentView>,
    /// For a run: the documents it said state no relation (M9 T9.12), at most 50.
    #[serde(default)]
    pub no_relations: Vec<KnowledgeNoRelationsView>,
    /// Whether it said so of more documents than these.
    #[serde(default)]
    pub no_relations_more: bool,
}

// ---------------------------------------------------------------------------------------------
// Sources that sync (M9 T9.7; ADR-036)
// ---------------------------------------------------------------------------------------------

/// Body of `source.add` (M9 T9.7; ADR-036, 1): one folder of one branch of an account's
/// repository, synced into the workspace. It widens what Delego reads, so it is completed only
/// in the desktop's native confirmation (or `ctl` in development builds). Nothing is sent before
/// it; its first sync follows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceAdd {
    /// One line of 1 to 80 characters.
    pub name: String,
    /// An account the person added, of a connector that can read.
    pub account_id: String,
    /// The branch it reads, by git's rules. `ctl` sends `main` when the person names none
    /// (Silviu, 21 Dec 2026); the confirmation always shows it.
    pub branch: String,
    /// The folder in the repository, written with `/`; empty for the repository's root.
    pub folder: String,
    /// `PUBLIC`, `INTERNAL` or `CONFIDENTIAL`: every file of the source has it.
    pub data_class: String,
    /// What the desktop's native confirmation showed for this change: its
    /// [`crate::change_subject`]. Added only by the shell after the person confirmed; absent
    /// from `ctl` in development builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `source.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceAdded {
    pub source: SourceView,
    /// Its first sync, begun; absent when it could not begin, with why in `not_started`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_started: Option<String>,
}

/// Body of `source.list`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceList {}

/// Body of `source.listing`: the active sources, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceListing {
    pub sources: Vec<SourceView>,
}

/// Body of `source.get`: one source, also a removed one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceGet {
    pub sync_source_id: String,
}

/// Body of `source.shown`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceShown {
    pub source: SourceView,
    /// Its latest syncs, the latest first, at most 20.
    pub syncs: Vec<SyncView>,
    /// What its latest sync changed, by path.
    pub changes: Vec<SyncChangeView>,
    /// Each document its latest sync removed, with one it made that holds the same content:
    /// probably a file renamed. A hint only, which changes nothing.
    pub same_content: Vec<SameContentView>,
    /// Its documents not removed.
    pub documents: u32,
    /// Its documents removed.
    pub removed_documents: u32,
}

/// Body of `source.sync`: "Sync now". Answered without a request while the source's account
/// waits, and while a sync of the source runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceSync {
    pub sync_source_id: String,
}

/// Body of `source.sync_started`: the sync is recorded and runs; `source.get` follows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceSyncStarted {
    pub sync: SyncView,
}

/// Body of `source.remove` (ADR-036, 13): its documents are marked removed, nothing is deleted.
/// It narrows, so any client may send it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceRemove {
    pub sync_source_id: String,
}

/// Body of `source.removed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceRemoved {
    pub source: SourceView,
    /// The documents it marked removed.
    pub documents: u32,
}

/// A source as clients see it. Its name, folder and branch are the person's; nothing of it
/// holds a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceView {
    pub sync_source_id: String,
    pub name: String,
    pub account_id: String,
    /// The account's name, and the repository it acts on.
    pub account_name: String,
    pub repository: String,
    pub branch: String,
    pub folder: String,
    pub data_class: String,
    pub added_by: String,
    pub added_at_ms: i64,
    /// The service's own id of the repository, once a sync saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    /// Its account was removed: it no longer syncs.
    pub account_removed: bool,
    /// The service refused its account: no source of the account syncs until the person enters
    /// a new token.
    pub waits_for_account: bool,
    /// The service asked to send nothing before this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync: Option<SyncView>,
}

/// One sync of a source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncView {
    pub sync_id: String,
    /// Of its source, from 1.
    pub number: u32,
    /// `ADDED`, `ON_DEMAND` or `ROUTINE`.
    pub started_by: String,
    /// `RUNNING`, `COMPLETE` or `INCOMPLETE`.
    pub status: String,
    /// A complete sync's: `NOT_MODIFIED`, `SAME_FOLDER` or `CHANGED`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
    /// Why an incomplete sync stopped, as ADR-036 (11) names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
    /// What happened, in Delego's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The commit a complete sync read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_id: Option<String>,
    /// Its changes, counted by kind: `NEW`, `VERSION`, `BACK`, `REMOVED`.
    pub changes: std::collections::BTreeMap<String, u32>,
    /// What its listing left out, counted by reason; `OTHER_TYPE` for files of other types.
    pub skipped: std::collections::BTreeMap<String, u32>,
    /// The first files it left out, with their reasons. Their names are the repository's text.
    pub skipped_files: Vec<SkippedFileView>,
    pub started_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<i64>,
}

/// A file a listing left out, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkippedFileView {
    pub path: String,
    pub reason: String,
    /// With `NOT_READ`: why the reader refused it, in Delego's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// One change of one sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncChangeView {
    pub path: String,
    /// `NEW`, `VERSION`, `BACK` or `REMOVED`.
    pub change: String,
    /// The document's latest version then.
    pub source_id: String,
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_id: Option<String>,
    /// Why a document was removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// With `NOT_READ`: why the reader refused the file it has now, in Delego's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// A document removed and one made in the same sync with the same content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SameContentView {
    pub removed: String,
    pub new: String,
}

/// That a run's content or a plan run's notes were deleted under retention (M7 T7.9): when, and
/// under a rule of how many days.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContentDeletedView {
    pub deleted_at_ms: i64,
    pub rule_days: u32,
}

/// Body of `tool.disable`: the person disables a tool in the catalogue (M5 T5.13). It narrows, so
/// any client may send it: no call of the tool runs from then on, in any task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolDisable {
    pub tool_id: String,
}

/// Body of `tool.disabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolDisabled {
    pub tool_id: String,
}

/// Body of `tool.enable`: a disabled tool may be called again. It widens what agents may do, so
/// the desktop's native confirmation completes it (Silviu, 23 Nov 2026); `ctl` enables one only
/// in development builds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolEnable {
    pub tool_id: String,
    /// What the desktop's native confirmation showed (its [`crate::change_subject`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `tool.enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolEnabled {
    pub tool_id: String,
}

/// Body of `skill.write` (M5 T5.13, Agent Studio): a skill the person writes from a template. Core
/// makes it a package like an imported one: `local/<name>`, the template's output shape, check by
/// code, requirements and limits, the person's name, description and procedure, and the tools
/// chosen among the template's (and the tool servers' read-only tools the person approved). It
/// is stored, pinned by digest and validated; it is enabled only after a trial task of that
/// version passed its check by code. Tools never come from the procedure's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillWrite {
    /// The first-party skill it starts from: `delego/evidence-report` or `delego/extract-table`.
    pub template: String,
    /// The skill's name: 1-64 of a-z, 0-9 and single hyphens; its id is `local/<name>`.
    pub name: String,
    /// What it is for and when to use it, one line.
    pub description: String,
    /// The procedure the model follows (the body of its `SKILL.md`).
    pub procedure: String,
    /// The tools it requests.
    pub tools: Vec<String>,
}

/// Body of `skill.written`: the new version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillWritten {
    pub skill: SkillView,
}

/// The model a trial task uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillTrialModel {
    pub provider: String,
    pub model: String,
}

/// Body of `skill.trial`: a trial task of a skill written in Agent Studio, at a version not yet
/// enabled (by its digest). Core makes the task from the skill alone, as an agent's task would
/// be made: its tools, limits and requirements; the person chooses only the goal, the data and
/// the model. Answered `task.submitted`; the envelope id is the run id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillTrial {
    pub digest: String,
    pub goal: String,
    pub data_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<SkillTrialModel>,
    /// Development builds only: a scripted model instead of a provider's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_script: Option<Value>,
}

/// Body of `events.verify`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventsVerify {
    /// A run id or a workspace id.
    pub stream: String,
    /// A head of the stream kept elsewhere (M7 T7.10: a run bundle exported earlier): the
    /// stream's event at `seq` must still have this hash. The chain alone cannot see its newest
    /// events cut off; a head kept outside the database can (architecture.md §15.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<ChainHead>,
}

/// A stream's event and its hash, as a head kept outside the database names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChainHead {
    pub seq: i64,
    /// Lowercase hexadecimal SHA-256.
    pub hash: String,
}

/// Body of `events.verified`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventsVerified {
    pub stream: String,
    pub events: u64,
    /// Where the chain breaks, if it does; or, when a head was given, how the stream differs
    /// from it.
    pub broken: Option<String>,
    /// The `seq` of the head checked, when one was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_seq: Option<i64>,
}

/// Body of `worker.hello`: the version of the worker that announces itself (M7 T7.11: Settings →
/// Engine shows it).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerHello {
    #[serde(default)]
    pub version: String,
}

/// Body of `worker.wake`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkerWake {}

/// Body of `error`: what went wrong with a request, as a stable code plus a short text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ErrorBody {
    pub code: ErrorCode,
    /// Human-readable detail. Never contains secrets; echoed input is truncated.
    pub message: String,
}

/// Stable error codes of protocol version 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    EmptyFrame,
    FrameTooLarge,
    Truncated,
    InvalidUtf8,
    InvalidJson,
    InvalidEnvelope,
    UnsupportedVersion,
    UnknownKind,
    InvalidBody,
    Internal,
    /// The run, approval or stream does not exist.
    NotFound,
    /// Understood but not allowed, such as an approval decision outside a development build.
    Refused,
    /// Not possible in the current state, such as cancelling a finished run.
    Conflict,
    /// A change from the desktop that widens where data may go, sent without the native
    /// confirmation: the shell confirms it and sends it again (ADR-012 amendment, M5 T5.16).
    ConfirmationRequired,
}

/// The envelope as it appears on the wire. Decoding goes through this type after the version
/// has been checked, so unknown envelope fields are rejected.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireEnvelope {
    pub(crate) v: u64,
    pub(crate) id: Uuid,
    pub(crate) corr: Uuid,
    pub(crate) kind: String,
    pub(crate) body: Value,
}

/// Body of `account.add` (M4 T4.2). Never carries a token: an account's token is stored under
/// `delego/account/<name>` through the shell's Windows prompt (or `save-key.ps1`), never through
/// the pipe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountAdd {
    /// Chosen by the person: letters, digits, `.`, `_` and `-`, at most 64.
    pub name: String,
    /// A connector id, one of `account.listing`'s `connectors`.
    pub connector: String,
    /// The one destination the account may write to, as its connector checks it.
    pub destination: String,
    /// What the desktop's native confirmation showed for this change (ADR-012 amendment, M5
    /// T5.16): its [`crate::change_subject`]. Added only by the shell after the person
    /// confirmed; absent from `ctl` in development builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `account.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountAdded {
    pub account: AccountView,
}

/// Body of `account.list`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountList {}

/// One account. It names its token, never holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountView {
    /// A connection id: what runs, approvals and grants name.
    pub account_id: String,
    pub name: String,
    pub connector: String,
    /// The connector's label, for the person.
    pub connector_label: String,
    pub destination: String,
    /// `delego/account/<name>`.
    pub credential_ref: String,
    /// Unix milliseconds.
    pub added_at_ms: i64,
}

/// A connector of this build: what an account for it needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorView {
    pub connector: String,
    pub label: String,
    /// What the account's one destination is, as the person types it.
    pub destination_label: String,
    /// The tool that acts on an account of this connector (M6 T6.9): a plan step whose agent
    /// uses it names one of its accounts.
    pub tool: String,
}

/// Body of `account.listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountListing {
    /// The active accounts, by name.
    pub accounts: Vec<AccountView>,
    pub connectors: Vec<ConnectorView>,
}

/// Body of `account.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountGet {
    pub account_id: String,
}

/// Body of `account.remove`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountRemove {
    pub account_id: String,
}

/// Body of `account.removed`. Removing revokes nothing at the service: the token stays valid
/// there until it expires or the person revokes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountRemoved {
    pub account_id: String,
    pub name: String,
    /// A token was deleted from this computer's credential store.
    pub token_deleted: bool,
    /// Why the token could not be deleted, when it could not (never the token).
    #[serde(default)]
    pub token_problem: Option<String>,
}

/// Body of `account.resume`: only the account. It carries no token and grants nothing: each
/// operation queued again still needs a new decision (ADR-033).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountResume {
    pub account_id: String,
}

/// Body of `account.resumed`: the runs that waited for the account and are queued again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountResumed {
    pub account_id: String,
    pub requeued_runs: Vec<String>,
}

/// The provider model an agent uses by default (M5 T5.3); a task may choose another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentModel {
    pub provider_id: String,
    pub model_id: String,
}

/// The limits a task of an agent starts with; Core keeps them within the skill's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLimits {
    pub model_calls: u32,
    pub tool_calls: u32,
    pub total_tokens: u64,
    pub max_output_tokens: u32,
    /// Attempts per model call, the first one included.
    pub model_attempts: u32,
}

/// One tool an agent may use, as Core describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentTool {
    pub tool_id: String,
    /// `R0`…`R4`.
    pub class: String,
    /// The request itself leaves the machine.
    pub egress: bool,
}

/// An agent at one version, with the authority Core derives for it: the skill's tools,
/// narrowed by the agent, never more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentView {
    pub agent_id: String,
    pub version: u32,
    pub name: String,
    pub role: String,
    pub purpose: String,
    pub skill_id: String,
    pub tools: Vec<AgentTool>,
    /// Whether the agent narrowed its skill's tools.
    pub narrowed: bool,
    /// The highest class among its tools.
    pub max_class: String,
    #[serde(default)]
    pub model: Option<AgentModel>,
    pub limits: AgentLimits,
    /// It comes with Delego.
    pub first_party: bool,
    pub created_at_ms: i64,
}

/// Body of `agent.add`. A person's choices only: no field grants authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentAdd {
    pub name: String,
    pub role: String,
    pub purpose: String,
    pub skill_id: String,
    /// A narrowing of the skill's tools; absent: all of them.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub model: Option<AgentModel>,
    /// Absent: the skill's own limits.
    #[serde(default)]
    pub limits: Option<AgentLimits>,
}

/// Body of `agent.added` and `agent.updated`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentAdded {
    pub agent: AgentView,
}

/// Body of `agent.list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentList {}

/// Body of `agent.listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentListing {
    pub agents: Vec<AgentView>,
}

/// Body of `agent.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentGet {
    pub agent_id: String,
}

/// Body of `agent.update`: what is given changes; the skill never does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUpdate {
    pub agent_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub purpose: Option<String>,
    /// A narrowing of the skill's tools.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    /// Back to all of the skill's tools.
    #[serde(default)]
    pub all_tools: bool,
    #[serde(default)]
    pub model: Option<AgentModel>,
    /// No default model any more.
    #[serde(default)]
    pub clear_model: bool,
    #[serde(default)]
    pub limits: Option<AgentLimits>,
}

/// Body of `agent.updated`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUpdated {
    pub agent: AgentView,
}

/// Body of `agent.retire`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentRetire {
    pub agent_id: String,
}

/// Body of `agent.retired`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentRetired {
    pub agent_id: String,
    pub name: String,
}

/// Body of `provider.add`. Never carries a key: `credential_ref` names an entry in the OS
/// credential store (`delego/provider/<name>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderAdd {
    /// Chosen by the user: letters, digits, `.`, `_` and `-`, at most 64.
    pub provider_id: String,
    /// A protocol family id, one of `provider.listing`'s `protocols`.
    pub protocol: String,
    pub base_url: String,
    /// `none`, `bearer` or `x-api-key`.
    pub auth: String,
    /// Required exactly when `auth` is not `none`.
    #[serde(default)]
    pub credential_ref: Option<String>,
    /// `LOCAL`, `LAN` or `REMOTE`: may only make the locality computed at connect time stricter.
    #[serde(default)]
    pub locality: Option<String>,
    /// What the desktop's native confirmation showed for this change (ADR-012 amendment, M5
    /// T5.16): its [`crate::change_subject`]. Added only by the shell after the person
    /// confirmed; absent from `ctl` in development builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `provider.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderAdded {
    pub provider_id: String,
}

/// Body of `provider.list`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderList {}

/// One model of a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelView {
    pub model_id: String,
    pub enabled: bool,
    /// The profile version a run pins.
    pub profile_version: u32,
    pub adapter_version: String,
    /// What the latest qualification recorded: per capability its `level`, `passed` and `runs`,
    /// the model identity, and each scenario's results; `null` before any (T3.7).
    #[serde(default)]
    pub qualification: Value,
    /// A full qualification that stopped part-way, by a provider quota for example, and that
    /// `model.qualify` continues (T3.7).
    #[serde(default)]
    pub paused: Option<QualificationPause>,
    /// The configured context window in tokens; `null`: the engine's default (M5 T5.5).
    #[serde(default)]
    pub context_window: Option<u32>,
}

/// How far a paused qualification got, and until when it can be continued.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QualificationPause {
    pub calls_done: u32,
    pub calls_planned: u32,
    /// Unix milliseconds.
    pub started_at_ms: i64,
    /// After this, the next qualification starts again from the beginning.
    pub continue_until_ms: i64,
}

/// One provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderView {
    pub provider_id: String,
    pub protocol: String,
    pub base_url: String,
    pub auth: String,
    pub credential_ref: Option<String>,
    pub locality: Option<String>,
    pub enabled: bool,
    pub models: Vec<ModelView>,
}

/// Body of `provider.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderGet {
    pub provider_id: String,
}

/// Body of `provider.listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderListing {
    pub providers: Vec<ProviderView>,
    /// The protocol families this build implements.
    pub protocols: Vec<String>,
}

/// Body of `provider.set_enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderSetEnabled {
    pub provider_id: String,
    pub enabled: bool,
}

/// Body of `provider.updated`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderUpdated {
    pub provider_id: String,
    pub enabled: bool,
    /// Runs that waited for an unavailable provider and were queued again.
    pub requeued_runs: Vec<String>,
}

/// Body of `provider.remove` (M5 T5.20): only the provider. Removing narrows where data may go,
/// so it needs no native confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderRemove {
    pub provider_id: String,
}

/// Body of `provider.removed`. The provider is gone for use; its record stays, with the endpoint
/// its runs sent to, and its id is never taken again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderRemoved {
    pub provider_id: String,
    /// A key was deleted from this computer's credential store.
    pub key_deleted: bool,
    /// Why the key could not be deleted, when it could not (never the key).
    #[serde(default)]
    pub key_problem: Option<String>,
}

/// Body of `provider.test`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderTest {
    pub provider_id: String,
    /// Any model id; it need not be enabled yet.
    pub model_id: String,
}

/// Body of `provider.tested`. Never contains a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderTested {
    pub provider_id: String,
    pub model_id: String,
    pub ok: bool,
    /// The start of the answer.
    pub answer: Option<String>,
    /// The model the provider says answered.
    pub reported_model: Option<String>,
    /// The address actually connected to, and its locality.
    pub connected: Option<String>,
    pub locality: Option<String>,
    /// Whether the answer came as a stream.
    pub streamed: Option<bool>,
    /// Why the call failed.
    pub error: Option<String>,
}

/// Body of `model.enable`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelEnable {
    pub provider_id: String,
    /// As the user gives it, or as a listing shows it; never guessed.
    pub model_id: String,
    /// The model's context window in tokens, from the provider's documentation (M5 T5.5); a
    /// model enabled without one gets the engine's conservative default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
}

/// Body of `model.enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelEnabled {
    pub provider_id: String,
    pub model_id: String,
    pub profile_version: u32,
    pub adapter_version: String,
}

/// Body of `model.qualify`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelQualify {
    pub provider_id: String,
    pub model_id: String,
    /// Runs per scenario. Omitted: the full numbers (30 for tool calling and structured output,
    /// 5 for the rest); fewer make a smoke run that satisfies no requirement.
    #[serde(default)]
    pub runs: Option<u32>,
    /// Pause before each call, in milliseconds, for providers that limit requests per minute.
    #[serde(default)]
    pub pause_ms: Option<u64>,
}

/// Body of `model.qualified`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelQualified {
    pub provider_id: String,
    pub model_id: String,
    /// The profile's new version: runs pinned to an older one wait.
    pub profile_version: u32,
    /// Pass counts per capability and scenario, failure reasons and the model identity.
    pub report: Value,
}

/// Body of `document.add` (M2 T2.16): a file the user chose, read by Core and ingested as an
/// workspace document, then indexed for search. Its name goes through the path rules. Text is the
/// person's own; what the reader made of a PDF, Word or Excel file is untrusted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentAdd {
    /// The file, as the user gave it (`.md`, `.txt`, `.csv`, `.json`, `.pdf`, `.docx` or `.xlsx`).
    pub path: String,
    /// `PUBLIC`, `INTERNAL` (the default) or `CONFIDENTIAL`; never `SECRET`.
    #[serde(default)]
    pub data_class: Option<String>,
}

/// Body of `document.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentAdded {
    pub source_id: String,
    pub origin: String,
    /// A new version only when the content changed.
    pub version: u32,
    pub data_class: String,
    /// Passages indexed for search.
    pub passages: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_from: Option<ReadFromView>,
}

/// What a document that was a PDF, Word or Excel file was read from (M10 T10.7; ADR-037). Its
/// text is content Delego cannot vouch for, whoever added the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadFromView {
    /// `PDF`, `WORD` or `EXCEL`.
    pub format: String,
    /// What the file holds that was not read, in Delego's words; absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
}

/// Body of `document.read_again` (M10 T10.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentReadAgain {
    /// The document's latest version.
    pub source_id: String,
}

/// Body of `document.read`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentRead {
    pub document: DocumentAdded,
    /// Whether the file reads differently now, so that this version was made.
    pub changed: bool,
}

/// Body of `inbox.add` (M3 T3.9): a file the user chose, which Core copies into the inbox
/// folder of its data directory, where the `inbox.read` tool finds it by name. The file stays
/// external content: it is ingested, untrusted, only when a run reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InboxAdd {
    /// The file, as the user gave it: UTF-8 text (`.md`, `.txt`, `.csv` or `.json`) of at most
    /// 1 MiB, or a PDF, Word or Excel file (`.pdf`, `.docx`, `.xlsx`) the reader reads.
    pub path: String,
}

/// Body of `inbox.added`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InboxAdded {
    /// The file's name in the inbox: what a task names for `inbox.read`.
    pub name: String,
    pub bytes: u64,
    /// SHA-256 of the content, lowercase hex.
    pub sha256: String,
    /// `ADDED` (no file of that name before), `REPLACED` (a different file of that name was
    /// replaced) or `UNCHANGED` (the same content was already there; nothing was written).
    pub outcome: String,
}

/// Body of `skill.import` (M2 T2.15, T2.16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillImport {
    /// The skill's folder, as the user gave it; its name is the skill's name.
    pub path: String,
}

/// One stored skill package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillView {
    /// Hex SHA-256 of the package.
    pub digest: String,
    pub name: String,
    /// `FIRST_PARTY` or `IMPORTED`.
    pub trust: String,
    /// `IMPORTED`, `VALIDATED`, `ENABLED`, `DEPRECATED` or `REVOKED`.
    pub status: String,
    /// `<namespace>/<name>`, once validated.
    pub skill_id: Option<String>,
    pub version: Option<String>,
    /// What the last validation found, if it failed.
    pub problems: Vec<String>,
    /// What the skill is for, from its `SKILL.md`; once validated (T3.7).
    #[serde(default)]
    pub description: Option<String>,
    /// The tools it requests; it grants nothing (T3.7).
    #[serde(default)]
    pub tools: Vec<String>,
    /// The capabilities its model must have qualified (`tool_calling`, ...).
    #[serde(default)]
    pub requires: Vec<String>,
    /// The limits it caps a run at (`model_calls`, `tool_calls`, `total_tokens`,
    /// `max_output_tokens`); `null` before validation.
    #[serde(default)]
    pub limits: Value,
    /// Written in Agent Studio (`local/<name>`, M5 T5.13): enabled only after a trial passed.
    #[serde(default)]
    pub written: bool,
    /// The latest trial task of this version, if any (M5 T5.13).
    #[serde(default)]
    pub trial_run: Option<String>,
}

/// Body of `skill.imported`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillImported {
    pub skill: SkillView,
}

/// Body of `skill.list`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillList {}

/// Body of `skill.listing`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillListing {
    pub skills: Vec<SkillView>,
}

/// Body of `skill.enable`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillEnable {
    pub digest: String,
}

/// Body of `skill.enabled`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillEnabled {
    pub skill: SkillView,
}

/// Body of `data_policy.get`: no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataPolicyGet {}

/// Body of `data_policy.set` (security.md §9): the localities one data class may be sent to for
/// inference. The rest of the policy is unchanged; secret data is never sent anywhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataPolicySet {
    /// `PUBLIC`, `INTERNAL` or `CONFIDENTIAL`.
    pub data_class: String,
    /// `LOCAL`, `LAN` and `REMOTE`, any of them; none: nowhere.
    pub localities: Vec<String>,
    /// Needed only when the change widens the class's localities.
    /// When it widens: what the desktop's native confirmation showed for this change (ADR-012 amendment, M5
    /// T5.16): its [`crate::change_subject`]. Added only by the shell after the person
    /// confirmed; absent from `ctl` in development builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<Value>,
}

/// Body of `data_policy.state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataPolicyState {
    pub workspace_id: String,
    /// Every data class by name, with the localities its data may go to.
    pub policy: std::collections::BTreeMap<String, Vec<String>>,
}

/// Body of `watchlist.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchlistGet {}

/// One object a person pinned to keep in view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchedItem {
    /// `run`, `artifact`, `skill`, `document`, `model`, `provider` or `agent`.
    pub kind: String,
    pub id: String,
}

/// Body of `watchlist.set`: the whole list, in its order (at most 50 items, none twice). A
/// display preference: it grants nothing (T3.6b).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchlistSet {
    pub items: Vec<WatchedItem>,
}

/// Body of `document.list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentList {}

/// One document of the workspace, at its latest version (T3.7). It is named by its file name
/// only: no folder of the person's disk reaches a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentView {
    pub source_id: String,
    /// The file name, without its folder.
    pub name: String,
    /// `PUBLIC`, `INTERNAL` or `CONFIDENTIAL`.
    pub data_class: String,
    pub version: u32,
    /// Passages indexed for search.
    pub passages: u32,
    pub media_type: String,
    pub bytes: u64,
    /// Unix milliseconds.
    pub added_at_ms: i64,
    /// Added through the inbox: content Delego cannot vouch for.
    pub from_inbox: bool,
    /// Synced from a source (M9 T9.9), as untrusted as the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
    /// Read from a PDF, Word or Excel file (M10 T10.7), as untrusted as the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_from: Option<ReadFromView>,
    /// No longer in its source (M9 T9.9): nothing reads it any more; its versions stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<DocumentRemovedView>,
}

/// Why and when a synced document was removed (M9 T9.9; ADR-036, 8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentRemovedView {
    /// `GONE`, `TOO_LARGE`, `NOT_UTF8`, `LINK`, `SUBMODULE`, `REFUSED_NAME`, `SAME_BUT_CASE`,
    /// `SOURCE_REMOVED` or `NOT_READ`.
    pub reason: String,
    /// With `NOT_READ`: why the reader refused the file it has now, in Delego's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// Unix milliseconds.
    pub at_ms: i64,
}

/// Body of `document.listing`, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentListing {
    pub documents: Vec<DocumentView>,
}

/// Body of `tool.list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolList {}

/// One tool of this build, as the catalogue shows it (T3.7, ux.md §5.2). Read-only: what may
/// call it is decided by skills, the run's envelope and the policy, never here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolView {
    pub tool_id: String,
    pub version: String,
    /// What it does, as grants name it (`search`, `read`, `write`, `send`).
    pub operation: String,
    /// What the model is told it does (M5 T5.18): the tool's description, exactly as sent.
    pub description: String,
    /// `R0`…`R4`.
    pub class: String,
    /// The request itself leaves the machine.
    pub egress: bool,
    /// Repeating a call with the same key has no second effect.
    pub idempotent: bool,
    /// `built-in`, `tool server` for an MCP tool the person approved (M5 T5.11), or
    /// `development` for the fake tools of a development build.
    pub origin: String,
    /// The JSON Schema of its arguments.
    pub schema: Value,
    /// The skills (`<namespace>/<name>`) of the validated packages that request it.
    pub requested_by: Vec<String>,
    /// The person disabled it in the catalogue: no call of it runs (M5 T5.13).
    #[serde(default)]
    pub disabled: bool,
    /// Its use, from the record: every proposed call, the calls the policy let run (directly
    /// or after an approval), the calls that waited for the person, and the calls it refused.
    pub calls: u32,
    pub allowed: u32,
    pub asked: u32,
    pub refused: u32,
}

/// Body of `tool.listing`, by tool id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolListing {
    pub tools: Vec<ToolView>,
}

/// Body of `watchlist.state`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchlistState {
    pub items: Vec<WatchedItem>,
}

/// Body of `provider.models`: one `GET` to the provider, through the same egress rules and
/// credential as a model call. Listing enables nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderModels {
    pub provider_id: String,
}

/// Body of `provider.model_list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProviderModelList {
    pub provider_id: String,
    /// As the provider lists them; `model enable` takes one of these.
    pub models: Vec<String>,
    /// Why the list could not be read, if it could not.
    pub error: Option<String>,
}

/// Body of `run.check` (M2 T2.16): the run's acceptance, judged by code against the skill it
/// pinned (`delego_skills::acceptance`), and its event chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCheck {
    pub run_id: String,
}

/// Body of `run.checked`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunChecked {
    pub run_id: String,
    pub passed: bool,
    pub problems: Vec<String>,
}

/// Body of `artifact.list` (M3 T3.6): no fields.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactList {}

/// One artifact as a list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactSummary {
    pub artifact_id: String,
    pub run_id: Option<String>,
    /// The artifact's path in the workspace, such as `reports/q3.json`; not a file system path.
    pub path: String,
    pub version: u32,
    pub media_type: String,
    /// Unix milliseconds.
    pub created_at_ms: i64,
}

/// Body of `artifact.listing`: the latest artifacts, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactListing {
    pub artifacts: Vec<ArtifactSummary>,
}

/// Body of `artifact.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactGet {
    pub artifact_id: String,
}

/// Body of `artifact.content`: the stored bytes, checked against their hash when read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArtifactContent {
    pub artifact_id: String,
    pub run_id: Option<String>,
    pub path: String,
    pub version: u32,
    pub media_type: String,
    /// SHA-256 of the bytes, lowercase hexadecimal.
    pub sha256: String,
    pub bytes: u64,
    /// The content when it is UTF-8 text (`text/*`, `application/json`) of at most 1 MiB.
    pub text: Option<String>,
}

/// Body of `passage.get`: one passage of a source, by its ordinal, as citations name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PassageGet {
    pub source_id: String,
    pub passage: u32,
}

/// Body of `passage.text`. Never of secret data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PassageText {
    pub source_id: String,
    pub version: u32,
    pub passage: u32,
    /// The source's file name only, never a full path.
    pub name: String,
    /// The document was synced from a source (M9 T9.9): its name there and its path in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_from: Option<SyncedFromView>,
    /// The document was read from a PDF, Word or Excel file (M10 T10.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_from: Option<ReadFromView>,
    /// Where the passage stands in that file, in Delego's words (`page 2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// How a person sees it there, when that is not plainly (`white`, `tiny`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    pub text: String,
}

/// Body of `run.list` (M3 T3.3): no fields. A window that opens finds its runs with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunList {}

/// One run as a list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunSummary {
    pub run_id: String,
    pub goal: String,
    pub status: String,
    pub waiting_reason: Option<String>,
    pub cancel_requested: bool,
    /// Unix milliseconds.
    pub created_at_ms: i64,
    /// The run this run's task follows up, if any (T3.6b).
    #[serde(default)]
    pub follows: Option<String>,
    /// The phase the run records: `PREPARING`, `ACTING`, ... (architecture.md §8.1).
    #[serde(default)]
    pub phase: String,
    /// The kind of the run's latest event and when it was recorded (Unix milliseconds): what
    /// it did last (T3.6b).
    #[serde(default)]
    pub last_event_kind: Option<String>,
    #[serde(default)]
    pub last_activity_at_ms: Option<i64>,
    /// Steps so far: model and tool operations, whatever their outcome. Never a total: the
    /// engine cannot know how many steps a run will take.
    #[serde(default)]
    pub model_calls: u32,
    #[serde(default)]
    pub tool_calls: u32,
    /// The limits it was pinned with.
    #[serde(default)]
    pub model_call_limit: Option<u32>,
    #[serde(default)]
    pub tool_call_limit: Option<u32>,
    /// The skill it follows (the agent of a preset, in M3).
    #[serde(default)]
    pub skill_id: Option<String>,
}

/// Body of `run.listing`: every unfinished run and the latest finished ones, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunListing {
    pub runs: Vec<RunSummary>,
}

/// The change a native confirmation shows and binds, for the three changes that widen where
/// workspace data may go (ADR-012 amendment, M5 T5.16): adding a provider, setting a data class's
/// localities, adding an account. Its own fields, without `confirmed`; `None` for any other
/// message. The shell sends it as `confirmed` after the person confirmed; Core applies the
/// change only when the two are equal.
pub fn change_subject(message: &Message) -> Option<Value> {
    fn sorted(ids: &[String]) -> Vec<String> {
        let mut ids = ids.to_vec();
        ids.sort();
        ids
    }
    match message {
        Message::ProviderAdd(add) => Some(serde_json::json!({
            "change": "provider.add",
            "provider_id": add.provider_id,
            "protocol": add.protocol,
            "base_url": add.base_url,
            "auth": add.auth,
            "credential_ref": add.credential_ref,
            "locality": add.locality,
        })),
        Message::DataPolicySet(set) => Some(serde_json::json!({
            "change": "data_policy.set",
            "data_class": set.data_class,
            "localities": set.localities,
        })),
        Message::AccountAdd(add) => Some(serde_json::json!({
            "change": "account.add",
            "name": add.name,
            "connector": add.connector,
            "destination": add.destination,
        })),
        // M9 T9.7 (ADR-036, 1): a source widens what Delego reads and keeps. The account names
        // the repository, which never changes.
        Message::SourceAdd(add) => Some(serde_json::json!({
            "change": "source.add",
            "name": add.name,
            "account_id": add.account_id,
            "branch": add.branch,
            "folder": add.folder,
            "data_class": add.data_class,
        })),
        // M5 T5.11: a new tool server, and a tool approved for use, widen what agents may do.
        Message::ToolServerAdd(add) => Some(serde_json::json!({
            "change": "tool_server.add",
            "name": add.name,
            "url": add.url,
        })),
        Message::ToolReview(review) if review.decision == ToolDecision::Approve => {
            Some(serde_json::json!({
                "change": "tool.review",
                "server_id": review.server_id,
                "tool": review.tool,
                "digest": review.digest,
                "class": review.class,
                "description": review.description,
            }))
        }
        // M5 T5.8: what later runs are told as the person's statement. An item's version is
        // immutable, so its id names exactly the text kept.
        Message::KnowledgeImport(import) => Some(serde_json::json!({
            "change": "knowledge.import",
            "source_id": import.source_id,
            "maps": import.maps,
        })),
        // M8 T8.7 (ADR-035, 2, 9, 10 and 12): the person's decisions on the entity layer. The
        // ids are sorted, so the subject names the set, not the order it was ticked in.
        // M9 T9.8: a decision covers the newer versions and removals its confirmation showed,
        // so the subject names them.
        Message::KnowledgeConfirm(confirm) => Some(serde_json::json!({
            "change": "knowledge.confirm",
            "relation_version_ids": sorted(&confirm.relation_version_ids),
            "newer_versions": sorted(&confirm.newer_versions),
            "removals": sorted(&confirm.removals),
        })),
        Message::KnowledgeLook(look) => Some(serde_json::json!({
            "change": "knowledge.look",
            "relation_version_ids": sorted(&look.relation_version_ids),
            "newer_versions": sorted(&look.newer_versions),
            "removals": sorted(&look.removals),
        })),
        Message::KnowledgeCorrect(correct) => Some(serde_json::json!({
            "change": "knowledge.correct",
            "relation_version_id": correct.relation_version_id,
            "kind": correct.kind,
            "from": correct.from,
            "to": correct.to,
            "newer_versions": sorted(&correct.newer_versions),
            "removals": sorted(&correct.removals),
        })),
        Message::KnowledgeMerge(merge) => Some(serde_json::json!({
            "change": "knowledge.merge",
            "kept": merge.kept,
            "merged": merge.merged,
            "merge_proposal_id": merge.merge_proposal_id,
        })),
        Message::MemoryKeep(keep) => Some(serde_json::json!({
            "change": "memory.keep",
            "memory_item_id": keep.memory_item_id,
            "expires_at_ms": keep.expires_at_ms,
            "newer_versions": sorted(&keep.newer_versions),
            "removals": sorted(&keep.removals),
        })),
        Message::MemoryCorrect(correct) => Some(serde_json::json!({
            "change": "memory.correct",
            "memory_item_id": correct.memory_item_id,
            "statement": correct.statement,
            "expires_at_ms": correct.expires_at_ms,
            "newer_versions": sorted(&correct.newer_versions),
            "removals": sorted(&correct.removals),
        })),
        // M5 T5.9: a routine version runs unattended once enabled. A version never changes, so
        // its id and version name exactly the definition shown.
        Message::RoutineEnable(enable) => Some(serde_json::json!({
            "change": "routine.enable",
            "routine_id": enable.routine_id,
            "version": enable.version,
        })),
        // M7 T7.8 (ADR-030): what is installed, exactly: the version, size and SHA-256 of the
        // installer the check accepted.
        Message::UpdateInstall(install) => Some(serde_json::json!({
            "change": "update.install",
            "update_id": install.update_id,
            "version": install.version,
            "installer_bytes": install.installer_bytes,
            "installer_sha256": install.installer_sha256,
        })),
        // M6 T6.1 (ADR-034): a plan's steps run once the person approves a run of it. A version
        // never changes, so its id and version name exactly the definition shown. M9 T9.8: nor
        // does an ended sync's list of documents, so the sync names the items shown.
        Message::PlanStart(start) => {
            let mut subject = serde_json::json!({
                "change": "plan.start",
                "plan_id": start.plan_id,
                "version": start.version,
            });
            if let Some(sync) = &start.sync_id {
                subject["sync_id"] = serde_json::json!(sync);
            }
            Some(subject)
        }
        // M5 T5.13: a disabled tool callable again.
        Message::ToolEnable(enable) => Some(serde_json::json!({
            "change": "tool.enable",
            "tool_id": enable.tool_id,
        })),
        _ => None,
    }
}

/// Whether setting a data class's localities to `requested` lets its data go somewhere
/// `current` does not (M5 T5.16): only such a change needs the native confirmation.
pub fn widens(current: &[String], requested: &[String]) -> bool {
    requested.iter().any(|locality| !current.contains(locality))
}

#[cfg(test)]
mod change_tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn only_a_new_locality_widens_a_data_class() {
        let local = names(&["LOCAL"]);
        let wide = names(&["LOCAL", "REMOTE"]);
        assert!(widens(&local, &wide));
        assert!(widens(&[], &local));
        assert!(!widens(&wide, &local), "narrowing");
        assert!(!widens(&local, &[]), "nowhere");
        assert!(
            !widens(&wide, &names(&["REMOTE", "LOCAL"])),
            "the same, reordered"
        );
    }

    #[test]
    fn the_subject_is_the_change_without_its_confirmation() {
        let mut add = ProviderAdd {
            provider_id: "remote".to_string(),
            protocol: "family".to_string(),
            base_url: "https://models.example.test/v1".to_string(),
            auth: "none".to_string(),
            credential_ref: None,
            locality: None,
            confirmed: None,
        };
        let subject = change_subject(&Message::ProviderAdd(add.clone())).expect("a change");
        assert_eq!(subject["base_url"], "https://models.example.test/v1");
        add.confirmed = Some(subject.clone());
        assert_eq!(
            change_subject(&Message::ProviderAdd(add)),
            Some(subject),
            "confirmed is not part of what it confirms"
        );
        assert_eq!(change_subject(&Message::HealthGet(HealthGet {})), None);
    }

    /// M9 T9.7 (ADR-036, 1): adding a source is confirmed natively, and the confirmation binds
    /// each field the person saw: another name, account, branch, folder or class is another
    /// change. Syncing and removing one are not changes to confirm.
    #[test]
    fn adding_a_source_is_a_change_that_binds_each_field() {
        let add = SourceAdd {
            name: "Company".to_string(),
            account_id: "a".to_string(),
            branch: "main".to_string(),
            folder: "docs".to_string(),
            data_class: "INTERNAL".to_string(),
            confirmed: None,
        };
        let subject = change_subject(&Message::SourceAdd(add.clone())).expect("a change");
        assert_eq!(subject["change"], "source.add");
        let others: [fn(&mut SourceAdd); 5] = [
            |add| add.name = "Other".to_string(),
            |add| add.account_id = "b".to_string(),
            |add| add.branch = "release".to_string(),
            |add| add.folder = "docs/private".to_string(),
            |add| add.data_class = "CONFIDENTIAL".to_string(),
        ];
        for (n, change) in others.iter().enumerate() {
            let mut other = add.clone();
            change(&mut other);
            assert_ne!(
                change_subject(&Message::SourceAdd(other)),
                Some(subject.clone()),
                "field {n} is bound"
            );
        }
        let mut confirmed = add;
        confirmed.confirmed = Some(subject.clone());
        assert_eq!(
            change_subject(&Message::SourceAdd(confirmed)),
            Some(subject)
        );
        let sync = SourceSync {
            sync_source_id: "s".to_string(),
        };
        assert_eq!(change_subject(&Message::SourceSync(sync)), None);
        let remove = SourceRemove {
            sync_source_id: "s".to_string(),
        };
        assert_eq!(change_subject(&Message::SourceRemove(remove)), None);
    }

    /// M5 T5.11: adding a tool server and approving a tool are confirmed natively; refusing a
    /// tool narrows and is not.
    #[test]
    fn a_tool_server_and_an_approved_tool_are_changes_to_confirm() {
        let add = ToolServerAdd {
            name: "docs".to_string(),
            url: "https://tools.example.test/mcp".to_string(),
            confirmed: None,
        };
        let subject = change_subject(&Message::ToolServerAdd(add)).expect("a change");
        assert_eq!(subject["url"], "https://tools.example.test/mcp");
        let mut review = ToolReview {
            server_id: "s".to_string(),
            tool: "search".to_string(),
            decision: ToolDecision::Approve,
            digest: Some("d1".to_string()),
            class: Some("R1".to_string()),
            description: None,
            confirmed: None,
        };
        let subject = change_subject(&Message::ToolReview(review.clone())).expect("a change");
        assert_eq!(subject["digest"], "d1");
        assert_eq!(subject["class"], "R1");
        review.decision = ToolDecision::Refuse;
        assert_eq!(change_subject(&Message::ToolReview(review)), None);
    }

    /// M6 T6.1 (ADR-034): approving a run of a plan is confirmed natively; stopping one and
    /// trying a failed step again are not.
    #[test]
    fn starting_a_plan_is_a_change_to_confirm_and_stopping_is_not() {
        let start = PlanStart {
            plan_id: "p".to_string(),
            version: 2,
            sync_id: None,
            confirmed: None,
        };
        let subject = change_subject(&Message::PlanStart(start.clone())).expect("a change");
        assert_eq!(subject["change"], "plan.start");
        assert_eq!(subject["version"], 2);
        assert!(subject.get("sync_id").is_none(), "{subject}");
        // M9 T9.8: the sync a fan-out takes its items from is part of what was confirmed.
        let synced = PlanStart {
            sync_id: Some("sync-2".to_string()),
            ..start
        };
        let with_sync = change_subject(&Message::PlanStart(synced)).expect("a change");
        assert_eq!(with_sync["sync_id"], "sync-2");
        assert_ne!(with_sync, subject);
        let stop = PlanStop {
            plan_run_id: "r".to_string(),
        };
        assert_eq!(change_subject(&Message::PlanStop(stop)), None);
        let retry = PlanRetry {
            plan_run_id: "r".to_string(),
            step: "read".to_string(),
        };
        assert_eq!(change_subject(&Message::PlanRetry(retry)), None);
    }

    /// M9 T9.8: a decision on relations covers the newer versions and removals its confirmation
    /// showed, so its subject names them, as sets; another set is another subject.
    #[test]
    fn a_decision_on_relations_binds_the_newer_versions_and_removals_it_showed() {
        let newer = vec!["s3".to_string(), "s2".to_string()];
        let removals = vec!["r2".to_string(), "r1".to_string()];
        let confirm = KnowledgeConfirm {
            relation_version_ids: vec!["v2".to_string(), "v1".to_string()],
            newer_versions: newer.clone(),
            removals: removals.clone(),
            confirmed: None,
        };
        let look = KnowledgeLook {
            relation_version_ids: vec!["v1".to_string()],
            newer_versions: newer.clone(),
            removals: removals.clone(),
            confirmed: None,
        };
        let correct = KnowledgeCorrect {
            relation_version_id: "v1".to_string(),
            kind: "RUNS_ON".to_string(),
            from: "e1".to_string(),
            to: "e2".to_string(),
            newer_versions: newer,
            removals,
            confirmed: None,
        };
        let messages = [
            Message::KnowledgeConfirm(confirm.clone()),
            Message::KnowledgeLook(look.clone()),
            Message::KnowledgeCorrect(correct.clone()),
        ];
        for message in &messages {
            let subject = change_subject(message).expect("a change");
            assert_eq!(
                subject["newer_versions"],
                serde_json::json!(["s2", "s3"]),
                "{subject}"
            );
            assert_eq!(
                subject["removals"],
                serde_json::json!(["r1", "r2"]),
                "{subject}"
            );
        }
        let fewer = [
            Message::KnowledgeConfirm(KnowledgeConfirm {
                newer_versions: vec!["s2".to_string()],
                ..confirm.clone()
            }),
            Message::KnowledgeConfirm(KnowledgeConfirm {
                removals: Vec::new(),
                ..confirm
            }),
            Message::KnowledgeLook(KnowledgeLook {
                newer_versions: vec!["s3".to_string()],
                ..look.clone()
            }),
            Message::KnowledgeLook(KnowledgeLook {
                removals: vec!["r2".to_string()],
                ..look
            }),
            Message::KnowledgeCorrect(KnowledgeCorrect {
                newer_versions: Vec::new(),
                ..correct.clone()
            }),
            Message::KnowledgeCorrect(KnowledgeCorrect {
                removals: vec!["r1".to_string()],
                ..correct
            }),
        ];
        for (index, other) in fewer.iter().enumerate() {
            assert_ne!(
                change_subject(other),
                change_subject(&messages[index / 2]),
                "{other:?}"
            );
        }
    }

    #[test]
    fn keeping_or_correcting_memory_is_a_change_and_rejecting_is_not() {
        let keep = MemoryKeep {
            memory_item_id: "m1".to_string(),
            expires_at_ms: Some(9),
            newer_versions: vec!["s3".to_string(), "s2".to_string()],
            removals: vec!["r1".to_string()],
            confirmed: None,
        };
        let subject = change_subject(&Message::MemoryKeep(keep)).expect("a change");
        assert_eq!(subject["change"], "memory.keep");
        assert_eq!(subject["memory_item_id"], "m1");
        assert_eq!(subject["expires_at_ms"], 9);
        // M9 T9.8: the subject names what the confirmation showed, as a set.
        assert_eq!(subject["newer_versions"], serde_json::json!(["s2", "s3"]));
        assert_eq!(subject["removals"], serde_json::json!(["r1"]));
        let correct = MemoryCorrect {
            memory_item_id: "m1".to_string(),
            statement: "Revenue grew 12% in Q3 2026.".to_string(),
            expires_at_ms: None,
            newer_versions: Vec::new(),
            removals: vec!["r1".to_string()],
            confirmed: None,
        };
        let subject = change_subject(&Message::MemoryCorrect(correct)).expect("a change");
        assert_eq!(subject["statement"], "Revenue grew 12% in Q3 2026.");
        assert_eq!(subject["removals"], serde_json::json!(["r1"]));
        let reject = MemoryReject {
            memory_item_id: "m1".to_string(),
        };
        assert_eq!(change_subject(&Message::MemoryReject(reject)), None);
    }
}
