//! The relationship view (M7 T7.13; architecture.md §17; ADR-020): "Related" on the page of a
//! run, an output or a document. The relations are those Delego's own records state, read from
//! the event log into the `relations` table (`delego_ledger::relations`); this module keeps that
//! table current, answers `relations.neighbourhood`, and names each item as a window may show it.
//!
//! What a window gets, and what it never gets:
//! - No end whose data class is `SECRET`, nor anything reached through one; a `SECRET` start is
//!   refused, as its outputs and passages are (`reports.rs`).
//! - Another workspace's records never: the start is looked up in this workspace, and the
//!   neighbourhood keeps both ends of every relation in it.
//! - A document by its file name, never its folder (architecture.md §10.1).
//! - A run's task and a plan's name only when the person wrote them: words an agent proposed
//!   are not given, and the item says they are an agent's (`by_agent`), as notices do.

use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::document::Way;
use delego_domain::{DataClass, WorkspaceId};
use delego_ledger as ledger;
use delego_ledger::relations::{self as graph, Node, NodeKind, RelationRecord};
use delego_observability::failpoint;
use delego_protocol::{
    ErrorCode, Message, RelatedItemView, RelatedView, RelationsListing, RelationsNeighbourhood,
};
use delego_storage::Database;
use delego_storage::documents::kept_reading;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Refusal = (ErrorCode, String);

/// Failpoints of the projection (development builds only).
pub mod failpoints {
    /// Each projection: a test makes it fail, as a database that cannot be read would.
    pub const PROJECTING: &str = "relations.projecting";
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// Reads the events recorded since the last time into the relations, until none is left. An
/// output's citations are read from its stored bytes; an output whose bytes cannot be read is
/// related to its run and cites nothing, which the log says, since its event is not read again
/// (independent review, finding 6: reading it again would hold every later event back).
pub fn catch_up(database: &Database, data: &Path) -> Result<usize, String> {
    if failpoint::hit(failpoints::PROJECTING) == failpoint::Action::Error {
        return Err("failpoint".to_string());
    }
    let store = ContentStore::new(data);
    let read = move |sha256: &[u8]| -> Option<Vec<u8>> {
        let sha256: [u8; 32] = sha256.try_into().ok()?;
        match store.read(Kind::Artifact, &sha256) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                tracing::warn!(%error, "relations");
                None
            }
        }
    };
    graph::catch_up(database, &read).map_err(|error| error.to_string())
}

/// Keeps the relations current beside the work: one projection at a time, on a blocking thread,
/// started by Core's scheduler every second.
pub struct Relations {
    database: Arc<Database>,
    data: PathBuf,
    projecting: AtomicBool,
}

impl Relations {
    pub fn new(database: Arc<Database>, data: PathBuf) -> Relations {
        Relations {
            database,
            data,
            projecting: AtomicBool::new(false),
        }
    }

    /// Called every second by Core's scheduler: reads what was recorded since, unless a
    /// projection still runs.
    pub fn tick(self: &Arc<Self>) {
        if self.projecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let relations = self.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(error) = catch_up(&relations.database, &relations.data) {
                tracing::warn!(%error, "relations");
            }
            relations.projecting.store(false, Ordering::SeqCst);
        });
    }
}

/// `relations.neighbourhood`: the start checked in this workspace and not `SECRET`, the
/// relations brought up to date, then those at most two steps away, named.
pub fn neighbourhood(
    database: &Database,
    workspace: WorkspaceId,
    data: &Path,
    request: &RelationsNeighbourhood,
) -> Result<Message, Refusal> {
    let kind = match request.kind.as_str() {
        "RUN" => NodeKind::Run,
        "ARTIFACT" => NodeKind::Artifact,
        "DOCUMENT" => NodeKind::Document,
        other => {
            return Err((
                ErrorCode::InvalidBody,
                format!("`{other}` has no relations shown: RUN, ARTIFACT or DOCUMENT"),
            ));
        }
    };
    let (start, start_class, starts) = {
        let reader = database.reader().map_err(internal)?;
        start_of(&reader, workspace, kind, &request.id)?
    };
    catch_up(database, data).map_err(internal)?;
    let reader = database.reader().map_err(internal)?;
    let around = graph::neighbourhood(&reader, workspace, &starts).map_err(internal)?;
    let mut classes: BTreeMap<(NodeKind, String), DataClass> = BTreeMap::new();
    classes.insert((start.kind, start.id.clone()), start_class);
    for related in &around.related {
        remember_classes(&mut classes, &related.record);
    }
    let mut names = Names::new(&reader, workspace);
    let class_of = |node: &Node| classes.get(&(node.kind, node.id.clone())).copied();
    let start_view = names.item(&start, Some(start_class))?;
    let mut related = Vec::with_capacity(around.related.len());
    for item in &around.related {
        let record = &item.record;
        let through = match &item.through {
            Some(node) => Some(names.item(node, class_of(node))?),
            None => None,
        };
        related.push(RelatedView {
            relation: record.relation.as_str().to_string(),
            from: names.item(&record.from, record.from_class)?,
            to: names.item(&record.to, record.to_class)?,
            via: names.via(&record.via)?,
            step: item.step,
            through,
            at_ms: record.at,
        });
    }
    Ok(Message::RelationsListing(RelationsListing {
        start: start_view,
        related,
        more: around.more,
    }))
}

fn remember_classes(
    classes: &mut BTreeMap<(NodeKind, String), DataClass>,
    record: &RelationRecord,
) {
    if let Some(class) = record.from_class {
        classes.insert((record.from.kind, record.from.id.clone()), class);
    }
    if let Some(class) = record.to_class {
        classes.insert((record.to.kind, record.to.id.clone()), class);
    }
}

/// The start as asked, its data class, and the nodes its relations start from: a document's
/// every version in this workspace that is not `SECRET`, otherwise the item itself. An item of
/// another workspace is not found; a `SECRET` one is refused.
fn start_of(
    connection: &Connection,
    workspace: WorkspaceId,
    kind: NodeKind,
    id: &str,
) -> Result<(Node, DataClass, Vec<Node>), Refusal> {
    let not_found = || (ErrorCode::NotFound, format!("no {} `{id}`", noun(kind)));
    let ws = workspace.to_string();
    let class_text: Option<String> = match kind {
        NodeKind::Run => connection
            .query_row(
                "SELECT json_extract(r.pinned_config_json, '$.data_class')
                 FROM runs r JOIN tasks t ON t.id = r.task_id
                 WHERE r.id = ?1 AND t.workspace_id = ?2",
                params![id, ws],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(internal)?
            .ok_or_else(not_found)?,
        NodeKind::Artifact => connection
            .query_row(
                "SELECT json_extract(r.pinned_config_json, '$.data_class')
                 FROM artifacts a JOIN runs r ON r.id = a.run_id
                 WHERE a.id = ?1 AND a.workspace_id = ?2",
                params![id, ws],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(internal)?
            .ok_or_else(not_found)?,
        _ => connection
            .query_row(
                "SELECT data_class FROM sources WHERE id = ?1 AND workspace_id = ?2",
                params![id, ws],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(internal)?
            .ok_or_else(not_found)?,
    };
    // A class that cannot be read is treated as the highest: nothing is shown.
    let class = class_text
        .as_deref()
        .and_then(DataClass::parse)
        .unwrap_or(DataClass::Secret);
    if class == DataClass::Secret {
        return Err((
            ErrorCode::Refused,
            format!(
                "the {} holds secret data, whose relations are never shown",
                noun(kind)
            ),
        ));
    }
    let start = Node::new(kind, id);
    if kind != NodeKind::Document {
        return Ok((start.clone(), class, vec![start]));
    }
    let mut statement = connection
        .prepare(
            "SELECT id FROM sources
             WHERE workspace_id = ?1 AND data_class <> 'SECRET'
               AND origin = (SELECT origin FROM sources WHERE id = ?2 AND workspace_id = ?1)
             ORDER BY version DESC",
        )
        .map_err(internal)?;
    let versions = statement
        .query_map(params![ws, id], |row| row.get::<_, String>(0))
        .map_err(internal)?
        .collect::<Result<Vec<String>, _>>()
        .map_err(internal)?;
    let nodes = versions
        .iter()
        .map(|version| Node::new(NodeKind::Document, version))
        .collect();
    Ok((start, class, nodes))
}

fn noun(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Run => "run",
        NodeKind::Artifact => "output",
        NodeKind::Document => "document",
        NodeKind::Skill => "skill",
        NodeKind::Tool => "tool",
        NodeKind::Model => "model",
        NodeKind::Routine => "routine",
        NodeKind::PlanRun => "plan run",
    }
}

/// The file name of a document's origin (`file:C:\docs\q3.md` → `q3.md`), never its folder.
fn file_name(origin: &str) -> String {
    let path = origin.strip_prefix("file:").unwrap_or(origin);
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// Names items as a window may show them, each read once.
struct Names<'a> {
    connection: &'a Connection,
    workspace: WorkspaceId,
    known: BTreeMap<(NodeKind, String, String), RelatedItemView>,
}

impl<'a> Names<'a> {
    fn new(connection: &'a Connection, workspace: WorkspaceId) -> Names<'a> {
        Names {
            connection,
            workspace,
            known: BTreeMap::new(),
        }
    }

    fn item(&mut self, node: &Node, class: Option<DataClass>) -> Result<RelatedItemView, Refusal> {
        let key = (node.kind, node.id.clone(), node.detail.clone());
        if let Some(view) = self.known.get(&key) {
            return Ok(view.clone());
        }
        let mut view = RelatedItemView {
            kind: node.kind.as_str().to_string(),
            id: node.id.clone(),
            name: None,
            version: None,
            data_class: class.map(|class| class.as_str().to_string()),
            status: None,
            by_agent: false,
            from_inbox: false,
            synced_from: None,
            read_from: None,
        };
        match node.kind {
            NodeKind::Run => self.run(&mut view)?,
            NodeKind::Artifact => self.output(&mut view)?,
            NodeKind::Document => self.document(&mut view)?,
            NodeKind::Skill => self.skill(&mut view)?,
            NodeKind::Tool => {
                view.name = Some(node.id.clone());
                view.version = (!node.detail.is_empty()).then(|| node.detail.clone());
            }
            NodeKind::Model => {
                view.name = (!node.detail.is_empty()).then(|| node.detail.clone());
            }
            NodeKind::Routine => self.routine(&mut view)?,
            NodeKind::PlanRun => self.plan_run(&mut view)?,
        }
        self.known.insert(key, view.clone());
        Ok(view)
    }

    /// A run: its status, and its task unless an agent wrote it (a step of a plan an agent
    /// proposed, `plan.goal_by` in its pinned configuration).
    fn run(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        let row: Option<(String, String, String)> = self
            .connection
            .query_row(
                "SELECT r.status, t.goal, r.pinned_config_json
                 FROM runs r JOIN tasks t ON t.id = r.task_id
                 WHERE r.id = ?1 AND t.workspace_id = ?2",
                params![view.id, self.workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(internal)?;
        if let Some((status, goal, config)) = row {
            let config: Value = serde_json::from_str(&config).unwrap_or(Value::Null);
            view.status = Some(status);
            view.by_agent = !config["plan"]["goal_by"].is_null();
            if !view.by_agent {
                view.name = Some(goal);
            }
        }
        Ok(())
    }

    fn output(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        let row: Option<(String, i64)> = self
            .connection
            .query_row(
                "SELECT path_id, version FROM artifacts WHERE id = ?1 AND workspace_id = ?2",
                params![view.id, self.workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(internal)?;
        if let Some((path, version)) = row {
            view.name = Some(path);
            view.version = Some(version.to_string());
        }
        Ok(())
    }

    fn document(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        let row: Option<(String, i64, String)> = self
            .connection
            .query_row(
                "SELECT origin, version, way FROM sources WHERE id = ?1 AND workspace_id = ?2",
                params![view.id, self.workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(internal)?;
        if let Some((origin, version, way)) = row {
            view.name = Some(file_name(&origin));
            view.version = Some(version.to_string());
            view.synced_from =
                crate::sources::synced_from(self.connection, self.workspace, &origin)?;
            view.from_inbox = way == Way::Inbox.as_str();
            view.read_from = kept_reading(self.connection, &view.id)
                .map_err(internal)?
                .as_ref()
                .map(crate::library::read_from);
        }
        Ok(())
    }

    fn skill(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        let row: Option<(Option<String>, Option<String>)> = self
            .connection
            .query_row(
                "SELECT skill_id, version FROM skills WHERE digest = ?1",
                params![view.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(internal)?;
        if let Some((skill, version)) = row {
            view.name = skill;
            view.version = version;
        }
        Ok(())
    }

    /// A routine by the name the person gave its latest version.
    fn routine(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        view.name = self
            .connection
            .query_row(
                "SELECT name FROM routines WHERE id = ?1 AND workspace_id = ?2
                 ORDER BY version DESC LIMIT 1",
                params![view.id, self.workspace.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)?;
        Ok(())
    }

    /// A plan run by its plan's name, unless an agent proposed that name and the person kept
    /// it (`plans::words_of`).
    fn plan_run(&self, view: &mut RelatedItemView) -> Result<(), Refusal> {
        let row: Option<(String, i64, String)> = self
            .connection
            .query_row(
                "SELECT plan_id, version, status FROM plan_runs WHERE id = ?1 AND workspace_id = ?2",
                params![view.id, self.workspace.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(internal)?;
        let Some((plan, version, status)) = row else {
            return Ok(());
        };
        view.status = Some(status);
        let versions =
            ledger::plan_versions(self.connection, self.workspace, &plan).map_err(internal)?;
        let Some(record) = versions
            .iter()
            .find(|record| i64::from(record.version) == version)
        else {
            return Ok(());
        };
        let words = crate::plans::words_of(record, &crate::plans::Writers::of(&versions));
        view.version = Some(version.to_string());
        view.by_agent = words.name_by.is_some();
        if !view.by_agent {
            view.name = Some(record.fields.name.clone());
        }
        Ok(())
    }

    /// The account or tool server a tool was called through, by the name the person gave it.
    fn via(&self, id: &str) -> Result<Option<String>, Refusal> {
        if id.is_empty() {
            return Ok(None);
        }
        let ws = self.workspace.to_string();
        let account: Option<String> = self
            .connection
            .query_row(
                "SELECT name FROM accounts WHERE id = ?1 AND workspace_id = ?2",
                params![id, ws],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)?;
        if account.is_some() {
            return Ok(account);
        }
        self.connection
            .query_row(
                "SELECT name FROM tool_servers WHERE id = ?1 AND workspace_id = ?2",
                params![id, ws],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t713_a_document_is_named_by_its_file_name_never_its_folder() {
        assert_eq!(file_name("file:C:\\Users\\silviu\\docs\\q3.md"), "q3.md");
        assert_eq!(file_name("file:/home/s/q3.md"), "q3.md");
        assert_eq!(
            file_name("file:C:/Users/s/Delego/inbox/notes.txt"),
            "notes.txt"
        );
    }
}
