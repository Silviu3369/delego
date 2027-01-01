//! Core (architecture.md §5.2): the pipe server, requests, worker supervision and the scheduler.
//!
//! - The pipe is created with the security descriptor of security.md §6 and claims its name
//!   first; if someone else holds the name, Core refuses to start.
//! - Every client is checked (current user, an executable of this installation) before it may
//!   send anything; message size, request rate and the number of connections are limited.
//! - State-changing requests are idempotent by envelope id: `task.submit` uses it as the run id,
//!   and every answer is kept in `request_log`, so a repeated request gets the same answer.
//! - The worker runs in a job that kills it when Core goes, by any means; it is restarted with
//!   a growing delay when it stops.
//! - Providers are configuration Core writes (M2 T2.8). A task that names a provider and model
//!   is pinned to them when its run is created; `provider.test` makes one short call through
//!   the model gateway, holding no database transaction while it waits.

use crate::approvals::{Answer, Client, may_decide};
use crate::clock::SystemClock;
use crate::paths::{Paths, create_or_read_pipe_name};
use crate::providers::{check_credential_ref, check_provider_id, echo_request, gateway_for};
use crate::reading::NotBegun;
use crate::routines::InboxFiles;
use crate::verify::check_client;
use delego_client::wire::{WireError, read_envelope, reply, write_envelope};
use delego_domain::{
    Clock, EventId, Locality, RunId, SystemIds, TaskId, Timestamp, WaitingReason, WorkspaceId,
};
use delego_ledger::{self as ledger, LedgerError, NewProvider, NewRun, ProviderAuth, StreamId};
use delego_models::adapters::{FAMILIES, adapter_for};
use delego_models::assemble;
use delego_models::gateway::egress_rules_for;
use delego_models::qualification::{
    Capability, Plan, Progress, QualificationError, qualify, qualify_from, satisfies,
};
use delego_protocol::{
    ApprovalPending, ApprovalView, CredentialListing, CredentialView, Envelope, ErrorBody,
    ErrorCode, EventView, EventsVerified, HealthStatus, Message, ModelEnable, ModelEnabled,
    ModelQualified, ModelQualify, ModelView, ProviderAdd, ProviderAdded, ProviderGet,
    ProviderListing, ProviderModelList, ProviderModels, ProviderRemove, ProviderRemoved,
    ProviderResume, ProviderResumed, ProviderSetEnabled, ProviderTest, ProviderTested,
    ProviderUpdated, ProviderView, QualificationPause, RoutineEnable, RunAnswer, RunAnswered,
    RunCancelRequested, RunChecked, RunEvents, RunListing, RunState, RunSummary, TaskSubmitted,
    WatchedItem, WatchlistSet, WatchlistState, WorkerWake, decode_payload,
};
use delego_runtime::{Acceptance, ModelPin, RunConfig};
use delego_secrets::{CredentialStore, WindowsCredentials};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{Notify, Semaphore};
use uuid::Uuid;

const MAX_CONNECTIONS: usize = 32;
const MAX_REQUESTS_PER_SECOND: u32 = 200;
const WATCH_INTERVAL: Duration = Duration::from_millis(200);
/// How many finished runs `run.list` adds to the unfinished ones (T3.3).
const LISTED_FINISHED_RUNS: u32 = 20;

/// Why Core could not start.
#[derive(Debug)]
pub enum CoreError {
    /// Another process holds the pipe name: possibly a squatter (security.md §6).
    NameTaken {
        name: String,
        file: PathBuf,
    },
    /// The genuine Core of this installation already serves this data directory.
    AlreadyRunning,
    Other(String),
}

type Refusal = (ErrorCode, String);

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

/// How long a paused full qualification is kept to be continued: seven days from its start.
const KEPT_PROGRESS_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The person's answer to an agent's question: text a person wrote, as long as a goal can be.
const MAX_ANSWER_CHARS: usize = 8000;

/// The context windows a model may be configured with, in tokens (M5 T5.5).
const MIN_CONTEXT_WINDOW: u32 = 1_000;
const MAX_CONTEXT_WINDOW: u32 = 10_000_000;

fn ledger_refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::UnknownRun
        | LedgerError::UnknownApproval
        | LedgerError::UnknownOperation
        | LedgerError::UnknownProvider
        | LedgerError::UnknownAccount => (ErrorCode::NotFound, error.to_string()),
        LedgerError::InvalidOperation(_)
        | LedgerError::ApprovalUnusable(_)
        | LedgerError::GrantUnusable(_)
        | LedgerError::InvalidTransition(_)
        | LedgerError::ProviderExists
        | LedgerError::ProviderInUse(_)
        | LedgerError::AccountExists => (ErrorCode::Conflict, error.to_string()),
        other => (ErrorCode::Internal, other.to_string()),
    }
}

/// The account or tool server an approval's subject names by id (M7 T7.2), by the name the
/// person gave it, so the card and the native confirmation name it as the person does. Both keep
/// their row when removed, and Core never gives their ids to another, so the name read is the one
/// that exact id had; `removed` says whether it is still active, since only active names are
/// unique. The name is a label beside the record, not part of it: when the store cannot read it
/// (the tool servers' table, thirteenth independent review), the approval is listed without it,
/// and the card and the confirmation show the bound id, as before T7.2. The queue stays readable,
/// so the person can still deny or approve each action.
fn connection_name(
    reader: &delego_storage::rusqlite::Connection,
    subject: &serde_json::Value,
) -> Option<delego_protocol::ConnectionNameView> {
    let id = subject["connection"].as_str()?;
    if let Ok(Some(account)) = ledger::account(reader, id) {
        return Some(delego_protocol::ConnectionNameView {
            kind: "ACCOUNT".to_string(),
            name: account.name,
            removed: account.removed_at.is_some(),
        });
    }
    if let Ok(Some(server)) = ledger::tool_server(reader, id) {
        return Some(delego_protocol::ConnectionNameView {
            kind: "TOOL_SERVER".to_string(),
            name: server.name,
            removed: server.removed_at.is_some(),
        });
    }
    None
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

/// How long Core waits, once it answered `update.ready`, for the shell to close the connection.
const UPDATE_CLOSE_WAIT: Duration = Duration::from_secs(30);

fn stopping_for_an_update() -> Refusal {
    (
        ErrorCode::Conflict,
        "Delego is stopping to install an update".to_string(),
    )
}

fn invalid(reason: impl Into<String>) -> Refusal {
    (ErrorCode::InvalidBody, reason.into())
}

/// The longest part of a test answer shown back.
const MAX_TEST_ANSWER: usize = 200;

fn run_id(text: &str) -> Result<RunId, Refusal> {
    text.parse()
        .map_err(|_| (ErrorCode::NotFound, format!("no run `{text}`")))
}

struct CoreState {
    database: Arc<Database>,
    workspace: WorkspaceId,
    /// The data directory: the content store of documents (T2.16).
    data: PathBuf,
    wake: Arc<Notify>,
    clock: SystemClock,
    own_sid: String,
    own_exe: PathBuf,
    /// Read only by the gateway of `provider.test`, right before its request; an account's
    /// token is deleted through it when the account is removed (T4.2).
    credentials: Arc<dyn CredentialStore>,
    /// The descriptors of this build's tools, for briefs (T3.6b) and the catalogue (T3.7);
    /// Core calls no tool.
    tools: std::collections::BTreeMap<String, delego_tools::ToolDescriptor>,
    /// Which of them are built in; the others are development fakes.
    builtin_tools: std::collections::BTreeSet<String>,
    /// The routines' due firings decided again for an error that may pass (fifteenth
    /// independent review, 30 Nov 2026).
    deferred: std::sync::Mutex<crate::routines::Deferred>,
    /// Backups (M7 T7.3): one at a time, the daily one in the background.
    backups: Arc<crate::backup::Backups>,
    /// Retention (M7 T7.9): the daily sweep, in the background.
    retention: Arc<crate::retention::Retention>,
    /// The relationship view (M7 T7.13): the relations read from the events, in the background.
    relations: Arc<crate::relations::Relations>,
    /// The version this build runs (M7 T7.8; a development build may play a newer one,
    /// `crate::update::running_version`).
    running: delego_package::Version,
    /// The update package Core checked last and has not installed (M7 T7.8).
    checked_update: std::sync::Mutex<Option<crate::update::Checked>>,
    /// Held by a package's check and by an install up to Core's answer: one at a time, never
    /// waited for (independent review of T7.8). So a check cannot remove or replace the
    /// installer an install is about to start, and none begins once Core stops for an update.
    update_lock: tokio::sync::Mutex<()>,
    /// Set once an update is being installed: no second one, no scheduled work, no new check.
    stopping: std::sync::atomic::AtomicBool,
    /// Stops the worker before Core stops for an update (M7 T7.8).
    worker: Arc<WorkerControl>,
    /// Ends the accept loop: Core stops (M7 T7.8).
    stop: Arc<Notify>,
    /// The logs folder (M7 T7.11: diagnostics count its warnings and errors).
    logs: PathBuf,
    /// When this Core started (M7 T7.11).
    started_at_ms: i64,
    /// The stored files reconciliation found missing or changed when this Core started.
    content_store: delego_protocol::ContentStoreState,
    /// The last "Check the database" since this Core started.
    last_check: std::sync::Mutex<Option<delego_protocol::DatabaseChecked>>,
    /// Sources that sync (M9 T9.7): what a sync needs, shared with its thread.
    syncing: crate::sources::Syncing,
}

/// The worker connected to Core (M7 T7.11).
#[derive(Clone)]
struct WorkerSeen {
    connection: u64,
    since_ms: i64,
    version: String,
}

/// Failpoints of Core's start and of its requests (tests, development builds only).
pub mod failpoints {
    /// Core holds its pipe and has not opened its database yet.
    pub const PIPE_HELD: &str = "core.pipe_held";
    /// A document the person gave is about to be read.
    pub const TAKING_A_DOCUMENT: &str = "document.taking";
}

pub async fn run(paths: Paths) -> Result<(), CoreError> {
    let other =
        |what: &str, error: &dyn std::fmt::Display| CoreError::Other(format!("{what}: {error}"));
    let clock = SystemClock;
    std::fs::create_dir_all(&paths.data).map_err(|e| other("data directory", &e))?;
    // The pipe first (T3.1): only the Core that holds it may touch the database and the content
    // store. A second Core on the same data directory (the desktop starts Core when it finds
    // none) stops here; otherwise its start-up reconcile would remove the running Core's writes
    // in progress.
    let own_sid = delego_win::current_user_sid().map_err(|e| other("user", &e))?;
    let own_exe = std::env::current_exe().map_err(|e| other("executable", &e))?;
    let name = create_or_read_pipe_name(&paths, &own_sid).map_err(|e| other("pipe name", &e))?;
    let first = match delego_win::create_pipe_server(&name, true) {
        Ok(server) => server,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            // Who holds it: the genuine Core of this installation, or something else. The check
            // sends nothing.
            return Err(match delego_client::connect(&paths.data, &own_exe).await {
                Ok(_) => CoreError::AlreadyRunning,
                Err(_) => CoreError::NameTaken {
                    name,
                    file: paths.pipe_name_file(),
                },
            });
        }
        Err(error) => return Err(other("pipe", &error)),
    };
    // A link may connect from here on, before the database is opened (development builds:
    // `ci/check-all.sh` saw it once, M7 T7.14).
    delego_observability::failpoint::hit(failpoints::PIPE_HELD);
    // Where the user adds external files for `inbox.read`.
    std::fs::create_dir_all(paths.inbox()).map_err(|e| other("inbox", &e))?;
    // M7 T7.4: whether the database was there before this start; a restore leaves one.
    let existed = paths.database().exists();
    // M7 T7.5: a database an older build left is backed up before it is migrated; if the backup
    // fails, nothing is migrated and Core does not start.
    let migrating = crate::migration::prepare(
        &paths.data,
        &paths.database(),
        crate::clock::backup_now(&paths.data),
    )
    .map_err(|e| other("migration", &e))?;
    let database = Arc::new(
        crate::migration::open(&paths.database(), &clock, migrating.as_ref())
            .map_err(|e| other("database", &e))?,
    );
    let workspace = default_workspace(&database, &clock).map_err(|e| other("workspace", &e))?;
    let running = crate::update::running_version(&paths.data).map_err(|e| other("version", &e))?;
    // A restored folder is handed over once, before anything else reads or writes it.
    crate::restore::hand_over(&paths.data, existed, &database, workspace, clock.now())
        .map_err(|e| other("restore", &e))?;
    // The backup made before this start's migration, or an earlier start's, is recorded once.
    crate::migration::record(&paths.data, &database, workspace, clock.now())
        .map_err(|e| other("migration", &e))?;
    // M7 T7.8: an update this data folder's Core stopped for is recorded as ended, once, by the
    // version this start runs; the copies it made are removed. Should that fail, Core still
    // starts, and the next start tries again.
    if let Err(error) =
        crate::update::settle(&paths.data, &database, workspace, &running, clock.now())
    {
        tracing::error!(%error, "the last update's end was not recorded");
    }
    // Before the worker starts and anything writes: unfinished writes are removed, and bytes
    // that no longer match their rows are reported (architecture.md §11.3).
    let store = delego_artifacts::store::ContentStore::new(&paths.data);
    let found = delego_artifacts::store::reconcile(&store, &database)
        .map_err(|e| other("content store", &e))?;
    if found.staging_removed + found.orphans_removed > 0 {
        tracing::info!(
            staging = found.staging_removed,
            orphans = found.orphans_removed,
            "unfinished content writes removed"
        );
    }
    for damaged in &found.damaged {
        tracing::error!(%damaged, "stored bytes missing or changed");
    }
    // M9 T9.7 (ADR-036, 2): a sync this data folder's Core left running is closed as
    // interrupted before any sync can begin; what it wrote is whole and stays.
    crate::sources::close_interrupted(&database);
    // M10 T10.5 (ADR-037, 3): a container whose reader's Delego was ended with the computer, or
    // before it could delete it. It holds nothing, so Core starts whether or not it can be deleted,
    // and does not wait for Windows to do it.
    std::thread::spawn(|| match delego_win::reader::remove_left_containers() {
        Ok(0) => {}
        Ok(count) => tracing::info!(count, "containers of readers that ended are deleted"),
        Err(error) => tracing::warn!(%error, "a reader's container was not deleted"),
    });
    let content_store = delego_protocol::ContentStoreState {
        checked_at_ms: clock.now().unix_millis(),
        damaged: crate::diagnostics::damaged_files(&found),
    };
    // The skills shipped with Delego, before any task can name one (T2.16).
    crate::first_party::install(&database, workspace, clock.now());
    // The agents shipped with Delego, which follow those skills (M5 T5.3).
    crate::agents::install(&database, workspace, clock.now());
    let tool_clock: Arc<dyn delego_domain::Clock> = Arc::new(SystemClock);
    let reads = crate::reading::Reader::contained(&paths.data, crate::reading::AT_ONCE_IN_CORE);
    let tools = crate::tools::descriptors(&paths, &database, &tool_clock, &reads);
    let builtin_tools = crate::tools::builtin_ids(&paths, &database, &tool_clock, &reads);
    tracing::info!(pipe = %name, "listening");

    let backups = Arc::new(crate::backup::Backups::new(
        database.clone(),
        paths.data.clone(),
    ));
    let retention = Arc::new(crate::retention::Retention::new(
        database.clone(),
        workspace,
        paths.data.clone(),
        paths.logs.clone(),
    ));
    let relations = Arc::new(crate::relations::Relations::new(
        database.clone(),
        paths.data.clone(),
    ));
    let credentials: Arc<dyn CredentialStore> = Arc::new(WindowsCredentials);
    let syncing = crate::sources::Syncing {
        database: database.clone(),
        workspace,
        data: paths.data.clone(),
        credentials: credentials.clone(),
        reads,
        in_hand: Arc::new(crate::reading::InHand::default()),
    };
    let state = Arc::new(CoreState {
        database,
        workspace,
        data: paths.data.clone(),
        wake: Arc::new(Notify::new()),
        clock,
        own_sid,
        own_exe,
        credentials,
        tools,
        builtin_tools,
        deferred: std::sync::Mutex::new(crate::routines::Deferred::default()),
        backups,
        retention,
        relations,
        running,
        checked_update: std::sync::Mutex::new(None),
        update_lock: tokio::sync::Mutex::new(()),
        stopping: std::sync::atomic::AtomicBool::new(false),
        worker: Arc::new(WorkerControl::new()),
        stop: Arc::new(Notify::new()),
        logs: paths.logs.clone(),
        started_at_ms: clock.now().unix_millis(),
        content_store,
        last_check: std::sync::Mutex::new(None),
        syncing,
    });
    let supervised = paths.clone();
    let control = state.worker.clone();
    std::thread::spawn(move || {
        supervise_worker(&supervised, &control);
        control.mark_stopped();
    });
    tokio::spawn(schedule(state.clone()));

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut server = first;
    loop {
        tokio::select! {
            accepted = server.connect() => accepted.map_err(|e| other("accept", &e))?,
            () = state.stop.notified() => {
                // M7 T7.8: the worker has stopped and the shell has the update's answer.
                tracing::info!("stopping to install an update");
                return Ok(());
            }
        }
        let connected = server;
        server = delego_win::create_pipe_server(&name, false).map_err(|e| other("pipe", &e))?;
        match connections.clone().try_acquire_owned() {
            Ok(permit) => {
                let state = state.clone();
                tokio::spawn(async move {
                    serve(&state, connected).await;
                    drop(permit);
                });
            }
            Err(_) => tracing::warn!("too many connections; one refused"),
        }
    }
}

/// The workspace tasks go to until workspaces are managed (M3): the oldest, created on the
/// first start.
fn default_workspace(database: &Database, clock: &SystemClock) -> Result<WorkspaceId, String> {
    let reader = database.reader().map_err(|e| e.to_string())?;
    if let Some(id) = ledger::first_workspace(&reader).map_err(|e| e.to_string())? {
        return id.parse().map_err(|_| "stored workspace id".to_string());
    }
    let id = WorkspaceId::new(&mut SystemIds);
    ledger::create_workspace(database, id, "Default", event(), clock.now())
        .map_err(|e| e.to_string())?;
    Ok(id)
}

/// How often the worker's supervisor looks whether the worker stopped or should stop.
const WORKER_LOOK: Duration = Duration::from_millis(50);
/// How long an update waits for the worker to stop.
const WORKER_STOP_WAIT: Duration = Duration::from_secs(30);

/// Stops the worker for an update (M7 T7.8). Once asked, the supervisor stops the worker (a
/// stop recovery already handles: a run in flight is taken up again after the next start, an
/// effect cut off is reconciled, never made again), waits for it, and starts none again until
/// [`WorkerControl::resume`]: an update that does not go on (its backup failed) lets the worker
/// run again, and recovery takes up what it was doing (independent review of T7.8).
struct WorkerControl {
    asked: std::sync::atomic::AtomicBool,
    stopped: std::sync::Mutex<bool>,
    changed: std::sync::Condvar,
    /// How many times the supervisor started the worker (M7 T7.11).
    starts: std::sync::atomic::AtomicU64,
    /// The worker connected now, if any (M7 T7.11): set by its connection, cleared by that
    /// connection when it fails and by the supervisor as soon as the worker's process ends, so
    /// diagnostics never call a worker that is gone connected.
    seen: std::sync::Mutex<Option<WorkerSeen>>,
}

impl WorkerControl {
    fn new() -> WorkerControl {
        WorkerControl {
            asked: std::sync::atomic::AtomicBool::new(false),
            stopped: std::sync::Mutex::new(false),
            changed: std::sync::Condvar::new(),
            starts: std::sync::atomic::AtomicU64::new(0),
            seen: std::sync::Mutex::new(None),
        }
    }

    fn asked(&self) -> bool {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The worker connected now, if any (M7 T7.11).
    fn seen(&self) -> Option<WorkerSeen> {
        self.seen.lock().ok().and_then(|seen| seen.clone())
    }

    /// Said by the worker's connection when it opens.
    fn connected(&self, seen: WorkerSeen) {
        if let Ok(mut now) = self.seen.lock() {
            *now = Some(seen);
        }
    }

    /// Said when the connection `connection` failed, or with `None` by the supervisor when the
    /// worker's process ended: a later worker's connection stays.
    fn disconnected(&self, connection: Option<u64>) {
        if let Ok(mut now) = self.seen.lock()
            && connection.is_none_or(|connection| {
                now.as_ref()
                    .is_some_and(|seen| seen.connection == connection)
            })
        {
            *now = None;
        }
    }

    /// Said by the supervisor once it runs no worker and will start none.
    fn mark_stopped(&self) {
        if let Ok(mut stopped) = self.stopped.lock() {
            *stopped = true;
            self.changed.notify_all();
        }
    }

    /// Said by the supervisor once it stopped the worker because it was asked to: it waits until
    /// [`WorkerControl::resume`], then answers `true` and starts the worker again; `false` when
    /// the control can no longer be read, and it starts none.
    fn stopped_until_resumed(&self) -> bool {
        let Ok(mut stopped) = self.stopped.lock() else {
            return false;
        };
        *stopped = true;
        self.changed.notify_all();
        while self.asked() {
            stopped = match self.changed.wait(stopped) {
                Ok(stopped) => stopped,
                Err(_) => return false,
            };
        }
        *stopped = false;
        true
    }

    /// Lets the supervisor start the worker again, after an update that did not go on. Done
    /// under the lock the supervisor waits under, so its wait cannot miss it.
    fn resume(&self) {
        if let Ok(_stopped) = self.stopped.lock() {
            self.asked.store(false, std::sync::atomic::Ordering::SeqCst);
            self.changed.notify_all();
        }
    }

    /// Asks the supervisor to stop the worker and waits at most `within` until it has: whether
    /// it has.
    fn stop_and_wait(&self, within: Duration) -> bool {
        self.asked.store(true, std::sync::atomic::Ordering::SeqCst);
        let Ok(stopped) = self.stopped.lock() else {
            return false;
        };
        self.changed
            .wait_timeout_while(stopped, within, |stopped| !*stopped)
            .map(|(stopped, _)| *stopped)
            .unwrap_or(false)
    }

    /// Sleeps `delay`, or less once the supervisor is asked to stop.
    fn pause(&self, delay: Duration) {
        let until = Instant::now() + delay;
        while !self.asked() && Instant::now() < until {
            std::thread::sleep(WORKER_LOOK.min(until - Instant::now()));
        }
    }
}

/// Waits until the worker stops by itself, or stops it once `control` is asked to (M7 T7.8).
fn wait_or_stop(child: &mut std::process::Child, control: &WorkerControl) {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                tracing::warn!(?status, "worker stopped");
                return;
            }
            Ok(None) if control.asked() => {
                let _ = child.kill();
                let status = child.wait();
                tracing::info!(?status, "worker stopped for an update");
                return;
            }
            Ok(None) => std::thread::sleep(WORKER_LOOK),
            Err(error) => {
                tracing::warn!(%error, "the worker's state cannot be read; stopping it");
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

/// Starts the worker in a kill-on-close job, and again when it stops ([`run_workers`]); once
/// `control` is asked to stop it, starts none until it is resumed (M7 T7.8).
fn supervise_worker(paths: &Paths, control: &WorkerControl) {
    let job = match delego_win::KillOnCloseJob::new(false) {
        Ok(job) => job,
        Err(error) => {
            tracing::error!(%error, "cannot create the worker's job; no worker");
            return;
        }
    };
    let Ok(exe) = std::env::current_exe() else {
        tracing::error!("cannot find this executable; no worker");
        return;
    };
    loop {
        run_workers(&job, &exe, paths, control);
        if !control.stopped_until_resumed() {
            return;
        }
        tracing::info!("the update did not go on; the worker starts again");
    }
}

/// Runs the worker, and again when it stops, waiting 1 s, 2 s, … up to 30 s between starts
/// (back to 1 s after a minute of running); until `control` is asked to stop it.
fn run_workers(
    job: &delego_win::KillOnCloseJob,
    exe: &Path,
    paths: &Paths,
    control: &WorkerControl,
) {
    let mut delay = Duration::from_secs(1);
    while !control.asked() {
        let started = Instant::now();
        let spawned = Command::new(exe)
            .arg("--role")
            .arg("worker")
            .arg("--data-dir")
            .arg(&paths.data)
            .arg("--log-dir")
            .arg(&paths.logs)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => match job.assign(&child) {
                Ok(()) => {
                    tracing::info!(pid = child.id(), "worker started");
                    control
                        .starts
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    wait_or_stop(&mut child, control);
                    // M7 T7.11: its connection is gone with it, before any next worker starts.
                    control.disconnected(None);
                }
                Err(error) => {
                    tracing::error!(%error, "cannot put the worker in its job; stopping it");
                    let _ = child.kill();
                    let _ = child.wait();
                }
            },
            Err(error) => tracing::error!(%error, "cannot start the worker"),
        }
        if started.elapsed() > Duration::from_secs(60) {
            delay = Duration::from_secs(1);
        }
        control.pause(delay);
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}

/// Every second: requeues runs whose retry delay passed, runs whose approval was decided but not
/// requeued (Core stopped in between), and runs whose approval expired undecided; and starts the
/// daily backup (M7 T7.3) and the daily retention sweep (M7 T7.9) when they are due.
async fn schedule(state: Arc<CoreState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        // M7 T7.8: Core is stopping for an update; what is due is done after the next start.
        if state.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            continue;
        }
        match state.due_runs() {
            Ok(due) => {
                for run in due {
                    match ledger::requeue(&state.database, run, event(), state.clock.now()) {
                        Ok(()) => state.wake.notify_one(),
                        Err(error) => tracing::warn!(%run, %error, "requeue failed"),
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "scheduler"),
        }
        // M5 T5.9: the routines, by the routine clock.
        let clock_now = state.routine_now();
        if state.look_at_routines(None, clock_now) {
            // A routine that is due reads the inbox: everyone is answered while Core does. What
            // was due in time then is decided so, however long the reading took.
            let inbox = state.read_inbox().await;
            if state.stopping.load(std::sync::atomic::Ordering::SeqCst) {
                continue;
            }
            // The computer may have slept meanwhile: then the next look decides what is late.
            if state.routine_now() - clock_now <= crate::schedule::GRACE_MS {
                state.look_at_routines(Some(&inbox), clock_now);
            }
        }
        // M6 T6.1: the plans' steps.
        match state.tick_plans() {
            Ok(true) => state.wake.notify_one(),
            Ok(false) => {}
            Err(error) => tracing::warn!(%error, "plans"),
        }
        // M7 T7.3: the daily backup, made beside the work, never in this loop.
        state.backups.tick();
        // M7 T7.9: the daily retention sweep, beside the work too; it waits for a backup's copy.
        state.retention.tick();
        // M7 T7.13: the relations, read from what was recorded since, beside the work too.
        state.relations.tick();
    }
}

/// Each tool of a new run as it is now (fifth independent review, 28 Nov 2026): its version (an
/// MCP tool's reviewed digest), class and egress. The dispatcher refuses a call to a tool that is
/// no longer this one, so a run started again (a rework, a retry) or a long run never uses a tool
/// other than the one its task was created with. Whatever a client sent is replaced. A tool not
/// in this build gets no pin: the dispatcher refuses it as unknown, and, should it appear later,
/// as one the run was not created with.
fn pin_tools(
    descriptors: &std::collections::BTreeMap<String, delego_tools::ToolDescriptor>,
    config: &mut RunConfig,
) -> Result<(), Refusal> {
    let mut pins = Vec::new();
    for tool in &config.tools {
        let Some(descriptor) = descriptors.get(tool) else {
            continue;
        };
        pins.push(delego_runtime::ToolPin {
            tool_id: tool.clone(),
            version: descriptor.version.clone(),
            class: format!("{:?}", descriptor.class),
            egress: descriptor.egress,
        });
    }
    config.tool_pins = Some(pins);
    Ok(())
}

/// A routine's firing resolves its task as `task.submit` from the desktop would (M5 T5.9): the
/// agent and its skill give the tools, system texts and highest class.
impl crate::routines::TaskMaker for CoreState {
    fn make(
        &self,
        goal: &str,
        config: &Value,
        acceptance: &Value,
    ) -> Result<crate::routines::Made, Refusal> {
        let (config, acceptance) = self.resolve(goal, config, acceptance, Client::Desktop)?;
        // From the pins `resolve` just wrote, so what is compared is what the run pins (one
        // read of the tools; sixth independent review, 29 Nov 2026).
        let mut tools = Vec::new();
        for pin in config.tool_pins.iter().flatten() {
            let binding = config.connections.get(&pin.tool_id);
            tools.push(ledger::StepTool {
                tool_id: pin.tool_id.clone(),
                version: pin.version.clone(),
                class: pin.class.clone(),
                egress: pin.egress,
                connection: binding.map(|binding| binding.connection_id.clone()),
                destination: binding.and_then(|binding| binding.destination.clone()),
            });
        }
        tools.sort();
        Ok(crate::routines::Made {
            agent_version: config.agent.as_ref().map(|agent| agent.version),
            tools,
            max_class: config.max_class.clone(),
            pinned_config: serde_json::to_value(&config).map_err(internal)?,
            acceptance: serde_json::to_value(&acceptance).map_err(internal)?,
        })
    }
}

/// What a run pinned, as a screen shows it (T3.6): the skill by id, version and digest (never
/// its procedure text), the model by provider, id and protocol, the classes, tools and budgets;
/// since M4 T4.4 each tool's account (its id, its token's name, never the token, and its
/// destination) and the handed-over artifact version.
fn pinned_view(config: &Value) -> Value {
    let object = |name: &str| config.get(name).filter(|value| value.is_object());
    serde_json::json!({
        "skill": object("skill").map(|skill| serde_json::json!({
            "id": skill["id"], "version": skill["version"], "digest": skill["digest"]
        })),
        "model": object("model").map(|model| serde_json::json!({
            "provider": model["provider"], "model": model["model"], "protocol": model["protocol"]
        })),
        "data_class": config["data_class"],
        "max_class": config["max_class"],
        "tools": config["tools"],
        "budgets": config["budgets"],
        "ask_user": config["ask_user"].as_bool().unwrap_or(false),
        "connections": config["connections"].as_object().map(|bindings| {
            bindings
                .iter()
                .map(|(tool, binding)| {
                    (
                        tool.clone(),
                        serde_json::json!({
                            "account": binding["connection_id"],
                            "credential": binding["credential"],
                            "destination": binding["destination"],
                        }),
                    )
                })
                .collect::<serde_json::Map<String, Value>>()
        }),
        "handover": object("handover").cloned(),
        // M6 T6.7: who wrote a plan step's task, when an agent proposed its version.
        "plan_goal_by": config["plan"]["goal_by"],
        "agent": object("agent").map(|agent| serde_json::json!({
            "id": agent["id"], "version": agent["version"], "name": agent["name"]
        })),
    })
}

/// Whether a run's event stream is complete, so a watch can end (architecture.md §10.4, T3.3):
/// the run has finished and no worker still holds it. The worker records the end of a run and
/// then, in its own transaction, releases the lease (`run.lease_released`); a watch that ended
/// at the terminal state alone could miss that last event. A lease that has expired counts as
/// released: its worker stopped and no worker claims a finished run again.
fn stream_complete(terminal: bool, lease_expires_at: Option<Timestamp>, now: Timestamp) -> bool {
    match lease_expires_at {
        _ if !terminal => false,
        None => true,
        Some(expires_at) => expires_at <= now,
    }
}

async fn serve(state: &CoreState, mut pipe: NamedPipeServer) {
    let verdict = delego_win::pipe_client_process_id(&pipe)
        .map_err(|e| e.to_string())
        .and_then(|pid| {
            check_client(
                &state.own_sid,
                &state.own_exe,
                delego_win::process_user_sid(pid),
                delego_win::process_image_path(pid),
            )
        });
    let client = match verdict {
        Ok(client) => client,
        Err(reason) => {
            tracing::warn!(%reason, "client rejected");
            return;
        }
    };
    let mut window = (Instant::now(), 0u32);
    loop {
        let envelope = match read_envelope(&mut pipe).await {
            Ok(Some(envelope)) => envelope,
            Ok(None) => return,
            Err(WireError::Protocol(error)) => {
                if let Some(body) = error.to_error_body() {
                    let answer = Envelope {
                        id: Uuid::now_v7(),
                        corr: Uuid::nil(),
                        message: Message::Error(body),
                    };
                    let _ = write_envelope(&mut pipe, &answer).await;
                }
                return;
            }
            Err(WireError::Io(_)) => return,
        };
        if window.0.elapsed() > Duration::from_secs(1) {
            window = (Instant::now(), 0);
        }
        window.1 += 1;
        if window.1 > MAX_REQUESTS_PER_SECOND {
            let refused = Message::Error(ErrorBody {
                code: ErrorCode::Refused,
                message: "too many requests".to_string(),
            });
            let _ = write_envelope(&mut pipe, &reply(&envelope, refused)).await;
            return;
        }
        let served = match &envelope.message {
            Message::WorkerHello(hello) => {
                state.worker_session(&mut pipe, &hello.version).await;
                return;
            }
            Message::RunWatch(watch) => {
                state
                    .watch(&mut pipe, &envelope, &watch.run_id, watch.after_gseq)
                    .await
            }
            Message::ProviderTest(test) => {
                let answer = reply(&envelope, state.test_provider(test).await);
                write_envelope(&mut pipe, &answer).await
            }
            Message::ProviderModels(ask) => {
                let answer = reply(&envelope, state.list_models(ask).await);
                write_envelope(&mut pipe, &answer).await
            }
            Message::ModelQualify(ask) => {
                let answer = reply(&envelope, state.qualify_model(ask).await);
                write_envelope(&mut pipe, &answer).await
            }
            Message::ToolServerAdd(_) | Message::ToolServerRefresh(_) => {
                let answer = state.tool_server_discovery(&envelope, client).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.3: copying and reading every file of a backup takes its time.
            Message::BackupMake(_) | Message::BackupVerify(_) => {
                let answer = state.backup_request(&envelope).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M10 T10.7: a PDF, Word or Excel file waits for its turn and is read.
            Message::DocumentAdd(_) | Message::DocumentReadAgain(_) | Message::InboxAdd(_) => {
                let answer = state.document_request(&envelope).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.10: a bundle copies the run's payloads and artifacts.
            Message::RunExport(_) => {
                let answer = state.export_request(&envelope).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.13: the relations are brought up to date first, which may read many events.
            Message::RelationsNeighbourhood(_) => {
                let answer = state.relations_request(&envelope).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.11: reading the logs and checking the whole database take their time.
            Message::DiagnosticsGet(_) | Message::DatabaseCheck(_) => {
                let answer = state.diagnostics_request(&envelope).await;
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.8: copying and checking a package takes its time.
            Message::UpdateCheck(check) => {
                let answer = reply(&envelope, state.check_update(check).await);
                write_envelope(&mut pipe, &answer).await
            }
            // M7 T7.8: once Core answers that it is ready, it stops after the shell has read the
            // answer and closed this connection.
            Message::UpdateInstall(install) => {
                let message = state.install_update(install, client).await;
                let ready = matches!(message, Message::UpdateReady(_));
                let served = write_envelope(&mut pipe, &reply(&envelope, message)).await;
                if ready {
                    let closed =
                        async { while let Ok(Some(_)) = read_envelope(&mut pipe).await {} };
                    if tokio::time::timeout(UPDATE_CLOSE_WAIT, closed)
                        .await
                        .is_err()
                    {
                        tracing::warn!("the shell kept the update's connection open; stopping");
                    }
                    state.stop.notify_one();
                    return;
                }
                served
            }
            _ => {
                let inbox = match &envelope.message {
                    Message::RoutineEnable(enable) if state.reads_inbox(enable) => {
                        Some(state.read_inbox().await)
                    }
                    _ => None,
                };
                let answer = state.handle(&envelope, client, inbox.as_ref());
                write_envelope(&mut pipe, &answer).await
            }
        };
        if served.is_err() {
            return;
        }
    }
}

impl CoreState {
    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// The time routines fire by (M5 T5.9): the system clock, or the test clock of a
    /// development build.
    fn routine_now(&self) -> i64 {
        crate::clock::routine_now(&self.data)
    }

    /// One look of the executor at the plan runs (M6 T6.1), after Core checked the changes
    /// coordinators proposed (M6 T6.7).
    fn tick_plans(&self) -> Result<bool, String> {
        let tools = self.tools_now().map_err(|(_, reason)| reason)?;
        if let Err(error) = crate::planning::settle_proposals(
            &self.database,
            self.workspace,
            &tools,
            self,
            self.now(),
        ) {
            tracing::warn!(%error, "a proposed change to a plan was not settled");
        }
        crate::plans::tick(&self.database, self.workspace, self, &self.data, self.now())
    }

    /// One look of the scheduler at the enabled routines (M5 T5.9).
    /// Looks at the routines by the routine clock `clock_now`, and wakes the worker for a run it
    /// created. Whether a firing waits for the inbox to be read.
    fn look_at_routines(&self, inbox: Option<&InboxFiles>, clock_now: i64) -> bool {
        match self.tick_routines(inbox, clock_now) {
            Ok(looked) => {
                if looked.created {
                    self.wake.notify_one();
                }
                looked.inbox_first
            }
            Err(error) => {
                tracing::warn!(%error, "routines");
                false
            }
        }
    }

    /// Reads the inbox's files on a thread of its own. An update waits for it no more than for a
    /// document (`crate::reading::InHand`).
    async fn read_inbox(&self) -> InboxFiles {
        let taking = self
            .syncing
            .in_hand
            .begin(Uuid::now_v7())
            .map_err(|_| stopping_for_an_update().1)?;
        let inbox = self.data.join("inbox");
        tokio::task::spawn_blocking(move || {
            let _taking = taking;
            crate::routines::inbox_files(&inbox)
        })
        .await
        .unwrap_or_else(|error| Err(format!("the inbox: {error}")))
    }

    fn tick_routines(
        &self,
        inbox: Option<&InboxFiles>,
        clock_now: i64,
    ) -> Result<crate::routines::Looked, String> {
        // The tool servers' tools are read once for the look; a routine that uses none of them
        // is looked at with this build's own when they cannot be read (fifteenth independent
        // review, 30 Nov 2026).
        let tools = self.tools_now();
        let builtins = self.builtins();
        let mut deferred = self
            .deferred
            .lock()
            .map_err(|_| "the routines' deferred firings".to_string())?;
        crate::routines::tick(
            &self.database,
            self.workspace,
            &self.syncing,
            tools.as_ref().map_err(|(_, reason)| reason.as_str()),
            &builtins,
            self,
            inbox,
            &mut deferred,
            clock_now,
            self.now(),
        )
    }

    /// Whether the inbox is read before this routine is enabled; a routine it does not find is
    /// refused where it is enabled.
    fn reads_inbox(&self, enable: &RoutineEnable) -> bool {
        crate::routines::reads_inbox(&self.database, self.workspace, enable).unwrap_or(false)
    }

    /// Answers one request; `inbox` is what [`CoreState::read_inbox`] found for it.
    fn handle(&self, request: &Envelope, client: Client, inbox: Option<&InboxFiles>) -> Envelope {
        let idempotent = matches!(
            request.message,
            Message::TaskSubmit(_)
                | Message::RunCancel(_)
                | Message::RunAnswer(_)
                | Message::ApprovalDecide(_)
                | Message::ProviderAdd(_)
                | Message::ProviderSetEnabled(_)
                | Message::ProviderRemove(_)
                | Message::ProviderResume(_)
                | Message::ModelEnable(_)
                | Message::SkillImport(_)
                | Message::SkillEnable(_)
                | Message::DataPolicySet(_)
                | Message::WatchlistSet(_)
                | Message::AccountAdd(_)
                | Message::AccountRemove(_)
                | Message::AccountResume(_)
                | Message::AgentAdd(_)
                | Message::AgentUpdate(_)
                | Message::AgentRetire(_)
                | Message::GrantRevoke(_)
                | Message::ToolServerRemove(_)
                | Message::ToolReview(_)
                | Message::MemoryKeep(_)
                | Message::MemoryReject(_)
                | Message::MemoryCorrect(_)
                | Message::MemoryProposeNote(_)
                | Message::RoutineAdd(_)
                | Message::RoutineUpdate(_)
                | Message::RoutineEnable(_)
                | Message::RoutineDisable(_)
                | Message::ToolDisable(_)
                | Message::ToolEnable(_)
                | Message::SkillWrite(_)
                | Message::SkillTrial(_)
                | Message::PlanAdd(_)
                | Message::PlanUpdate(_)
                | Message::PlanStart(_)
                | Message::PlanStop(_)
                | Message::PlanRetry(_)
                | Message::PlanPropose(_)
                | Message::KnowledgeSchemaAdd(_)
                | Message::KnowledgeSchemaEnable(_)
                | Message::KnowledgeImport(_)
                | Message::KnowledgeConfirm(_)
                | Message::KnowledgeLook(_)
                | Message::KnowledgeCorrect(_)
                | Message::KnowledgeReject(_)
                | Message::KnowledgeMerge(_)
                | Message::KnowledgeMergeUndo(_)
                | Message::KnowledgeMergeReject(_)
                | Message::SourceAdd(_)
                | Message::SourceSync(_)
                | Message::SourceRemove(_)
        );
        if idempotent && let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let result = self.respond(request, client, inbox);
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        if idempotent {
            self.remember(request, &answer);
        }
        answer
    }

    /// The answer to one request of `handle`, or why it is refused.
    fn respond(
        &self,
        request: &Envelope,
        client: Client,
        inbox: Option<&InboxFiles>,
    ) -> Result<Message, Refusal> {
        match &request.message {
            Message::HealthGet(_) => Ok(Message::HealthStatus(HealthStatus {
                version: env!("CARGO_PKG_VERSION").to_string(),
            })),
            Message::TaskSubmit(task) => self.submit(request.id, task, client),
            Message::TaskBrief(task) => self.brief(task, client),
            Message::RunGet(get) => self.run_state(&get.run_id),
            Message::RunList(_) => self.list_runs(),
            Message::ArtifactList(_) => {
                crate::reports::list_artifacts(&self.database, self.workspace)
            }
            Message::ArtifactGet(get) => {
                crate::reports::artifact_content(&self.database, self.workspace, &self.data, get)
            }
            Message::PassageGet(get) => {
                crate::reports::passage_text(&self.database, self.workspace, get)
            }
            Message::RunCancel(cancel) => self.cancel(&cancel.run_id),
            Message::RunAnswer(answer) => self.answer(answer),
            Message::ApprovalList(_) => self.pending(),
            Message::UpdateGet(_) => {
                let checked = self
                    .checked_update
                    .lock()
                    .map_err(|_| internal("the checked update"))?
                    .clone();
                crate::update::state(
                    &self.database,
                    self.workspace,
                    &self.running,
                    checked.as_ref(),
                )
                .map(Message::UpdateState)
            }
            Message::ApprovalDecide(decide) => self.decide(decide, client),
            Message::GrantList(_) => crate::grants::list(&self.database, self.workspace),
            Message::GrantRevoke(revoke) => {
                crate::grants::revoke(&self.database, self.workspace, revoke, self.now())
            }
            Message::EventsVerify(verify) => self.verify(verify),
            Message::ProviderAdd(add) => self
                .widening(&request.message, client)
                .and_then(|()| self.add_provider(add)),
            Message::ProviderList(_) => self.list_providers(),
            Message::ProviderGet(get) => self.get_provider(get),
            Message::ProviderSetEnabled(set) => self.set_provider_enabled(set),
            Message::ProviderRemove(remove) => self.remove_provider(remove),
            Message::ProviderResume(resume) => self.resume_provider(resume),
            Message::CredentialList(_) => self.list_credentials(),
            Message::ModelEnable(enable) => self.enable_model(enable),
            Message::SkillImport(import) => {
                crate::library::import_skill(&self.database, self.workspace, import, self.now())
            }
            Message::SkillList(_) => crate::library::list_skills(&self.database),
            Message::SkillEnable(enable) => self.written_tried(&enable.digest).and_then(|()| {
                crate::library::enable_skill(
                    &self.database,
                    self.workspace,
                    &self.tools_now()?,
                    enable,
                    self.now(),
                )
            }),
            // M5 T5.13: Agent Studio.
            Message::SkillWrite(write) => crate::studio::write_skill(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                write,
                self.now(),
            ),
            Message::SkillTrial(trial) => self.trial(request.id, trial),
            Message::RunCheck(check) => self.check_run(&check.run_id),
            Message::DataPolicyGet(_) => {
                crate::library::data_policy(&self.database, self.workspace)
            }
            Message::WatchlistGet(_) => self.watchlist(),
            Message::DocumentList(_) => {
                crate::library::list_documents(&self.database, self.workspace)
            }
            Message::ToolList(_) => self.database.reader().map_err(internal).and_then(|reader| {
                crate::catalogue::tools(
                    &reader,
                    self.workspace,
                    &self.tools_or_builtins(),
                    &self.builtin_tools,
                )
            }),
            Message::WatchlistSet(set) => self.set_watchlist(set),
            Message::DataPolicySet(set) => self.widening(&request.message, client).and_then(|()| {
                crate::library::set_data_policy(&self.database, self.workspace, set, self.now())
            }),
            Message::AccountAdd(add) => self.widening(&request.message, client).and_then(|()| {
                crate::accounts::add(&self.database, self.workspace, add, self.now())
            }),
            Message::AccountList(_) => crate::accounts::list(&self.database),
            // M8 T8.4: the entity layer, read only: it changes nothing, so any client may ask.
            Message::KnowledgeEntityList(asked) => {
                crate::knowledge::entity_list(&self.database, self.workspace, asked)
            }
            Message::KnowledgeEntityShow(asked) => {
                crate::knowledge::entity_show(&self.database, self.workspace, asked)
            }
            Message::KnowledgeRelationList(asked) => {
                crate::knowledge::relation_list(&self.database, self.workspace, asked)
            }
            Message::KnowledgeRelationShow(asked) => {
                crate::knowledge::relation_show(&self.database, self.workspace, asked)
            }
            Message::KnowledgeSchemaList(_) => {
                crate::knowledge::schema_list(&self.database, self.workspace)
            }
            // M8 T8.5: knowledge schemas added and enabled, as skills are, and the import by
            // code, completed only in the native confirmation (ADR-035, 3 and 12).
            Message::KnowledgeSchemaAdd(add) => {
                crate::knowledge::schema_add(&self.database, self.workspace, add, self.now())
            }
            Message::KnowledgeSchemaEnable(enable) => crate::knowledge::schema_enable(
                &self.database,
                self.workspace,
                enable,
                match client {
                    Client::Desktop => "desktop",
                    Client::Engine => "ctl",
                },
                self.now(),
            ),
            Message::KnowledgeImportPreview(preview) => crate::knowledge::import_preview(
                &self.database,
                self.workspace,
                &self.data,
                preview,
            ),
            Message::KnowledgeImport(import) => {
                crate::knowledge::check_import(&self.database, self.workspace, &self.data, import)
                    .and_then(|()| self.widening(&request.message, client))
                    .and_then(|()| {
                        crate::knowledge::import(
                            &self.database,
                            self.workspace,
                            &self.data,
                            import,
                            crate::memory::keeper(client),
                            self.now(),
                        )
                    })
            }
            // M8 T8.7: the person's review. Reads and previews change nothing; confirming,
            // looking, correcting and merging are checked by their preview, then completed only
            // in the native confirmation (ADR-035, 12); rejecting and undoing narrow.
            Message::KnowledgeReview(_) => {
                crate::knowledge_decide::review(&self.database, self.workspace)
            }
            Message::KnowledgeRelated(asked) => {
                crate::knowledge_decide::related(&self.database, self.workspace, asked)
            }
            // M9 T9.7 (ADR-036): sources that sync. Adding one widens what Delego reads, so it
            // is completed only in the native confirmation (or ctl in development builds);
            // "Sync now" and removing one change nothing the person did not decide.
            Message::SourceAdd(add) => self.widening(&request.message, client).and_then(|()| {
                crate::sources::add(&self.syncing, add, crate::memory::keeper(client))
            }),
            Message::SourceList(_) => crate::sources::list(&self.syncing),
            Message::SourceGet(get) => crate::sources::get(&self.syncing, get),
            Message::SourceSync(sync) => crate::sources::sync(&self.syncing, sync),
            Message::SourceRemove(remove) => {
                crate::sources::remove(&self.syncing, remove, crate::memory::decider(client))
            }
            Message::KnowledgeDecisionPreview(preview) => {
                crate::knowledge_decide::decision_preview(&self.database, self.workspace, preview)
                    .map(|decision| {
                        Message::KnowledgeDecisionPreviewed(
                            delego_protocol::KnowledgeDecisionPreviewed { decision },
                        )
                    })
            }
            Message::KnowledgeConfirm(confirm) => self
                .knowledge_decision(&request.message, client)
                .and_then(|by| {
                    crate::knowledge_decide::confirm(
                        &self.database,
                        self.workspace,
                        confirm,
                        by,
                        self.now(),
                    )
                }),
            Message::KnowledgeLook(look) => self
                .knowledge_decision(&request.message, client)
                .and_then(|by| {
                    crate::knowledge_decide::look(
                        &self.database,
                        self.workspace,
                        look,
                        by,
                        self.now(),
                    )
                }),
            Message::KnowledgeCorrect(correct) => self
                .knowledge_decision(&request.message, client)
                .and_then(|by| {
                    crate::knowledge_decide::correct(
                        &self.database,
                        self.workspace,
                        correct,
                        by,
                        self.now(),
                    )
                }),
            Message::KnowledgeMerge(merge) => self
                .knowledge_decision(&request.message, client)
                .and_then(|by| {
                    crate::knowledge_decide::merge(
                        &self.database,
                        self.workspace,
                        merge,
                        by,
                        self.now(),
                    )
                }),
            Message::KnowledgeReject(reject) => crate::knowledge_decide::reject(
                &self.database,
                self.workspace,
                reject,
                crate::memory::decider(client),
                self.now(),
            ),
            Message::KnowledgeMergeUndo(undo) => crate::knowledge_decide::merge_undo(
                &self.database,
                self.workspace,
                undo,
                crate::memory::decider(client),
                self.now(),
            ),
            Message::KnowledgeMergeReject(reject) => crate::knowledge_decide::merge_reject(
                &self.database,
                self.workspace,
                reject,
                crate::memory::decider(client),
                self.now(),
            ),
            // M5 T5.7: curated memory.
            Message::MemoryList(_) => {
                crate::memory::list(&self.database, self.workspace, self.now())
            }
            // M5 T5.8: checked, then completed only in the native confirmation (or ctl in
            // development builds), as a change that widens what later runs are told.
            Message::MemoryKeep(keep) => {
                crate::memory::check_keep(&self.database, self.workspace, keep, self.now())
                    .and_then(|()| self.widening(&request.message, client))
                    .and_then(|()| {
                        crate::memory::keep(
                            &self.database,
                            self.workspace,
                            keep,
                            client,
                            self.now(),
                        )
                    })
            }
            Message::MemoryReject(reject) => {
                crate::memory::reject(&self.database, self.workspace, reject, client, self.now())
            }
            Message::MemoryProposeNote(propose) => crate::memory::propose_note(
                &self.database,
                self.workspace,
                propose,
                client,
                self.now(),
            ),
            Message::MemoryCorrect(correct) => {
                crate::memory::check_correct(&self.database, self.workspace, correct, self.now())
                    .and_then(|()| self.widening(&request.message, client))
                    .and_then(|()| {
                        crate::memory::correct(
                            &self.database,
                            self.workspace,
                            correct,
                            client,
                            self.now(),
                        )
                    })
            }
            Message::ToolServerList(_) => crate::toolservers::list(&self.database),
            Message::ToolServerRemove(remove) => {
                crate::toolservers::remove(&self.database, self.workspace, remove, self.now())
            }
            // M5 T5.12: the review is checked whole before the confirmation is asked for.
            Message::ToolReview(review) => crate::toolservers::decision(&self.database, review)
                .and_then(|decision| {
                    self.widening(&request.message, client)?;
                    crate::toolservers::review(
                        &self.database,
                        self.workspace,
                        review,
                        decision,
                        self.now(),
                    )
                }),
            Message::AccountGet(get) => crate::accounts::get(&self.database, get),
            Message::AccountRemove(remove) => {
                let answer = crate::accounts::remove(
                    &self.database,
                    self.workspace,
                    self.credentials.as_ref(),
                    remove,
                    self.now(),
                );
                // Runs that waited for the account were queued: let a worker fail them now.
                self.wake.notify_one();
                answer
            }
            Message::AgentAdd(add) => crate::agents::add(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                add,
                self.now(),
            ),
            Message::AgentList(_) => crate::agents::list(&self.database, &self.tools_now()?),
            Message::AgentGet(get) => crate::agents::get(&self.database, &self.tools_now()?, get),
            Message::AgentUpdate(update) => crate::agents::update(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                update,
                self.now(),
            ),
            Message::AgentRetire(retire) => {
                crate::agents::retire(&self.database, self.workspace, retire, self.now())
            }
            Message::AccountResume(resume) => {
                let answer =
                    crate::accounts::resume(&self.database, self.workspace, resume, self.now());
                // M9 T9.7 (ADR-036, 11): the account's sources may sync again, also while one
                // of them still runs; none starts by itself.
                if answer.is_ok() {
                    crate::sources::account_has_new_token(
                        &self.database,
                        self.workspace,
                        &resume.account_id,
                    );
                }
                self.wake.notify_one();
                answer
            }
            // M5 T5.9: routines. Enabling is checked whole, then completed only in the native
            // confirmation (or ctl in development builds): its tasks run with no one watching.
            Message::RoutineAdd(add) => crate::routines::add(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                add,
                self.routine_now(),
                self.now(),
            ),
            Message::RoutineUpdate(update) => crate::routines::update(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                update,
                self.routine_now(),
                self.now(),
            ),
            Message::RoutineEnable(enable) => crate::routines::check_enable(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                enable,
            )
            .and_then(|()| self.widening(&request.message, client))
            .and_then(|()| {
                crate::routines::enable(
                    &self.database,
                    self.workspace,
                    inbox,
                    enable,
                    client,
                    self.routine_now(),
                    self.now(),
                )
            }),
            Message::RoutineDisable(disable) => crate::routines::disable(
                &self.database,
                self.workspace,
                disable,
                self.routine_now(),
                self.now(),
            ),
            // M5 T5.13: disabling narrows; enabling again is checked, then completed only in
            // the native confirmation (or ctl in development builds).
            Message::ToolDisable(disable) => {
                // Disabling narrows: a built-in tool can be disabled while the tool servers'
                // tools cannot be read; one of theirs waits until they read again.
                let tools = if disable.tool_id.starts_with(delego_tools::mcp::ID_PREFIX) {
                    self.tools_now()?
                } else {
                    self.tools_or_builtins()
                };
                crate::catalogue::disable(
                    &self.database,
                    self.workspace,
                    &tools,
                    disable,
                    client,
                    self.now(),
                )
            }
            Message::ToolEnable(enable) => {
                crate::catalogue::check_enable(&self.database, self.workspace, enable)
                    .and_then(|()| self.widening(&request.message, client))
                    .and_then(|()| {
                        crate::catalogue::enable(
                            &self.database,
                            self.workspace,
                            enable,
                            client,
                            self.now(),
                        )
                    })
            }
            Message::RoutineList(_) => {
                crate::routines::list(&self.database, self.workspace, self.routine_now())
            }
            // M6 T6.1 (ADR-034): plans. Starting a run is checked whole, then completed only in
            // the native confirmation (or ctl in development builds); stopping and trying a
            // failed step again need none.
            Message::PlanAdd(add) => crate::plans::add(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                add,
                self.now(),
            ),
            // M6 T6.7: the person saves a planning run's proposal as a draft; nothing runs.
            Message::PlanPropose(propose) => crate::planning::propose(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                &self.data,
                propose,
                self.now(),
            ),
            Message::PlanUpdate(update) => crate::plans::update(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                update,
                self.now(),
            ),
            Message::PlanList(_) => crate::plans::list(&self.database, self.workspace),
            Message::PlanGet(get) => crate::plans::show(&self.database, self.workspace, get),
            Message::PlanItemsPreview(preview) => {
                crate::plans::items_preview(&self.database, self.workspace, preview)
            }
            Message::PlanRunGet(get) => {
                crate::plans::run_detail(&self.database, self.workspace, get)
            }
            Message::PlanStart(start) => crate::plans::check_start(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                self,
                start,
            )
            .and_then(|()| self.widening(&request.message, client))
            .and_then(|()| {
                crate::plans::start(&self.database, self.workspace, start, client, self.now())
            })
            .inspect(|_| self.wake.notify_one()),
            Message::PlanStop(stop) => {
                crate::plans::stop(&self.database, self.workspace, stop, client, self.now())
                    .inspect(|_| self.wake.notify_one())
            }
            Message::PlanRetry(retry) => {
                crate::plans::retry(&self.database, self.workspace, self, retry, self.now())
                    .inspect(|_| self.wake.notify_one())
            }
            Message::RoutineGet(get) => {
                crate::routines::show(&self.database, self.workspace, get, self.routine_now())
            }
            // M7 T7.3.
            Message::BackupList(_) => crate::backup::listing(&self.backups),
            // M7 T7.9: a plain setting, which widens nothing: any client may change it.
            Message::RetentionGet(_) => self.retention.state(),
            Message::RetentionSet(set) => self.retention.set(set),
            _ => Err((
                ErrorCode::InvalidBody,
                format!("`{}` is not a request", request.message.kind()),
            )),
        }
    }

    /// `tool_server.add` and `tool_server.refresh` (M5 T5.11): each discovers the server over
    /// the network, so they are answered here rather than in [`Self::handle`], with the same
    /// idempotency and, for adding, the same confirmation of a widening change.
    async fn tool_server_discovery(&self, request: &Envelope, client: Client) -> Envelope {
        if let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let result = match &request.message {
            // M5 T5.12: its name and address are checked before the confirmation is asked for.
            Message::ToolServerAdd(add) => match crate::toolservers::check_add(&self.database, add)
                .and_then(|()| self.widening(&request.message, client))
            {
                Ok(()) => {
                    crate::toolservers::add(&self.database, self.workspace, add, self.now()).await
                }
                Err(refusal) => Err(refusal),
            },
            Message::ToolServerRefresh(refresh) => {
                crate::toolservers::refresh(&self.database, self.workspace, refresh, self.now())
                    .await
            }
            other => Err((
                ErrorCode::InvalidBody,
                format!("`{}` is not a tool server request", other.kind()),
            )),
        };
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        self.remember(request, &answer);
        answer
    }

    /// `backup.make` and `backup.verify` (M7 T7.3): made or checked on a blocking thread, as
    /// they copy or read every file of a backup; Core goes on serving meanwhile. A backup made is
    /// remembered as any change, so a request sent again gets the same answer, not a second one.
    async fn backup_request(&self, request: &Envelope) -> Envelope {
        let making = matches!(request.message, Message::BackupMake(_));
        if making && let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let (backups, message) = (self.backups.clone(), request.message.clone());
        let result = tokio::task::spawn_blocking(move || crate::backup::answer(&backups, &message))
            .await
            .unwrap_or_else(|error| Err(internal(error)));
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        if making {
            self.remember(request, &answer);
        }
        answer
    }

    /// `document.add`, `document.read_again` and `inbox.add`, on a blocking thread: the reader
    /// takes up to a few minutes, and first the file waits for its turn (M10 T10.7). Each is
    /// remembered as any change is, and in hand until then (`crate::reading::InHand`).
    async fn document_request(&self, request: &Envelope) -> Envelope {
        if let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let taking = match self.syncing.in_hand.begin(request.id) {
            Ok(taking) => taking,
            Err(why) => {
                let (code, message) = match why {
                    NotBegun::Stopping => stopping_for_an_update(),
                    NotBegun::Again => (
                        ErrorCode::Conflict,
                        "this request is still being answered".to_string(),
                    ),
                };
                return reply(request, Message::Error(ErrorBody { code, message }));
            }
        };
        let (syncing, message) = (self.syncing.clone(), request.message.clone());
        // The thread holds `taking` too: it goes on when nobody waits for it any more.
        let done = tokio::task::spawn_blocking(move || {
            delego_observability::failpoint::hit(failpoints::TAKING_A_DOCUMENT);
            (crate::library::take_document(&syncing, &message), taking)
        })
        .await;
        let (result, _taking) = match done {
            Ok((result, taking)) => (result, Some(taking)),
            Err(error) => (Err(internal(error)), None),
        };
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        self.remember(request, &answer);
        answer
    }

    /// `relations.neighbourhood` (M7 T7.13), on a blocking thread: the events recorded since are
    /// read into the relations first. It changes nothing a client sees, so any client may ask,
    /// and it is not remembered.
    async fn relations_request(&self, request: &Envelope) -> Envelope {
        let Message::RelationsNeighbourhood(asked) = request.message.clone() else {
            return reply(
                request,
                Message::Error(ErrorBody {
                    code: ErrorCode::Internal,
                    message: "not a neighbourhood".to_string(),
                }),
            );
        };
        let (database, workspace, data) =
            (self.database.clone(), self.workspace, self.data.clone());
        let result = tokio::task::spawn_blocking(move || {
            crate::relations::neighbourhood(&database, workspace, &data, &asked)
        })
        .await
        .unwrap_or_else(|error| Err(internal(error)));
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        reply(request, message)
    }

    /// `diagnostics.get` and `database.check` (M7 T7.11), on a blocking thread: the first reads
    /// up to 7 days of logs, the second the whole database. Neither changes anything, so any
    /// client may ask, and neither is remembered.
    async fn diagnostics_request(&self, request: &Envelope) -> Envelope {
        let now = self.now().unix_millis();
        let result = match request.message {
            Message::DatabaseCheck(_) => {
                let database = self.database.clone();
                let checked = tokio::task::spawn_blocking(move || {
                    crate::diagnostics::check_database(&database, now)
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
                if let Ok(checked) = &checked
                    && let Ok(mut last) = self.last_check.lock()
                {
                    *last = Some(checked.clone());
                }
                checked.map(Message::DatabaseChecked)
            }
            _ => {
                let sources = self.diagnostics_sources();
                tokio::task::spawn_blocking(move || crate::diagnostics::state(&sources, now))
                    .await
                    .map(Message::DiagnosticsState)
                    .map_err(|error| error.to_string())
            }
        };
        let message = result.unwrap_or_else(|message| {
            Message::Error(ErrorBody {
                code: ErrorCode::Internal,
                message,
            })
        });
        reply(request, message)
    }

    /// What diagnostics read of this Core (M7 T7.11).
    fn diagnostics_sources(&self) -> crate::diagnostics::Sources {
        let seen = self.worker.seen();
        crate::diagnostics::Sources {
            database: self.database.clone(),
            data: self.data.clone(),
            logs: self.logs.clone(),
            backups: self.backups.clone(),
            retention: self.retention.clone(),
            core: delego_protocol::CoreRunning {
                version: env!("CARGO_PKG_VERSION").to_string(),
                started_at_ms: self.started_at_ms,
            },
            worker: delego_protocol::WorkerRunning {
                connected: seen.is_some(),
                since_ms: seen.as_ref().map(|seen| seen.since_ms),
                version: seen.map(|seen| seen.version),
                starts: self.worker.starts.load(std::sync::atomic::Ordering::SeqCst),
            },
            content_store: self.content_store.clone(),
            last_check: self.last_check.lock().ok().and_then(|last| last.clone()),
        }
    }

    /// `run.export` (M7 T7.10): written and checked on a blocking thread, as it copies the run's
    /// payloads and artifacts; Core goes on serving meanwhile. A bundle written is remembered as
    /// any change, so a request sent again gets the same answer, not a second bundle.
    async fn export_request(&self, request: &Envelope) -> Envelope {
        if let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let Message::RunExport(export) = request.message.clone() else {
            return reply(
                request,
                Message::Error(ErrorBody {
                    code: ErrorCode::Internal,
                    message: "not an export".to_string(),
                }),
            );
        };
        let (database, workspace, data, now) = (
            self.database.clone(),
            self.workspace,
            self.data.clone(),
            self.now(),
        );
        let result = tokio::task::spawn_blocking(move || {
            crate::bundle::export(&database, workspace, &data, &export, now)
        })
        .await
        .unwrap_or_else(|error| Err(internal(error)));
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        self.remember(request, &answer);
        answer
    }

    /// `update.check` (M7 T7.8): the package copied into the updates folder and checked there, on
    /// a blocking thread; Core goes on serving meanwhile.
    async fn check_update(&self, check: &delego_protocol::UpdateCheck) -> Message {
        let result = self.checked_package(check).await;
        result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }))
    }

    async fn checked_package(
        &self,
        check: &delego_protocol::UpdateCheck,
    ) -> Result<Message, Refusal> {
        // One at a time, never waited for (independent review of T7.8): an install holds this
        // until Core answers, and sets `stopping` before.
        let Ok(_one) = self.update_lock.try_lock() else {
            return Err((
                ErrorCode::Conflict,
                "Delego is already checking or installing an update package: wait for it, then \
                 choose the file again"
                    .to_string(),
            ));
        };
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(stopping_for_an_update());
        }
        let from = PathBuf::from(&check.path);
        if !from.is_absolute() {
            return Err(invalid("path: the package's full path"));
        }
        let (data, running) = (self.data.clone(), self.running);
        let checked = tokio::task::spawn_blocking(move || {
            crate::update::check(&data, &from, &crate::package::trusted_key(), &running)
        })
        .await
        .unwrap_or_else(|error| Err(internal(error)))?;
        let view = checked.view();
        *self
            .checked_update
            .lock()
            .map_err(|_| internal("the checked update"))? = Some(checked);
        tracing::info!(version = %view.version, "update package checked");
        Ok(Message::UpdateChecked(view))
    }

    /// `update.install` (M7 T7.8): installs exactly the package Core checked last, as the native
    /// confirmation showed it (`crate::update::may_install`). Core records the intent
    /// (`crate::update::begin`), stops its worker, makes a backup and records that it is ready
    /// (`crate::update::back_up`), and answers `update.ready`; it then stops once the shell has
    /// closed the connection. A worker that does not stop, or a backup that fails, ends the
    /// update there: the worker runs again, and Core goes on.
    async fn install_update(
        &self,
        install: &delego_protocol::UpdateInstall,
        client: Client,
    ) -> Message {
        let result = self.installed(install, client).await;
        result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }))
    }

    /// The update ended before Core stopped for it.
    fn go_on(&self) {
        self.stopping
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.syncing.in_hand.reopen();
    }

    async fn installed(
        &self,
        install: &delego_protocol::UpdateInstall,
        client: Client,
    ) -> Result<Message, Refusal> {
        use std::sync::atomic::Ordering;
        // A check and an install never overlap (independent review of T7.8): this is held until
        // Core answers, so no check removes or replaces the installer meanwhile, and none
        // begins after, as `stopping` is then set.
        let Ok(_one) = self.update_lock.try_lock() else {
            return Err((
                ErrorCode::Conflict,
                "Delego is checking another update package; nothing was installed. Choose the \
                 file again once it is done"
                    .to_string(),
            ));
        };
        let checked = self
            .checked_update
            .lock()
            .map_err(|_| internal("the checked update"))?
            .clone()
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    "no update package is checked: choose the file again".to_string(),
                )
            })?;
        let same = install.update_id == checked.update_id
            && install.version == checked.version.to_string()
            && install.installer_bytes == checked.installer_bytes
            && install.installer_sha256 == checked.installer_sha256;
        if !same {
            return Err((
                ErrorCode::Conflict,
                "this is not the update package Delego checked last: choose the file again"
                    .to_string(),
            ));
        }
        crate::update::may_install(
            client,
            install.confirmed.as_ref(),
            &checked.subject(),
            cfg!(feature = "dev-approvals"),
        )?;
        if self.stopping.load(Ordering::SeqCst) {
            return Err(stopping_for_an_update());
        }
        if !self.syncing.in_hand.close() {
            return Err((
                ErrorCode::Conflict,
                "Delego is reading a document; nothing was installed. Choose the file again once \
                 it is done"
                    .to_string(),
            ));
        }
        self.stopping.store(true, Ordering::SeqCst);
        // Installed once: the checked package is taken.
        if let Ok(mut held) = self.checked_update.lock() {
            *held = None;
        }
        let begun = {
            let (database, data, begun) =
                (self.database.clone(), self.data.clone(), checked.clone());
            let (workspace, now) = (self.workspace, self.now());
            tokio::task::spawn_blocking(move || {
                crate::update::begin(&database, workspace, &data, &begun, now)
            })
            .await
            .unwrap_or_else(|error| Err(internal(error)))
        };
        if let Err(refusal) = begun {
            self.go_on();
            return Err(refusal);
        }
        // The worker stops before the backup (independent review of T7.8): the backup then
        // holds every effect recorded, and none is made after it; when the shell starts the
        // installer, nothing of Delego runs but the shell, which exits.
        let worker = self.worker.clone();
        let stopped = tokio::task::spawn_blocking(move || worker.stop_and_wait(WORKER_STOP_WAIT))
            .await
            .unwrap_or(false);
        let backed_up = {
            let (database, data, backups) = (
                self.database.clone(),
                self.data.clone(),
                self.backups.clone(),
            );
            let (workspace, now, ready) = (self.workspace, self.now(), checked.clone());
            tokio::task::spawn_blocking(move || {
                if stopped {
                    crate::update::back_up(&database, workspace, &data, &backups, &ready, now)
                } else {
                    let reason = "Delego's worker did not stop in time";
                    Err(crate::update::not_started(
                        &database, workspace, &data, &ready, reason, now,
                    ))
                }
            })
            .await
            .unwrap_or_else(|error| Err(internal(error)))
        };
        let backup_id = match backed_up {
            Ok(backup_id) => backup_id,
            Err(refusal) => {
                self.worker.resume();
                self.go_on();
                return Err(refusal);
            }
        };
        tracing::info!(from = %checked.running, to = %checked.version, "ready to install an update");
        Ok(Message::UpdateReady(delego_protocol::UpdateReady {
            update_id: checked.update_id.clone(),
            version: checked.version.to_string(),
            from_version: checked.running.to_string(),
            installer: checked.installer.clone(),
            installer_bytes: checked.installer_bytes,
            installer_sha256: checked.installer_sha256.clone(),
            backup_id,
        }))
    }

    /// The tools a request that only narrows authority, or only shows, sees (the catalogue,
    /// disabling a built-in tool, the approval queue): the tool servers' tools when the store can
    /// read them, else this build's own tools (thirteenth independent review, 30 Nov 2026). Then
    /// a tool server's tool is not listed, nothing about it can be disabled, and no permission
    /// for any question is offered, until they read again; nothing is widened.
    fn tools_or_builtins(
        &self,
    ) -> std::collections::BTreeMap<String, delego_tools::ToolDescriptor> {
        match self.tools_now() {
            Ok(tools) => tools,
            Err((_, reason)) => {
                tracing::warn!(%reason, "this build's own tools only");
                self.builtins()
            }
        }
    }

    /// The tools a task's configuration naming `ids` needs: the tool servers' only when it names
    /// one of their tools (fifteenth independent review, 30 Nov 2026), so a task that names none
    /// is made whatever the state of their record.
    fn tools_for(
        &self,
        ids: &[String],
    ) -> Result<std::collections::BTreeMap<String, delego_tools::ToolDescriptor>, Refusal> {
        if ids
            .iter()
            .any(|id| id.starts_with(delego_tools::mcp::ID_PREFIX))
        {
            self.tools_now()
        } else {
            Ok(self.builtins())
        }
    }

    /// The tools fixed at start-up, without the tool servers' (read from the record each time).
    fn builtins(&self) -> std::collections::BTreeMap<String, delego_tools::ToolDescriptor> {
        self.tools
            .iter()
            .filter(|(id, _)| !id.starts_with(delego_tools::mcp::ID_PREFIX))
            .map(|(id, descriptor)| (id.clone(), descriptor.clone()))
            .collect()
    }

    /// This build's tools and the MCP tools the person has approved on active tool servers, as
    /// they are now (M5 T5.11); a refusal when the store cannot read the latter. Invariant
    /// (tenth and eleventh independent reviews, 30 Nov 2026): a store that cannot be read is
    /// never taken for "no tool server tools", so no task is made without the pin of its tool,
    /// no routine is held and no grant refused for a tool that only looked gone; the request is
    /// refused, and can be sent again.
    fn tools_now(
        &self,
    ) -> Result<std::collections::BTreeMap<String, delego_tools::ToolDescriptor>, Refusal> {
        let mut tools = self.builtins();
        let approved = crate::tools::mcp_descriptors(&self.database).map_err(|error| {
            (
                ErrorCode::Internal,
                format!(
                    "the approved tools of the tool servers could not be read now ({error}); \
                     try again"
                ),
            )
        })?;
        tools.extend(approved);
        Ok(tools)
    }

    fn remembered(&self, request: Uuid) -> Option<Envelope> {
        let reader = self.database.reader().ok()?;
        let stored: Option<String> = reader
            .query_row(
                "SELECT response_json FROM request_log WHERE request_id = ?1",
                params![request.to_string()],
                |r| r.get(0),
            )
            .optional()
            .ok()?;
        decode_payload(stored?.as_bytes()).ok()
    }

    fn remember(&self, request: &Envelope, answer: &Envelope) {
        let Ok(text) = delego_client::wire::to_json(answer) else {
            return;
        };
        let (id, kind, now) = (
            request.id.to_string(),
            request.message.kind(),
            self.now().unix_millis(),
        );
        let stored = self.database.writer().write(move |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO request_log (request_id, kind, response_json, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, kind, text, now],
            )?;
            Ok(())
        });
        if let Err(error) = stored {
            tracing::warn!(%error, "answer not remembered");
        }
    }

    fn submit(
        &self,
        request: Uuid,
        task: &delego_protocol::TaskSubmit,
        client: Client,
    ) -> Result<Message, Refusal> {
        let run = RunId::try_from_uuid(request).map_err(|_| {
            (
                ErrorCode::InvalidBody,
                "the id of task.submit must be a UUIDv7".to_string(),
            )
        })?;
        let (config, acceptance) =
            self.resolve(&task.goal, &task.config, &task.acceptance, client)?;
        let follows = self.followed(task.follows.as_deref())?;
        let reader = self.database.reader().map_err(internal)?;
        if ledger::run(&reader, run).map_err(ledger_refusal)?.is_none() {
            ledger::create_run(
                &self.database,
                NewRun {
                    workspace: self.workspace,
                    task: TaskId::new(&mut SystemIds),
                    run,
                    owner: "user".to_string(),
                    goal: task.goal.clone(),
                    acceptance: serde_json::to_value(&acceptance).map_err(internal)?,
                    pinned_config: serde_json::to_value(&config).map_err(internal)?,
                    deadline_at: task.deadline_at_ms.map(Timestamp::from_unix_millis),
                    follows,
                },
                event(),
                self.now(),
            )
            .map_err(ledger_refusal)?;
            self.wake.notify_one();
        }
        Ok(Message::TaskSubmitted(TaskSubmitted {
            run_id: run.to_string(),
        }))
    }

    /// A trial task of a skill written in Agent Studio (M5 T5.13), at a version not yet enabled:
    /// made from the skill alone, as an agent's task would be (its tools, limits, requirements
    /// and readable files, its highest class from its tools); the person chose only the goal,
    /// the data and the model. The envelope id is the run id, as for `task.submit`.
    fn trial(
        &self,
        request: Uuid,
        trial: &delego_protocol::SkillTrial,
    ) -> Result<Message, Refusal> {
        let run = RunId::try_from_uuid(request).map_err(|_| {
            (
                ErrorCode::InvalidBody,
                "the id of skill.trial must be a UUIDv7".to_string(),
            )
        })?;
        if trial.goal.trim().is_empty() {
            return Err(invalid("the goal is empty"));
        }
        match delego_domain::DataClass::parse(&trial.data_class) {
            Some(delego_domain::DataClass::Secret) | None => {
                return Err(invalid(format!(
                    "a trial reads PUBLIC, INTERNAL or CONFIDENTIAL data, not `{}`",
                    trial.data_class
                )));
            }
            Some(_) => {}
        }
        let (skill, digest) = crate::studio::trial_skill(&self.database, &trial.digest)?;
        let limits = &skill.limits;
        let mut config: RunConfig = serde_json::from_value(serde_json::json!({
            "system": [],
            "tools": [],
            "max_class": "",
            "data_class": trial.data_class,
            "budgets": {
                "model_calls": limits.model_calls.unwrap_or(16),
                "tool_calls": limits.tool_calls.unwrap_or(24),
                "total_tokens": limits.total_tokens.unwrap_or(400_000),
                "max_output_tokens": limits.max_output_tokens.unwrap_or(8_000),
                "model_attempts": 2
            },
            "ask_user": false,
            "model": trial.model.as_ref().map(|model| serde_json::json!({
                "provider": model.provider, "model": model.model
            })),
            "model_script": trial.model_script,
        }))
        .map_err(|error| invalid(format!("trial: {error}")))?;
        if config.model.is_none() && config.model_script.is_none() {
            return Err(invalid("a trial names the model it uses"));
        }
        crate::library::pin_package(&self.database, skill, digest, &mut config)?;
        // One reading of the tools for both, so the class and the pins agree.
        let tools = self.tools_for(&config.tools)?;
        config.max_class = crate::studio::highest_class(&tools, &config.tools)?;
        pin_tools(&tools, &mut config)?;
        if let Some(choice) = &config.model {
            config.model = Some(self.pin(choice, &config.requires)?);
        }
        let servers = crate::toolservers::server_bindings(&self.database, &config)?;
        crate::accounts::pin_connections(&self.database, self.workspace, &mut config)?;
        config.connections.extend(servers);
        crate::memory::pin_memory(&self.database, self.workspace, self.now(), &mut config)?;
        let reader = self.database.reader().map_err(internal)?;
        if ledger::run(&reader, run).map_err(ledger_refusal)?.is_none() {
            ledger::create_run(
                &self.database,
                NewRun {
                    workspace: self.workspace,
                    task: TaskId::new(&mut SystemIds),
                    run,
                    owner: crate::studio::TRIAL_OWNER.to_string(),
                    goal: trial.goal.clone(),
                    acceptance: serde_json::json!({}),
                    pinned_config: serde_json::to_value(&config).map_err(internal)?,
                    deadline_at: None,
                    follows: None,
                },
                event(),
                self.now(),
            )
            .map_err(ledger_refusal)?;
            self.wake.notify_one();
        }
        Ok(Message::TaskSubmitted(TaskSubmitted {
            run_id: run.to_string(),
        }))
    }

    /// A skill written in Agent Studio is enabled only after a trial task of that version
    /// succeeded and passed its check by code (Silviu, 23 Nov 2026); any other needs none.
    fn written_tried(&self, digest: &str) -> Result<(), Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let written = delego_skills::store::skill(&reader, digest)
            .map_err(internal)?
            .and_then(|record| record.skill_id)
            .is_some_and(|id| id.starts_with(crate::studio::LOCAL_NAMESPACE));
        if !written {
            return Ok(());
        }
        let trials = crate::studio::trial_runs(&reader, digest)?;
        // M7 T7.9: a trial whose content was deleted under retention can no longer be checked
        // by code; the refusal names it (independent review, finding 6).
        let mut swept = Vec::new();
        for (run, status) in &trials {
            let id: RunId = run.parse().map_err(|_| internal("a stored run id"))?;
            if status == "SUCCEEDED"
                && ledger::retention::content_deleted(&reader, &StreamId::Run(id))
                    .map_err(internal)?
                    .is_some()
            {
                swept.push(run.clone());
            }
        }
        drop(reader);
        let Some((latest, status)) = trials.first() else {
            return Err((
                ErrorCode::Conflict,
                "a skill written in Agent Studio is enabled only after a trial task of this \
                 version passed its check by code: start a trial first"
                    .to_string(),
            ));
        };
        for (run, status) in &trials {
            if status != "SUCCEEDED" {
                continue;
            }
            if let Ok(Message::RunChecked(checked)) = self.check_run(run)
                && checked.passed
            {
                return Ok(());
            }
        }
        if !swept.is_empty() {
            return Err((
                ErrorCode::Conflict,
                format!(
                    "the content of this version's trial tasks that succeeded ({}) was deleted \
                     under retention, so their check by code can no longer be run: start a new \
                     trial",
                    swept.join(", ")
                ),
            ));
        }
        Err((
            ErrorCode::Conflict,
            format!(
                "no trial task of this version passed its check by code yet (the latest, {latest}, \
                 is {status}): look at it, correct the skill or try again"
            ),
        ))
    }

    /// A decision of the person on the entity layer (M8 T8.7): checked by the preview the
    /// confirmation shows, then made only as its native confirmation showed it
    /// (`knowledge_decide::may_decide`). Answers who made it.
    fn knowledge_decision(
        &self,
        message: &Message,
        client: Client,
    ) -> Result<&'static str, Refusal> {
        crate::knowledge_decide::may_decide(
            &self.database,
            self.workspace,
            message,
            client,
            cfg!(feature = "dev-approvals"),
        )
    }

    /// Whether a change that widens where workspace data may go may be applied (ADR-012
    /// amendment, M5 T5.16; `approvals::may_change`): adding a provider or an account always
    /// widens it; setting a data class's localities only when it adds one. Narrowing needs no
    /// confirmation. A data class Core does not know is left to the change's own check.
    fn widening(&self, message: &Message, client: Client) -> Result<(), Refusal> {
        let Some(subject) = delego_protocol::change_subject(message) else {
            return Ok(());
        };
        // A data class's rule needs a confirmation only when it widens where data may go.
        if let Message::DataPolicySet(set) = message {
            let reader = self.database.reader().map_err(internal)?;
            let policy = ledger::data_policy(&reader, self.workspace)
                .map_err(internal)?
                .to_names();
            let Some(current) = policy.get(&set.data_class) else {
                return Ok(());
            };
            if !delego_protocol::widens(current, &set.localities) {
                return Ok(());
            }
        }
        let confirmed = confirmation_of(message);
        // From the desktop without a confirmation, the shell is asked for one; anything else
        // refused stays refused.
        let code = if client == Client::Desktop && confirmed.is_none() {
            ErrorCode::ConfirmationRequired
        } else {
            ErrorCode::Refused
        };
        crate::approvals::may_change(client, confirmed, &subject, cfg!(feature = "dev-approvals"))
            .map_err(|reason| (code, reason))
    }

    /// The run a task would get, as `task.submit` creates it and `task.brief` shows it: the
    /// goal checked, the skill pinned (its tools, capabilities and caps), the provider model
    /// pinned, the acceptance criteria parsed. One function for both, so a brief never differs
    /// from what submitting the same task would create. A task from the desktop names an agent
    /// and carries choices only; its tools, system texts and highest class come from the agent
    /// and its skill (`agents::task_config`, M5 T5.3, external audit F2).
    fn resolve(
        &self,
        goal: &str,
        config: &Value,
        acceptance: &Value,
        client: Client,
    ) -> Result<(RunConfig, Acceptance), Refusal> {
        if goal.trim().is_empty() {
            return Err((ErrorCode::InvalidBody, "the goal is empty".to_string()));
        }
        let config = crate::agents::task_config(client, config)?;
        let mut config: RunConfig = serde_json::from_value(config)
            .map_err(|error| (ErrorCode::InvalidBody, format!("config: {error}")))?;
        // First the agent (its skill, tools, limits, default model), then the skill: it adds
        // the capabilities the model must have, before the model pin (M5 T5.3). Then the
        // highest class, from the tools both left.
        crate::agents::pin_agent(&self.database, self.workspace, &mut config)?;
        crate::library::pin_skill(&self.database, &mut config)?;
        // One reading of the tools for both, so the class and the pins agree.
        let tools = self.tools_for(&config.tools)?;
        crate::agents::cap_class(&tools, &mut config)?;
        pin_tools(&tools, &mut config)?;
        if let Some(choice) = &config.model {
            if config.model_script.is_some() {
                return Err(invalid(
                    "a run uses a provider model or a model script, not both",
                ));
            }
            config.model = Some(self.pin(choice, &config.requires)?);
        } else if !config.requires.is_empty() {
            return Err(invalid(
                "required capabilities need a provider model (`model`)",
            ));
        }
        // The accounts and the handed-over artifact come from Core's records (M4 T4.4).
        // A run's MCP tools act on their own server, pinned here, never named by the task.
        let servers = crate::toolservers::server_bindings(&self.database, &config)?;
        crate::accounts::pin_connections(&self.database, self.workspace, &mut config)?;
        config.connections.extend(servers);
        crate::accounts::pin_handover(&self.database, self.workspace, &mut config)?;
        // M5 T5.7: the person's kept memory that holds now and that the run could read; none
        // for a planning run, which reads nothing but is given the list of agents (M6 T6.7).
        if crate::planning::is_planning(&config) {
            crate::planning::prepare(
                &self.database,
                self.workspace,
                &self.tools_now()?,
                &mut config,
            )?;
        } else {
            crate::memory::pin_memory(&self.database, self.workspace, self.now(), &mut config)?;
        }
        // M6 T6.1: a run is a plan step only when Core starts the step (`plans::tick`).
        if config.plan.is_some() {
            return Err(invalid(
                "a task never names a plan step: Core pins it when it starts the step",
            ));
        }
        let acceptance: Acceptance = if acceptance.is_null() {
            Acceptance::default()
        } else {
            serde_json::from_value(acceptance.clone())
                .map_err(|error| (ErrorCode::InvalidBody, format!("acceptance: {error}")))?
        };
        Ok((config, acceptance))
    }

    /// The run a task follows up, if it names one: a run of this workspace. The ledger checks it
    /// again in the transaction that creates the task.
    fn followed(&self, follows: Option<&str>) -> Result<Option<RunId>, Refusal> {
        let Some(text) = follows else {
            return Ok(None);
        };
        let run = run_id(text)?;
        let reader = self.database.reader().map_err(internal)?;
        let ours = ledger::run(&reader, run)
            .map_err(ledger_refusal)?
            .is_some_and(|record| record.workspace_id == self.workspace.to_string());
        if !ours {
            return Err((ErrorCode::NotFound, format!("no run `{text}` to follow up")));
        }
        Ok(Some(run))
    }

    /// The brief of a task (T3.6b): what `task.submit` would create, with the verdicts of the
    /// rules it would meet. Nothing is created or recorded.
    fn brief(&self, task: &delego_protocol::TaskBrief, client: Client) -> Result<Message, Refusal> {
        let (config, acceptance) =
            self.resolve(&task.goal, &task.config, &task.acceptance, client)?;
        let follows = self.followed(task.follows.as_deref())?;
        let reader = self.database.reader().map_err(internal)?;
        // The tools its own configuration needs, as `resolve` read them (sixteenth independent
        // review): a brief is refused only when submitting the task would be.
        crate::brief::compose(
            &reader,
            self.workspace,
            self.now(),
            &self.tools_for(&config.tools)?,
            crate::brief::Task {
                goal: &task.goal,
                config: &config,
                acceptance: &acceptance,
                deadline_at_ms: task.deadline_at_ms,
                follows: follows.map(|run| run.to_string()),
            },
        )
        .map(|briefed| Message::TaskBriefed(Box::new(briefed)))
    }

    /// The full pin of a provider model a task names: both must exist and be enabled now, and
    /// the model's profile must satisfy the run's required capabilities (§5.3, gate Q18).
    fn pin(&self, choice: &ModelPin, requires: &[String]) -> Result<ModelPin, Refusal> {
        let mut required = Vec::new();
        for name in requires {
            required.push(Capability::parse(name).ok_or_else(|| {
                let known: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
                invalid(format!(
                    "unknown capability `{name}`; known: {}",
                    known.join(", ")
                ))
            })?);
        }
        let reader = self.database.reader().map_err(internal)?;
        let provider = ledger::provider(&reader, &choice.provider)
            .map_err(ledger_refusal)?
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no provider `{}`", choice.provider),
                )
            })?;
        if !provider.enabled {
            return Err((
                ErrorCode::Conflict,
                format!("the provider `{}` is disabled", provider.id),
            ));
        }
        let profile = ledger::model_profile(&reader, &provider.id, &choice.model)
            .map_err(ledger_refusal)?
            .filter(|profile| profile.enabled)
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!(
                        "the model `{}` is not enabled for `{}`",
                        choice.model, provider.id
                    ),
                )
            })?;
        satisfies(&profile.capabilities, &required).map_err(|reason| {
            (
                ErrorCode::Refused,
                format!(
                    "the model `{}` of `{}` cannot be assigned: {reason}; qualify it in \
                     Connections, Models, or with `ctl model qualify {} {}`",
                    profile.model_id, provider.id, provider.id, profile.model_id
                ),
            )
        })?;
        let adapter = adapter_for(&provider.protocol)
            .ok_or_else(|| internal(format!("unknown protocol `{}`", provider.protocol)))?;
        Ok(ModelPin {
            provider: provider.id,
            model: profile.model_id,
            protocol: Some(provider.protocol),
            adapter_version: Some(adapter.version().to_string()),
            profile_version: Some(profile.version),
            // M5 T5.5 (external audit F5): the run keeps the window it was created with.
            context_window: profile.context_window,
        })
    }

    fn add_provider(&self, add: &ProviderAdd) -> Result<Message, Refusal> {
        check_provider_id(&add.provider_id).map_err(invalid)?;
        if adapter_for(&add.protocol).is_none() {
            return Err(invalid(format!(
                "unknown protocol family `{}`; this build has: {}",
                add.protocol,
                FAMILIES.join(", ")
            )));
        }
        let auth = ProviderAuth::parse(&add.auth)
            .ok_or_else(|| invalid("auth must be `none`, `bearer` or `x-api-key`"))?;
        if let Some(reference) = &add.credential_ref {
            check_credential_ref(reference).map_err(invalid)?;
        }
        let locality = match &add.locality {
            None => None,
            Some(name) => Some(
                Locality::parse(name)
                    .ok_or_else(|| invalid("locality must be `LOCAL`, `LAN` or `REMOTE`"))?,
            ),
        };
        egress_rules_for(&add.base_url, locality).map_err(invalid)?;
        ledger::add_provider(
            &self.database,
            self.workspace,
            NewProvider {
                id: add.provider_id.clone(),
                protocol: add.protocol.clone(),
                base_url: add.base_url.clone(),
                auth,
                credential_ref: add.credential_ref.clone(),
                locality,
            },
            event(),
            self.now(),
        )
        .map_err(ledger_refusal)?;
        Ok(Message::ProviderAdded(ProviderAdded {
            provider_id: add.provider_id.clone(),
        }))
    }

    /// A provider as clients see it: its record, and each model with its qualification and a
    /// paused qualification. It names the provider's key, never holds it.
    fn provider_view(
        &self,
        reader: &delego_storage::rusqlite::Connection,
        provider: ledger::ProviderRecord,
    ) -> Result<ProviderView, Refusal> {
        let adapter_version = adapter_for(&provider.protocol).map(|a| a.version().to_string());
        let mut models = Vec::new();
        for profile in ledger::model_profiles(reader, &provider.id).map_err(ledger_refusal)? {
            let paused = adapter_version.as_deref().and_then(|version| {
                self.paused_qualification(reader, &provider.id, &profile.model_id, version)
            });
            models.push(ModelView {
                model_id: profile.model_id,
                enabled: profile.enabled,
                profile_version: profile.version,
                adapter_version: profile.adapter_version,
                // An unqualified profile stores no capabilities: shown as none (`null`).
                qualification: match profile.capabilities {
                    Value::Object(fields) if fields.is_empty() => Value::Null,
                    other => other,
                },
                paused,
                context_window: profile.context_window,
            });
        }
        Ok(ProviderView {
            provider_id: provider.id,
            protocol: provider.protocol,
            base_url: provider.base_url,
            auth: provider.auth.as_str().to_string(),
            credential_ref: provider.credential_ref,
            locality: provider.locality.map(|l| l.as_str().to_string()),
            enabled: provider.enabled,
            models,
        })
    }

    fn list_providers(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let mut providers = Vec::new();
        for provider in ledger::providers(&reader).map_err(ledger_refusal)? {
            providers.push(self.provider_view(&reader, provider)?);
        }
        Ok(Message::ProviderListing(ProviderListing {
            providers,
            protocols: FAMILIES.iter().map(|family| family.to_string()).collect(),
        }))
    }

    /// One provider's record (T3.8): what the shell reads before it asks for that provider's key.
    fn get_provider(&self, get: &ProviderGet) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let provider = ledger::provider(&reader, &get.provider_id)
            .map_err(ledger_refusal)?
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no provider `{}`", get.provider_id),
                )
            })?;
        Ok(Message::ProviderState(
            self.provider_view(&reader, provider)?,
        ))
    }

    /// Enabling a provider queues again every run that waited for an unavailable provider;
    /// each checks its own provider again and waits again if it is still unavailable.
    /// Removes a provider (M5 T5.20): gone for use and for good, its record kept
    /// (`ledger::remove_provider`), then its key deleted from Credential Manager, confirmed by
    /// reading it back (T5.2). Removing narrows where data may go: no native confirmation.
    fn remove_provider(&self, remove: &ProviderRemove) -> Result<Message, Refusal> {
        let removed = ledger::remove_provider(
            &self.database,
            self.workspace,
            &remove.provider_id,
            event(),
            self.now(),
        )
        .map_err(ledger_refusal)?;
        let (key_deleted, key_problem) = match &removed.credential_ref {
            None => (false, None),
            Some(name) => match self
                .credentials
                .delete(&delego_secrets::CredentialRef::new(name.clone()))
            {
                Ok(deleted) => (deleted, None),
                Err(error) => {
                    tracing::warn!(%error, provider = %removed.id, "a provider's key was not deleted");
                    (false, Some(error.to_string()))
                }
            },
        };
        Ok(Message::ProviderRemoved(ProviderRemoved {
            provider_id: removed.id,
            key_deleted,
            key_problem,
        }))
    }

    fn set_provider_enabled(&self, set: &ProviderSetEnabled) -> Result<Message, Refusal> {
        ledger::set_provider_enabled(
            &self.database,
            self.workspace,
            &set.provider_id,
            set.enabled,
            event(),
            self.now(),
        )
        .map_err(ledger_refusal)?;
        let mut requeued_runs = Vec::new();
        if set.enabled {
            let reader = self.database.reader().map_err(internal)?;
            let waiting = ledger::runs_waiting(&reader, WaitingReason::ProviderUnavailable)
                .map_err(ledger_refusal)?;
            drop(reader);
            for text in waiting {
                ledger::requeue(&self.database, run_id(&text)?, event(), self.now())
                    .map_err(ledger_refusal)?;
                requeued_runs.push(text);
            }
            if !requeued_runs.is_empty() {
                self.wake.notify_one();
            }
        }
        Ok(Message::ProviderUpdated(ProviderUpdated {
            provider_id: set.provider_id.clone(),
            enabled: set.enabled,
            requeued_runs,
        }))
    }

    /// The provider's key was entered (again) on this computer (M7 T7.4; Silviu, 8 Dec 2026):
    /// the runs pinned to it that wait for an unavailable provider are queued again. Each makes
    /// its model call once more and waits again if the key is still missing or refused. A
    /// disabled provider's runs stay waiting: enabling it queues them.
    fn resume_provider(&self, resume: &ProviderResume) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let provider = ledger::provider(&reader, &resume.provider_id)
            .map_err(ledger_refusal)?
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no provider `{}`", resume.provider_id),
                )
            })?;
        let mut pinned = Vec::new();
        if provider.enabled {
            for text in ledger::runs_waiting(&reader, WaitingReason::ProviderUnavailable)
                .map_err(ledger_refusal)?
            {
                let id = run_id(&text)?;
                let record = ledger::run(&reader, id).map_err(ledger_refusal)?;
                if record.is_some_and(|run| {
                    run.pinned_config["model"]["provider"] == provider.id.as_str()
                }) {
                    pinned.push((id, text));
                }
            }
        }
        drop(reader);
        let mut requeued_runs = Vec::new();
        for (id, text) in pinned {
            ledger::requeue(&self.database, id, event(), self.now()).map_err(ledger_refusal)?;
            requeued_runs.push(text);
        }
        if !requeued_runs.is_empty() {
            self.wake.notify_one();
        }
        Ok(Message::ProviderResumed(ProviderResumed {
            provider_id: provider.id,
            requeued_runs,
        }))
    }

    /// Which keys and tokens Delego needs, and whether each is stored on this computer (M7 T7.4):
    /// every provider with a key, then every account, each by name. After a restore on another
    /// computer none is (keys are never in a backup). Only names: a value read to check it is
    /// dropped at once.
    fn list_credentials(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let mut providers = ledger::providers(&reader).map_err(ledger_refusal)?;
        providers.sort_by(|a, b| a.id.cmp(&b.id));
        let mut accounts: Vec<_> = ledger::accounts(&reader)
            .map_err(ledger_refusal)?
            .into_iter()
            .filter(|account| account.removed_at.is_none())
            .collect();
        accounts.sort_by(|a, b| a.name.cmp(&b.name));
        drop(reader);
        let mut credentials = Vec::new();
        for provider in providers {
            if let Some(reference) = provider.credential_ref {
                credentials.push(CredentialView {
                    kind: "PROVIDER".to_string(),
                    status: self.credential_status(&reference),
                    name: provider.id.clone(),
                    id: provider.id,
                    credential_ref: reference,
                });
            }
        }
        for account in accounts {
            credentials.push(CredentialView {
                kind: "ACCOUNT".to_string(),
                status: self.credential_status(&account.credential_ref),
                id: account.id,
                name: account.name,
                credential_ref: account.credential_ref,
            });
        }
        Ok(Message::CredentialListing(CredentialListing {
            credentials,
        }))
    }

    /// `STORED`, `MISSING` or `UNREADABLE`, from one read of Credential Manager (the window asks
    /// every few seconds, so without the retries a run's resolve makes); the value is dropped at
    /// once, never kept or sent.
    fn credential_status(&self, reference: &str) -> String {
        match delego_win::credentials::read_credential(reference) {
            Ok(Some(_)) => "STORED",
            Ok(None) => "MISSING",
            Err(_) => "UNREADABLE",
        }
        .to_string()
    }

    fn enable_model(&self, enable: &ModelEnable) -> Result<Message, Refusal> {
        if enable.model_id.chars().any(char::is_control) || enable.model_id.len() > 256 {
            return Err(invalid(
                "model id: at most 256 characters, no control characters",
            ));
        }
        let reader = self.database.reader().map_err(internal)?;
        let provider = ledger::provider(&reader, &enable.provider_id)
            .map_err(ledger_refusal)?
            .ok_or_else(|| {
                (
                    ErrorCode::NotFound,
                    format!("no provider `{}`", enable.provider_id),
                )
            })?;
        drop(reader);
        let adapter = adapter_for(&provider.protocol)
            .ok_or_else(|| internal(format!("unknown protocol `{}`", provider.protocol)))?;
        if let Some(window) = enable.context_window
            && !(MIN_CONTEXT_WINDOW..=MAX_CONTEXT_WINDOW).contains(&window)
        {
            return Err(invalid(format!(
                "context window: {MIN_CONTEXT_WINDOW} to {MAX_CONTEXT_WINDOW} tokens, as the \
                 provider documents it"
            )));
        }
        let profile = ledger::enable_model(
            &self.database,
            self.workspace,
            &provider.id,
            &enable.model_id,
            adapter.version(),
            enable.context_window,
            event(),
            self.now(),
        )
        .map_err(ledger_refusal)?;
        Ok(Message::ModelEnabled(ModelEnabled {
            provider_id: profile.provider_id,
            model_id: profile.model_id,
            profile_version: profile.version,
            adapter_version: profile.adapter_version,
        }))
    }

    /// One short call to a provider's model, enabled or not yet. The database is read before the
    /// call and not touched while it runs.
    /// One `GET` to the provider for the models it lists, holding no database transaction while
    /// it waits; listing enables nothing.
    async fn list_models(&self, ask: &ProviderModels) -> Message {
        let found =
            self.database.reader().map_err(internal).and_then(|reader| {
                ledger::provider(&reader, &ask.provider_id).map_err(ledger_refusal)
            });
        let provider = match found {
            Ok(Some(provider)) => provider,
            Ok(None) => {
                return Message::Error(ErrorBody {
                    code: ErrorCode::NotFound,
                    message: format!("no provider `{}`", ask.provider_id),
                });
            }
            Err((code, message)) => return Message::Error(ErrorBody { code, message }),
        };
        let mut listed = ProviderModelList {
            provider_id: ask.provider_id.clone(),
            models: Vec::new(),
            error: None,
        };
        // The model id is not used to list; the gateway needs one.
        match gateway_for(&provider, "-", self.credentials.clone()) {
            Ok(gateway) => match gateway.list_models().await {
                Ok(models) => listed.models = models,
                Err(error) => listed.error = Some(format!("{error:?}")),
            },
            Err(reason) => listed.error = Some(reason),
        }
        Message::ProviderModelList(listed)
    }

    async fn test_provider(&self, test: &ProviderTest) -> Message {
        let found = self.database.reader().map_err(internal).and_then(|reader| {
            ledger::provider(&reader, &test.provider_id).map_err(ledger_refusal)
        });
        let provider = match found {
            Ok(Some(provider)) => provider,
            Ok(None) => {
                return Message::Error(ErrorBody {
                    code: ErrorCode::NotFound,
                    message: format!("no provider `{}`", test.provider_id),
                });
            }
            Err((code, message)) => return Message::Error(ErrorBody { code, message }),
        };
        let mut tested = ProviderTested {
            provider_id: test.provider_id.clone(),
            model_id: test.model_id.clone(),
            ok: false,
            answer: None,
            reported_model: None,
            connected: None,
            locality: None,
            streamed: None,
            error: None,
        };
        let gateway = match gateway_for(&provider, &test.model_id, self.credentials.clone()) {
            Ok(gateway) => gateway,
            Err(reason) => {
                tested.error = Some(reason);
                return Message::ProviderTested(tested);
            }
        };
        match gateway.complete(&echo_request()).await {
            Ok(reply) => {
                tested.reported_model = reply.reported_model.clone();
                tested.connected = Some(reply.connected.to_string());
                tested.locality = Some(reply.locality.as_str().to_string());
                tested.streamed = Some(reply.streamed);
                match assemble(&reply.events) {
                    Ok(response) => {
                        tested.ok = true;
                        tested.answer = Some(response.text.chars().take(MAX_TEST_ANSWER).collect());
                    }
                    Err(error) => tested.error = Some(format!("{error:?}")),
                }
            }
            Err(error) => tested.error = Some(format!("{error:?}")),
        }
        Message::ProviderTested(tested)
    }

    /// Runs the qualification scenarios live against an enabled or disabled model with a
    /// profile, stores the report and raises the profile version. Provider trouble stops it
    /// and records nothing. The database is not touched while the calls run.
    /// A paused qualification as the provider list shows it (T3.7): how far it got and until
    /// when it can be continued, if `kept_progress` would continue it. Reading discards nothing.
    fn paused_qualification(
        &self,
        reader: &delego_storage::rusqlite::Connection,
        provider_id: &str,
        model_id: &str,
        adapter_version: &str,
    ) -> Option<QualificationPause> {
        let kept = ledger::qualification_progress(reader, provider_id, model_id).ok()??;
        let started = kept.started_at.unix_millis();
        let fresh = self.now().unix_millis() - started < KEPT_PROGRESS_MAX_AGE_MS;
        if !fresh || kept.adapter_version != adapter_version {
            return None;
        }
        let progress = Progress::from_json(&kept.progress).ok()?;
        Some(QualificationPause {
            calls_done: u32::try_from(progress.calls_done()).unwrap_or(u32::MAX),
            calls_planned: u32::try_from(Plan::full().calls().len()).unwrap_or(u32::MAX),
            started_at_ms: started,
            continue_until_ms: started + KEPT_PROGRESS_MAX_AGE_MS,
        })
    }

    /// The kept progress of a full qualification, if it may be continued: same adapter version,
    /// begun less than seven days ago. Anything else is discarded.
    fn kept_progress(
        &self,
        provider_id: &str,
        model_id: &str,
        adapter_version: &str,
    ) -> Option<(Progress, Timestamp)> {
        const MAX_AGE_MS: i64 = KEPT_PROGRESS_MAX_AGE_MS;
        let reader = self.database.reader().ok()?;
        let kept = ledger::qualification_progress(&reader, provider_id, model_id).ok()??;
        let fresh = self.now().unix_millis() - kept.started_at.unix_millis() < MAX_AGE_MS;
        match Progress::from_json(&kept.progress) {
            Ok(progress) if fresh && kept.adapter_version == adapter_version => {
                Some((progress, kept.started_at))
            }
            _ => {
                let _ = ledger::clear_qualification_progress(&self.database, provider_id, model_id);
                None
            }
        }
    }

    /// A full qualification that continues from its kept progress and keeps it after every
    /// completed run, holding no database transaction while a call waits.
    async fn qualify_kept(
        &self,
        ask: &ModelQualify,
        gateway: &delego_models::gateway::HttpGateway,
        plan: &Plan,
        pause: Duration,
        adapter_version: &str,
    ) -> Result<delego_models::qualification::Report, QualificationError> {
        let (mut progress, started_at) = self
            .kept_progress(&ask.provider_id, &ask.model_id, adapter_version)
            .unwrap_or_else(|| (Progress::default(), self.now()));
        let database = self.database.clone();
        let (provider_id, model_id) = (ask.provider_id.clone(), ask.model_id.clone());
        let adapter_version = adapter_version.to_string();
        let mut save = move |progress: &Progress| {
            let kept = ledger::QualificationProgress {
                adapter_version: adapter_version.clone(),
                progress: progress.to_json(),
                started_at,
            };
            let now = Timestamp::from_unix_millis(SystemClock.now().unix_millis());
            if let Err(error) =
                ledger::save_qualification_progress(&database, &provider_id, &model_id, &kept, now)
            {
                tracing::error!(%error, "qualification progress not kept");
            }
        };
        qualify_from(gateway, plan, pause, &mut progress, &mut save).await
    }

    async fn qualify_model(&self, ask: &ModelQualify) -> Message {
        let refuse = |code, message: String| Message::Error(ErrorBody { code, message });
        let plan = match ask.runs {
            None => Plan::full(),
            Some(runs @ 1..=100) => Plan::each(runs),
            Some(_) => return refuse(ErrorCode::InvalidBody, "runs: 1 to 100".to_string()),
        };
        let found = self.database.reader().map_err(internal).and_then(|reader| {
            let provider = ledger::provider(&reader, &ask.provider_id).map_err(ledger_refusal)?;
            let profile = ledger::model_profile(&reader, &ask.provider_id, &ask.model_id)
                .map_err(ledger_refusal)?;
            Ok((provider, profile))
        });
        let provider = match found {
            Ok((Some(provider), Some(_))) => provider,
            Ok(_) => {
                return refuse(
                    ErrorCode::NotFound,
                    format!(
                        "no model `{}` of `{}`: enable it first",
                        ask.model_id, ask.provider_id
                    ),
                );
            }
            Err((code, message)) => return refuse(code, message),
        };
        let gateway = match gateway_for(&provider, &ask.model_id, self.credentials.clone()) {
            Ok(gateway) => gateway,
            Err(reason) => return refuse(ErrorCode::Conflict, reason),
        };
        let pause = Duration::from_millis(ask.pause_ms.unwrap_or(0).min(60_000));
        let adapter_version = adapter_for(&provider.protocol)
            .map(|adapter| adapter.version())
            .unwrap_or("")
            .to_string();
        let result = if ask.runs.is_some() {
            // A smoke run is one session; it neither uses nor touches kept progress.
            qualify(&gateway, &plan, pause).await
        } else {
            self.qualify_kept(ask, &gateway, &plan, pause, &adapter_version)
                .await
        };
        let mut report = match result {
            Ok(report) => report.to_json(),
            Err(QualificationError::Unavailable(reason)) if ask.runs.is_some() => {
                return refuse(
                    ErrorCode::Conflict,
                    format!("qualification stopped, nothing recorded: {reason}"),
                );
            }
            Err(QualificationError::Unavailable(reason)) => {
                let done = self
                    .kept_progress(&ask.provider_id, &ask.model_id, &adapter_version)
                    .map_or(0, |(progress, _)| progress.calls_done());
                return refuse(
                    ErrorCode::Conflict,
                    format!(
                        "qualification paused after {done} of {} calls, kept: {reason}; run `ctl model qualify {} {}` again later to continue (a daily quota resets the next day)",
                        plan.calls().len(),
                        ask.provider_id,
                        ask.model_id
                    ),
                );
            }
            Err(QualificationError::IdentityChanged { before, now }) => {
                let _ = ledger::clear_qualification_progress(
                    &self.database,
                    &ask.provider_id,
                    &ask.model_id,
                );
                return refuse(
                    ErrorCode::Conflict,
                    format!(
                        "the model answered as `{now}`, not `{before}` as when this qualification began: its progress is discarded; qualify again"
                    ),
                );
            }
        };
        report["protocol"] = Value::from(provider.protocol.clone());
        report["adapter_version"] = Value::from(
            adapter_for(&provider.protocol)
                .map(|adapter| adapter.version())
                .unwrap_or(""),
        );
        match ledger::record_qualification(
            &self.database,
            &ask.provider_id,
            &ask.model_id,
            &report,
            event(),
            self.now(),
        ) {
            Ok(profile) => Message::ModelQualified(ModelQualified {
                provider_id: profile.provider_id,
                model_id: profile.model_id,
                profile_version: profile.version,
                report,
            }),
            Err(error) => {
                let (code, message) = ledger_refusal(error);
                refuse(code, message)
            }
        }
    }

    fn run_state(&self, text: &str) -> Result<Message, Refusal> {
        let run = run_id(text)?;
        let reader = self.database.reader().map_err(internal)?;
        let record = ledger::run(&reader, run)
            .map_err(ledger_refusal)?
            .ok_or_else(|| (ErrorCode::NotFound, format!("no run `{text}`")))?;
        let kinds = [
            "run.waiting",
            "run.succeeded",
            "run.failed",
            "run.cancelled",
            "run.expired",
        ];
        let detail = ledger::last_stream_event(&reader, &StreamId::Run(run), &kinds)
            .map_err(ledger_refusal)?
            .and_then(|(_, _, payload)| payload)
            .unwrap_or(Value::Null);
        let pinned = pinned_view(&record.pinned_config);
        let follows = ledger::follows(&reader, run).map_err(ledger_refusal)?;
        let follow_ups = ledger::follow_ups(&reader, run).map_err(ledger_refusal)?;
        // M7 T7.9: its content may have been deleted under retention; the page says when.
        let content_deleted = ledger::retention::content_deleted(&reader, &StreamId::Run(run))
            .map_err(ledger_refusal)?
            .map(|deleted| delego_protocol::ContentDeletedView {
                deleted_at_ms: deleted.deleted_at.unix_millis(),
                rule_days: deleted.rule_days,
            });
        Ok(Message::RunState(RunState {
            run_id: record.id,
            goal: record.goal,
            pinned,
            status: record.status.as_str().to_string(),
            waiting_reason: record
                .waiting_reason
                .map(|reason| reason.as_str().to_string()),
            cancel_requested: record.cancel_requested,
            detail,
            follows,
            follow_ups,
            content_deleted,
        }))
    }

    /// Every unfinished run and the latest finished ones, newest first (T3.3).
    fn list_runs(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let runs = ledger::recent_runs(&reader, LISTED_FINISHED_RUNS)
            .map_err(ledger_refusal)?
            .into_iter()
            .map(|run| RunSummary {
                run_id: run.id,
                goal: run.goal,
                status: run.status.as_str().to_string(),
                waiting_reason: run.waiting_reason.map(|reason| reason.as_str().to_string()),
                cancel_requested: run.cancel_requested,
                created_at_ms: run.created_at.unix_millis(),
                follows: run.follows,
                phase: run.phase.as_str().to_string(),
                last_event_kind: run.last_event_kind,
                last_activity_at_ms: run.last_activity_at.map(Timestamp::unix_millis),
                model_calls: run.model_calls,
                tool_calls: run.tool_calls,
                model_call_limit: run.model_call_limit,
                tool_call_limit: run.tool_call_limit,
                skill_id: run.skill_id,
            })
            .collect();
        Ok(Message::RunListing(RunListing { runs }))
    }

    fn cancel(&self, text: &str) -> Result<Message, Refusal> {
        let run = run_id(text)?;
        ledger::request_cancel(&self.database, run, event(), self.now()).map_err(ledger_refusal)?;
        self.wake.notify_one();
        Ok(Message::RunCancelRequested(RunCancelRequested {
            run_id: run.to_string(),
        }))
    }

    /// The workspace's watchlist (T3.6b): a display preference, which grants nothing.
    fn watchlist(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let items = ledger::watchlist(&reader, self.workspace)
            .map_err(ledger_refusal)?
            .into_iter()
            .map(|item| WatchedItem {
                kind: item.kind,
                id: item.id,
            })
            .collect();
        Ok(Message::WatchlistState(WatchlistState { items }))
    }

    fn set_watchlist(&self, set: &WatchlistSet) -> Result<Message, Refusal> {
        let items: Vec<ledger::WatchItem> = set
            .items
            .iter()
            .map(|item| ledger::WatchItem {
                kind: item.kind.clone(),
                id: item.id.clone(),
            })
            .collect();
        ledger::check_watchlist(&items).map_err(invalid)?;
        ledger::set_watchlist(&self.database, self.workspace, items, self.now())
            .map_err(ledger_refusal)?;
        self.watchlist()
    }

    /// The person's answer to the question a waiting run asked. The ledger accepts it only for
    /// the question the run waits on, once; the worker then goes on with it.
    fn answer(&self, answer: &RunAnswer) -> Result<Message, Refusal> {
        let run = run_id(&answer.run_id)?;
        if answer.step_key.is_empty()
            || answer.step_key.len() > 256
            || answer.step_key.chars().any(char::is_control)
        {
            return Err((
                ErrorCode::InvalidBody,
                "step key: 1 to 256 characters, no control characters".to_string(),
            ));
        }
        let text = &answer.answer;
        if text.trim().is_empty()
            || text.chars().count() > MAX_ANSWER_CHARS
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err((
                ErrorCode::InvalidBody,
                format!(
                    "answer: 1 to {MAX_ANSWER_CHARS} characters, no control characters except line breaks and tabs"
                ),
            ));
        }
        ledger::provide_input(
            &self.database,
            run,
            &answer.step_key,
            text,
            event(),
            self.now(),
        )
        .map_err(ledger_refusal)?;
        self.wake.notify_one();
        Ok(Message::RunAnswered(RunAnswered {
            run_id: run.to_string(),
        }))
    }

    fn pending(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        // The queue stays readable while the tool servers' tools cannot be read, so the person
        // can still deny or approve each action; no permission for any question is offered
        // then, as it needs the tool as it is now (and deciding with one is refused).
        let tools = self.tools_or_builtins();
        // M7 T7.8: whether each action's tool is still the tool it was asked for. Said only when
        // every tool, the tool servers' too, could be read.
        let tools_now = self.tools_now().ok();
        let mut approvals = Vec::new();
        for pending in ledger::pending_approvals(&reader, self.now()).map_err(ledger_refusal)? {
            let data_class = self.run_data_class(&reader, &pending.run_id)?;
            let any_question = crate::grants::offers_any_question(
                &pending.subject,
                data_class,
                pending.subject["tool"]
                    .as_str()
                    .and_then(|tool| tools.get(tool)),
            );
            let connection_name = connection_name(&reader, &pending.subject);
            let needs_new_approval = tools_now.as_ref().and_then(|tools| {
                let tool = pending.subject["tool"].as_str()?;
                crate::grants::needs_new_approval(&pending.subject, tools.get(tool))
            });
            approvals.push(ApprovalView {
                approval_id: pending.approval_id,
                digest: pending.digest,
                reason: pending.reason,
                run_id: pending.run_id,
                operation_id: pending.operation_id,
                expires_at_ms: pending.expires_at.unix_millis(),
                subject: pending.subject,
                any_question,
                connection_name,
                needs_new_approval,
            });
        }
        Ok(Message::ApprovalPending(ApprovalPending { approvals }))
    }

    /// Refuses to approve `approval_id` when its tool is no longer the tool it was asked for
    /// (M7 T7.8, `crate::grants::needs_new_approval`). When the tool servers' tools cannot be
    /// read, nothing is refused here: the dispatcher still refuses a changed tool.
    fn refuse_a_changed_tool(&self, approval_id: &str) -> Result<(), Refusal> {
        let Ok(tools) = self.tools_now() else {
            return Ok(());
        };
        let reader = self.database.reader().map_err(internal)?;
        let pending = ledger::pending_approvals(&reader, self.now()).map_err(ledger_refusal)?;
        let Some(pending) = pending
            .into_iter()
            .find(|pending| pending.approval_id == approval_id)
        else {
            return Ok(());
        };
        let Some(tool) = pending.subject["tool"].as_str() else {
            return Ok(());
        };
        match crate::grants::needs_new_approval(&pending.subject, tools.get(tool)) {
            Some(why) => Err((ErrorCode::Conflict, why)),
            None => Ok(()),
        }
    }

    /// The data class a run was pinned with.
    fn run_data_class(
        &self,
        reader: &delego_storage::rusqlite::Connection,
        run: &str,
    ) -> Result<delego_domain::DataClass, Refusal> {
        let record = ledger::run(reader, run_id(run)?)
            .map_err(ledger_refusal)?
            .ok_or_else(|| (ErrorCode::NotFound, format!("no run `{run}`")))?;
        record.pinned_config["data_class"]
            .as_str()
            .and_then(delego_domain::DataClass::parse)
            .ok_or_else(|| internal("the run's data class"))
    }

    /// Records the user's decision on an approval, if `crate::approvals::may_decide` allows it:
    /// from the desktop, an approval only with the native confirmation of its own digest, a
    /// denial always; from `ctl`, only in development builds (ADR-012, M3 T3.4).
    fn decide(
        &self,
        decide: &delego_protocol::ApprovalDecide,
        client: Client,
    ) -> Result<Message, Refusal> {
        use delego_policy::ApprovalDecision;
        use delego_protocol::{ApprovalAnswer, ApprovalDecided};
        let not_found = || {
            (
                ErrorCode::NotFound,
                format!("no approval `{}`", decide.approval_id),
            )
        };
        let approval: delego_domain::ApprovalId =
            decide.approval_id.parse().map_err(|_| not_found())?;
        let reader = self.database.reader().map_err(internal)?;
        let state = ledger::approval_state(&reader, approval)
            .map_err(ledger_refusal)?
            .ok_or_else(not_found)?;
        drop(reader);
        let answer = match decide.decision {
            ApprovalAnswer::Approve => Answer::Approve,
            ApprovalAnswer::Deny => Answer::Deny,
        };
        // M5 T5.17: a standing grant made with the approval, from the approval's own record,
        // checked before anything is decided. It comes only with an approval, which only the
        // desktop's native confirmation completes (or ctl in development builds).
        if decide.grant_scope.is_some() && decide.grant_days.is_none() {
            return Err(invalid(
                "what a standing permission fixes comes only with its days (grant_days)",
            ));
        }
        let grant = match decide.grant_days {
            None => None,
            Some(_) if answer == Answer::Deny => {
                return Err(invalid(
                    "a standing permission comes only with an approval, never with a denial",
                ));
            }
            Some(days) => {
                let reader = self.database.reader().map_err(internal)?;
                let pending = ledger::pending_approvals(&reader, self.now())
                    .map_err(ledger_refusal)?
                    .into_iter()
                    .find(|pending| pending.approval_id == decide.approval_id)
                    .ok_or_else(not_found)?;
                let data_class = self.run_data_class(&reader, &pending.run_id)?;
                // Checked, answered and granted in separate transactions: no review or removal
                // falls between them, as Core handles those and this decision one at a time on
                // its single thread. A review before it withdraws the approval; one after it
                // ends the grant (eighth independent review, 30 Nov 2026).
                let tools = self.tools_now()?;
                let tool_now = pending.subject["tool"]
                    .as_str()
                    .and_then(|tool| tools.get(tool));
                if !crate::grants::same_tool_now(&pending.subject, tool_now) {
                    return Err((
                        ErrorCode::Conflict,
                        "this tool changed since the action was asked for: no standing \
                         permission is made from it; approve the action alone, or let the task \
                         ask again"
                            .to_string(),
                    ));
                }
                // M5 T5.12: offered exactly as `approval.pending` says, from Core's own record.
                let any_question = crate::grants::offers_any_question(
                    &pending.subject,
                    data_class,
                    pending.subject["tool"]
                        .as_str()
                        .and_then(|tool| tools.get(tool)),
                );
                Some(crate::grants::from_approval(
                    &pending.subject,
                    self.workspace,
                    data_class,
                    days,
                    decide
                        .grant_scope
                        .unwrap_or(delego_protocol::GrantScope::SameAction),
                    any_question,
                    self.now(),
                )?)
            }
        };
        // M7 T7.8: an action whose tool changed since it was asked for (an update, say) is not
        // approved: the dispatcher would refuse it as changed, so the approval would be used for
        // nothing. The approval stays pending, for its digest, until it is denied; the window
        // says why (`approval.pending`'s `needs_new_approval`). Checked before the native
        // confirmation is asked for, so none is shown for it.
        if answer == Answer::Approve {
            self.refuse_a_changed_tool(&decide.approval_id)?;
        }
        may_decide(
            client,
            answer,
            decide.confirmed_digest.as_deref(),
            &state.digest,
            cfg!(feature = "dev-approvals"),
        )
        .map_err(|reason| (ErrorCode::Refused, reason))?;
        let run: RunId = state
            .run_id
            .parse()
            .map_err(|_| internal("stored run id"))?;
        let decision = match answer {
            Answer::Approve => ApprovalDecision::Approved,
            Answer::Deny => ApprovalDecision::Denied,
        };
        // A denial needs no native confirmation, so it is recorded as the window's own unless
        // one was shown; `may_decide` let no approval through without it (M9 T9.10).
        let approver = match client {
            Client::Desktop if decide.confirmed_digest.is_none() => "desktop",
            Client::Desktop => "desktop (native confirmation)",
            Client::Engine => "ctl (dev-approvals)",
        };
        delego_runtime::answer_approval(
            &self.database,
            run,
            approval,
            decision,
            approver,
            self.now(),
        )
        .map_err(|error| match error {
            delego_runtime::EngineError::Ledger(error) => ledger_refusal(error),
            other => internal(other),
        })?;
        self.wake.notify_one();
        // The grant is recorded after the approval, never before: should recording it fail, the
        // action is approved and no standing permission exists, never a permission without the
        // approval it came with. The answer then says exactly that.
        let grant_id = match grant {
            None => None,
            Some(grant) => {
                let id = grant.id.to_string();
                ledger::insert_grant(&self.database, grant, event(), self.now()).map_err(
                    |error| {
                        internal(format!(
                            "the action is approved, but its standing permission was not \
                             recorded ({error}); the same action will ask again"
                        ))
                    },
                )?;
                Some(id)
            }
        };
        Ok(Message::ApprovalDecided(ApprovalDecided {
            approval_id: decide.approval_id.clone(),
            decision: decide.decision,
            grant_id,
        }))
    }

    /// The run's acceptance by code (`delego_skills::acceptance`) and its event chain. Refused
    /// for a run whose content was deleted under retention (M7 T7.9): what the check reads is
    /// gone, so it would find problems that were not there; its summary says how it ended.
    fn check_run(&self, text: &str) -> Result<Message, Refusal> {
        let id = run_id(text)?;
        let reader = self.database.reader().map_err(internal)?;
        if let Some(deleted) = ledger::retention::content_deleted(&reader, &StreamId::Run(id))
            .map_err(ledger_refusal)?
        {
            return Err((
                ErrorCode::Conflict,
                format!(
                    "run `{text}`'s content was deleted under retention ({} days after it ended): \
                     its check by code can no longer be run; its summary says how it ended",
                    deleted.rule_days
                ),
            ));
        }
        let mut problems = delego_skills::acceptance::check_run(
            &reader,
            &self.data,
            text,
            &delego_tools::builtin::RecordedGraph,
        )
        .map_err(|reason| (ErrorCode::NotFound, reason))?;
        let chain = ledger::verify_chain(&reader, &StreamId::Run(id)).map_err(ledger_refusal)?;
        if chain.events == 0 {
            problems.push("no events in the run's stream".to_string());
        }
        if let Some(link) = chain.broken {
            problems.push(format!(
                "event chain broken at seq {}: {}",
                link.seq, link.reason
            ));
        }
        Ok(Message::RunChecked(RunChecked {
            run_id: text.to_string(),
            passed: problems.is_empty(),
            problems,
        }))
    }

    fn verify(&self, verify: &delego_protocol::EventsVerify) -> Result<Message, Refusal> {
        let stream = verify.stream.as_str();
        let reader = self.database.reader().map_err(internal)?;
        // M6 T6.1: a plan run of this workspace has a stream of its own; any other id is a run's.
        let plan_run = stream
            .parse::<delego_domain::PlanRunId>()
            .ok()
            .map(|id| ledger::plan_run(&reader, self.workspace, id).map(|found| found.map(|_| id)))
            .transpose()
            .map_err(ledger_refusal)?
            .flatten();
        let stream_id = match plan_run {
            Some(id) => StreamId::Plan(id),
            None => StreamId::Run(run_id(stream)?),
        };
        let check = ledger::verify_chain(&reader, &stream_id).map_err(ledger_refusal)?;
        if check.events == 0 {
            return Err((
                ErrorCode::NotFound,
                format!("no events in stream `{stream}`"),
            ));
        }
        let mut broken = check
            .broken
            .map(|link| format!("seq {}: {}", link.seq, link.reason));
        // M7 T7.10: a head kept elsewhere (a run bundle exported earlier) reveals what the chain
        // alone cannot, its newest events cut off; checked once the chain itself holds.
        if let Some(head) = &verify.head
            && broken.is_none()
        {
            broken = crate::bundle::head_problem(&self.database, &stream_id, head.seq, &head.hash)?;
        }
        Ok(Message::EventsVerified(EventsVerified {
            stream: stream.to_string(),
            events: check.events as u64,
            broken,
            head_seq: verify.head.as_ref().map(|head| head.seq),
        }))
    }

    /// Runs waiting for a retry delay that passed, or for an approval decided or expired.
    fn due_runs(&self) -> Result<Vec<RunId>, String> {
        let reader = self.database.reader().map_err(|e| e.to_string())?;
        let mut due = Vec::new();
        let now = self.now().unix_millis();
        for run in
            ledger::runs_waiting(&reader, WaitingReason::RetryDelay).map_err(|e| e.to_string())?
        {
            let id: RunId = run.parse().map_err(|_| "stored run id".to_string())?;
            let waited = ledger::last_stream_event(&reader, &StreamId::Run(id), &["run.waiting"])
                .map_err(|e| e.to_string())?;
            if let Some((_, at, Some(payload))) = waited {
                let delay = payload["detail"]["retry_after_ms"]
                    .as_i64()
                    .unwrap_or(1_000);
                if now >= at.unix_millis().saturating_add(delay) {
                    due.push(id);
                }
            }
        }
        for run in
            ledger::runs_waiting(&reader, WaitingReason::Approval).map_err(|e| e.to_string())?
        {
            let id: RunId = run.parse().map_err(|_| "stored run id".to_string())?;
            let waited = ledger::last_stream_event(&reader, &StreamId::Run(id), &["run.waiting"])
                .map_err(|e| e.to_string())?;
            let approval = waited
                .and_then(|(_, _, payload)| payload)
                .and_then(|payload| {
                    payload["detail"]["approval"]
                        .as_str()
                        .and_then(|a| a.parse().ok())
                });
            if let Some(approval) = approval {
                // Decided (Core stopped before requeueing), or expired undecided: the dispatcher
                // then closes the operation as denied and the run goes on.
                let settled = ledger::approval_state(&reader, approval)
                    .map_err(|e| e.to_string())?
                    .is_some_and(|state| {
                        state.decision.is_some() || state.expires_at.unix_millis() <= now
                    });
                if settled {
                    due.push(id);
                }
            }
        }
        Ok(due)
    }

    /// The worker's connection: a `worker.wake` whenever something may be runnable. While it is
    /// open, diagnostics say the worker is connected, since when and in which version (M7
    /// T7.11).
    async fn worker_session(&self, pipe: &mut NamedPipeServer, version: &str) {
        tracing::info!("worker connected");
        static CONNECTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let connection = CONNECTIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.worker.connected(WorkerSeen {
            connection,
            since_ms: self.now().unix_millis(),
            version: version.to_string(),
        });
        loop {
            self.wake.notified().await;
            let wake = delego_client::wire::request(Message::WorkerWake(WorkerWake {}));
            if write_envelope(pipe, &wake).await.is_err() {
                tracing::warn!("worker disconnected");
                self.worker.disconnected(Some(connection));
                // Keep the wake-up for the next worker.
                self.wake.notify_one();
                return;
            }
        }
    }

    /// Pushes the run's events as they are recorded, until its stream is complete
    /// ([`stream_complete`]).
    async fn watch(
        &self,
        pipe: &mut NamedPipeServer,
        request: &Envelope,
        text: &str,
        mut after: i64,
    ) -> Result<(), WireError> {
        let run = match run_id(text) {
            Ok(run) => run,
            Err((code, message)) => {
                return write_envelope(
                    pipe,
                    &reply(request, Message::Error(ErrorBody { code, message })),
                )
                .await;
            }
        };
        loop {
            let batch = self
                .database
                .reader()
                .map_err(|e| e.to_string())
                .and_then(|reader| {
                    // The run and its lease before the events: every event committed by then
                    // is in the events read after.
                    let record = ledger::run(&reader, run).map_err(|e| e.to_string())?;
                    let lease = ledger::lease_holder(&reader, run).map_err(|e| e.to_string())?;
                    let events = ledger::stream_events(&reader, &StreamId::Run(run), after)
                        .map_err(|e| e.to_string())?;
                    Ok((record, lease, events))
                });
            let (record, lease, events) = match batch {
                Ok((Some(record), lease, events)) => (record, lease, events),
                Ok((None, _, _)) => {
                    let missing = Message::Error(ErrorBody {
                        code: ErrorCode::NotFound,
                        message: format!("no run `{text}`"),
                    });
                    return write_envelope(pipe, &reply(request, missing)).await;
                }
                Err(message) => {
                    let failed = Message::Error(ErrorBody {
                        code: ErrorCode::Internal,
                        message,
                    });
                    return write_envelope(pipe, &reply(request, failed)).await;
                }
            };
            let finished = stream_complete(
                record.status.is_terminal(),
                lease.map(|(_, expires_at)| expires_at),
                self.now(),
            );
            if let Some(last) = events.last() {
                after = last.gseq;
            }
            if !events.is_empty() || finished {
                let views = events
                    .into_iter()
                    .map(|event| EventView {
                        gseq: event.gseq,
                        seq: event.seq,
                        kind: event.kind,
                        payload: event.payload,
                    })
                    .collect();
                let message = Message::RunEvents(RunEvents {
                    run_id: run.to_string(),
                    events: views,
                    finished,
                });
                write_envelope(pipe, &reply(request, message)).await?;
            }
            if finished {
                return Ok(());
            }
            tokio::time::sleep(WATCH_INTERVAL).await;
        }
    }
}

/// The confirmation a change carries (`confirmed`), as the shell sent it after the native
/// confirmation; none for a message that is no change to confirm.
fn confirmation_of(message: &Message) -> Option<&Value> {
    match message {
        Message::ProviderAdd(add) => add.confirmed.as_ref(),
        Message::AccountAdd(add) => add.confirmed.as_ref(),
        Message::SourceAdd(add) => add.confirmed.as_ref(),
        Message::ToolServerAdd(add) => add.confirmed.as_ref(),
        Message::ToolReview(review) => review.confirmed.as_ref(),
        Message::MemoryKeep(keep) => keep.confirmed.as_ref(),
        Message::KnowledgeImport(import) => import.confirmed.as_ref(),
        Message::MemoryCorrect(correct) => correct.confirmed.as_ref(),
        Message::RoutineEnable(enable) => enable.confirmed.as_ref(),
        Message::ToolEnable(enable) => enable.confirmed.as_ref(),
        Message::PlanStart(start) => start.confirmed.as_ref(),
        Message::DataPolicySet(set) => set.confirmed.as_ref(),
        _ => None,
    }
}

#[cfg(test)]
mod confirmation_tests {
    use super::confirmation_of;
    use delego_protocol::{Message, SourceAdd, change_subject};

    /// M9 T9.7: a source the person confirmed in the native window is read with its
    /// confirmation, so a release build adds it (and only with it: `widening`).
    #[test]
    fn a_confirmed_source_is_read_with_its_confirmation() {
        let mut add = SourceAdd {
            name: "Company".to_string(),
            account_id: "a".to_string(),
            branch: "main".to_string(),
            folder: "docs".to_string(),
            data_class: "INTERNAL".to_string(),
            confirmed: None,
        };
        assert_eq!(confirmation_of(&Message::SourceAdd(add.clone())), None);
        let subject = change_subject(&Message::SourceAdd(add.clone())).expect("a change");
        add.confirmed = Some(subject.clone());
        assert_eq!(confirmation_of(&Message::SourceAdd(add)), Some(&subject));
    }
}

#[cfg(test)]
mod stream_tests {
    use super::stream_complete;
    use delego_domain::Timestamp;

    const NOW: Timestamp = Timestamp::from_unix_millis(1_794_000_000_000);

    fn at(offset: i64) -> Option<Timestamp> {
        Some(Timestamp::from_unix_millis(NOW.unix_millis() + offset))
    }

    #[test]
    fn a_finished_run_whose_worker_still_holds_it_is_not_complete_yet() {
        assert!(
            !stream_complete(true, at(30_000), NOW),
            "the lease release is still to come"
        );
    }

    #[test]
    fn a_finished_run_is_complete_once_released_or_its_lease_expired() {
        assert!(stream_complete(true, None, NOW));
        assert!(
            stream_complete(true, at(0), NOW),
            "expired at this very moment"
        );
        assert!(
            stream_complete(true, at(-1), NOW),
            "its worker stopped holding it"
        );
    }

    #[test]
    fn an_unfinished_run_is_never_complete() {
        for lease in [None, at(30_000), at(-1)] {
            assert!(!stream_complete(false, lease, NOW), "{lease:?}");
        }
    }
}

/// T7.2's independent review (finding 4): the name an approval's view gives its account is the
/// one Core's record of the subject's exact id has, whatever another account is called now.
#[cfg(test)]
mod connection_name_tests {
    use super::connection_name;
    use delego_domain::{Clock, ConnectionId, EventId, SystemIds, Timestamp, WorkspaceId};
    use delego_ledger::{self as ledger, NewAccount};
    use delego_storage::Database;
    use serde_json::json;

    const NOW: Timestamp = Timestamp::from_unix_millis(1_794_000_000_000);

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> Timestamp {
            NOW
        }
    }

    fn event() -> EventId {
        EventId::new(&mut SystemIds)
    }

    fn account(name: &str) -> NewAccount {
        NewAccount {
            id: ConnectionId::new(&mut SystemIds),
            name: name.to_string(),
            connector: "connector-a".to_string(),
            destination: "owner/repository".to_string(),
        }
    }

    #[test]
    fn an_approval_names_the_account_its_exact_id_had() {
        let dir = std::env::temp_dir().join(format!(
            "delego-core-connection-name-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
        let workspace = WorkspaceId::new(&mut SystemIds);
        ledger::create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
        let first = ledger::add_account(&database, workspace, account("acme"), event(), NOW)
            .expect("first");
        let named = |id: &str| {
            let reader = database.reader().expect("reader");
            connection_name(&reader, &json!({"connection": id}))
        };

        let shown = named(&first.id).expect("named");
        assert_eq!(
            (shown.kind.as_str(), shown.name.as_str(), shown.removed),
            ("ACCOUNT", "acme", false)
        );

        // Removed, and its name given to a new account: the approval asked with the first one
        // still names the first, said to be removed; the new one is another id.
        ledger::remove_account(&database, workspace, &first.id, SystemIds, NOW).expect("removed");
        let second = ledger::add_account(&database, workspace, account("acme"), event(), NOW)
            .expect("second");
        assert_ne!(first.id, second.id);
        let shown = named(&first.id).expect("named");
        assert_eq!((shown.name.as_str(), shown.removed), ("acme", true));
        let shown = named(&second.id).expect("named");
        assert_eq!((shown.name.as_str(), shown.removed), ("acme", false));

        // An id Core has no record of, or no account at all: no name, never a guess.
        assert!(named("0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4012").is_none());
        let reader = database.reader().expect("reader");
        assert!(connection_name(&reader, &json!({"tool": "t"})).is_none());
        drop(reader);
        drop(database);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
