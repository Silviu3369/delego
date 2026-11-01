//! Delego desktop shell (ADR-007, ADR-008). M0 (T0.8): opens one window that shows
//! "Engine not connected". No Tauri commands, no plugins, no permissions.

// No extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("the Tauri application failed to start");
}
