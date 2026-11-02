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

use crate::clock::SystemClock;
use crate::paths::{Paths, create_or_read_pipe_name};
use crate::verify::check_client;
use crate::wire::{WireError, read_envelope, reply, write_envelope};
use delego_domain::{
    Clock, EventId, RunId, SystemIds, TaskId, Timestamp, WaitingReason, WorkspaceId,
};
use delego_ledger::{self as ledger, LedgerError, NewRun, StreamId};
use delego_protocol::{
    ApprovalPending, ApprovalView, Envelope, ErrorBody, ErrorCode, EventView, EventsVerified,
    HealthStatus, Message, RunCancelRequested, RunEvents, RunState, TaskSubmitted, WorkerWake,
    decode_payload,
};
use delego_runtime::{Acceptance, RunConfig};
use delego_storage::Database;
use delego_storage::rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{Notify, Semaphore};
use uuid::Uuid;

const MAX_CONNECTIONS: usize = 32;
const MAX_REQUESTS_PER_SECOND: u32 = 200;
const WATCH_INTERVAL: Duration = Duration::from_millis(200);

/// Why Core could not start.
#[derive(Debug)]
pub enum CoreError {
    /// Another process holds the pipe name: possibly a squatter (security.md §6).
    NameTaken {
        name: String,
        file: PathBuf,
    },
    Other(String),
}

type Refusal = (ErrorCode, String);

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

fn ledger_refusal(error: LedgerError) -> Refusal {
    match error {
        LedgerError::UnknownRun
        | LedgerError::UnknownApproval
        | LedgerError::UnknownOperation
        | LedgerError::UnknownProvider => (ErrorCode::NotFound, error.to_string()),
        LedgerError::InvalidOperation(_)
        | LedgerError::ApprovalUnusable(_)
        | LedgerError::InvalidTransition(_)
        | LedgerError::ProviderExists => (ErrorCode::Conflict, error.to_string()),
        other => (ErrorCode::Internal, other.to_string()),
    }
}

fn internal(error: impl std::fmt::Display) -> Refusal {
    (ErrorCode::Internal, error.to_string())
}

fn run_id(text: &str) -> Result<RunId, Refusal> {
    text.parse()
        .map_err(|_| (ErrorCode::NotFound, format!("no run `{text}`")))
}

struct CoreState {
    database: Arc<Database>,
    workspace: WorkspaceId,
    wake: Arc<Notify>,
    clock: SystemClock,
    own_sid: String,
    own_exe: PathBuf,
}

pub async fn run(paths: Paths) -> Result<(), CoreError> {
    let other =
        |what: &str, error: &dyn std::fmt::Display| CoreError::Other(format!("{what}: {error}"));
    let clock = SystemClock;
    std::fs::create_dir_all(&paths.data).map_err(|e| other("data directory", &e))?;
    let database =
        Arc::new(Database::open(&paths.database(), &clock).map_err(|e| other("database", &e))?);
    let workspace = default_workspace(&database, &clock).map_err(|e| other("workspace", &e))?;
    let own_sid = delego_win::current_user_sid().map_err(|e| other("user", &e))?;
    let own_exe = std::env::current_exe().map_err(|e| other("executable", &e))?;
    let name = create_or_read_pipe_name(&paths, &own_sid).map_err(|e| other("pipe name", &e))?;
    let first = match delego_win::create_pipe_server(&name, true) {
        Ok(server) => server,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(CoreError::NameTaken {
                name,
                file: paths.pipe_name_file(),
            });
        }
        Err(error) => return Err(other("pipe", &error)),
    };
    tracing::info!(pipe = %name, "listening");

    let state = Arc::new(CoreState {
        database,
        workspace,
        wake: Arc::new(Notify::new()),
        clock,
        own_sid,
        own_exe,
    });
    let supervised = paths.clone();
    std::thread::spawn(move || supervise_worker(&supervised));
    tokio::spawn(schedule(state.clone()));

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut server = first;
    loop {
        server.connect().await.map_err(|e| other("accept", &e))?;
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

/// Starts the worker in a kill-on-close job, and again when it stops, waiting 1 s, 2 s, … up to
/// 30 s between starts (back to 1 s after a minute of running).
fn supervise_worker(paths: &Paths) {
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
    let mut delay = Duration::from_secs(1);
    loop {
        let started = Instant::now();
        let spawned = Command::new(&exe)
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
                    let status = child.wait();
                    tracing::warn!(?status, "worker stopped");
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
        std::thread::sleep(delay);
        delay = (delay * 2).min(Duration::from_secs(30));
    }
}

/// Every second: requeues runs whose retry delay passed, runs whose approval was decided but not
/// requeued (Core stopped in between), and runs whose approval expired undecided.
async fn schedule(state: Arc<CoreState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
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
    if let Err(reason) = verdict {
        tracing::warn!(%reason, "client rejected");
        return;
    }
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
            Message::WorkerHello(_) => {
                state.worker_session(&mut pipe).await;
                return;
            }
            Message::RunWatch(watch) => {
                state
                    .watch(&mut pipe, &envelope, &watch.run_id, watch.after_gseq)
                    .await
            }
            _ => {
                let answer = state.handle(&envelope);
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

    fn handle(&self, request: &Envelope) -> Envelope {
        let idempotent = matches!(
            request.message,
            Message::TaskSubmit(_) | Message::RunCancel(_) | Message::ApprovalDecide(_)
        );
        if idempotent && let Some(answer) = self.remembered(request.id) {
            return answer;
        }
        let result = match &request.message {
            Message::HealthGet(_) => Ok(Message::HealthStatus(HealthStatus {
                version: env!("CARGO_PKG_VERSION").to_string(),
            })),
            Message::TaskSubmit(task) => self.submit(request.id, task),
            Message::RunGet(get) => self.run_state(&get.run_id),
            Message::RunCancel(cancel) => self.cancel(&cancel.run_id),
            Message::ApprovalList(_) => self.pending(),
            Message::ApprovalDecide(decide) => self.decide(decide),
            Message::EventsVerify(verify) => self.verify(&verify.stream),
            _ => Err((
                ErrorCode::InvalidBody,
                format!("`{}` is not a request", request.message.kind()),
            )),
        };
        let message =
            result.unwrap_or_else(|(code, message)| Message::Error(ErrorBody { code, message }));
        let answer = reply(request, message);
        if idempotent {
            self.remember(request, &answer);
        }
        answer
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
        let Ok(text) = crate::wire::to_json(answer) else {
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
    ) -> Result<Message, Refusal> {
        let run = RunId::try_from_uuid(request).map_err(|_| {
            (
                ErrorCode::InvalidBody,
                "the id of task.submit must be a UUIDv7".to_string(),
            )
        })?;
        if task.goal.trim().is_empty() {
            return Err((ErrorCode::InvalidBody, "the goal is empty".to_string()));
        }
        let config: RunConfig = serde_json::from_value(task.config.clone())
            .map_err(|error| (ErrorCode::InvalidBody, format!("config: {error}")))?;
        let acceptance: Acceptance = if task.acceptance.is_null() {
            Acceptance::default()
        } else {
            serde_json::from_value(task.acceptance.clone())
                .map_err(|error| (ErrorCode::InvalidBody, format!("acceptance: {error}")))?
        };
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
        Ok(Message::RunState(RunState {
            run_id: record.id,
            status: record.status.as_str().to_string(),
            waiting_reason: record
                .waiting_reason
                .map(|reason| reason.as_str().to_string()),
            cancel_requested: record.cancel_requested,
            detail,
        }))
    }

    fn cancel(&self, text: &str) -> Result<Message, Refusal> {
        let run = run_id(text)?;
        ledger::request_cancel(&self.database, run, event(), self.now()).map_err(ledger_refusal)?;
        self.wake.notify_one();
        Ok(Message::RunCancelRequested(RunCancelRequested {
            run_id: run.to_string(),
        }))
    }

    fn pending(&self) -> Result<Message, Refusal> {
        let reader = self.database.reader().map_err(internal)?;
        let approvals = ledger::pending_approvals(&reader, self.now())
            .map_err(ledger_refusal)?
            .into_iter()
            .map(|pending| ApprovalView {
                approval_id: pending.approval_id,
                run_id: pending.run_id,
                operation_id: pending.operation_id,
                expires_at_ms: pending.expires_at.unix_millis(),
                subject: pending.subject,
            })
            .collect();
        Ok(Message::ApprovalPending(ApprovalPending { approvals }))
    }

    #[cfg(feature = "dev-approvals")]
    fn decide(&self, decide: &delego_protocol::ApprovalDecide) -> Result<Message, Refusal> {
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
        let run: RunId = state
            .run_id
            .parse()
            .map_err(|_| internal("stored run id"))?;
        let decision = match decide.decision {
            ApprovalAnswer::Approve => ApprovalDecision::Approved,
            ApprovalAnswer::Deny => ApprovalDecision::Denied,
        };
        delego_runtime::answer_approval(
            &self.database,
            run,
            approval,
            decision,
            "ctl (dev-approvals)",
            self.now(),
        )
        .map_err(|error| match error {
            delego_runtime::EngineError::Ledger(error) => ledger_refusal(error),
            other => internal(other),
        })?;
        self.wake.notify_one();
        Ok(Message::ApprovalDecided(ApprovalDecided {
            approval_id: decide.approval_id.clone(),
            decision: decide.decision,
        }))
    }

    /// Release builds complete approvals only in the native confirmation outside the WebView
    /// (ADR-012), which arrives with the UI in M3.
    #[cfg(not(feature = "dev-approvals"))]
    fn decide(&self, _decide: &delego_protocol::ApprovalDecide) -> Result<Message, Refusal> {
        Err((
            ErrorCode::Refused,
            "approval decisions are completed in the native confirmation (ADR-012); this build has no dev-approvals".to_string(),
        ))
    }

    fn verify(&self, stream: &str) -> Result<Message, Refusal> {
        let id = run_id(stream)?;
        let reader = self.database.reader().map_err(internal)?;
        let check = ledger::verify_chain(&reader, &StreamId::Run(id)).map_err(ledger_refusal)?;
        if check.events == 0 {
            return Err((
                ErrorCode::NotFound,
                format!("no events in stream `{stream}`"),
            ));
        }
        Ok(Message::EventsVerified(EventsVerified {
            stream: stream.to_string(),
            events: check.events as u64,
            broken: check
                .broken
                .map(|link| format!("seq {}: {}", link.seq, link.reason)),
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

    /// The worker's connection: a `worker.wake` whenever something may be runnable.
    async fn worker_session(&self, pipe: &mut NamedPipeServer) {
        tracing::info!("worker connected");
        loop {
            self.wake.notified().await;
            let wake = crate::wire::request(Message::WorkerWake(WorkerWake {}));
            if write_envelope(pipe, &wake).await.is_err() {
                tracing::warn!("worker disconnected");
                // Keep the wake-up for the next worker.
                self.wake.notify_one();
                return;
            }
        }
    }

    /// Pushes the run's events as they are recorded, until it finishes.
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
                    let record = ledger::run(&reader, run).map_err(|e| e.to_string())?;
                    let events = ledger::stream_events(&reader, &StreamId::Run(run), after)
                        .map_err(|e| e.to_string())?;
                    Ok((record, events))
                });
            let (record, events) = match batch {
                Ok((Some(record), events)) => (record, events),
                Ok((None, _)) => {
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
            let finished = record.status.is_terminal();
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
