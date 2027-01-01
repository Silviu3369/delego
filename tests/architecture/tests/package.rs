//! The package Delego installs from (M7 T7.6), as its configuration says: one version everywhere,
//! an NSIS installer for the current user, Tauri's installer template with exactly one change
//! (the install folder is not the data folder), and the engine added only when the package is
//! built. `ci/package.sh` builds the package and `ci/package-install-test.ps1` installs it.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn read(relative: &str) -> String {
    let path = workspace_root().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}

fn json(relative: &str) -> Value {
    serde_json::from_str(&read(relative)).unwrap_or_else(|error| panic!("{relative}: {error}"))
}

const TAURI_CONF: &str = "apps/desktop/src-tauri/tauri.conf.json";
const PACKAGE_CONF: &str = "apps/desktop/src-tauri/tauri.package.conf.json";
const TEMPLATE: &str = "apps/desktop/src-tauri/installer/installer.nsi";
const PACKAGE_LOCK: &str = "apps/desktop/package-lock.json";

/// `version` in the workspace's `[workspace.package]`.
fn workspace_version() -> String {
    let manifest = read("Cargo.toml");
    let mut in_section = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[workspace.package]";
            continue;
        }
        if in_section && let Some(value) = line.strip_prefix("version = ") {
            return value.trim_matches('"').to_string();
        }
    }
    panic!("no version in [workspace.package]")
}

#[test]
fn one_version_everywhere() {
    let version = workspace_version();
    // M7 T7.6 started Delego's versions at 0.7.0; M7's gate builds 0.7.1, the version N+1 the
    // clean-machine workflow updates 0.7.0 to (Silviu, 10 Dec 2026, T7.14).
    assert_eq!(version, "0.7.1", "M7's gate builds Delego 0.7.1");
    // The desktop takes its version from its crate, which takes the workspace's.
    let conf = json(TAURI_CONF);
    assert_eq!(conf.get("version"), None, "{TAURI_CONF} names no version");
    let desktop = read("apps/desktop/src-tauri/Cargo.toml");
    assert!(desktop.contains("version.workspace = true"));
    let engine = read("apps/engine/Cargo.toml");
    assert!(engine.contains("version.workspace = true"));
    // The window's npm package says the same.
    assert_eq!(
        json("apps/desktop/package.json")["version"],
        version.as_str()
    );
    let lock = json(PACKAGE_LOCK);
    assert_eq!(lock["version"], version.as_str());
    assert_eq!(lock["packages"][""]["version"], version.as_str());
}

#[test]
fn the_bundle_is_an_nsis_installer_for_the_current_user() {
    let conf = json(TAURI_CONF);
    let bundle = &conf["bundle"];
    assert_eq!(bundle["targets"], serde_json::json!(["nsis"]));
    // The bundler's tools (NSIS) live in this workspace's target folder, where ci/package.sh
    // puts them after checking their SHA-256, never in the user's own cache.
    assert_eq!(bundle["useLocalToolsDir"], true);
    let nsis = &bundle["windows"]["nsis"];
    assert_eq!(
        nsis["installMode"], "currentUser",
        "no administrator needed"
    );
    // NSIS's LZMA module, which the default compression puts into the installer, is under the
    // Common Public License; zlib keeps every part of the installer under zlib/libpng.
    assert_eq!(nsis["compression"], "zlib");
    assert_eq!(nsis["template"], "installer/installer.nsi");
    assert_eq!(nsis["installerHooks"], "installer/hooks.nsh");
    // Windows 11 ships WebView2: the installer downloads its bootstrapper only when it is missing.
    assert_eq!(
        bundle["windows"]["webviewInstallMode"]["type"],
        "downloadBootstrapper"
    );
    // The uninstaller's "delete the app data" removes %LOCALAPPDATA%\<identifier>; that is
    // never Delego's data folder, %LOCALAPPDATA%\Delego.
    let identifier = conf["identifier"].as_str().expect("identifier");
    assert!(
        !identifier.eq_ignore_ascii_case("delego"),
        "{identifier} would name the data folder"
    );
    // tauri-build copies `externalBin` on every build of the desktop, and fails when it is not
    // there: the engine is added only when the package is built (ci/package.sh, --config).
    assert_eq!(bundle.get("externalBin"), None);
    assert_eq!(bundle.get("resources"), None);
    let package = json(PACKAGE_CONF);
    assert_eq!(
        package["bundle"]["externalBin"],
        serde_json::json!([
            "binaries/delego-engine",
            "binaries/delego-reader",
            "binaries/delego-verify"
        ]),
        "installed as delego-engine.exe beside the desktop, where the shell starts it, the \
         reader as delego-reader.exe, where the engine starts it (M10 T10.7), and the run \
         bundles' verifier as delego-verify.exe (M7 T7.10)"
    );
}

/// The one line of Tauri's template Delego changes, and what it says instead.
const TAURIS_LINE: &str = r#"      StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}""#;
const DELEGOS_LINE: &str = r#"      StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}""#;
const HEADER_END: &str = "; End of Delego's header.\n";

#[test]
fn the_installer_template_is_tauris_with_one_change() {
    let template = read(TEMPLATE);
    let (header, body) = template
        .split_once(HEADER_END)
        .expect("Delego's header ends with its own line");
    let field = |name: &str| -> String {
        header
            .lines()
            .find_map(|line| line.strip_prefix(&format!("; {name}: ")))
            .unwrap_or_else(|| panic!("the header names {name}"))
            .trim()
            .to_string()
    };
    // The template comes from the CLI this workspace builds with.
    let lock = json(PACKAGE_LOCK);
    let cli = lock["packages"]["node_modules/@tauri-apps/cli"]["version"]
        .as_str()
        .expect("the locked Tauri CLI");
    assert_eq!(
        field("cli"),
        cli,
        "the Tauri CLI changed: take its installer.nsi again and make the same one change"
    );
    // Exactly one change: with Tauri's line back, the body is Tauri's file, byte for byte.
    let ours: Vec<&str> = body.lines().filter(|line| *line == DELEGOS_LINE).collect();
    assert_eq!(ours.len(), 1, "the install folder is set once");
    assert!(!body.lines().any(|line| line == TAURIS_LINE));
    let tauris = body.replace(&format!("{DELEGOS_LINE}\n"), &format!("{TAURIS_LINE}\n"));
    let digest: String = Sha256::digest(tauris.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        digest,
        field("sha256"),
        "the rest is Tauri's template as it was"
    );
}

#[test]
fn the_installer_never_installs_into_a_data_folder() {
    let hooks = read("apps/desktop/src-tauri/installer/hooks.nsh");
    // Core's default data folder, and any folder that holds a Delego database.
    assert!(hooks.contains(r#"${If} $INSTDIR == "$LOCALAPPDATA\Delego""#));
    assert!(hooks.contains(r#"${OrIf} ${FileExists} "$INSTDIR\delego.db""#));
    assert!(hooks.contains("Abort"));
    // The engine is closed before its file is replaced or removed.
    assert_eq!(
        hooks
            .matches(r#"!insertmacro CheckIfAppIsRunning "$INSTDIR\delego-engine.exe""#)
            .count(),
        2
    );
}
