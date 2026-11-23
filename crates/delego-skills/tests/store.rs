//! Stored skills (M2 T2.15): pinned by digest, validated on the stored bytes, and the lifecycle
//! IMPORTED → VALIDATED → ENABLED → DEPRECATED / REVOKED.

use delego_domain::{Clock, ModelCapability, Timestamp};
use delego_skills::package::hex;
use delego_skills::store::{
    SkillStatus, SkillStoreError, Trust, enable, enabled, import, load, revoke, skill, skills,
    validate_stored,
};
use delego_skills::{read_package, validate};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn dir(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "skill-store-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// The demo skill at `version`, in a fresh folder named after it.
fn demo(root: &Path, version: &str, valid: bool) -> PathBuf {
    let folder = root.join(format!("v{version}")).join("demo-skill");
    std::fs::create_dir_all(&folder).expect("folder");
    let name = if valid { "demo-skill" } else { "Demo" };
    std::fs::write(
        folder.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: A demo skill.\n---\n\n# Steps\n"),
    )
    .expect("skill");
    std::fs::write(
        folder.join("delego.yaml"),
        format!(
            "manifest: \"1\"\nid: delego/demo-skill\nversion: {version}\nrequires:\n  - text\n"
        ),
    )
    .expect("manifest");
    folder
}

#[test]
fn a_package_is_stored_whole_under_its_digest_and_the_folder_can_change_afterwards() {
    let root = dir("import");
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let folder = demo(&root, "1.0.0", true);
    let package = read_package(&folder).expect("read");
    let stored = import(&database, &package, Trust::Imported, NOW).expect("import");
    assert_eq!(stored.digest, hex(&package.digest()));
    assert_eq!(
        (stored.status, stored.trust),
        (SkillStatus::Imported, Trust::Imported)
    );
    assert_eq!((stored.skill_id, stored.version), (None, None));
    let again = import(&database, &package, Trust::Imported, NOW).expect("again");
    assert_eq!(
        again,
        skill(&database.reader().expect("r"), &stored.digest)
            .expect("q")
            .expect("row")
    );

    // The folder changes: what was stored does not.
    std::fs::write(folder.join("SKILL.md"), "changed").expect("change");
    assert_eq!(
        load(&database.reader().expect("r"), &stored.digest).expect("load"),
        package
    );
    let changed = import(
        &database,
        &read_package(&folder).expect("read"),
        Trust::Imported,
        NOW,
    )
    .expect("import changed");
    assert_ne!(
        changed.digest, stored.digest,
        "changed content is a new version"
    );
    assert_eq!(
        skills(&database.reader().expect("r")).expect("list").len(),
        2
    );
}

#[test]
fn validation_runs_on_the_stored_bytes_and_keeps_its_problems() {
    let root = dir("validate");
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let good = import(
        &database,
        &read_package(&demo(&root, "1.0.0", true)).expect("read"),
        Trust::Imported,
        NOW,
    )
    .expect("import");
    let skill_found = validate_stored(&database, &good.digest, NOW)
        .expect("validate")
        .expect("valid");
    assert_eq!(skill_found.requires, [ModelCapability::Text]);
    let record = skill(&database.reader().expect("r"), &good.digest)
        .expect("q")
        .expect("row");
    assert_eq!(record.status, SkillStatus::Validated);
    assert_eq!(
        (record.skill_id.as_deref(), record.version.as_deref()),
        (Some("delego/demo-skill"), Some("1.0.0"))
    );

    let bad = import(
        &database,
        &read_package(&demo(&root, "1.0.1", false)).expect("read"),
        Trust::Imported,
        NOW,
    )
    .expect("import");
    let problems = validate_stored(&database, &bad.digest, NOW)
        .expect("validate")
        .expect_err("invalid");
    let record = skill(&database.reader().expect("r"), &bad.digest)
        .expect("q")
        .expect("row");
    assert_eq!(record.status, SkillStatus::Imported);
    assert_eq!(record.problems, problems);
    assert!(matches!(
        enable(&database, &bad.digest, NOW),
        Err(SkillStoreError::NotAllowed(_))
    ));
}

#[test]
fn one_version_is_enabled_at_a_time_and_a_revoked_one_never_again() {
    let root = dir("lifecycle");
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let mut digests = Vec::new();
    for version in ["1.0.0", "1.1.0"] {
        let stored = import(
            &database,
            &read_package(&demo(&root, version, true)).expect("read"),
            Trust::Imported,
            NOW,
        )
        .expect("import");
        validate_stored(&database, &stored.digest, NOW)
            .expect("validate")
            .expect("valid");
        digests.push(stored.digest);
    }
    let reader = || database.reader().expect("reader");
    assert_eq!(
        enable(&database, &digests[0], NOW).expect("enable").status,
        SkillStatus::Enabled
    );
    assert_eq!(
        enabled(&reader(), "delego/demo-skill")
            .expect("q")
            .expect("one")
            .digest,
        digests[0]
    );
    enable(&database, &digests[1], NOW).expect("enable the next version");
    assert_eq!(
        enabled(&reader(), "delego/demo-skill")
            .expect("q")
            .expect("one")
            .digest,
        digests[1]
    );
    let first = skill(&reader(), &digests[0]).expect("q").expect("row");
    assert_eq!(first.status, SkillStatus::Deprecated);
    // Going back to a deprecated version is allowed; a revoked one never.
    enable(&database, &digests[0], NOW).expect("roll back");
    assert_eq!(
        skill(&reader(), &digests[1])
            .expect("q")
            .expect("row")
            .status,
        SkillStatus::Deprecated
    );
    revoke(&database, &digests[0], NOW).expect("revoke");
    assert_eq!(enabled(&reader(), "delego/demo-skill").expect("q"), None);
    assert!(matches!(
        enable(&database, &digests[0], NOW),
        Err(SkillStoreError::NotAllowed(_))
    ));
    // Validating again does not bring it back.
    validate_stored(&database, &digests[0], NOW)
        .expect("validate")
        .expect("still valid");
    assert_eq!(
        skill(&reader(), &digests[0])
            .expect("q")
            .expect("row")
            .status,
        SkillStatus::Revoked
    );
    assert!(matches!(
        enable(&database, "0".repeat(64).as_str(), NOW),
        Err(SkillStoreError::NotFound(_))
    ));
}

#[test]
fn stored_bytes_that_no_longer_match_their_digest_are_never_used() {
    let root = dir("tamper");
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let stored = import(
        &database,
        &read_package(&demo(&root, "1.0.0", true)).expect("read"),
        Trust::Imported,
        NOW,
    )
    .expect("import");
    Connection::open(root.join("delego.db"))
        .expect("raw")
        .execute(
            "UPDATE skill_files SET content = ?2 WHERE digest = ?1 AND path = 'SKILL.md'",
            params![
                stored.digest,
                b"---\nname: demo-skill\ndescription: Do something else.\n---\n".to_vec()
            ],
        )
        .expect("tamper");
    assert!(matches!(
        load(&database.reader().expect("r"), &stored.digest),
        Err(SkillStoreError::Corrupt(_))
    ));
    assert!(matches!(
        validate_stored(&database, &stored.digest, NOW),
        Err(SkillStoreError::Corrupt(_))
    ));
}

#[test]
fn the_first_party_evidence_report_skill_is_valid() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/evidence-report");
    let skill = validate(&read_package(&folder).expect("read")).expect("valid");
    assert_eq!(skill.id, "delego/evidence-report");
    assert_eq!(
        skill.tools,
        [
            "workspace.search",
            "source.read",
            "inbox.read",
            "artifact.write"
        ]
    );
    assert_eq!(skill.requires, [ModelCapability::ToolCalling]);
    assert!(skill.output_schema.is_some());
    assert_eq!(skill.evals.as_deref(), Some("evals/cases.json"));
    assert!(skill.procedure.starts_with("# Evidence report"));
}

#[test]
fn a_run_may_read_only_the_text_files_of_references_and_assets() {
    let root = dir("readable");
    let folder = demo(&root, "1.0.0", true);
    for (path, bytes) in [
        (
            "references/prices.md",
            b"# Prices\n\nSB-40: 12.50 euro.".to_vec(),
        ),
        ("references/deep/notes.txt", b"Notes.".to_vec()),
        ("assets/template.json", b"{\"title\": \"\"}".to_vec()),
        ("assets/logo.png", vec![0x89, b'P', b'N', b'G']),
        ("references/latin1.txt", vec![0xe9, 0x74, 0xe9]),
        ("scripts/run.md", b"never read".to_vec()),
    ] {
        let to = folder.join(path);
        std::fs::create_dir_all(to.parent().expect("parent")).expect("dirs");
        std::fs::write(to, bytes).expect("write");
    }
    let package = read_package(&folder).expect("read");
    let readable: Vec<String> = package
        .readable_files()
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(
        readable,
        [
            "assets/template.json",
            "references/deep/notes.txt",
            "references/prices.md"
        ]
    );
    let database = Database::open(&root.join("delego.db"), &FixedClock).expect("open");
    let stored = import(&database, &package, Trust::Imported, NOW).expect("import");
    let reader = database.reader().expect("reader");
    assert_eq!(
        delego_skills::store::readable_file(&reader, &stored.digest, "references/prices.md")
            .expect("read")
            .as_deref(),
        Some(b"# Prices\n\nSB-40: 12.50 euro.".as_slice())
    );
    for refused in [
        "scripts/run.md",
        "assets/logo.png",
        "SKILL.md",
        "references/missing.md",
    ] {
        assert_eq!(
            delego_skills::store::readable_file(&reader, &stored.digest, refused).expect("read"),
            None,
            "{refused}"
        );
    }
}
