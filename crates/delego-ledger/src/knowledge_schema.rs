//! Knowledge schemas (M8 T8.4; ADR-035, 11): the file that declares an organization's entity
//! kinds and relation kinds. The core crates hold no kind of any workload: they read kinds from
//! the schema the person enabled, as data (gate Q22).
//!
//! Invariants protected here:
//! - A schema is checked before it is stored: every kind is upper-case letters, digits and `_`,
//!   declared once; every relation kind joins declared entity kinds; every relation kind an entity
//!   kind expects is declared and can join it.
//! - A relation kind is a dependency (`impact`: which end is affected when the other fails), or
//!   names what an answer lists for an entity of a chain (`answer_lists`), or neither; never both.
//! - Nothing in it hides text: no control or invisible character.

use delego_domain::text::{is_blank, is_invisible};
use serde::Deserialize;
use std::collections::BTreeSet;

/// The largest schema file accepted, in bytes.
pub const KNOWLEDGE_SCHEMA_MAX_BYTES: usize = 64 * 1024;
/// The most entity kinds a schema declares.
pub const ENTITY_KINDS_MAX: usize = 50;
/// The most relation kinds a schema declares.
pub const RELATION_KINDS_MAX: usize = 100;
/// The most pairs of entity kinds one relation kind joins.
pub const RELATION_ENDS_MAX: usize = 20;
/// The longest kind, in characters.
pub const KIND_MAX_CHARS: usize = 48;
/// The longest description or `says`, in characters.
pub const SCHEMA_TEXT_MAX_CHARS: usize = 500;
/// The longest reason a refusal gives, in characters.
const REASON_MAX_CHARS: usize = 240;
/// The most characters of a refusal a model is told to correct a call by. The dispatcher keeps
/// at most 500 of a tool's words (`MAX_FAILURE_REASON_CHARS`), so a longer one would be cut
/// (independent review of T8.6, finding 3; M9 T9.1).
pub const REFUSAL_MAX_CHARS: usize = 480;
/// The most characters of a kind or name a call gave that a refusal naming a schema's kinds
/// repeats, so that the kinds keep their room.
const REPEATED_MAX_CHARS: usize = 60;

/// Which end of a dependency is affected when the other fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Impact {
    /// The `from` end is affected when the `to` end fails (an application on a server).
    ToAffectsFrom,
    /// The `to` end is affected when the `from` end fails (a process an application supports).
    FromAffectsTo,
}

/// One end of a relation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    From,
    To,
}

/// An entity kind and the relation kinds an entity of it is expected to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityKind {
    pub kind: String,
    pub expects: Vec<String>,
}

/// A relation kind: the pairs of entity kinds it joins, and what it means to a chain of impact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationKind {
    pub kind: String,
    /// `(from kind, to kind)` pairs.
    pub ends: Vec<(String, String)>,
    pub impact: Option<Impact>,
    pub answer_lists: Option<End>,
    pub says: String,
}

/// A checked knowledge schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeSchema {
    pub name: String,
    pub version: u32,
    pub description: String,
    pub entity_kinds: Vec<EntityKind>,
    pub relation_kinds: Vec<RelationKind>,
}

impl KnowledgeSchema {
    /// The entity kind named `kind`, if declared.
    pub fn entity_kind(&self, kind: &str) -> Option<&EntityKind> {
        self.entity_kinds
            .iter()
            .find(|declared| declared.kind == kind)
    }

    /// The relation kind named `kind`, if declared.
    pub fn relation_kind(&self, kind: &str) -> Option<&RelationKind> {
        self.relation_kinds
            .iter()
            .find(|declared| declared.kind == kind)
    }

    /// The relation kind a model wrote as `written`, in any ASCII case (M9 T9.1). A schema's
    /// kinds are upper-case ASCII letters, digits and `_` only ([`parse_knowledge_schema`]), so
    /// a kind written in another case can mean only the one it upper-cases to.
    pub fn relation_kind_written(&self, written: &str) -> Option<&RelationKind> {
        self.relation_kind(&written.to_ascii_uppercase())
    }

    /// The entity kinds, in the order the schema declares them.
    pub fn entity_kind_names(&self) -> Vec<&str> {
        self.entity_kinds
            .iter()
            .map(|declared| declared.kind.as_str())
            .collect()
    }

    /// The relation kinds, in the order the schema declares them.
    pub fn relation_kind_names(&self) -> Vec<&str> {
        self.relation_kinds
            .iter()
            .map(|declared| declared.kind.as_str())
            .collect()
    }

    /// Whether relation kind `kind` joins an entity of `from` to one of `to`.
    pub fn joins(&self, kind: &str, from: &str, to: &str) -> bool {
        self.relation_kind(kind).is_some_and(|declared| {
            declared
                .ends
                .iter()
                .any(|(start, end)| start == from && end == to)
        })
    }
}

/// `text`, cut to `max` characters.
pub(crate) fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut kept: String = text.chars().take(max - 1).collect();
    kept.push('…');
    kept
}

/// A kind or name a call gave, as a refusal that names a schema's kinds repeats it.
pub fn repeated(written: &str) -> String {
    cut(written, REPEATED_MAX_CHARS)
}

/// `kinds` in their order, as many as `room` characters hold, then how many more there are: a
/// kind is named whole or not at all, so a model never reads half of one as a kind (M9 T9.1).
pub(crate) fn listed_kinds(kinds: &[&str], room: usize) -> String {
    let all = kinds.join(", ");
    if all.chars().count() <= room {
        return all;
    }
    let mut text = String::new();
    for (index, kind) in kinds.iter().enumerate() {
        let separator = if index == 0 { "" } else { ", " };
        let more = format!(" and {} more", kinds.len() - index - 1);
        let length = text.chars().count() + separator.len() + kind.chars().count() + more.len();
        if length > room {
            return if index == 0 {
                format!("{} kinds", kinds.len())
            } else {
                format!("{text} and {} more", kinds.len() - index)
            };
        }
        text.push_str(separator);
        text.push_str(kind);
    }
    text
}

/// A refusal that names a schema's kinds between `before` and `after`: at most
/// [`REFUSAL_MAX_CHARS`] characters, so that nothing of it is cut where a run keeps it.
pub fn refusal_naming(before: &str, kinds: &[&str], after: &str) -> String {
    let words = before.chars().count() + after.chars().count();
    let listed = listed_kinds(kinds, REFUSAL_MAX_CHARS.saturating_sub(words));
    format!("{before}{listed}{after}")
}

/// The file as written: checked by [`parse_knowledge_schema`] before anything reads it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSchema {
    name: String,
    version: u32,
    #[serde(default)]
    description: String,
    entity_kinds: Vec<RawEntityKind>,
    relation_kinds: Vec<RawRelationKind>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntityKind {
    kind: String,
    #[serde(default)]
    expects: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRelationKind {
    kind: String,
    ends: Vec<(String, String)>,
    #[serde(default)]
    impact: Option<String>,
    #[serde(default)]
    answer_lists: Option<String>,
    #[serde(default)]
    says: String,
}

fn refused(reason: impl Into<String>) -> String {
    format!("this knowledge schema is refused: {}", reason.into())
}

/// A kind: 1 to [`KIND_MAX_CHARS`] upper-case ASCII letters, digits and `_`, starting with a
/// letter.
fn check_kind(what: &str, kind: &str) -> Result<(), String> {
    let mut chars = kind.chars();
    let first_is_letter = chars.next().is_some_and(|c| c.is_ascii_uppercase());
    let rest_ok = kind
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !first_is_letter || !rest_ok || kind.chars().count() > KIND_MAX_CHARS {
        return Err(refused(format!(
            "{what} kind `{kind}` is not 1 to {KIND_MAX_CHARS} upper-case letters, digits and _, \
             starting with a letter"
        )));
    }
    Ok(())
}

/// A description or `says`: at most [`SCHEMA_TEXT_MAX_CHARS`] characters, one line, nothing
/// that hides text.
fn check_text(what: &str, text: &str) -> Result<(), String> {
    if text.chars().count() > SCHEMA_TEXT_MAX_CHARS {
        return Err(refused(format!(
            "{what} is at most {SCHEMA_TEXT_MAX_CHARS} characters"
        )));
    }
    if text.chars().any(|c| c.is_control() || is_invisible(c)) {
        return Err(refused(format!(
            "{what} holds a control or invisible character"
        )));
    }
    Ok(())
}

/// The schema's name: 1 to 64 lower-case ASCII letters, digits and `-`.
fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        return Err(refused(
            "the schema's name is 1 to 64 lower-case letters, digits and -",
        ));
    }
    Ok(())
}

fn parse_impact(kind: &str, impact: Option<&str>) -> Result<Option<Impact>, String> {
    match impact {
        None => Ok(None),
        Some("to_affects_from") => Ok(Some(Impact::ToAffectsFrom)),
        Some("from_affects_to") => Ok(Some(Impact::FromAffectsTo)),
        Some(_) => Err(refused(format!(
            "{kind}'s impact is to_affects_from or from_affects_to"
        ))),
    }
}

fn parse_end(kind: &str, end: Option<&str>) -> Result<Option<End>, String> {
    match end {
        None => Ok(None),
        Some("from") => Ok(Some(End::From)),
        Some("to") => Ok(Some(End::To)),
        Some(_) => Err(refused(format!("{kind}'s answer_lists is from or to"))),
    }
}

/// Checks the entity kinds: well formed, declared once, at most [`ENTITY_KINDS_MAX`].
fn check_entity_kinds(raw: &[RawEntityKind]) -> Result<BTreeSet<String>, String> {
    if raw.is_empty() || raw.len() > ENTITY_KINDS_MAX {
        return Err(refused(format!(
            "it declares 1 to {ENTITY_KINDS_MAX} entity kinds"
        )));
    }
    let mut kinds = BTreeSet::new();
    for declared in raw {
        check_kind("entity", &declared.kind)?;
        if !kinds.insert(declared.kind.clone()) {
            return Err(refused(format!("`{}` is declared twice", declared.kind)));
        }
    }
    Ok(kinds)
}

/// Checks one relation kind against the declared entity kinds.
fn check_relation_kind(
    declared: &RawRelationKind,
    entity_kinds: &BTreeSet<String>,
) -> Result<RelationKind, String> {
    check_kind("relation", &declared.kind)?;
    check_text(&format!("{}'s says", declared.kind), &declared.says)?;
    if declared.ends.is_empty() || declared.ends.len() > RELATION_ENDS_MAX {
        return Err(refused(format!(
            "relation kind {} declares 1 to {RELATION_ENDS_MAX} ends",
            declared.kind
        )));
    }
    let mut pairs = BTreeSet::new();
    for (from, to) in &declared.ends {
        for end in [from, to] {
            if !entity_kinds.contains(end) {
                return Err(refused(format!(
                    "{} joins `{end}`, which is not an entity kind of this schema",
                    declared.kind
                )));
            }
        }
        if !pairs.insert((from.clone(), to.clone())) {
            return Err(refused(format!(
                "{} declares the ends {from} and {to} twice",
                declared.kind
            )));
        }
    }
    let impact = parse_impact(&declared.kind, declared.impact.as_deref())?;
    let answer_lists = parse_end(&declared.kind, declared.answer_lists.as_deref())?;
    if impact.is_some() && answer_lists.is_some() {
        return Err(refused(format!(
            "{} has both an impact and an answer_lists: a kind is one or the other",
            declared.kind
        )));
    }
    Ok(RelationKind {
        kind: declared.kind.clone(),
        ends: declared.ends.clone(),
        impact,
        answer_lists,
        says: declared.says.clone(),
    })
}

/// A refusal's reason as a person can read it: the file's text it quotes cannot hide or reorder
/// words (control, invisible and blank characters but spaces show as `?`), and it is at most
/// [`REASON_MAX_CHARS`] characters (independent review of T8.4, finding 9). The reason reaches
/// Core's answers and the person's screen; the file's words are never trusted there.
fn readable(reason: String) -> String {
    let mut shown: String = reason
        .chars()
        .map(|c| {
            if c.is_control() || is_invisible(c) || (c != ' ' && is_blank(c)) {
                '?'
            } else {
                c
            }
        })
        .take(REASON_MAX_CHARS)
        .collect();
    if reason.chars().count() > REASON_MAX_CHARS {
        shown.push('…');
    }
    shown
}

/// Checks a knowledge schema file (ADR-035, 11) and answers it, or why it is refused, in words
/// that show as they are.
pub fn parse_knowledge_schema(text: &str) -> Result<KnowledgeSchema, String> {
    parse_checked(text).map_err(readable)
}

fn parse_checked(text: &str) -> Result<KnowledgeSchema, String> {
    if text.len() > KNOWLEDGE_SCHEMA_MAX_BYTES {
        return Err(refused(format!(
            "it is larger than {KNOWLEDGE_SCHEMA_MAX_BYTES} bytes"
        )));
    }
    let raw: RawSchema = serde_json::from_str(text).map_err(|error| refused(error.to_string()))?;
    check_name(&raw.name)?;
    if raw.version == 0 {
        return Err(refused("its version is at least 1"));
    }
    check_text("its description", &raw.description)?;
    let entity_kinds = check_entity_kinds(&raw.entity_kinds)?;
    if raw.relation_kinds.is_empty() || raw.relation_kinds.len() > RELATION_KINDS_MAX {
        return Err(refused(format!(
            "it declares 1 to {RELATION_KINDS_MAX} relation kinds"
        )));
    }
    let mut relation_kinds: Vec<RelationKind> = Vec::new();
    for declared in &raw.relation_kinds {
        if entity_kinds.contains(&declared.kind)
            || relation_kinds.iter().any(|kind| kind.kind == declared.kind)
        {
            return Err(refused(format!("`{}` is declared twice", declared.kind)));
        }
        relation_kinds.push(check_relation_kind(declared, &entity_kinds)?);
    }
    let mut checked = Vec::new();
    for declared in &raw.entity_kinds {
        let distinct: BTreeSet<&String> = declared.expects.iter().collect();
        if distinct.len() != declared.expects.len() {
            return Err(refused(format!(
                "{} expects a relation kind twice",
                declared.kind
            )));
        }
        for expected in &declared.expects {
            let Some(relation) = relation_kinds.iter().find(|kind| &kind.kind == expected) else {
                return Err(refused(format!(
                    "{} expects `{expected}`, which is not a relation kind of this schema",
                    declared.kind
                )));
            };
            let joins = relation
                .ends
                .iter()
                .any(|(from, to)| from == &declared.kind || to == &declared.kind);
            if !joins {
                return Err(refused(format!(
                    "{} expects {expected}, which never joins it",
                    declared.kind
                )));
            }
        }
        checked.push(EntityKind {
            kind: declared.kind.clone(),
            expects: declared.expects.clone(),
        });
    }
    Ok(KnowledgeSchema {
        name: raw.name,
        version: raw.version,
        description: raw.description,
        entity_kinds: checked,
        relation_kinds,
    })
}
