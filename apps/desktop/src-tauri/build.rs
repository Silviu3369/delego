// The app lists its commands (`AppManifest::commands`), so Tauri generates `allow-<command>`
// permissions and rejects at runtime any app command that no capability grants (verified in
// the Tauri 2.12.5 source at T3.0, sources.md).
include!("src/command_names.rs");

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri-build failed");
    embed_manifest_in_tests();
}

/// The Q8 tests run the app on Tauri's mock runtime; their binaries need the Common Controls 6
/// manifest that tauri-build links only into the application (tests/windows-test-manifest.xml).
/// The same linker options Tauri uses for its own tests; only test targets get them.
fn embed_manifest_in_tests() {
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !(windows && msvc) {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let manifest = std::path::Path::new(&dir)
        .join("tests")
        .join("windows-test-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-tests=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
