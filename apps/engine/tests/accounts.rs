//! Accounts through `ctl` (M4 T4.2), with a real Core: an account is added, listed, shown and
//! removed; its token's name is always `delego/account/<name>`; removing it deletes its token
//! from this computer's Credential Manager and records the removal; a name, connector or
//! destination Delego does not accept is refused and nothing is added.
//!
//! No service is named here (ADR-027 amendment): the connector is the first one the build
//! lists. The tokens these tests store are fake and their names unique to this test process, so
//! they never touch a token a person stored.
#![cfg(windows)]

mod common;

use common::{Core, TestToken, credential_lock, ctl, fresh_dir};
use delego_win::credentials::read_credential;
use serde_json::Value;
use std::path::Path;

/// `ctl` must answer; its body.
fn answered(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// `ctl` must be refused; Core's error code.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(
        code,
        Some(1),
        "{args:?} was not refused: {stderr} {lines:?}"
    );
    assert_eq!(lines[0]["kind"], "error", "{lines:?}");
    lines[0]["body"]["code"].as_str().expect("code").to_string()
}

/// The first connector this build lists: its id.
fn connector(dir: &Path) -> String {
    let listing = answered(dir, &["account", "list"]);
    let connectors = listing["connectors"].as_array().expect("connectors");
    assert!(!connectors.is_empty(), "this build has a connector");
    assert!(
        connectors[0]["label"]
            .as_str()
            .is_some_and(|l| !l.is_empty())
    );
    connectors[0]["connector"]
        .as_str()
        .expect("connector id")
        .to_string()
}

/// An account name no person uses: unique to this test process.
fn test_name(label: &str) -> String {
    format!("t42-{label}-{}", std::process::id())
}

#[test]
fn an_account_is_added_listed_shown_and_removed_through_ctl() {
    let dir = fresh_dir("accounts", "lifecycle");
    let _core = Core::start(&dir);
    let connector = connector(&dir);
    let name = test_name("lifecycle");
    let added = answered(
        &dir,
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
    let account = &added["account"];
    let id = account["account_id"].as_str().expect("id").to_string();
    let credential = format!("delego/account/{name}");
    assert_eq!(account["name"], name.as_str());
    assert_eq!(account["connector"], connector.as_str());
    assert_eq!(account["destination"], "owner/repository");
    assert_eq!(account["credential_ref"], credential.as_str());
    assert!(
        account.get("token").is_none(),
        "an account never carries a token"
    );

    let listed = answered(&dir, &["account", "list"]);
    assert_eq!(listed["accounts"], serde_json::json!([account.clone()]));
    assert_eq!(&answered(&dir, &["account", "show", &id]), account);

    // A token stored as the shell's prompt or save-key.ps1 stores it, then removed with the
    // account: Delego no longer lists the account, and the token is gone from this computer.
    let _token = TestToken::store(&credential, "fake-token-for-a-test");
    {
        // Core deletes the token: a credential change, so one at a time (common::credential_lock).
        let _lock = credential_lock();
        let removed = answered(&dir, &["account", "remove", &id]);
        assert_eq!(removed["account_id"], id.as_str());
        assert_eq!(removed["token_deleted"], true, "{removed}");
        assert!(read_credential(&credential).expect("read").is_none());
    }
    assert_eq!(
        answered(&dir, &["account", "list"])["accounts"],
        serde_json::json!([])
    );
    // Shown or removed again, it is not found.
    assert_eq!(refused(&dir, &["account", "show", &id]), "not_found");
    assert_eq!(refused(&dir, &["account", "remove", &id]), "not_found");
}

#[test]
fn removing_an_account_whose_token_was_never_stored_deletes_nothing() {
    let dir = fresh_dir("accounts", "no-token");
    let _core = Core::start(&dir);
    let connector = connector(&dir);
    let name = test_name("no-token");
    let added = answered(
        &dir,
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
    let id = added["account"]["account_id"]
        .as_str()
        .expect("id")
        .to_string();
    let removed = {
        let _lock = credential_lock();
        answered(&dir, &["account", "remove", &id])
    };
    assert_eq!(removed["token_deleted"], false, "{removed}");
    assert_eq!(removed["token_problem"], Value::Null, "{removed}");
}

#[test]
fn an_account_needs_a_plain_name_a_known_connector_and_a_destination_it_accepts() {
    let dir = fresh_dir("accounts", "refused");
    let _core = Core::start(&dir);
    let connector = connector(&dir);
    let add = |name: &str, connector: &str, destination: &str| {
        refused(
            &dir,
            &[
                "account",
                "add",
                name,
                "--connector",
                connector,
                "--destination",
                destination,
            ],
        )
    };
    let name = test_name("refused");
    // A name that would give the token another or an ambiguous name.
    for bad in ["has space", "slash/name", "../provider/x", &"x".repeat(65)] {
        assert_eq!(
            add(bad, &connector, "owner/repository"),
            "invalid_body",
            "{bad}"
        );
    }
    assert_eq!(
        add(&name, "no-such-connector", "owner/repository"),
        "invalid_body"
    );
    for bad in [
        "owner",
        "owner/name/more",
        "https://example.test/owner/name",
        "own er/x",
    ] {
        assert_eq!(add(&name, &connector, bad), "invalid_body", "{bad}");
    }
    assert_eq!(
        answered(&dir, &["account", "list"])["accounts"],
        serde_json::json!([])
    );

    // A name is taken once while its account is active.
    answered(
        &dir,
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
    assert_eq!(add(&name, &connector, "owner/other"), "conflict");
    let listed = answered(&dir, &["account", "list"]);
    assert_eq!(
        listed["accounts"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
    assert_eq!(listed["accounts"][0]["destination"], "owner/repository");
}
