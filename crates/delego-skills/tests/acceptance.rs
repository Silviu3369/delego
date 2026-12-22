//! What a run's check by code reads of the ledger, on a real database (M9 T9.12).

use delego_domain::{Clock, Timestamp};
use delego_skills::acceptance::documents_left_unsaid;
use delego_storage::Database;
use delego_storage::rusqlite::params_from_iter;
use std::path::Path;

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(1_797_900_000_000)
    }
}

const RUN: &str = "01a29df0-0000-7000-8000-0000000000a1";
const OTHER_RUN: &str = "01a29df0-0000-7000-8000-0000000000a2";

/// The id of version `version` of the notes, and of a document of another workspace.
fn notes(version: usize) -> String {
    format!("01a29df0-0000-7000-8000-00000000010{version}")
}
const ELSEWHERE: &str = "01a29df0-0000-7000-8000-000000000201";

/// A database with two runs of one workspace, three versions of its notes, and a document of
/// another workspace. The first run's item names `given`.
fn database(name: &str, given: &str) -> Database {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("acceptance-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let database = Database::open(&dir.join("delego.db"), &FixedClock).expect("open");
    let item = serde_json::json!({
        "data_class": "INTERNAL",
        "plan": {"item": {"n": 1, "text": given}},
    })
    .to_string();
    execute(
        &database,
        "INSERT INTO workspaces (id, name, created_at) VALUES ('w-1', 'one', 1), ('w-2', 'two', 1)",
        &[],
    );
    execute(
        &database,
        "INSERT INTO tasks (id, workspace_id, owner, goal, acceptance_json, created_at)
         VALUES ('t-1', 'w-1', 'silviu', 'Map the document of the item.', '[]', 1)",
        &[],
    );
    for run in [RUN, OTHER_RUN] {
        execute(
            &database,
            "INSERT INTO runs (id, task_id, status, phase, pinned_config_json, taint, created_at)
             VALUES (?1, 't-1', 'SUCCEEDED', 'FINALISING', ?2, 0, 1)",
            &[run, &item],
        );
    }
    for version in 1..=3 {
        execute(
            &database,
            "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size,
                                  taint, fetched_at)
             VALUES (?1, 'w-1', 'file:notes.md', CAST(?2 AS INTEGER), zeroblob(32),
                     'text/markdown', 1, 1, 1)",
            &[&notes(version), &version.to_string()],
        );
    }
    execute(
        &database,
        "INSERT INTO sources (id, workspace_id, origin, version, sha256, media_type, size, taint,
                              fetched_at)
         VALUES (?1, 'w-2', 'file:notes.md', 9, zeroblob(32), 'text/markdown', 1, 1, 1)",
        &[ELSEWHERE],
    );
    database
}

fn execute(database: &Database, sql: &'static str, values: &[&str]) {
    let values: Vec<String> = values.iter().map(|value| (*value).to_string()).collect();
    database
        .writer()
        .write(move |tx| {
            tx.execute(sql, params_from_iter(values.iter()))?;
            Ok(())
        })
        .expect("recorded");
}

/// `run` says that version `version` of the notes states no relation.
fn says_none_in(database: &Database, run: &str, version: usize) {
    execute(
        database,
        "INSERT INTO no_relations_found (workspace_id, source_id, run_id, data_class,
                                         schema_digest, proposal_key, created_at)
         VALUES ('w-1', ?1, ?2, 'INTERNAL', 'a-schema', 'op-1', 1)",
        &[&notes(version), run],
    );
}

fn unsaid(database: &Database, run: &str) -> Vec<String> {
    documents_left_unsaid(&database.reader().expect("reader"), run).expect("read")
}

/// Independent review of T9.12, second round: what a run said of the version it was given, or of
/// a newer one, speaks of its document; what it said of an older one, or another run said, never
/// does.
#[test]
fn a_document_is_spoken_of_at_the_version_given_or_a_newer_one() {
    let given = format!("Document `notes.md`, version 2, source_id `{}`.", notes(2));
    let left = [format!("`{}`, or of its newer version", notes(2))];
    for version in 1..=3 {
        let database = database(&format!("version-{version}"), &given);
        assert_eq!(unsaid(&database, RUN), left, "nothing said yet");
        says_none_in(&database, OTHER_RUN, version);
        assert_eq!(unsaid(&database, RUN), left, "another run's");
        says_none_in(&database, RUN, version);
        let expected: &[String] = if version < 2 { &left } else { &[] };
        assert_eq!(unsaid(&database, RUN), expected, "version {version}");
    }
}

/// Independent review of T9.12, third round: a newer version above the run's class is one it may
/// not read, and the check says so instead of asking for a word of it.
#[test]
fn a_newer_version_above_the_runs_class_is_told_as_one_it_may_not_read() {
    let database = database("above", &format!("source_id `{}`", notes(2)));
    let class = "UPDATE sources SET data_class = ?2 WHERE id = ?1";
    execute(&database, class, &[&notes(1), "CONFIDENTIAL"]);
    let left = format!("`{}`, or of its newer version", notes(2));
    assert_eq!(unsaid(&database, RUN), [left], "an older one says nothing");
    execute(&database, class, &[&notes(3), "CONFIDENTIAL"]);
    let why = "it has a newer version since, of a class this task may not read";
    assert_eq!(unsaid(&database, RUN), [format!("`{}`: {why}", notes(2))]);
}

/// The check says why a document could not be read, and nothing of one of another workspace.
#[test]
fn a_document_left_unsaid_says_whether_it_was_removed_and_never_tells_of_another_workspace() {
    let given = format!("source_id `{}`, not `{ELSEWHERE}`", notes(3));
    let database = database("removed", &given);
    assert_eq!(unsaid(&database, RUN), [format!("`{}`", notes(3))]);
    for sql in [
        "INSERT INTO accounts (id, workspace_id, name, connector, destination, credential_ref,
                               created_at)
         VALUES ('docs', 'w-1', 'docs', 'example', 'halvren/documents', 'delego/account/docs', 0)",
        "INSERT INTO sync_sources (id, workspace_id, name, account_id, branch, folder, data_class,
                                   added_by, added_at)
         VALUES ('docs', 'w-1', 'docs', 'docs', 'main', '', 'INTERNAL', 'silviu', 0)",
        "INSERT INTO document_removals (id, workspace_id, origin, sync_source_id, reason,
                                        removed_at)
         VALUES ('r-1', 'w-1', 'file:notes.md', 'docs', 'GONE', 1)",
    ] {
        execute(&database, sql, &[]);
    }
    let gone = format!("`{}`: it was removed from its source since", notes(3));
    assert_eq!(unsaid(&database, RUN), [gone]);
    execute(
        &database,
        "UPDATE document_removals SET returned_at = 2 WHERE id = 'r-1'",
        &[],
    );
    assert_eq!(
        unsaid(&database, RUN),
        [format!("`{}`", notes(3))],
        "it is back"
    );
}
