//! The entity layer through Core (M8 T8.4; ADR-035; architecture.md §13.5): its entities,
//! relations and knowledge schemas, read only. Nothing here writes: the import by code (T8.5),
//! the proposals (T8.6) and the person's decisions (T8.7) come with their own checks.
//!
//! What a client gets, and what it never gets:
//! - This workspace's records only; an id of another workspace answers "not found", as an id
//!   that does not exist does.
//! - Nothing `SECRET`: a window shows at most `CONFIDENTIAL`, as the relationship view does
//!   (`relations.rs`), and the ledger never records anything `SECRET` (ADR-035, 5).
//! - Names as their sources state them: words from documents, which a window shows as data.

use delego_domain::{DataClass, Timestamp, WorkspaceId};
use delego_ledger::{
    self as ledger, At, EntityRecord, EntityRelationRecord, KnowledgeSource, LedgerError,
    SchemaRecord,
};
use delego_protocol::{
    ErrorCode, KnowledgeEntityListing, KnowledgeEntityShow, KnowledgeEntityShown,
    KnowledgeEntityView, KnowledgeNameStatementView, KnowledgeNameView, KnowledgeRelationList,
    KnowledgeRelationListing, KnowledgeRelationShow, KnowledgeRelationShown, KnowledgeRelationView,
    KnowledgeSchemaListing, KnowledgeSchemaView, KnowledgeSourceView, Message,
};
use delego_storage::Database;

pub type Refusal = (ErrorCode, String);

/// The highest class a client of Core is shown: never `SECRET`.
const CLIENT_CEILING: DataClass = DataClass::Confidential;

/// The most entities or relations one answer lists; `more` says there were others
/// (independent review of T8.4, finding 10: an answer never grows with the workspace). Paging
/// comes with the Knowledge page (M8 T8.7).
pub const LISTING_MAX: usize = 500;

/// The first [`LISTING_MAX`] of `items`, and whether there were more.
fn capped<T>(mut items: Vec<T>) -> (Vec<T>, bool) {
    let more = items.len() > LISTING_MAX;
    items.truncate(LISTING_MAX);
    (items, more)
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        other => internal(other),
    }
}

fn source_view(source: &KnowledgeSource) -> KnowledgeSourceView {
    let (row, passage) = match source.at {
        At::Row(row) => (Some(row), None),
        At::Passage(passage) => (None, Some(passage)),
    };
    KnowledgeSourceView {
        source_id: source.source_id.clone(),
        row,
        passage,
    }
}

/// An entity as clients see it.
pub fn entity_view(record: &EntityRecord) -> KnowledgeEntityView {
    KnowledgeEntityView {
        entity_id: record.id.clone(),
        kind: record.kind.clone(),
        names: record
            .names
            .iter()
            .map(|name| KnowledgeNameView {
                name: name.name.clone(),
                data_class: name.data_class.as_str().to_string(),
                statements: name
                    .statements
                    .iter()
                    .map(|statement| KnowledgeNameStatementView {
                        name_statement_id: statement.id.clone(),
                        entity_id: statement.entity_id.clone(),
                        tier: statement.tier.as_str().to_string(),
                        data_class: statement.data_class.as_str().to_string(),
                        source: source_view(&statement.source),
                        proposed_by_run: statement.proposed_by_run.clone(),
                        tainted: statement.tainted,
                        created_at_ms: statement.created_at.unix_millis(),
                    })
                    .collect(),
            })
            .collect(),
        merged: record.merged.clone(),
        schema_digest: record.schema_digest.clone(),
        created_at_ms: record.created_at.unix_millis(),
    }
}

/// A relation version as clients see it.
pub fn relation_view(record: &EntityRelationRecord) -> KnowledgeRelationView {
    KnowledgeRelationView {
        relation_version_id: record.id.clone(),
        relation_id: record.relation_id.clone(),
        version: record.version,
        kind: record.kind.clone(),
        from: record.from.clone(),
        to: record.to.clone(),
        tier: record.tier.as_str().to_string(),
        status: record.status.as_str().to_string(),
        data_class: record.data_class.as_str().to_string(),
        sources: record.sources.iter().map(source_view).collect(),
        proposed_by_run: record.proposed_by_run.clone(),
        tainted: record.tainted,
        by_person: record.by_person,
        decided_by: record.decided_by.clone(),
        decided_at_ms: record.decided_at.map(Timestamp::unix_millis),
        supersedes: record.supersedes.clone(),
        schema_digest: record.schema_digest.clone(),
        created_at_ms: record.created_at.unix_millis(),
        needs_look: record.needs_look,
    }
}

fn schema_view(record: &SchemaRecord) -> KnowledgeSchemaView {
    KnowledgeSchemaView {
        digest: record.digest.clone(),
        name: record.name.clone(),
        version: record.version,
        enabled: record.enabled,
        added_at_ms: record.added_at.unix_millis(),
        enabled_by: record.enabled_by.clone(),
        enabled_at_ms: record.enabled_at.map(Timestamp::unix_millis),
    }
}

/// `knowledge.entity_list`: every entity of the workspace a client may see.
pub fn entity_list(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let entities =
        ledger::knowledge_entities(&reader, workspace, CLIENT_CEILING).map_err(refusal)?;
    let (entities, more) = capped(entities);
    Ok(Message::KnowledgeEntityListing(KnowledgeEntityListing {
        entities: entities.iter().map(entity_view).collect(),
        more,
    }))
}

/// `knowledge.entity_show`: one entity (the one kept, if it was merged) and its current
/// relations. Another workspace's entity, or one a client may not see, is not found.
pub fn entity_show(
    database: &Database,
    workspace: WorkspaceId,
    asked: &KnowledgeEntityShow,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let Some(entity) =
        ledger::knowledge_entity(&reader, workspace, &asked.entity_id, CLIENT_CEILING)
            .map_err(refusal)?
    else {
        return Err((
            ErrorCode::NotFound,
            format!("no entity `{}`", asked.entity_id),
        ));
    };
    let relations =
        ledger::knowledge_relations(&reader, workspace, CLIENT_CEILING, Some(&entity.id))
            .map_err(refusal)?;
    let (relations, more) = capped(relations);
    Ok(Message::KnowledgeEntityShown(KnowledgeEntityShown {
        entity: entity_view(&entity),
        relations: relations.iter().map(relation_view).collect(),
        more,
    }))
}

/// `knowledge.relation_list`: the current relations a client may see, or one entity's.
pub fn relation_list(
    database: &Database,
    workspace: WorkspaceId,
    asked: &KnowledgeRelationList,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let relations = ledger::knowledge_relations(
        &reader,
        workspace,
        CLIENT_CEILING,
        asked.entity_id.as_deref(),
    )
    .map_err(refusal)?;
    let (relations, more) = capped(relations);
    Ok(Message::KnowledgeRelationListing(
        KnowledgeRelationListing {
            relations: relations.iter().map(relation_view).collect(),
            more,
        },
    ))
}

/// `knowledge.relation_show`: every version of one relation a client may see, oldest first.
pub fn relation_show(
    database: &Database,
    workspace: WorkspaceId,
    asked: &KnowledgeRelationShow,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let versions =
        ledger::knowledge_relation_versions(&reader, workspace, &asked.relation_id, CLIENT_CEILING)
            .map_err(refusal)?;
    if versions.is_empty() {
        return Err((
            ErrorCode::NotFound,
            format!("no relation `{}`", asked.relation_id),
        ));
    }
    Ok(Message::KnowledgeRelationShown(KnowledgeRelationShown {
        versions: versions.iter().map(relation_view).collect(),
    }))
}

/// `knowledge.schema_list`: the workspace's knowledge schemas.
pub fn schema_list(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let schemas = ledger::knowledge_schemas(&reader, workspace).map_err(refusal)?;
    Ok(Message::KnowledgeSchemaListing(KnowledgeSchemaListing {
        schemas: schemas.iter().map(schema_view).collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_holds_at_most_500_and_says_there_are_more() {
        // Independent review of T8.4, finding 10: an answer never grows with the workspace.
        let (items, more) = capped((0..LISTING_MAX).collect::<Vec<_>>());
        assert_eq!((items.len(), more), (LISTING_MAX, false));
        let (items, more) = capped((0..LISTING_MAX + 1).collect::<Vec<_>>());
        assert_eq!((items.len(), more), (LISTING_MAX, true));
        assert_eq!(items.last(), Some(&(LISTING_MAX - 1)));
        assert_eq!(LISTING_MAX, 500);
    }
}
