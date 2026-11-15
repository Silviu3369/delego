//! Model providers and model profiles (M2 T2.8; architecture.md §9, model-gateway.md §4, §5).
//!
//! Invariants protected here:
//! - A provider's endpoint (protocol, base URL, authentication, credential reference) is fixed
//!   once added; only `enabled` changes. A run pinned to a provider id therefore always means
//!   the same endpoint, and pointing Delego elsewhere is a new provider the user adds.
//! - A credential reference is stored exactly when the provider authenticates, and it is only
//!   the name of an entry in the OS credential store: no column can hold a key.
//! - Model ids are stored as the user gave them; nothing here invents one.
//! - Every change is an event on the workspace stream, in the same transaction.

use crate::dispatch::append_with_payload;
use crate::events::{LedgerError, StreamId};
use delego_domain::{EventId, Locality, Timestamp, WorkspaceId};
use delego_policy::DataPolicy;
use delego_storage::Database;
use delego_storage::rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// How a provider authenticates a request (model-gateway.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderAuth {
    None,
    Bearer,
    XApiKey,
}

impl ProviderAuth {
    pub const fn as_str(self) -> &'static str {
        match self {
            ProviderAuth::None => "none",
            ProviderAuth::Bearer => "bearer",
            ProviderAuth::XApiKey => "x-api-key",
        }
    }

    pub fn parse(name: &str) -> Option<ProviderAuth> {
        [
            ProviderAuth::None,
            ProviderAuth::Bearer,
            ProviderAuth::XApiKey,
        ]
        .into_iter()
        .find(|auth| auth.as_str() == name)
    }
}

/// A provider as the user adds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewProvider {
    pub id: String,
    /// A protocol family id; Core checks it names an adapter before adding.
    pub protocol: String,
    pub base_url: String,
    pub auth: ProviderAuth,
    pub credential_ref: Option<String>,
    /// Declared by the user: it may only make the computed locality stricter.
    pub locality: Option<Locality>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderRecord {
    pub id: String,
    pub protocol: String,
    pub base_url: String,
    pub auth: ProviderAuth,
    pub credential_ref: Option<String>,
    pub locality: Option<Locality>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelProfileRecord {
    /// The id of the event that enabled the model first.
    pub id: String,
    pub provider_id: String,
    pub model_id: String,
    pub adapter_version: String,
    /// Pinned by runs; qualification raises it (T2.9).
    pub version: u32,
    pub capabilities: Value,
    pub enabled: bool,
    /// Its context window in tokens, as the person configured it; `None`: the engine's
    /// default (M5 T5.5).
    pub context_window: Option<u32>,
}

const PROVIDER_COLUMNS: &str = "id, protocol, base_url, auth, credential_ref, locality, enabled";
const PROFILE_COLUMNS: &str = "id, provider_id, model_id, adapter_version, version, capabilities_json, enabled, context_window";

fn corrupt(what: &str) -> LedgerError {
    LedgerError::InvalidOperation(format!("stored {what} is not valid"))
}

fn read_provider(row: &Row<'_>) -> Result<ProviderRecord, LedgerError> {
    let auth: String = row.get(3)?;
    let locality: Option<String> = row.get(5)?;
    let locality = match locality {
        None => None,
        Some(name) => Some(Locality::parse(&name).ok_or_else(|| corrupt("locality"))?),
    };
    Ok(ProviderRecord {
        id: row.get(0)?,
        protocol: row.get(1)?,
        base_url: row.get(2)?,
        auth: ProviderAuth::parse(&auth).ok_or_else(|| corrupt("authentication"))?,
        credential_ref: row.get(4)?,
        locality,
        enabled: row.get::<_, i64>(6)? == 1,
    })
}

fn read_profile(row: &Row<'_>) -> Result<ModelProfileRecord, LedgerError> {
    let capabilities: String = row.get(5)?;
    Ok(ModelProfileRecord {
        id: row.get(0)?,
        provider_id: row.get(1)?,
        model_id: row.get(2)?,
        adapter_version: row.get(3)?,
        version: u32::try_from(row.get::<_, i64>(4)?).map_err(|_| corrupt("profile version"))?,
        capabilities: serde_json::from_str(&capabilities).map_err(|_| corrupt("capabilities"))?,
        enabled: row.get::<_, i64>(6)? == 1,
        context_window: match row.get::<_, Option<i64>>(7)? {
            None => None,
            Some(tokens) => Some(u32::try_from(tokens).map_err(|_| corrupt("context window"))?),
        },
    })
}

/// A provider by id, removed or not: an id is taken once, for good (M5 T5.20).
fn provider_in(tx: &Connection, id: &str) -> Result<Option<ProviderRecord>, LedgerError> {
    let row = tx
        .query_row(
            &format!("SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = ?1"),
            params![id],
            |row| Ok(read_provider(row)),
        )
        .optional()?;
    row.transpose()
}

/// A provider by id that has not been removed: the only kind anything may use (M5 T5.20).
fn active_provider_in(tx: &Connection, id: &str) -> Result<Option<ProviderRecord>, LedgerError> {
    let row = tx
        .query_row(
            &format!(
                "SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = ?1 AND removed_at IS NULL"
            ),
            params![id],
            |row| Ok(read_provider(row)),
        )
        .optional()?;
    row.transpose()
}

fn profile_in(
    tx: &Connection,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<ModelProfileRecord>, LedgerError> {
    let row = tx
        .query_row(
            &format!(
                "SELECT {PROFILE_COLUMNS} FROM model_profiles WHERE provider_id = ?1 AND model_id = ?2"
            ),
            params![provider_id, model_id],
            |row| Ok(read_profile(row)),
        )
        .optional()?;
    row.transpose()
}

/// Adds a provider, enabled, with the event `provider.added`.
pub fn add_provider(
    database: &Database,
    workspace: WorkspaceId,
    new: NewProvider,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    // A key is sent exactly when the provider authenticates (also a CHECK in the table).
    if (new.auth == ProviderAuth::None) != new.credential_ref.is_none() {
        return Err(LedgerError::InvalidOperation(
            "a credential reference is needed exactly when the provider authenticates".into(),
        ));
    }
    database.writer().transact(move |tx| {
        if provider_in(tx, &new.id)?.is_some() {
            return Err(LedgerError::ProviderExists);
        }
        tx.execute(
            "INSERT INTO providers (id, workspace_id, protocol, base_url, auth, credential_ref,
                                    locality, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?8)",
            params![
                new.id,
                workspace.to_string(),
                new.protocol,
                new.base_url,
                new.auth.as_str(),
                new.credential_ref,
                new.locality.map(Locality::as_str),
                now.unix_millis()
            ],
        )?;
        let payload = json!({
            "provider_id": new.id,
            "protocol": new.protocol,
            "base_url": new.base_url,
            "auth": new.auth.as_str(),
            "credential_ref": new.credential_ref,
            "locality": new.locality.map(Locality::as_str),
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "provider.added", &payload, now)?;
        Ok(())
    })
}

/// Enables or disables a provider, with `provider.enabled` or `provider.disabled`. Asking for
/// the state it already has changes nothing and records nothing.
pub fn set_provider_enabled(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    enabled: bool,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = active_provider_in(tx, &id)?.ok_or(LedgerError::UnknownProvider)?;
        if current.enabled == enabled {
            return Ok(());
        }
        tx.execute(
            "UPDATE providers SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, i64::from(enabled), now.unix_millis()],
        )?;
        let kind = if enabled {
            "provider.enabled"
        } else {
            "provider.disabled"
        };
        let payload = json!({ "provider_id": id });
        append_with_payload(
            tx,
            event_id,
            StreamId::Workspace(workspace),
            kind,
            &payload,
            now,
        )?;
        Ok(())
    })
}

/// Enables a model of a provider: a new profile at version 1 with no qualified capabilities
/// (`model.enabled`), or the existing one switched back on. `context_window`, when given, is
/// set on the profile (M5 T5.5); for a model already enabled, a different window is recorded as
/// `model.context_window_set`, and anything else returns the model as is.
#[allow(clippy::too_many_arguments)]
pub fn enable_model(
    database: &Database,
    workspace: WorkspaceId,
    provider_id: &str,
    model_id: &str,
    adapter_version: &str,
    context_window: Option<u32>,
    event_id: EventId,
    now: Timestamp,
) -> Result<ModelProfileRecord, LedgerError> {
    if model_id.is_empty() {
        return Err(LedgerError::InvalidOperation(
            "the model id is empty".into(),
        ));
    }
    let (provider_id, model_id, adapter_version) = (
        provider_id.to_string(),
        model_id.to_string(),
        adapter_version.to_string(),
    );
    database.writer().transact(move |tx| {
        active_provider_in(tx, &provider_id)?.ok_or(LedgerError::UnknownProvider)?;
        let window = context_window.map(i64::from);
        match profile_in(tx, &provider_id, &model_id)? {
            Some(profile) if profile.enabled => {
                if context_window.is_none() || profile.context_window == context_window {
                    return Ok(profile);
                }
                tx.execute(
                    "UPDATE model_profiles SET context_window = ?3, updated_at = ?4
                     WHERE provider_id = ?1 AND model_id = ?2",
                    params![provider_id, model_id, window, now.unix_millis()],
                )?;
                let payload = json!({
                    "provider_id": provider_id,
                    "model_id": model_id,
                    "context_window": context_window,
                });
                let stream = StreamId::Workspace(workspace);
                append_with_payload(
                    tx,
                    event_id,
                    stream,
                    "model.context_window_set",
                    &payload,
                    now,
                )?;
                return profile_in(tx, &provider_id, &model_id)?
                    .ok_or_else(|| corrupt("model profile"));
            }
            Some(_) => {
                tx.execute(
                    "UPDATE model_profiles SET enabled = 1, updated_at = ?3,
                         context_window = COALESCE(?4, context_window)
                     WHERE provider_id = ?1 AND model_id = ?2",
                    params![provider_id, model_id, now.unix_millis(), window],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO model_profiles (id, provider_id, model_id, adapter_version,
                         version, capabilities_json, enabled, created_at, updated_at,
                         context_window)
                     VALUES (?1, ?2, ?3, ?4, 1, '{}', 1, ?5, ?5, ?6)",
                    params![
                        event_id.to_string(),
                        provider_id,
                        model_id,
                        adapter_version,
                        now.unix_millis(),
                        window
                    ],
                )?;
            }
        }
        let profile =
            profile_in(tx, &provider_id, &model_id)?.ok_or_else(|| corrupt("model profile"))?;
        let payload = json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "adapter_version": profile.adapter_version,
            "profile_version": profile.version,
            "context_window": profile.context_window,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "model.enabled", &payload, now)?;
        Ok(profile)
    })
}

/// Every provider not removed, by id.
pub fn providers(connection: &Connection) -> Result<Vec<ProviderRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PROVIDER_COLUMNS} FROM providers WHERE removed_at IS NULL ORDER BY id"
    ))?;
    let rows = statement.query_map([], |row| Ok(read_provider(row)))?;
    rows.map(|row| row?).collect()
}

/// A provider not removed; `None` for a removed one, which nothing may use again (M5 T5.20).
pub fn provider(connection: &Connection, id: &str) -> Result<Option<ProviderRecord>, LedgerError> {
    active_provider_in(connection, id)
}

/// Removes a provider (M5 T5.20), with the event `provider.removed`, and returns its record (its
/// key's name, for Core to delete the key).
///
/// Invariants:
/// - A removed provider is gone for use: it leaves the list, its models are disabled, and it can
///   never be enabled or used again ([`provider`] no longer finds it).
/// - Its row stays, with `removed_at`: the history keeps the endpoint its runs sent to, and its
///   id is never taken again ([`add_provider`] refuses it).
/// - A provider pinned by a run not yet finished is not removed; the error names those runs.
pub fn remove_provider(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<ProviderRecord, LedgerError> {
    let id = id.to_string();
    database.writer().transact(move |tx| {
        let current = active_provider_in(tx, &id)?.ok_or(LedgerError::UnknownProvider)?;
        let mut statement = tx.prepare(
            "SELECT id FROM runs
             WHERE json_extract(pinned_config_json, '$.model.provider') = ?1
               AND status NOT IN ('SUCCEEDED', 'FAILED', 'CANCELLED', 'EXPIRED')
             ORDER BY id",
        )?;
        let using: Vec<String> = statement
            .query_map(params![id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        drop(statement);
        if !using.is_empty() {
            return Err(LedgerError::ProviderInUse(using));
        }
        tx.execute(
            "UPDATE providers SET removed_at = ?2, enabled = 0, updated_at = ?2 WHERE id = ?1",
            params![id, now.unix_millis()],
        )?;
        tx.execute(
            "UPDATE model_profiles SET enabled = 0, updated_at = ?2 WHERE provider_id = ?1",
            params![id, now.unix_millis()],
        )?;
        let payload = json!({
            "provider_id": id,
            "base_url": current.base_url,
            "credential_ref": current.credential_ref,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "provider.removed", &payload, now)?;
        Ok(current)
    })
}

/// The model profiles of a provider, by model id.
pub fn model_profiles(
    connection: &Connection,
    provider_id: &str,
) -> Result<Vec<ModelProfileRecord>, LedgerError> {
    let mut statement = connection.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM model_profiles WHERE provider_id = ?1 ORDER BY model_id"
    ))?;
    let rows = statement.query_map(params![provider_id], |row| Ok(read_profile(row)))?;
    rows.map(|row| row?).collect()
}

pub fn model_profile(
    connection: &Connection,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<ModelProfileRecord>, LedgerError> {
    profile_in(connection, provider_id, model_id)
}

/// The workspace whose stream records a provider's changes.
fn provider_workspace(tx: &Connection, provider_id: &str) -> Result<WorkspaceId, LedgerError> {
    let text: String = tx
        .query_row(
            "SELECT workspace_id FROM providers WHERE id = ?1",
            params![provider_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(LedgerError::UnknownProvider)?;
    text.parse().map_err(|_| corrupt("workspace id"))
}

/// Stores a qualification report as the profile's capabilities, with `model.qualified` (the
/// report as its payload), and raises the profile version: runs pinned to the old version wait
/// until they are started again on the new one.
pub fn record_qualification(
    database: &Database,
    provider_id: &str,
    model_id: &str,
    qualification: &Value,
    event_id: EventId,
    now: Timestamp,
) -> Result<ModelProfileRecord, LedgerError> {
    let (provider_id, model_id, qualification) = (
        provider_id.to_string(),
        model_id.to_string(),
        qualification.clone(),
    );
    database.writer().transact(move |tx| {
        profile_in(tx, &provider_id, &model_id)?
            .ok_or_else(|| LedgerError::InvalidOperation("no such model profile".into()))?;
        let workspace = provider_workspace(tx, &provider_id)?;
        tx.execute(
            "UPDATE model_profiles SET capabilities_json = ?3, version = version + 1,
                 qualified_at = ?4, qualification_report_ref = ?5, updated_at = ?4
             WHERE provider_id = ?1 AND model_id = ?2",
            params![
                provider_id,
                model_id,
                qualification.to_string(),
                now.unix_millis(),
                event_id.to_string()
            ],
        )?;
        let profile =
            profile_in(tx, &provider_id, &model_id)?.ok_or_else(|| corrupt("model profile"))?;
        let payload = json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "profile_version": profile.version,
            "report": qualification,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "model.qualified", &payload, now)?;
        // A completed qualification ends whatever progress led to it.
        tx.execute(
            "DELETE FROM qualification_progress WHERE provider_id = ?1 AND model_id = ?2",
            params![provider_id, model_id],
        )?;
        Ok(profile)
    })
}

/// The model answered under another identity than the one it was qualified with (§5.1): every
/// capability drops to UNTESTED and the profile version rises, with `model.identity_changed`.
/// Nothing happens if the profile no longer holds `expected` (already recorded, or qualified
/// again since).
pub fn model_identity_changed(
    database: &Database,
    provider_id: &str,
    model_id: &str,
    expected: &str,
    reported: &str,
    event_id: EventId,
    now: Timestamp,
) -> Result<ModelProfileRecord, LedgerError> {
    let (provider_id, model_id, expected, reported) = (
        provider_id.to_string(),
        model_id.to_string(),
        expected.to_string(),
        reported.to_string(),
    );
    database.writer().transact(move |tx| {
        let profile = profile_in(tx, &provider_id, &model_id)?
            .ok_or_else(|| LedgerError::InvalidOperation("no such model profile".into()))?;
        if profile.capabilities["model_identity"].as_str() != Some(expected.as_str()) {
            return Ok(profile);
        }
        let workspace = provider_workspace(tx, &provider_id)?;
        let untested = json!({
            "model_identity": null,
            "capabilities": {},
            "identity_changed": { "expected": expected, "reported": reported },
        });
        tx.execute(
            "UPDATE model_profiles SET capabilities_json = ?3, version = version + 1,
                 updated_at = ?4
             WHERE provider_id = ?1 AND model_id = ?2",
            params![
                provider_id,
                model_id,
                untested.to_string(),
                now.unix_millis()
            ],
        )?;
        let profile =
            profile_in(tx, &provider_id, &model_id)?.ok_or_else(|| corrupt("model profile"))?;
        let payload = json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "expected": expected,
            "reported": reported,
            "profile_version": profile.version,
        });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(
            tx,
            event_id,
            stream,
            "model.identity_changed",
            &payload,
            now,
        )?;
        Ok(profile)
    })
}

/// The data policy of a workspace: the stored one, or the defaults of security.md §9.
pub fn data_policy(
    connection: &Connection,
    workspace: WorkspaceId,
) -> Result<DataPolicy, LedgerError> {
    let stored: Option<String> = connection
        .query_row(
            "SELECT policy_json FROM data_policies WHERE workspace_id = ?1",
            params![workspace.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(text) = stored else {
        return Ok(DataPolicy::default());
    };
    let names: BTreeMap<String, Vec<String>> =
        serde_json::from_str(&text).map_err(|_| corrupt("data policy"))?;
    DataPolicy::from_names(&names).map_err(|_| corrupt("data policy"))
}

/// Replaces the data policy of a workspace, with `data_policy.set` (the whole policy as its
/// payload). `delego-policy` has already refused any policy that sends secret data anywhere.
pub fn set_data_policy(
    database: &Database,
    workspace: WorkspaceId,
    policy: &DataPolicy,
    event_id: EventId,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let names = json!(policy.to_names());
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO data_policies (workspace_id, policy_json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (workspace_id) DO UPDATE SET policy_json = ?2, updated_at = ?3",
            params![workspace.to_string(), names.to_string(), now.unix_millis()],
        )?;
        let payload = json!({ "policy": names });
        let stream = StreamId::Workspace(workspace);
        append_with_payload(tx, event_id, stream, "data_policy.set", &payload, now)?;
        Ok(())
    })
}

/// A qualification kept between sessions (migration 0008).
#[derive(Clone, Debug, PartialEq)]
pub struct QualificationProgress {
    pub adapter_version: String,
    pub progress: Value,
    pub started_at: Timestamp,
}

pub fn qualification_progress(
    connection: &Connection,
    provider_id: &str,
    model_id: &str,
) -> Result<Option<QualificationProgress>, LedgerError> {
    let row = connection
        .query_row(
            "SELECT adapter_version, progress_json, started_at FROM qualification_progress
             WHERE provider_id = ?1 AND model_id = ?2",
            params![provider_id, model_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    row.map(|(adapter_version, text, started_at)| {
        Ok(QualificationProgress {
            adapter_version,
            progress: serde_json::from_str(&text).map_err(|_| corrupt("qualification progress"))?,
            started_at: Timestamp::from_unix_millis(started_at),
        })
    })
    .transpose()
}

/// Keeps the progress of a qualification after a completed run; `started_at` is the start of
/// its first session.
pub fn save_qualification_progress(
    database: &Database,
    provider_id: &str,
    model_id: &str,
    progress: &QualificationProgress,
    now: Timestamp,
) -> Result<(), LedgerError> {
    let (provider_id, model_id, progress) = (
        provider_id.to_string(),
        model_id.to_string(),
        progress.clone(),
    );
    database.writer().transact(move |tx| {
        tx.execute(
            "INSERT INTO qualification_progress
                 (provider_id, model_id, adapter_version, progress_json, started_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (provider_id, model_id) DO UPDATE SET adapter_version = ?3,
                 progress_json = ?4, started_at = ?5, updated_at = ?6",
            params![
                provider_id,
                model_id,
                progress.adapter_version,
                progress.progress.to_string(),
                progress.started_at.unix_millis(),
                now.unix_millis()
            ],
        )?;
        Ok(())
    })
}

/// Discards a qualification's progress (another identity, another adapter, too old).
pub fn clear_qualification_progress(
    database: &Database,
    provider_id: &str,
    model_id: &str,
) -> Result<(), LedgerError> {
    let (provider_id, model_id) = (provider_id.to_string(), model_id.to_string());
    database.writer().transact(move |tx| {
        tx.execute(
            "DELETE FROM qualification_progress WHERE provider_id = ?1 AND model_id = ?2",
            params![provider_id, model_id],
        )?;
        Ok(())
    })
}
