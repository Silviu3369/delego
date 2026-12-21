//! Accounts (M4 T4.2): what a connector acts on, added and removed by the person, every change
//! an event on the workspace stream; the token's name is always `delego/account/<name>` and no
//! column can hold the token.

use delego_domain::{Clock, ConnectionId, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    ACCOUNT_CREDENTIAL_PREFIX, LedgerError, NewAccount, StreamId, account, accounts, add_account,
    create_workspace, remove_account, verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, params};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const LATER: Timestamp = Timestamp::from_unix_millis(1_793_500_060_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn workspace(name: &str) -> (Database, PathBuf, WorkspaceId) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "accounts-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    (database, path, workspace)
}

fn new_account(name: &str) -> NewAccount {
    NewAccount {
        id: ConnectionId::new(&mut SystemIds),
        name: name.to_string(),
        connector: "connector-a".to_string(),
        destination: "owner/repository".to_string(),
    }
}

/// The workspace stream's events: kind and payload.
fn workspace_events(path: &Path, workspace: WorkspaceId) -> Vec<(String, Value)> {
    let raw = Connection::open(path).expect("raw");
    let mut statement = raw
        .prepare(
            "SELECT e.kind, p.body FROM events e LEFT JOIN payloads p ON p.id = e.id
             WHERE e.stream_id = ?1 ORDER BY e.seq",
        )
        .expect("query");
    statement
        .query_map([workspace.to_string()], |r| {
            let body: Option<Vec<u8>> = r.get(1)?;
            Ok((
                r.get::<_, String>(0)?,
                body.map(|bytes| serde_json::from_slice(&bytes).expect("json"))
                    .unwrap_or(Value::Null),
            ))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("events")
}

#[test]
fn an_account_is_added_listed_and_recorded_as_an_event() {
    let (database, path, workspace) = workspace("add");
    let new = new_account("w2-test");
    let id = new.id.to_string();
    let added = add_account(&database, workspace, new, event(), NOW).expect("add");
    assert_eq!(added.id, id);
    assert_eq!(added.credential_ref, "delego/account/w2-test");
    assert!(added.credential_ref.starts_with(ACCOUNT_CREDENTIAL_PREFIX));
    assert_eq!(added.removed_at, None);

    let reader = database.reader().expect("reader");
    let listed = accounts(&reader).expect("list");
    assert_eq!(listed, vec![added.clone()]);
    assert_eq!(account(&reader, &id).expect("read"), Some(added));

    let events = workspace_events(&path, workspace);
    let kinds: Vec<&str> = events.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["workspace.created", "account.added"]);
    let payload = &events[1].1;
    assert_eq!(payload["account_id"], id.as_str());
    assert_eq!(payload["name"], "w2-test");
    assert_eq!(payload["connector"], "connector-a");
    assert_eq!(payload["destination"], "owner/repository");
    assert_eq!(payload["credential_ref"], "delego/account/w2-test");
    let chain = verify_chain(&reader, &StreamId::Workspace(workspace)).expect("verify");
    assert_eq!((chain.events, chain.broken), (2, None));
}

#[test]
fn an_account_name_is_taken_once_while_its_account_is_active() {
    let (database, _, workspace) = workspace("unique");
    let first = add_account(&database, workspace, new_account("a"), event(), NOW).expect("add");
    assert!(matches!(
        add_account(&database, workspace, new_account("a"), event(), NOW),
        Err(LedgerError::AccountExists)
    ));
    // Removed, its name (and so its token's name) may serve a new account.
    remove_account(&database, workspace, &first.id, SystemIds, LATER).expect("remove");
    let again = add_account(&database, workspace, new_account("a"), event(), LATER).expect("again");
    assert_ne!(again.id, first.id);
    let reader = database.reader().expect("reader");
    assert_eq!(accounts(&reader).expect("list"), vec![again]);
}

#[test]
fn a_removed_account_is_no_longer_listed_and_its_removal_is_recorded() {
    let (database, path, workspace) = workspace("remove");
    let added = add_account(&database, workspace, new_account("b"), event(), NOW).expect("add");
    let removed =
        remove_account(&database, workspace, &added.id, SystemIds, LATER).expect("remove");
    assert_eq!(removed.removed_at, Some(LATER));
    let reader = database.reader().expect("reader");
    assert!(accounts(&reader).expect("list").is_empty());
    // Its record stays: runs and approvals name it.
    assert_eq!(
        account(&reader, &added.id)
            .expect("read")
            .map(|a| a.removed_at),
        Some(Some(LATER))
    );
    let events = workspace_events(&path, workspace);
    assert_eq!(
        events.last().map(|(kind, _)| kind.as_str()),
        Some("account.removed")
    );
    assert_eq!(
        events.last().expect("event").1["account_id"],
        added.id.as_str()
    );

    // Removing it again, or an account that never existed, is refused and records nothing.
    for id in [
        added.id.clone(),
        ConnectionId::new(&mut SystemIds).to_string(),
    ] {
        assert!(matches!(
            remove_account(&database, workspace, &id, SystemIds, LATER),
            Err(LedgerError::UnknownAccount)
        ));
    }
    assert_eq!(workspace_events(&path, workspace).len(), events.len());

    // T9.7's independent review: another workspace removes none of this one's accounts.
    let kept = add_account(&database, workspace, new_account("c"), event(), NOW).expect("add");
    let other = WorkspaceId::new(&mut SystemIds);
    assert!(matches!(
        remove_account(&database, other, &kept.id, SystemIds, LATER),
        Err(LedgerError::UnknownAccount)
    ));
    let reader = database.reader().expect("reader");
    assert_eq!(accounts(&reader).expect("list"), vec![kept]);
}

#[test]
fn a_token_name_outside_the_account_namespace_cannot_be_stored() {
    let (database, path, workspace) = workspace("namespace");
    // A name that would make the token's name ambiguous or unreadable is refused.
    for bad in [
        "",
        "has space",
        "slash/name",
        "line\nbreak",
        &"x".repeat(65),
    ] {
        assert!(
            matches!(
                add_account(&database, workspace, new_account(bad), event(), NOW),
                Err(LedgerError::InvalidOperation(_))
            ),
            "{bad:?}"
        );
    }
    // Neither can the table hold a token name other than `delego/account/<name>`.
    let raw = Connection::open(&path).expect("raw");
    for credential in [
        "delego/provider/x",
        "delego/account/y",
        "other-application/x",
    ] {
        let inserted = raw.execute(
            "INSERT INTO accounts (id, workspace_id, name, connector, destination, credential_ref, created_at)
             VALUES (?1, ?2, 'x', 'c', 'd', ?3, 0)",
            params![
                ConnectionId::new(&mut SystemIds).to_string(),
                workspace.to_string(),
                credential
            ],
        );
        assert!(inserted.is_err(), "{credential} was stored");
    }
    let reader = database.reader().expect("reader");
    assert!(accounts(&reader).expect("list").is_empty());
}
