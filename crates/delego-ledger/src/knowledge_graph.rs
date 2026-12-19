//! The entity layer read as a graph (M8 T8.8; ADR-035, 7 and 8): an entity's neighbourhood, as
//! `graph.neighbours` gives it to a run, and the chain of impact Core computes from an entity, as
//! `graph.impact` gives it.
//!
//! Invariants protected here:
//! - Only the reader's workspace is read: an entity of another workspace reads as none, so its
//!   existence is not revealed.
//! - A reader sees a relation only when its class is at most the reader's and both its ends are
//!   visible, and an entity only through its names at most that class (`knowledge_read`). Nothing
//!   SECRET is ever an entity, a name or a relation, and the classes read never include SECRET.
//!   A relation the reader may not see is never a path either: nothing is reached through it.
//! - Merges are read through: an entity merged into another is read as the one kept, with the
//!   relations of both.
//! - A chain of impact rests only on SOURCE and CONFIRMED relations, in the direction the enabled
//!   schema declares for each kind. An INFERRED relation is only ever apart, never a step.
//! - Every answer is bounded: a neighbourhood by 3 steps and 50 relations, a chain by
//!   [`IMPACT_ENTITIES_MAX`] entities, [`IMPACT_RELATIONS_MAX`] relations and [`IMPACT_GAPS_MAX`]
//!   gaps; a larger chain is refused whole, never cut, since an answer must be checked against
//!   all of it.

use crate::events::LedgerError;
use crate::knowledge::{Tier, invalid, normalize_entity_name};
use crate::knowledge_read::{
    EntityRecord, EntityRelationRecord, VersionsShown, enabled_knowledge_schema, entity_record,
    entity_visible, members, names_visible, of_workspace, read_relation_shown, resolve,
    visible_classes,
};
use crate::knowledge_schema::{End, Impact, KnowledgeSchema, refusal_naming, repeated};
use delego_domain::{DataClass, WorkspaceId};
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// The most steps a neighbourhood reaches.
pub const NEIGHBOURS_STEPS_MAX: u32 = 3;
/// The most relations one neighbourhood gives; `more` says there were more.
pub const NEIGHBOURS_MAX: usize = 50;
/// The most entities a chain of impact holds, its start included.
pub const IMPACT_ENTITIES_MAX: usize = 200;
/// The most relations a chain of impact uses and keeps apart, together.
pub const IMPACT_RELATIONS_MAX: usize = 400;
/// The most gaps a chain of impact names: as many as an answer's check accepts (`delego-skills`;
/// independent review of T8.8, finding 3).
pub const IMPACT_GAPS_MAX: usize = 400;

/// What a reader asks of an entity's neighbourhood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeighboursQuery {
    pub workspace: WorkspaceId,
    /// The reader's data class: the run's.
    pub ceiling: DataClass,
    pub start: String,
    /// 1 to [`NEIGHBOURS_STEPS_MAX`].
    pub steps: u32,
    /// The relation kinds to read and follow, in any ASCII case; empty for every kind.
    pub kinds: Vec<String>,
    /// The tiers to read and follow; empty for every tier.
    pub tiers: Vec<Tier>,
}

/// A relation of a neighbourhood and how many steps it is from the start: 1 for the start's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbour {
    pub relation: EntityRelationRecord,
    pub steps: u32,
}

/// An entity's neighbourhood, nearest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbourhood {
    pub start: EntityRecord,
    pub relations: Vec<Neighbour>,
    /// Every other end of `relations`, as the reader sees it.
    pub entities: Vec<EntityRecord>,
    /// More relations were within the steps than [`NEIGHBOURS_MAX`].
    pub more: bool,
}

/// A relation of a chain of impact. `affects` is the end that is affected when the other fails,
/// for a dependency; `None` for a relation that names what an answer lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImpactRelation {
    pub relation: EntityRelationRecord,
    pub affects: Option<String>,
}

/// An entity a failure of the start affects, at its fewest steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AffectedEntity {
    pub entity: EntityRecord,
    pub steps: u32,
}

/// An entity an answer lists (a supplier, a contract, a person responsible) and the entities of
/// the chain it is listed for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedEntity {
    pub entity: EntityRecord,
    pub listed_for: Vec<String>,
}

/// An entity of the chain with none of a relation its kind is expected to have.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImpactGap {
    pub entity: String,
    pub missing: String,
}

/// The chain of impact from an entity, as Core computes it (ADR-035, 8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImpactChain {
    pub start: EntityRecord,
    /// By id.
    pub affected: Vec<AffectedEntity>,
    /// By id.
    pub listed: Vec<ListedEntity>,
    /// The SOURCE and CONFIRMED relations the chain and its lists rest on, by id.
    pub relations: Vec<ImpactRelation>,
    /// The INFERRED relations that would add to the answer if they were confirmed, by id.
    pub inferred_apart: Vec<ImpactRelation>,
    /// By entity, then kind.
    pub gaps: Vec<ImpactGap>,
    /// The most dependencies between the start and an affected entity.
    pub steps: u32,
    /// The schema whose kinds and directions computed it.
    pub schema_digest: String,
}

/// A current relation as the graph reads it: its ends as the entities they are read as.
#[derive(Clone, Debug)]
struct Edge {
    id: String,
    kind: String,
    from: String,
    to: String,
    tier: Tier,
}

/// A current relation's row, before its ends are read through merges.
struct StoredEdge {
    id: String,
    kind: String,
    from: String,
    to: String,
    tier: String,
    class: String,
    created_at: i64,
}

/// One reader's walk through the records: its workspace, its class, and what it has read.
struct Graph<'c> {
    connection: &'c Connection,
    workspace: String,
    ceiling: DataClass,
    classes: Vec<&'static str>,
    resolved: HashMap<String, String>,
    visible: HashMap<String, bool>,
}

impl<'c> Graph<'c> {
    fn new(connection: &'c Connection, workspace: WorkspaceId, ceiling: DataClass) -> Self {
        Graph {
            connection,
            workspace: workspace.to_string(),
            ceiling,
            classes: visible_classes(ceiling),
            resolved: HashMap::new(),
            visible: HashMap::new(),
        }
    }

    /// The entity `id` is read as, after merges.
    fn resolve(&mut self, id: &str) -> Result<String, LedgerError> {
        if let Some(found) = self.resolved.get(id) {
            return Ok(found.clone());
        }
        let found = resolve(self.connection, id)?;
        self.resolved.insert(id.to_string(), found.clone());
        Ok(found)
    }

    /// Whether the reader may see entity `id` (resolved): through a name at most its class.
    fn visible(&mut self, id: &str) -> Result<bool, LedgerError> {
        if let Some(found) = self.visible.get(id) {
            return Ok(*found);
        }
        let found = entity_visible(self.connection, id, self.ceiling)?;
        self.visible.insert(id.to_string(), found);
        Ok(found)
    }

    /// The current relations of the entity read as `entity` (resolved and visible) that the reader
    /// may see, of `kinds` and `tiers` when given, oldest first, skipping those in `skip`. At
    /// most `want` when given: a neighbourhood stops reading once it has enough.
    ///
    /// Each end is read through its own index, one entity at a time (an `OR` of the two ends
    /// made SQLite read every relation of the workspace: T8.8's measurement).
    fn edges(
        &mut self,
        entity: &str,
        kinds: &[String],
        tiers: &[Tier],
        skip: &BTreeSet<String>,
        want: Option<usize>,
    ) -> Result<Vec<Edge>, LedgerError> {
        let mut stored: Vec<StoredEdge> = Vec::new();
        for member in members(self.connection, entity)? {
            for sql in [
                "SELECT id, kind, from_entity, to_entity, tier, data_class, created_at
                 FROM entity_relations
                 WHERE workspace_id = ?1 AND from_entity = ?2 AND status = 'CURRENT'",
                "SELECT id, kind, from_entity, to_entity, tier, data_class, created_at
                 FROM entity_relations
                 WHERE workspace_id = ?1 AND to_entity = ?2 AND status = 'CURRENT'",
            ] {
                let mut statement = self.connection.prepare_cached(sql)?;
                let rows = statement.query_map(params![self.workspace, member], |row| {
                    Ok(StoredEdge {
                        id: row.get(0)?,
                        kind: row.get(1)?,
                        from: row.get(2)?,
                        to: row.get(3)?,
                        tier: row.get(4)?,
                        class: row.get(5)?,
                        created_at: row.get(6)?,
                    })
                })?;
                for row in rows {
                    stored.push(row?);
                }
            }
        }
        stored.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        stored.dedup_by(|a, b| a.id == b.id);
        let mut edges = Vec::new();
        for edge in stored {
            if want.is_some_and(|want| edges.len() >= want) {
                break;
            }
            let tier =
                Tier::parse(&edge.tier).ok_or_else(|| invalid("a stored relation's tier"))?;
            let wanted = self.classes.contains(&edge.class.as_str())
                && (kinds.is_empty() || kinds.contains(&edge.kind))
                && (tiers.is_empty() || tiers.contains(&tier))
                && !skip.contains(&edge.id);
            if !wanted {
                continue;
            }
            let from = self.resolve(&edge.from)?;
            let to = self.resolve(&edge.to)?;
            // Both ends visible: a relation the reader may not see is not a path to its other end.
            if from == to || !self.visible(&from)? || !self.visible(&to)? {
                continue;
            }
            edges.push(Edge {
                id: edge.id,
                kind: edge.kind,
                from,
                to,
                tier,
            });
        }
        Ok(edges)
    }

    /// The full record of relation version `id`, as stored, with only the newer versions of its
    /// documents the reader may read (independent review of T8.8, finding 2).
    fn relation(&self, id: &str) -> Result<EntityRelationRecord, LedgerError> {
        read_relation_shown(self.connection, id, VersionsShown::Within(self.ceiling))?
            .map(|(record, _)| record)
            .ok_or_else(|| invalid("a relation read a moment ago is gone"))
    }

    /// Entity `id` (resolved) as the reader sees it.
    fn entity(&self, id: &str) -> Result<EntityRecord, LedgerError> {
        entity_record(self.connection, id, self.ceiling)?
            .ok_or_else(|| invalid("an entity read a moment ago is not visible"))
    }

    /// The start: an entity of the workspace the reader may see, read as the one kept.
    fn start(&mut self, workspace: WorkspaceId, id: &str) -> Result<Option<String>, LedgerError> {
        if !of_workspace(self.connection, workspace, id)? {
            return Ok(None);
        }
        let resolved = self.resolve(id)?;
        if !self.visible(&resolved)? {
            return Ok(None);
        }
        Ok(Some(resolved))
    }
}

/// The entity of `workspace` of `kind` whose name normalizes as `name` does (ADR-035, 3), read
/// as the one kept, when the reader of `ceiling` may see that name. `None` otherwise.
pub fn knowledge_entity_named(
    connection: &Connection,
    workspace: WorkspaceId,
    kind: &str,
    name: &str,
    ceiling: DataClass,
) -> Result<Option<String>, LedgerError> {
    let normalized = normalize_entity_name(name);
    let found: Option<String> = connection
        .query_row(
            "SELECT id FROM entities WHERE workspace_id = ?1 AND kind = ?2 AND normalized_name = ?3",
            params![workspace.to_string(), kind, normalized],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = found else {
        return Ok(None);
    };
    // A reader names an entity only by a name it may see: the entity that holds the name has a
    // statement of it at most the reader's class.
    if !names_visible(connection, &id, ceiling)? {
        return Ok(None);
    }
    Ok(Some(resolve(connection, &id)?))
}

/// The relation kinds `kinds` names, as the enabled schema writes them, read in any ASCII case;
/// one it does not declare is refused with the schema's relation kinds (M9 T9.1).
fn declared_kinds(schema: &KnowledgeSchema, kinds: &[String]) -> Result<Vec<String>, LedgerError> {
    kinds
        .iter()
        .map(|kind| match schema.relation_kind_written(kind) {
            Some(declared) => Ok(declared.kind.clone()),
            None => Err(invalid(refusal_naming(
                &format!(
                    "`{}` is not a relation kind of the enabled knowledge schema: its relation \
                     kinds are ",
                    repeated(kind)
                ),
                &schema.relation_kind_names(),
                "",
            ))),
        })
        .collect()
}

/// The relations of entity `query.start` up to `query.steps` away, of the kinds and tiers asked
/// for, nearest first: at most [`NEIGHBOURS_MAX`], with `more` when there were more (ADR-035,
/// 7). A path follows only relations of those kinds and tiers that the reader may see. `None`
/// for an entity of another workspace or one the reader may not see.
pub fn knowledge_neighbours(
    connection: &Connection,
    query: &NeighboursQuery,
) -> Result<Option<Neighbourhood>, LedgerError> {
    if query.steps == 0 || query.steps > NEIGHBOURS_STEPS_MAX {
        return Err(invalid(format!(
            "a neighbourhood reaches 1 to {NEIGHBOURS_STEPS_MAX} steps"
        )));
    }
    let kinds = if query.kinds.is_empty() {
        Vec::new()
    } else {
        let Some(schema) = enabled_knowledge_schema(connection, query.workspace)? else {
            return Err(invalid("no knowledge schema is enabled in this workspace"));
        };
        declared_kinds(&schema.schema, &query.kinds)?
    };
    let mut graph = Graph::new(connection, query.workspace, query.ceiling);
    let Some(start) = graph.start(query.workspace, &query.start)? else {
        return Ok(None);
    };
    let mut distance: BTreeMap<String, u32> = BTreeMap::from([(start.clone(), 0)]);
    let mut frontier = vec![start.clone()];
    let mut found: Vec<(Edge, u32)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut more = false;
    'steps: for step in 1..=query.steps {
        let mut next = Vec::new();
        for entity in &frontier {
            // One more than fits says that there are more.
            let want = NEIGHBOURS_MAX + 1 - found.len();
            let edges = graph.edges(entity, &kinds, &query.tiers, &seen, Some(want))?;
            for edge in edges {
                seen.insert(edge.id.clone());
                for end in [&edge.from, &edge.to] {
                    if !distance.contains_key(end) {
                        distance.insert(end.clone(), step);
                        next.push(end.clone());
                    }
                }
                found.push((edge, step));
                if found.len() > NEIGHBOURS_MAX {
                    found.truncate(NEIGHBOURS_MAX);
                    more = true;
                    break 'steps;
                }
            }
        }
        frontier = next;
    }
    let mut relations = Vec::new();
    let mut ends: BTreeSet<String> = BTreeSet::new();
    for (edge, steps) in found {
        ends.insert(edge.from.clone());
        ends.insert(edge.to.clone());
        let mut relation = graph.relation(&edge.id)?;
        // Its ends as this walk read them, the same merges.
        relation.from = edge.from;
        relation.to = edge.to;
        relations.push(Neighbour { relation, steps });
    }
    ends.remove(&start);
    let entities = ends
        .iter()
        .map(|id| graph.entity(id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(Neighbourhood {
        start: graph.entity(&start)?,
        relations,
        entities,
        more,
    }))
}

/// For a relation of `kind`, the end its schema's direction affects when the other end, the
/// cause, fails: `(cause, effect)`. `None` for a kind that is not a dependency.
fn dependency(schema: &KnowledgeSchema, edge: &Edge) -> Option<(String, String)> {
    match schema.relation_kind(&edge.kind)?.impact? {
        Impact::ToAffectsFrom => Some((edge.to.clone(), edge.from.clone())),
        Impact::FromAffectsTo => Some((edge.from.clone(), edge.to.clone())),
    }
}

/// For a relation of a kind whose `answer_lists` names an end: `(subject, listed)`, the entity
/// of the chain it is listed for and the entity listed. `None` for any other kind.
fn listing(schema: &KnowledgeSchema, edge: &Edge) -> Option<(String, String)> {
    match schema.relation_kind(&edge.kind)?.answer_lists? {
        End::To => Some((edge.from.clone(), edge.to.clone())),
        End::From => Some((edge.to.clone(), edge.from.clone())),
    }
}

/// Whether the reader knows entity `start` (resolved and visible) only from proposals: none of
/// its names' statements the reader may see was imported (SOURCE), and no current SOURCE or
/// CONFIRMED relation the reader may see joins it (M8 T8.9's live run; Silviu, 14 Dec 2026).
///
/// Invariant: no chain of impact starts from such an entity. A wrong proposal makes one (a
/// rejected "StockPilot SUPPORTS Label Printing" left a PROCESS named Label Printing), and a
/// chain from it says that nothing is affected, which no one stated. A name the person confirmed
/// is confirmed with its relation (ADR-035, 2), so it counts through that relation while it is
/// current, and no longer once the person rejected or corrected it (T8.9's independent review,
/// finding 1). A correction may join a CONFIRMED relation to an entity whose names stay
/// proposed: the person stated it, so it is a start. Only what the reader may see is read, so
/// the answer tells nothing above its class.
fn known_only_from_proposals(graph: &mut Graph<'_>, start: &str) -> Result<bool, LedgerError> {
    let imported = graph
        .entity(start)?
        .names
        .iter()
        .flat_map(|name| &name.statements)
        .any(|statement| matches!(statement.tier, Tier::Source));
    if imported {
        return Ok(false);
    }
    let stated = graph.edges(
        start,
        &[],
        &[Tier::Source, Tier::Confirmed],
        &BTreeSet::new(),
        Some(1),
    )?;
    Ok(stated.is_empty())
}

/// Whether the reader of `ceiling` knows entity `id` of `workspace`, read through merges, by more
/// than proposals, as recorded now: whether a chain of impact may start from it
/// ([`known_only_from_proposals`]). `false` for an entity of another workspace or one the reader
/// may not see. An impact answer's check asks it (M9 T9.1).
pub fn knowledge_known(
    connection: &Connection,
    workspace: WorkspaceId,
    id: &str,
    ceiling: DataClass,
) -> Result<bool, LedgerError> {
    let mut graph = Graph::new(connection, workspace, ceiling);
    let Some(id) = graph.start(workspace, id)? else {
        return Ok(false);
    };
    Ok(!known_only_from_proposals(&mut graph, &id)?)
}

/// The workspace and data class run `run` reads the entity layer with: its own, never SECRET
/// (ADR-035, 5). `None` when there is no such run, or it records no class.
pub fn knowledge_reader_of(
    connection: &Connection,
    run: &str,
) -> Result<Option<(WorkspaceId, DataClass)>, LedgerError> {
    let found: Option<(String, Option<String>)> = connection
        .query_row(
            "SELECT t.workspace_id, json_extract(r.pinned_config_json, '$.data_class')
             FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
            params![run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.and_then(|(workspace, class)| {
        let class = class.as_deref().and_then(DataClass::parse)?;
        Some((workspace.parse().ok()?, class.min(DataClass::Confidential)))
    }))
}

fn too_large() -> LedgerError {
    invalid(format!(
        "this chain of impact reaches more than {IMPACT_ENTITIES_MAX} entities or uses more than \
         {IMPACT_RELATIONS_MAX} relations: ask from an entity further down the chain"
    ))
}

fn too_many_gaps() -> LedgerError {
    invalid(format!(
        "this chain of impact has more than {IMPACT_GAPS_MAX} gaps: ask from an entity further \
         down the chain"
    ))
}

/// The chain's entities: each at its fewest steps from the start, and every relation of each
/// the reader may see, read once.
struct Walked {
    steps: BTreeMap<String, u32>,
    edges_of: BTreeMap<String, Vec<Edge>>,
}

/// Whether a relation may be a step of a chain, or what it lists be counted: SOURCE and
/// CONFIRMED only, never INFERRED (ADR-035, 8).
fn counted(edge: &Edge) -> bool {
    matches!(edge.tier, Tier::Source | Tier::Confirmed)
}

/// Breadth first from `start` over the counted dependencies, each in its kind's direction:
/// each entity at its fewest steps. Refused past [`IMPACT_ENTITIES_MAX`] entities.
fn walk_chain(
    graph: &mut Graph<'_>,
    schema: &KnowledgeSchema,
    start: &str,
) -> Result<Walked, LedgerError> {
    let none = BTreeSet::new();
    let mut steps: BTreeMap<String, u32> = BTreeMap::from([(start.to_string(), 0)]);
    let mut edges_of: BTreeMap<String, Vec<Edge>> = BTreeMap::new();
    let mut queue = VecDeque::from([start.to_string()]);
    while let Some(cause) = queue.pop_front() {
        let edges = graph.edges(&cause, &[], &[], &none, None)?;
        for edge in edges.iter().filter(|edge| counted(edge)) {
            let Some((from, effect)) = dependency(schema, edge) else {
                continue;
            };
            if from != cause || steps.contains_key(&effect) {
                continue;
            }
            steps.insert(effect.clone(), steps[&cause] + 1);
            if steps.len() > IMPACT_ENTITIES_MAX {
                return Err(too_large());
            }
            queue.push_back(effect);
        }
        edges_of.insert(cause, edges);
    }
    Ok(Walked { steps, edges_of })
}

/// What a relation of an entity of the chain is to the chain. A kind is a dependency or listed,
/// never both (`knowledge_schema`).
enum Role {
    /// A dependency whose cause is the entity: it affects this entity.
    Cause(String),
    /// A relation of a kind an answer lists, for the entity: it lists this entity.
    Subject(String),
}

/// What `edge` is to the chain's `entity`, or `None` when it is neither: a dependency of which
/// the entity is the effect, or a relation of a kind that is neither.
fn role(schema: &KnowledgeSchema, entity: &str, edge: &Edge) -> Option<Role> {
    if let Some((cause, effect)) = dependency(schema, edge)
        && cause == entity
    {
        return Some(Role::Cause(effect));
    }
    if let Some((subject, listed)) = listing(schema, edge)
        && subject == entity
    {
        return Some(Role::Subject(listed));
    }
    None
}

/// What the chain uses, keeps apart and lists, from the relations of each of its entities.
#[derive(Default)]
struct Uses {
    /// The counted relations the chain uses, by id: a dependency with the entity it affects,
    /// a listed relation with `None`.
    used: BTreeMap<String, Option<String>>,
    /// The INFERRED relations that would add to it, likewise.
    apart: BTreeMap<String, Option<String>>,
    /// Each listed entity, with the entities of the chain it is listed for.
    listed: BTreeMap<String, BTreeSet<String>>,
    /// Each relation's ends as read through merges: what the chain was computed on.
    ends: BTreeMap<String, (String, String)>,
}

fn uses_of(schema: &KnowledgeSchema, walked: &Walked) -> Uses {
    let mut uses = Uses::default();
    for (entity, edges) in &walked.edges_of {
        for edge in edges {
            let Some(role) = role(schema, entity, edge) else {
                continue;
            };
            uses.ends
                .insert(edge.id.clone(), (edge.from.clone(), edge.to.clone()));
            let affects = match &role {
                Role::Cause(effect) => Some(effect.clone()),
                Role::Subject(_) => None,
            };
            if !counted(edge) {
                uses.apart.insert(edge.id.clone(), affects);
                continue;
            }
            uses.used.insert(edge.id.clone(), affects);
            if let Role::Subject(listed) = role {
                uses.listed
                    .entry(listed)
                    .or_default()
                    .insert(entity.clone());
            }
        }
    }
    uses
}

/// The gaps: for each entity of the chain, each relation kind its kind expects (ADR-035, 11)
/// of which no counted relation of it is there, at either end.
fn gaps_of(
    graph: &Graph<'_>,
    schema: &KnowledgeSchema,
    walked: &Walked,
) -> Result<BTreeSet<ImpactGap>, LedgerError> {
    let mut gaps = BTreeSet::new();
    for (entity, edges) in &walked.edges_of {
        let kind = graph.entity(entity)?.kind;
        let expects = schema
            .entity_kind(&kind)
            .map(|declared| declared.expects.clone())
            .unwrap_or_default();
        for wanted in expects {
            let known = edges
                .iter()
                .any(|edge| counted(edge) && edge.kind == wanted);
            if !known {
                gaps.insert(ImpactGap {
                    entity: entity.clone(),
                    missing: wanted,
                });
            }
        }
    }
    Ok(gaps)
}

/// The relations `ids` as stored, each with the entity it affects and its ends as the chain
/// read them through merges.
fn impact_relations(
    graph: &Graph<'_>,
    ids: BTreeMap<String, Option<String>>,
    ends: &BTreeMap<String, (String, String)>,
) -> Result<Vec<ImpactRelation>, LedgerError> {
    ids.into_iter()
        .map(|(id, affects)| {
            let mut relation = graph.relation(&id)?;
            if let Some((from, to)) = ends.get(&id) {
                relation.from = from.clone();
                relation.to = to.clone();
            }
            Ok(ImpactRelation { relation, affects })
        })
        .collect()
}

/// The chain of impact from entity `start` of `workspace`, as a reader of `ceiling` may read it
/// (ADR-035, 8), with the knowledge schema enabled now:
///
/// - **affected**: what depends on the start, over SOURCE and CONFIRMED relations, each kind in
///   the direction the schema declares, at its fewest steps;
/// - **listed**: what the schema's `answer_lists` gives for the start and every affected entity;
/// - **relations**: the relations it used, each dependency with the end it affects;
/// - **inferred apart**: the INFERRED relations that would add to the answer if confirmed, a
///   dependency whose cause is in the chain or a listed relation of an entity of the chain;
/// - **gaps**: an entity of the chain with no SOURCE or CONFIRMED relation of a kind its kind
///   expects.
///
/// `None` for an entity of another workspace or one the reader may not see. Refused when no
/// schema is enabled, when the reader knows the start only from proposals
/// ([`known_only_from_proposals`]), and when the chain is larger than an answer holds.
pub fn knowledge_impact(
    connection: &Connection,
    workspace: WorkspaceId,
    start: &str,
    ceiling: DataClass,
) -> Result<Option<ImpactChain>, LedgerError> {
    let Some(enabled) = enabled_knowledge_schema(connection, workspace)? else {
        return Err(invalid("no knowledge schema is enabled in this workspace"));
    };
    let schema = &enabled.schema;
    let mut graph = Graph::new(connection, workspace, ceiling);
    let Some(start) = graph.start(workspace, start)? else {
        return Ok(None);
    };
    if known_only_from_proposals(&mut graph, &start)? {
        return Err(invalid(refusal_naming(
            &format!(
                "no chain of impact starts from this {}: no name of it that this reader may see \
                 was imported, and no relation of it that this reader may see is imported or \
                 confirmed now. The entity asked about may be of another kind (the entity kinds \
                 are ",
                graph.entity(&start)?.kind
            ),
            &schema.entity_kind_names(),
            ")",
        )));
    }
    let walked = walk_chain(&mut graph, schema, &start)?;
    let uses = uses_of(schema, &walked);
    if uses.used.len() + uses.apart.len() > IMPACT_RELATIONS_MAX {
        return Err(too_large());
    }
    let gaps = gaps_of(&graph, schema, &walked)?;
    if gaps.len() > IMPACT_GAPS_MAX {
        return Err(too_many_gaps());
    }
    let affected = walked
        .steps
        .iter()
        .filter(|(id, _)| **id != start)
        .map(|(id, steps)| {
            Ok(AffectedEntity {
                entity: graph.entity(id)?,
                steps: *steps,
            })
        })
        .collect::<Result<Vec<_>, LedgerError>>()?;
    let listed = uses
        .listed
        .into_iter()
        .map(|(id, listed_for)| {
            Ok(ListedEntity {
                entity: graph.entity(&id)?,
                listed_for: listed_for.into_iter().collect(),
            })
        })
        .collect::<Result<Vec<_>, LedgerError>>()?;
    Ok(Some(ImpactChain {
        start: graph.entity(&start)?,
        steps: walked.steps.values().copied().max().unwrap_or(0),
        affected,
        listed,
        relations: impact_relations(&graph, uses.used, &uses.ends)?,
        inferred_apart: impact_relations(&graph, uses.apart, &uses.ends)?,
        gaps: gaps.into_iter().collect(),
        schema_digest: enabled.digest,
    }))
}

/// The origin and version of each document version of `workspace` in `ids`, by id: how a tool
/// names to a model the documents a relation rests on (ADR-035, 7). Only the reader's workspace
/// is read, and only versions at most the reader's class (`ceiling`, never SECRET); any other id
/// is left out (independent review of T8.8, finding 2, as a second guard).
pub fn knowledge_source_versions(
    connection: &Connection,
    workspace: WorkspaceId,
    ids: &BTreeSet<String>,
    ceiling: DataClass,
) -> Result<BTreeMap<String, (String, u32)>, LedgerError> {
    let classes = visible_classes(ceiling);
    let mut statement = connection.prepare_cached(
        "SELECT origin, version, data_class FROM sources WHERE id = ?1 AND workspace_id = ?2",
    )?;
    let mut found = BTreeMap::new();
    for id in ids {
        let row: Option<(String, i64, String)> = statement
            .query_row(params![id, workspace.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        if let Some((origin, version, class)) = row {
            if !classes.contains(&class.as_str()) {
                continue;
            }
            let version = u32::try_from(version).map_err(|_| invalid("a stored version"))?;
            found.insert(id.clone(), (origin, version));
        }
    }
    Ok(found)
}
