//! The relationship view's records (M7 T7.13; architecture.md §17; ADR-020): each relation found
//! from the record that states it, never from what a model or a tool's text claims; an item above
//! what a window may show (`SECRET`) and another workspace's left out; at most 50 with "more";
//! the projection read once whatever happens; and the timing target, 200 ms for two steps on a
//! database of 10,000 runs, measured on generated data.

use delego_domain::{
    AttemptId, Clock, EventId, OperationId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::dispatch::record_decision;
use delego_ledger::relations::{
    NEIGHBOURHOOD_MAX, Neighbourhood, Node, NodeKind, PROJECT_BATCH, Relation, catch_up,
    neighbourhood, passages_named, progress, project, read_through,
};
use delego_ledger::retention::{cutoff, delete_run_content};
use delego_ledger::{
    AttemptResult, Fence, NewOperation, NewRun, OperationKind, ToolIdentity, activate,
    begin_attempt, claim, create_run, create_workspace, end_attempt, finish, propose,
    record_run_event, record_workspace_event,
};
use delego_policy::{Basis, Decision, DenyReason, POLICY_VERSION};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const SKILL: &str = "e6044774275e9c0e33404174a1e20db34ea0b1f2e74114f0a52cd2812a4fbd7f";

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn new_database(name: &str) -> (Database, PathBuf) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "relations-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    (Database::open(&path, &FixedClock).expect("open"), path)
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("raw")
}

/// A workspace with its outputs' stored bytes, by SHA-256.
struct World {
    database: Database,
    path: PathBuf,
    workspace: WorkspaceId,
    outputs: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl World {
    fn new(name: &str) -> World {
        let (database, path) = new_database(name);
        let workspace = WorkspaceId::new(&mut SystemIds);
        create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
        World {
            database,
            path,
            workspace,
            outputs: BTreeMap::new(),
        }
    }

    /// A document version of `workspace` with `passages` passages; its id.
    fn document(&self, workspace: WorkspaceId, name: &str, version: i64, class: &str) -> String {
        let id = format!("src-{name}-{version}-{}", workspace.to_string().len());
        let id = format!("{id}-{}", RunId::new(&mut SystemIds));
        let connection = raw(&self.path);
        connection
            .execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'text/markdown', 10, 0, ?6, ?7)",
                params![
                    id,
                    workspace.to_string(),
                    format!("file:C:\\docs\\{name}"),
                    version,
                    Sha256::digest(id.as_bytes()).to_vec(),
                    NOW.unix_millis(),
                    class
                ],
            )
            .expect("source");
        for ordinal in 0..3 {
            connection
                .execute(
                    "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'words')",
                    params![id, ordinal],
                )
                .expect("passage");
        }
        id
    }

    /// A run of `workspace`, created through the ledger with `config` and leased, ACTIVE.
    fn run(&self, workspace: WorkspaceId, config: Value) -> Fence {
        let (task, run) = (TaskId::new(&mut SystemIds), RunId::new(&mut SystemIds));
        create_run(
            &self.database,
            NewRun {
                workspace,
                task,
                run,
                owner: "silviu".to_string(),
                goal: "Summarise the third quarter".to_string(),
                acceptance: json!({}),
                pinned_config: config,
                deadline_at: None,
                follows: None,
            },
            event(),
            NOW,
        )
        .expect("run");
        let lease = claim(&self.database, run, "worker-a", NOW, 60_000, event())
            .expect("claim")
            .expect("lease");
        let fence = Fence {
            run,
            value: lease.fence,
        };
        activate(&self.database, fence, event(), NOW).expect("active");
        fence
    }

    /// A tool operation of the run that succeeded with `receipt`; its id.
    fn tool(&self, fence: Fence, step: &str, tool: &str, receipt: Value) -> OperationId {
        let op = self.proposed(fence, step, tool);
        let attempt = begin_attempt(
            &self.database,
            fence,
            op,
            Decision::Allow {
                basis: Basis::ClassDefault,
                policy_version: POLICY_VERSION,
            },
            AttemptId::new(&mut SystemIds),
            event(),
            NOW,
        )
        .expect("dispatch");
        end_attempt(
            &self.database,
            fence,
            op,
            attempt.id.parse().expect("attempt"),
            AttemptResult::Succeeded { receipt },
            event(),
            NOW,
        )
        .expect("receipt");
        op
    }

    /// A tool operation of the run, proposed and not decided yet; its id.
    fn proposed(&self, fence: Fence, step: &str, tool: &str) -> OperationId {
        let op = OperationId::new(&mut SystemIds);
        propose(
            &self.database,
            fence,
            NewOperation {
                id: op,
                step_key: step.to_string(),
                kind: OperationKind::Tool,
                digest: Some(Sha256::digest(step.as_bytes()).into()),
                tool: Some(ToolIdentity {
                    id: tool.to_string(),
                    version: "1".to_string(),
                    class: delego_domain::SideEffectClass::R1,
                }),
            },
            event(),
            NOW,
        )
        .expect("propose");
        op
    }

    /// The model call's manifest of the run: the read results of `steps` included, those of
    /// `dropped` left out.
    fn manifest(&self, fence: Fence, steps: &[&str], dropped: &[&str]) {
        let mut items =
            vec![json!({"id": "task.goal", "provenance": "user", "decision": "included"})];
        for (n, step) in steps.iter().enumerate() {
            items.push(
                json!({"id": format!("history.{n}.result.c1"), "provenance": "tool result",
                              "decision": "included", "step": step}),
            );
        }
        for (n, step) in dropped.iter().enumerate() {
            items.push(
                json!({"id": format!("history.{}.result.c2", n + 50), "provenance": "tool result",
                              "decision": {"dropped": "history budget"}, "step": step}),
            );
        }
        record_run_event(
            &self.database,
            fence,
            "context.manifest",
            json!({"items": items}),
            event(),
            NOW,
        )
        .expect("manifest");
    }

    /// An output the run wrote with `artifact.write`, whose bytes are `content`; its id.
    fn output(&mut self, fence: Fence, step: &str, content: &Value) -> String {
        let artifact = RunId::new(&mut SystemIds).to_string();
        let bytes = serde_json::to_vec(content).expect("bytes");
        let sha256 = Sha256::digest(&bytes).to_vec();
        raw(&self.path)
            .execute(
                "INSERT INTO artifacts (id, workspace_id, run_id, version, sha256, media_type,
                                        taint, path_id, created_at)
                 VALUES (?1, ?2, ?3, 1, ?4, 'application/json', 1, 'reports/q3.json', ?5)",
                params![
                    artifact,
                    self.workspace.to_string(),
                    fence.run.to_string(),
                    sha256,
                    NOW.unix_millis()
                ],
            )
            .expect("artifact");
        self.outputs.insert(sha256, bytes);
        self.tool(
            fence,
            step,
            "artifact.write",
            json!({"artifact_id": artifact, "path": "reports/q3.json", "version": 1}),
        );
        artifact
    }

    fn project_all(&self) -> usize {
        let outputs = self.outputs.clone();
        catch_up(&self.database, &move |sha| outputs.get(sha).cloned()).expect("projection")
    }

    fn around(&self, start: &[Node]) -> Neighbourhood {
        let reader = self.database.reader().expect("reader");
        neighbourhood(&reader, self.workspace, start).expect("neighbourhood")
    }
}

/// What a neighbourhood holds, as (step, relation, from id, to id) lines.
fn lines(around: &Neighbourhood) -> Vec<(u8, Relation, String, String)> {
    around
        .related
        .iter()
        .map(|related| {
            (
                related.step,
                related.record.relation,
                related.record.from.id.clone(),
                related.record.to.id.clone(),
            )
        })
        .collect()
}

fn config(class: &str) -> Value {
    json!({
        "data_class": class,
        "skill": {"id": "delego/evidence-report", "version": "1.0.0", "digest": SKILL},
        "model": {"provider": "provider-a", "model": "model-a"},
        "connections": {"repository.publish": {"connection_id": "account-1", "credential": "delego/account/a"}},
        "tools": ["workspace.search", "source.read", "artifact.write", "repository.publish"]
    })
}

/// Each relation of architecture.md §17 is found from the record that states it, and only from
/// it: "retrieved", "included" and "cited" stay distinct.
#[test]
fn t713_each_relation_is_found_from_its_records() {
    let mut w = World::new("each");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let notes = w.document(w.workspace, "notes.md", 1, "CONFIDENTIAL");
    let budget = w.document(w.workspace, "budget.md", 1, "INTERNAL");
    // A plan run and a routine of the workspace, as their rows record them.
    let (plan_run, routine) = ("plan-run-1", "routine-1");
    let connection = raw(&w.path);
    connection
        .execute_batch(&format!(
            "INSERT INTO plans (id, version, workspace_id, name, steps_json, limits_json, created_at)
             VALUES ('plan-1', 1, '{ws}', 'Quarter', '[]', '{{}}', 1);
             INSERT INTO plan_runs (id, workspace_id, plan_id, version, status, approved_by,
                                    started_at, deadline_at)
             VALUES ('{plan_run}', '{ws}', 'plan-1', 1, 'RUNNING', 'silviu', 1, 2);
             INSERT INTO routines (id, version, workspace_id, name, agent_id, agent_version, goal,
                                   task_json, trigger_json, time_zone, overlap, missed, retries,
                                   status, created_at)
             VALUES ('{routine}', 1, '{ws}', 'Monday inbox', 'agent-1', 1, 'g', '{{}}', '{{}}',
                     'Europe/Brussels', 'SKIP', 'SKIP', 0, 'DRAFT', 1);",
            ws = w.workspace
        ))
        .expect("plan run and routine");
    let mut pinned = config("INTERNAL");
    pinned["plan"] = json!({"plan_run_id": plan_run, "step": "read", "outputs": [], "inputs": []});
    let run = w.run(w.workspace, pinned);
    record_workspace_event(
        &w.database,
        w.workspace,
        "routine.fired",
        &json!({"routine_id": routine, "run_id": run.run.to_string(), "task_id": "t"}),
        event(),
        NOW,
    )
    .expect("fired");
    // Retrieved: a search returned q3 and notes; a read returned budget.
    w.tool(
        run,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3, "passage": 0}, {"source_id": notes, "passage": 1}]}),
    );
    w.tool(
        run,
        "tool-1-1",
        "source.read",
        json!({"source_id": budget, "start": 0}),
    );
    // Included: only the search's result reached the model; the read's was dropped.
    w.manifest(run, &["tool-1-0"], &["tool-1-1"]);
    // Cited: the output cites the passage of q3 the search returned, and passages that do not
    // exist or are not of the workspace.
    let report = json!({"findings": [
        {"claim": "Revenue grew.", "citations": [{"source_id": q3, "passage": 0}]},
        {"claim": "Invented.", "citations": [{"source_id": budget, "passage": 99},
                                             {"source_id": "no-such-source", "passage": 0}]}
    ]});
    let output = w.output(run, "tool-2-0", &report);
    // A connector's receipt naming a document states nothing: only Delego's read tools do.
    w.tool(
        run,
        "tool-2-1",
        "repository.publish",
        json!({"source_id": budget, "passages": [{"source_id": notes}], "artifact_id": output}),
    );
    assert!(w.project_all() > 0);

    let r = run.run.to_string();
    let around = w.around(&[Node::new(NodeKind::Run, &r)]);
    let near: Vec<(Relation, String, String)> = lines(&around)
        .into_iter()
        .filter(|line| line.0 == 1)
        .map(|line| (line.1, line.2, line.3))
        .collect();
    let mut expected = vec![
        (Relation::UsedSkill, r.clone(), SKILL.to_string()),
        (
            Relation::CalledTool,
            r.clone(),
            "workspace.search".to_string(),
        ),
        (Relation::CalledTool, r.clone(), "source.read".to_string()),
        (
            Relation::CalledTool,
            r.clone(),
            "artifact.write".to_string(),
        ),
        (
            Relation::CalledTool,
            r.clone(),
            "repository.publish".to_string(),
        ),
        (Relation::UsedModel, r.clone(), "provider-a".to_string()),
        (Relation::Retrieved, r.clone(), q3.clone()),
        (Relation::Retrieved, r.clone(), notes.clone()),
        (Relation::Retrieved, r.clone(), budget.clone()),
        (Relation::Included, r.clone(), q3.clone()),
        (Relation::Included, r.clone(), notes.clone()),
        (Relation::GeneratedBy, output.clone(), r.clone()),
        (Relation::Triggered, routine.to_string(), r.clone()),
        (Relation::HadStep, plan_run.to_string(), r.clone()),
    ];
    let mut got = near.clone();
    got.sort();
    expected.sort();
    assert_eq!(got, expected, "{near:#?}");
    // The tool's version, the model and the account a tool was called through are recorded.
    let publish = around
        .related
        .iter()
        .find(|related| related.record.to.id == "repository.publish")
        .expect("publish");
    assert_eq!(
        (
            publish.record.to.detail.as_str(),
            publish.record.via.as_str()
        ),
        ("1", "account-1")
    );
    let model = around
        .related
        .iter()
        .find(|related| related.record.relation == Relation::UsedModel)
        .expect("model");
    assert_eq!(model.record.to.detail, "model-a");
    // The output cites q3 only, two steps from the run through the output.
    let far: Vec<(Relation, String, String)> = lines(&around)
        .into_iter()
        .filter(|line| line.0 == 2)
        .map(|line| (line.1, line.2, line.3))
        .collect();
    assert!(
        far.contains(&(Relation::RefersTo, output.clone(), q3.clone())),
        "{far:#?}"
    );
    assert!(
        !far.iter()
            .any(|line| line.0 == Relation::RefersTo && line.2 != q3),
        "{far:#?}"
    );
    // From the document: the run retrieved it and was given it, and the output cites it.
    let around_q3 = w.around(&[Node::new(NodeKind::Document, &q3)]);
    let near_q3: Vec<(Relation, String)> = lines(&around_q3)
        .into_iter()
        .filter(|line| line.0 == 1)
        .map(|line| (line.1, line.2))
        .collect();
    assert_eq!(
        near_q3,
        [
            (Relation::Retrieved, r.clone()),
            (Relation::Included, r.clone()),
            (Relation::RefersTo, output.clone())
        ]
    );
    // From the output: the run that wrote it and what it cites.
    let around_output = w.around(&[Node::new(NodeKind::Artifact, &output)]);
    let near_output: Vec<(Relation, String)> = lines(&around_output)
        .into_iter()
        .filter(|line| line.0 == 1)
        .map(|line| (line.1, line.3))
        .collect();
    assert_eq!(
        near_output,
        [
            (Relation::RefersTo, q3.clone()),
            (Relation::GeneratedBy, r.clone())
        ]
    );
}

/// A run whose data class is `SECRET`, a `SECRET` document version and another workspace's
/// records are never shown, nor gone through.
#[test]
fn t713_an_item_above_the_persons_view_and_another_workspaces_are_left_out() {
    let mut w = World::new("secret");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let keys = w.document(w.workspace, "keys.md", 1, "SECRET");
    let shown = w.run(w.workspace, config("INTERNAL"));
    w.tool(
        shown,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3}, {"source_id": keys}]}),
    );
    let secret = w.run(w.workspace, config("SECRET"));
    w.tool(
        secret,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3, "passage": 0}]}),
    );
    let secret_output = w.output(secret, "tool-1-1", &json!({"source_id": q3, "passage": 0}));
    // Another workspace: its document is not this one's, and its run is not shown.
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&w.database, other, "other", event(), NOW).expect("workspace");
    let elsewhere = w.document(other, "q3.md", 1, "INTERNAL");
    let foreign = w.run(other, config("INTERNAL"));
    w.tool(
        foreign,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": elsewhere}, {"source_id": q3}]}),
    );
    w.project_all();

    let around = w.around(&[Node::new(NodeKind::Document, &q3)]);
    let ids: Vec<String> = around
        .related
        .iter()
        .flat_map(|related| [related.record.from.id.clone(), related.record.to.id.clone()])
        .collect();
    assert!(ids.contains(&shown.run.to_string()), "{ids:?}");
    for hidden in [
        secret.run.to_string(),
        secret_output.clone(),
        keys.clone(),
        foreign.run.to_string(),
        elsewhere.clone(),
    ] {
        assert!(!ids.contains(&hidden), "{hidden} is shown: {ids:?}");
    }
    // From the run: its search returned the secret document too, which is never shown.
    let around_run = w.around(&[Node::new(NodeKind::Run, &shown.run.to_string())]);
    assert!(
        around_run
            .related
            .iter()
            .all(|related| related.record.to.id != keys && related.record.from.id != keys)
    );
    // Asked of this workspace, the other workspace's run has no neighbourhood here.
    let foreign_here = w.around(&[Node::new(NodeKind::Run, &foreign.run.to_string())]);
    assert!(
        foreign_here.related.is_empty(),
        "{:?}",
        lines(&foreign_here)
    );
}

/// At most 50 relations, those one step away first, with "more" when there were more.
#[test]
fn t713_at_most_fifty_with_more_when_there_are_more() {
    let w = World::new("limit");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let few = w.document(w.workspace, "few.md", 1, "INTERNAL");
    for n in 0..60 {
        let run = w.run(w.workspace, config("INTERNAL"));
        let mut passages = vec![json!({"source_id": q3})];
        if n < 3 {
            passages.push(json!({"source_id": few}));
        }
        w.tool(
            run,
            "tool-1-0",
            "workspace.search",
            json!({"passages": passages}),
        );
    }
    w.project_all();
    let around = w.around(&[Node::new(NodeKind::Document, &q3)]);
    assert_eq!(around.related.len(), NEIGHBOURHOOD_MAX);
    assert!(around.more);
    assert!(around.related.iter().all(|related| related.step == 1));
    // Two steps from `few`: its 3 runs, then what they relate to, within the limit.
    let around_few = w.around(&[Node::new(NodeKind::Document, &few)]);
    let near: Vec<&str> = around_few
        .related
        .iter()
        .filter(|related| related.step == 1)
        .map(|related| related.record.from.id.as_str())
        .collect();
    assert_eq!(near.len(), 3);
    let first_far = around_few
        .related
        .iter()
        .position(|related| related.step == 2)
        .expect("two steps away");
    assert_eq!(first_far, 3, "one step away first");
    assert!(around_few.related[first_far..].iter().all(|related| {
        related
            .through
            .as_ref()
            .is_some_and(|node| near.contains(&node.id.as_str()))
    }));
    // Without more than the limit, there is no "more".
    let lone = w.document(w.workspace, "lone.md", 1, "INTERNAL");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(run, "tool-1-0", "source.read", json!({"source_id": lone}));
    w.project_all();
    let around_lone = w.around(&[Node::new(NodeKind::Document, &lone)]);
    assert!(!around_lone.more, "{}", around_lone.related.len());
}

/// Each event is read once: projecting again adds nothing, a batch begun from a mark another
/// batch moved records nothing, and what a sweep later deletes stays related.
#[test]
fn t713_the_projection_reads_each_event_once_and_outlives_the_content() {
    let w = World::new("once");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(
        run,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3}]}),
    );
    let none = |_: &[u8]| None;
    // Batches of 2 events: the mark moves batch by batch to the last event.
    let mut batches = 0;
    loop {
        batches += 1;
        if project(&w.database, &none, 2).expect("batch").caught_up {
            break;
        }
    }
    assert!(batches > 2, "{batches}");
    let last: i64 = raw(&w.path)
        .query_row("SELECT MAX(gseq) FROM events", [], |row| row.get(0))
        .expect("last");
    assert_eq!(
        progress(&w.database.reader().expect("reader")).expect("mark"),
        last
    );
    let count = || -> i64 {
        raw(&w.path)
            .query_row("SELECT COUNT(*) FROM relations", [], |row| row.get(0))
            .expect("count")
    };
    let before = count();
    assert_eq!(w.project_all(), 0);
    // A mark set back records each relation still once.
    raw(&w.path)
        .execute("UPDATE relations_progress SET gseq = 0", [])
        .expect("set back");
    w.project_all();
    assert_eq!(count(), before);
    // The run ends and its content goes under retention: what it retrieved stays related.
    finish(
        &w.database,
        run,
        delego_domain::RunStatus::Succeeded,
        json!({"checks": "passed", "effects": {"completed": [], "unknown": [], "cancelled": []}}),
        event(),
        NOW,
    )
    .expect("finish");
    // The rule the person has not changed: 90 days.
    let later = Timestamp::from_unix_millis(NOW.unix_millis() + 100 * 86_400_000);
    let swept = delete_run_content(
        &w.database,
        w.workspace,
        run.run,
        90,
        cutoff(90, later),
        later,
    )
    .expect("swept");
    assert!(swept.is_some_and(|payloads| payloads > 0), "{swept:?}");
    let around = w.around(&[Node::new(NodeKind::Document, &q3)]);
    assert_eq!(lines(&around)[0].1, Relation::Retrieved);
}

/// The passages an output cites: every object with a text `source_id` and a whole-number
/// `passage`, wherever it is.
#[test]
fn t713_an_outputs_citations_are_read_wherever_they_are() {
    let table = json!({"rows": [[{"column": "a", "value": "1", "source_id": "s1", "passage": 2}]],
                       "findings": [{"citations": [{"source_id": "s2", "passage": 0},
                                                   {"source_id": "s3", "passage": -1},
                                                   {"source_id": 4, "passage": 1},
                                                   {"url": "https://example.test/a"}]}]});
    let found: Vec<(String, u64)> = passages_named(&table).into_iter().collect();
    assert_eq!(found, [("s1".to_string(), 2), ("s2".to_string(), 0)]);
}

/// A call is a tool its run called only once it was dispatched: a call the policy denied, and
/// one still waiting for its decision or the person's approval, are what the model asked for,
/// not what the run did (independent review, finding 1).
#[test]
fn t713_only_a_dispatched_call_is_a_tool_the_run_called() {
    let w = World::new("dispatched");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(run, "tool-1-0", "workspace.search", json!({"passages": []}));
    // Proposed, then denied as outside the run's tools, as the dispatcher records it.
    let denied = w.proposed(run, "tool-1-1", "repository.publish");
    record_decision(
        &w.database,
        run,
        denied,
        Decision::Deny {
            reason: DenyReason::OutsideEnvelope,
            policy_version: POLICY_VERSION,
        },
        None,
        event(),
        NOW,
    )
    .expect("denied");
    // Proposed and not decided yet.
    w.proposed(run, "tool-1-2", "mcp.server.write");
    w.project_all();
    let around = w.around(&[Node::new(NodeKind::Run, &run.run.to_string())]);
    let called: Vec<&str> = around
        .related
        .iter()
        .filter(|related| related.record.relation == Relation::CalledTool)
        .map(|related| related.record.to.id.as_str())
        .collect();
    assert_eq!(called, ["workspace.search"], "{:#?}", lines(&around));
}

/// An output cites a document only through a passage one of its run's own read tools returned
/// before the output was written, the rule the acceptance check holds citations to: not a
/// passage of a document the run never read, not one its reads did not return, not one read
/// only after the write, nor one another tool's receipt names (independent review, finding 2).
#[test]
fn t713_an_output_cites_only_passages_its_run_read_before_writing_it() {
    let mut w = World::new("grounded");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let budget = w.document(w.workspace, "budget.md", 1, "INTERNAL");
    let notes = w.document(w.workspace, "notes.md", 1, "CONFIDENTIAL");
    let later = w.document(w.workspace, "later.md", 1, "INTERNAL");
    let run = w.run(w.workspace, config("INTERNAL"));
    // The search returned passage 0 of q3; the read, passage 1 of budget and no other.
    w.tool(
        run,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3, "passage": 0}]}),
    );
    w.tool(
        run,
        "tool-1-1",
        "source.read",
        json!({"source_id": budget, "start": 1, "next": 2}),
    );
    // Another tool's receipt naming a passage of notes is no read.
    w.tool(
        run,
        "tool-1-2",
        "repository.publish",
        json!({"passages": [{"source_id": notes, "passage": 0}]}),
    );
    let cites = |source: &str, passage: u64| json!({"source_id": source, "passage": passage});
    let output = w.output(
        run,
        "tool-2-0",
        &json!({"citations": [
            cites(&q3, 0), cites(&q3, 1), cites(&budget, 1), cites(&budget, 2),
            cites(&notes, 0), cites(&later, 0)
        ]}),
    );
    // Passage 0 of `later` is read only after the output was written.
    w.tool(
        run,
        "tool-3-0",
        "workspace.search",
        json!({"passages": [{"source_id": later, "passage": 0}]}),
    );
    w.project_all();
    let around = w.around(&[Node::new(NodeKind::Artifact, &output)]);
    let mut cited: Vec<String> = around
        .related
        .iter()
        .filter(|related| related.step == 1 && related.record.relation == Relation::RefersTo)
        .map(|related| related.record.to.id.clone())
        .collect();
    cited.sort();
    let mut expected = vec![q3.clone(), budget.clone()];
    expected.sort();
    assert_eq!(cited, expected, "{:#?}", lines(&around));
}

/// A payload whose stored bytes are not JSON states nothing and stops nothing: the projection
/// reads on past it to the last event (independent review, finding 3).
#[test]
fn t713_a_damaged_payload_states_nothing_and_the_projection_reads_on() {
    let w = World::new("damaged");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let budget = w.document(w.workspace, "budget.md", 1, "INTERNAL");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(
        run,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3, "passage": 0}]}),
    );
    w.manifest(run, &["tool-1-0"], &[]);
    // The search's receipt and the manifest are damaged where they are stored.
    let damaged = raw(&w.path)
        .execute(
            "UPDATE payloads SET body = x'00ff' WHERE id IN
               (SELECT payload_ref FROM events WHERE stream_id = ?1
                  AND kind IN ('operation.succeeded', 'context.manifest'))",
            params![run.run.to_string()],
        )
        .expect("damage");
    assert_eq!(damaged, 2);
    w.tool(
        run,
        "tool-1-1",
        "source.read",
        json!({"source_id": budget, "start": 0}),
    );
    w.project_all();
    let last: i64 = raw(&w.path)
        .query_row("SELECT MAX(gseq) FROM events", [], |row| row.get(0))
        .expect("last");
    assert_eq!(
        progress(&w.database.reader().expect("reader")).expect("mark"),
        last
    );
    let around = w.around(&[Node::new(NodeKind::Run, &run.run.to_string())]);
    let documents: Vec<(Relation, &str)> = around
        .related
        .iter()
        .filter(|related| related.record.to.kind == NodeKind::Document)
        .map(|related| (related.record.relation, related.record.to.id.as_str()))
        .collect();
    assert_eq!(documents, [(Relation::Retrieved, budget.as_str())]);
}

/// A run is read through only once the projection has read every event of its stream: a
/// retention sweep deletes its receipts only then (independent review, finding 3).
#[test]
fn t713_a_run_is_read_through_once_every_event_of_it_is_read() {
    let w = World::new("through");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(run, "tool-1-0", "workspace.search", json!({"passages": []}));
    let r = run.run.to_string();
    let through = || read_through(&w.database.reader().expect("reader"), &r).expect("through");
    assert!(!through());
    w.project_all();
    assert!(through());
    // A later event of the run is not read yet.
    w.manifest(run, &[], &[]);
    assert!(!through());
    w.project_all();
    assert!(through());
}

/// A batch begun from a mark that another projection moved while it read records nothing: here
/// a whole projection runs while the first reads an output's bytes, and each relation is still
/// recorded once (independent review, finding 7).
#[test]
fn t713_a_batch_begun_from_a_mark_another_moved_records_nothing() {
    let mut w = World::new("race");
    let q3 = w.document(w.workspace, "q3.md", 1, "INTERNAL");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.tool(
        run,
        "tool-1-0",
        "workspace.search",
        json!({"passages": [{"source_id": q3, "passage": 0}]}),
    );
    w.output(run, "tool-2-0", &json!({"source_id": q3, "passage": 0}));
    let outputs = w.outputs.clone();
    let plain = |sha: &[u8]| outputs.get(sha).cloned();
    let raced = std::cell::Cell::new(false);
    let racing = |sha: &[u8]| {
        if !raced.replace(true) {
            // Another projection reads everything and moves the mark meanwhile.
            catch_up(&w.database, &plain).expect("the other projection");
        }
        outputs.get(sha).cloned()
    };
    let first = project(&w.database, &racing, PROJECT_BATCH).expect("the first projection");
    assert!(raced.get());
    assert_eq!((first.relations, first.caught_up), (0, false));
    let last: i64 = raw(&w.path)
        .query_row("SELECT MAX(gseq) FROM events", [], |row| row.get(0))
        .expect("last");
    assert_eq!(
        progress(&w.database.reader().expect("reader")).expect("mark"),
        last
    );
    assert_eq!(w.project_all(), 0);
    // The skill, the model, two tools called, q3 retrieved, the output and what it cites.
    let count: i64 = raw(&w.path)
        .query_row("SELECT COUNT(*) FROM relations", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 7);
}

/// The start's own relations come in architecture.md §17's order however many newer ones of
/// another relation it has: the skill and the model a run used are never pushed out by the
/// documents it retrieved since (independent review, finding 5).
#[test]
fn t713_many_of_one_relation_never_push_out_the_starts_others() {
    let w = World::new("pushed");
    let run = w.run(w.workspace, config("INTERNAL"));
    w.project_all();
    let r = run.run.to_string();
    for n in 0..60_i64 {
        let document = w.document(w.workspace, &format!("d{n}.md"), 1, "INTERNAL");
        raw(&w.path)
            .execute(
                "INSERT INTO relations (workspace_id, relation, from_kind, from_id, to_kind,
                                        to_id, to_detail, via, from_class, to_class, at)
                 VALUES (?1, 'RETRIEVED', 'RUN', ?2, 'DOCUMENT', ?3, '', '', 'INTERNAL',
                         'INTERNAL', ?4)",
                params![
                    w.workspace.to_string(),
                    r,
                    document,
                    NOW.unix_millis() + 1 + n
                ],
            )
            .expect("retrieved");
    }
    let around = w.around(&[Node::new(NodeKind::Run, &r)]);
    assert_eq!(around.related.len(), NEIGHBOURHOOD_MAX);
    assert!(around.more);
    let first: Vec<Relation> = around
        .related
        .iter()
        .take(3)
        .map(|related| related.record.relation)
        .collect();
    assert_eq!(
        first,
        [
            Relation::UsedSkill,
            Relation::UsedModel,
            Relation::Retrieved
        ]
    );
    // The documents retrieved, newest first.
    assert!(around.related[2].record.at > around.related[3].record.at);
}

/// ADR-020's target: two steps from a run, an output and a document of a database of 10,000
/// runs in at most 200 ms each, on generated relations (every run used one of 5 skills and 3
/// models, called 4 tools, retrieved 3 of 2,000 documents and was given 2, and wrote an output
/// that cites 2; one run in 10 a routine's, one in 20 a plan's step).
#[test]
fn t713_two_steps_on_ten_thousand_runs_take_at_most_200_ms() {
    let w = World::new("timing");
    let generated = Instant::now();
    let workspace = w.workspace.to_string();
    {
        let mut connection = raw(&w.path);
        let tx = connection.transaction().expect("transaction");
        {
            let mut insert = tx
                .prepare(
                    "INSERT INTO relations (workspace_id, relation, from_kind, from_id, to_kind,
                                            to_id, to_detail, via, from_class, to_class, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '', ?8, ?9, ?10)",
                )
                .expect("insert");
            let mut add = |relation: Relation, from: &str, to: &str, detail: &str, at: i64| {
                let (from_kind, to_kind) = relation.ends();
                let class = |kind: NodeKind| {
                    matches!(
                        kind,
                        NodeKind::Run | NodeKind::Artifact | NodeKind::Document
                    )
                    .then_some("INTERNAL")
                };
                insert
                    .execute(params![
                        workspace,
                        relation.as_str(),
                        from_kind.as_str(),
                        from,
                        to_kind.as_str(),
                        to,
                        detail,
                        class(from_kind),
                        class(to_kind),
                        at
                    ])
                    .expect("relation");
            };
            for n in 0..10_000_i64 {
                let run = format!("run-{n:05}");
                let output = format!("output-{n:05}");
                let doc = |k: i64| format!("doc-{:04}", (n * 7 + k * 13) % 2_000);
                let at = NOW.unix_millis() + n;
                add(
                    Relation::UsedSkill,
                    &run,
                    &format!("{:064x}", n % 5),
                    "",
                    at,
                );
                add(
                    Relation::UsedModel,
                    &run,
                    "provider",
                    &format!("model-{}", n % 3),
                    at,
                );
                for tool in [
                    "workspace.search",
                    "source.read",
                    "inbox.read",
                    "artifact.write",
                ] {
                    add(Relation::CalledTool, &run, tool, "1", at);
                }
                for k in 0..3 {
                    add(Relation::Retrieved, &run, &doc(k), "", at);
                }
                for k in 0..2 {
                    add(Relation::Included, &run, &doc(k), "", at);
                    add(Relation::RefersTo, &output, &doc(k), "", at);
                }
                add(Relation::GeneratedBy, &output, &run, "", at);
                if n % 10 == 0 {
                    add(
                        Relation::Triggered,
                        &format!("routine-{}", n % 7),
                        &run,
                        "",
                        at,
                    );
                }
                if n % 20 == 0 {
                    add(
                        Relation::HadStep,
                        &format!("plan-run-{}", n / 100),
                        &run,
                        "",
                        at,
                    );
                }
            }
        }
        tx.commit().expect("commit");
    }
    eprintln!("generated in {:?}", generated.elapsed());
    let reader = w.database.reader().expect("reader");
    let starts = [
        Node::new(NodeKind::Run, "run-05000"),
        Node::new(NodeKind::Artifact, "output-05000"),
        Node::new(NodeKind::Document, "doc-0700"),
    ];
    for start in starts {
        // The first read warms SQLite's page cache, as a window opening a page does.
        neighbourhood(&reader, w.workspace, std::slice::from_ref(&start)).expect("warm");
        let took = Instant::now();
        let around =
            neighbourhood(&reader, w.workspace, std::slice::from_ref(&start)).expect("around");
        let took = took.elapsed();
        eprintln!(
            "{:?} {}: {took:?}, {} related",
            start.kind,
            start.id,
            around.related.len()
        );
        assert_eq!(around.related.len(), NEIGHBOURHOOD_MAX);
        assert!(around.related.iter().any(|related| related.step == 2));
        assert!(
            took <= Duration::from_millis(200),
            "two steps from {:?} took {took:?}",
            start.kind
        );
    }
}
