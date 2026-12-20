//! Reading the entity layer's records (M8 T8.4; ADR-035, 5, 9 and 10).
//!
//! Invariants protected here:
//! - Only one workspace's records are read: every query names it, and an id of another
//!   workspace reads as nothing, so its existence is not revealed.
//! - A reader sees only what its data class allows, never SECRET: a relation version at most the
//!   ceiling whose two ends it may see, and an entity only through its names' statements at most
//!   the ceiling, with only those statements shown.
//! - An entity merged into another is read as the kept one, with the names and relations of both,
//!   until the merge is undone.
//! - "Needs a look" is derived when read, never stored: a current version one of whose documents
//!   has a newer version than it rests on, added after it was last decided (for a proposal, any
//!   newer version), or is removed, with a removal no decision of the person on it covers
//!   (ADR-036, 8).

use crate::events::LedgerError;
use crate::knowledge::{At, KnowledgeSource, RelationStatus, SchemaRecord, Tier, invalid};
use crate::knowledge_schema::parse_knowledge_schema;
use crate::synced_files::{DocumentRemoved, RestingOn, removals_to_see};
use delego_domain::{DataClass, Timestamp, WorkspaceId};
use delego_storage::rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use std::collections::BTreeMap;

/// One statement of a name, as a reader may see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameStatementRecord {
    pub id: String,
    /// The entity the statement was recorded on (another one's, merged into this).
    pub entity_id: String,
    pub tier: Tier,
    pub data_class: DataClass,
    pub source: KnowledgeSource,
    pub proposed_by_run: Option<String>,
    pub tainted: bool,
    pub created_at: Timestamp,
}

/// A name of an entity: its text, its class (the lowest of its statements a reader may see) and
/// those statements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameRecord {
    pub name: String,
    pub data_class: DataClass,
    pub statements: Vec<NameStatementRecord>,
}

/// An entity as a reader may see it: the kept one, with the names of every entity merged into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityRecord {
    pub id: String,
    pub kind: String,
    pub names: Vec<NameRecord>,
    /// The entities read as this one, merged into it.
    pub merged: Vec<String>,
    pub schema_digest: String,
    pub created_at: Timestamp,
}

/// How strongly a statement says how an entity's name is written, the strongest least: a table
/// the person imported, then the person's confirmation, then the proposals in the order they
/// were made. Written forms of one entity's name differ only in case, spacing or composition
/// (ADR-035, 3), so they tell nothing more about it, but "it" is a word where "IT" is a name.
/// Invariant: a proposal, which a hostile document may cause, never adds a written form to a
/// name already known (M9 T9.1).
fn name_strength(tier: Tier, created_at: i64, id: &str) -> (u8, i64, &str) {
    match tier {
        Tier::Source => (0, 0, ""),
        Tier::Confirmed => (1, 0, ""),
        Tier::Inferred => (2, created_at, id),
    }
}

impl NameStatementRecord {
    fn strength(&self) -> (u8, i64, &str) {
        name_strength(self.tier, self.created_at.unix_millis(), &self.id)
    }
}

impl EntityRecord {
    /// The names as the strongest statement this reader may see writes them, for each entity
    /// read as this one: what a run is told, and what its answer is checked against
    /// ([`knowledge_names`]).
    pub fn spellings(&self) -> Vec<&str> {
        let mut strongest = BTreeMap::new();
        for statement in self.names.iter().flat_map(|name| &name.statements) {
            let strength = statement.strength();
            let least = strongest
                .entry(statement.entity_id.as_str())
                .or_insert(strength);
            *least = strength.min(*least);
        }
        self.names
            .iter()
            .filter(|name| {
                name.statements.iter().any(|statement| {
                    strongest[statement.entity_id.as_str()] == statement.strength()
                })
            })
            .map(|name| name.name.as_str())
            .collect()
    }
}

/// One version of a relation, its ends read as the entities they are now (after merges).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityRelationRecord {
    pub id: String,
    pub relation_id: String,
    pub version: u32,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub tier: Tier,
    pub status: RelationStatus,
    pub data_class: DataClass,
    pub sources: Vec<KnowledgeSource>,
    pub proposed_by_run: Option<String>,
    pub tainted: bool,
    /// A correction: the words are the person's.
    pub by_person: bool,
    pub decided_by: Option<String>,
    pub decided_at: Option<Timestamp>,
    pub supersedes: Option<String>,
    pub schema_digest: String,
    pub created_at: Timestamp,
    /// A current version whose document changed since it was last decided (ADR-035, 10), or is
    /// removed (ADR-036, 8).
    pub needs_look: bool,
    /// For each document it needs a look for, that document's newest version (a source id),
    /// by the document's origin (M8 T8.7). Empty when it needs none.
    pub newer_versions: Vec<String>,
    /// Each removed document it needs a look for, by the document's origin (M9 T9.5). A document
    /// is here or in `newer_versions`, never in both.
    pub removals: Vec<DocumentRemoved>,
}

fn corrupt(what: &str) -> LedgerError {
    invalid(format!("stored knowledge record: {what}"))
}

/// The classes a reader of `ceiling` may see: never SECRET.
pub(crate) fn visible_classes(ceiling: DataClass) -> Vec<&'static str> {
    [
        DataClass::Public,
        DataClass::Internal,
        DataClass::Confidential,
    ]
    .into_iter()
    .filter(|class| *class <= ceiling)
    .map(DataClass::as_str)
    .collect()
}

/// The entity `id` is read as: followed through the merges not undone, however many. A merge
/// never makes a cycle (`merge_entities` merges neither an entity already merged nor into one),
/// so only damaged records could; a cycle is reported, never followed forever (independent
/// review of T8.4, finding 1: no fixed depth, as a long chain of the person's merges is valid).
pub(crate) fn resolve(connection: &Connection, id: &str) -> Result<String, LedgerError> {
    let mut current = id.to_string();
    let mut seen = std::collections::BTreeSet::new();
    // Prepared once per connection: a chain of impact resolves thousands of ends (T8.8).
    let mut statement = connection
        .prepare_cached("SELECT kept FROM entity_merges WHERE merged = ?1 AND undone_at IS NULL")?;
    loop {
        if !seen.insert(current.clone()) {
            return Err(corrupt("a cycle of merges"));
        }
        let kept: Option<String> = statement
            .query_row(params![current], |row| row.get(0))
            .optional()?;
        match kept {
            Some(kept) => current = kept,
            None => return Ok(current),
        }
    }
}

/// The entities read as `id`: itself and every entity merged into it, at any depth.
pub(crate) fn members(connection: &Connection, id: &str) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare_cached(
        "WITH RECURSIVE members(id) AS (
           SELECT ?1 UNION SELECT m.merged FROM entity_merges m
           JOIN members ON m.kept = members.id WHERE m.undone_at IS NULL)
         SELECT id FROM members",
    )?;
    let ids = statement
        .query_map(params![id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(ids)
}

fn source_of(source_id: String, row: Option<i64>, passage: Option<i64>) -> Option<KnowledgeSource> {
    let at = match (row, passage) {
        (Some(row), None) => At::Row(u32::try_from(row).ok()?),
        (None, Some(passage)) => At::Passage(u32::try_from(passage).ok()?),
        _ => return None,
    };
    Some(KnowledgeSource { source_id, at })
}

/// The sources relation version `version` rests on, in the order they were recorded.
pub(crate) fn relation_sources(
    connection: &Connection,
    version: &str,
) -> Result<Vec<KnowledgeSource>, LedgerError> {
    let mut statement = connection.prepare_cached(
        "SELECT source_id, source_row, passage FROM entity_relation_sources
         WHERE relation_version = ?1 ORDER BY rowid",
    )?;
    let rows = statement
        .query_map(params![version], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<Vec<(String, Option<i64>, Option<i64>)>, _>>()?;
    rows.into_iter()
        .map(|(source_id, row, passage)| {
            source_of(source_id, row, passage).ok_or_else(|| corrupt("a source"))
        })
        .collect()
}

/// Which newer versions of a document a reader is told a relation needs a look for: each version
/// of a document has its own class (independent review of T8.8, finding 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VersionsShown {
    /// The person's own pages and decisions: every version, as Core shows them in the window.
    Every,
    /// A run of this class: only versions it may read, at most CONFIDENTIAL, never SECRET.
    Within(DataClass),
}

impl VersionsShown {
    /// The highest class rank a version shown may have, as `stale_documents` ranks them:
    /// PUBLIC 0, INTERNAL 1, CONFIDENTIAL 2, any other 3.
    fn rank(self) -> i64 {
        match self {
            VersionsShown::Every => 3,
            VersionsShown::Within(ceiling) => match ceiling.min(DataClass::Confidential) {
                DataClass::Public => 0,
                DataClass::Internal => 1,
                DataClass::Confidential | DataClass::Secret => 2,
            },
        }
    }
}

/// Who decided a relation version, and so since when a newer version of its documents counts.
#[derive(Clone, Copy, Debug)]
enum Decided {
    /// Nobody yet: an INFERRED version.
    Proposal,
    /// A SOURCE version, by imports alone, each of a document's latest version: each document's
    /// own time counts.
    ByImports,
    /// The person, then, on every document it rests on.
    ByThePerson(i64),
}

/// The documents relation version `version` (of relation `relation_id`) needs a look for
/// (ADR-035, 10), each as its newest version's source id, in the order of their origins: a
/// document it rests on got a newer version, added after the relation was last decided for that
/// document, than the newest version of it the relation rests on. Each document counts on its
/// own (independent review of T8.4, finding 5), and so does its time (independent review of
/// T8.5, finding 1): the time a document's rows were decided is when the relation first rested
/// on that version of it or `person_since` (the person's own decision on the relation),
/// whichever is later. The person's look at the relation for that document (M8 T8.7) clears
/// the versions up to the newest one it was shown, compared by version, not by time, so a clock
/// that went back hides no later version (independent review of T8.7, finding 1). An import of
/// another document states the relation again but decides nothing about this one, so it clears
/// no look this one owes. Only versions `shown` names count, so a run is never told of a version
/// above its class (independent review of T8.8, finding 2).
///
/// For a proposal (`decided` is [`Decided::Proposal`]) any newer version counts, whenever it was
/// added (Silviu, 20 Dec 2026): a run may propose on a version replaced while it worked, and
/// nobody has decided anything yet. A document removed now counts by its removal alone
/// (ADR-036, 8); a newer version nobody saw counts again when the file is there again.
fn stale_documents(
    connection: &Connection,
    version: &str,
    relation_id: &str,
    decided: Decided,
    shown: VersionsShown,
) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare_cached(
        "SELECT used.origin, (
           SELECT newest.id FROM sources newest
           WHERE newest.workspace_id = used.workspace_id AND newest.origin = used.origin
             AND (CASE newest.data_class WHEN 'PUBLIC' THEN 0 WHEN 'INTERNAL' THEN 1
                    WHEN 'CONFIDENTIAL' THEN 2 ELSE 3 END) <= ?4
           ORDER BY newest.version DESC LIMIT 1)
         FROM entity_relation_sources rs JOIN sources used ON used.id = rs.source_id
         WHERE rs.relation_version = ?1
           -- `used` is the newest version of its document that this version rests on.
           AND NOT EXISTS (
             SELECT 1 FROM entity_relation_sources rs2 JOIN sources other
               ON other.id = rs2.source_id
             WHERE rs2.relation_version = ?1
               AND other.workspace_id = used.workspace_id AND other.origin = used.origin
               AND other.version > used.version)
           -- A newer version of that document, added after it was decided, and newer than the
           -- newest version of it the person was shown when they last looked.
           AND EXISTS (
             SELECT 1 FROM sources later
             WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
               AND later.version > used.version
               AND (CASE later.data_class WHEN 'PUBLIC' THEN 0 WHEN 'INTERNAL' THEN 1
                      WHEN 'CONFIDENTIAL' THEN 2 ELSE 3 END) <= ?4
               AND (?5 OR later.fetched_at > MAX(?3, (
                 SELECT MIN(first.created_at) FROM entity_relations first
                 JOIN entity_relation_sources rs3 ON rs3.relation_version = first.id
                 WHERE first.relation_id = ?2 AND rs3.source_id = used.id)))
               AND later.version > COALESCE((
                 SELECT MAX(seen.version) FROM entity_relation_looks look
                 JOIN sources seen ON seen.id = look.source_id
                 WHERE look.relation_id = ?2 AND look.workspace_id = used.workspace_id
                   AND look.origin = used.origin), 0))
           -- A removed document counts by its removal (`removals_to_see`).
           AND NOT EXISTS (
             SELECT 1 FROM document_removals gone
             WHERE gone.workspace_id = used.workspace_id AND gone.origin = used.origin
               AND gone.returned_at IS NULL)
         GROUP BY used.origin
         ORDER BY used.origin",
    )?;
    let (person_since, any_time) = match decided {
        Decided::Proposal => (i64::MIN, true),
        Decided::ByImports => (i64::MIN, false),
        Decided::ByThePerson(when) => (when, false),
    };
    let newest = statement
        .query_map(
            params![version, relation_id, person_since, shown.rank(), any_time],
            |row| row.get::<_, String>(1),
        )?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(newest)
}

/// A relation version as stored: named fields, so no two columns can be swapped silently.
struct StoredRelation {
    id: String,
    relation_id: String,
    version: i64,
    kind: String,
    from: String,
    to: String,
    tier: String,
    status: String,
    class: String,
    workspace: String,
    run: Option<String>,
    tainted: i64,
    by_person: i64,
    decided_by: Option<String>,
    decided_at: Option<i64>,
    supersedes: Option<String>,
    created_at: i64,
    schema_digest: String,
}

/// Relation version `id` and its workspace, if it exists, with every newer version of its
/// documents. Reads no class: the callers filter.
pub(crate) fn read_relation(
    connection: &Connection,
    id: &str,
) -> Result<Option<(EntityRelationRecord, String)>, LedgerError> {
    read_relation_shown(connection, id, VersionsShown::Every)
}

/// Relation version `id` and its workspace, if it exists, with the newer versions of its
/// documents `shown` names. Reads no other class: the callers filter.
pub(crate) fn read_relation_shown(
    connection: &Connection,
    id: &str,
    shown: VersionsShown,
) -> Result<Option<(EntityRelationRecord, String)>, LedgerError> {
    let stored = connection
        .query_row(
            "SELECT id, relation_id, version, kind, from_entity, to_entity, tier, status,
                    data_class, workspace_id, proposed_by_run, tainted, by_person, decided_by,
                    decided_at, supersedes, created_at, schema_digest
             FROM entity_relations WHERE id = ?1",
            params![id],
            |row| {
                Ok(StoredRelation {
                    id: row.get(0)?,
                    relation_id: row.get(1)?,
                    version: row.get(2)?,
                    kind: row.get(3)?,
                    from: row.get(4)?,
                    to: row.get(5)?,
                    tier: row.get(6)?,
                    status: row.get(7)?,
                    class: row.get(8)?,
                    workspace: row.get(9)?,
                    run: row.get(10)?,
                    tainted: row.get(11)?,
                    by_person: row.get(12)?,
                    decided_by: row.get(13)?,
                    decided_at: row.get(14)?,
                    supersedes: row.get(15)?,
                    created_at: row.get(16)?,
                    schema_digest: row.get(17)?,
                })
            },
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    let status = RelationStatus::parse(&stored.status).ok_or_else(|| corrupt("status"))?;
    let tier = Tier::parse(&stored.tier).ok_or_else(|| corrupt("tier"))?;
    let decided = match tier {
        Tier::Source => Decided::ByImports,
        Tier::Inferred => Decided::Proposal,
        Tier::Confirmed => Decided::ByThePerson(stored.decided_at.unwrap_or(stored.created_at)),
    };
    let sources = relation_sources(connection, &stored.id)?;
    let (newer_versions, removals) = if status == RelationStatus::Current {
        let relation = RestingOn::Relation(&stored.relation_id);
        let versions = sources.iter().map(|source| source.source_id.as_str());
        (
            stale_documents(connection, &stored.id, &stored.relation_id, decided, shown)?,
            removals_to_see(connection, relation, versions)?,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let record = EntityRelationRecord {
        sources,
        from: resolve(connection, &stored.from)?,
        to: resolve(connection, &stored.to)?,
        version: u32::try_from(stored.version).map_err(|_| corrupt("version"))?,
        tier,
        status,
        data_class: DataClass::parse(&stored.class).ok_or_else(|| corrupt("data class"))?,
        tainted: stored.tainted == 1,
        by_person: stored.by_person == 1,
        decided_at: stored.decided_at.map(Timestamp::from_unix_millis),
        created_at: Timestamp::from_unix_millis(stored.created_at),
        needs_look: !newer_versions.is_empty() || !removals.is_empty(),
        newer_versions,
        removals,
        id: stored.id,
        relation_id: stored.relation_id,
        kind: stored.kind,
        proposed_by_run: stored.run,
        decided_by: stored.decided_by,
        supersedes: stored.supersedes,
        schema_digest: stored.schema_digest,
    };
    Ok(Some((record, stored.workspace)))
}

/// The statements of the names of the entities read as `id`, at most `ceiling`.
fn name_statements(
    connection: &Connection,
    id: &str,
    ceiling: DataClass,
) -> Result<Vec<(String, NameStatementRecord)>, LedgerError> {
    let classes = visible_classes(ceiling);
    let mut found = Vec::new();
    for member in members(connection, id)? {
        let mut statement = connection.prepare_cached(
            "SELECT id, entity_id, name, tier, data_class, source_id, source_row, passage,
                    proposed_by_run, tainted, created_at
             FROM entity_names WHERE entity_id = ?1 ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map(params![member], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, i64>(10)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (name_id, entity_id, name, tier, class, source_id, row, passage, run, tainted, at) in
            rows
        {
            if !classes.contains(&class.as_str()) {
                continue;
            }
            found.push((
                name,
                NameStatementRecord {
                    id: name_id,
                    entity_id,
                    tier: Tier::parse(&tier).ok_or_else(|| corrupt("tier"))?,
                    data_class: DataClass::parse(&class).ok_or_else(|| corrupt("data class"))?,
                    source: source_of(source_id, row, passage)
                        .ok_or_else(|| corrupt("a name's source"))?,
                    proposed_by_run: run,
                    tainted: tainted == 1,
                    created_at: Timestamp::from_unix_millis(at),
                },
            ));
        }
    }
    Ok(found)
}

/// Entity `id` (already resolved, of the workspace) as a reader of `ceiling` sees it, or `None`
/// when none of its names is visible.
pub(crate) fn entity_record(
    connection: &Connection,
    id: &str,
    ceiling: DataClass,
) -> Result<Option<EntityRecord>, LedgerError> {
    let statements = name_statements(connection, id, ceiling)?;
    if statements.is_empty() {
        return Ok(None);
    }
    let mut names: Vec<NameRecord> = Vec::new();
    for (name, statement) in statements {
        match names.iter_mut().find(|known| known.name == name) {
            Some(known) => {
                known.data_class = known.data_class.min(statement.data_class);
                known.statements.push(statement);
            }
            None => names.push(NameRecord {
                name,
                data_class: statement.data_class,
                statements: vec![statement],
            }),
        }
    }
    names.sort_by(|a, b| a.name.cmp(&b.name));
    let (kind, schema_digest, created_at): (String, String, i64) = connection.query_row(
        "SELECT kind, schema_digest, created_at FROM entities WHERE id = ?1",
        params![id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let mut merged: Vec<String> = members(connection, id)?
        .into_iter()
        .filter(|member| member != id)
        .collect();
    merged.sort();
    Ok(Some(EntityRecord {
        id: id.to_string(),
        kind,
        names,
        merged,
        schema_digest,
        created_at: Timestamp::from_unix_millis(created_at),
    }))
}

/// Whether entity `id` belongs to `workspace`.
pub(crate) fn of_workspace(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<bool, LedgerError> {
    let owner: Option<String> = connection
        .query_row(
            "SELECT workspace_id FROM entities WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(owner.as_deref() == Some(workspace.to_string().as_str()))
}

/// Whether entity `id` itself, not the entities merged into it, has a name a reader of `ceiling`
/// may see: a run names an entity only by a name it may see (M8 T8.6).
pub(crate) fn names_visible(
    connection: &Connection,
    id: &str,
    ceiling: DataClass,
) -> Result<bool, LedgerError> {
    let classes = visible_classes(ceiling);
    let mut statement =
        connection.prepare_cached("SELECT data_class FROM entity_names WHERE entity_id = ?1")?;
    let stored = statement
        .query_map(params![id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(stored.iter().any(|class| classes.contains(&class.as_str())))
}

/// Whether a reader of `ceiling` may see entity `id` (resolved): one of its names' statements,
/// or one of the entities' merged into it, is at most the ceiling.
pub(crate) fn entity_visible(
    connection: &Connection,
    id: &str,
    ceiling: DataClass,
) -> Result<bool, LedgerError> {
    Ok(!name_statements(connection, id, ceiling)?.is_empty())
}

/// A name a reader may see, with the entity that holds it and the one it is read as, after
/// merges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityNameRead {
    pub entity: String,
    pub read_as: String,
    pub name: String,
}

/// Every name of `workspace`'s entities that a reader of `ceiling` is told
/// ([`EntityRecord::spellings`]), each once for the entity that holds it: the names an impact
/// answer's summary is checked against (M9 T9.1).
pub fn knowledge_names(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
) -> Result<Vec<EntityNameRead>, LedgerError> {
    let classes = visible_classes(ceiling);
    let mut statement = connection.prepare_cached(
        "SELECT n.entity_id, n.name, n.tier, n.data_class, n.created_at, n.id
         FROM entity_names n JOIN entities e ON e.id = n.entity_id
         WHERE e.workspace_id = ?1 ORDER BY n.entity_id, n.name",
    )?;
    let rows = statement
        .query_map(params![workspace.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Each entity's written forms at their strongest, among the statements the reader may see.
    let mut entities: BTreeMap<&str, BTreeMap<&str, _>> = BTreeMap::new();
    for (entity, name, tier, class, created_at, id) in &rows {
        if !classes.contains(&class.as_str()) {
            continue;
        }
        let tier = Tier::parse(tier).ok_or_else(|| corrupt("tier"))?;
        let strength = name_strength(tier, *created_at, id);
        let forms = entities.entry(entity).or_default();
        let least = forms.entry(name).or_insert(strength);
        *least = strength.min(*least);
    }
    let mut names = Vec::new();
    for (entity, forms) in entities {
        let read_as = resolve(connection, entity)?;
        let strongest = forms.values().min().copied();
        for (name, strength) in forms {
            if Some(strength) == strongest {
                names.push(EntityNameRead {
                    entity: entity.to_string(),
                    read_as: read_as.clone(),
                    name: name.to_string(),
                });
            }
        }
    }
    Ok(names)
}

/// Every entity of `workspace` a reader of `ceiling` may see, each once, as the kept one of its
/// merges: by kind, then by its first name.
pub fn knowledge_entities(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
) -> Result<Vec<EntityRecord>, LedgerError> {
    let ids: Vec<String> = {
        let mut statement = connection.prepare(
            "SELECT e.id FROM entities e WHERE e.workspace_id = ?1
               AND NOT EXISTS (SELECT 1 FROM entity_merges m
                               WHERE m.merged = e.id AND m.undone_at IS NULL)
             ORDER BY e.kind, e.normalized_name",
        )?;
        statement
            .query_map(params![workspace.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    let mut entities = Vec::new();
    for id in ids {
        entities.extend(entity_record(connection, &id, ceiling)?);
    }
    Ok(entities)
}

/// Entity `id` of `workspace` as a reader of `ceiling` sees it: the kept one if it was merged.
/// `None` for another workspace's entity or one the reader may not see.
pub fn knowledge_entity(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    ceiling: DataClass,
) -> Result<Option<EntityRecord>, LedgerError> {
    if !of_workspace(connection, workspace, id)? {
        return Ok(None);
    }
    let resolved = resolve(connection, id)?;
    entity_record(connection, &resolved, ceiling)
}

/// Whether a reader of `ceiling` in `workspace` may see `record`: its class and both its ends.
pub(crate) fn relation_visible(
    connection: &Connection,
    record: &EntityRelationRecord,
    ceiling: DataClass,
) -> Result<bool, LedgerError> {
    Ok(
        visible_classes(ceiling).contains(&record.data_class.as_str())
            && entity_visible(connection, &record.from, ceiling)?
            && entity_visible(connection, &record.to, ceiling)?,
    )
}

/// The current relations of `workspace` a reader of `ceiling` may see, oldest first; with
/// `entity`, only those of the entity it is read as.
pub fn knowledge_relations(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    entity: Option<&str>,
) -> Result<Vec<EntityRelationRecord>, LedgerError> {
    let ids: Vec<String> = match entity {
        None => {
            let mut statement = connection.prepare(
                "SELECT id FROM entity_relations WHERE workspace_id = ?1 AND status = 'CURRENT'
                 ORDER BY created_at, id",
            )?;
            statement
                .query_map(params![workspace.to_string()], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        }
        Some(entity) => {
            if !of_workspace(connection, workspace, entity)? {
                return Ok(Vec::new());
            }
            let members = members(connection, &resolve(connection, entity)?)?;
            let marks = vec!["?"; members.len()].join(", ");
            let sql = format!(
                "SELECT id FROM entity_relations
                 WHERE workspace_id = ? AND status = 'CURRENT'
                   AND (from_entity IN ({marks}) OR to_entity IN ({marks}))
                 ORDER BY created_at, id"
            );
            let mut values = vec![workspace.to_string()];
            values.extend(members.iter().cloned());
            values.extend(members.iter().cloned());
            let mut statement = connection.prepare(&sql)?;
            statement
                .query_map(params_from_iter(values.iter()), |row| row.get(0))?
                .collect::<Result<_, _>>()?
        }
    };
    let mut relations = Vec::new();
    for id in ids {
        let Some((record, owner)) = read_relation(connection, &id)? else {
            continue;
        };
        if owner == workspace.to_string() && relation_visible(connection, &record, ceiling)? {
            relations.push(record);
        }
    }
    Ok(relations)
}

/// Every version of relation `relation_id` of `workspace` a reader of `ceiling` may see, oldest
/// first.
pub fn knowledge_relation_versions(
    connection: &Connection,
    workspace: WorkspaceId,
    relation_id: &str,
    ceiling: DataClass,
) -> Result<Vec<EntityRelationRecord>, LedgerError> {
    let ids: Vec<String> = {
        let mut statement = connection.prepare(
            "SELECT id FROM entity_relations WHERE workspace_id = ?1 AND relation_id = ?2
             ORDER BY version",
        )?;
        statement
            .query_map(params![workspace.to_string(), relation_id], |row| {
                row.get(0)
            })?
            .collect::<Result<_, _>>()?
    };
    let mut versions = Vec::new();
    for id in ids {
        let Some((record, _)) = read_relation(connection, &id)? else {
            continue;
        };
        if relation_visible(connection, &record, ceiling)? {
            versions.push(record);
        }
    }
    Ok(versions)
}

/// Schema `digest` of `workspace`, if added.
pub(crate) fn schema_record(
    connection: &Connection,
    workspace: WorkspaceId,
    digest: &str,
) -> Result<Option<SchemaRecord>, LedgerError> {
    let found = connection
        .query_row(
            "SELECT digest, name, version, enabled, added_at, enabled_by, enabled_at, content
             FROM knowledge_schemas WHERE workspace_id = ?1 AND digest = ?2",
            params![workspace.to_string(), digest],
            read_schema,
        )
        .optional()?;
    Ok(found)
}

/// A schema's row. Its file was checked when it was added; it is checked again here, and a file
/// that no longer reads as a schema is an error, never a schema with nothing in it.
fn read_schema(
    row: &delego_storage::rusqlite::Row<'_>,
) -> Result<SchemaRecord, delego_storage::rusqlite::Error> {
    let content: String = row.get(7)?;
    let schema = parse_knowledge_schema(&content).map_err(|reason| {
        delego_storage::rusqlite::Error::FromSqlConversionFailure(
            7,
            delego_storage::rusqlite::types::Type::Text,
            reason.into(),
        )
    })?;
    Ok(SchemaRecord {
        digest: row.get(0)?,
        name: row.get(1)?,
        version: row.get(2)?,
        enabled: row.get::<_, i64>(3)? == 1,
        added_at: Timestamp::from_unix_millis(row.get(4)?),
        enabled_by: row.get(5)?,
        enabled_at: row
            .get::<_, Option<i64>>(6)?
            .map(Timestamp::from_unix_millis),
        schema,
    })
}

/// The knowledge schema enabled in `workspace`, if one is; only that one is read, so another
/// stored schema a newer Delego no longer parses never stops a run's read of the kinds
/// (independent review of T8.6, finding 4).
pub fn enabled_knowledge_schema(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Option<SchemaRecord>, LedgerError> {
    let schema = connection
        .query_row(
            "SELECT digest, name, version, enabled, added_at, enabled_by, enabled_at, content
             FROM knowledge_schemas WHERE workspace_id = ?1 AND enabled = 1",
            params![workspace.to_string()],
            read_schema,
        )
        .optional()?;
    Ok(schema)
}

/// Every knowledge schema of `workspace`, in the order they were added.
pub fn knowledge_schemas(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<Vec<SchemaRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT digest, name, version, enabled, added_at, enabled_by, enabled_at, content
         FROM knowledge_schemas WHERE workspace_id = ?1 ORDER BY added_at, name, version",
    )?;
    let schemas = statement
        .query_map(params![workspace.to_string()], read_schema)?
        .collect::<Result<_, _>>()?;
    Ok(schemas)
}
