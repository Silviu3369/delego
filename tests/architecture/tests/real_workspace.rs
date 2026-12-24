//! Runs the architecture rules on the real workspace (Q7, Q20). The rules themselves, and the
//! proof that each one can fail, live in `src/lib.rs`.

use delego_architecture_tests as arch;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Directories never scanned: build output, VCS data and downloaded packages.
const SKIPPED_DIRS: &[&str] = &["target", ".git", "node_modules"];

/// Whether `dir` is another checkout inside this one (a git worktree or a clone): it has its own
/// `.git` entry. Its files belong to that checkout, not to this workspace, so they are not
/// scanned. Found on 14 Nov 2026: a worktree under the project folder made every rule report
/// its copies of our own files. `q07_no_workspace_member_lies_in_another_checkout` makes sure
/// this cannot hide a crate the workspace builds.
fn another_checkout(dir: &Path) -> bool {
    dir != workspace_root() && dir.join(".git").exists()
}

/// The binaries whose release builds must not contain test code.
/// `delego-bundle` builds `delego-verify`, installed beside them (M7 T7.10).
/// `delego-reader` reads PDF, Word and Excel files (M10 T10.5).
const RELEASE_BINARIES: &[&str] = &[
    "delego-engine",
    "delego-desktop",
    "delego-bundle",
    arch::READER,
];

const TARGET: &str = "x86_64-pc-windows-msvc";

/// `tests/architecture` → workspace root. Not `canonicalize()`: on Windows it returns a `\\?\`
/// path that no longer matches the paths `cargo metadata` reports.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("tests/architecture sits two levels below the workspace root")
        .to_path_buf()
}

fn cargo() -> Command {
    Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string()))
}

fn run_cargo(args: &[&str]) -> String {
    let output = cargo()
        .args(args)
        .current_dir(workspace_root())
        .output()
        .expect("cargo runs");
    assert!(
        output.status.success(),
        "cargo {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("cargo prints UTF-8")
}

fn metadata() -> Value {
    let json = run_cargo(&["metadata", "--format-version", "1", "--locked"]);
    serde_json::from_str(&json).expect("cargo metadata prints JSON")
}

fn relative(path: &Path) -> String {
    path.strip_prefix(workspace_root())
        .expect("path is inside the workspace")
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every file under the workspace root whose name satisfies `wanted`, skipping `SKIPPED_DIRS`.
fn files_where(wanted: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![workspace_root()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("directory is readable") {
            let entry = entry.expect("directory entry is readable");
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let file_type = entry.file_type().expect("file type is readable");
            if file_type.is_dir() {
                if !SKIPPED_DIRS.contains(&name.as_str()) && !another_checkout(&path) {
                    pending.push(path);
                }
            } else if wanted(&name) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn read(path: &Path) -> arch::SourceFile {
    arch::SourceFile {
        path: relative(path),
        content: std::fs::read_to_string(path).expect("file is UTF-8 text"),
    }
}

fn rust_files() -> Vec<arch::SourceFile> {
    files_where(&|name| name.ends_with(".rs"))
        .iter()
        .map(|p| read(p))
        .collect()
}

/// Every text file of the first-party skills (ADR-031).
fn skill_files() -> Vec<arch::SourceFile> {
    let text = |name: &str| {
        [".md", ".yaml", ".json", ".txt"]
            .iter()
            .any(|extension| name.ends_with(extension))
            || name == "LICENSE"
    };
    let files: Vec<arch::SourceFile> = files_where(&text)
        .iter()
        .filter(|path| relative(path).starts_with("skills/"))
        .map(|path| read(path))
        .collect();
    assert!(!files.is_empty(), "the first-party skills are found");
    files
}

/// The desktop window's own source: its page, TypeScript, tests and styles (`is_window_source`).
fn window_files() -> Vec<arch::SourceFile> {
    let files: Vec<arch::SourceFile> = files_where(&|name| {
        name.ends_with(".html")
            || arch::WINDOW_SOURCE_EXTENSIONS
                .iter()
                .any(|extension| name.ends_with(extension))
    })
    .iter()
    .filter(|path| arch::is_window_source(&relative(path)))
    .map(|path| read(path))
    .collect();
    assert!(
        files.iter().any(|file| file.path == arch::WINDOW_PAGE)
            && files.iter().any(|file| file.path.ends_with(".tsx")),
        "the window's page and source are found"
    );
    files
}

fn assert_clean(rule: &str, violations: Vec<arch::Violation>) {
    assert!(
        violations.is_empty(),
        "{rule}: {} violation(s):\n  {}",
        violations.len(),
        violations.join("\n  ")
    );
}

/// The scan skips other checkouts inside this one (`another_checkout`); no crate the workspace
/// builds may lie in one, so skipping them can never hide code from the other rules.
#[test]
fn q07_no_workspace_member_lies_in_another_checkout() {
    let metadata = metadata();
    let members: Vec<String> = metadata["workspace_members"]
        .as_array()
        .expect("workspace members")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let mut hidden = Vec::new();
    for package in metadata["packages"].as_array().expect("packages") {
        let id = package["id"].as_str().unwrap_or("");
        if !members.iter().any(|member| member == id) {
            continue;
        }
        let manifest = PathBuf::from(package["manifest_path"].as_str().expect("manifest path"));
        let mut dir = manifest.parent();
        while let Some(current) = dir {
            if current == workspace_root() {
                break;
            }
            if another_checkout(current) {
                hidden.push(format!("{} lies in another checkout", manifest.display()));
            }
            dir = current.parent();
        }
    }
    assert!(!members.is_empty(), "the workspace has members");
    assert_clean("members in other checkouts", hidden);
}

#[test]
fn q07_workspace_dependency_matrix() {
    let members = arch::members_from_metadata(&metadata()).expect("metadata parses");
    assert_clean("dependency matrix", arch::check_dependency_matrix(&members));
    assert_clean("matrix rows", arch::check_matrix_rows_exist(&members));
}

/// No string literal keeps the indentation of a lost line continuation (found 9 Dec 2026:
/// five messages showed a row of spaces in the middle of a sentence).
/// M7 T7.11: diagnostics name a warning's or an error's message only when it is one of
/// `KNOWN_MESSAGES`, which must be exactly the fixed messages Delego's code logs.
#[test]
fn t711_diagnostics_know_exactly_the_messages_delego_logs() {
    let files = rust_files();
    let logged = arch::log_messages(&files).unwrap_or_else(|violations| {
        panic!(
            "log messages: {} violation(s):\n  {}",
            violations.len(),
            violations.join("\n  ")
        )
    });
    assert!(logged.len() > 50, "the scan finds Delego's messages");
    let file = files
        .iter()
        .find(|file| file.path == arch::KNOWN_MESSAGES_FILE)
        .expect("the diagnostics module");
    let listed = arch::listed_messages(file).expect("KNOWN_MESSAGES is found");
    assert_clean(
        "known messages",
        arch::check_known_messages(&logged, &listed),
    );
}

/// The workflows under `.github/workflows`.
fn workflow_files() -> Vec<arch::SourceFile> {
    let dir = workspace_root().join(arch::WORKFLOWS_DIR);
    let mut files: Vec<arch::SourceFile> = std::fs::read_dir(&dir)
        .expect("the workflows' folder")
        .map(|entry| entry.expect("directory entry is readable").path())
        .filter(|path| path.extension().is_some_and(|e| e == "yml" || e == "yaml"))
        .map(|path| read(&path))
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// M8 T8.10: every `q25_*` and `q26_*` test (since M9 T9.0 every `q27_*` and `q28_*` test, since
/// M10 T10.0 every `q29_*` and `q30_*` test) is named by id in `docs/quality-gates.md`, and every
/// name there is a test.
#[test]
fn t810_gate_tests_named_by_id_in_quality_gates() {
    let doc = std::fs::read_to_string(workspace_root().join(arch::QUALITY_GATES))
        .expect("the quality gates");
    let files = rust_files();
    assert!(
        arch::gate_tests_defined(&files, arch::GATES_NAMED_BY_ID).len() >= 90,
        "M8's gate tests are found"
    );
    assert_clean(
        "gate tests named by id",
        arch::check_gate_tests_named(&files, &doc, arch::GATES_NAMED_BY_ID),
    );
}

#[test]
fn t714_clean_machine_workflow_runs_only_by_hand() {
    assert_clean(
        "manual-only workflows",
        arch::check_manual_only_workflows(&workflow_files()),
    );
}

#[test]
fn t714_workflow_actions_pinned_to_a_commit() {
    let files = workflow_files();
    assert!(files.len() >= 2, "ci.yml and clean-machine.yml are read");
    assert_clean("pinned actions", arch::check_pinned_actions(&files));
}

#[test]
fn no_row_of_spaces_inside_a_string_literal() {
    assert_clean(
        "stray spaces in strings",
        arch::check_stray_spaces_in_strings(&rust_files()),
    );
}

#[test]
fn q07_workspace_network_clients_only_in_network_crates() {
    let members = arch::members_from_metadata(&metadata()).expect("metadata parses");
    assert_clean(
        "network clients",
        arch::check_network_client_dependencies(&members),
    );
}

#[test]
fn q07_workspace_clippy_socket_ban() {
    let configs: Vec<String> = files_where(&|name| name == "clippy.toml" || name == ".clippy.toml")
        .iter()
        .map(|p| relative(p))
        .collect();
    let root = std::fs::read_to_string(workspace_root().join("clippy.toml")).ok();
    assert_clean(
        "clippy configs",
        arch::check_clippy_configs(&configs, root.as_deref()),
    );
}

/// What a release build of `binary` is made of: a line `package version|features` for each crate.
fn release_tree(binary: &str) -> Vec<String> {
    let tree = run_cargo(&[
        "tree",
        "--locked",
        "-p",
        binary,
        "-e",
        "normal,build",
        "--prefix",
        "none",
        "-f",
        "{p}|{f}",
        "--target",
        TARGET,
    ]);
    let lines: Vec<String> = tree.lines().map(str::to_string).collect();
    assert!(
        lines.first().is_some_and(|l| l.starts_with(binary)),
        "unexpected cargo tree output for {binary}: {tree}"
    );
    lines
}

#[test]
fn q07_workspace_release_builds_have_no_test_code() {
    for binary in RELEASE_BINARIES {
        assert_clean(
            "release tree",
            arch::check_release_tree(binary, &release_tree(binary)),
        );
    }
}

/// ADR-037, 2: a fault in a parser reaches a program that holds nothing of Delego's, and no
/// parser is where the database and the keys are.
#[test]
fn q30_workspace_the_reader_holds_nothing_and_nothing_else_holds_a_parser() {
    for binary in RELEASE_BINARIES {
        let tree = release_tree(binary);
        assert_clean(
            "the reader's build",
            if *binary == arch::READER {
                arch::check_reader_tree(&tree)
            } else {
                arch::check_no_document_parser(binary, &tree)
            },
        );
    }
}

/// ADR-037, 4: the one function that starts the reader always closes it in.
#[test]
fn q30_workspace_one_place_starts_the_reader() {
    let files = rust_files();
    let starts = files
        .iter()
        .find(|file| file.path == arch::READER_STARTED_IN)
        .expect("the reader's module");
    assert_eq!(
        starts.content.matches("delego-reader").count(),
        1,
        "its name stands in one constant"
    );
    assert_clean(
        "the reader's program",
        arch::check_reader_started_in_one_place(&files),
    );
}

#[test]
fn q07_workspace_unsafe_confined_to_delego_win() {
    assert_clean(
        "unsafe allowances",
        arch::check_unsafe_allowances(&rust_files()),
    );

    let metadata = metadata();
    let member_ids: Vec<&str> = metadata["workspace_members"]
        .as_array()
        .expect("workspace members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let manifests: Vec<arch::SourceFile> = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .filter(|p| member_ids.contains(&p["id"].as_str().unwrap_or("")))
        .map(|p| {
            read(Path::new(
                p["manifest_path"].as_str().expect("manifest path"),
            ))
        })
        .collect();
    let root = std::fs::read_to_string(workspace_root().join("Cargo.toml")).expect("root manifest");
    assert_clean("lint tables", arch::check_lint_tables(&root, &manifests));
}

#[test]
fn q20_workspace_no_vendor_crates_in_graph() {
    let names = arch::package_names_from_metadata(&metadata()).expect("metadata parses");
    assert_clean("vendor crates", arch::check_vendor_crates(&names));
}

/// The window's npm packages, as its lock file pins them: no vendor's SDK (ADR-027).
#[test]
fn q20_workspace_no_vendor_packages_in_the_window() {
    let text = std::fs::read_to_string(workspace_root().join(arch::WINDOW_LOCK))
        .expect("the window's lock file is readable");
    let lock: Value = serde_json::from_str(&text).expect("the lock file is JSON");
    let names = arch::npm_package_names_from_lock(&lock).expect("the lock file lists packages");
    assert!(
        names.iter().any(|name| name == "react"),
        "the window's packages are found"
    );
    assert_clean("vendor packages", arch::check_vendor_packages(&names));
}

#[test]
fn q20_workspace_vendor_names_only_in_delego_models() {
    let mut files = rust_files();
    files.extend(skill_files());
    files.extend(window_files());
    assert_clean("vendor names", arch::check_vendor_names_in_sources(&files));
}

#[test]
fn q20_workspace_service_names_only_in_their_connector() {
    let mut files = rust_files();
    files.extend(skill_files());
    files.extend(window_files());
    assert_clean(
        "service names",
        arch::check_service_names_in_sources(&files),
    );
}

/// Gate Q22 (M5 T5.5): no workload logic in the core crates. What a report, a table or a
/// publication is lives in skills, their checks by code and the app.
#[test]
fn q22_no_workload_words_in_the_core_crates() {
    assert_clean("workload words", arch::check_workload_terms(&rust_files()));
}

/// Gate Q22 extended (M8 T8.4): no kind of a workload's knowledge schema in the core crates; they
/// read kinds from the schema the person enabled (ADR-035, 11).
#[test]
fn q22_no_workload_kinds_in_the_core_crates() {
    assert_clean("workload kinds", arch::check_workload_kinds(&rust_files()));
}

/// The kinds Q22 looks for are W5's schema's, all of them and only them.
#[test]
fn q22_workload_kinds_are_w5_schemas() {
    let schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(workspace_root().join("fixtures/w5/schema.json"))
            .expect("W5's schema"),
    )
    .expect("json");
    let mut declared: Vec<String> = ["entity_kinds", "relation_kinds"]
        .iter()
        .flat_map(|list| schema[*list].as_array().expect("a list").clone())
        .map(|kind| kind["kind"].as_str().expect("a kind").to_string())
        .collect();
    declared.sort();
    let mut listed: Vec<String> = arch::WORKLOAD_KINDS
        .iter()
        .map(|kind| kind.to_string())
        .collect();
    listed.sort();
    assert_eq!(listed, declared);
}
