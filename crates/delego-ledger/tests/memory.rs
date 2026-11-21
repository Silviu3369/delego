//! Curated memory (M5 T5.7; ADR-017; architecture.md §13.2): a model only proposes, and an item
//! is kept only on the person's yes. Corrections supersede, never overwrite; a kept item may
//! expire; a newer version of a document it cites sends it back for review; a candidate from a
//! tainted run is marked tainted. Every change is an event on the workspace stream.

use delego_domain::{
    Clock, DataClass, EventId, MemoryItemId, RunId, SystemIds, TaskId, Timestamp, WorkspaceId,
};
use delego_ledger::{
    LedgerError, MemoryProposal, MemorySource, MemoryStatus, NewRun, StreamId, claim,
    correct_memory, create_run, create_workspace, keep_memory, memory_item, memory_items,
    propose_memory, reject_memory, taint, verify_chain,
};
use delego_storage::Database;
use delego_storage::rusqlite::params;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: Timestamp = Timestamp::from_unix_millis(1_793_500_000_000);
const DAY: i64 = 86_400_000;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        NOW
    }
}

fn at(offset_ms: i64) -> Timestamp {
    Timestamp::from_unix_millis(NOW.unix_millis() + offset_ms)
}

fn event() -> EventId {
    EventId::new(&mut SystemIds)
}

struct Fixture {
    database: Database,
    workspace: WorkspaceId,
    run: RunId,
}

/// A workspace with one INTERNAL run and one document (`file:q3.md`, version 1, two passages).
fn fixture(name: &str) -> Fixture {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "memory-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let workspace = WorkspaceId::new(&mut SystemIds);
    create_workspace(&database, workspace, "w", event(), NOW).expect("workspace");
    let run = new_run(&database, workspace);
    add_source(
        &database,
        workspace,
        "s-q3-v1",
        "file:q3.md",
        1,
        "INTERNAL",
        NOW,
    );
    Fixture {
        database,
        workspace,
        run,
    }
}

fn new_run(database: &Database, workspace: WorkspaceId) -> RunId {
    let run = RunId::new(&mut SystemIds);
    create_run(
        database,
        NewRun {
            workspace,
            task: TaskId::new(&mut SystemIds),
            run,
            owner: "silviu".to_string(),
            goal: "How did revenue develop?".to_string(),
            acceptance: json!({}),
            pinned_config: json!({"data_class": "INTERNAL"}),
            deadline_at: None,
            follows: None,
        },
        event(),
        NOW,
    )
    .expect("run");
    run
}

/// A source version with two passages, as retrieval stores them.
fn add_source(
    database: &Database,
    workspace: WorkspaceId,
    id: &str,
    origin: &str,
    version: i64,
    class: &str,
    at: Timestamp,
) {
    let (id, origin, class, workspace) = (
        id.to_string(),
        origin.to_string(),
        class.to_string(),
        workspace.to_string(),
    );
    database
        .writer()
        .write(move |tx| {
            tx.execute(
                "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                      taint, fetched_at, data_class)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'text/markdown', 10, 0, ?6, ?7)",
                params![
                    id,
                    workspace,
                    origin,
                    version,
                    vec![7u8; 32],
                    at.unix_millis(),
                    class
                ],
            )?;
            for ordinal in 0..2 {
                tx.execute(
                    "INSERT INTO passages (source_id, ordinal, text) VALUES (?1, ?2, 'text')",
                    params![id, ordinal],
                )?;
            }
            Ok(())
        })
        .expect("source");
}

fn proposal(fixture: &Fixture, statement: &str, sources: Vec<MemorySource>) -> MemoryProposal {
    MemoryProposal {
        id: MemoryItemId::new(&mut SystemIds),
        workspace: fixture.workspace,
        run: fixture.run,
        statement: statement.to_string(),
        sources,
        data_class: DataClass::Internal,
        key: format!("delego-op-{}", MemoryItemId::new(&mut SystemIds)),
    }
}

fn cites(source: &str, passage: u32) -> Vec<MemorySource> {
    vec![MemorySource {
        source_id: source.to_string(),
        passage,
    }]
}

fn kinds(fixture: &Fixture) -> Vec<String> {
    let reader = fixture.database.reader().expect("reader");
    let mut statement = reader
        .prepare(
            "SELECT kind FROM events WHERE stream_id = ?1 AND kind LIKE 'memory.%' ORDER BY seq",
        )
        .expect("query");
    statement
        .query_map([fixture.workspace.to_string()], |row| row.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("kinds")
}

#[test]
fn a_model_only_proposes_and_nothing_is_kept_without_the_persons_yes() {
    let f = fixture("yes");
    let proposed = propose_memory(
        &f.database,
        proposal(&f, "Revenue grew 12% in Q3.", cites("s-q3-v1", 1)),
        event(),
        NOW,
    )
    .expect("proposed");
    assert_eq!(proposed.status, MemoryStatus::Proposed);
    assert_eq!(proposed.version, 1);
    assert_eq!(
        proposed.memory_id, proposed.id,
        "the first version names the item"
    );
    assert_eq!(
        proposed.proposed_by_run.as_deref(),
        Some(f.run.to_string().as_str())
    );
    assert_eq!(proposed.data_class, DataClass::Internal);
    assert_eq!(proposed.decided_by, None);
    let reader = || f.database.reader().expect("reader");
    let listed = memory_items(&reader(), f.workspace, NOW).expect("list");
    assert_eq!(listed.len(), 1);
    assert!(listed.iter().all(|item| item.status != MemoryStatus::Kept));

    let kept = keep_memory(
        &f.database,
        f.workspace,
        &proposed.id,
        "ctl (dev-approvals)",
        None,
        event(),
        at(1_000),
    )
    .expect("kept");
    assert_eq!(kept.status, MemoryStatus::Kept);
    assert_eq!(kept.decided_by.as_deref(), Some("ctl (dev-approvals)"));
    assert_eq!(kept.decided_at, Some(at(1_000)));
    assert_eq!(kept.statement, "Revenue grew 12% in Q3.");
    assert_eq!(kinds(&f), ["memory.proposed", "memory.kept"]);
    let chain = verify_chain(&reader(), &StreamId::Workspace(f.workspace)).expect("chain");
    assert!(chain.broken.is_none());

    // Rejecting withdraws it; a rejected item is never kept again.
    let rejected = reject_memory(
        &f.database,
        f.workspace,
        &kept.id,
        "desktop",
        event(),
        at(2_000),
    )
    .expect("rejected");
    assert_eq!(rejected.status, MemoryStatus::Rejected);
    assert!(
        keep_memory(
            &f.database,
            f.workspace,
            &kept.id,
            "ctl",
            None,
            event(),
            at(3_000)
        )
        .is_err()
    );
}

#[test]
fn a_proposal_is_checked_and_recorded_once() {
    let f = fixture("checked");
    for (statement, sources) in [
        ("", cites("s-q3-v1", 0)),
        ("   ", cites("s-q3-v1", 0)),
        ("Escape \u{1b}[2J here.", cites("s-q3-v1", 0)),
        (&"x".repeat(1_001) as &str, cites("s-q3-v1", 0)),
        ("No such passage.", cites("s-q3-v1", 9)),
        ("No such source.", cites("s-missing", 0)),
        (
            "Too many sources.",
            (0..11)
                .map(|_| MemorySource {
                    source_id: "s-q3-v1".to_string(),
                    passage: 0,
                })
                .collect(),
        ),
    ] {
        let refused = propose_memory(&f.database, proposal(&f, statement, sources), event(), NOW)
            .expect_err("refused");
        assert!(
            matches!(refused, LedgerError::InvalidOperation(_)),
            "{statement}: {refused:?}"
        );
    }
    // A source of another workspace, and one above the run's data class, are not the run's.
    let other = WorkspaceId::new(&mut SystemIds);
    create_workspace(&f.database, other, "other", event(), NOW).expect("workspace");
    add_source(
        &f.database,
        other,
        "s-other",
        "file:other.md",
        1,
        "INTERNAL",
        NOW,
    );
    add_source(
        &f.database,
        f.workspace,
        "s-secret",
        "file:hr.md",
        1,
        "CONFIDENTIAL",
        NOW,
    );
    for source in ["s-other", "s-secret"] {
        let refused = propose_memory(
            &f.database,
            proposal(&f, "Not this run's to cite.", cites(source, 0)),
            event(),
            NOW,
        )
        .expect_err(source);
        assert!(
            matches!(refused, LedgerError::InvalidOperation(_)),
            "{source}"
        );
    }
    // No sources: the run is the provenance. Secret data is never kept.
    propose_memory(
        &f.database,
        proposal(&f, "Reports go to ops.", Vec::new()),
        event(),
        NOW,
    )
    .expect("no sources");
    let mut secret = proposal(&f, "Secret.", Vec::new());
    secret.data_class = DataClass::Secret;
    assert!(propose_memory(&f.database, secret, event(), NOW).is_err());

    // The same operation's proposal, sent again, is the same item.
    let first = proposal(&f, "Revenue grew 12% in Q3.", cites("s-q3-v1", 1));
    let mut again = first.clone();
    again.id = MemoryItemId::new(&mut SystemIds);
    let one = propose_memory(&f.database, first, event(), NOW).expect("first");
    let two = propose_memory(&f.database, again, event(), NOW).expect("again");
    assert_eq!(one.id, two.id);
    let reader = f.database.reader().expect("reader");
    assert_eq!(
        memory_items(&reader, f.workspace, NOW).expect("list").len(),
        2
    );
}

#[test]
fn a_candidate_from_a_tainted_run_is_marked_tainted() {
    let f = fixture("taint");
    let clean = propose_memory(
        &f.database,
        proposal(&f, "Before.", Vec::new()),
        event(),
        NOW,
    )
    .expect("clean");
    assert!(!clean.tainted);
    let lease = claim(&f.database, f.run, "worker", NOW, 30_000, event())
        .expect("claim")
        .expect("free");
    taint(&f.database, lease.fence(), "a tool result", event(), NOW).expect("taint");
    let tainted = propose_memory(
        &f.database,
        proposal(&f, "After.", Vec::new()),
        event(),
        NOW,
    )
    .expect("tainted");
    assert!(tainted.tainted);
}

#[test]
fn a_correction_supersedes_and_never_overwrites() {
    let f = fixture("correct");
    let proposed = propose_memory(
        &f.database,
        proposal(&f, "Revenue grew 12% in Q3.", cites("s-q3-v1", 1)),
        event(),
        NOW,
    )
    .expect("proposed");
    keep_memory(
        &f.database,
        f.workspace,
        &proposed.id,
        "ctl",
        None,
        event(),
        at(1),
    )
    .expect("kept");
    let corrected = correct_memory(
        &f.database,
        f.workspace,
        &proposed.id,
        MemoryItemId::new(&mut SystemIds),
        "Revenue grew 12% in Q3 2026.",
        "ctl",
        None,
        event(),
        at(2),
    )
    .expect("corrected");
    assert_eq!(corrected.status, MemoryStatus::Kept);
    assert_eq!(corrected.version, 2);
    assert_eq!(corrected.memory_id, proposed.memory_id);
    assert_eq!(corrected.supersedes.as_deref(), Some(proposed.id.as_str()));
    assert_eq!(corrected.sources, proposed.sources, "the same sources");
    let reader = || f.database.reader().expect("reader");
    let old = memory_item(&reader(), &proposed.id, at(3))
        .expect("read")
        .expect("kept on record");
    assert_eq!(old.status, MemoryStatus::Superseded);
    assert_eq!(
        old.statement, "Revenue grew 12% in Q3.",
        "never overwritten"
    );
    // Only the latest version can be corrected or kept again.
    assert!(
        correct_memory(
            &f.database,
            f.workspace,
            &proposed.id,
            MemoryItemId::new(&mut SystemIds),
            "Again.",
            "ctl",
            None,
            event(),
            at(4),
        )
        .is_err()
    );
    assert!(
        keep_memory(
            &f.database,
            f.workspace,
            &proposed.id,
            "ctl",
            None,
            event(),
            at(4)
        )
        .is_err()
    );
    assert_eq!(
        kinds(&f),
        ["memory.proposed", "memory.kept", "memory.corrected"]
    );
}

#[test]
fn a_kept_item_expires() {
    let f = fixture("expiry");
    let proposed = propose_memory(
        &f.database,
        proposal(&f, "Q3 targets hold.", Vec::new()),
        event(),
        NOW,
    )
    .expect("proposed");
    assert!(
        keep_memory(
            &f.database,
            f.workspace,
            &proposed.id,
            "ctl",
            Some(at(-1)),
            event(),
            NOW
        )
        .is_err(),
        "an expiry in the past"
    );
    keep_memory(
        &f.database,
        f.workspace,
        &proposed.id,
        "ctl",
        Some(at(7 * DAY)),
        event(),
        NOW,
    )
    .expect("kept for a week");
    let reader = || f.database.reader().expect("reader");
    let status = |when: Timestamp| {
        memory_item(&reader(), &proposed.id, when)
            .expect("read")
            .expect("item")
            .status
    };
    assert_eq!(status(at(7 * DAY - 1)), MemoryStatus::Kept);
    assert_eq!(status(at(7 * DAY)), MemoryStatus::Expired);
}

#[test]
fn a_newer_version_of_a_cited_document_sends_the_item_back_for_review() {
    let f = fixture("review");
    add_source(
        &f.database,
        f.workspace,
        "s-notes-v1",
        "file:notes.md",
        1,
        "INTERNAL",
        NOW,
    );
    let q3 = propose_memory(
        &f.database,
        proposal(&f, "Revenue grew 12% in Q3.", cites("s-q3-v1", 1)),
        event(),
        NOW,
    )
    .expect("q3");
    let notes = propose_memory(
        &f.database,
        proposal(&f, "The board meets monthly.", cites("s-notes-v1", 0)),
        event(),
        NOW,
    )
    .expect("notes");
    for item in [&q3, &notes] {
        keep_memory(
            &f.database,
            f.workspace,
            &item.id,
            "ctl",
            None,
            event(),
            at(1),
        )
        .expect("kept");
    }
    // The person adds a changed q3.md: the item citing it needs a look; the other does not.
    add_source(
        &f.database,
        f.workspace,
        "s-q3-v2",
        "file:q3.md",
        2,
        "INTERNAL",
        at(2),
    );
    let reader = || f.database.reader().expect("reader");
    let status = |id: &str| {
        memory_item(&reader(), id, at(3))
            .expect("read")
            .expect("item")
            .status
    };
    assert_eq!(status(&q3.id), MemoryStatus::Review);
    assert_eq!(status(&notes.id), MemoryStatus::Kept);
    // Kept again after a look: it holds until the document changes again.
    keep_memory(
        &f.database,
        f.workspace,
        &q3.id,
        "ctl",
        None,
        event(),
        at(4),
    )
    .expect("again");
    assert_eq!(status(&q3.id), MemoryStatus::Kept);
}

/// Found trying the window (M5 T5.8): a proposal may be corrected without being kept first.
/// The person's statement is kept, and the proposal is superseded with the person's decision
/// on record.
#[test]
fn a_proposal_may_be_corrected_without_being_kept_first() {
    let f = fixture("correct-proposed");
    let proposed = propose_memory(
        &f.database,
        proposal(&f, "Costs rose 4% in Q3.", cites("s-q3-v1", 1)),
        event(),
        NOW,
    )
    .expect("proposed");
    let corrected = correct_memory(
        &f.database,
        f.workspace,
        &proposed.id,
        MemoryItemId::new(&mut SystemIds),
        "Costs rose 4% in Q3, mainly from energy prices.",
        "desktop (native confirmation)",
        None,
        event(),
        at(1),
    )
    .expect("corrected");
    assert_eq!(corrected.status, MemoryStatus::Kept);
    assert_eq!(corrected.version, 2);
    let reader = f.database.reader().expect("reader");
    let old = memory_item(&reader, &proposed.id, at(2))
        .expect("read")
        .expect("on record");
    assert_eq!(old.status, MemoryStatus::Superseded);
    assert_eq!(
        old.decided_by.as_deref(),
        Some("desktop (native confirmation)")
    );
    assert_eq!(old.decided_at, Some(at(1)));
}
