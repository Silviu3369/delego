//! Display preferences (M3 T3.6b): the watchlist a person pins in the desktop app.

use delego_domain::{Clock, EventId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::{
    StreamId, WATCHLIST_MAX, WatchItem, check_watchlist, create_workspace, set_watchlist,
    stream_events, watchlist,
};
use delego_storage::Database;
use std::path::Path;

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn item(kind: &str, id: &str) -> WatchItem {
    WatchItem {
        kind: kind.to_string(),
        id: id.to_string(),
    }
}

fn database(name: &str) -> (Database, WorkspaceId) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("preferences-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", EventId::new(&mut SystemIds), NOW)
        .expect("workspace");
    (database, workspace)
}

#[test]
fn the_watchlist_is_empty_then_replaced_as_a_whole_in_the_order_given() {
    let (database, workspace) = database("replace");
    let read = |database: &Database| watchlist(&database.reader().expect("reader"), workspace);
    assert_eq!(read(&database).expect("read"), Vec::new());
    let pinned = vec![
        item("run", "0190a2b3-c4d5-7e6f-8a9b-0c1d2e3f4001"),
        item("agent", "investigator"),
        item("skill", "delego/evidence-report"),
    ];
    set_watchlist(&database, workspace, pinned.clone(), NOW).expect("set");
    assert_eq!(read(&database).expect("read"), pinned);
    set_watchlist(&database, workspace, vec![pinned[1].clone()], NOW).expect("replace");
    assert_eq!(read(&database).expect("read"), vec![pinned[1].clone()]);
    set_watchlist(&database, workspace, Vec::new(), NOW).expect("clear");
    assert_eq!(read(&database).expect("read"), Vec::new());
    // A display preference grants nothing: it is not an event on the workspace's chain.
    let events = stream_events(
        &database.reader().expect("reader"),
        &StreamId::Workspace(workspace),
        0,
    )
    .expect("events");
    assert!(
        events
            .iter()
            .all(|event| !event.kind.starts_with("watchlist")),
        "{events:?}"
    );
}

#[test]
fn a_watchlist_names_known_kinds_once_each_with_plain_ids_and_has_a_limit() {
    assert!(check_watchlist(&[item("run", "r1"), item("artifact", "r1")]).is_ok());
    let too_many: Vec<WatchItem> = (0..=WATCHLIST_MAX)
        .map(|i| item("run", &format!("r{i}")))
        .collect();
    for bad in [
        vec![item("secret", "x")],
        vec![item("run", "")],
        vec![item("run", "a b")],
        vec![item("run", "a\u{1b}b")],
        vec![item("run", &"x".repeat(257))],
        vec![item("run", "r1"), item("run", "r1")],
        too_many,
    ] {
        assert!(check_watchlist(&bad).is_err(), "{bad:?}");
    }
    let (database, workspace) = database("refused");
    let pinned = vec![item("run", "r1")];
    set_watchlist(&database, workspace, pinned.clone(), NOW).expect("set");
    assert!(set_watchlist(&database, workspace, vec![item("secret", "x")], NOW).is_err());
    assert_eq!(
        watchlist(&database.reader().expect("reader"), workspace).expect("read"),
        pinned,
        "a refused list changes nothing"
    );
}
