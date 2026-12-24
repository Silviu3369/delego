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
    // Update packages (M7 T7.7, ADR-030): the check that decides what code is installed, on its
    // own, so its review covers all of it.
    ("delego-package", Allowed::Only(&[])),
    // Run bundles and their verifier (M7 T7.10): only the chain's hashing and RFC 8785, so the
    // verifier needs nothing else of Delego.
    ("delego-bundle", Allowed::Only(&["delego-domain"])),
    // The developer's package signer (M7 T7.7): the release key in Credential Manager. Never part
    // of Delego.
    (
        "delego-signer",
        Allowed::Only(&["delego-package", "delego-win"]),
    ),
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
        Allowed::Only(&[
            "delego-domain",
            // Its egress client and SSE parser only (ADR-014 as amended at M5 T5.0, built at
            // T5.11): one reviewed client for every outbound request.
            "delego-models",
            "delego-secrets",
            "delego-observability",
        ]),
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
            // `skill.read` reads a pinned skill's own files through the store (M5 T5.13).
            "delego-skills",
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
            "delego-package",
            "delego-bundle",
        ]),
    ),
    (
        "delego-desktop",
        Allowed::Only(&["delego-client", "delego-protocol", "delego-win"]),
    ),
    // The reader of PDF, Word and Excel files (M10 T10.5, ADR-037): only what it and Delego say
    // to each other. Its own tests start it as Delego does: see `READERS_TEST_DEPENDENCY`.
    (READER, Allowed::Only(&["delego-domain"])),
    ("delego-architecture-tests", Allowed::Only(&[])),
];

/// The program that opens files a stranger may have made (ADR-037).
pub const READER: &str = "delego-reader";

/// The one more crate the reader may have, as a dev-dependency only: its tests run it in its
/// containment. A test of the reader's tree sees that no build of it holds the crate.
pub const READERS_TEST_DEPENDENCY: &str = "delego-win";

/// The only source that may name the reader's program (ADR-037, 4): its one function closes the
/// reader in or does not start it.
pub const READER_STARTED_IN: &str = "crates/delego-win/src/reader.rs";

/// External crates the reader's build never holds, beyond the network clients: databases, keys,
/// cryptography, and what waits on sockets and pipes (ADR-037, 2).
pub const NEVER_IN_THE_READER: &[&str] = &[
    "rusqlite",
    "libsqlite3-sys",
    "aws-lc-rs",
    "aws-lc-sys",
    "ring",
    "rustls",
    "tokio",
    "mio",
    "clap",
    "tracing",
];

/// Parts of the names of crates that read PDF, Word or Excel files, or the archive the last two
/// are. No such crate is in the engine or the desktop (ADR-037, 2).
pub const DOCUMENT_PARSERS: &[&str] = &[
    "pdf", "hayro", "docx", "xlsx", "ooxml", "calamine", "office", "zip",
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

/// The desktop window's own source: its TypeScript, its tests and its styles. ADR-027 names the
/// UI among the places that know a connector only by its capability, and its vendor rule covers
/// every line of Delego's code. The scan covered only Rust until 8 Dec 2026, when a vendor name
/// in a window test went unnoticed (M7, after T7.4).
pub const WINDOW_SOURCE_DIR: &str = "apps/desktop/src/";

/// The file types of the window's source.
pub const WINDOW_SOURCE_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".css"];

/// The window's page, outside its source folder.
pub const WINDOW_PAGE: &str = "apps/desktop/index.html";

/// The window's npm lock file: every package its build and tests use.
pub const WINDOW_LOCK: &str = "apps/desktop/package-lock.json";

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
/// Tauri's mock runtime and IPC test helpers, used by the desktop's Q8 tests (T3.2). `test-key`
/// is `delego-package`'s test signing key, whose seed is in the source (M7 T7.7).
pub const TEST_ONLY_FEATURES: &[&str] = &[
    "failpoints",
    "dev-approvals",
    "dev-fakes",
    "test",
    "test-key",
];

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
            if member.name == READER
                && dep.name == READERS_TEST_DEPENDENCY
                && dep.kind == DepKind::Dev
            {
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

/// The name of the package a line of `cargo tree --prefix none` stands for.
fn package_of(tree_line: &str) -> &str {
    tree_line.split([' ', '|']).next().unwrap_or("")
}

/// The reader's build holds its parsers and `delego-domain`, and nothing else of Delego, no
/// database, no network code and no keys (ADR-037, 2).
pub fn check_reader_tree(tree_lines: &[String]) -> Vec<Violation> {
    let names: BTreeSet<&str> = tree_lines.iter().map(|line| package_of(line)).collect();
    names
        .into_iter()
        .filter(|name| {
            let of_delego =
                name.starts_with("delego-") && ![READER, "delego-domain"].contains(name);
            of_delego || NETWORK_CLIENT_CRATES.contains(name) || NEVER_IN_THE_READER.contains(name)
        })
        .map(|name| format!("{READER}: its build contains {name}"))
        .collect()
}

/// A build that is not the reader's holds neither the reader nor a parser of its formats
/// (ADR-037, 2).
pub fn check_no_document_parser(binary: &str, tree_lines: &[String]) -> Vec<Violation> {
    let names: BTreeSet<&str> = tree_lines.iter().map(|line| package_of(line)).collect();
    names
        .into_iter()
        .filter(|name| *name == READER || DOCUMENT_PARSERS.iter().any(|part| name.contains(part)))
        .map(|name| format!("{binary}: its build contains {name}; only {READER} reads documents"))
        .collect()
}

/// Nothing but [`READER_STARTED_IN`] names the reader's program, so nothing else starts it
/// (ADR-037, 4). The reader's own folder and these tests may; the containment's tests too, which
/// start a program that means harm in its place.
pub fn check_reader_started_in_one_place(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files {
        if file.path == READER_STARTED_IN
            || file.path.starts_with("apps/reader/")
            || file.path.starts_with("tests/architecture/")
        {
            continue;
        }
        for (index, line) in file.content.lines().enumerate() {
            if line.contains("delego-reader") || line.contains("delego_reader") {
                violations.push(format!(
                    "{}:{}: names the reader's program; only {READER_STARTED_IN} may (ADR-037)",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    violations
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

/// The npm packages in the window's lock file (`lockfileVersion` 2 or 3): the name after the
/// last `node_modules/` of each key under `packages`, sorted, each once. The root entry (`""`)
/// is the window itself.
pub fn npm_package_names_from_lock(lock: &Value) -> Result<Vec<String>, String> {
    let packages = lock["packages"]
        .as_object()
        .ok_or("the lock file has no `packages` (lockfileVersion 2 or 3)")?;
    let names: BTreeSet<String> = packages
        .keys()
        .filter_map(|key| key.rsplit_once("node_modules/").map(|(_, name)| name))
        .map(str::to_string)
        .collect();
    Ok(names.into_iter().collect())
}

/// No npm package the window uses carries a vendor name (ADR-027): the window's counterpart of
/// [`check_vendor_crates`], which also catches a vendor's JavaScript SDK.
pub fn check_vendor_packages(package_names: &[String]) -> Vec<Violation> {
    package_names
        .iter()
        .filter_map(|name| {
            vendor_token_in(name).map(|token| {
                format!("npm package `{name}` in the window's dependencies contains the vendor name `{token}` (ADR-027)")
            })
        })
        .collect()
}

/// Whether `path` (relative, with `/`) is the window's own source: its page, or a TypeScript or
/// style file under [`WINDOW_SOURCE_DIR`]. Never its build output (`dist/`) or its packages.
pub fn is_window_source(path: &str) -> bool {
    path == WINDOW_PAGE
        || (path.starts_with(WINDOW_SOURCE_DIR)
            && WINDOW_SOURCE_EXTENSIONS
                .iter()
                .any(|extension| path.ends_with(extension)))
}

/// The files the name scans read: Rust source, the first-party skills and the window's source.
fn scanned_for_names(file: &&SourceFile) -> bool {
    file.path.ends_with(".rs") || file.path.starts_with("skills/") || is_window_source(&file.path)
}

/// Vendor and product names appear in Rust source only under `crates/delego-models`
/// (ADR-027), never in the window's source, and never in a first-party skill under `skills/`,
/// whose text reaches the model (ADR-031).
pub fn check_vendor_names_in_sources(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files.iter().filter(scanned_for_names) {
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
/// never in the window's source or a first-party skill (ADR-027 amendment).
pub fn check_service_names_in_sources(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files.iter().filter(scanned_for_names) {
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
// Gate Q22 (M5 T5.5): no workload logic in the core crates.
// ---------------------------------------------------------------------------------------------

/// The core crates: what runs every workload alike (the engine, the policy, the dispatcher and
/// its built-in tools, the ledger, the context builder, the protocol, the domain types).
pub const CORE_DIRS: &[&str] = &[
    "crates/delego-runtime/src/",
    "crates/delego-policy/src/",
    "crates/delego-tools/src/",
    "crates/delego-ledger/src/",
    "crates/delego-context/src/",
    "crates/delego-protocol/src/",
    "crates/delego-domain/src/",
];

/// Inside the core directories, code that is not core: a connector acts for one service, and
/// the dev fakes are test code.
pub const CORE_EXEMPT_DIRS: &[&str] = &[
    "crates/delego-tools/src/connectors/",
    "crates/delego-tools/src/dev_fakes/",
];

/// The words of the workloads (W1 an evidence report, W2 its publication, W3 a table), as they
/// may appear in identifiers and strings. Kept current as workloads are added: what a report
/// or a table is lives in skills, their checks by code (`delego-skills`) and the app.
pub const WORKLOAD_TERMS: &[&str] = &[
    "report",
    "reports",
    "citation",
    "citations",
    "cite",
    "cites",
    "cited",
    "finding",
    "findings",
    "evidence",
    "table",
    "tables",
    "publication",
    "publications",
];

/// Lines of core code where a workload word means something else, each with why. A line listed
/// here that no longer exists is itself a violation, so the list stays exact.
pub const WORKLOAD_TERM_EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "crates/delego-ledger/src/providers.rs",
        "\"report\": qualification,",
        "the key of a model's qualification in the `model.qualified` event since M2 T2.9; stored events keep it",
    ),
    (
        "crates/delego-ledger/src/providers.rs",
        "qualified_at = ?4, qualification_report_ref = ?5, updated_at = ?4",
        "a column of `model_profiles` since migration 0003: the event that holds a model's qualification",
    ),
    (
        "crates/delego-protocol/src/message.rs",
        "pub report: Value,",
        "the qualification of a model in the `model.qualified` answer since M2 T2.9, read by `ctl` and the app",
    ),
];

/// The words of a piece of code, lower case: split at every character that is not a letter or
/// a digit, and at each lower-to-upper case step (`EvidenceSlot` is `evidence`, `slot`).
fn words(code: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut previous_lower = false;
    for c in code.chars() {
        if !c.is_alphanumeric() {
            if !current.is_empty() {
                words.push(current.to_lowercase());
                current.clear();
            }
            previous_lower = false;
            continue;
        }
        if c.is_uppercase() && previous_lower && !current.is_empty() {
            words.push(current.to_lowercase());
            current.clear();
        }
        previous_lower = c.is_lowercase();
        current.push(c);
    }
    if !current.is_empty() {
        words.push(current.to_lowercase());
    }
    words
}

/// The code of one line: up to a `//` that is not inside a string literal. Block comments and
/// raw strings are not used in the core crates' code and are not handled.
fn code_of(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            return &line[..index];
        }
    }
    line
}

/// How many `{` and `}` a line's code holds outside string and character literals.
fn braces(code: &str) -> (i64, i64) {
    let bytes = code.as_bytes();
    let (mut opens, mut closes) = (0, 0);
    let mut in_string = false;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
        } else if byte == b'\'' && bytes.get(index + 2) == Some(&b'\'') {
            index += 3;
            continue;
        } else if byte == b'\''
            && bytes.get(index + 1) == Some(&b'\\')
            && bytes.get(index + 3) == Some(&b'\'')
        {
            index += 4;
            continue;
        } else if byte == b'{' {
            opens += 1;
        } else if byte == b'}' {
            closes += 1;
        }
        index += 1;
    }
    (opens, closes)
}

/// The lines Q22 scans, numbered from 1: all of a file's lines but each `#[cfg(test)]`
/// attribute and the item it marks, found by its braces (to its closing `}`) or, for an item
/// with none, by its `;`. Code after a test item is scanned again (independent review of T8.4,
/// finding 8a: stopping at the first `#[cfg(test)]` let the rest of a file go unscanned).
fn scanned_lines(content: &str) -> Vec<(usize, &str)> {
    const TEST: &str = "#[cfg(test)]";
    let mut scanned = Vec::new();
    let mut in_test = false;
    let mut depth: i64 = 0;
    let mut opened = false;
    for (index, line) in content.lines().enumerate() {
        let item = if in_test {
            line
        } else if let Some(rest) = line.trim_start().strip_prefix(TEST) {
            (in_test, depth, opened) = (true, 0, false);
            rest
        } else {
            scanned.push((index + 1, line));
            continue;
        };
        let code = code_of(item);
        let (opens, closes) = braces(code);
        opened |= opens > 0;
        depth += opens - closes;
        let ended = if opened {
            depth <= 0
        } else {
            code.trim_end().ends_with(';')
        };
        if ended {
            in_test = false;
        }
    }
    scanned
}

/// No workload word in the core crates' code (gate Q22): neither in identifiers nor in
/// strings. Comments are prose, and a file's tests (each `#[cfg(test)]` item) may use workload
/// examples; neither is scanned.
pub fn check_workload_terms(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut used = vec![false; WORKLOAD_TERM_EXCEPTIONS.len()];
    let core = |path: &str| {
        path.ends_with(".rs")
            && CORE_DIRS.iter().any(|dir| path.starts_with(dir))
            && !CORE_EXEMPT_DIRS.iter().any(|dir| path.starts_with(dir))
    };
    for file in files.iter().filter(|file| core(&file.path)) {
        for (number, line) in scanned_lines(&file.content) {
            let code = code_of(line);
            let Some(term) = words(code)
                .into_iter()
                .find(|word| WORKLOAD_TERMS.contains(&word.as_str()))
            else {
                continue;
            };
            let excepted = WORKLOAD_TERM_EXCEPTIONS
                .iter()
                .position(|(path, text, _)| *path == file.path && *text == line.trim());
            match excepted {
                Some(position) => used[position] = true,
                None => violations.push(format!(
                    "{}:{number}: workload word `{term}` in core code (gate Q22); it belongs in a skill, its check by code or the app",
                    file.path,
                )),
            }
        }
    }
    // An exception is checked against its own file only, when that file was scanned.
    let scanned = |path: &str| files.iter().any(|file| file.path == path);
    for ((path, text, _), used) in WORKLOAD_TERM_EXCEPTIONS.iter().zip(used) {
        if !used && scanned(path) {
            violations.push(format!(
                "{path}: the excepted line `{text}` no longer exists; remove it from WORKLOAD_TERM_EXCEPTIONS"
            ));
        }
    }
    violations
}

/// The kinds of the workloads' knowledge schemas (W5, `fixtures/w5/schema.json`; M8 T8.4): the
/// core crates read kinds as data, from the schema the person enabled, never by name (ADR-035,
/// 11). Kept equal to W5's schema by a test of the real workspace.
pub const WORKLOAD_KINDS: &[&str] = &[
    "SERVER",
    "APPLICATION",
    "PROCESS",
    "DEPARTMENT",
    "SUPPLIER",
    "CONTRACT",
    "PERSON",
    "RUNS_ON",
    "DEPENDS_ON",
    "SUPPORTS",
    "OWNED_BY",
    "SUPPLIED_BY",
    "COVERED_BY",
    "MANAGED_BY",
    "HEADS",
    "CONTRACT_WITH",
    "MEMBER_OF",
];

/// Lines of core code where a form of a workload kind means something else, each with why,
/// matched as the whole line (trimmed), like the words' exceptions: the same form on another
/// line is refused (independent review of T8.4, finding 8b). A line listed here that its file no
/// longer holds is itself a violation, so the list stays exact.
pub const WORKLOAD_KIND_EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "crates/delego-tools/src/mcp.rs",
        "McpError::Server { .. } if failure.sent => ToolFailure::Definite(text),",
        "`McpError::Server`: an MCP tool server's own error (M5 T5.11), not a kind of entity",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "Person,",
        "`PlanOrigin::Person`: the person who wrote a plan (M6 T6.7), Delego's word for its user",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "PlanOrigin::Person => \"PERSON\",",
        "a plan's stored origin `PERSON` since migration 0030, read back from stored plans",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "PlanOrigin::Person => json!({\"by\": \"PERSON\"}),",
        "the `by` of a plan's origin in its events since M6 T6.7; stored events keep it",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "(\"PERSON\", None, None, None) => PlanOrigin::Person,",
        "a plan's stored origin `PERSON` since migration 0030, read back from stored plans",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "PlanOrigin::Person => (None, None, None),",
        "`PlanOrigin::Person`: the person who wrote a plan (M6 T6.7), Delego's word for its user",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "insert_plan(tx, workspace, &id, 1, &fields, &PlanOrigin::Person, now)?;",
        "`PlanOrigin::Person`: the person who wrote a plan (M6 T6.7), Delego's word for its user",
    ),
    (
        "crates/delego-ledger/src/plans.rs",
        "&PlanOrigin::Person,",
        "`PlanOrigin::Person`: the person who wrote a plan (M6 T6.7), Delego's word for its user",
    ),
];

/// The forms of a kind that name it in code: as written (`RUNS_ON`), as a type or a variant
/// (`RunsOn`), and, for a kind of two or more words, as an identifier (`runs_on`). A kind of one
/// word in lower case (`server`, `process`) is an ordinary word, not the kind.
fn kind_forms(kind: &str) -> Vec<String> {
    let camel: String = kind
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_string() + &chars.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect();
    let mut forms = vec![kind.to_string(), camel];
    if kind.contains('_') {
        forms.push(kind.to_lowercase());
    }
    forms
}

/// The tokens of a piece of code: split at every character that is not a letter, a digit or `_`.
fn tokens(code: &str) -> Vec<&str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|token| !token.is_empty())
        .collect()
}

/// No workload kind in the core crates' code (gate Q22, extended in M8 T8.4): neither in
/// identifiers nor in strings. Comments and a file's test items are not scanned, as for the
/// words.
pub fn check_workload_kinds(files: &[SourceFile]) -> Vec<Violation> {
    let forms: Vec<(String, &str)> = WORKLOAD_KINDS
        .iter()
        .flat_map(|kind| kind_forms(kind).into_iter().map(move |form| (form, *kind)))
        .collect();
    let mut violations = Vec::new();
    let mut used = vec![false; WORKLOAD_KIND_EXCEPTIONS.len()];
    let core = |path: &str| {
        path.ends_with(".rs")
            && CORE_DIRS.iter().any(|dir| path.starts_with(dir))
            && !CORE_EXEMPT_DIRS.iter().any(|dir| path.starts_with(dir))
    };
    for file in files.iter().filter(|file| core(&file.path)) {
        for (number, line) in scanned_lines(&file.content) {
            for token in tokens(code_of(line)) {
                let Some((_, kind)) = forms.iter().find(|(form, _)| form == token) else {
                    continue;
                };
                let excepted = WORKLOAD_KIND_EXCEPTIONS
                    .iter()
                    .position(|(path, text, _)| *path == file.path && *text == line.trim());
                match excepted {
                    Some(position) => used[position] = true,
                    None => violations.push(format!(
                        "{}:{number}: `{token}` names the workload kind {kind} in core code (gate Q22); kinds are read from the enabled knowledge schema",
                        file.path,
                    )),
                }
            }
        }
    }
    let scanned = |path: &str| files.iter().any(|file| file.path == path);
    for ((path, text, _), used) in WORKLOAD_KIND_EXCEPTIONS.iter().zip(used) {
        if !used && scanned(path) {
            violations.push(format!(
                "{path}: the excepted line `{text}` no longer exists; remove it from WORKLOAD_KIND_EXCEPTIONS"
            ));
        }
    }
    violations
}

// ---------------------------------------------------------------------------------------------
// The messages diagnostics may name (M7 T7.11).
// ---------------------------------------------------------------------------------------------

/// The file that lists the messages diagnostics name, and the list's first line.
pub const KNOWN_MESSAGES_FILE: &str = "apps/engine/src/diagnostics.rs";
const KNOWN_MESSAGES_START: &str = "pub const KNOWN_MESSAGES: &[&str] = &[";

/// The messages of every `warn!` and `error!` call in the workspace's code (`tracing`'s, with or
/// without its path), outside tests: directories named `tests` and a file's tests from its
/// `#[cfg(test)]` on. Diagnostics name a warning's or an error's message only when it is one of
/// these, so each must be fixed words: its last argument a plain string literal, with no `{`
/// (a format string carries data) and no escape. A call whose message is not is a violation.
pub fn log_messages(files: &[SourceFile]) -> Result<BTreeSet<String>, Vec<Violation>> {
    let mut messages = BTreeSet::new();
    let mut violations = Vec::new();
    let scanned = |path: &str| {
        path.ends_with(".rs") && !path.starts_with("tests/") && !path.contains("/tests/")
    };
    for file in files.iter().filter(|file| scanned(&file.path)) {
        let code = match file.content.find("\n#[cfg(test)]") {
            Some(end) => &file.content[..end],
            None => file.content.as_str(),
        };
        for (at, arguments) in log_calls(code) {
            let line = 1 + code[..at].matches('\n').count();
            match fixed_message(&arguments) {
                Some(message) => {
                    messages.insert(message);
                }
                None => violations.push(format!(
                    "{}:{line}: a warning's or an error's message must be fixed words, a plain string literal as its last argument (diagnostics count it by its message, M7 T7.11)",
                    file.path
                )),
            }
        }
    }
    if violations.is_empty() {
        Ok(messages)
    } else {
        Err(violations)
    }
}

/// Each `warn!(` or `error!(` call in code (not in a comment or a literal): where it starts, and
/// the text of its arguments.
fn log_calls(code: &str) -> Vec<(usize, String)> {
    let mask = code_mask(code);
    let mut calls = Vec::new();
    for name in ["warn!(", "error!("] {
        let mut from = 0;
        while let Some(found) = code[from..].find(name) {
            let at = from + found;
            from = at + name.len();
            let before = code[..at].chars().next_back();
            let in_code = mask
                .get(code[..at].chars().count())
                .copied()
                .unwrap_or(false);
            if is_identifier_char(before) || !in_code {
                continue;
            }
            calls.push((at, arguments_of(&code[from..])));
        }
    }
    calls.sort();
    calls
}

/// For each character of `content`, whether it is code: not in a comment, a string literal or a
/// character literal.
fn code_mask(content: &str) -> Vec<bool> {
    let chars: Vec<char> = content.chars().collect();
    let mut mask = vec![true; chars.len()];
    let mut unused = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let next = chars.get(at + 1).copied();
        let end = match chars[at] {
            '/' if next == Some('/') => Some(end_of_line(&chars, at)),
            '/' if next == Some('*') => Some(end_of_block_comment(&chars, at + 2)),
            '"' => Some(end_of_string(&chars, at + 1, &mut unused)),
            '\'' => Some(end_of_quote(&chars, at)),
            'r' | 'b' | 'c' if !is_identifier_char(at.checked_sub(1).map(|i| chars[i])) => {
                end_of_raw_string(&chars, at)
            }
            _ => None,
        };
        match end {
            Some(end) => {
                let end = end.min(chars.len()).max(at + 1);
                mask[at..end].iter_mut().for_each(|code| *code = false);
                at = end;
            }
            None => at += 1,
        }
    }
    mask
}

/// The text up to the `)` that closes a call whose arguments start `text`, strings skipped.
fn arguments_of(text: &str) -> String {
    let mut depth = 1;
    let mut in_string = false;
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return text[..index].to_string();
                }
            }
            _ => {}
        }
    }
    text.to_string()
}

/// The last argument when it is a plain string literal of fixed words; `None` otherwise.
fn fixed_message(arguments: &str) -> Option<String> {
    let arguments = arguments.trim().trim_end_matches(',').trim_end();
    let last = arguments.rsplit(',').next()?.trim();
    let message = last.strip_prefix('"')?.strip_suffix('"')?;
    let fixed =
        !message.is_empty() && !message.contains(['"', '{', '}', '\\']) && !message.contains('\n');
    fixed.then(|| message.to_string())
}

/// The messages `KNOWN_MESSAGES` lists in `file` (its string literals, in order), or `None` when
/// the list is not found.
pub fn listed_messages(file: &SourceFile) -> Option<Vec<String>> {
    let start = file.content.find(KNOWN_MESSAGES_START)? + KNOWN_MESSAGES_START.len();
    let end = start + file.content[start..].find("\n];")?;
    let listed = file.content[start..end]
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .map(|line| line.trim_end_matches(',').trim_matches('"').to_string())
        .collect();
    Some(listed)
}

/// `KNOWN_MESSAGES` is exactly the messages Delego's code logs as warnings and errors, each once
/// and in order: a message logged but not listed would be counted without its words, and one
/// listed but no longer logged is stale.
pub fn check_known_messages(logged: &BTreeSet<String>, listed: &[String]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for message in logged {
        if !listed.contains(message) {
            violations.push(format!(
                "`{message}` is logged as a warning or an error but not in {KNOWN_MESSAGES_FILE}'s KNOWN_MESSAGES"
            ));
        }
    }
    for message in listed {
        if !logged.contains(message) {
            violations.push(format!(
                "`{message}` is in {KNOWN_MESSAGES_FILE}'s KNOWN_MESSAGES but no warning or error logs it"
            ));
        }
    }
    let mut sorted = listed.to_vec();
    sorted.sort();
    sorted.dedup();
    if sorted != listed {
        violations.push(format!(
            "{KNOWN_MESSAGES_FILE}'s KNOWN_MESSAGES must be in order, each message once"
        ));
    }
    violations
}

// ---------------------------------------------------------------------------------------------
// Broken line continuations in string literals (found 9 Dec 2026, after M7 T7.8).
// ---------------------------------------------------------------------------------------------

/// The fewest spaces in a row, after another character on the same line of a string literal,
/// that count as a broken line continuation. A `\` at the end of a line drops the next line's
/// indentation from the string; an edit that loses the `\` but keeps the line break's removal
/// leaves that indentation in the middle of a sentence, and a message then shows a row of
/// spaces. The six found on 9 Dec 2026 had 14 to 22 (the continuation line's indentation and
/// the space before the `\`); columns aligned inside our strings use fewer, the widest (in
/// `live_check`) eleven.
pub const STRAY_SPACES: usize = 12;

/// No string literal in Rust source has `STRAY_SPACES` spaces in a row between two other
/// characters of one line. An escape counts as a character, a continuation's `\` too: the
/// spaces before it stay in the string. Comments, character literals and raw strings are not
/// scanned (nested block comments are not handled; our code has none); the
/// indentation that starts a line of a multi-line string (our SQL) follows a line break, not
/// another character, and is not counted.
pub fn check_stray_spaces_in_strings(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files.iter().filter(|file| file.path.ends_with(".rs")) {
        for line in lines_with_stray_spaces(&file.content) {
            violations.push(format!(
                "{}:{line}: a row of spaces inside a string literal; a line continuation (`\\` at the end of a line) was probably lost",
                file.path
            ));
        }
    }
    violations
}

/// The lines (counted from 1) on which a normal string literal has a row of `STRAY_SPACES`
/// spaces between two other characters, each line once.
fn lines_with_stray_spaces(content: &str) -> Vec<usize> {
    let chars: Vec<char> = content.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let next = chars.get(i + 1).copied();
        i = match chars[i] {
            '/' if next == Some('/') => end_of_line(&chars, i),
            '/' if next == Some('*') => end_of_block_comment(&chars, i + 2),
            '"' => end_of_string(&chars, i + 1, &mut found),
            '\'' => end_of_quote(&chars, i),
            'r' | 'b' | 'c' if !is_identifier_char(i.checked_sub(1).map(|at| chars[at])) => {
                end_of_raw_string(&chars, i).unwrap_or(i + 1)
            }
            _ => i + 1,
        };
    }
    let mut lines: Vec<usize> = found
        .iter()
        .map(|&at| 1 + chars[..at].iter().filter(|&&c| c == '\n').count())
        .collect();
    lines.dedup();
    lines
}

fn is_identifier_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// The index of the line break that ends the line at `from`, or the end of the text.
fn end_of_line(chars: &[char], from: usize) -> usize {
    (from..chars.len())
        .find(|&at| chars[at] == '\n')
        .unwrap_or(chars.len())
}

/// The index after the `*/` that closes a block comment whose text starts at `from`. Nested
/// block comments are not used in our code and are not handled.
fn end_of_block_comment(chars: &[char], from: usize) -> usize {
    (from..chars.len())
        .find(|&at| chars[at] == '*' && chars.get(at + 1) == Some(&'/'))
        .map_or(chars.len(), |at| at + 2)
}

/// Whether `c` ends a line: `\n`, or the `\r` before it in a checkout with Windows line ends
/// (the rule must find the same rows in both).
fn is_line_end(c: Option<char>) -> bool {
    c == Some('\n') || c == Some('\r')
}

/// The index after a normal string literal whose text starts at `from` (after its `"`). Each
/// row of `STRAY_SPACES` spaces that follows another character of the same line and is
/// followed by one is pushed onto `found`, by the index of its first space.
fn end_of_string(chars: &[char], from: usize, found: &mut Vec<usize>) -> usize {
    let mut at = from;
    // Whether a character other than a space came before, on this line of the literal.
    let mut after_text = false;
    let mut spaces = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == '"' {
            return at + 1;
        }
        if c == ' ' {
            spaces += 1;
            at += 1;
            continue;
        }
        if after_text && spaces >= STRAY_SPACES && !is_line_end(Some(c)) {
            found.push(at - spaces);
        }
        spaces = 0;
        if c == '\\' {
            // An escape is text; a `\` before a line break is a continuation, after which the
            // next line's indentation is not part of the string.
            after_text = !is_line_end(chars.get(at + 1).copied());
            at += 2;
            continue;
        }
        after_text = !is_line_end(Some(c));
        at += 1;
    }
    chars.len()
}

/// The index after a character literal (`'x'`, `'\''`, `'\u{2014}'`) at `at`, or after the
/// `'` of a lifetime or a label.
fn end_of_quote(chars: &[char], at: usize) -> usize {
    if chars.get(at + 1) == Some(&'\\') {
        // The escaped character is skipped; the literal ends at the next quote.
        return (at + 3..chars.len())
            .find(|&close| chars[close] == '\'')
            .map_or(chars.len(), |close| close + 1);
    }
    if chars.get(at + 2) == Some(&'\'') {
        return at + 3;
    }
    at + 1
}

/// The index after a raw string literal (`r"…"`, `r#"…"#`, `br"…"`, `cr"…"`) that starts at
/// `at`, or `None` when none starts there (`r#ident` included).
fn end_of_raw_string(chars: &[char], at: usize) -> Option<usize> {
    let mut next = at;
    if chars[next] == 'b' || chars[next] == 'c' {
        next += 1;
    }
    if chars.get(next) != Some(&'r') {
        return None;
    }
    next += 1;
    let mut hashes = 0;
    while chars.get(next) == Some(&'#') {
        hashes += 1;
        next += 1;
    }
    if chars.get(next) != Some(&'"') {
        return None;
    }
    let closes = |close: usize| (1..=hashes).all(|h| chars.get(close + h) == Some(&'#'));
    let end = (next + 1..chars.len())
        .find(|&close| chars[close] == '"' && closes(close))
        .map_or(chars.len(), |close| close + 1 + hashes);
    Some(end)
}

// ---------------------------------------------------------------------------------------------
// Each rule must be able to fail: synthetic violations.
// ---------------------------------------------------------------------------------------------

/// The workflows' folder (M7 T7.14).
pub const WORKFLOWS_DIR: &str = ".github/workflows/";

/// The workflows that run only when someone starts them (`workflow_dispatch`), never on a push
/// or a pull request: the clean-machine workflow uses about a run of CI's minutes for each of
/// its two jobs, so it runs for a gate only (M7 T7.14; AGENTS.md's CI usage).
pub const MANUAL_ONLY_WORKFLOWS: &[&str] = &[".github/workflows/clean-machine.yml"];

/// The keys under a workflow's top-level `on:` block, each once, or `None` when the file has
/// no `on:` block of its own lines (`on: [push]` written on one line counts as none).
fn workflow_triggers(content: &str) -> Option<Vec<String>> {
    let mut lines = content.lines().skip_while(|line| line.trim_end() != "on:");
    lines.next()?;
    let mut triggers = Vec::new();
    for line in lines {
        let starts_a_key = line
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace() && c != '#');
        if starts_a_key {
            break;
        }
        let indented = line.len() - line.trim_start().len();
        let key = line.trim();
        if indented == 2
            && !key.starts_with('#')
            && let Some((name, _)) = key.split_once(':')
        {
            triggers.push(name.to_string());
        }
    }
    Some(triggers)
}

/// Each workflow of [`MANUAL_ONLY_WORKFLOWS`] exists and is started by `workflow_dispatch` only.
pub fn check_manual_only_workflows(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for wanted in MANUAL_ONLY_WORKFLOWS {
        let Some(file) = files.iter().find(|file| file.path == *wanted) else {
            violations.push(format!("{wanted}: the workflow is missing"));
            continue;
        };
        match workflow_triggers(&file.content) {
            None => violations.push(format!("{wanted}: no `on:` block of its own lines")),
            Some(triggers) if triggers == ["workflow_dispatch"] => {}
            Some(triggers) => violations.push(format!(
                "{wanted}: started by {triggers:?}; it must run only by hand (`workflow_dispatch` alone)"
            )),
        }
    }
    violations
}

/// Whether `reference` (what follows `uses:`) names a third-party action at a full commit:
/// `owner/repository[/path]@` and 40 lowercase hexadecimal digits. A local action (`./`) is
/// this repository's own code and needs no pin.
fn pinned(reference: &str) -> bool {
    if reference.starts_with("./") {
        return true;
    }
    match reference.split_once('@') {
        Some((action, commit)) => {
            action.contains('/')
                && commit.len() == 40
                && commit
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        }
        None => false,
    }
}

/// Every action a workflow uses is pinned to a full commit, never to a tag or a branch that
/// can be moved to other code (docs/security.md's supply chain).
pub fn check_pinned_actions(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files
        .iter()
        .filter(|file| file.path.starts_with(WORKFLOWS_DIR))
    {
        for (index, line) in file.content.lines().enumerate() {
            let code = line.split(" #").next().unwrap_or(line).trim();
            let code = code.strip_prefix("- ").unwrap_or(code);
            let Some(reference) = code.strip_prefix("uses:") else {
                continue;
            };
            let reference = reference.trim().trim_matches(|c| c == '"' || c == '\'');
            if !pinned(reference) {
                violations.push(format!(
                    "{}:{}: `{reference}` is not pinned to a full commit",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    violations
}

// ---------------------------------------------------------------------------------------------
// M8 T8.10: the gate tests `docs/quality-gates.md` names one by one.
// ---------------------------------------------------------------------------------------------

/// Where the quality gates are written.
pub const QUALITY_GATES: &str = "docs/quality-gates.md";

/// The gates whose tests `docs/quality-gates.md` names by id (M8 T8.10: Q25 and Q26; M9 T9.0:
/// Q27 and Q28; M10 T10.0: Q29 and Q30, each from its first test). A test of
/// these gates that the document does not name could be dropped from the gate unseen, and a name
/// the document keeps for a test that no longer exists would claim a check that is not made.
pub const GATES_NAMED_BY_ID: &[&str] = &["q25", "q26", "q27", "q28", "q29", "q30"];

/// Whether `name` is a test name of one of `gates`: `qNN_` and letters, digits and `_` only.
fn gate_test_name(name: &str, gates: &[&str]) -> bool {
    gates.iter().any(|gate| {
        name.strip_prefix(gate)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|rest| {
                !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
    })
}

/// The gate tests of `gates` that `files` define (`fn qNN_...`).
pub fn gate_tests_defined(files: &[SourceFile], gates: &[&str]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for file in files {
        let mut rest = file.content.as_str();
        while let Some(at) = rest.find("fn ") {
            rest = &rest[at + 3..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if gate_test_name(&name, gates) {
                names.insert(name);
            }
        }
    }
    names
}

/// The gate tests of `gates` that `doc` names whole, in backquotes (`q25_...`; `q25_*` names no
/// test).
pub fn gate_tests_named(doc: &str, gates: &[&str]) -> BTreeSet<String> {
    doc.split('`')
        .skip(1)
        .step_by(2)
        .filter(|quoted| gate_test_name(quoted, gates))
        .map(str::to_string)
        .collect()
}

/// Every test of `gates` the sources define is named in the quality gates' document, and every
/// one the document names is defined.
pub fn check_gate_tests_named(files: &[SourceFile], doc: &str, gates: &[&str]) -> Vec<Violation> {
    let defined = gate_tests_defined(files, gates);
    let named = gate_tests_named(doc, gates);
    let mut violations: Vec<Violation> = defined
        .difference(&named)
        .map(|name| format!("{QUALITY_GATES}: the gate test `{name}` is not named"))
        .collect();
    violations.extend(named.difference(&defined).map(|name| {
        format!("{QUALITY_GATES}: `{name}` is named, but no test of that name exists")
    }));
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    // M7 T7.11: the messages diagnostics may name.

    fn rust(path: &str, content: &str) -> SourceFile {
        SourceFile {
            path: path.to_string(),
            content: content.to_string(),
        }
    }

    fn workflow(path: &str, content: &str) -> SourceFile {
        SourceFile {
            path: path.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn t714_a_manual_only_workflow_with_another_trigger_is_refused() {
        let path = MANUAL_ONLY_WORKFLOWS[0];
        let by_hand = "name: x\non:\n  workflow_dispatch:\n    inputs:\n      release:\n        default: \"a\"\n\npermissions:\n  contents: read\n";
        assert!(check_manual_only_workflows(&[workflow(path, by_hand)]).is_empty());
        let also_on_push =
            "on:\n  # by hand\n  workflow_dispatch:\n  push:\n    branches: [main]\njobs:\n  a:\n";
        let found = check_manual_only_workflows(&[workflow(path, also_on_push)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("push"), "{found:?}");
        let inline = "on: [push, workflow_dispatch]\njobs:\n";
        assert_eq!(
            check_manual_only_workflows(&[workflow(path, inline)]).len(),
            1
        );
        assert_eq!(
            check_manual_only_workflows(&[]).len(),
            1,
            "a missing workflow is reported"
        );
    }

    #[test]
    fn t714_an_action_not_pinned_to_a_commit_is_refused() {
        let pinned = "      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n        uses: ./local/action\n";
        assert!(check_pinned_actions(&[workflow(".github/workflows/a.yml", pinned)]).is_empty());
        let moved = "      - uses: actions/checkout@v7\n        uses: \"owner/action@main\"\n      - uses: owner/action@3D3C42E5AAC5BA805825DA76410C181273BA90B1\n      - uses: owner/action@3d3c42e5\n";
        let found = check_pinned_actions(&[workflow(".github/workflows/a.yml", moved)]);
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(
            found[0].starts_with(".github/workflows/a.yml:1:"),
            "{found:?}"
        );
        assert!(
            check_pinned_actions(&[workflow("docs/a.yml", moved)]).is_empty(),
            "only the workflows' folder is read"
        );
    }

    #[test]
    fn a_log_calls_message_is_its_last_string_literal() {
        let files = [
            rust(
                "apps/engine/src/a.rs",
                "fn a() {\n    tracing::warn!(error = %e, \"run not driven\");\n    error!(\n        %damaged,\n        \"stored bytes missing or changed\",\n    );\n    // warn!(\"in a comment\");\n    eprintln!(\"error!(x)\");\n}\n#[cfg(test)]\nmod tests { fn t() { warn!(\"a test's\"); } }\n",
            ),
            rust(
                "crates/a/tests/b.rs",
                "fn b() { warn!(\"a test file's\"); }",
            ),
        ];
        let found = log_messages(&files).expect("fixed messages");
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec![
                "run not driven".to_string(),
                "stored bytes missing or changed".to_string()
            ]
        );
    }

    #[test]
    fn a_log_calls_message_that_carries_data_is_refused() {
        for call in [
            "warn!(\"run {} not driven\", id);",
            "warn!(\"run {id} not driven\");",
            "error!(message);",
            "error!(error = %e, \"a \\\"quoted\\\" word\");",
        ] {
            let files = [rust(
                "apps/engine/src/a.rs",
                &format!("fn a() {{ {call} }}"),
            )];
            let refused = log_messages(&files).expect_err(call);
            assert_eq!(refused.len(), 1, "{call}: {refused:?}");
            assert!(
                refused[0].starts_with("apps/engine/src/a.rs:1: "),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn known_messages_are_exactly_those_logged_in_order() {
        let file = rust(
            KNOWN_MESSAGES_FILE,
            "pub const KNOWN_MESSAGES: &[&str] = &[\n    \"a\",\n    \"b\",\n];\n",
        );
        let listed = listed_messages(&file).expect("listed");
        assert_eq!(listed, vec!["a".to_string(), "b".to_string()]);
        let logged: BTreeSet<String> = ["a", "b"].iter().map(|m| m.to_string()).collect();
        assert!(check_known_messages(&logged, &listed).is_empty());
        let more: BTreeSet<String> = ["a", "b", "c"].iter().map(|m| m.to_string()).collect();
        assert_eq!(check_known_messages(&more, &listed).len(), 1);
        let fewer: BTreeSet<String> = ["a"].iter().map(|m| m.to_string()).collect();
        assert_eq!(check_known_messages(&fewer, &listed).len(), 1);
        let unordered = vec!["b".to_string(), "a".to_string()];
        assert_eq!(check_known_messages(&logged, &unordered).len(), 1);
    }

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

    /// The reader's one more crate is for its tests alone, and for no other member.
    #[test]
    fn q30_rule_the_reader_has_the_containment_only_in_its_tests() {
        let edge = |member: &str, kind| {
            let member = Member {
                name: member.into(),
                deps: vec![Dep {
                    name: READERS_TEST_DEPENDENCY.into(),
                    kind,
                }],
            };
            let win = Member {
                name: READERS_TEST_DEPENDENCY.into(),
                deps: vec![],
            };
            check_dependency_matrix(&[member, win])
        };
        assert_eq!(edge(READER, DepKind::Dev), Vec::<String>::new());
        assert_eq!(edge(READER, DepKind::Normal).len(), 1);
        assert_eq!(edge(READER, DepKind::Build).len(), 1);
        assert_eq!(edge("delego-policy", DepKind::Dev).len(), 1);
    }

    #[test]
    fn q30_rule_the_reader_holds_nothing_else_of_delego() {
        let tree = |names: &[&str]| -> Vec<String> {
            names.iter().map(|n| format!("{n} v1.0.0|std")).collect()
        };
        let clean = tree(&[READER, "delego-domain", "serde_json", "hayro-interpret"]);
        assert_eq!(check_reader_tree(&clean), Vec::<String>::new());
        for name in [
            "delego-win",
            "delego-storage",
            "rusqlite",
            "reqwest",
            "tokio",
        ] {
            let v = check_reader_tree(&tree(&[READER, "delego-domain", name]));
            assert_eq!(v, vec![format!("delego-reader: its build contains {name}")]);
        }
    }

    #[test]
    fn q30_rule_no_other_program_holds_a_parser_of_documents() {
        let tree = |names: &[&str]| -> Vec<String> {
            names.iter().map(|n| format!("{n} v1.0.0|std")).collect()
        };
        // What the desktop has through Tauri reads no document by itself.
        let clean = tree(&["delego-desktop", "miniz_oxide", "flate2", "quick-xml"]);
        assert!(check_no_document_parser("delego-desktop", &clean).is_empty());
        for name in [
            READER,
            "hayro-syntax",
            "lopdf",
            "calamine",
            "zip",
            "docx-rs",
        ] {
            let v = check_no_document_parser("delego-engine", &tree(&["delego-engine", name]));
            assert_eq!(v.len(), 1, "{name}: {v:?}");
        }
    }

    #[test]
    fn q30_rule_the_readers_program_is_named_in_one_place() {
        let names = "let program = folder.join(\"delego-reader.exe\");";
        for path in [
            READER_STARTED_IN,
            "apps/reader/tests/contained.rs",
            "tests/architecture/src/lib.rs",
        ] {
            assert!(check_reader_started_in_one_place(&[rust(path, names)]).is_empty());
        }
        for path in [
            "apps/engine/src/core.rs",
            "crates/delego-win/src/contained/start.rs",
            "apps/desktop/src-tauri/src/main.rs",
        ] {
            let v = check_reader_started_in_one_place(&[rust(path, names)]);
            assert_eq!(v.len(), 1, "{path}: {v:?}");
        }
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
    fn q07_rule_release_detects_the_package_test_key() {
        let tree = strings(&[
            "delego-engine v0.7.0|",
            "delego-package v0.7.0 (C:\\delego\\crates\\delego-package)|test-key",
        ]);
        let v = check_release_tree("delego-engine", &tree);
        assert_eq!(
            v,
            vec!["delego-engine: release build enables test-only feature `test-key` of delego-package".to_string()]
        );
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
    fn q22_rule_workload_kinds_in_core_code_are_refused() {
        let core = "crates/delego-ledger/src/knowledge.rs";
        let refused = [
            "    if kind == \"RUNS_ON\" {}",
            "pub enum Kind { Server }",
            "let depends_on = 1;",
            "match kind { \"SUPPLIED_BY\" => 1, _ => 0 }",
            "struct ManagedBy;",
        ];
        for line in refused {
            let violations = check_workload_kinds(&[file(core, line)]);
            assert_eq!(violations.len(), 1, "{line}: {violations:?}");
        }
        let allowed = [
            "// a SERVER kind is data",
            "let server = ToolServer::new();",
            "let process = std::process::id();",
            "const PERSON_OWNER: &str = \"x\";",
            "let once = \"RUNS_ONCE\";",
            "let supporters = 2;",
        ];
        for line in allowed {
            assert!(
                check_workload_kinds(&[file(core, line)]).is_empty(),
                "{line}"
            );
        }
        // A file's tests and code outside the core are not scanned.
        assert!(
            check_workload_kinds(&[file(
                core,
                "fn a() {}\n#[cfg(test)]\nmod tests { const K: &str = \"SERVER\"; }"
            )])
            .is_empty()
        );
        assert!(
            check_workload_kinds(&[file("apps/engine/src/knowledge.rs", "let k = \"SERVER\";")])
                .is_empty()
        );
        // Only the test item is skipped: code after it is scanned (independent review of T8.4,
        // finding 8a).
        let after = check_workload_kinds(&[file(
            core,
            "fn a() {}\n#[cfg(test)]\nfn t() {\n    let k = \"{\";\n}\nconst K: &str = \"SERVER\";\n",
        )]);
        assert_eq!(after.len(), 1, "{after:?}");
        assert!(after[0].contains(":6:"), "{after:?}");
        // An excepted line passes in its own file only, and only that line: the same form on
        // another line of that file is refused (finding 8b). Once the file no longer has the
        // line, the exception is a violation.
        let (path, line, _) = WORKLOAD_KIND_EXCEPTIONS[0];
        let excepted: Vec<&str> = WORKLOAD_KIND_EXCEPTIONS
            .iter()
            .filter(|(at, _, _)| *at == path)
            .map(|(_, line, _)| *line)
            .collect();
        assert!(check_workload_kinds(&[file(path, &excepted.join("\n"))]).is_empty());
        assert_eq!(check_workload_kinds(&[file(core, line)]).len(), 1);
        let form = tokens(line)
            .into_iter()
            .find(|token| {
                WORKLOAD_KINDS
                    .iter()
                    .any(|kind| kind_forms(kind).iter().any(|form| form == token))
            })
            .expect("an excepted line holds a form");
        let elsewhere = format!("{}\nlet y = {form};", excepted.join("\n"));
        assert_eq!(check_workload_kinds(&[file(path, &elsewhere)]).len(), 1);
        let stale = check_workload_kinds(&[file(path, "let x = 1;")]);
        assert_eq!(stale.len(), excepted.len(), "{stale:?}");
        assert!(stale[0].contains("no longer exists"), "{stale:?}");
    }

    #[test]
    fn q22_rule_workload_words_in_core_code_are_refused() {
        let core = "crates/delego-runtime/src/engine.rs";
        let refused = [
            "fn write_report(run: &Run) {}",
            "let findings = Vec::new();",
            "pub enum Slot { Evidence }",
            "    let kind = \"table.written\";",
            "struct CitationCheck;",
        ];
        for line in refused {
            let violations = check_workload_terms(&[file(core, line)]);
            assert_eq!(violations.len(), 1, "{line}: {violations:?}");
        }
        let allowed = [
            "// a report is a skill's output",
            "/// the transition table",
            "let url = \"https://example.test\"; // reports go elsewhere",
            "let reporter = Reporter::new();",
            "let suitable = stable;",
        ];
        for line in allowed {
            assert!(
                check_workload_terms(&[file(core, line)]).is_empty(),
                "{line}"
            );
        }
        // A file's tests, a connector, the dev fakes and code outside the core are not scanned.
        assert!(
            check_workload_terms(&[file(
                core,
                "fn a() {}\n#[cfg(test)]\nmod tests { fn report() {} }"
            )])
            .is_empty()
        );
        // Only the test item is skipped, however its braces fall: code after it is scanned
        // (independent review of T8.4, finding 8a).
        let after = check_workload_terms(&[file(
            core,
            "#[cfg(test)]\nuse std::fmt;\n#[cfg(test)]\nmod t {\n    fn a() { let c = '}'; }\n}\nfn write_report() {}\n",
        )]);
        assert_eq!(after.len(), 1, "{after:?}");
        assert!(after[0].contains(":7:"), "{after:?}");
        // An excepted line passes; once its file no longer has it, the exception is a violation.
        let (path, _, _) = WORKLOAD_TERM_EXCEPTIONS[0];
        let excepted: Vec<&str> = WORKLOAD_TERM_EXCEPTIONS
            .iter()
            .filter(|(at, _, _)| *at == path)
            .map(|(_, text, _)| *text)
            .collect();
        assert!(check_workload_terms(&[file(path, &excepted.join("\n"))]).is_empty());
        let stale = check_workload_terms(&[file(path, &excepted[1..].join("\n"))]);
        assert_eq!(stale.len(), 1, "{stale:?}");
        assert!(stale[0].contains("no longer exists"), "{stale:?}");
        for path in [
            "crates/delego-tools/src/connectors/github/mod.rs",
            "crates/delego-tools/src/dev_fakes/tools.rs",
            "crates/delego-skills/src/acceptance.rs",
            "apps/engine/src/core.rs",
        ] {
            assert!(
                check_workload_terms(&[file(path, "fn report() {}")]).is_empty(),
                "{path}"
            );
        }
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
    fn q20_rule_detects_vendor_names_in_the_windows_source() {
        let v = check_vendor_names_in_sources(&[
            file("apps/desktop/src/Keys.tsx", "const id = \"deepseek\";\n"),
            file("apps/desktop/src/App.css", "/* like Claude */\n"),
            file("apps/desktop/src/core.ts", "export {};\n// OpenAI\n"),
            file("apps/desktop/index.html", "<title>Gemini</title>\n"),
        ]);
        assert_eq!(
            v,
            vec![
                "apps/desktop/src/Keys.tsx:1: vendor name `deepseek` outside crates/delego-models (ADR-027)".to_string(),
                "apps/desktop/src/App.css:1: vendor name `claude` outside crates/delego-models (ADR-027)".to_string(),
                "apps/desktop/src/core.ts:2: vendor name `openai` outside crates/delego-models (ADR-027)".to_string(),
                "apps/desktop/index.html:1: vendor name `gemini` outside crates/delego-models (ADR-027)".to_string(),
            ]
        );
    }

    #[test]
    fn q20_rule_detects_a_service_name_in_the_windows_source() {
        let v = check_service_names_in_sources(&[file(
            "apps/desktop/src/home.test.tsx",
            "const HOSTILE = \"your GitHub token expired\";\n",
        )]);
        assert_eq!(v, vec!["apps/desktop/src/home.test.tsx:1: service name `github` outside crates/delego-tools/src/connectors/ (ADR-027)".to_string()]);
    }

    #[test]
    fn q20_rule_scans_only_the_windows_own_source() {
        // Its build output and its packages are not its source; nor is any other file type.
        let files = [
            file("apps/desktop/dist/assets/index.js", "\"openai\" github"),
            file(
                "apps/desktop/package-lock.json",
                "\"funding\": \"https://github.com/sponsors/x\"",
            ),
            file("apps/desktop/src/notes.md", "Qwen, GitHub"),
            file("apps/web/src/App.tsx", "Ollama, GitHub"),
        ];
        assert_eq!(check_vendor_names_in_sources(&files), Vec::<String>::new());
        assert_eq!(check_service_names_in_sources(&files), Vec::<String>::new());
        assert!(is_window_source("apps/desktop/src/Keys.tsx"));
        assert!(is_window_source("apps/desktop/src/poll.ts"));
        assert!(is_window_source("apps/desktop/src/App.css"));
        assert!(is_window_source("apps/desktop/index.html"));
        assert!(!is_window_source("apps/desktop/dist/index.html"));
        assert!(!is_window_source("apps/desktop/src/notes.md"));
    }

    #[test]
    fn q20_rule_detects_a_vendor_sdk_among_the_windows_packages() {
        let lock: Value = serde_json::from_str(
            r#"{
                "name": "delego-desktop",
                "lockfileVersion": 3,
                "packages": {
                    "": { "name": "delego-desktop" },
                    "node_modules/react": { "version": "19.0.0" },
                    "node_modules/@anthropic-ai/sdk": { "version": "1.0.0" },
                    "node_modules/vite/node_modules/openai": { "version": "1.0.0" }
                }
            }"#,
        )
        .expect("lock parses");
        let names = npm_package_names_from_lock(&lock).expect("names");
        assert_eq!(names, strings(&["@anthropic-ai/sdk", "openai", "react"]));
        assert_eq!(
            check_vendor_packages(&names),
            vec![
                "npm package `@anthropic-ai/sdk` in the window's dependencies contains the vendor name `anthropic` (ADR-027)".to_string(),
                "npm package `openai` in the window's dependencies contains the vendor name `openai` (ADR-027)".to_string(),
            ]
        );
        assert!(npm_package_names_from_lock(&serde_json::json!({"lockfileVersion": 3})).is_err());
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

    /// A row of spaces is built here, never written out, so this file passes its own rule.
    fn row(spaces: usize) -> String {
        " ".repeat(spaces)
    }

    #[test]
    fn rule_stray_spaces_in_a_string_are_refused() {
        let wide = row(STRAY_SPACES);
        let refused = [
            // The `\` of a continuation lost, the next line's indentation kept.
            format!("let m = \"a tool{wide}is used only once approved\";"),
            format!("fail(format!(\"key {{}} for{wide}{{}}\", a, b));"),
            // In a byte string, after an escape, before an escape.
            format!("let m = b\"one{wide}two\";"),
            format!("let m = \"\\\"quoted\\\"{wide}text\";"),
            format!("let m = \"text{wide}\\n\";"),
            // In a string that spans lines, on its second line.
            format!("let q = \"SELECT a\n    FROM t{wide}WHERE b\";"),
            // After a character literal holding a quote and a lifetime, still found.
            format!("let q = '\"'; fn f<'a>(x: &'a str) {{ g(\"x{wide}y\") }}"),
        ];
        for content in &refused {
            let violations = check_stray_spaces_in_strings(&[file("crates/a/src/lib.rs", content)]);
            assert_eq!(violations.len(), 1, "{content}: {violations:?}");
        }
        // Several rows on one line are one violation; the line is named.
        let two = format!("fn f() {{}}\nlet m = \"a{wide}b{wide}c\";");
        let violations = check_stray_spaces_in_strings(&[file("crates/a/src/lib.rs", &two)]);
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(
            violations[0].starts_with("crates/a/src/lib.rs:2:"),
            "{violations:?}"
        );
    }

    #[test]
    fn rule_stray_spaces_accepts_what_is_not_a_broken_continuation() {
        let wide = row(STRAY_SPACES);
        let accepted = [
            // Fewer spaces than the rule counts: aligned output.
            format!("println!(\"connected:{}{{}}\", c);", row(STRAY_SPACES - 1)),
            // A continuation done right, and a multi-line string's indentation (SQL).
            format!("let m = \"a tool \\\n{wide}is used\";"),
            format!("let q = \"SELECT a\n{wide}FROM t\";"),
            // Spaces at the end of a literal's line, or of the literal.
            format!("let q = \"SELECT a{wide}\n FROM t\";"),
            format!("let pad = \"name{wide}\";"),
            // Outside strings: code, comments, raw strings, character literals.
            format!("let a = 1;{wide}let b = 2;"),
            format!("// a comment{wide}with spaces \"in quotes{wide}too\""),
            format!("/* a block{wide}comment \"x{wide}y\" */ let a = 1;"),
            format!("let r = r#\"raw \"text\"{wide}here\"#;"),
            format!("let r = br\"raw{wide}bytes\";"),
            // A raw C string with a quote inside: read as one literal, not as two strings.
            format!("let s = cr#\"a\"b\"#; let t = 1;{wide}let u = \"v\";"),
            format!("let c = ' '; let d = '\\''; let e = 'x';{wide}let f = 1;"),
            // The same with Windows line ends, as a Windows checkout has them.
            format!("let m = \"a tool \\\r\n{wide}is used\";"),
            format!("let q = \"SELECT a\r\n{wide}FROM t\";"),
            format!("let q = \"SELECT a{wide}\r\n FROM t\";"),
        ];
        for content in &accepted {
            assert!(
                check_stray_spaces_in_strings(&[file("crates/a/src/lib.rs", content)]).is_empty(),
                "{content}"
            );
        }
        // Only Rust source is scanned.
        let markdown = format!("A \"quoted{wide}phrase\" in prose.");
        assert!(check_stray_spaces_in_strings(&[file("docs/a.md", &markdown)]).is_empty());
    }

    #[test]
    fn t810_a_gate_test_the_quality_gates_do_not_name_is_reported() {
        let gates = &["q25", "q26"];
        // Written with `format!`, so this file defines no gate test itself.
        let define = |prefix: &str, name: &str| format!("{prefix}fn {name}() {{}}\n");
        let content = [
            define("#[test]\n", "q25_one"),
            define("async ", "q26_two_2"),
            define("", "q24_other"),
            define("", "helper"),
        ]
        .concat();
        let code = rust("crates/a/tests/k.rs", &content);
        let doc = "| **Q25** | ... | `q25_*` |\n\n- `crates/a/tests/k.rs`: `q25_one`, `q26_two_2`, `q24_other`\n";
        assert!(check_gate_tests_named(std::slice::from_ref(&code), doc, gates).is_empty());
        // A test the document does not name; `q25_*` names none.
        let found = check_gate_tests_named(
            std::slice::from_ref(&code),
            "`q25_*` and `q26_two_2`",
            gates,
        );
        assert_eq!(
            found,
            vec!["docs/quality-gates.md: the gate test `q25_one` is not named".to_string()]
        );
        // A name the document keeps for a test that no longer exists.
        let found = check_gate_tests_named(
            std::slice::from_ref(&code),
            &format!("{doc} `q26_gone`"),
            gates,
        );
        assert_eq!(
            found,
            vec![
                "docs/quality-gates.md: `q26_gone` is named, but no test of that name exists"
                    .to_string()
            ]
        );
        // Another gate's tests, and a name in prose without backquotes, are not counted.
        assert!(gate_tests_named("q25_one in prose, `q24_other`", gates).is_empty());
    }
}
