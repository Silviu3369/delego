//! Accounts through Core (M4 T4.2; security.md §8.1): `account.add`, `account.list`,
//! `account.get` and `account.remove`.
//!
//! - An account names a connector of this build and the one destination it may write to, as
//!   that connector checks it; the name a person gives becomes the token's name,
//!   `delego/account/<name>` (the ledger derives it and the table checks it).
//! - No message carries a token. The token is stored by the shell's Windows prompt, or
//!   `save-key.ps1`, straight into Credential Manager; Core only names it.
//! - Removing an account stops Delego from using it and deletes its token from this computer's
//!   Credential Manager; it revokes nothing at the service, and the answer says whether a token
//!   was deleted.
//! - Each change is an event on the workspace stream (the ledger records it).

use delego_domain::{ConnectionId, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{self as ledger, AccountRecord, LedgerError, NewAccount};
use delego_protocol::{
    AccountAdd, AccountAdded, AccountGet, AccountListing, AccountRemove, AccountRemoved,
    AccountView, ConnectorView, ErrorCode, Message,
};
use delego_secrets::{CredentialRef, CredentialStore};
use delego_storage::Database;
use delego_tools::connectors::{connector, connectors};

pub type Refusal = (ErrorCode, String);

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::InvalidOperation(reason) => invalid(reason),
        LedgerError::UnknownAccount => (ErrorCode::NotFound, error.to_string()),
        LedgerError::AccountExists => (ErrorCode::Conflict, error.to_string()),
        other => internal(other),
    }
}

/// An account as clients see it: its record and its connector's label.
fn view(account: AccountRecord) -> AccountView {
    let connector_label = connector(&account.connector)
        .map(|info| info.label.to_string())
        // A connector this build no longer has: its id is all there is to show.
        .unwrap_or_else(|| account.connector.clone());
    AccountView {
        account_id: account.id,
        name: account.name,
        connector: account.connector,
        connector_label,
        destination: account.destination,
        credential_ref: account.credential_ref,
        added_at_ms: account.created_at.unix_millis(),
    }
}

/// `account.add`: a known connector and a destination it accepts; the ledger checks the name.
pub fn add(
    database: &Database,
    workspace: WorkspaceId,
    add: &AccountAdd,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let info = connector(&add.connector).ok_or_else(|| {
        let known: Vec<&str> = connectors().iter().map(|info| info.id).collect();
        invalid(format!(
            "unknown connector `{}`; this build has: {}",
            add.connector,
            known.join(", ")
        ))
    })?;
    (info.check_destination)(&add.destination).map_err(invalid)?;
    let account = ledger::add_account(
        database,
        workspace,
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: add.name.clone(),
            connector: info.id.to_string(),
            destination: add.destination.clone(),
        },
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    Ok(Message::AccountAdded(AccountAdded {
        account: view(account),
    }))
}

/// `account.list`: the active accounts, and the connectors an account may be added for.
pub fn list(database: &Database) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let accounts = ledger::accounts(&reader).map_err(refusal)?;
    Ok(Message::AccountListing(AccountListing {
        accounts: accounts.into_iter().map(view).collect(),
        connectors: connectors()
            .iter()
            .map(|info| ConnectorView {
                connector: info.id.to_string(),
                label: info.label.to_string(),
                destination_label: info.destination_label.to_string(),
            })
            .collect(),
    }))
}

/// `account.get`: an active account's record, what the shell reads before it asks for its token.
pub fn get(database: &Database, get: &AccountGet) -> Result<Message, Refusal> {
    let reader = database.reader().map_err(internal)?;
    let account = ledger::account(&reader, &get.account_id)
        .map_err(refusal)?
        .filter(|account| account.removed_at.is_none())
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no account `{}`", get.account_id),
            )
        })?;
    Ok(Message::AccountState(view(account)))
}

/// `account.remove`: recorded first, then its token deleted from this computer.
pub fn remove(
    database: &Database,
    workspace: WorkspaceId,
    credentials: &dyn CredentialStore,
    remove: &AccountRemove,
    now: Timestamp,
) -> Result<Message, Refusal> {
    let account = ledger::remove_account(
        database,
        workspace,
        &remove.account_id,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(refusal)?;
    let (token_deleted, token_problem) =
        match credentials.delete(&CredentialRef::new(account.credential_ref.clone())) {
            Ok(deleted) => (deleted, None),
            Err(error) => {
                tracing::warn!(%error, account = %account.id, "an account's token was not deleted");
                (false, Some(error.to_string()))
            }
        };
    Ok(Message::AccountRemoved(AccountRemoved {
        account_id: account.id,
        name: account.name,
        token_deleted,
        token_problem,
    }))
}

/// The accounts a task's run acts on (M4 T4.4), as Core pins them: for each tool the task names
/// only an account (`connection_id`); the account must be active and of the run's workspace,
/// and a connector's tool is bound only to an account of that connector. Core fills the token's
/// name and the destination from the account's record; a task that names another token or
/// destination is refused, so no task can point a tool at a credential or a place of its
/// choosing.
pub fn pin_connections(
    database: &Database,
    workspace: WorkspaceId,
    config: &mut delego_runtime::RunConfig,
) -> Result<(), Refusal> {
    if config.connections.is_empty() {
        return Ok(());
    }
    let reader = database.reader().map_err(internal)?;
    for (tool, binding) in config.connections.iter_mut() {
        let account = ledger::account(&reader, &binding.connection_id)
            .map_err(refusal)?
            .filter(|account| {
                account.removed_at.is_none() && account.workspace_id == workspace.to_string()
            })
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no active account `{}` for `{tool}`", binding.connection_id),
                )
            })?;
        if let Some(info) = connectors().iter().find(|info| info.tool == tool.as_str())
            && info.id != account.connector
        {
            return Err(invalid(format!(
                "`{tool}` acts only on an account of its connector; `{}` is not one",
                account.name
            )));
        }
        let names_another_token =
            !binding.credential.is_empty() && binding.credential != account.credential_ref;
        let names_another_place = binding
            .destination
            .as_ref()
            .is_some_and(|destination| *destination != account.destination);
        if names_another_token || names_another_place {
            return Err(invalid(format!(
                "a task names only the account for `{tool}`; its token and destination come from the account"
            )));
        }
        binding.credential = account.credential_ref;
        binding.destination = Some(account.destination);
    }
    Ok(())
}

/// The artifact version handed over to a task's run (M4 T4.4, W2), as Core pins it: an artifact
/// of the run's workspace, with its path, version and hash from its record, whatever the task
/// said about them. The run is told which artifact it was given, in a line of its system text
/// that Delego writes.
pub fn pin_handover(
    database: &Database,
    workspace: WorkspaceId,
    config: &mut delego_runtime::RunConfig,
) -> Result<(), Refusal> {
    let Some(handover) = config.handover.as_mut() else {
        return Ok(());
    };
    let reader = database.reader().map_err(internal)?;
    let artifact = delego_artifacts::store::artifact(&reader, &handover.artifact_id)
        .map_err(internal)?
        .filter(|artifact| artifact.workspace_id == workspace.to_string())
        .ok_or_else(|| {
            (
                ErrorCode::NotFound,
                format!("no artifact `{}` to hand over", handover.artifact_id),
            )
        })?;
    let sha256: String = artifact
        .sha256
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    handover.path = artifact.path_id;
    handover.version = artifact.version;
    handover.sha256 = sha256;
    let line = format!(
        "Delego hands this run one artifact version: artifact `{}` ({}, version {}, SHA-256 {}…).",
        handover.artifact_id,
        handover.path,
        handover.version,
        &handover.sha256[..16]
    );
    if !config.system.contains(&line) {
        config.system.push(line);
    }
    Ok(())
}
