//! Workspace documents, skills and the data policy through Core (M2 T2.16): `document.add`,
//! `skill.import`, `skill.list`, `skill.enable`, pinning a skill when a run is created, and
//! `data_policy.get` / `data_policy.set`.
//!
//! - A document is a file the user chose: read through the path rules, stored by content
//!   (a new version only when it changed), with the data class the user gives (never secret), and
//!   indexed for `workspace.search`. Text is the user's own; what the reader makes of a PDF, Word
//!   or Excel file is untrusted (M10 T10.7, ADR-037), and is read again when the user asks.
//! - A skill package is stored by digest and validated; only the user enables it. A run that
//!   names a skill gets the enabled version pinned: its digest and procedure, its tools as the
//!   envelope (a task may narrow them, never widen them), its limits as upper bounds of the
//!   budgets, and its required capabilities added to the run's.
//! - The data policy (security.md §9) is changed one class at a time; `delego-policy` refuses
//!   any policy that would send secret data anywhere. A change applies to the next model call
//!   of every run, which reads the policy again.
//! - A file the user adds to the inbox (`inbox.add`, M3 T3.9) is copied into the inbox folder
//!   only if `inbox.read` would read it; it stays external content, ingested untrusted only when
//!   a run reads it.
//! - Each change is recorded as an event in the workspace's stream.

use crate::sources::{SourceNames, Syncing};
use delego_artifacts::store::{ContentStore, StoreError};
use delego_domain::Locality;
use delego_domain::document::{Way, refusal_words};
use delego_domain::{Clock, DataClass, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::record_workspace_event;
use delego_protocol::{
    DataPolicySet, DataPolicyState, DocumentAdd, DocumentAdded, DocumentListing, DocumentRead,
    DocumentReadAgain, DocumentRemovedView, DocumentView, ErrorCode, InboxAdd, InboxAdded, Message,
    ReadFromView, SkillEnable, SkillEnabled, SkillImport, SkillImported, SkillListing, SkillView,
};
use delego_runtime::{RunConfig, SkillFilePin, SkillPin};
use delego_skills::package::hex;
use delego_skills::store::{self, SkillRecord, SkillStoreError, Trust};
use delego_skills::{SKILL_READ_TOOL, read_package, validate};
use delego_storage::Database;
use delego_storage::documents::{NewReading, kept_reading};
use delego_storage::paths::{check_logical_path, resolve_under};
use delego_storage::rusqlite::{Connection, params};
use delego_tools::documents::{DocumentFile, Documents, NotRead, NotTaken, Taken};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

pub type Refusal = (ErrorCode, String);

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn skill_refusal(error: SkillStoreError) -> Refusal {
    match error {
        SkillStoreError::NotFound(_) => (ErrorCode::NotFound, error.to_string()),
        SkillStoreError::NotAllowed(_) => (ErrorCode::InvalidBody, error.to_string()),
        other => internal(other),
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// A stored package as clients see it; a validated one also says what a review needs (T3.7):
/// what it is for, the tools it requests, the capabilities it needs and its limits.
pub fn view(reader: &Connection, record: SkillRecord) -> SkillView {
    let validated = record
        .skill_id
        .as_ref()
        .and_then(|_| store::load(reader, &record.digest).ok())
        .and_then(|package| validate(&package).ok());
    let (description, tools, requires, limits) = match validated {
        Some(skill) => (
            Some(skill.description),
            skill.tools,
            skill
                .requires
                .iter()
                .map(|capability| capability.as_str().to_string())
                .collect(),
            json!({
                "model_calls": skill.limits.model_calls,
                "tool_calls": skill.limits.tool_calls,
                "total_tokens": skill.limits.total_tokens,
                "max_output_tokens": skill.limits.max_output_tokens,
            }),
        ),
        None => (None, Vec::new(), Vec::new(), Value::Null),
    };
    // M5 T5.13: a skill written in Agent Studio, and its latest trial task.
    let written = record
        .skill_id
        .as_deref()
        .is_some_and(|id| id.starts_with(crate::studio::LOCAL_NAMESPACE));
    let trial_run = if written {
        crate::studio::trial_runs(reader, &record.digest)
            .ok()
            .and_then(|runs| runs.into_iter().next().map(|(run, _)| run))
    } else {
        None
    };
    SkillView {
        digest: record.digest,
        name: record.name,
        trust: record.trust.as_str().to_string(),
        status: record.status.as_str().to_string(),
        skill_id: record.skill_id,
        version: record.version,
        problems: record.problems,
        description,
        tools,
        requires,
        limits,
        written,
        trial_run,
    }
}

/// What a document was read from, for the person: its format and what was left unread.
pub(crate) fn read_from(reading: &NewReading) -> ReadFromView {
    ReadFromView {
        format: reading.format.as_str().to_string(),
        unread: reading.unread.words(),
    }
}

/// A file that was not taken. What may be otherwise later is no fault of the request.
fn not_taken(error: NotTaken) -> Refusal {
    let code = match &error {
        NotTaken::NotRead(NotRead::Now(_)) => ErrorCode::Conflict,
        NotTaken::Store(StoreError::Storage(_) | StoreError::Corrupt(_)) => ErrorCode::Internal,
        _ => ErrorCode::InvalidBody,
    };
    (code, error.to_string())
}

/// The folder and the name of a file the person chose.
fn chosen<'a>(path: &'a str, what: &str) -> Result<(&'a Path, &'a str), Refusal> {
    let path = Path::new(path);
    path.parent()
        .zip(path.file_name().and_then(|name| name.to_str()))
        .ok_or_else(|| invalid(format!("{what} is a file path")))
}

/// `document.add`, `document.read_again` and `inbox.add`, with Core's one reader.
pub fn take_document(core: &Syncing, request: &Message) -> Result<Message, Refusal> {
    let documents = Documents {
        reads: core.reads.as_ref(),
        store: &ContentStore::new(&core.data),
        database: &core.database,
        workspace: core.workspace,
    };
    let now = crate::clock::SystemClock.now();
    match request {
        Message::DocumentAdd(add) => add_document(documents, add, now),
        Message::DocumentReadAgain(again) => read_document_again(documents, again, now),
        Message::InboxAdd(add) => add_to_inbox(documents, &core.data.join("inbox"), add, now),
        _ => Err(internal("not a document's request")),
    }
}

/// Takes a file the person chose as a document. It blocks while a PDF, Word or Excel file waits
/// for its turn and is read.
fn add_document(
    documents: Documents<'_>,
    add: &DocumentAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let data_class = match add.data_class.as_deref() {
        None => DataClass::Internal,
        Some(name) => DataClass::parse(name)
            .filter(|class| *class != DataClass::Secret)
            .ok_or_else(|| invalid("the data class must be PUBLIC, INTERNAL or CONFIDENTIAL"))?,
    };
    let (folder, name) = chosen(&add.path, "a document")?;
    let file = DocumentFile {
        folder,
        name,
        way: Way::Added,
        data_class,
    };
    let taken = documents.take(file, now).map_err(not_taken)?;
    record_workspace_event(
        documents.database,
        documents.workspace,
        "document.added",
        &taken.recorded(),
        event(),
        now,
    )
    .map_err(internal)?;
    Ok(Message::DocumentAdded(added_view(&taken)))
}

fn added_view(taken: &Taken) -> DocumentAdded {
    DocumentAdded {
        source_id: taken.source.id.clone(),
        origin: taken.source.origin.clone(),
        version: taken.source.version,
        data_class: taken.source.data_class.as_str().to_string(),
        passages: u32::try_from(taken.passages).unwrap_or(u32::MAX),
        read_from: taken.reading.as_ref().map(read_from),
    }
}

/// Reads the file of a document again (M10 T10.7; ADR-037, 9), as the person asks once Delego
/// has a better reader: a new version when it reads differently, so what rests on the version
/// before needs the person's look, as after any change. A refusal changes nothing.
fn read_document_again(
    documents: Documents<'_>,
    again: &DocumentReadAgain,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let (taken, changed) = documents
        .take_again(&again.source_id, now)
        .map_err(not_taken)?
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                "no PDF, Word or Excel document has this as its latest version, or its file is \
                 gone from its source"
                    .to_string(),
            )
        })?;
    Ok(Message::DocumentRead(DocumentRead {
        document: added_view(&taken),
        changed,
    }))
}

/// Copies a file the user chose into the inbox (M3 T3.9), where `inbox.read` finds it by name.
///
/// Invariants:
/// - Only a file `inbox.read` would read is copied: by its name, its size, its path, and by
///   being UTF-8 text or a file the reader reads. Anything else is refused before anything is
///   written. It blocks while that file is read.
/// - The inbox file is replaced in one rename from a staging file whose name `inbox.read`
///   refuses (`.partial`), so a run never reads half a file.
/// - The same content again writes nothing and records nothing.
/// - The event names the file and its hash, never the folder it came from.
fn add_to_inbox(
    documents: Documents<'_>,
    inbox: &Path,
    add: &InboxAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let (folder, name) = chosen(&add.path, "an inbox file")?;
    let logical = check_logical_path(name).map_err(|e| invalid(format!("refused name: {e}")))?;
    let bytes = documents
        .look(folder, name, Way::Inbox)
        .map_err(not_taken)?;
    let to = resolve_under(inbox, &logical)
        .map_err(internal)?
        .map_err(|e| invalid(format!("refused path in the inbox: {e}")))?;
    let sha256 = hex(&Sha256::digest(&bytes));
    let outcome = match std::fs::read(&to) {
        Ok(existing) if existing == bytes => "UNCHANGED",
        Ok(_) => "REPLACED",
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "ADDED",
        Err(error) => return Err(internal(error)),
    };
    let added = InboxAdded {
        name: name.to_string(),
        bytes: bytes.len() as u64,
        sha256,
        outcome: outcome.to_string(),
    };
    if outcome == "UNCHANGED" {
        return Ok(Message::InboxAdded(added));
    }
    let staging = inbox.join(format!(".{}.partial", uuid::Uuid::new_v4()));
    let written = std::fs::write(&staging, &bytes).and_then(|()| std::fs::rename(&staging, &to));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&staging);
        return Err(internal(error));
    }
    record_workspace_event(
        documents.database,
        documents.workspace,
        "inbox.file_added",
        &json!({"name": added.name, "bytes": added.bytes, "sha256": added.sha256,
                "outcome": added.outcome}),
        event(),
        now,
    )
    .map_err(internal)?;
    Ok(Message::InboxAdded(added))
}

/// The workspace's documents, each once at its latest version, newest first (T3.7). A document
/// is named by its file name only; the folder it came from stays in Core. A synced one names its
/// source and its path there (M9 T9.9), and one removed from its source is listed as removed.
pub fn list_documents(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let mut statement = reader
        .prepare(
            "SELECT s.id, s.origin, s.version, s.data_class, s.media_type, s.size, s.way,
                    s.fetched_at, (SELECT COUNT(*) FROM passages p WHERE p.source_id = s.id),
                    d.reason, d.removed_at, d.refusal_json
             FROM sources s
             LEFT JOIN document_removals d
               ON d.workspace_id = s.workspace_id AND d.origin = s.origin
              AND d.returned_at IS NULL
             WHERE s.workspace_id = ?1
               AND s.version = (SELECT MAX(t.version) FROM sources t
                                WHERE t.workspace_id = s.workspace_id AND t.origin = s.origin)
             ORDER BY s.fetched_at DESC, s.id DESC",
        )
        .map_err(internal)?;
    let rows = statement
        .query_map(params![workspace.to_string()], |r| {
            Ok(DocumentRow {
                source_id: r.get(0)?,
                origin: r.get(1)?,
                version: r.get(2)?,
                data_class: r.get(3)?,
                media_type: r.get(4)?,
                size: r.get(5)?,
                way: r.get(6)?,
                fetched_at: r.get(7)?,
                passages: r.get(8)?,
                removed_reason: r.get(9)?,
                removed_at: r.get(10)?,
                refusal: r.get(11)?,
            })
        })
        .map_err(internal)?;
    let mut names = SourceNames::new(&reader, workspace);
    let mut documents = Vec::new();
    for row in rows {
        let row = row.map_err(internal)?;
        let synced_from = names.synced_from(&row.origin)?;
        let removed = row
            .removed_reason
            .zip(row.removed_at)
            .map(|(reason, at_ms)| DocumentRemovedView {
                reason,
                refusal: row
                    .refusal
                    .and_then(|kept| serde_json::from_str(&kept).ok())
                    .map(|refusal| refusal_words(&refusal)),
                at_ms,
            });
        let read_from = kept_reading(&reader, &row.source_id)
            .map_err(internal)?
            .as_ref()
            .map(read_from);
        documents.push(DocumentView {
            name: file_name(&row.origin),
            source_id: row.source_id,
            data_class: row.data_class,
            version: u32::try_from(row.version).unwrap_or(0),
            passages: u32::try_from(row.passages).unwrap_or(0),
            media_type: row.media_type,
            bytes: u64::try_from(row.size).unwrap_or(0),
            added_at_ms: row.fetched_at,
            from_inbox: row.way == Way::Inbox.as_str(),
            synced_from,
            read_from,
            removed,
        });
    }
    Ok(Message::DocumentListing(DocumentListing { documents }))
}

/// One row of [`list_documents`], as read.
struct DocumentRow {
    source_id: String,
    origin: String,
    version: i64,
    data_class: String,
    media_type: String,
    size: i64,
    way: String,
    fetched_at: i64,
    passages: i64,
    removed_reason: Option<String>,
    removed_at: Option<i64>,
    refusal: Option<String>,
}

/// The file name of a source's origin (`file:<path>`), without its folder.
fn file_name(origin: &str) -> String {
    let path = origin.strip_prefix("file:").unwrap_or(origin);
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

pub fn import_skill(
    database: &Database,
    workspace: WorkspaceId,
    import: &SkillImport,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let package =
        read_package(Path::new(&import.path)).map_err(|error| invalid(error.to_string()))?;
    // M5 T5.13: `local/` is the namespace of skills written in Agent Studio; a folder never
    // brings one, so a written skill's trial rule cannot be skipped by importing it.
    if validate(&package).is_ok_and(|skill| skill.id.starts_with(crate::studio::LOCAL_NAMESPACE)) {
        return Err(invalid(
            "the namespace `local/` is for skills written in Agent Studio; a folder cannot use it",
        ));
    }
    let stored = store::import(database, &package, Trust::Imported, now).map_err(skill_refusal)?;
    // A package that does not validate is still stored: its problems are kept in the record
    // and shown in the answer, and it cannot be enabled.
    let _validated =
        store::validate_stored(database, &stored.digest, now).map_err(skill_refusal)?;
    let reader = database.reader().map_err(internal)?;
    let record = store::skill(&reader, &stored.digest)
        .map_err(skill_refusal)?
        .ok_or_else(|| internal("the imported package is gone"))?;
    record_workspace_event(
        database,
        workspace,
        "skill.imported",
        &json!({"digest": record.digest, "name": record.name, "trust": record.trust.as_str(),
                "status": record.status.as_str(), "skill_id": record.skill_id,
                "version": record.version, "problems": record.problems}),
        event(),
        now,
    )
    .map_err(internal)?;
    Ok(Message::SkillImported(SkillImported {
        skill: view(&reader, record),
    }))
}

pub fn list_skills(database: &Database) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let skills = store::skills(&reader).map_err(skill_refusal)?;
    Ok(Message::SkillListing(SkillListing {
        skills: skills
            .into_iter()
            .map(|record| view(&reader, record))
            .collect(),
    }))
}

/// Enables a validated package (`store::enable`). Since M5 T5.13 only when every tool it
/// requests is one agents may use now (`tools`: this build's tools and the tool servers' tools
/// the person approved): a skill naming a tool server's tool waits for that tool's review.
pub fn enable_skill(
    database: &Database,
    workspace: WorkspaceId,
    tools: &std::collections::BTreeMap<String, delego_tools::ToolDescriptor>,
    enable: &SkillEnable,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let target = store::skill(&reader, &enable.digest)
        .map_err(skill_refusal)?
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no skill package {}", enable.digest),
            )
        })?;
    // A package that does not validate is refused by `store::enable` with its problems.
    if let Ok(skill) = store::load(&reader, &enable.digest)
        .map_err(|error| error.to_string())
        .and_then(|package| validate(&package).map_err(|problems| problems.join("; ")))
    {
        let waiting: Vec<&String> = skill
            .tools
            .iter()
            .filter(|tool| !tools.contains_key(tool.as_str()))
            .collect();
        if !waiting.is_empty() {
            let named: Vec<String> = waiting.iter().map(|tool| format!("`{tool}`")).collect();
            return Err((
                ErrorCode::Conflict,
                format!(
                    "the skill requests {}, which agents may not use yet: a tool server's tool \
                     is used only once you approve it (Connections, Tool servers)",
                    named.join(", ")
                ),
            ));
        }
    }
    let replaced = match &target.skill_id {
        Some(id) => store::enabled(&reader, id)
            .map_err(skill_refusal)?
            .map(|current| current.digest)
            .filter(|digest| *digest != enable.digest),
        None => None,
    };
    let record = store::enable(database, &enable.digest, now).map_err(skill_refusal)?;
    record_workspace_event(
        database,
        workspace,
        "skill.enabled",
        &json!({"digest": record.digest, "skill_id": record.skill_id, "version": record.version,
                "trust": record.trust.as_str(), "replaced": replaced}),
        event(),
        now,
    )
    .map_err(internal)?;
    Ok(Message::SkillEnabled(SkillEnabled {
        skill: view(&reader, record),
    }))
}

/// Pins the enabled version of the skill a task names (see the module documentation).
/// The enabled version of skill `id`, validated again from its stored bytes, and its digest.
pub fn enabled_skill(
    database: &Database,
    id: &str,
) -> Result<(delego_skills::Skill, String), Refusal> {
    let reader = database.reader().map_err(internal)?;
    let record = store::enabled(&reader, id)
        .map_err(skill_refusal)?
        .ok_or_else(|| {
            invalid(format!(
                "skill `{id}` has no enabled version (`skill list`, `skill enable`)"
            ))
        })?;
    let package = store::load(&reader, &record.digest).map_err(skill_refusal)?;
    let skill = validate(&package).map_err(|problems| {
        internal(format!(
            "the enabled skill no longer validates: {}",
            problems.join("; ")
        ))
    })?;
    Ok((skill, record.digest))
}

pub fn pin_skill(database: &Database, config: &mut RunConfig) -> Result<(), Refusal> {
    let Some(requested) = &config.skill else {
        return Ok(());
    };
    let (skill, digest) = enabled_skill(database, &requested.id)?;
    pin_package(database, skill, digest, config)
}

/// Pins `skill` (the stored package `digest`) on a run being created: its tools as the envelope
/// (a task may narrow them, never widen them), its limits, its required capabilities when the
/// run uses a provider model, its readable files and its rubric.
pub fn pin_package(
    database: &Database,
    skill: delego_skills::Skill,
    digest: String,
    config: &mut RunConfig,
) -> Result<(), Refusal> {
    if config.tools.is_empty() {
        config.tools = skill.tools.clone();
    } else if let Some(extra) = config.tools.iter().find(|tool| !skill.tools.contains(tool)) {
        return Err(invalid(format!(
            "tool `{extra}` is not one the skill `{}` requests",
            skill.id
        )));
    }
    // A model script (development builds) has no capabilities to check; a provider model does.
    if config.model.is_some() {
        for capability in &skill.requires {
            let name = capability.as_str().to_string();
            if !config.requires.contains(&name) {
                config.requires.push(name);
            }
        }
    }
    let limits = &skill.limits;
    let budgets = &mut config.budgets;
    if let Some(limit) = limits.model_calls {
        budgets.model_calls = budgets.model_calls.min(limit);
    }
    if let Some(limit) = limits.tool_calls {
        budgets.tool_calls = budgets.tool_calls.min(limit);
    }
    if let Some(limit) = limits.total_tokens {
        budgets.total_tokens = budgets.total_tokens.min(limit);
    }
    if let Some(limit) = limits.max_output_tokens {
        budgets.max_output_tokens = budgets.max_output_tokens.min(limit);
    }
    // M5 T5.13: the files a run may read on demand, and the tool it reads them with, which the
    // skill does not request: it reads only this version's own text files, nothing else.
    let files = readable_files(database, &digest)?;
    if !files.is_empty() && !config.tools.iter().any(|tool| tool == SKILL_READ_TOOL) {
        config.tools.push(SKILL_READ_TOOL.to_string());
    }
    let rubric = crate::studio::rubric_of(&skill);
    config.skill = Some(SkillPin {
        id: skill.id,
        version: skill.version,
        digest,
        procedure: skill.procedure,
        files,
        rubric,
    });
    Ok(())
}

/// The files of a stored package a run may read on demand (M5 T5.13), each with its SHA-256.
fn readable_files(database: &Database, digest: &str) -> Result<Vec<SkillFilePin>, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let package = store::load(&reader, digest).map_err(skill_refusal)?;
    Ok(package
        .readable_files()
        .into_iter()
        .map(|file| SkillFilePin {
            path: file.path,
            sha256: file.sha256,
            bytes: file.bytes,
        })
        .collect())
}

pub fn data_policy(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let policy = delego_ledger::data_policy(&reader, workspace).map_err(internal)?;
    Ok(Message::DataPolicyState(DataPolicyState {
        workspace_id: workspace.to_string(),
        policy: policy.to_names(),
    }))
}

pub fn set_data_policy(
    database: &Database,
    workspace: WorkspaceId,
    set: &DataPolicySet,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let class = DataClass::parse(&set.data_class).ok_or_else(|| {
        invalid("the data class must be PUBLIC, INTERNAL, CONFIDENTIAL or SECRET")
    })?;
    let mut localities = std::collections::BTreeSet::new();
    for name in &set.localities {
        localities.insert(
            Locality::parse(name).ok_or_else(|| {
                invalid(format!("unknown locality `{name}`: LOCAL, LAN or REMOTE"))
            })?,
        );
    }
    let reader = database.reader().map_err(internal)?;
    let current = delego_ledger::data_policy(&reader, workspace).map_err(internal)?;
    drop(reader);
    let policy = current.with(class, localities).map_err(invalid)?;
    delego_ledger::set_data_policy(database, workspace, &policy, event(), now).map_err(internal)?;
    data_policy(database, workspace)
}
