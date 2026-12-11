//! The desktop shell's link to Core (architecture.md §5.1, §10.2).
//!
//! Every request opens its own checked connection, so a Core that restarted between two
//! requests is simply reached again. When no Core holds the pipe, the link starts one, as an
//! independent process that outlives the shell (it leaves the launcher's job when the job
//! allows it, decided at T1.9), and waits for it with backoff. A server that is not the expected
//! Core is refused at once, nothing is sent to it, and no Core is started.
//!
//! A link made [`CoreLink::held`] starts no Core and sends nothing until it is released: the
//! window's first start on a data folder with no workspace (M7 T7.4), where the person starts a
//! new one or restores a backup into the empty folder ([`CoreLink::restore`]).
//!
//! While an update is installed (M7 T7.8, [`CoreLink::install_update`]) the link starts no Core
//! and reaches none: Core stopped so that its installer can replace it, and the shell starts the
//! installer and exits.
//!
//! When the Core a link started stops before it answers, the link says why at once (M7 T7.5):
//! Core's standard error goes to `<data folder>\logs\core-start.txt`, and its last line, the
//! reason Core gives for not starting (a backup or a migration that failed, a database from a
//! newer Delego), is the window's.

use crate::wire::{read_envelope, request, write_envelope};
use crate::{ConnectError, connect};
use delego_protocol::{Envelope, Message};
use delego_win::Detachment;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::Mutex;

/// How long a request waits for Core to start or restart.
const WAIT_FOR_CORE: Duration = Duration::from_secs(30);
/// How long the shell waits for Core to stop once it is ready for an update (M7 T7.8).
const WAIT_FOR_CORE_TO_STOP: Duration = Duration::from_secs(60);
/// How long a broken connection waits for the Core this link started to end, to say why: Core
/// drops its pipe as it stops, a moment before it exits.
const WAIT_FOR_CORE_TO_END: Duration = Duration::from_secs(5);
/// The first pause between attempts; it doubles up to `LONGEST_PAUSE`.
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const LONGEST_PAUSE: Duration = Duration::from_secs(1);
/// Where the Core a link starts writes its standard error, in `<data folder>\logs`.
pub const CORE_START_LOG: &str = "core-start.txt";
/// At most this much of its end is read for Core's reason.
const START_LOG_TAIL: u64 = 16 * 1024;
/// Core's exit code when another Core already holds the pipe (`delego-engine`'s `main`): that
/// Core answers soon, so the link waits for it.
const ALREADY_RUNNING: i32 = 4;

/// Why a request got no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The pipe is held by something that is not the expected Core; nothing was sent.
    Refused(String),
    /// No Core could be reached in time; nothing was sent.
    Unavailable(String),
    /// The request was sent, but the connection broke or the answer could not be read.
    Wire(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Refused(reason) => write!(f, "refusing the server: {reason}"),
            LinkError::Unavailable(reason) => write!(f, "Core is not reachable: {reason}"),
            LinkError::Wire(reason) => write!(f, "the connection to Core failed: {reason}"),
        }
    }
}

/// Sends one request on `pipe` and returns the envelope that answers it.
async fn exchange(pipe: &mut NamedPipeClient, message: Message) -> Result<Envelope, LinkError> {
    let sent = request(message);
    write_envelope(pipe, &sent)
        .await
        .map_err(|error| LinkError::Wire(error.to_string()))?;
    loop {
        let answer = read_envelope(pipe)
            .await
            .map_err(|error| LinkError::Wire(error.to_string()))?
            .ok_or_else(|| LinkError::Wire("Core closed the connection".to_string()))?;
        // A protocol error about an unreadable frame has no correlation id.
        if answer.corr == sent.id || answer.corr.is_nil() {
            return Ok(answer);
        }
    }
}

/// A Core this link started.
struct StartedCore {
    child: Child,
    detachment: Detachment,
    /// When it was started: within `WAIT_FOR_CORE` of it, it is still starting.
    at: Instant,
}

/// The shell's link to the Core of one data directory, served by one engine executable.
pub struct CoreLink {
    data_dir: PathBuf,
    engine: PathBuf,
    started: Mutex<Option<StartedCore>>,
    /// While set, no Core is started or reached (M7 T7.4).
    held: AtomicBool,
    /// While set, no Core is started or reached: Core stopped for an update (M7 T7.8).
    updating: AtomicBool,
}

/// The database file of a data folder: without it the folder has no workspace yet.
const DATABASE: &str = "delego.db";

/// Whether the data folder `data_dir` holds a workspace (its database), as Core leaves it.
pub fn holds_workspace(data_dir: &Path) -> bool {
    data_dir.join(DATABASE).exists()
}

/// `CREATE_NO_WINDOW` (learn.microsoft.com, "Process Creation Flags"): the restore, a console
/// program, runs without a console window of its own.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl CoreLink {
    /// `engine` is both the executable the server must be and the one started when no Core
    /// runs.
    pub fn new(data_dir: PathBuf, engine: PathBuf) -> CoreLink {
        CoreLink {
            data_dir,
            engine,
            started: Mutex::new(None),
            held: AtomicBool::new(false),
            updating: AtomicBool::new(false),
        }
    }

    /// A link that starts no Core and sends nothing until [`CoreLink::release`] (M7 T7.4).
    pub fn held(data_dir: PathBuf, engine: PathBuf) -> CoreLink {
        let link = CoreLink::new(data_dir, engine);
        link.held.store(true, Ordering::SeqCst);
        link
    }

    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// From now on requests reach Core, starting it when none runs.
    pub fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
    }

    /// Whether Core stopped for an update (M7 T7.8): no Core is started or reached.
    pub fn is_updating(&self) -> bool {
        self.updating.load(Ordering::SeqCst)
    }

    /// What a request gets while Core stops for an update (M7 T7.8).
    fn stopping_for_an_update() -> LinkError {
        LinkError::Unavailable(
            "Delego is stopping to install an update; it starts again once the update is \
             installed"
                .to_string(),
        )
    }

    /// The update could not be installed after Core stopped for it (M7 T7.8): from now on
    /// requests reach Core again, starting it, and it says how the update ended.
    pub fn end_update(&self) {
        self.updating.store(false, Ordering::SeqCst);
    }

    /// Sends `update.install` (M7 T7.8). From the moment it is sent the link starts no Core and
    /// reaches none ([`CoreLink::is_updating`]). When Core answers `update.ready`, the connection
    /// is closed, which lets Core stop, and the link waits until Core's process has ended, so its
    /// executable is free for the installer; it then stays held. Any other answer, or a Core that
    /// does not stop in time, releases the hold.
    ///
    /// Invariant: the process waited for is the Core this request was sent to, checked as every
    /// connection is (`check_server`) and opened while connected to it, so its id cannot name
    /// another process.
    pub async fn install_update(&self, install: Message) -> Result<Envelope, LinkError> {
        let mut pipe = self.connect().await?;
        let waiter = self.core_process(&pipe)?;
        {
            // Set under the lock that starts Core: a start already under way ends first, and
            // none begins after (independent review of T7.8).
            let _starting = self.started.lock().await;
            self.updating.store(true, Ordering::SeqCst);
        }
        let answer = exchange(&mut pipe, install).await;
        if !matches!(&answer, Ok(envelope) if matches!(envelope.message, Message::UpdateReady(_))) {
            self.end_update();
            return answer;
        }
        drop(pipe);
        let stopped = tokio::task::spawn_blocking(move || waiter.wait(WAIT_FOR_CORE_TO_STOP))
            .await
            .map_err(|error| error.to_string())
            .and_then(|waited| waited.map_err(|error| error.to_string()));
        match stopped {
            Ok(true) => answer,
            Ok(false) => {
                self.end_update();
                Err(LinkError::Unavailable(
                    "Core did not stop for the update in time; nothing was installed".to_string(),
                ))
            }
            Err(error) => {
                self.end_update();
                Err(LinkError::Unavailable(format!(
                    "whether Core stopped for the update cannot be known ({error}); nothing was \
                     installed"
                )))
            }
        }
    }

    /// The process serving `pipe`, opened to be waited for and checked again as the Core this
    /// link expects.
    fn core_process(&self, pipe: &NamedPipeClient) -> Result<delego_win::ProcessWaiter, LinkError> {
        let refused = |what: String| LinkError::Refused(what);
        let pid = delego_win::pipe_server_process_id(pipe).map_err(|error| {
            refused(format!("the server's process id cannot be read ({error})"))
        })?;
        let waiter = delego_win::ProcessWaiter::open(pid)
            .map_err(|error| refused(format!("the server's process cannot be opened ({error})")))?;
        let own_sid = delego_win::current_user_sid()
            .map_err(|error| LinkError::Unavailable(format!("the current user: {error}")))?;
        crate::check_server(
            &own_sid,
            &self.engine,
            delego_win::process_user_sid(pid),
            waiter.image_path(),
        )
        .map_err(refused)?;
        Ok(waiter)
    }

    /// Restores the backup in `from` into this link's data folder, with the engine's `restore`
    /// role (M7 T7.4), only while the link is held, so this link starts no Core meanwhile; the
    /// engine itself takes the folder's pipe and refuses a folder that holds a database. Answers
    /// with the line the engine printed, or why it refused. The link stays held: the caller
    /// releases it.
    pub async fn restore(&self, from: &Path) -> Result<serde_json::Value, String> {
        if !self.is_held() {
            return Err(
                "Delego already has a workspace in this data folder; a backup is restored only \
                 into an empty one"
                    .to_string(),
            );
        }
        let mut command = Command::new(&self.engine);
        command
            .arg("--role")
            .arg("restore")
            .arg("--data-dir")
            .arg(&self.data_dir)
            .arg("--from")
            .arg(from)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let engine = self.engine.display().to_string();
        let output = tokio::task::spawn_blocking(move || command.output())
            .await
            .map_err(|error| format!("the restore did not finish: {error}"))?
            .map_err(|error| format!("the restore cannot be started from {engine}: {error}"))?;
        let last_line = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .lines()
                .rev()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_string)
        };
        if !output.status.success() {
            return Err(last_line(&output.stderr)
                .map(|line| {
                    line.trim_start_matches("delego-engine restore: ")
                        .to_string()
                })
                .unwrap_or_else(|| format!("the restore stopped ({})", output.status)));
        }
        let line = last_line(&output.stdout).ok_or("the restore said nothing")?;
        serde_json::from_str(&line).map_err(|error| format!("the restore's answer: {error}"))
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The process id of the last Core this link started, and whether it left the launcher's
    /// job (the window says so when it could not).
    pub async fn started_core(&self) -> Option<(u32, Detachment)> {
        let started = self.started.lock().await;
        started
            .as_ref()
            .map(|core| (core.child.id(), core.detachment))
    }

    /// A checked connection to Core. Starts Core when none holds the pipe, at most once per
    /// call, and retries with backoff until Core answers or `WAIT_FOR_CORE` has passed.
    pub async fn connect(&self) -> Result<NamedPipeClient, LinkError> {
        if self.is_updating() {
            return Err(Self::stopping_for_an_update());
        }
        if self.is_held() {
            return Err(LinkError::Unavailable(
                "this data folder has no workspace yet: start a new one or restore a backup"
                    .to_string(),
            ));
        }
        let deadline = Instant::now() + WAIT_FOR_CORE;
        let mut pause = FIRST_PAUSE;
        let mut started_now = false;
        loop {
            // A request in its retries when an update is asked for reaches no Core after that
            // (independent review of T7.8).
            if self.is_updating() {
                return Err(Self::stopping_for_an_update());
            }
            let reason = match connect(&self.data_dir, &self.engine).await {
                Ok(pipe) => return Ok(pipe),
                Err(ConnectError::Refused(reason)) => return Err(LinkError::Refused(reason)),
                Err(ConnectError::NotRunning(reason)) => {
                    if !started_now {
                        started_now = self.start_unless_starting().await?;
                    }
                    reason
                }
                Err(ConnectError::Failed(reason)) => reason,
            };
            // The Core started for this request stopped by itself: it will not answer, and it
            // said why.
            if started_now && self.started_core_gave_up().await {
                return Err(LinkError::Unavailable(self.explain(reason).await));
            }
            if Instant::now() >= deadline {
                return Err(LinkError::Unavailable(self.explain(reason).await));
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    /// Sends one request and returns the envelope that answers it.
    pub async fn request(&self, message: Message) -> Result<Envelope, LinkError> {
        let mut pipe = self.connect().await?;
        match exchange(&mut pipe, message).await {
            // Core holds its pipe before it opens its database (T3.1): a link can reach a Core
            // that then stops as it starts (seen in `ci/check-all.sh`, M7 T7.14). The window
            // says Core's reason; the error stays a broken connection, as the request was sent.
            Err(LinkError::Wire(reason)) => Err(LinkError::Wire(self.explain_broken(reason).await)),
            answer => answer,
        }
    }

    /// Why a connection broke: when the Core this link started was still starting and ends
    /// within `WAIT_FOR_CORE_TO_END`, other than because another Core holds the pipe, how it
    /// ended and the reason it gave; otherwise `reason` as it is.
    async fn explain_broken(&self, reason: String) -> String {
        let deadline = Instant::now() + WAIT_FOR_CORE_TO_END;
        loop {
            match self.started_core_ended_starting().await {
                Some(true) => return self.explain(reason).await,
                Some(false) if Instant::now() < deadline => {}
                _ => return reason,
            }
            tokio::time::sleep(FIRST_PAUSE).await;
        }
    }

    /// For a Core this link started less than `WAIT_FOR_CORE` ago: `Some(true)` once it ended
    /// other than because another Core holds the pipe, `Some(false)` while it runs. `None` for
    /// any other Core, one that ended because another holds the pipe, or one that cannot be
    /// looked at: nothing to wait for.
    async fn started_core_ended_starting(&self) -> Option<bool> {
        let mut started = self.started.lock().await;
        let core = started.as_mut()?;
        if core.at.elapsed() > WAIT_FOR_CORE {
            return None;
        }
        match core.child.try_wait() {
            Ok(None) => Some(false),
            Ok(Some(status)) if status.code() == Some(ALREADY_RUNNING) => None,
            Ok(Some(_)) => Some(true),
            Err(_) => None,
        }
    }

    /// Starts Core unless a Core this link started is still running (it may still be setting
    /// up its pipe). Returns whether it started one now.
    async fn start_unless_starting(&self) -> Result<bool, LinkError> {
        let mut started = self.started.lock().await;
        // Looked at under the lock `install_update` sets it under: no Core is started once an
        // update is asked for (independent review of T7.8).
        if self.is_updating() {
            return Err(Self::stopping_for_an_update());
        }
        if let Some(core) = started.as_mut()
            && matches!(core.child.try_wait(), Ok(None))
        {
            return Ok(false);
        }
        let mut command = Command::new(&self.engine);
        command
            .arg("--role")
            .arg("core")
            .arg("--data-dir")
            .arg(&self.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(self.start_log().map_or_else(|_| Stdio::null(), Stdio::from));
        let (child, detachment) = delego_win::spawn_detached(&mut command).map_err(|error| {
            LinkError::Unavailable(format!(
                "Core cannot be started from {}: {error}",
                self.engine.display()
            ))
        })?;
        *started = Some(StartedCore {
            child,
            detachment,
            at: Instant::now(),
        });
        Ok(true)
    }

    /// A new, empty file for the standard error of the Core about to start.
    fn start_log(&self) -> std::io::Result<std::fs::File> {
        let logs = self.data_dir.join("logs");
        std::fs::create_dir_all(&logs)?;
        std::fs::File::create(logs.join(CORE_START_LOG))
    }

    /// The last line the Core this link started wrote to its standard error, if any.
    fn what_core_said(&self) -> Option<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = std::fs::File::open(self.data_dir.join("logs").join(CORE_START_LOG)).ok()?;
        let length = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(START_LOG_TAIL)))
            .ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        let tail = String::from_utf8_lossy(&tail);
        let line = tail.lines().map(str::trim).rfind(|line| !line.is_empty())?;
        Some(line.chars().take(2000).collect())
    }

    /// Whether the Core this link started has stopped, other than because another Core holds
    /// the pipe.
    async fn started_core_gave_up(&self) -> bool {
        let mut started = self.started.lock().await;
        let Some(core) = started.as_mut() else {
            return false;
        };
        matches!(core.child.try_wait(), Ok(Some(status)) if status.code() != Some(ALREADY_RUNNING))
    }

    /// Why Core is not reachable: the last connection error, and how the Core this link
    /// started ended, if it did, with the reason it gave.
    async fn explain(&self, reason: String) -> String {
        let mut started = self.started.lock().await;
        let Some(core) = started.as_mut() else {
            return reason;
        };
        let logs = self.data_dir.join("logs");
        match core.child.try_wait() {
            Ok(Some(status)) => match self.what_core_said() {
                Some(said) => format!(
                    "the engine stopped as it started ({status}): {said}. Its log is in {}",
                    logs.display()
                ),
                None => format!(
                    "{reason}; the Core started for it stopped ({status}); its log is in {}",
                    logs.display()
                ),
            },
            _ => reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M7 T7.8 (independent review): once an update is asked for, no request starts a Core, also
    /// one that was already past its first look, in its retries, when it was asked for.
    #[tokio::test]
    async fn no_core_is_started_once_an_update_is_asked_for() {
        let dir = std::env::temp_dir().join(format!("delego-link-updating-{}", std::process::id()));
        let link = CoreLink::new(dir.clone(), dir.join("no-such-engine.exe"));
        link.updating.store(true, Ordering::SeqCst);
        let refused = link.start_unless_starting().await.expect_err("refused");
        assert!(
            refused
                .to_string()
                .contains("stopping to install an update"),
            "{refused}"
        );
        assert!(link.started_core().await.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
