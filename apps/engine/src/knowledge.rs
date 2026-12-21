//! The entity layer through Core (M8 T8.4; ADR-035; architecture.md §13.5): its entities,
//! relations and knowledge schemas, read; knowledge schemas added and enabled, and the import by
//! code (M8 T8.5). The proposals (T8.6) and the person's decisions (T8.7) come with their own
//! checks.
//!
//! The import (ADR-035, 3):
//! - Core reads the document version's stored bytes from its content store, by the SHA-256
//!   recorded for it, and the ledger checks them against that record again. No model reads them.
//! - An import is checked before it is confirmed: a wrong map or document is refused at once,
//!   and the desktop asks for its native confirmation only for one that would be made. The
//!   confirmation binds the document version and the maps (`change_subject`); `ctl` makes one
//!   only in development builds (`approvals::may_change`).
//!
//! What a client gets, and what it never gets:
//! - This workspace's records only; an id of another workspace answers "not found", as an id
//!   that does not exist does.
//! - Nothing `SECRET`: a window shows at most `CONFIDENTIAL`, as the relationship view does
//!   (`relations.rs`), and the ledger never records anything `SECRET` (ADR-035, 5).
//! - Names as their sources state them: words from documents, which a window shows as data.

use delego_artifacts::store::{ContentStore, Kind};
use delego_domain::{DataClass, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    self as ledger, At, EntityRecord, EntityRelationRecord, ImportEnd, ImportMap, ImportPlan,
    ImportRequest, KnowledgeSource, LedgerError, SchemaRecord,
};
use delego_protocol::{
    DocumentRemovalView, ErrorCode, KnowledgeChangedLineView, KnowledgeEntityList,
    KnowledgeEntityListing, KnowledgeEntityShow, KnowledgeEntityShown, KnowledgeEntityView,
    KnowledgeImport, KnowledgeImportLineView, KnowledgeImportMap, KnowledgeImportPlanView,
    KnowledgeImportPreview, KnowledgeImportPreviewed, KnowledgeImportRowView,
    KnowledgeImportWaitingView, KnowledgeImported, KnowledgeKindPairView,
    KnowledgeNameStatementView, KnowledgeNameView, KnowledgeRefusedRowView,
    KnowledgeRelationKindView, KnowledgeRelationList, KnowledgeRelationListing,
    KnowledgeRelationShow, KnowledgeRelationShown, KnowledgeRelationView, KnowledgeSchemaAdd,
    KnowledgeSchemaAdded, KnowledgeSchemaEnable, KnowledgeSchemaListing, KnowledgeSchemaView,
    KnowledgeSourceView, KnowledgeSyncedFromView, Message,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub type Refusal = (ErrorCode, String);

/// The highest class a client of Core is shown: never `SECRET`.
pub(crate) const CLIENT_CEILING: DataClass = DataClass::Confidential;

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

/// The largest knowledge schema file Core reads.
const SCHEMA_MAX_BYTES: u64 = 64 * 1024;
/// The largest document an import reads: Library's own limit for a document.
const IMPORT_MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

pub(crate) fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

pub(crate) fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

pub(crate) fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => (ErrorCode::InvalidBody, reason),
        other => internal(other),
    }
}

pub(crate) fn source_view(source: &KnowledgeSource) -> KnowledgeSourceView {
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
        newer_versions: record.newer_versions.clone(),
        removals: record.removals.iter().map(removal_view).collect(),
    }
}

/// A removed document an item rests on, as a window and a decision name it (M9 T9.8).
pub fn removal_view(removal: &ledger::DocumentRemoved) -> DocumentRemovalView {
    DocumentRemovalView {
        removal_id: removal.removal_id.clone(),
        source_id: removal.source_id.clone(),
        reason: removal.reason.as_str().to_string(),
        removed_at_ms: removal.removed_at.unix_millis(),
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
        relation_kinds: record
            .schema
            .relation_kinds
            .iter()
            .map(|declared| KnowledgeRelationKindView {
                kind: declared.kind.clone(),
                ends: declared
                    .ends
                    .iter()
                    .map(|(from, to)| KnowledgeKindPairView {
                        from: from.clone(),
                        to: to.clone(),
                    })
                    .collect(),
                says: declared.says.clone(),
            })
            .collect(),
    }
}

/// `knowledge.entity_list`: the entities of the workspace a client may see; since M8 T8.7 only
/// those of a kind, from an offset, in pages of at most 500.
pub fn entity_list(
    database: &Database,
    workspace: WorkspaceId,
    asked: &KnowledgeEntityList,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let entities: Vec<EntityRecord> =
        ledger::knowledge_entities(&reader, workspace, CLIENT_CEILING)
            .map_err(refusal)?
            .into_iter()
            .filter(|entity| asked.kind.as_ref().is_none_or(|kind| &entity.kind == kind))
            .skip(usize::try_from(asked.offset).unwrap_or(usize::MAX))
            .collect();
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
    let (entities, documents) =
        crate::knowledge_decide::named_by(&reader, workspace, &entity, &relations)?;
    Ok(Message::KnowledgeEntityShown(KnowledgeEntityShown {
        entity: entity_view(&entity),
        relations: relations.iter().map(relation_view).collect(),
        more,
        entities,
        documents,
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

/// `knowledge.schema_add` (M8 T8.5): reads the schema file the person chose and records it, not
/// yet enabled (ADR-035, 11). A file of at most 64 KiB, UTF-8; the ledger checks what it says.
pub fn schema_add(
    database: &Database,
    workspace: WorkspaceId,
    add: &KnowledgeSchemaAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let path = Path::new(&add.path);
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|_| invalid("the knowledge schema's file cannot be read"))?;
    if !metadata.is_file() {
        return Err(invalid("a knowledge schema is a file"));
    }
    if metadata.len() > SCHEMA_MAX_BYTES {
        return Err(invalid(format!(
            "a knowledge schema's file is at most {} KiB",
            SCHEMA_MAX_BYTES / 1024
        )));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|_| invalid("the knowledge schema's file is not UTF-8 text"))?;
    let record =
        ledger::add_knowledge_schema(database, workspace, &text, event(), now).map_err(refusal)?;
    Ok(Message::KnowledgeSchemaAdded(KnowledgeSchemaAdded {
        schema: schema_view(&record),
    }))
}

/// `knowledge.schema_enable` (M8 T8.5): enables one schema of the workspace, and no other. Like
/// a skill, it needs no native confirmation (Silviu, 12 Dec 2026): it lets nothing leave and
/// decides no relation; an import made with it does.
pub fn schema_enable(
    database: &Database,
    workspace: WorkspaceId,
    enable: &KnowledgeSchemaEnable,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    ledger::enable_knowledge_schema(database, workspace, &enable.digest, by, event(), now)
        .map_err(refusal)?;
    schema_list(database, workspace)
}

/// The import of document version `source_id` with `maps`, with the bytes Core stored for it.
fn import_request(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    source_id: &str,
    maps: &[KnowledgeImportMap],
) -> Result<ImportRequest, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let stored: Option<Vec<u8>> = reader
        .query_row(
            "SELECT sha256 FROM sources WHERE id = ?1 AND workspace_id = ?2",
            params![source_id, workspace.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(internal)?;
    let missing = || {
        (
            ErrorCode::NotFound,
            format!("no document `{source_id}` in this workspace"),
        )
    };
    let sha256: [u8; 32] = stored
        .ok_or_else(missing)?
        .try_into()
        .map_err(|_| internal("a stored document's SHA-256"))?;
    let path = ContentStore::new(data_dir).path_of(Kind::Source, &sha256);
    let unreadable = || invalid("the stored file of this document cannot be read");
    let metadata = std::fs::metadata(&path).map_err(|_| unreadable())?;
    if metadata.len() > IMPORT_MAX_BYTES {
        return Err(invalid("the document is larger than an import reads"));
    }
    let bytes = std::fs::read(&path).map_err(|_| unreadable())?;
    let content =
        String::from_utf8(bytes).map_err(|_| invalid("the document is not UTF-8 text"))?;
    Ok(ImportRequest {
        workspace,
        source_id: source_id.to_string(),
        content,
        maps: maps.iter().map(map_of).collect(),
    })
}

fn map_of(map: &KnowledgeImportMap) -> ImportMap {
    ImportMap {
        from: ImportEnd {
            column: map.from.column.clone(),
            kind: map.from.kind.clone(),
        },
        to: ImportEnd {
            column: map.to.column.clone(),
            kind: map.to.kind.clone(),
        },
        relation: map.relation.clone(),
    }
}

/// A map as a window sees it (M9 T9.8: the maps an import waits with).
fn map_view(map: &ImportMap) -> KnowledgeImportMap {
    KnowledgeImportMap {
        from: delego_protocol::KnowledgeImportEnd {
            column: map.from.column.clone(),
            kind: map.from.kind.clone(),
        },
        to: delego_protocol::KnowledgeImportEnd {
            column: map.to.column.clone(),
            kind: map.to.kind.clone(),
        },
        relation: map.relation.clone(),
    }
}

/// Where a synced document comes from (M9 T9.8): its source's name and its path there; `None`
/// for a document added by hand or through the inbox. A source removed from Delego is still
/// named, as its record is kept.
pub(crate) fn synced_from(
    reader: &Connection,
    workspace: WorkspaceId,
    origin: &str,
) -> Result<Option<KnowledgeSyncedFromView>, Refusal> {
    let Some(synced) = origin.strip_prefix("sync:") else {
        return Ok(None);
    };
    let (source, path) = synced.split_once('/').unwrap_or(("", synced));
    let name = ledger::sync_sources::sync_source(reader, workspace, source)
        .map_err(internal)?
        .map_or_else(
            || "a source no longer known".to_string(),
            |record| record.name,
        );
    Ok(Some(KnowledgeSyncedFromView {
        source: name,
        path: path.to_string(),
    }))
}

/// A document's file name, from its recorded origin (`file:<path>`): a window is shown no path.
pub(crate) fn file_name(origin: &str) -> String {
    let path = origin.strip_prefix("file:").unwrap_or(origin);
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

fn plan_view(
    plan: &ImportPlan,
    synced: Option<KnowledgeSyncedFromView>,
) -> KnowledgeImportPlanView {
    let line = |line: &ledger::ImportLine| KnowledgeImportLineView {
        kind: line.kind.clone(),
        from: line.from.clone(),
        to: line.to.clone(),
    };
    KnowledgeImportPlanView {
        source_id: plan.source_id.clone(),
        name: file_name(&plan.origin),
        version: plan.version,
        data_class: plan.data_class.as_str().to_string(),
        // M9 T9.8 (T9.7's independent review, finding 4): a synced table names its source, never
        // the inbox; both are content Delego cannot vouch for.
        from_inbox: plan.tainted && synced.is_none(),
        synced_from: synced,
        header: plan.header.clone(),
        rows: plan.rows,
        first_rows: plan
            .first_rows
            .iter()
            .map(|row| KnowledgeImportRowView {
                row: row.number,
                cells: row.cells.clone(),
            })
            .collect(),
        entities_new: plan.entities_new,
        relations_new: plan.relations_new,
        relations_restated: plan.relations_restated,
        relations_unchanged: plan.relations_unchanged,
        relations_decided: plan.relations_decided,
        refused_count: plan.refused_count,
        refused: plan
            .refused
            .iter()
            .map(|refused| KnowledgeRefusedRowView {
                row: refused.row,
                reason: refused.reason.clone(),
            })
            .collect(),
        added_count: plan.added_count,
        added: plan.added.iter().map(line).collect(),
        changed_count: plan.changed_count,
        changed: plan
            .changed
            .iter()
            .map(|changed| KnowledgeChangedLineView {
                kind: changed.kind.clone(),
                from: changed.from.clone(),
                was: changed.was.clone(),
                now: changed.now.clone(),
            })
            .collect(),
        gone_count: plan.gone_count,
        gone: plan.gone.iter().map(line).collect(),
    }
}

/// `knowledge.import_preview` (M8 T8.5): what the import would make, refuse and no longer state;
/// with no map, the document's header and first rows. Writes nothing; any client may ask.
pub fn import_preview(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    preview: &KnowledgeImportPreview,
) -> Result<Message, Refusal> {
    let request = import_request(
        database,
        workspace,
        data_dir,
        &preview.source_id,
        &preview.maps,
    )?;
    let reader = database.reader().map_err(internal)?;
    let plan = ledger::preview_import(&reader, &request).map_err(refusal)?;
    let synced = synced_from(&reader, workspace, &plan.origin)?;
    Ok(Message::KnowledgeImportPreviewed(
        KnowledgeImportPreviewed {
            plan: plan_view(&plan, synced),
        },
    ))
}

/// Checks a `knowledge.import` before its confirmation is asked for: what the preview refuses,
/// the import refuses too.
pub fn check_import(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    import: &KnowledgeImport,
) -> Result<(), Refusal> {
    if import.maps.is_empty() {
        return Err(invalid("an import maps at least one relation"));
    }
    let request = import_request(
        database,
        workspace,
        data_dir,
        &import.source_id,
        &import.maps,
    )?;
    let reader = database.reader().map_err(internal)?;
    ledger::preview_import(&reader, &request).map_err(refusal)?;
    Ok(())
}

/// `knowledge.import` (M8 T8.5; ADR-035, 3), once confirmed: makes what its preview shows, in one
/// transaction.
pub fn import(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    import: &KnowledgeImport,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let request = import_request(
        database,
        workspace,
        data_dir,
        &import.source_id,
        &import.maps,
    )?;
    let plan =
        ledger::import_rows(database, request, by.to_string(), SystemIds, now).map_err(refusal)?;
    let reader = database.reader().map_err(internal)?;
    let synced = synced_from(&reader, workspace, &plan.origin)?;
    Ok(Message::KnowledgeImported(KnowledgeImported {
        plan: plan_view(&plan, synced),
    }))
}

/// The imports waiting with their saved maps (M9 T9.8), as `knowledge.review` lists them: at
/// most `limit`, and whether there are more.
pub(crate) fn imports_waiting(
    reader: &Connection,
    workspace: WorkspaceId,
    ceiling: DataClass,
    limit: usize,
) -> Result<(Vec<KnowledgeImportWaitingView>, bool), Refusal> {
    let (items, more) =
        ledger::imports_waiting(reader, workspace, ceiling, limit).map_err(internal)?;
    let mut views = Vec::new();
    for item in items {
        let synced = synced_from(reader, workspace, &item.origin)?;
        views.push(KnowledgeImportWaitingView {
            source_id: item.source_id,
            name: file_name(&item.origin),
            version: item.version,
            data_class: item.data_class.as_str().to_string(),
            from_inbox: item.tainted && synced.is_none(),
            synced_from: synced,
            imported_source_id: item.imported_source_id,
            imported_version: item.imported_version,
            maps: item.maps.iter().map(map_view).collect(),
        });
    }
    Ok((views, more))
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

    #[test]
    fn a_plan_names_its_document_by_its_file_name_only() {
        assert_eq!(
            file_name("file:C:\\Users\\x\\inventory.csv"),
            "inventory.csv"
        );
        assert_eq!(file_name("file:/home/x/inventory.csv"), "inventory.csv");
        assert_eq!(file_name("file:inventory.csv"), "inventory.csv");
    }
}
