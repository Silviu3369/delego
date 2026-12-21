//! Security gates with real processes (M1 T1.10): Q9 (pipe clients) and Q17 (pipe
//! impersonation); since M4 T4.5, Q4, Q5 and Q6 in `m4.rs` (development build). Lower-level parts: the pipe's descriptor and squatting in
//! crates/delego-win/tests/pipe.rs, Core's client decision in apps/engine/src/verify.rs, and the
//! clients' server decision (including the genuine executable run by another user, simulated)
//! in crates/delego-client/src/server.rs; the desktop shell's link in apps/engine/tests/link.rs.
//! Manual, once per
//! release: a second user account connecting, and the genuine engine run as server by another
//! user (tests cannot create accounts).
#![cfg(windows)]

#[path = "../../apps/engine/tests/common/mod.rs"]
mod common;

// Q4, Q5, Q6 for the first side effect (M4 T4.5): a development build with fakes.
#[cfg(all(feature = "dev-approvals", feature = "dev-fakes"))]
mod m4;

use common::{Core, ctl, dir_args, engine, fresh_dir, pipe_name};
use delego_protocol::{Envelope, HealthGet, Message, encode_frame};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

#[test]
fn q09_the_genuine_ctl_is_served() {
    let dir = fresh_dir("engine-ipc", "served");
    let _core = Core::start(&dir);
    let (code, lines, stderr) = ctl(&dir, &["health"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(lines[0]["kind"], "health.status");
    assert_eq!(lines[0]["body"]["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn q09_a_client_from_another_executable_is_rejected() {
    let dir = fresh_dir("engine-ipc", "foreign-client");
    let core = Core::start(&dir);
    let name = pipe_name(&dir).expect("pipe name");
    // This test binary is the user's own process, but not a Delego executable.
    let mut client = ClientOptions::new()
        .open(&name)
        .expect("the DACL lets the user open it");
    let id = uuid::Uuid::now_v7();
    let frame = encode_frame(&Envelope {
        id,
        corr: id,
        message: Message::HealthGet(HealthGet {}),
    })
    .expect("frame");
    let _ = client.write_all(&frame).await;
    let mut buffer = [0u8; 64];
    let read = tokio::time::timeout(Duration::from_secs(10), client.read(&mut buffer)).await;
    match read {
        Ok(Ok(0)) | Ok(Err(_)) => {}
        Ok(Ok(n)) => panic!("Core answered an unverified client with {n} bytes"),
        Err(_) => panic!("Core neither answered nor closed the connection"),
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !core.log().contains("client rejected") {
        assert!(Instant::now() < deadline, "the rejection is not logged");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn q17_core_refuses_to_start_on_a_squatted_name() {
    let dir = fresh_dir("engine-ipc", "squatted");
    let run_dir = dir.join("run");
    std::fs::create_dir_all(&run_dir).expect("run dir");
    let name = format!(r"\\.\pipe\delego-squat-test-{}", std::process::id());
    std::fs::write(run_dir.join("pipe-name"), &name).expect("name");
    // The squatter: a process that created the name before Core.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let _squatter =
        runtime.block_on(async { delego_win::create_pipe_server(&name, false).expect("squat") });
    let output = engine()
        .args(["--role", "core"])
        .args(dir_args(&dir))
        .output()
        .expect("core runs");
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already taken"), "{stderr}");
}

#[test]
fn q17_ctl_refuses_a_server_that_is_not_the_engine() {
    let dir = fresh_dir("engine-ipc", "foreign-server");
    let run_dir = dir.join("run");
    std::fs::create_dir_all(&run_dir).expect("run dir");
    let name = format!(r"\\.\pipe\delego-impostor-test-{}", std::process::id());
    std::fs::write(run_dir.join("pipe-name"), &name).expect("name");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let impostor =
        runtime.block_on(async { delego_win::create_pipe_server(&name, true).expect("serve") });
    // The impostor accepts in the background and would answer anything it is sent.
    let accepting = std::thread::spawn(move || {
        runtime.block_on(async move {
            let mut impostor = impostor;
            let _ = impostor.connect().await;
            let mut buffer = [0u8; 4096];
            let received =
                tokio::time::timeout(Duration::from_secs(5), impostor.read(&mut buffer)).await;
            matches!(received, Ok(Ok(n)) if n > 0)
        })
    });
    let (code, lines, stderr) = ctl(&dir, &["health"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(lines.is_empty());
    assert!(stderr.contains("refusing the server"), "{stderr}");
    assert!(stderr.contains("not this delego-engine.exe"), "{stderr}");
    assert!(
        !accepting.join().expect("impostor"),
        "ctl sent nothing to the impostor"
    );
}

#[test]
fn q17_the_pipe_name_cannot_be_derived_from_the_user_sid_alone() {
    let sid = delego_win::current_user_sid().expect("sid");
    let mut names = Vec::new();
    for name in ["name-a", "name-b"] {
        let dir = fresh_dir("engine-ipc", name);
        let core = Core::start(&dir);
        let pipe = pipe_name(&dir).expect("name");
        let prefix = format!(r"\\.\pipe\delego-{sid}-");
        let random = pipe
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("{pipe}"));
        assert_eq!(random.len(), 64);
        assert!(random.bytes().all(|b| b.is_ascii_hexdigit()));
        drop(core);
        // The name is kept: Core uses the same one next time.
        let again = Core::start(&dir);
        assert_eq!(pipe_name(&dir).as_deref(), Some(pipe.as_str()));
        drop(again);
        names.push(pipe);
    }
    assert_ne!(names[0], names[1]);
}

/// M5 T5.16 (ADR-012 amendment): outside development builds `ctl` adds no provider and no
/// account and lets no data class go somewhere new; those changes are completed in the
/// desktop's native confirmation. Narrowing needs none. Since M9 T9.7 (ADR-036, 1) it adds no
/// source either: refused before Core looks at the account it names.
#[cfg(not(feature = "dev-approvals"))]
#[test]
fn q08_ctl_widens_nothing_where_data_may_go_outside_development_builds() {
    use delego_models::adapters::FAMILIES;
    let dir = fresh_dir("engine-ipc", "ctl-widening");
    let _core = Core::start(&dir);
    let (_, listing, _) = ctl(&dir, &["account", "list"]);
    let connector = listing[0]["body"]["connectors"][0]["connector"]
        .as_str()
        .expect("this build has a connector")
        .to_string();
    let widening: [&[&str]; 4] = [
        &[
            "provider",
            "add",
            "remote",
            "--protocol",
            FAMILIES[0],
            "--base-url",
            "https://models.example.test/v1",
            "--auth",
            "none",
        ],
        &[
            "account",
            "add",
            "t516-release",
            "--connector",
            &connector,
            "--destination",
            "owner/repository",
        ],
        &["data-policy", "set", "CONFIDENTIAL", "LOCAL", "REMOTE"],
        &[
            "source",
            "add",
            "Company",
            "--account",
            "0194b2c0-0000-7000-8000-000000000000",
            "--folder",
            "docs",
            "--class",
            "INTERNAL",
        ],
    ];
    for args in widening {
        let (code, lines, stderr) = ctl(&dir, args);
        assert_eq!(
            code,
            Some(1),
            "{args:?} must be refused: {stderr} {lines:?}"
        );
        assert_eq!(lines[0]["body"]["code"], "refused", "{args:?}");
        let message = lines[0]["body"]["message"].as_str().unwrap_or("");
        assert!(
            message.contains("native confirmation"),
            "{args:?}: {message}"
        );
    }
    let (code, lines, stderr) = ctl(&dir, &["data-policy", "set", "INTERNAL", "LOCAL"]);
    assert_eq!(
        code,
        Some(0),
        "narrowing needs no confirmation: {stderr} {lines:?}"
    );
    let (_, shown, _) = ctl(&dir, &["data-policy", "show"]);
    assert_eq!(
        shown[0]["body"]["policy"]["CONFIDENTIAL"],
        serde_json::json!(["LOCAL"]),
        "nothing widened"
    );
    let (_, providers, _) = ctl(&dir, &["provider", "list"]);
    assert_eq!(providers[0]["body"]["providers"], serde_json::json!([]));
    let (_, accounts, _) = ctl(&dir, &["account", "list"]);
    assert_eq!(accounts[0]["body"]["accounts"], serde_json::json!([]));
    let (_, sources, _) = ctl(&dir, &["source", "list"]);
    assert_eq!(sources[0]["body"]["sources"], serde_json::json!([]));
}
