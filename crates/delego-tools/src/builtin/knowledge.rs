//! The entity layer's tools for a model (M8 T8.6; ADR-035, 6):
//!
//! - `knowledge.schema` (R1, local): the kinds of the knowledge schema the person enabled in the
//!   run's workspace, so that a model proposes only those.
//! - `relation.propose` (R2, local): proposes entities, relations and merges, each on passages the
//!   run's own read tools returned to it. Never knowledge by itself: a proposal is INFERRED, and
//!   only the person confirms a relation or merges two entities. It also names the documents the
//!   run read whole that state no relation (M9 T9.12), which the person sees as not verified.
//!
//! The ledger checks every proposal (`delego_ledger::propose_knowledge`): this module only shapes
//! the arguments. A call with one wrong proposal records nothing; the answer names each problem,
//! and the model may correct the call and send it again. The same call re-sent after a lost answer
//! is the same proposal: the operation's idempotency key is recorded with it.

use super::{Builtins, descriptor, off_thread};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::{SideEffectClass, SystemIds};
use delego_ledger::{
    At, ENTITY_NAME_MAX_CHARS, KNOWLEDGE_SOURCES_MAX, KnowledgeProposal, KnowledgeSource,
    LedgerError, NamedEntity, PROPOSALS_MAX, ProposedEntity, ProposedMerge, ProposedRelation,
    enabled_knowledge_schema, propose_knowledge,
};
use serde_json::{Value, json};

/// The longest kind name a call may give; the schema's own kinds are shorter.
const KIND_MAX_CHARS: u64 = 100;

pub struct KnowledgeSchemaRead {
    builtins: Builtins,
}

impl KnowledgeSchemaRead {
    pub const ID: &'static str = "knowledge.schema";

    pub fn new(builtins: Builtins) -> Self {
        KnowledgeSchemaRead { builtins }
    }
}

impl Tool for KnowledgeSchemaRead {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "read",
            "Answers the knowledge schema the person enabled in this workspace: its entity \
             kinds, each with the relations it is expected to have, and its relation kinds, each \
             with the kinds it joins and what it says. Proposals use only these kinds.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads the workspace's enabled knowledge schema.",
                "properties": {},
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
        let workspace = invocation.run.workspace;
        off_thread(
            move || {
                // A read changes nothing: a failure is never ambiguous (independent review of
                // T8.6, finding 4).
                let reader = builtins
                    .database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                let enabled = enabled_knowledge_schema(&reader, workspace)
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                let Some(enabled) = enabled else {
                    return Err(ToolFailure::Definite(
                        "no knowledge schema is enabled in this workspace: the person enables \
                         one before anything is proposed"
                            .to_string(),
                    ));
                };
                let schema = enabled.schema;
                Ok(json!({
                    "name": schema.name,
                    "version": schema.version,
                    "description": schema.description,
                    "entity_kinds": schema.entity_kinds.iter().map(|kind| json!({
                        "kind": kind.kind,
                        "expects": kind.expects,
                    })).collect::<Vec<_>>(),
                    "relation_kinds": schema.relation_kinds.iter().map(|kind| json!({
                        "kind": kind.kind,
                        "joins": kind.ends.iter().map(|(from, to)| json!({
                            "from": from,
                            "to": to,
                        })).collect::<Vec<_>>(),
                        "says": kind.says,
                    })).collect::<Vec<_>>(),
                }))
            },
            ToolFailure::Definite("the schema read stopped unexpectedly".to_string()),
        )
    }
}

pub struct RelationPropose {
    builtins: Builtins,
}

impl RelationPropose {
    pub const ID: &'static str = "relation.propose";

    pub fn new(builtins: Builtins) -> Self {
        RelationPropose { builtins }
    }
}

fn passage_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "source_id": {"type": "string", "minLength": 1, "maxLength": 100},
            "passage": {"type": "integer", "minimum": 0, "maximum": 1_000_000}
        },
        "required": ["source_id", "passage"],
        "additionalProperties": false
    })
}

fn kind_schema() -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": KIND_MAX_CHARS})
}

fn name_schema() -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": ENTITY_NAME_MAX_CHARS})
}

fn end_schema() -> Value {
    json!({
        "type": "object",
        "properties": {"kind": kind_schema(), "name": name_schema()},
        "required": ["kind", "name"],
        "additionalProperties": false
    })
}

fn passages_schema() -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "maxItems": KNOWLEDGE_SOURCES_MAX,
        "items": passage_schema()
    })
}

/// A passage as the schema shaped it.
fn passage_of(value: &Value) -> Result<KnowledgeSource, String> {
    let source_id = value["source_id"]
        .as_str()
        .ok_or("a passage names its `source_id`")?;
    let passage = value["passage"]
        .as_u64()
        .and_then(|passage| u32::try_from(passage).ok())
        .ok_or("a passage names its number, `passage`")?;
    Ok(KnowledgeSource {
        source_id: source_id.to_string(),
        at: At::Passage(passage),
    })
}

fn passages_of(value: &Value) -> Result<Vec<KnowledgeSource>, String> {
    value
        .as_array()
        .ok_or("`sources` lists passages")?
        .iter()
        .map(passage_of)
        .collect()
}

fn text_of(value: &Value, name: &str) -> Result<String, String> {
    value[name]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("`{name}` is missing"))
}

/// An item's kind, in the schema's case. A schema's kinds are upper-case ASCII letters, digits
/// and `_` only (`delego_ledger::parse_knowledge_schema`), so a kind written in another case, as
/// a passage or a question writes it, can mean only the one it upper-cases to (M9 T9.1). Whether
/// the schema declares it is the ledger's to decide.
fn kind_of(value: &Value) -> Result<String, String> {
    Ok(text_of(value, "kind")?.to_ascii_uppercase())
}

fn end_of(value: &Value) -> Result<NamedEntity, String> {
    Ok(NamedEntity {
        kind: kind_of(value)?,
        name: text_of(value, "name")?,
    })
}

fn items<'a>(arguments: &'a Value, name: &str) -> Vec<&'a Value> {
    arguments[name].as_array().into_iter().flatten().collect()
}

/// A call's proposals, by kind.
struct Proposals {
    entities: Vec<ProposedEntity>,
    relations: Vec<ProposedRelation>,
    merges: Vec<ProposedMerge>,
    no_relations_in: Vec<String>,
}

/// The call's proposals, as the schema shaped them; any malformed item refuses the whole call.
fn proposals_of(arguments: &Value) -> Result<Proposals, String> {
    let mut entities = Vec::new();
    for item in items(arguments, "entities") {
        entities.push(ProposedEntity {
            kind: kind_of(item)?,
            name: text_of(item, "name")?,
            source: passage_of(&item["source"])?,
        });
    }
    let mut relations = Vec::new();
    for item in items(arguments, "relations") {
        relations.push(ProposedRelation {
            kind: kind_of(item)?,
            from: end_of(&item["from"])?,
            to: end_of(&item["to"])?,
            sources: passages_of(&item["sources"])?,
        });
    }
    let mut merges = Vec::new();
    for item in items(arguments, "merges") {
        merges.push(ProposedMerge {
            one: end_of(&item["one"])?,
            other: end_of(&item["other"])?,
            sources: passages_of(&item["sources"])?,
        });
    }
    let mut no_relations_in = Vec::new();
    for item in items(arguments, "no_relations_in") {
        let source_id = item
            .as_str()
            .ok_or("`no_relations_in` lists documents by their `source_id`")?;
        no_relations_in.push(source_id.to_string());
    }
    Ok(Proposals {
        entities,
        relations,
        merges,
        no_relations_in,
    })
}

impl Tool for RelationPropose {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "propose",
            "Proposes entities, relations between two entities and pairs of names that are one \
             entity, each resting on passages one of this task's own searches or reads returned \
             (`source_id` and `passage`, as they were returned). Every kind is one of the \
             enabled knowledge schema; a relation's two ends already exist or are proposed in \
             the same call, by kind and name. A document read from its start to its end that \
             states no relation of these kinds, and no two names for one entity, is named by \
             its `source_id` in `no_relations_in`. Nothing becomes known until the person \
             confirms it. When one proposal is wrong nothing of the call is recorded, and the \
             answer names each problem by its place in the call.",
            SideEffectClass::R2,
            None,
            json!({
                "type": "object",
                "description": "Proposes entities, relations and merges for the person to confirm.",
                "properties": {
                    "entities": {
                        "type": "array",
                        "maxItems": PROPOSALS_MAX,
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": kind_schema(),
                                "name": name_schema(),
                                "source": passage_schema()
                            },
                            "required": ["kind", "name", "source"],
                            "additionalProperties": false
                        }
                    },
                    "relations": {
                        "type": "array",
                        "maxItems": PROPOSALS_MAX,
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": kind_schema(),
                                "from": end_schema(),
                                "to": end_schema(),
                                "sources": passages_schema()
                            },
                            "required": ["kind", "from", "to", "sources"],
                            "additionalProperties": false
                        }
                    },
                    "merges": {
                        "type": "array",
                        "maxItems": PROPOSALS_MAX,
                        "items": {
                            "type": "object",
                            "properties": {
                                "one": end_schema(),
                                "other": end_schema(),
                                "sources": passages_schema()
                            },
                            "required": ["one", "other", "sources"],
                            "additionalProperties": false
                        }
                    },
                    "no_relations_in": {
                        "type": "array",
                        "maxItems": PROPOSALS_MAX,
                        "items": {"type": "string", "minLength": 1, "maxLength": 100}
                    }
                },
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
        let key = invocation.idempotency_key.to_string();
        let shaped = proposals_of(invocation.arguments);
        off_thread(
            move || {
                let shaped = shaped.map_err(ToolFailure::Definite)?;
                let proposal = KnowledgeProposal {
                    workspace: run.workspace,
                    run: run.run,
                    key,
                    entities: shaped.entities,
                    relations: shaped.relations,
                    merges: shaped.merges,
                    no_relations_in: shaped.no_relations_in,
                };
                let now = builtins.clock.now();
                let outcome = propose_knowledge(&builtins.database, proposal, SystemIds, now)
                    .map_err(|error| match error {
                        // Refused before anything was recorded: the model may correct the call.
                        LedgerError::InvalidOperation(reason) => ToolFailure::Definite(reason),
                        // May have been written: re-sending with the same key finds out.
                        other => ToolFailure::Ambiguous(other.to_string()),
                    })?;
                Ok(json!({
                    "entities": outcome.entities,
                    "relations": outcome.relations,
                    "merges": outcome.merges,
                    "no_relations_in": outcome.no_relations_in,
                    "note": "proposed: nothing is known until the person confirms it",
                }))
            },
            ToolFailure::Ambiguous("the proposal stopped unexpectedly".to_string()),
        )
    }
}
