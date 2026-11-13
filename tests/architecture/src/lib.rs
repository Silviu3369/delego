//! Architecture rules for the Delego workspace (M0 T0.3; gates Q7 and Q20).
//!
//! Every rule is a pure function over plain data: workspace members and their direct
//! dependencies, package names, or file contents. The unit tests at the bottom give each rule a
//! synthetic violation to prove that it can fail; `tests/real_workspace.rs` runs the same rules
//! on the real workspace.
//!
//! This crate spells out vendor names because it has to look for them. The source scan
//! therefore skips this crate's own directory (see [`VENDOR_NAME_EXEMPT_DIRS`]).

use serde_json::Value;
use std::collections::BTreeSet;

/// A human-readable description of one broken rule.
pub type Violation = String;

/// Kind of a dependency edge, as `cargo metadata` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepKind {
    Normal,
    Build,
    Dev,
}

/// One direct dependency of a workspace member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dep {
    pub name: String,
    pub kind: DepKind,
}

/// One workspace member with its direct dependencies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub deps: Vec<Dep>,
}

/// A file in the workspace: path relative to the root with `/` separators, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub path: String,
    pub content: String,
}

// ---------------------------------------------------------------------------------------------
// Tables. They mirror docs/architecture.md §6 and ADR-027; change the document and the table in
// the same commit.
// ---------------------------------------------------------------------------------------------

/// The crate with test doubles and failpoints. It may only ever be a dev-dependency.
pub const TESTKIT: &str = "delego-testkit";

/// Which workspace crates a member may depend on.
pub enum Allowed {
    /// Exactly these workspace crates. `delego-testkit` is additionally allowed as a
    /// dev-dependency of every member.
    Only(&'static [&'static str]),
    /// Any workspace crate. Only `delego-testkit` itself has this.
    Any,
}

/// Workspace crates each member may depend on (architecture.md §6).
pub const DEPENDENCY_MATRIX: &[(&str, Allowed)] = &[
    ("delego-domain", Allowed::Only(&[])),
    ("delego-protocol", Allowed::Only(&["delego-domain"])),
    ("delego-policy", Allowed::Only(&["delego-domain"])),
    ("delego-storage", Allowed::Only(&["delego-domain"])),
    (
        "delego-ledger",
        Allowed::Only(&["delego-domain", "delego-policy", "delego-storage"]),
    ),
    (
        "delego-secrets",
        Allowed::Only(&["delego-domain", "delego-win"]),
    ),
    ("delego-win", Allowed::Only(&["delego-domain"])),
    // The pipe client of `ctl` and the desktop shell (T3.1); Core shares its frames.
    (
        "delego-client",
        Allowed::Only(&["delego-protocol", "delego-win"]),
    ),
    ("delego-observability", Allowed::Only(&["delego-domain"])),
    (
        "delego-skills",
        Allowed::Only(&["delego-domain", "delego-storage"]),
    ),
    (
        "delego-memory",
        Allowed::Only(&["delego-domain", "delego-storage"]),
    ),
    (
        "delego-retrieval",
        Allowed::Only(&["delego-domain", "delego-storage"]),
    ),
    (
        "delego-artifacts",
        Allowed::Only(&["delego-domain", "delego-storage"]),
    ),
    (
        "delego-context",
        Allowed::Only(&[
            "delego-domain",
            "delego-storage",
            "delego-skills",
            "delego-memory",
            "delego-retrieval",
            "delego-artifacts",
        ]),
    ),
    (
        "delego-models",
        Allowed::Only(&["delego-domain", "delego-secrets", "delego-observability"]),
    ),
    (
        "delego-mcp",
        Allowed::Only(&["delego-domain", "delego-secrets", "delego-observability"]),
    ),
    (
        "delego-tools",
        Allowed::Only(&[
            "delego-domain",
            // Its egress client only, for connectors (decided 13 Nov 2026, M4 T4.0).
            "delego-models",
            "delego-policy",
            "delego-ledger",
            "delego-storage",
            "delego-secrets",
            "delego-mcp",
            "delego-artifacts",
            "delego-retrieval",
            "delego-observability",
        ]),
    ),
    (
        "delego-runtime",
        Allowed::Only(&[
            "delego-domain",
            "delego-policy",
            "delego-ledger",
            "delego-storage",
            "delego-context",
            "delego-models",
            "delego-tools",
            "delego-artifacts",
            "delego-observability",
        ]),
    ),
    (TESTKIT, Allowed::Any),
    (
        "delego-engine",
        Allowed::Only(&[
            "delego-domain",
            "delego-protocol",
            "delego-client",
            "delego-policy",
            "delego-storage",
            "delego-ledger",
            "delego-secrets",
            "delego-win",
            "delego-observability",
            "delego-skills",
            "delego-memory",
            "delego-retrieval",
            "delego-artifacts",
            "delego-context",
            "delego-models",
            "delego-mcp",
            "delego-tools",
            "delego-runtime",
        ]),
    ),
    (
        "delego-desktop",
        Allowed::Only(&["delego-client", "delego-protocol", "delego-win"]),
    ),
    ("delego-architecture-tests", Allowed::Only(&[])),
];

/// The only crates allowed to use the network (outbound requests or listening sockets).
pub const NETWORK_CRATES: &[&str] = &["delego-models", "delego-tools", "delego-mcp"];

/// External crates that give network access. Only `NETWORK_CRATES` may depend on them directly.
pub const NETWORK_CLIENT_CRATES: &[&str] = &[
    "reqwest",
    "hyper",
    "hyper-util",
    "hyper-rustls",
    "hyper-tls",
    "h2",
    "h3",
    "quinn",
    "ureq",
    "isahc",
    "surf",
    "curl",
    "attohttpc",
    "minreq",
    "awc",
    "ehttp",
    "tungstenite",
    "tokio-tungstenite",
    "socket2",
];

/// Vendor and product names (lowercase). Matched case-insensitively as substrings, in crate
/// names, in Rust source lines (ADR-027) and in first-party skills (ADR-031: capabilities seen
/// in other products are built from our own requirements and never name those products).
pub const VENDOR_TOKENS: &[&str] = &[
    "anthropic",
    "claude",
    "openai",
    "chatgpt",
    "deepseek",
    "qwen",
    "dashscope",
    "ollama",
    "lmstudio",
    "lm-studio",
    "lm_studio",
    "lm studio",
    "gemini",
    "mistral",
    "copilot",
    "codex",
    "windsurf",
];

/// Directories whose Rust source may name vendors: the model gateway.
pub const VENDOR_NAMES_ALLOWED_IN: &[&str] = &["crates/delego-models/"];

/// Directories the vendor-name scan skips: this crate (it holds the list) and the standalone
/// fixture recorder, which is not product code and talks to real providers (M0 T0.10).
pub const VENDOR_NAME_EXEMPT_DIRS: &[&str] = &["tests/architecture/", "tools/fixture-recorder/"];

/// Connectors' service names (lowercase), matched like vendor names, in Rust source and
/// first-party skills. A connector names its service only in its own module of `delego-tools`
/// (ADR-027 amendment, 13 Nov 2026), under [`SERVICE_NAMES_ALLOWED_IN`], whose `mod.rs` is the
/// registry that declares those modules.
pub const SERVICE_TOKENS: &[&str] = &["github"];

/// The connectors' modules and their registry.
pub const SERVICE_NAMES_ALLOWED_IN: &str = "crates/delego-tools/src/connectors/";

/// The only crate allowed to relax `unsafe_code`.
pub const UNSAFE_CRATE_DIR: &str = "crates/delego-win/";

/// Socket types banned by the root `clippy.toml` (`disallowed-types`).
pub const SOCKET_TYPES: &[&str] = &[
    "std::net::TcpStream",
    "std::net::TcpListener",
    "std::net::UdpSocket",
    "tokio::net::TcpStream",
    "tokio::net::TcpListener",
    "tokio::net::TcpSocket",
    "tokio::net::UdpSocket",
];

/// DNS functions banned by the root `clippy.toml` (`disallowed-methods`).
pub const DNS_FUNCTIONS: &[&str] = &[
    "std::net::ToSocketAddrs::to_socket_addrs",
    "tokio::net::lookup_host",
];

/// Cargo features that exist only for tests and must never be on in a release build. `test` is
/// Tauri's mock runtime and IPC test helpers, used by the desktop's Q8 tests (T3.2).
pub const TEST_ONLY_FEATURES: &[&str] = &["failpoints", "dev-approvals", "dev-fakes", "test"];

// ---------------------------------------------------------------------------------------------
// Reading `cargo metadata`.
// ---------------------------------------------------------------------------------------------

/// Reads the workspace members and their direct dependencies from `cargo metadata` JSON.
pub fn members_from_metadata(metadata: &Value) -> Result<Vec<Member>, String> {
    let member_ids: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .ok_or_else(|| "metadata has no workspace_members".to_string())?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let packages = metadata["packages"]
        .as_array()
        .ok_or_else(|| "metadata has no packages".to_string())?;

    let mut members = Vec::new();
    for package in packages {
        let id = package["id"]
            .as_str()
            .ok_or_else(|| "package without id".to_string())?;
        if !member_ids.contains(id) {
            continue;
        }
        let name = package["name"]
            .as_str()
            .ok_or_else(|| format!("package {id} has no name"))?;
        let mut deps = Vec::new();
        for dep in package["dependencies"]
            .as_array()
            .ok_or_else(|| format!("package {name} has no dependency list"))?
        {
            let dep_name = dep["name"]
                .as_str()
                .ok_or_else(|| format!("a dependency of {name} has no name"))?;
            let kind = match dep["kind"].as_str() {
                None => DepKind::Normal,
                Some("build") => DepKind::Build,
                Some("dev") => DepKind::Dev,
                Some(other) => return Err(format!("unknown dependency kind `{other}`")),
            };
            deps.push(Dep {
                name: dep_name.to_string(),
                kind,
            });
        }
        members.push(Member {
            name: name.to_string(),
            deps,
        });
    }
    Ok(members)
}

/// Names of every package in the metadata: workspace members and all external crates.
pub fn package_names_from_metadata(metadata: &Value) -> Result<Vec<String>, String> {
    metadata["packages"]
        .as_array()
        .ok_or_else(|| "metadata has no packages".to_string())?
        .iter()
        .map(|package| {
            package["name"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "package without name".to_string())
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Rules.
// ---------------------------------------------------------------------------------------------

fn allowed_for(name: &str) -> Option<&'static Allowed> {
    DEPENDENCY_MATRIX
        .iter()
        .find(|(member, _)| *member == name)
        .map(|(_, allowed)| allowed)
}

/// Every workspace member is in the matrix, depends only on the workspace crates the matrix
/// allows, and uses `delego-testkit` only as a dev-dependency.
pub fn check_dependency_matrix(members: &[Member]) -> Vec<Violation> {
    let workspace: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    let mut violations = Vec::new();
    for member in members {
        let Some(allowed) = allowed_for(&member.name) else {
            violations.push(format!(
                "{}: not in DEPENDENCY_MATRIX; add it there and to architecture.md §6",
                member.name
            ));
            continue;
        };
        for dep in member
            .deps
            .iter()
            .filter(|d| workspace.contains(d.name.as_str()))
        {
            if dep.name == TESTKIT {
                if dep.kind != DepKind::Dev {
                    violations.push(format!(
                        "{}: depends on {TESTKIT} as a {:?} dependency; it may only be a dev-dependency",
                        member.name, dep.kind
                    ));
                }
                continue;
            }
            let permitted = match allowed {
                Allowed::Any => true,
                Allowed::Only(list) => list.contains(&dep.name.as_str()),
            };
            if !permitted {
                violations.push(format!(
                    "{}: may not depend on {} ({:?} dependency; architecture.md §6)",
                    member.name, dep.name, dep.kind
                ));
            }
        }
    }
    violations
}

/// Every row of the matrix names a real workspace member, so the table cannot drift from the
/// workspace.
pub fn check_matrix_rows_exist(members: &[Member]) -> Vec<Violation> {
    let workspace: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    DEPENDENCY_MATRIX
        .iter()
        .filter(|(name, _)| !workspace.contains(name))
        .map(|(name, _)| format!("DEPENDENCY_MATRIX lists {name}, which is not a workspace member"))
        .collect()
}

/// Only the network crates depend directly on a network client crate. Dev-dependencies count
/// too: tests of production code do not use the network either.
pub fn check_network_client_dependencies(members: &[Member]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for member in members
        .iter()
        .filter(|m| !NETWORK_CRATES.contains(&m.name.as_str()))
    {
        for dep in member
            .deps
            .iter()
            .filter(|d| NETWORK_CLIENT_CRATES.contains(&d.name.as_str()))
        {
            violations.push(format!(
                "{}: depends directly on network crate {} ({:?} dependency); only {} may",
                member.name,
                dep.name,
                dep.kind,
                NETWORK_CRATES.join(", ")
            ));
        }
    }
    violations
}

/// The root `clippy.toml` bans every socket type and DNS function, each network crate has its
/// own `clippy.toml`, and no other crate has one (it would replace the root ban for that crate).
///
/// `config_paths` lists every `clippy.toml` and `.clippy.toml` in the workspace, relative to the
/// root with `/` separators.
pub fn check_clippy_configs(config_paths: &[String], root_clippy: Option<&str>) -> Vec<Violation> {
    let Some(root) = root_clippy else {
        return vec!["clippy.toml is missing at the workspace root".to_string()];
    };
    let mut violations = Vec::new();
    for path in SOCKET_TYPES.iter().chain(DNS_FUNCTIONS) {
        if !root.contains(&format!("\"{path}\"")) {
            violations.push(format!("clippy.toml does not ban `{path}`"));
        }
    }
    let expected: BTreeSet<String> = NETWORK_CRATES
        .iter()
        .map(|krate| format!("crates/{krate}/clippy.toml"))
        .collect();
    for path in config_paths {
        if path != "clippy.toml" && !expected.contains(path) {
            violations.push(format!(
                "{path}: only the root and the network crates may have a clippy config; this one would replace the root socket ban"
            ));
        }
    }
    for path in &expected {
        if !config_paths.contains(path) {
            violations.push(format!(
                "{path} is missing; the root socket ban would apply to a network crate"
            ));
        }
    }
    violations
}

/// A release build of `binary` contains neither `delego-testkit` nor a test-only feature.
///
/// `tree_lines` are the lines of
/// `cargo tree -p <binary> -e normal,build --prefix none -f "{p}|{f}"`.
pub fn check_release_tree(binary: &str, tree_lines: &[String]) -> Vec<Violation> {
    let mut violations = BTreeSet::new();
    for line in tree_lines {
        let (package, features) = line.split_once('|').unwrap_or((line.as_str(), ""));
        let name = package.split_whitespace().next().unwrap_or("");
        if name == TESTKIT {
            violations.insert(format!("{binary}: release build contains {TESTKIT}"));
        }
        for feature in features.split(',').map(str::trim) {
            if TEST_ONLY_FEATURES.contains(&feature) {
                violations.insert(format!(
                    "{binary}: release build enables test-only feature `{feature}` of {name}"
                ));
            }
        }
    }
    violations.into_iter().collect()
}

/// True for attribute lines such as `#[allow(unsafe_code)]`, `#![allow(dead_code, unsafe_code)]`,
/// `#[expect(unsafe_code)]`, `#[warn(unsafe_code)]` or `#[cfg_attr(test, allow(unsafe_code))]`.
///
/// Only lines that start an attribute count, so comments and string literals that mention one
/// do not. A multi-line attribute is not seen here; outside `delego-win` the inherited `forbid`
/// still rejects it at compile time (E0453), so this scan mainly adds the per-function rule
/// inside `delego-win` and a readable message.
fn relaxes_unsafe_code(line: &str) -> bool {
    let trimmed = line.trim_start();
    (trimmed.starts_with("#[") || trimmed.starts_with("#!["))
        && trimmed.contains("unsafe_code")
        && (trimmed.contains("allow") || trimmed.contains("expect") || trimmed.contains("warn"))
}

/// `unsafe_code` is relaxed only inside `crates/delego-win`, and there only per item, never
/// crate-wide.
pub fn check_unsafe_allowances(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files.iter().filter(|f| f.path.ends_with(".rs")) {
        let in_win = file.path.starts_with(UNSAFE_CRATE_DIR);
        for (index, line) in file.content.lines().enumerate() {
            if !relaxes_unsafe_code(line) {
                continue;
            }
            if !in_win {
                violations.push(format!(
                    "{}:{}: relaxes unsafe_code outside {UNSAFE_CRATE_DIR}",
                    file.path,
                    index + 1
                ));
            } else if line.trim_start().starts_with("#![") {
                violations.push(format!(
                    "{}:{}: crate-wide allowance of unsafe_code; put #[allow(unsafe_code)] on each function instead",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    violations
}

/// The lines of one `[section]` of a TOML file, without comments and without whitespace, so
/// that `unsafe_code = "deny"  # why` becomes `unsafe_code="deny"`.
fn section_lines(content: &str, header: &str) -> Vec<String> {
    let mut inside = false;
    let mut lines = Vec::new();
    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == header;
            continue;
        }
        if inside {
            let without_comment = trimmed.split('#').next().unwrap_or("");
            let compact: String = without_comment
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if !compact.is_empty() {
                lines.push(compact);
            }
        }
    }
    lines
}

/// The root forbids `unsafe_code`; every member inherits the workspace lints and defines none
/// of its own, except `crates/delego-win`, which must deny `unsafe_code` itself.
pub fn check_lint_tables(root_manifest: &str, member_manifests: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    if !section_lines(root_manifest, "[workspace.lints.rust]")
        .contains(&"unsafe_code=\"forbid\"".to_string())
    {
        violations.push(
            "Cargo.toml: [workspace.lints.rust] must set unsafe_code = \"forbid\"".to_string(),
        );
    }
    for manifest in member_manifests {
        let inherits =
            section_lines(&manifest.content, "[lints]").contains(&"workspace=true".to_string());
        if manifest.path.starts_with(UNSAFE_CRATE_DIR) {
            if !section_lines(&manifest.content, "[lints.rust]")
                .contains(&"unsafe_code=\"deny\"".to_string())
            {
                violations.push(format!(
                    "{}: [lints.rust] must set unsafe_code = \"deny\"",
                    manifest.path
                ));
            }
        } else {
            if !inherits {
                violations.push(format!(
                    "{}: must inherit the workspace lints with [lints] workspace = true",
                    manifest.path
                ));
            }
            if manifest
                .content
                .lines()
                .any(|line| line.trim_start().starts_with("[lints."))
            {
                violations.push(format!(
                    "{}: must not define its own lint tables",
                    manifest.path
                ));
            }
        }
    }
    violations
}

fn vendor_token_in(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    VENDOR_TOKENS
        .iter()
        .copied()
        .find(|token| lower.contains(token))
}

/// No crate in the dependency graph carries a vendor name (ADR-027). This also catches vendor
/// SDKs that `deny.toml` does not list by name.
pub fn check_vendor_crates(package_names: &[String]) -> Vec<Violation> {
    package_names
        .iter()
        .filter_map(|name| {
            vendor_token_in(name).map(|token| {
                format!("crate `{name}` in the dependency graph contains the vendor name `{token}` (ADR-027)")
            })
        })
        .collect()
}

/// Vendor and product names appear in Rust source only under `crates/delego-models`
/// (ADR-027), and never in a first-party skill under `skills/`, whose text reaches the model
/// (ADR-031).
pub fn check_vendor_names_in_sources(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let scanned =
        |file: &&SourceFile| file.path.ends_with(".rs") || file.path.starts_with("skills/");
    for file in files.iter().filter(scanned) {
        let skipped = VENDOR_NAMES_ALLOWED_IN
            .iter()
            .chain(VENDOR_NAME_EXEMPT_DIRS)
            .any(|dir| file.path.starts_with(dir));
        if skipped {
            continue;
        }
        for (index, line) in file.content.lines().enumerate() {
            if let Some(token) = vendor_token_in(line) {
                violations.push(format!(
                    "{}:{}: vendor name `{token}` outside crates/delego-models (ADR-027)",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    violations
}

/// A connector's service name appears in Rust source only in the connectors' modules, and
/// never in a first-party skill (ADR-027 amendment).
pub fn check_service_names_in_sources(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let scanned =
        |file: &&SourceFile| file.path.ends_with(".rs") || file.path.starts_with("skills/");
    for file in files.iter().filter(scanned) {
        let skipped = file.path.starts_with(SERVICE_NAMES_ALLOWED_IN)
            || VENDOR_NAME_EXEMPT_DIRS
                .iter()
                .any(|dir| file.path.starts_with(dir));
        if skipped {
            continue;
        }
        for (index, line) in file.content.lines().enumerate() {
            let lower = line.to_lowercase();
            if let Some(token) = SERVICE_TOKENS.iter().find(|token| lower.contains(*token)) {
                violations.push(format!(
                    "{}:{}: service name `{token}` outside {SERVICE_NAMES_ALLOWED_IN} (ADR-027)",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    violations
}

// ---------------------------------------------------------------------------------------------
// Each rule must be able to fail: synthetic violations.
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, deps: &[(&str, DepKind)]) -> Member {
        Member {
            name: name.to_string(),
            deps: deps
                .iter()
                .map(|(dep, kind)| Dep {
                    name: dep.to_string(),
                    kind: *kind,
                })
                .collect(),
        }
    }

    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile {
            path: path.to_string(),
            content: content.to_string(),
        }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn base_workspace() -> Vec<Member> {
        vec![
            member("delego-domain", &[]),
            member("delego-storage", &[]),
            member("delego-policy", &[("delego-domain", DepKind::Normal)]),
            member("delego-models", &[("reqwest", DepKind::Normal)]),
            member("delego-testkit", &[("delego-policy", DepKind::Normal)]),
        ]
    }

    const GOOD_ROOT_CLIPPY: &str = r#"
disallowed-types = [
    { path = "std::net::TcpStream" }, { path = "std::net::TcpListener" }, { path = "std::net::UdpSocket" },
    { path = "tokio::net::TcpStream" }, { path = "tokio::net::TcpListener" },
    { path = "tokio::net::TcpSocket" }, { path = "tokio::net::UdpSocket" },
]
disallowed-methods = [
    { path = "std::net::ToSocketAddrs::to_socket_addrs" }, { path = "tokio::net::lookup_host" },
]
"#;

    fn good_clippy_paths() -> Vec<String> {
        strings(&[
            "clippy.toml",
            "crates/delego-models/clippy.toml",
            "crates/delego-tools/clippy.toml",
            "crates/delego-mcp/clippy.toml",
        ])
    }

    #[test]
    fn q07_rule_matrix_accepts_allowed_edges() {
        assert_eq!(
            check_dependency_matrix(&base_workspace()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q07_rule_matrix_detects_forbidden_edge() {
        let mut ws = base_workspace();
        ws[2].deps.push(Dep {
            name: "delego-storage".into(),
            kind: DepKind::Normal,
        });
        let v = check_dependency_matrix(&ws);
        assert!(
            v.iter()
                .any(|m| m.contains("delego-policy: may not depend on delego-storage")),
            "{v:?}"
        );
    }

    #[test]
    fn q07_rule_matrix_detects_forbidden_dev_edge() {
        let mut ws = base_workspace();
        ws[1].deps.push(Dep {
            name: "delego-policy".into(),
            kind: DepKind::Dev,
        });
        let v = check_dependency_matrix(&ws);
        assert!(
            v.iter()
                .any(|m| m.contains("delego-storage: may not depend on delego-policy")),
            "{v:?}"
        );
    }

    #[test]
    fn q07_rule_matrix_detects_testkit_as_normal_or_build_dependency() {
        for kind in [DepKind::Normal, DepKind::Build] {
            let mut ws = base_workspace();
            ws[2].deps.push(Dep {
                name: TESTKIT.into(),
                kind,
            });
            let v = check_dependency_matrix(&ws);
            assert!(
                v.iter().any(|m| m.contains("may only be a dev-dependency")),
                "{kind:?}: {v:?}"
            );
        }
    }

    #[test]
    fn q07_rule_matrix_accepts_testkit_as_dev_dependency() {
        let mut ws = base_workspace();
        ws[2].deps.push(Dep {
            name: TESTKIT.into(),
            kind: DepKind::Dev,
        });
        assert_eq!(check_dependency_matrix(&ws), Vec::<String>::new());
    }

    #[test]
    fn q07_rule_matrix_detects_member_missing_from_matrix() {
        let mut ws = base_workspace();
        ws.push(member("delego-surprise", &[]));
        let v = check_dependency_matrix(&ws);
        assert!(
            v.iter()
                .any(|m| m.contains("delego-surprise: not in DEPENDENCY_MATRIX")),
            "{v:?}"
        );
    }

    #[test]
    fn q07_rule_matrix_detects_stale_matrix_row() {
        let v = check_matrix_rows_exist(&base_workspace());
        assert!(v.iter().any(|m| m.contains("delego-runtime")), "{v:?}");
    }

    #[test]
    fn q07_rule_network_detects_client_outside_network_crates() {
        let mut ws = base_workspace();
        ws.push(member("delego-runtime", &[("reqwest", DepKind::Normal)]));
        let v = check_network_client_dependencies(&ws);
        assert!(v.iter().any(|m| m.starts_with("delego-runtime: depends directly on network crate reqwest")), "{v:?}");
    }

    #[test]
    fn q07_rule_network_detects_dev_dependency_client() {
        let ws = vec![member("delego-storage", &[("ureq", DepKind::Dev)])];
        assert_eq!(check_network_client_dependencies(&ws).len(), 1);
    }

    #[test]
    fn q07_rule_network_accepts_client_in_network_crate() {
        assert_eq!(
            check_network_client_dependencies(&base_workspace()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q07_rule_clippy_accepts_expected_configs() {
        assert_eq!(
            check_clippy_configs(&good_clippy_paths(), Some(GOOD_ROOT_CLIPPY)),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q07_rule_clippy_detects_missing_root_config() {
        assert_eq!(check_clippy_configs(&good_clippy_paths(), None).len(), 1);
    }

    #[test]
    fn q07_rule_clippy_detects_missing_ban_entry() {
        let root = GOOD_ROOT_CLIPPY.replace("\"std::net::UdpSocket\"", "\"std::net::Other\"");
        let v = check_clippy_configs(&good_clippy_paths(), Some(&root));
        assert_eq!(
            v,
            vec!["clippy.toml does not ban `std::net::UdpSocket`".to_string()]
        );
    }

    #[test]
    fn q07_rule_clippy_detects_config_that_would_lift_the_ban() {
        for extra in [
            "crates/delego-runtime/clippy.toml",
            "crates/delego-runtime/.clippy.toml",
        ] {
            let mut paths = good_clippy_paths();
            paths.push(extra.to_string());
            let v = check_clippy_configs(&paths, Some(GOOD_ROOT_CLIPPY));
            assert!(v.iter().any(|m| m.starts_with(extra)), "{v:?}");
        }
    }

    #[test]
    fn q07_rule_clippy_detects_missing_network_crate_config() {
        let paths: Vec<String> = good_clippy_paths()
            .into_iter()
            .filter(|p| !p.contains("delego-mcp"))
            .collect();
        let v = check_clippy_configs(&paths, Some(GOOD_ROOT_CLIPPY));
        assert!(
            v.iter()
                .any(|m| m.starts_with("crates/delego-mcp/clippy.toml is missing")),
            "{v:?}"
        );
    }

    #[test]
    fn q07_rule_release_accepts_clean_tree() {
        let tree = strings(&[
            "delego-engine v0.0.0 (C:\\delego\\apps\\engine)|",
            "serde_json v1.0.154|default,std",
        ]);
        assert_eq!(
            check_release_tree("delego-engine", &tree),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q07_rule_release_detects_testkit() {
        let tree = strings(&["delego-engine v0.0.0|", "delego-testkit v0.0.0 (C:\\x)|"]);
        assert_eq!(check_release_tree("delego-engine", &tree).len(), 1);
    }

    #[test]
    fn q07_rule_release_detects_test_only_features() {
        let tree = strings(&[
            "delego-engine v0.0.0|dev-approvals",
            "delego-runtime v0.0.0|default,failpoints",
            "delego-tools v0.0.0|dev-fakes",
            "tauri v2.12.5|common-controls-v6,default,test,wry",
        ]);
        let v = check_release_tree("delego-engine", &tree);
        assert_eq!(v.len(), 4, "{v:?}");
    }

    #[test]
    fn q07_rule_unsafe_detects_relaxing_outside_win() {
        for line in [
            "#[allow(unsafe_code)]",
            "#![allow(dead_code, unsafe_code)]",
            "#[expect(unsafe_code)]",
            "#[warn(unsafe_code)]",
            "#[cfg_attr(test, allow(unsafe_code))]",
        ] {
            let v = check_unsafe_allowances(&[file("crates/delego-ledger/src/lib.rs", line)]);
            assert_eq!(v.len(), 1, "{line}: {v:?}");
        }
    }

    #[test]
    fn q07_rule_unsafe_detects_crate_wide_allow_in_win() {
        let v = check_unsafe_allowances(&[file(
            "crates/delego-win/src/lib.rs",
            "//! docs\n#![allow(unsafe_code)]\n",
        )]);
        assert_eq!(v.len(), 1, "{v:?}");
    }

    #[test]
    fn q07_rule_unsafe_accepts_function_allow_in_win() {
        let v = check_unsafe_allowances(&[file(
            "crates/delego-win/src/pipe.rs",
            "#[allow(unsafe_code)]\nfn f() {}\n",
        )]);
        assert_eq!(v, Vec::<String>::new());
    }

    #[test]
    fn q07_rule_unsafe_ignores_comments_and_string_literals() {
        let v = check_unsafe_allowances(&[file(
            "crates/delego-ledger/src/lib.rs",
            "/// never write `#[allow(unsafe_code)]` here\nconst S: &str = \"#[allow(unsafe_code)]\";\n",
        )]);
        assert_eq!(v, Vec::<String>::new());
    }

    const GOOD_ROOT_MANIFEST: &str =
        "[workspace]\n[workspace.lints.rust]\nunsafe_code = \"forbid\"\n";
    const INHERITING: &str = "[package]\nname = \"x\"\n\n[lints]\nworkspace = true\n";
    const WIN: &str = "[package]\nname = \"delego-win\"\n\n# why\n[lints.rust]\nunsafe_code = \"deny\"  # per function\n";

    #[test]
    fn q07_rule_lints_accept_expected_tables() {
        let manifests = [
            file("crates/delego-domain/Cargo.toml", INHERITING),
            file("crates/delego-win/Cargo.toml", WIN),
        ];
        assert_eq!(
            check_lint_tables(GOOD_ROOT_MANIFEST, &manifests),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q07_rule_lints_detect_relaxed_root() {
        let root = GOOD_ROOT_MANIFEST.replace("forbid", "deny");
        assert_eq!(check_lint_tables(&root, &[]).len(), 1);
    }

    #[test]
    fn q07_rule_lints_detect_member_without_inheritance() {
        let manifest = file(
            "crates/delego-domain/Cargo.toml",
            "[package]\nname = \"x\"\n",
        );
        assert_eq!(check_lint_tables(GOOD_ROOT_MANIFEST, &[manifest]).len(), 1);
    }

    #[test]
    fn q07_rule_lints_detect_member_with_own_lint_table() {
        let manifest = file(
            "crates/delego-domain/Cargo.toml",
            "[package]\n[lints.rust]\nunsafe_code = \"allow\"\n",
        );
        assert_eq!(check_lint_tables(GOOD_ROOT_MANIFEST, &[manifest]).len(), 2);
    }

    #[test]
    fn q07_rule_lints_detect_win_without_deny() {
        let manifest = file(
            "crates/delego-win/Cargo.toml",
            &WIN.replace("deny", "allow"),
        );
        assert_eq!(check_lint_tables(GOOD_ROOT_MANIFEST, &[manifest]).len(), 1);
    }

    #[test]
    fn q20_rule_detects_vendor_crate_in_graph() {
        let v = check_vendor_crates(&strings(&[
            "serde",
            "async-OpenAI-client",
            "mistralrs-core",
        ]));
        assert_eq!(v.len(), 2, "{v:?}");
    }

    #[test]
    fn q20_rule_accepts_neutral_crates() {
        assert_eq!(
            check_vendor_crates(&strings(&["serde", "tokio", "rmcp"])),
            Vec::<String>::new()
        );
    }

    #[test]
    fn q20_rule_detects_vendor_name_in_source() {
        let v = check_vendor_names_in_sources(&[file(
            "crates/delego-runtime/src/lib.rs",
            "fn pick() {}\nstruct OpenAiAdapter;\n",
        )]);
        assert_eq!(v, vec!["crates/delego-runtime/src/lib.rs:2: vendor name `openai` outside crates/delego-models (ADR-027)".to_string()]);
    }

    #[test]
    fn q20_rule_detects_product_names_in_a_skill() {
        let v = check_vendor_names_in_sources(&[
            file(
                "skills/demo/SKILL.md",
                "# Demo

Work like Codex does.
",
            ),
            file(
                "skills/demo/delego.yaml",
                "id: delego/demo
",
            ),
        ]);
        assert_eq!(v, vec!["skills/demo/SKILL.md:3: vendor name `codex` outside crates/delego-models (ADR-027)".to_string()]);
    }

    #[test]
    fn q20_rule_accepts_vendor_names_in_gateway_and_exempt_dirs() {
        let files = [
            file(
                "crates/delego-models/src/adapters/anthropic.rs",
                "// Anthropic Messages",
            ),
            file("tests/architecture/src/lib.rs", "\"ollama\""),
            file("tools/fixture-recorder/src/main.rs", "\"deepseek\""),
            file("crates/delego-runtime/README.md", "works with Qwen"),
        ];
        assert_eq!(check_vendor_names_in_sources(&files), Vec::<String>::new());
    }

    #[test]
    fn q20_rule_detects_a_service_name_outside_its_connector() {
        let v = check_service_names_in_sources(&[
            file(
                "apps/engine/src/accounts.rs",
                "fn add() {}
const ID: &str = \"github.contents\";
",
            ),
            file(
                "crates/delego-tools/src/dispatcher.rs",
                "// a GitHub token
",
            ),
            file(
                "skills/demo/SKILL.md",
                "Publish to GitHub.
",
            ),
        ]);
        assert_eq!(
            v,
            vec![
                "apps/engine/src/accounts.rs:2: service name `github` outside crates/delego-tools/src/connectors/ (ADR-027)".to_string(),
                "crates/delego-tools/src/dispatcher.rs:1: service name `github` outside crates/delego-tools/src/connectors/ (ADR-027)".to_string(),
                "skills/demo/SKILL.md:1: service name `github` outside crates/delego-tools/src/connectors/ (ADR-027)".to_string(),
            ]
        );
    }

    #[test]
    fn q20_rule_accepts_a_service_name_in_its_connector_and_exempt_dirs() {
        let files = [
            file(
                "crates/delego-tools/src/connectors/github.rs",
                "// GitHub REST",
            ),
            file("crates/delego-tools/src/connectors/mod.rs", "mod github;"),
            file("tests/architecture/src/lib.rs", "\"github\""),
            file("docs/sources.md", "GitHub REST API"),
        ];
        assert_eq!(check_service_names_in_sources(&files), Vec::<String>::new());
    }

    #[test]
    fn metadata_parsing_reads_members_and_dependency_kinds() {
        let metadata: Value = serde_json::from_str(
            r#"{
                "workspace_members": ["id-a"],
                "packages": [
                    {"id": "id-a", "name": "delego-a", "dependencies": [
                        {"name": "serde_json", "kind": null},
                        {"name": "delego-testkit", "kind": "dev"},
                        {"name": "cc", "kind": "build"}
                    ]},
                    {"id": "id-ext", "name": "serde_json", "dependencies": []}
                ]
            }"#,
        )
        .expect("valid JSON");
        let members = members_from_metadata(&metadata).expect("parses");
        assert_eq!(
            members,
            vec![member(
                "delego-a",
                &[
                    ("serde_json", DepKind::Normal),
                    ("delego-testkit", DepKind::Dev),
                    ("cc", DepKind::Build)
                ]
            )]
        );
        assert_eq!(
            package_names_from_metadata(&metadata).expect("parses"),
            strings(&["delego-a", "serde_json"])
        );
    }
}
