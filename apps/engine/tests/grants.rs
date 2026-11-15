//! Standing grants through `ctl` (M5 T5.17), with real processes: a grant is made together with
//! an approval, from the approval's own record; the same action then runs without asking and
//! the grant counts its use; revoking it withdraws it, so the next one asks again (Silviu's rule
//! of 15 Nov 2026). Development build only (`dev-approvals`, `dev-fakes`).
//!
//! A tainted run (every run is, from its first model answer) may use only a grant that fixes
//! the account, the destination and the arguments, so the write here acts on a test account.
//! Its token is fake, under a name unique to this test process, and deleted at the end.
#![cfg(windows)]

mod common;

use common::{Core, TestToken, ctl, fresh_dir, submit, wait_for_run};
use serde_json::{Value, json};
use std::path::Path;

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

fn writes(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("dev-effects.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.split('\t').next() == Some("fake.write_idempotent"))
        .count()
}

/// A run that sends the Q3 report to ops on `account`.
fn send(dir: &Path, account: &str) -> String {
    submit(
        dir,
        &json!({
            "goal": "Send the Q3 report to ops",
            "acceptance": {"required_receipts": ["fake.write_idempotent"]},
            "config": {
                "system": ["You are a careful assistant."],
                "tools": ["fake.write_idempotent"],
                "max_class": "R3",
                "data_class": "INTERNAL",
                "connections": {"fake.write_idempotent": {"connection_id": account}},
                "budgets": {"model_calls": 4, "tool_calls": 4, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2},
                "model_script": [
                    {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                    {"text": "Sent."}
                ]
            }
        }),
    )
}

fn waiting_approval(dir: &Path, run: &str) -> String {
    let waiting = wait_for_run(dir, run, |body| body["status"] == "WAITING");
    assert_eq!(waiting["waiting_reason"], "APPROVAL", "{waiting}");
    ok(dir, &["approval", "list"])["approvals"]
        .as_array()
        .expect("approvals")
        .iter()
        .find(|approval| approval["run_id"] == run)
        .and_then(|approval| approval["approval_id"].as_str())
        .expect("its approval")
        .to_string()
}

#[test]
fn a_grant_made_with_an_approval_lets_the_same_action_run_until_it_is_revoked() {
    let dir = fresh_dir("engine-grants", "approve-and-allow");
    let _core = Core::start(&dir);
    let connector = ok(&dir, &["account", "list"])["connectors"][0]["connector"]
        .as_str()
        .expect("connector")
        .to_string();
    let added = ok(
        &dir,
        &[
            "account",
            "add",
            &format!("t517-{}", std::process::id()),
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
    );
    let account = added["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let credential = added["account"]["credential_ref"]
        .as_str()
        .expect("name")
        .to_string();
    let _token = TestToken::store(&credential, "a-fake-token-for-a-test");

    // A grant comes only with an approval, for 7, 30 or 90 days.
    let first = send(&dir, &account);
    let approval = waiting_approval(&dir, &first);
    for args in [
        [
            "approval",
            "decide",
            approval.as_str(),
            "deny",
            "--grant-days",
            "30",
        ]
        .as_slice(),
        [
            "approval",
            "decide",
            approval.as_str(),
            "approve",
            "--grant-days",
            "5",
        ]
        .as_slice(),
    ] {
        let (code, lines, _) = ctl(&dir, args);
        assert_eq!(code, Some(1), "{args:?}: {lines:?}");
    }
    assert_eq!(
        ok(&dir, &["grant", "list"])["grants"],
        json!([]),
        "nothing was made"
    );

    // Approved with 30 days: the run goes on, and a grant fixes exactly what the approval did.
    let decided = ok(
        &dir,
        &[
            "approval",
            "decide",
            &approval,
            "approve",
            "--grant-days",
            "30",
        ],
    );
    let grant_id = decided["grant_id"].as_str().expect("a grant").to_string();
    wait_for_run(&dir, &first, |body| body["status"] == "SUCCEEDED");
    let grants = ok(&dir, &["grant", "list"])["grants"].clone();
    let grant = &grants[0];
    assert_eq!(grant["grant_id"], grant_id.as_str());
    assert_eq!(grant["tool_id"], "fake.write_idempotent");
    assert_eq!(grant["connection_id"], account.as_str());
    assert_eq!(grant["destination"], "ops@example.test");
    assert_eq!(grant["data_class"], "INTERNAL");
    assert_eq!(grant["uses"], 0, "the approval allowed the first");
    let bounds = grant["bounds"].as_array().expect("bounds");
    assert!(bounds.contains(&json!({"name": "to", "equals": "ops@example.test"})));
    assert!(bounds.contains(&json!({"name": "body", "equals": "Q3 report"})));
    // Created a moment after the expiry was computed: 30 days to the nearest day.
    let days = (grant["expires_at_ms"].as_i64().expect("expiry")
        - grant["created_at_ms"].as_i64().expect("created")
        + 43_200_000)
        / 86_400_000;
    assert_eq!(days, 30);

    // The same action runs without asking, on the grant.
    let second = send(&dir, &account);
    wait_for_run(&dir, &second, |body| body["status"] == "SUCCEEDED");
    assert_eq!(writes(&dir), 2);
    assert_eq!(ok(&dir, &["grant", "list"])["grants"][0]["uses"], 1);

    // Revoked: withdrawn, so the next one asks again; nothing runs without the person.
    let revoked = ok(&dir, &["grant", "revoke", &grant_id]);
    assert_eq!(revoked["grant_id"], grant_id.as_str());
    let third = send(&dir, &account);
    waiting_approval(&dir, &third);
    assert_eq!(writes(&dir), 2);
    let listed = ok(&dir, &["grant", "list"])["grants"][0].clone();
    assert!(listed["revoked_at_ms"].is_i64(), "{listed}");
    let (code, _, _) = ctl(&dir, &["grant", "revoke", &grant_id]);
    assert_eq!(code, Some(1), "revoked once");
}
