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
    // M6 T6.4: a plan's coordinator, which moves only through Delego's checked moves.
    Bundled {
        name: "plan-coordinator",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/plan-coordinator/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/plan-coordinator/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/plan-coordinator/delego.yaml"),
            ),
        ],
    },
    // M6 T6.7: a plan proposed from the person's goal, before anything is read.
    Bundled {
        name: "plan-proposal",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/plan-proposal/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/plan-proposal/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/plan-proposal/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/plan-proposal/evals/cases.json"),
            ),
            (
                "schemas/output.json",
                include_bytes!("../../../skills/plan-proposal/schemas/output.json"),
            ),
        ],
    },
    // M8 T8.6 (W5): entities, relations and merges proposed from documents the run read.
    Bundled {
        name: "propose-relations",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/propose-relations/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/propose-relations/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/propose-relations/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/propose-relations/evals/cases.json"),
            ),
        ],
    },
    // M8 T8.9 (W5): the Analyst's, an impact answer written from the chain Core computes.
    Bundled {
        name: "impact-analysis",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/impact-analysis/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/impact-analysis/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/impact-analysis/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/impact-analysis/evals/cases.json"),
            ),
            (
                "schemas/output.json",
                include_bytes!("../../../skills/impact-analysis/schemas/output.json"),
            ),
        ],
    },
    // M6 T6.9 (W4): the Editor's, one report merged from the reports a plan step is given.
    Bundled {
        name: "merge-reports",
        files: &[
            (
                "LICENSE",
                include_bytes!("../../../skills/merge-reports/LICENSE"),
            ),
            (
                "SKILL.md",
                include_bytes!("../../../skills/merge-reports/SKILL.md"),
            ),
            (
                "delego.yaml",
                include_bytes!("../../../skills/merge-reports/delego.yaml"),
            ),
            (
                "evals/cases.json",
                include_bytes!("../../../skills/merge-reports/evals/cases.json"),
            ),
            (
                "schemas/output.json",
                include_bytes!("../../../skills/merge-reports/schemas/output.json"),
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
    // Invariant: a first-party skill is enabled unless the person decided otherwise. A version
    // Core itself enabled at an earlier start-up was not the person's choice, so the bundled
    // version replaces it; one the person enabled stays (found by W3's live run, M5 T5.5: a
    // changed first-party skill never reached an existing installation). A run keeps the
    // version it pinned, by digest.
    if record.status == SkillStatus::Revoked {
        return Ok(());
    }
    let mut replaced = None;
    if let Some(enabled) = &current {
        if enabled.digest == stored.digest {
            return Ok(());
        }
        let by_start_up = enabled.trust == Trust::FirstParty
            && enabled_at_start_up(&reader, workspace, &enabled.digest)?;
        if !by_start_up {
            return Ok(());
        }
        replaced = Some(enabled.digest.clone());
    }
    drop(reader);
    store::enable(database, &stored.digest, now).map_err(|error| error.to_string())?;
    record_workspace_event(
        database,
        workspace,
        "skill.enabled",
        &json!({"digest": stored.digest, "skill_id": skill.id, "version": skill.version,
                "trust": "FIRST_PARTY", "by": "start-up", "replaced": replaced}),
        delego_domain::EventId::new(&mut delego_domain::SystemIds),
        now,
    )
    .map_err(|error| error.to_string())
}

/// Whether the latest enabling of the package `digest` in the workspace's record was Core's own,
/// at start-up (`"by": "start-up"`), rather than the person's.
fn enabled_at_start_up(
    reader: &delego_storage::rusqlite::Connection,
    workspace: WorkspaceId,
    digest: &str,
) -> Result<bool, String> {
    let mut statement = reader
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = 'skill.enabled' ORDER BY e.seq DESC",
        )
        .map_err(|error| error.to_string())?;
    let bodies = statement
        .query_map([workspace.to_string()], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    for body in bodies {
        let body = body.map_err(|error| error.to_string())?;
        let payload: serde_json::Value =
            serde_json::from_str(&body).map_err(|error| error.to_string())?;
        if payload["digest"] == digest {
            return Ok(payload["by"] == "start-up");
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// M5 T5.5: a newer bundled first-party skill replaces the version Core enabled at an
    /// earlier start-up, but never one the person enabled.
    #[test]
    fn a_newer_bundled_skill_replaces_what_start_up_enabled_but_not_the_persons_choice() {
        let dir =
            std::env::temp_dir().join(format!("delego-first-party-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        struct Fixed;
        impl delego_domain::Clock for Fixed {
            fn now(&self) -> Timestamp {
                Timestamp::from_unix_millis(1_793_500_000_000)
            }
        }
        let now = Timestamp::from_unix_millis(1_793_500_000_000);
        let database = Database::open(&dir.join("delego.db"), &Fixed).expect("open");
        let workspace = WorkspaceId::new(&mut delego_domain::SystemIds);
        delego_ledger::create_workspace(
            &database,
            workspace,
            "w",
            delego_domain::EventId::new(&mut delego_domain::SystemIds),
            now,
        )
        .expect("workspace");
        let bundled = SKILLS
            .iter()
            .find(|bundled| bundled.name == "extract-table")
            .expect("bundled");

        // An older release's version, enabled by Core at its start-up.
        let mut older = package(bundled);
        for file in older
            .files
            .iter_mut()
            .filter(|file| file.path == "SKILL.md")
        {
            file.bytes
                .extend_from_slice(b"\nAn older release's text.\n");
        }
        let older = store::import(&database, &older, Trust::FirstParty, now).expect("import");
        store::validate_stored(&database, &older.digest, now)
            .expect("validate")
            .expect("valid");
        store::enable(&database, &older.digest, now).expect("enable");
        let enabled_by = |by: Option<&str>| {
            let mut payload = json!({"digest": older.digest, "skill_id": "delego/extract-table"});
            if let Some(by) = by {
                payload["by"] = json!(by);
            }
            record_workspace_event(
                &database,
                workspace,
                "skill.enabled",
                &payload,
                delego_domain::EventId::new(&mut delego_domain::SystemIds),
                now,
            )
            .expect("event");
        };
        enabled_by(Some("start-up"));
        let current = |database: &Database| {
            store::enabled(&database.reader().expect("reader"), "delego/extract-table")
                .expect("read")
                .expect("enabled")
                .digest
        };

        install(&database, workspace, now);
        let bundled_digest = current(&database);
        assert_ne!(
            bundled_digest, older.digest,
            "the bundled version replaced it"
        );

        // The person enables the older version again: start-up leaves their choice.
        store::enable(&database, &older.digest, now).expect("the person's choice");
        enabled_by(None);
        install(&database, workspace, now);
        assert_eq!(
            current(&database),
            older.digest,
            "the person's choice stays"
        );
    }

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

    /// M8 T8.9 (independent review, note 4): the impact check reads an item of the plan's own
    /// list by the key the ledger records it with; `delego-skills` does not depend on the ledger,
    /// so it keeps its own copy, kept equal here.
    #[test]
    fn the_impact_check_names_the_plans_own_items_as_the_ledger_does() {
        assert_eq!(
            delego_skills::acceptance::ITEMS_OF_THE_PLAN,
            delego_ledger::ITEMS_OF_THE_PLAN
        );
    }
}
