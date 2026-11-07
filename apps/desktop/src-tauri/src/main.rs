//! Delego desktop shell: the binary. Everything is in the library (`lib.rs`), so the Q8 tests
//! build the same app on Tauri's mock runtime.

// No extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    delego_desktop::run();
}
