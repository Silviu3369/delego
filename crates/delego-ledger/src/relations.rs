//! The relationship view's records (M7 T7.13; architecture.md §17; ADR-020): what a run used,
//! read and made, as Delego's own records state it, and the bounded neighbourhood of a run, an
//! output or a document.
//!
//! A projection over the event log, in the same database (migration 0034): [`project`] reads the
//! events after `relations_progress.gseq`, in order, and records in `relations` what their
//! records state:
//! - `run.created`: the run's pinned skill (`USED_SKILL`), model (`USED_MODEL`) and plan step
//!   (`HAD_STEP`, from the plan run);
//! - `routine.fired`, `routine.retried`: the run a routine's firing started (`TRIGGERED`);
//! - `operation.dispatching`: a tool the run called, with its version (from its proposal) and
//!   the account or tool server pinned for it (`CALLED_TOOL`). Only a call the policy allowed,
//!   and the person approved when it needed approval, is dispatched: a call proposed and then
//!   denied, refused or still waiting states nothing (independent review, finding 1);
//! - `operation.succeeded` of one of Delego's read tools ([`READ_TOOLS`]): each document version
//!   its receipt returned (`RETRIEVED`); of `artifact.write`: the output it wrote, as its row
//!   records it (`GENERATED_BY`), and each document of the workspace a passage of which that
//!   output's bytes name, when one of the run's own read tools returned that passage before the
//!   write (`REFERS_TO`: §17's "cites"; core code carries no workload word, gate Q22). That is
//!   the rule the acceptance check holds citations to (independent review, finding 2);
//! - `context.manifest`: each document version returned by a read tool's result that the model
//!   call included, the result naming its operation's step (`INCLUDED`).
//!
//! Invariants protected here:
//! - no relation is ever proposed by a model or inferred: each is read from a record Delego made
//!   (a pinned configuration, a proposal, a receipt of one of its own read tools, a context
//!   manifest, an output's row and stored bytes, a firing). A receipt of any other tool, whatever
//!   it holds, states no document; a citation counts only for a passage of a document of the
//!   run's workspace that one of the run's own read tools returned to it before the write. A
//!   payload whose bytes are not JSON states nothing and never stops the projection
//!   (independent review, finding 3);
//! - every relation stays in its workspace: both ends are checked to be of the workspace the
//!   run's task is of;
//! - each event is read once, in `gseq` order. Core and the worker both write, but SQLite runs
//!   one write transaction at a time (`BEGIN IMMEDIATE`, `delego-storage`) and an event's `gseq`
//!   is given inside it, so events are committed in `gseq` order and none is passed over. A
//!   batch's relations and its progress mark are written in one transaction that first checks
//!   the mark is still where the batch began: a batch cut off, or read twice, records each
//!   relation once;
//! - a retention sweep deletes a run's receipts only once the projection has read every event of
//!   the run's stream ([`read_through`]), so no relation they state is lost;
//! - [`neighbourhood`] never returns an end whose data class is `SECRET`, nor goes through one:
//!   secret data never reaches a window (architecture.md §10.1). It reads at most two steps from
//!   its start and at most [`NEIGHBOURHOOD_MAX`] relations, saying when there were more.

use crate::LedgerError;
use delego_domain::{DataClass, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The most relations a neighbourhood gives.
pub const NEIGHBOURHOOD_MAX: usize = 50;
/// How many events one projection batch reads.
pub const PROJECT_BATCH: usize = 500;
/// Delego's own tools whose receipts name the document versions they returned: `passages`
/// (each with its `source_id`) or one `source_id`.
pub const READ_TOOLS: [&str; 3] = ["workspace.search", "source.read", "inbox.read"];
/// The tool that writes an output; its receipt names the output's id.
pub const WRITE_TOOL: &str = "artifact.write";
/// The most JSON values of one output searched for the passages it names.
const PASSAGE_WALK_MAX: usize = 100_000;

/// A relation of architecture.md §17, in its order there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Relation {
    UsedSkill,
    CalledTool,
    UsedModel,
    Retrieved,
    Included,
    /// An output names a passage of a document version (§17: "artifact cites document
    /// version").
    RefersTo,
    GeneratedBy,
    Triggered,
    HadStep,
}

impl Relation {
    pub const ALL: [Relation; 9] = [
        Relation::UsedSkill,
        Relation::CalledTool,
        Relation::UsedModel,
        Relation::Retrieved,
        Relation::Included,
        Relation::RefersTo,
        Relation::GeneratedBy,
        Relation::Triggered,
        Relation::HadStep,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Relation::UsedSkill => "USED_SKILL",
            Relation::CalledTool => "CALLED_TOOL",
            Relation::UsedModel => "USED_MODEL",
            Relation::Retrieved => "RETRIEVED",
            Relation::Included => "INCLUDED",
            Relation::RefersTo => "REFERS_TO",
            Relation::GeneratedBy => "GENERATED_BY",
            Relation::Triggered => "TRIGGERED",
            Relation::HadStep => "HAD_STEP",
        }
    }

    pub fn parse(text: &str) -> Option<Relation> {
        Relation::ALL
            .into_iter()
            .find(|relation| relation.as_str() == text)
    }

    /// The kinds it joins, from → to.
    pub fn ends(self) -> (NodeKind, NodeKind) {
        match self {
            Relation::UsedSkill => (NodeKind::Run, NodeKind::Skill),
            Relation::CalledTool => (NodeKind::Run, NodeKind::Tool),
            Relation::UsedModel => (NodeKind::Run, NodeKind::Model),
            Relation::Retrieved | Relation::Included => (NodeKind::Run, NodeKind::Document),
            Relation::RefersTo => (NodeKind::Artifact, NodeKind::Document),
            Relation::GeneratedBy => (NodeKind::Artifact, NodeKind::Run),
            Relation::Triggered => (NodeKind::Routine, NodeKind::Run),
            Relation::HadStep => (NodeKind::PlanRun, NodeKind::Run),
        }
    }

    /// Its place among the relations two steps away: those that tie items to one another
    /// first, those that join every run of a skill, a tool or a model last, so the limit keeps
    /// the specific ones.
    fn far_rank(self) -> u8 {
        match self {
            Relation::HadStep => 0,
            Relation::Triggered => 1,
            Relation::GeneratedBy => 2,
            Relation::RefersTo => 3,
            Relation::Included => 4,
            Relation::Retrieved => 5,
            Relation::CalledTool => 6,
            Relation::UsedSkill => 7,
            Relation::UsedModel => 8,
        }
    }
}

/// What an end of a relation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    Run,
    Artifact,
    Document,
    Skill,
    Tool,
    Model,
    Routine,
    PlanRun,
}

impl NodeKind {
    pub const ALL: [NodeKind; 8] = [
        NodeKind::Run,
        NodeKind::Artifact,
        NodeKind::Document,
        NodeKind::Skill,
        NodeKind::Tool,
        NodeKind::Model,
        NodeKind::Routine,
        NodeKind::PlanRun,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::Run => "RUN",
            NodeKind::Artifact => "ARTIFACT",
            NodeKind::Document => "DOCUMENT",
            NodeKind::Skill => "SKILL",
            NodeKind::Tool => "TOOL",
            NodeKind::Model => "MODEL",
            NodeKind::Routine => "ROUTINE",
            NodeKind::PlanRun => "PLAN_RUN",
        }
    }

    pub fn parse(text: &str) -> Option<NodeKind> {
        NodeKind::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// An end of a relation: a run, an output or a document version by its id; a skill version by
/// its digest; a tool by its id with its version as `detail`; a model by its provider with the
/// model as `detail`; a routine or a plan run by its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Node {
    pub kind: NodeKind,
    pub id: String,
    pub detail: String,
}

impl Node {
    pub fn new(kind: NodeKind, id: &str) -> Node {
        Node {
            kind,
            id: id.to_string(),
            detail: String::new(),
        }
    }
}

/// One relation as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationRecord {
    pub workspace: String,
    pub relation: Relation,
    pub from: Node,
    pub to: Node,
    /// The account or tool server a tool was called through; empty otherwise.
    pub via: String,
    pub from_class: Option<DataClass>,
    pub to_class: Option<DataClass>,
    /// When the record that states it was made, UTC milliseconds.
    pub at: i64,
}

impl RelationRecord {
    /// The end that is not `node`.
    pub fn other(&self, node: &Node) -> &Node {
        if &self.from == node {
            &self.to
        } else {
            &self.from
        }
    }

    fn key(&self) -> (Relation, Node, Node, String) {
        (
            self.relation,
            self.from.clone(),
            self.to.clone(),
            self.via.clone(),
        )
    }
}

/// A relation of a neighbourhood: one step from its start, or two, through `through`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Related {
    pub record: RelationRecord,
    pub step: u8,
    /// For a relation two steps away, the item one step away it was reached through.
    pub through: Option<Node>,
}

/// The neighbourhood of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbourhood {
    pub related: Vec<Related>,
    /// Whether there were more than these.
    pub more: bool,
}

/// What one projection batch did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Projected {
    pub events: usize,
    pub relations: usize,
    /// Whether it read up to the last event.
    pub caught_up: bool,
}

// --- The projection. ---

/// One event as the projection reads it.
struct EventRow {
    gseq: i64,
    stream_id: String,
    kind: String,
    payload_ref: Option<String>,
    at: i64,
}

/// The kinds of event the projection reads; it passes over every other.
const READ_KINDS: [&str; 6] = [
    "run.created",
    "routine.fired",
    "routine.retried",
    "operation.dispatching",
    "operation.succeeded",
    "context.manifest",
];

/// What the projection knows of a run.
#[derive(Clone)]
struct RunFacts {
    workspace: String,
    class: DataClass,
    config: Value,
}

/// Reads the events of one batch and the records they name, without writing. `read_output`
/// gives an output's stored bytes by its SHA-256.
struct Reader<'a> {
    connection: &'a Connection,
    read_output: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
    runs: BTreeMap<String, Option<RunFacts>>,
    /// Run id → its operations' tools: operation id → (tool id, tool version).
    tools: BTreeMap<String, BTreeMap<String, (String, String)>>,
}

/// Reads up to `batch` events after the progress mark, then records what they state and moves
/// the mark past them in one transaction. `read_output` gives an output's stored bytes by its
/// SHA-256, or `None` when they cannot be read (the output then cites nothing found).
pub fn project(
    database: &Database,
    read_output: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
    batch: usize,
) -> Result<Projected, LedgerError> {
    let (start, events, records) = {
        let connection = database.reader()?;
        let start = progress(&connection)?;
        let events = events_after(&connection, start, batch)?;
        let mut reader = Reader {
            connection: &connection,
            read_output,
            runs: BTreeMap::new(),
            tools: BTreeMap::new(),
        };
        let mut records = Vec::new();
        for event in &events {
            records.extend(reader.relations_of(event)?);
        }
        (start, events, records)
    };
    let Some(last) = events.last().map(|event| event.gseq) else {
        return Ok(Projected {
            events: 0,
            relations: 0,
            caught_up: true,
        });
    };
    let read = events.len();
    let added = database.writer().transact(move |tx| {
        // Invariant: a batch is recorded only from where it began; a batch that raced another
        // records nothing, and the next reads on from the mark that one left.
        if progress(tx)? != start {
            return Ok(None);
        }
        let mut added = 0;
        for record in &records {
            added += insert(tx, record)?;
        }
        tx.execute(
            "INSERT INTO relations_progress (one, gseq) VALUES (1, ?1)
             ON CONFLICT (one) DO UPDATE SET gseq = excluded.gseq",
            params![last],
        )?;
        Ok::<_, LedgerError>(Some(added))
    })?;
    Ok(Projected {
        events: read,
        relations: added.unwrap_or(0),
        caught_up: added.is_some() && read < batch,
    })
}

/// Projects batch after batch until the mark reaches the last event; returns how many relations
/// were added.
pub fn catch_up(
    database: &Database,
    read_output: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
) -> Result<usize, LedgerError> {
    let mut added = 0;
    loop {
        let done = project(database, read_output, PROJECT_BATCH)?;
        added += done.relations;
        if done.caught_up {
            return Ok(added);
        }
    }
}

/// The last event the projection took into account; 0 before the first.
pub fn progress(connection: &Connection) -> Result<i64, LedgerError> {
    let mark: Option<i64> = connection
        .query_row(
            "SELECT gseq FROM relations_progress WHERE one = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(mark.unwrap_or(0))
}

fn events_after(
    connection: &Connection,
    after: i64,
    batch: usize,
) -> Result<Vec<EventRow>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT gseq, stream_id, kind, payload_ref, created_at FROM events
         WHERE gseq > ?1 ORDER BY gseq LIMIT ?2",
    )?;
    let rows = statement.query_map(params![after, batch as i64], |row| {
        Ok(EventRow {
            gseq: row.get(0)?,
            stream_id: row.get(1)?,
            kind: row.get(2)?,
            payload_ref: row.get(3)?,
            at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Records one relation once; 1 when it was new.
fn insert(connection: &Connection, record: &RelationRecord) -> Result<usize, LedgerError> {
    let changed = connection.execute(
        "INSERT OR IGNORE INTO relations (workspace_id, relation, from_kind, from_id, to_kind,
                                          to_id, to_detail, via, from_class, to_class, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            record.workspace,
            record.relation.as_str(),
            record.from.kind.as_str(),
            record.from.id,
            record.to.kind.as_str(),
            record.to.id,
            record.to.detail,
            record.via,
            record.from_class.map(|class| class.as_str()),
            record.to_class.map(|class| class.as_str()),
            record.at,
        ],
    )?;
    Ok(changed)
}

impl Reader<'_> {
    /// What one event states.
    fn relations_of(&mut self, event: &EventRow) -> Result<Vec<RelationRecord>, LedgerError> {
        if !READ_KINDS.contains(&event.kind.as_str()) {
            return Ok(Vec::new());
        }
        let Some(body) = self.payload_of(event)? else {
            return Ok(Vec::new());
        };
        match event.kind.as_str() {
            "run.created" => self.pinned(&event.stream_id, event.at),
            "routine.fired" | "routine.retried" => self.firing(&event.stream_id, &body, event.at),
            "operation.dispatching" => self.dispatched(&event.stream_id, &body, event.at),
            "operation.succeeded" => self.receipt(&event.stream_id, &body, event.gseq, event.at),
            _ => self.manifest(&event.stream_id, &body, event.at),
        }
    }

    fn payload_of(&self, event: &EventRow) -> Result<Option<Value>, LedgerError> {
        match &event.payload_ref {
            Some(id) => stored_json(self.connection, id),
            // `run.created` may carry none: the run's row holds what it pinned.
            None if event.kind == "run.created" => Ok(Some(Value::Null)),
            None => Ok(None),
        }
    }

    /// What a run pinned: its skill, its model, the plan run it is a step of.
    fn pinned(&mut self, run: &str, at: i64) -> Result<Vec<RelationRecord>, LedgerError> {
        let Some(facts) = self.run(run)? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        let skill = text(&facts.config["skill"]["digest"]);
        if is_digest(skill) {
            found.push(record(
                Relation::UsedSkill,
                Node::new(NodeKind::Run, run),
                Node::new(NodeKind::Skill, skill),
                &facts,
                None,
                at,
            ));
        }
        let (provider, model) = (
            text(&facts.config["model"]["provider"]),
            text(&facts.config["model"]["model"]),
        );
        if !provider.is_empty() && !model.is_empty() {
            let mut to = Node::new(NodeKind::Model, provider);
            to.detail = model.to_string();
            found.push(record(
                Relation::UsedModel,
                Node::new(NodeKind::Run, run),
                to,
                &facts,
                None,
                at,
            ));
        }
        let plan_run = text(&facts.config["plan"]["plan_run_id"]);
        if !plan_run.is_empty() && self.of_workspace(Rows::PlanRuns, plan_run, &facts.workspace)? {
            found.push(RelationRecord {
                workspace: facts.workspace.clone(),
                relation: Relation::HadStep,
                from: Node::new(NodeKind::PlanRun, plan_run),
                to: Node::new(NodeKind::Run, run),
                via: String::new(),
                from_class: None,
                to_class: Some(facts.class),
                at,
            });
        }
        Ok(found)
    }

    /// The run a routine's firing started, in the firing's workspace.
    fn firing(
        &mut self,
        workspace: &str,
        body: &Value,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let (routine, run) = (text(&body["routine_id"]), text(&body["run_id"]));
        if routine.is_empty() || run.is_empty() {
            return Ok(Vec::new());
        }
        let Some(facts) = self.run(run)? else {
            return Ok(Vec::new());
        };
        if facts.workspace != workspace || !self.of_workspace(Rows::Routines, routine, workspace)? {
            return Ok(Vec::new());
        }
        Ok(vec![RelationRecord {
            workspace: facts.workspace.clone(),
            relation: Relation::Triggered,
            from: Node::new(NodeKind::Routine, routine),
            to: Node::new(NodeKind::Run, run),
            via: String::new(),
            from_class: None,
            to_class: Some(facts.class),
            at,
        }])
    }

    /// A tool the run called, with its version and the connection pinned for it: an operation
    /// moved to DISPATCHING, which only a call the policy allowed (with the person's approval
    /// when it needed one) reaches. A proposal alone is what the model asked for, and states
    /// nothing (independent review, finding 1).
    fn dispatched(
        &mut self,
        run: &str,
        body: &Value,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let operation = text(&body["operation_id"]);
        let Some((tool, version)) = self.tool_of(run, operation)? else {
            return Ok(Vec::new());
        };
        let Some(facts) = self.run(run)? else {
            return Ok(Vec::new());
        };
        let mut to = Node::new(NodeKind::Tool, &tool);
        to.detail = version;
        let mut found = record(
            Relation::CalledTool,
            Node::new(NodeKind::Run, run),
            to,
            &facts,
            None,
            at,
        );
        found.via = text(&facts.config["connections"][tool.as_str()]["connection_id"]).to_string();
        Ok(vec![found])
    }

    /// What an operation's receipt, carried by the event `gseq`, states: the documents a read
    /// tool returned, or the output `artifact.write` wrote and what it cites.
    fn receipt(
        &mut self,
        run: &str,
        body: &Value,
        gseq: i64,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let operation = text(&body["operation_id"]);
        let Some((tool, _)) = self.tool_of(run, operation)? else {
            return Ok(Vec::new());
        };
        let Some(facts) = self.run(run)? else {
            return Ok(Vec::new());
        };
        let receipt = &body["receipt"];
        if READ_TOOLS.contains(&tool.as_str()) {
            return self.documents(run, &facts, receipt, Relation::Retrieved, at);
        }
        if tool == WRITE_TOOL {
            return self.output(run, &facts, text(&receipt["artifact_id"]), gseq, at);
        }
        Ok(Vec::new())
    }

    /// The documents of the read tools' results a model call included, each named by its step.
    fn manifest(
        &mut self,
        run: &str,
        body: &Value,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let Some(facts) = self.run(run)? else {
            return Ok(Vec::new());
        };
        let mut found = Vec::new();
        let items = body["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        for item in items {
            let step = text(&item["step"]);
            if step.is_empty() || item["decision"] != "included" {
                continue;
            }
            let Some((operation, receipt_ref)) = self.operation_at(run, step)? else {
                continue;
            };
            let read = self
                .tool_of(run, &operation)?
                .is_some_and(|(tool, _)| READ_TOOLS.contains(&tool.as_str()));
            let Some(receipt_ref) = receipt_ref.filter(|_| read) else {
                continue;
            };
            // A receipt already deleted under retention, or damaged, names nothing.
            let Some(stored) = stored_json(self.connection, &receipt_ref)? else {
                continue;
            };
            let receipt = &stored["receipt"];
            found.extend(self.documents(run, &facts, receipt, Relation::Included, at)?);
        }
        Ok(found)
    }

    /// The document versions of the workspace a read tool's receipt names.
    fn documents(
        &self,
        run: &str,
        facts: &RunFacts,
        receipt: &Value,
        relation: Relation,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let mut named = BTreeSet::new();
        if let Some(passages) = receipt["passages"].as_array() {
            named.extend(passages.iter().map(|passage| text(&passage["source_id"])));
        }
        named.insert(text(&receipt["source_id"]));
        let mut found = Vec::new();
        for source in named.into_iter().filter(|source| !source.is_empty()) {
            if let Some(class) = self.document_class(source, &facts.workspace)? {
                found.push(record(
                    relation,
                    Node::new(NodeKind::Run, run),
                    Node::new(NodeKind::Document, source),
                    facts,
                    Some(class),
                    at,
                ));
            }
        }
        Ok(found)
    }

    /// The output `artifact.write` wrote for the run, as its row records it, and what its bytes
    /// cite among the passages the run's own read tools returned before the write's event
    /// `written`.
    fn output(
        &mut self,
        run: &str,
        facts: &RunFacts,
        artifact: &str,
        written: i64,
        at: i64,
    ) -> Result<Vec<RelationRecord>, LedgerError> {
        let row: Option<(String, Option<String>, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT workspace_id, run_id, sha256 FROM artifacts WHERE id = ?1",
                params![artifact],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((workspace, Some(of_run), sha256)) = row else {
            return Ok(Vec::new());
        };
        if workspace != facts.workspace || of_run != run {
            return Ok(Vec::new());
        }
        let output = Node::new(NodeKind::Artifact, artifact);
        let mut found = vec![RelationRecord {
            workspace: facts.workspace.clone(),
            relation: Relation::GeneratedBy,
            from: output.clone(),
            to: Node::new(NodeKind::Run, run),
            via: String::new(),
            from_class: Some(facts.class),
            to_class: Some(facts.class),
            at,
        }];
        let Some(bytes) = (self.read_output)(&sha256) else {
            return Ok(found);
        };
        let Ok(content) = serde_json::from_slice::<Value>(&bytes) else {
            return Ok(found);
        };
        let read = self.passages_read(run, written)?;
        for source in passages_named(&content) {
            // Invariant: an output cites only what its run was given by Delego's read tools;
            // any other passage its bytes name is the model's claim (independent review,
            // finding 2).
            if !read.covers(&source.0, source.1) {
                continue;
            }
            if let Some(class) = self.passage_class(&source.0, source.1, &facts.workspace)? {
                found.push(RelationRecord {
                    workspace: facts.workspace.clone(),
                    relation: Relation::RefersTo,
                    from: output.clone(),
                    to: Node::new(NodeKind::Document, &source.0),
                    via: String::new(),
                    from_class: Some(facts.class),
                    to_class: Some(class),
                    at,
                });
            }
        }
        found.dedup_by(|a, b| a.key() == b.key());
        Ok(found)
    }

    /// The run's workspace, data class and pinned configuration; `None` for a run that is not
    /// there or whose class is not one of Delego's.
    fn run(&mut self, run: &str) -> Result<Option<RunFacts>, LedgerError> {
        if let Some(known) = self.runs.get(run) {
            return Ok(known.clone());
        }
        let row: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT t.workspace_id, r.pinned_config_json FROM runs r
                 JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
                params![run],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let facts = row.and_then(|(workspace, config)| {
            let config: Value = serde_json::from_str(&config).ok()?;
            let class = data_class(text(&config["data_class"]))?;
            Some(RunFacts {
                workspace,
                class,
                config,
            })
        });
        self.runs.insert(run.to_string(), facts.clone());
        Ok(facts)
    }

    /// The tool of one of the run's operations and its version, from its proposals (read once
    /// per run, from its own stream; retention keeps them).
    fn tool_of(
        &mut self,
        run: &str,
        operation: &str,
    ) -> Result<Option<(String, String)>, LedgerError> {
        if !self.tools.contains_key(run) {
            let mut statement = self.connection.prepare(
                "SELECT p.body FROM events e JOIN payloads p ON p.id = e.payload_ref
                 WHERE e.stream_id = ?1 AND e.kind = 'operation.proposed'",
            )?;
            let bodies = statement
                .query_map(params![run], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut tools = BTreeMap::new();
            for body in bodies {
                let Ok(proposal) = serde_json::from_slice::<Value>(&body) else {
                    continue;
                };
                let tool = text(&proposal["tool"]["id"]);
                if !tool.is_empty() {
                    let version = text(&proposal["tool"]["version"]).to_string();
                    tools.insert(
                        text(&proposal["operation_id"]).to_string(),
                        (tool.to_string(), version),
                    );
                }
            }
            self.tools.insert(run.to_string(), tools);
        }
        Ok(self.tools[run].get(operation).cloned())
    }

    /// The operation of the run's step, and where its receipt is stored.
    fn operation_at(
        &self,
        run: &str,
        step: &str,
    ) -> Result<Option<(String, Option<String>)>, LedgerError> {
        Ok(self
            .connection
            .query_row(
                "SELECT id, receipt_ref FROM operations WHERE run_id = ?1 AND step_key = ?2",
                params![run, step],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// The passages the run's own read tools returned to it before the event `before`, from
    /// their receipts on the run's stream. A receipt deleted under retention, or damaged, names
    /// none: a sweep deletes receipts only once the projection read them ([`read_through`]).
    fn passages_read(&mut self, run: &str, before: i64) -> Result<PassagesRead, LedgerError> {
        let connection = self.connection;
        let bodies = {
            let mut statement = connection.prepare_cached(
                "SELECT p.body FROM events e JOIN payloads p ON p.id = e.payload_ref
                 WHERE e.stream_id = ?1 AND e.kind = 'operation.succeeded' AND e.gseq < ?2",
            )?;
            statement
                .query_map(params![run, before], |row| row.get::<_, Vec<u8>>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut read = PassagesRead::default();
        for body in bodies {
            let Ok(succeeded) = serde_json::from_slice::<Value>(&body) else {
                continue;
            };
            let by_a_read_tool = self
                .tool_of(run, text(&succeeded["operation_id"]))?
                .is_some_and(|(tool, _)| READ_TOOLS.contains(&tool.as_str()));
            if by_a_read_tool {
                read.add(&succeeded["receipt"]);
            }
        }
        Ok(read)
    }

    /// Whether `rows` has a row `id` of the workspace.
    fn of_workspace(&self, rows: Rows, id: &str, workspace: &str) -> Result<bool, LedgerError> {
        let sql = match rows {
            Rows::PlanRuns => "SELECT 1 FROM plan_runs WHERE id = ?1 AND workspace_id = ?2",
            Rows::Routines => "SELECT 1 FROM routines WHERE id = ?1 AND workspace_id = ?2 LIMIT 1",
        };
        let found: Option<i64> = self
            .connection
            .query_row(sql, params![id, workspace], |row| row.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    /// The data class of a document version of the workspace.
    fn document_class(
        &self,
        source: &str,
        workspace: &str,
    ) -> Result<Option<DataClass>, LedgerError> {
        let class: Option<String> = self
            .connection
            .query_row(
                "SELECT data_class FROM sources WHERE id = ?1 AND workspace_id = ?2",
                params![source, workspace],
                |row| row.get(0),
            )
            .optional()?;
        Ok(class.as_deref().and_then(data_class))
    }

    /// The data class of the document of a passage that exists in the workspace.
    fn passage_class(
        &self,
        source: &str,
        passage: u64,
        workspace: &str,
    ) -> Result<Option<DataClass>, LedgerError> {
        let Ok(passage) = i64::try_from(passage) else {
            return Ok(None);
        };
        let class: Option<String> = self
            .connection
            .query_row(
                "SELECT s.data_class FROM passages p JOIN sources s ON s.id = p.source_id
                 WHERE p.source_id = ?1 AND p.ordinal = ?2 AND s.workspace_id = ?3",
                params![source, passage, workspace],
                |row| row.get(0),
            )
            .optional()?;
        Ok(class.as_deref().and_then(data_class))
    }
}

/// The rows whose workspace a relation's end is checked against.
#[derive(Clone, Copy)]
enum Rows {
    PlanRuns,
    Routines,
}

/// The passages a run's own read tools returned to it, as the acceptance check reads them:
/// each passage a search listed (`passages`, each with its `source_id` and `passage`), and each
/// range a read of one document gave (`source_id`, from `start` up to `next`, or to the
/// document's end when there is no `next`).
///
/// Invariant: a read that returned no text returned no passage. It covers none, also of those
/// stored after it; read from the start, it says only that the document held none then
/// (independent review of T9.12, finding 1).
#[derive(Default)]
pub(crate) struct PassagesRead {
    listed: BTreeSet<(String, u64)>,
    ranges: Vec<(String, u64, Option<u64>)>,
    empty: BTreeSet<String>,
}

impl PassagesRead {
    fn add(&mut self, receipt: &Value) {
        if let Some(passages) = receipt["passages"].as_array() {
            for passage in passages {
                if let (Some(source), Some(ordinal)) =
                    (passage["source_id"].as_str(), passage["passage"].as_u64())
                {
                    self.listed.insert((source.to_string(), ordinal));
                }
            }
        } else if let (Some(source), Some(start)) =
            (receipt["source_id"].as_str(), receipt["start"].as_u64())
        {
            if receipt["text"] != "" {
                self.ranges
                    .push((source.to_string(), start, receipt["next"].as_u64()));
            } else if start == 0 {
                self.empty.insert(source.to_string());
            }
        }
    }

    /// Whether a read of `source` from its start returned that it holds nothing.
    pub(crate) fn found_empty(&self, source: &str) -> bool {
        self.empty.contains(source)
    }

    pub(crate) fn covers(&self, source: &str, passage: u64) -> bool {
        self.listed.contains(&(source.to_string(), passage))
            || self.ranges.iter().any(|(read, start, next)| {
                read == source && *start <= passage && next.is_none_or(|next| passage < next)
            })
    }
}

/// Every passage the run's own read tools ([`READ_TOOLS`]) have returned to it so far, from the
/// receipts on its stream (M8 T8.6: what a proposal may rest on, ADR-035, 6). A model call's
/// receipt, or another tool's, never counts: it holds what a model or a connector wrote, not
/// what Delego read.
pub(crate) fn passages_returned(
    connection: &Connection,
    run: &str,
) -> Result<PassagesRead, LedgerError> {
    let mut tools: BTreeMap<String, String> = BTreeMap::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT p.body FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'operation.proposed'",
        )?;
        let bodies = statement
            .query_map(params![run], |row| row.get::<_, Vec<u8>>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for body in bodies {
            let Ok(proposal) = serde_json::from_slice::<Value>(&body) else {
                continue;
            };
            let tool = text(&proposal["tool"]["id"]);
            if READ_TOOLS.contains(&tool) {
                tools.insert(
                    text(&proposal["operation_id"]).to_string(),
                    tool.to_string(),
                );
            }
        }
    }
    let mut statement = connection.prepare_cached(
        "SELECT p.body FROM events e JOIN payloads p ON p.id = e.payload_ref
         WHERE e.stream_id = ?1 AND e.kind = 'operation.succeeded'",
    )?;
    let bodies = statement
        .query_map(params![run], |row| row.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut read = PassagesRead::default();
    for body in bodies {
        let Ok(succeeded) = serde_json::from_slice::<Value>(&body) else {
            continue;
        };
        if tools.contains_key(text(&succeeded["operation_id"])) {
            read.add(&succeeded["receipt"]);
        }
    }
    Ok(read)
}

/// A stored payload as JSON; `None` when there is none, or when its bytes are not JSON: a
/// damaged payload states nothing, and never stops the projection or what waits for it
/// (independent review, finding 3).
fn stored_json(connection: &Connection, id: &str) -> Result<Option<Value>, LedgerError> {
    let body: Option<Vec<u8>> = connection
        .query_row(
            "SELECT body FROM payloads WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(body.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

/// Whether the projection has read every event of the run's stream. A retention sweep deletes
/// a run's receipts only then, so none is deleted before the relations it states are recorded,
/// whether or not the projection can read on now (independent review, finding 3).
pub fn read_through(connection: &Connection, run: &str) -> Result<bool, LedgerError> {
    let mark = progress(connection)?;
    let unread: Option<i64> = connection
        .query_row(
            "SELECT 1 FROM events WHERE stream_id = ?1 AND gseq > ?2 LIMIT 1",
            params![run, mark],
            |row| row.get(0),
        )
        .optional()?;
    Ok(unread.is_none())
}

/// A relation from the run, whose class its `facts` give.
fn record(
    relation: Relation,
    from: Node,
    to: Node,
    facts: &RunFacts,
    to_class: Option<DataClass>,
    at: i64,
) -> RelationRecord {
    RelationRecord {
        workspace: facts.workspace.clone(),
        relation,
        from,
        to,
        via: String::new(),
        from_class: Some(facts.class),
        to_class,
        at,
    }
}

/// The passages an output cites: every object in it with a text `source_id` and a whole-number
/// `passage`, as Delego's skills cite (a report's findings, a table's cells), each once.
pub fn passages_named(content: &Value) -> BTreeSet<(String, u64)> {
    let mut found = BTreeSet::new();
    let mut pending = vec![content];
    let mut walked = 0;
    while let Some(value) = pending.pop() {
        walked += 1;
        if walked > PASSAGE_WALK_MAX {
            break;
        }
        match value {
            Value::Object(object) => {
                if let (Some(source), Some(passage)) = (
                    object.get("source_id").and_then(Value::as_str),
                    object.get("passage").and_then(Value::as_u64),
                ) {
                    found.insert((source.to_string(), passage));
                }
                pending.extend(object.values());
            }
            Value::Array(items) => pending.extend(items),
            _ => {}
        }
    }
    found
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn data_class(text: &str) -> Option<DataClass> {
    DataClass::parse(text)
}

// --- The neighbourhood. ---

/// The relations at most two steps from `start`, each end of `workspace` and none `SECRET`: the
/// start's own first (in architecture.md §17's order, each relation's newest first), then those
/// of the items one step away (the specific ones first), at most [`NEIGHBOURHOOD_MAX`]. `start` holds the item's
/// nodes: a document's versions, or one node. A relation back to the start is not counted twice.
pub fn neighbourhood(
    connection: &Connection,
    workspace: WorkspaceId,
    start: &[Node],
) -> Result<Neighbourhood, LedgerError> {
    let workspace = workspace.to_string();
    let starts: BTreeSet<&Node> = start.iter().collect();
    let mut more = false;
    let mut seen = BTreeSet::new();
    let mut near = Vec::new();
    for node in start {
        let (records, cut) = relations_of(connection, &workspace, node)?;
        more |= cut;
        for record in records {
            if starts.contains(record.other(node)) || !seen.insert(record.key()) {
                continue;
            }
            near.push(Related {
                record,
                step: 1,
                through: None,
            });
        }
    }
    let mut beyond: Vec<&Node> = Vec::new();
    for related in &near {
        let other = related.record.other(start_of(&related.record, &starts));
        if !beyond.contains(&other) {
            beyond.push(other);
        }
    }
    let mut far = Vec::new();
    for node in beyond {
        let (records, cut) = relations_of(connection, &workspace, node)?;
        more |= cut;
        for record in records {
            let other = record.other(node);
            if starts.contains(other) || !seen.insert(record.key()) {
                continue;
            }
            far.push(Related {
                record,
                step: 2,
                through: Some(node.clone()),
            });
        }
    }
    near.sort_by_key(|related| (related.record.relation, -related.record.at));
    far.sort_by_key(|related| (related.record.relation.far_rank(), -related.record.at));
    let mut related = near;
    related.extend(far);
    if related.len() > NEIGHBOURHOOD_MAX {
        related.truncate(NEIGHBOURHOOD_MAX);
        more = true;
    }
    Ok(Neighbourhood { related, more })
}

/// The end of `record` that is one of the start's nodes.
fn start_of<'a>(record: &'a RelationRecord, starts: &BTreeSet<&Node>) -> &'a Node {
    if starts.contains(&record.from) {
        &record.from
    } else {
        &record.to
    }
}

/// The relations of `node` either way whose other end is not `SECRET`: for each relation that
/// joins its kind, its newest, at most one more than [`NEIGHBOURHOOD_MAX`], so that many of one
/// relation never push the others out (independent review, finding 5); and whether any had
/// more. Each relation is read through its own index (`relations_from`, `relations_to`).
fn relations_of(
    connection: &Connection,
    workspace: &str,
    node: &Node,
) -> Result<(Vec<RelationRecord>, bool), LedgerError> {
    let mut found = Vec::new();
    let mut cut = false;
    for relation in Relation::ALL {
        let (from_kind, to_kind) = relation.ends();
        let rows = if from_kind == node.kind {
            leaving(connection, workspace, node, relation)?
        } else if to_kind == node.kind {
            arriving(connection, workspace, node, relation)?
        } else {
            continue;
        };
        cut |= rows.len() > NEIGHBOURHOOD_MAX;
        // A row whose kinds or class this build does not know is passed over, never guessed.
        found.extend(rows.into_iter().flatten());
    }
    Ok((found, cut))
}

/// The newest relations of one kind from `node`, at most one more than the limit.
fn leaving(
    connection: &Connection,
    workspace: &str,
    node: &Node,
    relation: Relation,
) -> Result<Vec<Option<RelationRecord>>, LedgerError> {
    let mut statement = connection.prepare_cached(
        "SELECT relation, from_kind, from_id, to_kind, to_id, to_detail, via, from_class,
                to_class, at, workspace_id
         FROM relations
         WHERE workspace_id = ?1 AND from_id = ?2 AND relation = ?3
           AND (to_class IS NULL OR to_class <> ?4)
         ORDER BY at DESC LIMIT ?5",
    )?;
    let rows = statement
        .query_map(
            params![
                workspace,
                node.id,
                relation.as_str(),
                DataClass::Secret.as_str(),
                (NEIGHBOURHOOD_MAX + 1) as i64
            ],
            read_record,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The newest relations of one kind to `node`, at most one more than the limit.
fn arriving(
    connection: &Connection,
    workspace: &str,
    node: &Node,
    relation: Relation,
) -> Result<Vec<Option<RelationRecord>>, LedgerError> {
    let mut statement = connection.prepare_cached(
        "SELECT relation, from_kind, from_id, to_kind, to_id, to_detail, via, from_class,
                to_class, at, workspace_id
         FROM relations
         WHERE workspace_id = ?1 AND to_id = ?2 AND to_detail = ?3 AND relation = ?4
           AND (from_class IS NULL OR from_class <> ?5)
         ORDER BY at DESC LIMIT ?6",
    )?;
    let rows = statement
        .query_map(
            params![
                workspace,
                node.id,
                node.detail,
                relation.as_str(),
                DataClass::Secret.as_str(),
                (NEIGHBOURHOOD_MAX + 1) as i64
            ],
            read_record,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// One row of `relations`; `None` for one this build cannot read.
fn read_record(
    row: &delego_storage::rusqlite::Row<'_>,
) -> delego_storage::rusqlite::Result<Option<RelationRecord>> {
    let relation: String = row.get(0)?;
    let (from_kind, to_kind): (String, String) = (row.get(1)?, row.get(3)?);
    let (from_class, to_class): (Option<String>, Option<String>) = (row.get(7)?, row.get(8)?);
    let parsed = (
        Relation::parse(&relation),
        NodeKind::parse(&from_kind),
        NodeKind::parse(&to_kind),
    );
    let (Some(relation), Some(from_kind), Some(to_kind)) = parsed else {
        return Ok(None);
    };
    Ok(Some(RelationRecord {
        workspace: row.get(10)?,
        relation,
        from: Node {
            kind: from_kind,
            id: row.get(2)?,
            detail: String::new(),
        },
        to: Node {
            kind: to_kind,
            id: row.get(4)?,
            detail: row.get(5)?,
        },
        via: row.get(6)?,
        from_class: from_class.as_deref().and_then(data_class),
        to_class: to_class.as_deref().and_then(data_class),
        at: row.get(9)?,
    }))
}
