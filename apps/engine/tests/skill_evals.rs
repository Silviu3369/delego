//! The eval cases of the first-party skills against a scripted model: `evidence-report` (M2
//! T2.15), `extract-table` (M5 T5.4, W3), `plan-proposal` (M6 T6.7), `merge-reports` (M6
//! T6.9, W4), `propose-relations` (M8 T8.6, W5's knowledge schema enabled in its workspace) and
//! `impact-analysis` (M8 T8.8, W5's server and application inventories imported, the second
//! version of the applications too). Each case is a real run: the runtime engine, the dispatcher with the built-in
//! tools, the skill pinned in the run's configuration, documents ingested and files in the
//! inbox; a case with inputs runs as a plan step given them as exact versions. The scripted
//! model plays the case's turns; the skill's code rubric (`delego_skills::evals::judge_output`)
//! judges the run's output, reads and tool calls. A positive case must pass, a negative one must
//! fail with exactly its expected failures: the rubric catches a model that invents or misreads
//! citations, follows an injected instruction, writes no output, breaks the table's columns, or
//! leaves out an input it was given.

use delego_artifacts::store::{
    ContentStore, Kind, NewArtifact, NewSource, create_artifact, ingest_source,
};
use delego_domain::document::Way;
use delego_domain::{
    ArtifactId, Clock, EventId, OperationStatus, PlanRunId, SystemIds, Timestamp, WorkspaceId,
};
use delego_models::{FinishReason, ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_retrieval::index_source;
use delego_runtime::{
    Acceptance, Budgets, Drive, Engine, Handover, PlanPin, RunConfig, RunSpec, SkillPin, start_run,
};
use delego_skills::acceptance::{RunRecord, impact_receipts};
use delego_skills::evals::{
    Case, Failure, IMPACT_SKILL, PROPOSE_SKILL, Reads, Turn, judge_impact, judge_output,
    judge_proposals, parse_evals,
};
use delego_skills::package::hex;
use delego_skills::{Skill, read_package, validate};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, params};
use delego_testkit::{MemoryCredentials, TestSealer};
use delego_tools::builtin::{Builtins, RecordedGraph};
use delego_tools::{ArgumentSchema, Dispatcher, Limits, Registry};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[path = "common/unread.rs"]
mod unread;
use unread::ReadsNothing;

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

/// The id of the latest source of `workspace` whose origin ends with `name`.
fn source_id(database: &Database, workspace: WorkspaceId, name: &str) -> Option<String> {
    database
        .reader()
        .expect("reader")
        .query_row(
            "SELECT id FROM sources WHERE workspace_id = ?1
             AND substr(origin, -length(?2)) = ?2 ORDER BY version DESC LIMIT 1",
            params![workspace.to_string(), name],
            |row| row.get(0),
        )
        .optional()
        .expect("query")
}

/// M8 T8.8: what `{{impact:<field>}}` stands for in the last `graph.impact` answer of the
/// case's run (`computed`), as a model that copies it writes it: `start` its id; `affected`,
/// `listed` and `inferred_apart` their ids; `chain` each relation's id, tier and whether its
/// source changed; `chain_unmarked` the same with no source marked as changed; `gaps` as given.
fn impact_field(computed: &Value, field: &str) -> Option<Value> {
    let ids = |key: &str| {
        Value::Array(
            computed[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|item| item["id"].clone())
                .collect(),
        )
    };
    let chain = |marked: bool| {
        Value::Array(
            computed["relations"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| {
                    serde_json::json!({
                        "relation": r["id"],
                        "tier": r["tier"],
                        "source_changed": marked && r["needs_look"] == true,
                    })
                })
                .collect(),
        )
    };
    match field {
        "start" => Some(computed["start"]["id"].clone()),
        "affected" | "listed" | "inferred_apart" => Some(ids(field)),
        "chain" => Some(chain(true)),
        "chain_unmarked" => Some(chain(false)),
        "gaps" => Some(computed["gaps"].clone()),
        _ => None,
    }
}

/// `text` with `{{impact:affected_names}}` and `{{impact:listed_names}}` as the first name of
/// each affected or listed entity of `computed`, as a model writes them in its summary (M9 T9.1).
fn named_in(text: &str, computed: &Value) -> String {
    let mut named = text.to_string();
    for key in ["affected", "listed"] {
        let names: Vec<&str> = computed[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entity| entity["names"][0].as_str())
            .collect();
        named = named.replace(&format!("{{{{impact:{key}_names}}}}"), &names.join(", "));
    }
    named
}

/// `value` with `{{source:<name>}}` as the id of the latest source whose origin ends with
/// `<name>`, (M6 T6.9) `{{input:<path>}}` as the id of the input at `<path>`, and (M8 T8.8)
/// `{{impact:<field>}}` as [`impact_field`] of `computed`; in a list, an `{{impact:…}}` that
/// stands for a list is spliced in.
fn resolve(
    database: &Database,
    workspace: WorkspaceId,
    inputs: &BTreeMap<String, String>,
    computed: Option<&Value>,
    value: &Value,
) -> Value {
    match value {
        Value::String(text) => {
            let inner = |prefix: &str| {
                text.strip_prefix(prefix)
                    .and_then(|rest| rest.strip_suffix("}}"))
            };
            if let (Some(field), Some(computed)) = (inner("{{impact:"), computed) {
                return impact_field(computed, field).unwrap_or_else(|| value.clone());
            }
            if let Some(computed) = computed
                && text.contains("_names}}")
            {
                return Value::String(named_in(text, computed));
            }
            let resolved = match (inner("{{source:"), inner("{{input:")) {
                (Some(name), _) => source_id(database, workspace, name),
                (_, Some(path)) => inputs.get(path).cloned(),
                _ => None,
            };
            resolved.map_or_else(|| value.clone(), Value::String)
        }
        Value::Array(items) => {
            let mut resolved = Vec::new();
            for item in items {
                let spliced = item
                    .as_str()
                    .is_some_and(|text| text.starts_with("{{impact:"));
                match resolve(database, workspace, inputs, computed, item) {
                    Value::Array(inner) if spliced => resolved.extend(inner),
                    other => resolved.push(other),
                }
            }
            Value::Array(resolved)
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), resolve(database, workspace, inputs, computed, v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A case's goal, each `{{source:<name>}}` in it as the id of that document, as a task or a plan
/// item names the documents to work on (M9 T9.12).
fn goal_of(database: &Database, workspace: WorkspaceId, case: &Case) -> String {
    let mut goal = case.goal.clone();
    for document in &case.documents {
        let name = document.origin.trim_start_matches("file:");
        if let Some(id) = source_id(database, workspace, name) {
            goal = goal.replace(&format!("{{{{source:{name}}}}}"), &id);
        }
    }
    assert!(!goal.contains("{{source:"), "{}: {goal}", case.id);
    goal
}

/// The last `graph.impact` answer of the case's one run, if it made one.
fn last_impact(database: &Database) -> Option<Value> {
    let reader = database.reader().expect("reader");
    let run: Option<String> = reader
        .query_row("SELECT id FROM runs", [], |row| row.get(0))
        .optional()
        .expect("the run");
    impact_receipts(&reader, &run?).expect("receipts").pop()
}

/// Plays a case's turns. `{{source:<name>}}` becomes the id of the latest source whose origin
/// ends with `<name>`, resolved when the turn is played (an added file is ingested only when
/// the run reads it); `{{input:<path>}}` the id of the input at `<path>`.
struct EvalModel {
    turns: Mutex<VecDeque<Turn>>,
    database: Arc<Database>,
    workspace: WorkspaceId,
    inputs: BTreeMap<String, String>,
    proposed: Mutex<Vec<String>>,
    requests: Mutex<Vec<ModelRequest>>,
}

impl EvalModel {
    fn resolve(&self, value: &Value) -> Value {
        let computed = last_impact(&self.database);
        resolve(
            &self.database,
            self.workspace,
            &self.inputs,
            computed.as_ref(),
            value,
        )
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

/// The output a case with inputs owns as the step `merge` of a plan (M6 T6.9).
const MERGED: &str = "reports/merged.json";

/// The case's inputs (M6 T6.9), each stored as an artifact version an earlier step's run wrote:
/// a run of the case's class, never driven, as a plan's step `read` would have been. Their
/// `{{source:<name>}}` are resolved first, as the earlier step cited what it read.
fn given_inputs(
    store: &ContentStore,
    database: &Database,
    workspace: WorkspaceId,
    case: &Case,
    now: Timestamp,
) -> Vec<Handover> {
    if case.inputs.is_empty() {
        return Vec::new();
    }
    let writer = start_run(
        database,
        RunSpec {
            workspace,
            owner: "eval".to_string(),
            goal: "Write the inputs of a merge.".to_string(),
            acceptance: Acceptance::default(),
            config: RunConfig {
                tool_pins: None,
                system: Vec::new(),
                tools: Vec::new(),
                max_class: "R2".to_string(),
                data_class: "INTERNAL".to_string(),
                connections: BTreeMap::new(),
                budgets: Budgets {
                    model_calls: 1,
                    tool_calls: 1,
                    total_tokens: 1_000,
                    max_output_tokens: 100,
                    model_attempts: 1,
                },
                ask_user: false,
                model: None,
                requires: Vec::new(),
                model_script: None,
                approval_ttl_ms: None,
                skill: None,
                handover: None,
                agent: None,
                memory: Vec::new(),
                plan: None,
            },
            deadline_at: None,
        },
        now,
    )
    .expect("the writer's run");
    case.inputs
        .iter()
        .map(|input| {
            let text = match serde_json::from_str::<Value>(&input.text) {
                Ok(value) => {
                    resolve(database, workspace, &BTreeMap::new(), None, &value).to_string()
                }
                Err(_) => input.text.clone(),
            };
            let record = create_artifact(
                store,
                database,
                NewArtifact {
                    id: ArtifactId::new(&mut SystemIds),
                    workspace,
                    run: Some(writer),
                    path_id: input.path.clone(),
                    media_type: "application/json".to_string(),
                    taint: false,
                },
                text.as_bytes(),
                now,
            )
            .expect("an input");
            Handover {
                artifact_id: record.id,
                path: record.path_id,
                version: record.version,
                sha256: hex(&record.sha256),
            }
        })
        .collect()
}

async fn run_case(skill: &Skill, case: &Case) -> Outcome {
    let dir = case_dir(&case.id);
    let clock: Arc<dyn Clock> = Arc::new(WallClock);
    let database = Arc::new(Database::open(&dir.join("delego.db"), clock.as_ref()).expect("open"));
    let workspace = WorkspaceId::new(&mut SystemIds);
    delego_ledger::create_workspace(&database, workspace, "w", event(), clock.now())
        .expect("workspace");
    if skill.id == PROPOSE_SKILL || skill.id == IMPACT_SKILL {
        // M8 T8.6: proposals use the kinds of the schema the person enabled; W5's here. M8
        // T8.8: a chain follows the directions it declares.
        let schema = delego_ledger::add_knowledge_schema(
            &database,
            workspace,
            include_str!("../../../fixtures/w5/schema.json"),
            event(),
            clock.now(),
        )
        .expect("schema");
        delego_ledger::enable_knowledge_schema(
            &database,
            workspace,
            &schema.digest,
            "eval",
            event(),
            clock.now(),
        )
        .expect("enabled");
    }
    let store = Arc::new(ContentStore::new(&dir));
    if skill.id == IMPACT_SKILL {
        import_inventories(&store, &database, workspace, clock.now());
    }
    for document in &case.documents {
        let source = ingest_source(
            &store,
            &database,
            NewSource {
                workspace,
                origin: document.origin.clone(),
                media_type: "text/markdown".to_string(),
                way: Way::Added,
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
    let given = given_inputs(&store, &database, workspace, case, clock.now());

    let builtins = Builtins {
        database: database.clone(),
        store: store.clone(),
        inbox: dir.join("inbox"),
        reads: Arc::new(ReadsNothing),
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
        inputs: given
            .iter()
            .map(|handed| (handed.path.clone(), handed.artifact_id.clone()))
            .collect(),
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
    let mut config = RunConfig {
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
    if !given.is_empty() {
        // As Core pins a plan step (`apps/engine/src/plans.rs`, `pin_step`): a line naming
        // each input as its exact version, the outputs the step owns, and its board line.
        config.system.extend(given.iter().map(|handed| {
            format!(
                "Delego gives this step of a plan the output `{}` of its step `read`: artifact \
                 `{}` (version {}, SHA-256 {}…).",
                handed.path,
                handed.artifact_id,
                handed.version,
                &handed.sha256[..16]
            )
        }));
        config.plan = Some(PlanPin {
            plan_run_id: PlanRunId::new(&mut SystemIds).to_string(),
            step: "merge".to_string(),
            outputs: vec![MERGED.to_string()],
            inputs: given.clone(),
            board: format!(
                "- Step `merge` (agent `delego/editor`, version 1): RUNNING (this step); waits \
                 for `read`; owns `{MERGED}`, not written yet"
            ),
            notes: Vec::new(),
            issues: Vec::new(),
            item: None,
            goal_by: None,
        });
    }
    let run = start_run(
        &database,
        RunSpec {
            workspace,
            owner: "eval".to_string(),
            goal: goal_of(&database, workspace, case),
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
    let checked =
        delego_skills::acceptance::check_run(&reader, &dir, &run.to_string(), &RecordedGraph)
            .expect("the run check");
    let model = engine.gateway();
    let proposed = model.proposed.lock().expect("lock").clone();
    let inputs: Vec<String> = given
        .iter()
        .map(|handed| handed.artifact_id.clone())
        .collect();
    let failures = if skill.id == IMPACT_SKILL {
        let run = run.to_string();
        let computed = impact_receipts(&reader, &run).expect("the impact answers");
        let record = RunRecord {
            connection: &reader,
            run: &run,
            layer: &RecordedGraph,
        };
        judge_impact(
            report.as_deref(),
            &case.goal,
            &computed,
            &record,
            &proposed,
            &skill.tools,
        )
        .expect("the ledger reads")
    } else if skill.id == PROPOSE_SKILL {
        let run = run.to_string();
        let calls =
            delego_skills::acceptance::proposal_calls(&reader, &run).expect("the proposing calls");
        let unsaid =
            delego_skills::acceptance::documents_left_unsaid(&reader, &run).expect("the documents");
        judge_proposals(&calls, &unsaid, &proposed, &skill.tools)
    } else {
        judge_output(
            &skill.id,
            report.as_deref(),
            &reads,
            &exists,
            &proposed,
            &skill.tools,
            &inputs,
        )
    };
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

/// M6 T6.9 (W4): the Editor's skill, which merges the reports its plan step is given.
#[tokio::test]
async fn the_merge_reports_evals_pass_against_the_scripted_model() {
    evals_pass("merge-reports").await;
}

/// M8 T8.6: the proposing skill, which reads documents and proposes to the entity layer.
#[tokio::test]
async fn the_propose_relations_evals_pass_against_the_scripted_model() {
    evals_pass("propose-relations").await;
}

/// M8 T8.8: the impact skill, which reads Core's chain and writes it as the answer.
#[tokio::test]
async fn the_impact_analysis_evals_pass_against_the_scripted_model() {
    evals_pass("impact-analysis").await;
}

/// M8 T8.8: W5's server and application inventories imported as the person imports them
/// (SOURCE), with the maps of W5's truth, and then the second version of the applications: each
/// document added, then imported, a second apart and before `now`, so a relation the second
/// version no longer states needs a look.
fn import_inventories(
    store: &ContentStore,
    database: &Database,
    workspace: WorkspaceId,
    now: Timestamp,
) {
    let w5 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5");
    let truth: Value =
        serde_json::from_slice(&std::fs::read(w5.join("truth.json")).expect("truth"))
            .expect("the truth is JSON");
    for (step, (document, file)) in [
        ("inventory-servers", "inventory-servers.csv"),
        ("inventory-applications", "inventory-applications.csv"),
        ("inventory-applications", "inventory-applications.v2.csv"),
    ]
    .into_iter()
    .enumerate()
    {
        let added = Timestamp::from_unix_millis(now.unix_millis() - 10_000 + 2_000 * step as i64);
        let imported = Timestamp::from_unix_millis(added.unix_millis() + 1_000);
        let content = std::fs::read_to_string(w5.join("documents").join(file)).expect("csv");
        let source = ingest_source(
            store,
            database,
            NewSource {
                workspace,
                origin: format!("file:{document}.csv"),
                media_type: "text/csv".to_string(),
                way: Way::Added,
                data_class: delego_domain::DataClass::Internal,
            },
            content.as_bytes(),
            added,
        )
        .expect("ingest");
        let maps: Vec<delego_ledger::ImportMap> = truth["imports"]
            .as_array()
            .expect("imports")
            .iter()
            .filter(|import| import["document"] == document)
            .map(|import| {
                serde_json::from_value(serde_json::json!({
                    "from": import["from"],
                    "to": import["to"],
                    "relation": import["relation"],
                }))
                .expect("a map")
            })
            .collect();
        delego_ledger::import_rows(
            database,
            delego_ledger::ImportRequest {
                workspace,
                source_id: source.id,
                content,
                maps,
            },
            "eval".to_string(),
            SystemIds,
            imported,
        )
        .expect("import");
    }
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

#[test]
fn the_merge_schema_is_in_the_tool_subset_and_agrees_with_the_rubric() {
    schema_agrees_with_rubric("merge-reports", Failure::NotAReport, 7);
}

#[test]
fn the_impact_schema_is_in_the_tool_subset_and_agrees_with_the_rubric() {
    schema_agrees_with_rubric("impact-analysis", Failure::NotAnImpactAnswer, 6);
}

/// Independent review of T8.8, finding 3: each list of a chain Core computes fits in what an
/// impact answer's check accepts, so an exact copy of any chain is never refused for its size.
/// What is affected holds fewer than its entities, what is listed fewer than its relations.
#[test]
fn the_impact_checks_limits_hold_every_chain_core_computes() {
    use delego_ledger::{IMPACT_ENTITIES_MAX, IMPACT_GAPS_MAX, IMPACT_RELATIONS_MAX};
    use delego_skills::evals::IMPACT_ITEMS_MAX;
    for (list, most) in [
        ("affected", IMPACT_ENTITIES_MAX),
        ("listed", IMPACT_RELATIONS_MAX),
        ("chain", IMPACT_RELATIONS_MAX),
        ("inferred_apart", IMPACT_RELATIONS_MAX),
        ("gaps", IMPACT_GAPS_MAX),
    ] {
        assert!(most <= IMPACT_ITEMS_MAX, "{list}: {most}");
    }
}

/// An `{{impact:…}}` answer as a scripted model writes it from a chain with one of each.
fn sample_impact() -> Value {
    serde_json::json!({
        "start": {"id": "e1"},
        "affected": [{"id": "e2"}],
        "listed": [{"id": "e3"}],
        "relations": [{"id": "r1", "tier": "SOURCE", "needs_look": true}],
        "inferred_apart": [{"id": "r2"}],
        "gaps": [{"entity": "e2", "missing": "MANAGED_BY"}],
    })
}

/// A scripted output with each `{{impact:…}}` as [`sample_impact`] gives it, spliced in a list
/// as [`resolve`] splices it.
fn resolve_sample(content: &Value) -> Value {
    let sample = sample_impact();
    let field = |text: &str| {
        text.strip_prefix("{{impact:")
            .and_then(|rest| rest.strip_suffix("}}"))
            .and_then(|field| impact_field(&sample, field))
    };
    match content {
        Value::String(text) => field(text).unwrap_or_else(|| content.clone()),
        Value::Array(items) => {
            let mut resolved = Vec::new();
            for item in items {
                match (item.as_str().and_then(field), resolve_sample(item)) {
                    (Some(Value::Array(inner)), _) => resolved.extend(inner),
                    (_, other) => resolved.push(other),
                }
            }
            Value::Array(resolved)
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), resolve_sample(v)))
                .collect(),
        ),
        other => other.clone(),
    }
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
                let report = resolve_sample(&call.arguments["content"]);
                let accepted = schema.validate(&report).is_ok();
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
