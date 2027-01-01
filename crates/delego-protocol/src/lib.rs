//! IPC messages, framing and schema versions between the desktop shell, `ctl` and Core
//! (architecture.md §10.2).
//!
//! On the wire: a 4-byte little-endian length, then exactly that many bytes of UTF-8 JSON
//! holding one envelope `{ "v": 1, "id": "<uuid>", "corr": "<uuid>", "kind": "<name>",
//! "body": { … } }`.
//!
//! Every frame is treated as hostile input. The length is checked before anything is
//! allocated, then UTF-8, JSON, the version, the envelope fields, the kind and the body are
//! checked in that order, each with its own typed error.

mod error;
mod frame;
mod message;
pub mod schema;
pub mod text;

pub use error::ProtocolError;
pub use frame::{
    HEADER_BYTES, MAX_PAYLOAD_BYTES, decode_frame, decode_payload, encode_frame, payload_len,
    read_frame,
};
pub use message::{
    AccountAdd, AccountAdded, AccountGet, AccountList, AccountListing, AccountRemove,
    AccountRemoved, AccountResume, AccountResumed, AccountView, AgentAdd, AgentAdded, AgentGet,
    AgentLimits, AgentList, AgentListing, AgentModel, AgentRetire, AgentRetired, AgentTool,
    AgentUpdate, AgentUpdated, AgentView, ApprovalAnswer, ApprovalDecide, ApprovalDecided,
    ApprovalList, ApprovalPending, ApprovalView, ArtifactContent, ArtifactGet, ArtifactList,
    ArtifactListing, ArtifactSummary, BackupFailure, BackupList, BackupListing, BackupMade,
    BackupMake, BackupVerified, BackupVerify, BackupView, BackupsState, BriefModel, BriefSkill,
    BriefTool, BundleStreamView, ChainHead, ConnectionNameView, ConnectorView, ContentDeletedView,
    ContentStoreState, CoreRunning, CredentialList, CredentialListing, CredentialView, DamagedFile,
    DataPolicyGet, DataPolicySet, DataPolicyState, DatabaseCheck, DatabaseChecked, DatabaseState,
    DiagnosticsGet, DiagnosticsState, DocumentAdd, DocumentAdded, DocumentList, DocumentListing,
    DocumentRead, DocumentReadAgain, DocumentRemovalView, DocumentRemovedView, DocumentView,
    Envelope, ErrorBody, ErrorCode, ErrorKind, EventView, EventsVerified, EventsVerify, FiringView,
    GrantList, GrantListing, GrantRevoke, GrantRevoked, GrantScope, GrantView, HealthGet,
    HealthStatus, InboxAdd, InboxAdded, KnowledgeChangedLineView, KnowledgeConfirm,
    KnowledgeCorrect, KnowledgeDecided, KnowledgeDecisionPreview, KnowledgeDecisionPreviewed,
    KnowledgeDecisionView, KnowledgeDocumentView, KnowledgeEntityBriefView, KnowledgeEntityList,
    KnowledgeEntityListing, KnowledgeEntityShow, KnowledgeEntityShown, KnowledgeEntityView,
    KnowledgeImport, KnowledgeImportEnd, KnowledgeImportLineView, KnowledgeImportMap,
    KnowledgeImportPlanView, KnowledgeImportPreview, KnowledgeImportPreviewed,
    KnowledgeImportRowView, KnowledgeImportWaitingView, KnowledgeImported, KnowledgeKindPairView,
    KnowledgeLook, KnowledgeMerge, KnowledgeMergeProposalRejected, KnowledgeMergeProposalView,
    KnowledgeMergeReject, KnowledgeMergeUndo, KnowledgeMerged, KnowledgeNameStatementView,
    KnowledgeNameView, KnowledgeNoRelationsView, KnowledgeRefusedRowView, KnowledgeReject,
    KnowledgeRelated, KnowledgeRelatedListing, KnowledgeRelationKindView, KnowledgeRelationList,
    KnowledgeRelationListing, KnowledgeRelationShow, KnowledgeRelationShown, KnowledgeRelationView,
    KnowledgeRemovedView, KnowledgeReview, KnowledgeReviewListing, KnowledgeSchemaAdd,
    KnowledgeSchemaAdded, KnowledgeSchemaEnable, KnowledgeSchemaList, KnowledgeSchemaListing,
    KnowledgeSchemaView, KnowledgeSourceView, LogsState, MemoryCorrect, MemoryCorrected,
    MemoryItemView, MemoryKeep, MemoryKept, MemoryList, MemoryListing, MemoryNoteProposed,
    MemoryNoteView, MemoryProposeNote, MemoryReject, MemoryRejected, Message, ModelEnable,
    ModelEnabled, ModelQualified, ModelQualify, ModelView, PROTOCOL_VERSION, PassageGet,
    PassageText, PlanAdd, PlanAdded, PlanDefinition, PlanFanOut, PlanGet, PlanInput, PlanIssueView,
    PlanItemView, PlanItemsPreview, PlanItemsPreviewed, PlanLimitsView, PlanList, PlanListing,
    PlanMoveView, PlanNoteView, PlanOriginView, PlanOutputView, PlanProposalView, PlanPropose,
    PlanRetried, PlanRetry, PlanRunGet, PlanRunShown, PlanRunStepView, PlanRunView, PlanShown,
    PlanStart, PlanStarted, PlanStepDefinition, PlanStepItemsView, PlanStepView, PlanStop,
    PlanStopped, PlanSummaryView, PlanSyncView, PlanToolView, PlanUpdate, PlanUpdated, PlanView,
    ProviderAdd, ProviderAdded, ProviderGet, ProviderList, ProviderListing, ProviderModelList,
    ProviderModels, ProviderRemove, ProviderRemoved, ProviderResume, ProviderResumed,
    ProviderSetEnabled, ProviderTest, ProviderTested, ProviderUpdated, ProviderView,
    QualificationPause, ReadFromView, RelatedItemView, RelatedView, RelationsListing,
    RelationsNeighbourhood, RetentionGet, RetentionNow, RetentionSet, RetentionState,
    RetentionSweep, RoutineAdd, RoutineAdded, RoutineDefinition, RoutineDisable, RoutineDisabled,
    RoutineEnable, RoutineEnabled, RoutineGet, RoutineList, RoutineListing, RoutineShown,
    RoutineUpdate, RoutineUpdated, RoutineView, RunAnswer, RunAnswered, RunCancel,
    RunCancelRequested, RunCheck, RunChecked, RunEvents, RunExport, RunExported, RunGet, RunList,
    RunListing, RunState, RunSummary, RunWatch, SameContentView, ServerToolView, SkillEnable,
    SkillEnabled, SkillImport, SkillImported, SkillList, SkillListing, SkillTrial, SkillTrialModel,
    SkillView, SkillWrite, SkillWritten, SkippedFileView, SourceAdd, SourceAdded, SourceGet,
    SourceList, SourceListing, SourceRemove, SourceRemoved, SourceShown, SourceSync,
    SourceSyncStarted, SourceView, SyncChangeView, SyncView, SyncedFromView, TaskBrief,
    TaskBriefed, TaskSubmit, TaskSubmitted, ToolDecision, ToolDisable, ToolDisabled, ToolEnable,
    ToolEnabled, ToolList, ToolListing, ToolReview, ToolReviewed, ToolServerAdd, ToolServerAdded,
    ToolServerList, ToolServerListing, ToolServerRefresh, ToolServerRefreshed, ToolServerRemove,
    ToolServerRemoved, ToolServerView, ToolView, UpdateCheck, UpdateChecked, UpdateGet,
    UpdateInstall, UpdateOutcome, UpdateReady, UpdateState, WatchedItem, WatchlistGet,
    WatchlistSet, WatchlistState, WorkerHello, WorkerRunning, WorkerWake, change_subject, widens,
};
