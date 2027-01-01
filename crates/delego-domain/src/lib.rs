//! Domain types: ids, entities, statuses and errors. No I/O.
//!
//! No clock and no randomness either, with one exception: new ids come from an [`IdSource`],
//! so tests can inject them and only [`SystemIds`] reads the clock and the random source.
//! Vendors and providers are unknown here; protocol families are opaque ids elsewhere
//! (ADR-027).

pub mod canonical;
mod capability;
pub mod chain;
mod classes;
pub mod document;
mod ids;
pub mod outputs;
pub mod reading;
mod status;
mod taint;
pub mod text;
mod time;

pub use capability::ModelCapability;
pub use classes::{DataClass, Locality, SideEffectClass};
pub use ids::{
    ApprovalId, ArtifactId, AttemptId, ConnectionId, DocumentRemovalId, EntityId, EntityMergeId,
    EntityNameId, EntityRelationId, EventId, GrantId, IdError, IdSource, MemoryItemId,
    MergeProposalId, OperationId, PlanId, PlanRunId, ProviderId, RoutineId, RunId, SkillId,
    SourceId, SyncId, SyncSourceId, SystemIds, TaskId, WorkspaceId,
};
pub use status::{OperationStatus, Phase, RunStatus, TransitionError, WaitingReason};
pub use taint::Taint;
pub use time::{Clock, Timestamp};
