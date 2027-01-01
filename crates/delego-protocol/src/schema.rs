//! JSON Schemas for protocol version 1, generated from the Rust types.
//!
//! The committed files in `schemas/protocol/v1/` must equal [`schemas`]; a test fails when they
//! drift. Regenerate them with `DELEGO_BLESS_SCHEMAS=1 cargo test -p delego-protocol`.

use crate::message::{
    AccountAdd, AccountAdded, AccountGet, AccountList, AccountListing, AccountRemove,
    AccountRemoved, AccountResume, AccountResumed, AccountView, AgentAdd, AgentAdded, AgentGet,
    AgentList, AgentListing, AgentRetire, AgentRetired, AgentUpdate, AgentUpdated, AgentView,
    ApprovalDecide, ApprovalDecided, ApprovalList, ApprovalPending, ArtifactContent, ArtifactGet,
    ArtifactList, ArtifactListing, DataPolicyGet, DataPolicySet, DataPolicyState, DocumentAdd,
    DocumentAdded, DocumentList, DocumentListing, DocumentRead, DocumentReadAgain, ErrorBody,
    EventsVerified, EventsVerify, GrantList, GrantListing, GrantRevoke, GrantRevoked, HealthGet,
    HealthStatus, InboxAdd, InboxAdded, MemoryCorrect, MemoryCorrected, MemoryKeep, MemoryKept,
    MemoryList, MemoryListing, MemoryNoteProposed, MemoryProposeNote, MemoryReject, MemoryRejected,
    ModelEnable, ModelEnabled, ModelQualified, ModelQualify, PassageGet, PassageText, ProviderAdd,
    ProviderAdded, ProviderGet, ProviderList, ProviderListing, ProviderModelList, ProviderModels,
    ProviderRemove, ProviderRemoved, ProviderSetEnabled, ProviderTest, ProviderTested,
    ProviderUpdated, ProviderView, RunAnswer, RunAnswered, RunCancel, RunCancelRequested, RunCheck,
    RunChecked, RunEvents, RunGet, RunList, RunListing, RunState, RunWatch, SkillEnable,
    SkillEnabled, SkillImport, SkillImported, SkillList, SkillListing, TaskBrief, TaskBriefed,
    TaskSubmit, TaskSubmitted, ToolList, ToolListing, ToolReview, ToolReviewed, ToolServerAdd,
    ToolServerAdded, ToolServerList, ToolServerListing, ToolServerRefresh, ToolServerRefreshed,
    ToolServerRemove, ToolServerRemoved, WatchlistGet, WatchlistSet, WatchlistState, WorkerHello,
    WorkerWake,
};
use crate::message::{
    BackupList, BackupListing, BackupMade, BackupMake, BackupVerified, BackupVerify,
    CredentialList, CredentialListing, DatabaseCheck, DatabaseChecked, DiagnosticsGet,
    DiagnosticsState, KnowledgeConfirm, KnowledgeCorrect, KnowledgeDecided,
    KnowledgeDecisionPreview, KnowledgeDecisionPreviewed, KnowledgeEntityList,
    KnowledgeEntityListing, KnowledgeEntityShow, KnowledgeEntityShown, KnowledgeImport,
    KnowledgeImportPreview, KnowledgeImportPreviewed, KnowledgeImported, KnowledgeLook,
    KnowledgeMerge, KnowledgeMergeProposalRejected, KnowledgeMergeReject, KnowledgeMergeUndo,
    KnowledgeMerged, KnowledgeReject, KnowledgeRelated, KnowledgeRelatedListing,
    KnowledgeRelationList, KnowledgeRelationListing, KnowledgeRelationShow, KnowledgeRelationShown,
    KnowledgeReview, KnowledgeReviewListing, KnowledgeSchemaAdd, KnowledgeSchemaAdded,
    KnowledgeSchemaEnable, KnowledgeSchemaList, KnowledgeSchemaListing, PlanAdd, PlanAdded,
    PlanGet, PlanItemsPreview, PlanItemsPreviewed, PlanList, PlanListing, PlanPropose, PlanRetried,
    PlanRetry, PlanRunGet, PlanRunShown, PlanShown, PlanStart, PlanStarted, PlanStop, PlanStopped,
    PlanUpdate, PlanUpdated, ProviderResume, ProviderResumed, RelationsListing,
    RelationsNeighbourhood, RetentionGet, RetentionSet, RetentionState, RoutineAdd, RoutineAdded,
    RoutineDisable, RoutineDisabled, RoutineEnable, RoutineEnabled, RoutineGet, RoutineList,
    RoutineListing, RoutineShown, RoutineUpdate, RoutineUpdated, RunExport, RunExported,
    SkillTrial, SkillWrite, SkillWritten, SourceAdd, SourceAdded, SourceGet, SourceList,
    SourceListing, SourceRemove, SourceRemoved, SourceShown, SourceSync, SourceSyncStarted,
    ToolDisable, ToolDisabled, ToolEnable, ToolEnabled, UpdateCheck, UpdateChecked, UpdateGet,
    UpdateInstall, UpdateReady, UpdateState,
};
use schemars::{JsonSchema, schema_for};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

/// Directory of the committed schemas, relative to the workspace root.
pub const SCHEMA_DIR: &str = "schemas/protocol/v1";

/// The envelope, for the schema only. Decoding uses an internal type with `kind` as free text so
/// that an unknown kind gets its own typed error.
#[derive(Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "Envelope")]
#[allow(dead_code)]
struct EnvelopeSchema {
    /// Protocol version; always 1.
    #[schemars(range(min = 1, max = 1))]
    v: u64,
    /// Unique message id.
    id: Uuid,
    /// The id of the request this message answers, or its own id.
    corr: Uuid,
    kind: Kind,
    /// The body for `kind`; see the schema file of that kind.
    body: Value,
}

/// Message kinds of version 1.
#[derive(Serialize, JsonSchema)]
#[allow(dead_code)]
enum Kind {
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "health.get")]
    HealthGet,
    #[serde(rename = "health.status")]
    HealthStatus,
    #[serde(rename = "task.submit")]
    TaskSubmit,
    #[serde(rename = "task.submitted")]
    TaskSubmitted,
    #[serde(rename = "task.brief")]
    TaskBrief,
    #[serde(rename = "task.briefed")]
    TaskBriefed,
    #[serde(rename = "run.get")]
    RunGet,
    #[serde(rename = "run.state")]
    RunState,
    #[serde(rename = "run.watch")]
    RunWatch,
    #[serde(rename = "run.events")]
    RunEvents,
    #[serde(rename = "run.cancel")]
    RunCancel,
    #[serde(rename = "run.cancel_requested")]
    RunCancelRequested,
    #[serde(rename = "run.answer")]
    RunAnswer,
    #[serde(rename = "run.answered")]
    RunAnswered,
    #[serde(rename = "approval.list")]
    ApprovalList,
    #[serde(rename = "approval.pending")]
    ApprovalPending,
    #[serde(rename = "approval.decide")]
    ApprovalDecide,
    #[serde(rename = "approval.decided")]
    ApprovalDecided,
    #[serde(rename = "events.verify")]
    EventsVerify,
    #[serde(rename = "events.verified")]
    EventsVerified,
    #[serde(rename = "worker.hello")]
    WorkerHello,
    #[serde(rename = "worker.wake")]
    WorkerWake,
    #[serde(rename = "provider.add")]
    ProviderAdd,
    #[serde(rename = "provider.added")]
    ProviderAdded,
    #[serde(rename = "provider.list")]
    ProviderList,
    #[serde(rename = "provider.listing")]
    ProviderListing,
    #[serde(rename = "provider.get")]
    ProviderGet,
    #[serde(rename = "provider.state")]
    ProviderState,
    #[serde(rename = "provider.set_enabled")]
    ProviderSetEnabled,
    #[serde(rename = "provider.updated")]
    ProviderUpdated,
    #[serde(rename = "provider.remove")]
    ProviderRemove,
    #[serde(rename = "provider.removed")]
    ProviderRemoved,
    #[serde(rename = "provider.test")]
    ProviderTest,
    #[serde(rename = "provider.tested")]
    ProviderTested,
    #[serde(rename = "model.enable")]
    ModelEnable,
    #[serde(rename = "model.enabled")]
    ModelEnabled,
    #[serde(rename = "model.qualify")]
    ModelQualify,
    #[serde(rename = "model.qualified")]
    ModelQualified,
    #[serde(rename = "document.add")]
    DocumentAdd,
    #[serde(rename = "document.added")]
    DocumentAdded,
    #[serde(rename = "document.read_again")]
    DocumentReadAgain,
    #[serde(rename = "document.read")]
    DocumentRead,
    #[serde(rename = "inbox.add")]
    InboxAdd,
    #[serde(rename = "inbox.added")]
    InboxAdded,
    #[serde(rename = "document.list")]
    DocumentList,
    #[serde(rename = "document.listing")]
    DocumentListing,
    #[serde(rename = "skill.import")]
    SkillImport,
    #[serde(rename = "skill.imported")]
    SkillImported,
    #[serde(rename = "skill.list")]
    SkillList,
    #[serde(rename = "skill.listing")]
    SkillListing,
    #[serde(rename = "skill.enable")]
    SkillEnable,
    #[serde(rename = "skill.enabled")]
    SkillEnabled,
    #[serde(rename = "data_policy.get")]
    DataPolicyGet,
    #[serde(rename = "data_policy.set")]
    DataPolicySet,
    #[serde(rename = "data_policy.state")]
    DataPolicyState,
    #[serde(rename = "watchlist.get")]
    WatchlistGet,
    #[serde(rename = "watchlist.set")]
    WatchlistSet,
    #[serde(rename = "watchlist.state")]
    WatchlistState,
    #[serde(rename = "tool.list")]
    ToolList,
    #[serde(rename = "tool.listing")]
    ToolListing,
    #[serde(rename = "provider.models")]
    ProviderModels,
    #[serde(rename = "provider.model_list")]
    ProviderModelList,
    #[serde(rename = "run.check")]
    RunCheck,
    #[serde(rename = "run.checked")]
    RunChecked,
    #[serde(rename = "run.list")]
    RunList,
    #[serde(rename = "run.listing")]
    RunListing,
    #[serde(rename = "artifact.list")]
    ArtifactList,
    #[serde(rename = "artifact.listing")]
    ArtifactListing,
    #[serde(rename = "artifact.get")]
    ArtifactGet,
    #[serde(rename = "artifact.content")]
    ArtifactContent,
    #[serde(rename = "passage.get")]
    PassageGet,
    #[serde(rename = "passage.text")]
    PassageText,
    #[serde(rename = "account.add")]
    AccountAdd,
    #[serde(rename = "account.added")]
    AccountAdded,
    #[serde(rename = "account.list")]
    AccountList,
    #[serde(rename = "account.listing")]
    AccountListing,
    #[serde(rename = "account.get")]
    AccountGet,
    #[serde(rename = "account.state")]
    AccountState,
    #[serde(rename = "account.remove")]
    AccountRemove,
    #[serde(rename = "account.removed")]
    AccountRemoved,
    #[serde(rename = "account.resume")]
    AccountResume,
    #[serde(rename = "account.resumed")]
    AccountResumed,
    #[serde(rename = "agent.add")]
    AgentAdd,
    #[serde(rename = "agent.added")]
    AgentAdded,
    #[serde(rename = "agent.list")]
    AgentList,
    #[serde(rename = "agent.listing")]
    AgentListing,
    #[serde(rename = "agent.get")]
    AgentGet,
    #[serde(rename = "agent.state")]
    AgentState,
    #[serde(rename = "agent.update")]
    AgentUpdate,
    #[serde(rename = "agent.updated")]
    AgentUpdated,
    #[serde(rename = "agent.retire")]
    AgentRetire,
    #[serde(rename = "agent.retired")]
    AgentRetired,
    #[serde(rename = "grant.list")]
    GrantList,
    #[serde(rename = "grant.listing")]
    GrantListing,
    #[serde(rename = "grant.revoke")]
    GrantRevoke,
    #[serde(rename = "grant.revoked")]
    GrantRevoked,
    #[serde(rename = "tool_server.add")]
    ToolServerAdd,
    #[serde(rename = "tool_server.added")]
    ToolServerAdded,
    #[serde(rename = "tool_server.list")]
    ToolServerList,
    #[serde(rename = "tool_server.listing")]
    ToolServerListing,
    #[serde(rename = "tool_server.refresh")]
    ToolServerRefresh,
    #[serde(rename = "tool_server.refreshed")]
    ToolServerRefreshed,
    #[serde(rename = "tool_server.remove")]
    ToolServerRemove,
    #[serde(rename = "tool_server.removed")]
    ToolServerRemoved,
    #[serde(rename = "tool.review")]
    ToolReview,
    #[serde(rename = "tool.reviewed")]
    ToolReviewed,
    #[serde(rename = "memory.list")]
    MemoryList,
    #[serde(rename = "memory.listing")]
    MemoryListing,
    #[serde(rename = "memory.keep")]
    MemoryKeep,
    #[serde(rename = "memory.kept")]
    MemoryKept,
    #[serde(rename = "memory.reject")]
    MemoryReject,
    #[serde(rename = "memory.rejected")]
    MemoryRejected,
    #[serde(rename = "memory.correct")]
    MemoryCorrect,
    #[serde(rename = "memory.corrected")]
    MemoryCorrected,
    #[serde(rename = "memory.propose_note")]
    MemoryProposeNote,
    #[serde(rename = "memory.note_proposed")]
    MemoryNoteProposed,
    #[serde(rename = "routine.add")]
    RoutineAdd,
    #[serde(rename = "routine.added")]
    RoutineAdded,
    #[serde(rename = "routine.update")]
    RoutineUpdate,
    #[serde(rename = "routine.updated")]
    RoutineUpdated,
    #[serde(rename = "routine.enable")]
    RoutineEnable,
    #[serde(rename = "routine.enabled")]
    RoutineEnabled,
    #[serde(rename = "routine.disable")]
    RoutineDisable,
    #[serde(rename = "routine.disabled")]
    RoutineDisabled,
    #[serde(rename = "routine.list")]
    RoutineList,
    #[serde(rename = "routine.listing")]
    RoutineListing,
    #[serde(rename = "routine.get")]
    RoutineGet,
    #[serde(rename = "routine.shown")]
    RoutineShown,
    #[serde(rename = "tool.disable")]
    ToolDisable,
    #[serde(rename = "tool.disabled")]
    ToolDisabled,
    #[serde(rename = "tool.enable")]
    ToolEnable,
    #[serde(rename = "tool.enabled")]
    ToolEnabled,
    #[serde(rename = "skill.write")]
    SkillWrite,
    #[serde(rename = "skill.written")]
    SkillWritten,
    #[serde(rename = "skill.trial")]
    SkillTrial,
    #[serde(rename = "plan.add")]
    PlanAdd,
    #[serde(rename = "plan.added")]
    PlanAdded,
    #[serde(rename = "plan.update")]
    PlanUpdate,
    #[serde(rename = "plan.updated")]
    PlanUpdated,
    #[serde(rename = "plan.list")]
    PlanList,
    #[serde(rename = "plan.listing")]
    PlanListing,
    #[serde(rename = "plan.get")]
    PlanGet,
    #[serde(rename = "plan.shown")]
    PlanShown,
    #[serde(rename = "plan.start")]
    PlanStart,
    #[serde(rename = "plan.started")]
    PlanStarted,
    #[serde(rename = "plan.items_preview")]
    PlanItemsPreview,
    #[serde(rename = "plan.items_previewed")]
    PlanItemsPreviewed,
    #[serde(rename = "plan.stop")]
    PlanStop,
    #[serde(rename = "plan.stopped")]
    PlanStopped,
    #[serde(rename = "plan.retry")]
    PlanRetry,
    #[serde(rename = "plan.retried")]
    PlanRetried,
    #[serde(rename = "plan.run.get")]
    PlanRunGet,
    #[serde(rename = "plan.run.shown")]
    PlanRunShown,
    #[serde(rename = "plan.propose")]
    PlanPropose,
    #[serde(rename = "backup.make")]
    BackupMake,
    #[serde(rename = "backup.made")]
    BackupMade,
    #[serde(rename = "backup.list")]
    BackupList,
    #[serde(rename = "backup.listing")]
    BackupListing,
    #[serde(rename = "backup.verify")]
    BackupVerify,
    #[serde(rename = "backup.verified")]
    BackupVerified,
    #[serde(rename = "provider.resume")]
    ProviderResume,
    #[serde(rename = "provider.resumed")]
    ProviderResumed,
    #[serde(rename = "credential.list")]
    CredentialList,
    #[serde(rename = "credential.listing")]
    CredentialListing,
    #[serde(rename = "update.check")]
    UpdateCheck,
    #[serde(rename = "update.checked")]
    UpdateChecked,
    #[serde(rename = "update.install")]
    UpdateInstall,
    #[serde(rename = "update.ready")]
    UpdateReady,
    #[serde(rename = "update.get")]
    UpdateGet,
    #[serde(rename = "update.state")]
    UpdateState,
    #[serde(rename = "retention.get")]
    RetentionGet,
    #[serde(rename = "retention.set")]
    RetentionSet,
    #[serde(rename = "retention.state")]
    RetentionState,
    #[serde(rename = "run.export")]
    RunExport,
    #[serde(rename = "run.exported")]
    RunExported,
    #[serde(rename = "diagnostics.get")]
    DiagnosticsGet,
    #[serde(rename = "diagnostics.state")]
    DiagnosticsState,
    #[serde(rename = "database.check")]
    DatabaseCheck,
    #[serde(rename = "database.checked")]
    DatabaseChecked,
    #[serde(rename = "relations.neighbourhood")]
    RelationsNeighbourhood,
    #[serde(rename = "relations.listing")]
    RelationsListing,
    #[serde(rename = "knowledge.entity_list")]
    KnowledgeEntityList,
    #[serde(rename = "knowledge.entity_listing")]
    KnowledgeEntityListing,
    #[serde(rename = "knowledge.entity_show")]
    KnowledgeEntityShow,
    #[serde(rename = "knowledge.entity_shown")]
    KnowledgeEntityShown,
    #[serde(rename = "knowledge.relation_list")]
    KnowledgeRelationList,
    #[serde(rename = "knowledge.relation_listing")]
    KnowledgeRelationListing,
    #[serde(rename = "knowledge.relation_show")]
    KnowledgeRelationShow,
    #[serde(rename = "knowledge.relation_shown")]
    KnowledgeRelationShown,
    #[serde(rename = "knowledge.schema_list")]
    KnowledgeSchemaList,
    #[serde(rename = "knowledge.schema_listing")]
    KnowledgeSchemaListing,
    #[serde(rename = "knowledge.schema_add")]
    KnowledgeSchemaAdd,
    #[serde(rename = "knowledge.schema_added")]
    KnowledgeSchemaAdded,
    #[serde(rename = "knowledge.schema_enable")]
    KnowledgeSchemaEnable,
    #[serde(rename = "knowledge.import_preview")]
    KnowledgeImportPreview,
    #[serde(rename = "knowledge.import_previewed")]
    KnowledgeImportPreviewed,
    #[serde(rename = "knowledge.import")]
    KnowledgeImport,
    #[serde(rename = "knowledge.imported")]
    KnowledgeImported,
    #[serde(rename = "knowledge.review")]
    KnowledgeReview,
    #[serde(rename = "knowledge.review_listing")]
    KnowledgeReviewListing,
    #[serde(rename = "knowledge.decision_preview")]
    KnowledgeDecisionPreview,
    #[serde(rename = "knowledge.decision_previewed")]
    KnowledgeDecisionPreviewed,
    #[serde(rename = "knowledge.confirm")]
    KnowledgeConfirm,
    #[serde(rename = "knowledge.look")]
    KnowledgeLook,
    #[serde(rename = "knowledge.correct")]
    KnowledgeCorrect,
    #[serde(rename = "knowledge.reject")]
    KnowledgeReject,
    #[serde(rename = "knowledge.decided")]
    KnowledgeDecided,
    #[serde(rename = "knowledge.merge")]
    KnowledgeMerge,
    #[serde(rename = "knowledge.merge_undo")]
    KnowledgeMergeUndo,
    #[serde(rename = "knowledge.merged")]
    KnowledgeMerged,
    #[serde(rename = "knowledge.merge_reject")]
    KnowledgeMergeReject,
    #[serde(rename = "knowledge.merge_proposal_rejected")]
    KnowledgeMergeProposalRejected,
    #[serde(rename = "knowledge.related")]
    KnowledgeRelated,
    #[serde(rename = "knowledge.related_listing")]
    KnowledgeRelatedListing,
    #[serde(rename = "source.add")]
    SourceAdd,
    #[serde(rename = "source.added")]
    SourceAdded,
    #[serde(rename = "source.list")]
    SourceList,
    #[serde(rename = "source.listing")]
    SourceListing,
    #[serde(rename = "source.get")]
    SourceGet,
    #[serde(rename = "source.shown")]
    SourceShown,
    #[serde(rename = "source.sync")]
    SourceSync,
    #[serde(rename = "source.sync_started")]
    SourceSyncStarted,
    #[serde(rename = "source.remove")]
    SourceRemove,
    #[serde(rename = "source.removed")]
    SourceRemoved,
}

/// Every schema file as (file name, schema), in a fixed order.
pub fn schemas() -> Vec<(&'static str, Value)> {
    fn value(schema: schemars::Schema) -> Value {
        serde_json::to_value(schema).expect("a schema is plain JSON")
    }
    vec![
        ("envelope.json", value(schema_for!(EnvelopeSchema))),
        ("error.json", value(schema_for!(ErrorBody))),
        ("health.get.json", value(schema_for!(HealthGet))),
        ("health.status.json", value(schema_for!(HealthStatus))),
        ("task.submit.json", value(schema_for!(TaskSubmit))),
        ("task.submitted.json", value(schema_for!(TaskSubmitted))),
        ("task.brief.json", value(schema_for!(TaskBrief))),
        ("task.briefed.json", value(schema_for!(TaskBriefed))),
        ("run.get.json", value(schema_for!(RunGet))),
        ("run.state.json", value(schema_for!(RunState))),
        ("run.watch.json", value(schema_for!(RunWatch))),
        ("run.events.json", value(schema_for!(RunEvents))),
        ("run.cancel.json", value(schema_for!(RunCancel))),
        (
            "run.cancel_requested.json",
            value(schema_for!(RunCancelRequested)),
        ),
        ("run.answer.json", value(schema_for!(RunAnswer))),
        ("run.answered.json", value(schema_for!(RunAnswered))),
        ("approval.list.json", value(schema_for!(ApprovalList))),
        ("approval.pending.json", value(schema_for!(ApprovalPending))),
        ("approval.decide.json", value(schema_for!(ApprovalDecide))),
        ("approval.decided.json", value(schema_for!(ApprovalDecided))),
        ("events.verify.json", value(schema_for!(EventsVerify))),
        ("events.verified.json", value(schema_for!(EventsVerified))),
        ("worker.hello.json", value(schema_for!(WorkerHello))),
        ("worker.wake.json", value(schema_for!(WorkerWake))),
        ("provider.add.json", value(schema_for!(ProviderAdd))),
        ("provider.added.json", value(schema_for!(ProviderAdded))),
        ("provider.list.json", value(schema_for!(ProviderList))),
        ("provider.listing.json", value(schema_for!(ProviderListing))),
        ("provider.get.json", value(schema_for!(ProviderGet))),
        ("provider.state.json", value(schema_for!(ProviderView))),
        (
            "provider.set_enabled.json",
            value(schema_for!(ProviderSetEnabled)),
        ),
        ("provider.updated.json", value(schema_for!(ProviderUpdated))),
        ("provider.remove.json", value(schema_for!(ProviderRemove))),
        ("provider.removed.json", value(schema_for!(ProviderRemoved))),
        ("provider.test.json", value(schema_for!(ProviderTest))),
        ("provider.tested.json", value(schema_for!(ProviderTested))),
        ("model.enable.json", value(schema_for!(ModelEnable))),
        ("model.enabled.json", value(schema_for!(ModelEnabled))),
        ("model.qualify.json", value(schema_for!(ModelQualify))),
        ("model.qualified.json", value(schema_for!(ModelQualified))),
        ("document.add.json", value(schema_for!(DocumentAdd))),
        ("document.added.json", value(schema_for!(DocumentAdded))),
        (
            "document.read_again.json",
            value(schema_for!(DocumentReadAgain)),
        ),
        ("document.read.json", value(schema_for!(DocumentRead))),
        ("inbox.add.json", value(schema_for!(InboxAdd))),
        ("inbox.added.json", value(schema_for!(InboxAdded))),
        ("document.list.json", value(schema_for!(DocumentList))),
        ("document.listing.json", value(schema_for!(DocumentListing))),
        ("skill.import.json", value(schema_for!(SkillImport))),
        ("skill.imported.json", value(schema_for!(SkillImported))),
        ("skill.list.json", value(schema_for!(SkillList))),
        ("skill.listing.json", value(schema_for!(SkillListing))),
        ("skill.enable.json", value(schema_for!(SkillEnable))),
        ("skill.enabled.json", value(schema_for!(SkillEnabled))),
        ("data_policy.get.json", value(schema_for!(DataPolicyGet))),
        ("data_policy.set.json", value(schema_for!(DataPolicySet))),
        (
            "data_policy.state.json",
            value(schema_for!(DataPolicyState)),
        ),
        ("watchlist.get.json", value(schema_for!(WatchlistGet))),
        ("watchlist.set.json", value(schema_for!(WatchlistSet))),
        ("watchlist.state.json", value(schema_for!(WatchlistState))),
        ("tool.list.json", value(schema_for!(ToolList))),
        ("tool.listing.json", value(schema_for!(ToolListing))),
        ("provider.models.json", value(schema_for!(ProviderModels))),
        (
            "provider.model_list.json",
            value(schema_for!(ProviderModelList)),
        ),
        ("run.check.json", value(schema_for!(RunCheck))),
        ("run.checked.json", value(schema_for!(RunChecked))),
        ("run.list.json", value(schema_for!(RunList))),
        ("run.listing.json", value(schema_for!(RunListing))),
        ("artifact.list.json", value(schema_for!(ArtifactList))),
        ("artifact.listing.json", value(schema_for!(ArtifactListing))),
        ("artifact.get.json", value(schema_for!(ArtifactGet))),
        ("artifact.content.json", value(schema_for!(ArtifactContent))),
        ("passage.get.json", value(schema_for!(PassageGet))),
        ("passage.text.json", value(schema_for!(PassageText))),
        ("account.add.json", value(schema_for!(AccountAdd))),
        ("account.added.json", value(schema_for!(AccountAdded))),
        ("account.list.json", value(schema_for!(AccountList))),
        ("account.listing.json", value(schema_for!(AccountListing))),
        ("account.get.json", value(schema_for!(AccountGet))),
        ("account.state.json", value(schema_for!(AccountView))),
        ("account.remove.json", value(schema_for!(AccountRemove))),
        ("account.removed.json", value(schema_for!(AccountRemoved))),
        ("account.resume.json", value(schema_for!(AccountResume))),
        ("account.resumed.json", value(schema_for!(AccountResumed))),
        ("agent.add.json", value(schema_for!(AgentAdd))),
        ("agent.added.json", value(schema_for!(AgentAdded))),
        ("agent.list.json", value(schema_for!(AgentList))),
        ("agent.listing.json", value(schema_for!(AgentListing))),
        ("agent.get.json", value(schema_for!(AgentGet))),
        ("agent.state.json", value(schema_for!(AgentView))),
        ("agent.update.json", value(schema_for!(AgentUpdate))),
        ("agent.updated.json", value(schema_for!(AgentUpdated))),
        ("agent.retire.json", value(schema_for!(AgentRetire))),
        ("agent.retired.json", value(schema_for!(AgentRetired))),
        ("grant.list.json", value(schema_for!(GrantList))),
        ("grant.listing.json", value(schema_for!(GrantListing))),
        ("grant.revoke.json", value(schema_for!(GrantRevoke))),
        ("grant.revoked.json", value(schema_for!(GrantRevoked))),
        ("tool_server.add.json", value(schema_for!(ToolServerAdd))),
        (
            "tool_server.added.json",
            value(schema_for!(ToolServerAdded)),
        ),
        ("tool_server.list.json", value(schema_for!(ToolServerList))),
        (
            "tool_server.listing.json",
            value(schema_for!(ToolServerListing)),
        ),
        (
            "tool_server.refresh.json",
            value(schema_for!(ToolServerRefresh)),
        ),
        (
            "tool_server.refreshed.json",
            value(schema_for!(ToolServerRefreshed)),
        ),
        (
            "tool_server.remove.json",
            value(schema_for!(ToolServerRemove)),
        ),
        (
            "tool_server.removed.json",
            value(schema_for!(ToolServerRemoved)),
        ),
        ("tool.review.json", value(schema_for!(ToolReview))),
        ("tool.reviewed.json", value(schema_for!(ToolReviewed))),
        ("memory.list.json", value(schema_for!(MemoryList))),
        ("memory.listing.json", value(schema_for!(MemoryListing))),
        ("memory.keep.json", value(schema_for!(MemoryKeep))),
        ("memory.kept.json", value(schema_for!(MemoryKept))),
        ("memory.reject.json", value(schema_for!(MemoryReject))),
        ("memory.rejected.json", value(schema_for!(MemoryRejected))),
        ("memory.correct.json", value(schema_for!(MemoryCorrect))),
        ("memory.corrected.json", value(schema_for!(MemoryCorrected))),
        (
            "memory.propose_note.json",
            value(schema_for!(MemoryProposeNote)),
        ),
        (
            "memory.note_proposed.json",
            value(schema_for!(MemoryNoteProposed)),
        ),
        ("routine.add.json", value(schema_for!(RoutineAdd))),
        ("routine.added.json", value(schema_for!(RoutineAdded))),
        ("routine.update.json", value(schema_for!(RoutineUpdate))),
        ("routine.updated.json", value(schema_for!(RoutineUpdated))),
        ("routine.enable.json", value(schema_for!(RoutineEnable))),
        ("routine.enabled.json", value(schema_for!(RoutineEnabled))),
        ("routine.disable.json", value(schema_for!(RoutineDisable))),
        ("routine.disabled.json", value(schema_for!(RoutineDisabled))),
        ("routine.list.json", value(schema_for!(RoutineList))),
        ("routine.listing.json", value(schema_for!(RoutineListing))),
        ("routine.get.json", value(schema_for!(RoutineGet))),
        ("routine.shown.json", value(schema_for!(RoutineShown))),
        ("tool.disable.json", value(schema_for!(ToolDisable))),
        ("tool.disabled.json", value(schema_for!(ToolDisabled))),
        ("tool.enable.json", value(schema_for!(ToolEnable))),
        ("tool.enabled.json", value(schema_for!(ToolEnabled))),
        ("skill.write.json", value(schema_for!(SkillWrite))),
        ("skill.written.json", value(schema_for!(SkillWritten))),
        ("skill.trial.json", value(schema_for!(SkillTrial))),
        ("plan.add.json", value(schema_for!(PlanAdd))),
        ("plan.added.json", value(schema_for!(PlanAdded))),
        ("plan.update.json", value(schema_for!(PlanUpdate))),
        ("plan.updated.json", value(schema_for!(PlanUpdated))),
        ("plan.list.json", value(schema_for!(PlanList))),
        ("plan.listing.json", value(schema_for!(PlanListing))),
        ("plan.get.json", value(schema_for!(PlanGet))),
        ("plan.shown.json", value(schema_for!(PlanShown))),
        ("plan.start.json", value(schema_for!(PlanStart))),
        ("plan.started.json", value(schema_for!(PlanStarted))),
        (
            "plan.items_preview.json",
            value(schema_for!(PlanItemsPreview)),
        ),
        (
            "plan.items_previewed.json",
            value(schema_for!(PlanItemsPreviewed)),
        ),
        ("plan.stop.json", value(schema_for!(PlanStop))),
        ("plan.stopped.json", value(schema_for!(PlanStopped))),
        ("plan.retry.json", value(schema_for!(PlanRetry))),
        ("plan.propose.json", value(schema_for!(PlanPropose))),
        ("plan.retried.json", value(schema_for!(PlanRetried))),
        ("plan.run.get.json", value(schema_for!(PlanRunGet))),
        ("plan.run.shown.json", value(schema_for!(PlanRunShown))),
        ("backup.make.json", value(schema_for!(BackupMake))),
        ("backup.made.json", value(schema_for!(BackupMade))),
        ("backup.list.json", value(schema_for!(BackupList))),
        ("backup.listing.json", value(schema_for!(BackupListing))),
        ("backup.verify.json", value(schema_for!(BackupVerify))),
        ("backup.verified.json", value(schema_for!(BackupVerified))),
        ("provider.resume.json", value(schema_for!(ProviderResume))),
        ("provider.resumed.json", value(schema_for!(ProviderResumed))),
        ("credential.list.json", value(schema_for!(CredentialList))),
        (
            "credential.listing.json",
            value(schema_for!(CredentialListing)),
        ),
        ("update.check.json", value(schema_for!(UpdateCheck))),
        ("update.checked.json", value(schema_for!(UpdateChecked))),
        ("update.install.json", value(schema_for!(UpdateInstall))),
        ("update.ready.json", value(schema_for!(UpdateReady))),
        ("update.get.json", value(schema_for!(UpdateGet))),
        ("update.state.json", value(schema_for!(UpdateState))),
        ("retention.get.json", value(schema_for!(RetentionGet))),
        ("retention.set.json", value(schema_for!(RetentionSet))),
        ("retention.state.json", value(schema_for!(RetentionState))),
        ("run.export.json", value(schema_for!(RunExport))),
        ("run.exported.json", value(schema_for!(RunExported))),
        ("diagnostics.get.json", value(schema_for!(DiagnosticsGet))),
        (
            "diagnostics.state.json",
            value(schema_for!(DiagnosticsState)),
        ),
        ("database.check.json", value(schema_for!(DatabaseCheck))),
        ("database.checked.json", value(schema_for!(DatabaseChecked))),
        (
            "relations.neighbourhood.json",
            value(schema_for!(RelationsNeighbourhood)),
        ),
        (
            "relations.listing.json",
            value(schema_for!(RelationsListing)),
        ),
        (
            "knowledge.entity_list.json",
            value(schema_for!(KnowledgeEntityList)),
        ),
        (
            "knowledge.entity_listing.json",
            value(schema_for!(KnowledgeEntityListing)),
        ),
        (
            "knowledge.entity_show.json",
            value(schema_for!(KnowledgeEntityShow)),
        ),
        (
            "knowledge.entity_shown.json",
            value(schema_for!(KnowledgeEntityShown)),
        ),
        (
            "knowledge.relation_list.json",
            value(schema_for!(KnowledgeRelationList)),
        ),
        (
            "knowledge.relation_listing.json",
            value(schema_for!(KnowledgeRelationListing)),
        ),
        (
            "knowledge.relation_show.json",
            value(schema_for!(KnowledgeRelationShow)),
        ),
        (
            "knowledge.relation_shown.json",
            value(schema_for!(KnowledgeRelationShown)),
        ),
        (
            "knowledge.schema_list.json",
            value(schema_for!(KnowledgeSchemaList)),
        ),
        (
            "knowledge.schema_listing.json",
            value(schema_for!(KnowledgeSchemaListing)),
        ),
        (
            "knowledge.schema_add.json",
            value(schema_for!(KnowledgeSchemaAdd)),
        ),
        (
            "knowledge.schema_added.json",
            value(schema_for!(KnowledgeSchemaAdded)),
        ),
        (
            "knowledge.schema_enable.json",
            value(schema_for!(KnowledgeSchemaEnable)),
        ),
        (
            "knowledge.import_preview.json",
            value(schema_for!(KnowledgeImportPreview)),
        ),
        (
            "knowledge.import_previewed.json",
            value(schema_for!(KnowledgeImportPreviewed)),
        ),
        ("knowledge.import.json", value(schema_for!(KnowledgeImport))),
        (
            "knowledge.imported.json",
            value(schema_for!(KnowledgeImported)),
        ),
        ("knowledge.review.json", value(schema_for!(KnowledgeReview))),
        (
            "knowledge.review_listing.json",
            value(schema_for!(KnowledgeReviewListing)),
        ),
        (
            "knowledge.decision_preview.json",
            value(schema_for!(KnowledgeDecisionPreview)),
        ),
        (
            "knowledge.decision_previewed.json",
            value(schema_for!(KnowledgeDecisionPreviewed)),
        ),
        (
            "knowledge.confirm.json",
            value(schema_for!(KnowledgeConfirm)),
        ),
        ("knowledge.look.json", value(schema_for!(KnowledgeLook))),
        (
            "knowledge.correct.json",
            value(schema_for!(KnowledgeCorrect)),
        ),
        ("knowledge.reject.json", value(schema_for!(KnowledgeReject))),
        (
            "knowledge.decided.json",
            value(schema_for!(KnowledgeDecided)),
        ),
        ("knowledge.merge.json", value(schema_for!(KnowledgeMerge))),
        (
            "knowledge.merge_undo.json",
            value(schema_for!(KnowledgeMergeUndo)),
        ),
        ("knowledge.merged.json", value(schema_for!(KnowledgeMerged))),
        (
            "knowledge.merge_reject.json",
            value(schema_for!(KnowledgeMergeReject)),
        ),
        (
            "knowledge.merge_proposal_rejected.json",
            value(schema_for!(KnowledgeMergeProposalRejected)),
        ),
        (
            "knowledge.related.json",
            value(schema_for!(KnowledgeRelated)),
        ),
        (
            "knowledge.related_listing.json",
            value(schema_for!(KnowledgeRelatedListing)),
        ),
        ("source.add.json", value(schema_for!(SourceAdd))),
        ("source.added.json", value(schema_for!(SourceAdded))),
        ("source.list.json", value(schema_for!(SourceList))),
        ("source.listing.json", value(schema_for!(SourceListing))),
        ("source.get.json", value(schema_for!(SourceGet))),
        ("source.shown.json", value(schema_for!(SourceShown))),
        ("source.sync.json", value(schema_for!(SourceSync))),
        (
            "source.sync_started.json",
            value(schema_for!(SourceSyncStarted)),
        ),
        ("source.remove.json", value(schema_for!(SourceRemove))),
        ("source.removed.json", value(schema_for!(SourceRemoved))),
    ]
}
