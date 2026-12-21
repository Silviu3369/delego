//! Accounts (M4 T4.2; security.md §8.1): what a connector acts on, added and removed by the
//! person.
//!
//! Invariants protected here:
//! - An account's token is named `delego/account/<name>`, derived from its name, never given:
//!   configuration can never point Delego at another application's credentials (also a CHECK
//!   in the table). No column can hold the token.
//! - A name is a short plain name (letters, digits, `.`, `_`, `-`), so the token's name is
//!   unambiguous; one active account holds it at a time.
//! - An account's connector, destination and token name never change once added; to act
//!   elsewhere the person adds another account.
//! - Removing an account keeps its record (runs, approvals and grants name it by id) and stops
//!   its use; it revokes nothing at the service.
//! - Every change is an event on the workspace stream, in the same transaction.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use crate::sync_sources::stop_the_syncs_of_account;
use delego_domain::{ConnectionId, EventId, IdSource, Timestamp, WorkspaceId};
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

/// The only credential names an account's token may have.
pub const ACCOUNT_CREDENTIAL_PREFIX: &str = "delego/account/";
const MAX_NAME: usize = 64;

/// An account as the person adds it; Core has checked the connector and the destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAccount {
    pub id: ConnectionId,
    pub name: String,
    pub connector: String,
    pub destination: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRecord {
    /// A `ConnectionId`.
    pub id: String,
    pub workspace_id: String,
    pub name: String,
    pub connector: String,
    pub destination: String,
    /// `delego/account/<name>`.
    pub credential_ref: String,
    pub created_at: Timestamp,
    pub removed_at: Option<Timestamp>,
}

/// Account names: letters, digits, `.`, `_` and `-`, 1 to 64 characters.
pub fn check_account_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "account name `{name}`: letters, digits, `.`, `_` and `-`, 1 to {MAX_NAME} characters"
        ))
    }
}

/// The name of an account's token in the credential store.
pub fn account_credential_ref(name: &str) -> String {
    format!("{ACCOUNT_CREDENTIAL_PREFIX}{name}")
}

const COLUMNS: &str =
    "id, workspace_id, name, connector, destination, credential_ref, created_at, removed_at";

fn read_account(row: &Row<'_>) -> Result<AccountRecord, delego_storage::rusqlite::Error> {
    Ok(AccountRecord {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        name: row.get(2)?,
        connector: row.get(3)?,
        destination: row.get(4)?,
        credential_ref: row.get(5)?,
        created_at: Timestamp::from_unix_millis(row.get(6)?),
        removed_at: row
            .get::<_, Option<i64>>(7)?
            .map(Timestamp::from_unix_millis),
    })
}

fn account_in(tx: &Connection, id: &str) -> Result<Option<AccountRecord>, LedgerError> {
    Ok(tx
        .query_row(
            &format!("SELECT {COLUMNS} FROM accounts WHERE id = ?1"),
            params![id],
            read_account,
        )
        .optional()?)
}

/// Adds an account with the event `account.added`. Refused when its name is not a plain name
/// or an active account holds it.
pub fn add_account(
    database: &Database,
    workspace: WorkspaceId,
    new: NewAccount,
    event_id: EventId,
    now: Timestamp,
) -> Result<AccountRecord, LedgerError> {
    check_account_name(&new.name).map_err(LedgerError::InvalidOperation)?;
    let credential_ref = account_credential_ref(&new.name);
    database.writer().transact(move |tx| {
        let taken: Option<String> = tx
            .query_row(
                "SELECT id FROM accounts WHERE name = ?1 AND removed_at IS NULL",
                params![new.name],
                |row| row.get(0),
            )
            .optional()?;
        if taken.is_some() {
            return Err(LedgerError::AccountExists);
        }
        let id = new.id.to_string();
        tx.execute(
            "INSERT INTO accounts (id, workspace_id, name, connector, destination,
                                   credential_ref, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                workspace.to_string(),
                new.name,
                new.connector,
                new.destination,
                credential_ref,
                now.unix_millis()
            ],
        )?;
        let payload = json!({
            "account_id": id,
            "name": new.name,
            "connector": new.connector,
            "destination": new.destination,
            "credential_ref": credential_ref,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "account.added", &payload, now)?;
        account_in(tx, &id)?
            .ok_or_else(|| LedgerError::InvalidOperation("the account was not stored".to_string()))
    })
}

/// Removes an active account with the event `account.removed`; its record stays, marked
/// removed. Refused for an account that does not exist or is already removed.
pub fn remove_account<I>(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    mut ids: I,
    now: Timestamp,
) -> Result<AccountRecord, LedgerError>
where
    I: IdSource + Send + 'static,
{
    let id = id.to_string();
    database.writer().transact(move |tx| {
        // Only this workspace's account: its sources, whose syncs end here, are this
        // workspace's too (T9.7's independent review).
        let current = account_in(tx, &id)?
            .filter(|account| account.removed_at.is_none())
            .filter(|account| account.workspace_id == workspace.to_string())
            .ok_or(LedgerError::UnknownAccount)?;
        // Its sources no longer sync (ADR-036, 12): a sync running now ends in this same
        // transaction, so nothing it received afterwards is kept (T9.7's independent review).
        stop_the_syncs_of_account(tx, workspace, &id, &mut ids, now)?;
        tx.execute(
            "UPDATE accounts SET removed_at = ?2 WHERE id = ?1",
            params![id, now.unix_millis()],
        )?;
        let payload = json!({
            "account_id": id,
            "name": current.name,
            "credential_ref": current.credential_ref,
        });
        let stream = StreamId::Workspace(workspace);
        let event_id = EventId::new(&mut ids);
        append_with_payload(tx, event_id, stream, "account.removed", &payload, now)?;
        account_in(tx, &id)?.ok_or(LedgerError::UnknownAccount)
    })
}

/// The active accounts, by name.
pub fn accounts(connection: &Connection) -> Result<Vec<AccountRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM accounts WHERE removed_at IS NULL ORDER BY name"
    ))?;
    let rows = statement.query_map([], read_account)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// One account by id, active or removed.
pub fn account(connection: &Connection, id: &str) -> Result<Option<AccountRecord>, LedgerError> {
    account_in(connection, id)
}
