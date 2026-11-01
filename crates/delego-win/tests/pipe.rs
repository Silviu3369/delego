//! The pipe as Windows actually applies it (security.md §6; parts of Q9 and Q17).
#![cfg(windows)]

use delego_win::{
    canonical_sid, create_pipe_server, current_user_sid, pipe_client_process_id, pipe_dacl_sddl,
    pipe_server_process_id,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::ClientOptions;

fn unique_name(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!(
        r"\\.\pipe\delego-test-{test}-{}-{nanos}",
        std::process::id()
    )
}

/// (ACE type, canonical SID) pairs of an SDDL DACL such as `D:P(D;;FA;;;NU)(A;;FA;;;S-1-…)`.
/// Windows writes well-known SIDs as aliases (`NU`, or `LA` when the user is the local
/// administrator, as on CI runners), so each SID is resolved through Windows.
fn aces(sddl: &str) -> Vec<(String, String)> {
    sddl.split('(')
        .skip(1)
        .map(|ace| {
            let fields: Vec<&str> = ace.trim_end_matches(')').split(';').collect();
            let sid = canonical_sid(fields[5]).expect("a SID Windows wrote");
            (fields[0].to_string(), sid)
        })
        .collect()
}

#[tokio::test]
async fn q09_the_pipe_grants_only_the_user_and_denies_the_network() {
    let name = unique_name("dacl");
    let server = create_pipe_server(&name, true).expect("create");
    let client = ClientOptions::new().open(&name).expect("open");
    server.connect().await.expect("connect");
    let sddl = pipe_dacl_sddl(&client).expect("dacl");
    assert!(sddl.starts_with("D:P"), "protected, not inherited: {sddl}");
    let sid = current_user_sid().expect("sid");
    assert_eq!(
        aces(&sddl),
        [
            ("D".to_string(), "S-1-5-2".to_string()),
            ("A".to_string(), sid)
        ],
        "{sddl}"
    );
}

#[tokio::test]
async fn both_ends_see_the_process_on_the_other_side() {
    let name = unique_name("pids");
    let server = create_pipe_server(&name, true).expect("create");
    let mut client = ClientOptions::new().open(&name).expect("open");
    let mut server = server;
    server.connect().await.expect("connect");
    assert_eq!(
        pipe_client_process_id(&server).expect("client pid"),
        std::process::id()
    );
    assert_eq!(
        pipe_server_process_id(&client).expect("server pid"),
        std::process::id()
    );
    client.write_all(b"ping").await.expect("write");
    let mut buffer = [0u8; 4];
    server.read_exact(&mut buffer).await.expect("read");
    assert_eq!(&buffer, b"ping");
}

#[tokio::test]
async fn q17_a_name_created_first_by_someone_else_cannot_be_taken() {
    let name = unique_name("squat");
    // The squatter: any process of any user that created the name first.
    let _squatter = create_pipe_server(&name, false).expect("squat");
    let error = create_pipe_server(&name, true).expect_err("the first-instance flag refuses");
    assert_eq!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied,
        "{error}"
    );
    // A later instance of a pipe Delego itself owns is fine.
    let own = unique_name("own");
    let _first = create_pipe_server(&own, true).expect("first");
    let _second = create_pipe_server(&own, false).expect("second instance");
}

#[tokio::test]
async fn q09_a_remote_client_is_refused() {
    let name = unique_name("remote");
    let _server = create_pipe_server(&name, true).expect("create");
    let local = name.trim_start_matches(r"\\.\pipe\");
    // Through the loopback redirector the client counts as remote; without the Server service
    // the path does not resolve at all. Either way, no connection.
    for host in ["localhost", "127.0.0.1"] {
        let remote = format!(r"\\{host}\pipe\{local}");
        assert!(ClientOptions::new().open(&remote).is_err(), "{remote}");
    }
}
