//! Updates from a file (M7 T7.8, ADR-030; gate Q16's scripted part `q16_*`).
//!
//! The shell's "Install an update from a file…" runs through `ctl link-probe`, which runs the
//! shell's own code (`delego_client::shell::install_update`) from the engine's directory: the
//! package stands in for the file chosen in the Windows dialog, the probe answers the native
//! confirmation, and it records the installer it would start instead of starting it. The full
//! install from version N to N+1 is the clean-machine job (T7.14).
//!
//! - The package check's refusals reach the window with their reasons; nothing is confirmed,
//!   recorded or left behind.
//! - Up to the point where the installer would start: Core records the intent, makes a backup,
//!   stops its worker and stops; the shell checks the installer's hash once more through a handle
//!   that refuses writers, and would start it silently with the data folder.
//! - The worker stops before that backup is made, so it holds every effect recorded; a backup
//!   that fails installs nothing, and Core and its worker go on.
//! - A package checked while an update is asked for is never installed with it.
//! - A workspace restored from the backup made during an update says so.
//! - An installer that did not finish is said at the next start, and nothing was lost.
//! - An approval whose tool a newer build changed is not dropped: the window says it needs a new
//!   approval and why.
//!
//! A development build (`dev-approvals`, `dev-fakes`, `failpoints`): Core trusts the test key; a
//! failpoint stands in for a backup that fails. Runs and approvals across an update to a newer
//! build, with an effect cut off, are in the recovery suite (`tests/recovery`, `q16_*`).
#![cfg(windows)]

mod common;

use common::{
    Core, ctl, ctl_ok, fresh_dir, released_within, shell_update, shell_update_as, submit,
    wait_for_run,
};
use delego_package::{Version, test_key};
use delego_storage::rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The version this build runs (the workspace's).
fn running() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// The next patch version.
fn newer() -> String {
    let version = Version::parse(&running()).expect("the build's version");
    let text = version.to_string();
    let (major_minor, patch) = text.rsplit_once('.').expect("MAJOR.MINOR.PATCH");
    format!("{major_minor}.{}", patch.parse::<u64>().expect("patch") + 1)
}

/// A stand-in for Delego `version`'s installer: never run, only checked and copied.
fn installer_bytes(version: &str) -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    for line in 0..2048 {
        bytes.extend_from_slice(
            format!("a stand-in for the installer of Delego {version}, line {line}\n").as_bytes(),
        );
    }
    bytes
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The package of Delego `version`, signed with the test key, in `dir\input`.
fn package(dir: &Path, version: &str) -> PathBuf {
    let out = input(dir).join(format!("Delego_{version}.delego-package"));
    delego_package::build_package_from(
        &out,
        &Version::parse(version).expect("version"),
        &installer_bytes(version),
        &test_key::key_pair(),
    )
    .expect("the package is built");
    out
}

fn input(dir: &Path) -> PathBuf {
    let input = dir.join("input");
    std::fs::create_dir_all(&input).expect("input");
    input
}

/// The files in `dir\updates`, by name.
fn updates_folder(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("updates"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("the database opens")
}

/// The payloads of the workspace's events of `kind`, oldest first.
fn workspace_events(dir: &Path, kind: &str) -> Vec<Value> {
    let db = database(dir);
    let workspace: String = db
        .query_row("SELECT id FROM workspaces LIMIT 1", [], |row| row.get(0))
        .expect("workspace");
    let mut statement = db
        .prepare(
            "SELECT CAST(p.body AS TEXT) FROM events e LEFT JOIN payloads p ON p.id = e.payload_ref
             WHERE e.stream_id = ?1 AND e.kind = ?2 ORDER BY e.seq",
        )
        .expect("query");
    statement
        .query_map([workspace, kind.to_string()], |row| row.get::<_, String>(0))
        .expect("events")
        .map(|body| serde_json::from_str(&body.expect("body")).expect("JSON"))
        .collect()
}

fn budgets() -> Value {
    json!({"model_calls": 5, "tool_calls": 5, "total_tokens": 100000, "max_output_tokens": 1000, "model_attempts": 2})
}

/// A task that writes with the fake tool, so it waits for an approval, then says it is done.
fn write_task() -> Value {
    json!({
        "goal": "Send the Q3 report to ops",
        "acceptance": {"required_receipts": ["fake.write_idempotent"]},
        "config": {
            "system": [],
            "tools": ["fake.read", "fake.write_idempotent"],
            "max_class": "R3",
            "data_class": "INTERNAL",
            "budgets": budgets(),
            "model_script": [
                {"tool_calls": [{"name": "fake.write_idempotent", "arguments": {"to": "ops@example.test", "body": "Q3 report"}}]},
                {"text": "Done: sent."}
            ]
        }
    })
}

/// The one pending approval, and its digest as the approval's record holds it.
fn pending_approval(dir: &Path) -> (String, String) {
    let listing = ctl_ok(dir, &["approval", "list"]);
    let approvals = listing["approvals"].as_array().expect("approvals");
    assert_eq!(approvals.len(), 1, "{listing}");
    (
        approvals[0]["approval_id"]
            .as_str()
            .expect("id")
            .to_string(),
        approvals[0]["digest"].as_str().expect("digest").to_string(),
    )
}

/// A Core with one run waiting for its approval.
fn core_with_an_approval(dir: &Path, env: &[(&str, &str)]) -> (Core, String, String, String) {
    let core = Core::start_with_env(dir, env);
    let waiting = submit(dir, &write_task());
    wait_for_run(dir, &waiting, |body| body["waiting_reason"] == "APPROVAL");
    let (approval, digest) = pending_approval(dir);
    (core, waiting, approval, digest)
}

fn assert_no_update_recorded(dir: &Path) {
    for kind in [
        "workspace.update_started",
        "workspace.update_ready",
        "workspace.update_ended",
    ] {
        assert_eq!(workspace_events(dir, kind), Vec::<Value>::new(), "{kind}");
    }
}

#[test]
fn q16_the_checks_refusals_reach_the_window_with_their_reasons() {
    let dir = fresh_dir("engine-update", "refusals");
    let _core = Core::start(&dir);
    let version = Version::parse(&newer()).expect("version");
    let bytes = installer_bytes(&newer());

    // Not newer than the running build.
    let same = package(&dir, &running());
    // Signed with a key no build trusts.
    let other_key = input(&dir).join("other-key.delego-package");
    delego_package::build_package_from(&other_key, &version, &bytes, &test_key::other_key_pair())
        .expect("built");
    // One byte of the installer changed after signing.
    let changed = input(&dir).join("changed.delego-package");
    delego_package::build_package_from(&changed, &version, &bytes, &test_key::key_pair())
        .expect("built");
    let mut changed_bytes = std::fs::read(&changed).expect("read");
    let last = changed_bytes.len() - 1;
    changed_bytes[last] ^= 0x01;
    std::fs::write(&changed, &changed_bytes).expect("written");
    // Not a package at all.
    let not_a_package = input(&dir).join("notes.delego-package");
    std::fs::write(&not_a_package, "# Q3\n\nRevenue grew 12%.\n").expect("written");
    // Signed with the trusted key, for another product.
    let other_product = input(&dir).join("other-product.delego-package");
    let mut manifest =
        delego_package::manifest_for(&version, bytes.len() as u64, &Sha256::digest(&bytes).into());
    manifest.product = "Other".to_string();
    let encoded = delego_package::encode_manifest(&manifest).expect("encoded");
    let signature = delego_package::sign_manifest(&test_key::key_pair(), &encoded);
    delego_package::write_package(&other_product, &encoded, &signature, &bytes).expect("built");

    let cases: [(&Path, String); 5] = [
        (
            &same,
            format!(
                "The package holds Delego {0}, which is not newer than the running {0}.",
                running()
            ),
        ),
        (
            &other_key,
            "The package is not signed with Delego's key, or its manifest was changed after it \
             was signed."
                .to_string(),
        ),
        (
            &changed,
            "The installer in the package is not the one its signed manifest names: a byte or its \
             size changed."
                .to_string(),
        ),
        (
            &not_a_package,
            "This file is not a Delego package.".to_string(),
        ),
        (
            &other_product,
            "The package is for \"Other\", not for Delego.".to_string(),
        ),
    ];
    for (file, reason) in cases {
        let outcome = shell_update(&dir, file, true);
        assert_eq!(outcome["ok"], false, "{}: {outcome}", file.display());
        assert_eq!(outcome["rejection"]["code"], "refused", "{outcome}");
        let message = outcome["rejection"]["message"].as_str().expect("message");
        assert!(
            message.starts_with("Not installed: ") && message.contains(&reason),
            "{}: {message}",
            file.display()
        );
        // Refused before the confirmation: nothing was shown, started or held.
        assert_eq!(outcome["confirmation"], Value::Null, "{outcome}");
        assert_eq!(outcome["started"], Value::Null, "{outcome}");
        assert_eq!(outcome["held"], false, "{outcome}");
        // The copy Core checked is gone, and Core goes on.
        assert_eq!(updates_folder(&dir), Vec::<String>::new(), "{reason}");
        ctl_ok(&dir, &["health"]);
    }

    // A good package whose confirmation is cancelled: shown, then nothing recorded or started.
    let good = package(&dir, &newer());
    let outcome = shell_update(&dir, &good, false);
    assert_eq!(outcome["ok"], false, "{outcome}");
    assert_eq!(outcome["rejection"]["code"], "not_confirmed", "{outcome}");
    let content = outcome["confirmation"]["content"].as_str().expect("shown");
    assert!(
        content.contains(&running()) && content.contains(&newer()),
        "{content}"
    );
    assert_eq!(outcome["started"], Value::Null, "{outcome}");
    assert_eq!(outcome["held"], false, "{outcome}");
    ctl_ok(&dir, &["health"]);
    assert_no_update_recorded(&dir);
    let state = ctl_ok(&dir, &["update", "show"]);
    assert_eq!(state["running_version"], running(), "{state}");
    assert_eq!(state["last"], Value::Null, "{state}");
}

/// What one update left once Core stopped for it.
struct Stopped {
    core: Core,
    waiting: String,
    approval: String,
    digest: String,
    backup_id: String,
    outcome: Value,
}

/// A Core with a run waiting for its approval is updated through the shell, up to the point
/// where the installer would start; returns once Core stopped by itself.
fn update_until_core_stops(dir: &Path) -> Stopped {
    let (mut core, waiting, approval, digest) = core_with_an_approval(dir, &[]);
    let outcome = shell_update(dir, &package(dir, &newer()), true);
    assert_eq!(outcome["ok"], true, "{outcome}");
    assert_eq!(
        core.wait_exit(Duration::from_secs(30)),
        Some(0),
        "Core stops by itself, cleanly"
    );
    let ready = workspace_events(dir, "workspace.update_ready");
    assert_eq!(ready.len(), 1, "{ready:?}");
    let backup_id = ready[0]["backup_id"].as_str().expect("backup").to_string();
    Stopped {
        core,
        waiting,
        approval,
        digest,
        backup_id,
        outcome,
    }
}

#[test]
fn q16_an_update_records_its_intent_makes_a_backup_and_stops_core_and_its_worker() {
    let dir = fresh_dir("engine-update", "stops");
    let stopped = update_until_core_stops(&dir);
    let outcome = &stopped.outcome;
    let installer = installer_bytes(&newer());
    let sha256 = sha256_hex(&installer);

    // The window is told which version is being installed, from which.
    assert_eq!(outcome["answer"]["kind"], "update.started", "{outcome}");
    assert_eq!(outcome["answer"]["body"]["version"], newer(), "{outcome}");
    assert_eq!(
        outcome["answer"]["body"]["from_version"],
        running(),
        "{outcome}"
    );
    // The native confirmation named both versions, the key, and what happens to the work.
    let shown = &outcome["confirmation"];
    let content = shown["content"].as_str().expect("content");
    assert!(
        shown["instruction"]
            .as_str()
            .expect("instruction")
            .contains(&newer()),
        "{shown}"
    );
    for words in [
        format!("Delego {} is running", running()),
        "signed with Delego's test key".to_string(),
        "work in progress pauses".to_string(),
        "continues after the update".to_string(),
        "Approvals waiting for you stay waiting".to_string(),
        "A backup is made first".to_string(),
        sha256.clone(),
    ] {
        assert!(content.contains(&words), "{words:?} not in {content}");
    }

    // Core recorded the intent, then made the backup, then said it was ready.
    let started = workspace_events(&dir, "workspace.update_started");
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(started[0]["from_version"], running());
    assert_eq!(started[0]["to_version"], newer());
    assert_eq!(started[0]["installer_bytes"], installer.len() as u64);
    assert_eq!(started[0]["installer_sha256"], sha256);
    let update_id = started[0]["update_id"].clone();
    let ready = workspace_events(&dir, "workspace.update_ready");
    assert_eq!(ready[0]["update_id"], update_id);
    assert_eq!(
        workspace_events(&dir, "workspace.update_ended"),
        Vec::<Value>::new()
    );
    let (kind, folder): (String, String) = database(&dir)
        .query_row(
            "SELECT kind, folder FROM backups WHERE id = ?1",
            [&stopped.backup_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the backup's row");
    assert_eq!(kind, "BEFORE_UPDATE");
    assert!(
        Path::new(&folder).join("manifest.json").is_file(),
        "{folder}"
    );

    // Core and its worker are gone: nothing holds the database.
    released_within(&dir.join("delego.db"), Duration::from_secs(5));

    // The shell checked the copy once more, through a handle that refuses writers, and would
    // start it silently, restarting Delego on the same data folder.
    let would_start = &outcome["started"];
    let expected_installer = dir
        .join("updates")
        .join(format!("Delego_{}_setup.exe", newer()));
    assert_eq!(
        would_start["installer"],
        expected_installer.display().to_string(),
        "{would_start}"
    );
    assert_eq!(
        would_start["arguments"],
        format!("/S /R /UPDATE /ARGS --data-dir \"{}\"", dir.display()),
        "{would_start}"
    );
    assert_eq!(would_start["sha256"], sha256, "{would_start}");
    assert_eq!(
        would_start["bytes"],
        installer.len() as u64,
        "{would_start}"
    );
    assert_eq!(would_start["write_refused"], true, "{would_start}");
    assert_eq!(
        std::fs::read(&expected_installer).expect("the installer copy"),
        installer
    );

    // The shell's link starts no Core while the installer runs.
    assert_eq!(outcome["held"], true, "{outcome}");
    let after = outcome["after"].as_str().expect("after");
    assert!(after.contains("stopping to install an update"), "{after}");
    assert_eq!(outcome["after_started_pid"], Value::Null, "{outcome}");
    drop(stopped.core);
}

#[test]
fn q16_an_update_the_installer_did_not_finish_is_said_at_the_next_start() {
    let dir = fresh_dir("engine-update", "not-installed");
    let stopped = update_until_core_stops(&dir);
    drop(stopped.core);

    // The same build starts again: the installer never ran.
    let _core = Core::start(&dir);
    let state = ctl_ok(&dir, &["update", "show"]);
    assert_eq!(state["running_version"], running(), "{state}");
    let last = &state["last"];
    assert_eq!(last["outcome"], "NOT_INSTALLED", "{state}");
    assert_eq!(last["from_version"], running(), "{state}");
    assert_eq!(last["to_version"], newer(), "{state}");
    assert_eq!(last["backup_id"], stopped.backup_id.as_str(), "{state}");
    let reason = last["reason"].as_str().expect("reason");
    assert!(
        reason.contains(&format!("Delego {} started, not {}", running(), newer())),
        "{reason}"
    );
    let ended = workspace_events(&dir, "workspace.update_ended");
    assert_eq!(ended.len(), 1, "recorded once: {ended:?}");

    // Nothing was lost: the run still waits for the same approval of the same digest.
    let (approval, digest) = pending_approval(&dir);
    assert_eq!(approval, stopped.approval);
    assert_eq!(digest, stopped.digest);
    let run = ctl_ok(&dir, &["run", "show", &stopped.waiting]);
    assert_eq!(run["waiting_reason"], "APPROVAL", "{run}");
    // The backup made before the update verifies; the copies Core made are removed.
    let verified = ctl_ok(
        &dir,
        &["backup", "verify", &backup_folder(&dir, &stopped.backup_id)],
    );
    assert_eq!(verified["ok"], true, "{verified}");
    assert_eq!(updates_folder(&dir), Vec::<String>::new());

    // A second start records nothing more.
    drop(_core);
    let _core = Core::start(&dir);
    assert_eq!(workspace_events(&dir, "workspace.update_ended").len(), 1);
}

fn backup_folder(dir: &Path, backup_id: &str) -> String {
    database(dir)
        .query_row(
            "SELECT folder FROM backups WHERE id = ?1",
            [backup_id],
            |row| row.get(0),
        )
        .expect("the backup's row")
}

#[test]
fn q16_a_backup_that_fails_installs_nothing_and_core_goes_on() {
    let dir = fresh_dir("engine-update", "backup-fails");
    let (mut core, waiting, approval, digest) =
        core_with_an_approval(&dir, &[("DELEGO_FAILPOINTS", "backup.copying=error")]);
    let outcome = shell_update(&dir, &package(&dir, &newer()), true);
    assert_eq!(outcome["ok"], false, "{outcome}");
    let message = outcome["rejection"]["message"].as_str().expect("message");
    assert!(
        message.starts_with("No update was installed: the backup before it failed"),
        "{message}"
    );
    assert_eq!(outcome["started"], Value::Null, "{outcome}");
    assert_eq!(outcome["held"], false, "{outcome}");
    // Core did not stop, and recorded why the update ended there.
    assert_eq!(core.wait_exit(Duration::from_secs(2)), None);
    ctl_ok(&dir, &["health"]);
    let ended = workspace_events(&dir, "workspace.update_ended");
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0]["outcome"], "NOT_STARTED");
    assert_eq!(
        workspace_events(&dir, "workspace.update_ready"),
        Vec::<Value>::new()
    );
    let state = ctl_ok(&dir, &["update", "show"]);
    assert_eq!(state["last"]["outcome"], "NOT_STARTED", "{state}");
    assert_eq!(updates_folder(&dir), Vec::<String>::new());
    // The run still waits for the same approval.
    assert_eq!(pending_approval(&dir), (approval.clone(), digest));
    let run = ctl_ok(&dir, &["run", "show", &waiting]);
    assert_eq!(run["waiting_reason"], "APPROVAL", "{run}");
    // Core takes documents again.
    let notes = input(&dir).join("notes.md");
    std::fs::write(&notes, "Backups run at night.").expect("a document");
    ctl_ok(&dir, &["document", "add", notes.to_str().expect("path")]);
    // The worker, stopped for the backup, runs again: approved now, the run finishes.
    ctl_ok(&dir, &["approval", "decide", &approval, "approve"]);
    let done = wait_for_run(&dir, &waiting, |body| body["status"] == "SUCCEEDED");
    assert_eq!(done["status"], "SUCCEEDED", "{done}");
}

/// The failpoints' folder of a test, and the text Core is given for it.
fn failpoints(dir: &Path) -> (PathBuf, String) {
    let points = dir.join("failpoints");
    std::fs::create_dir_all(&points).expect("failpoints");
    let text = points.to_string_lossy().into_owned();
    (points, text)
}

/// Waits until `path` exists; panics after `within`.
fn wait_for_file(path: &Path, within: Duration) {
    let deadline = std::time::Instant::now() + within;
    while !path.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// How many workers run on `dir`, from Windows' list of processes.
fn workers_on(dir: &Path) -> usize {
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "@(Get-CimInstance Win32_Process -Filter \"Name='delego-engine.exe'\" | \
             Where-Object { $_.CommandLine -and $_.CommandLine.Contains('--role worker') -and \
             $_.CommandLine.Contains($env:DELEGO_TEST_DIR) }).Count",
        ])
        .env("DELEGO_TEST_DIR", dir)
        .output()
        .expect("powershell runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse()
        .unwrap_or_else(|_| panic!("not a count: {text:?} {:?}", output.stderr))
}

/// Independent review of T7.8: the worker is stopped before the backup made before an update,
/// so the backup holds every effect recorded and no effect is made after it; restored later,
/// it sends nothing twice.
#[test]
fn q16_the_worker_stops_before_the_backup_made_before_an_update() {
    let dir = fresh_dir("engine-update", "worker-first");
    let (points, points_text) = failpoints(&dir);
    let held = "backup.copying";
    std::fs::write(points.join(format!("{held}.wait")), b"").expect("held");
    let (mut core, _waiting, _approval, _digest) = core_with_an_approval(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "backup.copying=wait"),
            ("DELEGO_FAILPOINTS_STATE", &points_text),
        ],
    );
    assert_eq!(workers_on(&dir), 1, "the worker runs");
    let package = package(&dir, &newer());
    let update = {
        let dir = dir.clone();
        std::thread::spawn(move || shell_update(&dir, &package, true))
    };
    wait_for_file(
        &points.join(format!("{held}.reached")),
        Duration::from_secs(30),
    );
    let workers = workers_on(&dir);
    std::fs::remove_file(points.join(format!("{held}.wait"))).expect("released");
    let outcome = update.join().expect("the update");
    assert_eq!(workers, 0, "no worker runs while the backup is made");
    assert_eq!(outcome["ok"], true, "{outcome}");
    assert_eq!(core.wait_exit(Duration::from_secs(30)), Some(0));
}

/// A package a little newer still than [`newer`].
fn newest() -> String {
    let version = Version::parse(&running()).expect("version");
    format!("{}.{}.{}", version.major, version.minor, version.patch + 2)
}

/// Independent review of T7.8: a check and an install never overlap. An install asked for
/// while another package is being checked is refused, so that check can neither remove nor
/// replace the installer about to start; a check asked for while Core stops for an update is
/// refused too.
#[test]
fn q16_an_update_is_not_installed_while_another_package_is_checked() {
    let dir = fresh_dir("engine-update", "check-and-install");
    let (points, points_text) = failpoints(&dir);
    let held = "update.checking";
    let (mut core, _waiting, approval, digest) = core_with_an_approval(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "update.checking=wait"),
            ("DELEGO_FAILPOINTS_STATE", &points_text),
        ],
    );
    // The package the person confirms: its confirmation waits until the test lets it go.
    // Every thread is joined before anything is asserted, and nothing of Delego is left on this
    // folder, so a failure leaves no process behind.
    std::fs::write(dir.join("probe-confirm.hold"), b"").expect("hold");
    let confirmed = package(&dir, &newer());
    let first = {
        let dir = dir.clone();
        std::thread::spawn(move || shell_update_as(&dir, &confirmed, "confirm-when-released"))
    };
    let shown = appeared(&dir.join("probe-confirm.shown"), Duration::from_secs(30));
    // Another package is being checked meanwhile, held half way.
    let (mut second, mut reached) = (None, false);
    if shown {
        std::fs::write(points.join(format!("{held}.wait")), b"").expect("held");
        let _ = std::fs::remove_file(points.join(format!("{held}.reached")));
        let other = package(&dir, &newest());
        second = Some({
            let dir = dir.clone();
            std::thread::spawn(move || shell_update(&dir, &other, false))
        });
        reached = appeared(
            &points.join(format!("{held}.reached")),
            Duration::from_secs(30),
        );
    }
    // The person confirms the first.
    let _ = std::fs::remove_file(dir.join("probe-confirm.hold"));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !first.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let answered = first.is_finished();
    let _ = std::fs::remove_file(points.join(format!("{held}.wait")));
    let first = first.join().expect("the first");
    let second = second.map(|second| second.join().expect("the second"));
    let core_ended = core.wait_exit(Duration::from_secs(1));
    let recorded = workspace_events(&dir, "workspace.update_started");
    let pending = (core_ended.is_none()).then(|| pending_approval(&dir));
    stop_engines_on(&dir);

    assert!(shown, "the first package's confirmation was never shown");
    assert!(reached, "the second check never reached its failpoint");
    assert!(
        answered,
        "the install did not answer while the check ran: {first}"
    );
    assert_eq!(first["ok"], false, "{first}");
    let message = first["rejection"]["message"].as_str().expect("message");
    assert!(
        message.contains("checking another update package"),
        "{message}"
    );
    assert_eq!(recorded, Vec::<Value>::new(), "no update was started");
    assert_eq!(core_ended, None, "Core goes on");
    // The other package was checked, then not confirmed.
    let second = second.expect("the second");
    assert_eq!(second["ok"], false, "{second}");
    assert_eq!(second["rejection"]["code"], "not_confirmed", "{second}");
    assert_eq!(pending, Some((approval, digest)));
}

/// Independent review of T10.7 (finding 3): a PDF, Word or Excel file may take minutes to read,
/// and Core's thread outlives its answer that it stops, so the shell gave up on an update half
/// way. An update is refused before it begins while Core takes a document, and Core goes on.
#[test]
fn q16_an_update_is_not_installed_while_a_document_is_taken() {
    let dir = fresh_dir("engine-update", "while-reading");
    let (points, points_text) = failpoints(&dir);
    let held = "document.taking";
    let mut core = Core::start_with_env(
        &dir,
        &[
            ("DELEGO_FAILPOINTS", "document.taking=wait"),
            ("DELEGO_FAILPOINTS_STATE", &points_text),
        ],
    );
    std::fs::write(points.join(format!("{held}.wait")), b"").expect("held");
    let notes = input(&dir).join("notes.md");
    std::fs::write(&notes, "Backups run at night.").expect("a document");
    let adding = {
        let (dir, notes) = (dir.clone(), notes.clone());
        std::thread::spawn(move || ctl(&dir, &["document", "add", notes.to_str().expect("path")]))
    };
    let reached = points.join(format!("{held}.reached"));
    let taking = appeared(&reached, Duration::from_secs(30));
    let newer_package = package(&dir, &newer());
    let asked = {
        let (dir, package) = (dir.clone(), newer_package.clone());
        std::thread::spawn(move || shell_update(&dir, &package, true))
    };
    // Every thread is joined before anything is asserted, as in the test above.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !asked.is_finished() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let answered = asked.is_finished();
    let core_ended = core.wait_exit(Duration::from_secs(1));
    let started = workspace_events(&dir, "workspace.update_started");
    std::fs::remove_file(points.join(format!("{held}.wait"))).expect("released");
    let (code, lines, stderr) = adding.join().expect("adding");
    let refused = asked.join().expect("an answer");
    // The document is taken: now the update goes the whole way.
    let installed = (taking && answered).then(|| shell_update(&dir, &newer_package, true));
    stop_engines_on(&dir);

    assert!(taking, "the document was never taken");
    assert!(answered, "the update waited for the document: {refused}");
    assert_eq!(refused["ok"], false, "{refused}");
    let message = refused["rejection"]["message"].as_str().expect("message");
    assert_eq!(
        message,
        "Delego is reading a document; nothing was installed. Choose the file again once it is \
         done"
    );
    assert_eq!(core_ended, None, "Core goes on");
    assert_eq!(started, Vec::<Value>::new(), "no update was started");
    assert_eq!(code, Some(0), "{stderr} {lines:?}");
    assert_eq!(workspace_events(&dir, "document.added").len(), 1);
    let installed = installed.expect("asked again");
    assert_eq!(installed["ok"], true, "{installed}");
}

/// Whether `path` appears within `within`.
fn appeared(path: &Path, within: Duration) -> bool {
    let deadline = std::time::Instant::now() + within;
    while !path.exists() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Stops every Delego process on `dir`: a Core a probe started after the test's own ended.
fn stop_engines_on(dir: &Path) {
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process -Filter \"Name='delego-engine.exe'\" | \
             Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:DELEGO_TEST_DIR) } | \
             ForEach-Object { Stop-Process -Id $_.ProcessId -Force }",
        ])
        .env("DELEGO_TEST_DIR", dir)
        .output();
}

/// `delego-engine --role restore` into `into` from `from`.
fn restore(into: &Path, from: &Path) {
    let output = common::engine()
        .args(["--role", "restore"])
        .args(common::dir_args(into))
        .arg("--from")
        .arg(from)
        .output()
        .expect("restore runs");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Independent review of T7.8: the backup made during an update holds the update's start and
/// not its end. A workspace restored from it says so, and never that the update was not
/// installed when it was, or the reverse.
#[test]
fn q16_a_workspace_restored_from_the_backup_made_during_an_update_says_so() {
    let dir = fresh_dir("engine-update", "restored-during");
    let stopped = update_until_core_stops(&dir);
    drop(stopped.core);
    let into = fresh_dir("engine-update", "restored-into");
    restore(&into, Path::new(&backup_folder(&dir, &stopped.backup_id)));
    // Started by the newer build, whose installer had finished.
    std::fs::write(into.join("dev-version"), newer()).expect("the newer build");
    let _core = Core::start(&into);
    let state = ctl_ok(&into, &["update", "show"]);
    assert_eq!(state["running_version"], newer(), "{state}");
    let last = &state["last"];
    assert_eq!(last["outcome"], "RESTORED", "{state}");
    assert_eq!(last["to_version"], newer(), "{state}");
    let reason = last["reason"].as_str().expect("reason");
    assert!(
        reason.contains("restored from a backup made during the update"),
        "{reason}"
    );
    // Nothing was lost: the run still waits for the same approval.
    assert_eq!(
        pending_approval(&into),
        (stopped.approval.clone(), stopped.digest.clone())
    );
}

#[test]
fn q16_an_approval_whose_tool_changed_in_the_new_version_says_it_needs_a_new_approval() {
    let dir = fresh_dir("engine-update", "tool-changed");
    let (core, waiting, approval, digest) = core_with_an_approval(&dir, &[]);
    drop(core);

    // The newer build's fake tools have another version (a contract the old digest names no
    // longer).
    let _core = Core::start_with_env(&dir, &[("DELEGO_DEV_FAKE_TOOL_VERSION", "2")]);
    let listing = ctl_ok(&dir, &["approval", "list"]);
    let pending = &listing["approvals"][0];
    assert_eq!(
        pending["approval_id"],
        approval.as_str(),
        "not dropped: {listing}"
    );
    assert_eq!(pending["digest"], digest.as_str(), "{listing}");
    let why = pending["needs_new_approval"].as_str().expect("why");
    for words in [
        "`fake.write_idempotent`",
        "version 1",
        "version 2",
        "new approval",
    ] {
        assert!(why.contains(words), "{words:?} not in {why}");
    }

    // Approving it is refused with that reason; it stays pending for its digest.
    let (code, lines, stderr) = ctl(&dir, &["approval", "decide", &approval, "approve"]);
    assert_eq!(code, Some(1), "{stderr} {lines:?}");
    let refusal = lines[0]["body"]["message"].as_str().expect("message");
    assert!(refusal.contains(why), "{refusal}");
    assert_eq!(pending_approval(&dir), (approval.clone(), digest));

    // The window gets the same reason through the shell.
    let window = shell_call(&dir, "approval_list");
    assert_eq!(
        window["answer"]["body"]["approvals"][0]["needs_new_approval"], why,
        "{window}"
    );

    // Denying it closes it, and the run goes on without that action.
    ctl_ok(&dir, &["approval", "decide", &approval, "deny"]);
    let run = wait_for_run(&dir, &waiting, |body| body["waiting_reason"] != "APPROVAL");
    assert_ne!(run["waiting_reason"], "APPROVAL", "{run}");
    let effects = std::fs::read_to_string(dir.join("dev-effects.log")).unwrap_or_default();
    assert_eq!(effects, "", "nothing was written");
}

/// One `call` through the shell's command surface (`ctl link-probe`).
fn shell_call(dir: &Path, command: &str) -> Value {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = common::engine()
        .args(["--role", "ctl"])
        .args(common::dir_args(dir))
        .arg("link-probe")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the probe starts");
    writeln!(child.stdin.take().expect("stdin"), "call {command} {{}}").expect("sent");
    let output = child.wait_with_output().expect("the probe ends");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(stdout.lines().next().expect("a line")).expect("JSON")
}
