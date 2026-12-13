//! A run's proposals to the entity layer (M8 T8.6; ADR-035, 6 and 9): the entities, names,
//! relations and merges a model proposes through its `relation.propose` tool.
//!
//! Invariants protected here:
//! - Each proposal rests on passages one of the run's own read tools returned to it, of its
//!   workspace and at most its class ([`crate::knowledge`]'s check of a proposal's passages).
//! - Every kind is in the workspace's enabled schema; a relation's ends exist and the run may see
//!   them, or are proposed in the same call. An entity the run may not see is answered as one that
//!   does not exist.
//! - A proposal is INFERRED, never more; it is tainted when its run read untrusted content.
//! - A merge is only proposed: only the person merges two entities (`entity_merges`).
//! - A call is recorded whole or not at all: one wrong proposal records nothing, and the answer
//!   names each problem (Silviu, 12 Dec 2026).
//! - The same operation's call sent again is the same proposal: nothing new is recorded.
//! - The answer reveals nothing the run may not see: neither whether an entity was new nor any
//!   entity's id.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge::{
    EntityStatement, KnowledgeSource, RelationStatement, ReturnedPassages, Statement,
    check_statement, invalid, normalize_entity_name, proposed_under_key, state_entity_in,
    state_relation_in,
};
use crate::knowledge_read::names_visible;
use delego_domain::{
    DataClass, EntityId, EntityNameId, EntityRelationId, EventId, IdSource, MergeProposalId, RunId,
    Timestamp, WorkspaceId,
};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;
use std::collections::BTreeMap;

/// The most entities, relations and merges one call proposes, together.
pub const PROPOSALS_MAX: usize = 50;

/// An entity as a run names it: its kind and one of its names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedEntity {
    pub kind: String,
    pub name: String,
}

/// A run's proposal of an entity's name, on the passage that states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedEntity {
    pub kind: String,
    pub name: String,
    pub source: KnowledgeSource,
}

/// A run's proposal of a relation between two entities, on the passages that state it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedRelation {
    pub kind: String,
    pub from: NamedEntity,
    pub to: NamedEntity,
    pub sources: Vec<KnowledgeSource>,
}

/// A run's proposal that two entities are one, on the passages that state it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedMerge {
    pub one: NamedEntity,
    pub other: NamedEntity,
    pub sources: Vec<KnowledgeSource>,
}

/// One call of a run's `relation.propose`: its operation's key and what it proposes.
#[derive(Debug, Clone)]
pub struct KnowledgeProposal {
    pub workspace: WorkspaceId,
    pub run: RunId,
    /// The proposing operation's idempotency key: the same key is the same proposal.
    pub key: String,
    pub entities: Vec<ProposedEntity>,
    pub relations: Vec<ProposedRelation>,
    pub merges: Vec<ProposedMerge>,
}

/// What a call recorded: how many names it proposed, each relation's version id and each merge
/// proposal's id, in the order proposed. No entity's id: an old one would tell the run that the
/// entity was known before, maybe from a source above its class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalOutcome {
    pub entities: usize,
    pub relations: Vec<String>,
    pub merges: Vec<String>,
}

/// Records `proposal` in one transaction: its names, then its relations, then its merges, each
/// INFERRED. When any one of them is refused, nothing is recorded, and the answer lists every
/// refusal by its place in the call ("relation 2: …").
pub fn propose_knowledge<I>(
    database: &Database,
    proposal: KnowledgeProposal,
    ids: I,
    now: Timestamp,
) -> Result<ProposalOutcome, LedgerError>
where
    I: IdSource + Send + 'static,
{
    let count = proposal.entities.len() + proposal.relations.len() + proposal.merges.len();
    if count == 0 {
        return Err(invalid(
            "a proposal holds at least one entity, relation or merge",
        ));
    }
    if count > PROPOSALS_MAX {
        return Err(invalid(format!(
            "a proposal holds at most {PROPOSALS_MAX} entities, relations and merges together"
        )));
    }
    if proposal.key.trim().is_empty() {
        return Err(invalid("a proposal names its proposal key"));
    }
    database
        .writer()
        .transact(move |tx| record(tx, &proposal, ids, now))
}

/// The whole call, within one transaction: every item tried, every refusal collected.
fn record<I: IdSource>(
    tx: &Transaction<'_>,
    proposal: &KnowledgeProposal,
    mut ids: I,
    now: Timestamp,
) -> Result<ProposalOutcome, LedgerError> {
    let mut problems: Vec<String> = Vec::new();
    let mut returned = ReturnedPassages::default();
    // The entities this call names, by kind and normalized name: each one's entity id.
    let mut named: BTreeMap<(String, String), String> = BTreeMap::new();
    for (index, entity) in proposal.entities.iter().enumerate() {
        let statement = EntityStatement {
            workspace: proposal.workspace,
            entity: EntityId::new(&mut ids),
            name_id: EntityNameId::new(&mut ids),
            kind: entity.kind.clone(),
            name: entity.name.clone(),
            statement: Statement::Proposed {
                run: proposal.run,
                sources: vec![entity.source.clone()],
            },
        };
        match state_entity_in(tx, &statement, &mut returned, EventId::new(&mut ids), now) {
            Ok(stated) => {
                named.insert(
                    (entity.kind.clone(), normalize_entity_name(&entity.name)),
                    stated.entity_id,
                );
            }
            Err(LedgerError::InvalidOperation(reason)) => {
                problems.push(format!("entity {}: {reason}", index + 1));
            }
            Err(other) => return Err(other),
        }
    }
    let ceiling = run_ceiling(tx, proposal)?;
    let mut relations = Vec::new();
    for (index, relation) in proposal.relations.iter().enumerate() {
        match propose_relation(
            tx,
            proposal,
            index,
            relation,
            &named,
            ceiling,
            &mut returned,
            &mut ids,
            now,
        ) {
            Ok(version) => relations.push(version),
            Err(LedgerError::InvalidOperation(reason)) => {
                problems.push(format!("relation {}: {reason}", index + 1));
            }
            Err(other) => return Err(other),
        }
    }
    let mut merges = Vec::new();
    for (index, merge) in proposal.merges.iter().enumerate() {
        match propose_merge(
            tx,
            proposal,
            index,
            merge,
            &named,
            ceiling,
            &mut returned,
            &mut ids,
            now,
        ) {
            Ok(id) => merges.push(id),
            Err(LedgerError::InvalidOperation(reason)) => {
                problems.push(format!("merge {}: {reason}", index + 1));
            }
            Err(other) => return Err(other),
        }
    }
    if !problems.is_empty() {
        // Returning an error rolls the whole transaction back: nothing of the call is recorded.
        return Err(invalid(refusal(&problems)));
    }
    Ok(ProposalOutcome {
        entities: proposal.entities.len(),
        relations,
        merges,
    })
}

/// The most characters of a refusal. The dispatcher keeps at most 500 of a tool's words
/// (`MAX_FAILURE_REASON_CHARS`), so a refusal that would be longer names the problems that fit
/// and counts the others (independent review of T8.6, finding 3).
const REFUSAL_MAX_CHARS: usize = 480;

/// The most characters of one problem: a name or kind the model sent is repeated in it.
const PROBLEM_MAX_CHARS: usize = 160;

/// `text`, cut to `max` characters.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut kept: String = text.chars().take(max - 1).collect();
    kept.push('…');
    kept
}

/// What follows the problems a refusal names, when `left` more are not named.
fn more(left: usize) -> String {
    format!("; and {left} more, named once these are fixed")
}

/// Why nothing of a call was recorded: each problem by its place in the call, as many as fit in
/// [`REFUSAL_MAX_CHARS`], then how many more there are.
fn refusal(problems: &[String]) -> String {
    let mut text = String::from("nothing was recorded: ");
    for (index, problem) in problems.iter().enumerate() {
        let problem = cut(problem, PROBLEM_MAX_CHARS);
        let separator = if index == 0 { "" } else { "; " };
        let after = problems.len() - index - 1;
        let reserve = if after == 0 {
            0
        } else {
            more(after).chars().count()
        };
        let length = text.chars().count() + separator.len() + problem.chars().count() + reserve;
        if index > 0 && length > REFUSAL_MAX_CHARS {
            text.push_str(&more(problems.len() - index));
            return text;
        }
        text.push_str(separator);
        text.push_str(&problem);
    }
    text
}

/// The class of what the run may see, when the run is one of the workspace's and may propose at
/// all; `None` otherwise, and each item then names the run's problem through its own check.
fn run_ceiling(
    tx: &Transaction<'_>,
    proposal: &KnowledgeProposal,
) -> Result<Option<DataClass>, LedgerError> {
    let found: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT t.workspace_id, json_extract(r.pinned_config_json, '$.data_class')
             FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
            params![proposal.run.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.and_then(|(workspace, class)| {
        let class = class.as_deref().and_then(DataClass::parse)?;
        (workspace == proposal.workspace.to_string() && class != DataClass::Secret).then_some(class)
    }))
}

/// The entity `named` refers to: one this call proposed, or an existing one of the workspace
/// whose own names include one the run may see. Any other is answered as one that does not
/// exist, so that the answer tells the run nothing above its class.
fn entity_named(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    named: &NamedEntity,
    in_call: &BTreeMap<(String, String), String>,
    ceiling: Option<DataClass>,
) -> Result<String, LedgerError> {
    let normalized = normalize_entity_name(&named.name);
    if let Some(entity) = in_call.get(&(named.kind.clone(), normalized.clone())) {
        return Ok(entity.clone());
    }
    let missing = || {
        invalid(format!(
            "no entity `{}` of kind {}: propose it in the same call",
            named.name.trim(),
            named.kind
        ))
    };
    let Some(ceiling) = ceiling else {
        return Err(missing());
    };
    let found: Option<String> = tx
        .query_row(
            "SELECT id FROM entities WHERE workspace_id = ?1 AND kind = ?2 AND normalized_name = ?3",
            params![workspace.to_string(), named.kind, normalized],
            |row| row.get(0),
        )
        .optional()?;
    match found {
        Some(entity) if names_visible(tx, &entity, ceiling)? => Ok(entity),
        _ => Err(missing()),
    }
}

#[allow(clippy::too_many_arguments)]
fn propose_relation<I: IdSource>(
    tx: &Transaction<'_>,
    proposal: &KnowledgeProposal,
    index: usize,
    relation: &ProposedRelation,
    in_call: &BTreeMap<(String, String), String>,
    ceiling: Option<DataClass>,
    returned: &mut ReturnedPassages,
    ids: &mut I,
    now: Timestamp,
) -> Result<String, LedgerError> {
    let key = format!("{}/relation/{index}", proposal.key);
    // The same key sent again answers its first proposal, before anything else is checked: the
    // schema enabled now, the ends (independent review of T8.6, findings 2 and 6).
    if let Some(record) = proposed_under_key(tx, proposal.workspace, &key, Some(proposal.run))? {
        return Ok(record.id);
    }
    let (_, schema) = crate::knowledge::enabled_schema(tx, proposal.workspace)?;
    if schema.relation_kind(&relation.kind).is_none() {
        return Err(invalid(format!(
            "`{}` is not a relation kind of the enabled schema",
            relation.kind
        )));
    }
    let from = entity_named(tx, proposal.workspace, &relation.from, in_call, ceiling);
    let to = entity_named(tx, proposal.workspace, &relation.to, in_call, ceiling);
    let (from, to) = match (from, to) {
        (Ok(from), Ok(to)) => (from, to),
        (Err(LedgerError::InvalidOperation(a)), Err(LedgerError::InvalidOperation(b))) => {
            return Err(invalid(format!("{a}; {b}")));
        }
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let record = state_relation_in(
        tx,
        &RelationStatement {
            workspace: proposal.workspace,
            id: EntityRelationId::new(ids),
            kind: relation.kind.clone(),
            from,
            to,
            statement: Statement::Proposed {
                run: proposal.run,
                sources: relation.sources.clone(),
            },
            key: Some(key),
        },
        returned,
        EventId::new(ids),
        now,
    )?;
    Ok(record.id)
}

#[allow(clippy::too_many_arguments)]
fn propose_merge<I: IdSource>(
    tx: &Transaction<'_>,
    proposal: &KnowledgeProposal,
    index: usize,
    merge: &ProposedMerge,
    in_call: &BTreeMap<(String, String), String>,
    ceiling: Option<DataClass>,
    returned: &mut ReturnedPassages,
    ids: &mut I,
    now: Timestamp,
) -> Result<String, LedgerError> {
    let key = format!("{}/merge/{index}", proposal.key);
    // The same key sent again answers its first proposal; another run's key answers nothing.
    let earlier: Option<(String, String, String)> = tx
        .query_row(
            "SELECT id, workspace_id, proposed_by_run FROM merge_proposals WHERE proposal_key = ?1",
            params![key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((id, workspace, run)) = earlier {
        if workspace != proposal.workspace.to_string() {
            return Err(invalid("this proposal key belongs to another workspace"));
        }
        if run != proposal.run.to_string() {
            return Err(invalid("this proposal key belongs to another run"));
        }
        return Ok(id);
    }
    let checked = check_statement(
        tx,
        proposal.workspace,
        &Statement::Proposed {
            run: proposal.run,
            sources: merge.sources.clone(),
        },
        returned,
    )?;
    let one = entity_named(tx, proposal.workspace, &merge.one, in_call, ceiling);
    let other = entity_named(tx, proposal.workspace, &merge.other, in_call, ceiling);
    let (one, other) = match (one, other) {
        (Ok(one), Ok(other)) => (one, other),
        (Err(LedgerError::InvalidOperation(a)), Err(LedgerError::InvalidOperation(b))) => {
            return Err(invalid(format!("{a}; {b}")));
        }
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    if merge.one.kind != merge.other.kind {
        return Err(invalid("a merge joins two entities of one kind"));
    }
    // Two names of one entity row are the same name. Two names the person already merged are
    // still proposed: refusing them would tell a run of a merge between entities it may not see
    // (independent review of T8.6, finding 1). The person sees the proposal as already done.
    if one == other {
        return Err(invalid("these names are already one entity"));
    }
    let (digest, _) = crate::knowledge::enabled_schema(tx, proposal.workspace)?;
    let id = MergeProposalId::new(ids).to_string();
    tx.execute(
        "INSERT INTO merge_proposals (id, workspace_id, one_entity, other_entity, data_class,
                                      proposed_by_run, proposal_key, tainted, status,
                                      schema_digest, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'PROPOSED', ?9, ?10)",
        params![
            id,
            proposal.workspace.to_string(),
            one,
            other,
            checked.class.as_str(),
            proposal.run.to_string(),
            key,
            i64::from(checked.tainted),
            digest,
            now.unix_millis()
        ],
    )?;
    let mut sources = Vec::new();
    for source in &checked.sources {
        let crate::knowledge::At::Passage(passage) = source.at else {
            return Err(invalid(
                "a proposal rests on passages a run read, not on rows",
            ));
        };
        tx.execute(
            "INSERT INTO merge_proposal_sources (proposal_id, source_id, passage)
             VALUES (?1, ?2, ?3)",
            params![id, source.source_id, passage],
        )?;
        sources.push(json!({"source_id": source.source_id, "passage": passage}));
    }
    append_with_payload(
        tx,
        EventId::new(ids),
        StreamId::Workspace(proposal.workspace),
        "knowledge.merge_proposed",
        &json!({
            "proposal_id": id,
            "one": one,
            "other": other,
            "data_class": checked.class.as_str(),
            "run": proposal.run.to_string(),
            "tainted": checked.tainted,
            "sources": sources,
            "schema": digest,
        }),
        now,
    )?;
    Ok(id)
}
