//! Tools disabled in the catalogue (M5 T5.13): a tool is disabled or not, per workspace; each
//! change is an event on the workspace stream; disabling twice or enabling one not disabled
//! changes nothing and records nothing.

use delego_domain::{Clock, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    StreamId, create_workspace, disable_tool, disabled_tools, enable_tool, tool_disabled,
    verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::Connection;
use std::path::Path;

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

#[test]
fn a_tool_is_disabled_and_enabled_again_with_an_event_each_time() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("catalogue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("delego.db");
    let database = Database::open(&path, &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, other, "o", event(), NOW).expect("other");

    assert!(
        disable_tool(&database, workspace, "inbox.read", "desktop", event(), NOW).expect("off")
    );
    assert!(
        !disable_tool(&database, workspace, "inbox.read", "desktop", event(), NOW).expect("twice")
    );
    let reader = database.reader().expect("reader");
    assert!(tool_disabled(&reader, workspace, "inbox.read").expect("read"));
    assert!(
        !tool_disabled(&reader, other, "inbox.read").expect("read"),
        "per workspace"
    );
    assert!(!tool_disabled(&reader, workspace, "source.read").expect("read"));
    assert_eq!(
        disabled_tools(&reader, workspace)
            .expect("list")
            .into_iter()
            .collect::<Vec<_>>(),
        ["inbox.read"]
    );

    assert!(enable_tool(&database, workspace, "inbox.read", "ctl", event(), NOW).expect("on"));
    assert!(!enable_tool(&database, workspace, "inbox.read", "ctl", event(), NOW).expect("again"));
    assert!(!tool_disabled(&reader, workspace, "inbox.read").expect("read"));

    let raw = Connection::open(&path).expect("raw");
    let kinds: Vec<String> = raw
        .prepare("SELECT kind FROM events WHERE stream_id = ?1 AND kind LIKE 'tool.%' ORDER BY seq")
        .expect("query")
        .query_map([workspace.to_string()], |row| row.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("kinds");
    assert_eq!(kinds, ["tool.disabled", "tool.enabled"]);
    verify_chain(&reader, &StreamId::Workspace(workspace)).expect("chain");
}
