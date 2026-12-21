//! The import by code (M8 T8.5; ADR-035, 3; architecture.md §13.5): rows of one CSV document
//! version and the person's column maps make SOURCE relations, with no model.
//!
//! Invariants protected here:
//! - An import reads exactly the document version the person chose: one of the workspace's, not
//!   SECRET, a CSV document, and its bytes are the ones recorded for that version (their SHA-256
//!   is checked). Every cell is text, as [`csv_rows`] reads it: nothing in it is evaluated.
//! - The import makes exactly what [`preview_import`] shows for the same records: one plan, from
//!   the same code, is shown and then applied, all in one transaction. A refused row makes
//!   nothing; an import refused whole (a map or the document) makes nothing at all.
//! - Kinds come from the enabled schema: each map's ends are entity kinds, its relation a
//!   relation kind that joins them.
//! - Each name and relation rests on its document version and row, and has the document's data
//!   class. A relation several rows state rests on each of them; one an earlier version stated
//!   too keeps that version's rows, the newest 10 in all.
//! - The person's decisions stand: a relation the person rejected or corrected is not made again
//!   by its rows. The same import again makes nothing new, not even an event.
//! - An import keeps the maps the person confirmed, for its document, in the same transaction
//!   (M9 T9.8; Silviu, 21 Dec 2026: the last confirmed import's): a newer version of that
//!   document, synced or added by hand, then waits for the person with them
//!   ([`imports_waiting`]). Waiting imports nothing: the person previews it, made by this same
//!   code, and confirms it natively. A document removed from its source waits for nothing.

use crate::csv::{CsvLimits, CsvRow, csv_rows};
use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge::{
    At, EntityStatement, KnowledgeSource, RelationStatement, ReturnedPassages, Statement,
    check_entity_name, class_of, current_source_version, decided_source_version, enabled_schema,
    invalid, newest_sources, normalize_entity_name, same_sources, sources_of, state_entity_in,
    state_relation_in,
};
use crate::knowledge_read::resolve;
use crate::synced_files::check_not_removed;
use delego_domain::text::{is_blank, is_invisible};
use delego_domain::{
    DataClass, EntityId, EntityNameId, EntityRelationId, EventId, IdSource, Timestamp, WorkspaceId,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

/// The most maps one import has.
pub const IMPORT_MAPS_MAX: usize = 16;
/// The most rows of data one import reads.
pub const IMPORT_ROWS_MAX: usize = 5_000;
/// The most refusals, and lines added, changed or gone, a plan lists; it counts them all.
pub const IMPORT_SHOWN_MAX: usize = 100;
/// The most columns one import reads (independent review of T8.5, finding 4).
pub const IMPORT_COLUMNS_MAX: usize = 200;
/// The most characters of a column's name, in the header and in a map.
pub const IMPORT_COLUMN_NAME_MAX_CHARS: usize = 256;
/// The most characters of a cell a plan shows; a longer one is shown cut, with `…`.
pub const IMPORT_SHOWN_CELL_CHARS: usize = 200;
/// The rows of data a plan shows as they are read.
pub const IMPORT_FIRST_ROWS: usize = 5;
/// The only media type an import reads.
const CSV_MEDIA_TYPE: &str = "text/csv";

/// One end of a map: the column whose cells name an entity, and the entity's kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportEnd {
    pub column: String,
    pub kind: String,
}

/// What each row makes: a relation of kind `relation` from the entity `from` names to the one
/// `to` names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportMap {
    pub from: ImportEnd,
    pub to: ImportEnd,
    pub relation: String,
}

/// An import of document version `source_id` of `workspace`, whose stored bytes, read by Core,
/// are `content`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRequest {
    pub workspace: WorkspaceId,
    pub source_id: String,
    pub content: String,
    pub maps: Vec<ImportMap>,
}

/// A row that makes nothing, or one of its maps that does not, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedRow {
    pub row: u32,
    pub reason: String,
}

/// A relation by the names its ends are read by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportLine {
    pub kind: String,
    pub from: String,
    pub to: String,
}

/// A relation an earlier version stated whose other end this version names differently.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedLine {
    pub kind: String,
    pub from: String,
    pub was: String,
    pub now: String,
}

/// What an import of a document version makes, refuses, and no longer states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPlan {
    pub source_id: String,
    /// As recorded: `file:<name>`.
    pub origin: String,
    pub version: u32,
    pub data_class: DataClass,
    /// Added through the inbox: content Delego cannot vouch for. Everything the import makes
    /// from it is marked tainted (Silviu, 12 Dec 2026).
    pub tainted: bool,
    /// The header row's cells, as written.
    pub header: Vec<String>,
    /// The rows of data read.
    pub rows: u32,
    /// The first rows of data, as read.
    pub first_rows: Vec<CsvRow>,
    pub entities_new: u32,
    /// Relations no current version states.
    pub relations_new: u32,
    /// Relations already known that rest on these rows from now on too.
    pub relations_restated: u32,
    /// Relations that rest on these rows already.
    pub relations_unchanged: u32,
    /// Relations the person rejected or corrected: they stay as decided.
    pub relations_decided: u32,
    pub refused_count: u32,
    pub refused: Vec<RefusedRow>,
    /// New relations, but those that are a change of one gone.
    pub added_count: u32,
    pub added: Vec<ImportLine>,
    pub changed_count: u32,
    pub changed: Vec<ChangedLine>,
    /// Relations an earlier version of the document stated that this one does not: they need a
    /// look once it is added (ADR-035, 10).
    pub gone_count: u32,
    pub gone: Vec<ImportLine>,
}

/// What the import does with a relation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    New,
    Restated,
    Unchanged,
    Decided,
}

/// A name a row gives one end, checked, and what it is matched by.
#[derive(Clone, Debug)]
struct Named {
    kind: String,
    name: String,
    normalized: String,
}

/// One relation the rows state, with every row that states it, in order.
#[derive(Clone, Debug)]
struct Stated {
    relation: String,
    from: Named,
    to: Named,
    rows: Vec<u32>,
    outcome: Outcome,
}

/// The plan as shown, and what applying it states.
struct Planned {
    shown: ImportPlan,
    stated: Vec<Stated>,
}

/// The recorded fields of the document version an import reads.
struct Document {
    origin: String,
    version: u32,
    class: DataClass,
    tainted: bool,
}

/// A document's file name, from its origin, `file:` and its folder left out: what a refusal
/// names, so that no folder of the person's reaches the window (independent review of T8.5).
fn file_name(origin: &str) -> &str {
    let path = origin.strip_prefix("file:").unwrap_or(origin);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A document version as stored: named fields, so no two columns can be swapped silently.
struct StoredDocument {
    owner: String,
    origin: String,
    version: i64,
    sha256: Vec<u8>,
    media_type: String,
    class: String,
    taint: i64,
}

/// Checks the document version against the workspace and the bytes Core read.
fn document_of(tx: &Connection, request: &ImportRequest) -> Result<Document, LedgerError> {
    let found = tx
        .query_row(
            "SELECT workspace_id, origin, version, sha256, media_type, data_class, taint
             FROM sources WHERE id = ?1",
            params![request.source_id],
            |row| {
                Ok(StoredDocument {
                    owner: row.get(0)?,
                    origin: row.get(1)?,
                    version: row.get(2)?,
                    sha256: row.get(3)?,
                    media_type: row.get(4)?,
                    class: row.get(5)?,
                    taint: row.get(6)?,
                })
            },
        )
        .optional()?;
    let missing = || {
        invalid(format!(
            "no document `{}` in this workspace",
            request.source_id
        ))
    };
    let Some(StoredDocument {
        owner,
        origin,
        version,
        sha256,
        media_type,
        class,
        taint,
    }) = found
    else {
        return Err(missing());
    };
    if owner != request.workspace.to_string() {
        return Err(missing());
    }
    let class = class_of(&class)?;
    if class == DataClass::Secret {
        return Err(invalid(format!(
            "`{}` is a SECRET document: nothing SECRET is ever knowledge",
            request.source_id
        )));
    }
    check_not_removed(tx, &request.source_id)?;
    if media_type != CSV_MEDIA_TYPE {
        return Err(invalid(format!(
            "only a CSV document is imported: {} is {media_type}",
            file_name(&origin)
        )));
    }
    // Only the latest version (independent review of T8.5, finding 1): a relation an import
    // makes is decided now, so a newer version already there would never send it back for a
    // look, though it may no longer state it.
    let latest: i64 = tx.query_row(
        "SELECT MAX(version) FROM sources WHERE workspace_id = ?1 AND origin = ?2",
        params![owner, origin],
        |row| row.get(0),
    )?;
    if latest > version {
        return Err(invalid(format!(
            "{} version {version} is not its latest: version {latest} is; import the latest",
            file_name(&origin)
        )));
    }
    let version = u32::try_from(version).map_err(|_| invalid("a stored document version"))?;
    if Sha256::digest(request.content.as_bytes()).as_slice() != sha256.as_slice() {
        return Err(invalid(format!(
            "the stored file of {} version {version} is not the version recorded",
            file_name(&origin)
        )));
    }
    Ok(Document {
        origin,
        version,
        class,
        tainted: taint == 1,
    })
}

/// Checks the header (independent review of T8.5, finding 6): each column's name is one line
/// that shows as written, at most [`IMPORT_COLUMN_NAME_MAX_CHARS`], and no two read the same, so
/// a column the confirmation names is the column the rows are read from. An empty name is
/// allowed: no map can name it.
fn check_header(header: &CsvRow) -> Result<(), LedgerError> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (index, cell) in header.cells.iter().enumerate() {
        let column = index + 1;
        let name = cell.trim();
        if name.chars().count() > IMPORT_COLUMN_NAME_MAX_CHARS {
            return Err(invalid(format!(
                "the header's column {column} is longer than {IMPORT_COLUMN_NAME_MAX_CHARS} characters"
            )));
        }
        if name
            .chars()
            .any(|c| c.is_control() || is_invisible(c) || (c != ' ' && is_blank(c)))
        {
            return Err(invalid(format!(
                "the header's column {column} holds a control or invisible character"
            )));
        }
        if name.is_empty() {
            continue;
        }
        let read: String = name.nfc().collect();
        if seen.contains(&read) {
            return Err(invalid(format!("the header names `{read}` twice")));
        }
        seen.insert(read);
    }
    Ok(())
}

/// The header's column of `name`, or why there is none.
fn column_of(header: &CsvRow, name: &str) -> Result<usize, LedgerError> {
    let found: Vec<usize> = header
        .cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.trim() == name.trim())
        .map(|(index, _)| index)
        .collect();
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(invalid(format!("no column `{name}` in the header"))),
        _ => Err(invalid(format!("the header names `{name}` twice"))),
    }
}

/// Checks the maps against the header and the enabled schema; answers each map's two columns.
fn check_maps(
    tx: &Connection,
    workspace: WorkspaceId,
    header: &CsvRow,
    maps: &[ImportMap],
) -> Result<Vec<(usize, usize)>, LedgerError> {
    if maps.len() > IMPORT_MAPS_MAX {
        return Err(invalid(format!(
            "an import has at most {IMPORT_MAPS_MAX} maps"
        )));
    }
    let (_, schema) = enabled_schema(tx, workspace)?;
    let mut columns = Vec::with_capacity(maps.len());
    for (index, map) in maps.iter().enumerate() {
        for column in [&map.from.column, &map.to.column] {
            if column.chars().count() > IMPORT_COLUMN_NAME_MAX_CHARS {
                return Err(invalid(format!(
                    "a column's name is at most {IMPORT_COLUMN_NAME_MAX_CHARS} characters"
                )));
            }
        }
        if map.from.column.trim() == map.to.column.trim() {
            return Err(invalid("a map joins two different columns"));
        }
        let from = column_of(header, &map.from.column)?;
        let to = column_of(header, &map.to.column)?;
        for kind in [&map.from.kind, &map.to.kind] {
            if schema.entity_kind(kind).is_none() {
                return Err(invalid(format!(
                    "`{kind}` is not an entity kind of the enabled schema"
                )));
            }
        }
        if schema.relation_kind(&map.relation).is_none() {
            return Err(invalid(format!(
                "`{}` is not a relation kind of the enabled schema",
                map.relation
            )));
        }
        if !schema.joins(&map.relation, &map.from.kind, &map.to.kind) {
            return Err(invalid(format!(
                "{} does not join {} to {}",
                map.relation, map.from.kind, map.to.kind
            )));
        }
        if maps[..index].contains(map) {
            return Err(invalid("the same map twice"));
        }
        columns.push((from, to));
    }
    Ok(columns)
}

/// The entity of `kind` whose names match `normalized`, as stored (not through merges).
fn existing_entity(
    tx: &Connection,
    workspace: WorkspaceId,
    kind: &str,
    normalized: &str,
) -> Result<Option<String>, LedgerError> {
    let found = tx
        .query_row(
            "SELECT id FROM entities WHERE workspace_id = ?1 AND kind = ?2 AND normalized_name = ?3",
            params![workspace.to_string(), kind, normalized],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

/// The name an entity was first known by, to show a relation an earlier version stated.
fn first_name(tx: &Connection, entity: &str) -> Result<String, LedgerError> {
    let name = tx.query_row(
        "SELECT name FROM entity_names WHERE entity_id = ?1 ORDER BY created_at, id LIMIT 1",
        params![entity],
        |row| row.get(0),
    )?;
    Ok(name)
}

/// A row's cell in `column`, trimmed, checked as a name: `Ok(None)` when it is empty.
fn named(row: &CsvRow, column: usize, kind: &str) -> Result<Option<Named>, String> {
    let cell = row.cells[column].trim();
    if cell.is_empty() {
        return Ok(None);
    }
    let name = check_entity_name(cell)?;
    Ok(Some(Named {
        kind: kind.to_string(),
        normalized: normalize_entity_name(&name),
        name,
    }))
}

/// The rows and cells refused: how many, and the first [`IMPORT_SHOWN_MAX`] with their reasons.
/// A reason is written only for those shown, so 5,000 rows of 16 maps write no more than these
/// (independent review of T8.5, finding 4).
#[derive(Default)]
struct Refusals {
    shown: Vec<RefusedRow>,
    count: usize,
}

impl Refusals {
    fn push(&mut self, row: u32, reason: impl FnOnce() -> String) {
        self.count += 1;
        if self.shown.len() < IMPORT_SHOWN_MAX {
            self.shown.push(RefusedRow {
                row,
                reason: reason(),
            });
        }
    }
}

/// The rows' relations, in the order they are first stated, and the refusals.
fn read_rows(
    tx: &Connection,
    workspace: WorkspaceId,
    header: &CsvRow,
    data: &[CsvRow],
    maps: &[ImportMap],
    columns: &[(usize, usize)],
) -> Result<(Vec<Stated>, Refusals), LedgerError> {
    let mut stated: Vec<Stated> = Vec::new();
    let mut index_of: BTreeMap<(String, String, String, String, String), usize> = BTreeMap::new();
    let mut refused = Refusals::default();
    let mut seen: BTreeMap<Vec<String>, u32> = BTreeMap::new();
    'rows: for row in data {
        if row.cells.len() != header.cells.len() {
            refused.push(row.number, || {
                format!(
                    "has {} cells; the header has {}",
                    row.cells.len(),
                    header.cells.len()
                )
            });
            continue;
        }
        let trimmed: Vec<String> = row.cells.iter().map(|c| c.trim().to_string()).collect();
        if let Some(first) = seen.get(&trimmed) {
            refused.push(row.number, || format!("repeats row {first}"));
            continue;
        }
        seen.insert(trimmed, row.number);
        // A cell that is not a name refuses its whole row: the row is not what it seems.
        let mut names: Vec<(Option<Named>, Option<Named>)> = Vec::with_capacity(maps.len());
        for (map, (from, to)) in maps.iter().zip(columns) {
            let mut ends = (None, None);
            for (end, column, kind) in [(0, *from, &map.from.kind), (1, *to, &map.to.kind)] {
                match named(row, column, kind) {
                    Ok(name) if end == 0 => ends.0 = name,
                    Ok(name) => ends.1 = name,
                    Err(reason) => {
                        refused.push(row.number, || {
                            format!("the cell `{}`: {reason}", header.cells[column].trim())
                        });
                        continue 'rows;
                    }
                }
            }
            names.push(ends);
        }
        for ((map, (from_column, to_column)), ends) in maps.iter().zip(columns).zip(names) {
            let (Some(from), Some(to)) = ends else {
                let empty = if row.cells[*from_column].trim().is_empty() {
                    *from_column
                } else {
                    *to_column
                };
                refused.push(row.number, || {
                    format!(
                        "{}: the cell `{}` is empty",
                        map.relation,
                        header.cells[empty].trim()
                    )
                });
                continue;
            };
            if same_entity(tx, workspace, &from, &to)? {
                refused.push(row.number, || {
                    format!("{}: both ends name the same entity", map.relation)
                });
                continue;
            }
            let key = (
                map.relation.clone(),
                from.kind.clone(),
                from.normalized.clone(),
                to.kind.clone(),
                to.normalized.clone(),
            );
            match index_of.get(&key) {
                Some(index) => {
                    if !stated[*index].rows.contains(&row.number) {
                        stated[*index].rows.push(row.number);
                    }
                }
                None => {
                    index_of.insert(key, stated.len());
                    stated.push(Stated {
                        relation: map.relation.clone(),
                        from,
                        to,
                        rows: vec![row.number],
                        outcome: Outcome::New,
                    });
                }
            }
        }
    }
    Ok((stated, refused))
}

/// Whether two names reach one entity: the same name of one kind, or two names of entities the
/// person merged.
fn same_entity(
    tx: &Connection,
    workspace: WorkspaceId,
    from: &Named,
    to: &Named,
) -> Result<bool, LedgerError> {
    if from.kind != to.kind {
        return Ok(false);
    }
    if from.normalized == to.normalized {
        return Ok(true);
    }
    let one = existing_entity(tx, workspace, &from.kind, &from.normalized)?;
    let other = existing_entity(tx, workspace, &to.kind, &to.normalized)?;
    match (one, other) {
        (Some(one), Some(other)) => Ok(resolve(tx, &one)? == resolve(tx, &other)?),
        _ => Ok(false),
    }
}

/// The rows a relation rests on from this version: the newest 10 rows that state it.
fn rows_of(source_id: &str, rows: &[u32]) -> Vec<KnowledgeSource> {
    let skip = rows
        .len()
        .saturating_sub(crate::knowledge::KNOWLEDGE_SOURCES_MAX);
    rows.iter()
        .skip(skip)
        .map(|row| KnowledgeSource {
            source_id: source_id.to_string(),
            at: At::Row(*row),
        })
        .collect()
}

/// What importing `stated` does with it, given the records.
fn outcome_of(
    tx: &Connection,
    workspace: WorkspaceId,
    source_id: &str,
    stated: &Stated,
) -> Result<Outcome, LedgerError> {
    let from = existing_entity(tx, workspace, &stated.from.kind, &stated.from.normalized)?;
    let to = existing_entity(tx, workspace, &stated.to.kind, &stated.to.normalized)?;
    let (Some(from), Some(to)) = (from, to) else {
        return Ok(Outcome::New);
    };
    if let Some(current) = current_source_version(tx, workspace, &stated.relation, &from, &to)? {
        // What the relation would rest on, the 10 kept as the import keeps them: when that is
        // what it rests on now, the import changes nothing (independent review of T8.5,
        // finding 3).
        let known = sources_of(tx, &current)?;
        let mut all = known.clone();
        for source in rows_of(source_id, &stated.rows) {
            if !all.contains(&source) {
                all.push(source);
            }
        }
        let kept = newest_sources(tx, all)?;
        return Ok(if same_sources(&kept, &known) {
            Outcome::Unchanged
        } else {
            Outcome::Restated
        });
    }
    let (from, to) = (resolve(tx, &from)?, resolve(tx, &to)?);
    if decided_source_version(tx, workspace, &stated.relation, &from, &to)?.is_some() {
        return Ok(Outcome::Decided);
    }
    Ok(Outcome::New)
}

/// A current SOURCE relation that rests on a row of an earlier version of the document.
struct Earlier {
    kind: String,
    from: String,
    to: String,
    from_kind: String,
    to_kind: String,
}

/// The relations an earlier version of the document stated, through the maps' kinds, that
/// these rows do not.
fn gone_of(
    tx: &Connection,
    workspace: WorkspaceId,
    document: &Document,
    maps: &[ImportMap],
    stated: &[Stated],
) -> Result<Vec<Earlier>, LedgerError> {
    let mut statement = tx.prepare(
        "SELECT DISTINCT r.id, r.kind, r.from_entity, r.to_entity, fe.kind, te.kind, r.created_at
         FROM entity_relations r
         JOIN entity_relation_sources s ON s.relation_version = r.id
         JOIN sources d ON d.id = s.source_id
         JOIN entities fe ON fe.id = r.from_entity
         JOIN entities te ON te.id = r.to_entity
         WHERE r.workspace_id = ?1 AND r.status = 'CURRENT' AND r.tier = 'SOURCE'
           AND s.source_row IS NOT NULL
           AND d.workspace_id = ?1 AND d.origin = ?2 AND d.version < ?3
         ORDER BY r.created_at, r.id",
    )?;
    let earlier: Vec<Earlier> = statement
        .query_map(
            params![workspace.to_string(), document.origin, document.version],
            |row| {
                Ok(Earlier {
                    kind: row.get(1)?,
                    from: row.get(2)?,
                    to: row.get(3)?,
                    from_kind: row.get(4)?,
                    to_kind: row.get(5)?,
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    let mut still: BTreeSet<(String, String, String)> = BTreeSet::new();
    for relation in stated {
        let from = existing_entity(
            tx,
            workspace,
            &relation.from.kind,
            &relation.from.normalized,
        )?;
        let to = existing_entity(tx, workspace, &relation.to.kind, &relation.to.normalized)?;
        if let (Some(from), Some(to)) = (from, to) {
            still.insert((relation.relation.clone(), from, to));
        }
    }
    Ok(earlier
        .into_iter()
        .filter(|relation| {
            maps.iter().any(|map| {
                map.relation == relation.kind
                    && map.from.kind == relation.from_kind
                    && map.to.kind == relation.to_kind
            })
        })
        .filter(|relation| {
            !still.contains(&(
                relation.kind.clone(),
                relation.from.clone(),
                relation.to.clone(),
            ))
        })
        .collect())
}

/// The plan for `request`, from the records as they are now. `apply` is whether the import is
/// to be made, which needs a map.
fn plan_of(tx: &Connection, request: &ImportRequest, apply: bool) -> Result<Planned, LedgerError> {
    if apply && request.maps.is_empty() {
        return Err(invalid("an import maps at least one relation"));
    }
    let workspace = request.workspace;
    let document = document_of(tx, request)?;
    let limits = CsvLimits {
        data_rows: IMPORT_ROWS_MAX,
        cells: IMPORT_COLUMNS_MAX,
    };
    let rows = csv_rows(&request.content, limits).map_err(|reason| {
        invalid(format!(
            "{} cannot be imported: {reason}",
            file_name(&document.origin)
        ))
    })?;
    let Some((header, data)) = rows.split_first() else {
        return Err(invalid("the document has no header row"));
    };
    check_header(header)?;
    let columns = check_maps(tx, workspace, header, &request.maps)?;
    let (mut stated, refused) = read_rows(tx, workspace, header, data, &request.maps, &columns)?;
    let mut new_entities: BTreeSet<(String, String)> = BTreeSet::new();
    for relation in &mut stated {
        relation.outcome = outcome_of(tx, workspace, &request.source_id, relation)?;
        for end in [&relation.from, &relation.to] {
            if existing_entity(tx, workspace, &end.kind, &end.normalized)?.is_none() {
                new_entities.insert((end.kind.clone(), end.normalized.clone()));
            }
        }
    }
    let count = |outcome: Outcome| {
        let n = stated.iter().filter(|r| r.outcome == outcome).count();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    // A change is a relation gone and a new one of the same kind from the same entity.
    let gone = gone_of(tx, workspace, &document, &request.maps, &stated)?;
    let mut new: Vec<&Stated> = stated
        .iter()
        .filter(|r| r.outcome == Outcome::New)
        .collect();
    let mut changed = Vec::new();
    let mut gone_lines = Vec::new();
    for earlier in &gone {
        let from_now = resolve(tx, &earlier.from)?;
        let mut paired = None;
        for (index, relation) in new.iter().enumerate() {
            if relation.relation != earlier.kind
                || relation.from.kind != earlier.from_kind
                || relation.to.kind != earlier.to_kind
            {
                continue;
            }
            let from = existing_entity(
                tx,
                workspace,
                &relation.from.kind,
                &relation.from.normalized,
            )?;
            if let Some(from) = from
                && resolve(tx, &from)? == from_now
            {
                paired = Some(index);
                break;
            }
        }
        match paired {
            Some(index) => {
                let relation = new.remove(index);
                changed.push(ChangedLine {
                    kind: earlier.kind.clone(),
                    from: relation.from.name.clone(),
                    was: first_name(tx, &earlier.to)?,
                    now: relation.to.name.clone(),
                });
            }
            None => gone_lines.push(ImportLine {
                kind: earlier.kind.clone(),
                from: first_name(tx, &earlier.from)?,
                to: first_name(tx, &earlier.to)?,
            }),
        }
    }
    let added: Vec<ImportLine> = new
        .iter()
        .map(|relation| ImportLine {
            kind: relation.relation.clone(),
            from: relation.from.name.clone(),
            to: relation.to.name.clone(),
        })
        .collect();
    let total = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let shown = ImportPlan {
        source_id: request.source_id.clone(),
        origin: document.origin.clone(),
        version: document.version,
        data_class: document.class,
        tainted: document.tainted,
        header: header.cells.clone(),
        rows: total(data.len()),
        first_rows: data.iter().take(IMPORT_FIRST_ROWS).map(shown_row).collect(),
        entities_new: total(new_entities.len()),
        relations_new: count(Outcome::New),
        relations_restated: count(Outcome::Restated),
        relations_unchanged: count(Outcome::Unchanged),
        relations_decided: count(Outcome::Decided),
        refused_count: total(refused.count),
        refused: refused.shown,
        added_count: total(added.len()),
        added: added.into_iter().take(IMPORT_SHOWN_MAX).collect(),
        changed_count: total(changed.len()),
        changed: changed.into_iter().take(IMPORT_SHOWN_MAX).collect(),
        gone_count: total(gone_lines.len()),
        gone: gone_lines.into_iter().take(IMPORT_SHOWN_MAX).collect(),
    };
    Ok(Planned { shown, stated })
}

/// A row as a plan shows it: each cell cut at [`IMPORT_SHOWN_CELL_CHARS`], so that a long cell
/// cannot make the answer too large to send (independent review of T8.5, finding 4).
fn shown_row(row: &CsvRow) -> CsvRow {
    let cells = row
        .cells
        .iter()
        .map(|cell| {
            if cell.chars().count() <= IMPORT_SHOWN_CELL_CHARS {
                cell.clone()
            } else {
                let mut cut: String = cell.chars().take(IMPORT_SHOWN_CELL_CHARS).collect();
                cut.push('\u{2026}');
                cut
            }
        })
        .collect();
    CsvRow {
        number: row.number,
        cells,
    }
}

/// What an import of `request` would make, refuse and no longer state, from the records as they
/// are now. Writes nothing. With no map, it shows the document's header and first rows to map.
pub fn preview_import(
    connection: &Connection,
    request: &ImportRequest,
) -> Result<ImportPlan, LedgerError> {
    Ok(plan_of(connection, request, false)?.shown)
}

/// Imports `request` as the person `by` confirmed it (ADR-035, 3): in one transaction, the plan
/// [`preview_import`] shows for the records as they are, applied. Each row's names, then each
/// relation with every row that states it; one `knowledge.imported` event for the whole when it
/// made anything.
pub fn import_rows<I>(
    database: &Database,
    request: ImportRequest,
    by: String,
    mut ids: I,
    now: Timestamp,
) -> Result<ImportPlan, LedgerError>
where
    I: IdSource + Send + 'static,
{
    if by.trim().is_empty() {
        return Err(invalid("an import names who confirmed it"));
    }
    database.writer().transact(move |tx| {
        let planned = plan_of(tx, &request, true)?;
        let made = apply(tx, &request, &planned.stated, &by, &mut ids, now)?;
        // Invariant (independent review of T9.8, finding 2): the saved maps change only with an
        // event in this transaction: `knowledge.imported`, which names them, or, when the import
        // made nothing new, `knowledge.import_maps_saved`. The same import again writes nothing.
        let maps_saved = save_maps(tx, &request, &planned.shown.origin, &by, now)?;
        if made {
            let shown = &planned.shown;
            let payload = json!({
                "source_id": shown.source_id,
                "origin": shown.origin,
                "version": shown.version,
                "data_class": shown.data_class.as_str(),
                "maps": request.maps,
                "by": by,
                "entities_new": shown.entities_new,
                "relations_new": shown.relations_new,
                "relations_restated": shown.relations_restated,
                "relations_unchanged": shown.relations_unchanged,
                "relations_decided": shown.relations_decided,
                "refused": shown.refused_count,
                "added": shown.added_count,
                "changed": shown.changed_count,
                "gone": shown.gone_count,
            });
            append_with_payload(
                tx,
                EventId::new(&mut ids),
                StreamId::Workspace(request.workspace),
                "knowledge.imported",
                &payload,
                now,
            )?;
        } else if maps_saved {
            let shown = &planned.shown;
            append_with_payload(
                tx,
                EventId::new(&mut ids),
                StreamId::Workspace(request.workspace),
                "knowledge.import_maps_saved",
                &json!({
                    "source_id": shown.source_id,
                    "origin": shown.origin,
                    "version": shown.version,
                    "maps": request.maps,
                    "by": by,
                }),
                now,
            )?;
        }
        Ok(planned.shown)
    })
}

/// Keeps `request`'s maps as the last the person confirmed for document `origin` (M9 T9.8),
/// in the import's transaction: one row per document, replaced by an import of other maps or
/// another version. Answers whether it wrote: the same maps of the same version write nothing,
/// not even who saved them or when.
fn save_maps(
    tx: &Transaction<'_>,
    request: &ImportRequest,
    origin: &str,
    by: &str,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let maps = serde_json::to_string(&request.maps)
        .map_err(|error| invalid(format!("an import's maps: {error}")))?;
    let saved: Option<(String, String)> = tx
        .query_row(
            "SELECT maps_json, source_id FROM import_maps WHERE workspace_id = ?1 AND origin = ?2",
            params![request.workspace.to_string(), origin],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if saved.is_some_and(|(json, source)| json == maps && source == request.source_id) {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO import_maps (workspace_id, origin, maps_json, source_id, saved_by, saved_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (workspace_id, origin) DO UPDATE SET
             maps_json = excluded.maps_json, source_id = excluded.source_id,
             saved_by = excluded.saved_by, saved_at = excluded.saved_at",
        params![
            request.workspace.to_string(),
            origin,
            maps,
            request.source_id,
            by,
            now.unix_millis()
        ],
    )?;
    Ok(true)
}

/// A document with a newer version than the one the person last imported (M9 T9.8): the newest
/// version, which waits to be previewed with the maps of that import, and confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportWaiting {
    /// As recorded: `file:<path>` or `sync:<source>/<path>`.
    pub origin: String,
    /// The newest version.
    pub source_id: String,
    pub version: u32,
    pub data_class: DataClass,
    /// Content Delego cannot vouch for: added through the inbox, or synced.
    pub tainted: bool,
    /// The version last imported, and the maps it was imported with.
    pub imported_source_id: String,
    pub imported_version: u32,
    pub maps: Vec<ImportMap>,
}

/// The documents of `workspace` whose newest version is newer than the one the person last
/// imported, oldest change first, at most `limit` (and whether there are more): those a reader
/// of `ceiling` may see, never SECRET, and none removed from its source now.
pub fn imports_waiting(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<(Vec<ImportWaiting>, bool), LedgerError> {
    let mut statement = connection.prepare(
        "SELECT m.origin, m.maps_json, m.source_id, imported.version,
                newest.id, newest.version, newest.data_class, newest.taint
         FROM import_maps m
         JOIN sources imported ON imported.id = m.source_id
         JOIN sources newest ON newest.workspace_id = m.workspace_id AND newest.origin = m.origin
         WHERE m.workspace_id = ?1
           AND newest.version = (SELECT MAX(t.version) FROM sources t
                                 WHERE t.workspace_id = m.workspace_id AND t.origin = m.origin)
           AND newest.version > imported.version
           AND NOT EXISTS (SELECT 1 FROM document_removals r
                           WHERE r.workspace_id = m.workspace_id AND r.origin = m.origin
                             AND r.returned_at IS NULL)
         ORDER BY newest.fetched_at, newest.id",
    )?;
    let rows = statement.query_map(params![workspace.to_string()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, i64>(7)?,
        ))
    })?;
    let mut waiting = Vec::new();
    let mut more = false;
    for row in rows {
        let (origin, maps, imported, imported_version, newest, version, class, taint) = row?;
        let corrupt = |what: &str| invalid(format!("stored import maps: {what}"));
        let data_class = DataClass::parse(&class).ok_or_else(|| corrupt("data class"))?;
        // Invariant: a reader sees only what its class allows, and SECRET never.
        if data_class == DataClass::Secret || data_class > ceiling {
            continue;
        }
        if waiting.len() == limit {
            more = true;
            break;
        }
        waiting.push(ImportWaiting {
            origin,
            source_id: newest,
            version: u32::try_from(version).map_err(|_| corrupt("version"))?,
            data_class,
            tainted: taint == 1,
            imported_source_id: imported,
            imported_version: u32::try_from(imported_version).map_err(|_| corrupt("version"))?,
            maps: serde_json::from_str(&maps).map_err(|_| corrupt("maps"))?,
        });
    }
    Ok((waiting, more))
}

/// States each relation's names, row by row, then the relation on all its rows. Answers whether
/// anything new was recorded.
fn apply<I: IdSource>(
    tx: &Transaction<'_>,
    request: &ImportRequest,
    stated: &[Stated],
    by: &str,
    ids: &mut I,
    now: Timestamp,
) -> Result<bool, LedgerError> {
    let mut made = false;
    for relation in stated {
        let mut ends = (String::new(), String::new());
        for row in &relation.rows {
            for (end, named) in [(0, &relation.from), (1, &relation.to)] {
                let statement = EntityStatement {
                    workspace: request.workspace,
                    entity: EntityId::new(ids),
                    name_id: EntityNameId::new(ids),
                    kind: named.kind.clone(),
                    name: named.name.clone(),
                    statement: Statement::Imported {
                        by: by.to_string(),
                        sources: vec![KnowledgeSource {
                            source_id: request.source_id.clone(),
                            at: At::Row(*row),
                        }],
                    },
                };
                let entity = state_entity_in(
                    tx,
                    &statement,
                    &mut ReturnedPassages::default(),
                    EventId::new(ids),
                    now,
                )?;
                made |= entity.name_added;
                if end == 0 {
                    ends.0 = entity.entity_id;
                } else {
                    ends.1 = entity.entity_id;
                }
            }
        }
        let statement = RelationStatement {
            workspace: request.workspace,
            id: EntityRelationId::new(ids),
            kind: relation.relation.clone(),
            from: ends.0,
            to: ends.1,
            statement: Statement::Imported {
                by: by.to_string(),
                sources: rows_of(&request.source_id, &relation.rows),
            },
            key: None,
        };
        state_relation_in(
            tx,
            &statement,
            &mut ReturnedPassages::default(),
            EventId::new(ids),
            now,
        )?;
        made |= matches!(relation.outcome, Outcome::New | Outcome::Restated);
    }
    Ok(made)
}
