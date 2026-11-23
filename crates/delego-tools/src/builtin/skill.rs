//! `skill.read`: a file of the skill the run follows, read on demand (R1, local; M5 T5.13,
//! architecture.md §12, progressive loading).
//!
//! Invariants protected here:
//! - Only a file the run pinned: Core lists the version's readable files (`references/` and
//!   `assets/` text files) with their SHA-256 when it creates the run. A path not in that list
//!   is refused, whatever the model writes.
//! - The bytes answered are exactly those pinned: the stored package is checked against its
//!   digest, and the file against its pinned SHA-256, before anything is answered.
//! - Bounded: one read gives at most `READ_MAX_BYTES`; `next` continues it.

use super::{Builtins, READ_MAX_BYTES, descriptor, off_thread, text_argument};
use crate::tool::{
    BoxFuture, DispatchToken, Tool, ToolDescriptor, ToolFailure, ToolInvocation, ToolOutcome,
};
use delego_domain::SideEffectClass;
use delego_skills::SKILL_READ_TOOL;
use delego_skills::package::hex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub struct SkillRead {
    builtins: Builtins,
}

impl SkillRead {
    pub const ID: &'static str = SKILL_READ_TOOL;

    pub fn new(builtins: Builtins) -> Self {
        SkillRead { builtins }
    }
}

/// The part of `text` from byte `start` on, at most `max` bytes, cut at character boundaries;
/// and where the next part starts, if any.
fn part(text: &str, start: usize, max: usize) -> (&str, Option<usize>) {
    let mut from = start.min(text.len());
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (from + max).min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    let next = (to < text.len()).then_some(to);
    (&text[from..to], next)
}

/// The pinned skill's digest and the SHA-256 the run pinned for `path`, if it may read it.
fn pinned_file(pinned: &Value, path: &str) -> Option<(String, String)> {
    let skill = pinned.get("skill")?;
    let digest = skill.get("digest")?.as_str()?.to_string();
    let file = skill
        .get("files")?
        .as_array()?
        .iter()
        .find(|file| file["path"].as_str() == Some(path))?;
    Some((digest, file["sha256"].as_str()?.to_string()))
}

impl Tool for SkillRead {
    fn descriptor(&self) -> ToolDescriptor {
        descriptor(
            Self::ID,
            "read",
            "Reads a file of the skill you follow, from its references/ or assets/ folder, by its \
             path as the skill's list of files names it, a bounded part at a time from byte \
             `start` (0 when it is not given). Answers the text and `next`: where to read on \
             from, or null once the file has ended. Read one only when the procedure needs it.",
            SideEffectClass::R1,
            None,
            json!({
                "type": "object",
                "description": "Reads a file the skill's list names, from byte `start` on; `next` in the answer continues it.",
                "properties": {
                    "path": {"type": "string", "minLength": 1, "maxLength": 300},
                    "start": {"type": "integer", "minimum": 0, "maximum": 2000000}
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    fn invoke<'a>(
        &'a self,
        invocation: ToolInvocation<'a>,
        _token: &'a DispatchToken,
    ) -> BoxFuture<'a, Result<ToolOutcome, ToolFailure>> {
        let database = self.builtins.database.clone();
        let run = invocation.run.run;
        let path = text_argument(invocation.arguments, "path");
        let start = invocation.arguments["start"].as_u64().unwrap_or(0);
        off_thread(
            move || {
                let path = path?;
                let start = usize::try_from(start)
                    .map_err(|_| ToolFailure::Definite("start out of range".to_string()))?;
                let reader = database
                    .reader()
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?;
                let record = delego_ledger::run(&reader, run)
                    .map_err(|error| ToolFailure::Transient(error.to_string()))?
                    .ok_or_else(|| ToolFailure::Definite("no such run".to_string()))?;
                // Unknown and not pinned look the same: the run reads only its skill's list.
                let refused = || ToolFailure::Definite("not a file of this skill".to_string());
                let (digest, sha256) =
                    pinned_file(&record.pinned_config, &path).ok_or_else(refused)?;
                let bytes = delego_skills::store::readable_file(&reader, &digest, &path)
                    .map_err(|error| ToolFailure::Definite(error.to_string()))?
                    .ok_or_else(refused)?;
                if hex(&Sha256::digest(&bytes)) != sha256 {
                    return Err(ToolFailure::Definite(
                        "the skill's file is not the one this run pinned".to_string(),
                    ));
                }
                let text = String::from_utf8(bytes)
                    .map_err(|_| ToolFailure::Definite("not text".to_string()))?;
                let (part, next) = part(&text, start, READ_MAX_BYTES);
                Ok(json!({
                    "path": path,
                    "start": start,
                    "text": part,
                    "next": next,
                    "bytes": text.len(),
                }))
            },
            ToolFailure::Definite("the read stopped unexpectedly".to_string()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_cut_at_characters_and_says_where_to_go_on() {
        assert_eq!(part("abcdef", 0, 4), ("abcd", Some(4)));
        assert_eq!(part("abcdef", 4, 4), ("ef", None));
        assert_eq!(part("abcdef", 9, 4), ("", None));
        // "é" is two bytes: a cut never splits it.
        assert_eq!(part("aéb", 0, 2), ("a", Some(1)));
        assert_eq!(part("aéb", 2, 4), ("éb", None));
    }

    #[test]
    fn only_a_file_the_run_pinned_is_named() {
        let pinned = json!({"skill": {"digest": "d", "files": [
            {"path": "references/prices.md", "sha256": "s", "bytes": 3}
        ]}});
        assert_eq!(
            pinned_file(&pinned, "references/prices.md"),
            Some(("d".to_string(), "s".to_string()))
        );
        for other in ["references/other.md", "SKILL.md", "../prices.md", ""] {
            assert_eq!(pinned_file(&pinned, other), None, "{other}");
        }
        assert_eq!(pinned_file(&json!({}), "references/prices.md"), None);
    }
}
