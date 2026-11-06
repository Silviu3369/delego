//! Validating a package: `SKILL.md` by the Agent Skills specification, `delego.yaml` by
//! Delego's manifest schema (architecture.md §12; sources.md, Agent Skills).
//!
//! Every problem is reported, not only the first. The manifest schema is closed: a field it
//! does not name is refused, and a requirement must be a model capability by name, so a
//! manifest can never require a provider or a model (ADR-027, gate Q20).

use crate::package::Package;
use crate::yaml::{self, Node};
use delego_domain::ModelCapability;
use serde_json::Value;
use std::collections::BTreeMap;

/// The manifest versions this build understands.
pub const MANIFEST_VERSION: &str = "1";
const MAX_NAME_CHARS: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 1024;
const MAX_COMPATIBILITY_CHARS: usize = 500;
/// Fields that would tie a skill to a vendor: refused with the reason (ADR-027).
const VENDOR_FIELDS: &[&str] = &[
    "provider",
    "providers",
    "model",
    "models",
    "model_id",
    "vendor",
    "endpoint",
    "base_url",
];

/// Limits a skill asks for; the run's own budgets still apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillLimits {
    pub model_calls: Option<u32>,
    pub tool_calls: Option<u32>,
    pub total_tokens: Option<u64>,
    pub max_output_tokens: Option<u32>,
}

/// A package that passed validation.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    /// `<namespace>/<name>`.
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub license: Option<String>,
    pub compatibility: Option<String>,
    pub metadata: BTreeMap<String, String>,
    /// The experimental Agent Skills field, recorded as written and never a grant.
    pub allowed_tools: Option<String>,
    /// Tool ids the skill requests; the run's envelope and policy still decide.
    pub tools: Vec<String>,
    pub requires: Vec<ModelCapability>,
    pub input_schema: Option<Value>,
    pub output_schema: Option<Value>,
    pub limits: SkillLimits,
    /// The path of the eval cases inside the package.
    pub evals: Option<String>,
    /// The body of `SKILL.md`: the procedure.
    pub procedure: String,
    pub digest: [u8; 32],
}

/// The Agent Skills name rule: 1–64 of `a-z`, `0-9` and `-`, no hyphen at either end and no
/// two in a row.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// A tool id: dot-separated parts of `a-z`, `0-9` and `_`.
fn valid_tool_id(id: &str) -> bool {
    id.len() <= 128
        && id.split('.').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
}

/// `MAJOR.MINOR.PATCH`, decimal, no leading zeros.
fn valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 9
                && part.chars().all(|c| c.is_ascii_digit())
                && (part == &"0" || !part.starts_with('0'))
        })
}

/// Splits `SKILL.md` into its frontmatter and its body.
fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            let body = &rest[offset + line.len()..];
            return Some((&rest[..offset], body));
        }
        offset += line.len();
    }
    None
}

struct Problems(Vec<String>);

impl Problems {
    fn add(&mut self, problem: impl Into<String>) {
        self.0.push(problem.into());
    }
}

/// A text field of `node`, recording a problem if it is there but not text.
fn text_field(node: &Node, key: &str, file: &str, problems: &mut Problems) -> Option<String> {
    match node.get(key) {
        None => None,
        Some(Node::Text(text)) => Some(text.clone()),
        Some(_) => {
            problems.add(format!("{file}: `{key}` must be text"));
            None
        }
    }
}

fn check_fields(node: &Node, allowed: &[&str], file: &str, problems: &mut Problems) {
    let Node::Map(entries) = node else {
        return;
    };
    for (key, _) in entries {
        if VENDOR_FIELDS.contains(&key.as_str()) {
            problems.add(format!(
                "{file}: `{key}` is not allowed: a skill requires model capabilities, never a provider or a model (ADR-027)"
            ));
        } else if !allowed.contains(&key.as_str()) {
            problems.add(format!("{file}: unknown field `{key}`"));
        }
    }
}

/// Validates a package; on failure, every problem found.
pub fn validate(package: &Package) -> Result<Skill, Vec<String>> {
    let mut problems = Problems(Vec::new());
    let front = frontmatter(package, &mut problems);
    let manifest = manifest(package, &mut problems);
    let (Some(front), Some(manifest)) = (front, manifest) else {
        return Err(problems.0);
    };
    if let Some(name_part) = manifest.id.split('/').nth(1)
        && name_part != front.name
    {
        problems.add(format!(
            "delego.yaml: id `{}` must end with the skill's name `{}`",
            manifest.id, front.name
        ));
    }
    if !problems.0.is_empty() {
        return Err(problems.0);
    }
    Ok(Skill {
        id: manifest.id,
        name: front.name,
        description: front.description,
        version: manifest.version,
        license: front.license,
        compatibility: front.compatibility,
        metadata: front.metadata,
        allowed_tools: front.allowed_tools,
        tools: manifest.tools,
        requires: manifest.requires,
        input_schema: manifest.input_schema,
        output_schema: manifest.output_schema,
        limits: manifest.limits,
        evals: manifest.evals,
        procedure: front.procedure,
        digest: package.digest(),
    })
}

struct Front {
    name: String,
    description: String,
    license: Option<String>,
    compatibility: Option<String>,
    metadata: BTreeMap<String, String>,
    allowed_tools: Option<String>,
    procedure: String,
}

fn frontmatter(package: &Package, problems: &mut Problems) -> Option<Front> {
    const FILE: &str = "SKILL.md";
    let Some(file) = package.file(FILE) else {
        problems.add("SKILL.md is missing");
        return None;
    };
    let Ok(text) = std::str::from_utf8(&file.bytes) else {
        problems.add("SKILL.md is not UTF-8 text");
        return None;
    };
    let Some((front, body)) = split_frontmatter(text) else {
        problems.add("SKILL.md must start with frontmatter between `---` lines");
        return None;
    };
    let node = match yaml::parse(front) {
        Ok(node) => node,
        Err(error) => {
            problems.add(format!("SKILL.md frontmatter: {error}"));
            return None;
        }
    };
    check_fields(
        &node,
        &[
            "name",
            "description",
            "license",
            "compatibility",
            "metadata",
            "allowed-tools",
        ],
        FILE,
        problems,
    );
    let name = text_field(&node, "name", FILE, problems).unwrap_or_default();
    if !valid_name(&name) {
        problems.add(format!(
            "SKILL.md: name `{name}` must be 1-64 of a-z, 0-9 and single hyphens, not at either end"
        ));
    } else if name != package.folder_name {
        problems.add(format!(
            "SKILL.md: name `{name}` must match the folder name `{}`",
            package.folder_name
        ));
    }
    let description = text_field(&node, "description", FILE, problems).unwrap_or_default();
    let length = description.chars().count();
    if length == 0 || length > MAX_DESCRIPTION_CHARS {
        problems.add(format!(
            "SKILL.md: description must be 1-{MAX_DESCRIPTION_CHARS} characters"
        ));
    }
    let compatibility = text_field(&node, "compatibility", FILE, problems);
    if let Some(text) = &compatibility {
        let length = text.chars().count();
        if length == 0 || length > MAX_COMPATIBILITY_CHARS {
            problems.add(format!(
                "SKILL.md: compatibility must be 1-{MAX_COMPATIBILITY_CHARS} characters"
            ));
        }
    }
    let mut metadata = BTreeMap::new();
    match node.get("metadata") {
        None => {}
        Some(Node::Map(entries)) => {
            for (key, value) in entries {
                match value {
                    Node::Text(text) => {
                        metadata.insert(key.clone(), text.clone());
                    }
                    _ => problems.add(format!("SKILL.md: metadata `{key}` must be text")),
                }
            }
        }
        Some(_) => problems.add("SKILL.md: metadata must map names to text"),
    }
    Some(Front {
        name,
        description,
        license: text_field(&node, "license", FILE, problems),
        compatibility,
        metadata,
        allowed_tools: text_field(&node, "allowed-tools", FILE, problems),
        procedure: body.trim_start_matches(['\r', '\n']).to_string(),
    })
}

struct Manifest {
    id: String,
    version: String,
    tools: Vec<String>,
    requires: Vec<ModelCapability>,
    input_schema: Option<Value>,
    output_schema: Option<Value>,
    limits: SkillLimits,
    evals: Option<String>,
}

fn text_list(node: &Node, key: &str, problems: &mut Problems) -> Vec<String> {
    match node.get(key) {
        None => Vec::new(),
        Some(Node::List(items)) => items
            .iter()
            .filter_map(|item| item.as_text().map(str::to_string))
            .collect(),
        Some(_) => {
            problems.add(format!("delego.yaml: `{key}` must be a list"));
            Vec::new()
        }
    }
}

/// A JSON file of the package, by the path the manifest gives.
fn json_file(package: &Package, path: &str, what: &str, problems: &mut Problems) -> Option<Value> {
    let Some(file) = package.file(path) else {
        problems.add(format!(
            "delego.yaml: {what} `{path}` is not in the package"
        ));
        return None;
    };
    match serde_json::from_slice::<Value>(&file.bytes) {
        Ok(value) if value.is_object() => Some(value),
        Ok(_) => {
            problems.add(format!("{path}: must be a JSON object"));
            None
        }
        Err(error) => {
            problems.add(format!("{path}: not JSON: {error}"));
            None
        }
    }
}

fn manifest(package: &Package, problems: &mut Problems) -> Option<Manifest> {
    const FILE: &str = "delego.yaml";
    let Some(file) = package.file(FILE) else {
        problems.add(
            "delego.yaml is missing: Delego needs the manifest to know what the skill may use",
        );
        return None;
    };
    let Ok(text) = std::str::from_utf8(&file.bytes) else {
        problems.add("delego.yaml is not UTF-8 text");
        return None;
    };
    let node = match yaml::parse(text) {
        Ok(node) => node,
        Err(error) => {
            problems.add(format!("delego.yaml: {error}"));
            return None;
        }
    };
    check_fields(
        &node,
        &[
            "manifest", "id", "version", "tools", "requires", "schemas", "limits", "evals",
        ],
        FILE,
        problems,
    );
    match text_field(&node, "manifest", FILE, problems) {
        Some(version) if version == MANIFEST_VERSION => {}
        Some(version) => problems.add(format!(
            "delego.yaml: manifest version `{version}` is not supported (this build reads {MANIFEST_VERSION})"
        )),
        None => problems.add("delego.yaml: `manifest` is required"),
    }
    let id = text_field(&node, "id", FILE, problems).unwrap_or_default();
    let parts: Vec<&str> = id.split('/').collect();
    if parts.len() != 2 || !parts.iter().all(|part| valid_name(part)) {
        problems.add(format!(
            "delego.yaml: id `{id}` must be `<namespace>/<name>`, each 1-64 of a-z, 0-9 and single hyphens"
        ));
    }
    let version = text_field(&node, "version", FILE, problems).unwrap_or_default();
    if !valid_version(&version) {
        problems.add(format!(
            "delego.yaml: version `{version}` must be MAJOR.MINOR.PATCH"
        ));
    }
    let tools = text_list(&node, "tools", problems);
    for tool in &tools {
        if !valid_tool_id(tool) {
            problems.add(format!("delego.yaml: tool id `{tool}` is not valid"));
        }
    }
    let mut requires = Vec::new();
    for name in text_list(&node, "requires", problems) {
        match ModelCapability::parse(&name) {
            Some(capability) => requires.push(capability),
            None => {
                let known: Vec<&str> = ModelCapability::ALL.iter().map(|c| c.as_str()).collect();
                problems.add(format!(
                    "delego.yaml: `{name}` is not a model capability ({}); a skill requires capabilities, never a provider or a model (ADR-027)",
                    known.join(", ")
                ));
            }
        }
    }
    let (mut input_schema, mut output_schema) = (None, None);
    match node.get("schemas") {
        None => {}
        Some(schemas @ Node::Map(_)) => {
            check_fields(
                schemas,
                &["input", "output"],
                "delego.yaml schemas",
                problems,
            );
            if let Some(path) = text_field(schemas, "input", FILE, problems) {
                input_schema = json_file(package, &path, "input schema", problems);
            }
            if let Some(path) = text_field(schemas, "output", FILE, problems) {
                output_schema = json_file(package, &path, "output schema", problems);
            }
        }
        Some(_) => problems.add("delego.yaml: `schemas` must map `input`/`output` to files"),
    }
    let mut limits = SkillLimits::default();
    match node.get("limits") {
        None => {}
        Some(given @ Node::Map(_)) => {
            check_fields(
                given,
                &[
                    "model_calls",
                    "tool_calls",
                    "total_tokens",
                    "max_output_tokens",
                ],
                "delego.yaml limits",
                problems,
            );
            let mut number = |key: &str| -> Option<u64> {
                let text = text_field(given, key, FILE, problems)?;
                match text.parse::<u64>() {
                    Ok(value) if value > 0 && !text.starts_with('0') => Some(value),
                    _ => {
                        problems.add(format!(
                            "delego.yaml: limit `{key}` must be a positive whole number"
                        ));
                        None
                    }
                }
            };
            let small = |value: Option<u64>| value.and_then(|v| u32::try_from(v).ok());
            limits.model_calls = small(number("model_calls"));
            limits.tool_calls = small(number("tool_calls"));
            limits.total_tokens = number("total_tokens");
            limits.max_output_tokens = small(number("max_output_tokens"));
        }
        Some(_) => problems.add("delego.yaml: `limits` must be a mapping"),
    }
    let evals = text_field(&node, "evals", FILE, problems);
    if let Some(path) = &evals
        && json_file(package, path, "eval cases", problems).is_some()
        && let Some(file) = package.file(path)
        && let Err(found) = crate::evals::parse_evals(&file.bytes)
    {
        problems.0.extend(
            found
                .into_iter()
                .map(|problem| format!("{path}: {problem}")),
        );
    }
    Some(Manifest {
        id,
        version,
        tools,
        requires,
        input_schema,
        output_schema,
        limits,
        evals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_versions_and_tool_ids_follow_their_rules() {
        for good in [
            "a",
            "pdf-processing",
            "evidence-report",
            "a1-b2",
            &"x".repeat(64),
        ] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            "PDF",
            "-pdf",
            "pdf-",
            "pdf--x",
            "pdf_x",
            "pdf.x",
            "é",
            &"x".repeat(65),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
        for good in ["1.0.0", "0.10.2", "12.0.9"] {
            assert!(valid_version(good), "{good}");
        }
        for bad in [
            "1.0",
            "1.0.0.0",
            "01.0.0",
            "1.0.x",
            "1.0.0-rc1",
            "v1.0.0",
            "",
        ] {
            assert!(!valid_version(bad), "{bad}");
        }
        for good in ["workspace.search", "artifact.write", "a_b.c1"] {
            assert!(valid_tool_id(good), "{good}");
        }
        for bad in ["", ".a", "a.", "a..b", "Workspace.search", "a-b", "a b"] {
            assert!(!valid_tool_id(bad), "{bad}");
        }
    }

    #[test]
    fn frontmatter_is_split_from_the_body() {
        assert_eq!(
            split_frontmatter("---\nname: x\n---\n# Body\n"),
            Some(("name: x\n", "# Body\n"))
        );
        assert_eq!(
            split_frontmatter("---\r\nname: x\r\n---\r\nbody"),
            Some(("name: x\r\n", "body"))
        );
        assert_eq!(split_frontmatter("name: x\n---\n"), None);
        assert_eq!(split_frontmatter("---\nname: x\n"), None);
    }
}
