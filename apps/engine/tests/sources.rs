//! Sources that sync, through `ctl` (M9 T9.7, gates Q27 and Q28; ADR-036): a folder of an
//! account's repository on the fake server, added with `source add`, synced at once, again on
//! `source sync`, and removed with `source remove`. Each change of the folder is a new version, a
//! new document or a removal; the same state again makes nothing new; a refused token, a rate
//! limit, a removed account and a removed source stop what they must, with nothing sent.
//!
//! No service is named here (ADR-027 amendment). The account's token is a fake value under a
//! name unique to this test process, deleted at the end. A development build with failpoints:
//! `wait` holds a sync while a test acts.
#![cfg(windows)]

mod common;
#[path = "common/read_by.rs"]
mod read_by;

use common::{
    Core, TestToken, add_and_enable_routine, appears_anywhere, ctl, firings_of, fresh_dir, instant,
    let_the_scheduler_look, set_clock, shell_update, wait_for_firings,
};
use delego_package::{Version, test_key};
use delego_storage::rusqlite::{Connection, OpenFlags};
use delego_tools::connectors::{FakeChange, FakeRepository, RepositoryFault};
use read_by::{reader_beside_core, w7};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

const REPOSITORY: &str = "owner/repository";
const REGULAR: &str = "100644";
/// Where a sync stops while a test holds it: after a file's content is stored, before it is kept.
const STORED: &str = "sync.file_stored";
/// Where a sync is held after a file is kept: its next step is a request.
const KEPT: &str = "sync.file_kept";

/// Runs `start` on its own thread's runtime and keeps what it made serving for the rest of the
/// test process.
fn serving<T: Send + Sync + 'static, F: std::future::Future<Output = T> + Send + 'static>(
    start: impl FnOnce() -> F + Send + 'static,
) -> Arc<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let made = Arc::new(runtime.block_on(start()));
        sender.send(made).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("started")
}

fn write(path: &str, bytes: &[u8]) -> FakeChange {
    FakeChange::Write {
        path: path.to_string(),
        mode: REGULAR.to_string(),
        bytes: bytes.to_vec(),
    }
}

/// A company's folder: three text files, one of another type, one that is not UTF-8, and a file
/// outside the folder.
fn company() -> Vec<FakeChange> {
    vec![
        write(
            "docs/policy.md",
            b"# Policy\n\nEvery invoice is approved by finance.\n",
        ),
        write("docs/suppliers.csv", b"supplier,country\nAcme,BE\n"),
        write("docs/notes/meeting.txt", b"Met the supplier on Monday.\n"),
        write("docs/logo.png", b"\x89PNG\r\n\x1a\n"),
        write("docs/latin.txt", b"caf\xe9 au lait\n"),
        write("outside/private.md", b"Not in the source's folder.\n"),
        write("handbook/welcome.md", b"Welcome to the company.\n"),
    ]
}

/// Core calling the fake repository, an account with its fake token stored.
struct Synced {
    dir: PathBuf,
    _core: Core,
    repository: Arc<FakeRepository>,
    account: String,
    token_value: String,
    /// The fake token, deleted at the end even if the test fails.
    _token: TestToken,
    /// The failpoints' folder and the point syncs are held at, when the test holds them.
    held: Option<(PathBuf, &'static str)>,
}

impl Synced {
    fn start(name: &str) -> Synced {
        Synced::start_with(name, None)
    }

    /// `hold`: every sync waits at that failpoint (`STORED` or `KEPT`) while its `.wait` is there.
    fn start_with(name: &str, hold: Option<&'static str>) -> Synced {
        let dir = fresh_dir("engine-sources", name);
        let token_value = format!("sources-test-token-{}-{name}", std::process::id());
        let repository = {
            let token = token_value.clone();
            serving(move || async move {
                FakeRepository::start(REPOSITORY, &token)
                    .await
                    .expect("fake repository")
            })
        };
        let state = dir.join("failpoints");
        std::fs::create_dir_all(&state).expect("failpoints folder");
        let spec = format!("{}=wait", hold.unwrap_or(STORED));
        let state_text = state.to_string_lossy().into_owned();
        let base_url = repository.base_url();
        let mut env = vec![("DELEGO_DEV_REPOSITORY_API", base_url.as_str())];
        if hold.is_some() {
            env.push(("DELEGO_FAILPOINTS", spec.as_str()));
            env.push(("DELEGO_FAILPOINTS_STATE", state_text.as_str()));
        }
        let core = Core::start_with_env(&dir, &env);
        let connector = ok(&dir, &["account", "list"])["connectors"][0]["connector"]
            .as_str()
            .expect("connector")
            .to_string();
        let account_name = format!("sources-{name}-{}", std::process::id());
        let added = ok(
            &dir,
            &[
                "account",
                "add",
                &account_name,
                "--connector",
                &connector,
                "--destination",
                REPOSITORY,
            ],
        );
        let account = text(&added["account"]["account_id"]);
        let credential = text(&added["account"]["credential_ref"]);
        let token = TestToken::store(&credential, &token_value);
        Synced {
            dir,
            _core: core,
            repository,
            account,
            token_value,
            _token: token,
            held: hold.map(|point| (state, point)),
        }
    }

    /// `source add <name> --account <account> --folder <folder> --class INTERNAL`: its answer.
    fn add(&self, name: &str, folder: &str) -> Value {
        ok(
            &self.dir,
            &[
                "source",
                "add",
                name,
                "--account",
                &self.account,
                "--folder",
                folder,
                "--class",
                "INTERNAL",
            ],
        )
    }

    /// Adds a source and waits for its first sync: its id and that sync.
    fn added_and_synced(&self, name: &str, folder: &str) -> (String, Value) {
        let added = self.add(name, folder);
        let source = text(&added["source"]["sync_source_id"]);
        let shown = wait_for_sync(&self.dir, &source, 1);
        (source, shown)
    }

    /// `source sync <source>` and its end.
    fn sync(&self, source: &str) -> Value {
        let started = ok(&self.dir, &["source", "sync", source]);
        let number = started["sync"]["number"].as_u64().expect("number");
        assert_eq!(started["sync"]["started_by"], "ON_DEMAND", "{started}");
        wait_for_sync(&self.dir, source, number)
    }

    fn requests(&self) -> usize {
        self.repository.requests().len()
    }

    fn blob_requests(&self) -> usize {
        self.repository
            .requests()
            .iter()
            .filter(|request| request.path.contains("/git/blobs/"))
            .count()
    }

    /// Holds every sync at its failpoint: after a file's content is stored, or after it is kept.
    /// A mark of an earlier pass is removed first, so that `wait_until_held` waits for this one.
    fn hold(&self) {
        let (state, point) = self.held.as_ref().expect("a Core started to hold syncs");
        let reached = state.join(format!("{point}.reached"));
        if reached.exists() {
            std::fs::remove_file(reached).expect("an earlier mark");
        }
        std::fs::write(state.join(format!("{point}.wait")), b"").expect("hold");
    }

    /// Waits until a sync is held.
    fn wait_until_held(&self) {
        let (state, point) = self.held.as_ref().expect("a Core started to hold syncs");
        let reached = state.join(format!("{point}.reached"));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !reached.exists() {
            assert!(Instant::now() < deadline, "no sync reached {point}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn release(&self) {
        let (state, point) = self.held.as_ref().expect("a Core started to hold syncs");
        std::fs::remove_file(state.join(format!("{point}.wait"))).expect("release");
    }

    /// Releases a held sync and gives it time to send what it would: a request takes
    /// milliseconds on this computer.
    fn release_and_let_it_go_on(&self) {
        self.release();
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{value}"))
        .to_string()
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

/// A command Core refuses: its message.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (code, lines, stderr) = ctl(dir, args);
    assert_ne!(code, Some(0), "{args:?} was not refused: {lines:?}");
    format!("{stderr} {lines:?}")
}

/// `source show` once sync `number` of `source` has ended.
fn wait_for_sync(dir: &Path, source: &str, number: u64) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let shown = ok(dir, &["source", "show", source]);
        let ended = shown["syncs"]
            .as_array()
            .expect("syncs")
            .iter()
            .any(|sync| sync["number"] == number && sync["status"] != "RUNNING");
        if ended {
            return shown;
        }
        assert!(
            Instant::now() < deadline,
            "sync {number} of {source} never ended: {shown}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The latest sync of a `source show` answer.
fn latest(shown: &Value) -> &Value {
    &shown["syncs"][0]
}

/// The latest sync's changes, as `path → change`.
fn changes(shown: &Value) -> BTreeMap<String, String> {
    shown["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|change| (text(&change["path"]), text(&change["change"])))
        .collect()
}

fn change_of<'a>(shown: &'a Value, path: &str) -> &'a Value {
    shown["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .find(|change| change["path"] == path)
        .unwrap_or_else(|| panic!("no change of {path}: {shown}"))
}

fn database(dir: &Path) -> Connection {
    Connection::open_with_flags(dir.join("delego.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("database")
}

fn count(dir: &Path, sql: &str) -> i64 {
    database(dir)
        .query_row(sql, [], |row| row.get(0))
        .expect(sql)
}

/// The rows a sync may make, by table.
fn rows(dir: &Path) -> [i64; 4] {
    [
        count(dir, "SELECT count(*) FROM sources"),
        count(dir, "SELECT count(*) FROM passages"),
        count(dir, "SELECT count(*) FROM document_removals"),
        count(dir, "SELECT count(*) FROM sync_changes"),
    ]
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(path, change)| (path.to_string(), change.to_string()))
        .collect()
}

#[test]
fn q27_a_source_added_through_ctl_syncs_its_folder_into_documents() {
    let synced = Synced::start("first");
    synced.repository.commit(&company());
    let added = synced.add("Company", "docs");
    // No branch named: `main` (Silviu, 21 Dec 2026).
    assert_eq!(added["source"]["branch"], "main", "{added}");
    assert_eq!(added["source"]["repository"], REPOSITORY, "{added}");
    assert_eq!(added["sync"]["started_by"], "ADDED", "{added}");
    let source = text(&added["source"]["sync_source_id"]);
    let shown = wait_for_sync(&synced.dir, &source, 1);

    let sync = latest(&shown);
    assert_eq!(sync["status"], "COMPLETE", "{shown}");
    assert_eq!(sync["found"], "CHANGED", "{shown}");
    assert_eq!(
        changes(&shown),
        map(&[
            ("notes/meeting.txt", "NEW"),
            ("policy.md", "NEW"),
            ("suppliers.csv", "NEW")
        ]),
        "{shown}"
    );
    // The image is of another type; the text that is not UTF-8 is read once and kept as nothing,
    // and the person is told (ADR-036, 5; M9 T9.10).
    assert_eq!(
        sync["skipped"],
        json!({"NOT_UTF8": 1, "OTHER_TYPE": 1}),
        "{shown}"
    );
    assert_eq!(
        sync["skipped_files"],
        json!([{"path": "latin.txt", "reason": "NOT_UTF8"}]),
        "{shown}"
    );
    assert_eq!(shown["documents"], 3, "{shown}");
    assert_eq!(shown["removed_documents"], 0, "{shown}");
    assert!(shown["source"]["repository_id"].is_string(), "{shown}");
    assert!(sync["commit_id"].is_string(), "{shown}");

    // Each document is the source's class and untrusted, and its passages are read back.
    let policy = text(&change_of(&shown, "policy.md")["source_id"]);
    let listed = ok(&synced.dir, &["document", "list"]);
    let document = listed["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .find(|document| document["source_id"] == policy.as_str())
        .unwrap_or_else(|| panic!("{policy} not listed: {listed}"))
        .clone();
    assert_eq!(document["data_class"], "INTERNAL", "{document}");
    // T9.9: its source named, never the inbox; as untrusted as what the inbox brings.
    assert_eq!(
        document["synced_from"],
        json!({"source": "Company", "path": "policy.md"}),
        "{document}"
    );
    assert_eq!(document["from_inbox"], false, "{document}");
    assert_eq!(
        count(&synced.dir, "SELECT count(*) FROM sources WHERE taint = 0"),
        0
    );
    let passage = ok(&synced.dir, &["passage", "show", &policy, "1"]);
    assert!(
        passage
            .to_string()
            .contains("Every invoice is approved by finance."),
        "{passage}"
    );

    // Nothing outside the folder was asked for or kept; each text file read once.
    assert_eq!(
        synced.blob_requests(),
        4,
        "{:?}",
        synced.repository.requests()
    );
    assert!(
        synced
            .repository
            .requests()
            .iter()
            .all(|request| !request.path.contains("outside")),
        "{:?}",
        synced.repository.requests()
    );
    assert_eq!(
        count(
            &synced.dir,
            "SELECT count(*) FROM sources WHERE origin LIKE '%private.md'"
        ),
        0
    );
}

#[test]
fn q27_a_change_synced_through_ctl_is_a_version_a_removal_and_a_new_document() {
    let synced = Synced::start("change");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    let blobs = synced.blob_requests();

    synced.repository.commit(&[
        write(
            "docs/policy.md",
            b"# Policy\n\nEvery invoice above 500 euro is approved by finance.\n",
        ),
        FakeChange::Delete("docs/suppliers.csv".to_string()),
        write("docs/contracts.md", b"Acme's contract ends in 2027.\n"),
        write("outside/other.md", b"Still outside.\n"),
    ]);
    let shown = synced.sync(&source);
    let sync = latest(&shown);
    assert_eq!(sync["status"], "COMPLETE", "{shown}");
    assert_eq!(sync["number"], 2, "{shown}");
    assert_eq!(sync["found"], "CHANGED", "{shown}");
    assert_eq!(
        changes(&shown),
        map(&[
            ("contracts.md", "NEW"),
            ("policy.md", "VERSION"),
            ("suppliers.csv", "REMOVED")
        ]),
        "{shown}"
    );
    assert_eq!(change_of(&shown, "policy.md")["version"], 2, "{shown}");
    assert_eq!(
        change_of(&shown, "suppliers.csv")["reason"],
        "GONE",
        "{shown}"
    );
    assert_eq!(shown["documents"], 3, "{shown}");
    assert_eq!(shown["removed_documents"], 1, "{shown}");
    // Only the two changed files were read: not the unchanged ones, nor the text refused before,
    // which the person is told of again.
    assert_eq!(synced.blob_requests() - blobs, 2);
    assert_eq!(
        sync["skipped_files"],
        json!([{"path": "latin.txt", "reason": "NOT_UTF8"}]),
        "{shown}"
    );

    // The new version's passages are its own; the old one's stay with it.
    let policy = text(&change_of(&shown, "policy.md")["source_id"]);
    let passage = ok(&synced.dir, &["passage", "show", &policy, "1"]);
    assert!(passage.to_string().contains("above 500 euro"), "{passage}");
}

#[test]
fn q27_a_sync_again_through_ctl_makes_nothing_new() {
    let synced = Synced::start("again");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    let before = rows(&synced.dir);
    let blobs = synced.blob_requests();

    // The branch is where it was: one request, answered "not modified".
    let requests = synced.requests();
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(latest(&shown)["found"], "NOT_MODIFIED", "{shown}");
    assert_eq!(synced.requests() - requests, 1);
    assert!(
        synced.repository.requests()[requests]
            .headers
            .keys()
            .any(|name| name.eq_ignore_ascii_case("if-none-match")),
        "{:?}",
        synced.repository.requests()[requests]
    );
    assert_eq!(rows(&synced.dir), before);

    // A commit outside the folder: the folder is the same.
    synced
        .repository
        .commit(&[write("outside/later.md", b"Later, outside.\n")]);
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["found"], "SAME_FOLDER", "{shown}");
    assert_eq!(rows(&synced.dir), before);

    // A file changed and changed back before the next sync: nothing changed.
    synced
        .repository
        .commit(&[write("docs/policy.md", b"Something else.\n")]);
    let restored = company().remove(0);
    synced.repository.commit(&[restored]);
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(rows(&synced.dir), before);
    assert_eq!(synced.blob_requests(), blobs, "nothing was read again");
    assert_eq!(shown["changes"], json!([]), "{shown}");
}

#[test]
fn q28_a_source_add_that_breaks_a_rule_is_refused_and_sends_nothing() {
    let synced = Synced::start("refused");
    synced.repository.commit(&company());
    let (_, _) = synced.added_and_synced("Company", "docs");
    let requests = synced.requests();
    let dir = &synced.dir;
    let account = synced.account.as_str();
    let add = |name: &str, folder: &str, class: &str, branch: &str| {
        refused(
            dir,
            &[
                "source",
                "add",
                name,
                "--account",
                account,
                "--folder",
                folder,
                "--class",
                class,
                "--branch",
                branch,
            ],
        )
    };
    let secret = add("Secrets", "secrets", "SECRET", "main");
    assert!(secret.contains("SECRET"), "{secret}");
    add("Up", "../docs", "INTERNAL", "main");
    // A folder is the repository's name, compared with its listing and never a path on this
    // computer (ADR-036, 5): written with `/` only.
    add("Backslash", "docs\\notes", "INTERNAL", "main");
    add("Root", "/docs", "INTERNAL", "main");
    add("Branch", "elsewhere", "INTERNAL", "a..b");
    add("", "elsewhere", "INTERNAL", "main");
    // A folder inside another source's folder of the same repository: named.
    let overlap = add("Notes", "docs/notes", "INTERNAL", "main");
    assert!(overlap.contains("Company"), "{overlap}");
    let unknown = refused(
        dir,
        &[
            "source",
            "add",
            "Other",
            "--account",
            "no-such-account",
            "--folder",
            "x",
            "--class",
            "INTERNAL",
        ],
    );
    assert!(!unknown.is_empty());
    assert_eq!(synced.requests(), requests, "a refused source sent nothing");
    assert_eq!(
        ok(dir, &["source", "list"])["sources"]
            .as_array()
            .expect("sources")
            .len(),
        1
    );
}

#[test]
fn q27_a_refused_token_stops_every_source_of_the_account_until_a_new_one() {
    let synced = Synced::start("token");
    synced.repository.commit(&company());
    let (company_source, _) = synced.added_and_synced("Company", "docs");
    let (handbook, _) = synced.added_and_synced("Handbook", "handbook");

    synced.repository.inject(RepositoryFault::Answer {
        status: 401,
        headers: Vec::new(),
        body: json!({"message": "Bad credentials"}),
    });
    let shown = synced.sync(&company_source);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "ACCOUNT", "{shown}");
    let other = ok(&synced.dir, &["source", "show", &handbook]);
    assert_eq!(other["source"]["waits_for_account"], true, "{other}");

    // Nothing is sent for any source of the account until the person enters a new token.
    let requests = synced.requests();
    let refusal = refused(&synced.dir, &["source", "sync", &handbook]);
    assert!(refusal.contains("token"), "{refusal}");
    refused(&synced.dir, &["source", "sync", &company_source]);
    assert_eq!(synced.requests(), requests);

    ok(&synced.dir, &["account", "resume", &synced.account]);
    let other = ok(&synced.dir, &["source", "show", &handbook]);
    assert_eq!(other["source"]["waits_for_account"], false, "{other}");
    let shown = synced.sync(&handbook);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    // After an incomplete sync, no shortcut: the folder is listed again, and nothing is new.
    let shown = synced.sync(&company_source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(latest(&shown)["found"], "CHANGED", "{shown}");
    assert_eq!(shown["changes"], json!([]), "{shown}");
}

#[test]
fn q28_a_rate_limit_is_waited_for_and_never_tried_again_by_itself() {
    let synced = Synced::start("limit");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs()
        + 3_600;
    synced.repository.inject(RepositoryFault::Answer {
        status: 403,
        headers: vec![
            ("x-ratelimit-remaining".to_string(), "0".to_string()),
            ("x-ratelimit-reset".to_string(), reset.to_string()),
        ],
        body: json!({"message": "API rate limit exceeded"}),
    });
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "RATE_LIMITED", "{shown}");
    let until = shown["source"]["not_before_ms"]
        .as_i64()
        .expect("not_before_ms");
    assert_eq!(
        until,
        i64::try_from(reset).expect("reset") * 1_000,
        "{shown}"
    );

    let requests = synced.requests();
    let refusal = refused(&synced.dir, &["source", "sync", &source]);
    assert!(refusal.contains("wait"), "{refusal}");
    std::thread::sleep(Duration::from_secs(2));
    let shown = ok(&synced.dir, &["source", "show", &source]);
    assert_eq!(
        shown["syncs"].as_array().expect("syncs").len(),
        2,
        "{shown}"
    );
    assert_eq!(synced.requests(), requests, "nothing tried again by itself");
}

/// `document list`'s documents, each under its source and path (`-` for one added by hand).
/// A PDF, Word or Excel file of a source is a document once the reader has read it (M10 T10.7;
/// ADR-037): one it refuses is left out with the reason, and one that could not be read this
/// time ends the sync, which changes nothing of it.
#[test]
fn q29_a_sync_reads_pdf_word_and_excel_files_and_says_what_it_could_not() {
    reader_beside_core();
    let file = |folder: &str, name: &str| std::fs::read(w7(folder, name)).expect(name);
    let synced = Synced::start("read-files");
    let contract = "docs/contract.pdf";
    synced.repository.commit(&[
        write(contract, &file("files", "contract-nordvik-hosting.pdf")),
        write(
            "docs/dispatch.docx",
            &file("files", "process-dispatch.docx"),
        ),
        write(
            "docs/servers.xlsx",
            &file("files", "inventory-servers.xlsx"),
        ),
        write("docs/locked.pdf", &file("refused", "contract-password.pdf")),
    ]);
    // Until Delego can take its turn to read, no file is, and none is refused for it.
    let no_turn = synced.dir.join("reading.lock");
    std::fs::create_dir(&no_turn).expect("in the lock's place");
    let (source, shown) = synced.added_and_synced("Company", "docs");
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert!(
        latest(&shown)["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("`contract.pdf` was not read: ")),
        "{shown}"
    );
    assert_eq!(rows(&synced.dir), [0; 4]);
    std::fs::remove_dir(&no_turn).expect("gone");

    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(
        changes(&shown),
        map(&[
            ("contract.pdf", "NEW"),
            ("dispatch.docx", "NEW"),
            ("servers.xlsx", "NEW"),
        ])
    );
    let locked = json!([{"path": "locked.pdf", "reason": "NOT_READ",
                         "refusal": "it needs a password"}]);
    assert_eq!(latest(&shown)["skipped_files"], locked);
    let listed = documents_by_place(&synced.dir);
    let document = &listed["Company: contract.pdf"];
    assert_eq!(
        document["read_from"],
        json!({"format": "PDF", "unread": "1 picture"})
    );
    let first = text(&document["source_id"]);

    // The same again: nothing is fetched or read, and what was left out is still said.
    let asked = synced.blob_requests();
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["found"], "NOT_MODIFIED", "{shown}");
    assert_eq!(synced.blob_requests(), asked);

    // The contract needs a password now: its document is removed, and its versions stay.
    let refused = file("refused", "contract-password.pdf");
    synced.repository.commit(&[write(contract, &refused)]);
    let shown = synced.sync(&source);
    assert_eq!(changes(&shown), map(&[("contract.pdf", "REMOVED")]));
    let change = change_of(&shown, "contract.pdf");
    assert_eq!(change["reason"], "NOT_READ");
    assert_eq!(change["refusal"], "it needs a password");
    let listed = documents_by_place(&synced.dir);
    let removed = &listed["Company: contract.pdf"]["removed"];
    assert_eq!(removed["reason"], "NOT_READ");
    assert_eq!(removed["refusal"], "it needs a password");
    let passage = ok(&synced.dir, &["passage", "show", &first, "0"]);
    assert_eq!(passage["place"], "page 1");
    assert!(
        refused_of(&synced.dir, &first),
        "a removed one is not read again"
    );

    // Back as it was, in a sync that then cannot read another file; and as it is refused, again.
    let stop = |name: &str| {
        std::fs::remove_file(&no_turn).expect("the lock");
        std::fs::create_dir(&no_turn).expect(name);
    };
    synced.repository.commit(&[
        write(contract, &file("files", "contract-nordvik-hosting.pdf")),
        write("docs/late.docx", &file("files", "process-payroll-run.docx")),
    ]);
    stop("in the lock's place");
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(changes(&shown), map(&[("contract.pdf", "BACK")]));
    std::fs::remove_dir(&no_turn).expect("gone");
    synced.repository.commit(&[write(contract, &refused)]);
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(
        changes(&shown),
        map(&[("contract.pdf", "REMOVED"), ("late.docx", "NEW")])
    );
    assert_eq!(
        change_of(&shown, "contract.pdf")["refusal"],
        "it needs a password"
    );

    // A file refused with other bytes than before is not read again either, when another changed.
    synced.repository.commit(&[write(
        "docs/locked.pdf",
        &file("refused", "contract-scan.pdf"),
    )]);
    let shown = synced.sync(&source);
    let why = |shown: &Value| {
        let left_out = latest(shown)["skipped_files"].clone();
        left_out.as_array().expect("files")[1]["refusal"].clone()
    };
    let scan = why(&shown);
    assert_ne!(scan, "it needs a password", "{shown}");
    let asked = synced.blob_requests();
    synced
        .repository
        .commit(&[write("docs/notes.md", b"A note.\n")]);
    let shown = synced.sync(&source);
    assert_eq!(changes(&shown), map(&[("notes.md", "NEW")]));
    assert_eq!(why(&shown), scan);
    assert_eq!(synced.blob_requests(), asked + 1, "only the note");

    // Readable again, it is the next version.
    let other = file("files", "contract-merrow-systems.pdf");
    synced.repository.commit(&[write(contract, &other)]);
    let shown = synced.sync(&source);
    assert_eq!(change_of(&shown, "contract.pdf")["version"], 2, "{shown}");
}

/// Whether `document read-again` is refused for this document.
fn refused_of(dir: &Path, source_id: &str) -> bool {
    !refused(dir, &["document", "read-again", source_id]).is_empty()
}

fn documents_by_place(dir: &Path) -> BTreeMap<String, Value> {
    ok(dir, &["document", "list"])["documents"]
        .as_array()
        .expect("documents")
        .iter()
        .map(|document| {
            let place = match document.get("synced_from") {
                Some(from) => format!("{}: {}", text(&from["source"]), text(&from["path"])),
                None => format!("-: {}", text(&document["name"])),
            };
            (place, document.clone())
        })
        .collect()
}

/// M9 T9.9: a synced document names its source and its path there wherever Core names it, so two
/// files of one name are told apart, and is never said to come from the inbox; one removed from
/// its source is still listed, as removed, with why and when, until its file is back.
#[test]
fn q27_a_synced_document_names_its_source_and_a_removed_one_says_so() {
    let synced = Synced::start("named");
    synced.repository.commit(&company());
    synced
        .repository
        .commit(&[write("docs/notes/policy.md", b"An older policy.\n")]);
    let by_hand = synced.dir.join("policy.md");
    std::fs::write(&by_hand, "The person's own policy.\n").expect("file");
    ok(
        &synced.dir,
        &["document", "add", by_hand.to_str().expect("path")],
    );
    let (source, _) = synced.added_and_synced("Company", "docs");

    let listed = documents_by_place(&synced.dir);
    assert_eq!(
        listed.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "-: policy.md",
            "Company: notes/meeting.txt",
            "Company: notes/policy.md",
            "Company: policy.md",
            "Company: suppliers.csv",
        ]
    );
    for document in listed.values() {
        assert_eq!(document["from_inbox"], false, "{document}");
        assert!(document.get("removed").is_none(), "{document}");
    }
    let older = text(&listed["Company: notes/policy.md"]["source_id"]);
    let from = json!({"source": "Company", "path": "notes/policy.md"});
    let passage = ok(&synced.dir, &["passage", "show", &older, "0"]);
    assert_eq!(passage["synced_from"], from, "{passage}");
    let related = ok(&synced.dir, &["relations", "show", "document", &older]);
    assert_eq!(related["start"]["synced_from"], from, "{related}");
    assert_eq!(related["start"]["from_inbox"], false, "{related}");
    let own = text(&listed["-: policy.md"]["source_id"]);
    let passage = ok(&synced.dir, &["passage", "show", &own, "0"]);
    assert!(passage.get("synced_from").is_none(), "{passage}");

    // Removed: still listed, with why and when; the others are not.
    let suppliers = b"supplier,country\nAcme,BE\n";
    synced
        .repository
        .commit(&[FakeChange::Delete("docs/suppliers.csv".to_string())]);
    synced.sync(&source);
    let listed = documents_by_place(&synced.dir);
    assert_eq!(listed.len(), 5, "{listed:?}");
    for (place, document) in &listed {
        if place == "Company: suppliers.csv" {
            assert_eq!(document["removed"]["reason"], "GONE", "{document}");
            assert!(document["removed"]["at_ms"].is_i64(), "{document}");
        } else {
            assert!(document.get("removed").is_none(), "{document}");
        }
    }
    // Back: a document again.
    synced
        .repository
        .commit(&[write("docs/suppliers.csv", suppliers)]);
    synced.sync(&source);
    let listed = documents_by_place(&synced.dir);
    assert!(
        listed["Company: suppliers.csv"].get("removed").is_none(),
        "{listed:?}"
    );

    // Its source removed from Delego: each still names it, as removed; the person's own is not.
    ok(&synced.dir, &["source", "remove", &source]);
    let listed = documents_by_place(&synced.dir);
    assert_eq!(listed.len(), 5, "{listed:?}");
    for (place, document) in &listed {
        if place.starts_with("Company: ") {
            assert_eq!(
                document["removed"]["reason"], "SOURCE_REMOVED",
                "{document}"
            );
        } else {
            assert!(document.get("removed").is_none(), "{document}");
        }
    }
}

#[test]
fn q27_removing_a_source_marks_its_documents_removed_and_keeps_their_versions() {
    let synced = Synced::start("remove");
    synced.repository.commit(&company());
    let (source, shown) = synced.added_and_synced("Company", "docs");
    let policy = text(&change_of(&shown, "policy.md")["source_id"]);

    let removed = ok(&synced.dir, &["source", "remove", &source]);
    assert_eq!(removed["documents"], 3, "{removed}");
    assert!(
        ok(&synced.dir, &["source", "list"])["sources"]
            .as_array()
            .expect("sources")
            .is_empty()
    );
    let shown = ok(&synced.dir, &["source", "show", &source]);
    assert!(shown["source"]["removed_at_ms"].is_i64(), "{shown}");
    assert_eq!(shown["documents"], 0, "{shown}");
    assert_eq!(shown["removed_documents"], 3, "{shown}");
    let requests = synced.requests();
    refused(&synced.dir, &["source", "sync", &source]);
    assert_eq!(synced.requests(), requests);
    // Nothing is deleted: the version is still read back.
    ok(&synced.dir, &["passage", "show", &policy, "1"]);
}

#[test]
fn q27_an_account_removed_stops_its_sources() {
    let synced = Synced::start("account");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    ok(&synced.dir, &["account", "remove", &synced.account]);
    let shown = ok(&synced.dir, &["source", "show", &source]);
    assert_eq!(shown["source"]["account_removed"], true, "{shown}");
    let requests = synced.requests();
    let refusal = refused(&synced.dir, &["source", "sync", &source]);
    assert!(refusal.contains("account"), "{refusal}");
    // Nor is a source added with it.
    let refusal = refused(
        &synced.dir,
        &[
            "source",
            "add",
            "Handbook",
            "--account",
            &synced.account,
            "--folder",
            "handbook",
            "--class",
            "INTERNAL",
        ],
    );
    assert!(refusal.contains("account"), "{refusal}");
    assert_eq!(synced.requests(), requests);
}

#[test]
fn q27_a_folder_gone_fails_the_first_sync_and_later_removes_its_files() {
    let synced = Synced::start("folder");
    synced.repository.commit(&company());
    let (_, shown) = synced.added_and_synced("Nowhere", "no-such-folder");
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "FOLDER_GONE", "{shown}");

    let (handbook, shown) = synced.added_and_synced("Handbook", "handbook");
    assert_eq!(changes(&shown), map(&[("welcome.md", "NEW")]), "{shown}");
    synced
        .repository
        .commit(&[FakeChange::Delete("handbook/welcome.md".to_string())]);
    let shown = synced.sync(&handbook);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(
        changes(&shown),
        map(&[("welcome.md", "REMOVED")]),
        "{shown}"
    );
    assert_eq!(change_of(&shown, "welcome.md")["reason"], "GONE", "{shown}");
}

#[test]
fn q27_a_sync_cut_off_is_incomplete_and_the_next_one_completes_it() {
    let synced = Synced::start("cut");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    synced.repository.commit(&[write(
        "docs/contracts.md",
        b"Acme's contract ends in 2027.\n",
    )]);
    synced.repository.inject(RepositoryFault::Drop);
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "FAILED", "{shown}");
    let before = rows(&synced.dir);
    // Nothing is tried again by itself.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(rows(&synced.dir), before);

    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(changes(&shown), map(&[("contracts.md", "NEW")]), "{shown}");
}

/// Independent review of T10.7's repairs: a sync may read for hours, and a repository may make its
/// files slow on purpose, so it keeps no update out. Core stops for the update as for any stop,
/// and the sync is closed as cut off at the next start.
#[test]
fn q16_a_sync_that_reads_keeps_no_update_out() {
    reader_beside_core();
    let mut synced = Synced::start("update-meanwhile");
    let contract = std::fs::read(w7("files", "contract-nordvik-hosting.pdf")).expect("a file");
    synced
        .repository
        .commit(&[write("docs/contract.pdf", &contract)]);
    // As a reading that must have nothing beside it holds it: the sync waits to read.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(synced.dir.join("reading.lock"))
        .expect("the lock's file");
    lock.lock().expect("locked");
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    let deadline = Instant::now() + Duration::from_secs(30);
    while synced.blob_requests() == 0 {
        assert!(Instant::now() < deadline, "the file was never fetched");
        std::thread::sleep(Duration::from_millis(20));
    }
    // It has the file and waits for its turn.
    std::thread::sleep(Duration::from_millis(500));

    let running = Version::parse(env!("CARGO_PKG_VERSION")).expect("the build's version");
    let newer = running.to_string();
    let (rest, patch) = newer.rsplit_once('.').expect("MAJOR.MINOR.PATCH");
    let newer = format!("{rest}.{}", patch.parse::<u64>().expect("patch") + 1);
    let package = synced.dir.join("newer.delego-package");
    delego_package::build_package_from(
        &package,
        &Version::parse(&newer).expect("version"),
        b"MZ, a stand-in for an installer: never run",
        &test_key::key_pair(),
    )
    .expect("the package is built");
    let outcome = shell_update(&synced.dir, &package, true);
    assert_eq!(outcome["ok"], true, "{outcome}");
    assert!(
        synced
            ._core
            .wait_exit(Duration::from_secs(5))
            .is_some_and(|code| code == 0),
        "Core stopped for the update"
    );
    lock.unlock().expect("free");

    // The same build starts again, as if the installer had not finished.
    let base_url = synced.repository.base_url();
    synced._core = Core::start_with_env(
        &synced.dir,
        &[("DELEGO_DEV_REPOSITORY_API", base_url.as_str())],
    );
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(changes(&shown), map(&[("contract.pdf", "NEW")]));
}

/// T9.7's independent review, finding 1: a first sync cut off after it kept a file has seen
/// the folder. When the folder is then gone, the next sync removes what was kept, as it does
/// after a complete sync (ADR-036, 11): no document is left looking current (5).
#[test]
fn q27_a_folder_gone_after_a_first_sync_cut_off_removes_what_it_kept() {
    let synced = Synced::start_with("cut-then-gone", Some(STORED));
    synced.repository.commit(&company());
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    synced.repository.inject(RepositoryFault::Drop);
    synced.release();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "FAILED", "{shown}");
    assert_eq!(shown["documents"], 1, "{shown}");

    synced.repository.commit(&[
        FakeChange::Delete("docs/policy.md".to_string()),
        FakeChange::Delete("docs/suppliers.csv".to_string()),
        FakeChange::Delete("docs/notes/meeting.txt".to_string()),
        FakeChange::Delete("docs/logo.png".to_string()),
        FakeChange::Delete("docs/latin.txt".to_string()),
    ]);
    let shown = synced.sync(&source);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(shown["documents"], 0, "{shown}");
    let removed: Vec<String> = changes(&shown).into_values().collect();
    assert_eq!(removed, ["REMOVED"], "{shown}");
}

#[test]
fn q27_one_sync_of_a_source_at_a_time_and_another_source_beside_it() {
    let synced = Synced::start_with("one-at-a-time", Some(STORED));
    synced.repository.commit(&company());
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    let shown = ok(&synced.dir, &["source", "show", &source]);
    assert_eq!(latest(&shown)["status"], "RUNNING", "{shown}");

    let requests = synced.requests();
    let refusal = refused(&synced.dir, &["source", "sync", &source]);
    assert!(refusal.contains("already running"), "{refusal}");
    assert_eq!(synced.requests(), requests);

    // Another source begins while the first one is held.
    let other = synced.add("Handbook", "handbook");
    assert_eq!(other["sync"]["status"], "RUNNING", "{other}");
    synced.release();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    assert_eq!(shown["documents"], 3, "{shown}");
    let handbook = text(&other["source"]["sync_source_id"]);
    let shown = wait_for_sync(&synced.dir, &handbook, 1);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
}

#[test]
fn q27_a_source_removed_while_it_syncs_keeps_nothing_current() {
    let synced = Synced::start_with("removed-while", Some(STORED));
    synced.repository.commit(&company());
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    ok(&synced.dir, &["source", "remove", &source]);
    synced.release();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "SOURCE_REMOVED", "{shown}");
    // Nothing the held sync read afterwards is a current document.
    std::thread::sleep(Duration::from_millis(500));
    let shown = ok(&synced.dir, &["source", "show", &source]);
    assert_eq!(shown["documents"], 0, "{shown}");
}

/// A sync held after it kept a file, so that its next step is a request: once its source or its
/// account is removed, it sends nothing more (ADR-036, 11 and 12; Core asks before each one).
#[test]
fn q28_a_sync_sends_nothing_more_once_its_source_or_account_is_removed() {
    let synced = Synced::start_with("removed-between", Some(KEPT));
    synced.repository.commit(&company());
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    ok(&synced.dir, &["source", "remove", &source]);
    let requests = synced.requests();
    synced.release_and_let_it_go_on();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "SOURCE_REMOVED", "{shown}");
    assert_eq!(
        synced.requests(),
        requests,
        "nothing sent once the source was removed"
    );

    // The folder added again; its account removed while it syncs.
    synced.hold();
    let added = synced.add("Company again", "docs");
    let again = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    ok(&synced.dir, &["account", "remove", &synced.account]);
    let requests = synced.requests();
    synced.release_and_let_it_go_on();
    let shown = wait_for_sync(&synced.dir, &again, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "ACCOUNT_REMOVED", "{shown}");
    assert_eq!(
        synced.requests(),
        requests,
        "nothing sent once the account was removed"
    );
}

/// A sync held between two requests while another source of its account is told a refused
/// token, then a rate limit: it sends nothing more, as the account's other sources (ADR-036, 11).
#[test]
fn q28_a_sync_sends_nothing_more_once_its_account_must_wait() {
    let synced = Synced::start_with("account-waits", Some(KEPT));
    synced.repository.commit(&company());
    let (handbook, _) = synced.added_and_synced("Handbook", "handbook");
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    synced.repository.inject(RepositoryFault::Answer {
        status: 401,
        headers: Vec::new(),
        body: json!({"message": "Bad credentials"}),
    });
    let shown = synced.sync(&handbook);
    assert_eq!(latest(&shown)["because"], "ACCOUNT", "{shown}");
    let requests = synced.requests();
    synced.release_and_let_it_go_on();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "ACCOUNT", "{shown}");
    assert_eq!(
        synced.requests(),
        requests,
        "nothing sent once the token was refused"
    );

    // A new token; the next sync is held again, and the service then asks to wait.
    ok(&synced.dir, &["account", "resume", &synced.account]);
    synced.hold();
    let started = ok(&synced.dir, &["source", "sync", &source]);
    let number = started["sync"]["number"].as_u64().expect("number");
    synced.wait_until_held();
    let reset = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_secs()
        + 3_600;
    synced.repository.inject(RepositoryFault::Answer {
        status: 403,
        headers: vec![
            ("x-ratelimit-remaining".to_string(), "0".to_string()),
            ("x-ratelimit-reset".to_string(), reset.to_string()),
        ],
        body: json!({"message": "API rate limit exceeded"}),
    });
    let shown = synced.sync(&handbook);
    assert_eq!(latest(&shown)["because"], "RATE_LIMITED", "{shown}");
    let requests = synced.requests();
    synced.release_and_let_it_go_on();
    let shown = wait_for_sync(&synced.dir, &source, number);
    assert_eq!(latest(&shown)["status"], "INCOMPLETE", "{shown}");
    assert_eq!(latest(&shown)["because"], "RATE_LIMITED", "{shown}");
    assert_eq!(
        synced.requests(),
        requests,
        "nothing sent while the service asks to wait"
    );
}

/// A file removed, then there again with the bytes its document holds, is that document again
/// (`BACK`), and its bytes are not read again (ADR-036, 7).
#[test]
fn q27_a_file_there_again_with_its_bytes_is_its_document_again() {
    let synced = Synced::start("back");
    synced.repository.commit(&company());
    let (source, shown) = synced.added_and_synced("Company", "docs");
    let policy = change_of(&shown, "policy.md")["source_id"].clone();
    synced
        .repository
        .commit(&[FakeChange::Delete("docs/policy.md".to_string())]);
    let shown = synced.sync(&source);
    assert_eq!(changes(&shown), map(&[("policy.md", "REMOVED")]), "{shown}");
    assert_eq!(shown["documents"], 2, "{shown}");
    let blobs = synced.blob_requests();
    synced.repository.commit(&[write(
        "docs/policy.md",
        b"# Policy\n\nEvery invoice is approved by finance.\n",
    )]);
    let shown = synced.sync(&source);
    assert_eq!(changes(&shown), map(&[("policy.md", "BACK")]), "{shown}");
    assert_eq!(
        change_of(&shown, "policy.md")["source_id"],
        policy,
        "{shown}"
    );
    assert_eq!(shown["documents"], 3, "{shown}");
    assert_eq!(
        synced.blob_requests(),
        blobs,
        "its bytes are known: not read again"
    );
}

#[test]
fn q28_the_token_is_never_kept_outside_credential_manager() {
    let synced = Synced::start("token-kept");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    synced.repository.inject(RepositoryFault::Answer {
        status: 401,
        headers: Vec::new(),
        body: json!({"message": "Bad credentials"}),
    });
    synced.sync(&source);
    let authorized = synced
        .repository
        .requests()
        .iter()
        .filter(|request| {
            request.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("authorization") && value.ends_with(&synced.token_value)
            })
        })
        .count();
    assert_eq!(
        authorized,
        synced.requests(),
        "every request carried the token"
    );
    assert_eq!(
        appears_anywhere(&synced.dir, &synced.token_value),
        Vec::<String>::new()
    );
}

// ---------------------------------------------------------------------------------------------
// A routine that syncs a source (M9 T9.7; ADR-036, 10), on the routines' test clock
// ---------------------------------------------------------------------------------------------

/// 08:00 in Brussels on Monday 11 January 2027: before the routine's 09:00.
const BEFORE_NINE: &str = "2027-01-11T07:00:00Z";
/// Just after 09:00 in Brussels that day.
const AFTER_NINE: &str = "2027-01-11T08:00:01Z";
/// Just after 09:00 in Brussels the next day.
const NEXT_DAY_AFTER_NINE: &str = "2027-01-12T08:00:01Z";
/// 09:30 in Brussels that first day: a firing at 09:00 is more than 10 minutes late.
const HALF_PAST_NINE: &str = "2027-01-11T08:30:00Z";

/// A routine that syncs `source` each day at 09:00 in Brussels.
/// W5's knowledge schema, added through `ctl` and enabled (M9 T9.8).
fn enable_w5_schema(dir: &Path) {
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/w5/schema.json");
    let added = ok(
        dir,
        &["knowledge", "schema", "add", schema.to_str().expect("path")],
    );
    let digest = text(&added["schema"]["digest"]);
    ok(dir, &["knowledge", "schema", "enable", &digest]);
}

/// The ids of the relations `knowledge review` shows needing a look, sorted.
fn to_look_at(review: &Value) -> Vec<String> {
    let mut ids: Vec<String> = review["to_look_at"]
        .as_array()
        .expect("to look at")
        .iter()
        .map(|relation| text(&relation["relation_version_id"]))
        .collect();
    ids.sort();
    ids
}

/// M9 T9.8 (Silviu, 21 Dec 2026: the maps of the last confirmed import; any document): a synced
/// table imported once waits, after a sync changes it, with the maps it was imported with, and
/// names its source, never the inbox; imported again with them, nothing waits. Once a sync
/// removes it, the relations it states need a look that names the removal, and a look covers
/// only the removals its preview showed.
#[test]
fn q27_a_synced_table_waits_with_its_saved_maps_and_its_removal_needs_a_look() {
    let synced = Synced::start("saved-maps");
    synced.repository.commit(&[write(
        "docs/servers.csv",
        b"server,supplier\nHFX-APP01,Nordvik Hosting\nHFX-APP02,Nordvik Hosting\n",
    )]);
    let (source, shown) = synced.added_and_synced("Company", "docs");
    let first = text(&change_of(&shown, "servers.csv")["source_id"]);
    enable_w5_schema(&synced.dir);
    let maps = json!({"maps": [{
        "from": {"column": "server", "kind": "SERVER"},
        "to": {"column": "supplier", "kind": "SUPPLIER"},
        "relation": "SUPPLIED_BY",
    }]});
    let map_file = synced.dir.join("maps.json");
    std::fs::write(&map_file, maps.to_string()).expect("map file");
    let map_path = map_file.to_str().expect("path");

    // The preview and the import name the source and the path, never the inbox.
    let preview = ok(&synced.dir, &["knowledge", "preview", &first, map_path]);
    assert_eq!(preview["plan"]["from_inbox"], false, "{preview}");
    assert_eq!(
        preview["plan"]["synced_from"],
        json!({"source": "Company", "path": "servers.csv"}),
        "{preview}"
    );
    let imported = ok(&synced.dir, &["knowledge", "import", &first, map_path]);
    assert_eq!(imported["plan"]["relations_new"], 2, "{imported}");
    assert_eq!(imported["plan"]["synced_from"]["source"], "Company");
    let review = ok(&synced.dir, &["knowledge", "review"]);
    assert_eq!(review["imports"], json!([]), "{review}");

    // A sync changes the table: its newest version waits with the maps it was imported with.
    synced.repository.commit(&[write(
        "docs/servers.csv",
        b"server,supplier\nHFX-APP01,Nordvik Hosting\nHFX-APP02,Nordvik Hosting\n\
          HFX-DB01,Nordvik Hosting\n",
    )]);
    let changed = synced.sync(&source);
    let second = text(&change_of(&changed, "servers.csv")["source_id"]);
    let review = ok(&synced.dir, &["knowledge", "review"]);
    assert_eq!(
        review["imports"],
        json!([{
            "source_id": second,
            "name": "servers.csv",
            "version": 2,
            "data_class": "INTERNAL",
            "from_inbox": false,
            "synced_from": {"source": "Company", "path": "servers.csv"},
            "imported_source_id": first,
            "imported_version": 1,
            "maps": maps["maps"],
        }]),
        "{review}"
    );
    assert_eq!(review["imports_more"], false, "{review}");
    // Imported again with them: nothing waits.
    let again = ok(&synced.dir, &["knowledge", "import", &second, map_path]);
    assert_eq!(again["plan"]["relations_new"], 1, "{again}");
    let review = ok(&synced.dir, &["knowledge", "review"]);
    assert_eq!(review["imports"], json!([]), "{review}");
    assert_eq!(to_look_at(&review), Vec::<String>::new(), "{review}");

    // A sync removes the table: each relation it states needs a look naming the removal.
    synced
        .repository
        .commit(&[FakeChange::Delete("docs/servers.csv".to_string())]);
    let removed = synced.sync(&source);
    assert_eq!(
        change_of(&removed, "servers.csv")["change"],
        "REMOVED",
        "{removed}"
    );
    let review = ok(&synced.dir, &["knowledge", "review"]);
    assert_eq!(
        review["imports"],
        json!([]),
        "a removed table waits for nothing"
    );
    let relations = to_look_at(&review);
    assert_eq!(relations.len(), 3, "{review}");
    let mut removal_ids = BTreeSet::new();
    for relation in review["to_look_at"].as_array().expect("to look at") {
        assert!(relation.get("newer_versions").is_none(), "{relation}");
        let removals = relation["removals"].as_array().expect("removals");
        assert_eq!(removals.len(), 1, "{relation}");
        assert_eq!(removals[0]["reason"], "GONE", "{relation}");
        assert_eq!(removals[0]["source_id"], second.as_str(), "{relation}");
        removal_ids.insert(text(&removals[0]["removal_id"]));
    }
    assert_eq!(removal_ids.len(), 1, "one removal of one file");
    let removal = removal_ids.into_iter().next().expect("removal");
    let mut look: Vec<&str> = vec!["knowledge", "decision", "look"];
    look.extend(relations.iter().map(String::as_str));
    let mut shown_look = look.clone();
    shown_look.extend(["--removed", removal.as_str()]);
    let preview = ok(&synced.dir, &shown_look);
    assert_eq!(
        preview["decision"]["removed"],
        json!([{
            "removal_id": removal,
            "reason": "GONE",
            "document": {
                "source_id": second,
                "name": "servers.csv",
                "version": 2,
                "data_class": "INTERNAL",
                "synced_from": {"source": "Company", "path": "servers.csv"},
            },
        }]),
        "{preview}"
    );
    // A look that names no removal, or another one, is refused.
    let mut unshown = look.clone();
    unshown.extend(["--newer", second.as_str()]);
    assert!(refused(&synced.dir, &unshown).contains("look again"));
    let mut wrong = look.clone();
    wrong.extend(["--removed", "removal-that-is-not"]);
    assert!(refused(&synced.dir, &wrong).contains("look again"));
    // Looked at with the removal shown: nothing needs a look.
    let mut looked: Vec<&str> = vec!["knowledge", "look"];
    looked.extend(relations.iter().map(String::as_str));
    looked.extend(["--removed", removal.as_str()]);
    ok(&synced.dir, &looked);
    let review = ok(&synced.dir, &["knowledge", "review"]);
    assert_eq!(to_look_at(&review), Vec::<String>::new(), "{review}");
}

/// A plan of one step whose fan-out, of at most `max` items, takes them from a sync (M9 T9.8).
fn plan_from_sync(dir: &Path, max: u32) -> String {
    let definition = json!({
        "name": "Map what the sync changed",
        "steps": [{
            "key": "read", "agent_id": "delego/investigator",
            "goal": "Read the document your item names.",
            "config": {"data_class": "INTERNAL",
                       "budgets": {"model_calls": 2, "tool_calls": 2, "total_tokens": 100000,
                                   "max_output_tokens": 2000, "model_attempts": 1},
                       "model_script": [{"text": "Read."}]},
            "fan_out": {"items": [], "max_items": max, "from_sync": true}
        }],
        "limits": {"model_calls": 20, "total_tokens": 900000, "rework_rounds": 0,
                   "deadline_ms": 3600000}
    });
    let path = dir.join("plan.json");
    std::fs::write(&path, definition.to_string()).expect("plan file");
    let added = ok(dir, &["plan", "add", path.to_str().expect("path")]);
    text(&added["plan"]["plan_id"])
}

/// M9 T9.8 (Silviu, 21 Dec 2026: the sync chosen): a plan whose fan-out takes its items from a
/// sync shows, then starts with, one item per document the named sync added or changed, by
/// path, not one it removed; without a sync, or with one of more documents than its limit, it is
/// refused with its reason and starts nothing.
#[test]
fn q27_a_plan_fans_out_over_what_a_sync_changed_through_ctl() {
    let synced = Synced::start("plan-from-sync");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    synced.repository.commit(&[
        write(
            "docs/policy.md",
            b"# Policy\n\nEvery invoice is approved twice.\n",
        ),
        FakeChange::Delete("docs/suppliers.csv".to_string()),
        write("docs/contracts.md", b"Acme's contract ends in 2027.\n"),
    ]);
    let changed = synced.sync(&source);
    let second = text(&latest(&changed)["sync_id"]);
    let plan = plan_from_sync(&synced.dir, 2);

    let item = |path: &str, version: u32| {
        format!(
            "Document `{path}`, version {version}, source_id `{}`, from the source Company.",
            text(&change_of(&changed, path)["source_id"])
        )
    };
    let shown = ok(
        &synced.dir,
        &["plan", "items", &plan, "1", "--sync", &second],
    );
    assert_eq!(shown["sync"]["number"], 2, "{shown}");
    assert_eq!(shown["sync"]["source"], "Company", "{shown}");
    assert_eq!(shown["sync"]["data_class"], "INTERNAL", "{shown}");
    assert_eq!(
        shown["steps"],
        json!([{"step": "read", "items": [item("contracts.md", 1), item("policy.md", 2)]}]),
        "{shown}"
    );

    assert!(refused(&synced.dir, &["plan", "run", &plan, "1"]).contains("name the sync"));
    // A third sync adds three documents: more than the step's limit of 2.
    synced.repository.commit(&[
        write("docs/one.md", b"One.\n"),
        write("docs/two.md", b"Two.\n"),
        write("docs/three.md", b"Three.\n"),
    ]);
    let third = text(&latest(&synced.sync(&source))["sync_id"]);
    assert!(
        refused(&synced.dir, &["plan", "run", &plan, "1", "--sync", &third])
            .contains("more than its limit of 2")
    );
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM plan_runs"), 0);

    let started = ok(&synced.dir, &["plan", "run", &plan, "1", "--sync", &second]);
    let run = text(&started["run"]["plan_run_id"]);
    let detail = ok(&synced.dir, &["plan", "detail", &run]);
    let items: Vec<Value> = detail["run"]["steps"][0]["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["text"].clone())
        .collect();
    assert_eq!(
        items,
        [json!(item("contracts.md", 1)), json!(item("policy.md", 2))],
        "{detail}"
    );
}

fn syncing_routine(source: &str) -> Value {
    json!({
        "name": "Company documents each morning",
        "trigger": {"every": "day", "at": "09:00"},
        "time_zone": "Europe/Brussels",
        "sync_source_id": source,
    })
}

/// Waits up to 30 s for version 1 of `routine` to have `status`.
fn wait_for_status(dir: &Path, routine: &str, status: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let shown = ok(dir, &["routine", "show", routine]);
        if shown["versions"][0]["status"] == status {
            return shown;
        }
        assert!(Instant::now() < deadline, "not {status}: {shown}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn q27_a_routine_syncs_its_source_at_each_firing_through_ctl() {
    let synced = Synced::start("routine");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    set_clock(&synced.dir, instant(BEFORE_NINE));
    let routine = add_and_enable_routine(&synced.dir, &syncing_routine(&source));
    let shown = ok(&synced.dir, &["routine", "show", &routine]);
    let version = &shown["versions"][0];
    assert_eq!(version["sync_source_id"], json!(source), "{shown}");
    assert_eq!(version["agent_id"], "", "{shown}");
    assert_eq!(version["goal"], "", "{shown}");
    assert_eq!(version["retries"], 0, "{shown}");
    // The folder changes; at 09:00 the routine syncs it, and creates no task.
    synced
        .repository
        .commit(&[write("docs/policy.md", b"# Policy\n\nVersion two.\n")]);
    set_clock(&synced.dir, instant(AFTER_NINE));
    let firings = wait_for_firings(&synced.dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    assert_eq!(firings[0]["task_id"], Value::Null, "{firings:?}");
    let sync_id = text(&firings[0]["sync_id"]);
    let shown = wait_for_sync(&synced.dir, &source, 2);
    let sync = latest(&shown);
    assert_eq!(sync["sync_id"], json!(sync_id), "{shown}");
    assert_eq!(sync["started_by"], "ROUTINE", "{shown}");
    assert_eq!(sync["status"], "COMPLETE", "{shown}");
    assert_eq!(changes(&shown), map(&[("policy.md", "VERSION")]), "{shown}");
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM tasks"), 0);
    // That instant is never decided again; the next day's syncs again and finds nothing new.
    let_the_scheduler_look();
    assert_eq!(firings_of(&synced.dir, &routine).len(), 1);
    set_clock(&synced.dir, instant(NEXT_DAY_AFTER_NINE));
    let firings = wait_for_firings(&synced.dir, &routine, 2);
    assert_eq!(firings[0]["outcome"], "ON_TIME", "{firings:?}");
    let shown = wait_for_sync(&synced.dir, &source, 3);
    assert_eq!(latest(&shown)["found"], "NOT_MODIFIED", "{shown}");
    assert_eq!(
        count(
            &synced.dir,
            "SELECT count(*) FROM syncs WHERE started_by = 'ROUTINE'"
        ),
        2
    );
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM tasks"), 0);
}

/// A firing missed (Core looked more than 10 minutes late) syncs nothing, as it creates no
/// task: only a firing on time or late runs (ADR-036, 10; `architecture.md` §14).
#[test]
fn q27_a_missed_firing_of_a_routine_that_syncs_syncs_nothing() {
    let synced = Synced::start("routine-missed");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    set_clock(&synced.dir, instant(BEFORE_NINE));
    let routine = add_and_enable_routine(&synced.dir, &syncing_routine(&source));
    set_clock(&synced.dir, instant(HALF_PAST_NINE));
    let firings = wait_for_firings(&synced.dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "MISSED", "{firings:?}");
    assert_eq!(firings[0]["sync_id"], Value::Null, "{firings:?}");
    let_the_scheduler_look();
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM syncs"), 1);
}

#[test]
fn q27_a_routine_firing_while_its_source_syncs_is_an_overlap_through_ctl() {
    let synced = Synced::start_with("routine-overlap", Some(STORED));
    synced.repository.commit(&company());
    synced.hold();
    let added = synced.add("Company", "docs");
    let source = text(&added["source"]["sync_source_id"]);
    synced.wait_until_held();
    set_clock(&synced.dir, instant(BEFORE_NINE));
    let routine = add_and_enable_routine(&synced.dir, &syncing_routine(&source));
    set_clock(&synced.dir, instant(AFTER_NINE));
    let firings = wait_for_firings(&synced.dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "OVERLAP", "{firings:?}");
    assert!(
        text(&firings[0]["reason"]).contains("already running"),
        "{firings:?}"
    );
    assert_eq!(firings[0]["sync_id"], Value::Null, "{firings:?}");
    synced.release();
    let shown = wait_for_sync(&synced.dir, &source, 1);
    assert_eq!(latest(&shown)["status"], "COMPLETE", "{shown}");
    // Nothing is tried again by itself; the routine goes on with its next firing.
    let_the_scheduler_look();
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM syncs"), 1);
    let shown = ok(&synced.dir, &["routine", "show", &routine]);
    assert_eq!(shown["versions"][0]["status"], "ENABLED", "{shown}");
}

#[test]
fn q28_a_routine_that_syncs_names_nothing_of_a_task_and_is_held_once_its_source_is_removed() {
    let synced = Synced::start("routine-held");
    synced.repository.commit(&company());
    let (source, _) = synced.added_and_synced("Company", "docs");
    set_clock(&synced.dir, instant(BEFORE_NINE));
    let file = synced.dir.join("routine.json");
    let refused_routine = |definition: Value| -> String {
        std::fs::write(&file, definition.to_string()).expect("routine file");
        refused(
            &synced.dir,
            &["routine", "add", file.to_str().expect("path")],
        )
    };
    let task_fields = [
        ("agent_id", json!("delego/investigator")),
        ("goal", json!("What changed?")),
        ("config", json!({"data_class": "INTERNAL"})),
        ("acceptance", json!({})),
        ("retries", json!(1)),
        ("inbox", json!("NEW")),
    ];
    for (field, value) in task_fields {
        let mut definition = syncing_routine(&source);
        definition[field] = value;
        let refusal = refused_routine(definition);
        assert!(refusal.contains("names no agent"), "{field}: {refusal}");
    }
    let refusal = refused_routine(syncing_routine("0194b2c0-0000-7000-8000-000000000000"));
    assert!(refusal.contains("no source"), "{refusal}");
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM routines"), 0);
    // Its source removed, the routine is held at its next firing and is not enabled again.
    let routine = add_and_enable_routine(&synced.dir, &syncing_routine(&source));
    ok(&synced.dir, &["source", "remove", &source]);
    let requests = synced.requests();
    set_clock(&synced.dir, instant(AFTER_NINE));
    let firings = wait_for_firings(&synced.dir, &routine, 1);
    assert_eq!(firings[0]["outcome"], "REFUSED", "{firings:?}");
    assert!(
        text(&firings[0]["reason"]).contains("source was removed"),
        "{firings:?}"
    );
    let shown = wait_for_status(&synced.dir, &routine, "NEEDS_REVIEW");
    let reason = text(&shown["versions"][0]["status_reason"]);
    assert!(reason.contains("source was removed"), "{reason}");
    let refusal = refused(&synced.dir, &["routine", "enable", &routine, "1"]);
    assert!(refusal.contains("no source"), "{refusal}");
    assert_eq!(count(&synced.dir, "SELECT count(*) FROM syncs"), 1);
    assert_eq!(synced.requests(), requests, "nothing sent");
}
