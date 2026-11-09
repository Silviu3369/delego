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
use delego_client::shell::{self, ConfirmationText, Pick, Rejection};
use delego_protocol::{HealthGet, Message};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::ipc::Channel;
use tauri::{App, AppHandle, Builder, Manager, Runtime, State};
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
        };
        delego_win::dialog::confirm(owner, &shown).unwrap_or(false)
    })
}

/// Shows the native file or folder dialog for `pick`, modal to the window `owner` (0 for none),
/// and answers with the path the person chose, or `None`. The application's is
/// [`native_chooser`]; the Q8 tests give their own (T3.7).
pub type ChoosePath = Arc<dyn Fn(Pick, isize) -> Option<PathBuf> + Send + Sync>;

/// The Windows Common Item Dialog of `delego_win::files`: a document file of the types Core
/// reads, or a skill's folder. Any failure counts as nothing chosen.
pub fn native_chooser() -> ChoosePath {
    Arc::new(|pick: Pick, owner: isize| {
        let documents = [(
            "Documents Delego reads (*.md, *.txt, *.csv, *.json)",
            "*.md;*.txt;*.csv;*.json",
        )];
        let choice = match pick {
            Pick::Document => delego_win::files::Choice::File {
                title: "Delego: add a document",
                filters: &documents,
            },
            Pick::SkillFolder => delego_win::files::Choice::Folder {
                title: "Delego: choose a skill's folder to import",
            },
        };
        delego_win::files::choose(owner, &choice).ok().flatten()
    })
}

/// The file dialog in use, and whether one is open: one at a time.
struct Choosers {
    choose: ChoosePath,
    open: Arc<AtomicBool>,
}

/// The confirmation in use, and whether one is open: one at a time, so a compromised WebView
/// cannot stack confirmations behind the one the user is reading.
struct Confirmations {
    show: ShowConfirmation,
    open: Arc<AtomicBool>,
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
    let ask = |text: ConfirmationText| -> Result<oneshot::Receiver<bool>, Rejection> {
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
    };
    shell::decide(link.inner(), args, &ask).await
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
async fn provider_add(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_add", args).await
}

#[tauri::command]
async fn provider_set_enabled(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "provider_set_enabled", args).await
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
async fn data_policy_set(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "data_policy_set", args).await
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
) -> tauri::Result<App<R>> {
    builder
        .manage(link)
        .manage(Confirmations {
            show: show_confirmation,
            open: Arc::new(AtomicBool::new(false)),
        })
        .manage(Choosers {
            choose: choose_path,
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
        ])
        .build(tauri::generate_context!())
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

/// The desktop application.
pub fn run() {
    let data = data_dir().expect("LOCALAPPDATA is not set; pass --data-dir");
    // Core is the engine installed beside the shell; the link accepts no other server.
    let engine = std::env::current_exe()
        .expect("the shell's own path")
        .with_file_name("delego-engine.exe");
    let link = Arc::new(CoreLink::new(data, engine));
    let app = build(
        Builder::default(),
        link.clone(),
        native_confirmation(),
        native_chooser(),
    )
    .expect("the Tauri application failed to start");
    // Reaching Core starts it when it is not running; the screens (T3.6) show the outcome,
    // until then a development build prints it.
    tauri::async_runtime::spawn(async move {
        if let Err(error) = link.request(Message::HealthGet(HealthGet {})).await {
            eprintln!("delego-desktop: {error}");
        }
    });
    app.run(|_, _| {});
}
