//! Reading a skill package from a folder, and its digest.
//!
//! Invariants protected here: every entry goes through the path rules of `delego-storage`
//! (no reparse point anywhere, no odd name); the package is bounded in depth, files and bytes,
//! checked before anything is read; the digest covers every file's name and content, so any
//! change is a new version.

use delego_domain::canonical::to_canonical_string;
use delego_storage::paths::{check_logical_path, is_reparse_point};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::Path;

/// The most files a package may hold.
pub const MAX_FILES: usize = 200;
/// The largest file, in bytes.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// The largest package, in bytes.
pub const MAX_PACKAGE_BYTES: u64 = 4 * 1024 * 1024;
/// The deepest folder inside a package (`references/a/b/c` is depth 3).
const MAX_DEPTH: usize = 4;

#[derive(Debug)]
pub enum PackageError {
    Io(std::io::Error),
    /// A name or entry the path rules refuse.
    Refused(String),
    TooLarge(String),
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackageError::Io(error) => write!(f, "{error}"),
            PackageError::Refused(what) => write!(f, "refused: {what}"),
            PackageError::TooLarge(what) => write!(f, "too large: {what}"),
        }
    }
}

impl std::error::Error for PackageError {}

impl From<std::io::Error> for PackageError {
    fn from(error: std::io::Error) -> Self {
        PackageError::Io(error)
    }
}

/// One file of a package, by its path inside the package (`/` separated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// A package as read: the folder's name and its files, sorted by path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub folder_name: String,
    pub files: Vec<PackageFile>,
}

impl Package {
    pub fn file(&self, path: &str) -> Option<&PackageFile> {
        self.files.iter().find(|file| file.path == path)
    }

    /// SHA-256 of the RFC 8785 form of `{"d": "delego.skill.v1", "files": [{path, sha256}…]}`.
    pub fn digest(&self) -> [u8; 32] {
        let files: Vec<_> = self
            .files
            .iter()
            .map(|file| json!({"path": file.path, "sha256": hex(&Sha256::digest(&file.bytes))}))
            .collect();
        let canonical = to_canonical_string(&json!({"d": "delego.skill.v1", "files": files}))
            .expect("text and arrays always have a canonical form");
        Sha256::digest(canonical.as_bytes()).into()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads the package in `folder`. The folder's own name is the skill's name.
pub fn read_package(folder: &Path) -> Result<Package, PackageError> {
    let metadata = std::fs::symlink_metadata(folder)?;
    if is_reparse_point(&metadata) || !metadata.is_dir() {
        return Err(PackageError::Refused(format!(
            "{} is not a plain folder",
            folder.display()
        )));
    }
    let folder_name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| PackageError::Refused("the folder has no usable name".to_string()))?
        .to_string();
    let mut files = Vec::new();
    let mut total = 0;
    walk(folder, "", 0, &mut files, &mut total)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Package { folder_name, files })
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    files: &mut Vec<PackageFile>,
    total: &mut u64,
) -> Result<(), PackageError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| PackageError::Refused("a name that is not Unicode".to_string()))?;
        let path = format!("{prefix}{name}");
        check_logical_path(&path)
            .map_err(|error| PackageError::Refused(format!("{path}: {error}")))?;
        let metadata = std::fs::symlink_metadata(entry.path())?;
        if is_reparse_point(&metadata) {
            return Err(PackageError::Refused(format!("{path}: a link or junction")));
        }
        if metadata.is_dir() {
            if depth + 1 > MAX_DEPTH {
                return Err(PackageError::Refused(format!("{path}: nested too deeply")));
            }
            walk(&entry.path(), &format!("{path}/"), depth + 1, files, total)?;
            continue;
        }
        if !metadata.is_file() {
            return Err(PackageError::Refused(format!("{path}: not a regular file")));
        }
        if files.len() + 1 > MAX_FILES {
            return Err(PackageError::TooLarge(format!(
                "more than {MAX_FILES} files"
            )));
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(PackageError::TooLarge(format!(
                "{path}: more than {MAX_FILE_BYTES} bytes"
            )));
        }
        *total += metadata.len();
        if *total > MAX_PACKAGE_BYTES {
            return Err(PackageError::TooLarge(format!(
                "more than {MAX_PACKAGE_BYTES} bytes in all"
            )));
        }
        let bytes = std::fs::read(entry.path())?;
        files.push(PackageFile { path, bytes });
    }
    Ok(())
}
