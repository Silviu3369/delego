//! The entity layer read as a graph, for a model (M8 T8.8; ADR-035, 7 and 8):
//!
//! - `graph.neighbours` (R1, local): an entity's relations up to 3 steps away, of the kinds and
//!   tiers asked for, at most 50 nearest first, with `more` when there were more.
//! - `graph.impact` (R1, local): the chain of impact Core computes from an entity: what depends
//!   on it over SOURCE and CONFIRMED relations, what an answer lists for the chain, the gaps, the
//!   INFERRED relations apart and the relations whose source changed since. The model explains
//!   it; the answer's check by code (`delego-skills`) refuses any difference from it. No chain
//!   starts from an entity the run knows only from proposals: the ledger refuses it with its
//!   kind and the schema's entity kinds (M8 T8.9's live run).
//!
//! Invariants protected here:
//! - Both read only the run's workspace, at most the run's data class, never SECRET: the ledger
//!   filters every relation, entity and name (`delego_ledger::knowledge_graph`). Nothing in the
//!   arguments widens that. An entity the run may not see answers as one that does not exist.
//! - An entity is named by its id or by its kind and a name the run may see; nothing else is read.
//!   The kind is the enabled schema's, written in any case (M8 T8.9's live run: a model writes
//!   it as the question does); a refusal names the schema's entity kinds, also of a call that
//!   names the entity neither by its id alone nor by a kind and a name (as when a question
//!   writes no kind).
//! - Documents are named as Delego names them to models: by file name and version, never a local
//!   path ([`origin_for_model`]).
//! - Every answer is bounded: by the ledger's limits, and by [`GRAPH_ANSWER_MAX_BYTES`], so the
//!   whole answer is recorded with the run and the answer's check reads all of it.
//! - A read changes nothing: a failure to read is never ambiguous.

use super::{Builtins, descriptor, off_thread, origin_for_model};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{DataClass, SideEffectClass, WorkspaceId};
use delego_ledger::{
    At, ENTITY_NAME_MAX_CHARS, EntityRecord, EntityRelationRecord, ImpactChain, LedgerError,
    NEIGHBOURS_STEPS_MAX, Neighbourhood, NeighboursQuery, Tier, enabled_knowledge_schema,
    knowledge_entity_named, knowledge_impact, knowledge_neighbours, knowledge_source_versions,
};
use delego_storage::rusqlite::{Connection, Transaction};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The largest answer either tool gives, in bytes of JSON: well within what the dispatcher
/// records whole with the run (`Limits::max_receipt_bytes`).
pub const GRAPH_ANSWER_MAX_BYTES: usize = 128 * 1024;
/// The longest kind name a call may give; the schema's own kinds are shorter.
const KIND_MAX_CHARS: u64 = 100;
/// The most relation kinds one call may ask for.
const KINDS_MAX: u64 = 30;

/// Where an entity is named in a call: its id, or its kind and a name.
fn entity_properties() -> serde_json::Map<String, Value> {
    let mut properties = serde_json::Map::new();
    properties.insert(
        "entity_id".to_string(),
        json!({"type": "string", "minLength": 1, "maxLength": 100}),
    );
    properties.insert(
        "kind".to_string(),
        json!({"type": "string", "minLength": 1, "maxLength": KIND_MAX_CHARS}),
    );
    properties.insert(
        "name".to_string(),
        json!({"type": "string", "minLength": 1, "maxLength": ENTITY_NAME_MAX_CHARS}),
    );
    properties
}

/// The entity a call names, as the run may read it, read as the one kept after merges.
fn start_of(
    reader: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    arguments: &Value,
) -> Result<String, ToolFailure> {
    let id = arguments["entity_id"].as_str();
    let kind = arguments["kind"].as_str();
    let name = arguments["name"].as_str();
    match (id, kind, name) {
        (Some(id), None, None) => Ok(id.to_string()),
        (None, Some(kind), Some(name)) => {
            let kinds = entity_kinds(reader, workspace)?;
            let declared = declared_kind(kind, &kinds)?;
            knowledge_entity_named(reader, workspace, &declared, name, ceiling)
                .map_err(read_failure)?
                .ok_or_else(|| {
                    ToolFailure::Definite(format!(
                        "no {declared} named `{name}` that this task may read: check the name \
                         and the kind (the entity kinds are {})",
                        kinds.join(", ")
                    ))
                })
        }
        // Neither an id alone nor a kind and a name, as when a question writes no kind ("If
        // Backup Manager is down"): the refusal names the kinds the model may choose from.
        // Invariant: its text depends only on the workspace's enabled schema, never on the id or
        // name given, so it tells nothing about any entity. Such a call can never succeed, so it
        // is refused definitely, without the kinds when the schema cannot be read just now.
        _ => {
            const HOW: &str = "name the entity by `entity_id`, or by `kind` and `name`";
            match entity_kinds(reader, workspace) {
                Ok(kinds) => Err(ToolFailure::Definite(format!(
                    "{HOW} (the entity kinds are {})",
                    kinds.join(", ")
                ))),
                Err(ToolFailure::Transient(_)) => Err(ToolFailure::Definite(HOW.to_string())),
                Err(refusal) => Err(refusal),
            }
        }
    }
}

/// The entity kinds of the workspace's enabled schema, in the order it declares them. The
/// schema is not secret: any run may read it (`knowledge.schema`).
fn entity_kinds(reader: &Connection, workspace: WorkspaceId) -> Result<Vec<String>, ToolFailure> {
    let enabled = enabled_knowledge_schema(reader, workspace).map_err(read_failure)?;
    let Some(enabled) = enabled else {
        return Err(ToolFailure::Definite(
            "no knowledge schema is enabled in this workspace".to_string(),
        ));
    };
    Ok(enabled
        .schema
        .entity_kinds
        .iter()
        .map(|declared| declared.kind.clone())
        .collect())
}

/// The schema's kind that `kind` names. A schema's kinds are upper-case letters, digits and `_`
/// only (`delego_ledger::parse_knowledge_schema`), so a kind written in another case, as a
/// question writes it ("server"), can mean only the one it upper-cases to. Matching it changes
/// only which kind is looked up: what the run may read is still the ledger's to decide.
fn declared_kind(kind: &str, kinds: &[String]) -> Result<String, ToolFailure> {
    let upper = kind.to_ascii_uppercase();
    if kinds.contains(&upper) {
        return Ok(upper);
    }
    Err(ToolFailure::Definite(format!(
        "`{kind}` is not an entity kind of the enabled knowledge schema: its entity kinds are {}",
        kinds.join(", ")
    )))
}

/// A refusal is the model's to correct; anything else is a read that may work again.
fn read_failure(error: LedgerError) -> ToolFailure {
    match error {
        LedgerError::InvalidOperation(reason) => ToolFailure::Definite(reason),
        other => ToolFailure::Transient(other.to_string()),
    }
}

fn not_found(id: &str) -> ToolFailure {
    ToolFailure::Definite(format!(
        "no entity `{id}` in this workspace that this task may read"
    ))
}

/// An entity as a model is told it: its id, its kind and the names the run may see. Never the
/// entities merged into it nor when it was made (T8.4's note): the ledger read them for the
/// run's class, but they say nothing the answer needs.
fn entity_json(entity: &EntityRecord) -> Value {
    json!({
        "id": entity.id,
        "kind": entity.kind,
        "names": entity.names.iter().map(|name| name.name.clone()).collect::<Vec<_>>(),
    })
}

/// The documents `relations` rest on and need a look for, by id: their origin and version, of
/// the run's workspace and at most its class only.
fn documents_of<'a>(
    reader: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    relations: impl Iterator<Item = &'a EntityRelationRecord>,
) -> Result<BTreeMap<String, (String, u32)>, ToolFailure> {
    let mut ids = BTreeSet::new();
    for relation in relations {
        ids.extend(
            relation
                .sources
                .iter()
                .map(|source| source.source_id.clone()),
        );
        ids.extend(relation.newer_versions.iter().cloned());
    }
    knowledge_source_versions(reader, workspace, &ids, ceiling).map_err(read_failure)
}

/// A document version as a model is told it.
fn document_json(documents: &BTreeMap<String, (String, u32)>, source_id: &str) -> Value {
    match documents.get(source_id) {
        Some((origin, version)) => json!({
            "source_id": source_id,
            "document": origin_for_model(origin),
            "version": version,
        }),
        None => json!({"source_id": source_id}),
    }
}

/// A relation as a model is told it: its version's id (`id`), the relation across its versions,
/// its kind and ends, its tier and status, whether it needs a look and for which newer versions,
/// whether a task that had read untrusted content proposed it, and what it rests on.
fn relation_json(
    relation: &EntityRelationRecord,
    documents: &BTreeMap<String, (String, u32)>,
) -> Value {
    let sources: Vec<Value> = relation
        .sources
        .iter()
        .map(|source| {
            let mut named = document_json(documents, &source.source_id);
            match source.at {
                At::Row(row) => named["row"] = json!(row),
                At::Passage(passage) => named["passage"] = json!(passage),
            }
            named
        })
        .collect();
    let mut value = json!({
        "id": relation.id,
        "relation": relation.relation_id,
        "kind": relation.kind,
        "from": relation.from,
        "to": relation.to,
        "tier": relation.tier.as_str(),
        "status": relation.status.as_str(),
        "needs_look": relation.needs_look,
        "tainted": relation.tainted,
        "sources": sources,
    });
    if relation.needs_look {
        // Only versions the ledger read for the run's class: never the id of one it may not
        // read (independent review of T8.8, finding 2; the ledger leaves them out first).
        value["newer_versions"] = Value::Array(
            relation
                .newer_versions
                .iter()
                .filter(|id| documents.contains_key(*id))
                .map(|id| document_json(documents, id))
                .collect(),
        );
    }
    value
}

/// A read transaction on `connection`: what is read through it is one instant's.
fn snapshot(connection: &Connection) -> Result<Transaction<'_>, ToolFailure> {
    connection
        .unchecked_transaction()
        .map_err(|error| ToolFailure::Transient(error.to_string()))
}

/// The answer as recorded, or a refusal when it is larger than one answer holds.
fn bounded(answer: Value, narrower: &str) -> Result<Value, ToolFailure> {
    let bytes = answer.to_string().len();
    if bytes > GRAPH_ANSWER_MAX_BYTES {
        return Err(ToolFailure::Definite(format!(
            "this answer would hold {bytes} bytes, more than {GRAPH_ANSWER_MAX_BYTES}: {narrower}"
        )));
    }
    Ok(answer)
}

pub struct GraphNeighbours {
    builtins: Builtins,
}

impl GraphNeighbours {
    pub const ID: &'static str = "graph.neighbours";

    pub fn new(builtins: Builtins) -> Self {
        GraphNeighbours { builtins }
    }
}

/// A call's tiers, as the schema shaped them.
fn tiers_of(arguments: &Value) -> Vec<Tier> {
    arguments["tiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tier| tier.as_str().and_then(Tier::parse))
        .collect()
}

fn kinds_of(arguments: &Value) -> Vec<String> {
    arguments["relation_kinds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|kind| kind.as_str().map(str::to_string))
        .collect()
}

fn neighbourhood_json(
    around: &Neighbourhood,
    documents: &BTreeMap<String, (String, u32)>,
) -> Value {
    json!({
        "start": entity_json(&around.start),
        "relations": around.relations.iter().map(|neighbour| {
            let mut value = relation_json(&neighbour.relation, documents);
            value["steps"] = json!(neighbour.steps);
            value
        }).collect::<Vec<_>>(),
        "entities": around.entities.iter().map(entity_json).collect::<Vec<_>>(),
        "more": around.more,
        "note": "The organization's relations as Delego records them, nearest first. Only \
                 SOURCE and CONFIRMED relations are known; an INFERRED one is a model's \
                 proposal the person has not confirmed.",
    })
}

impl Tool for GraphNeighbours {
    fn descriptor(&self) -> ToolDescriptor {
        let mut properties = entity_properties();
        properties.insert(
            "steps".to_string(),
            json!({"type": "integer", "minimum": 1, "maximum": NEIGHBOURS_STEPS_MAX}),
        );
        properties.insert(
            "relation_kinds".to_string(),
            json!({
                "type": "array",
                "maxItems": KINDS_MAX,
                "items": {"type": "string", "minLength": 1, "maxLength": KIND_MAX_CHARS}
            }),
        );
        properties.insert(
            "tiers".to_string(),
            json!({
                "type": "array",
                "maxItems": 3,
                "items": {"type": "string", "enum": ["SOURCE", "INFERRED", "CONFIRMED"]}
            }),
        );
        descriptor(
            Self::ID,
            "read",
            "Answers the organization's recorded relations around an entity, named by \
             `entity_id` or by `kind` and `name`: up to `steps` away (3 when it is not given), \
             only of `relation_kinds` and `tiers` when given, at most 50 nearest first, with \
             `more` when there were more. Each relation has its tier (SOURCE: imported by code \
             from a structured document; CONFIRMED: by the person; INFERRED: a model's proposal, not confirmed), \
             whether its source changed since (`needs_look`) and the documents it rests on.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads the recorded relations around an entity.",
                "properties": Value::Object(properties),
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let builtins = self.builtins.clone();
        let run = invocation.run;
        let arguments = invocation.arguments.clone();
        off_thread(
            move || {
                let connection = builtins
                    .database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                // One read transaction for the whole answer: every relation, name and version
                // as they were at one instant, whatever the person decides meanwhile
                // (independent review of T8.8, note 6). It writes nothing and is rolled back.
                let reader = snapshot(&connection)?;
                // Never SECRET, whatever the run's class (ADR-035, 5).
                let ceiling = run.data_class.min(DataClass::Confidential);
                let start = start_of(&reader, run.workspace, ceiling, &arguments)?;
                let steps = arguments["steps"]
                    .as_u64()
                    .and_then(|steps| u32::try_from(steps).ok())
                    .unwrap_or(NEIGHBOURS_STEPS_MAX);
                let query = NeighboursQuery {
                    workspace: run.workspace,
                    ceiling,
                    start: start.clone(),
                    steps,
                    kinds: kinds_of(&arguments),
                    tiers: tiers_of(&arguments),
                };
                let around = knowledge_neighbours(&reader, &query)
                    .map_err(read_failure)?
                    .ok_or_else(|| not_found(&start))?;
                let documents = documents_of(
                    &reader,
                    run.workspace,
                    ceiling,
                    around.relations.iter().map(|neighbour| &neighbour.relation),
                )?;
                bounded(
                    neighbourhood_json(&around, &documents),
                    "ask for fewer steps, or for some relation kinds",
                )
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}

pub struct GraphImpact {
    builtins: Builtins,
}

impl GraphImpact {
    pub const ID: &'static str = "graph.impact";

    pub fn new(builtins: Builtins) -> Self {
        GraphImpact { builtins }
    }
}

/// The chain as a model is told it, and as the answer's check reads it from the run's record.
fn impact_json(chain: &ImpactChain, documents: &BTreeMap<String, (String, u32)>) -> Value {
    let relations = |list: &[delego_ledger::ImpactRelation]| -> Vec<Value> {
        list.iter()
            .map(|item| {
                let mut value = relation_json(&item.relation, documents);
                value["affects"] = json!(item.affects);
                value
            })
            .collect()
    };
    json!({
        "start": entity_json(&chain.start),
        "affected": chain.affected.iter().map(|affected| {
            let mut value = entity_json(&affected.entity);
            value["steps"] = json!(affected.steps);
            value
        }).collect::<Vec<_>>(),
        "listed": chain.listed.iter().map(|listed| {
            let mut value = entity_json(&listed.entity);
            value["listed_for"] = json!(listed.listed_for);
            value
        }).collect::<Vec<_>>(),
        "relations": relations(&chain.relations),
        "inferred_apart": relations(&chain.inferred_apart),
        "gaps": chain.gaps.iter().map(|gap| json!({
            "entity": gap.entity,
            "missing": gap.missing,
        })).collect::<Vec<_>>(),
        "steps": chain.steps,
        "note": "Delego computed this chain from the SOURCE and CONFIRMED relations this task \
                 may read, in the directions the knowledge schema declares. Answer with exactly \
                 these affected and listed entities, relations and gaps; a relation whose \
                 `needs_look` is true stays in the chain, marked: its source changed since. The \
                 INFERRED relations apart are proposals the person has not confirmed.",
    })
}

impl Tool for GraphImpact {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "read",
            "Answers the chain of impact Delego computes from an entity, named by `entity_id` \
             or by `kind` and `name`: what fails with it (`affected`, each with its fewest \
             `steps`), what the knowledge schema says an answer lists for each entity of the \
             chain (`listed`, with the entities it is `listed_for`), the SOURCE and CONFIRMED \
             relations it rests on \
             (`relations`, each dependency with the entity it `affects`), the INFERRED \
             relations kept apart, and the `gaps`: an entity of the chain with none of a \
             relation its kind is expected to have.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads the chain of impact Delego computes from an entity.",
                "properties": Value::Object(entity_properties()),
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let builtins = self.builtins.clone();
        let run = invocation.run;
        let arguments = invocation.arguments.clone();
        off_thread(
            move || {
                let connection = builtins
                    .database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                // One read transaction for the whole answer: every relation, name and version
                // as they were at one instant, whatever the person decides meanwhile
                // (independent review of T8.8, note 6). It writes nothing and is rolled back.
                let reader = snapshot(&connection)?;
                // Never SECRET, whatever the run's class (ADR-035, 5).
                let ceiling = run.data_class.min(DataClass::Confidential);
                let start = start_of(&reader, run.workspace, ceiling, &arguments)?;
                let chain = knowledge_impact(&reader, run.workspace, &start, ceiling)
                    .map_err(read_failure)?
                    .ok_or_else(|| not_found(&start))?;
                let documents = documents_of(
                    &reader,
                    run.workspace,
                    ceiling,
                    chain
                        .relations
                        .iter()
                        .chain(&chain.inferred_apart)
                        .map(|item| &item.relation),
                )?;
                bounded(
                    impact_json(&chain, &documents),
                    "ask from an entity further down the chain",
                )
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}
