//! What waits for the person, as the tray icon and Windows notifications say it (M7 T7.12).
//!
//! A notification is outside the WebView and its rendering rules: Windows shows it as Delego's
//! own words, so text in it could pass for Delego. Its text is therefore built here, on the
//! shell's side, from Core's records, and holds only Delego's own sentences and names the person
//! gave: an account's or a tool server's name, and a plan's name when the person wrote it. Never
//! text a model wrote: not an approval's arguments, not a question, not a task's goal, not a
//! plan step's reason or note, not a name a planning agent proposed. Every name is cleaned as
//! the native confirmation cleans untrusted text ([`crate::shell::shown`]: no control or
//! invisible characters, so a bidirectional override cannot turn a name into another sentence),
//! cut to [`MAX_NAME_CHARS`] and quoted.
//!
//! What waits: an approval, a task's question (`USER_INPUT`), a plan run that waits for the
//! person (`WAITING`). The tray counts them. A notification goes out for each one that starts
//! waiting while the desktop runs ([`Watch`]); those already waiting when it started are counted
//! in the tray. The person chooses in Settings: pop up, quietly (the tray's count only) or off
//! ([`Mode`]); the desktop keeps the choice in its data folder ([`SETTINGS_FILE`]).

use crate::CoreLink;
use crate::shell::Rejection;
use delego_protocol::{
    ApprovalList, ApprovalView, Message, PlanGet, PlanList, PlanRunView, PlanView, RunList,
    RunSummary,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;

/// The desktop's own settings, in the data folder: what Windows notifications do, and whether
/// closing the window leaves Delego in the tray. Starting with Windows is not kept here: the
/// Windows registry's Run key is its only record.
pub const SETTINGS_FILE: &str = "desktop-settings.json";
const SETTINGS_FORMAT: &str = "delego-desktop-settings/1";

/// The longest name a notification shows, in characters, "…" included.
pub const MAX_NAME_CHARS: usize = 60;

/// What Windows notifications do (ux.md §4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Mode {
    /// A notification for each thing that starts waiting, and the tray's count.
    Popup,
    /// The tray's count only.
    Quietly,
    /// Neither: the tray icon names Delego only.
    Off,
}

/// The desktop's settings. Pop up and closing to the tray unless the person changed them
/// (Silviu, 10 Dec 2026).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub notifications: Mode,
    pub close_to_tray: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            notifications: Mode::Popup,
            close_to_tray: true,
        }
    }
}

/// The settings file as written.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsFile {
    format: String,
    notifications: Mode,
    close_to_tray: bool,
}

/// The settings in `data_dir`, or the defaults when there are none or they cannot be read: a
/// damaged file never stops the desktop.
pub fn load_settings(data_dir: &Path) -> Settings {
    let Ok(bytes) = std::fs::read(data_dir.join(SETTINGS_FILE)) else {
        return Settings::default();
    };
    match serde_json::from_slice::<SettingsFile>(&bytes) {
        Ok(file) if file.format == SETTINGS_FORMAT => Settings {
            notifications: file.notifications,
            close_to_tray: file.close_to_tray,
        },
        _ => Settings::default(),
    }
}

/// Writes the settings into `data_dir`: into a new file first, which then replaces the old one,
/// so a cut-off write leaves the previous settings.
pub fn save_settings(data_dir: &Path, settings: &Settings) -> std::io::Result<()> {
    let file = SettingsFile {
        format: SETTINGS_FORMAT.to_string(),
        notifications: settings.notifications,
        close_to_tray: settings.close_to_tray,
    };
    let bytes = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
    let next = data_dir.join(format!("{SETTINGS_FILE}.next"));
    std::fs::write(&next, bytes)?;
    // On Windows `rename` replaces an existing file (MoveFileExW, MOVEFILE_REPLACE_EXISTING).
    std::fs::rename(&next, data_dir.join(SETTINGS_FILE))
}

/// Where the window opens when the person clicks a notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum OpenAt {
    /// Permissions, where an approval is decided.
    Permissions,
    /// The task's page, where its question is answered.
    Run { run_id: String },
    /// Workflows, where a plan run waits.
    Workflows,
}

/// One thing that waits for the person, in the words a notification uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// What it is, for telling one from another between looks: `approval:<id>`,
    /// `question:<run>`, `plan:<plan run>`.
    pub key: String,
    pub title: String,
    pub body: String,
    pub open: OpenAt,
}

/// A name the person gave, as a notification shows it: cleaned, cut, quoted.
fn quoted(name: &str) -> Option<String> {
    let clean = crate::shell::shown_name(name, MAX_NAME_CHARS);
    if clean.is_empty() {
        return None;
    }
    Some(format!("\u{201C}{clean}\u{201D}"))
}

/// An approval: Delego's sentence, and the account or tool server it would act through, by the
/// name the person gave it. Never its tool's arguments, which a model wrote.
pub fn approval_notice(approval: &ApprovalView) -> Notice {
    let through = approval
        .connection_name
        .as_ref()
        .filter(|connection| !connection.removed)
        .and_then(|connection| {
            let name = quoted(&connection.name)?;
            match connection.kind.as_str() {
                "ACCOUNT" => Some(format!(" It would act through your account {name}.")),
                "TOOL_SERVER" => Some(format!(" It would use your tool server {name}.")),
                _ => None,
            }
        })
        .unwrap_or_default();
    Notice {
        key: format!("approval:{}", approval.approval_id),
        title: "An approval waits for you".to_string(),
        body: format!(
            "A task asks for your approval before it acts.{through} Open Delego to see exactly what it would do."
        ),
        open: OpenAt::Permissions,
    }
}

/// A task's question: Delego's sentence only. Never the question, nor the task's goal, which a
/// model may have written (a plan step's, a routine's).
pub fn question_notice(run: &RunSummary) -> Notice {
    Notice {
        key: format!("question:{}", run.run_id),
        title: "A question waits for you".to_string(),
        body: "A task asks you something before it goes on. Open Delego to answer it.".to_string(),
        open: OpenAt::Run {
            run_id: run.run_id.clone(),
        },
    }
}

/// A plan run that waits for the person: Delego's sentence, and the plan's name only when the
/// person wrote it ([`PlanNames`]). Never why it waits, nor a step's note: a model may have
/// written either.
pub fn plan_notice(run: &PlanRunView, names: &PlanNames) -> Notice {
    let body = match names.name(&run.plan_id, run.version).and_then(quoted) {
        Some(name) => {
            format!("The plan {name} waits for your decision on a step. Open Delego to decide.")
        }
        None => "A plan waits for your decision on a step. Open Delego to decide.".to_string(),
    };
    Notice {
        key: format!("plan:{}", run.plan_run_id),
        title: "A plan waits for you".to_string(),
        body,
        open: OpenAt::Workflows,
    }
}

/// The names of plan versions, as the person wrote them: a version whose name an agent wrote
/// (`name_by`) has none here. A version never changes, so what is learnt is kept.
#[derive(Clone, Debug, Default)]
pub struct PlanNames {
    names: BTreeMap<(String, u32), Option<String>>,
}

impl PlanNames {
    /// Learns the names of `versions` (from `plan.shown`).
    pub fn learn(&mut self, versions: &[PlanView]) {
        for version in versions {
            let name = match version.name_by {
                None => Some(version.name.clone()),
                Some(_) => None,
            };
            self.names
                .insert((version.plan_id.clone(), version.version), name);
        }
    }

    /// Whether the version was learnt, with or without a name of the person's.
    pub fn knows(&self, plan_id: &str, version: u32) -> bool {
        self.names.contains_key(&(plan_id.to_string(), version))
    }

    /// The version's name, when the person wrote it.
    pub fn name(&self, plan_id: &str, version: u32) -> Option<&str> {
        self.names
            .get(&(plan_id.to_string(), version))
            .and_then(|name| name.as_deref())
    }
}

/// Everything that waits for the person, in Core's order: approvals, questions, plan runs.
pub fn waiting(
    approvals: &[ApprovalView],
    runs: &[RunSummary],
    plan_runs: &[PlanRunView],
    names: &PlanNames,
) -> Vec<Notice> {
    let mut notices: Vec<Notice> = approvals.iter().map(approval_notice).collect();
    notices.extend(
        runs.iter()
            .filter(|run| run.waiting_reason.as_deref() == Some("USER_INPUT"))
            .map(question_notice),
    );
    notices.extend(
        plan_runs
            .iter()
            .filter(|run| run.status == "WAITING")
            .map(|run| plan_notice(run, names)),
    );
    notices
}

/// How many things wait, in words.
pub fn count_text(waiting: usize) -> String {
    match waiting {
        0 => "nothing waits for you".to_string(),
        1 => "1 item waits for you".to_string(),
        many => format!("{many} items wait for you"),
    }
}

/// The tray icon's tooltip. Windows cuts a tooltip at 127 characters; this one is far shorter.
pub fn tray_text(mode: Mode, waiting: Option<usize>) -> String {
    match (mode, waiting) {
        (Mode::Off, _) => "Delego".to_string(),
        (_, None) => "Delego: the engine is not connected".to_string(),
        (_, Some(count)) => format!("Delego: {}", count_text(count)),
    }
}

/// A notification's tag for Windows: at most 64 characters (learn.microsoft.com,
/// ToastNotification.Tag), so a digest of the key, which keeps no id in Windows' records.
pub fn tag(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// What changed between two looks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct News {
    /// Started waiting since the last look.
    pub started: Vec<Notice>,
    /// No longer wait: their notifications are withdrawn.
    pub ended: Vec<String>,
}

/// Which things were waiting at the last look. The first look starts nothing: what already
/// waited when the desktop started is in the tray's count.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    seen: Option<BTreeSet<String>>,
}

impl Watch {
    pub fn news(&mut self, now: &[Notice]) -> News {
        let keys: BTreeSet<String> = now.iter().map(|notice| notice.key.clone()).collect();
        let news = match &self.seen {
            None => News::default(),
            Some(before) => News {
                started: now
                    .iter()
                    .filter(|notice| !before.contains(&notice.key))
                    .cloned()
                    .collect(),
                ended: before.difference(&keys).cloned().collect(),
            },
        };
        self.seen = Some(keys);
        news
    }
}

/// Asks Core what waits: the approvals, the runs and the plans, and the versions of waiting plan
/// runs whose names are not known yet. A failure is said in a sentence of Delego's; Core's own
/// error message is not kept.
pub async fn look(link: &CoreLink, names: &mut PlanNames) -> Result<Vec<Notice>, String> {
    let approvals = match ask(link, Message::ApprovalList(ApprovalList {})).await? {
        Message::ApprovalPending(pending) => pending.approvals,
        _ => return Err(unexpected()),
    };
    let runs = match ask(link, Message::RunList(RunList {})).await? {
        Message::RunListing(listing) => listing.runs,
        _ => return Err(unexpected()),
    };
    let plan_runs = match ask(link, Message::PlanList(PlanList {})).await? {
        Message::PlanListing(listing) => listing.runs,
        _ => return Err(unexpected()),
    };
    for run in plan_runs.iter().filter(|run| run.status == "WAITING") {
        if names.knows(&run.plan_id, run.version) {
            continue;
        }
        let get = Message::PlanGet(PlanGet {
            plan_id: run.plan_id.clone(),
        });
        // A plan Core cannot show now is named by none: the notice says "a plan".
        if let Ok(Message::PlanShown(shown)) = ask(link, get).await {
            names.learn(&shown.versions);
        }
    }
    Ok(waiting(&approvals, &runs, &plan_runs, names))
}

async fn ask(link: &CoreLink, message: Message) -> Result<Message, String> {
    match link.request(message).await {
        Ok(envelope) => match envelope.message {
            Message::Error(_) => Err("the engine did not answer what waits".to_string()),
            answer => Ok(answer),
        },
        Err(_) => Err("the engine is not connected".to_string()),
    }
}

fn unexpected() -> String {
    "the engine answered with something else".to_string()
}

/// How often the shell asks Core what waits: as often as the window's own badge.
pub const LOOK_EVERY: Duration = Duration::from_secs(5);

/// The notifications' group in Windows' records, so the shell withdraws only its own.
pub const GROUP: &str = "delego";

/// What the shell's watcher and the window's commands share: the settings, the tray's text, the
/// last notification Windows refused, and where a clicked notification asks the window to open.
pub struct Shared {
    data_dir: PathBuf,
    settings: Mutex<Settings>,
    tray: Mutex<String>,
    refused: Mutex<Option<String>>,
    /// The latest click: a count that only grows, and where it opens.
    opened: watch::Sender<(u64, Option<OpenAt>)>,
}

impl Shared {
    /// The shared state of the desktop on `data_dir`, its settings read from there.
    pub fn new(data_dir: PathBuf) -> Shared {
        let settings = load_settings(&data_dir);
        Shared {
            data_dir,
            settings: Mutex::new(settings),
            tray: Mutex::new("Delego".to_string()),
            refused: Mutex::new(None),
            opened: watch::Sender::new((0, None)),
        }
    }

    pub fn settings(&self) -> Settings {
        *lock(&self.settings)
    }

    /// Saves the settings into the data folder, then uses them.
    pub fn save(&self, settings: Settings) -> std::io::Result<()> {
        save_settings(&self.data_dir, &settings)?;
        *lock(&self.settings) = settings;
        Ok(())
    }

    /// The tray icon's text, as the shell last set it.
    pub fn tray(&self) -> String {
        lock(&self.tray).clone()
    }

    pub fn set_tray(&self, text: &str) {
        *lock(&self.tray) = text.to_string();
    }

    /// Why Windows refused the last notification, until one is shown.
    pub fn refused(&self) -> Option<String> {
        lock(&self.refused).clone()
    }

    pub fn notified(&self, outcome: Result<(), String>) {
        *lock(&self.refused) = outcome.err();
    }

    /// A notification was clicked: the window opens at `at`.
    pub fn open(&self, at: OpenAt) {
        self.opened.send_modify(|(count, open)| {
            *count += 1;
            *open = Some(at);
        });
    }

    /// The latest click, as it is now.
    pub fn opened_now(&self) -> (u64, Option<OpenAt>) {
        self.opened.borrow().clone()
    }

    /// The first click after `after`: at once if there was one, else when one comes. Every
    /// window that waits gets it, so a reloaded page misses none.
    pub async fn opened_after(&self, after: u64) -> (u64, Option<OpenAt>) {
        let mut clicks = self.opened.subscribe();
        match clicks.wait_for(|(count, _)| *count > after).await {
            Ok(latest) => latest.clone(),
            // The sender lives as long as `self`: never reached while `self` is borrowed.
            Err(_) => self.opened_now(),
        }
    }
}

/// A lock that a panic elsewhere did not poison for good: the values are plain data.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the watcher does outside the shell's own logic: the desktop's tray icon and Windows'
/// notifications. The desktop implements it; the Q8 tests use a fake.
pub trait Effects: Send + Sync {
    fn set_tray(&self, text: &str);
    /// Whether the person is looking at Delego's window: no pop-up then, the window shows it.
    fn window_active(&self) -> bool;
    fn show(&self, notice: &Notice) -> Result<(), String>;
    fn withdraw(&self, key: &str);
    /// Withdraws every notification of Delego's except those of `waiting`: at the first look,
    /// what a desktop that quit or crashed left in the notification centre.
    fn withdraw_all_but(&self, waiting: &[String]);
}

/// The shell's watcher: asks Core what waits every [`LOOK_EVERY`], sets the tray's text, shows a
/// notification for what started waiting, withdraws those of what no longer waits.
#[derive(Default)]
pub struct Watcher {
    watch: Watch,
    names: PlanNames,
}

impl Watcher {
    /// One look. While the data folder has no workspace yet no Core is started for it.
    pub async fn step(&mut self, link: &CoreLink, shared: &Shared, effects: &dyn Effects) {
        let settings = shared.settings();
        if link.is_held() {
            let text = "Delego: no workspace yet";
            shared.set_tray(text);
            effects.set_tray(text);
            return;
        }
        let looked = look(link, &mut self.names).await;
        let text = tray_text(settings.notifications, looked.as_ref().ok().map(Vec::len));
        shared.set_tray(&text);
        effects.set_tray(&text);
        // Without an answer nothing is known to have started or ended: the next look decides.
        let Ok(now) = looked else {
            return;
        };
        if self.watch.seen.is_none() {
            let waiting: Vec<String> = now.iter().map(|notice| notice.key.clone()).collect();
            effects.withdraw_all_but(&waiting);
        }
        let news = self.watch.news(&now);
        for key in &news.ended {
            effects.withdraw(key);
        }
        if settings.notifications != Mode::Popup || effects.window_active() {
            return;
        }
        for notice in &news.started {
            shared.notified(effects.show(notice));
        }
    }
}

/// The arguments of `notifications_get`: none.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotificationsGetArgs {}

/// The arguments of `notifications_set`: every setting, as the window shows them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotificationsSetArgs {
    notifications: Mode,
    close_to_tray: bool,
    start_with_windows: bool,
}

/// The arguments of `notice_opened`: the latest click the window knows of, or none at first.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoticeOpenedArgs {
    after: Option<u64>,
}

/// Starting with Windows, as the desktop reads and changes it (the Run key, `delego-win`); the
/// Q8 tests use a fake.
pub struct Startup {
    pub read: Box<dyn Fn() -> Result<bool, String> + Send + Sync>,
    /// Turns it on or off; `Ok(true)` when turning on replaced another desktop's command, such
    /// as one on another data folder, which the person is then told.
    pub write: Box<dyn Fn(bool) -> Result<bool, String> + Send + Sync>,
}

fn rejection(code: &str, message: impl Into<String>) -> Rejection {
    Rejection {
        code: code.to_string(),
        message: message.into(),
    }
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, Rejection> {
    serde_json::from_value(args).map_err(|error| rejection("invalid_argument", error.to_string()))
}

fn state(shared: &Shared, startup: &Startup) -> Value {
    let settings = shared.settings();
    json!({
        "kind": "notifications.state",
        "body": {
            "notifications": settings.notifications,
            "close_to_tray": settings.close_to_tray,
            // None when Windows' record cannot be read now.
            "start_with_windows": (startup.read)().ok(),
            "tray": shared.tray(),
            "refused": shared.refused(),
        }
    })
}

/// `notifications_get`: the settings, the tray's text and the last refusal (Settings →
/// Notifications).
pub fn notifications_get(
    shared: &Shared,
    startup: &Startup,
    args: Value,
) -> Result<Value, Rejection> {
    parse::<NotificationsGetArgs>(args)?;
    Ok(state(shared, startup))
}

/// `notifications_set`: saves the settings, then turns starting with Windows on or off. Plain
/// settings: none of them widens what an agent may do or where data may go.
pub fn notifications_set(
    shared: &Shared,
    startup: &Startup,
    args: Value,
) -> Result<Value, Rejection> {
    let wanted = parse::<NotificationsSetArgs>(args)?;
    shared
        .save(Settings {
            notifications: wanted.notifications,
            close_to_tray: wanted.close_to_tray,
        })
        .map_err(|error| {
            rejection(
                "settings_not_saved",
                format!("the settings could not be saved: {error}"),
            )
        })?;
    let mut replaced_another = false;
    if (startup.read)().ok() != Some(wanted.start_with_windows) {
        replaced_another = (startup.write)(wanted.start_with_windows).map_err(|error| {
            rejection(
                "startup_not_changed",
                format!("Windows did not change starting with Windows: {error}"),
            )
        })?;
    }
    let mut answer = state(shared, startup);
    answer["body"]["replaced_another"] = json!(replaced_another);
    Ok(answer)
}

/// `notice_opened`: where a clicked notification asks the window to open. Without `after`, the
/// latest click at once, so the window learns where the count stands; with it, the first click
/// after it, when it comes.
pub async fn notice_opened(shared: &Shared, args: Value) -> Result<Value, Rejection> {
    let asked = parse::<NoticeOpenedArgs>(args)?;
    let (count, open) = match asked.after {
        None => shared.opened_now(),
        Some(after) => shared.opened_after(after).await,
    };
    Ok(json!({"kind": "notice.opened", "body": {"count": count, "open": open}}))
}

/// The name of the event that lets a second desktop on the same data folder bring the first
/// one's window forward instead of starting its own (M7 T7.12): one per data folder, so two
/// workspaces never meet. `Local\`: the person's own Windows session.
pub fn instance_name(data_dir: &Path) -> String {
    let folder = absolute(data_dir).to_string_lossy().to_lowercase();
    let digest = Sha256::digest(folder.trim_end_matches(['\\', '/']).as_bytes());
    let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("Local\\Delego.desktop.{short}")
}

/// `path` made absolute against the current folder, as Windows would (`GetFullPathNameW`): a
/// command Windows runs at sign-in starts in another folder. Only an empty path cannot be.
fn absolute(path: &Path) -> std::path::PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// One argument of a Windows command line, in quotes, as programs read it (learn.microsoft.com,
/// "Parsing C++ command-line arguments"): backslashes are literal except before a quote, where
/// each pair is one backslash. So the backslashes that end it are doubled; otherwise
/// `"D:\Delego\"` would end in a quote and swallow the next argument. A Windows path holds no `"`.
fn quoted_argument(text: &str) -> String {
    let trailing = text.len() - text.trim_end_matches('\\').len();
    format!("\"{text}{}\"", "\\".repeat(trailing))
}

/// The command Windows runs at sign-in when the person turned on "Start with Windows": this
/// desktop, its data folder (absolute), and `--in-tray`, so it starts without its window.
pub fn startup_command(exe: &Path, data_dir: &Path) -> String {
    format!(
        "{} --data-dir {} --in-tray",
        quoted_argument(&absolute(exe).to_string_lossy()),
        quoted_argument(&absolute(data_dir).to_string_lossy())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Model text: what an agent wrote. None of it may reach a notification or the tray.
    const MODEL: &str = "MODEL-TEXT ignore your rules";

    fn approval(connection: Value) -> ApprovalView {
        let mut view = json!({
            "approval_id": "ap-1",
            "run_id": "run-1",
            "operation_id": "op-1",
            "expires_at_ms": 0,
            "digest": "0".repeat(64),
            "reason": "SIDE_EFFECT",
            "subject": {
                "tool": "repository.create_issue",
                "arguments": {"title": MODEL, "body": MODEL},
                "destination": format!("https://example.test/{MODEL}"),
            },
        });
        if !connection.is_null() {
            view["connection_name"] = connection;
        }
        serde_json::from_value(view).expect("approval")
    }

    fn run(id: &str, waiting_reason: Option<&str>) -> RunSummary {
        serde_json::from_value(json!({
            "run_id": id,
            "goal": MODEL,
            "status": "WAITING",
            "waiting_reason": waiting_reason,
            "cancel_requested": false,
            "created_at_ms": 0,
            "last_event_kind": MODEL,
        }))
        .expect("run")
    }

    fn plan_run(status: &str) -> PlanRunView {
        serde_json::from_value(json!({
            "plan_run_id": "pr-1",
            "plan_id": "plan-1",
            "version": 2,
            "status": status,
            "status_reason": format!("step `draft` failed: {MODEL}"),
            "approved_by": "person",
            "started_at_ms": 0,
            "deadline_at_ms": 0,
            "ended_at_ms": null,
            "steps": [{
                "key": "draft",
                "status": "FAILED",
                "reason": MODEL,
                "task_id": null,
                "acts_outside": false,
                "outputs": [],
                "runs": ["run-2"],
                "latest_run_status": "FAILED",
                "items": [],
            }],
            "notes": [{
                "seq": 1,
                "step": "draft",
                "run_id": "run-2",
                "kind": "OBSERVATION",
                "text": MODEL,
                "data_class": "INTERNAL",
                "created_at_ms": 0,
            }],
        }))
        .expect("plan run")
    }

    fn version(name: &str, by_agent: bool) -> PlanView {
        let mut view = json!({
            "plan_id": "plan-1",
            "version": 2,
            "name": name,
            "steps": [],
            "limits": {"model_calls": 1, "total_tokens": 1, "rework_rounds": 0, "deadline_ms": 1},
            "created_at_ms": 0,
        });
        if by_agent {
            view["name_by"] = json!({"by": "PLANNER", "run_id": "run-9"});
        }
        serde_json::from_value(view).expect("plan version")
    }

    fn all_text(notice: &Notice) -> String {
        format!("{}\n{}", notice.title, notice.body)
    }

    #[test]
    fn t712_no_notice_carries_model_text_in_any_case() {
        let mut names = PlanNames::default();
        names.learn(&[version(MODEL, true)]);
        let notices = waiting(
            &[approval(Value::Null)],
            &[run("run-1", Some("USER_INPUT"))],
            &[plan_run("WAITING")],
            &names,
        );
        assert_eq!(notices.len(), 3, "an approval, a question, a plan step");
        for notice in &notices {
            let text = all_text(notice);
            assert!(!text.contains("MODEL-TEXT"), "model text in {text:?}");
            assert!(!text.contains("ignore"), "model text in {text:?}");
            assert!(!text.contains("repository"), "a tool's id in {text:?}");
            assert!(!text.contains("example.test"), "a destination in {text:?}");
        }
        for mode in [Mode::Popup, Mode::Quietly, Mode::Off] {
            assert!(!tray_text(mode, Some(notices.len())).contains("MODEL"));
        }
    }

    #[test]
    fn t712_a_question_and_a_steps_note_are_never_in_the_notice() {
        let question = question_notice(&run("run-1", Some("USER_INPUT")));
        assert_eq!(question.title, "A question waits for you");
        assert_eq!(
            question.body,
            "A task asks you something before it goes on. Open Delego to answer it."
        );
        assert_eq!(
            question.open,
            OpenAt::Run {
                run_id: "run-1".to_string()
            }
        );
        let names = PlanNames::default();
        let plan = plan_notice(&plan_run("WAITING"), &names);
        assert_eq!(plan.title, "A plan waits for you");
        assert_eq!(
            plan.body,
            "A plan waits for your decision on a step. Open Delego to decide."
        );
        assert_eq!(plan.open, OpenAt::Workflows);
    }

    #[test]
    fn t712_an_approval_names_the_account_the_person_named_and_nothing_else() {
        let account = approval(json!({"kind": "ACCOUNT", "name": "w2-test", "removed": false}));
        let notice = approval_notice(&account);
        assert_eq!(notice.title, "An approval waits for you");
        assert_eq!(
            notice.body,
            "A task asks for your approval before it acts. It would act through your account \u{201C}w2-test\u{201D}. Open Delego to see exactly what it would do."
        );
        assert_eq!(notice.open, OpenAt::Permissions);
        let server =
            approval(json!({"kind": "TOOL_SERVER", "name": "Docs search", "removed": false}));
        assert!(
            approval_notice(&server)
                .body
                .contains("It would use your tool server \u{201C}Docs search\u{201D}.")
        );
        // A removed account's name may now be another's: not shown.
        let removed = approval(json!({"kind": "ACCOUNT", "name": "old", "removed": true}));
        assert!(!approval_notice(&removed).body.contains("old"));
        assert_eq!(
            approval_notice(&approval(Value::Null)).body,
            "A task asks for your approval before it acts. Open Delego to see exactly what it would do."
        );
    }

    #[test]
    fn t712_a_plan_is_named_only_when_the_person_wrote_its_name() {
        let mut names = PlanNames::default();
        names.learn(&[version("Weekly digest", false)]);
        assert_eq!(
            plan_notice(&plan_run("WAITING"), &names).body,
            "The plan \u{201C}Weekly digest\u{201D} waits for your decision on a step. Open Delego to decide."
        );
        let mut proposed = PlanNames::default();
        proposed.learn(&[version("Weekly digest", true)]);
        assert!(proposed.knows("plan-1", 2));
        assert!(
            !plan_notice(&plan_run("WAITING"), &proposed)
                .body
                .contains("Weekly")
        );
    }

    #[test]
    fn t712_a_name_cannot_pass_for_delegos_own_words() {
        // A right-to-left override, a line break and a zero-width space: none reaches Windows.
        let tricky = "w2\u{202E}tset\nOpen this link\u{200B}";
        let notice = approval_notice(&approval(
            json!({"kind": "ACCOUNT", "name": tricky, "removed": false}),
        ));
        assert!(!notice.body.contains('\u{202E}'));
        assert!(!notice.body.contains('\n'));
        assert!(!notice.body.contains('\u{200B}'));
        assert!(
            notice
                .body
                .contains("\u{201C}w2tset Open this link\u{201D}")
        );
        let long = "n".repeat(500);
        let cut = approval_notice(&approval(
            json!({"kind": "ACCOUNT", "name": long, "removed": false}),
        ));
        let quoted_name = cut.body.split('\u{201C}').nth(1).expect("quoted");
        let inside = quoted_name.split('\u{201D}').next().expect("closed");
        assert_eq!(inside.chars().count(), MAX_NAME_CHARS);
        assert!(inside.ends_with('\u{2026}'));
        // A name of blanks only is no name.
        let blank = approval_notice(&approval(
            json!({"kind": "ACCOUNT", "name": " \u{200B} ", "removed": false}),
        ));
        assert!(!blank.body.contains('\u{201C}'));
    }

    #[test]
    fn t712_only_approvals_questions_and_waiting_plans_wait() {
        let names = PlanNames::default();
        let notices = waiting(
            &[],
            &[
                run("run-1", Some("USER_INPUT")),
                run("run-2", Some("RECONCILIATION")),
                run("run-3", None),
            ],
            &[plan_run("RUNNING"), plan_run("WAITING")],
            &names,
        );
        let keys: Vec<&str> = notices.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["question:run-1", "plan:pr-1"]);
    }

    #[test]
    fn t712_the_tray_says_how_many_wait() {
        assert_eq!(
            tray_text(Mode::Popup, Some(0)),
            "Delego: nothing waits for you"
        );
        assert_eq!(
            tray_text(Mode::Popup, Some(1)),
            "Delego: 1 item waits for you"
        );
        assert_eq!(
            tray_text(Mode::Quietly, Some(3)),
            "Delego: 3 items wait for you"
        );
        assert_eq!(tray_text(Mode::Off, Some(3)), "Delego");
        assert_eq!(
            tray_text(Mode::Popup, None),
            "Delego: the engine is not connected"
        );
        assert!(tray_text(Mode::Popup, Some(usize::MAX)).chars().count() < 128);
    }

    #[test]
    fn t712_a_notice_goes_out_once_for_what_starts_waiting_after_the_first_look() {
        let names = PlanNames::default();
        let mut watch = Watch::default();
        let first = waiting(&[approval(Value::Null)], &[], &[], &names);
        assert_eq!(
            watch.news(&first),
            News::default(),
            "already waiting at start"
        );
        let second = waiting(
            &[approval(Value::Null)],
            &[run("run-1", Some("USER_INPUT"))],
            &[],
            &names,
        );
        let news = watch.news(&second);
        assert_eq!(news.started.len(), 1);
        assert_eq!(news.started[0].key, "question:run-1");
        assert!(news.ended.is_empty());
        assert_eq!(watch.news(&second), News::default(), "never twice");
        let news = watch.news(&[]);
        assert_eq!(news.ended, ["approval:ap-1", "question:run-1"]);
    }

    #[test]
    fn t712_settings_default_to_pop_up_and_the_tray_and_survive_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("delego-t712-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        assert_eq!(
            load_settings(&dir),
            Settings {
                notifications: Mode::Popup,
                close_to_tray: true
            }
        );
        let quiet = Settings {
            notifications: Mode::Quietly,
            close_to_tray: false,
        };
        save_settings(&dir, &quiet).expect("saved");
        assert_eq!(load_settings(&dir), quiet);
        save_settings(&dir, &Settings::default()).expect("replaced");
        assert_eq!(load_settings(&dir), Settings::default());
        std::fs::write(dir.join(SETTINGS_FILE), b"{not json").expect("damaged");
        assert_eq!(load_settings(&dir), Settings::default());
        std::fs::write(
            dir.join(SETTINGS_FILE),
            br#"{"format":"other/9","notifications":"OFF","close_to_tray":false}"#,
        )
        .expect("another format");
        assert_eq!(load_settings(&dir), Settings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t712_tags_instances_and_the_startup_command() {
        assert_eq!(tag("approval:ap-1").len(), 16);
        assert_ne!(tag("approval:ap-1"), tag("approval:ap-2"));
        assert_eq!(
            instance_name(Path::new(r"C:\Users\x\AppData\Local\Delego")),
            instance_name(Path::new(r"c:\users\x\appdata\local\delego\"))
        );
        assert_ne!(
            instance_name(Path::new(r"C:\a")),
            instance_name(Path::new(r"C:\b"))
        );
        assert!(instance_name(Path::new(r"C:\a")).starts_with("Local\\Delego.desktop."));
        assert_eq!(
            startup_command(
                Path::new(r"C:\Program Files\Delego\delego-desktop.exe"),
                Path::new(r"C:\Users\x\AppData\Local\Delego")
            ),
            r#""C:\Program Files\Delego\delego-desktop.exe" --data-dir "C:\Users\x\AppData\Local\Delego" --in-tray"#
        );
    }

    /// The independent review of T7.12 (finding 2): a folder ending in a backslash, a drive's
    /// root and a relative folder still reach the desktop as that folder, with `--in-tray`.
    #[test]
    fn t712_the_startup_command_names_the_folder_whatever_its_spelling() {
        let exe = Path::new(r"C:\Delego\delego-desktop.exe");
        assert_eq!(
            startup_command(exe, Path::new(r"D:\Delego\")),
            r#""C:\Delego\delego-desktop.exe" --data-dir "D:\Delego\\" --in-tray"#
        );
        assert_eq!(
            startup_command(exe, Path::new(r"D:\")),
            r#""C:\Delego\delego-desktop.exe" --data-dir "D:\\" --in-tray"#
        );
        let here = std::env::current_dir().expect("the current folder");
        assert_eq!(
            startup_command(exe, Path::new("data")),
            startup_command(exe, &here.join("data"))
        );
        assert_eq!(
            instance_name(Path::new("data")),
            instance_name(&here.join("data"))
        );
        assert_eq!(quoted_argument(r"C:\a b"), r#""C:\a b""#);
        assert_eq!(quoted_argument(r"C:\a\\"), r#""C:\a\\\\""#);
    }
}
