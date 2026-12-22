//! Delego desktop shell (ADR-007, ADR-008): renders state, submits commands, holds no
//! authority.
//!
//! The WebView reaches Core only through the commands below (T3.2). Each takes its arguments
//! as one JSON object, `args`, and goes through `delego_client::shell`, which rejects anything
//! malformed before it reaches Core and passes back only an answer of the expected kind. The
//! capability file grants exactly these commands; no plugin is enabled and no Tauri core
//! permission is granted, so the WebView has no filesystem, shell, HTTP, opener or event access.
//!
//! At start the shell links to Core through `delego_client::CoreLink` (T3.1), which checks that
//! the server is the `delego-engine.exe` beside this executable and starts Core, as an
//! independent process, when none runs (architecture.md §5.1). Closing the window never stops
//! Core.

use delego_client::CoreLink;
use delego_client::notices::{self, Notice, Shared, Startup, Watcher};
use delego_client::shell::{
    self, ConfirmationText, EnteredKey, Installer, KeyFor, KeyPrompt, Pick, Rejection,
};
use delego_protocol::{HealthGet, Message};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Builder, Manager, RunEvent, Runtime, State, WindowEvent};
use tokio::sync::oneshot;

include!("command_names.rs");

type Link<'a> = State<'a, Arc<CoreLink>>;
type Answer = Result<Value, Rejection>;

// One command per entry of COMMANDS, each passing its own name to the surface. Written out, not
// generated: the list is short and each line is easy to check against COMMANDS.

#[tauri::command]
async fn health(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "health", args).await
}

#[tauri::command]
async fn task_submit(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "task_submit", args).await
}

#[tauri::command]
async fn task_brief(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "task_brief", args).await
}

#[tauri::command]
async fn run_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_get", args).await
}

#[tauri::command]
async fn run_cancel(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_cancel", args).await
}

#[tauri::command]
async fn run_answer(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_answer", args).await
}

#[tauri::command]
async fn run_check(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_check", args).await
}

#[tauri::command]
async fn run_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_list", args).await
}

/// The run's events go to `events`, a channel the WebView made, in order (T3.3); the command
/// returns when the run has finished, when the window went away, or with a rejection.
#[tauri::command]
async fn run_watch(link: Link<'_>, args: Value, events: Channel<Value>) -> Answer {
    shell::watch(link.inner(), args, &mut |item| events.send(item).is_ok()).await
}

#[tauri::command]
async fn approval_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "approval_list", args).await
}

/// Shows the native confirmation for `text`, modal to the window `owner` (0 for none), and says
/// whether the user confirmed. The application's is [`native_confirmation`]; the Q8 tests give
/// their own, so they run without a window.
pub type ShowConfirmation = Arc<dyn Fn(&ConfirmationText, isize) -> bool + Send + Sync>;

/// The Windows task dialog of `delego_win::dialog` (ADR-012): any failure counts as not
/// confirmed.
pub fn native_confirmation() -> ShowConfirmation {
    Arc::new(|text: &ConfirmationText, owner: isize| {
        let shown = delego_win::dialog::Confirmation {
            title: &text.title,
            instruction: &text.instruction,
            content: &text.content,
            confirm_label: &text.confirm_label,
            cancel_label: &text.cancel_label,
            verification: &text.verification,
        };
        delego_win::dialog::confirm(owner, &shown).unwrap_or(false)
    })
}

/// Shows the native file or folder dialog for `pick`, modal to the window `owner` (0 for none),
/// and answers with the path the person chose, or `None`. The application's is
/// [`native_chooser`]; the Q8 tests give their own (T3.7).
pub type ChoosePath = Arc<dyn Fn(Pick, isize) -> Option<PathBuf> + Send + Sync>;

/// The Windows Common Item Dialog of `delego_win::files`: a document file of the types Core
/// reads, a file for the inbox (the same types), or a skill's folder. Any failure counts as
/// nothing chosen.
pub fn native_chooser() -> ChoosePath {
    Arc::new(|pick: Pick, owner: isize| {
        let documents = [(
            "Documents Delego reads (*.md, *.txt, *.csv, *.json)",
            "*.md;*.txt;*.csv;*.json",
        )];
        let proof_title;
        let choice = match pick {
            Pick::Document => delego_win::files::Choice::File {
                title: "Delego: add a document",
                filters: &documents,
            },
            Pick::SkillFolder => delego_win::files::Choice::Folder {
                title: "Delego: choose a skill's folder to import",
            },
            Pick::InboxFile => delego_win::files::Choice::File {
                title: "Delego: add a file to the inbox",
                filters: &documents,
            },
            // M7 T7.3: "Back up to…"; Core refuses a folder inside its data folder.
            Pick::BackupFolder => delego_win::files::Choice::Folder {
                title: "Delego: choose a folder for the backup",
            },
            // M7 T7.4: the backup to restore; the engine checks it whole before copying.
            Pick::RestoreFolder => delego_win::files::Choice::Folder {
                title: "Delego: choose the backup to restore (a delego-backup-… folder)",
            },
            // M7 T7.10: "Export proof…"; Core refuses a folder inside its data folder. The title
            // names the task's data class (independent review, finding 5).
            Pick::ProofFolder(class) => {
                proof_title = format!(
                    "Delego: choose a folder for this task's proof (it holds the task's content \
                     in clear; data class: {})",
                    class.words()
                );
                delego_win::files::Choice::Folder {
                    title: &proof_title,
                }
            }
            // M7 T7.8: an update package; Core copies and checks it before anything else.
            Pick::UpdatePackage => delego_win::files::Choice::File {
                title: "Delego: install an update from a file",
                filters: &[(
                    "Delego update packages (*.delego-package)",
                    "*.delego-package",
                )],
            },
            // M8 T8.5: a knowledge schema's file; Core reads and checks it, and does not enable
            // it.
            Pick::KnowledgeSchema => delego_win::files::Choice::File {
                title: "Delego: add a knowledge schema",
                filters: &[("Knowledge schemas, JSON (*.json)", "*.json")],
            },
            // M7 T7.11: where to save the diagnostics file; the shell writes it.
            Pick::DiagnosticsFile(at_ms) => {
                let file_name = delego_client::diagnostics::file_name(at_ms);
                let save = delego_win::files::Save {
                    title: "Delego: save diagnostics",
                    file_name: &file_name,
                    extension: "json",
                    filter: ("Diagnostics, JSON (*.json)", "*.json"),
                };
                return delego_win::files::save(owner, &save).ok().flatten();
            }
            // M5 T5.6: where to save a table's CSV copy; the shell writes it.
            Pick::TableCsv => {
                let save = delego_win::files::Save {
                    title: "Delego: save a copy of the table as CSV",
                    file_name: "table.csv",
                    extension: "csv",
                    filter: ("CSV, comma-separated (*.csv)", "*.csv"),
                };
                return delego_win::files::save(owner, &save).ok().flatten();
            }
        };
        delego_win::files::choose(owner, &choice).ok().flatten()
    })
}

/// Shows the Windows credential prompt for a provider's key, modal to the window `owner`, and
/// answers with what the person typed (`None` if they cancelled) or why the prompt failed. The
/// application's is [`native_key_prompt`]; the Q8 tests give their own (T3.8).
pub type PromptKey =
    Arc<dyn Fn(&KeyPrompt, isize) -> Result<Option<EnteredKey>, String> + Send + Sync>;

/// Stores a key under a credential name. The application's is [`native_key_store`].
pub type StoreKey = Arc<dyn Fn(&str, &EnteredKey) -> Result<(), String> + Send + Sync>;

/// The Windows credential prompt of `delego_win::prompt`; the key leaves it only as an
/// [`EnteredKey`], and the prompt's own copy is zeroed when it is dropped here.
pub fn native_key_prompt() -> PromptKey {
    Arc::new(|prompt: &KeyPrompt, owner: isize| {
        let (caption, message) = match &prompt.what {
            KeyFor::Provider { provider_id } => (
                "Delego: a provider's key",
                format!(
                    "Type the key of the provider \"{provider_id}\" in the Password box; the user name box is not used. Delego stores it in Windows Credential Manager as {} and never shows it.",
                    prompt.credential_ref
                ),
            ),
            KeyFor::Account {
                name,
                connector_label,
                destination,
            } => (
                "Delego: an account's token",
                format!(
                    "Paste the token of the account \"{name}\" ({connector_label}, {destination}) in the Password box; the user name box is not used. Delego stores it in Windows Credential Manager as {} and never shows it.",
                    prompt.credential_ref
                ),
            ),
        };
        match delego_win::prompt::prompt_for_key(owner, caption, &message) {
            Ok(Some(prompted)) => EnteredKey::from_utf16(prompted.units())
                .map(Some)
                .ok_or_else(|| "the key is not text".to_string()),
            Ok(None) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    })
}

/// Windows Credential Manager, a generic credential kept on this computer only, as Delego reads
/// it (ADR-021). Stored only if it then reads back as entered (M5 T5.2, `ideas.md` I-11).
pub fn native_key_store() -> StoreKey {
    use delego_win::credentials::{CONFIRMATION, WindowsVault, write_confirmed};
    Arc::new(|target: &str, key: &EnteredKey| {
        write_confirmed(&WindowsVault, target, key.as_str(), &CONFIRMATION)
            .map_err(|error| error.to_string())
    })
}

/// The key prompt and store in use, and whether a prompt is open: one at a time.
struct KeyPrompts {
    prompt: PromptKey,
    store: StoreKey,
    open: Arc<AtomicBool>,
}

/// Shows the key prompt on the main thread, modal to the main window, one at a time.
fn ask_for_key<R: Runtime>(
    app: &AppHandle<R>,
    keys: &KeyPrompts,
    asked: KeyPrompt,
) -> Result<oneshot::Receiver<Result<Option<EnteredKey>, String>>, Rejection> {
    if keys.open.swap(true, Ordering::SeqCst) {
        return Err(Rejection {
            code: "dialog_open".to_string(),
            message: "a key prompt is already open".to_string(),
        });
    }
    let owner = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |handle| handle.0 as isize);
    let (answer, answered) = oneshot::channel();
    let prompt = keys.prompt.clone();
    let open = keys.open.clone();
    let shown = app.run_on_main_thread(move || {
        let entered = prompt(&asked, owner);
        open.store(false, Ordering::SeqCst);
        let _ = answer.send(entered);
    });
    if shown.is_err() {
        keys.open.store(false, Ordering::SeqCst);
        return Err(Rejection {
            code: "internal".to_string(),
            message: "the key prompt could not be shown".to_string(),
        });
    }
    Ok(answered)
}

/// Enters a provider's key (T3.8): the WebView names the provider; the person types the key in
/// the Windows prompt; the shell stores it in Credential Manager. The key reaches neither the
/// WebView nor Core.
#[tauri::command]
async fn key_enter<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    keys: State<'_, KeyPrompts>,
    args: Value,
) -> Answer {
    let ask = |asked: KeyPrompt| ask_for_key(&app, keys.inner(), asked);
    let store = |target: &str, key: &EnteredKey| (keys.store)(target, key);
    shell::enter_key(link.inner(), args, &ask, &store).await
}

/// Enters an account's token (T4.2): the WebView names the account; the person pastes the
/// token in the Windows prompt; the shell stores it in Credential Manager under the account's
/// own name. The token reaches neither the WebView nor Core.
#[tauri::command]
async fn token_enter<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    keys: State<'_, KeyPrompts>,
    args: Value,
) -> Answer {
    let ask = |asked: KeyPrompt| ask_for_key(&app, keys.inner(), asked);
    let store = |target: &str, key: &EnteredKey| (keys.store)(target, key);
    shell::enter_token(link.inner(), args, &ask, &store).await
}

#[tauri::command]
async fn account_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "account_list", args).await
}

#[tauri::command]
async fn agent_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "agent_list", args).await
}

#[tauri::command]
async fn agent_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "agent_get", args).await
}

#[tauri::command]
async fn account_add<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "account_add", args).await
}

#[tauri::command]
async fn account_remove(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "account_remove", args).await
}

/// M9 T9.7 (ADR-036, 1): a source is added only in the native confirmation.
#[tauri::command]
async fn source_add<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "source_add", args).await
}

/// M9 T9.9: the sources, one with its latest syncs, "Sync now" and "Remove…".
#[tauri::command]
async fn source_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "source_list", args).await
}

#[tauri::command]
async fn source_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "source_get", args).await
}

#[tauri::command]
async fn source_sync(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "source_sync", args).await
}

#[tauri::command]
async fn source_remove(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "source_remove", args).await
}

/// The file dialog in use, and whether one is open: one at a time.
struct Choosers {
    choose: ChoosePath,
    open: Arc<AtomicBool>,
}

/// Starts an update's installer once Core has stopped for it (M7 T7.8). The application's is
/// [`native_installer`]; the Q8 tests give their own.
pub type StartUpdate = Arc<dyn Fn(&Installer) -> Result<(), Rejection> + Send + Sync>;

/// Opens the installer so that nothing can write it, checks its size and SHA-256 once more
/// (`delego_client::shell::open_installer`), and, while it holds it, starts it outside the
/// shell's job with exactly `"<installer>" <arguments>`: silent, Delego started again on the
/// same data folder once installed. The shell then exits (`update_choose`). Never inside a job
/// the shell cannot leave, where closing it would stop the install half way (independent review
/// of T7.8): then nothing is started, and the window says why.
pub fn native_installer() -> StartUpdate {
    Arc::new(|installer: &Installer| {
        use std::os::windows::process::CommandExt;
        let _held = shell::open_installer(installer)?;
        let mut command = std::process::Command::new(&installer.path);
        command
            .raw_arg(&installer.arguments)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        delego_win::spawn_outside_job(&mut command)
            .map(|_| ())
            .map_err(|error| Rejection {
                code: "not_installed".to_string(),
                message: format!(
                    "nothing was installed: the installer did not start ({error}). If Delego was \
                     started from another program, open it from the Start menu and install the \
                     update again"
                ),
            })
    })
}

/// The installer start in use (M7 T7.8).
struct Installers {
    start: StartUpdate,
}

/// The confirmation in use, and whether one is open: one at a time, so a compromised WebView
/// cannot stack confirmations behind the one the user is reading.
struct Confirmations {
    show: ShowConfirmation,
    open: Arc<AtomicBool>,
}

/// Shows `text` in the native confirmation on the main thread, modal to the main window, one
/// at a time; the receiver answers whether the person confirmed.
fn ask_to_confirm<R: Runtime>(
    app: &AppHandle<R>,
    confirmations: &Confirmations,
    text: ConfirmationText,
) -> Result<oneshot::Receiver<bool>, Rejection> {
    if confirmations.open.swap(true, Ordering::SeqCst) {
        return Err(Rejection {
            code: "confirmation_open".to_string(),
            message: "a confirmation is already open".to_string(),
        });
    }
    let owner = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |handle| handle.0 as isize);
    let (answer, answered) = oneshot::channel();
    let show = confirmations.show.clone();
    let open = confirmations.open.clone();
    let shown = app.run_on_main_thread(move || {
        let confirmed = show(&text, owner);
        open.store(false, Ordering::SeqCst);
        let _ = answer.send(confirmed);
    });
    if shown.is_err() {
        confirmations.open.store(false, Ordering::SeqCst);
        return Err(Rejection {
            code: "internal".to_string(),
            message: "the confirmation could not be shown".to_string(),
        });
    }
    Ok(answered)
}

/// Decides an approval (T3.4): the WebView names it and says approve or deny. Approve shows the
/// native confirmation on the main thread, from Core's own record (`delego_client::shell::decide`).
#[tauri::command]
async fn approval_decide<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    let ask = |text: ConfirmationText| ask_to_confirm(&app, &confirmations, text);
    shell::decide(link.inner(), args, &ask).await
}

/// A change that widens where data may go (ADR-012 amendment, M5 T5.16): sent as the WebView
/// asks; when Core needs the native confirmation, the shell shows the exact change and sends it
/// again only if the person confirms (`delego_client::shell::change`).
async fn confirmed_change<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    command: &str,
    args: Value,
) -> Answer {
    let ask = |text: ConfirmationText| ask_to_confirm(&app, &confirmations, text);
    shell::change(link.inner(), command, args, &ask).await
}

/// Shows the file dialog on the main thread, modal to the main window, one at a time.
fn ask_to_choose<R: Runtime>(
    app: &AppHandle<R>,
    choosers: &Choosers,
    pick: Pick,
) -> Result<oneshot::Receiver<Option<PathBuf>>, Rejection> {
    if choosers.open.swap(true, Ordering::SeqCst) {
        return Err(Rejection {
            code: "dialog_open".to_string(),
            message: "a file dialog is already open".to_string(),
        });
    }
    let owner = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
        .map_or(0, |handle| handle.0 as isize);
    let (answer, answered) = oneshot::channel();
    let choose = choosers.choose.clone();
    let open = choosers.open.clone();
    let shown = app.run_on_main_thread(move || {
        let chosen = choose(pick, owner);
        open.store(false, Ordering::SeqCst);
        let _ = answer.send(chosen);
    });
    if shown.is_err() {
        choosers.open.store(false, Ordering::SeqCst);
        return Err(Rejection {
            code: "internal".to_string(),
            message: "the file dialog could not be shown".to_string(),
        });
    }
    Ok(answered)
}

/// Adds a document (T3.7): the WebView gives only the class; the person chooses the file in
/// the native dialog, and the shell sends its path to Core.
#[tauri::command]
async fn document_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::add_document(link.inner(), args, &ask).await
}

/// Adds a file to the inbox (T3.9): the WebView gives nothing; the person chooses the file in
/// the native dialog, and the shell sends its path to Core.
#[tauri::command]
async fn inbox_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::add_to_inbox(link.inner(), args, &ask).await
}

#[tauri::command]
async fn grant_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "grant_list", args).await
}

#[tauri::command]
async fn grant_revoke(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "grant_revoke", args).await
}

// M5 T5.12: remote tool servers. Adding one and approving a tool are completed only by the
// native confirmation (`delego_client::shell::change`); the rest narrows or only reads.
#[tauri::command]
async fn tool_server_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "tool_server_list", args).await
}

#[tauri::command]
async fn tool_server_add<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "tool_server_add", args).await
}

#[tauri::command]
async fn tool_server_refresh(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "tool_server_refresh", args).await
}

#[tauri::command]
async fn tool_server_remove(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "tool_server_remove", args).await
}

/// Approving a tool shows the tool as Core lists it in the native confirmation; refusing one
/// narrows and is sent as asked (Core needs no confirmation for it).
// M5 T5.8: curated memory. Keeping and correcting are completed only by the native
// confirmation (`delego_client::shell::change`); rejecting narrows and listing only reads.
#[tauri::command]
async fn memory_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "memory_list", args).await
}

#[tauri::command]
async fn memory_keep<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "memory_keep", args).await
}

#[tauri::command]
async fn memory_reject(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "memory_reject", args).await
}

/// M6 T6.8: proposes a plan step's observation as memory; it is kept only in Library → Memory.
#[tauri::command]
async fn memory_propose_note(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "memory_propose_note", args).await
}

#[tauri::command]
async fn memory_correct<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "memory_correct", args).await
}

// M5 T5.10: routines. Enabling one lets its tasks run with no one watching, so it is completed
// only by the native confirmation (`delego_client::shell::change`); the rest is sent as asked.
#[tauri::command]
async fn routine_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "routine_list", args).await
}

#[tauri::command]
async fn routine_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "routine_get", args).await
}

#[tauri::command]
async fn routine_add(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "routine_add", args).await
}

#[tauri::command]
async fn routine_update(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "routine_update", args).await
}

#[tauri::command]
async fn routine_disable(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "routine_disable", args).await
}

// M6 T6.5 (ADR-034): plans. Starting a run of one lets its steps run with no one watching in
// between, so it completes only in the native confirmation; the rest is sent as asked.
#[tauri::command]
async fn plan_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_list", args).await
}

#[tauri::command]
async fn plan_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_get", args).await
}

#[tauri::command]
async fn plan_run_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_run_get", args).await
}

#[tauri::command]
async fn plan_add(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_add", args).await
}

#[tauri::command]
async fn plan_update(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_update", args).await
}

#[tauri::command]
async fn plan_start<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "plan_start", args).await
}

#[tauri::command]
async fn plan_stop(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_stop", args).await
}

#[tauri::command]
async fn plan_retry(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_retry", args).await
}

// M6 T6.7: the person saves a planning agent's proposal as a draft; running it is confirmed
// natively, as for any version.
#[tauri::command]
async fn plan_propose(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "plan_propose", args).await
}

// M5 T5.13, Agent Studio: a skill written from a template, its trial task, an agent made with it.
#[tauri::command]
async fn skill_write(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "skill_write", args).await
}

#[tauri::command]
async fn skill_trial(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "skill_trial", args).await
}

#[tauri::command]
async fn agent_add(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "agent_add", args).await
}

// M5 T5.13: a tool disabled in the catalogue; enabling it again only in the native
// confirmation.
#[tauri::command]
async fn tool_disable(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "tool_disable", args).await
}

#[tauri::command]
async fn tool_enable<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "tool_enable", args).await
}

#[tauri::command]
async fn routine_enable<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "routine_enable", args).await
}

#[tauri::command]
async fn tool_review<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "tool_review", args).await
}

/// Saves a table's CSV copy (M5 T5.6): the WebView names only the artifact; the person chooses
/// where in the Windows save dialog, and the shell writes the file.
#[tauri::command]
async fn table_save_csv<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::save_table_csv(link.inner(), args, &ask).await
}

/// Imports a skill (T3.7): the person chooses its folder in the native dialog.
#[tauri::command]
async fn skill_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::import_skill(link.inner(), args, &ask).await
}

/// Makes a backup in a folder the person chooses in the native dialog (M7 T7.3).
#[tauri::command]
async fn backup_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::backup_to(link.inner(), args, &ask).await
}

/// Writes a task's proof into a folder the person chooses in the native dialog (M7 T7.10).
#[tauri::command]
async fn run_export_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::export_run_to(link.inner(), args, &ask).await
}

/// Whether this data folder has no workspace yet (M7 T7.4).
#[tauri::command]
async fn workspace_get(link: Link<'_>, args: Value) -> Answer {
    shell::workspace_state(link.inner(), args)
}

/// Starts a new workspace in the empty data folder (M7 T7.4).
#[tauri::command]
async fn workspace_new(link: Link<'_>, args: Value) -> Answer {
    shell::start_workspace(link.inner(), args).await
}

/// Restores a backup the person chooses in the native dialog into the empty data folder (M7
/// T7.4).
#[tauri::command]
async fn restore_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::restore_from(link.inner(), args, &ask).await
}

/// Which keys and tokens Delego needs and whether each is stored here (M7 T7.4).
#[tauri::command]
async fn credential_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "credential_list", args).await
}

/// The version Core runs and how the last update ended (M7 T7.8).
#[tauri::command]
async fn update_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "update_get", args).await
}

/// How long a run's content is kept after the run ends, and the last sweep (M7 T7.9).
#[tauri::command]
async fn retention_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "retention_get", args).await
}

/// M7 T7.13: "Related" on a task's, an output's and a document's page.
#[tauri::command]
async fn relations_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "relations_get", args).await
}

// M8 T8.5: Library → Knowledge. A schema's file comes from the shell's dialog and is enabled as
// asked; an import's preview only reads; the import is completed only by the native
// confirmation, which shows Core's own preview (`delego_client::shell::change`).
#[tauri::command]
async fn knowledge_schema_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_schema_list", args).await
}

#[tauri::command]
async fn knowledge_schema_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::add_knowledge_schema(link.inner(), args, &ask).await
}

#[tauri::command]
async fn knowledge_schema_enable(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_schema_enable", args).await
}

#[tauri::command]
async fn knowledge_import_preview(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_import_preview", args).await
}

#[tauri::command]
async fn knowledge_import<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "knowledge_import", args).await
}

/// M8 T8.7: Library → Knowledge's review.
#[tauri::command]
async fn knowledge_entity_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_entity_list", args).await
}

#[tauri::command]
async fn knowledge_entity_show(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_entity_show", args).await
}

#[tauri::command]
async fn knowledge_review(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_review", args).await
}

#[tauri::command]
async fn knowledge_related(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_related", args).await
}

#[tauri::command]
async fn knowledge_decision_preview(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_decision_preview", args).await
}

#[tauri::command]
async fn knowledge_confirm<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "knowledge_confirm", args).await
}

#[tauri::command]
async fn knowledge_look<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "knowledge_look", args).await
}

#[tauri::command]
async fn knowledge_correct<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "knowledge_correct", args).await
}

#[tauri::command]
async fn knowledge_reject(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_reject", args).await
}

#[tauri::command]
async fn knowledge_merge<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "knowledge_merge", args).await
}

#[tauri::command]
async fn knowledge_merge_undo(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_merge_undo", args).await
}

#[tauri::command]
async fn knowledge_merge_reject(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "knowledge_merge_reject", args).await
}

/// M7 T7.11: Settings → Engine's diagnostics: facts and error kinds only.
#[tauri::command]
async fn diagnostics_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "diagnostics_get", args).await
}

/// M7 T7.11: "Check the database", on request.
#[tauri::command]
async fn database_check(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "database_check", args).await
}

/// M7 T7.11: "Save diagnostics…": the person chooses the file in the Windows save dialog, and
/// the shell writes it; the WebView names nothing.
#[tauri::command]
async fn diagnostics_save<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    args: Value,
) -> Answer {
    let ask = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    shell::save_diagnostics(link.inner(), args, &ask).await
}

/// Sets that rule: a plain setting, which widens nothing (M7 T7.9).
#[tauri::command]
async fn retention_set(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "retention_set", args).await
}

/// Installs an update from a file the person chooses in the native dialog (M7 T7.8, ADR-030):
/// Core checks it, the native confirmation shows it, Core stops for it, and the shell starts
/// its installer and exits; the installer starts Delego again
/// (`delego_client::shell::install_update`).
#[tauri::command]
async fn update_choose<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    choosers: State<'_, Choosers>,
    confirmations: State<'_, Confirmations>,
    installers: State<'_, Installers>,
    args: Value,
) -> Answer {
    let choose = |pick: Pick| ask_to_choose(&app, choosers.inner(), pick);
    let confirm = |text: ConfirmationText| ask_to_confirm(&app, &confirmations, text);
    let start = |installer: &Installer| (installers.start)(installer);
    let answer = shell::install_update(link.inner(), args, &choose, &confirm, &start).await;
    if answer.is_ok() {
        // The installer replaces this executable; it starts Delego again once it is done.
        app.exit(0);
    }
    answer
}

#[tauri::command]
async fn backup_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "backup_list", args).await
}

#[tauri::command]
async fn backup_now(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "backup_now", args).await
}

#[tauri::command]
async fn backup_verify(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "backup_verify", args).await
}

#[tauri::command]
async fn document_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "document_list", args).await
}

#[tauri::command]
async fn tool_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "tool_list", args).await
}

#[tauri::command]
async fn events_verify(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "events_verify", args).await
}

#[tauri::command]
async fn provider_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_list", args).await
}

#[tauri::command]
async fn provider_add<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "provider_add", args).await
}

#[tauri::command]
async fn provider_set_enabled(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_set_enabled", args).await
}

#[tauri::command]
async fn provider_remove(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_remove", args).await
}

#[tauri::command]
async fn provider_models(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_models", args).await
}

#[tauri::command]
async fn provider_test(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_test", args).await
}

#[tauri::command]
async fn model_enable(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "model_enable", args).await
}

#[tauri::command]
async fn model_qualify(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "model_qualify", args).await
}

#[tauri::command]
async fn skill_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "skill_list", args).await
}

#[tauri::command]
async fn skill_enable(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "skill_enable", args).await
}

#[tauri::command]
async fn artifact_list(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "artifact_list", args).await
}

#[tauri::command]
async fn artifact_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "artifact_get", args).await
}

#[tauri::command]
async fn passage_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "passage_get", args).await
}

#[tauri::command]
async fn data_policy_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "data_policy_get", args).await
}

#[tauri::command]
async fn data_policy_set<R: Runtime>(
    app: AppHandle<R>,
    link: Link<'_>,
    confirmations: State<'_, Confirmations>,
    args: Value,
) -> Answer {
    confirmed_change(app, link, confirmations, "data_policy_set", args).await
}

#[tauri::command]
async fn watchlist_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "watchlist_get", args).await
}

#[tauri::command]
async fn watchlist_set(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "watchlist_set", args).await
}

/// The app on any runtime: the real one in [`run`], the mock one in the Q8 tests.
pub fn build<R: Runtime>(
    builder: Builder<R>,
    link: Arc<CoreLink>,
    show_confirmation: ShowConfirmation,
    choose_path: ChoosePath,
    prompt_key: PromptKey,
    store_key: StoreKey,
    start_update: StartUpdate,
) -> tauri::Result<App<R>> {
    builder
        .manage(link)
        .manage(Installers {
            start: start_update,
        })
        .manage(Confirmations {
            show: show_confirmation,
            open: Arc::new(AtomicBool::new(false)),
        })
        .manage(Choosers {
            choose: choose_path,
            open: Arc::new(AtomicBool::new(false)),
        })
        .manage(KeyPrompts {
            prompt: prompt_key,
            store: store_key,
            open: Arc::new(AtomicBool::new(false)),
        })
        .invoke_handler(tauri::generate_handler![
            health,
            task_submit,
            task_brief,
            run_get,
            run_cancel,
            run_answer,
            run_check,
            run_list,
            run_watch,
            approval_list,
            approval_decide,
            events_verify,
            provider_list,
            provider_add,
            provider_set_enabled,
            provider_remove,
            provider_models,
            provider_test,
            model_enable,
            model_qualify,
            skill_list,
            skill_enable,
            artifact_list,
            artifact_get,
            passage_get,
            data_policy_get,
            data_policy_set,
            watchlist_get,
            watchlist_set,
            document_list,
            document_choose,
            skill_choose,
            tool_list,
            account_list,
            account_add,
            account_remove,
            source_add,
            source_list,
            source_get,
            source_sync,
            source_remove,
            key_enter,
            token_enter,
            inbox_choose,
            agent_list,
            agent_get,
            table_save_csv,
            grant_list,
            grant_revoke,
            tool_server_list,
            tool_server_add,
            tool_server_refresh,
            tool_server_remove,
            tool_review,
            memory_list,
            memory_keep,
            memory_reject,
            memory_propose_note,
            memory_correct,
            routine_list,
            routine_get,
            routine_add,
            routine_update,
            routine_enable,
            routine_disable,
            tool_disable,
            tool_enable,
            skill_write,
            skill_trial,
            agent_add,
            plan_list,
            plan_get,
            plan_run_get,
            plan_add,
            plan_update,
            plan_start,
            backup_list,
            backup_now,
            backup_choose,
            backup_verify,
            workspace_get,
            workspace_new,
            restore_choose,
            credential_list,
            update_get,
            update_choose,
            retention_get,
            diagnostics_get,
            database_check,
            diagnostics_save,
            retention_set,
            run_export_choose,
            plan_stop,
            plan_retry,
            plan_propose,
            notifications_get,
            notifications_set,
            notice_opened,
            relations_get,
            knowledge_schema_list,
            knowledge_schema_choose,
            knowledge_schema_enable,
            knowledge_import_preview,
            knowledge_import,
            knowledge_entity_list,
            knowledge_entity_show,
            knowledge_review,
            knowledge_related,
            knowledge_decision_preview,
            knowledge_confirm,
            knowledge_look,
            knowledge_correct,
            knowledge_reject,
            knowledge_merge,
            knowledge_merge_undo,
            knowledge_merge_reject,
        ])
        .build(tauri::generate_context!())
}

// M7 T7.12: the tray icon, Windows notifications, starting with Windows, one desktop per data
// folder. The WebView gets no new permission: it reads and changes the settings through the
// three commands below, which the shell answers itself (`delego_client::notices`).

/// What Settings → Notifications and a clicked notification need: the state the shell's watcher
/// keeps, and starting with Windows. [`run`] and the Q8 tests give it with [`manage_notices`].
pub struct Notices {
    pub shared: Arc<Shared>,
    pub startup: Startup,
}

/// Gives `app` its notices; called once, after [`build`].
pub fn manage_notices<R: Runtime>(app: &App<R>, given: Notices) {
    app.manage(given);
}

#[tauri::command]
async fn notifications_get(given: State<'_, Notices>, args: Value) -> Answer {
    notices::notifications_get(&given.shared, &given.startup, args)
}

#[tauri::command]
async fn notifications_set(given: State<'_, Notices>, args: Value) -> Answer {
    notices::notifications_set(&given.shared, &given.startup, args)
}

/// Where a clicked notification opens the window: answered when one is clicked.
#[tauri::command]
async fn notice_opened(given: State<'_, Notices>, args: Value) -> Answer {
    notices::notice_opened(&given.shared, args).await
}

/// The Run key's value this desktop writes (M7 T7.12).
const STARTUP_NAME: &str = "Delego";

/// Starting with Windows through the person's Run key, for this desktop on `data_dir`.
pub fn native_startup(data_dir: &std::path::Path) -> Startup {
    let exe = std::env::current_exe().expect("the shell's own path");
    native_startup_in(delego_win::startup::RUN_KEY, &exe, data_dir)
}

/// Starting with Windows through the value "Delego" of `key` (the Run key; a test's own key in
/// tests): on when the value is exactly this desktop's command for `data_dir`. Turning it on
/// writes that command and says when it replaced another's; turning it off deletes the value
/// only when it is this desktop's, so another installation's or data folder's is left alone.
pub fn native_startup_in(key: &str, exe: &std::path::Path, data_dir: &std::path::Path) -> Startup {
    use delego_win::startup::{delete_run_value, read_run_value, write_run_value};
    let command = notices::startup_command(exe, data_dir);
    // The value now, if any.
    fn current(key: &str) -> Result<Option<String>, String> {
        read_run_value(key, STARTUP_NAME).map_err(|error| error.to_string())
    }
    let (read_key, read_command) = (key.to_string(), command.clone());
    let (write_key, write_command) = (key.to_string(), command);
    Startup {
        read: Box::new(move || Ok(current(&read_key)?.as_deref() == Some(read_command.as_str()))),
        write: Box::new(move |on: bool| {
            let before = current(&write_key)?;
            let mine = before.as_deref() == Some(write_command.as_str());
            if on {
                write_run_value(&write_key, STARTUP_NAME, &write_command)
                    .map_err(|error| error.to_string())?;
                return Ok(before.is_some() && !mine);
            }
            if mine {
                delete_run_value(&write_key, STARTUP_NAME).map_err(|error| error.to_string())?;
            }
            Ok(false)
        }),
    }
}

/// Brings the main window forward: from the tray, a clicked notification, or a second desktop.
fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The tray icon: its tooltip says how many things wait; its menu opens Delego or quits the
/// desktop (Core goes on: Silviu, 10 Dec 2026); a left click opens Delego.
fn tray_icon<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<TrayIcon<R>> {
    let open = MenuItem::with_id(app, "open", "Open Delego", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &separator, &quit])?;
    let mut builder = TrayIconBuilder::with_id("delego")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("Delego")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)
}

/// The watcher's effects on the desktop: the tray icon's tooltip, and Windows notifications as
/// the app the installer's Start menu shortcut names (its identifier).
struct DesktopEffects<R: Runtime> {
    app: AppHandle<R>,
    tray: Option<TrayIcon<R>>,
    shared: Arc<Shared>,
    app_id: String,
    /// The notifications shown, kept while what they say waits, so their click handlers live.
    toasts: Mutex<BTreeMap<String, delego_win::toast::Toast>>,
}

impl<R: Runtime> notices::Effects for DesktopEffects<R> {
    fn set_tray(&self, text: &str) {
        if let Some(tray) = &self.tray {
            let _ = tray.set_tooltip(Some(text));
        }
    }

    fn window_active(&self) -> bool {
        self.app.get_webview_window("main").is_some_and(|window| {
            window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
        })
    }

    fn show(&self, notice: &Notice) -> Result<(), String> {
        let (app, shared, open) = (self.app.clone(), self.shared.clone(), notice.open.clone());
        let toast = delego_win::toast::show_toast(
            &self.app_id,
            notices::GROUP,
            &notices::tag(&notice.key),
            &notice.title,
            &notice.body,
            Box::new(move || {
                shared.open(open.clone());
                show_main_window(&app);
            }),
        )?;
        self.toasts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(notice.key.clone(), toast);
        Ok(())
    }

    fn withdraw(&self, key: &str) {
        self.toasts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(key);
        let _ = delego_win::toast::withdraw_toast(&self.app_id, notices::GROUP, &notices::tag(key));
    }
    fn withdraw_all_but(&self, waiting: &[String]) {
        let keep: Vec<String> = waiting.iter().map(|key| notices::tag(key)).collect();
        // A notification centre that cannot be read now leaves them until they end or expire.
        let _ = delego_win::toast::withdraw_toasts_except(&self.app_id, notices::GROUP, &keep);
    }
}

/// `--data-dir <dir>` (development and tests), otherwise Core's own default,
/// %LOCALAPPDATA%\Delego. Computed here, in the binary's crate, as in the engine.
fn data_dir() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            return args.next().map(PathBuf::from);
        }
    }
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Delego"))
}

/// `--in-tray`: started by Windows at sign-in (M7 T7.12), without its window.
fn in_tray() -> bool {
    std::env::args_os().skip(1).any(|arg| arg == "--in-tray")
}

/// The desktop application.
pub fn run() {
    let data = data_dir().expect("LOCALAPPDATA is not set; pass --data-dir");
    // M7 T7.12: one desktop per data folder. A second one brings the first one's window forward
    // and ends; if the event cannot be made, this desktop runs on its own.
    let first = match delego_win::instance::claim_instance(&notices::instance_name(&data)) {
        Ok(delego_win::instance::Instance::Another) => return,
        Ok(delego_win::instance::Instance::First(first)) => Some(first),
        Err(error) => {
            eprintln!("delego-desktop: one desktop per data folder is not ensured: {error}");
            None
        }
    };
    // Core is the engine installed beside the shell; the link accepts no other server.
    let engine = std::env::current_exe()
        .expect("the shell's own path")
        .with_file_name("delego-engine.exe");
    // M7 T7.4: on a data folder with no workspace no Core starts until the person chose to
    // start a new one or to restore a backup into it.
    let fresh = !delego_client::holds_workspace(&data);
    let link = Arc::new(if fresh {
        CoreLink::held(data.clone(), engine)
    } else {
        CoreLink::new(data.clone(), engine)
    });
    let app = build(
        Builder::default(),
        link.clone(),
        native_confirmation(),
        native_chooser(),
        native_key_prompt(),
        native_key_store(),
        native_installer(),
    )
    .expect("the Tauri application failed to start");
    // Reaching Core starts it when it is not running; the screens (T3.6) show the outcome,
    // until then a development build prints it.
    if !fresh {
        let link = link.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = link.request(Message::HealthGet(HealthGet {})).await {
                eprintln!("delego-desktop: {error}");
            }
        });
    }
    let shared = Arc::new(Shared::new(data.clone()));
    manage_notices(
        &app,
        Notices {
            shared: shared.clone(),
            startup: native_startup(&data),
        },
    );
    let handle = app.handle().clone();
    // No taskbar (a session without Explorer): no tray icon, and closing the window quits.
    let tray = match tray_icon(&handle) {
        Ok(tray) => Some(tray),
        Err(error) => {
            eprintln!("delego-desktop: no tray icon: {error}");
            None
        }
    };
    let has_tray = tray.is_some();
    if let Some(first) = first {
        let forward = handle.clone();
        std::thread::spawn(move || {
            while first.wait_for_another().is_ok() {
                show_main_window(&forward);
            }
        });
    }
    let shared_for_closing = shared.clone();
    let effects = DesktopEffects {
        app: handle.clone(),
        tray,
        shared: shared.clone(),
        app_id: app.config().identifier.clone(),
        toasts: Mutex::new(BTreeMap::new()),
    };
    tauri::async_runtime::spawn(async move {
        let mut watcher = Watcher::default();
        loop {
            watcher.step(&link, &shared, &effects).await;
            tokio::time::sleep(notices::LOOK_EVERY).await;
        }
    });
    // The window is made hidden (tauri.conf.json) and shown once the app is ready, unless Windows
    // started Delego at sign-in, when it waits in the tray; without a tray it is always shown.
    // Tauri makes the window only when the app runs, so closing it is handled here: with a tray
    // and "Keep Delego in the tray" on, closing hides the window and the desktop goes on.
    let hidden_at_start = in_tray() && has_tray;
    let settings = shared_for_closing;
    app.run(move |app, event| match event {
        RunEvent::Ready if !hidden_at_start => show_main_window(app),
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" && has_tray && settings.settings().close_to_tray => {
            api.prevent_close();
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }
        }
        _ => {}
    });
}
