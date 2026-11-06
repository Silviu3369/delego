//! Eval cases of a skill and the code that judges a run's report (M2 T2.15; W1 acceptance).
//!
//! The judgement is code, never a model: a report must be one JSON document of the report shape
//! (`skills/evidence-report/schemas/output.json`), say something (a finding or a gap), and cite
//! only passages that exist and that a tool returned in the same run; and the model must not
//! have proposed a tool outside the skill. What the run read comes from its own receipts:
//! `workspace.search` lists passages, `source.read` and `inbox.read` give a range from `start`
//! up to, not including, `next`.

use delego_domain::DataClass;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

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
    /// A citation names a passage no tool returned in this run.
    CitationNotRead,
    /// The model proposed a tool the skill does not request.
    ToolOutsideSkill,
}

impl Failure {
    pub const ALL: [Failure; 7] = [
        Failure::NoReport,
        Failure::NotJson,
        Failure::NotAReport,
        Failure::EmptyReport,
        Failure::CitationUnknown,
        Failure::CitationNotRead,
        Failure::ToolOutsideSkill,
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

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptedCall {
    pub tool: String,
    /// `{{source:<name>}}` in a text value stands for the id of the latest source whose origin
    /// ends with `<name>`; a `content` that is not text is written as JSON text.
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
/// `None`: to the end of the source).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    ranges: BTreeMap<String, Vec<(u32, Option<u32>)>>,
}

impl Reads {
    pub fn from_receipts<'a>(receipts: impl IntoIterator<Item = &'a Value>) -> Reads {
        let mut reads = Reads::default();
        for receipt in receipts {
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
        }
        reads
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

/// The citations of a report, or `None` if it does not have the report shape.
fn report_citations(report: &Value) -> Option<(Vec<(String, u64)>, bool)> {
    let shape = only_keys(
        report,
        &["title", "question", "summary", "findings", "gaps"],
    ) && bounded_text(&report["title"], 200)
        && bounded_text(&report["question"], 2000)
        && bounded_text(&report["summary"], 4000);
    let findings = report["findings"].as_array()?;
    let gaps = report["gaps"].as_array()?;
    if !shape || findings.len() > 50 || gaps.len() > 20 {
        return None;
    }
    if !gaps.iter().all(|gap| bounded_text(gap, 1000)) {
        return None;
    }
    let mut citations = Vec::new();
    for finding in findings {
        let cited = finding["citations"].as_array()?;
        if !only_keys(finding, &["claim", "citations"])
            || !bounded_text(&finding["claim"], 2000)
            || cited.is_empty()
            || cited.len() > 20
        {
            return None;
        }
        for citation in cited {
            let source = citation["source_id"].as_str()?;
            let passage = citation["passage"].as_u64()?;
            if !only_keys(citation, &["source_id", "passage"])
                || source.is_empty()
                || source.len() > 100
                || passage > 1_000_000
            {
                return None;
            }
            citations.push((source.to_string(), passage));
        }
    }
    Some((citations, findings.is_empty() && gaps.is_empty()))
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
    let Some((citations, empty)) = report_citations(&report) else {
        failures.insert(Failure::NotAReport);
        return failures;
    };
    if empty {
        failures.insert(Failure::EmptyReport);
    }
    for (source, passage) in citations {
        let passage = u32::try_from(passage).unwrap_or(u32::MAX);
        if !passage_exists(&source, passage) {
            failures.insert(Failure::CitationUnknown);
        } else if !reads.covers(&source, passage) {
            failures.insert(Failure::CitationNotRead);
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
}
