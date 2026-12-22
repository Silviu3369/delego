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
//! - A run says that a document states no relation only of one it read whole, and on which no
//!   relation or merge it proposed rests (M9 T9.12). It is the run's word, never knowledge.
//! - A call is recorded whole or not at all: one wrong proposal records nothing, and the answer
//!   names each problem (Silviu, 12 Dec 2026).
//! - The same operation's call sent again is the same proposal: nothing new is recorded.
//! - The answer reveals nothing the run may not see: neither whether an entity was new nor any
//!   entity's id.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::knowledge::{
    EntityStatement, KnowledgeSource, RelationStatement, ReturnedPassages, Statement,
    check_read_whole, check_statement, enabled_schema, invalid, normalize_entity_name,
    not_a_relation_kind, not_an_entity_kind, proposed_under_key, state_entity_in,
    state_relation_in,
};
use crate::knowledge_read::names_visible;
use crate::knowledge_schema::{KnowledgeSchema, REFUSAL_MAX_CHARS, cut, listed_kinds, repeated};
use delego_domain::{
    DataClass, EntityId, EntityNameId, EntityRelationId, EventId, IdSource, MergeProposalId, RunId,
    Timestamp, WorkspaceId,
};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, Transaction, params};
use serde_json::json;
use std::collections::BTreeMap;

/// The most entities, relations, merges and documents without relations one call names, together.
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
    /// The document versions the run read whole in which no passage states a relation of the
    /// schema's kinds, or that two names are one entity (M9 T9.12).
    pub no_relations_in: Vec<String>,
}

/// What a call recorded: how many names it proposed, each relation's version id and each merge
/// proposal's id, in the order proposed. No entity's id: an old one would tell the run that the
/// entity was known before, maybe from a source above its class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalOutcome {
    pub entities: usize,
    pub relations: Vec<String>,
    pub merges: Vec<String>,
    /// The documents recorded as stating no relation, as the call named them.
    pub no_relations_in: Vec<String>,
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
    let count = proposal.entities.len()
        + proposal.relations.len()
        + proposal.merges.len()
        + proposal.no_relations_in.len();
    if count == 0 {
        return Err(invalid(
            "a proposal holds at least one entity, relation or merge, or names a document that \
             states no relation",
        ));
    }
    if count > PROPOSALS_MAX {
        return Err(invalid(format!(
            "a proposal holds at most {PROPOSALS_MAX} entities, relations, merges and documents \
             together"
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
    let mut problems: Vec<Problem> = Vec::new();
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
                problems.push(Problem {
                    text: format!("entity {}: {reason}", index + 1),
                    entity_kinds: vec![&entity.kind],
                    relation_kind: None,
                });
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
                problems.push(Problem {
                    text: format!("relation {}: {reason}", index + 1),
                    entity_kinds: vec![&relation.from.kind, &relation.to.kind],
                    relation_kind: Some(&relation.kind),
                });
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
                problems.push(Problem {
                    text: format!("merge {}: {reason}", index + 1),
                    entity_kinds: vec![&merge.one.kind, &merge.other.kind],
                    relation_kind: None,
                });
            }
            Err(other) => return Err(other),
        }
    }
    // Last, so that a relation or a merge of this same call that rests on the document counts.
    for (index, source_id) in proposal.no_relations_in.iter().enumerate() {
        let twice = proposal.no_relations_in[..index].contains(source_id);
        let event = EventId::new(&mut ids);
        match no_relations_in(tx, proposal, source_id, twice, &mut returned, event, now) {
            Ok(()) => {}
            Err(LedgerError::InvalidOperation(reason)) => {
                problems.push(Problem {
                    text: format!("document {}: {reason}", index + 1),
                    entity_kinds: Vec::new(),
                    relation_kind: None,
                });
            }
            Err(other) => return Err(other),
        }
    }
    if !problems.is_empty() {
        // Returning an error rolls the whole transaction back: nothing of the call is recorded.
        let schema = match enabled_schema(tx, proposal.workspace) {
            Ok((_, schema)) => Some(schema),
            // With no schema that reads, the problems are named without its kinds.
            Err(LedgerError::InvalidOperation(_)) => None,
            Err(other) => return Err(other),
        };
        return Err(invalid(refusal(&problems, schema.as_ref())));
    }
    Ok(ProposalOutcome {
        entities: proposal.entities.len(),
        relations,
        merges,
        no_relations_in: proposal.no_relations_in.clone(),
    })
}

/// Records that the run read document version `source_id` whole and says it states no relation
/// of the enabled schema's kinds (M9 T9.12). Said again by the same run, of the same schema's
/// kinds, it is the same word: only the call's key is kept, with no event. The same call sent
/// again, after its answer was lost, is answered alike whatever became of the document or the
/// schema since; so are its names, its relations and its merges (independent review, findings 3
/// and 5, and its second round).
fn no_relations_in(
    tx: &Transaction<'_>,
    proposal: &KnowledgeProposal,
    source_id: &str,
    twice: bool,
    returned: &mut ReturnedPassages,
    event: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    if twice {
        return Err(invalid(format!("`{source_id}` is named twice")));
    }
    let (workspace, run) = (proposal.workspace.to_string(), proposal.run.to_string());
    let (contradicted, sent_before): (bool, bool) = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM entity_relation_sources rs
                        JOIN entity_relations r ON r.id = rs.relation_version
                        WHERE rs.source_id = ?1 AND r.proposed_by_run = ?2)
             OR EXISTS (SELECT 1 FROM merge_proposal_sources ms
                        JOIN merge_proposals m ON m.id = ms.proposal_id
                        WHERE ms.source_id = ?1 AND m.proposed_by_run = ?2),
                EXISTS (SELECT 1 FROM no_relations_found n
                        WHERE n.source_id = ?1 AND n.run_id = ?2 AND n.workspace_id = ?3
                          AND n.proposal_key = ?4)",
        params![source_id, run, workspace, proposal.key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if sent_before {
        return Ok(());
    }
    if contradicted {
        return Err(invalid(format!(
            "a relation or a merge this run proposed rests on it: `{source_id}` states one"
        )));
    }
    let class = check_read_whole(tx, proposal.workspace, proposal.run, source_id, returned)?;
    let (schema, _) = enabled_schema(tx, proposal.workspace)?;
    let said_before: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM no_relations_found
                        WHERE source_id = ?1 AND run_id = ?2 AND schema_digest = ?3)",
        params![source_id, run, schema],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO no_relations_found (workspace_id, source_id, run_id, data_class,
                                         schema_digest, proposal_key, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            workspace,
            source_id,
            run,
            class.as_str(),
            schema,
            proposal.key,
            now.unix_millis()
        ],
    )?;
    if said_before {
        return Ok(());
    }
    append_with_payload(
        tx,
        event,
        StreamId::Workspace(proposal.workspace),
        "knowledge.no_relations_found",
        &json!({
            "source_id": source_id,
            "run": run,
            "data_class": class.as_str(),
            "schema": schema,
        }),
        now,
    )?;
    Ok(())
}

/// The most characters of one problem: a name or kind the model sent is repeated in it.
const PROBLEM_MAX_CHARS: usize = 160;

/// The characters kept for a list of the schema's kinds, with the words around it: those of a
/// small schema. The lists take what the problems leave, each at least this.
const KINDS_RESERVED_CHARS: usize = 84;

/// The words a refusal's later problems of a kind leave out: the first one said them.
const OF_THE_SCHEMA: &str = " of the enabled schema";

/// What a refusal starts with.
const NOTHING_RECORDED: &str = "nothing was recorded: ";

/// Why one item of a call was refused, and the kinds that item names.
struct Problem<'a> {
    text: String,
    entity_kinds: Vec<&'a String>,
    relation_kind: Option<&'a String>,
}

/// The kinds of a schema that a refusal lists.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kinds {
    Entities,
    Relations,
}

impl Problem<'_> {
    /// Which of the schema's kinds the refused item should have chosen from: decided by the
    /// kinds it names, never by the words of its refusal, which repeat what the run wrote
    /// (independent review of T9.1, finding 6). A relation's own kind is checked first.
    fn undeclared(&self, schema: &KnowledgeSchema) -> Option<Kinds> {
        if self
            .relation_kind
            .is_some_and(|kind| schema.relation_kind(kind).is_none())
        {
            return Some(Kinds::Relations);
        }
        self.entity_kinds
            .iter()
            .any(|kind| schema.entity_kind(kind).is_none())
            .then_some(Kinds::Entities)
    }
}

/// What follows the problems a refusal names, when `left` more are not named.
fn more(left: usize) -> String {
    match left {
        0 => String::new(),
        left => format!("; and {left} more, named once these are fixed"),
    }
}

/// Why nothing of a call was recorded: each problem by its place in the call, as many as fit in
/// [`REFUSAL_MAX_CHARS`], then how many more there are (independent review of T8.6, finding 3).
/// The first item of an entity kind the schema lacks, and the first of a relation kind it lacks,
/// is followed by the schema's kinds, whole, as many as the room left holds ([`listed_kinds`],
/// M9 T9.1); a later one is named in fewer words, so that more of them fit.
fn refusal(problems: &[Problem<'_>], schema: Option<&KnowledgeSchema>) -> String {
    // Each problem named, with the list that follows it.
    let mut named: Vec<(String, Option<Kinds>)> = Vec::new();
    let mut lists: Vec<Kinds> = Vec::new();
    let mut length = NOTHING_RECORDED.len();
    for (index, problem) in problems.iter().enumerate() {
        let separator = if index == 0 { "" } else { "; " };
        let undeclared = schema.and_then(|schema| problem.undeclared(schema));
        let list = undeclared.filter(|kinds| !lists.contains(kinds));
        let text = if undeclared.is_some() && list.is_none() {
            problem.text.replace(OF_THE_SCHEMA, "")
        } else {
            problem.text.clone()
        };
        let text = format!("{separator}{}", cut(&text, PROBLEM_MAX_CHARS));
        let reserve = more(problems.len() - index - 1).len()
            + (lists.len() + usize::from(list.is_some())) * KINDS_RESERVED_CHARS;
        let longer = length + text.chars().count();
        if index > 0 && longer + reserve > REFUSAL_MAX_CHARS {
            break;
        }
        length = longer;
        lists.extend(list);
        named.push((text, list));
    }
    let after = more(problems.len() - named.len());
    let mut room = REFUSAL_MAX_CHARS.saturating_sub(length + after.len());
    let mut lists_left = lists.len();
    let mut refusal = String::from(NOTHING_RECORDED);
    for (text, list) in named {
        refusal.push_str(&text);
        let (Some(list), Some(schema)) = (list, schema) else {
            continue;
        };
        lists_left -= 1;
        let (before, kinds) = match list {
            Kinds::Entities => (" (entity kinds: ", schema.entity_kind_names()),
            Kinds::Relations => (" (relation kinds: ", schema.relation_kind_names()),
        };
        let others = lists_left * KINDS_RESERVED_CHARS;
        let listed = listed_kinds(&kinds, room.saturating_sub(others + before.len() + 1));
        room = room.saturating_sub(before.len() + listed.chars().count() + 1);
        refusal.push_str(&format!("{before}{listed})"));
    }
    refusal + &after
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
/// exist, so that the answer tells the run nothing above its class; when the enabled schema does
/// not declare its kind, that is what is wrong.
fn entity_named(
    tx: &Transaction<'_>,
    workspace: WorkspaceId,
    schema: &KnowledgeSchema,
    named: &NamedEntity,
    in_call: &BTreeMap<(String, String), String>,
    ceiling: Option<DataClass>,
) -> Result<String, LedgerError> {
    let normalized = normalize_entity_name(&named.name);
    if let Some(entity) = in_call.get(&(named.kind.clone(), normalized.clone())) {
        return Ok(entity.clone());
    }
    let missing = || {
        if schema.entity_kind(&named.kind).is_none() {
            return invalid(not_an_entity_kind(&repeated(&named.kind)));
        }
        invalid(format!(
            "no entity `{}` of kind {}: propose it in the same call",
            repeated(named.name.trim()),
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
    let (_, schema) = enabled_schema(tx, proposal.workspace)?;
    if schema.relation_kind(&relation.kind).is_none() {
        return Err(invalid(not_a_relation_kind(&repeated(&relation.kind))));
    }
    let end = |end| entity_named(tx, proposal.workspace, &schema, end, in_call, ceiling);
    let (from, to) = (end(&relation.from), end(&relation.to));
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
    let (digest, schema) = enabled_schema(tx, proposal.workspace)?;
    let end = |end| entity_named(tx, proposal.workspace, &schema, end, in_call, ceiling);
    let (one, other) = (end(&merge.one), end(&merge.other));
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
