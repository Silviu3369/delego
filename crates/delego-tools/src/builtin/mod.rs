//! Built-in tools for W1 (M2 T2.14; architecture.md §8.3, §13.4).
//!
//! | Tool | Class | What it does |
//! | --- | --- | --- |
//! | `workspace.search` | R1, local | scoped full-text search over the run's workspace sources |
//! | `source.read` | R1, local | reads one source of the run's scope, a bounded part at a time |
//! | `inbox.read` | R1, local | ingests a file the user added to the inbox folder (untrusted) and reads it |
//! | `artifact.write` | R2, local | creates a version of a Delego-managed artifact |
//! | `artifact.read` | R1, local | reads one exact version of an artifact of the run's workspace, within its data class (M6 T6.2) |
//! | `note.post` | R2, local | posts a note to the run's plan, shown to its other steps only as data (M6 T6.3) |
//! | `plan.rework`, `plan.mark`, `plan.stop`, `plan.next`, `plan.add_item`, `plan.propose_change` | R2, local | a plan coordinator's moves, each checked by the ledger against the plan (M6 T6.4, T6.6, T6.7) |
//! | `memory.propose` | R2, local | proposes a fact for the person to keep (M5 T5.7); never memory by itself |
//! | `knowledge.schema` | R1, local | the kinds of the knowledge schema the person enabled (M8 T8.6) |
//! | `relation.propose` | R2, local | proposes entities, relations and merges, each on passages the run read (M8 T8.6); never knowledge by itself |
//! | `graph.neighbours` | R1, local | an entity's recorded relations up to 3 steps away, within the run's class (M8 T8.8) |
//! | `graph.impact` | R1, local | the chain of impact Core computes from an entity, within the run's class (M8 T8.8) |
//! | `skill.read` | R1, local | reads a file the run pinned of its skill's `references/` or `assets/` (M5 T5.13) |
//!
//! Invariants protected here:
//! - A tool works only inside the run the dispatcher names ([`ToolRun`]): its workspace, its
//!   data class (never secret data), its taint. Nothing in the arguments widens that.
//! - Every answer is bounded: search by a token budget, reads by a byte limit, inbox files by
//!   size, artifacts by the schema's length limit.
//! - Files are read only through the path rules (`delego_artifacts::paths`): a name the model
//!   gave cannot leave the inbox folder or follow a link out of it.
//! - Blocking work (SQLite, files) runs off the async threads, so the dispatcher's time limit
//!   holds while a tool waits; a write that finishes after the time limit is found again by
//!   re-sending, because `artifact.write` records no new version for unchanged bytes.

mod artifact;
mod artifact_read;
mod graph;
mod inbox;
mod knowledge;
mod memory;
mod moves;
mod note;
mod search;
mod skill;
mod source;

pub use artifact::ArtifactWrite;
pub use artifact_read::ArtifactRead;
pub use graph::{GRAPH_ANSWER_MAX_BYTES, GraphImpact, GraphNeighbours, RecordedGraph};
pub use inbox::InboxRead;
pub use knowledge::{KnowledgeSchemaRead, RelationPropose};
pub use memory::MemoryPropose;
pub use moves::{PlanAddItem, PlanMark, PlanNext, PlanProposeChange, PlanRework, PlanStop};
pub use note::NotePost;
pub use search::WorkspaceSearch;
pub use skill::SkillRead;
pub use source::SourceRead;

use crate::documents::{Documents, ReadsDocuments};
use crate::tool::{BoxFuture, Tool, ToolDescriptor, ToolFailure, ToolOutcome, ToolRun};
use delego_artifacts::store::ContentStore;
use delego_domain::reading::Mark;
use delego_domain::{Clock, DataClass, SideEffectClass, WorkspaceId};
use delego_retrieval::{FileOf, Scope};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// The most text one read gives a model, in bytes.
pub const READ_MAX_BYTES: usize = 16 * 1024;

/// What the built-in tools work on.
#[derive(Clone)]
pub struct Builtins {
    pub database: Arc<Database>,
    pub store: Arc<ContentStore>,
    /// The folder where the user adds external files (`<data directory>\inbox`).
    pub inbox: PathBuf,
    /// What opens the PDF, Word and Excel files there.
    pub reads: Arc<dyn ReadsDocuments>,
    pub clock: Arc<dyn Clock>,
}

impl Builtins {
    fn documents(&self, workspace: WorkspaceId) -> Documents<'_> {
        Documents {
            reads: self.reads.as_ref(),
            store: &self.store,
            database: &self.database,
            workspace,
        }
    }

    /// The built-in tools, ready to register.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        vec![
            Arc::new(WorkspaceSearch::new(self.clone())),
            Arc::new(SourceRead::new(self.clone())),
            Arc::new(InboxRead::new(self.clone())),
            Arc::new(ArtifactWrite::new(self.clone())),
            Arc::new(ArtifactRead::new(self.clone())),
            Arc::new(MemoryPropose::new(self.clone())),
            Arc::new(KnowledgeSchemaRead::new(self.clone())),
            Arc::new(RelationPropose::new(self.clone())),
            Arc::new(GraphNeighbours::new(self.clone())),
            Arc::new(GraphImpact::new(self.clone())),
            Arc::new(NotePost::new(self.clone())),
            Arc::new(PlanRework::new(self.clone())),
            Arc::new(PlanMark::new(self.clone())),
            Arc::new(PlanStop::new(self.clone())),
            Arc::new(PlanNext::new(self.clone())),
            Arc::new(PlanAddItem::new(self.clone())),
            Arc::new(PlanProposeChange::new(self.clone())),
            Arc::new(SkillRead::new(self.clone())),
        ]
    }
}

/// A local tool at version 1 that honours idempotency keys and cannot be queried.
fn descriptor(
    id: &str,
    operation: &str,
    description: &str,
    class: SideEffectClass,
    destination_argument: Option<&str>,
    schema: Value,
) -> ToolDescriptor {
    ToolDescriptor {
        id: id.to_string(),
        version: "1".to_string(),
        operation: operation.to_string(),
        description: description.to_string(),
        class,
        egress: false,
        destination_argument: destination_argument.map(str::to_string),
        schema,
        idempotent: true,
        queryable: false,
        artifact_arguments: Vec::new(),
        artifact_path_argument: None,
    }
}

/// The file a document was read from, as a tool's answer names it (M10 T10.7): its kind, its
/// SHA-256, by which whoever has it can check that it is the one that was read, and, where
/// `unread` says so, what it holds and the answer does not.
fn file_receipt(file: &FileOf, unread: bool) -> Value {
    let mut said = json!({
        "kind": file.format.as_str(),
        "sha256": hex(&file.sha256),
    });
    if unread && let Some(words) = file.unread.words() {
        said["not_read"] = words.into();
    }
    said
}

/// How a person sees a passage in its file, when it is not as other text.
fn marks_words(marks: &[Mark]) -> Vec<&'static str> {
    marks.iter().map(|mark| mark.words()).collect()
}

/// What the run may read: its own workspace, up to its data class (secret data never).
fn scope_of(run: ToolRun) -> Scope {
    Scope {
        workspace: run.workspace,
        max_data_class: run.data_class.min(DataClass::Confidential),
        sources: None,
    }
}

/// A source's origin as a tool's answer gives it, and so as a model is told it. Invariant: no
/// local path reaches a model. A document's `file:<path>` becomes `file:<its file name>`, as the
/// WebView gets it (`shell::for_webview`), so neither the folders nor the Windows user name in
/// them leave the computer with a model call; the full path stays in the local record of the
/// source (Silviu, 25 Nov 2026). A synced document's `sync:<source id>/<path>` becomes
/// `sync:<the source's name>/<path>`, the path in the source's folder (ADR-036, 7, M9 T9.7): the
/// name the person gave, never the id; `sync:<path>` if the source cannot be read. Any other
/// origin (`web:…`) is given as it is.
fn origin_for_model(reader: &Connection, workspace: WorkspaceId, origin: &str) -> String {
    if let Some(path) = origin.strip_prefix("file:") {
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        return format!("file:{name}");
    }
    if let Some(synced) = origin.strip_prefix("sync:") {
        let (source, path) = synced.split_once('/').unwrap_or(("", synced));
        return match delego_ledger::sync_sources::sync_source(reader, workspace, source) {
            Ok(Some(record)) => format!("sync:{}/{path}", record.name),
            _ => format!("sync:{path}"),
        };
    }
    origin.to_string()
}

/// Runs `work` on a blocking thread. If the thread dies, the call ends with `crashed`: a read
/// had no effect (`Definite`), a write may have had one (`Ambiguous`).
fn off_thread<F>(
    work: F,
    crashed: ToolFailure,
) -> BoxFuture<'static, Result<ToolOutcome, ToolFailure>>
where
    F: FnOnce() -> Result<Value, ToolFailure> + Send + 'static,
{
    Box::pin(async move {
        match tokio::task::spawn_blocking(work).await {
            Ok(Ok(receipt)) => Ok(ToolOutcome::Done { receipt }),
            Ok(Err(failure)) => Err(failure),
            Err(_) => Err(crashed),
        }
    })
}

fn text_argument(arguments: &Value, name: &str) -> Result<String, ToolFailure> {
    arguments[name]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| ToolFailure::Definite(format!("argument `{name}` missing")))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
