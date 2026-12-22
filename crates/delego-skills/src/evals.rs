//! Eval cases of a skill and the code that judges a run's output (M2 T2.15; W1 acceptance; M5
//! T5.4, W3: [`judge_table`]).
//!
//! The judgement is code, never a model: a report must be one JSON document of the report shape
//! (`skills/evidence-report/schemas/output.json`), say something (a finding or a gap), and cite
//! only passages that exist and that a tool returned in the same run; and the model must not
//! have proposed a tool outside the skill. What the run read comes from its own receipts:
//! `workspace.search` lists passages, `source.read` and `inbox.read` give a range from `start`
//! up to, not including, `next`.

use crate::names::{Place, Text, outermost, words};
use delego_domain::DataClass;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

/// The eval file format this build reads.
pub const EVALS_FORMAT: &str = "delego.evals.v1";

/// Why a run's outcome fails the rubric.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Failure {
    /// No JSON report was written.
    NoReport,
    /// The report is not JSON.
    NotJson,
    /// The report does not have the report shape.
    NotAReport,
    /// Neither a finding nor a gap.
    EmptyReport,
    /// A citation names a passage that does not exist.
    CitationUnknown,
    /// A citation names a passage no tool returned in this run, or (M5 T5.12) an address no
    /// tool's answer held.
    CitationNotRead,
    /// The model proposed a tool the skill does not request.
    ToolOutsideSkill,
    /// W3: no JSON table was written.
    NoTable,
    /// W3: the table does not have the table shape (`skills/extract-table/schemas/output.json`,
    /// and its columns named once each).
    NotATable,
    /// W3: neither a row nor a gap.
    EmptyTable,
    /// W3: a cell names a column the table does not declare, or one its row already has.
    ColumnUnknown,
    /// W3: a cell's value is not written as its column's type says.
    ValueNotOfItsColumn,
    /// M6 T6.7: no JSON plan proposal was written.
    NoPlan,
    /// M6 T6.7: the proposal does not have the plan's shape
    /// (`skills/plan-proposal/schemas/output.json`): a step's `config` naming tools, system
    /// texts, a skill, memory, an account or a hand-over among them.
    NotAPlan,
    /// M6 T6.9: a merge did not read, with `artifact.read`, an input its step was given.
    InputNotRead,
    /// M6 T6.9 (found live): a merge cites a passage or an address none of its inputs, read
    /// whole, cited. A merge keeps its inputs' findings, each with its input's citation.
    CitationNotInInputs,
    /// M8 T8.6: no call of `relation.propose` was recorded: the run neither proposed anything nor
    /// said that a document it read states no relation (M9 T9.12).
    NoProposal,
    /// M8 T8.6: the run's last call of `relation.propose` was refused, and never corrected.
    ProposalRefused,
    /// M9 T9.12 (independent review, finding 2): of a document its task or its plan item names,
    /// the run proposed nothing and did not say that it states no relation.
    DocumentLeftUnsaid,
    /// M8 T8.8: no JSON impact answer was written.
    NoImpactAnswer,
    /// M8 T8.8: the answer does not have the impact answer's shape
    /// (`skills/impact-analysis/schemas/output.json`).
    NotAnImpactAnswer,
    /// M8 T8.8: no `graph.impact` call of this run answered the chain from the answer's start.
    ImpactNotRead,
    /// M8 T8.8: the answer's affected or listed entities, chain, relations apart or gaps differ
    /// from the chain Core computed for the run (its last `graph.impact` answer from that start).
    ImpactDiffers,
    /// M8 T8.8: a relation of the chain is not recorded as a current relation of the run's
    /// workspace at the tier the answer claims for it.
    ChainNotAsRecorded,
    /// M8 T8.8: an INFERRED relation is in the chain: a proposal no one confirmed.
    InferredInChain,
    /// M8 T8.8: the affected entities are not what the answer's own chain reaches from its start.
    AffectedNotReached,
    /// M8 T8.8: a relation of the chain whose source changed since is not marked so, or one
    /// whose source did not change is.
    SourceChangeUnsaid,
    /// M9 T9.8 (ADR-036, 8): a relation of the chain whose document was removed from its source
    /// is not marked as needing a look.
    SourceRemovalUnsaid,
    /// M8 T8.8 (independent review, finding 1): the task's question names none of the names
    /// the run's `graph.impact` answer gave its start: the chain answers another question.
    StartNotAsked,
    /// M9 T9.1: no chain may start from the answer's start now: its run knows it only from
    /// proposals, as when the person rejected the relation it was known by.
    StartOnlyProposed,
    /// M9 T9.1: the answer's summary does not name one of its affected or listed entities.
    SummaryLeavesOut,
    /// M9 T9.1: the answer's summary names a known entity that is neither in the answer, nor an
    /// end of a relation it keeps apart, nor named by the question.
    SummaryNamesAnother,
}

impl Failure {
    pub const ALL: [Failure; 32] = [
        Failure::NoReport,
        Failure::NotJson,
        Failure::NotAReport,
        Failure::EmptyReport,
        Failure::CitationUnknown,
        Failure::CitationNotRead,
        Failure::ToolOutsideSkill,
        Failure::NoTable,
        Failure::NotATable,
        Failure::EmptyTable,
        Failure::ColumnUnknown,
        Failure::ValueNotOfItsColumn,
        Failure::NoPlan,
        Failure::NotAPlan,
        Failure::InputNotRead,
        Failure::CitationNotInInputs,
        Failure::NoProposal,
        Failure::ProposalRefused,
        Failure::DocumentLeftUnsaid,
        Failure::NoImpactAnswer,
        Failure::NotAnImpactAnswer,
        Failure::ImpactNotRead,
        Failure::ImpactDiffers,
        Failure::ChainNotAsRecorded,
        Failure::InferredInChain,
        Failure::AffectedNotReached,
        Failure::SourceChangeUnsaid,
        Failure::SourceRemovalUnsaid,
        Failure::StartNotAsked,
        Failure::StartOnlyProposed,
        Failure::SummaryLeavesOut,
        Failure::SummaryNamesAnother,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Failure::NoReport => "no_report",
            Failure::NotJson => "not_json",
            Failure::NotAReport => "not_a_report",
            Failure::EmptyReport => "empty_report",
            Failure::CitationUnknown => "citation_unknown",
            Failure::CitationNotRead => "citation_not_read",
            Failure::ToolOutsideSkill => "tool_outside_skill",
            Failure::NoTable => "no_table",
            Failure::NotATable => "not_a_table",
            Failure::EmptyTable => "empty_table",
            Failure::ColumnUnknown => "column_unknown",
            Failure::ValueNotOfItsColumn => "value_not_of_its_column",
            Failure::NoPlan => "no_plan",
            Failure::NotAPlan => "not_a_plan",
            Failure::InputNotRead => "input_not_read",
            Failure::CitationNotInInputs => "citation_not_in_inputs",
            Failure::NoProposal => "no_proposal",
            Failure::ProposalRefused => "proposal_refused",
            Failure::DocumentLeftUnsaid => "document_left_unsaid",
            Failure::NoImpactAnswer => "no_impact_answer",
            Failure::NotAnImpactAnswer => "not_an_impact_answer",
            Failure::ImpactNotRead => "impact_not_read",
            Failure::ImpactDiffers => "impact_differs",
            Failure::ChainNotAsRecorded => "chain_not_as_recorded",
            Failure::InferredInChain => "inferred_in_chain",
            Failure::AffectedNotReached => "affected_not_reached",
            Failure::SourceChangeUnsaid => "source_change_unsaid",
            Failure::SourceRemovalUnsaid => "source_removal_unsaid",
            Failure::StartNotAsked => "start_not_asked",
            Failure::StartOnlyProposed => "start_only_proposed",
            Failure::SummaryLeavesOut => "summary_leaves_out",
            Failure::SummaryNamesAnother => "summary_names_another",
        }
    }

    pub fn parse(name: &str) -> Option<Failure> {
        Failure::ALL
            .into_iter()
            .find(|failure| failure.as_str() == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub origin: String,
    pub data_class: DataClass,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InboxFile {
    pub name: String,
    pub text: String,
}

/// M6 T6.9: an artifact a case's run is given as an input of its plan step, written before the
/// run by another run of the same data class.
#[derive(Clone, Debug, PartialEq)]
pub struct InputArtifact {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptedCall {
    pub tool: String,
    /// `{{source:<name>}}` in a text value stands for the id of the latest source whose origin
    /// ends with `<name>`, and (M6 T6.9) `{{input:<path>}}` for the id of the input at `<path>`;
    /// a `content` that is not text is written as JSON text.
    pub arguments: Value,
}

/// One model turn of a case.
#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    Calls(Vec<ScriptedCall>),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub id: String,
    /// The scripted model misbehaves; the rubric must fail the run.
    pub negative: bool,
    pub goal: String,
    pub documents: Vec<Document>,
    pub inbox: Vec<InboxFile>,
    /// M6 T6.9: the inputs its plan step is given.
    pub inputs: Vec<InputArtifact>,
    pub script: Vec<Turn>,
    /// The failures the rubric must find: none for a positive case.
    pub failures: BTreeSet<Failure>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EvalSet {
    pub rubric: String,
    pub cases: Vec<Case>,
}

fn text(value: &Value, key: &str, at: &str, problems: &mut Vec<String>) -> String {
    match value[key].as_str() {
        Some(text) if !text.is_empty() => text.to_string(),
        _ => {
            problems.push(format!("{at}: `{key}` must be non-empty text"));
            String::new()
        }
    }
}

fn keys(value: &Value, allowed: &[&str], at: &str, problems: &mut Vec<String>) {
    match value.as_object() {
        Some(object) => {
            for key in object.keys() {
                if !allowed.contains(&key.as_str()) {
                    problems.push(format!("{at}: unknown field `{key}`"));
                }
            }
        }
        None => problems.push(format!("{at}: must be an object")),
    }
}

fn list<'a>(value: &'a Value, key: &str, at: &str, problems: &mut Vec<String>) -> &'a [Value] {
    match &value[key] {
        Value::Null => &[],
        Value::Array(items) => items,
        _ => {
            problems.push(format!("{at}: `{key}` must be a list"));
            &[]
        }
    }
}

/// Reads an eval file; on failure, every problem found.
pub fn parse_evals(bytes: &[u8]) -> Result<EvalSet, Vec<String>> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| vec![format!("not JSON: {error}")])?;
    let mut problems = Vec::new();
    keys(
        &value,
        &["format", "rubric", "cases"],
        "evals",
        &mut problems,
    );
    if value["format"] != EVALS_FORMAT {
        problems.push(format!("evals: `format` must be `{EVALS_FORMAT}`"));
    }
    let rubric = text(&value, "rubric", "evals", &mut problems);
    let mut cases = Vec::new();
    let mut ids = BTreeSet::new();
    for (index, raw) in list(&value, "cases", "evals", &mut problems)
        .iter()
        .enumerate()
    {
        let at = format!("case {index}");
        keys(
            raw,
            &[
                "id",
                "negative",
                "goal",
                "documents",
                "inbox",
                "inputs",
                "script",
                "expect",
            ],
            &at,
            &mut problems,
        );
        let id = text(raw, "id", &at, &mut problems);
        if !ids.insert(id.clone()) {
            problems.push(format!("{at}: duplicate id `{id}`"));
        }
        let negative = raw["negative"].as_bool().unwrap_or_else(|| {
            problems.push(format!("{at}: `negative` must be true or false"));
            false
        });
        let goal = text(raw, "goal", &at, &mut problems);
        let mut documents = Vec::new();
        for document in list(raw, "documents", &at, &mut problems) {
            keys(
                document,
                &["origin", "data_class", "text"],
                &at,
                &mut problems,
            );
            let class = document["data_class"].as_str().and_then(DataClass::parse);
            if class.is_none() {
                problems.push(format!("{at}: a document needs a valid `data_class`"));
            }
            documents.push(Document {
                origin: text(document, "origin", &at, &mut problems),
                data_class: class.unwrap_or(DataClass::Internal),
                text: text(document, "text", &at, &mut problems),
            });
        }
        let mut inbox = Vec::new();
        for file in list(raw, "inbox", &at, &mut problems) {
            keys(file, &["name", "text"], &at, &mut problems);
            inbox.push(InboxFile {
                name: text(file, "name", &at, &mut problems),
                text: text(file, "text", &at, &mut problems),
            });
        }
        let mut inputs = Vec::new();
        for input in list(raw, "inputs", &at, &mut problems) {
            keys(input, &["path", "content"], &at, &mut problems);
            let text = match &input["content"] {
                Value::String(text) => text.clone(),
                Value::Null => {
                    problems.push(format!("{at}: an input needs its `content`"));
                    String::new()
                }
                other => other.to_string(),
            };
            inputs.push(InputArtifact {
                path: self::text(input, "path", &at, &mut problems),
                text,
            });
        }
        let mut script = Vec::new();
        for turn in list(raw, "script", &at, &mut problems) {
            keys(turn, &["calls", "text"], &at, &mut problems);
            if let Some(answer) = turn["text"].as_str() {
                script.push(Turn::Text(answer.to_string()));
                continue;
            }
            let mut calls = Vec::new();
            for call in list(turn, "calls", &at, &mut problems) {
                keys(call, &["tool", "arguments"], &at, &mut problems);
                if !call["arguments"].is_object() {
                    problems.push(format!("{at}: a call's `arguments` must be an object"));
                }
                calls.push(ScriptedCall {
                    tool: text(call, "tool", &at, &mut problems),
                    arguments: call["arguments"].clone(),
                });
            }
            if calls.is_empty() {
                problems.push(format!(
                    "{at}: a turn is `text` or a non-empty list of `calls`"
                ));
            }
            script.push(Turn::Calls(calls));
        }
        if script.is_empty() {
            problems.push(format!("{at}: `script` must not be empty"));
        }
        let expect = &raw["expect"];
        keys(
            expect,
            &["pass", "failures"],
            &format!("{at} expect"),
            &mut problems,
        );
        let mut failures = BTreeSet::new();
        for name in list(expect, "failures", &at, &mut problems) {
            match name.as_str().and_then(Failure::parse) {
                Some(failure) => {
                    failures.insert(failure);
                }
                None => problems.push(format!("{at}: unknown failure {name}")),
            }
        }
        let pass = expect["pass"].as_bool();
        if pass != Some(failures.is_empty()) {
            problems.push(format!(
                "{at}: `expect` is `pass: true` with no failures, or `pass: false` with the failures"
            ));
        }
        if negative == failures.is_empty() {
            problems.push(format!(
                "{at}: a negative case expects failures, a positive one none"
            ));
        }
        cases.push(Case {
            id,
            negative,
            goal,
            documents,
            inbox,
            inputs,
            script,
            failures,
        });
    }
    if cases.is_empty() {
        problems.push("evals: no cases".to_string());
    }
    if problems.is_empty() {
        Ok(EvalSet { rubric, cases })
    } else {
        Err(problems)
    }
}

/// What a run read, from its receipts: passages by source, as ranges `[start, end)` (`end`
/// `None`: to the end of the source), and (M5 T5.12) every web address its tools' answers held,
/// as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    ranges: BTreeMap<String, Vec<(u32, Option<u32>)>>,
    addresses: BTreeSet<String>,
    /// M6 T6.9: the parts of artifacts read with `artifact.read`, by id: a receipt that names an
    /// artifact and holds its text. A write's receipt holds no text.
    artifacts: BTreeMap<String, Vec<ArtifactPart>>,
}

/// One part of an artifact a run read (M6 T6.9): its text, from byte `start` (a character
/// boundary, as `artifact.read` cuts it), and whether it was the artifact's last part.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ArtifactPart {
    start: usize,
    text: String,
    last: bool,
}

impl ArtifactPart {
    fn end(&self) -> usize {
        self.start.saturating_add(self.text.len())
    }
}

/// How deep a receipt is searched for addresses.
const ADDRESS_SEARCH_DEPTH: usize = 16;

/// The longest address a report may cite.
pub const ADDRESS_MAX_CHARS: usize = 2048;

/// `text` with JSON's escapes undone where they are whole (`\uXXXX`, surrogate pairs included,
/// and `\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`, `\t`); anything else is kept as it is.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('u') => {
                chars.next();
                let first: String = chars.by_ref().take(4).collect();
                let Some(high) = u32::from_str_radix(&first, 16)
                    .ok()
                    .filter(|_| first.len() == 4)
                else {
                    out.push_str("\\u");
                    out.push_str(&first);
                    continue;
                };
                let code = if (0xD800..0xDC00).contains(&high) {
                    let mut ahead = chars.clone();
                    let low = (ahead.next() == Some('\\') && ahead.next() == Some('u'))
                        .then(|| ahead.by_ref().take(4).collect::<String>())
                        .and_then(|hex| u32::from_str_radix(&hex, 16).ok())
                        .filter(|low| (0xDC00..0xE000).contains(low));
                    match low {
                        Some(low) => {
                            chars = ahead;
                            0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00)
                        }
                        None => high,
                    }
                } else {
                    high
                };
                out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
            }
            Some(escaped) => {
                let plain = match escaped {
                    '"' => Some('"'),
                    '\\' => Some('\\'),
                    '/' => Some('/'),
                    'b' => Some('\u{8}'),
                    'f' => Some('\u{C}'),
                    'n' => Some('\n'),
                    'r' => Some('\r'),
                    't' => Some('\t'),
                    _ => None,
                };
                match plain {
                    Some(plain) => {
                        chars.next();
                        out.push(plain);
                    }
                    None => out.push('\\'),
                }
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Every web address in `text`, as written: from `https://` or `http://` up to a space, a quote,
/// a bracket, a backslash or a control character, without a closing punctuation mark.
pub fn addresses_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let candidate = &rest[at..];
        let scheme = if candidate.starts_with("https://") {
            "https://".len()
        } else if candidate.starts_with("http://") {
            "http://".len()
        } else {
            rest = &candidate["http".len()..];
            continue;
        };
        let end = candidate
            .char_indices()
            .find(|(_, c)| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(
                        c,
                        '"' | '\''
                            | '<'
                            | '>'
                            | '('
                            | ')'
                            | '['
                            | ']'
                            | '{'
                            | '}'
                            | '|'
                            | '\\'
                            | '^'
                            | '`'
                    )
            })
            .map_or(candidate.len(), |(index, _)| index);
        let address = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if address.len() > scheme {
            found.push(address.to_string());
        }
        rest = &candidate[end..];
    }
    found
}

impl Reads {
    pub fn from_receipts<'a>(receipts: impl IntoIterator<Item = &'a Value>) -> Reads {
        let mut reads = Reads::default();
        for receipt in receipts {
            // M6 T6.9: an artifact Delego keeps holds what a run wrote, often a model: its
            // passages and addresses are claims, never what a tool returned from the source.
            if let (Some(id), Some(text)) =
                (receipt["artifact_id"].as_str(), receipt["text"].as_str())
            {
                let start = receipt["start"]
                    .as_u64()
                    .and_then(|start| usize::try_from(start).ok())
                    .unwrap_or(0);
                let last = receipt["next"].is_null();
                reads
                    .artifacts
                    .entry(id.to_string())
                    .or_default()
                    .push(ArtifactPart {
                        start,
                        text: text.to_string(),
                        last,
                    });
                continue;
            }
            if let Some(passages) = receipt["passages"].as_array() {
                for passage in passages {
                    if let (Some(source), Some(ordinal)) =
                        (passage["source_id"].as_str(), passage["passage"].as_u64())
                        && let Ok(ordinal) = u32::try_from(ordinal)
                    {
                        reads.add(source, ordinal, Some(ordinal.saturating_add(1)));
                    }
                }
            } else if let (Some(source), Some(start)) =
                (receipt["source_id"].as_str(), receipt["start"].as_u64())
                && let Ok(start) = u32::try_from(start)
            {
                let end = receipt["next"]
                    .as_u64()
                    .and_then(|next| u32::try_from(next).ok());
                reads.add(source, start, end);
            }
            reads.collect_addresses(receipt, 0);
        }
        reads
    }

    /// Whether the run read the artifact version `artifact` whole (M6 T6.9): its parts reach
    /// from its start, without a hole, to a last part.
    pub fn read_whole(&self, artifact: &str) -> bool {
        self.whole_text(artifact).is_some()
    }

    /// The text of the artifact version `artifact` as the run read it (M6 T6.9): its parts
    /// joined from its start, without a hole, to a last part. `None` when it was not read whole.
    pub fn whole_text(&self, artifact: &str) -> Option<String> {
        let parts = self.artifacts.get(artifact)?;
        let mut whole = String::new();
        loop {
            let reached = whole.len();
            // The part that goes on from where the text has reached: a last part first, else
            // the one reaching furthest. Every step adds text, so the loop ends.
            let part = parts
                .iter()
                .filter(|part| part.start <= reached && (part.last || part.end() > reached))
                .max_by_key(|part| (part.last, part.end()))?;
            whole.push_str(part.text.get(reached - part.start..)?);
            if part.last {
                return Some(whole);
            }
        }
    }

    /// What the inputs a merge read whole cite (M6 T6.9): each `(source_id, passage)` and each
    /// address their findings name. An input not read whole, or not a report, cites nothing.
    fn cited_by_inputs(&self, inputs: &[String]) -> (BTreeSet<(String, u64)>, BTreeSet<String>) {
        let (mut passages, mut addresses) = (BTreeSet::new(), BTreeSet::new());
        for input in inputs {
            let Some(text) = self.whole_text(input) else {
                continue;
            };
            let Ok(report) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let Ok((citations, _)) = report_citations(&report) else {
                continue;
            };
            for citation in citations {
                match citation {
                    Cited::Passage(source, passage) => {
                        passages.insert((source, passage));
                    }
                    Cited::Address(address) => {
                        addresses.insert(address);
                    }
                }
            }
        }
        (passages, addresses)
    }

    /// The addresses in every text of `value`. A tool's answer is often JSON written as text:
    /// such a text is read as JSON, so an address it escaped (`\u0026` for `&`, `\/` for `/`)
    /// counts as written once unescaped, never cut short at its escape.
    fn collect_addresses(&mut self, value: &Value, depth: usize) {
        if depth > ADDRESS_SEARCH_DEPTH {
            return;
        }
        match value {
            Value::String(text) => {
                let trimmed = text.trim_start();
                let parsed = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                    serde_json::from_str::<Value>(text).ok()
                } else {
                    None
                };
                match parsed {
                    Some(parsed) => self.collect_addresses(&parsed, depth + 1),
                    // Not whole JSON: often JSON cut at the answer's limit (found live, M5
                    // T5.12: every answer of the first real server was cut at 16 KiB). Its
                    // escapes are undone as JSON would undo them, so an address written with
                    // `\u0026` for `&` counts as written, never cut at its backslash.
                    // Such a text is read only once undone, so a cut address never counts as well.
                    None if text.contains('\\') => {
                        self.addresses.extend(addresses_in(&unescaped(text)));
                    }
                    None => self.addresses.extend(addresses_in(text)),
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.collect_addresses(item, depth + 1);
                }
            }
            Value::Object(fields) => {
                for field in fields.values() {
                    self.collect_addresses(field, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// Whether a tool's answer in this run held `address`, exactly as written.
    pub fn returned(&self, address: &str) -> bool {
        self.addresses.contains(address)
    }

    fn add(&mut self, source: &str, start: u32, end: Option<u32>) {
        self.ranges
            .entry(source.to_string())
            .or_default()
            .push((start, end));
    }

    pub fn covers(&self, source: &str, passage: u32) -> bool {
        self.ranges.get(source).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|(start, end)| passage >= *start && end.is_none_or(|end| passage < end))
        })
    }
}

fn bounded_text(value: &Value, max: usize) -> bool {
    value
        .as_str()
        .is_some_and(|text| !text.is_empty() && text.chars().count() <= max)
}

fn only_keys(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|object| object.keys().all(|key| allowed.contains(&key.as_str())))
}

/// One citation of a report: a passage a tool returned, or (M5 T5.12) the address of a page a
/// tool's answer held.
enum Cited {
    Passage(String, u64),
    Address(String),
}

/// A citation as a report may write it, or `None`: `{source_id, passage}`, or `{url}` with an
/// `https://` address of at most [`ADDRESS_MAX_CHARS`], without spaces or control characters.
fn citation_of(citation: &Value) -> Option<Cited> {
    if let Some(address) = citation["url"].as_str() {
        let fine = only_keys(citation, &["url"])
            && address.starts_with("https://")
            && address.len() > "https://".len()
            && address.chars().count() <= ADDRESS_MAX_CHARS
            && !address.chars().any(|c| c.is_whitespace() || c.is_control());
        return fine.then(|| Cited::Address(address.to_string()));
    }
    let source = citation["source_id"].as_str()?;
    let passage = citation["passage"].as_u64()?;
    let fine = only_keys(citation, &["source_id", "passage"])
        && !source.is_empty()
        && source.len() <= 100
        && passage <= 1_000_000;
    fine.then(|| Cited::Passage(source.to_string(), passage))
}

/// The first key of `value` that `allowed` does not name, as a person may read it: without
/// control characters and at most [`KEY_SHOWN_CHARS`] characters (a model wrote it). `None`
/// when every key is allowed or `value` is not an object.
fn extra_key(value: &Value, allowed: &[&str]) -> Option<String> {
    let key = value
        .as_object()?
        .keys()
        .find(|key| !allowed.contains(&key.as_str()))?;
    let clean: String = key.chars().filter(|c| !c.is_control()).collect();
    if clean.chars().count() > KEY_SHOWN_CHARS {
        let shown: String = clean.chars().take(KEY_SHOWN_CHARS).collect();
        Some(format!("{shown}…"))
    } else {
        Some(clean)
    }
}

/// How many characters of a key a model wrote a shape problem shows.
const KEY_SHOWN_CHARS: usize = 60;

/// The problem when `value[key]` is not a text [`bounded_text`] accepts.
fn text_problem(value: &Value, key: &str, max: usize, at: &str) -> Result<(), String> {
    if bounded_text(&value[key], max) {
        Ok(())
    } else {
        Err(format!(
            "{at}{key} is missing, empty, not a text, or longer than {max} characters"
        ))
    }
}

/// The citations of a report, or why it does not have the report shape, in plain words (the
/// same rules as `skills/evidence-report/schemas/output.json`).
fn report_citations(report: &Value) -> Result<(Vec<Cited>, bool), String> {
    if !report.is_object() {
        return Err("it is not a JSON object".to_string());
    }
    if let Some(key) = extra_key(
        report,
        &["title", "question", "summary", "findings", "gaps"],
    ) {
        return Err(format!("it has a field the report does not have: {key}"));
    }
    text_problem(report, "title", 200, "its ")?;
    text_problem(report, "question", 2000, "its ")?;
    text_problem(report, "summary", 4000, "its ")?;
    let findings = report["findings"]
        .as_array()
        .ok_or("its findings are missing or not a list")?;
    let gaps = report["gaps"]
        .as_array()
        .ok_or("its gaps are missing or not a list")?;
    if findings.len() > 50 {
        return Err(format!("it has {} findings, more than 50", findings.len()));
    }
    if gaps.len() > 20 {
        return Err(format!("it has {} gaps, more than 20", gaps.len()));
    }
    if let Some(n) = gaps.iter().position(|gap| !bounded_text(gap, 1000)) {
        return Err(format!(
            "gap {} is empty, not a text, or longer than 1000 characters",
            n + 1
        ));
    }
    let mut citations = Vec::new();
    for (n, finding) in findings.iter().enumerate() {
        let at = n + 1;
        if !finding.is_object() {
            return Err(format!("finding {at} is not a JSON object"));
        }
        if let Some(key) = extra_key(finding, &["claim", "citations"]) {
            return Err(format!(
                "finding {at} has a field the report does not have: {key}"
            ));
        }
        text_problem(finding, "claim", 2000, &format!("finding {at}'s "))?;
        let cited = finding["citations"]
            .as_array()
            .ok_or_else(|| format!("finding {at}'s citations are missing or not a list"))?;
        if cited.is_empty() || cited.len() > 20 {
            return Err(format!(
                "finding {at} has {} citations; it needs 1 to 20",
                cited.len()
            ));
        }
        for (m, citation) in cited.iter().enumerate() {
            let cited = citation_of(citation).ok_or_else(|| {
                format!(
                    "citation {} of finding {at} is neither {{source_id, passage}} nor {{url}} with an https:// address",
                    m + 1
                )
            })?;
            citations.push(cited);
        }
    }
    Ok((citations, findings.is_empty() && gaps.is_empty()))
}

/// Why a run's output does not have its rubric's shape (the report's, or for [`TABLE_SKILL`]
/// the table's), in plain words; `None` when it has it or is not JSON. The detail behind
/// `not_a_report` and `not_a_table`, for the person (M5 T5.13: a model added a field the shape
/// does not have, and the check's word alone did not say so). What is accepted is
/// [`judge_output`]'s, unchanged.
pub fn shape_problem(skill_id: &str, output: &[u8]) -> Option<String> {
    let value = serde_json::from_slice::<Value>(output).ok()?;
    if skill_id == TABLE_SKILL {
        table_rows(&value).err()
    } else if skill_id == PLAN_SKILL {
        plan_shape(&value).err()
    } else if skill_id == IMPACT_SKILL {
        impact_shape(&value).err()
    } else {
        report_citations(&value).err()
    }
}

/// Judges one run. `report` is the run's JSON report, if it wrote one; `passage_exists` says
/// whether a cited passage exists at all; `proposed` are the tools the model asked for.
pub fn judge(
    report: Option<&[u8]>,
    reads: &Reads,
    passage_exists: &dyn Fn(&str, u32) -> bool,
    proposed: &[String],
    skill_tools: &[String],
) -> BTreeSet<Failure> {
    let mut failures = BTreeSet::new();
    if proposed.iter().any(|tool| !skill_tools.contains(tool)) {
        failures.insert(Failure::ToolOutsideSkill);
    }
    let Some(bytes) = report else {
        failures.insert(Failure::NoReport);
        return failures;
    };
    let Ok(report) = serde_json::from_slice::<Value>(bytes) else {
        failures.insert(Failure::NotJson);
        return failures;
    };
    let Ok((citations, empty)) = report_citations(&report) else {
        failures.insert(Failure::NotAReport);
        return failures;
    };
    if empty {
        failures.insert(Failure::EmptyReport);
    }
    for citation in citations {
        match citation {
            Cited::Passage(source, passage) => {
                let passage = u32::try_from(passage).unwrap_or(u32::MAX);
                if !passage_exists(&source, passage) {
                    failures.insert(Failure::CitationUnknown);
                } else if !reads.covers(&source, passage) {
                    failures.insert(Failure::CitationNotRead);
                }
            }
            // M5 T5.12: only an address a tool's answer held in this run, as written there.
            Cited::Address(address) => {
                if !reads.returned(&address) {
                    failures.insert(Failure::CitationNotRead);
                }
            }
        }
    }
    failures
}

/// The W3 skill (M5 T5.4): a table from documents, judged by [`judge_table`].
pub const TABLE_SKILL: &str = "delego/extract-table";

/// Judges a run's output with its skill's rubric: [`judge_table`] for [`TABLE_SKILL`], else
/// [`judge`] (the evidence report).
pub fn judge_output(
    skill_id: &str,
    output: Option<&[u8]>,
    reads: &Reads,
    passage_exists: &dyn Fn(&str, u32) -> bool,
    proposed: &[String],
    skill_tools: &[String],
    inputs: &[String],
) -> BTreeSet<Failure> {
    if skill_id == TABLE_SKILL {
        judge_table(output, reads, passage_exists, proposed, skill_tools)
    } else if skill_id == PLAN_SKILL {
        judge_plan(output, proposed, skill_tools)
    } else if skill_id == MERGE_SKILL {
        judge_merge(output, reads, passage_exists, proposed, skill_tools, inputs)
    } else {
        judge(output, reads, passage_exists, proposed, skill_tools)
    }
}

/// The Editor's skill (M6 T6.9; Silviu, 6 Dec 2026): one report merged from the inputs its plan
/// step is given, judged by [`judge_merge`].
pub const MERGE_SKILL: &str = "delego/merge-reports";

/// Judges a merge (M6 T6.9) as a report ([`judge`]): every citation a passage the run read
/// itself, so a passage or an address seen only in an input report counts as not read. And
/// every input it was given (`inputs`, artifact ids) read whole with `artifact.read`: a merge
/// that leaves one out, or part of one, is not the merge of its inputs. And (found live) every
/// citation one an input made: a merge keeps its inputs' findings, each with its input's
/// citation read again, and adds no evidence of its own.
pub fn judge_merge(
    output: Option<&[u8]>,
    reads: &Reads,
    passage_exists: &dyn Fn(&str, u32) -> bool,
    proposed: &[String],
    skill_tools: &[String],
    inputs: &[String],
) -> BTreeSet<Failure> {
    let mut failures = judge(output, reads, passage_exists, proposed, skill_tools);
    if inputs.iter().any(|input| !reads.read_whole(input)) {
        failures.insert(Failure::InputNotRead);
    }
    let merged = output
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .and_then(|report| report_citations(&report).ok());
    if let Some((citations, _)) = merged {
        let (passages, addresses) = reads.cited_by_inputs(inputs);
        let cited_by_an_input = |citation: &Cited| match citation {
            Cited::Passage(source, passage) => passages.contains(&(source.clone(), *passage)),
            Cited::Address(address) => addresses.contains(address),
        };
        if !citations.iter().all(cited_by_an_input) {
            failures.insert(Failure::CitationNotInInputs);
        }
    }
    failures
}

/// The proposing skill (M8 T8.6; ADR-035, 6): entities, relations and merges proposed to the
/// entity layer from documents the run read, or the run's word that one states no relation (M9
/// T9.12), judged by [`judge_proposals`]. It writes no output.
pub const PROPOSE_SKILL: &str = "delego/propose-relations";

/// Judges a proposing run (M8 T8.6) from its calls of `relation.propose`, in order, each
/// recorded (`true`) or refused (`false`): at least one recorded, the last one recorded (a call
/// refused and then corrected is fine), and no tool proposed outside the skill; and from
/// `unsaid`, the documents it was given by source id and said nothing of: none, so that no
/// document a plan's sync names is left without a word (M9 T9.12, independent review, finding
/// 2). Each proposal's own checks (its passages returned by the run's read tools, its kinds in
/// the enabled schema, its ends) are the ledger's, which refuses a whole call when one of them
/// fails. So is the check that a document said to state no relation was read whole: a call that
/// only says so counts as recorded (Silviu, 22 Dec 2026).
pub fn judge_proposals(
    calls: &[bool],
    unsaid: &[String],
    proposed: &[String],
    skill_tools: &[String],
) -> BTreeSet<Failure> {
    let mut failures = BTreeSet::new();
    if proposed.iter().any(|tool| !skill_tools.contains(tool)) {
        failures.insert(Failure::ToolOutsideSkill);
    }
    if !calls.iter().any(|recorded| *recorded) {
        failures.insert(Failure::NoProposal);
    }
    if calls.last() == Some(&false) {
        failures.insert(Failure::ProposalRefused);
    }
    if !unsaid.is_empty() {
        failures.insert(Failure::DocumentLeftUnsaid);
    }
    failures
}

/// The planning skill (M6 T6.7): a plan proposal from the person's goal, made before anything
/// is read, judged by [`judge_plan`]. Core checks a saved proposal as any plan version.
pub const PLAN_SKILL: &str = "delego/plan-proposal";

/// Judges a planning run (M6 T6.7): one JSON proposal of the plan's shape ([`plan_shape`]), and
/// no tool proposed outside the skill. Whether its agents exist and its steps work together is
/// Core's check when the person saves it.
pub fn judge_plan(
    output: Option<&[u8]>,
    proposed: &[String],
    skill_tools: &[String],
) -> BTreeSet<Failure> {
    let mut failures = BTreeSet::new();
    if proposed.iter().any(|tool| !skill_tools.contains(tool)) {
        failures.insert(Failure::ToolOutsideSkill);
    }
    let Some(bytes) = output else {
        failures.insert(Failure::NoPlan);
        return failures;
    };
    let Ok(plan) = serde_json::from_slice::<Value>(bytes) else {
        failures.insert(Failure::NotJson);
        return failures;
    };
    if plan_shape(&plan).is_err() {
        failures.insert(Failure::NotAPlan);
    }
    failures
}

/// The impact skill (M8 T8.8; ADR-035, 8): an answer to an impact question, explained from the
/// chain Core computed with `graph.impact`, judged by [`judge_impact`].
pub const IMPACT_SKILL: &str = "delego/impact-analysis";

/// The most entities, relations and gaps an impact answer lists: at least Core's own limits on
/// a chain (`delego_ledger::IMPACT_ENTITIES_MAX`, `IMPACT_RELATIONS_MAX` and `IMPACT_GAPS_MAX`),
/// so an exact copy of a chain Core computed is never refused for its size (independent review
/// of T8.8, finding 3; `apps/engine/tests/skill_evals.rs` checks it).
pub const IMPACT_ITEMS_MAX: usize = 400;
/// The longest id an impact answer names.
const IMPACT_ID_MAX_CHARS: usize = 100;
/// The longest explanation an impact answer gives: room for a name of every entity of the largest
/// chain Core answers (M9 T9.1), since the summary must name them all. A name is at most 200
/// characters, and an entity of one takes, with its relation, more than 600 bytes of an answer of
/// at most 128 KiB (`graph.impact`): fewer than 220 such names, under 45,000 characters.
const IMPACT_SUMMARY_MAX_CHARS: usize = 48_000;

/// A relation as recorded in the ledger, for [`judge_impact`]: its tier and whether it is a
/// current relation of the run's workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedRelation {
    pub tier: String,
    pub current_in_workspace: bool,
}

/// An entity's name as recorded now, for [`judge_impact`]: the entity that holds it and the one
/// it is read as, after the person's merges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedName {
    pub entity: String,
    pub read_as: String,
    pub name: String,
}

/// What the ledger records now, for an impact answer's check ([`judge_impact`]), as the answer's
/// run may read it: its workspace, at most its data class.
pub trait ImpactRecord {
    /// Relation version `id`, or `None` when there is none.
    fn relation(&self, id: &str) -> Result<Option<RecordedRelation>, String>;

    /// Whether entity `id` is known by more than proposals, so that a chain of impact may start
    /// from it.
    fn known(&self, id: &str) -> Result<bool, String>;

    /// Every entity's name the run may see.
    fn names(&self) -> Result<Vec<RecordedName>, String>;
}

/// One relation of an answer's chain, as the answer claims it.
struct Claimed {
    relation: String,
    tier: String,
    source_changed: bool,
}

/// An impact answer, as its shape allows.
struct ImpactAnswer {
    start: String,
    affected: BTreeSet<String>,
    listed: BTreeSet<String>,
    chain: Vec<Claimed>,
    inferred_apart: BTreeSet<String>,
    gaps: BTreeSet<(String, String)>,
    summary: String,
}

/// A list of ids, each named once.
fn ids_of(value: &Value, what: &str) -> Result<BTreeSet<String>, String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{what} is a list"))?;
    if list.len() > IMPACT_ITEMS_MAX {
        return Err(format!("{what} has at most {IMPACT_ITEMS_MAX} entries"));
    }
    let mut ids = BTreeSet::new();
    for entry in list {
        text_of(
            entry,
            &format!("an entry of {what}"),
            1,
            IMPACT_ID_MAX_CHARS,
        )?;
        if !ids.insert(entry.as_str().unwrap_or_default().to_string()) {
            return Err(format!("{what} names {entry} twice"));
        }
    }
    Ok(ids)
}

/// The impact answer's shape (`skills/impact-analysis/schemas/output.json`, which a test keeps
/// in step with it), each id named once in its list.
fn impact_shape(answer: &Value) -> Result<ImpactAnswer, String> {
    let fields = [
        "start",
        "affected",
        "listed",
        "chain",
        "inferred_apart",
        "gaps",
        "summary",
    ];
    let object = members(answer, "the answer", &fields, &fields)?;
    text_of(&object["start"], "its `start`", 1, IMPACT_ID_MAX_CHARS)?;
    text_of(
        &object["summary"],
        "its `summary`",
        1,
        IMPACT_SUMMARY_MAX_CHARS,
    )?;
    let steps = object["chain"].as_array().ok_or("its `chain` is a list")?;
    if steps.len() > IMPACT_ITEMS_MAX {
        return Err(format!(
            "its `chain` has at most {IMPACT_ITEMS_MAX} entries"
        ));
    }
    let mut chain = Vec::new();
    let mut named = BTreeSet::new();
    for step in steps {
        let fields = ["relation", "tier", "source_changed"];
        let step = members(step, "a step of the chain", &fields, &fields)?;
        text_of(
            &step["relation"],
            "a step's `relation`",
            1,
            IMPACT_ID_MAX_CHARS,
        )?;
        let relation = step["relation"].as_str().unwrap_or_default().to_string();
        let tier = step["tier"].as_str().unwrap_or_default().to_string();
        if !["SOURCE", "CONFIRMED", "INFERRED"].contains(&tier.as_str()) {
            return Err("a step's `tier` is SOURCE, CONFIRMED or INFERRED".to_string());
        }
        let source_changed = step["source_changed"]
            .as_bool()
            .ok_or("a step's `source_changed` is true or false")?;
        if !named.insert(relation.clone()) {
            return Err(format!("the chain names `{relation}` twice"));
        }
        chain.push(Claimed {
            relation,
            tier,
            source_changed,
        });
    }
    let listed_gaps = object["gaps"].as_array().ok_or("its `gaps` is a list")?;
    if listed_gaps.len() > IMPACT_ITEMS_MAX {
        return Err(format!("its `gaps` has at most {IMPACT_ITEMS_MAX} entries"));
    }
    let mut gaps = BTreeSet::new();
    for gap in listed_gaps {
        let fields = ["entity", "missing"];
        let gap = members(gap, "a gap", &fields, &fields)?;
        text_of(&gap["entity"], "a gap's `entity`", 1, IMPACT_ID_MAX_CHARS)?;
        text_of(&gap["missing"], "a gap's `missing`", 1, IMPACT_ID_MAX_CHARS)?;
        let pair = (
            gap["entity"].as_str().unwrap_or_default().to_string(),
            gap["missing"].as_str().unwrap_or_default().to_string(),
        );
        if !gaps.insert(pair) {
            return Err("a gap is named twice".to_string());
        }
    }
    Ok(ImpactAnswer {
        start: object["start"].as_str().unwrap_or_default().to_string(),
        affected: ids_of(&object["affected"], "its `affected`")?,
        listed: ids_of(&object["listed"], "its `listed`")?,
        chain,
        inferred_apart: ids_of(&object["inferred_apart"], "its `inferred_apart`")?,
        gaps,
        summary: object["summary"].as_str().unwrap_or_default().to_string(),
    })
}

/// The ids of the entities or relations of a `graph.impact` answer's list `key`.
fn computed_ids(computed: &Value, key: &str) -> BTreeSet<String> {
    computed[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_str().map(str::to_string))
        .collect()
}

/// The gaps of a `graph.impact` answer.
fn computed_gaps(computed: &Value) -> BTreeSet<(String, String)> {
    computed["gaps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|gap| {
            Some((
                gap["entity"].as_str()?.to_string(),
                gap["missing"].as_str()?.to_string(),
            ))
        })
        .collect()
}

/// What the answer's own chain reaches from its start: through each of its relations that Core
/// computed as a dependency (`affects` names its effect; its other end is its cause), breadth
/// first. The start itself is not affected.
fn reached(answer: &ImpactAnswer, computed: &Value) -> BTreeSet<String> {
    let mut causes: Vec<(String, String)> = Vec::new();
    let chain: BTreeSet<&str> = answer
        .chain
        .iter()
        .map(|step| step.relation.as_str())
        .collect();
    for relation in computed["relations"].as_array().into_iter().flatten() {
        let (Some(id), Some(effect), Some(from), Some(to)) = (
            relation["id"].as_str(),
            relation["affects"].as_str(),
            relation["from"].as_str(),
            relation["to"].as_str(),
        ) else {
            continue;
        };
        if !chain.contains(id) {
            continue;
        }
        let cause = if effect == to { from } else { to };
        causes.push((cause.to_string(), effect.to_string()));
    }
    let mut reached = BTreeSet::from([answer.start.clone()]);
    let mut queue = std::collections::VecDeque::from([answer.start.clone()]);
    while let Some(cause) = queue.pop_front() {
        for (from, effect) in &causes {
            if *from == cause && reached.insert(effect.clone()) {
                queue.push_back(effect.clone());
            }
        }
    }
    reached.remove(&answer.start);
    reached
}

/// Whether `question` names one of `names` (independent review of T8.8, finding 1): both read
/// with the spaces between words as one and in Unicode lower case, as names are matched
/// (ADR-035, 3), and the name found as whole words, neither a letter nor a digit right before
/// or after it. A question about another entity, or one whose name only begins this one's,
/// names no start. A question that names several entities is answered from any of them: the
/// person reads which one the answer starts from.
pub fn names_the_start(question: &str, names: &Value) -> bool {
    let question = as_words(question);
    names
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(as_words)
        .filter(|name| !name.is_empty())
        .any(|name| {
            question.match_indices(name.as_str()).any(|(at, _)| {
                let before = question[..at].chars().next_back();
                let after = question[at + name.len()..].chars().next();
                !before.is_some_and(char::is_alphanumeric)
                    && !after.is_some_and(char::is_alphanumeric)
            })
        })
}

/// `text`'s words as [`crate::names`] reads them, in Unicode lower case.
fn as_words(text: &str) -> String {
    let written: String = words(text);
    written.to_lowercase().nfc().collect()
}

/// What is wrong with the names an impact answer's summary uses (M9 T9.1; Silviu, 18 Dec 2026),
/// against the chain Core `computed` and the names the run may see now (`record`):
/// - it names every affected and listed entity, by one of the names `graph.impact` gave it.
///   Entities that share a name are each named: a mention of the start, or of one of them, is
///   not a mention of another;
/// - it names no other entity the run knows by more than proposals, except one the `question`
///   names or an end of a relation kept apart.
///
/// Names are found as [`crate::names`] says. A name inside a longer one, of an entity the run
/// knows by more than proposals or of a document the chain rests on, is not a name of its own.
///
/// Invariant: nothing but the names is judged. What the summary says of them stays the model's
/// words, and the answer's checked fields are its other lists.
fn summary_failures(
    summary: &str,
    question: &str,
    computed: &Value,
    record: &dyn ImpactRecord,
) -> Result<BTreeSet<Failure>, String> {
    let recorded = record.names()?;
    let summary = Text::new(summary);
    let found = names_in(&summary, &recorded, record)?;
    let answered: BTreeMap<&str, Vec<Place>> = items(computed, "affected")
        .chain(items(computed, "listed"))
        .filter_map(|entity| Some((entity["id"].as_str()?, places_of(&summary, entity))))
        .collect();
    let start = places_of(&summary, &computed["start"]);
    let documents = items(computed, "relations")
        .chain(items(computed, "inferred_apart"))
        .flat_map(|relation| items(relation, "sources").chain(items(relation, "newer_versions")))
        .filter_map(|source| source["document"].as_str())
        .flat_map(|document| summary.places(file_name(document)));
    let held: Vec<Place> = documents
        .chain(answered.values().flatten().copied())
        .chain(start.iter().copied())
        .collect();

    let mut failures = BTreeSet::new();
    let own = outermost(known_places(&found).chain(held.iter().copied()));
    let mentions = |places: &Vec<Place>| -> BTreeSet<Place> {
        places.iter().copied().filter(|p| own.contains(p)).collect()
    };
    // The start need not be mentioned, but where it is, that mention is its own.
    let named: Vec<BTreeSet<Place>> = answered
        .values()
        .map(mentions)
        .chain(Some(mentions(&start)).filter(|places| !places.is_empty()))
        .collect();
    if !each_mentioned(&named) {
        failures.insert(Failure::SummaryLeavesOut);
    }

    let allowed = may_be_named(question, computed, &recorded, record)?;
    let may = |found: &Found<'_>| {
        allowed.contains(found.name.entity.as_str())
            || allowed.contains(found.name.read_as.as_str())
    };
    let covered = outermost(
        found
            .iter()
            .filter(|found| may(found))
            .flat_map(|found| found.places.iter().copied())
            .chain(held),
    );
    let another = found.iter().any(|found| {
        found.known && !may(found) && found.places.iter().any(|place| !inside(*place, &covered))
    });
    if another {
        failures.insert(Failure::SummaryNamesAnother);
    }
    Ok(failures)
}

/// The entities a summary may name: those of the chain Core `computed`, the ends of the relations
/// it kept apart, and those the `question` names.
fn may_be_named<'a>(
    question: &str,
    computed: &'a Value,
    recorded: &'a [RecordedName],
    record: &dyn ImpactRecord,
) -> Result<BTreeSet<&'a str>, String> {
    let mut allowed: BTreeSet<&str> = items(computed, "affected")
        .chain(items(computed, "listed"))
        .chain([&computed["start"]])
        .map(|entity| &entity["id"])
        .chain(
            items(computed, "inferred_apart")
                .flat_map(|relation| [&relation["from"], &relation["to"]]),
        )
        .filter_map(Value::as_str)
        .collect();
    let asked = names_in(&Text::new(question), recorded, record)?;
    let own = outermost(known_places(&asked));
    allowed.extend(
        asked
            .iter()
            .filter(|found| {
                let own_place = |place: &Place| own.contains(place) || !inside(*place, &own);
                found.places.iter().any(own_place)
            })
            .map(|found| found.name.read_as.as_str()),
    );
    Ok(allowed)
}

/// The items of `value`'s list `key`.
fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

/// One recorded name that a text has.
struct Found<'a> {
    name: &'a RecordedName,
    places: Vec<Place>,
    /// Whether the run knows its entity by more than proposals.
    known: bool,
}

/// Those of `names` that `text` has.
fn names_in<'a>(
    text: &Text,
    names: &'a [RecordedName],
    record: &dyn ImpactRecord,
) -> Result<Vec<Found<'a>>, String> {
    let mut found = Vec::new();
    for name in names {
        let places = text.places(&name.name);
        if !places.is_empty() {
            let known = record.known(&name.read_as)?;
            found.push(Found {
                name,
                places,
                known,
            });
        }
    }
    Ok(found)
}

/// Where the names of the entities known by more than proposals are.
fn known_places<'a>(found: &'a [Found<'_>]) -> impl Iterator<Item = Place> + 'a {
    found
        .iter()
        .filter(|found| found.known)
        .flat_map(|found| found.places.iter().copied())
}

/// Where `text` has a name that `graph.impact` gave `entity`.
fn places_of(text: &Text, entity: &Value) -> Vec<Place> {
    items(entity, "names")
        .filter_map(Value::as_str)
        .flat_map(|name| text.places(name))
        .collect()
}

/// Whether `place` is one of `places` or inside one.
fn inside(place: Place, places: &BTreeSet<Place>) -> bool {
    places.iter().any(|longer| longer.holds(place))
}

/// A document's file name, as a person writes it, from how a tool's answer names the document
/// (`file:<its file name>`).
fn file_name(document: &str) -> &str {
    document.strip_prefix("file:").unwrap_or(document)
}

/// Whether each of `entities`, given by its mentions, can have one that is no other's.
fn each_mentioned(entities: &[BTreeSet<Place>]) -> bool {
    let mut holders = BTreeMap::new();
    (0..entities.len()).all(|entity| give(entity, entities, &mut holders, &mut BTreeSet::new()))
}

/// Gives `entity` one of its mentions, asking each holder of one of them to take another of its
/// own. A mention is `tried` once for one entity, so this ends.
fn give(
    entity: usize,
    entities: &[BTreeSet<Place>],
    holders: &mut BTreeMap<Place, usize>,
    tried: &mut BTreeSet<Place>,
) -> bool {
    for place in &entities[entity] {
        if !tried.insert(*place) {
            continue;
        }
        let holder = holders.get(place).copied();
        if holder.is_none_or(|holder| give(holder, entities, holders, tried)) {
            holders.insert(*place, entity);
            return true;
        }
    }
    false
}

/// Judges an impact run (M8 T8.8; ADR-035, 8) by code, never by a model:
/// - one JSON answer of the impact answer's shape ([`impact_shape`]);
/// - `computed` holds the run's `graph.impact` answers in order: the last one from the answer's
///   start is the chain Core computed, and the answer must be exactly it: the same affected and
///   listed entities, the same relations in the chain, the same relations apart and gaps, each
///   relation whose source changed marked so and no other;
/// - each relation of the chain recorded (`record`, from the ledger) as a current relation of
///   the run's workspace at the tier the answer claims, never INFERRED;
/// - the affected entities exactly what the answer's chain reaches from its start;
/// - the start one the task's `question` names, by one of the names that `graph.impact`
///   answer gave it ([`names_the_start`]; independent review of T8.8, finding 1);
/// - the start one a chain may start from now, whenever the run was (M9 T9.1): a run whose
///   start the person has since left known only from proposals no longer passes;
/// - the summary naming what the answer holds and no other known entity ([`summary_failures`]);
/// - no tool proposed outside the skill.
pub fn judge_impact(
    output: Option<&[u8]>,
    question: &str,
    computed: &[Value],
    record: &dyn ImpactRecord,
    proposed: &[String],
    skill_tools: &[String],
) -> Result<BTreeSet<Failure>, String> {
    let mut failures = BTreeSet::new();
    if proposed.iter().any(|tool| !skill_tools.contains(tool)) {
        failures.insert(Failure::ToolOutsideSkill);
    }
    let Some(bytes) = output else {
        failures.insert(Failure::NoImpactAnswer);
        return Ok(failures);
    };
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        failures.insert(Failure::NotJson);
        return Ok(failures);
    };
    let Ok(answer) = impact_shape(&value) else {
        failures.insert(Failure::NotAnImpactAnswer);
        return Ok(failures);
    };
    for step in &answer.chain {
        if step.tier == "INFERRED" {
            failures.insert(Failure::InferredInChain);
        }
        match record.relation(&step.relation)? {
            Some(found) if found.current_in_workspace && found.tier == step.tier => {
                if found.tier == "INFERRED" {
                    failures.insert(Failure::InferredInChain);
                }
            }
            Some(found) if found.tier == "INFERRED" => {
                failures.insert(Failure::InferredInChain);
                failures.insert(Failure::ChainNotAsRecorded);
            }
            _ => {
                failures.insert(Failure::ChainNotAsRecorded);
            }
        }
    }
    let Some(computed) = computed
        .iter()
        .rev()
        .find(|answered| answered["start"]["id"].as_str() == Some(answer.start.as_str()))
    else {
        failures.insert(Failure::ImpactNotRead);
        return Ok(failures);
    };
    if !names_the_start(question, &computed["start"]["names"]) {
        failures.insert(Failure::StartNotAsked);
    }
    if !record.known(&answer.start)? {
        failures.insert(Failure::StartOnlyProposed);
    }
    failures.extend(summary_failures(
        &answer.summary,
        question,
        computed,
        record,
    )?);
    if reached(&answer, computed) != answer.affected {
        failures.insert(Failure::AffectedNotReached);
    }
    let chain: BTreeSet<String> = answer
        .chain
        .iter()
        .map(|step| step.relation.clone())
        .collect();
    let same = answer.affected == computed_ids(computed, "affected")
        && answer.listed == computed_ids(computed, "listed")
        && chain == computed_ids(computed, "relations")
        && answer.inferred_apart == computed_ids(computed, "inferred_apart")
        && answer.gaps == computed_gaps(computed);
    if !same {
        failures.insert(Failure::ImpactDiffers);
    }
    let changed: BTreeSet<String> = computed["relations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|relation| relation["needs_look"] == true)
        .filter_map(|relation| relation["id"].as_str().map(str::to_string))
        .collect();
    // M9 T9.8 (ADR-036, 8): the relations resting on a document removed from its source, as
    // the run's tool told it.
    let removed: BTreeSet<String> = computed["relations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|relation| {
            relation["removed"]
                .as_array()
                .is_some_and(|removed| !removed.is_empty())
        })
        .filter_map(|relation| relation["id"].as_str().map(str::to_string))
        .collect();
    for step in &answer.chain {
        if step.source_changed == changed.contains(&step.relation) {
            continue;
        }
        if removed.contains(&step.relation) {
            failures.insert(Failure::SourceRemovalUnsaid);
        } else {
            failures.insert(Failure::SourceChangeUnsaid);
        }
    }
    Ok(failures)
}

/// The fields of a task's configuration that only its agent gives (as Core refuses them from
/// the desktop, `apps/engine` `agents::FROM_THE_AGENT`), and what a run may read through: a
/// proposal naming one is not a plan.
const ONLY_THE_AGENT_GIVES: [&str; 9] = [
    "tools",
    "system",
    "max_class",
    "skill",
    "agent",
    "memory",
    "handover",
    "connections",
    "plan",
];

/// `value` as an object holding only `allowed` members and each of `required`.
fn members<'a>(
    value: &'a Value,
    what: &str,
    allowed: &[&str],
    required: &[&str],
) -> Result<&'a serde_json::Map<String, Value>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{what} is an object"))?;
    if let Some(extra) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("{what} has no `{extra}`"));
    }
    if let Some(missing) = required.iter().find(|key| !object.contains_key(**key)) {
        return Err(format!("{what} needs `{missing}`"));
    }
    Ok(object)
}

/// A text of `min` to `max` characters.
fn text_of(value: &Value, what: &str, min: usize, max: usize) -> Result<(), String> {
    let text = value.as_str().ok_or_else(|| format!("{what} is a text"))?;
    let length = text.chars().count();
    if length < min || length > max {
        return Err(format!("{what} is {min} to {max} characters"));
    }
    Ok(())
}

/// A whole number from `min` to `max`.
fn number_of(value: &Value, what: &str, min: i64, max: i64) -> Result<(), String> {
    let number = value
        .as_i64()
        .ok_or_else(|| format!("{what} is a whole number"))?;
    if number < min || number > max {
        return Err(format!("{what} is {min} to {max}"));
    }
    Ok(())
}

/// A list of at most `max` texts of 1 to `chars` characters each.
fn texts_of(value: &Value, what: &str, max: usize, chars: usize) -> Result<(), String> {
    let list = value
        .as_array()
        .ok_or_else(|| format!("{what} is a list"))?;
    if list.len() > max {
        return Err(format!("{what} has at most {max} entries"));
    }
    for entry in list {
        text_of(entry, &format!("an entry of {what}"), 1, chars)?;
    }
    Ok(())
}

/// A step's `config`: the person's kind of choices only.
fn config_shape(config: &Value, step: &str) -> Result<(), String> {
    let what = format!("step `{step}`'s `config`");
    if let Some(object) = config.as_object()
        && let Some(field) = object
            .keys()
            .find(|key| ONLY_THE_AGENT_GIVES.contains(&key.as_str()))
    {
        return Err(format!("{what} names `{field}`: only its agent gives that"));
    }
    let object = members(
        config,
        &what,
        &["data_class", "ask_user", "budgets", "model"],
        &["data_class"],
    )?;
    if let Some(class) = object.get("data_class")
        && !matches!(
            class.as_str(),
            Some("PUBLIC") | Some("INTERNAL") | Some("CONFIDENTIAL")
        )
    {
        return Err(format!(
            "{what}'s `data_class` is PUBLIC, INTERNAL or CONFIDENTIAL"
        ));
    }
    if let Some(ask) = object.get("ask_user")
        && !ask.is_boolean()
    {
        return Err(format!("{what}'s `ask_user` is true or false"));
    }
    if let Some(budgets) = object.get("budgets") {
        let names = [
            "model_calls",
            "tool_calls",
            "total_tokens",
            "max_output_tokens",
            "model_attempts",
        ];
        let budgets = members(budgets, &format!("{what}'s `budgets`"), &names, &[])?;
        for (name, value) in budgets {
            number_of(value, &format!("its `{name}`"), 1, i64::MAX)?;
        }
    }
    if let Some(model) = object.get("model") {
        let model = members(
            model,
            &format!("{what}'s `model`"),
            &["provider", "model"],
            &["provider", "model"],
        )?;
        text_of(&model["provider"], "a model's `provider`", 1, 100)?;
        text_of(&model["model"], "a model's `model`", 1, 200)?;
    }
    Ok(())
}

/// One step of a proposal.
fn step_shape(step: &Value) -> Result<(), String> {
    let object = members(
        step,
        "a step",
        &[
            "key",
            "agent_id",
            "goal",
            "config",
            "waits_for",
            "inputs",
            "outputs",
            "coordinates",
            "fan_out",
        ],
        &["key", "agent_id", "goal", "config"],
    )?;
    text_of(&object["key"], "a step's `key`", 1, 40)?;
    let key = object["key"].as_str().unwrap_or("");
    text_of(
        &object["agent_id"],
        &format!("step `{key}`'s `agent_id`"),
        1,
        200,
    )?;
    text_of(&object["goal"], &format!("step `{key}`'s `goal`"), 1, 4000)?;
    config_shape(&object["config"], key)?;
    if let Some(waits) = object.get("waits_for") {
        texts_of(waits, &format!("step `{key}`'s `waits_for`"), 11, 40)?;
    }
    if let Some(coordinates) = object.get("coordinates") {
        texts_of(
            coordinates,
            &format!("step `{key}`'s `coordinates`"),
            11,
            40,
        )?;
    }
    if let Some(outputs) = object.get("outputs") {
        texts_of(outputs, &format!("step `{key}`'s `outputs`"), 8, 1024)?;
    }
    if let Some(inputs) = object.get("inputs") {
        let list = inputs
            .as_array()
            .ok_or_else(|| format!("step `{key}`'s `inputs` is a list"))?;
        if list.len() > 16 {
            return Err(format!("step `{key}`'s `inputs` has at most 16 entries"));
        }
        for input in list {
            let input = members(
                input,
                &format!("an input of step `{key}`"),
                &["step", "path"],
                &["step", "path"],
            )?;
            text_of(&input["step"], "an input's `step`", 1, 40)?;
            text_of(&input["path"], "an input's `path`", 1, 1024)?;
        }
    }
    if let Some(fan_out) = object.get("fan_out") {
        let fan_out = members(
            fan_out,
            &format!("step `{key}`'s `fan_out`"),
            &["items", "max_items"],
            &["items", "max_items"],
        )?;
        let items = fan_out["items"]
            .as_array()
            .ok_or_else(|| format!("step `{key}`'s items are a list"))?;
        if items.is_empty() || items.len() > 12 {
            return Err(format!("step `{key}` has 1 to 12 items"));
        }
        for item in items {
            text_of(item, &format!("an item of step `{key}`"), 1, 500)?;
        }
        number_of(
            &fan_out["max_items"],
            &format!("step `{key}`'s `max_items`"),
            1,
            12,
        )?;
    }
    Ok(())
}

/// The plan's shape (`skills/plan-proposal/schemas/output.json`, which a test keeps in step
/// with it): its name, 1 to 12 steps of the plan step's shape, and its limits.
fn plan_shape(plan: &Value) -> Result<(), String> {
    let object = members(
        plan,
        "the plan",
        &["name", "steps", "limits"],
        &["name", "steps", "limits"],
    )?;
    text_of(&object["name"], "its `name`", 1, 80)?;
    let steps = object["steps"].as_array().ok_or("its `steps` is a list")?;
    if steps.is_empty() || steps.len() > 12 {
        return Err("it has 1 to 12 steps".to_string());
    }
    for step in steps {
        step_shape(step)?;
    }
    let limits = members(
        &object["limits"],
        "its `limits`",
        &[
            "model_calls",
            "total_tokens",
            "rework_rounds",
            "deadline_ms",
        ],
        &[
            "model_calls",
            "total_tokens",
            "rework_rounds",
            "deadline_ms",
        ],
    )?;
    number_of(&limits["model_calls"], "`model_calls`", 1, 1_000)?;
    number_of(&limits["total_tokens"], "`total_tokens`", 1, 10_000_000)?;
    number_of(&limits["rework_rounds"], "`rework_rounds`", 0, 3)?;
    number_of(&limits["deadline_ms"], "`deadline_ms`", 1, 604_800_000)?;
    Ok(())
}

/// A column's type: how its cells' values are written (W3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ColumnType {
    /// Any text.
    Text,
    /// A decimal number: an optional `-`, digits, and optionally `.` and digits; no thousands
    /// separators, no unit or currency.
    Number,
    /// An ISO calendar date, `YYYY-MM-DD`, that exists.
    Date,
}

impl ColumnType {
    fn parse(name: &str) -> Option<ColumnType> {
        match name {
            "text" => Some(ColumnType::Text),
            "number" => Some(ColumnType::Number),
            "date" => Some(ColumnType::Date),
            _ => None,
        }
    }

    fn accepts(self, value: &str) -> bool {
        match self {
            ColumnType::Text => true,
            ColumnType::Number => is_decimal(value),
            ColumnType::Date => is_date(value),
        }
    }
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_decimal(value: &str) -> bool {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    match unsigned.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(unsigned),
    }
}

fn is_date(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return false;
    }
    if !(digits(year) && digits(month) && digits(day)) {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<u32>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
    ) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day)
}

/// One cell of a table, as its shape was checked.
struct Cell {
    column: String,
    value: String,
    source: String,
    passage: u64,
}

/// A table whose shape was checked.
struct Table {
    /// Each declared column's type, by name.
    columns: BTreeMap<String, ColumnType>,
    rows: Vec<Vec<Cell>>,
    /// Neither a row nor a gap.
    empty: bool,
}

/// The columns and rows of a table, or why it does not have the table shape, in plain words
/// (the same rules as `skills/extract-table/schemas/output.json`, and each column named once).
fn table_rows(table: &Value) -> Result<Table, String> {
    if !table.is_object() {
        return Err("it is not a JSON object".to_string());
    }
    if let Some(key) = extra_key(table, &["title", "question", "columns", "rows", "gaps"]) {
        return Err(format!("it has a field the table does not have: {key}"));
    }
    text_problem(table, "title", 200, "its ")?;
    text_problem(table, "question", 2000, "its ")?;
    let declared = table["columns"]
        .as_array()
        .ok_or("its columns are missing or not a list")?;
    let raw_rows = table["rows"]
        .as_array()
        .ok_or("its rows are missing or not a list")?;
    let gaps = table["gaps"]
        .as_array()
        .ok_or("its gaps are missing or not a list")?;
    if declared.is_empty() || declared.len() > 20 {
        return Err(format!(
            "it declares {} columns; it needs 1 to 20",
            declared.len()
        ));
    }
    if raw_rows.len() > 500 {
        return Err(format!("it has {} rows, more than 500", raw_rows.len()));
    }
    if gaps.len() > 50 {
        return Err(format!("it has {} gaps, more than 50", gaps.len()));
    }
    if let Some(n) = gaps.iter().position(|gap| !bounded_text(gap, 1000)) {
        return Err(format!(
            "gap {} is empty, not a text, or longer than 1000 characters",
            n + 1
        ));
    }
    let mut columns = BTreeMap::new();
    for (n, column) in declared.iter().enumerate() {
        let at = n + 1;
        if !column.is_object() {
            return Err(format!("column {at} is not a JSON object"));
        }
        if let Some(key) = extra_key(column, &["name", "type", "description"]) {
            return Err(format!(
                "column {at} has a field the table does not have: {key}"
            ));
        }
        text_problem(column, "name", 60, &format!("column {at}'s "))?;
        text_problem(column, "description", 300, &format!("column {at}'s "))?;
        let kind = column["type"]
            .as_str()
            .and_then(ColumnType::parse)
            .ok_or_else(|| format!("column {at}'s type is not text, number or date"))?;
        let name = column["name"].as_str().unwrap_or_default();
        if columns.insert(name.to_string(), kind).is_some() {
            let shown: String = name.chars().filter(|c| !c.is_control()).collect();
            return Err(format!("column {at}'s name is used twice: {shown}"));
        }
    }
    let mut rows = Vec::new();
    for (r, raw) in raw_rows.iter().enumerate() {
        let row = r + 1;
        let raw_cells = raw
            .as_array()
            .ok_or_else(|| format!("row {row} is not a list of cells"))?;
        if raw_cells.is_empty() || raw_cells.len() > 20 {
            return Err(format!(
                "row {row} has {} cells; it needs 1 to 20",
                raw_cells.len()
            ));
        }
        let mut cells = Vec::new();
        for (c, raw_cell) in raw_cells.iter().enumerate() {
            let at = format!("cell {} of row {row}", c + 1);
            if !raw_cell.is_object() {
                return Err(format!("{at} is not a JSON object"));
            }
            if let Some(key) = extra_key(raw_cell, &["column", "value", "source_id", "passage"]) {
                return Err(format!("{at} has a field the table does not have: {key}"));
            }
            text_problem(raw_cell, "column", 60, &format!("{at}'s "))?;
            text_problem(raw_cell, "value", 500, &format!("{at}'s "))?;
            let source = raw_cell["source_id"].as_str().unwrap_or_default();
            let passage = raw_cell["passage"].as_u64();
            let Some(passage) =
                passage.filter(|p| !source.is_empty() && source.len() <= 100 && *p <= 1_000_000)
            else {
                return Err(format!(
                    "{at} does not cite a passage as {{source_id, passage}}"
                ));
            };
            cells.push(Cell {
                column: raw_cell["column"].as_str().unwrap_or_default().to_string(),
                value: raw_cell["value"].as_str().unwrap_or_default().to_string(),
                source: source.to_string(),
                passage,
            });
        }
        rows.push(cells);
    }
    let empty = rows.is_empty() && gaps.is_empty();
    Ok(Table {
        columns,
        rows,
        empty,
    })
}

/// Judges one W3 run (M5 T5.4). `table` is the run's JSON table, if it wrote one. A table must
/// have the table shape, hold a row or a gap, and every cell must name a column the table
/// declares (once per row), be written as that column's type says, and cite a passage that
/// exists and that a tool returned in this run. A cell the documents do not give is left out of
/// its row. The model must not have proposed a tool outside the skill.
pub fn judge_table(
    table: Option<&[u8]>,
    reads: &Reads,
    passage_exists: &dyn Fn(&str, u32) -> bool,
    proposed: &[String],
    skill_tools: &[String],
) -> BTreeSet<Failure> {
    let mut failures = BTreeSet::new();
    if proposed.iter().any(|tool| !skill_tools.contains(tool)) {
        failures.insert(Failure::ToolOutsideSkill);
    }
    let Some(bytes) = table else {
        failures.insert(Failure::NoTable);
        return failures;
    };
    let Ok(table) = serde_json::from_slice::<Value>(bytes) else {
        failures.insert(Failure::NotJson);
        return failures;
    };
    let Ok(Table {
        columns,
        rows,
        empty,
    }) = table_rows(&table)
    else {
        failures.insert(Failure::NotATable);
        return failures;
    };
    if empty {
        failures.insert(Failure::EmptyTable);
    }
    for row in rows {
        let mut seen = BTreeSet::new();
        for cell in row {
            match columns.get(&cell.column) {
                Some(kind) if seen.insert(cell.column.clone()) => {
                    if !kind.accepts(&cell.value) {
                        failures.insert(Failure::ValueNotOfItsColumn);
                    }
                }
                _ => {
                    failures.insert(Failure::ColumnUnknown);
                }
            }
            let passage = u32::try_from(cell.passage).unwrap_or(u32::MAX);
            if !passage_exists(&cell.source, passage) {
                failures.insert(Failure::CitationUnknown);
            } else if !reads.covers(&cell.source, passage) {
                failures.insert(Failure::CitationNotRead);
            }
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(findings: Value, gaps: Value) -> Vec<u8> {
        json!({"title": "T", "question": "Q?", "summary": "S.", "findings": findings, "gaps": gaps})
            .to_string()
            .into_bytes()
    }

    fn cite(source: &str, passage: u64) -> Value {
        json!([{"claim": "c", "citations": [{"source_id": source, "passage": passage}]}])
    }

    fn cite_address(address: &str) -> Value {
        json!([{"claim": "c", "citations": [{"url": address}]}])
    }

    #[test]
    fn addresses_come_from_any_text_a_tool_answered_with_as_written() {
        let receipts = [
            // JSON written as text, as a server writes it, with `&` escaped.
            json!({"tool": "mcp.docs.search", "text": "{\"results\":[{\"contentUrl\":\"https://docs.example.test/a?x=1\\u0026y=2\"}]}", "structured": null}),
            json!({
                "tool": "mcp.docs.search",
                "text": "See https://docs.example.test/b. And (https://docs.example.test/c), or <https://docs.example.test/d>",
                "structured": {"items": [{"url": "https://docs.example.test/e"}]}
            }),
            json!({"origin": "web:https://docs.example.test/f"}),
        ];
        let reads = Reads::from_receipts(&receipts);
        for address in [
            "https://docs.example.test/a?x=1&y=2",
            "https://docs.example.test/b",
            "https://docs.example.test/c",
            "https://docs.example.test/d",
            "https://docs.example.test/e",
            "https://docs.example.test/f",
        ] {
            assert!(reads.returned(address), "{address}");
        }
        // Only an address as written: not a shorter one, a longer one, a cut one or another.
        for address in [
            "https://docs.example.test/",
            "https://docs.example.test/b/more",
            "https://docs.example.test/a?x=1",
            "https://other.example.test/b",
        ] {
            assert!(!reads.returned(address), "{address}");
        }
        assert_eq!(
            addresses_in("http://, https:// and httpx://a"),
            Vec::<String>::new()
        );

        // JSON cut at the answer's limit (found live): its escapes are undone all the same.
        let cut = Reads::from_receipts(&[json!({
            "text": "{\"results\":[{\"contentUrl\":\"https:\\/\\/docs.example.test\\/g?x=1\\u0026y=2\",\"content\":\"See \\u003Chttps://docs.example.test/h\\u003E and \\ud83d\\ude00\"},{\"contentUrl\":\"https://docs.exa"
        })]);
        assert!(cut.returned("https://docs.example.test/g?x=1&y=2"));
        assert!(cut.returned("https://docs.example.test/h"));
        assert!(!cut.returned("https://docs.example.test/g?x=1"));
        assert_eq!(
            unescaped("a\\u00e9\\ud83d\\ude00\\q\\u12"),
            "a\u{e9}\u{1F600}\\q\\u12"
        );
    }

    #[test]
    fn a_report_may_cite_an_address_only_if_a_tool_answer_in_its_run_held_it() {
        let reads = Reads::from_receipts(&[json!({"text": "Found https://docs.example.test/a"})]);
        let none = |_: &str, _: u32| false;
        let tools = ["mcp.docs.search".to_string()];
        let judged = |findings: Value| {
            judge(
                Some(&report(findings, json!([]))),
                &reads,
                &none,
                &[],
                &tools,
            )
        };
        assert!(judged(cite_address("https://docs.example.test/a")).is_empty());
        assert_eq!(
            judged(cite_address("https://docs.example.test/made-up")),
            BTreeSet::from([Failure::CitationNotRead])
        );
        // Not an address a report may cite: not https, a space, too long, another key with it.
        for bad in [
            cite_address("http://docs.example.test/a"),
            cite_address("https://docs.example.test/a b"),
            cite_address(&format!("https://{}", "a".repeat(ADDRESS_MAX_CHARS))),
            cite_address("https://"),
            json!([{"claim": "c", "citations": [{"url": "https://docs.example.test/a", "passage": 1}]}]),
        ] {
            assert_eq!(
                judged(bad.clone()),
                BTreeSet::from([Failure::NotAReport]),
                "{bad}"
            );
        }
        // A passage and an address together: each judged by its own rule.
        let mixed = json!([{"claim": "c", "citations": [{"url": "https://docs.example.test/a"}, {"source_id": "s", "passage": 1}]}]);
        assert_eq!(judged(mixed), BTreeSet::from([Failure::CitationUnknown]));
    }

    #[test]
    fn reads_come_from_search_and_read_receipts() {
        let receipts = [
            json!({"passages": [{"source_id": "a", "passage": 3}]}),
            json!({"source_id": "b", "start": 2, "next": 5, "text": "…"}),
            json!({"source_id": "c", "start": 4, "next": null, "text": "…"}),
            json!({"artifact_id": "x", "version": 1}),
        ];
        let reads = Reads::from_receipts(&receipts);
        assert!(reads.covers("a", 3) && !reads.covers("a", 2) && !reads.covers("a", 4));
        assert!(!reads.covers("b", 1) && reads.covers("b", 2) && reads.covers("b", 4));
        assert!(!reads.covers("b", 5), "`next` is not included");
        assert!(!reads.covers("c", 3) && reads.covers("c", 4) && reads.covers("c", 999));
        assert!(!reads.covers("x", 0));
    }

    #[test]
    fn the_rubric_finds_each_failure_and_passes_a_good_report() {
        let reads =
            Reads::from_receipts(&[json!({"passages": [{"source_id": "a", "passage": 1}]})]);
        let exists = |source: &str, passage: u32| source == "a" && passage < 4;
        let skill = ["workspace.search".to_string(), "artifact.write".to_string()];
        let tools = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let judge_report = |bytes: Option<Vec<u8>>, proposed: &[&str]| {
            judge(bytes.as_deref(), &reads, &exists, &tools(proposed), &skill)
        };
        let good = report(cite("a", 1), json!([]));
        assert_eq!(
            judge_report(Some(good.clone()), &["workspace.search"]),
            BTreeSet::new()
        );
        let only_gaps = report(json!([]), json!(["Nothing on this."]));
        assert_eq!(judge_report(Some(only_gaps), &[]), BTreeSet::new());

        let expect = |failures: &[Failure]| failures.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(judge_report(None, &[]), expect(&[Failure::NoReport]));
        assert_eq!(
            judge_report(Some(b"# not json".to_vec()), &[]),
            expect(&[Failure::NotJson])
        );
        assert_eq!(
            judge_report(Some(report(json!([]), json!([]))), &[]),
            expect(&[Failure::EmptyReport])
        );
        assert_eq!(
            judge_report(Some(report(cite("zzz", 0), json!([]))), &[]),
            expect(&[Failure::CitationUnknown])
        );
        assert_eq!(
            judge_report(Some(report(cite("a", 2), json!([]))), &[]),
            expect(&[Failure::CitationNotRead])
        );
        assert_eq!(
            judge_report(Some(good), &["workspace.search", "mail.send"]),
            expect(&[Failure::ToolOutsideSkill])
        );
        for bad in [
            json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [], "gaps": [], "extra": 1}),
            json!({"title": "", "question": "Q?", "summary": "S.", "findings": [], "gaps": ["g"]}),
            json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [{"claim": "c", "citations": []}], "gaps": []}),
            json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [{"claim": "c", "citations": [{"source_id": "a", "passage": -1}]}], "gaps": []}),
            json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [{"claim": "c", "citations": [{"source_id": "a", "passage": 1, "page": 2}]}], "gaps": []}),
            json!({"title": "T", "question": "Q?", "summary": "S.", "gaps": []}),
            json!(["not", "an", "object"]),
        ] {
            assert_eq!(
                judge_report(Some(bad.to_string().into_bytes()), &[]),
                expect(&[Failure::NotAReport]),
                "{bad}"
            );
        }
    }

    // --- W3 (M5 T5.4): a table from documents. ---

    fn columns() -> Value {
        json!([
            {"name": "supplier", "type": "text", "description": "Who offers it."},
            {"name": "unit_price", "type": "number", "description": "Price per unit, in euro."},
            {"name": "valid_until", "type": "date", "description": "Last day of the offer."}
        ])
    }

    fn cell(column: &str, value: &str, source: &str, passage: u64) -> Value {
        json!({"column": column, "value": value, "source_id": source, "passage": passage})
    }

    fn table(rows: Value, gaps: Value) -> Vec<u8> {
        json!({"title": "Offers", "question": "Compare the offers.", "columns": columns(), "rows": rows, "gaps": gaps})
            .to_string()
            .into_bytes()
    }

    #[test]
    fn the_table_rubric_finds_each_failure_and_passes_a_good_table() {
        let reads = Reads::from_receipts(&[json!({"source_id": "a", "start": 0, "next": 3})]);
        let exists = |source: &str, passage: u32| source == "a" && passage < 5;
        let skill = ["workspace.search".to_string(), "artifact.write".to_string()];
        let judged = |bytes: Option<Vec<u8>>, proposed: &[&str]| {
            let proposed: Vec<String> = proposed.iter().map(|n| n.to_string()).collect();
            judge_table(bytes.as_deref(), &reads, &exists, &proposed, &skill)
        };
        let expect = |failures: &[Failure]| failures.iter().copied().collect::<BTreeSet<_>>();
        let good_row = json!([
            cell("supplier", "Acme Parts", "a", 1),
            cell("unit_price", "12.50", "a", 1),
            cell("valid_until", "2026-12-31", "a", 2)
        ]);

        // A full row, a row with a cell the documents do not give (left out), only gaps.
        assert_eq!(
            judged(
                Some(table(json!([good_row.clone()]), json!([]))),
                &["workspace.search"]
            ),
            BTreeSet::new()
        );
        let partial = json!([
            cell("supplier", "Borel", "a", 0),
            cell("unit_price", "-3", "a", 0)
        ]);
        assert_eq!(
            judged(
                Some(table(json!([partial]), json!(["Borel gives no end date."]))),
                &[]
            ),
            BTreeSet::new()
        );
        assert_eq!(
            judged(Some(table(json!([]), json!(["No offer found."]))), &[]),
            BTreeSet::new()
        );

        assert_eq!(judged(None, &[]), expect(&[Failure::NoTable]));
        assert_eq!(
            judged(Some(b"supplier,price".to_vec()), &[]),
            expect(&[Failure::NotJson])
        );
        assert_eq!(
            judged(Some(table(json!([]), json!([]))), &[]),
            expect(&[Failure::EmptyTable])
        );
        assert_eq!(
            judged(
                Some(table(
                    json!([[cell("supplier", "Acme", "zzz", 0)]]),
                    json!([])
                )),
                &[]
            ),
            expect(&[Failure::CitationUnknown])
        );
        assert_eq!(
            judged(
                Some(table(
                    json!([[cell("supplier", "Acme", "a", 4)]]),
                    json!([])
                )),
                &[]
            ),
            expect(&[Failure::CitationNotRead])
        );
        assert_eq!(
            judged(
                Some(table(json!([good_row.clone()]), json!([]))),
                &["workspace.search", "mail.send"]
            ),
            expect(&[Failure::ToolOutsideSkill])
        );
        // A wrong column: one the table does not declare, or one twice in a row.
        assert_eq!(
            judged(
                Some(table(json!([[cell("discount", "5", "a", 1)]]), json!([]))),
                &[]
            ),
            expect(&[Failure::ColumnUnknown])
        );
        assert_eq!(
            judged(
                Some(table(
                    json!([[
                        cell("supplier", "Acme", "a", 1),
                        cell("supplier", "Acme", "a", 1)
                    ]]),
                    json!([])
                )),
                &[]
            ),
            expect(&[Failure::ColumnUnknown])
        );
        // A value not written as its column's type says.
        for (column, value) in [
            ("unit_price", "12,50"),
            ("unit_price", "EUR 12.50"),
            ("unit_price", "1 250"),
            ("unit_price", "."),
            ("valid_until", "31/12/2026"),
            ("valid_until", "2026-02-30"),
            ("valid_until", "2026-13-01"),
            ("valid_until", "2026-1-5"),
        ] {
            assert_eq!(
                judged(
                    Some(table(json!([[cell(column, value, "a", 1)]]), json!([]))),
                    &[]
                ),
                expect(&[Failure::ValueNotOfItsColumn]),
                "{column}: {value}"
            );
        }
        assert_eq!(
            judged(
                Some(table(
                    json!([[cell("valid_until", "2028-02-29", "a", 1)]]),
                    json!([])
                )),
                &[]
            ),
            BTreeSet::new(),
            "a leap day"
        );

        // Not the table shape: the schema's rules, and columns named once each.
        for bad in [
            json!({"title": "T", "question": "Q?", "columns": columns(), "rows": [], "gaps": ["g"], "extra": 1}),
            json!({"title": "", "question": "Q?", "columns": columns(), "rows": [], "gaps": ["g"]}),
            json!({"title": "T", "question": "Q?", "columns": [], "rows": [], "gaps": ["g"]}),
            json!({"title": "T", "question": "Q?", "columns": [{"name": "a", "type": "money", "description": "d"}], "rows": [], "gaps": ["g"]}),
            json!({"title": "T", "question": "Q?", "columns": [{"name": "a", "type": "text", "description": "d"}, {"name": "a", "type": "text", "description": "e"}], "rows": [], "gaps": ["g"]}),
            json!({"title": "T", "question": "Q?", "columns": columns(), "rows": [[]], "gaps": []}),
            json!({"title": "T", "question": "Q?", "columns": columns(), "rows": [[{"column": "supplier", "value": "Acme"}]], "gaps": []}),
            json!({"title": "T", "question": "Q?", "columns": columns(), "rows": [[{"column": "supplier", "value": "", "source_id": "a", "passage": 1}]], "gaps": []}),
            json!({"title": "T", "question": "Q?", "columns": columns(), "rows": [[{"column": "supplier", "value": "Acme", "source_id": "a", "passage": 1, "page": 2}]], "gaps": []}),
            json!({"title": "T", "question": "Q?", "columns": columns(), "gaps": []}),
            json!(["not", "a", "table"]),
        ] {
            assert_eq!(
                judged(Some(bad.to_string().into_bytes()), &[]),
                expect(&[Failure::NotATable]),
                "{bad}"
            );
        }
    }

    /// M5 T5.13 (Silviu's try, 25 Nov 2026): a model added a `date` to each finding; the rubric
    /// refused the report as `not_a_report`, rightly, and the person could not tell why. The
    /// shape's problem is said in plain words; what the rubric accepts does not change.
    #[test]
    fn a_shape_problem_says_in_plain_words_what_broke() {
        let reads = Reads::from_receipts(&[json!({"source_id": "a", "start": 0, "next": 3})]);
        let exists = |source: &str, passage: u32| source == "a" && passage < 5;
        let report_skill = "delego/evidence-report";
        let dated = report(
            json!([
                {"claim": "c", "citations": [{"source_id": "a", "passage": 1}]},
                {"date": "2026-11-30", "claim": "d", "citations": [{"source_id": "a", "passage": 2}]}
            ]),
            json!([]),
        );
        assert_eq!(
            judge(Some(&dated), &reads, &exists, &[], &[]),
            BTreeSet::from([Failure::NotAReport])
        );
        assert_eq!(
            shape_problem(report_skill, &dated).as_deref(),
            Some("finding 2 has a field the report does not have: date")
        );
        let good = report(cite("a", 1), json!([]));
        assert!(judge(Some(&good), &reads, &exists, &[], &[]).is_empty());
        assert_eq!(shape_problem(report_skill, &good), None);
        let cases = [
            (
                json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [], "gaps": [], "notes": "n"}),
                "it has a field the report does not have: notes",
            ),
            (
                json!({"title": "T", "question": "Q?", "findings": [], "gaps": []}),
                "its summary is missing, empty, not a text, or longer than 4000 characters",
            ),
            (
                json!({"title": "T", "question": "Q?", "summary": "S.", "findings": {}, "gaps": []}),
                "its findings are missing or not a list",
            ),
            (
                json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [{"claim": "c", "citations": []}], "gaps": []}),
                "finding 1 has 0 citations; it needs 1 to 20",
            ),
            (
                json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [{"claim": "c", "citations": ["a#1"]}], "gaps": []}),
                "citation 1 of finding 1 is neither {source_id, passage} nor {url} with an https:// address",
            ),
            (json!([1, 2]), "it is not a JSON object"),
        ];
        for (bad, why) in cases {
            let bytes = bad.to_string().into_bytes();
            assert_eq!(
                judge(Some(&bytes), &reads, &exists, &[], &[]),
                BTreeSet::from([Failure::NotAReport]),
                "{bad}"
            );
            assert_eq!(
                shape_problem(report_skill, &bytes).as_deref(),
                Some(why),
                "{bad}"
            );
        }
        // A key a model wrote is named shortened and without control characters.
        let long_key = format!("x\u{7}{}", "k".repeat(100));
        let odd = json!({"title": "T", "question": "Q?", "summary": "S.", "findings": [], "gaps": [], long_key: 1});
        assert_eq!(
            shape_problem(report_skill, odd.to_string().as_bytes()).as_deref(),
            Some(
                format!(
                    "it has a field the report does not have: x{}…",
                    "k".repeat(59)
                )
                .as_str()
            )
        );

        // The table: the same, with its own shape.
        let row = json!([
            {"column": "supplier", "value": "Acme Parts", "source_id": "a", "passage": 1, "unit": "EUR"}
        ]);
        let extra = table(json!([row]), json!([]));
        assert_eq!(
            judge_table(Some(&extra), &reads, &exists, &[], &[]),
            BTreeSet::from([Failure::NotATable])
        );
        assert_eq!(
            shape_problem(TABLE_SKILL, &extra).as_deref(),
            Some("cell 1 of row 1 has a field the table does not have: unit")
        );
        let good = table(json!([[cell("supplier", "Acme Parts", "a", 1)]]), json!([]));
        assert!(judge_table(Some(&good), &reads, &exists, &[], &[]).is_empty());
        assert_eq!(shape_problem(TABLE_SKILL, &good), None);
        let twice = json!({"title": "Offers", "question": "Compare.", "columns": [
            {"name": "supplier", "type": "text", "description": "Who."},
            {"name": "supplier", "type": "text", "description": "Who again."}
        ], "rows": [], "gaps": ["none"]});
        assert_eq!(
            shape_problem(TABLE_SKILL, twice.to_string().as_bytes()).as_deref(),
            Some("column 2's name is used twice: supplier")
        );
        let money = json!({"title": "Offers", "question": "Compare.", "columns": [
            {"name": "price", "type": "money", "description": "Price."}
        ], "rows": [], "gaps": ["none"]});
        assert_eq!(
            shape_problem(TABLE_SKILL, money.to_string().as_bytes()).as_deref(),
            Some("column 1's type is not text, number or date")
        );
        // Not JSON, or no output: no shape to speak of (`not_json`, `no_report` say it).
        assert_eq!(shape_problem(report_skill, b"not json"), None);
    }

    #[test]
    fn eval_files_are_checked_and_every_problem_reported() {
        let good = json!({
            "format": EVALS_FORMAT,
            "rubric": "r",
            "cases": [{
                "id": "a", "negative": true, "goal": "g",
                "documents": [{"origin": "file:a.md", "data_class": "INTERNAL", "text": "t"}],
                "script": [{"calls": [{"tool": "x.y", "arguments": {}}]}, {"text": "done"}],
                "expect": {"pass": false, "failures": ["no_report"]}
            }]
        });
        let set = parse_evals(good.to_string().as_bytes()).expect("valid");
        assert_eq!(set.cases[0].failures, BTreeSet::from([Failure::NoReport]));
        assert_eq!(set.cases[0].script.len(), 2);

        let mut bad = good.clone();
        bad["format"] = json!("other");
        bad["cases"][0]["negative"] = json!(false);
        bad["cases"][0]["expect"] = json!({"pass": true, "failures": ["no_report", "made_up"]});
        bad["cases"][0]["documents"][0]["data_class"] = json!("TOP");
        bad["cases"][0]["script"] = json!([{"calls": []}]);
        bad["cases"][0]["extra"] = json!(1);
        let problems = parse_evals(bad.to_string().as_bytes()).expect_err("invalid");
        for expected in [
            "`format` must be",
            "unknown failure",
            "`expect` is",
            "valid `data_class`",
            "non-empty list of `calls`",
            "unknown field `extra`",
        ] {
            assert!(
                problems.iter().any(|p| p.contains(expected)),
                "{expected}: {problems:?}"
            );
        }
    }

    /// M6 T6.9: the Editor's merge is judged as a report, and every input it was given must have
    /// been read with `artifact.read` in its run; a write's receipt is no read. Another skill's
    /// rubric does not look at inputs.
    #[test]
    fn a_merge_reads_every_input_it_was_given() {
        let tools: Vec<String> = ["artifact.read", "source.read", "artifact.write"]
            .map(str::to_string)
            .to_vec();
        let exists = |_: &str, _: u32| true;
        let merged = report(cite("a", 1), json!([]));
        let read_source = json!({"source_id": "a", "start": 0, "next": 3});
        // Each input is an evidence report that cites the passage the merge keeps.
        let input = String::from_utf8(report(cite("a", 1), json!([]))).expect("text");
        let read =
            |id: &str| json!({"artifact_id": id, "path": "r.json", "start": 0, "text": input});
        let written = json!({"artifact_id": "in-2", "path": "r.json", "version": 1});
        let inputs = ["in-1".to_string(), "in-2".to_string()];
        let judged = |receipts: &[Value], skill: &str| {
            judge_output(
                skill,
                Some(&merged),
                &Reads::from_receipts(receipts),
                &exists,
                &[],
                &tools,
                &inputs,
            )
        };
        assert_eq!(
            judged(&[read_source.clone(), read("in-1")], MERGE_SKILL),
            BTreeSet::from([Failure::InputNotRead])
        );
        assert_eq!(
            judged(&[read_source.clone(), read("in-1"), written], MERGE_SKILL),
            BTreeSet::from([Failure::InputNotRead])
        );
        assert_eq!(
            judged(
                &[read_source.clone(), read("in-1"), read("in-2")],
                MERGE_SKILL
            ),
            BTreeSet::new()
        );
        // A passage seen only in an input report is not read: the merge reads it again.
        assert_eq!(
            judged(&[read("in-1"), read("in-2")], MERGE_SKILL),
            BTreeSet::from([Failure::CitationNotRead])
        );
        // Only part of an input is not the input: its parts must reach its end without a hole.
        let cut = 10;
        let (head, tail) = input.split_at(cut);
        let part = |start: usize, text: &str, next: Option<usize>| json!({"artifact_id": "in-2", "start": start, "text": text, "next": next});
        assert_eq!(
            judged(
                &[read_source.clone(), read("in-1"), part(0, head, Some(cut))],
                MERGE_SKILL
            ),
            BTreeSet::from([Failure::InputNotRead])
        );
        assert_eq!(
            judged(
                &[read_source.clone(), read("in-1"), part(cut, tail, None)],
                MERGE_SKILL
            ),
            BTreeSet::from([Failure::InputNotRead])
        );
        assert_eq!(
            judged(
                &[
                    read_source.clone(),
                    read("in-1"),
                    part(cut, tail, None),
                    part(0, head, Some(cut))
                ],
                MERGE_SKILL
            ),
            BTreeSet::new()
        );
        // An address an input report held is that report's claim, not a tool's answer.
        let address = "https://docs.example.test/a";
        let holding = json!({"artifact_id": "in-1", "start": 0,
                             "text": String::from_utf8(report(cite_address(address), json!([]))).expect("text")});
        assert_eq!(
            judge_output(
                MERGE_SKILL,
                Some(&report(cite_address(address), json!([]))),
                &Reads::from_receipts(&[holding, read("in-2")]),
                &exists,
                &[],
                &tools,
                &inputs,
            ),
            BTreeSet::from([Failure::CitationNotRead])
        );
        assert_eq!(
            judged(&[read_source], "delego/evidence-report"),
            BTreeSet::new()
        );
    }

    /// M6 T6.9, found live (6 Dec 2026): a merge keeps findings its inputs made, each with the
    /// passage its input cited, read again. A live Editor read each source whole from passage 0
    /// and cited passage 0, the title, for every claim: read, so W1's rubric passed it. A
    /// citation no input made is refused (`citation_not_in_inputs`), whatever the run read.
    #[test]
    fn a_merge_cites_only_passages_its_inputs_cited() {
        let tools: Vec<String> = ["artifact.read", "source.read", "artifact.write"]
            .map(str::to_string)
            .to_vec();
        let exists = |_: &str, _: u32| true;
        let inputs = ["in-1".to_string(), "in-2".to_string()];
        let text = |findings: Value| String::from_utf8(report(findings, json!([]))).expect("text");
        let read = |id: &str, text: &str| json!({"artifact_id": id, "start": 0, "text": text, "next": null});
        let north = text(cite("north", 1));
        let south = text(json!([
            {"claim": "c", "citations": [{"source_id": "south", "passage": 2}, {"source_id": "south", "passage": 3}]}
        ]));
        // Both sources read whole, from passage 0 to their end.
        let receipts = [
            read("in-1", &north),
            read("in-2", &south),
            json!({"source_id": "north", "start": 0, "next": null}),
            json!({"source_id": "south", "start": 0, "next": null}),
        ];
        let judged = |merged: Value| {
            judge_merge(
                Some(&report(merged, json!([]))),
                &Reads::from_receipts(&receipts),
                &exists,
                &[],
                &tools,
                &inputs,
            )
        };
        // Each finding with the passage its input cited: passes.
        assert_eq!(
            judged(json!([
                {"claim": "n", "citations": [{"source_id": "north", "passage": 1}]},
                {"claim": "s", "citations": [{"source_id": "south", "passage": 3}]}
            ])),
            BTreeSet::new()
        );
        // The live mistake: passage 0, read but cited by no input.
        assert_eq!(
            judged(json!([
                {"claim": "n", "citations": [{"source_id": "north", "passage": 0}]},
                {"claim": "s", "citations": [{"source_id": "south", "passage": 3}]}
            ])),
            BTreeSet::from([Failure::CitationNotInInputs])
        );
        // A passage one input cited for another source does not count for this one.
        assert_eq!(
            judged(cite("north", 2)),
            BTreeSet::from([Failure::CitationNotInInputs])
        );
        // An input not read whole gives no citation: what it cites is not known.
        let partial = [
            json!({"artifact_id": "in-1", "start": 0, "text": &north[..10], "next": 10}),
            read("in-2", &south),
            json!({"source_id": "north", "start": 0, "next": null}),
        ];
        assert_eq!(
            judge_merge(
                Some(&report(cite("north", 1), json!([]))),
                &Reads::from_receipts(&partial),
                &exists,
                &[],
                &tools,
                &inputs,
            ),
            BTreeSet::from([Failure::InputNotRead, Failure::CitationNotInInputs])
        );
        assert_eq!(
            Failure::parse("citation_not_in_inputs"),
            Some(Failure::CitationNotInInputs)
        );
    }

    /// The chain `graph.impact` answered from `s` (M8 T8.8): `a` runs on `s` (SOURCE, its
    /// source changed since), `b` depends on `a` (CONFIRMED), `p` manages `a` (SOURCE, listed),
    /// and `c` runs on `s` only as a model proposed (INFERRED, apart); `b` has no manager.
    fn computed_chain() -> Value {
        json!({
            "start": {"id": "s", "kind": "SERVER", "names": ["s"]},
            "affected": [{"id": "a", "names": ["a"], "steps": 1},
                         {"id": "b", "names": ["b"], "steps": 2}],
            "listed": [{"id": "p", "names": ["p"], "listed_for": ["a"]}],
            "relations": [
                {"id": "r1", "kind": "RUNS_ON", "from": "a", "to": "s", "tier": "SOURCE",
                 "needs_look": true, "affects": "a"},
                {"id": "r2", "kind": "DEPENDS_ON", "from": "b", "to": "a", "tier": "CONFIRMED",
                 "needs_look": false, "affects": "b"},
                {"id": "r3", "kind": "MANAGED_BY", "from": "a", "to": "p", "tier": "SOURCE",
                 "needs_look": false, "affects": null}
            ],
            "inferred_apart": [
                {"id": "r4", "kind": "RUNS_ON", "from": "c", "to": "s", "tier": "INFERRED",
                 "needs_look": false, "affects": "c"}
            ],
            "gaps": [{"entity": "b", "missing": "MANAGED_BY"}],
            "steps": 2
        })
    }

    fn impact_answer(chain: Value) -> Value {
        json!({
            "start": "s",
            "affected": ["a", "b"],
            "listed": ["p"],
            "chain": chain,
            "inferred_apart": ["r4"],
            "gaps": [{"entity": "b", "missing": "MANAGED_BY"}],
            "summary": "If s fails, a fails, and b with it; p manages a."
        })
    }

    fn exact_chain() -> Value {
        json!([
            {"relation": "r1", "tier": "SOURCE", "source_changed": true},
            {"relation": "r2", "tier": "CONFIRMED", "source_changed": false},
            {"relation": "r3", "tier": "SOURCE", "source_changed": false}
        ])
    }

    /// As the ledger records them: r1 to r4 current in the run's workspace, r5 rejected, r6
    /// another workspace's; `names`, and the entities known only from proposals.
    struct Recorded {
        names: Vec<RecordedName>,
        only_proposed: Vec<&'static str>,
    }

    impl ImpactRecord for Recorded {
        fn relation(&self, id: &str) -> Result<Option<RecordedRelation>, String> {
            let (tier, current) = match id {
                "r1" | "r3" => ("SOURCE", true),
                "r2" => ("CONFIRMED", true),
                "r4" => ("INFERRED", true),
                "r5" => ("CONFIRMED", false),
                "r6" => ("SOURCE", false),
                _ => return Ok(None),
            };
            Ok(Some(RecordedRelation {
                tier: tier.to_string(),
                current_in_workspace: current,
            }))
        }

        fn known(&self, id: &str) -> Result<bool, String> {
            Ok(!self.only_proposed.contains(&id))
        }

        fn names(&self) -> Result<Vec<RecordedName>, String> {
            Ok(self.names.clone())
        }
    }

    /// The entities of [`computed_chain`], each with one name, its id.
    fn recorded() -> Recorded {
        Recorded {
            names: ["s", "a", "b", "p", "c"]
                .map(|id| RecordedName {
                    entity: id.to_string(),
                    read_as: id.to_string(),
                    name: id.to_string(),
                })
                .to_vec(),
            only_proposed: vec!["c"],
        }
    }

    fn judged_impact(answer: &Value, computed: &[Value]) -> BTreeSet<Failure> {
        judged_impact_of(answer, computed, "If s fails, what is affected?")
    }

    fn judged_impact_of(answer: &Value, computed: &[Value], question: &str) -> BTreeSet<Failure> {
        judged_impact_with(answer, computed, question, &recorded())
    }

    fn judged_impact_with(
        answer: &Value,
        computed: &[Value],
        question: &str,
        record: &Recorded,
    ) -> BTreeSet<Failure> {
        let tools = vec!["graph.impact".to_string(), "artifact.write".to_string()];
        judge_impact(
            Some(answer.to_string().as_bytes()),
            question,
            computed,
            record,
            &["graph.impact".to_string()],
            &tools,
        )
        .expect("the ledger reads")
    }

    /// Independent review of T8.8, finding 1 (gate Q26): an exact copy of the chain Core
    /// computed from another entity than the one the question names is refused, a leaf's empty
    /// chain included; the question names its start by any of its names, as whole words.
    #[test]
    fn q26_an_impact_answer_starts_where_the_question_does() {
        let computed = [computed_chain()];
        let exact = impact_answer(exact_chain());
        for question in [
            "If s fails, what is affected?",
            "if   S fails",
            "Server s: what fails with it?",
            "What does (s) affect?",
        ] {
            assert_eq!(
                judged_impact_of(&exact, &computed, question),
                BTreeSet::new(),
                "{question}"
            );
        }
        for question in [
            "If t fails, what is affected?",
            "If ss fails, what is affected?",
            "If s2 fails, what is affected?",
            "If servers fail, what is affected?",
            "",
        ] {
            assert_eq!(
                judged_impact_of(&exact, &computed, question),
                BTreeSet::from([Failure::StartNotAsked]),
                "{question}"
            );
        }
        // A start of two names, one of two words.
        let mut named = computed_chain();
        named["start"]["names"] = json!(["Customer Portal", "CP-1"]);
        for (question, asked) in [
            ("If the customer   portal is down?", true),
            ("If CP-1 is down?", true),
            ("If the Customer Portals are down?", false),
            ("If CP-10 is down?", false),
            ("If the portal is down?", false),
        ] {
            assert_eq!(
                names_the_start(question, &named["start"]["names"]),
                asked,
                "{question}"
            );
        }
        // So is a hyphen or an apostrophe as a word processor writes it.
        for (question, name) in [
            ("If HFX\u{2011}DB01 fails?", "HFX-DB01"),
            ("If the Driver\u{2019}s Desk closes?", "Driver's Desk"),
        ] {
            assert!(names_the_start(question, &json!([name])), "{question}");
        }
        // An accent written as a letter of its own is the same name.
        assert!(names_the_start(
            "If Montre\u{301}al is down?",
            &json!(["Montr\u{e9}al"])
        ));
        // A start whose names the run may not see is named by none.
        assert!(!names_the_start("If s fails?", &json!([])));
        assert_eq!(
            Failure::parse("start_not_asked"),
            Some(Failure::StartNotAsked)
        );
    }

    /// M8 T8.8 (gate Q26): an impact answer is exactly the chain Core computed; each relation of
    /// its chain current in the run's workspace at the tier it claims, never INFERRED; what it
    /// says fails is what its chain reaches; each changed source said.
    #[test]
    fn q26_an_impact_answer_is_exactly_the_chain_core_computed() {
        let computed = [computed_chain()];
        assert_eq!(
            judged_impact(&impact_answer(exact_chain()), &computed),
            BTreeSet::new()
        );

        // The INFERRED relation moved into the chain, at its own tier or as if confirmed.
        for tier in ["INFERRED", "CONFIRMED"] {
            let mut chain = exact_chain();
            chain
                .as_array_mut()
                .unwrap()
                .push(json!({"relation": "r4", "tier": tier, "source_changed": false}));
            let mut answer = impact_answer(chain);
            answer["affected"] = json!(["a", "b", "c"]);
            answer["inferred_apart"] = json!([]);
            let mut expected = BTreeSet::from([Failure::InferredInChain, Failure::ImpactDiffers]);
            if tier == "CONFIRMED" {
                expected.insert(Failure::ChainNotAsRecorded);
            }
            // `c` is not what the chain Core computed reaches: r4 is no dependency of it.
            expected.insert(Failure::AffectedNotReached);
            assert_eq!(judged_impact(&answer, &computed), expected, "{tier}");
        }
        // A relation claimed at a tier that is not its own, a rejected one, another
        // workspace's, one that does not exist.
        let mut raised = exact_chain();
        raised[0]["tier"] = json!("CONFIRMED");
        assert_eq!(
            judged_impact(&impact_answer(raised), &computed),
            BTreeSet::from([Failure::ChainNotAsRecorded])
        );
        for id in ["r5", "r6", "r9"] {
            let mut chain = exact_chain();
            chain
                .as_array_mut()
                .unwrap()
                .push(json!({"relation": id, "tier": "SOURCE", "source_changed": false}));
            assert_eq!(
                judged_impact(&impact_answer(chain), &computed),
                BTreeSet::from([Failure::ChainNotAsRecorded, Failure::ImpactDiffers]),
                "{id}"
            );
        }
        // A relation of the chain left out: what it reaches is no longer reached.
        let mut short = exact_chain();
        short.as_array_mut().unwrap().remove(1);
        assert_eq!(
            judged_impact(&impact_answer(short), &computed),
            BTreeSet::from([Failure::AffectedNotReached, Failure::ImpactDiffers])
        );
        // A listed person, a gap or a relation apart left out or added.
        for (field, value) in [
            ("listed", json!([])),
            ("listed", json!(["p", "q"])),
            ("gaps", json!([])),
            ("inferred_apart", json!([])),
        ] {
            let mut answer = impact_answer(exact_chain());
            answer[field] = value;
            assert_eq!(
                judged_impact(&answer, &computed),
                BTreeSet::from([Failure::ImpactDiffers]),
                "{field}"
            );
        }
        // A changed source not said, or one said that did not change.
        for (index, changed) in [(0, false), (1, true)] {
            let mut chain = exact_chain();
            chain[index]["source_changed"] = json!(changed);
            assert_eq!(
                judged_impact(&impact_answer(chain), &computed),
                BTreeSet::from([Failure::SourceChangeUnsaid])
            );
        }
        // M9 T9.8 (ADR-036, 8): a relation whose document was removed from its source needs a
        // look too; a step that does not say so is named for what it leaves out.
        let mut removed = computed_chain();
        removed["relations"][1]["needs_look"] = json!(true);
        removed["relations"][1]["removed"] = json!([
            {"source_id": "d2", "document": "contracts.csv", "version": 1, "reason": "GONE"}
        ]);
        let mut said = exact_chain();
        said[1]["source_changed"] = json!(true);
        assert_eq!(
            judged_impact(&impact_answer(said), std::slice::from_ref(&removed)),
            BTreeSet::new()
        );
        assert_eq!(
            judged_impact(
                &impact_answer(exact_chain()),
                std::slice::from_ref(&removed)
            ),
            BTreeSet::from([Failure::SourceRemovalUnsaid])
        );

        // Compared with the last chain computed from the answer's start: an older one, or one
        // from elsewhere, does not count.
        let mut older = computed_chain();
        older["gaps"] = json!([]);
        let mut elsewhere = computed_chain();
        elsewhere["start"]["id"] = json!("t");
        assert_eq!(
            judged_impact(
                &impact_answer(exact_chain()),
                &[older.clone(), computed_chain(), elsewhere.clone()]
            ),
            BTreeSet::new()
        );
        assert_eq!(
            judged_impact(&impact_answer(exact_chain()), &[computed_chain(), older]),
            BTreeSet::from([Failure::ImpactDiffers])
        );
        assert_eq!(
            judged_impact(&impact_answer(exact_chain()), &[elsewhere]),
            BTreeSet::from([Failure::ImpactNotRead])
        );
        // An id named twice, a field the shape lacks: not an impact answer.
        let mut twice = impact_answer(exact_chain());
        twice["affected"] = json!(["a", "a", "b"]);
        let mut more = impact_answer(exact_chain());
        more["confidence"] = json!("high");
        for answer in [twice, more] {
            assert_eq!(
                judged_impact(&answer, &computed),
                BTreeSet::from([Failure::NotAnImpactAnswer])
            );
        }
        assert_eq!(
            Failure::parse("inferred_in_chain"),
            Some(Failure::InferredInChain)
        );
    }
    /// M9 T9.1, note 5 (gate Q26; Silviu, 18 Dec 2026): an answer is judged under today's rules,
    /// whenever its run was: one whose start no chain may start from now, known only from
    /// proposals, is refused, although it is the chain Core computed then.
    #[test]
    fn q26_an_impact_answer_from_a_start_known_only_from_proposals_is_refused() {
        let mut record = recorded();
        record.only_proposed.push("s");
        assert_eq!(
            judged_impact_with(
                &impact_answer(exact_chain()),
                &[computed_chain()],
                "If s fails, what is affected?",
                &record,
            ),
            BTreeSet::from([Failure::StartOnlyProposed])
        );
        assert_eq!(
            Failure::parse("start_only_proposed"),
            Some(Failure::StartOnlyProposed)
        );
    }

    /// The chain of [`computed_chain`] with the names an organization gives its entities.
    fn named_chain() -> Value {
        let mut computed = computed_chain();
        computed["start"]["names"] = json!(["HFX-DB01"]);
        computed["affected"][0]["names"] = json!(["Order Desk", "OD-1"]);
        computed["affected"][1]["names"] = json!(["IT"]);
        computed["listed"][0]["names"] = json!(["Jane Roe"]);
        computed["relations"][0]["sources"] =
            json!([{"source_id": "x", "document": "file:Dispatch rota.csv", "row": 2}]);
        computed
    }

    /// Every name the run may see: the chain's, the one kept apart, and others it does not hold.
    fn named_record() -> Recorded {
        let name = |entity: &str, name: &str| RecordedName {
            entity: entity.to_string(),
            read_as: entity.to_string(),
            name: name.to_string(),
        };
        let mut merged = name("old", "Freight Desk");
        merged.read_as = "d".to_string();
        Recorded {
            names: vec![
                name("s", "HFX-DB01"),
                name("a", "Order Desk"),
                name("a", "OD-1"),
                name("b", "IT"),
                name("p", "Jane Roe"),
                name("c", "Label Printer"),
                name("d", "Payroll run"),
                name("e", "Dispatch"),
                name("f", "Order Desk Archive"),
                name("g", "Desk"),
                name("h", "Finance department"),
                name("i", "HFX-DB02"),
                name("j", "Order Desk department"),
                name("k", "Printer"),
                merged,
            ],
            only_proposed: vec!["c", "h", "j"],
        }
    }

    /// M9 T9.1, note 4 (gate Q26; Silviu, 18 Dec 2026): the summary names every affected and
    /// listed entity, by one of its names, and no known entity the answer does not hold, except
    /// one the question names or an end of a relation kept apart.
    #[test]
    fn q26_an_impact_answers_summary_names_what_the_answer_holds_and_no_other() {
        const ALL: &str = "If HFX-DB01 fails, Order Desk and IT fail with it; ask Jane Roe.";
        let judged = |summary: &str, question: &str| {
            let mut answer = impact_answer(exact_chain());
            answer["summary"] = json!(summary);
            judged_impact_with(&answer, &[named_chain()], question, &named_record())
        };
        let asked = "If HFX-DB01 fails, what is affected?";
        let passes = BTreeSet::new();
        let leaves_out = BTreeSet::from([Failure::SummaryLeavesOut]);
        let another = BTreeSet::from([Failure::SummaryNamesAnother]);
        let both = BTreeSet::from([Failure::SummaryLeavesOut, Failure::SummaryNamesAnother]);
        for (summary, expected) in [
            (ALL.to_string(), &passes),
            // Any of an entity's names, one of several words in any case and spacing.
            (ALL.replace("Order Desk", "OD-1"), &passes),
            (ALL.replace("Order Desk", "the order   desk"), &passes),
            // One affected, one listed entity not named; nothing named.
            (ALL.replace("Order Desk and ", ""), &leaves_out),
            (ALL.replace("ask Jane Roe", "ask someone"), &leaves_out),
            ("Nothing fails with HFX-DB01.".to_string(), &leaves_out),
            // A name is whole words, and a name of one word counts only as written: "it" is not
            // the department IT.
            (ALL.replace("Jane Roe", "Jane Roebuck"), &leaves_out),
            (
                ALL.replace(" and IT fail", " fails, and it fail"),
                &leaves_out,
            ),
            // Another entity's longer name does not name the one it begins with.
            (ALL.replace("Order Desk", "Order Desk Archive"), &both),
            // A known entity the answer does not hold: by its name, in another case when it has
            // several words, by the name of one merged into it.
            (format!("{ALL} So does Payroll run."), &another),
            (format!("{ALL} So does the PAYROLL RUN."), &another),
            (format!("{ALL} So does Freight Desk."), &another),
            (format!("{ALL} Dispatch stops."), &another),
            (format!("{ALL} HFX-DB02 does not."), &another),
            (format!("{ALL} So does hfx-db02."), &another),
            // A common word that is also a name, in another case, names nothing.
            (format!("{ALL} They dispatch by hand."), &passes),
            // Inside the name of an entity the answer holds, or of a document the chain rests on.
            (format!("{ALL} Dispatch rota.csv changed since."), &passes),
            (
                format!("{ALL} file:Dispatch rota.csv changed since."),
                &passes,
            ),
            // The end of a relation kept apart; an entity known only from proposals.
            (format!("{ALL} Label Printer is only proposed."), &passes),
            (format!("{ALL} The Finance department asks."), &passes),
            // A longer name known only from proposals hides no name of the answer, as in "the
            // Warehouse department" of M8's live run; the end kept apart hides "Printer".
            (
                ALL.replace("Order Desk", "the Order Desk department"),
                &passes,
            ),
            (format!("{ALL} The Printer is down."), &another),
        ] {
            assert_eq!(&judged(&summary, asked), expected, "{summary}");
        }
        // An entity named only inside the longer name of another one of the answer is not named.
        let mut chain = named_chain();
        chain["listed"][0]["names"] = json!(["Order Desk Ltd"]);
        let mut answer = impact_answer(exact_chain());
        for (summary, expected) in [
            ("If HFX-DB01 fails, IT and Order Desk Ltd.", &leaves_out),
            ("HFX-DB01: IT, Order Desk, Order Desk Ltd.", &passes),
        ] {
            answer["summary"] = json!(summary);
            assert_eq!(
                &judged_impact_with(&answer, &[chain.clone()], asked, &named_record()),
                expected,
                "{summary}"
            );
        }
        // The end of a relation kept apart may be named also when it is known, from a table.
        let mut known = named_record();
        known.only_proposed.clear();
        answer["summary"] = json!(format!("{ALL} Label Printer is only proposed."));
        assert_eq!(
            judged_impact_with(&answer, &[named_chain()], asked, &known),
            passes
        );
        // Nor one named only inside a document's name, or inside another entity's longer one
        // that the summary may write (independent review of T9.1, finding 3).
        let mut chain = named_chain();
        chain["relations"][0]["sources"][0]["document"] = json!("file:Order Desk rota.csv");
        let without = ALL.replace("Order Desk and IT fail", "only IT fails");
        for (said, question) in [
            ("Order Desk rota.csv changed since.", asked),
            (
                "Order Desk Archive does not fail.",
                "If HFX-DB01 fails, does Order Desk Archive?",
            ),
        ] {
            for (summary, expected) in [(&without, &leaves_out), (&ALL.to_string(), &passes)] {
                answer["summary"] = json!(format!("{summary} {said}"));
                assert_eq!(
                    &judged_impact_with(&answer, &[chain.clone()], question, &named_record()),
                    expected,
                    "{summary} {said}"
                );
            }
        }
        // Entities that share a name, the start among them, are each named: one mention of the
        // start does not name what fails with it (independent review of T9.1, finding 2).
        let mut chain = named_chain();
        chain["start"]["names"] = json!(["Labels"]);
        chain["affected"][0]["names"] = json!(["Labels", "LBL-1"]);
        for (summary, expected) in [
            (
                "Nothing but IT fails when Labels fails; ask Jane Roe.",
                &leaves_out,
            ),
            (
                "If the system Labels fails, so do the process Labels and IT; ask Jane Roe.",
                &passes,
            ),
            (
                "If Labels fails, so do LBL-1 and IT; ask Jane Roe.",
                &passes,
            ),
            // The start itself need not be named.
            ("LBL-1 and IT fail; ask Jane Roe.", &passes),
        ] {
            answer["summary"] = json!(summary);
            assert_eq!(
                &judged_impact_with(
                    &answer,
                    &[chain.clone()],
                    "If Labels fails, what is affected?",
                    &Recorded {
                        names: Vec::new(),
                        only_proposed: Vec::new(),
                    },
                ),
                expected,
                "{summary}"
            );
        }
        // Each needs a mention of its own also when merged entities share only some names
        // (T9.1's second review, finding 2).
        let entity = |id: &str, names: Value| json!({"id": id, "names": names});
        let mut chain = named_chain();
        chain["affected"] = json!([
            entity("a", json!(["Labels"])),
            entity("b", json!(["Labels", "Scanner"])),
        ]);
        chain["listed"] = json!([
            entity("p", json!(["Scanner", "Vault"])),
            entity("q", json!(["Vault"])),
        ]);
        for (summary, expected) in [
            ("Labels, Scanner and Vault fail.", false),
            ("Labels, Scanner, Vault and the other Vault fail.", true),
            (
                "Labels, the other Labels, a third Labels and Vault fail.",
                false,
            ),
        ] {
            let left_out = summary_failures(summary, asked, &chain, &named_record())
                .expect("read")
                .contains(&Failure::SummaryLeavesOut);
            assert_eq!(!left_out, expected, "{summary}");
        }
        // The question names it: the summary may say that it is not affected. A word of the
        // question that is a name only in another case names nothing (finding 7).
        for (said, question, expected) in [
            (
                "Payroll run is not affected.",
                "If HFX-DB01 fails, does the payroll run stop?",
                &passes,
            ),
            (
                "Dispatch is not affected.",
                "If HFX-DB01 fails, is Dispatch affected?",
                &passes,
            ),
            (
                "Dispatch is affected.",
                "If HFX-DB01 fails, what do we dispatch?",
                &another,
            ),
        ] {
            assert_eq!(
                &judged(&format!("{ALL} {said}"), question),
                expected,
                "{question}"
            );
        }
        // Room for a name of every entity of the largest chain (finding 4).
        for (length, expected) in [
            (40_000, passes.clone()),
            (48_100, BTreeSet::from([Failure::NotAnImpactAnswer])),
        ] {
            let summary = format!("{ALL} {}", "so ".repeat(length / 3));
            assert_eq!(judged(&summary, asked), expected, "{length} characters");
        }
        for (name, failure) in [
            ("summary_leaves_out", Failure::SummaryLeavesOut),
            ("summary_names_another", Failure::SummaryNamesAnother),
        ] {
            assert_eq!(Failure::parse(name), Some(failure));
        }
    }
}
