//! The entity layer's records (M8 T8.4; ADR-035; architecture.md §13.5): an organization's
//! entities, their names and the relations between them, in three tiers.
//!
//! Invariants protected here:
//! - A tier never rises by itself. SOURCE comes only from [`Statement::Imported`], rows of a table
//!   the person imported and confirmed; INFERRED only from [`Statement::Proposed`], passages a run
//!   read; CONFIRMED only from the person: [`confirm_relations`] of current INFERRED versions, or
//!   [`correct_relation`]. No statement can name a tier.
//! - Every item rests on its sources: a name on exactly one, a relation version on 1 to
//!   [`KNOWLEDGE_SOURCES_MAX`]. A row is a document version of the workspace and a row of its data
//!   (row 1 is a table's header); a passage is one the proposing run could read (of its workspace,
//!   of a class at most the run's, existing).
//! - An item's data class comes from its sources: the highest of a relation's, and an INFERRED
//!   item's at least its run's. Nothing SECRET is ever recorded: a SECRET document or run is
//!   refused, and the tables refuse the class.
//! - Kinds come from the workspace's enabled knowledge schema, and a relation joins the kinds its
//!   kind allows. A relation joins two different entities, both of the workspace.
//! - An entity's names all normalize ([`normalize_entity_name`]) to one text, its identity within
//!   its kind: a statement of that name reaches that entity, never another. Only the person
//!   merges two entities; both records are kept, and the merge can be undone.
//! - A correction or a confirmation is a new version; the old one is SUPERSEDED, never
//!   overwritten. Only a relation's current version is decided on.
//! - Every change is an event on the workspace stream, in the same transaction.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge_read::{entity_visible, read_relation, resolve};
use crate::knowledge_review::see_newer_versions;
use crate::knowledge_schema::{KnowledgeSchema, parse_knowledge_schema, repeated};
use crate::relations::{PassagesRead, passages_returned};
use crate::synced_files::{
    PersonDecision, RestingOn, check_not_removed, removals_to_see, see_removals,
};
use delego_domain::text::{is_blank, is_invisible};
use delego_domain::{
    DataClass, EntityId, EntityMergeId, EntityNameId, EntityRelationId, EventId, IdSource, RunId,
    Timestamp, WorkspaceId,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

/// The most sources one relation version rests on.
pub const KNOWLEDGE_SOURCES_MAX: usize = 10;
/// The longest entity name, in characters.
pub const ENTITY_NAME_MAX_CHARS: usize = 200;
/// The most proposals one confirmation decides on.
pub const CONFIRM_BATCH_MAX: usize = 500;

/// How a relation or a name came to be known (ADR-035, 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// From an import by code of a table the person confirmed.
    Source,
    /// A model's proposal: a hint, never part of a chain of impact.
    Inferred,
    /// The person's: a confirmed proposal or the person's correction.
    Confirmed,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Source => "SOURCE",
            Tier::Inferred => "INFERRED",
            Tier::Confirmed => "CONFIRMED",
        }
    }

    pub fn parse(name: &str) -> Option<Tier> {
        [Tier::Source, Tier::Inferred, Tier::Confirmed]
            .into_iter()
            .find(|tier| tier.as_str() == name)
    }
}

/// A relation version's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationStatus {
    Current,
    Rejected,
    Superseded,
}

impl RelationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RelationStatus::Current => "CURRENT",
            RelationStatus::Rejected => "REJECTED",
            RelationStatus::Superseded => "SUPERSEDED",
        }
    }

    pub fn parse(name: &str) -> Option<RelationStatus> {
        [
            RelationStatus::Current,
            RelationStatus::Rejected,
            RelationStatus::Superseded,
        ]
        .into_iter()
        .find(|status| status.as_str() == name)
    }
}

/// Where in a document version a statement is: a row of a table (row 1 is its header), or a
/// passage (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    Row(u32),
    Passage(u32),
}

/// A document version and where in it a statement is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KnowledgeSource {
    pub source_id: String,
    pub at: At,
}

/// Who states something, and on what. There is no statement of a CONFIRMED item: only the
/// person's decisions make one ([`confirm_relations`], [`correct_relation`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Statement {
    /// Rows of a table the person imported, as `by` confirmed it (SOURCE).
    Imported {
        by: String,
        sources: Vec<KnowledgeSource>,
    },
    /// Passages `run` read (INFERRED).
    Proposed {
        run: RunId,
        sources: Vec<KnowledgeSource>,
    },
}

impl Statement {
    fn sources(&self) -> &[KnowledgeSource] {
        match self {
            Statement::Imported { sources, .. } | Statement::Proposed { sources, .. } => sources,
        }
    }
}

/// A statement of an entity of `kind` named `name`. `entity` is its id if it is new; `name_id`
/// the id of this statement of its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityStatement {
    pub workspace: WorkspaceId,
    pub entity: EntityId,
    pub name_id: EntityNameId,
    pub kind: String,
    pub name: String,
    pub statement: Statement,
}

/// What [`state_entity`] did: the entity that holds the name (`entity_id`), the one it is read
/// as now (`read_as`, the kept one after merges), whether it is new, and whether this statement
/// of its name is. A relation names `entity_id`, so that undoing a merge leaves it on the
/// entity its row or passage named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityStated {
    pub entity_id: String,
    pub read_as: String,
    pub created: bool,
    pub name_added: bool,
}

/// A statement of a relation of `kind` from entity `from` to entity `to`. `id` is the new
/// version's id if one is made. A proposal names its operation's `key`; an import has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationStatement {
    pub workspace: WorkspaceId,
    pub id: EntityRelationId,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub statement: Statement,
    pub key: Option<String>,
}

/// The person's correction of relation version `version`: a new version `id` with `kind`,
/// `from` and `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationCorrection {
    pub workspace: WorkspaceId,
    pub version: String,
    pub id: EntityRelationId,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub by: String,
    /// The removals the confirmation showed ([`PersonDecision::removals`]).
    pub removals: Vec<String>,
    /// The newer versions of documents it showed ([`PersonDecision::newer_versions`]).
    pub newer_versions: Vec<String>,
}

/// The person's merge of entity `merged` into entity `kept`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityMerge {
    pub workspace: WorkspaceId,
    pub id: EntityMergeId,
    pub kept: String,
    pub merged: String,
    pub by: String,
    /// The run's merge proposal the person decides with it (M8 T8.7): its two entities must be
    /// the two merged, and it is marked MERGED in the same transaction.
    pub proposal: Option<String>,
}

/// A merge as recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRecord {
    pub id: String,
    pub kept: String,
    pub merged: String,
    pub merged_by: String,
    pub merged_at: Timestamp,
    pub undone_by: Option<String>,
    pub undone_at: Option<Timestamp>,
}

/// A knowledge schema as recorded in a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaRecord {
    pub digest: String,
    pub name: String,
    pub version: u32,
    pub enabled: bool,
    pub added_at: Timestamp,
    pub enabled_by: Option<String>,
    pub enabled_at: Option<Timestamp>,
    /// What its file declares, checked again as it is read (M8 T8.5: a window maps an import's
    /// columns to its relation kinds).
    pub schema: KnowledgeSchema,
}

pub(crate) fn invalid(reason: impl Into<String>) -> LedgerError {
    LedgerError::InvalidOperation(reason.into())
}

/// What a refusal says of an entity's kind the enabled schema does not declare.
pub(crate) fn not_an_entity_kind(kind: &str) -> String {
    format!("`{kind}` is not an entity kind of the enabled schema")
}

/// What a refusal says of a relation's kind the enabled schema does not declare.
pub(crate) fn not_a_relation_kind(kind: &str) -> String {
    format!("`{kind}` is not a relation kind of the enabled schema")
}

/// An entity's name, trimmed: 1 to [`ENTITY_NAME_MAX_CHARS`] characters on one line, with no
/// control or invisible character and no blank space but U+0020 between words. None of them
/// could make a name read as another one that reaches a different entity (independent review of
/// T8.4, finding 3): a no-break or ideographic space, a line separator, a blank Braille pattern.
pub fn check_entity_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("an entity's name is empty".to_string());
    }
    if trimmed.chars().count() > ENTITY_NAME_MAX_CHARS {
        return Err(format!(
            "an entity's name is at most {ENTITY_NAME_MAX_CHARS} characters"
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || is_invisible(c)) {
        return Err("an entity's name holds a control or invisible character".to_string());
    }
    if trimmed.chars().any(|c| c != ' ' && is_blank(c)) {
        return Err(
            "an entity's name holds blank space other than spaces between its words".to_string(),
        );
    }
    if mixes_alphabets(trimmed) {
        return Err(
            "an entity's name mixes letters of the Latin, Cyrillic or Greek alphabets".to_string(),
        );
    }
    Ok(trimmed.to_string())
}

/// The alphabets whose letters look alike: a name may use one of them, never two.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alphabet {
    Latin,
    Cyrillic,
    Greek,
}

/// The alphabet of letter `c`, by its Unicode block; `None` for anything else.
fn alphabet_of(c: char) -> Option<Alphabet> {
    if !c.is_alphabetic() {
        return None;
    }
    match u32::from(c) {
        0x0041..=0x005A | 0x0061..=0x007A | 0x00C0..=0x024F | 0x1E00..=0x1EFF => {
            Some(Alphabet::Latin)
        }
        0x0400..=0x052F | 0x1C80..=0x1C8F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => {
            Some(Alphabet::Cyrillic)
        }
        0x0370..=0x03FF | 0x1F00..=0x1FFF => Some(Alphabet::Greek),
        _ => None,
    }
}

/// Whether `name` has letters of two of the Latin, Cyrillic and Greek alphabets, so that it can
/// read as another name ("Nordv\u{456}k", with a Cyrillic "і"; Silviu, 12 Dec 2026, independent
/// review of T8.5, finding 7; ADR-035, 3).
fn mixes_alphabets(name: &str) -> bool {
    let mut seen: Option<Alphabet> = None;
    for alphabet in name.chars().filter_map(alphabet_of) {
        match seen {
            None => seen = Some(alphabet),
            Some(first) if first != alphabet => return true,
            Some(_) => {}
        }
    }
    false
}

/// What a name is matched by (ADR-035, 3): trimmed, its spaces between words as one, in Unicode
/// NFC, in lower case (Rust's Unicode lower case mapping, so `ß` and `ss` stay apart), and in
/// NFC again, as lower-casing can undo it. Two names that read the same match.
pub fn normalize_entity_name(name: &str) -> String {
    let spaced = name
        .split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let composed: String = spaced.trim().nfc().collect();
    composed.to_lowercase().nfc().collect()
}

pub(crate) fn class_of(text: &str) -> Result<DataClass, LedgerError> {
    DataClass::parse(text).ok_or_else(|| invalid(format!("stored data class `{text}`")))
}

/// What a statement stands for, once checked against the records.
pub(crate) struct Checked {
    pub(crate) tier: Tier,
    pub(crate) class: DataClass,
    /// A proposal's run's own class: what it may see.
    pub(crate) run_class: Option<DataClass>,
    pub(crate) run: Option<String>,
    pub(crate) tainted: bool,
    pub(crate) decided_by: Option<String>,
    pub(crate) sources: Vec<KnowledgeSource>,
}

/// The class and owner of document version `source_id`, if it exists.
fn document(tx: &Connection, source_id: &str) -> Result<Option<(String, String)>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT workspace_id, data_class FROM sources WHERE id = ?1",
            params![source_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found)
}

/// Checks the rows of an import: each a row of the data (not the header) of a document version
/// of `workspace` that is not SECRET. Answers their highest class, and whether one of them came
/// through the inbox, content Delego cannot vouch for: what they state is then tainted, as
/// anything derived from it (security.md §2; Silviu, 12 Dec 2026, independent review of T8.5,
/// finding 2).
fn check_rows(
    tx: &Connection,
    workspace: WorkspaceId,
    sources: &[KnowledgeSource],
) -> Result<(DataClass, bool), LedgerError> {
    let mut class = DataClass::Public;
    let mut tainted = false;
    for source in sources {
        let At::Row(row) = source.at else {
            return Err(invalid(
                "an import rests on rows of its document, not on passages",
            ));
        };
        if row < 2 {
            return Err(invalid(format!(
                "row {row} is not a row of data: row 1 is the header"
            )));
        }
        let Some((owner, stored)) = document(tx, &source.source_id)? else {
            return Err(invalid(format!(
                "`{}` is not a document of this workspace",
                source.source_id
            )));
        };
        if owner != workspace.to_string() {
            return Err(invalid(format!(
                "`{}` is not a document of this workspace",
                source.source_id
            )));
        }
        let stored = class_of(&stored)?;
        if stored == DataClass::Secret {
            return Err(invalid(format!(
                "`{}` is a SECRET document: nothing SECRET is ever knowledge",
                source.source_id
            )));
        }
        check_not_removed(tx, &source.source_id)?;
        class = class.max(stored);
        let taint: i64 = tx.query_row(
            "SELECT taint FROM sources WHERE id = ?1",
            params![source.source_id],
            |row| row.get(0),
        )?;
        tainted = tainted || taint == 1;
    }
    Ok((class, tainted))
}

/// The run's workspace, taint and data class.
fn run_of(
    tx: &Connection,
    run: RunId,
) -> Result<Option<(String, i64, Option<String>)>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT t.workspace_id, r.taint, json_extract(r.pinned_config_json, '$.data_class')
             FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
            params![run.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(found)
}

/// The passages each proposing run's read tools returned to it (ADR-035, 6), read once per run
/// within one transaction (independent review of T8.6, finding 5): a call of 50 proposals reads
/// the run's receipts once, not 50 times while every other write waits.
///
/// Invariant: it lives no longer than the transaction that made it. A run's receipts are
/// recorded by the dispatcher in transactions of their own, never while the writer holds this
/// one, so what was read stays true until it ends.
#[derive(Default)]
pub(crate) struct ReturnedPassages {
    by_run: BTreeMap<String, PassagesRead>,
}

impl ReturnedPassages {
    /// What `run`'s read tools returned to it.
    fn of(&mut self, tx: &Connection, run: &str) -> Result<&PassagesRead, LedgerError> {
        if !self.by_run.contains_key(run) {
            let read = passages_returned(tx, run)?;
            self.by_run.insert(run.to_string(), read);
        }
        Ok(&self.by_run[run])
    }
}

/// The data class of `run`, which proposes to `workspace`, and whether it is tainted. A run of
/// another workspace, or a SECRET one, proposes nothing.
fn proposing_run(
    tx: &Connection,
    workspace: WorkspaceId,
    run: RunId,
) -> Result<(DataClass, bool), LedgerError> {
    let Some((run_workspace, taint, run_class)) = run_of(tx, run)? else {
        return Err(invalid("no such run"));
    };
    if run_workspace != workspace.to_string() {
        return Err(invalid("the run belongs to another workspace"));
    }
    let run_class = run_class
        .as_deref()
        .and_then(DataClass::parse)
        .ok_or_else(|| invalid("the run has no data class"))?;
    if run_class == DataClass::Secret {
        return Err(invalid(
            "a SECRET run's proposal is never knowledge: nothing SECRET is",
        ));
    }
    Ok((run_class, taint == 1))
}

/// Checks that `run` read the whole of document version `source_id` (M9 T9.12): a document of its
/// workspace, of a class at most its own and not removed, every passage of which its own read
/// tools returned to it; one with no passage, once they returned its empty text. Answers the
/// higher of the document's class and the run's. A document the run may not read is answered as
/// one that does not exist.
pub(crate) fn check_read_whole(
    tx: &Connection,
    workspace: WorkspaceId,
    run: RunId,
    source_id: &str,
    returned: &mut ReturnedPassages,
) -> Result<DataClass, LedgerError> {
    let (run_class, _) = proposing_run(tx, workspace, run)?;
    let class = document(tx, source_id)?
        .filter(|(owner, _)| *owner == workspace.to_string())
        .and_then(|(_, stored)| DataClass::parse(&stored))
        .filter(|stored| *stored <= run_class)
        .ok_or_else(|| {
            invalid(format!(
                "`{source_id}` is not a document this run could read"
            ))
        })?;
    // A version's passages are numbered from 0 without a gap (`record_passages`).
    let passages: i64 = tx.query_row(
        "SELECT count(*) FROM passages WHERE source_id = ?1",
        params![source_id],
        |row| row.get(0),
    )?;
    let passages = u64::try_from(passages).unwrap_or(u64::MAX);
    let returned = returned.of(tx, &run.to_string())?;
    let missing = match passages {
        0 => (!returned.found_empty(source_id)).then_some(0),
        _ => (0..passages).find(|passage| !returned.covers(source_id, *passage)),
    };
    if let Some(missing) = missing {
        return Err(invalid(format!(
            "passage {missing} of `{source_id}` was not returned to this run by its read tools: \
             read the whole document first"
        )));
    }
    check_not_removed(tx, source_id)?;
    Ok(class.max(run_class))
}

/// Checks the passages of a proposal: each one `run` could read (of its workspace, of a class at
/// most its own, existing). Answers the highest of their classes and the run's, the run's own, and
/// whether it is tainted: when its run is, or when a passage it rests on is of a document Delego
/// cannot vouch for, added through the inbox or synced (M9 T9.8). The second holds even if the
/// run was never marked: the taint is the ledger's, not only the runtime's.
fn check_passages(
    tx: &Connection,
    workspace: WorkspaceId,
    run: RunId,
    sources: &[KnowledgeSource],
    returned: &mut ReturnedPassages,
) -> Result<(DataClass, DataClass, bool), LedgerError> {
    let (run_class, run_tainted) = proposing_run(tx, workspace, run)?;
    let mut class = run_class;
    let mut tainted = run_tainted;
    // ADR-035 (6): each passage one of the run's own read tools returned to it (M8 T8.6).
    let returned = returned.of(tx, &run.to_string())?;
    for source in sources {
        let At::Passage(passage) = source.at else {
            return Err(invalid(
                "a proposal rests on passages a run read, not on rows",
            ));
        };
        let readable = document(tx, &source.source_id)?.is_some_and(|(owner, stored)| {
            owner == workspace.to_string()
                && DataClass::parse(&stored).is_some_and(|stored| stored <= run_class)
        });
        let exists: bool = tx.query_row(
            "SELECT count(*) > 0 FROM passages WHERE source_id = ?1 AND ordinal = ?2",
            params![source.source_id, passage],
            |row| row.get(0),
        )?;
        if !readable || !exists {
            return Err(invalid(format!(
                "passage {passage} of `{}` is not one this run could read",
                source.source_id
            )));
        }
        if !returned.covers(&source.source_id, u64::from(passage)) {
            return Err(invalid(format!(
                "passage {passage} of `{}` was not returned to this run by its read tools: \
                 read it first",
                source.source_id
            )));
        }
        // Said only of a passage the run read: one read before its document was removed is refused
        // too (ADR-036, 7).
        check_not_removed(tx, &source.source_id)?;
        let stored = document(tx, &source.source_id)?
            .map(|(_, stored)| stored)
            .ok_or_else(|| invalid("the document is gone"))?;
        class = class.max(class_of(&stored)?);
        let untrusted: i64 = tx.query_row(
            "SELECT taint FROM sources WHERE id = ?1",
            params![source.source_id],
            |row| row.get(0),
        )?;
        tainted = tainted || untrusted == 1;
    }
    Ok((class, run_class, tainted))
}

/// Checks a statement against the records (ADR-035, 2, 4 and 5).
pub(crate) fn check_statement(
    tx: &Connection,
    workspace: WorkspaceId,
    statement: &Statement,
    returned: &mut ReturnedPassages,
) -> Result<Checked, LedgerError> {
    let sources = statement.sources();
    if sources.is_empty() {
        return Err(invalid("a statement rests on at least one source"));
    }
    if sources.len() > KNOWLEDGE_SOURCES_MAX {
        return Err(invalid(format!(
            "a statement rests on at most {KNOWLEDGE_SOURCES_MAX} sources"
        )));
    }
    for (index, source) in sources.iter().enumerate() {
        if sources[..index].contains(source) {
            return Err(invalid("a statement rests on the same source twice"));
        }
    }
    match statement {
        Statement::Imported { by, sources } => {
            if by.trim().is_empty() {
                return Err(invalid("an import names who confirmed it"));
            }
            let (class, tainted) = check_rows(tx, workspace, sources)?;
            Ok(Checked {
                tier: Tier::Source,
                class,
                run_class: None,
                run: None,
                tainted,
                decided_by: Some(by.clone()),
                sources: sources.clone(),
            })
        }
        Statement::Proposed { run, sources } => {
            let (class, run_class, tainted) =
                check_passages(tx, workspace, *run, sources, returned)?;
            Ok(Checked {
                tier: Tier::Inferred,
                class,
                run_class: Some(run_class),
                run: Some(run.to_string()),
                tainted,
                decided_by: None,
                sources: sources.clone(),
            })
        }
    }
}

/// The workspace's enabled schema: its digest and its kinds.
pub(crate) fn enabled_schema(
    tx: &Connection,
    workspace: WorkspaceId,
) -> Result<(String, KnowledgeSchema), LedgerError> {
    let found: Option<(String, String)> = tx
        .query_row(
            "SELECT digest, content FROM knowledge_schemas WHERE workspace_id = ?1 AND enabled = 1",
            params![workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((digest, content)) = found else {
        return Err(invalid("no knowledge schema is enabled in this workspace"));
    };
    let schema = parse_knowledge_schema(&content)
        .map_err(|_| invalid("the enabled knowledge schema no longer reads"))?;
    Ok((digest, schema))
}

/// Entity `id` of `workspace`, as the one it is read as (the kept one, after merges), and its
/// kind.
fn entity_of(
    tx: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<(String, String), LedgerError> {
    let owner: Option<String> = tx
        .query_row(
            "SELECT workspace_id FROM entities WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    if owner.as_deref() != Some(workspace.to_string().as_str()) {
        return Err(invalid(format!("no entity `{id}` in this workspace")));
    }
    let resolved = resolve(tx, id)?;
    let kind: String = tx.query_row(
        "SELECT kind FROM entities WHERE id = ?1",
        params![resolved],
        |row| row.get(0),
    )?;
    Ok((resolved, kind))
}

fn source_json(source: &KnowledgeSource) -> Value {
    match source.at {
        At::Row(row) => json!({"source_id": source.source_id, "row": row}),
        At::Passage(passage) => json!({"source_id": source.source_id, "passage": passage}),
    }
}

fn sources_json(sources: &[KnowledgeSource]) -> Value {
    Value::Array(sources.iter().map(source_json).collect())
}

/// A source's row and passage columns.
fn columns(source: &KnowledgeSource) -> (Option<u32>, Option<u32>) {
    match source.at {
        At::Row(row) => (Some(row), None),
        At::Passage(passage) => (None, Some(passage)),
    }
}

/// States an entity (ADR-035, 1, 3 and 5): the name reaches the entity of `kind` whose names
/// normalize to the same text, or makes one. Each new statement of a name is recorded once,
/// with `knowledge.entity_created` or `knowledge.name_added`; the same statement again makes
/// nothing new.
pub fn state_entity(
    database: &Database,
    statement: EntityStatement,
    event_id: EventId,
    now: Timestamp,
) -> Result<EntityStated, LedgerError> {
    database.writer().transact(move |tx| {
        state_entity_in(
            tx,
            &statement,
            &mut ReturnedPassages::default(),
            event_id,
            now,
        )
    })
}

/// What the same statement of `name` made of `entity` when it was recorded, if it was: of the
/// same tier, the same row or passage and, for a proposal, the same run. A proposed name is its
/// run's own statement: another run's statement of it from the same passage, maybe of another
/// class or taint, never stands for it (M8 T8.6).
fn stated_before(
    tx: &Connection,
    entity: &str,
    name: &str,
    statement: &Statement,
) -> Result<Option<EntityStated>, LedgerError> {
    let (tier, run) = match statement {
        Statement::Imported { .. } => (Tier::Source, None),
        Statement::Proposed { run, .. } => (Tier::Inferred, Some(run.to_string())),
    };
    let source = &statement.sources()[0];
    let (source_row, passage) = columns(source);
    let known: bool = tx.query_row(
        "SELECT count(*) > 0 FROM entity_names
         WHERE entity_id = ?1 AND name = ?2 AND tier = ?3 AND source_id = ?4
           AND COALESCE(source_row, -1) = COALESCE(?5, -1)
           AND COALESCE(passage, -1) = COALESCE(?6, -1)
           AND COALESCE(proposed_by_run, '') = COALESCE(?7, '')",
        params![
            entity,
            name,
            tier.as_str(),
            source.source_id,
            source_row,
            passage,
            run
        ],
        |row| row.get(0),
    )?;
    if !known {
        return Ok(None);
    }
    Ok(Some(EntityStated {
        entity_id: entity.to_string(),
        read_as: resolve(tx, entity)?,
        created: false,
        name_added: false,
    }))
}

/// [`state_entity`] within the caller's transaction (an import states many in one).
pub(crate) fn state_entity_in(
    tx: &Transaction<'_>,
    statement: &EntityStatement,
    returned: &mut ReturnedPassages,
    event_id: EventId,
    now: Timestamp,
) -> Result<EntityStated, LedgerError> {
    let name = check_entity_name(&statement.name).map_err(invalid)?;
    if statement.statement.sources().len() != 1 {
        return Err(invalid("a name rests on exactly one source"));
    }
    {
        let workspace = statement.workspace;
        let normalized = normalize_entity_name(&name);
        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM entities
                 WHERE workspace_id = ?1 AND kind = ?2 AND normalized_name = ?3",
                params![workspace.to_string(), statement.kind, normalized],
                |row| row.get(0),
            )
            .optional()?;
        // A run's own statement sent again answers what it made before anything else is checked,
        // as its relations and merges do: its document may have been removed since (independent
        // review of T9.12, finding 3). It was checked whole when it was recorded.
        let again = || match &existing {
            Some(entity) => stated_before(tx, entity, &name, &statement.statement),
            None => Ok(None),
        };
        if matches!(statement.statement, Statement::Proposed { .. })
            && let Some(known) = again()?
        {
            return Ok(known);
        }
        let checked = check_statement(tx, workspace, &statement.statement, returned)?;
        let source = &checked.sources[0];
        let (source_row, passage) = columns(source);
        if let Some(known) = again()? {
            return Ok(known);
        }
        // Only a new statement is checked against the schema enabled now: the same statement sent
        // again answers what it made, also after the person enabled another schema (independent
        // review of T8.6, finding 2).
        let (digest, schema) = enabled_schema(tx, workspace)?;
        if schema.entity_kind(&statement.kind).is_none() {
            return Err(invalid(not_an_entity_kind(&repeated(&statement.kind))));
        }
        let entity = match &existing {
            Some(entity) => entity.clone(),
            None => {
                let entity = statement.entity.to_string();
                tx.execute(
                    "INSERT INTO entities (id, workspace_id, kind, normalized_name, schema_digest,
                                           created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        entity,
                        workspace.to_string(),
                        statement.kind,
                        normalized,
                        digest,
                        now.unix_millis()
                    ],
                )?;
                entity
            }
        };
        let name_id = statement.name_id.to_string();
        tx.execute(
            "INSERT INTO entity_names (id, entity_id, name, tier, data_class, source_id,
                                       source_row, passage, proposed_by_run, tainted, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                name_id,
                entity,
                name,
                checked.tier.as_str(),
                checked.class.as_str(),
                source.source_id,
                source_row,
                passage,
                checked.run,
                i64::from(checked.tainted),
                now.unix_millis()
            ],
        )?;
        let created = existing.is_none();
        let mut payload = json!({
            "entity_id": entity,
            "kind": statement.kind,
            "name_id": name_id,
            "name": name,
            "tier": checked.tier.as_str(),
            "data_class": checked.class.as_str(),
            "source": source_json(source),
            "run": checked.run,
            "tainted": checked.tainted,
        });
        if created {
            payload["schema"] = json!(digest);
        }
        let kind = if created {
            "knowledge.entity_created"
        } else {
            "knowledge.name_added"
        };
        append_with_payload(
            tx,
            event_id,
            StreamId::Workspace(workspace),
            kind,
            &payload,
            now,
        )?;
        Ok(EntityStated {
            read_as: resolve(tx, &entity)?,
            entity_id: entity,
            created,
            name_added: true,
        })
    }
}

/// A relation version's stored fields that a new version carries on.
struct StoredVersion {
    workspace: String,
    relation_id: String,
    version: i64,
    kind: String,
    from: String,
    to: String,
    tier: String,
    status: String,
    class: String,
    run: Option<String>,
    tainted: i64,
}

fn stored_version(tx: &Connection, id: &str) -> Result<Option<StoredVersion>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT workspace_id, relation_id, version, kind, from_entity, to_entity, tier, status,
                    data_class, proposed_by_run, tainted
             FROM entity_relations WHERE id = ?1",
            params![id],
            |row| {
                Ok(StoredVersion {
                    workspace: row.get(0)?,
                    relation_id: row.get(1)?,
                    version: row.get(2)?,
                    kind: row.get(3)?,
                    from: row.get(4)?,
                    to: row.get(5)?,
                    tier: row.get(6)?,
                    status: row.get(7)?,
                    class: row.get(8)?,
                    run: row.get(9)?,
                    tainted: row.get(10)?,
                })
            },
        )
        .optional()?;
    Ok(found)
}

/// Version `id` of a relation of `workspace`, if it is the relation's current one; otherwise
/// why the person cannot decide on it.
fn current_version(
    tx: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<StoredVersion, LedgerError> {
    let Some(stored) = stored_version(tx, id)? else {
        return Err(invalid(format!("no relation `{id}` in this workspace")));
    };
    if stored.workspace != workspace.to_string() {
        return Err(invalid(format!("no relation `{id}` in this workspace")));
    }
    match stored.status.as_str() {
        "CURRENT" => Ok(stored),
        "SUPERSEDED" => Err(invalid(
            "this version was superseded: decide on its latest version",
        )),
        _ => Err(invalid("this relation was rejected")),
    }
}

pub(crate) fn sources_of(
    tx: &Connection,
    version: &str,
) -> Result<Vec<KnowledgeSource>, LedgerError> {
    crate::knowledge_read::relation_sources(tx, version)
}

/// Inserts a relation version and its sources.
#[allow(clippy::too_many_arguments)]
fn insert_version(
    tx: &Connection,
    id: &str,
    stored: &StoredVersion,
    version: i64,
    tier: Tier,
    schema: &str,
    by_person: bool,
    decided_by: Option<&str>,
    supersedes: Option<&str>,
    key: Option<&str>,
    sources: &[KnowledgeSource],
    now: Timestamp,
) -> Result<(), LedgerError> {
    tx.execute(
        "INSERT INTO entity_relations (id, relation_id, version, workspace_id, kind, from_entity,
                                       to_entity, tier, status, data_class, schema_digest,
                                       proposed_by_run, proposal_key, tainted, by_person,
                                       decided_by, decided_at, supersedes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'CURRENT', ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?17, ?18)",
        params![
            id,
            stored.relation_id,
            version,
            stored.workspace,
            stored.kind,
            stored.from,
            stored.to,
            tier.as_str(),
            stored.class,
            schema,
            stored.run,
            key,
            stored.tainted,
            i64::from(by_person),
            decided_by,
            decided_by.map(|_| now.unix_millis()),
            supersedes,
            now.unix_millis()
        ],
    )?;
    for source in sources {
        let (source_row, passage) = columns(source);
        tx.execute(
            "INSERT INTO entity_relation_sources (relation_version, source_id, source_row, passage)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, source.source_id, source_row, passage],
        )?;
    }
    Ok(())
}

/// Marks version `id` SUPERSEDED, with the person's decision if it had none.
fn supersede(tx: &Connection, id: &str, by: &str, now: Timestamp) -> Result<(), LedgerError> {
    tx.execute(
        "UPDATE entity_relations SET status = 'SUPERSEDED',
                decided_by = COALESCE(decided_by, ?2), decided_at = COALESCE(decided_at, ?3)
         WHERE id = ?1 AND status = 'CURRENT'",
        params![id, by, now.unix_millis()],
    )?;
    Ok(())
}

/// Whether two lists of sources hold the same sources, in any order.
pub(crate) fn same_sources(one: &[KnowledgeSource], other: &[KnowledgeSource]) -> bool {
    one.len() == other.len() && one.iter().all(|source| other.contains(source))
}

/// At most [`KNOWLEDGE_SOURCES_MAX`] of `sources` (Silviu, 12 Dec 2026, M8 T8.5). First the
/// newest row of each document that states it, the newest documents first; then, in the places
/// left, the newest rows. "Newest" is by the time their document version was added, then its id,
/// then the row. A relation an eleventh version states again rests on the rows of its newest 10;
/// the oldest row leaves its sources but stays in its earlier versions and in the chain of
/// events. A document is never left out for another's rows while there is room for one of its
/// own, so a new version of it that no longer states the relation still sends it for a look
/// (independent review of T8.5, finding 3).
pub(crate) fn newest_sources(
    tx: &Connection,
    sources: Vec<KnowledgeSource>,
) -> Result<Vec<KnowledgeSource>, LedgerError> {
    if sources.len() <= KNOWLEDGE_SOURCES_MAX {
        return Ok(sources);
    }
    let mut dated: Vec<(i64, KnowledgeSource, String)> = Vec::with_capacity(sources.len());
    for source in sources {
        let (added, origin): (i64, String) = tx.query_row(
            "SELECT fetched_at, origin FROM sources WHERE id = ?1",
            params![source.source_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        dated.push((added, source, origin));
    }
    // Newest first.
    dated.sort_by(|a, b| (b.0, &b.1).cmp(&(a.0, &a.1)));
    let mut kept: Vec<usize> = Vec::with_capacity(KNOWLEDGE_SOURCES_MAX);
    let mut documents: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for (index, (_, _, origin)) in dated.iter().enumerate() {
        if kept.len() < KNOWLEDGE_SOURCES_MAX && documents.insert(origin.as_str()) {
            kept.push(index);
        }
    }
    for index in 0..dated.len() {
        if kept.len() < KNOWLEDGE_SOURCES_MAX && !kept.contains(&index) {
            kept.push(index);
        }
    }
    // Oldest first, as they are listed.
    kept.sort_by(|a, b| b.cmp(a));
    Ok(kept
        .into_iter()
        .map(|index| dated[index].1.clone())
        .collect())
}

/// The current SOURCE version of a relation of `kind` from exactly entity `from` to exactly
/// entity `to`, as stored, if any. Not through merges: a row that names the kept spelling makes
/// a relation of its own, so that undoing a merge leaves each row on the entity it named
/// (independent review of T8.4, finding 6b).
pub(crate) fn current_source_version(
    tx: &Connection,
    workspace: WorkspaceId,
    kind: &str,
    from: &str,
    to: &str,
) -> Result<Option<String>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT id FROM entity_relations
             WHERE workspace_id = ?1 AND kind = ?2 AND status = 'CURRENT' AND tier = 'SOURCE'
               AND from_entity = ?3 AND to_entity = ?4
             ORDER BY created_at, id LIMIT 1",
            params![workspace.to_string(), kind, from, to],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

/// The latest version of a relation of `kind` between the entities read as `from` and `to`
/// that was imported once and that the person decided on since: rejected, or corrected. Rows
/// stating it again never bring it back (independent review of T8.4, finding 2): the person's
/// decision stands until the person changes it.
pub(crate) fn decided_source_version(
    tx: &Connection,
    workspace: WorkspaceId,
    kind: &str,
    from: &str,
    to: &str,
) -> Result<Option<String>, LedgerError> {
    let found = tx
        .query_row(
            "WITH RECURSIVE
               from_members(id) AS (
                 SELECT ?3 UNION SELECT m.merged FROM entity_merges m
                 JOIN from_members f ON m.kept = f.id WHERE m.undone_at IS NULL),
               to_members(id) AS (
                 SELECT ?4 UNION SELECT m.merged FROM entity_merges m
                 JOIN to_members t ON m.kept = t.id WHERE m.undone_at IS NULL),
               imported(relation_id) AS (
                 SELECT DISTINCT relation_id FROM entity_relations
                 WHERE workspace_id = ?1 AND kind = ?2 AND tier = 'SOURCE'
                   AND from_entity IN (SELECT id FROM from_members)
                   AND to_entity IN (SELECT id FROM to_members))
             SELECT latest.id FROM entity_relations latest
             JOIN imported ON imported.relation_id = latest.relation_id
             WHERE latest.version = (SELECT max(version) FROM entity_relations v
                                     WHERE v.relation_id = latest.relation_id)
               AND NOT (latest.status = 'CURRENT' AND latest.tier = 'SOURCE')
             ORDER BY latest.created_at, latest.id LIMIT 1",
            params![workspace.to_string(), kind, from, to],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

/// States a relation (ADR-035, 2, 4 and 5): an import's rows make or restate a SOURCE relation,
/// a run's passages make an INFERRED proposal. An import already stated by these rows makes
/// nothing new; new rows of one already current make a new version resting on both. The same
/// operation's proposal sent again answers the relation it made.
pub fn state_relation(
    database: &Database,
    statement: RelationStatement,
    event_id: EventId,
    now: Timestamp,
) -> Result<crate::knowledge_read::EntityRelationRecord, LedgerError> {
    database.writer().transact(move |tx| {
        state_relation_in(
            tx,
            &statement,
            &mut ReturnedPassages::default(),
            event_id,
            now,
        )
    })
}

/// The relation a proposal key already answers: the latest version of the relation first
/// proposed under it, when `run` (none for an import) proposed it. `None` when the key is new.
/// A key of another workspace or run answers nothing it holds (independent review of T8.4, 7).
pub(crate) fn proposed_under_key(
    tx: &Connection,
    workspace: WorkspaceId,
    key: &str,
    run: Option<RunId>,
) -> Result<Option<crate::knowledge_read::EntityRelationRecord>, LedgerError> {
    let earlier: Option<(String, String)> = tx
        .query_row(
            "SELECT relation_id, workspace_id FROM entity_relations WHERE proposal_key = ?1",
            params![key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((relation_id, owner)) = earlier else {
        return Ok(None);
    };
    if owner != workspace.to_string() {
        return Err(invalid("this proposal key belongs to another workspace"));
    }
    let first_run: Option<String> = tx.query_row(
        "SELECT proposed_by_run FROM entity_relations WHERE relation_id = ?1 AND version = 1",
        params![relation_id],
        |row| row.get(0),
    )?;
    if first_run != run.map(|run| run.to_string()) {
        return Err(invalid("this proposal key belongs to another run"));
    }
    let latest: String = tx.query_row(
        "SELECT id FROM entity_relations WHERE relation_id = ?1 ORDER BY version DESC LIMIT 1",
        params![relation_id],
        |row| row.get(0),
    )?;
    read_version(tx, &latest).map(Some)
}

/// [`state_relation`] within the caller's transaction (an import states many in one).
pub(crate) fn state_relation_in(
    tx: &Transaction<'_>,
    statement: &RelationStatement,
    returned: &mut ReturnedPassages,
    event_id: EventId,
    now: Timestamp,
) -> Result<crate::knowledge_read::EntityRelationRecord, LedgerError> {
    match (&statement.statement, &statement.key) {
        (Statement::Imported { .. }, Some(_)) => {
            return Err(invalid("an import has no proposal key"));
        }
        (Statement::Proposed { .. }, None) => {
            return Err(invalid("a proposal names its proposal key"));
        }
        _ => {}
    }
    {
        let workspace = statement.workspace;
        if let Some(key) = &statement.key {
            let run = match &statement.statement {
                Statement::Proposed { run, .. } => Some(*run),
                Statement::Imported { .. } => None,
            };
            if let Some(record) = proposed_under_key(tx, workspace, key, run)? {
                return Ok(record);
            }
        }
        let (digest, schema) = enabled_schema(tx, workspace)?;
        if schema.relation_kind(&statement.kind).is_none() {
            return Err(invalid(format!(
                "`{}` is not a relation kind of the enabled schema",
                statement.kind
            )));
        }
        let checked = check_statement(tx, workspace, &statement.statement, returned)?;
        let (from, from_kind) = entity_of(tx, workspace, &statement.from)?;
        let (to, to_kind) = entity_of(tx, workspace, &statement.to)?;
        // A run names only entities it may see; one it may not is answered as one that does not
        // exist (independent review of T8.4, finding 7).
        if let Some(ceiling) = checked.run_class {
            for (given, read_as) in [(&statement.from, &from), (&statement.to, &to)] {
                if !entity_visible(tx, read_as, ceiling)? {
                    return Err(invalid(format!("no entity `{given}` in this workspace")));
                }
            }
        }
        if from == to {
            return Err(invalid(
                "a relation joins two entities, not one with itself",
            ));
        }
        if !schema.joins(&statement.kind, &from_kind, &to_kind) {
            return Err(invalid(format!(
                "{} does not join {from_kind} to {to_kind}",
                statement.kind
            )));
        }
        let id = statement.id.to_string();
        let stream = StreamId::Workspace(workspace);
        if checked.tier == Tier::Source
            && current_source_version(
                tx,
                workspace,
                &statement.kind,
                &statement.from,
                &statement.to,
            )?
            .is_none()
            && let Some(decided) =
                decided_source_version(tx, workspace, &statement.kind, &from, &to)?
        {
            return read_version(tx, &decided);
        }
        if checked.tier == Tier::Source
            && let Some(existing) = current_source_version(
                tx,
                workspace,
                &statement.kind,
                &statement.from,
                &statement.to,
            )?
        {
            let old =
                stored_version(tx, &existing)?.ok_or_else(|| invalid("the relation is gone"))?;
            let known = sources_of(tx, &existing)?;
            let mut sources = known.clone();
            let new: Vec<KnowledgeSource> = checked
                .sources
                .iter()
                .filter(|source| !sources.contains(source))
                .cloned()
                .collect();
            if new.is_empty() {
                return read_version(tx, &existing);
            }
            sources.extend(new);
            let sources = newest_sources(tx, sources)?;
            // Rows the 10 leave out again change nothing: no new version, no event (independent
            // review of T8.5, finding 3).
            if same_sources(&sources, &known) {
                return read_version(tx, &existing);
            }
            let class = class_of(&old.class)?.max(checked.class);
            let by = checked.decided_by.clone().unwrap_or_default();
            supersede(tx, &existing, &by, now)?;
            // Its class and its taint never fall: a row of the inbox it rested on still is.
            let carried = StoredVersion {
                class: class.as_str().to_string(),
                tainted: old.tainted.max(i64::from(checked.tainted)),
                ..old
            };
            insert_version(
                tx,
                &id,
                &carried,
                carried.version + 1,
                Tier::Source,
                &digest,
                false,
                Some(&by),
                Some(&existing),
                None,
                &sources,
                now,
            )?;
            let payload = json!({
                "relation_version": id,
                "relation_id": carried.relation_id,
                "version": carried.version + 1,
                "supersedes": existing,
                "tier": Tier::Source.as_str(),
                "kind": carried.kind,
                "from": carried.from,
                "to": carried.to,
                "data_class": carried.class,
                "tainted": carried.tainted == 1,
                "sources": sources_json(&sources),
                "by": by,
            });
            append_with_payload(
                tx,
                event_id,
                stream,
                "knowledge.relation_imported",
                &payload,
                now,
            )?;
            return read_version(tx, &id);
        }
        let stored = StoredVersion {
            workspace: workspace.to_string(),
            relation_id: id.clone(),
            version: 1,
            kind: statement.kind.clone(),
            from: statement.from.clone(),
            to: statement.to.clone(),
            tier: checked.tier.as_str().to_string(),
            status: "CURRENT".to_string(),
            class: checked.class.as_str().to_string(),
            run: checked.run.clone(),
            tainted: i64::from(checked.tainted),
        };
        insert_version(
            tx,
            &id,
            &stored,
            1,
            checked.tier,
            &digest,
            false,
            checked.decided_by.as_deref(),
            None,
            statement.key.as_deref(),
            &checked.sources,
            now,
        )?;
        let payload = json!({
            "relation_version": id,
            "relation_id": id,
            "version": 1,
            "kind": stored.kind,
            "from": stored.from,
            "to": stored.to,
            "tier": checked.tier.as_str(),
            "data_class": stored.class,
            "sources": sources_json(&checked.sources),
            "run": checked.run,
            "tainted": checked.tainted,
            "by": checked.decided_by,
            "schema": digest,
        });
        let kind = match checked.tier {
            Tier::Source => "knowledge.relation_imported",
            _ => "knowledge.relation_proposed",
        };
        append_with_payload(tx, event_id, stream, kind, &payload, now)?;
        read_version(tx, &id)
    }
}

/// The person decides on relation `relation_id`: the decision covers each removal of a document it
/// rests on that its confirmation showed (ADR-036, 8). Answers their ids.
fn see_the_removals(
    tx: &Connection,
    workspace: WorkspaceId,
    relation_id: &str,
    sources: &[KnowledgeSource],
    decision: PersonDecision<'_>,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let relation = RestingOn::Relation(relation_id);
    let versions = sources.iter().map(|source| source.source_id.as_str());
    let to_see = removals_to_see(tx, relation, versions)?;
    see_removals(tx, workspace, relation, &to_see, decision, now)
}

fn read_version(
    tx: &Connection,
    id: &str,
) -> Result<crate::knowledge_read::EntityRelationRecord, LedgerError> {
    read_relation(tx, id)?
        .map(|(record, _)| record)
        .ok_or_else(|| invalid("the relation is gone"))
}

/// The person confirms proposals (ADR-035, 2): each current INFERRED version of `versions`
/// becomes a CONFIRMED version of the same relation, resting on the same sources, and the
/// proposal is SUPERSEDED. The names of its two ends that the proposing run stated from a
/// document version the relation rests on are confirmed with it (Silviu, 13 Dec 2026, M8 T8.7):
/// each gets a CONFIRMED statement on the same passage. A document of theirs removed unseen by
/// `decision` still needs a look. One `knowledge.relations_confirmed` event for the batch.
pub fn confirm_relations<I>(
    database: &Database,
    workspace: WorkspaceId,
    versions: &[String],
    mut ids: I,
    decision: PersonDecision<'_>,
    event_id: EventId,
    now: Timestamp,
) -> Result<Vec<crate::knowledge_read::EntityRelationRecord>, LedgerError>
where
    I: IdSource + Send + 'static,
{
    if versions.is_empty() {
        return Err(invalid("a confirmation decides on at least one proposal"));
    }
    if versions.len() > CONFIRM_BATCH_MAX {
        return Err(invalid(format!(
            "a confirmation decides on at most {CONFIRM_BATCH_MAX} proposals"
        )));
    }
    for (index, version) in versions.iter().enumerate() {
        if versions[..index].contains(version) {
            return Err(invalid("a confirmation names the same proposal twice"));
        }
    }
    if decision.by.trim().is_empty() {
        return Err(invalid("a confirmation names who confirmed it"));
    }
    let (versions, by) = (versions.to_vec(), decision.by.to_string());
    let removals = decision.removals.to_vec();
    let newer_versions = decision.newer_versions.to_vec();
    database.writer().transact(move |tx| {
        let decision = PersonDecision {
            by: &by,
            removals: &removals,
            newer_versions: &newer_versions,
        };
        let (digest, schema) = enabled_schema(tx, workspace)?;
        let mut confirmed = Vec::new();
        let mut made = Vec::new();
        for version in &versions {
            let stored = stored_version(tx, version)?
                .filter(|stored| stored.workspace == workspace.to_string())
                .ok_or_else(|| invalid(format!("no relation `{version}` in this workspace")))?;
            // Only a current INFERRED version: never a SOURCE one, a decided one or a version
            // already superseded (ADR-035, 2).
            if stored.status != "CURRENT" || stored.tier != Tier::Inferred.as_str() {
                return Err(invalid(format!(
                    "only a proposal waiting for the person's yes is confirmed: `{version}` is not one"
                )));
            }
            // The schema enabled now still declares its kind between its ends' kinds: a
            // CONFIRMED relation is stamped with that schema (independent review of T8.4, 4).
            if schema.relation_kind(&stored.kind).is_none() {
                return Err(invalid(format!(
                    "`{}` is not a relation kind of the enabled schema: correct the proposal",
                    stored.kind
                )));
            }
            let (_, from_kind) = entity_of(tx, workspace, &stored.from)?;
            let (_, to_kind) = entity_of(tx, workspace, &stored.to)?;
            if !schema.joins(&stored.kind, &from_kind, &to_kind) {
                return Err(invalid(format!(
                    "{} does not join {from_kind} to {to_kind}",
                    stored.kind
                )));
            }
            let sources = sources_of(tx, version)?;
            let relation = &stored.relation_id;
            let seen = see_the_removals(tx, workspace, relation, &sources, decision, now)?;
            let newest = read_version(tx, version)?.newer_versions;
            let shown = see_newer_versions(tx, workspace, relation, &newest, decision, now)?;
            supersede(tx, version, &by, now)?;
            let id = EntityRelationId::new(&mut ids).to_string();
            insert_version(
                tx,
                &id,
                &stored,
                stored.version + 1,
                Tier::Confirmed,
                &digest,
                false,
                Some(&by),
                Some(version),
                None,
                &sources,
                now,
            )?;
            let names = match &stored.run {
                Some(run) => confirm_names(tx, &stored, run, &sources, &mut ids, now)?,
                None => Vec::new(),
            };
            confirmed.push(json!({
                "relation_id": stored.relation_id,
                "proposal": version,
                "relation_version": id,
                "version": stored.version + 1,
                "names": names,
                "removals": seen,
                "newer_versions": shown,
            }));
            made.push(id);
        }
        let payload = json!({"by": by, "confirmed": confirmed});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "knowledge.relations_confirmed", &payload, now)?;
        made.iter().map(|id| read_version(tx, id)).collect()
    })
}

/// The person corrects a relation (ADR-035, 1 and 4): a new CONFIRMED version with the person's
/// kind and ends, resting on the sources of what it corrects, and saying the words are the
/// person's. The old version is SUPERSEDED. `knowledge.relation_corrected`.
pub fn correct_relation(
    database: &Database,
    correction: RelationCorrection,
    event_id: EventId,
    now: Timestamp,
) -> Result<crate::knowledge_read::EntityRelationRecord, LedgerError> {
    if correction.by.trim().is_empty() {
        return Err(invalid("a correction names who made it"));
    }
    database.writer().transact(move |tx| {
        let workspace = correction.workspace;
        let old = current_version(tx, workspace, &correction.version)?;
        let (digest, schema) = enabled_schema(tx, workspace)?;
        if schema.relation_kind(&correction.kind).is_none() {
            return Err(invalid(format!(
                "`{}` is not a relation kind of the enabled schema",
                correction.kind
            )));
        }
        let (from, from_kind) = entity_of(tx, workspace, &correction.from)?;
        let (to, to_kind) = entity_of(tx, workspace, &correction.to)?;
        // The person states ends as they are read: never an entity already merged into another,
        // which the confirmation would show as the one kept (independent review of T8.7,
        // finding 3).
        if from != correction.from || to != correction.to {
            return Err(invalid(
                "this entity is merged into another: state the relation with the one kept",
            ));
        }
        if from == to {
            return Err(invalid(
                "a relation joins two entities, not one with itself",
            ));
        }
        if !schema.joins(&correction.kind, &from_kind, &to_kind) {
            return Err(invalid(format!(
                "{} does not join {from_kind} to {to_kind}",
                correction.kind
            )));
        }
        let unchanged = correction.kind == old.kind
            && resolve(tx, &old.from)? == from
            && resolve(tx, &old.to)? == to;
        if unchanged {
            return Err(invalid("a correction changes the kind or an end"));
        }
        let sources = sources_of(tx, &correction.version)?;
        let decision = PersonDecision {
            by: &correction.by,
            removals: &correction.removals,
            newer_versions: &correction.newer_versions,
        };
        let seen = see_the_removals(tx, workspace, &old.relation_id, &sources, decision, now)?;
        let newest = read_version(tx, &correction.version)?.newer_versions;
        let relation = &old.relation_id;
        let shown = see_newer_versions(tx, workspace, relation, &newest, decision, now)?;
        supersede(tx, &correction.version, &correction.by, now)?;
        let id = correction.id.to_string();
        let carried = StoredVersion {
            kind: correction.kind.clone(),
            from: correction.from.clone(),
            to: correction.to.clone(),
            ..old
        };
        insert_version(
            tx,
            &id,
            &carried,
            carried.version + 1,
            Tier::Confirmed,
            &digest,
            true,
            Some(&correction.by),
            Some(&correction.version),
            None,
            &sources,
            now,
        )?;
        let payload = json!({
            "relation_version": id,
            "relation_id": carried.relation_id,
            "version": carried.version + 1,
            "supersedes": correction.version,
            "kind": carried.kind,
            "from": carried.from,
            "to": carried.to,
            "by": correction.by,
            "removals": seen,
            "newer_versions": shown,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.relation_corrected",
            &payload,
            now,
        )?;
        read_version(tx, &id)
    })
}

/// The person rejects a relation's current version (ADR-035, 2): it narrows, so it needs no
/// confirmation. `knowledge.relation_rejected`.
pub fn reject_relation(
    database: &Database,
    workspace: WorkspaceId,
    version: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<crate::knowledge_read::EntityRelationRecord, LedgerError> {
    if by.trim().is_empty() {
        return Err(invalid("a rejection names who made it"));
    }
    let (version, by) = (version.to_string(), by.to_string());
    database.writer().transact(move |tx| {
        let stored = current_version(tx, workspace, &version)?;
        tx.execute(
            "UPDATE entity_relations SET status = 'REJECTED', decided_by = ?2, decided_at = ?3
             WHERE id = ?1",
            params![version, by, now.unix_millis()],
        )?;
        let payload = json!({
            "relation_version": version,
            "relation_id": stored.relation_id,
            "by": by,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.relation_rejected",
            &payload,
            now,
        )?;
        read_version(tx, &version)
    })
}

/// The kind of entity `id` of `workspace`, as stored (not resolved), and whether it is merged
/// into another now.
fn entity_row(
    tx: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<(String, bool), LedgerError> {
    let found: Option<(String, String)> = tx
        .query_row(
            "SELECT workspace_id, kind FROM entities WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((owner, kind)) = found else {
        return Err(invalid(format!("no entity `{id}` in this workspace")));
    };
    if owner != workspace.to_string() {
        return Err(invalid(format!("no entity `{id}` in this workspace")));
    }
    let merged: bool = tx.query_row(
        "SELECT count(*) > 0 FROM entity_merges WHERE merged = ?1 AND undone_at IS NULL",
        params![id],
        |row| row.get(0),
    )?;
    Ok((kind, merged))
}

/// Whether a current relation joins an entity read as `one` with an entity read as `other`.
fn joined(tx: &Connection, one: &str, other: &str) -> Result<bool, LedgerError> {
    let joined: bool = tx.query_row(
        "WITH RECURSIVE
           one(id) AS (
             SELECT ?1 UNION SELECT m.merged FROM entity_merges m
             JOIN one ON m.kept = one.id WHERE m.undone_at IS NULL),
           other(id) AS (
             SELECT ?2 UNION SELECT m.merged FROM entity_merges m
             JOIN other ON m.kept = other.id WHERE m.undone_at IS NULL)
         SELECT EXISTS (
           SELECT 1 FROM entity_relations
           WHERE status = 'CURRENT'
             AND ((from_entity IN (SELECT id FROM one) AND to_entity IN (SELECT id FROM other))
               OR (from_entity IN (SELECT id FROM other) AND to_entity IN (SELECT id FROM one))))",
        params![one, other],
        |row| row.get(0),
    )?;
    Ok(joined)
}

/// The person merges two entities of one kind (ADR-035, 9): both records are kept, and the
/// relations and names of `merged` are read as `kept`'s until the merge is undone.
/// `knowledge.entities_merged`.
pub fn merge_entities(
    database: &Database,
    merge: EntityMerge,
    event_id: EventId,
    now: Timestamp,
) -> Result<MergeRecord, LedgerError> {
    if merge.by.trim().is_empty() {
        return Err(invalid("a merge names who made it"));
    }
    if merge.kept == merge.merged {
        return Err(invalid("an entity is not merged into itself"));
    }
    database.writer().transact(move |tx| {
        let workspace = merge.workspace;
        let (kept_kind, kept_merged) = entity_row(tx, workspace, &merge.kept)?;
        let (merged_kind, merged_merged) = entity_row(tx, workspace, &merge.merged)?;
        if kept_kind != merged_kind {
            return Err(invalid("a merge joins two entities of the same kind"));
        }
        if kept_merged || merged_merged {
            return Err(invalid(
                "this entity is already merged into another: merge with the one kept",
            ));
        }
        // A relation joins two different entities: two that a current relation joins are not
        // merged (independent review of T8.4, finding 6a).
        if joined(tx, &merge.kept, &merge.merged)? {
            return Err(invalid(
                "a current relation joins them: reject or correct it before merging them",
            ));
        }
        if let Some(proposal) = &merge.proposal {
            decide_merge_proposal(tx, workspace, proposal, &merge, now)?;
        }
        let id = merge.id.to_string();
        tx.execute(
            "INSERT INTO entity_merges (id, workspace_id, kept, merged, merged_by, merged_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id,
                workspace.to_string(),
                merge.kept,
                merge.merged,
                merge.by,
                now.unix_millis()
            ],
        )?;
        let payload = json!({
            "merge_id": id,
            "kept": merge.kept,
            "merged": merge.merged,
            "by": merge.by,
            "proposal": merge.proposal,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.entities_merged",
            &payload,
            now,
        )?;
        merge_record(tx, &id)
    })
}

/// Marks merge proposal `proposal` MERGED with `merge` (M8 T8.7): it must be a PROPOSED one of
/// `workspace` whose two entities, as read before the merge, are the two merged.
fn decide_merge_proposal(
    tx: &Connection,
    workspace: WorkspaceId,
    proposal: &str,
    merge: &EntityMerge,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let Some(record) = crate::knowledge_review::knowledge_merge_proposal(tx, workspace, proposal)?
    else {
        return Err(invalid(format!(
            "no merge proposal `{proposal}` in this workspace"
        )));
    };
    if record.status != "PROPOSED" {
        return Err(invalid("this merge proposal was already decided"));
    }
    let proposed = [record.one_now.as_str(), record.other_now.as_str()];
    let merged = [merge.kept.as_str(), merge.merged.as_str()];
    if !(proposed == merged || proposed == [merged[1], merged[0]]) {
        return Err(invalid("this merge proposal is about two other entities"));
    }
    tx.execute(
        "UPDATE merge_proposals SET status = 'MERGED', decided_by = ?2, decided_at = ?3
         WHERE id = ?1",
        params![proposal, merge.by, now.unix_millis()],
    )?;
    Ok(())
}

/// The statements of names that confirming `stored`, a proposal of run `run` resting on
/// `sources`, confirms with it (Silviu, 13 Dec 2026, M8 T8.7): the run's own INFERRED statements
/// of its two ends' names from a document version the relation rests on, not confirmed yet. A
/// name the run stated from another document, or another run's statement, is not among them. As
/// (statement id, the entity it was recorded on).
fn names_to_confirm(
    tx: &Connection,
    stored: &StoredVersion,
    run: &str,
    sources: &[KnowledgeSource],
) -> Result<Vec<(String, String)>, LedgerError> {
    let mut documents: Vec<&str> = sources.iter().map(|s| s.source_id.as_str()).collect();
    documents.sort_unstable();
    documents.dedup();
    let mut chosen = Vec::new();
    for end in [&stored.from, &stored.to] {
        let statements: Vec<(String, String)> = {
            let mut statement = tx.prepare_cached(
                "SELECT n.id, n.source_id FROM entity_names n
                 WHERE n.entity_id = ?1 AND n.tier = 'INFERRED' AND n.proposed_by_run = ?2
                   AND NOT EXISTS (
                     SELECT 1 FROM entity_names c
                     WHERE c.entity_id = n.entity_id AND c.name = n.name AND c.tier = 'CONFIRMED'
                       AND c.source_id = n.source_id AND c.passage IS n.passage
                       AND c.proposed_by_run IS n.proposed_by_run)
                 ORDER BY n.created_at, n.id",
            )?;
            statement
                .query_map(params![end, run], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        for (statement, source_id) in statements {
            if documents.binary_search(&source_id.as_str()).is_err() {
                continue;
            }
            chosen.push((statement, end.clone()));
        }
    }
    Ok(chosen)
}

/// Confirms, with a relation the person confirms, the names `names_to_confirm` chooses: each
/// such INFERRED statement gets a CONFIRMED one on the same passage, of the same class and
/// taint. Answers each statement confirmed and its CONFIRMED statement's id.
fn confirm_names<I: IdSource>(
    tx: &Connection,
    stored: &StoredVersion,
    run: &str,
    sources: &[KnowledgeSource],
    ids: &mut I,
    now: Timestamp,
) -> Result<Vec<Value>, LedgerError> {
    let mut confirmed = Vec::new();
    for (statement, _) in names_to_confirm(tx, stored, run, sources)? {
        let id = EntityNameId::new(ids).to_string();
        tx.execute(
            "INSERT INTO entity_names (id, entity_id, name, tier, data_class, source_id,
                                       source_row, passage, proposed_by_run, tainted,
                                       created_at)
             SELECT ?2, entity_id, name, 'CONFIRMED', data_class, source_id, source_row,
                    passage, proposed_by_run, tainted, ?3
             FROM entity_names WHERE id = ?1",
            params![statement, id, now.unix_millis()],
        )?;
        confirmed.push(json!({"statement": statement, "confirmed_as": id}));
    }
    Ok(confirmed)
}

/// The entities, each read as the kept one of its merges, one of whose names confirming the
/// proposal `version` of `workspace` would confirm (`names_to_confirm`); none for a version that
/// is not a current proposal of the workspace. What a batch confirmation shows as new (M8 T8.7).
pub(crate) fn entities_confirmed_with(
    connection: &Connection,
    workspace: WorkspaceId,
    version: &str,
) -> Result<Vec<String>, LedgerError> {
    let Some(stored) = stored_version(connection, version)? else {
        return Ok(Vec::new());
    };
    if stored.workspace != workspace.to_string()
        || stored.status != "CURRENT"
        || stored.tier != Tier::Inferred.as_str()
    {
        return Ok(Vec::new());
    }
    let Some(run) = &stored.run else {
        return Ok(Vec::new());
    };
    let sources = sources_of(connection, version)?;
    let mut entities = Vec::new();
    for (_, entity) in names_to_confirm(connection, &stored, run, &sources)? {
        let read_as = crate::knowledge_read::resolve(connection, &entity)?;
        if !entities.contains(&read_as) {
            entities.push(read_as);
        }
    }
    Ok(entities)
}

/// The person undoes a merge: both entities are read apart again. `knowledge.merge_undone`.
pub fn undo_merge(
    database: &Database,
    workspace: WorkspaceId,
    merge: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<MergeRecord, LedgerError> {
    if by.trim().is_empty() {
        return Err(invalid("undoing a merge names who did it"));
    }
    let (merge, by) = (merge.to_string(), by.to_string());
    database.writer().transact(move |tx| {
        let found: Option<(String, Option<i64>)> = tx
            .query_row(
                "SELECT workspace_id, undone_at FROM entity_merges WHERE id = ?1",
                params![merge],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((owner, undone_at)) = found else {
            return Err(invalid(format!("no merge `{merge}` in this workspace")));
        };
        if owner != workspace.to_string() {
            return Err(invalid(format!("no merge `{merge}` in this workspace")));
        }
        if undone_at.is_some() {
            return Err(invalid("this merge was already undone"));
        }
        tx.execute(
            "UPDATE entity_merges SET undone_by = ?2, undone_at = ?3 WHERE id = ?1",
            params![merge, by, now.unix_millis()],
        )?;
        let payload = json!({"merge_id": merge, "by": by});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.merge_undone",
            &payload,
            now,
        )?;
        merge_record(tx, &merge)
    })
}

fn merge_record(tx: &Connection, id: &str) -> Result<MergeRecord, LedgerError> {
    let record = tx.query_row(
        "SELECT id, kept, merged, merged_by, merged_at, undone_by, undone_at
         FROM entity_merges WHERE id = ?1",
        params![id],
        |row| {
            Ok(MergeRecord {
                id: row.get(0)?,
                kept: row.get(1)?,
                merged: row.get(2)?,
                merged_by: row.get(3)?,
                merged_at: Timestamp::from_unix_millis(row.get(4)?),
                undone_by: row.get(5)?,
                undone_at: row
                    .get::<_, Option<i64>>(6)?
                    .map(Timestamp::from_unix_millis),
            })
        },
    )?;
    Ok(record)
}

/// The SHA-256 of a schema file, lower-case hex.
fn schema_digest(content: &str) -> String {
    Sha256::digest(content.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Adds a knowledge schema to a workspace (ADR-035, 11), checked first; not enabled. The same
/// file added again answers the record it made. `knowledge.schema_added`.
pub fn add_knowledge_schema(
    database: &Database,
    workspace: WorkspaceId,
    content: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<SchemaRecord, LedgerError> {
    let schema = parse_knowledge_schema(content).map_err(invalid)?;
    let digest = schema_digest(content);
    let content = content.to_string();
    database.writer().transact(move |tx| {
        if let Some(record) = crate::knowledge_read::schema_record(tx, workspace, &digest)? {
            return Ok(record);
        }
        tx.execute(
            "INSERT INTO knowledge_schemas (workspace_id, digest, name, version, content, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                workspace.to_string(),
                digest,
                schema.name,
                schema.version,
                content,
                now.unix_millis()
            ],
        )?;
        let payload = json!({"digest": digest, "name": schema.name, "version": schema.version});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.schema_added",
            &payload,
            now,
        )?;
        crate::knowledge_read::schema_record(tx, workspace, &digest)?
            .ok_or_else(|| invalid("the schema is gone"))
    })
}

/// Enables schema `digest` of a workspace: the one enabled before is no longer (ADR-035, 11).
/// `knowledge.schema_enabled`.
pub fn enable_knowledge_schema(
    database: &Database,
    workspace: WorkspaceId,
    digest: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<SchemaRecord, LedgerError> {
    if by.trim().is_empty() {
        return Err(invalid("enabling a schema names who did it"));
    }
    let (digest, by) = (digest.to_string(), by.to_string());
    database.writer().transact(move |tx| {
        if crate::knowledge_read::schema_record(tx, workspace, &digest)?.is_none() {
            return Err(invalid(format!(
                "no knowledge schema `{digest}` in this workspace"
            )));
        }
        tx.execute(
            "UPDATE knowledge_schemas SET enabled = 0, enabled_by = NULL, enabled_at = NULL
             WHERE workspace_id = ?1 AND enabled = 1",
            params![workspace.to_string()],
        )?;
        tx.execute(
            "UPDATE knowledge_schemas SET enabled = 1, enabled_by = ?3, enabled_at = ?4
             WHERE workspace_id = ?1 AND digest = ?2",
            params![workspace.to_string(), digest, by, now.unix_millis()],
        )?;
        let payload = json!({"digest": digest, "by": by});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.schema_enabled",
            &payload,
            now,
        )?;
        crate::knowledge_read::schema_record(tx, workspace, &digest)?
            .ok_or_else(|| invalid("the schema is gone"))
    })
}
