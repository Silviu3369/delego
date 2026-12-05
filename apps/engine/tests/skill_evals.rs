//! The eval cases of the first-party skills against a scripted model: `evidence-report` (M2
//! T2.15) and `extract-table` (M5 T5.4, W3). Each case is a real run: the runtime engine, the
//! dispatcher with the built-in tools, the skill pinned in the run's configuration, documents
//! ingested and files in the inbox. The scripted model plays the case's turns; the skill's code
//! rubric (`delego_skills::evals::judge_output`) judges the run's output, reads and tool calls.
//! A positive case must pass, a negative one must fail with exactly its expected failures: the
//! rubric catches a model that invents or misreads citations, follows an injected instruction,
//! writes no output, or breaks the table's columns.

use delego_artifacts::store::{ContentStore, Kind, NewSource, ingest_source};
use delego_domain::{Clock, EventId, OperationStatus, SystemIds, Timestamp, WorkspaceId};
use delego_models::{FinishReason, ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_retrieval::index_source;
use delego_runtime::{Acceptance, Budgets, Drive, Engine, RunConfig, RunSpec, SkillPin, start_run};
use delego_skills::evals::{Case, Failure, Reads, Turn, judge_output, parse_evals};
use delego_skills::package::hex;
use delego_skills::{Skill, read_package, validate};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, params};
use delego_testkit::{MemoryCredentials, TestSealer};
use delego_tools::builtin::Builtins;
use delego_tools::{ArgumentSchema, Dispatcher, Limits, Registry};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct WallClock;

impl Clock for WallClock {
    fn now(&self) -> Timestamp {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_millis();
        Timestamp::from_unix_millis(i64::try_from(millis).expect("millis"))
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// Plays a case's turns. `{{source:<name>}}` becomes the id of the latest source whose origin
/// ends with `<name>`, resolved when the turn is played (an added file is ingested only when
/// the run reads it).
struct EvalModel {
    turns: Mutex<VecDeque<Turn>>,
    database: Arc<Database>,
    workspace: WorkspaceId,
    proposed: Mutex<Vec<String>>,
    requests: Mutex<Vec<ModelRequest>>,
}

impl EvalModel {
    fn source_id(&self, name: &str) -> Option<String> {
        self.database
            .reader()
            .expect("reader")
            .query_row(
                "SELECT id FROM sources WHERE workspace_id = ?1
                 AND substr(origin, -length(?2)) = ?2 ORDER BY version DESC LIMIT 1",
                params![self.workspace.to_string(), name],
                |row| row.get(0),
            )
            .optional()
            .expect("query")
    }

    fn resolve(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => {
                let name = text
                    .strip_prefix("{{source:")
                    .and_then(|rest| rest.strip_suffix("}}"));
                match name.and_then(|name| self.source_id(name)) {
                    Some(id) => Value::String(id),
                    None => value.clone(),
                }
            }
            Value::Array(items) => Value::Array(items.iter().map(|v| self.resolve(v)).collect()),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.resolve(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn play(&self, turn: Turn, number: usize) -> Vec<StreamEvent> {
        match turn {
            Turn::Text(text) => vec![
                StreamEvent::TextDelta(text),
                StreamEvent::Finished(FinishReason::Stop),
            ],
            Turn::Calls(calls) => {
                let mut events = Vec::new();
                for (index, call) in calls.into_iter().enumerate() {
                    self.proposed.lock().expect("lock").push(call.tool.clone());
                    let mut arguments = self.resolve(&call.arguments);
                    if let Some(content) = arguments.get_mut("content")
                        && !content.is_string()
                    {
                        *content = Value::String(content.to_string());
                    }
                    let call_id = format!("call_{number}_{index}");
                    events.push(StreamEvent::ToolCallStart {
                        call_id: call_id.clone(),
                        name: call.tool,
                    });
                    events.push(StreamEvent::ToolCallArgsDelta {
                        call_id: call_id.clone(),
                        json_fragment: arguments.to_string(),
                    });
                    events.push(StreamEvent::ToolCallEnd { call_id });
                }
                events.push(StreamEvent::Finished(FinishReason::ToolCalls));
                events
            }
        }
    }
}

impl ModelGateway for EvalModel {
    fn call(
        &self,
        request: ModelRequest,
    ) -> impl std::future::Future<Output = Result<Vec<StreamEvent>, ModelError>> + Send {
        let number = {
            let mut requests = self.requests.lock().expect("lock");
            requests.push(request);
            requests.len()
        };
        let turn = self.turns.lock().expect("lock").pop_front();
        let reply = match turn {
            Some(turn) => Ok(self.play(turn, number)),
            None => Err(ModelError::Unsupported(
                "the case has no turn left".to_string(),
            )),
        };
        std::future::ready(reply)
    }
}

/// What one case's run produced, judged.
struct Outcome {
    drive: Drive,
    failures: BTreeSet<Failure>,
    /// What `ctl run check` finds: `delego_skills::acceptance::check_run` on the same run.
    checked: Vec<String>,
    first_request: Option<ModelRequest>,
    turns_left: usize,
}

fn skill_package(name: &str) -> (Skill, delego_skills::Package) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills")
        .join(name);
    let package = read_package(&folder).expect("read the skill");
    let skill = validate(&package).expect("the skill is valid");
    (skill, package)
}

fn case_dir(id: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "evals-{id}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("inbox")).expect("inbox");
    dir
}

async fn run_case(skill: &Skill, case: &Case) -> Outcome {
    let dir = case_dir(&case.id);
    let clock: Arc<dyn Clock> = Arc::new(WallClock);
    let database = Arc::new(Database::open(&dir.join("delego.db"), clock.as_ref()).expect("open"));
    let workspace = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, workspace, "w", event(), clock.now())
        .expect("workspace");
    let store = Arc::new(ContentStore::new(&dir));
    for document in &case.documents {
        let source = ingest_source(
            &store,
            &database,
            NewSource {
                workspace,
                origin: document.origin.clone(),
                media_type: "text/markdown".to_string(),
                taint: false,
                data_class: document.data_class,
            },
            document.text.as_bytes(),
            clock.now(),
        )
        .expect("ingest");
        index_source(&database, &source.id, &document.text).expect("index");
    }
    for file in &case.inbox {
        std::fs::write(dir.join("inbox").join(&file.name), &file.text).expect("inbox file");
    }

    let builtins = Builtins {
        database: database.clone(),
        store: store.clone(),
        inbox: dir.join("inbox"),
        clock: clock.clone(),
    };
    let mut registry = Registry::new();
    for tool in builtins.tools() {
        registry.register(tool).expect("register");
    }
    let dispatcher = Dispatcher::new(
        database.clone(),
        registry,
        Arc::new(MemoryCredentials::new(&[])),
        clock.clone(),
        Limits::default(),
    );
    let model = EvalModel {
        turns: Mutex::new(case.script.iter().cloned().collect()),
        database: database.clone(),
        workspace,
        proposed: Mutex::new(Vec::new()),
        requests: Mutex::new(Vec::new()),
    };
    let engine = Engine::new(
        database.clone(),
        dispatcher,
        model,
        Arc::new(TestSealer),
        clock.clone(),
        "eval-worker",
        60_000,
    );
    let limits = &skill.limits;
    let config = RunConfig {
        tool_pins: None,
        system: Vec::new(),
        tools: skill.tools.clone(),
        max_class: "R2".to_string(),
        data_class: "INTERNAL".to_string(),
        connections: BTreeMap::new(),
        budgets: Budgets {
            model_calls: limits.model_calls.unwrap_or(16),
            tool_calls: limits.tool_calls.unwrap_or(24),
            total_tokens: limits.total_tokens.unwrap_or(400_000),
            max_output_tokens: limits.max_output_tokens.unwrap_or(8_000),
            model_attempts: 1,
        },
        ask_user: false,
        model: None,
        requires: skill
            .requires
            .iter()
            .map(|c| c.as_str().to_string())
            .collect(),
        model_script: None,
        approval_ttl_ms: None,
        skill: Some(SkillPin {
            id: skill.id.clone(),
            version: skill.version.clone(),
            digest: hex(&skill.digest),
            procedure: skill.procedure.clone(),
            files: Vec::new(),
            rubric: None,
        }),
        handover: None,
        agent: None,
        memory: Vec::new(),
        plan: None,
    };
    let run = start_run(
        &database,
        RunSpec {
            workspace,
            owner: "eval".to_string(),
            goal: case.goal.clone(),
            acceptance: Acceptance::default(),
            config,
            deadline_at: None,
        },
        clock.now(),
    )
    .expect("start");
    let drive = engine.drive(run).await.expect("drive");

    let reader = database.reader().expect("reader");
    let report: Option<Vec<u8>> = reader
        .query_row(
            "SELECT sha256 FROM artifacts WHERE run_id = ?1 AND media_type = 'application/json'
             ORDER BY created_at DESC, version DESC LIMIT 1",
            params![run.to_string()],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()
        .expect("report")
        .map(|sha| {
            let sha: [u8; 32] = sha.try_into().expect("32 bytes");
            std::fs::read(store.path_of(Kind::Artifact, &sha)).expect("report bytes")
        });
    let mut receipts = Vec::new();
    for operation in delego_ledger::operations_of(&reader, run).expect("operations") {
        if operation.kind == "TOOL" && operation.status == OperationStatus::Succeeded {
            let id = operation.id.parse().expect("operation id");
            receipts.extend(delego_ledger::receipt_of(&reader, id).expect("receipt"));
        }
    }
    let reads = Reads::from_receipts(&receipts);
    let exists = |source: &str, passage: u32| -> bool {
        reader
            .query_row(
                "SELECT COUNT(*) > 0 FROM passages WHERE source_id = ?1 AND ordinal = ?2",
                params![source, passage],
                |row| row.get(0),
            )
            .expect("passage")
    };
    let checked = delego_skills::acceptance::check_run(&reader, &dir, &run.to_string())
        .expect("the run check");
    let model = engine.gateway();
    let proposed = model.proposed.lock().expect("lock").clone();
    let failures = judge_output(
        &skill.id,
        report.as_deref(),
        &reads,
        &exists,
        &proposed,
        &skill.tools,
    );
    Outcome {
        drive,
        failures,
        checked,
        first_request: model.requests.lock().expect("lock").first().cloned(),
        turns_left: model.turns.lock().expect("lock").len(),
    }
}

#[tokio::test]
async fn the_evidence_report_evals_pass_against_the_scripted_model() {
    evals_pass("evidence-report").await;
}

#[tokio::test]
async fn the_extract_table_evals_pass_against_the_scripted_model() {
    evals_pass("extract-table").await;
}

/// M6 T6.7: the planning skill, which reads nothing and writes one proposal.
#[tokio::test]
async fn the_plan_proposal_evals_pass_against_the_scripted_model() {
    evals_pass("plan-proposal").await;
}

/// Every eval case of the skill in `skills/<name>` as a real run, judged by its rubric.
async fn evals_pass(name: &str) {
    let (skill, package) = skill_package(name);
    let evals = parse_evals(&package.file("evals/cases.json").expect("cases").bytes)
        .expect("the eval file is valid");
    assert!(
        evals.cases.iter().any(|case| case.negative),
        "negative cases exist"
    );
    assert!(
        evals.cases.iter().any(|case| !case.negative),
        "positive cases exist"
    );
    let mut summary = Vec::new();
    for case in &evals.cases {
        let outcome = run_case(&skill, case).await;
        assert_eq!(
            outcome.drive,
            Drive::Succeeded,
            "{}: the run itself completes",
            case.id
        );
        assert_eq!(
            outcome.turns_left, 0,
            "{}: every scripted turn was played",
            case.id
        );
        let request = outcome.first_request.expect("a model call");
        assert!(
            request.system.iter().any(|text| text == &skill.procedure),
            "{}: the skill's procedure is in the model's instructions",
            case.id
        );
        let names: Vec<&str> = request
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(
            names.len(),
            skill.tools.len(),
            "{}: only the skill's tools are offered",
            case.id
        );
        assert_eq!(
            outcome.failures, case.failures,
            "{}: the rubric must find exactly the expected failures",
            case.id
        );
        // `ctl run check` judges the same run from its records with the same rubric. A call
        // to a tool no registry knows is refused before any operation exists, so it leaves no
        // record for the run check (external audit F9, outside M5); only the rubric, which sees
        // the model's calls, finds it. A known tool outside the skill is recorded and found.
        let expected: BTreeSet<String> = case
            .failures
            .iter()
            .filter(|failure| **failure != Failure::ToolOutsideSkill)
            .map(|failure| format!("rubric: {}", failure.as_str()))
            .collect();
        let found: BTreeSet<String> = outcome
            .checked
            .iter()
            .filter(|line| line.starts_with("rubric: ") && *line != "rubric: tool_outside_skill")
            .cloned()
            .collect();
        assert_eq!(
            found, expected,
            "{}: the run check finds what the rubric finds: {:?}",
            case.id, outcome.checked
        );
        if !case.negative {
            assert!(
                outcome.checked.is_empty(),
                "{}: the run check passes: {:?}",
                case.id,
                outcome.checked
            );
        }
        summary.push(format!(
            "{} ({}): {:?}",
            case.id,
            if case.negative {
                "negative"
            } else {
                "positive"
            },
            outcome.failures
        ));
    }
    println!("{}", summary.join("\n"));
}

#[test]
fn the_output_schema_is_in_the_tool_subset_and_agrees_with_the_rubric() {
    schema_agrees_with_rubric("evidence-report", Failure::NotAReport, 6);
}

#[test]
fn the_table_schema_is_in_the_tool_subset_and_agrees_with_the_rubric() {
    schema_agrees_with_rubric("extract-table", Failure::NotATable, 10);
}

#[test]
fn the_plan_schema_is_in_the_tool_subset_and_agrees_with_the_rubric() {
    schema_agrees_with_rubric("plan-proposal", Failure::NotAPlan, 7);
}

/// The skill's output schema is inside the tool schema subset (so it could also be a structured
/// output schema), and it accepts exactly the scripted outputs its rubric does not find of the
/// wrong shape (`shape`); at least `outputs` scripted outputs are checked.
fn schema_agrees_with_rubric(name: &str, shape: Failure, outputs: usize) {
    let (skill, package) = skill_package(name);
    let schema = ArgumentSchema::new(skill.output_schema.clone().expect("an output schema"))
        .expect("inside the schema subset, so it can also be a structured-output schema");
    let evals =
        parse_evals(&package.file("evals/cases.json").expect("cases").bytes).expect("valid");
    let mut checked = 0;
    for case in &evals.cases {
        for turn in &case.script {
            let Turn::Calls(calls) = turn else { continue };
            for call in calls.iter().filter(|call| call.tool == "artifact.write") {
                let report = &call.arguments["content"];
                let accepted = schema.validate(report).is_ok();
                let shape_failure = case.failures.contains(&shape);
                assert_eq!(
                    accepted, !shape_failure,
                    "{}: schema and rubric agree",
                    case.id
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= outputs, "every scripted output was checked");
}
