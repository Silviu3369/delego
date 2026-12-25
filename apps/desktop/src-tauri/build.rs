// The app lists its commands (`AppManifest::commands`), so Tauri generates `allow-<command>`
// permissions and rejects at runtime any app command that no capability grants (verified in
// the Tauri 2.12.5 source at T3.0, sources.md).
include!("src/command_names.rs");

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build failed");
}
