//! Diagnostics (M7 T7.11): what Settings → Engine shows and "Save diagnostics…" writes, for
//! whoever helps when something goes wrong.
//!
//! Facts and error kinds only. A diagnostics document holds:
//! - Core's and its worker's versions and since when they run;
//! - the database's schema version, its size and the last "Check the database";
//! - the stored files reconciliation found missing or changed, by kind and the start of their
//!   SHA-256;
//! - the backups and the last retention sweep, as counts and times;
//! - the logs folder's size and, for the last 7 days, how many warnings and errors of each kind.
//!
//! It never holds a log line, a key, a token, a document's content, a payload, a model's text or
//! a folder's path (security.md §7). An error's kind is the process, the level, the source
//! (Delego or a library's name) and, for Delego's own code only, the message, when it is one of
//! the fixed messages that code logs ([`KNOWN_MESSAGES`]): a library's message, and any message
//! that is not one of them, is counted without its words. Nothing else of a line is read but its
//! level, its time and its target.

use delego_artifacts::store::Reconciled;
use delego_observability::daily;
use delego_protocol::{
    BackupsState, ContentStoreState, CoreRunning, DamagedFile, DatabaseChecked, DatabaseState,
    DiagnosticsState, ErrorKind, LogsState, Message, RetentionNow, WorkerRunning,
};
use delego_storage::Database;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The warnings and errors counted: those of the last 7 days.
pub const LOOK_BACK_MS: i64 = 7 * 86_400_000;
/// At most this much of the logs is read for one document; the rest is said not to be read.
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;
/// A longer line is skipped: no line Delego writes is that long.
const MAX_LINE_BYTES: usize = 64 * 1024;
/// At most this many kinds, the most frequent first.
const MAX_KINDS: usize = 100;
/// At most this many problems from "Check the database".
const MAX_PROBLEMS: u32 = 20;
/// The processes that log, by their log files' names.
const ROLES: [&str; 4] = ["core", "worker", "ctl", "restore"];

/// Every message Delego's own code logs as a warning or an error: fixed words, never data (the
/// data goes in a line's fields, which are never read here). `tests/architecture`
/// (`log_messages`) checks that this list is exactly the messages of the `warn!` and `error!`
/// calls in the workspace's code, so a new one cannot be forgotten, and that each is a plain
/// string literal.
pub const KNOWN_MESSAGES: &[&str] = &[
    "Core already running; not starting",
    "MCP tool not built",
    "MCP tool not registered",
    "a backup outside Delego's backups folder is not removed",
    "a backup's check was not recorded",
    "a cut-off backup was not removed",
    "a file was not read",
    "a file's turn to be read could not be taken",
    "a log file was not deleted",
    "a plan run's notes were not deleted now",
    "a proposed change to a plan was not settled",
    "a provider's key was not deleted",
    "a reader's container was not deleted",
    "a routine's sync could not start",
    "a run's content was not deleted now",
    "a run's proof was written but could not be recorded; it is removed",
    "a stopped plan's step run was not cancelled",
    "a sync could not go on",
    "a sync that could not start",
    "a sync's runtime",
    "an account's sources after its new token",
    "an account's token was not deleted",
    "an earlier backup before a migration does not verify",
    "an earlier backup before a migration is out of date",
    "an old backup was not removed",
    "an update file was not removed",
    "answer not remembered",
    "approved MCP tools not read",
    "backups",
    "built-in tool not registered",
    "cannot create the worker's job; no worker",
    "cannot find this executable; no worker",
    "cannot put the worker in its job; stopping it",
    "cannot start the worker",
    "client rejected",
    "closing the interrupted syncs",
    "fake tool not registered",
    "first-party agent not installed",
    "first-party agent not read",
    "first-party skill not installed",
    "model identity change not recorded",
    "not restored",
    "old backups not removed",
    "pipe name taken; not starting",
    "plan run not advanced",
    "plans",
    "qualification progress not kept",
    "relations",
    "repository connector not built",
    "repository connector not registered",
    "requeue failed",
    "retention",
    "routine not fired",
    "routine task not retried",
    "routines",
    "run configuration unreadable",
    "run not driven",
    "scheduler",
    "stored bytes missing or changed",
    "stored run id unreadable",
    "the daily backup failed",
    "the database's streams could not be read",
    "the last update's end was not recorded",
    "the retention sweep failed",
    "the shell kept the update's connection open; stopping",
    "the unrecorded proof could not be removed",
    "the update's end was not recorded",
    "the worker's state cannot be read; stopping it",
    "this build's own tools only",
    "too many connections; one refused",
    "tools not read",
    "worker disconnected",
    "worker stopped",
];

/// What Core knows of itself, gathered before the document is made on a blocking thread.
pub struct Sources {
    pub database: Arc<Database>,
    pub data: PathBuf,
    pub logs: PathBuf,
    pub backups: Arc<crate::backup::Backups>,
    pub retention: Arc<crate::retention::Retention>,
    pub core: CoreRunning,
    pub worker: WorkerRunning,
    pub content_store: ContentStoreState,
    pub last_check: Option<DatabaseChecked>,
}

/// The stored files reconciliation found missing or changed (`found.damaged`, `<kind>/<hash>`):
/// their kind and the first 12 digits of their SHA-256, never more of them.
pub fn damaged_files(found: &Reconciled) -> Vec<DamagedFile> {
    found
        .damaged
        .iter()
        .map(|damaged| {
            let (kind, hash) = damaged.split_once('/').unwrap_or(("unknown", damaged));
            DamagedFile {
                kind: kind.to_string(),
                sha256_start: hash.chars().take(12).collect(),
            }
        })
        .collect()
}

/// The diagnostics document at `now_ms`. A part that cannot be read is left out, and the rest is
/// still answered: diagnostics are asked for most when something is wrong.
pub fn state(sources: &Sources, now_ms: i64) -> DiagnosticsState {
    let schema_version = sources
        .database
        .reader()
        .ok()
        .and_then(|reader| delego_storage::schema_version(&reader).ok());
    let size = |name: &str| {
        std::fs::metadata(sources.data.join(name))
            .map(|meta| meta.len())
            .unwrap_or(0)
    };
    let database = DatabaseState {
        schema_version,
        bytes: size(crate::backup::DATABASE),
        wal_bytes: size(&format!("{}-wal", crate::backup::DATABASE)),
        last_check: sources.last_check.clone(),
    };
    let backups = sources.backups.list().ok().map(|(records, failed)| {
        let newest = records.first();
        BackupsState {
            count: records.len() as u64,
            newest_at_ms: newest.map(|record| record.made_at_ms),
            newest_kind: newest.map(|record| record.kind.clone()),
            newest_verified: newest.and_then(|record| record.problems.as_ref().map(Vec::is_empty)),
            last_failure_at_ms: failed.map(|failure| failure.at_ms),
        }
    });
    // The rule and the last sweep only: not where anything is.
    let retention = match sources.retention.state() {
        Ok(Message::RetentionState(state)) => Some(RetentionNow {
            run_content: state.run_content,
            last_sweep: state.last_sweep,
        }),
        _ => None,
    };
    DiagnosticsState {
        at_ms: now_ms,
        core: sources.core.clone(),
        worker: sources.worker.clone(),
        database,
        content_store: sources.content_store.clone(),
        backups,
        retention,
        logs: logs_state(&sources.logs, now_ms - LOOK_BACK_MS),
    }
}

/// "Check the database": `PRAGMA integrity_check`, at most [`MAX_PROBLEMS`] problems, on a
/// reader of its own, so Core goes on writing meanwhile. A check that SQLite stops with an error
/// (a database too damaged to read through) is a problem found, in SQLite's words.
pub fn check_database(database: &Database, now_ms: i64) -> Result<DatabaseChecked, String> {
    let reader = database.reader().map_err(|e| e.to_string())?;
    let found = integrity_check(&reader)
        .unwrap_or_else(|error| vec![format!("the check stopped: {error}")]);
    let ok = found == ["ok"];
    Ok(DatabaseChecked {
        at_ms: now_ms,
        ok,
        problems: if ok { Vec::new() } else { found },
    })
}

/// SQLite's integrity check's lines: `ok`, or one line per problem.
fn integrity_check(
    reader: &delego_storage::rusqlite::Connection,
) -> Result<Vec<String>, delego_storage::rusqlite::Error> {
    let mut statement = reader.prepare(&format!("PRAGMA integrity_check({MAX_PROBLEMS})"))?;
    statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect()
}

/// One kind of warning or error: (role, level, source, message).
type Kind = (String, String, String, Option<String>);

/// The logs folder: its files and their size, and the warnings and errors since `since_ms`.
fn logs_state(logs: &Path, since_ms: i64) -> LogsState {
    let mut files = 0_u64;
    let mut bytes = 0_u64;
    let mut readable: Vec<(i64, String, PathBuf, u64)> = Vec::new();
    for entry in std::fs::read_dir(logs).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        files += 1;
        bytes += meta.len();
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(day) = daily::day_of_file(&name) else {
            continue;
        };
        if day < daily::day_of(since_ms) {
            continue;
        }
        let role = ROLES
            .iter()
            .find(|role| daily::file_name(role, day) == name)
            .map_or("other", |role| role);
        readable.push((day, role.to_string(), entry.path(), meta.len()));
    }
    // The newest days first: if the limit is reached, what is left out is the oldest.
    readable.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut counted: BTreeMap<Kind, (u64, i64)> = BTreeMap::new();
    let mut budget = MAX_LOG_BYTES;
    let mut whole = true;
    for (_, role, path, size) in readable {
        if size > budget {
            whole = false;
            continue;
        }
        budget -= size;
        count_errors(&path, &role, since_ms, &mut counted);
    }
    let mut errors: Vec<ErrorKind> = counted
        .into_iter()
        .map(
            |((role, level, source, message), (count, last_at_ms))| ErrorKind {
                role,
                level,
                source,
                message,
                count,
                last_at_ms,
            },
        )
        .collect();
    errors.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.last_at_ms.cmp(&a.last_at_ms))
    });
    errors.truncate(MAX_KINDS);
    LogsState {
        files,
        bytes,
        since_ms,
        errors,
        whole,
    }
}

/// Counts the warnings and errors of one log file, line by line.
fn count_errors(path: &Path, role: &str, since_ms: i64, counted: &mut BTreeMap<Kind, (u64, i64)>) {
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    let mut reader = std::io::BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.len() > MAX_LINE_BYTES {
            continue;
        }
        let Some((level, at_ms, source, message)) = error_of(&line) else {
            continue;
        };
        if at_ms < since_ms {
            continue;
        }
        let entry = counted
            .entry((role.to_string(), level, source, message))
            .or_insert((0, at_ms));
        entry.0 += 1;
        entry.1 = entry.1.max(at_ms);
    }
}

/// A warning's or an error's level, time, source and known message, read from one JSON log
/// line (`tracing_subscriber`'s format: `timestamp`, `level`, `fields.message`, `target`); any
/// other line is `None`.
fn error_of(line: &[u8]) -> Option<(String, i64, String, Option<String>)> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let level = value.get("level")?.as_str()?;
    if level != "WARN" && level != "ERROR" {
        return None;
    }
    let at_ms = value
        .get("timestamp")?
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()?
        .as_millisecond();
    let target = value.get("target").and_then(Value::as_str).unwrap_or("");
    let source = source_of(target);
    let message = if source == "delego" {
        value
            .get("fields")
            .and_then(|fields| fields.get("message"))
            .and_then(Value::as_str)
            .filter(|message| KNOWN_MESSAGES.contains(message))
            .map(str::to_string)
    } else {
        None
    };
    Some((level.to_string(), at_ms, source, message))
}

/// `delego` for Delego's own code; otherwise the library's name, the first part of the target,
/// when it is a plain crate name; `a library` when it is not.
fn source_of(target: &str) -> String {
    let first = target.split("::").next().unwrap_or("");
    if first == "delego" || first.starts_with("delego_") {
        return "delego".to_string();
    }
    let plain = !first.is_empty()
        && first.len() <= 64
        && first
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if plain {
        first.to_string()
    } else {
        "a library".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(level: &str, target: &str, fields: Value) -> Vec<u8> {
        json!({"timestamp": "2026-12-10T10:00:00.123456Z", "level": level, "fields": fields,
               "target": target})
        .to_string()
        .into_bytes()
    }

    #[test]
    fn only_a_known_message_of_delegos_own_code_is_kept() {
        let at = "2026-12-10T10:00:00.123Z"
            .parse::<jiff::Timestamp>()
            .expect("time")
            .as_millisecond();
        assert_eq!(
            error_of(&line(
                "WARN",
                "delego_engine::worker",
                json!({"message": "run not driven", "error": "the secret answer"})
            )),
            Some((
                "WARN".to_string(),
                at,
                "delego".to_string(),
                Some("run not driven".to_string())
            ))
        );
        // A message Delego never writes, and another library's.
        assert_eq!(
            error_of(&line(
                "ERROR",
                "delego_engine::core",
                json!({"message": "token abc123"})
            ))
            .map(|found| found.3),
            Some(None)
        );
        assert_eq!(
            error_of(&line(
                "ERROR",
                "hyper_util::client::legacy",
                json!({"message": "run not driven"})
            ))
            .map(|found| (found.2, found.3)),
            Some(("hyper_util".to_string(), None))
        );
        // Information, and what is not a log line, are no error.
        assert_eq!(
            error_of(&line(
                "INFO",
                "delego_engine::core",
                json!({"message": "worker started"})
            )),
            None
        );
        assert_eq!(error_of(b"the secret answer\n"), None);
    }

    #[test]
    fn a_target_that_is_no_plain_crate_name_is_a_library() {
        assert_eq!(source_of("delego"), "delego");
        assert_eq!(source_of("delego_models::adapters"), "delego");
        assert_eq!(source_of("rustls::client"), "rustls");
        assert_eq!(source_of("C:\\Users\\someone"), "a library");
        assert_eq!(source_of(""), "a library");
    }

    #[test]
    fn a_damaged_file_is_named_by_its_kind_and_the_start_of_its_hash() {
        let found = Reconciled {
            staging_removed: 0,
            orphans_removed: 0,
            damaged: vec![format!("artifacts/{}", "ab".repeat(32))],
        };
        assert_eq!(
            damaged_files(&found),
            vec![DamagedFile {
                kind: "artifacts".to_string(),
                sha256_start: "abababababab".to_string()
            }]
        );
    }
}
