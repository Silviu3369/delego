//! What the screens read besides runs (M3 T3.6): the latest artifacts, an artifact's content
//! (read back and checked against its hash), and the passage a citation names.
//!
//! Secret data never reaches a window: a passage of a SECRET source and an artifact of a run
//! pinned to SECRET data are refused. A source's file is named by its file name only, never
//! by its full path (architecture.md §10.1: the WebView receives no file system paths).

use delego_artifacts::store::{ContentStore, Kind, artifact};
use delego_domain::{DataClass, WorkspaceId};
use delego_protocol::{
    ArtifactContent, ArtifactGet, ArtifactListing, ArtifactSummary, ErrorCode, Message, PassageGet,
    PassageText,
};
use delego_storage::Database;
use delego_storage::documents::{kept_reading, passage_place};
use delego_storage::rusqlite::{OptionalExtension, params};
use std::path::Path;

type Refusal = (ErrorCode, String);

/// How many artifacts `artifact.list` gives.
const LISTED_ARTIFACTS: u32 = 20;
/// The largest content shown as text.
const MAX_TEXT_BYTES: usize = 1024 * 1024;

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// The latest artifacts of the workspace, newest first.
pub fn list_artifacts(database: &Database, workspace: WorkspaceId) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let mut statement = reader
        .prepare(
            "SELECT id, run_id, path_id, version, media_type, created_at FROM artifacts
             WHERE workspace_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
        )
        .map_err(internal)?;
    let artifacts = statement
        .query_map(params![workspace.to_string(), LISTED_ARTIFACTS], |row| {
            Ok(ArtifactSummary {
                artifact_id: row.get(0)?,
                run_id: row.get(1)?,
                path: row.get(2)?,
                version: row.get(3)?,
                media_type: row.get(4)?,
                created_at_ms: row.get(5)?,
            })
        })
        .map_err(internal)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(internal)?;
    Ok(Message::ArtifactListing(ArtifactListing { artifacts }))
}

/// One artifact with its content, refused when its run handled secret data.
pub fn artifact_content(
    database: &Database,
    workspace: WorkspaceId,
    data_dir: &Path,
    get: &ArtifactGet,
) -> Result<Message, Refusal> {
    let not_found = || {
        (
            ErrorCode::NotFound,
            format!("no artifact `{}`", get.artifact_id),
        )
    };
    let reader = database.reader().map_err(internal)?;
    let record = artifact(&reader, &get.artifact_id)
        .map_err(internal)?
        .filter(|record| record.workspace_id == workspace.to_string())
        .ok_or_else(not_found)?;
    if let Some(run) = &record.run_id {
        let class: Option<String> = reader
            .query_row(
                "SELECT json_extract(pinned_config_json, '$.data_class') FROM runs WHERE id = ?1",
                params![run],
                |row| row.get(0),
            )
            .optional()
            .map_err(internal)?
            .flatten();
        if class.as_deref() == Some(DataClass::Secret.as_str()) {
            return Err((
                ErrorCode::Refused,
                "the artifact comes from a run with secret data, which is never shown".to_string(),
            ));
        }
    }
    drop(reader);
    let bytes = ContentStore::new(data_dir)
        .read(Kind::Artifact, &record.sha256)
        .map_err(internal)?;
    let textual = record.media_type.starts_with("text/") || record.media_type == "application/json";
    let text = if textual && bytes.len() <= MAX_TEXT_BYTES {
        String::from_utf8(bytes.clone()).ok()
    } else {
        None
    };
    Ok(Message::ArtifactContent(ArtifactContent {
        artifact_id: record.id,
        run_id: record.run_id,
        path: record.path_id,
        version: record.version,
        media_type: record.media_type,
        sha256: record.sha256.iter().map(|b| format!("{b:02x}")).collect(),
        bytes: bytes.len() as u64,
        text,
    }))
}

/// The file name of a source's origin (`file:C:\docs\q3.md` → `q3.md`).
fn file_name(origin: &str) -> String {
    let path = origin.strip_prefix("file:").unwrap_or(origin);
    path.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The passage a citation names, refused for a secret source.
pub fn passage_text(
    database: &Database,
    workspace: WorkspaceId,
    get: &PassageGet,
) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let found = reader
        .query_row(
            "SELECT s.origin, s.version, s.data_class, p.text, p.place_json, p.marks
             FROM passages p JOIN sources s ON s.id = p.source_id
             WHERE p.source_id = ?1 AND p.ordinal = ?2 AND s.workspace_id = ?3",
            params![get.source_id, get.passage, workspace.to_string()],
            |row| {
                let document: (String, u32, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let passage: (String, _) = (row.get(3)?, passage_place(row, 4)?);
                Ok((document, passage))
            },
        )
        .optional()
        .map_err(internal)?;
    let ((origin, version, class), (text, (place, marks))) = found.ok_or_else(|| {
        (
            ErrorCode::NotFound,
            format!("no passage {} of source `{}`", get.passage, get.source_id),
        )
    })?;
    if class == DataClass::Secret.as_str() {
        return Err((
            ErrorCode::Refused,
            "the source holds secret data, which is never shown".to_string(),
        ));
    }
    Ok(Message::PassageText(PassageText {
        source_id: get.source_id.clone(),
        version,
        passage: get.passage,
        name: file_name(&origin),
        synced_from: crate::sources::synced_from(&reader, workspace, &origin)?,
        read_from: kept_reading(&reader, &get.source_id)
            .map_err(internal)?
            .as_ref()
            .map(crate::library::read_from),
        place: place.map(|place| place.words()),
        marks: marks.iter().map(|mark| mark.words().to_string()).collect(),
        text,
    }))
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_source_is_named_by_its_file_name_only() {
        assert_eq!(file_name(r"file:C:\Users\me\docs\q3.md"), "q3.md");
        assert_eq!(
            file_name("file:target/live-data\\inbox\\analyst-note.md"),
            "analyst-note.md"
        );
        assert_eq!(file_name("file:q3.md"), "q3.md");
    }
}
