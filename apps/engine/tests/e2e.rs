//! The T1.8 happy path (read → write with approval → done) driven entirely through `ctl`, with
//! real processes: Core, its supervised worker and `ctl`. Development build only
//! (`dev-approvals`, `dev-fakes`; see `[[test]]` in Cargo.toml).
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use serde_json::{Value, json};

fn effects(dir: &std::path::Path, tool: &str) -> usize {
    std::fs::read_to_string(dir.join("dev-effects.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.split('\t').next() == Some(tool))
        .count()
}

fn task(script: Value, acceptance: Value) -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": acceptance,
        "config": {
            "system": ["You are a careful assistant."],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": {"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
            "model_script": script
        }
    })
}

fn happy_script() -> Value {
    json!([
        {"tool_calls": [{"name": "fake.read", "arguments": {"path": "q3.txt"}}]},
        {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
        {"text": "Done: the report was sent."}
    ])
}

#[test]
fn the_happy_path_runs_entirely_through_ctl() {
    let dir = fresh_dir("engine-e2e", "happy");
    let _core = Core::start(&dir);
    let run = submit(
        &dir,
        &task(
            happy_script(),
            json!({"required_receipts": ["fake.write_idempotent"]}),
        ),
    );

    let waiting = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL");
    assert_eq!(
        (
            effects(&dir, "fake.read"),
            effects(&dir, "fake.write_idempotent")
        ),
        (1, 0)
    );

    let (code, lines, stderr) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0), "{stderr}");
    let approvals = lines[0]["body"]["approvals"]
        .as_array()
        .expect("list")
        .clone();
    assert_eq!(approvals.len(), 1);
    // Why it needs approval, as the policy decided it (T3.6).
    assert_eq!(approvals[0]["reason"], "SIDE_EFFECT");
    assert_eq!(approvals[0]["digest"].as_str().map(str::len), Some(64));
    let subject = &approvals[0]["subject"];
    assert_eq!(subject["tool"], "fake.write_idempotent");
    assert_eq!(subject["destination"], "ops@example.test");
    assert_eq!(
        subject["arguments"],
        json!({"to": "ops@example.test", "body": "Q3 report"})
    );
    assert_eq!(approvals[0]["run_id"], run.as_str());
    let approval = approvals[0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();

    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "approval.decided");

    let done = wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["detail"]["checks"], "passed");
    assert_eq!(
        (
            effects(&dir, "fake.read"),
            effects(&dir, "fake.write_idempotent")
        ),
        (1, 1)
    );

    let (code, lines, _) = ctl(&dir, &["events", "verify", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["broken"], Value::Null);

    let (code, lines, _) = ctl(&dir, &["run", "watch", &run]);
    assert_eq!(code, Some(0));
    let last = lines.last().expect("events");
    assert_eq!(last["body"]["finished"], true);
    let kinds: Vec<String> = lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|event| event["kind"].as_str().map(str::to_string))
        .collect();
    for kind in [
        "run.created",
        "operation.awaiting_approval",
        "approval.decided",
        "operation.succeeded",
        "run.succeeded",
    ] {
        assert!(kinds.iter().any(|k| k == kind), "{kind} in {kinds:?}");
    }

    // Repeating a decision with a new request is refused; nothing runs twice.
    let (code, lines, _) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "conflict");
    assert_eq!(effects(&dir, "fake.write_idempotent"), 1);
}

#[test]
fn a_waiting_run_is_cancelled_through_ctl() {
    let dir = fresh_dir("engine-e2e", "cancel");
    let _core = Core::start(&dir);
    let run = submit(&dir, &task(happy_script(), json!({})));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (code, lines, _) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["kind"], "run.cancel_requested");
    let cancelled = wait_for_run(&dir, &run, |body| body["status"] == "CANCELLED");
    assert_eq!(
        cancelled["detail"]["cancelled_operations"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let (code, lines, _) = ctl(&dir, &["approval", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        lines[0]["body"]["approvals"],
        json!([]),
        "the cancelled approval is not offered"
    );
    assert_eq!(effects(&dir, "fake.write_idempotent"), 0);
    let (code, lines, _) = ctl(&dir, &["run", "cancel", &run]);
    assert_eq!(code, Some(1), "a finished run cannot be cancelled");
    assert_eq!(lines[0]["body"]["code"], "conflict");
}

/// T3.6b: the agent asks the person a question (`delego.ask_user`), the run waits for the answer,
/// and the answer given through `ctl run answer` lets it go on. An answer to another question, or
/// to a run that no longer waits, is refused and changes nothing.
#[test]
fn a_question_from_the_agent_is_answered_through_ctl() {
    let dir = fresh_dir("engine-e2e", "answer");
    let _core = Core::start(&dir);
    let mut spec = task(
        json!([
            {"tool_calls": [{"name": "delego.ask_user", "arguments": {"question": "Which quarter?"}}]},
            {"text": "Done: the Q3 report."}
        ]),
        json!({}),
    );
    spec["config"]["ask_user"] = json!(true);
    let run = submit(&dir, &spec);

    let waiting = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "USER_INPUT");
    let asked = &waiting["detail"]["detail"];
    assert_eq!(asked["question"], "Which quarter?");
    let step = asked["step_key"].as_str().expect("step key").to_string();

    let (code, lines, _) = ctl(&dir, &["run", "answer", &run, "tool-9-0", "Q3"]);
    assert_eq!(code, Some(1), "an answer to another question is refused");
    assert_eq!(lines[0]["body"]["code"], "conflict");
    let still = wait_for_run(&dir, &run, |body| body["status"] == "WAITING");
    assert_eq!(still["waiting_reason"], "USER_INPUT");

    let (code, lines, stderr) = ctl(&dir, &["run", "answer", &run, &step, "Q3"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "run.answered");
    assert_eq!(lines[0]["body"]["run_id"], run.as_str());
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");

    let (code, lines, _) = ctl(&dir, &["run", "watch", &run]);
    assert_eq!(code, Some(0));
    let answers: Vec<Value> = lines
        .iter()
        .flat_map(|line| {
            line["body"]["events"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|event| event["kind"] == "run.input_provided")
        .collect();
    assert_eq!(answers.len(), 1, "one answer recorded");

    let (code, lines, _) = ctl(&dir, &["run", "answer", &run, &step, "Q4"]);
    assert_eq!(code, Some(1), "a finished run takes no answer");
    assert_eq!(lines[0]["body"]["code"], "conflict");
}

/// `ctl task brief` on a task in a file: the exit code and the answer.
fn brief(dir: &std::path::Path, name: &str, task: &Value) -> (Option<i32>, Value) {
    let file = dir.join(format!("brief-{name}.json"));
    std::fs::write(&file, task.to_string()).expect("task file");
    let (code, lines, stderr) = ctl(dir, &["task", "brief", file.to_str().expect("path")]);
    assert!(!lines.is_empty(), "{stderr}");
    (code, lines[0].clone())
}

/// T3.6b: Core composes a task's brief from the same rules a run meets, and creates nothing.
#[test]
fn a_brief_shows_what_the_task_may_do_and_creates_no_run() {
    let dir = fresh_dir("engine-e2e", "brief");
    let _core = Core::start(&dir);
    let mut spec = task(
        happy_script(),
        json!({"required_receipts": ["fake.write_idempotent"]}),
    );
    spec["config"]["tools"] = json!(["fake.read", "fake.write_idempotent", "nope.missing"]);
    spec["config"]["ask_user"] = json!(true);

    let (code, answer) = brief(&dir, "happy", &spec);
    assert_eq!(code, Some(0), "{answer}");
    assert_eq!(answer["kind"], "task.briefed");
    let body = &answer["body"];
    assert_eq!(body["goal"], "Send the Q3 report to ops");
    assert_eq!(body["data_class"], "INTERNAL");
    assert_eq!(body["max_class"], "R3");
    assert_eq!(body["asks_user"], true);
    assert_eq!(body["model"]["scripted"], true);
    assert_eq!(body["model"]["localities"], json!([]));
    assert_eq!(
        body["acceptance"]["required_receipts"],
        json!(["fake.write_idempotent"])
    );
    assert_eq!(body["budgets"]["tool_calls"], 5);
    let tools = body["tools"].as_array().expect("tools");
    let decision = |id: &str, field: &str| -> Value {
        tools
            .iter()
            .find(|tool| tool["tool_id"] == id)
            .map(|tool| tool[field].clone())
            .unwrap_or(Value::Null)
    };
    assert_eq!(decision("fake.read", "class"), "R1");
    assert_eq!(decision("fake.read", "decision")["decision"], "ALLOW");
    assert_eq!(
        decision("fake.write_idempotent", "decision")["decision"],
        "REQUIRE_APPROVAL"
    );
    assert_eq!(
        decision("fake.write_idempotent", "decision")["reason"],
        "SIDE_EFFECT"
    );
    assert_eq!(
        decision("fake.write_idempotent", "decision_untrusted")["decision"],
        "REQUIRE_APPROVAL"
    );
    assert_eq!(decision("nope.missing", "version"), Value::Null);
    assert_eq!(decision("nope.missing", "decision"), Value::Null);

    // Above the run's highest class: never, whatever the person approves.
    let mut narrow = spec.clone();
    narrow["config"]["max_class"] = json!("R1");
    let (code, answer) = brief(&dir, "narrow", &narrow);
    assert_eq!(code, Some(0), "{answer}");
    let denied = answer["body"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["tool_id"] == "fake.write_idempotent")
        .map(|tool| tool["decision"].clone())
        .expect("write tool");
    assert_eq!(denied["decision"], "DENY");
    assert_eq!(denied["reason"], "OUTSIDE_ENVELOPE");

    // A task Core would refuse gets the error `task.submit` would give.
    let mut unknown = spec.clone();
    unknown["config"]["model"] = json!({"provider": "nowhere", "model": "m"});
    unknown["config"]["model_script"] = Value::Null;
    let (code, answer) = brief(&dir, "unknown", &unknown);
    assert_eq!(code, Some(1));
    assert_eq!(answer["body"]["code"], "not_found");
    let (code, answer) = brief(
        &dir,
        "empty",
        &json!({"goal": " ", "config": spec["config"]}),
    );
    assert_eq!(code, Some(1));
    assert_eq!(answer["body"]["code"], "invalid_body");

    let (code, lines, _) = ctl(&dir, &["run", "list"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        lines[0]["body"]["runs"],
        json!([]),
        "a brief creates no run"
    );
}

/// T3.6b: a follow-up task names the run it follows; both runs show the link, and only a run
/// that exists can be followed.
#[test]
fn a_follow_up_task_is_linked_to_the_run_it_follows() {
    let dir = fresh_dir("engine-e2e", "follow-up");
    let _core = Core::start(&dir);
    let first = submit(
        &dir,
        &task(json!([{"text": "The Q3 margin fell 2 points."}]), json!({})),
    );
    wait_for_run(&dir, &first, |body| body["status"] == "SUCCEEDED");

    let mut question = task(json!([{"text": "Because of shipping costs."}]), json!({}));
    question["goal"] = json!("Why did the margin fall?");
    question["follows"] = json!(first);
    let (code, answer) = brief(&dir, "follow-up", &question);
    assert_eq!(code, Some(0), "{answer}");
    assert_eq!(answer["body"]["follows"], first.as_str());
    let second = submit(&dir, &question);
    wait_for_run(&dir, &second, |body| body["status"] == "SUCCEEDED");

    let (code, lines, _) = ctl(&dir, &["run", "show", &second]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["follows"], first.as_str());
    let (code, lines, _) = ctl(&dir, &["run", "show", &first]);
    assert_eq!(code, Some(0));
    assert_eq!(lines[0]["body"]["follows"], Value::Null);
    assert_eq!(lines[0]["body"]["follow_ups"], json!([second]));
    let (code, lines, _) = ctl(&dir, &["run", "list"]);
    assert_eq!(code, Some(0));
    let listed = lines[0]["body"]["runs"].as_array().expect("runs").clone();
    let shown = listed
        .iter()
        .find(|run| run["run_id"] == second.as_str())
        .expect("listed");
    assert_eq!(shown["follows"], first.as_str());
    // What it did last and the steps so far, from Core's records.
    assert_eq!(
        (shown["model_calls"].as_u64(), shown["tool_calls"].as_u64()),
        (Some(1), Some(0))
    );
    assert_eq!(
        (
            shown["model_call_limit"].as_u64(),
            shown["tool_call_limit"].as_u64()
        ),
        (Some(5), Some(5))
    );
    assert!(
        shown["last_event_kind"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("run.")),
        "{shown}"
    );
    assert!(shown["last_activity_at_ms"].as_i64() >= shown["created_at_ms"].as_i64());
    assert_eq!(shown["phase"], "ACTING");

    // Only an existing run can be followed, and a refused task creates no run.
    let mut stray = question.clone();
    stray["follows"] = json!("0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001");
    let (code, answer) = brief(&dir, "stray", &stray);
    assert_eq!(code, Some(1));
    assert_eq!(answer["body"]["code"], "not_found");
    let file = dir.join("stray.json");
    std::fs::write(&file, stray.to_string()).expect("task file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "not_found");
    stray["follows"] = json!("not a run");
    std::fs::write(&file, stray.to_string()).expect("task file");
    let (code, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
    assert_eq!(
        code,
        Some(1),
        "as for any command naming a run that does not exist"
    );
    assert_eq!(lines[0]["body"]["code"], "not_found");
    let (_, lines, _) = ctl(&dir, &["run", "list"]);
    assert_eq!(lines[0]["body"]["runs"].as_array().map(Vec::len), Some(2));
}

/// T3.6b: Core keeps the watchlist, replaced as a whole and kept across a restart; a list it
/// refuses changes nothing.
#[test]
fn the_watchlist_is_kept_by_core_through_ctl() {
    let dir = fresh_dir("engine-e2e", "watchlist");
    let core = Core::start(&dir);
    let items = |dir: &std::path::Path| {
        let (code, lines, stderr) = ctl(dir, &["watchlist", "show"]);
        assert_eq!(code, Some(0), "{stderr}");
        assert_eq!(lines[0]["kind"], "watchlist.state");
        lines[0]["body"]["items"].clone()
    };
    assert_eq!(items(&dir), json!([]));
    let (code, lines, stderr) = ctl(
        &dir,
        &[
            "watchlist",
            "set",
            "agent:investigator",
            "skill:delego/evidence-report",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "watchlist.state");
    let pinned = json!([
        {"kind": "agent", "id": "investigator"},
        {"kind": "skill", "id": "delego/evidence-report"}
    ]);
    assert_eq!(lines[0]["body"]["items"], pinned);

    let (code, lines, _) = ctl(&dir, &["watchlist", "set", "secret:x"]);
    assert_eq!(code, Some(1));
    assert_eq!(lines[0]["body"]["code"], "invalid_body");
    assert_eq!(items(&dir), pinned, "a refused list changes nothing");

    drop(core);
    let _core = Core::start(&dir);
    assert_eq!(items(&dir), pinned, "kept across a restart");
    let (code, _, _) = ctl(&dir, &["watchlist", "set"]);
    assert_eq!(code, Some(0));
    assert_eq!(items(&dir), json!([]));
}

/// T3.7: the tool catalogue lists this build's tools with what they may do, where they come
/// from, the skills that request them, and their use as Core recorded it.
#[test]
fn the_tool_catalogue_shows_each_tool_and_its_use() {
    let dir = fresh_dir("engine-e2e", "tools");
    let _core = Core::start(&dir);
    // A read and an approved write.
    let approved = submit(&dir, &task(happy_script(), json!({})));
    wait_for_run(&dir, &approved, |body| body["waiting_reason"] == "APPROVAL");
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("approval")
        .to_string();
    let (code, _, _) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(0));
    wait_for_run(&dir, &approved, |body| body["status"] == "SUCCEEDED");
    // A write above the run's highest class: refused by the policy.
    let mut narrow = task(
        json!([
            {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
            {"text": "I may not send it."}
        ]),
        json!({}),
    );
    narrow["config"]["max_class"] = json!("R1");
    let refused = submit(&dir, &narrow);
    wait_for_run(&dir, &refused, |body| {
        ["SUCCEEDED", "FAILED"].contains(&body["status"].as_str().unwrap_or(""))
    });

    let (code, lines, stderr) = ctl(&dir, &["tool", "list"]);
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(lines[0]["kind"], "tool.listing");
    let tools = lines[0]["body"]["tools"].as_array().expect("tools").clone();
    let tool = |id: &str| -> Value {
        tools
            .iter()
            .find(|tool| tool["tool_id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{id} in {tools:?}"))
    };
    let search = tool("workspace.search");
    assert_eq!(search["origin"], "built-in");
    assert_eq!(search["class"], "R1");
    assert_eq!(search["egress"], false);
    assert!(search["schema"].is_object());
    assert!(
        search["requested_by"]
            .as_array()
            .expect("skills")
            .iter()
            .any(|skill| skill == "delego/evidence-report"),
        "{search}"
    );
    assert_eq!(search["calls"], 0);
    // The repository connector's tool is in every build (M4 T4.4), requested by W2's skill.
    let publish = tool("repository.publish");
    assert_eq!(publish["origin"], "built-in");
    assert_eq!(
        (&publish["class"], &publish["egress"]),
        (&json!("R3"), &json!(true))
    );
    assert!(
        publish["requested_by"]
            .as_array()
            .expect("skills")
            .iter()
            .any(|skill| skill == "delego/publish-report"),
        "{publish}"
    );

    let read = tool("fake.read");
    assert_eq!(read["origin"], "development");
    assert_eq!(
        (
            &read["calls"],
            &read["allowed"],
            &read["asked"],
            &read["refused"]
        ),
        (&json!(1), &json!(1), &json!(0), &json!(0)),
        "{read}"
    );
    let write = tool("fake.write_idempotent");
    assert_eq!(
        (&write["class"], &write["egress"]),
        (&json!("R3"), &json!(true))
    );
    assert_eq!(
        (
            &write["calls"],
            &write["allowed"],
            &write["asked"],
            &write["refused"]
        ),
        (&json!(2), &json!(1), &json!(1), &json!(1)),
        "{write}"
    );
}

/// Every file under `dir` (database, its WAL, logs) is searched for `needle` as UTF-8 and UTF-16.
fn appears_anywhere(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let utf16: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            for entry in std::fs::read_dir(&path).expect("dir").flatten() {
                pending.push(entry.path());
            }
        } else if let Ok(bytes) = std::fs::read(&path) {
            let has = |n: &[u8]| bytes.windows(n.len()).any(|w| w == n);
            if has(needle.as_bytes()) || has(&utf16) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

/// An account added through ctl (M4 T4.2), under a name unique to this test process; its id
/// and its token's name. No token a person stored is touched.
fn test_account(dir: &std::path::Path, label: &str) -> (String, String) {
    let (_, lines, _) = ctl(dir, &["account", "list"]);
    let connector = lines[0]["body"]["connectors"][0]["connector"]
        .as_str()
        .expect("a connector")
        .to_string();
    let name = format!("e2e-{label}-{}", std::process::id());
    let (code, lines, stderr) = ctl(
        dir,
        &[
            "account",
            "add",
            &name,
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    let account = &lines[0]["body"]["account"];
    (
        account["account_id"].as_str().expect("id").to_string(),
        account["credential_ref"]
            .as_str()
            .expect("token name")
            .to_string(),
    )
}

/// A write task whose tool acts on `account`: the task names only the account (M4 T4.4).
fn write_task_with_account(account: &str) -> Value {
    let mut task = task(
        happy_script(),
        json!({"required_receipts": ["fake.write_idempotent"]}),
    );
    task["config"]["connections"] = json!({
        "fake.write_idempotent": {"connection_id": account}
    });
    task
}

#[test]
fn the_worker_resolves_the_account_credential_and_it_is_stored_nowhere() {
    let dir = fresh_dir("engine-e2e", "credential");
    let secret = format!("e2e-secret-{}-do-not-store", std::process::id());
    let core = Core::start(&dir);
    let (account, name) = test_account(&dir, "credential");
    delego_win::credentials::write_credential(&name, &secret).expect("store the test key");
    let run = submit(&dir, &write_task_with_account(&account));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl(&dir, &["approval", "decide", &approval, "approve"]);
    // Succeeding needs the credential: the dispatcher resolves it before the call.
    wait_for_run(&dir, &run, |body| body["status"] == "SUCCEEDED");
    drop(core);
    delego_win::credentials::delete_credential(&name).expect("clean up");
    assert_eq!(appears_anywhere(&dir, &secret), Vec::<String>::new());
}

#[test]
fn a_missing_account_credential_fails_the_call_before_it_is_made() {
    let dir = fresh_dir("engine-e2e", "no-credential");
    let _core = Core::start(&dir);
    // An account whose token was never stored.
    let (account, _) = test_account(&dir, "no-credential");
    let run = submit(&dir, &write_task_with_account(&account));
    wait_for_run(&dir, &run, |body| body["waiting_reason"] == "APPROVAL");
    let (_, lines, _) = ctl(&dir, &["approval", "list"]);
    let approval = lines[0]["body"]["approvals"][0]["approval_id"]
        .as_str()
        .expect("id")
        .to_string();
    ctl(&dir, &["approval", "decide", &approval, "approve"]);
    let end = wait_for_run(&dir, &run, |body| body["status"] == "FAILED");
    assert_eq!(end["detail"]["reason"], "completion_checks_failed");
    assert_eq!(effects(&dir, "fake.write_idempotent"), 0);
}

/// M4 T4.4: a task names only an account for a tool. Naming a token's name (another
/// application's, or the account's own written out), another destination, or an account that
/// is not active is refused before any run exists; the account's own values are pinned.
#[test]
fn a_task_binds_a_tool_to_an_account_only_never_to_a_credential_it_names() {
    let dir = fresh_dir("engine-e2e", "binding");
    let _core = Core::start(&dir);
    let (account, token_name) = test_account(&dir, "binding");
    let bound = |binding: Value| {
        let mut task = write_task_with_account(&account);
        task["config"]["connections"]["fake.write_idempotent"] = binding;
        task
    };
    for (binding, code) in [
        (
            json!({"connection_id": account, "credential": "delego/test/other-application"}),
            "invalid_body",
        ),
        (
            json!({"connection_id": account, "destination": "owner/elsewhere"}),
            "invalid_body",
        ),
        (
            json!({"connection_id": uuid::Uuid::now_v7().to_string()}),
            "not_found",
        ),
    ] {
        let file = dir.join("task.json");
        std::fs::write(&file, bound(binding.clone()).to_string()).expect("task file");
        let (exit, lines, _) = ctl(&dir, &["task", "submit", file.to_str().expect("path")]);
        assert_eq!(exit, Some(1), "{binding}: {lines:?}");
        assert_eq!(lines[0]["body"]["code"], code, "{binding}: {lines:?}");
    }
    let (_, lines, _) = ctl(&dir, &["run", "list"]);
    assert_eq!(lines[0]["body"]["runs"], json!([]), "no run was created");

    // The account alone: its token's name and its destination are pinned from its record.
    let run = submit(&dir, &write_task_with_account(&account));
    let (_, lines, _) = ctl(&dir, &["run", "show", &run]);
    let pinned = &lines[0]["body"]["pinned"]["connections"]["fake.write_idempotent"];
    assert_eq!(pinned["credential"], token_name.as_str(), "{pinned}");
    assert_eq!(pinned["destination"], "owner/repository", "{pinned}");
}
