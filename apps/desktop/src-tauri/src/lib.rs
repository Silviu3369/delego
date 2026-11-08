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
use delego_client::shell::{self, Rejection};
use delego_protocol::{HealthGet, Message};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{App, Builder, Runtime, State};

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
async fn run_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_get", args).await
}

#[tauri::command]
async fn run_cancel(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "run_cancel", args).await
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
async fn data_policy_get(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "data_policy_get", args).await
}

#[tauri::command]
async fn data_policy_set(link: Link<'_>, args: Value) -> Answer {
    shell::call(link.inner(), "data_policy_set", args).await
}

/// The app on any runtime: the real one in [`run`], the mock one in the Q8 tests.
pub fn build<R: Runtime>(builder: Builder<R>, link: Arc<CoreLink>) -> tauri::Result<App<R>> {
    builder
        .manage(link)
        .invoke_handler(tauri::generate_handler![
            health,
            task_submit,
            run_get,
            run_cancel,
            run_check,
            run_list,
            run_watch,
            approval_list,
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
            data_policy_get,
            data_policy_set,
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
    let app =
        build(Builder::default(), link.clone()).expect("the Tauri application failed to start");
    // Reaching Core starts it when it is not running; the screens (T3.6) show the outcome,
    // until then a development build prints it.
    tauri::async_runtime::spawn(async move {
        if let Err(error) = link.request(Message::HealthGet(HealthGet {})).await {
            eprintln!("delego-desktop: {error}");
        }
    });
    app.run(|_, _| {});
}
