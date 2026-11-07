//! Delego desktop shell (ADR-007, ADR-008): renders state, submits commands, holds no
//! authority.
//!
//! T3.1: at start the shell links to Core through `delego_client::CoreLink`, which checks that
//! the server is the `delego-engine.exe` beside this executable and starts Core, as an
//! independent process, when none runs (architecture.md §5.1). Closing the window never stops
//! Core. No Tauri commands yet (T3.2), no plugins, no permissions.

// No extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use delego_client::CoreLink;
use delego_protocol::{HealthGet, Message};
use std::path::PathBuf;
use std::sync::Arc;

/// `--data-dir <dir>` (development and tests), otherwise Core's own default,
/// %LOCALAPPDATA%\Delego. Computed here, in the binary, as in the engine.
fn data_dir() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            return args.next().map(PathBuf::from);
        }
    }
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Delego"))
}

fn main() {
    let data = data_dir().expect("LOCALAPPDATA is not set; pass --data-dir");
    // Core is the engine installed beside the shell; the link accepts no other server.
    let engine = std::env::current_exe()
        .expect("the shell's own path")
        .with_file_name("delego-engine.exe");
    let link = Arc::new(CoreLink::new(data, engine));
    let starting = link.clone();
    tauri::Builder::default()
        .manage(link)
        .setup(move |_app| {
            // Reaching Core starts it when it is not running; the screens (T3.6) show the
            // outcome, until then a development build prints it.
            tauri::async_runtime::spawn(async move {
                if let Err(error) = starting.request(Message::HealthGet(HealthGet {})).await {
                    eprintln!("delego-desktop: {error}");
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the Tauri application failed to start");
}
