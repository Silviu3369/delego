//! The person's review of the entity layer (M8 T8.7; ADR-035, 2, 9, 10 and 13): what waits for
//! the person's yes, what needs a look, the merges runs proposed, and the organization's
//! relations beside a document's and a run's "Related" list. And two of the person's decisions
//! that make no relation version: a look at a relation whose document changed, and a merge
//! proposal rejected.
//!
//! Invariants protected here:
//! - Only one workspace's records are read or changed. An id of another workspace reads as
//!   nothing, so its existence is not revealed.
//! - A reader sees only what its data class allows, never SECRET (`knowledge_read`).
//! - A look changes no tier, source or class. It records, for each document a current SOURCE or
//!   CONFIRMED version needs a look for, that document's newest version the person saw, or its
//!   removal (ADR-036, 8), and when. A proposal is confirmed or rejected, never looked at; a
//!   version that needs no look is refused, so a look is always the person's answer to a change.
//! - A merge proposal is decided only by the person: rejected here, or merged by
//!   `merge_entities`, which marks it. One whose two entities are already read as one is said
//!   so, derived when read, so undoing that merge brings it back as a proposal.
//! - Every list is bounded and says when there were more.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge::{At, CONFIRM_BATCH_MAX, KnowledgeSource, RelationStatus, Tier, invalid};
use crate::knowledge_read::{
    EntityRelationRecord, VersionsShown, entity_visible, read_relation, relation_visible, resolve,
};
use crate::synced_files::{PersonDecision, RestingOn, see_removals};
use delego_domain::{DataClass, EventId, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

/// The most items one review list gives.
pub const REVIEW_MAX: usize = 500;
/// The most of the organization's relations a "Related" list gives (ADR-035, 13: the
/// relationship view's bounds).
pub const RELATED_KNOWLEDGE_MAX: usize = 50;

/// A bounded list: at most the limit asked for, and whether there were more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed<T> {
    pub items: Vec<T>,
    pub more: bool,
}

/// A run's proposal that two entities are one (ADR-035, 9; migration 0036).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeProposalRecord {
    pub id: String,
    /// The two entities as the run named them.
    pub one: String,
    pub other: String,
    /// The two entities as they are read now, after the person's merges.
    pub one_now: String,
    pub other_now: String,
    pub data_class: DataClass,
    pub proposed_by_run: String,
    pub tainted: bool,
    /// `PROPOSED`, `MERGED` or `REJECTED`.
    pub status: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<Timestamp>,
    pub sources: Vec<KnowledgeSource>,
    pub created_at: Timestamp,
    /// Whether its two entities are read as one now: the person already merged them.
    pub already_one: bool,
}

/// Reads the versions `ids` names, in order, keeping those of `workspace` a reader of `ceiling`
/// may see and `keep` accepts, up to `limit`.
fn bounded(
    connection: &Connection,
    workspace: WorkspaceId,
    ids: Vec<String>,
    ceiling: DataClass,
    limit: usize,
    keep: impl Fn(&EntityRelationRecord) -> bool,
) -> Result<Listed<EntityRelationRecord>, LedgerError> {
    let mut items = Vec::new();
    for id in ids {
        let Some((record, owner)) = read_relation(connection, &id)? else {
            continue;
        };
        if owner != workspace.to_string()
            || !keep(&record)
            || !relation_visible(connection, &record, ceiling)?
        {
            continue;
        }
        if items.len() == limit {
            return Ok(Listed { items, more: true });
        }
        items.push(record);
    }
    Ok(Listed { items, more: false })
}

fn ids_of(connection: &Connection, sql: &str, values: &[&str]) -> Result<Vec<String>, LedgerError> {
    let mut statement = connection.prepare(sql)?;
    let ids = statement
        .query_map(
            delego_storage::rusqlite::params_from_iter(values.iter()),
            |row| row.get(0),
        )?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(ids)
}

/// The proposals of `workspace` waiting for the person's yes, a reader of `ceiling` may see,
/// oldest first: its current INFERRED versions.
pub fn knowledge_waiting(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<EntityRelationRecord>, LedgerError> {
    let ids = ids_of(
        connection,
        "SELECT id FROM entity_relations
         WHERE workspace_id = ?1 AND status = 'CURRENT' AND tier = 'INFERRED'
         ORDER BY created_at, id",
        &[&workspace.to_string()],
    )?;
    bounded(connection, workspace, ids, ceiling, limit, |_| true)
}

/// The relations of `workspace` that need the person's look, a reader of `ceiling` may see,
/// oldest first: current SOURCE and CONFIRMED versions a document of which has a newer version
/// since they were decided (ADR-035, 10), or is removed (ADR-036, 8). A proposal whose document
/// changed or is removed is among [`knowledge_waiting`], marked.
pub fn knowledge_to_look_at(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<EntityRelationRecord>, LedgerError> {
    // Only versions resting on a document that has any newer version, or is removed, are read in
    // full.
    let ids = ids_of(
        connection,
        "SELECT r.id FROM entity_relations r
         WHERE r.workspace_id = ?1 AND r.status = 'CURRENT' AND r.tier IN ('SOURCE', 'CONFIRMED')
           AND EXISTS (
             SELECT 1 FROM entity_relation_sources rs JOIN sources used ON used.id = rs.source_id
             WHERE rs.relation_version = r.id AND (EXISTS (
               SELECT 1 FROM sources later
               WHERE later.workspace_id = used.workspace_id AND later.origin = used.origin
                 AND later.version > used.version)
               OR EXISTS (
               SELECT 1 FROM document_removals gone
               WHERE gone.workspace_id = used.workspace_id AND gone.origin = used.origin
                 AND gone.returned_at IS NULL)))
         ORDER BY r.created_at, r.id",
        &[&workspace.to_string()],
    )?;
    bounded(connection, workspace, ids, ceiling, limit, |record| {
        record.needs_look
    })
}

/// The current relations of `workspace` that rest on document version `source_id`, a reader of
/// `ceiling` may see, oldest first: the group a document's "Related" list gains (ADR-035, 13).
pub fn knowledge_resting_on(
    connection: &Connection,
    workspace: WorkspaceId,
    source_id: &str,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<EntityRelationRecord>, LedgerError> {
    let ids = ids_of(
        connection,
        "SELECT r.id FROM entity_relations r
         WHERE r.workspace_id = ?1 AND r.status = 'CURRENT' AND EXISTS (
           SELECT 1 FROM entity_relation_sources rs
           WHERE rs.relation_version = r.id AND rs.source_id = ?2)
         ORDER BY r.created_at, r.id",
        &[&workspace.to_string(), source_id],
    )?;
    bounded(connection, workspace, ids, ceiling, limit, |_| true)
}

/// The relations run `run` proposed, each as it stands now (its latest version: still waiting,
/// confirmed, corrected or rejected), a reader of `ceiling` may see, oldest first: the group a
/// run's "Related" list gains (ADR-035, 13).
pub fn knowledge_proposed_by(
    connection: &Connection,
    workspace: WorkspaceId,
    run: &str,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<EntityRelationRecord>, LedgerError> {
    let ids = ids_of(
        connection,
        "SELECT r.id FROM entity_relations r
         WHERE r.workspace_id = ?1
           AND r.relation_id IN (
             SELECT p.relation_id FROM entity_relations p
             WHERE p.workspace_id = ?1 AND p.proposed_by_run = ?2 AND p.tier = 'INFERRED')
           AND r.version = (
             SELECT MAX(v.version) FROM entity_relations v WHERE v.relation_id = r.relation_id)
         ORDER BY r.created_at, r.id",
        &[&workspace.to_string(), run],
    )?;
    bounded(connection, workspace, ids, ceiling, limit, |_| true)
}

/// Relation version `id` of `workspace`, whatever its status, if a reader of `ceiling` may see
/// it; `None` for another workspace's version, as for one that does not exist.
pub fn knowledge_relation_version(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    ceiling: DataClass,
) -> Result<Option<EntityRelationRecord>, LedgerError> {
    let Some((record, owner)) = read_relation(connection, id)? else {
        return Ok(None);
    };
    if owner != workspace.to_string() || !relation_visible(connection, &record, ceiling)? {
        return Ok(None);
    }
    Ok(Some(record))
}

/// The entities whose names confirming the proposals `versions` of `workspace` would confirm,
/// each once, read as the kept one of its merges (M8 T8.7): a batch confirmation shows those
/// that only proposals name as new. A version that is not a current proposal names none.
pub fn knowledge_entities_confirmed_with(
    connection: &Connection,
    workspace: WorkspaceId,
    versions: &[String],
) -> Result<Vec<String>, LedgerError> {
    let mut entities: Vec<String> = Vec::new();
    for version in versions {
        for entity in crate::knowledge::entities_confirmed_with(connection, workspace, version)? {
            if !entities.contains(&entity) {
                entities.push(entity);
            }
        }
    }
    Ok(entities)
}

/// The merge, not undone, that made entity `merged` of `workspace` read as another: the one the
/// person may undo from the entity's page (M8 T8.7). `None` for an entity not merged, or one of
/// another workspace.
pub fn knowledge_merge_of(
    connection: &Connection,
    workspace: WorkspaceId,
    merged: &str,
) -> Result<Option<String>, LedgerError> {
    let found = connection
        .query_row(
            "SELECT id FROM entity_merges
             WHERE workspace_id = ?1 AND merged = ?2 AND undone_at IS NULL",
            params![workspace.to_string(), merged],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

/// Merge proposal `id` of `workspace`, whatever its status, if it exists there.
pub fn knowledge_merge_proposal(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<MergeProposalRecord>, LedgerError> {
    let found: Option<StoredProposal> = connection
        .query_row(
            "SELECT id, workspace_id, one_entity, other_entity, data_class, proposed_by_run,
                    tainted, status, decided_by, decided_at, created_at
             FROM merge_proposals WHERE id = ?1",
            params![id],
            stored_proposal,
        )
        .optional()?;
    match found {
        Some(stored) if stored.workspace == workspace.to_string() => {
            Ok(Some(proposal_record(connection, stored)?))
        }
        _ => Ok(None),
    }
}

/// The merge proposals of `workspace` waiting for the person, a reader of `ceiling` may see,
/// oldest first: PROPOSED ones whose class is at most the ceiling and whose two entities it may
/// see.
pub fn knowledge_merge_proposals(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<MergeProposalRecord>, LedgerError> {
    let stored = {
        let mut statement = connection.prepare(
            "SELECT id, workspace_id, one_entity, other_entity, data_class, proposed_by_run,
                    tainted, status, decided_by, decided_at, created_at
             FROM merge_proposals WHERE workspace_id = ?1 AND status = 'PROPOSED'
             ORDER BY created_at, id",
        )?;
        statement
            .query_map(params![workspace.to_string()], stored_proposal)?
            .collect::<Result<Vec<StoredProposal>, _>>()?
    };
    let mut items = Vec::new();
    for stored in stored {
        let record = proposal_record(connection, stored)?;
        if record.data_class > ceiling
            || !entity_visible(connection, &record.one_now, ceiling)?
            || !entity_visible(connection, &record.other_now, ceiling)?
        {
            continue;
        }
        if items.len() == limit {
            return Ok(Listed { items, more: true });
        }
        items.push(record);
    }
    Ok(Listed { items, more: false })
}

/// A run's word that a document version it read whole states no relation (M9 T9.12; migration
/// 0041). A model said it: only that the run read the whole document was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoRelationsRecord {
    pub source_id: String,
    pub run_id: String,
    pub data_class: DataClass,
    pub created_at: Timestamp,
}

/// The documents of `workspace` that stayed without proposals: those a run said state no
/// relation of the kinds of the schema enabled now, each with the run that said so last, a reader
/// of `ceiling` may see, oldest first. Only a document's newest version, while it is not removed
/// and while no relation or merge, whatever became of it, rests on that version.
///
/// Invariant: a relation, a merge or a newer version above `ceiling` changes nothing here, so the
/// list tells a reader nothing of what it may not see (independent review of T9.12, finding 4).
pub fn knowledge_without_relations(
    connection: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<NoRelationsRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT n.source_id, n.run_id, n.data_class, n.created_at
         FROM no_relations_found n JOIN sources s ON s.id = n.source_id
         JOIN knowledge_schemas k ON k.workspace_id = n.workspace_id
           AND k.digest = n.schema_digest AND k.enabled = 1
         WHERE n.workspace_id = ?1
           AND NOT EXISTS (
             SELECT 1 FROM sources later
             WHERE later.workspace_id = s.workspace_id AND later.origin = s.origin
               AND later.version > s.version
               AND (CASE later.data_class WHEN 'PUBLIC' THEN 0 WHEN 'INTERNAL' THEN 1
                      WHEN 'CONFIDENTIAL' THEN 2 ELSE 3 END) <= ?2)
           AND NOT EXISTS (
             SELECT 1 FROM document_removals gone
             WHERE gone.workspace_id = s.workspace_id AND gone.origin = s.origin
               AND gone.returned_at IS NULL)
           AND NOT EXISTS (
             SELECT 1 FROM entity_relation_sources rs
             JOIN entity_relations r ON r.id = rs.relation_version
             WHERE rs.source_id = n.source_id
               AND (CASE r.data_class WHEN 'PUBLIC' THEN 0 WHEN 'INTERNAL' THEN 1
                      WHEN 'CONFIDENTIAL' THEN 2 ELSE 3 END) <= ?2)
           AND NOT EXISTS (
             SELECT 1 FROM merge_proposal_sources ms
             JOIN merge_proposals m ON m.id = ms.proposal_id
             WHERE ms.source_id = n.source_id
               AND (CASE m.data_class WHEN 'PUBLIC' THEN 0 WHEN 'INTERNAL' THEN 1
                      WHEN 'CONFIDENTIAL' THEN 2 ELSE 3 END) <= ?2)
         ORDER BY n.created_at, n.source_id, n.run_id",
    )?;
    let shown = VersionsShown::Within(ceiling).rank();
    let rows = statement.query_map(params![workspace.to_string(), shown], no_relations_row)?;
    let mut latest: Vec<NoRelationsRecord> = Vec::new();
    for row in rows {
        let Some(record) = no_relations_record(row?, ceiling) else {
            continue;
        };
        latest.retain(|earlier| earlier.source_id != record.source_id);
        latest.push(record);
    }
    let more = latest.len() > limit;
    latest.truncate(limit);
    Ok(Listed {
        items: latest,
        more,
    })
}

/// The documents run `run` of `workspace` said state no relation, a reader of `ceiling` may see,
/// each once, oldest first, whatever happened to them or to the schema since: what its "Related"
/// says beside its proposals.
pub fn knowledge_none_found_by(
    connection: &Connection,
    workspace: WorkspaceId,
    run: &str,
    ceiling: DataClass,
    limit: usize,
) -> Result<Listed<NoRelationsRecord>, LedgerError> {
    let mut statement = connection.prepare(
        "SELECT source_id, run_id, data_class, MIN(created_at) AS first FROM no_relations_found
         WHERE workspace_id = ?1 AND run_id = ?2
         GROUP BY source_id, run_id, data_class ORDER BY first, source_id",
    )?;
    let rows = statement.query_map(params![workspace.to_string(), run], no_relations_row)?;
    let mut items = Vec::new();
    for row in rows {
        items.extend(no_relations_record(row?, ceiling));
    }
    let more = items.len() > limit;
    items.truncate(limit);
    Ok(Listed { items, more })
}

/// A `no_relations_found` row, its class as stored.
type NoRelationsRow = (String, String, String, i64);

fn no_relations_row(
    row: &delego_storage::rusqlite::Row<'_>,
) -> Result<NoRelationsRow, delego_storage::rusqlite::Error> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

/// The row as a record, when a reader of `ceiling` may see it; a class that does not read is
/// above every ceiling.
fn no_relations_record(
    (source_id, run_id, class, created_at): NoRelationsRow,
    ceiling: DataClass,
) -> Option<NoRelationsRecord> {
    let data_class = DataClass::parse(&class).filter(|class| *class <= ceiling)?;
    Some(NoRelationsRecord {
        source_id,
        run_id,
        data_class,
        created_at: Timestamp::from_unix_millis(created_at),
    })
}

/// A merge proposal's row: named fields, so no two columns can be swapped silently.
struct StoredProposal {
    id: String,
    workspace: String,
    one: String,
    other: String,
    class: String,
    run: String,
    tainted: i64,
    status: String,
    decided_by: Option<String>,
    decided_at: Option<i64>,
    created_at: i64,
}

fn stored_proposal(
    row: &delego_storage::rusqlite::Row<'_>,
) -> Result<StoredProposal, delego_storage::rusqlite::Error> {
    Ok(StoredProposal {
        id: row.get(0)?,
        workspace: row.get(1)?,
        one: row.get(2)?,
        other: row.get(3)?,
        class: row.get(4)?,
        run: row.get(5)?,
        tainted: row.get(6)?,
        status: row.get(7)?,
        decided_by: row.get(8)?,
        decided_at: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn proposal_record(
    connection: &Connection,
    stored: StoredProposal,
) -> Result<MergeProposalRecord, LedgerError> {
    let sources = {
        let mut statement = connection.prepare(
            "SELECT source_id, passage FROM merge_proposal_sources
             WHERE proposal_id = ?1 ORDER BY source_id, passage",
        )?;
        statement
            .query_map(params![stored.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|(source_id, passage)| {
                let passage = u32::try_from(passage)
                    .map_err(|_| invalid("stored knowledge record: a passage"))?;
                Ok(KnowledgeSource {
                    source_id,
                    at: At::Passage(passage),
                })
            })
            .collect::<Result<Vec<_>, LedgerError>>()?
    };
    let one_now = resolve(connection, &stored.one)?;
    let other_now = resolve(connection, &stored.other)?;
    Ok(MergeProposalRecord {
        already_one: one_now == other_now,
        data_class: DataClass::parse(&stored.class)
            .ok_or_else(|| invalid("stored knowledge record: a data class"))?,
        tainted: stored.tainted == 1,
        decided_at: stored.decided_at.map(Timestamp::from_unix_millis),
        created_at: Timestamp::from_unix_millis(stored.created_at),
        id: stored.id,
        one: stored.one,
        other: stored.other,
        one_now,
        other_now,
        proposed_by_run: stored.run,
        status: stored.status,
        decided_by: stored.decided_by,
        sources,
    })
}

/// The origin of document version `source_id`.
fn origin_of(tx: &Connection, source_id: &str) -> Result<String, LedgerError> {
    let origin: Option<String> = tx
        .query_row(
            "SELECT origin FROM sources WHERE id = ?1",
            params![source_id],
            |row| row.get(0),
        )
        .optional()?;
    origin.ok_or_else(|| invalid("the document is gone"))
}

/// Records that the person's decision on relation `relation_id` covers those of `newest` (each
/// a document's newest version it needs a look for, `EntityRelationRecord::newer_versions`) that
/// its confirmation showed (`decision.newer_versions`). Answers them. Invariant (M9 T9.8): a
/// version is seen because a decision or a look recorded it, never because of its time, so one a
/// sync added while the confirmation was open, or that a removal hid, still counts.
pub(crate) fn see_newer_versions(
    tx: &Connection,
    workspace: WorkspaceId,
    relation_id: &str,
    newest: &[String],
    decision: PersonDecision<'_>,
    now: Timestamp,
) -> Result<Vec<String>, LedgerError> {
    let mut covered = Vec::new();
    for source_id in newest {
        if !decision.newer_versions.contains(source_id) {
            continue;
        }
        tx.execute(
            "INSERT INTO entity_relation_looks
               (relation_id, workspace_id, origin, source_id, looked_by, looked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                relation_id,
                workspace.to_string(),
                origin_of(tx, source_id)?,
                source_id,
                decision.by,
                now.unix_millis()
            ],
        )?;
        covered.push(source_id.clone());
    }
    Ok(covered)
}

/// The person's look at relations whose document has a newer version (ADR-035, 10; M8 T8.7) or
/// is removed (ADR-036, 8; M9 T9.5): named fields, so the relations, the document versions and
/// the removals shown can never be swapped.
#[derive(Clone, Debug)]
pub struct RelationLook {
    pub workspace: WorkspaceId,
    /// The current SOURCE or CONFIRMED relation versions the person says still hold.
    pub versions: Vec<String>,
    /// The newer document versions the native confirmation showed them against: for each
    /// document a relation needs a look for, its newest version.
    pub newer_versions: Vec<String>,
    /// The removals it showed them against, by their ids: each document removed now that a
    /// relation rests on and the person had not seen removed.
    pub removals: Vec<String>,
    pub by: String,
}

/// A list of ids for a look: at most a batch, none twice.
fn check_look_ids(ids: &[String], what: &str) -> Result<(), LedgerError> {
    if ids.len() > CONFIRM_BATCH_MAX {
        return Err(invalid(format!(
            "a look names at most {CONFIRM_BATCH_MAX} of {what}"
        )));
    }
    for (index, id) in ids.iter().enumerate() {
        if ids[..index].contains(id) {
            return Err(invalid(format!("a look names one of {what} twice")));
        }
    }
    Ok(())
}

/// The person looks at relations whose document has a newer version, or is removed, and says
/// each still holds (ADR-035, 10; ADR-036, 8; in the native confirmation). For each relation of
/// `look`, it records the newest version, or the removal, of each document it needs a look for,
/// and clears that need until a later version of that document or another removal. Nothing else
/// of the relation changes. One `knowledge.relations_looked` event for the batch.
///
/// Invariant (independent review of T8.7, finding 1): a look holds for exactly the document
/// versions and removals the person was shown, `look.newer_versions` and `look.removals`. A
/// newer version added or a document removed while the confirmation was open, or a document a
/// relation started to need a look for, refuses the whole look; so does a version or a removal
/// shown that none of the relations needs a look for.
pub fn look_at_relations(
    database: &Database,
    look: RelationLook,
    event_id: EventId,
    now: Timestamp,
) -> Result<Vec<EntityRelationRecord>, LedgerError> {
    if look.versions.is_empty() {
        return Err(invalid("a look is at least one relation"));
    }
    if look.versions.len() > CONFIRM_BATCH_MAX {
        return Err(invalid(format!(
            "a look is at most {CONFIRM_BATCH_MAX} relations"
        )));
    }
    for (index, version) in look.versions.iter().enumerate() {
        if look.versions[..index].contains(version) {
            return Err(invalid("a look names the same relation twice"));
        }
    }
    if look.newer_versions.is_empty() && look.removals.is_empty() {
        return Err(invalid(
            "a look names the newer versions of documents, or the removals, it was shown",
        ));
    }
    check_look_ids(
        &look.newer_versions,
        "the newer versions of documents it was shown",
    )?;
    check_look_ids(&look.removals, "the removals of documents it was shown")?;
    if look.by.trim().is_empty() {
        return Err(invalid("a look names who looked"));
    }
    let RelationLook {
        workspace,
        versions,
        newer_versions: shown,
        removals: shown_removals,
        by,
    } = look;
    database.writer().transact(move |tx| {
        let mut looked = Vec::new();
        let mut needed: Vec<String> = Vec::new();
        let mut needed_removals: Vec<String> = Vec::new();
        for version in &versions {
            let Some((record, owner)) = read_relation(tx, version)? else {
                return Err(invalid(format!(
                    "no relation `{version}` in this workspace"
                )));
            };
            if owner != workspace.to_string() {
                return Err(invalid(format!(
                    "no relation `{version}` in this workspace"
                )));
            }
            if record.status != RelationStatus::Current {
                return Err(invalid(format!(
                    "`{version}` is not a relation's current version"
                )));
            }
            if record.tier == Tier::Inferred {
                return Err(invalid(format!(
                    "`{version}` is a proposal: confirm, correct or reject it"
                )));
            }
            if !record.needs_look {
                return Err(invalid(format!(
                    "`{version}` needs no look: none of its documents changed since it was decided"
                )));
            }
            // Only the versions the person was shown: one added since was never looked at.
            let newest = &record.newer_versions;
            if newest.iter().any(|source_id| !shown.contains(source_id)) {
                return Err(invalid(format!(
                    "a document `{version}` rests on changed since the look was shown: look again"
                )));
            }
            // And only the removals: a document removed since, or again since, was never seen so.
            let gone: Vec<String> = record
                .removals
                .iter()
                .map(|removal| removal.removal_id.clone())
                .collect();
            if gone.iter().any(|removal| !shown_removals.contains(removal)) {
                return Err(invalid(format!(
                    "a document `{version}` rests on was removed since the look was shown: look \
                     again"
                )));
            }
            let relation = RestingOn::Relation(&record.relation_id);
            let decision = PersonDecision {
                by: &by,
                removals: &shown_removals,
                newer_versions: &shown,
            };
            let relation_id = &record.relation_id;
            see_newer_versions(tx, workspace, relation_id, newest, decision, now)?;
            for source_id in newest {
                if !needed.contains(source_id) {
                    needed.push(source_id.clone());
                }
            }
            see_removals(tx, workspace, relation, &record.removals, decision, now)?;
            looked.push(json!({
                "relation_id": record.relation_id,
                "relation_version": version,
                "documents": newest,
                "removals": gone,
            }));
            for removal in gone {
                if !needed_removals.contains(&removal) {
                    needed_removals.push(removal);
                }
            }
        }
        // And nothing shown that none of them needs: the confirmation said no more than this.
        let extra = shown
            .iter()
            .find(|source_id| !needed.contains(source_id))
            .or_else(|| {
                shown_removals
                    .iter()
                    .find(|id| !needed_removals.contains(id))
            });
        if let Some(extra) = extra {
            return Err(invalid(format!(
                "these relations need no look for `{extra}`"
            )));
        }
        let payload = json!({"by": by, "looked": looked});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.relations_looked",
            &payload,
            now,
        )?;
        versions
            .iter()
            .map(|version| {
                read_relation(tx, version)?
                    .map(|(record, _)| record)
                    .ok_or_else(|| invalid("the relation is gone"))
            })
            .collect()
    })
}

/// The person rejects a run's merge proposal (ADR-035, 9): it narrows, so it needs no
/// confirmation, as rejecting a relation does not. `knowledge.merge_proposal_rejected`.
pub fn reject_merge_proposal(
    database: &Database,
    workspace: WorkspaceId,
    proposal: &str,
    by: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<MergeProposalRecord, LedgerError> {
    if by.trim().is_empty() {
        return Err(invalid("a rejection names who rejected it"));
    }
    let (proposal, by) = (proposal.to_string(), by.to_string());
    database.writer().transact(move |tx| {
        let Some(record) = knowledge_merge_proposal(tx, workspace, &proposal)? else {
            return Err(invalid(format!(
                "no merge proposal `{proposal}` in this workspace"
            )));
        };
        if record.status != "PROPOSED" {
            return Err(invalid("this merge proposal was already decided"));
        }
        tx.execute(
            "UPDATE merge_proposals SET status = 'REJECTED', decided_by = ?2, decided_at = ?3
             WHERE id = ?1",
            params![proposal, by, now.unix_millis()],
        )?;
        let payload = json!({"proposal_id": proposal, "by": by});
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "knowledge.merge_proposal_rejected",
            &payload,
            now,
        )?;
        knowledge_merge_proposal(tx, workspace, &proposal)?
            .ok_or_else(|| invalid("the merge proposal is gone"))
    })
}
