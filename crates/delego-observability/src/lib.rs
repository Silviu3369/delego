//! Tracing setup and redaction at capture.
//!
//! M0: one JSON log file per role, in a directory the caller passes in. Library crates never
//! decide where logs go; the binary does (architecture.md §15, M0 T0.7). Redaction at capture
//! arrives with the first events that carry payloads (security.md §13). Since M7 T7.9 a role's
//! log is one file per UTC day ([`daily`]), deleted 30 days after its day.

pub mod daily;
pub mod failpoint;

use std::fmt;
use std::path::{Path, PathBuf};
use tracing_subscriber::fmt::writer::MakeWriterExt;

/// Logging could not be started.
#[derive(Debug)]
pub enum LogError {
    /// The file name must be a plain name: lowercase letters, digits and `-`.
    InvalidName { name: String },
    CreateDir {
        dir: PathBuf,
        source: std::io::Error,
    },
    OpenFile {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A global subscriber was already installed in this process.
    AlreadyInitialised(String),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogError::InvalidName { name } => write!(f, "invalid log name `{name}`"),
            LogError::CreateDir { dir, source } => {
                write!(f, "cannot create log directory {}: {source}", dir.display())
            }
            LogError::OpenFile { path, source } => {
                write!(f, "cannot open log file {}: {source}", path.display())
            }
            LogError::AlreadyInitialised(reason) => {
                write!(f, "logging already initialised: {reason}")
            }
        }
    }
}

impl std::error::Error for LogError {}

/// Whether a line comes from Delego's own code. A library's line may hold what it was given: the
/// MCP library writes whole messages of a tool server, which are that server's own text.
fn is_our_own(line: &tracing::Metadata<'_>) -> bool {
    line.target().starts_with("delego")
}

/// Starts process-wide JSON logging (one object per line, level INFO and above, of Delego's own
/// code only) to
/// `<dir>/<name>-YYYY-MM-DD.log`, one file per UTC day, appending. Returns the path of today's
/// log file.
///
/// `name` is a plain file stem such as a role name; anything that could form a path is
/// rejected.
pub fn init_file_logging(dir: &Path, name: &str) -> Result<PathBuf, LogError> {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !plain {
        return Err(LogError::InvalidName {
            name: name.to_string(),
        });
    }
    std::fs::create_dir_all(dir).map_err(|source| LogError::CreateDir {
        dir: dir.to_path_buf(),
        source,
    })?;
    let file = daily::DailyFile::new(dir.to_path_buf(), name.to_string());
    let path = file.open_today().map_err(|source| LogError::OpenFile {
        path: dir.join(format!("{name}-YYYY-MM-DD.log")),
        source,
    })?;
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer(file.with_filter(is_our_own))
        .try_init()
        .map_err(|error| LogError::AlreadyInitialised(error.to_string()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_could_form_a_path_are_rejected() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        for name in ["", "..", "a/b", "a\\b", "C:x", "Core", "core.log", "co re"] {
            assert!(
                matches!(
                    init_file_logging(dir, name),
                    Err(LogError::InvalidName { .. })
                ),
                "{name:?}"
            );
        }
    }
}
