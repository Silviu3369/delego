//! Stored skills and their lifecycle (architecture.md §12; migration 0007).
//!
//! Invariants protected here:
//! - A package is stored whole, under its digest, in one transaction: the folder it came from
//!   can change afterwards without changing what is stored.
//! - What is loaded is checked against the digest it is stored under; a mismatch is an error,
//!   never silently used.
//! - Only a validated package can be enabled; validation runs on the stored bytes.
//! - At most one version of a skill is enabled: enabling another deprecates it, in the same
//!   transaction. A revoked package is never enabled again.

use crate::package::{Package, PackageFile, hex};
use crate::skill::{Skill, validate};
use delego_domain::Timestamp;
use delego_storage::rusqlite::{Connection, OptionalExtension, params};
use delego_storage::{Database, StorageError};
use std::fmt;

/// Where a package came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    /// Shipped with Delego.
    FirstParty,
    /// Imported by the user; enabling it is the user's review.
    Imported,
}

impl Trust {
    pub const fn as_str(self) -> &'static str {
        match self {
            Trust::FirstParty => "FIRST_PARTY",
            Trust::Imported => "IMPORTED",
        }
    }

    fn parse(text: &str) -> Option<Trust> {
        [Trust::FirstParty, Trust::Imported]
            .into_iter()
            .find(|trust| trust.as_str() == text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillStatus {
    Imported,
    Validated,
    Enabled,
    Deprecated,
    Revoked,
}

impl SkillStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            SkillStatus::Imported => "IMPORTED",
            SkillStatus::Validated => "VALIDATED",
            SkillStatus::Enabled => "ENABLED",
            SkillStatus::Deprecated => "DEPRECATED",
            SkillStatus::Revoked => "REVOKED",
        }
    }

    fn parse(text: &str) -> Option<SkillStatus> {
        [
            SkillStatus::Imported,
            SkillStatus::Validated,
            SkillStatus::Enabled,
            SkillStatus::Deprecated,
            SkillStatus::Revoked,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

#[derive(Debug)]
pub enum SkillStoreError {
    Storage(StorageError),
    NotFound(String),
    /// The lifecycle does not allow it (for example enabling an unvalidated package).
    NotAllowed(String),
    /// Stored bytes no longer match their digest.
    Corrupt(String),
}

impl fmt::Display for SkillStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkillStoreError::Storage(error) => write!(f, "{error}"),
            SkillStoreError::NotFound(digest) => write!(f, "no skill package {digest}"),
            SkillStoreError::NotAllowed(why) => write!(f, "not allowed: {why}"),
            SkillStoreError::Corrupt(what) => write!(f, "corrupt: {what}"),
        }
    }
}

impl std::error::Error for SkillStoreError {}

impl From<StorageError> for SkillStoreError {
    fn from(error: StorageError) -> Self {
        SkillStoreError::Storage(error)
    }
}

impl From<delego_storage::rusqlite::Error> for SkillStoreError {
    fn from(error: delego_storage::rusqlite::Error) -> Self {
        SkillStoreError::Storage(StorageError::Sqlite(error))
    }
}

/// A stored package as listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRecord {
    /// Hex SHA-256 of the package (`Package::digest`).
    pub digest: String,
    pub name: String,
    pub trust: Trust,
    pub status: SkillStatus,
    pub skill_id: Option<String>,
    pub version: Option<String>,
    pub problems: Vec<String>,
}

const COLUMNS: &str = "digest, name, trust, status, skill_id, version, problems_json";

fn record(
    row: &delego_storage::rusqlite::Row<'_>,
) -> delego_storage::rusqlite::Result<SkillRecord> {
    let bad = |what: &str| {
        delego_storage::rusqlite::Error::InvalidColumnType(
            0,
            what.to_string(),
            delego_storage::rusqlite::types::Type::Text,
        )
    };
    let trust: String = row.get(2)?;
    let status: String = row.get(3)?;
    let problems: Option<String> = row.get(6)?;
    Ok(SkillRecord {
        digest: row.get(0)?,
        name: row.get(1)?,
        trust: Trust::parse(&trust).ok_or_else(|| bad("trust"))?,
        status: SkillStatus::parse(&status).ok_or_else(|| bad("status"))?,
        skill_id: row.get(4)?,
        version: row.get(5)?,
        problems: problems
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default(),
    })
}

pub fn skill(
    connection: &Connection,
    digest: &str,
) -> Result<Option<SkillRecord>, SkillStoreError> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM skills WHERE digest = ?1"),
            params![digest],
            record,
        )
        .optional()?)
}

pub fn skills(connection: &Connection) -> Result<Vec<SkillRecord>, SkillStoreError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM skills ORDER BY name, imported_at"
    ))?;
    let rows = statement.query_map([], record)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The enabled version of a skill, if any.
pub fn enabled(
    connection: &Connection,
    skill_id: &str,
) -> Result<Option<SkillRecord>, SkillStoreError> {
    Ok(connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM skills WHERE skill_id = ?1 AND status = 'ENABLED'"),
            params![skill_id],
            record,
        )
        .optional()?)
}

/// Stores a package under its digest, with all its files, as IMPORTED. Importing the same
/// content again returns the stored record unchanged.
pub fn import(
    database: &Database,
    package: &Package,
    trust: Trust,
    now: Timestamp,
) -> Result<SkillRecord, SkillStoreError> {
    let digest = hex(&package.digest());
    let (name, files) = (package.folder_name.clone(), package.files.clone());
    let key = digest.clone();
    database.writer().transact(move |tx| {
        let exists: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM skills WHERE digest = ?1",
            params![key],
            |row| row.get(0),
        )?;
        if !exists {
            tx.execute(
                "INSERT INTO skills (digest, name, trust, status, imported_at, changed_at)
                 VALUES (?1, ?2, ?3, 'IMPORTED', ?4, ?4)",
                params![key, name, trust.as_str(), now.unix_millis()],
            )?;
            for file in &files {
                tx.execute(
                    "INSERT INTO skill_files (digest, path, content) VALUES (?1, ?2, ?3)",
                    params![key, file.path, file.bytes],
                )?;
            }
        }
        Ok::<_, SkillStoreError>(())
    })?;
    skill(&database.reader()?, &digest)?.ok_or(SkillStoreError::NotFound(digest))
}

/// The stored package, checked against its digest.
pub fn load(connection: &Connection, digest: &str) -> Result<Package, SkillStoreError> {
    let found =
        skill(connection, digest)?.ok_or_else(|| SkillStoreError::NotFound(digest.to_string()))?;
    let mut statement = connection
        .prepare("SELECT path, content FROM skill_files WHERE digest = ?1 ORDER BY path")?;
    let files = statement
        .query_map(params![digest], |row| {
            Ok(PackageFile {
                path: row.get(0)?,
                bytes: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let package = Package {
        folder_name: found.name,
        files,
    };
    if hex(&package.digest()) != digest {
        return Err(SkillStoreError::Corrupt(format!(
            "the stored files of {digest} no longer match it"
        )));
    }
    Ok(package)
}

/// A readable file of a stored package (`Package::readable_files`), its whole package checked
/// against its digest first; `None` when the package holds no such readable file (M5 T5.13).
pub fn readable_file(
    connection: &Connection,
    digest: &str,
    path: &str,
) -> Result<Option<Vec<u8>>, SkillStoreError> {
    let package = load(connection, digest)?;
    if !package
        .readable_files()
        .iter()
        .any(|file| file.path == path)
    {
        return Ok(None);
    }
    Ok(package.file(path).map(|file| file.bytes.clone()))
}

/// Validates the stored package. On success it becomes VALIDATED (an enabled, deprecated or
/// revoked one keeps its status); on failure the problems are stored and returned.
pub fn validate_stored(
    database: &Database,
    digest: &str,
    now: Timestamp,
) -> Result<Result<Skill, Vec<String>>, SkillStoreError> {
    let package = load(&database.reader()?, digest)?;
    let result = validate(&package);
    let key = digest.to_string();
    let (skill_id, version, problems) = match &result {
        Ok(skill) => (Some(skill.id.clone()), Some(skill.version.clone()), None),
        Err(problems) => (
            None,
            None,
            Some(serde_json::to_string(problems).unwrap_or_default()),
        ),
    };
    database.writer().transact(move |tx| {
        match &skill_id {
            Some(_) => tx.execute(
                "UPDATE skills SET status = CASE status WHEN 'IMPORTED' THEN 'VALIDATED' ELSE status END,
                                   skill_id = ?2, version = ?3, problems_json = NULL, changed_at = ?4
                 WHERE digest = ?1",
                params![key, skill_id, version, now.unix_millis()],
            )?,
            None => tx.execute(
                "UPDATE skills SET problems_json = ?2, changed_at = ?3 WHERE digest = ?1",
                params![key, problems, now.unix_millis()],
            )?,
        };
        Ok::<_, SkillStoreError>(())
    })?;
    Ok(result)
}

/// Enables a validated package; the skill's previously enabled version becomes DEPRECATED.
pub fn enable(
    database: &Database,
    digest: &str,
    now: Timestamp,
) -> Result<SkillRecord, SkillStoreError> {
    let key = digest.to_string();
    database.writer().transact(move |tx| {
        let found = skill(tx, &key)?.ok_or_else(|| SkillStoreError::NotFound(key.clone()))?;
        match found.status {
            SkillStatus::Validated | SkillStatus::Deprecated => {}
            SkillStatus::Enabled => return Ok(()),
            SkillStatus::Imported => {
                return Err(SkillStoreError::NotAllowed(
                    "the package has not passed validation".to_string(),
                ));
            }
            SkillStatus::Revoked => {
                return Err(SkillStoreError::NotAllowed(
                    "the package was revoked".to_string(),
                ));
            }
        }
        tx.execute(
            "UPDATE skills SET status = 'DEPRECATED', changed_at = ?2
             WHERE skill_id = ?1 AND status = 'ENABLED'",
            params![found.skill_id, now.unix_millis()],
        )?;
        tx.execute(
            "UPDATE skills SET status = 'ENABLED', changed_at = ?2 WHERE digest = ?1",
            params![key, now.unix_millis()],
        )?;
        Ok(())
    })?;
    skill(&database.reader()?, digest)?.ok_or_else(|| SkillStoreError::NotFound(digest.to_string()))
}

/// Revokes a package for good: it can never be enabled again.
pub fn revoke(
    database: &Database,
    digest: &str,
    now: Timestamp,
) -> Result<SkillRecord, SkillStoreError> {
    let key = digest.to_string();
    let changed = database.writer().transact(move |tx| {
        Ok::<_, SkillStoreError>(tx.execute(
            "UPDATE skills SET status = 'REVOKED', changed_at = ?2 WHERE digest = ?1",
            params![key, now.unix_millis()],
        )?)
    })?;
    if changed == 0 {
        return Err(SkillStoreError::NotFound(digest.to_string()));
    }
    skill(&database.reader()?, digest)?.ok_or_else(|| SkillStoreError::NotFound(digest.to_string()))
}
