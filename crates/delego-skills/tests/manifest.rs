//! Skill packages (M2 T2.15): Agent Skills rules, the closed `delego.yaml` schema, the Q20
//! manifest check, reading through the path rules, and the digest.

use delego_domain::ModelCapability;
use delego_skills::package::{MAX_FILE_BYTES, MAX_FILES};
use delego_skills::{PackageError, read_package, validate};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const SKILL_MD: &str = "\
---
name: demo-skill
description: Answers questions about documents. Use when the user asks about their files.
license: Apache-2.0
allowed-tools: Bash(git:*) Read
metadata:
  author: delego
  version: \"1.0\"
---

# Demo

1. Search.
2. Write.
";

const MANIFEST: &str = "\
manifest: \"1\"
id: delego/demo-skill
version: 1.2.3
tools:
  - workspace.search
  - artifact.write
requires:
  - tool_calling
  - structured_output
schemas:
  output: schemas/output.json
limits:
  model_calls: 10
  total_tokens: 100000
evals: evals/cases.json
";

/// The smallest valid eval file: one negative case.
const EVALS: &str = r#"{"format": "delego.evals.v1", "rubric": "r", "cases": [{"id": "a", "negative": true, "goal": "g", "script": [{"text": "no report"}], "expect": {"pass": false, "failures": ["no_report"]}}]}"#;

/// A package folder named `name` holding `files` (path, content).
fn package(name: &str, files: &[(&str, &str)]) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "skills-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let folder = root.join(name);
    let _ = std::fs::remove_dir_all(&folder);
    for (path, content) in files {
        let full = folder.join(path);
        std::fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
        std::fs::write(full, content).expect("file");
    }
    folder
}

fn demo(manifest: &str) -> PathBuf {
    package(
        "demo-skill",
        &[
            ("SKILL.md", SKILL_MD),
            ("delego.yaml", manifest),
            ("schemas/output.json", r#"{"type": "object"}"#),
            ("evals/cases.json", EVALS),
            ("references/guide.md", "More detail."),
            ("scripts/tool.py", "print('never run')"),
        ],
    )
}

fn problems(folder: &Path) -> Vec<String> {
    validate(&read_package(folder).expect("read")).expect_err("must be refused")
}

fn mentions(problems: &[String], text: &str) -> bool {
    problems.iter().any(|problem| problem.contains(text))
}

#[test]
fn q20_a_manifest_that_requires_a_provider_or_model_is_rejected() {
    // Capabilities only: accepted.
    let skill = validate(&read_package(&demo(MANIFEST)).expect("read")).expect("valid");
    assert_eq!(
        skill.requires,
        [
            ModelCapability::ToolCalling,
            ModelCapability::StructuredOutput
        ]
    );

    let vendor_fields = [
        "model: some-model-id\n",
        "provider: some-provider\n",
        "models:\n  - some-model-id\n",
        "providers:\n  - some-provider\n",
        "vendor: someone\n",
        "endpoint: https://api.example.test\n",
        "base_url: http://127.0.0.1:11434\n",
        "model_id: some-model-id\n",
    ];
    for field in vendor_fields {
        let found = problems(&demo(&format!("{MANIFEST}{field}")));
        assert!(
            mentions(&found, "never a provider or a model"),
            "{field}: {found:?}"
        );
    }
    // A model or provider id where a capability belongs.
    for requirement in ["some-model-id", "provider/model", "vision", "Tool_Calling"] {
        let manifest = MANIFEST.replace("  - structured_output", &format!("  - {requirement}"));
        let found = problems(&demo(&manifest));
        assert!(
            mentions(&found, "is not a model capability"),
            "{requirement}: {found:?}"
        );
        assert!(
            mentions(&found, "never a provider or a model"),
            "{requirement}"
        );
    }
    // A requirement written as a mapping is not a capability list at all.
    let manifest = MANIFEST.replace("  - structured_output", "  - model: some-model-id");
    assert!(mentions(&problems(&demo(&manifest)), "one value"));
    let manifest = MANIFEST.replace(
        "requires:\n  - tool_calling\n  - structured_output\n",
        "requires:\n  model: some-model-id\n",
    );
    assert!(mentions(
        &problems(&demo(&manifest)),
        "`requires` must be a list"
    ));
}

#[test]
fn a_valid_package_is_recorded_as_written_and_allowed_tools_is_no_grant() {
    let skill = validate(&read_package(&demo(MANIFEST)).expect("read")).expect("valid");
    assert_eq!(skill.id, "delego/demo-skill");
    assert_eq!(
        (skill.name.as_str(), skill.version.as_str()),
        ("demo-skill", "1.2.3")
    );
    assert!(skill.description.starts_with("Answers questions"));
    assert_eq!(skill.license.as_deref(), Some("Apache-2.0"));
    assert_eq!(
        skill.metadata.get("version").map(String::as_str),
        Some("1.0")
    );
    assert_eq!(skill.allowed_tools.as_deref(), Some("Bash(git:*) Read"));
    assert_eq!(
        skill.tools,
        ["workspace.search", "artifact.write"],
        "tools only from the manifest"
    );
    assert_eq!(skill.limits.model_calls, Some(10));
    assert_eq!(skill.limits.total_tokens, Some(100_000));
    assert_eq!(skill.limits.tool_calls, None);
    assert_eq!(
        skill.output_schema,
        Some(serde_json::json!({"type": "object"}))
    );
    assert_eq!(skill.evals.as_deref(), Some("evals/cases.json"));
    assert!(skill.procedure.starts_with("# Demo"));
}

#[test]
fn agent_skills_rules_are_enforced_and_every_problem_is_reported() {
    let skill_md = SKILL_MD
        .replace("name: demo-skill", "name: Demo--Skill")
        .replace(
            "license: Apache-2.0",
            "license: Apache-2.0\nversion: 2\ncompatibility: \"\"",
        )
        .replace("  author: delego", "  author:\n    nested: x");
    let folder = package(
        "demo-skill",
        &[("SKILL.md", &skill_md), ("delego.yaml", MANIFEST)],
    );
    let found = problems(&folder);
    for expected in [
        "name `Demo--Skill` must be",
        "unknown field `version`",
        "compatibility must be 1-500",
        "metadata `author` must be text",
        "output schema `schemas/output.json` is not in the package",
        "eval cases `evals/cases.json` is not in the package",
    ] {
        assert!(mentions(&found, expected), "{expected}: {found:?}");
    }

    let other_folder = package(
        "other-name",
        &[("SKILL.md", SKILL_MD), ("delego.yaml", MANIFEST)],
    );
    assert!(mentions(
        &problems(&other_folder),
        "must match the folder name `other-name`"
    ));
    let long = SKILL_MD.replace(
        "description: Answers questions about documents. Use when the user asks about their files.",
        &format!("description: {}", "x".repeat(1025)),
    );
    let folder = package(
        "demo-skill",
        &[("SKILL.md", &long), ("delego.yaml", MANIFEST)],
    );
    assert!(mentions(&problems(&folder), "description must be 1-1024"));
    for (skill_md, expected) in [
        ("# No frontmatter\n", "must start with frontmatter"),
        ("---\nname: demo-skill\n", "must start with frontmatter"),
        ("---\nname: [demo-skill]\n---\n", "flow collections"),
    ] {
        let folder = package(
            "demo-skill",
            &[("SKILL.md", skill_md), ("delego.yaml", MANIFEST)],
        );
        assert!(mentions(&problems(&folder), expected), "{expected}");
    }
    let folder = package("demo-skill", &[("delego.yaml", MANIFEST)]);
    assert!(mentions(&problems(&folder), "SKILL.md is missing"));
    let folder = package("demo-skill", &[("SKILL.md", SKILL_MD)]);
    assert!(mentions(&problems(&folder), "delego.yaml is missing"));
}

#[test]
fn the_manifest_schema_is_closed() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "manifest: \"1\"",
            "manifest: \"2\"",
            "manifest version `2` is not supported",
        ),
        (
            "id: delego/demo-skill",
            "id: demo-skill",
            "must be `<namespace>/<name>`",
        ),
        (
            "id: delego/demo-skill",
            "id: delego/other-skill",
            "must end with the skill's name",
        ),
        ("version: 1.2.3", "version: v1", "must be MAJOR.MINOR.PATCH"),
        (
            "  - workspace.search",
            "  - Workspace Search",
            "tool id `Workspace Search`",
        ),
        (
            "  model_calls: 10",
            "  model_calls: 0",
            "positive whole number",
        ),
        (
            "  model_calls: 10",
            "  model_calls: ten",
            "positive whole number",
        ),
        (
            "  model_calls: 10",
            "  wall_clock: 10",
            "unknown field `wall_clock`",
        ),
        (
            "evals: evals/cases.json",
            "evals: evals/missing.json",
            "is not in the package",
        ),
        (
            "evals: evals/cases.json",
            "evals: evals/cases.json\nautorun: true",
            "unknown field `autorun`",
        ),
        (
            "  output: schemas/output.json",
            "  output: schemas/output.json\n  extra: x.json",
            "unknown field `extra`",
        ),
    ];
    for (from, to, expected) in cases {
        assert!(MANIFEST.contains(from), "{from}");
        let found = problems(&demo(&MANIFEST.replace(from, to)));
        assert!(mentions(&found, expected), "{to}: {found:?}");
    }
    let folder = package(
        "demo-skill",
        &[
            ("SKILL.md", SKILL_MD),
            ("delego.yaml", MANIFEST),
            ("schemas/output.json", "[1, 2]"),
            ("evals/cases.json", "not json"),
        ],
    );
    let found = problems(&folder);
    assert!(
        mentions(&found, "schemas/output.json: must be a JSON object"),
        "{found:?}"
    );
    assert!(mentions(&found, "evals/cases.json: not JSON"), "{found:?}");
}

#[test]
fn packages_are_read_through_the_path_rules_and_bounded() {
    let folder = demo(MANIFEST);
    let read = read_package(&folder).expect("read");
    let paths: Vec<&str> = read.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "SKILL.md",
            "delego.yaml",
            "evals/cases.json",
            "references/guide.md",
            "schemas/output.json",
            "scripts/tool.py",
        ]
    );

    // A link or junction anywhere in the package is refused, even to a plain folder.
    let target = folder.parent().expect("parent").join("outside");
    std::fs::create_dir_all(&target).expect("outside");
    std::fs::write(target.join("secret.txt"), "not part of the skill").expect("file");
    let link = folder.join("references").join("elsewhere");
    let made = std::os::windows::fs::symlink_dir(&target, &link).is_ok()
        || std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .output()
            .is_ok_and(|output| output.status.success());
    assert!(made, "a link or junction for the test");
    assert!(
        matches!(
            read_package(&folder),
            Err(PackageError::Refused(why)) if why.contains("link or junction")
        ),
        "refused as a link, not by another check: {:?}",
        read_package(&folder)
    );
    assert!(matches!(read_package(&link), Err(PackageError::Refused(_))));

    let big = "x".repeat(MAX_FILE_BYTES as usize + 1);
    let folder = package(
        "demo-skill",
        &[("SKILL.md", SKILL_MD), ("assets/big.txt", &big)],
    );
    assert!(matches!(
        read_package(&folder),
        Err(PackageError::TooLarge(_))
    ));
    let many: Vec<(String, &str)> = (0..=MAX_FILES)
        .map(|n| (format!("assets/{n}.txt"), "x"))
        .collect();
    let many: Vec<(&str, &str)> = many.iter().map(|(p, c)| (p.as_str(), *c)).collect();
    assert!(matches!(
        read_package(&package("demo-skill", &many)),
        Err(PackageError::TooLarge(_))
    ));
    let total: Vec<(String, String)> = (0..5)
        .map(|n| {
            (
                format!("assets/{n}.txt"),
                "x".repeat(MAX_FILE_BYTES as usize),
            )
        })
        .collect();
    let total: Vec<(&str, &str)> = total
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    assert!(matches!(
        read_package(&package("demo-skill", &total)),
        Err(PackageError::TooLarge(_))
    ));
    let deep = package("demo-skill", &[("a/b/c/d/e/deep.md", "x")]);
    assert!(matches!(read_package(&deep), Err(PackageError::Refused(_))));
}

#[test]
fn the_digest_covers_every_name_and_byte() {
    let files = [
        ("SKILL.md", SKILL_MD),
        ("delego.yaml", MANIFEST),
        ("references/guide.md", "More detail."),
    ];
    let digest = |files: &[(&str, &str)]| {
        read_package(&package("demo-skill", files))
            .expect("read")
            .digest()
    };
    let base = digest(&files);
    assert_eq!(digest(&files), base, "the same content, the same digest");
    let mut changed = files;
    changed[2] = ("references/guide.md", "More detail!");
    assert_ne!(digest(&changed), base, "one byte changed");
    let mut renamed = files;
    renamed[2] = ("references/other.md", "More detail.");
    assert_ne!(digest(&renamed), base, "a file renamed");
    let mut added = files.to_vec();
    added.push(("assets/x.txt", ""));
    assert_ne!(digest(&added), base, "an empty file added");
}
