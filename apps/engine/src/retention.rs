//! Retention (M7 T7.9, architecture.md §18): once a day Core deletes the content of the runs that
//! ended more than the rule's days ago (90 unless the person chose 30, 365 or never), the notes of
//! the plan runs that ended as long ago, and the log files more than 30 days old.
//!
//! - **What goes, what stays.** The ledger decides (`delego_ledger::retention`): a run's model
//!   answers, tool results, questions and answers go, each leaving a tombstone with its hash; its
//!   events, its summary, its artifacts, the receipt of an action outside the computer and memory
//!   the person kept stay. Documents stay.
//! - **Short transactions.** Each run's (each plan run's) deletion is one transaction; nothing is
//!   held across them but the content store's delete hold.
//! - **Never under a backup.** The sweep holds the content store for deletion
//!   (`ContentStore::hold_for_delete`): it waits while a backup copies, and none starts until it
//!   ends. What a backup copied stays in that backup until the backup is replaced.
//! - **Recorded, and finished after a crash.** Each sweep ends with a `retention.swept` event on
//!   the workspace's stream. A sweep cut off records none, so the next is due at once, and what
//!   it left is still due: each deletion is whole and marked done.
//! - **One failure stops nothing else.** A run or plan run whose deletion fails is counted and
//!   left for the next sweep; the sweep goes on with the others and the logs (independent review,
//!   finding 7).
//! - **The relations first** (M7 T7.13). Some relations are read from receipts a sweep deletes,
//!   so a sweep first reads every event recorded so far into them. A run whose events the
//!   relations have not all read keeps its content, counted as not deleted now, until they have;
//!   a projection that fails holds back only those runs, never the others or the logs (T7.13's
//!   independent review, finding 3).

use delego_artifacts::store::ContentStore;
use delego_domain::{Clock, EventId, RunId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::retention::{self as rules, Sweep};
use delego_observability::{daily, failpoint};
use delego_protocol::{ErrorCode, Message, RetentionSet, RetentionState, RetentionSweep};
use delego_storage::Database;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Failpoints of a sweep (recovery tests, development builds only).
pub mod failpoints {
    /// After one run's or one plan run's content is deleted, its transaction committed: a test
    /// cuts a sweep off here.
    pub const DELETED: &str = "retention.deleted";
    /// Before one run's or one plan run's content is deleted: a test makes that deletion fail.
    pub const DELETING: &str = "retention.deleting";
}

/// How old the latest sweep (or, before the first, the workspace) may be before the next is due.
const DAY_MS: i64 = 86_400_000;

/// How long after a failed sweep the next is tried.
const RETRY_AFTER: Duration = Duration::from_secs(3600);

/// A refused request: the code and the reason.
type Refusal = (ErrorCode, String);

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The rule as the protocol names it.
fn rule_name(days: Option<u32>) -> String {
    match days {
        None => "NEVER".to_string(),
        Some(days) => format!("DAYS_{days}"),
    }
}

/// The rule a protocol name means; `None` when it is not one of the four.
fn rule_of(name: &str) -> Option<Option<u32>> {
    match name {
        "NEVER" => Some(None),
        "DAYS_30" => Some(Some(30)),
        "DAYS_90" => Some(Some(90)),
        "DAYS_365" => Some(Some(365)),
        _ => None,
    }
}

/// Core's retention: one sweep at a time, the daily one in the background.
pub struct Retention {
    database: Arc<Database>,
    workspace: WorkspaceId,
    data: PathBuf,
    logs: PathBuf,
    /// Whether a sweep is running.
    sweeping: AtomicBool,
    /// When the last sweep failed, so the next waits [`RETRY_AFTER`].
    failed: Mutex<Option<Instant>>,
}

impl Retention {
    pub fn new(
        database: Arc<Database>,
        workspace: WorkspaceId,
        data: PathBuf,
        logs: PathBuf,
    ) -> Retention {
        Retention {
            database,
            workspace,
            data,
            logs,
            sweeping: AtomicBool::new(false),
            failed: Mutex::new(None),
        }
    }

    /// Retention's clock (`clock::retention_now`).
    fn now(&self) -> i64 {
        crate::clock::retention_now(&self.data)
    }

    /// Whether a sweep is due at `now_ms`: the latest sweep, or before the first the workspace,
    /// is more than a day old.
    fn due(&self, now_ms: i64) -> Result<bool, String> {
        let reader = self.database.reader().map_err(text)?;
        let since = match rules::last_sweep(&reader, self.workspace).map_err(text)? {
            Some((at, _)) => Some(at.unix_millis()),
            None => reader
                .query_row(
                    "SELECT created_at FROM workspaces WHERE id = ?1",
                    [self.workspace.to_string()],
                    |row| row.get::<_, i64>(0),
                )
                .map(Some)
                .map_err(text)?,
        };
        Ok(since.is_some_and(|since| now_ms - since > DAY_MS))
    }

    /// Called every second by Core's scheduler: starts a sweep in the background when one is
    /// due, none is running, and no failed one is waiting to be tried again.
    pub fn tick(self: &Arc<Self>) {
        if self.sweeping.load(Ordering::SeqCst) {
            return;
        }
        let waiting = self
            .failed
            .lock()
            .map(|failed| failed.is_some_and(|at| at.elapsed() < RETRY_AFTER))
            .unwrap_or(true);
        if waiting {
            return;
        }
        match self.due(self.now()) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::warn!(%error, "retention");
                return;
            }
        }
        self.sweeping.store(true, Ordering::SeqCst);
        let retention = self.clone();
        tokio::task::spawn_blocking(move || {
            match retention.sweep() {
                Ok(sweep) => {
                    tracing::info!(
                        runs = sweep.runs,
                        payloads = sweep.payloads,
                        plan_runs = sweep.plan_runs,
                        notes = sweep.notes,
                        logs = sweep.logs,
                        failed = sweep.failed,
                        "retention sweep done"
                    );
                    if let Ok(mut failed) = retention.failed.lock() {
                        *failed = None;
                    }
                }
                Err(reason) => {
                    tracing::error!(%reason, "the retention sweep failed");
                    if let Ok(mut failed) = retention.failed.lock() {
                        *failed = Some(Instant::now());
                    }
                }
            }
            retention.sweeping.store(false, Ordering::SeqCst);
        });
    }

    /// One sweep: waits while a backup copies, deletes what the rule makes due run by run and
    /// plan run by plan run, then the old logs, and records the sweep.
    fn sweep(&self) -> Result<Sweep, String> {
        // Held to the end: no backup copies while content is deleted, and none is cut short.
        let _hold = ContentStore::new(&self.data)
            .hold_for_delete()
            .map_err(text)?;
        // M7 T7.13: the relations are read from receipts a sweep deletes, so every event
        // recorded so far is read into them first. If that fails, the runs it has not read keep
        // their content (`read_through` below); the rest of the sweep goes on.
        if let Err(error) = crate::relations::catch_up(&self.database, &self.data) {
            tracing::warn!(%error, "relations");
        }
        // The time is read once the hold is taken: a sweep that waited for a backup deletes by
        // the time it runs.
        let now_ms = self.now();
        let now = Timestamp::from_unix_millis(now_ms);
        let days = {
            let reader = self.database.reader().map_err(text)?;
            rules::run_content_days(&reader, self.workspace).map_err(text)?
        };
        let mut sweep = Sweep {
            run_content_days: days,
            ..Sweep::default()
        };
        if let Some(days) = days {
            let cutoff = rules::cutoff(days, now);
            let (runs, plan_runs) = {
                let reader = self.database.reader().map_err(text)?;
                (
                    rules::runs_due(&reader, self.workspace, cutoff).map_err(text)?,
                    rules::plan_runs_due(&reader, self.workspace, cutoff).map_err(text)?,
                )
            };
            for run in runs {
                let deleted = may_delete()
                    .and_then(|()| self.read_through(run))
                    .and_then(|()| {
                        rules::delete_run_content(
                            &self.database,
                            self.workspace,
                            run,
                            days,
                            cutoff,
                            now,
                        )
                        .map_err(text)
                    });
                match deleted {
                    Ok(Some(payloads)) => {
                        sweep.runs += 1;
                        sweep.payloads += payloads;
                        failpoint::hit(failpoints::DELETED);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%run, %error, "a run's content was not deleted now");
                        sweep.failed += 1;
                    }
                }
            }
            for plan_run in plan_runs {
                let deleted = may_delete().and_then(|()| {
                    rules::delete_plan_notes(
                        &self.database,
                        self.workspace,
                        plan_run,
                        days,
                        cutoff,
                        now,
                    )
                    .map_err(text)
                });
                match deleted {
                    Ok(Some(notes)) => {
                        sweep.plan_runs += 1;
                        sweep.notes += notes;
                        failpoint::hit(failpoints::DELETED);
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%plan_run, %error, "a plan run's notes were not deleted now");
                        sweep.failed += 1;
                    }
                }
            }
        }
        sweep.logs = delete_old_logs(&self.logs, now_ms);
        rules::record_sweep(
            &self.database,
            self.workspace,
            &sweep,
            EventId::new(&mut SystemIds),
            now,
        )
        .map_err(text)?;
        Ok(sweep)
    }

    /// `retention.get`.
    pub fn state(&self) -> Result<Message, Refusal> {
        let internal = |error: String| (ErrorCode::Internal, error);
        let reader = self.database.reader().map_err(text).map_err(internal)?;
        let days = rules::run_content_days(&reader, self.workspace)
            .map_err(text)
            .map_err(internal)?;
        let last = rules::last_sweep(&reader, self.workspace)
            .map_err(text)
            .map_err(internal)?;
        let mut choices: Vec<String> = rules::RUN_CONTENT_DAYS_CHOICES
            .iter()
            .map(|days| rule_name(Some(*days)))
            .collect();
        choices.push(rule_name(None));
        Ok(Message::RetentionState(RetentionState {
            run_content: rule_name(days),
            choices,
            logs_days: u32::try_from(daily::LOG_DAYS).unwrap_or(30),
            last_sweep: last.map(|(at, sweep)| RetentionSweep {
                at_ms: at.unix_millis(),
                run_content: rule_name(sweep.run_content_days),
                runs: sweep.runs,
                payloads: sweep.payloads,
                plan_runs: sweep.plan_runs,
                notes: sweep.notes,
                logs: sweep.logs,
                failed: sweep.failed,
            }),
        }))
    }

    /// `retention.set`: a plain setting. A shorter rule deletes more at the next sweep, never at
    /// once; a longer one keeps what was not yet deleted.
    pub fn set(&self, set: &RetentionSet) -> Result<Message, Refusal> {
        let days = rule_of(&set.run_content).ok_or_else(|| {
            (
                ErrorCode::InvalidBody,
                format!(
                    "`{}` is not a retention rule: DAYS_30, DAYS_90, DAYS_365 or NEVER",
                    set.run_content
                ),
            )
        })?;
        rules::set_run_content_days(
            &self.database,
            self.workspace,
            days,
            EventId::new(&mut SystemIds),
            crate::clock::SystemClock.now(),
        )
        .map_err(|error| (ErrorCode::InvalidBody, error.to_string()))?;
        self.state()
    }
}

/// Whether the next deletion may go ahead: always, except where a test's failpoint makes it fail
/// ([`failpoints::DELETING`]).
impl Retention {
    /// Refuses, for now, a run whose events the relations have not all read: its receipts
    /// still state relations not recorded (M7 T7.13).
    fn read_through(&self, run: RunId) -> Result<(), String> {
        let reader = self.database.reader().map_err(text)?;
        if delego_ledger::relations::read_through(&reader, &run.to_string()).map_err(text)? {
            Ok(())
        } else {
            Err("its events are not read into the relations yet".to_string())
        }
    }
}

fn may_delete() -> Result<(), String> {
    match failpoint::hit(failpoints::DELETING) {
        failpoint::Action::Error => Err("failpoint".to_string()),
        _ => Ok(()),
    }
}

/// Deletes the log files Delego wrote (`<name>-YYYY-MM-DD.log`) whose day is more than
/// [`daily::LOG_DAYS`] days before retention's clock, and before yesterday by the computer's
/// clock, so a file a process still writes to is never one of them. Any other file stays. A file
/// that cannot be deleted now (another process has it open) is left for the next sweep. The
/// number deleted.
fn delete_old_logs(logs: &Path, now_ms: i64) -> u64 {
    let today = daily::day_of(now_ms);
    let system_today = daily::day_of(crate::clock::SystemClock.now().unix_millis());
    let Ok(entries) = std::fs::read_dir(logs) else {
        return 0;
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(day) = daily::day_of_file(&name) else {
            continue;
        };
        if !daily::log_expired(day, today) || system_today - day <= 1 {
            continue;
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => deleted += 1,
            Err(error) => tracing::warn!(file = %name, %error, "a log file was not deleted"),
        }
    }
    deleted
}
