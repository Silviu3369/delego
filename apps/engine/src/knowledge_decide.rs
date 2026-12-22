//! The person's review of the entity layer through Core (M8 T8.7; ADR-035, 2, 9, 10, 12 and 13):
//! what waits for the person, the decisions on it, and the organization's relations beside a
//! document's or a run's "Related" list.
//!
//! What is protected here:
//! - Confirming proposals, saying decided relations still hold, correcting a relation and
//!   merging two entities change what the organization's records say, so the desktop's native
//!   confirmation completes them (ADR-035, 12; Silviu, 13 Dec 2026), and `ctl` only in
//!   development builds (`Core::widening`).
//! - Each of them is checked first by the same preview the confirmation shows
//!   (`decision_preview`): a wrong one is refused at once, and the person is asked only about one
//!   that would be made. The confirmation binds the exact set (`change_subject`, the ids
//!   sorted), and its digest, shown to the person, is that subject's SHA-256.
//! - Rejecting a relation or a merge proposal, and undoing a merge, narrow: any client may.
//! - A client reads at most CONFIDENTIAL, and this workspace's records only: another
//!   workspace's id is refused as one that does not exist.
//! - Names are words from documents; a window shows them as data.

use crate::approvals::Client;
use crate::knowledge::{
    CLIENT_CEILING, LISTING_MAX, Refusal, event, file_name, internal, invalid, refusal,
    relation_view, source_view,
};
use crate::memory::keeper;
use delego_domain::{
    DataClass, EntityMergeId, EntityRelationId, SystemIds, Timestamp, WorkspaceId,
};
use delego_ledger::{
    self as ledger, EntityMerge, EntityRecord, EntityRelationRecord, MergeProposalRecord,
    RelationCorrection, RelationStatus, Tier,
};
use delego_protocol::{
    ErrorCode, KnowledgeConfirm, KnowledgeCorrect, KnowledgeDecided, KnowledgeDecisionPreview,
    KnowledgeDecisionView, KnowledgeDocumentView, KnowledgeEntityBriefView,
    KnowledgeImportLineView, KnowledgeLook, KnowledgeMerge, KnowledgeMergeProposalRejected,
    KnowledgeMergeProposalView, KnowledgeMergeReject, KnowledgeMergeUndo, KnowledgeMerged,
    KnowledgeNoRelationsView, KnowledgeReject, KnowledgeRelated, KnowledgeRelatedListing,
    KnowledgeRemovedView, KnowledgeReviewListing, Message,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// The most relations a decision's preview names by their ends.
const PREVIEW_LINES: usize = 10;

/// The entities and document versions some records name, each once, in the order first named.
#[derive(Default)]
struct Named {
    entities: Vec<KnowledgeEntityBriefView>,
    documents: Vec<KnowledgeDocumentView>,
}

impl Named {
    fn entity(
        &mut self,
        reader: &Connection,
        workspace: WorkspaceId,
        id: &str,
    ) -> Result<(), Refusal> {
        if self.entities.iter().any(|known| known.entity_id == id) {
            return Ok(());
        }
        if let Some(brief) = brief(reader, workspace, id)? {
            self.entities.push(brief);
        }
        Ok(())
    }

    fn document(
        &mut self,
        reader: &Connection,
        workspace: WorkspaceId,
        source_id: &str,
    ) -> Result<(), Refusal> {
        if self
            .documents
            .iter()
            .any(|known| known.source_id == source_id)
        {
            return Ok(());
        }
        if let Some(document) = document(reader, workspace, source_id)? {
            self.documents.push(document);
        }
        Ok(())
    }

    fn relations(
        &mut self,
        reader: &Connection,
        workspace: WorkspaceId,
        relations: &[EntityRelationRecord],
    ) -> Result<(), Refusal> {
        for relation in relations {
            self.entity(reader, workspace, &relation.from)?;
            self.entity(reader, workspace, &relation.to)?;
            for source in &relation.sources {
                self.document(reader, workspace, &source.source_id)?;
            }
            for newer in &relation.newer_versions {
                self.document(reader, workspace, newer)?;
            }
        }
        Ok(())
    }

    /// The name a window shows for entity `id`, or its id when it may not see one.
    fn name_of(&self, id: &str) -> String {
        self.entities
            .iter()
            .find(|known| known.entity_id == id)
            .map_or_else(|| id.to_string(), |known| known.name.clone())
    }
}

/// The entities `relations` join and the document versions they rest on, each once: what a
/// window needs to name them (M8 T8.7).
pub(crate) fn named_by(
    reader: &Connection,
    workspace: WorkspaceId,
    entity: &EntityRecord,
    relations: &[EntityRelationRecord],
) -> Result<(Vec<KnowledgeEntityBriefView>, Vec<KnowledgeDocumentView>), Refusal> {
    let mut named = Named::default();
    // The documents the entity's own names rest on, as its page shows them beside each name.
    for name in &entity.names {
        for statement in &name.statements {
            named.document(reader, workspace, &statement.source.source_id)?;
        }
    }
    named.relations(reader, workspace, relations)?;
    Ok((named.entities, named.documents))
}

/// Entity `id` of `workspace` as a list names it: the kept one if it was merged, by the first of
/// its names an import or the person states, else its first name. `None` when a client may not
/// see it or it is another workspace's.
fn brief(
    reader: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<Option<KnowledgeEntityBriefView>, Refusal> {
    let Some(entity) =
        ledger::knowledge_entity(reader, workspace, id, CLIENT_CEILING).map_err(refusal)?
    else {
        return Ok(None);
    };
    Ok(Some(brief_of(&entity)))
}

fn brief_of(entity: &EntityRecord) -> KnowledgeEntityBriefView {
    let decided = |name: &&ledger::NameRecord| {
        name.statements
            .iter()
            .any(|statement| statement.tier != Tier::Inferred)
    };
    // The kept entity's own names before those of entities merged into it: after a merge, the
    // entity is still called what the person kept.
    let own = |name: &&ledger::NameRecord| {
        name.statements
            .iter()
            .any(|statement| statement.entity_id == entity.id)
    };
    let shown = entity
        .names
        .iter()
        .find(|name| own(name) && decided(name))
        .or_else(|| entity.names.iter().find(own))
        .or_else(|| entity.names.iter().find(decided))
        .or_else(|| entity.names.first());
    KnowledgeEntityBriefView {
        entity_id: entity.id.clone(),
        kind: entity.kind.clone(),
        name: shown.map(|name| name.name.clone()).unwrap_or_default(),
        proposed_only: !entity.names.iter().any(|name| decided(&name)),
    }
}

/// Document version `source_id` of `workspace`, by its file name, never its folder.
fn document(
    reader: &Connection,
    workspace: WorkspaceId,
    source_id: &str,
) -> Result<Option<KnowledgeDocumentView>, Refusal> {
    let found: Option<(String, i64, String)> = reader
        .query_row(
            "SELECT origin, version, data_class FROM sources WHERE id = ?1 AND workspace_id = ?2",
            params![source_id, workspace.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(internal)?;
    let Some((origin, version, data_class)) = found else {
        return Ok(None);
    };
    Ok(Some(KnowledgeDocumentView {
        source_id: source_id.to_string(),
        name: file_name(&origin),
        version: u32::try_from(version).unwrap_or(u32::MAX),
        data_class,
        synced_from: crate::sources::synced_from(reader, workspace, &origin)?,
    }))
}

fn merge_proposal_view(record: &MergeProposalRecord) -> KnowledgeMergeProposalView {
    KnowledgeMergeProposalView {
        merge_proposal_id: record.id.clone(),
        one: record.one_now.clone(),
        other: record.other_now.clone(),
        data_class: record.data_class.as_str().to_string(),
        sources: record.sources.iter().map(source_view).collect(),
        proposed_by_run: record.proposed_by_run.clone(),
        tainted: record.tainted,
        status: record.status.clone(),
        already_one: record.already_one,
        created_at_ms: record.created_at.unix_millis(),
    }
}

fn no_relations_view(record: &ledger::NoRelationsRecord) -> KnowledgeNoRelationsView {
    KnowledgeNoRelationsView {
        source_id: record.source_id.clone(),
        run_id: record.run_id.clone(),
        data_class: record.data_class.as_str().to_string(),
        created_at_ms: record.created_at.unix_millis(),
    }
}

/// `knowledge.review` (M8 T8.7): the proposals waiting for the person's yes, the decided
/// relations whose document changed, the merges runs proposed, and the documents a run said
/// state no relation (M9 T9.12). Writes nothing.
pub fn review(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let proposals = ledger::knowledge_waiting(&reader, workspace, CLIENT_CEILING, LISTING_MAX)
        .map_err(refusal)?;
    let looks = ledger::knowledge_to_look_at(&reader, workspace, CLIENT_CEILING, LISTING_MAX)
        .map_err(refusal)?;
    let merges = ledger::knowledge_merge_proposals(&reader, workspace, CLIENT_CEILING, LISTING_MAX)
        .map_err(refusal)?;
    let (imports, imports_more) =
        crate::knowledge::imports_waiting(&reader, workspace, CLIENT_CEILING, LISTING_MAX)?;
    let silent =
        ledger::knowledge_without_relations(&reader, workspace, CLIENT_CEILING, LISTING_MAX)
            .map_err(refusal)?;
    let mut named = Named::default();
    named.relations(&reader, workspace, &proposals.items)?;
    named.relations(&reader, workspace, &looks.items)?;
    for said in &silent.items {
        named.document(&reader, workspace, &said.source_id)?;
    }
    for merge in &merges.items {
        named.entity(&reader, workspace, &merge.one_now)?;
        named.entity(&reader, workspace, &merge.other_now)?;
        for source in &merge.sources {
            named.document(&reader, workspace, &source.source_id)?;
        }
    }
    Ok(Message::KnowledgeReviewListing(KnowledgeReviewListing {
        proposals: proposals.items.iter().map(relation_view).collect(),
        proposals_more: proposals.more,
        to_look_at: looks.items.iter().map(relation_view).collect(),
        to_look_at_more: looks.more,
        merges: merges.items.iter().map(merge_proposal_view).collect(),
        merges_more: merges.more,
        entities: named.entities,
        documents: named.documents,
        imports,
        imports_more,
        no_relations: silent.items.iter().map(no_relations_view).collect(),
        no_relations_more: silent.more,
    }))
}

/// `knowledge.related` (M8 T8.7; ADR-035, 13): the organization's relations resting on a
/// document version, or those a run proposed as they stand now, with the documents it said state
/// no relation (M9 T9.12); at most 50 of each.
pub fn related(
    database: &Database,
    workspace: WorkspaceId,
    asked: &KnowledgeRelated,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let listed = match (&asked.source_id, &asked.run_id) {
        (Some(source), None) => ledger::knowledge_resting_on(
            &reader,
            workspace,
            source,
            CLIENT_CEILING,
            ledger::RELATED_KNOWLEDGE_MAX,
        ),
        (None, Some(run)) => ledger::knowledge_proposed_by(
            &reader,
            workspace,
            run,
            CLIENT_CEILING,
            ledger::RELATED_KNOWLEDGE_MAX,
        ),
        _ => return Err(invalid("name a document version or a run, not both")),
    }
    .map_err(refusal)?;
    let silent = match &asked.run_id {
        Some(run) => ledger::knowledge_none_found_by(
            &reader,
            workspace,
            run,
            CLIENT_CEILING,
            ledger::RELATED_KNOWLEDGE_MAX,
        )
        .map_err(refusal)?,
        None => ledger::Listed {
            items: Vec::new(),
            more: false,
        },
    };
    let mut named = Named::default();
    named.relations(&reader, workspace, &listed.items)?;
    for said in &silent.items {
        named.document(&reader, workspace, &said.source_id)?;
    }
    Ok(Message::KnowledgeRelatedListing(KnowledgeRelatedListing {
        relations: listed.items.iter().map(relation_view).collect(),
        more: listed.more,
        entities: named.entities,
        documents: named.documents,
        no_relations: silent.items.iter().map(no_relations_view).collect(),
        no_relations_more: silent.more,
    }))
}

/// The change message a preview is of, without a confirmation: its `change_subject` is what the
/// native confirmation binds.
fn change_of(preview: &KnowledgeDecisionPreview) -> Result<Message, Refusal> {
    let one = |value: &Option<String>, what: &str| {
        value
            .clone()
            .ok_or_else(|| invalid(format!("a {} names its {what}", preview.action)))
    };
    let marked = !preview.newer_versions.is_empty() || !preview.removals.is_empty();
    if preview.action == "MERGE" && marked {
        return Err(invalid(
            "a MERGE names no newer versions or removals: only a decision on relations does",
        ));
    }
    match preview.action.as_str() {
        "CONFIRM" => Ok(Message::KnowledgeConfirm(KnowledgeConfirm {
            relation_version_ids: preview.relation_version_ids.clone(),
            newer_versions: preview.newer_versions.clone(),
            removals: preview.removals.clone(),
            confirmed: None,
        })),
        "LOOK" => Ok(Message::KnowledgeLook(KnowledgeLook {
            relation_version_ids: preview.relation_version_ids.clone(),
            newer_versions: preview.newer_versions.clone(),
            removals: preview.removals.clone(),
            confirmed: None,
        })),
        "CORRECT" => {
            let [version] = preview.relation_version_ids.as_slice() else {
                return Err(invalid("a correction decides on one relation"));
            };
            Ok(Message::KnowledgeCorrect(KnowledgeCorrect {
                relation_version_id: version.clone(),
                kind: one(&preview.kind, "kind")?,
                from: one(&preview.from, "first entity")?,
                to: one(&preview.to, "second entity")?,
                newer_versions: preview.newer_versions.clone(),
                removals: preview.removals.clone(),
                confirmed: None,
            }))
        }
        "MERGE" => {
            if !preview.relation_version_ids.is_empty() {
                return Err(invalid("a merge decides on two entities, not on relations"));
            }
            Ok(Message::KnowledgeMerge(KnowledgeMerge {
                kept: one(&preview.kept, "entity kept")?,
                merged: one(&preview.merged, "entity merged")?,
                merge_proposal_id: preview.merge_proposal_id.clone(),
                confirmed: None,
            }))
        }
        other => Err(invalid(format!(
            "`{other}` is not a decision: CONFIRM, LOOK, CORRECT or MERGE"
        ))),
    }
}

/// The preview of a change message: `knowledge.confirm`, `knowledge.look`, `knowledge.correct`
/// or `knowledge.merge`, without its confirmation.
fn preview_of(message: &Message) -> KnowledgeDecisionPreview {
    let mut preview = KnowledgeDecisionPreview {
        action: String::new(),
        relation_version_ids: Vec::new(),
        newer_versions: Vec::new(),
        removals: Vec::new(),
        kind: None,
        from: None,
        to: None,
        kept: None,
        merged: None,
        merge_proposal_id: None,
    };
    match message {
        Message::KnowledgeConfirm(confirm) => {
            preview.action = "CONFIRM".to_string();
            preview.relation_version_ids = confirm.relation_version_ids.clone();
            preview.newer_versions = confirm.newer_versions.clone();
            preview.removals = confirm.removals.clone();
        }
        Message::KnowledgeLook(look) => {
            preview.action = "LOOK".to_string();
            preview.relation_version_ids = look.relation_version_ids.clone();
            preview.newer_versions = look.newer_versions.clone();
            preview.removals = look.removals.clone();
        }
        Message::KnowledgeCorrect(correct) => {
            preview.action = "CORRECT".to_string();
            preview.relation_version_ids = vec![correct.relation_version_id.clone()];
            preview.kind = Some(correct.kind.clone());
            preview.from = Some(correct.from.clone());
            preview.to = Some(correct.to.clone());
            preview.newer_versions = correct.newer_versions.clone();
            preview.removals = correct.removals.clone();
        }
        Message::KnowledgeMerge(merge) => {
            preview.action = "MERGE".to_string();
            preview.kept = Some(merge.kept.clone());
            preview.merged = Some(merge.merged.clone());
            preview.merge_proposal_id = merge.merge_proposal_id.clone();
        }
        _ => {}
    }
    preview
}

/// The digest a native confirmation shows: SHA-256 of `message`'s change subject as JSON, whose
/// keys serde_json keeps sorted, lower-case hex.
fn digest_of(message: &Message) -> String {
    let subject = delego_protocol::change_subject(message).unwrap_or_default();
    let bytes = serde_json::to_vec(&subject).unwrap_or_default();
    Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A batch's ids: at least one, at most the ledger's batch, none twice.
fn check_batch(ids: &[String]) -> Result<(), Refusal> {
    if ids.is_empty() {
        return Err(invalid("a decision names at least one relation"));
    }
    if ids.len() > ledger::CONFIRM_BATCH_MAX {
        return Err(invalid(format!(
            "a decision names at most {} relations",
            ledger::CONFIRM_BATCH_MAX
        )));
    }
    for (index, id) in ids.iter().enumerate() {
        if ids[..index].contains(id) {
            return Err(invalid("a decision names the same relation twice"));
        }
    }
    Ok(())
}

/// What decided relations need a look for now (M9 T9.8): the newer versions of their
/// documents and the removals, each once, sorted. A decision on them shows exactly these.
struct Marks {
    newer: Vec<String>,
    removals: Vec<String>,
}

impl Marks {
    fn of(relations: &[EntityRelationRecord]) -> Marks {
        let mut marks = Marks {
            newer: Vec::new(),
            removals: Vec::new(),
        };
        for record in relations {
            for newer in &record.newer_versions {
                if !marks.newer.contains(newer) {
                    marks.newer.push(newer.clone());
                }
            }
            for removal in &record.removals {
                if !marks.removals.contains(&removal.removal_id) {
                    marks.removals.push(removal.removal_id.clone());
                }
            }
        }
        marks.newer.sort();
        marks.removals.sort();
        marks
    }
}

/// The newer versions or removals a decision names: at most a batch of each, none twice.
fn check_shown(ids: &[String], what: &str) -> Result<(), Refusal> {
    if ids.len() > ledger::CONFIRM_BATCH_MAX {
        return Err(invalid(format!(
            "a decision names at most {} {what}",
            ledger::CONFIRM_BATCH_MAX
        )));
    }
    for (index, id) in ids.iter().enumerate() {
        if ids[..index].contains(id) {
            return Err(invalid(format!(
                "a decision names the same one of {what} twice"
            )));
        }
    }
    Ok(())
}

/// That a decision on `relations` names exactly the newer versions and removals they need a
/// look for now (M9 T9.8).
///
/// Invariant (independent review of T8.7, finding 1; T9.5's independent review, finding 2):
/// the confirmation shows what the decision will cover, and the decision covers only what it
/// names, so a document changed or removed since the window read the relations refuses it.
fn check_marks(
    relations: &[EntityRelationRecord],
    newer_versions: &[String],
    removals: &[String],
) -> Result<Marks, Refusal> {
    check_shown(newer_versions, "newer versions")?;
    check_shown(removals, "removals")?;
    let needed = Marks::of(relations);
    let (mut newer, mut gone) = (newer_versions.to_vec(), removals.to_vec());
    newer.sort();
    gone.sort();
    if newer != needed.newer || gone != needed.removals {
        return Err(invalid(
            "the documents these relations rest on changed since the window read them: look again",
        ));
    }
    Ok(needed)
}

/// The newer versions and the removed documents `marks` names, as the confirmation shows them:
/// each by the document version `named` knows, the removed ones with their reasons.
fn show_marks(
    view: &mut KnowledgeDecisionView,
    named: &Named,
    relations: &[EntityRelationRecord],
    marks: &Marks,
) {
    for source_id in &marks.newer {
        if let Some(document) = named
            .documents
            .iter()
            .find(|known| &known.source_id == source_id)
        {
            view.newer.push(document.clone());
        }
    }
    for removal_id in &marks.removals {
        let removal = relations
            .iter()
            .flat_map(|record| record.removals.iter())
            .find(|removal| &removal.removal_id == removal_id);
        let Some(removal) = removal else {
            continue;
        };
        if let Some(document) = named
            .documents
            .iter()
            .find(|known| known.source_id == removal.source_id)
        {
            view.removed.push(KnowledgeRemovedView {
                removal_id: removal.removal_id.clone(),
                reason: removal.reason.as_str().to_string(),
                document: document.clone(),
            });
        }
    }
}

/// Relation version `id` of `workspace`, as a client may see it.
fn version(
    reader: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<EntityRelationRecord, Refusal> {
    ledger::knowledge_relation_version(reader, workspace, id, CLIENT_CEILING)
        .map_err(refusal)?
        .ok_or_else(|| invalid(format!("no relation `{id}` in this workspace")))
}

/// That the enabled schema declares `kind` between entities of `from` and `to`.
fn check_kind(
    reader: &Connection,
    workspace: WorkspaceId,
    kind: &str,
    from: &KnowledgeEntityBriefView,
    to: &KnowledgeEntityBriefView,
) -> Result<(), Refusal> {
    let schema = ledger::enabled_knowledge_schema(reader, workspace)
        .map_err(refusal)?
        .ok_or_else(|| invalid("no knowledge schema is enabled"))?;
    if schema.schema.relation_kind(kind).is_none() {
        return Err(invalid(format!(
            "`{kind}` is not a relation kind of the enabled schema"
        )));
    }
    if !schema.schema.joins(kind, &from.kind, &to.kind) {
        return Err(invalid(format!(
            "{kind} does not join {} to {}",
            from.kind, to.kind
        )));
    }
    Ok(())
}

fn existing(
    reader: &Connection,
    workspace: WorkspaceId,
    id: &str,
) -> Result<KnowledgeEntityBriefView, Refusal> {
    brief(reader, workspace, id)?
        .ok_or_else(|| invalid(format!("no entity `{id}` in this workspace")))
}

fn line(named: &Named, kind: &str, from: &str, to: &str) -> KnowledgeImportLineView {
    KnowledgeImportLineView {
        kind: kind.to_string(),
        from: named.name_of(from),
        to: named.name_of(to),
    }
}

/// What the decision `preview` describes would do, from Core's record, or why it is refused:
/// the same refusals as the decision itself. Writes nothing. One function per decision, so each
/// one's checks and what its confirmation shows stand on their own (independent review of T8.7,
/// finding 5).
pub fn decision_preview(
    database: &Database,
    workspace: WorkspaceId,
    preview: &KnowledgeDecisionPreview,
) -> Result<KnowledgeDecisionView, Refusal> {
    let change = change_of(preview)?;
    let reader = database.reader().map_err(internal)?;
    let mut view = KnowledgeDecisionView {
        action: preview.action.clone(),
        count: 0,
        documents: Vec::new(),
        new_entities: Vec::new(),
        lines: Vec::new(),
        corrected: None,
        kept: None,
        merged: None,
        tainted: 0,
        data_class: DataClass::Public.as_str().to_string(),
        newer: Vec::new(),
        removed: Vec::new(),
        digest: digest_of(&change),
    };
    match &change {
        Message::KnowledgeConfirm(confirm) => {
            confirm_preview(&reader, workspace, confirm, &mut view)?;
        }
        Message::KnowledgeLook(look) => look_preview(&reader, workspace, look, &mut view)?,
        Message::KnowledgeCorrect(correct) => {
            correct_preview(&reader, workspace, correct, &mut view)?;
        }
        Message::KnowledgeMerge(merge) => merge_preview(&reader, workspace, merge, &mut view)?,
        _ => return Err(invalid("not a decision")),
    }
    Ok(view)
}

/// The relations a decision is on, as its confirmation shows them: their count, how many a run
/// that had read untrusted content proposed, their highest class, at most `PREVIEW_LINES` of
/// them by their ends' names, and the document versions `documents` names, once each.
///
/// Invariant (independent review of T8.7, finding 4): Core orders the relations, those such a
/// run proposed first, then by id, so the order the window sent never chooses which ones the
/// confirmation names.
fn describe(
    view: &mut KnowledgeDecisionView,
    named: &Named,
    mut relations: Vec<EntityRelationRecord>,
    documents: &[String],
) {
    relations.sort_by(|one, other| {
        other
            .tainted
            .cmp(&one.tainted)
            .then_with(|| one.id.cmp(&other.id))
    });
    let mut class = DataClass::Public;
    for record in &relations {
        class = class.max(record.data_class);
        if record.tainted {
            view.tainted += 1;
        }
    }
    view.count = u32::try_from(relations.len()).unwrap_or(u32::MAX);
    view.data_class = class.as_str().to_string();
    view.lines = relations
        .iter()
        .take(PREVIEW_LINES)
        .map(|record| line(named, &record.kind, &record.from, &record.to))
        .collect();
    shown_documents(view, named, documents);
}

/// The document versions `documents` names that `named` knows, once each, in order.
fn shown_documents(view: &mut KnowledgeDecisionView, named: &Named, documents: &[String]) {
    for source_id in documents {
        if let Some(document) = named
            .documents
            .iter()
            .find(|known| &known.source_id == source_id)
            && !view.documents.contains(document)
        {
            view.documents.push(document.clone());
        }
    }
}

/// The document versions `relations` rest on, in order.
fn sources_of(relations: &[EntityRelationRecord]) -> Vec<String> {
    relations
        .iter()
        .flat_map(|record| record.sources.iter().map(|s| s.source_id.clone()))
        .collect()
}

/// CONFIRM: proposals waiting for the person's yes, and the entities only proposals name, whose
/// names are confirmed with them (Silviu, 13 Dec 2026).
fn confirm_preview(
    reader: &Connection,
    workspace: WorkspaceId,
    confirm: &KnowledgeConfirm,
    view: &mut KnowledgeDecisionView,
) -> Result<(), Refusal> {
    check_batch(&confirm.relation_version_ids)?;
    let mut relations = Vec::new();
    for id in &confirm.relation_version_ids {
        let record = version(reader, workspace, id)?;
        if record.status != RelationStatus::Current || record.tier != Tier::Inferred {
            return Err(invalid(format!(
                "only a proposal waiting for the person's yes is confirmed: `{id}` is not one"
            )));
        }
        let (from, to) = (
            existing(reader, workspace, &record.from)?,
            existing(reader, workspace, &record.to)?,
        );
        check_kind(reader, workspace, &record.kind, &from, &to)?;
        relations.push(record);
    }
    let marks = check_marks(&relations, &confirm.newer_versions, &confirm.removals)?;
    let mut named = Named::default();
    named.relations(reader, workspace, &relations)?;
    show_marks(view, &named, &relations, &marks);
    let confirmed_with =
        ledger::knowledge_entities_confirmed_with(reader, workspace, &confirm.relation_version_ids)
            .map_err(refusal)?;
    for id in confirmed_with {
        if let Some(entity) = brief(reader, workspace, &id)?
            && entity.proposed_only
        {
            view.new_entities.push(entity);
        }
    }
    let documents = sources_of(&relations);
    describe(view, &named, relations, &documents);
    Ok(())
}

/// LOOK: decided relations whose documents have newer versions, or are removed, said to still
/// hold against them.
///
/// Invariant (independent review of T8.7, finding 1): the newer versions and removals the look
/// names are exactly those its relations need a look for now (M9 T9.8: removals too), so its
/// confirmation shows what the look will clear; one added since the window read them refuses
/// it.
fn look_preview(
    reader: &Connection,
    workspace: WorkspaceId,
    look: &KnowledgeLook,
    view: &mut KnowledgeDecisionView,
) -> Result<(), Refusal> {
    check_batch(&look.relation_version_ids)?;
    if look.newer_versions.is_empty() && look.removals.is_empty() {
        return Err(invalid(
            "a look names the newer versions, or the removals, it was shown",
        ));
    }
    let mut relations = Vec::new();
    for id in &look.relation_version_ids {
        let record = version(reader, workspace, id)?;
        if record.status != RelationStatus::Current {
            return Err(invalid(format!(
                "`{id}` is not a relation's current version"
            )));
        }
        if record.tier == Tier::Inferred {
            return Err(invalid(format!(
                "`{id}` is a proposal: confirm, correct or reject it"
            )));
        }
        if !record.needs_look {
            return Err(invalid(format!("`{id}` needs no look")));
        }
        relations.push(record);
    }
    let marks = check_marks(&relations, &look.newer_versions, &look.removals)?;
    let mut named = Named::default();
    named.relations(reader, workspace, &relations)?;
    show_marks(view, &named, &relations, &marks);
    describe(view, &named, relations, &marks.newer);
    Ok(())
}

/// CORRECT: the person's statement in place of a relation's current version, between two
/// existing entities as they are read.
fn correct_preview(
    reader: &Connection,
    workspace: WorkspaceId,
    correct: &KnowledgeCorrect,
    view: &mut KnowledgeDecisionView,
) -> Result<(), Refusal> {
    let record = version(reader, workspace, &correct.relation_version_id)?;
    if record.status != RelationStatus::Current {
        return Err(invalid(
            "only a relation's current version is corrected: decide on its latest version",
        ));
    }
    let (from, to) = (
        existing(reader, workspace, &correct.from)?,
        existing(reader, workspace, &correct.to)?,
    );
    // Only an entity a list shows, never one already read as another: the confirmation would
    // name the one kept (independent review of T8.7, finding 3).
    if from.entity_id != correct.from || to.entity_id != correct.to {
        return Err(invalid(
            "this entity is merged into another: state the relation with the one kept",
        ));
    }
    if from.entity_id == to.entity_id {
        return Err(invalid(
            "a relation joins two entities, not one with itself",
        ));
    }
    check_kind(reader, workspace, &correct.kind, &from, &to)?;
    if correct.kind == record.kind && from.entity_id == record.from && to.entity_id == record.to {
        return Err(invalid("a correction changes the kind or an end"));
    }
    let relations = vec![record];
    let marks = check_marks(&relations, &correct.newer_versions, &correct.removals)?;
    let mut named = Named::default();
    named.entities.push(from.clone());
    named.entities.push(to.clone());
    named.relations(reader, workspace, &relations)?;
    show_marks(view, &named, &relations, &marks);
    view.corrected = Some(line(&named, &correct.kind, &from.entity_id, &to.entity_id));
    let documents = sources_of(&relations);
    describe(view, &named, relations, &documents);
    Ok(())
}

/// MERGE: two entities of one kind, read as one from then on, perhaps as a run proposed.
///
/// Invariant (independent review of T8.7, finding 2): when a run proposed it, the confirmation
/// shows that proposal's taint, its class and the documents it rests on, as the others show
/// their proposals'.
fn merge_preview(
    reader: &Connection,
    workspace: WorkspaceId,
    merge: &KnowledgeMerge,
    view: &mut KnowledgeDecisionView,
) -> Result<(), Refusal> {
    let (kept, merged) = (
        existing(reader, workspace, &merge.kept)?,
        existing(reader, workspace, &merge.merged)?,
    );
    // Only the entity a list shows, never one already read as another.
    if kept.entity_id != merge.kept || merged.entity_id != merge.merged {
        return Err(invalid(
            "this entity is already merged into another: merge with the one kept",
        ));
    }
    if kept.entity_id == merged.entity_id {
        return Err(invalid("an entity is not merged into itself"));
    }
    if kept.kind != merged.kind {
        return Err(invalid("a merge joins two entities of the same kind"));
    }
    let theirs =
        ledger::knowledge_relations(reader, workspace, CLIENT_CEILING, Some(&kept.entity_id))
            .map_err(refusal)?;
    if theirs
        .iter()
        .any(|relation| relation.from == merged.entity_id || relation.to == merged.entity_id)
    {
        return Err(invalid(
            "a current relation joins them: reject or correct it before merging them",
        ));
    }
    let others =
        ledger::knowledge_relations(reader, workspace, CLIENT_CEILING, Some(&merged.entity_id))
            .map_err(refusal)?;
    let mut class = DataClass::Public;
    for record in theirs.iter().chain(&others) {
        class = class.max(record.data_class);
    }
    if let Some(id) = &merge.merge_proposal_id {
        let proposal = ledger::knowledge_merge_proposal(reader, workspace, id)
            .map_err(refusal)?
            .ok_or_else(|| invalid(format!("no merge proposal `{id}` in this workspace")))?;
        if proposal.status != "PROPOSED" {
            return Err(invalid("this merge proposal was already decided"));
        }
        let mut proposed = [proposal.one_now.as_str(), proposal.other_now.as_str()];
        let mut asked = [kept.entity_id.as_str(), merged.entity_id.as_str()];
        proposed.sort_unstable();
        asked.sort_unstable();
        if proposed != asked {
            return Err(invalid("this merge proposal is about two other entities"));
        }
        class = class.max(proposal.data_class);
        view.tainted = u32::from(proposal.tainted);
        let mut named = Named::default();
        let documents: Vec<String> = proposal
            .sources
            .iter()
            .map(|source| source.source_id.clone())
            .collect();
        for source_id in &documents {
            named.document(reader, workspace, source_id)?;
        }
        shown_documents(view, &named, &documents);
    }
    view.count = u32::try_from(theirs.len() + others.len()).unwrap_or(u32::MAX);
    view.data_class = class.as_str().to_string();
    view.kept = Some(kept);
    view.merged = Some(merged);
    Ok(())
}

/// Checks a decision before its confirmation is asked for: what its preview refuses, it refuses.
pub fn check(
    database: &Database,
    workspace: WorkspaceId,
    message: &Message,
) -> Result<(), Refusal> {
    decision_preview(database, workspace, &preview_of(message)).map(|_| ())
}

/// Whether the decision `message` (`knowledge.confirm`, `knowledge.look`, `knowledge.correct` or
/// `knowledge.merge`) may be made now, and who makes it (ADR-035, 12; ADR-012).
///
/// Invariants: a decision its preview refuses is refused first, so the person is never asked
/// about one that would not be made; from the desktop, only with a native confirmation of this
/// very decision (its `change_subject`: the exact set); from `ctl`, only in development builds;
/// a confirmation of another decision is refused, whoever sends it.
pub fn may_decide(
    database: &Database,
    workspace: WorkspaceId,
    message: &Message,
    client: Client,
    dev_approvals: bool,
) -> Result<&'static str, Refusal> {
    let confirmed = match message {
        Message::KnowledgeConfirm(confirm) => confirm.confirmed.as_ref(),
        Message::KnowledgeLook(look) => look.confirmed.as_ref(),
        Message::KnowledgeCorrect(correct) => correct.confirmed.as_ref(),
        Message::KnowledgeMerge(merge) => merge.confirmed.as_ref(),
        _ => return Err(internal("not a decision on the entity layer")),
    };
    let subject = delego_protocol::change_subject(message)
        .ok_or_else(|| internal("a decision has a change subject"))?;
    check(database, workspace, message)?;
    if let Some(confirmed) = confirmed
        && confirmed != &subject
    {
        return Err((
            ErrorCode::Refused,
            "the confirmation was for another decision".to_string(),
        ));
    }
    match client {
        Client::Desktop if confirmed.is_some() => Ok(keeper(client)),
        Client::Desktop => Err((
            ErrorCode::ConfirmationRequired,
            "a decision on the organization's records is completed only in the native \
             confirmation (ADR-035)"
                .to_string(),
        )),
        Client::Engine if dev_approvals => Ok(keeper(client)),
        Client::Engine => Err((
            ErrorCode::Refused,
            "make this decision in the desktop, in its native confirmation (ADR-035); ctl makes \
             it only in development builds"
                .to_string(),
        )),
    }
}

fn decided(records: &[EntityRelationRecord]) -> Message {
    Message::KnowledgeDecided(KnowledgeDecided {
        relations: records.iter().map(relation_view).collect(),
    })
}

/// `knowledge.confirm`, once confirmed: the proposals become CONFIRMED, with their names.
pub fn confirm(
    database: &Database,
    workspace: WorkspaceId,
    confirm: &KnowledgeConfirm,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let made = ledger::confirm_relations(
        database,
        workspace,
        &confirm.relation_version_ids,
        SystemIds,
        // It covers the newer versions and removals its confirmation showed (M9 T9.8).
        ledger::PersonDecision {
            by,
            removals: &confirm.removals,
            newer_versions: &confirm.newer_versions,
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(decided(&made))
}

/// `knowledge.look`, once confirmed: the relations still hold against their documents' newer
/// versions.
pub fn look(
    database: &Database,
    workspace: WorkspaceId,
    look: &KnowledgeLook,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let looked = ledger::look_at_relations(
        database,
        ledger::RelationLook {
            workspace,
            versions: look.relation_version_ids.clone(),
            newer_versions: look.newer_versions.clone(),
            removals: look.removals.clone(),
            by: by.to_string(),
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(decided(&looked))
}

/// `knowledge.correct`, once confirmed: the person's statement, CONFIRMED.
pub fn correct(
    database: &Database,
    workspace: WorkspaceId,
    correct: &KnowledgeCorrect,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let made = ledger::correct_relation(
        database,
        RelationCorrection {
            workspace,
            version: correct.relation_version_id.clone(),
            id: EntityRelationId::new(&mut SystemIds),
            kind: correct.kind.clone(),
            from: correct.from.clone(),
            to: correct.to.clone(),
            by: by.to_string(),
            removals: correct.removals.clone(),
            newer_versions: correct.newer_versions.clone(),
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(decided(&[made]))
}

/// `knowledge.reject`: it narrows, so it needs no confirmation.
pub fn reject(
    database: &Database,
    workspace: WorkspaceId,
    reject: &KnowledgeReject,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let rejected = ledger::reject_relation(
        database,
        workspace,
        &reject.relation_version_id,
        by,
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(decided(&[rejected]))
}

/// `knowledge.merge`, once confirmed.
pub fn merge(
    database: &Database,
    workspace: WorkspaceId,
    merge: &KnowledgeMerge,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::merge_entities(
        database,
        EntityMerge {
            workspace,
            id: EntityMergeId::new(&mut SystemIds),
            kept: merge.kept.clone(),
            merged: merge.merged.clone(),
            by: by.to_string(),
            proposal: merge.merge_proposal_id.clone(),
        },
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::KnowledgeMerged(KnowledgeMerged {
        merge_id: record.id,
        kept: record.kept,
        merged: record.merged,
        undone: false,
    }))
}

/// `knowledge.merge_undo`: the two are read apart again; it narrows.
pub fn merge_undo(
    database: &Database,
    workspace: WorkspaceId,
    undo: &KnowledgeMergeUndo,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let Some(merge) =
        ledger::knowledge_merge_of(&reader, workspace, &undo.merged).map_err(refusal)?
    else {
        return Err((
            ErrorCode::NotFound,
            format!("no merge of `{}` to undo", undo.merged),
        ));
    };
    drop(reader);
    let record =
        ledger::undo_merge(database, workspace, &merge, by, event(), now).map_err(refusal)?;
    Ok(Message::KnowledgeMerged(KnowledgeMerged {
        merge_id: record.id,
        kept: record.kept,
        merged: record.merged,
        undone: true,
    }))
}

/// `knowledge.merge_reject`: it narrows.
pub fn merge_reject(
    database: &Database,
    workspace: WorkspaceId,
    reject: &KnowledgeMergeReject,
    by: &str,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let record = ledger::reject_merge_proposal(
        database,
        workspace,
        &reject.merge_proposal_id,
        by,
        event(),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::KnowledgeMergeProposalRejected(
        KnowledgeMergeProposalRejected {
            merge_proposal_id: record.id,
        },
    ))
}

/// Gate Q8 for the person's decisions on the entity layer (M8 T8.7; ADR-035, 12): the window
/// alone never makes one, a confirmation of another set is refused, and a decision its preview
/// refuses is refused before anyone is asked.
#[cfg(test)]
mod tests {
    use super::*;
    use delego_domain::{
        AttemptId, Clock, EntityId, EntityNameId, EventId, OperationId, RunId, SideEffectClass,
        TaskId,
    };
    use delego_ledger::{
        At, AttemptResult, EntityStatement, KnowledgeProposal, KnowledgeSource, NamedEntity,
        NewOperation, NewRun, OperationKind, ProposedEntity, ProposedMerge, ProposedRelation,
        RelationStatement, Statement, ToolIdentity,
    };
    use delego_policy::{Basis, Decision, POLICY_VERSION};
    use serde_json::{Value, json};

    const NOW: Timestamp = Timestamp::from_unix_millis(1_797_000_000_000);
    const W5_SCHEMA: &str = include_str!("../../../fixtures/w5/schema.json");

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            NOW
        }
    }

    fn id() -> EventId {
        EventId::new(&mut SystemIds)
    }

    struct Fixture {
        database: Database,
        workspace: WorkspaceId,
        /// Two proposals of one run, from the notes.
        proposals: Vec<String>,
        /// A SOURCE relation whose table has a newer version: it needs a look.
        imported: String,
        /// Two SERVER entities no relation joins, and an APPLICATION.
        servers: (String, String),
        application: String,
    }

    fn add_version(
        database: &Database,
        workspace: WorkspaceId,
        id: &str,
        origin: &str,
        version: i64,
    ) {
        let (id, origin, workspace) = (id.to_string(), origin.to_string(), workspace.to_string());
        database
            .writer()
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type,
                                          size, taint, fetched_at, data_class)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'text/plain', 10, 0, ?6, 'INTERNAL')",
                    params![
                        id,
                        workspace,
                        origin,
                        version,
                        vec![7u8; 32],
                        NOW.unix_millis() + version
                    ],
                )?;
                for ordinal in 0..4 {
                    tx.execute(
                        "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'text')",
                        params![id, ordinal],
                    )?;
                }
                Ok(())
            })
            .expect("source");
    }

    fn passage(source: &str, passage: u32) -> KnowledgeSource {
        KnowledgeSource {
            source_id: source.to_string(),
            at: At::Passage(passage),
        }
    }

    fn row(source: &str, row: u32) -> KnowledgeSource {
        KnowledgeSource {
            source_id: source.to_string(),
            at: At::Row(row),
        }
    }

    fn imported_entity(
        database: &Database,
        workspace: WorkspaceId,
        kind: &str,
        name: &str,
        at: u32,
    ) -> String {
        ledger::state_entity(
            database,
            EntityStatement {
                workspace,
                entity: EntityId::new(&mut SystemIds),
                name_id: EntityNameId::new(&mut SystemIds),
                kind: kind.to_string(),
                name: name.to_string(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: vec![row("table-v1", at)],
                },
            },
            id(),
            NOW,
        )
        .expect("entity")
        .entity_id
    }

    /// A run that read the notes through `source.read`, and its proposals.
    fn proposals(database: &Database, workspace: WorkspaceId) -> Vec<String> {
        let run = RunId::new(&mut SystemIds);
        ledger::create_run(
            database,
            NewRun {
                workspace,
                task: TaskId::new(&mut SystemIds),
                run,
                owner: "silviu".to_string(),
                goal: "Propose".to_string(),
                acceptance: json!({}),
                pinned_config: json!({"data_class": "INTERNAL"}),
                deadline_at: None,
                follows: None,
            },
            id(),
            NOW,
        )
        .expect("run");
        let fence = ledger::claim(database, run, "worker", NOW, 3_600_000, id())
            .expect("claim")
            .expect("free")
            .fence();
        ledger::activate(database, fence, id(), NOW).expect("active");
        let op = OperationId::new(&mut SystemIds);
        ledger::propose(
            database,
            fence,
            NewOperation {
                id: op,
                step_key: "read".to_string(),
                kind: OperationKind::Tool,
                digest: Some([1; 32]),
                tool: Some(ToolIdentity {
                    id: "source.read".to_string(),
                    version: "1".to_string(),
                    class: SideEffectClass::R1,
                }),
            },
            id(),
            NOW,
        )
        .expect("propose");
        let attempt = ledger::begin_attempt(
            database,
            fence,
            op,
            Decision::Allow {
                basis: Basis::ClassDefault,
                policy_version: POLICY_VERSION,
            },
            AttemptId::new(&mut SystemIds),
            id(),
            NOW,
        )
        .expect("dispatch");
        ledger::end_attempt(
            database,
            fence,
            op,
            attempt.id.parse().expect("attempt"),
            AttemptResult::Succeeded {
                receipt: json!({"source_id": "notes-v1", "start": 0, "next": 4}),
            },
            id(),
            NOW,
        )
        .expect("receipt");
        let named = |kind: &str, name: &str| NamedEntity {
            kind: kind.to_string(),
            name: name.to_string(),
        };
        ledger::propose_knowledge(
            database,
            KnowledgeProposal {
                workspace,
                run,
                key: "op-1".to_string(),
                entities: vec![
                    ProposedEntity {
                        kind: "APPLICATION".to_string(),
                        name: "Pallet".to_string(),
                        source: passage("notes-v1", 1),
                    },
                    ProposedEntity {
                        kind: "SERVER".to_string(),
                        name: "HFX-APP09".to_string(),
                        source: passage("notes-v1", 1),
                    },
                    // An imported entity the run names too: confirmed with the relation, it is
                    // not new.
                    ProposedEntity {
                        kind: "SERVER".to_string(),
                        name: "HFX-DB01".to_string(),
                        source: passage("notes-v1", 2),
                    },
                ],
                relations: vec![
                    ProposedRelation {
                        kind: "RUNS_ON".to_string(),
                        from: named("APPLICATION", "Pallet"),
                        to: named("SERVER", "HFX-APP09"),
                        sources: vec![passage("notes-v1", 1)],
                    },
                    ProposedRelation {
                        kind: "RUNS_ON".to_string(),
                        from: named("APPLICATION", "Pallet"),
                        to: named("SERVER", "HFX-DB01"),
                        sources: vec![passage("notes-v1", 2)],
                    },
                ],
                // Its two servers are one, it says: for the person to decide.
                merges: vec![ProposedMerge {
                    one: named("SERVER", "HFX-APP09"),
                    other: named("SERVER", "HFX-DB01"),
                    sources: vec![passage("notes-v1", 2)],
                }],
                no_relations_in: Vec::new(),
            },
            SystemIds,
            NOW,
        )
        .expect("proposed")
        .relations
    }

    fn fixture(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!(
            "delego-knowledge-decide-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
        let workspace = WorkspaceId::new(&mut SystemIds);
        ledger::create_workspace(&database, workspace, "w", id(), NOW).expect("workspace");
        add_version(&database, workspace, "table-v1", "file:servers.csv", 1);
        add_version(&database, workspace, "notes-v1", "file:it-notes.md", 1);
        let schema = ledger::add_knowledge_schema(&database, workspace, W5_SCHEMA, id(), NOW)
            .expect("schema");
        ledger::enable_knowledge_schema(&database, workspace, &schema.digest, "silviu", id(), NOW)
            .expect("enabled");
        let db01 = imported_entity(&database, workspace, "SERVER", "HFX-DB01", 2);
        let db02 = imported_entity(&database, workspace, "SERVER", "HFX-DB02", 3);
        let application = imported_entity(&database, workspace, "APPLICATION", "FreightDesk", 4);
        let imported = ledger::state_relation(
            &database,
            RelationStatement {
                workspace,
                id: EntityRelationId::new(&mut SystemIds),
                kind: "RUNS_ON".to_string(),
                from: application.clone(),
                to: db02.clone(),
                statement: Statement::Imported {
                    by: "silviu".to_string(),
                    sources: vec![row("table-v1", 5)],
                },
                key: None,
            },
            id(),
            NOW,
        )
        .expect("imported")
        .id;
        let proposals = proposals(&database, workspace);
        add_version(&database, workspace, "table-v2", "file:servers.csv", 2);
        let servers = (
            db01,
            imported_entity(&database, workspace, "SERVER", "HFX-SQL01", 6),
        );
        Fixture {
            database,
            workspace,
            proposals,
            imported,
            servers,
            application,
        }
    }

    fn confirm(ids: &[String], confirmed: Option<Value>) -> Message {
        Message::KnowledgeConfirm(KnowledgeConfirm {
            relation_version_ids: ids.to_vec(),
            newer_versions: Vec::new(),
            removals: Vec::new(),
            confirmed,
        })
    }

    fn look(version: &str, shown: &str) -> Message {
        Message::KnowledgeLook(KnowledgeLook {
            relation_version_ids: vec![version.to_string()],
            newer_versions: vec![shown.to_string()],
            removals: Vec::new(),
            confirmed: None,
        })
    }

    fn correct(f: &Fixture, newer: &[&str]) -> Message {
        Message::KnowledgeCorrect(KnowledgeCorrect {
            relation_version_id: f.proposals[0].clone(),
            kind: "RUNS_ON".to_string(),
            from: f.application.clone(),
            to: f.servers.0.clone(),
            newer_versions: newer.iter().map(|id| id.to_string()).collect(),
            removals: Vec::new(),
            confirmed: None,
        })
    }

    fn subject(message: &Message) -> Option<Value> {
        delego_protocol::change_subject(message)
    }

    fn code(result: Result<&'static str, Refusal>) -> Result<&'static str, ErrorCode> {
        result.map_err(|(code, _)| code)
    }

    impl Fixture {
        fn may(
            &self,
            message: &Message,
            client: Client,
            dev: bool,
        ) -> Result<&'static str, ErrorCode> {
            code(may_decide(
                &self.database,
                self.workspace,
                message,
                client,
                dev,
            ))
        }

        fn waiting(&self) -> usize {
            let reader = self.database.reader().expect("reader");
            ledger::knowledge_waiting(&reader, self.workspace, CLIENT_CEILING, 10)
                .expect("waiting")
                .items
                .len()
        }
    }

    /// Every decision a native confirmation completes, with its preview's ids.
    fn decisions(f: &Fixture) -> Vec<Message> {
        vec![
            confirm(&f.proposals, None),
            look(&f.imported, "table-v2"),
            Message::KnowledgeCorrect(KnowledgeCorrect {
                relation_version_id: f.proposals[0].clone(),
                kind: "RUNS_ON".to_string(),
                from: f.application.clone(),
                to: f.servers.0.clone(),
                newer_versions: Vec::new(),
                removals: Vec::new(),
                confirmed: None,
            }),
            Message::KnowledgeMerge(KnowledgeMerge {
                kept: f.servers.0.clone(),
                merged: f.servers.1.clone(),
                merge_proposal_id: None,
                confirmed: None,
            }),
        ]
    }

    fn with_confirmed(message: &Message, confirmed: Option<Value>) -> Message {
        match message.clone() {
            Message::KnowledgeConfirm(mut m) => {
                m.confirmed = confirmed;
                Message::KnowledgeConfirm(m)
            }
            Message::KnowledgeLook(mut m) => {
                m.confirmed = confirmed;
                Message::KnowledgeLook(m)
            }
            Message::KnowledgeCorrect(mut m) => {
                m.confirmed = confirmed;
                Message::KnowledgeCorrect(m)
            }
            Message::KnowledgeMerge(mut m) => {
                m.confirmed = confirmed;
                Message::KnowledgeMerge(m)
            }
            other => other,
        }
    }

    #[test]
    fn q25_the_window_alone_never_makes_a_decision_on_the_entity_layer() {
        let f = fixture("window-alone");
        for decision in decisions(&f) {
            // From the desktop with no confirmation: the shell is asked for its native one.
            assert_eq!(
                f.may(&decision, Client::Desktop, true),
                Err(ErrorCode::ConfirmationRequired),
                "{}",
                decision.kind()
            );
            // With the native confirmation of this very decision: allowed.
            let shown = with_confirmed(&decision, subject(&decision));
            assert!(
                f.may(&shown, Client::Desktop, false).is_ok(),
                "{}",
                decision.kind()
            );
            // ctl only in development builds.
            assert!(f.may(&decision, Client::Engine, true).is_ok());
            assert_eq!(
                f.may(&decision, Client::Engine, false),
                Err(ErrorCode::Refused)
            );
        }
        assert_eq!(f.waiting(), 2, "nothing was decided by asking");
    }

    #[test]
    fn q25_a_confirmation_of_another_set_is_refused() {
        let f = fixture("another-set");
        let both = confirm(&f.proposals, None);
        let one = confirm(&f.proposals[..1], None);
        // The confirmation the person gave for one proposal, sent with two: refused, from the
        // desktop and from ctl alike.
        let swapped = confirm(&f.proposals, subject(&one));
        for client in [Client::Desktop, Client::Engine] {
            assert_eq!(f.may(&swapped, client, true), Err(ErrorCode::Refused));
        }
        // The same set ticked in another order is the same set.
        let mut reversed = f.proposals.clone();
        reversed.reverse();
        let in_order = confirm(&reversed, subject(&both));
        assert!(f.may(&in_order, Client::Desktop, false).is_ok());
        // Each decision's confirmation binds its own fields.
        for decision in decisions(&f).into_iter().skip(1) {
            let mut other = subject(&decision).expect("a subject");
            other["change"] = json!("knowledge.confirm");
            let sent = with_confirmed(&decision, Some(other));
            assert_eq!(f.may(&sent, Client::Desktop, true), Err(ErrorCode::Refused));
        }
        // The digest the preview shows names the set: another set, another digest.
        let shown = |ids: &[String]| {
            decision_preview(&f.database, f.workspace, &preview_of(&confirm(ids, None)))
                .expect("previewed")
                .digest
        };
        assert_eq!(shown(&f.proposals), shown(&reversed));
        assert_ne!(shown(&f.proposals), shown(&f.proposals[..1]));
        assert_eq!(f.waiting(), 2);
    }

    #[test]
    fn q25_a_decision_its_preview_refuses_is_refused_before_anyone_is_asked() {
        let f = fixture("refused-first");
        let refused = [
            // A SOURCE relation is not a proposal; a proposal needs no look.
            confirm(std::slice::from_ref(&f.imported), None),
            look(&f.proposals[0], "notes-v1"),
            // A look against a version the relation needs none for: not the newest.
            look(&f.imported, "table-v1"),
            // A kind the schema does not declare between these kinds.
            Message::KnowledgeCorrect(KnowledgeCorrect {
                relation_version_id: f.proposals[0].clone(),
                kind: "RUNS_ON".to_string(),
                from: f.servers.0.clone(),
                to: f.servers.1.clone(),
                newer_versions: Vec::new(),
                removals: Vec::new(),
                confirmed: None,
            }),
            // Two entities of two kinds.
            Message::KnowledgeMerge(KnowledgeMerge {
                kept: f.servers.0.clone(),
                merged: f.application.clone(),
                merge_proposal_id: None,
                confirmed: None,
            }),
        ];
        for decision in refused {
            assert_eq!(
                f.may(&decision, Client::Desktop, true),
                Err(ErrorCode::InvalidBody),
                "{}",
                decision.kind()
            );
        }
    }

    #[test]
    fn the_preview_shows_the_new_entities_and_the_documents_a_batch_rests_on() {
        let f = fixture("preview");
        let shown = decision_preview(
            &f.database,
            f.workspace,
            &preview_of(&confirm(&f.proposals, None)),
        )
        .expect("previewed");
        assert_eq!(shown.count, 2);
        let new: Vec<(&str, &str)> = shown
            .new_entities
            .iter()
            .map(|entity| (entity.name.as_str(), entity.kind.as_str()))
            .collect();
        assert_eq!(new, [("Pallet", "APPLICATION"), ("HFX-APP09", "SERVER")]);
        let documents: Vec<(&str, u32)> = shown
            .documents
            .iter()
            .map(|document| (document.name.as_str(), document.version))
            .collect();
        assert_eq!(documents, [("it-notes.md", 1)]);
        assert_eq!(shown.lines[1].to, "HFX-DB01");
        let look = decision_preview(
            &f.database,
            f.workspace,
            &preview_of(&look(&f.imported, "table-v2")),
        )
        .expect("previewed");
        assert_eq!(look.documents[0].source_id, "table-v2");
    }

    /// A look binds the versions it showed (independent review of T8.7, finding 1): one added
    /// while its confirmation was open refuses it, before anything is written.
    #[test]
    fn q25_a_look_is_refused_when_a_document_changed_while_it_was_shown() {
        let f = fixture("look-changed");
        let shown = look(&f.imported, "table-v2");
        let confirmed = with_confirmed(&shown, subject(&shown));
        add_version(&f.database, f.workspace, "table-v3", "file:servers.csv", 3);
        for client in [Client::Desktop, Client::Engine] {
            assert_eq!(f.may(&confirmed, client, true), Err(ErrorCode::InvalidBody));
        }
        // The look against what there is now is another decision, with another digest.
        let now = look(&f.imported, "table-v3");
        assert_ne!(subject(&now), subject(&shown));
        assert!(f.may(&now, Client::Engine, true).is_ok());
    }

    /// M9 T9.8 (T9.5's independent review, finding 2): a confirmation or a correction of
    /// proposals whose document has a newer version names exactly the newer versions they need a
    /// look for, as a look does; its preview shows them, and its digest covers them. One that
    /// names none, or another, is refused before the person is asked.
    #[test]
    fn q27_a_decision_names_exactly_the_newer_versions_its_relations_need_a_look_for() {
        let f = fixture("decision-newer");
        add_version(&f.database, f.workspace, "notes-v2", "file:it-notes.md", 2);
        let unshown = confirm(&f.proposals, None);
        assert_eq!(
            f.may(&unshown, Client::Engine, true),
            Err(ErrorCode::InvalidBody)
        );
        let shown = Message::KnowledgeConfirm(KnowledgeConfirm {
            relation_version_ids: f.proposals.clone(),
            newer_versions: vec!["notes-v2".to_string()],
            removals: Vec::new(),
            confirmed: None,
        });
        assert!(f.may(&shown, Client::Engine, true).is_ok());
        assert_ne!(subject(&shown), subject(&unshown));
        assert_eq!(
            subject(&shown).expect("a change")["newer_versions"],
            json!(["notes-v2"])
        );
        let preview =
            decision_preview(&f.database, f.workspace, &preview_of(&shown)).expect("previewed");
        let newer: Vec<(&str, u32)> = preview
            .newer
            .iter()
            .map(|document| (document.name.as_str(), document.version))
            .collect();
        assert_eq!(newer, [("it-notes.md", 2)]);
        assert!(preview.removed.is_empty());
        // A version it does not need, or one it needs left out: refused.
        for wrong in [&["table-v2"][..], &["notes-v2", "table-v2"][..], &[][..]] {
            assert_eq!(
                f.may(&correct(&f, wrong), Client::Engine, true),
                Err(ErrorCode::InvalidBody),
                "{wrong:?}"
            );
        }
        assert!(
            f.may(&correct(&f, &["notes-v2"]), Client::Engine, true)
                .is_ok()
        );
        // A merge names none.
        let merge = KnowledgeDecisionPreview {
            action: "MERGE".to_string(),
            relation_version_ids: Vec::new(),
            newer_versions: vec!["notes-v2".to_string()],
            removals: Vec::new(),
            kind: None,
            from: None,
            to: None,
            kept: Some(f.servers.0.clone()),
            merged: Some(f.servers.1.clone()),
            merge_proposal_id: None,
        };
        assert!(decision_preview(&f.database, f.workspace, &merge).is_err());
    }

    /// A correction names entities as they are read (independent review of T8.7, finding 3):
    /// one merged into another is refused before the person is asked.
    #[test]
    fn q25_a_correction_to_an_entity_merged_into_another_is_refused() {
        let f = fixture("correct-merged");
        ledger::merge_entities(
            &f.database,
            EntityMerge {
                workspace: f.workspace,
                id: EntityMergeId::new(&mut SystemIds),
                kept: f.servers.0.clone(),
                merged: f.servers.1.clone(),
                by: "silviu".to_string(),
                proposal: None,
            },
            id(),
            NOW,
        )
        .expect("merged");
        let correction = Message::KnowledgeCorrect(KnowledgeCorrect {
            relation_version_id: f.proposals[0].clone(),
            kind: "RUNS_ON".to_string(),
            from: f.application.clone(),
            to: f.servers.1.clone(),
            newer_versions: Vec::new(),
            removals: Vec::new(),
            confirmed: None,
        });
        assert_eq!(
            f.may(&correction, Client::Engine, true),
            Err(ErrorCode::InvalidBody)
        );
    }

    /// A merge's confirmation shows its run's proposal as the others show theirs (independent
    /// review of T8.7, finding 2): the proposal's taint, its class and its documents.
    #[test]
    fn a_merges_preview_shows_its_proposals_taint_class_and_documents() {
        let f = fixture("merge-taint");
        let reader = f.database.reader().expect("reader");
        let proposal = ledger::knowledge_merge_proposals(&reader, f.workspace, CLIENT_CEILING, 10)
            .expect("proposals")
            .items
            .pop()
            .expect("the run's merge proposal");
        // The run proposed merging its HFX-APP09 with the imported HFX-DB01.
        let other = if proposal.one_now == f.servers.0 {
            proposal.other_now.clone()
        } else {
            proposal.one_now.clone()
        };
        let merge = |proposal: Option<String>| {
            decision_preview(
                &f.database,
                f.workspace,
                &preview_of(&Message::KnowledgeMerge(KnowledgeMerge {
                    kept: f.servers.0.clone(),
                    merged: other.clone(),
                    merge_proposal_id: proposal,
                    confirmed: None,
                })),
            )
            .expect("previewed")
        };
        let proposed = merge(Some(proposal.id.clone()));
        assert_eq!(proposed.tainted, 0);
        assert_eq!(proposed.data_class, "INTERNAL");
        assert_eq!(proposed.documents[0].source_id, "notes-v1");
        f.database
            .writer()
            .write(|tx| {
                tx.execute(
                    "UPDATE merge_proposals SET tainted = 1, data_class = 'CONFIDENTIAL'",
                    [],
                )?;
                Ok(())
            })
            .expect("tainted");
        // A proposal of a run that had read untrusted content, from a CONFIDENTIAL document:
        // its class is the merge's, though the two entities' relations are INTERNAL.
        let tainted = merge(Some(proposal.id.clone()));
        assert_eq!(tainted.tainted, 1);
        assert_eq!(tainted.data_class, "CONFIDENTIAL");
        // Without the proposal: the person's own merge, from no document.
        let own = merge(None);
        assert_eq!(own.tainted, 0);
        assert!(own.documents.is_empty());
    }

    /// Core orders the relations a confirmation names (independent review of T8.7, finding 4):
    /// the window's order chooses none of them.
    #[test]
    fn the_preview_names_the_relations_in_cores_order() {
        let f = fixture("order");
        let lines = |ids: &[String]| {
            decision_preview(&f.database, f.workspace, &preview_of(&confirm(ids, None)))
                .expect("previewed")
                .lines
        };
        let mut reversed = f.proposals.clone();
        reversed.reverse();
        assert_eq!(lines(&f.proposals), lines(&reversed));
    }
}
