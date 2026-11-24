//! Skills written in Agent Studio (M5 T5.13; ux.md §4.4, §5.3; Silviu, 23 Nov 2026).
//!
//! - A skill is written from a template: one of the first-party skills ([`TEMPLATES`]). Core
//!   makes the package: the person writes its name, description and procedure and chooses its
//!   tools among the template's and the tool servers' approved read-only (R1) tools; the output
//!   shape, the check by code, the requirements and the limits are the template's. Its id is
//!   `local/<name>`, a namespace only Agent Studio writes (an imported package naming it is
//!   refused); its version is the next patch of the latest one written under that name.
//! - Tools never come from the procedure's text: the manifest names them, written by Core from
//!   the person's choice, and the run's envelope and policy still decide each call.
//! - It is stored, pinned by digest and validated like an imported package, and enabled only
//!   after a trial task of that version (`skill.trial`, owner [`TRIAL_OWNER`]) succeeded and
//!   passed its check by code, judged with its template's rubric (Core, `tried`).

use crate::library::{enabled_skill, view};
use delego_domain::{EventId, SideEffectClass, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::record_workspace_event;
use delego_protocol::{ErrorCode, Message, SkillWrite, SkillWritten};
use delego_skills::package::{Package, PackageFile};
use delego_skills::skill::valid_name;
use delego_skills::store::{self, SkillStatus, Trust};
use delego_skills::{Skill, validate};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use delego_tools::ToolDescriptor;
use serde_json::json;
use std::collections::BTreeMap;

pub type Refusal = (ErrorCode, String);

/// The first-party skills a skill may be written from.
pub const TEMPLATES: [&str; 2] = ["delego/evidence-report", "delego/extract-table"];

/// The namespace of skills written in Agent Studio.
pub const LOCAL_NAMESPACE: &str = "local/";

/// The `SKILL.md` metadata key that names a written skill's template.
pub const TEMPLATE_KEY: &str = "delego-template";

/// The owner of a trial task.
pub const TRIAL_OWNER: &str = "skill-trial";

const MAX_DESCRIPTION_CHARS: usize = 1024;
const MAX_PROCEDURE_CHARS: usize = 20_000;

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// The template whose rubric judges a run of `skill` (a written skill's own), if any.
pub fn rubric_of(skill: &Skill) -> Option<String> {
    if !skill.id.starts_with(LOCAL_NAMESPACE) {
        return None;
    }
    skill
        .metadata
        .get(TEMPLATE_KEY)
        .filter(|template| TEMPLATES.contains(&template.as_str()))
        .cloned()
}

/// Text the person writes: not blank, at most `max` characters, no control character but line
/// breaks and tabs where `lines`.
fn check_text(what: &str, text: &str, max: usize, lines: bool) -> Result<(), Refusal> {
    if text.trim().is_empty() {
        return Err(invalid(format!("a skill needs a {what}")));
    }
    let controls = text
        .chars()
        .any(|c| c.is_control() && !(lines && (c == '\n' || c == '\t')));
    if text.chars().count() > max || controls {
        let kind = if lines {
            "no control characters but line breaks"
        } else {
            "one line"
        };
        return Err(invalid(format!(
            "a skill's {what}: at most {max} characters, {kind}"
        )));
    }
    Ok(())
}

/// A YAML single-quoted scalar of `text` (one line): a quote is written twice.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The tools a skill written from `template` may request: the template's, and the tool
/// servers' tools the person approved as read-only (R1).
fn allowed_tools(template: &Skill, tools: &BTreeMap<String, ToolDescriptor>) -> Vec<String> {
    let mut allowed = template.tools.clone();
    allowed.extend(
        tools
            .values()
            .filter(|tool| {
                tool.id.starts_with(delego_tools::mcp::ID_PREFIX)
                    && tool.class == SideEffectClass::R1
            })
            .map(|tool| tool.id.clone()),
    );
    allowed
}

/// The next version written under `id`: the latest one's next patch, else `1.0.0`.
fn next_version(reader: &Connection, id: &str) -> Result<String, Refusal> {
    let parse = |text: &str| -> Option<(u64, u64, u64)> {
        let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
        Some((parts.next()??, parts.next()??, parts.next()??))
    };
    let latest = store::skills(reader)
        .map_err(|error| internal(error.to_string()))?
        .into_iter()
        .filter(|record| record.skill_id.as_deref() == Some(id))
        .filter_map(|record| record.version.as_deref().and_then(parse))
        .max();
    Ok(match latest {
        Some((major, minor, patch)) => format!("{major}.{minor}.{}", patch + 1),
        None => "1.0.0".to_string(),
    })
}

/// The template's manifest with this skill's id, version and tools; comments left out.
fn manifest(template: &str, id: &str, version: &str, tools: &[String]) -> String {
    let mut out = Vec::new();
    let mut in_tools = false;
    for line in template.lines() {
        if line.starts_with('#') {
            continue;
        }
        if in_tools {
            if line.starts_with("  - ") {
                continue;
            }
            in_tools = false;
        }
        if line.starts_with("id:") {
            out.push(format!("id: {id}"));
        } else if line.starts_with("version:") {
            out.push(format!("version: {version}"));
        } else if line == "tools:" {
            out.push("tools:".to_string());
            out.extend(tools.iter().map(|tool| format!("  - {tool}")));
            in_tools = true;
        } else {
            out.push(line.to_string());
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// `skill.write`: the package of a skill written from a template, checked, stored and
/// validated as an imported one; not enabled.
pub fn write_skill(
    database: &Database,
    workspace: WorkspaceId,
    tools: &BTreeMap<String, ToolDescriptor>,
    write: &SkillWrite,
    now: Timestamp,
) -> Result<Message, Refusal> {
    if !TEMPLATES.contains(&write.template.as_str()) {
        return Err(invalid(format!(
            "a skill is written from {}, not `{}`",
            TEMPLATES.join(" or "),
            write.template
        )));
    }
    if !valid_name(&write.name) {
        return Err(invalid(
            "a skill's name is 1-64 of a-z, 0-9 and single hyphens, as `supplier-notes`",
        ));
    }
    check_text(
        "description",
        &write.description,
        MAX_DESCRIPTION_CHARS,
        false,
    )?;
    check_text("procedure", &write.procedure, MAX_PROCEDURE_CHARS, true)?;
    let (template, template_digest) = enabled_skill(database, &write.template)?;
    let allowed = allowed_tools(&template, tools);
    if write.tools.is_empty() {
        return Err(invalid("a skill requests at least one tool"));
    }
    for (index, tool) in write.tools.iter().enumerate() {
        if !allowed.contains(tool) {
            return Err(invalid(format!(
                "`{tool}` is not one of the template's tools or an approved read-only tool of a \
                 tool server"
            )));
        }
        if write.tools[..index].contains(tool) {
            return Err(invalid(format!("`{tool}` is named twice")));
        }
    }
    let id = format!("{LOCAL_NAMESPACE}{}", write.name);
    let reader = database.reader().map_err(internal)?;
    let version = next_version(&reader, &id)?;
    let template_package =
        store::load(&reader, &template_digest).map_err(|error| internal(error.to_string()))?;
    drop(reader);
    let template_manifest = template_package
        .file("delego.yaml")
        .map(|file| String::from_utf8_lossy(&file.bytes).into_owned())
        .ok_or_else(|| internal("the template has no manifest"))?;
    let skill_md = format!(
        "---\nname: {name}\ndescription: {description}\nmetadata:\n  {TEMPLATE_KEY}: {template}\n---\n\n{procedure}\n",
        name = write.name,
        description = quoted(write.description.trim()),
        template = write.template,
        procedure = write.procedure.trim(),
    );
    let mut files: Vec<PackageFile> = template_package
        .files
        .iter()
        .filter(|file| file.path != "SKILL.md" && file.path != "delego.yaml")
        .cloned()
        .collect();
    files.push(PackageFile {
        path: "SKILL.md".to_string(),
        bytes: skill_md.into_bytes(),
    });
    files.push(PackageFile {
        path: "delego.yaml".to_string(),
        bytes: manifest(&template_manifest, &id, &version, &write.tools).into_bytes(),
    });
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let package = Package {
        folder_name: write.name.clone(),
        files,
    };
    // A written skill that does not validate is refused before anything is stored: the person
    // corrects what they wrote.
    validate(&package).map_err(|problems| invalid(problems.join("; ")))?;
    let stored = store::import(database, &package, Trust::Imported, now)
        .map_err(|error| internal(error.to_string()))?;
    // Checked above, so it validates; the record says so from here on.
    let _validated = store::validate_stored(database, &stored.digest, now)
        .map_err(|error| internal(error.to_string()))?;
    let reader = database.reader().map_err(internal)?;
    let record = store::skill(&reader, &stored.digest)
        .map_err(|error| internal(error.to_string()))?
        .ok_or_else(|| internal("the written package is gone"))?;
    record_workspace_event(
        database,
        workspace,
        "skill.written",
        &json!({"digest": record.digest, "skill_id": record.skill_id, "version": record.version,
                "template": write.template, "tools": write.tools}),
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(internal)?;
    Ok(Message::SkillWritten(SkillWritten {
        skill: view(&reader, record),
    }))
}

/// A written skill a trial may follow: stored, validated (enabled or not), of `local/`.
pub fn trial_skill(database: &Database, digest: &str) -> Result<(Skill, String), Refusal> {
    let reader = database.reader().map_err(internal)?;
    let record = store::skill(&reader, digest)
        .map_err(|error| internal(error.to_string()))?
        .ok_or_else(|| (ErrorCode::NotFound, format!("no skill package {digest}")))?;
    if !matches!(
        record.status,
        SkillStatus::Validated | SkillStatus::Enabled | SkillStatus::Deprecated
    ) {
        return Err(invalid(format!(
            "this version is {}: a trial follows a validated version",
            record.status.as_str()
        )));
    }
    let package = store::load(&reader, digest).map_err(|error| internal(error.to_string()))?;
    let skill = validate(&package).map_err(|problems| invalid(problems.join("; ")))?;
    if !skill.id.starts_with(LOCAL_NAMESPACE) {
        return Err(invalid(
            "a trial is of a skill written in Agent Studio (`local/`)",
        ));
    }
    Ok((skill, digest.to_string()))
}

/// The highest class among `tools`; a tool this build does not have is refused.
pub fn highest_class(
    descriptors: &BTreeMap<String, ToolDescriptor>,
    tools: &[String],
) -> Result<String, Refusal> {
    let mut highest = SideEffectClass::R0;
    for tool in tools {
        let class = descriptors
            .get(tool)
            .map(|descriptor| descriptor.class)
            .ok_or_else(|| invalid(format!("tool `{tool}` is not in this build")))?;
        highest = highest.max(class);
    }
    Ok(format!("{highest:?}"))
}

/// The trial tasks of a version, newest first: (run, status).
pub fn trial_runs(reader: &Connection, digest: &str) -> Result<Vec<(String, String)>, Refusal> {
    let mut statement = reader
        .prepare(
            "SELECT r.id, r.status FROM runs r JOIN tasks t ON t.id = r.task_id
             WHERE t.owner = ?1 AND json_extract(r.pinned_config_json, '$.skill.digest') = ?2
             ORDER BY r.created_at DESC, r.rowid DESC",
        )
        .map_err(internal)?;
    let rows = statement
        .query_map(params![TRIAL_OWNER, digest], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(internal)?;
    rows.collect::<Result<_, _>>().map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_manifest_has_its_own_id_version_and_tools_and_the_templates_rest() {
        let template = "# A comment\nmanifest: \"1\"\nid: delego/evidence-report\nversion: 1.0.0\ntools:\n  - workspace.search\n  - source.read\n  - artifact.write\nrequires:\n  - tool_calling\nlimits:\n  model_calls: 16\n";
        let written = manifest(
            template,
            "local/supplier-notes",
            "1.0.2",
            &["workspace.search".to_string(), "artifact.write".to_string()],
        );
        assert_eq!(
            written,
            "manifest: \"1\"\nid: local/supplier-notes\nversion: 1.0.2\ntools:\n  - workspace.search\n  - artifact.write\nrequires:\n  - tool_calling\nlimits:\n  model_calls: 16\n"
        );
    }

    #[test]
    fn a_quote_in_a_description_is_written_twice() {
        assert_eq!(
            quoted("Suppliers' notes: prices"),
            "'Suppliers'' notes: prices'"
        );
    }
}
