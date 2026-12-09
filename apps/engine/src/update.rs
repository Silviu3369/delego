//! Updates from a file (M7 T7.8, ADR-030, architecture.md §5.1).
//!
//! - **The check** ([`check`]). Core copies the file the person chose into
//!   `<data folder>\updates` and checks the copy (`delego_package::check_package`) against the
//!   key this build trusts and the version it runs, never the file the person chose. It then
//!   takes the installer out of the copy (`delego_package::extract_installer`), hashing it again
//!   against the signed manifest, and removes the copy. What it keeps is that installer, and, in
//!   memory, what the signed manifest says: the version, the size and the SHA-256.
//! - **The install** ([`may_install`], [`prepare`]). Only what the check accepted, exactly as the
//!   native confirmation showed it (ADR-012): the same id, version, size and SHA-256. Core hashes
//!   the installer again, records the intent (`workspace.update_started`), makes a backup of the
//!   kind `BEFORE_UPDATE` (T7.3) and records that it is ready (`workspace.update_ready`). Then it
//!   stops its worker and stops (`core.rs`), a stop that recovery already handles: runs in flight
//!   go on after the next start, an effect cut off is reconciled, never made again.
//! - **The next start** ([`settle`]). An update that started and has not ended is recorded once
//!   as ended (`workspace.update_ended`): `INSTALLED` when Core now runs the version it was for,
//!   `NOT_INSTALLED` when Core stopped for it and the same version started again, `NOT_STARTED`
//!   when it ended before Core stopped. The folder `updates` is emptied.
//!
//! The installer is started by the shell, not by Core: it checks the copy's hash once more
//! through a handle that refuses writers, starts it silently and exits
//! (`delego_client::shell::install_update`).

use crate::approvals::Client;
use crate::backup::{BackupKind, Backups};
use delego_domain::{EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger as ledger;
use delego_observability::failpoint;
use delego_package::{PublicKey, Version};
use delego_protocol::{ErrorCode, UpdateChecked, UpdateOutcome, UpdateState};
use delego_storage::Database;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The folder in the data folder where Core keeps the copy it checks and the installer it took
/// out of it.
pub const FOLDER: &str = "updates";

/// The file of the version a development build plays, in the data folder (development builds
/// only): a test starts the same build as the newer one (`settle`).
#[cfg(feature = "dev-fakes")]
pub const DEV_VERSION_FILE: &str = "dev-version";

/// A refused request: the code and the reason.
type Refusal = (ErrorCode, String);

/// The version this build runs: the workspace's version, compiled in. A development build with
/// `dev-fakes` reads it instead from the file `dev-version` in the data folder when that file
/// holds a version, so a test can start the same build as a newer one; a release build never
/// reads the file.
pub fn running_version(data: &Path) -> Result<Version, String> {
    #[cfg(feature = "dev-fakes")]
    if let Some(version) = std::fs::read_to_string(data.join(DEV_VERSION_FILE))
        .ok()
        .and_then(|text| Version::parse(text.trim()).ok())
    {
        return Ok(version);
    }
    #[cfg(not(feature = "dev-fakes"))]
    let _ = data;
    crate::package::running_version()
}

/// The key this build trusts, as the protocol names it: `TEST` in a development build with
/// `dev-fakes`, `RELEASE` otherwise (`crate::package::trusted_key`).
pub fn trusted_key_name() -> &'static str {
    if cfg!(feature = "dev-fakes") {
        "TEST"
    } else {
        "RELEASE"
    }
}

pub fn folder(data: &Path) -> PathBuf {
    data.join(FOLDER)
}

/// A package Core checked and has not installed: what its signed manifest says, and the
/// installer Core took out of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub update_id: String,
    pub version: Version,
    pub running: Version,
    /// The installer's file name in [`FOLDER`].
    pub installer: String,
    pub installer_bytes: u64,
    /// Lowercase hex.
    pub installer_sha256: String,
}

impl Checked {
    pub fn view(&self) -> UpdateChecked {
        UpdateChecked {
            update_id: self.update_id.clone(),
            version: self.version.to_string(),
            running_version: self.running.to_string(),
            installer_bytes: self.installer_bytes,
            installer_sha256: self.installer_sha256.clone(),
            signed_with: trusted_key_name().to_string(),
        }
    }

    pub fn path(&self, data: &Path) -> PathBuf {
        folder(data).join(&self.installer)
    }

    /// What `update.install` must name, as `delego_protocol::change_subject` makes it.
    pub fn subject(&self) -> Value {
        json!({
            "change": "update.install",
            "update_id": self.update_id,
            "version": self.version.to_string(),
            "installer_bytes": self.installer_bytes,
            "installer_sha256": self.installer_sha256,
        })
    }
}

fn not_installed(reason: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Refused, format!("Not installed: {reason}"))
}

/// The most a package may be: the largest installer with its header, manifest and signature.
fn largest_package() -> u64 {
    delego_package::MAX_INSTALLER_BYTES
        + 12
        + u64::from(delego_package::MAX_MANIFEST_BYTES)
        + delego_package::SIGNATURE_BYTES as u64
}

/// Failpoints of the update path (recovery and update tests only).
pub mod failpoints {
    /// After the chosen file is copied in, before the other files are cleared and the copy is
    /// checked: a test holds a check here.
    pub const CHECKING: &str = "update.checking";
}

/// `update.check`: copies the file at `from` into the updates folder, checks the copy, takes its
/// installer out and removes the copy. Anything else in the folder (an earlier check's
/// installer) is removed. A refused package leaves nothing behind.
pub fn check(
    data: &Path,
    from: &Path,
    trusted: &PublicKey,
    running: &Version,
) -> Result<Checked, Refusal> {
    let folder = folder(data);
    std::fs::create_dir_all(&folder).map_err(|error| {
        (
            ErrorCode::Internal,
            format!("the folder for updates cannot be made: {error}"),
        )
    })?;
    let update_id = uuid::Uuid::now_v7().simple().to_string();
    let copy = folder.join(format!("{update_id}.delego-package"));
    if let Err(reason) = copy_in(from, &copy) {
        let _ = std::fs::remove_file(&copy);
        return Err(not_installed(reason));
    }
    failpoint::hit(failpoints::CHECKING);
    clear(&folder, Some(&copy));
    let accepted = match delego_package::check_package(&copy, trusted, running) {
        Ok(accepted) => accepted,
        Err(refusal) => {
            let _ = std::fs::remove_file(&copy);
            return Err(not_installed(refusal));
        }
    };
    // The version is MAJOR.MINOR.PATCH in digits, so the name is a plain file name.
    let installer = format!("Delego_{}_setup.exe", accepted.version());
    let extracted = delego_package::extract_installer(&copy, &accepted, &folder.join(&installer));
    let _ = std::fs::remove_file(&copy);
    extracted.map_err(not_installed)?;
    Ok(Checked {
        update_id,
        version: accepted.version(),
        running: *running,
        installer,
        installer_bytes: accepted.installer_bytes(),
        installer_sha256: delego_package::to_hex(accepted.installer_sha256()),
    })
}

/// Copies the file the person chose to `to`, a new file, refusing anything larger than a
/// package can be.
fn copy_in(from: &Path, to: &Path) -> Result<(), String> {
    let source = std::fs::File::open(from)
        .map_err(|error| format!("the file could not be read: {error}."))?;
    if !source
        .metadata()
        .map(|meta| meta.is_file())
        .unwrap_or(false)
    {
        return Err("this is not a file.".to_string());
    }
    let mut copy = std::fs::File::create_new(to)
        .map_err(|error| format!("the file could not be copied: {error}."))?;
    let limit = largest_package();
    let copied = std::io::copy(&mut source.take(limit + 1), &mut copy)
        .map_err(|error| format!("the file could not be copied: {error}."))?;
    if copied > limit {
        return Err("the file is larger than any Delego package.".to_string());
    }
    copy.sync_all()
        .map_err(|error| format!("the file could not be copied: {error}."))?;
    Ok(())
}

/// Removes every file of the updates folder but `keep`. A file still in use (an installer that
/// is finishing) stays until a later start.
fn clear(folder: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if Some(path.as_path()) == keep {
            continue;
        }
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(path = %path.display(), %error, "an update file was not removed");
        }
    }
}

/// Whether `update.install` may install, as [`crate::approvals::may_change`] decides a change:
/// a confirmation, when one is sent, must be of this very update, whoever sends it; from the
/// desktop the install completes only with the native confirmation (ADR-012); `ctl` installs
/// only in development builds (`dev_approvals`).
pub fn may_install(
    client: Client,
    confirmed: Option<&Value>,
    subject: &Value,
    dev_approvals: bool,
) -> Result<(), Refusal> {
    if let Some(confirmed) = confirmed
        && confirmed != subject
    {
        return Err((
            ErrorCode::Refused,
            "the confirmation was for another update".to_string(),
        ));
    }
    match client {
        Client::Desktop if confirmed.is_some() => Ok(()),
        Client::Desktop => Err((
            ErrorCode::ConfirmationRequired,
            "an update is installed only after the native confirmation (ADR-012)".to_string(),
        )),
        Client::Engine if dev_approvals => Ok(()),
        Client::Engine => Err((
            ErrorCode::Refused,
            "install an update in the desktop, in its native confirmation (ADR-012); ctl installs \
             one only in development builds"
                .to_string(),
        )),
    }
}

/// The size and SHA-256 (lowercase hex) of the file at `path`.
fn hash_file(path: &Path) -> std::io::Result<(u64, String)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((size, delego_package::to_hex(&hasher.finalize())))
}

fn record(
    database: &Database,
    workspace: WorkspaceId,
    kind: &str,
    payload: &Value,
    now: Timestamp,
) -> Result<(), String> {
    ledger::record_workspace_event(
        database,
        workspace,
        kind,
        payload,
        EventId::new(&mut SystemIds),
        now,
    )
    .map_err(|error| error.to_string())
}

/// The install's start, once confirmed: the installer Core took out is hashed once more, then
/// the intent is recorded (`workspace.update_started`). Core then stops its worker and makes the
/// backup ([`back_up`]).
pub fn begin(
    database: &Database,
    workspace: WorkspaceId,
    data: &Path,
    checked: &Checked,
    now: Timestamp,
) -> Result<(), Refusal> {
    match hash_file(&checked.path(data)) {
        Ok((bytes, sha256))
            if bytes == checked.installer_bytes && sha256 == checked.installer_sha256 => {}
        _ => {
            clear(&folder(data), None);
            return Err((
                ErrorCode::Conflict,
                "No update was installed: the installer Delego took out of the package changed \
                 since it was checked. Choose the file again."
                    .to_string(),
            ));
        }
    }
    record(
        database,
        workspace,
        "workspace.update_started",
        &json!({
            "update_id": checked.update_id,
            "from_version": checked.running.to_string(),
            "to_version": checked.version.to_string(),
            "installer_bytes": checked.installer_bytes,
            "installer_sha256": checked.installer_sha256,
        }),
        now,
    )
    .map_err(|error| (ErrorCode::Internal, error))
}

/// The backup before the update (`BEFORE_UPDATE`), made once Core's worker has stopped, so it
/// holds every effect recorded and no effect is made after it (independent review of T7.8);
/// then `workspace.update_ready`. Returns the backup's id. A backup that fails ends the update
/// there ([`not_started`]).
pub fn back_up(
    database: &Database,
    workspace: WorkspaceId,
    data: &Path,
    backups: &Backups,
    checked: &Checked,
    now: Timestamp,
) -> Result<String, Refusal> {
    let backup = match backups.make(BackupKind::BeforeUpdate, None) {
        Ok(backup) => backup,
        Err(reason) => {
            let reason = format!("the backup before it failed: {reason}");
            return Err(not_started(
                database, workspace, data, checked, &reason, now,
            ));
        }
    };
    record(
        database,
        workspace,
        "workspace.update_ready",
        &json!({"update_id": checked.update_id, "backup_id": backup.id}),
        now,
    )
    .map_err(|error| (ErrorCode::Internal, error))?;
    Ok(backup.id)
}

/// Ends an update that started but did not get as far as Core stopping for it:
/// `workspace.update_ended` (`NOT_STARTED`) with `reason`, and the updates folder emptied.
/// Returns what the shell is told. Core then goes on, its worker started again.
pub fn not_started(
    database: &Database,
    workspace: WorkspaceId,
    data: &Path,
    checked: &Checked,
    reason: &str,
    now: Timestamp,
) -> Refusal {
    let from = checked.running.to_string();
    let ended = record(
        database,
        workspace,
        "workspace.update_ended",
        &json!({
            "update_id": checked.update_id,
            "outcome": "NOT_STARTED",
            "from_version": from,
            "to_version": checked.version.to_string(),
            "running_version": from,
            "reason": reason,
        }),
        now,
    );
    if let Err(error) = ended {
        tracing::error!(%error, "the update's end was not recorded");
    }
    clear(&folder(data), None);
    (
        ErrorCode::Internal,
        format!("No update was installed: {reason}"),
    )
}

/// One update event of the workspace: its kind, payload and time.
struct UpdateEvent {
    kind: String,
    payload: Value,
    at_ms: i64,
}

/// The workspace's update events, and its restores (`workspace.restored`), oldest first.
fn update_events(database: &Database, workspace: WorkspaceId) -> Result<Vec<UpdateEvent>, String> {
    let reader = database.reader().map_err(|error| error.to_string())?;
    let mut statement = reader
        .prepare(
            "SELECT e.kind, CAST(p.body AS TEXT), e.created_at
             FROM events e JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1
               AND e.kind IN ('workspace.update_started', 'workspace.update_ready',
                              'workspace.update_ended', 'workspace.restored')
             ORDER BY e.seq",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([workspace.to_string()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut events = Vec::new();
    for row in rows {
        let (kind, body, at_ms) = row.map_err(|error| error.to_string())?;
        let payload = serde_json::from_str(&body).map_err(|error| error.to_string())?;
        events.push(UpdateEvent {
            kind,
            payload,
            at_ms,
        });
    }
    Ok(events)
}

/// The events of `kind` for the update `id`.
fn of_update<'a>(
    events: &'a [UpdateEvent],
    kind: &'a str,
    id: &'a Value,
) -> impl Iterator<Item = &'a UpdateEvent> + 'a {
    events
        .iter()
        .filter(move |event| event.kind == kind && &event.payload["update_id"] == id)
}

/// At each start, before any request: every update that started and has not ended is recorded
/// as ended, once, by what this start finds ([`running`] is the version it runs); then the
/// updates folder is emptied, as no check survives a restart.
pub fn settle(
    data: &Path,
    database: &Database,
    workspace: WorkspaceId,
    running: &Version,
    now: Timestamp,
) -> Result<(), String> {
    let events = update_events(database, workspace)?;
    for (at, started) in events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.kind == "workspace.update_started")
    {
        let id = &started.payload["update_id"];
        if of_update(&events, "workspace.update_ended", id)
            .next()
            .is_some()
        {
            continue;
        }
        let from = started.payload["from_version"].as_str().unwrap_or_default();
        let to = started.payload["to_version"].as_str().unwrap_or_default();
        let ready = of_update(&events, "workspace.update_ready", id).next();
        let backup_id = ready.map(|ready| ready.payload["backup_id"].clone());
        let installed = Version::parse(to).ok() == Some(*running);
        // Independent review of T7.8: the backup made during an update holds its start and not
        // its end. A workspace restored from such a backup (or from one the next version made
        // before migrating) records its restore after the start, and cannot know how the update
        // ended: it says so, never that the update was not installed when it was, or the
        // reverse.
        let restored = events[at + 1..]
            .iter()
            .any(|event| event.kind == "workspace.restored");
        let (outcome, reason) = match (ready, installed) {
            _ if restored => (
                "RESTORED",
                Some(format!(
                    "This workspace was restored from a backup made during the update to {to}, \
                     so how the update ended is not recorded in it. Delego {running} runs now."
                )),
            ),
            (None, _) => (
                "NOT_STARTED",
                Some(
                    "Delego stopped before the update was ready; nothing was installed".to_string(),
                ),
            ),
            (Some(_), true) => ("INSTALLED", None),
            (Some(_), false) => (
                "NOT_INSTALLED",
                Some(format!(
                    "Delego {running} started, not {to}: the installer did not start or did not \
                     finish. Nothing was lost; the backup made before the update is kept"
                )),
            ),
        };
        record(
            database,
            workspace,
            "workspace.update_ended",
            &json!({
                "update_id": id,
                "outcome": outcome,
                "from_version": from,
                "to_version": to,
                "running_version": running.to_string(),
                "backup_id": backup_id,
                "reason": reason,
            }),
            now,
        )?;
        tracing::info!(%outcome, %from, %to, "update ended");
    }
    clear(&folder(data), None);
    Ok(())
}

/// `update.get`: the version Core runs, the key it trusts, the package it checked and has not
/// installed, and how the last update ended.
pub fn state(
    database: &Database,
    workspace: WorkspaceId,
    running: &Version,
    checked: Option<&Checked>,
) -> Result<UpdateState, Refusal> {
    let events =
        update_events(database, workspace).map_err(|error| (ErrorCode::Internal, error))?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let last = events
        .iter()
        .rev()
        .find(|event| event.kind == "workspace.update_ended")
        .map(|ended| UpdateOutcome {
            update_id: text(&ended.payload["update_id"]),
            from_version: text(&ended.payload["from_version"]),
            to_version: text(&ended.payload["to_version"]),
            outcome: text(&ended.payload["outcome"]),
            at_ms: ended.at_ms,
            backup_id: ended.payload["backup_id"].as_str().map(str::to_string),
            reason: ended.payload["reason"].as_str().map(str::to_string),
        });
    Ok(UpdateState {
        running_version: running.to_string(),
        trusted_key: trusted_key_name().to_string(),
        checked: checked.map(Checked::view),
        last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject() -> Value {
        json!({"change": "update.install", "update_id": "u1", "version": "0.7.1",
               "installer_bytes": 4096, "installer_sha256": "ab"})
    }

    #[test]
    fn q08_an_update_installs_only_with_the_native_confirmation_of_that_very_update() {
        let other = json!({"change": "update.install", "update_id": "u2"});
        for dev in [false, true] {
            // From the desktop: only with a confirmation, and only of this update.
            let asked = may_install(Client::Desktop, None, &subject(), dev);
            assert_eq!(
                asked.map_err(|(code, _)| code),
                Err(ErrorCode::ConfirmationRequired)
            );
            assert!(may_install(Client::Desktop, Some(&subject()), &subject(), dev).is_ok());
            let wrong = may_install(Client::Desktop, Some(&other), &subject(), dev);
            assert_eq!(wrong.map_err(|(code, _)| code), Err(ErrorCode::Refused));
            // From ctl: a confirmation it sends must be of this update too.
            let wrong = may_install(Client::Engine, Some(&other), &subject(), dev);
            assert_eq!(wrong.map_err(|(code, _)| code), Err(ErrorCode::Refused));
        }
        // ctl installs only in development builds.
        assert!(may_install(Client::Engine, None, &subject(), true).is_ok());
        let release = may_install(Client::Engine, None, &subject(), false);
        assert_eq!(release.map_err(|(code, _)| code), Err(ErrorCode::Refused));
    }

    #[test]
    fn the_subject_is_the_protocols_change_subject() {
        let checked = Checked {
            update_id: "u1".to_string(),
            version: Version::parse("0.7.1").expect("version"),
            running: Version::parse("0.7.0").expect("version"),
            installer: "Delego_0.7.1_setup.exe".to_string(),
            installer_bytes: 4096,
            installer_sha256: "ab".repeat(32),
        };
        let install = delego_protocol::Message::UpdateInstall(delego_protocol::UpdateInstall {
            update_id: "u1".to_string(),
            version: "0.7.1".to_string(),
            installer_bytes: 4096,
            installer_sha256: "ab".repeat(32),
            confirmed: None,
        });
        assert_eq!(
            delego_protocol::change_subject(&install),
            Some(checked.subject())
        );
    }
}
