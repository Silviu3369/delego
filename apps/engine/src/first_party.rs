//! First-party skills, built into the binary (architecture.md §12, M2 T2.16).
//!
//! Core imports them at start-up as `FIRST_PARTY`, validates them, and enables each one unless
//! the user already enabled a version of that skill or revoked this exact package. They are
//! stored by digest like any other package, so a run pins exactly what it used. A test keeps
//! the embedded files equal to `skills/` in the repository.

use delego_domain::{Timestamp, WorkspaceId};
use delego_ledger::record_workspace_event;
use delego_skills::package::{Package, PackageFile};
use delego_skills::store::{self, SkillStatus, Trust};
use delego_storage::Database;
use serde_json::json;

/// One skill: its folder name and its files (path inside the package, bytes).
pub struct Bundled {
    pub name: &'static str,
    pub files: &'static [(&'static str, &'static [u8])],
}

pub const SKILLS: &[Bundled] = &[
    // W1 (M2 T2.16).
    Bundled {
        name: "evidence-report",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/evidence-report/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/evidence-report/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/evidence-report/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/evidence-report/evals/cases.json"),
            ),
            (
                "schemas/output.json",
                include_bytes!("../../../skills/evidence-report/schemas/output.json"),
            ),
        ],
    },
    // W3 (M5 T5.4): a table from documents, every cell citing its passage.
    Bundled {
        name: "extract-table",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/extract-table/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/extract-table/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/extract-table/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/extract-table/evals/cases.json"),
            ),
            (
                "schemas/output.json",
                include_bytes!("../../../skills/extract-table/schemas/output.json"),
            ),
        ],
    },
    // W2 (M4 T4.4): publishes the report version handed over to the run.
    Bundled {
        name: "publish-report",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/publish-report/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/publish-report/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/publish-report/delego.yaml"),
            ),
        ],
    },
];

pub fn package(bundled: &Bundled) -> Package {
    let mut files: Vec<PackageFile> = bundled
        .files
        .iter()
        .map(|(path, bytes)| PackageFile {
            path: path.to_string(),
            bytes: bytes.to_vec(),
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Package {
        folder_name: bundled.name.to_string(),
        files,
    }
}

/// Imports, validates and, where the user has not decided otherwise, enables every first-party
/// skill. A problem is logged and leaves that skill out; Core still starts.
pub fn install(database: &Database, workspace: WorkspaceId, now: Timestamp) {
    for bundled in SKILLS {
        if let Err(error) = install_one(database, workspace, bundled, now) {
            tracing::error!(skill = bundled.name, %error, "first-party skill not installed");
        }
    }
}

fn install_one(
    database: &Database,
    workspace: WorkspaceId,
    bundled: &Bundled,
    now: Timestamp,
) -> Result<(), String> {
    let stored = store::import(database, &package(bundled), Trust::FirstParty, now)
        .map_err(|error| error.to_string())?;
    let skill = store::validate_stored(database, &stored.digest, now)
        .map_err(|error| error.to_string())?
        .map_err(|problems| problems.join("; "))?;
    let reader = database.reader().map_err(|error| error.to_string())?;
    let current = store::enabled(&reader, &skill.id).map_err(|error| error.to_string())?;
    let record = store::skill(&reader, &stored.digest)
        .map_err(|error| error.to_string())?
        .ok_or("the imported package is gone")?;
    if current.is_some() || record.status == SkillStatus::Revoked {
        return Ok(());
    }
    store::enable(database, &stored.digest, now).map_err(|error| error.to_string())?;
    record_workspace_event(
        database,
        workspace,
        "skill.enabled",
        &json!({"digest": stored.digest, "skill_id": skill.id, "version": skill.version,
                "trust": "FIRST_PARTY", "by": "start-up"}),
        delego_domain::EventId::new(&mut delego_domain::SystemIds),
        now,
    )
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_built_in_skills_equal_the_skills_folder() {
        for bundled in SKILLS {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../skills")
                .join(bundled.name);
            let on_disk = delego_skills::read_package(&folder).expect("read");
            assert_eq!(
                package(bundled),
                on_disk,
                "{}: every file of the folder is built in, unchanged",
                bundled.name
            );
            delego_skills::validate(&on_disk).expect("valid");
        }
    }
}
