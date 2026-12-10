//! Events and the hash chain (M1 T1.2, gate Q21 chain part).

use delego_domain::{Clock, EventId, RunId, SystemIds, Timestamp, WorkspaceId};
use delego_ledger::events::{event_document, event_hash, genesis_hash};
use delego_ledger::{
    Ledger, LedgerError, NewEvent, StreamId, events_after, head_problem, verify_chain,
};
use delego_storage::rusqlite::{Connection, params};
use delego_storage::{Database, StorageError};
use proptest::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_793_500_000_000)
    }
}

fn fresh_database(name: &str) -> (Database, PathBuf) {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "ledger-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("delego.db");
    (Database::open(&path, &FixedClock).expect("open"), path)
}

fn event(stream: StreamId, kind: &str, at: i64) -> NewEvent {
    NewEvent {
        id: EventId::new(&mut SystemIds),
        stream,
        kind: kind.to_string(),
        schema_version: 1,
        causation_id: None,
        correlation_id: None,
        payload_ref: None,
        payload_hash: None,
        created_at: Timestamp::from_unix_millis(at),
    }
}

/// Records `count` events on a new run stream, each with a trivial state change.
fn run_stream(ledger: &Ledger<'_>, count: usize) -> StreamId {
    let stream = StreamId::Run(RunId::new(&mut SystemIds));
    for n in 0..count {
        ledger
            .record(event(stream, "test.step", n as i64), |_tx| Ok(()))
            .expect("record");
    }
    stream
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).expect("raw connection")
}

#[test]
fn record_commits_the_change_and_its_event_together() {
    let (database, _) = fresh_database("together");
    let ledger = Ledger::new(&database);
    let workspace = WorkspaceId::new(&mut SystemIds);
    let id = workspace.to_string();
    let (rows, stored) = ledger
        .record(
            event(StreamId::Workspace(workspace), "workspace.created", 7),
            move |tx| {
                Ok(tx.execute(
                    "INSERT INTO workspaces (id, name, created_at) VALUES (?1, 'w', 7)",
                    params![id],
                )?)
            },
        )
        .expect("record");
    assert_eq!(rows, 1);
    assert_eq!((stored.seq, stored.kind.as_str()), (1, "workspace.created"));
    assert_eq!(
        stored.prev_hash,
        genesis_hash(&workspace.to_string()).to_vec()
    );
    assert_eq!(stored.hash, event_hash(&stored).to_vec());

    let reader = database.reader().expect("reader");
    let workspaces: i64 = reader
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    let events: i64 = reader
        .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .expect("count");
    assert_eq!((workspaces, events), (1, 1));
}

#[test]
fn a_failed_change_records_no_event() {
    let (database, _) = fresh_database("failed-change");
    let ledger = Ledger::new(&database);
    let result = ledger.record(
        event(StreamId::Run(RunId::new(&mut SystemIds)), "run.created", 1),
        |tx| {
            tx.execute(
                "INSERT INTO workspaces (id, name, created_at) VALUES ('w', 'w', 1)",
                [],
            )?;
            Err::<(), _>(StorageError::WriterStopped)
        },
    );
    assert!(result.is_err());
    let reader = database.reader().expect("reader");
    let counts: (i64, i64) = reader
        .query_row(
            "SELECT (SELECT count(*) FROM workspaces), (SELECT count(*) FROM events)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("counts");
    assert_eq!(counts, (0, 0));
}

#[test]
fn an_event_that_cannot_be_appended_rolls_the_change_back() {
    let (database, _) = fresh_database("failed-event");
    let ledger = Ledger::new(&database);
    let first = event(StreamId::Run(RunId::new(&mut SystemIds)), "run.created", 1);
    let duplicate_id = first.clone(); // same event id: the second insert violates UNIQUE (id)
    ledger.record(first, |_tx| Ok(())).expect("first");
    let result = ledger.record(duplicate_id, |tx| {
        tx.execute(
            "INSERT INTO workspaces (id, name, created_at) VALUES ('w', 'w', 1)",
            [],
        )?;
        Ok(())
    });
    assert!(result.is_err());
    let workspaces: i64 = database
        .reader()
        .expect("reader")
        .query_row("SELECT count(*) FROM workspaces", [], |r| r.get(0))
        .expect("count");
    assert_eq!(workspaces, 0, "the change was rolled back with the event");
}

#[test]
fn invalid_events_are_refused_before_anything_is_written() {
    let (database, _) = fresh_database("invalid");
    let ledger = Ledger::new(&database);
    let stream = StreamId::Run(RunId::new(&mut SystemIds));
    for kind in ["", "Run.Created", "run created", "run/created"] {
        assert!(matches!(
            ledger.record(event(stream, kind, 1), |_tx| Ok(())),
            Err(LedgerError::InvalidEvent(_))
        ));
    }
    let mut zero = event(stream, "run.created", 1);
    zero.schema_version = 0;
    assert!(matches!(
        ledger.record(zero, |_tx| Ok(())),
        Err(LedgerError::InvalidEvent(_))
    ));
}

#[test]
fn sequence_numbers_are_per_stream_and_gseq_is_global() {
    let (database, _) = fresh_database("sequences");
    let ledger = Ledger::new(&database);
    let a = StreamId::Run(RunId::new(&mut SystemIds));
    let b = StreamId::Run(RunId::new(&mut SystemIds));
    let mut seen = Vec::new();
    for stream in [a, b, a, a, b] {
        let (_, stored) = ledger
            .record(event(stream, "test.step", 1), |_tx| Ok(()))
            .expect("record");
        seen.push((stored.stream_id.clone(), stored.seq, stored.gseq));
    }
    let seqs: Vec<i64> = seen.iter().map(|s| s.1).collect();
    assert_eq!(seqs, [1, 1, 2, 3, 2]);
    assert!(
        seen.windows(2).all(|w| w[0].2 < w[1].2),
        "gseq strictly increasing: {seen:?}"
    );
    let reader = database.reader().expect("reader");
    assert_eq!(verify_chain(&reader, &a).expect("check").broken, None);
    assert_eq!(verify_chain(&reader, &b).expect("check").events, 2);
}

#[test]
fn replay_from_any_gseq_returns_the_same_events_in_order() {
    let (database, _) = fresh_database("replay");
    let ledger = Ledger::new(&database);
    run_stream(&ledger, 4);
    run_stream(&ledger, 3);
    let reader = database.reader().expect("reader");
    let all = events_after(&reader, 0, 1_000).expect("all");
    assert_eq!(all.len(), 7);
    assert!(all.windows(2).all(|w| w[0].gseq < w[1].gseq));
    for (index, from) in all.iter().enumerate() {
        let tail = events_after(&reader, from.gseq, 1_000).expect("tail");
        assert_eq!(tail, all[index + 1..].to_vec());
        assert_eq!(
            events_after(&reader, from.gseq, 1_000).expect("again"),
            tail,
            "replay is stable"
        );
    }
    assert_eq!(
        events_after(&reader, 0, 2).expect("page").len(),
        2,
        "limit respected"
    );
}

#[test]
fn q21_untouched_chain_verifies() {
    let (database, _) = fresh_database("untouched");
    let stream = run_stream(&Ledger::new(&database), 5);
    let check = verify_chain(&database.reader().expect("reader"), &stream).expect("check");
    assert_eq!((check.events, check.broken), (5, None));
}

fn broken_at(path: &Path, stream: &StreamId) -> Option<i64> {
    verify_chain(&raw(path), stream)
        .expect("check")
        .broken
        .map(|b| b.seq)
}

#[test]
fn q21_chain_detects_a_modified_event() {
    let (database, path) = fresh_database("modified");
    let stream = run_stream(&Ledger::new(&database), 5);
    for column_change in [
        "kind = 'test.other'",
        "created_at = created_at + 1",
        "id = 'forged-id'",
        "payload_hash = zeroblob(32)",
        "schema_version = 2",
    ] {
        let connection = raw(&path);
        connection.execute_batch("BEGIN").expect("begin");
        connection
            .execute(
                &format!("UPDATE events SET {column_change} WHERE stream_id = ?1 AND seq = 3"),
                params![stream.as_text()],
            )
            .expect("tamper");
        assert_eq!(
            verify_chain(&connection, &stream)
                .expect("check")
                .broken
                .map(|b| b.seq),
            Some(3),
            "{column_change}"
        );
        connection.execute_batch("ROLLBACK").expect("undo");
    }
    assert_eq!(broken_at(&path, &stream), None);
}

#[test]
fn q21_chain_detects_a_deleted_event() {
    let (database, path) = fresh_database("deleted");
    let stream = run_stream(&Ledger::new(&database), 5);
    raw(&path)
        .execute(
            "DELETE FROM events WHERE stream_id = ?1 AND seq = 2",
            params![stream.as_text()],
        )
        .expect("delete");
    assert_eq!(broken_at(&path, &stream), Some(3));
}

#[test]
fn q21_chain_detects_a_deleted_last_event_only_through_the_count() {
    // Deleting the newest event leaves a valid shorter chain: the chain alone cannot see it.
    // A run bundle carries the chain head (architecture.md §15.1) for exactly this case.
    let (database, path) = fresh_database("deleted-last");
    let stream = run_stream(&Ledger::new(&database), 3);
    raw(&path)
        .execute(
            "DELETE FROM events WHERE stream_id = ?1 AND seq = 3",
            params![stream.as_text()],
        )
        .expect("delete");
    let check = verify_chain(&raw(&path), &stream).expect("check");
    assert_eq!((check.events, check.broken), (2, None));
}

/// M7 T7.10: the head a run bundle recorded is what reveals the newest events cut off, and a
/// chain rewritten from an event on.
#[test]
fn q21_a_head_kept_elsewhere_reveals_the_newest_events_cut_off() {
    let (database, path) = fresh_database("head");
    let stream = run_stream(&Ledger::new(&database), 3);
    let head: (i64, Vec<u8>) = raw(&path)
        .query_row(
            "SELECT seq, hash FROM events WHERE stream_id = ?1 ORDER BY seq DESC LIMIT 1",
            params![stream.as_text()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("head");
    let hash: [u8; 32] = head.1.clone().try_into().expect("32 bytes");
    assert_eq!(
        head_problem(&raw(&path), &stream, head.0, &hash).expect("check"),
        None
    );
    // A head older than the stream's newest event: later events extend it.
    let first: Vec<u8> = raw(&path)
        .query_row(
            "SELECT hash FROM events WHERE stream_id = ?1 AND seq = 1",
            params![stream.as_text()],
            |row| row.get(0),
        )
        .expect("first");
    let first: [u8; 32] = first.try_into().expect("32 bytes");
    assert_eq!(
        head_problem(&raw(&path), &stream, 1, &first).expect("check"),
        None
    );
    // Another hash at the head's seq: rewritten.
    assert_eq!(
        head_problem(&raw(&path), &stream, 1, &hash).expect("check"),
        Some(
            "event seq 1 is not the one the head kept elsewhere names: the chain was rewritten \
             at or before it"
                .to_string()
        )
    );

    raw(&path)
        .execute(
            "DELETE FROM events WHERE stream_id = ?1 AND seq = 3",
            params![stream.as_text()],
        )
        .expect("delete");
    assert_eq!(
        verify_chain(&raw(&path), &stream).expect("check").broken,
        None,
        "the chain alone sees nothing"
    );
    assert_eq!(
        head_problem(&raw(&path), &stream, head.0, &hash).expect("check"),
        Some(
            "the head kept elsewhere is seq 3, but the chain ends at seq 2: its newest events \
             were cut off"
                .to_string()
        )
    );
}

#[test]
fn q21_chain_detects_an_inserted_event() {
    let (database, path) = fresh_database("inserted");
    let stream = run_stream(&Ledger::new(&database), 3);
    let connection = raw(&path);
    // Shift seq 3 to 4 and slip a forged event in at seq 3.
    connection
        .execute(
            "UPDATE events SET seq = 4 WHERE stream_id = ?1 AND seq = 3",
            params![stream.as_text()],
        )
        .expect("shift");
    connection
        .execute(
            "INSERT INTO events (id, stream_id, seq, kind, schema_version, prev_hash, hash, created_at)
             VALUES ('forged', ?1, 3, 'test.forged', 1, zeroblob(32), zeroblob(32), 1)",
            params![stream.as_text()],
        )
        .expect("insert");
    assert_eq!(broken_at(&path, &stream), Some(3));
}

#[test]
fn q21_chain_detects_an_appended_forged_event() {
    let (database, path) = fresh_database("appended");
    let stream = run_stream(&Ledger::new(&database), 3);
    raw(&path)
        .execute(
            "INSERT INTO events (id, stream_id, seq, kind, schema_version, prev_hash, hash, created_at)
             VALUES ('forged', ?1, 4, 'test.forged', 1, zeroblob(32), zeroblob(32), 1)",
            params![stream.as_text()],
        )
        .expect("insert");
    assert_eq!(broken_at(&path, &stream), Some(4));
}

#[test]
fn q21_chain_detects_reordered_events() {
    let (database, path) = fresh_database("reordered");
    let stream = run_stream(&Ledger::new(&database), 4);
    let connection = raw(&path);
    connection.execute_batch("BEGIN").expect("begin");
    let s = stream.as_text();
    connection
        .execute(
            "UPDATE events SET seq = 100 WHERE stream_id = ?1 AND seq = 2",
            params![s],
        )
        .expect("a");
    connection
        .execute(
            "UPDATE events SET seq = 2 WHERE stream_id = ?1 AND seq = 3",
            params![s],
        )
        .expect("b");
    connection
        .execute(
            "UPDATE events SET seq = 3 WHERE stream_id = ?1 AND seq = 100",
            params![s],
        )
        .expect("c");
    connection.execute_batch("COMMIT").expect("commit");
    assert_eq!(broken_at(&path, &stream), Some(2));
}

#[test]
fn q21_chain_detects_reordered_global_sequence() {
    let (database, path) = fresh_database("regseq");
    let stream = run_stream(&Ledger::new(&database), 3);
    let connection = raw(&path);
    let s = stream.as_text();
    connection
        .execute(
            "UPDATE events SET gseq = 1000 WHERE stream_id = ?1 AND seq = 1",
            params![s],
        )
        .expect("move");
    assert_eq!(broken_at(&path, &stream), Some(2));
}

fn literal_value(text: Option<&str>) -> serde_json::Value {
    text.map_or(serde_json::Value::Null, |s| {
        serde_json::Value::String(s.to_string())
    })
}

proptest! {
    /// The hand-written event document equals the generic RFC 8785 serialization.
    #[test]
    fn event_document_is_canonical_json(
        id in any::<String>(),
        stream_id in any::<String>(),
        kind in "[a-z0-9._]{1,20}",
        seq in 1i64..1_000_000,
        schema_version in 1i64..100,
        created_at in 0i64..9_007_199_254_740_991,
        causation in proptest::option::of(any::<String>()),
        correlation in proptest::option::of(any::<String>()),
        payload_hash in proptest::option::of(any::<[u8; 32]>()),
        prev_hash in any::<[u8; 32]>(),
    ) {
        let stored = delego_ledger::StoredEvent {
            gseq: 1, id: id.clone(), stream_id: stream_id.clone(), seq, kind: kind.clone(), schema_version,
            causation_id: causation.clone(), correlation_id: correlation.clone(), payload_ref: None,
            payload_hash: payload_hash.map(|h| h.to_vec()), prev_hash: prev_hash.to_vec(), hash: Vec::new(), created_at,
        };
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let generic = delego_domain::canonical::to_canonical_string(&serde_json::json!({
            "d": "delego.event.v1",
            "id": id, "stream_id": stream_id, "seq": seq, "kind": kind, "schema_version": schema_version,
            "causation_id": literal_value(causation.as_deref()),
            "correlation_id": literal_value(correlation.as_deref()),
            "payload_hash": payload_hash.map_or(serde_json::Value::Null, |h| serde_json::Value::String(hex(&h))),
            "prev_hash": hex(&prev_hash), "created_at": created_at,
        })).expect("canonical");
        prop_assert_eq!(event_document(&stored), generic);
    }
}
