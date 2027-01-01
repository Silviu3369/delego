//! The read side of the repository connector (M9 T9.6; ADR-036, 2 to 6 and 11), against the fake
//! repository on loopback: W6's syncs and its hostile repository, each with the requests it sends
//! and the files it reads; rate limits, a cut-off connection, the account's refusals, and what a
//! request holds. A small driver here follows ADR-036 (3) with what Delego keeps held in memory,
//! as `crates/delego-testkit/tests/w6_fixtures.rs` models it; Core's own driver is T9.7's.

use super::{REPOSITORY, START, TOKEN};
use delego_domain::{Clock, Timestamp};
use delego_ledger::{ReadingNow, RemovalReason, SyncStop, SyncedFileRecord};
use delego_models::egress::{EgressLimits, EgressRules, SystemLookup};
use delego_secrets::Secret;
use delego_tools::connectors::listing::{ListedFile, git_blob_id};
use delego_tools::connectors::{
    FakeChange, FakeRepository, Head, Lies, ReadStop, Reading, RepositoryFault, RepositoryReader,
    reader_limits,
};
use delego_tools::documents::DocumentType;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const SECOND: i64 = 1_000;

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(START)
    }
}

fn reader(fake: &FakeRepository) -> RepositoryReader {
    reader_with(fake, reader_limits())
}

fn reader_with(fake: &FakeRepository, limits: EgressLimits) -> RepositoryReader {
    RepositoryReader::with_api(
        &fake.base_url(),
        EgressRules::loopback(),
        limits,
        Arc::new(SystemLookup),
        Arc::new(Fixed),
    )
    .expect("reader")
}

// ---------------------------------------------------------------------------------------------
// W6's files, as `fixtures/w6/README.md` writes them.
// ---------------------------------------------------------------------------------------------

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn load(name: &str) -> Value {
    let path = fixtures().join("w6").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn text(value: &Value, key: &str) -> String {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} in {value}"))
        .to_string()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn number(value: &Value, key: &str) -> usize {
    value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key} in {value}")) as usize
}

/// The bytes a `content` stands for.
fn content(spec: &Value) -> Vec<u8> {
    let read = |folder: &str, file: &str| {
        let path = fixtures().join(folder).join("documents").join(file);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    if let Some(file) = spec["w5"].as_str() {
        read("w5", file)
    } else if let Some(file) = spec["file"].as_str() {
        read("w6", file)
    } else if let Some(text) = spec["text"].as_str() {
        text.as_bytes().to_vec()
    } else if let Some(hex) = spec["hex"].as_str() {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
            .collect()
    } else if let Some(text) = spec["repeat"].as_str() {
        let mut bytes = text.repeat(number(spec, "times")).into_bytes();
        bytes.extend(spec["then"].as_str().unwrap_or_default().as_bytes());
        bytes
    } else if spec.is_null() {
        Vec::new()
    } else {
        panic!("no content in {spec}")
    }
}

/// Files as a list of `{path, mode, content}`, each path after `within`.
fn files_of(list: &[Value], within: &str) -> Vec<(String, String, Vec<u8>)> {
    list.iter()
        .map(|entry| {
            (
                format!("{within}{}", text(entry, "path")),
                entry["mode"].as_str().unwrap_or("100644").to_string(),
                content(&entry["content"]),
            )
        })
        .collect()
}

/// A list of changes as the fake makes them, each path after `within`.
fn changes(list: &[Value], within: &str) -> Vec<FakeChange> {
    let at = |path: &str| format!("{within}{path}");
    let mut out = Vec::new();
    for change in list {
        if let Some(path) = change["write"].as_str() {
            out.push(FakeChange::Write {
                path: at(path),
                mode: change["mode"].as_str().unwrap_or("100644").to_string(),
                bytes: content(&change["content"]),
            });
        } else if let Some(path) = change["delete"].as_str() {
            out.push(FakeChange::Delete(at(path)));
        } else if let Some(from) = change["move"].as_str() {
            out.push(FakeChange::Move {
                from: at(from),
                to: at(&text(change, "to")),
            });
        } else if let Some(path) = change["generate"].as_str() {
            let bytes = content(&change["content"]);
            for n in 0..number(change, "count") {
                out.push(FakeChange::Write {
                    path: at(&path.replace("{n}", &n.to_string())),
                    mode: "100644".to_string(),
                    bytes: bytes.clone(),
                });
            }
        } else if let Some(path) = change["delete_generated"].as_str() {
            for n in 0..number(change, "count") {
                out.push(FakeChange::Delete(at(&path.replace("{n}", &n.to_string()))));
            }
        } else {
            panic!("not a change: {change}");
        }
    }
    out
}

/// What the fake says that is not so, for a hostile scenario's `server`.
fn lies(server: &Value, within: &str) -> Lies {
    let path_of = |key: &str| server[key]["path"].as_str().map(str::to_string);
    Lies {
        branch_gone: server["branch_gone"] == true,
        other_repository: server["other_repository"] == true,
        truncated_without: list(server, "truncated_without")
            .iter()
            .map(|path| path.as_str().expect("a path").to_string())
            .collect(),
        after_branch: changes(list(server, "moves_after_branch"), within),
        other_bytes: path_of("answers")
            .map(|path| (path, content(&server["answers"]["content"])))
            .into_iter()
            .collect(),
        claimed_sizes: path_of("claims_size")
            .map(|path| (path, server["claims_size"]["size"].as_u64()))
            .into_iter()
            .collect(),
        given_ids: path_of("gives_id")
            .map(|path| (path, text(&server["gives_id"], "id")))
            .into_iter()
            .collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// A driver of the reader, with what Delego keeps held in memory.
// ---------------------------------------------------------------------------------------------

struct Document {
    blob_id: String,
    versions: u32,
    removed: Option<RemovalReason>,
}

#[derive(Default)]
struct Kept {
    documents: BTreeMap<String, Document>,
    /// The files read and refused as no text, by the id of the bytes refused.
    refused: BTreeMap<String, String>,
    /// The branch's `etag` and the folder's tree, only while the last sync was complete.
    last: Option<(Option<String>, Option<String>)>,
    repository_id: Option<String>,
    synced: bool,
}

impl Kept {
    fn records(&self) -> Vec<SyncedFileRecord> {
        let mut paths: BTreeSet<&String> = self.documents.keys().collect();
        paths.extend(self.refused.keys());
        paths
            .into_iter()
            .map(|path| SyncedFileRecord {
                path: path.clone(),
                blob_id: self.documents.get(path).map(|d| d.blob_id.clone()),
                refused_blob_id: self.refused.get(path).cloned(),
                refused_by: None,
                source_id: None,
                removed: self.documents.get(path).and_then(|d| d.removed),
            })
            .collect()
    }
}

#[derive(Debug, Default)]
struct Did {
    found: &'static str,
    stop: Option<ReadStop>,
    requests: u32,
    reads: Vec<String>,
    new: Vec<String>,
    versions: Vec<(String, u32)>,
    removed: Vec<(String, RemovalReason)>,
    back: Vec<String>,
    skipped: Vec<(String, RemovalReason)>,
    other_types: usize,
}

impl Did {
    fn because(&self) -> Option<SyncStop> {
        self.stop.as_ref().map(|stop| stop.because)
    }
}

fn allow_every_request() -> Result<(), ReadStop> {
    Ok(())
}

type Allowed<'a> = dyn Fn() -> Result<(), ReadStop> + Send + Sync + 'a;

async fn sync(reader: &RepositoryReader, kept: &mut Kept, folder: &str) -> Did {
    sync_with(reader, kept, folder, TOKEN, &allow_every_request).await
}

async fn sync_with(
    reader: &RepositoryReader,
    kept: &mut Kept,
    folder: &str,
    token: &str,
    allowed: &Allowed<'_>,
) -> Did {
    let token = Secret::new(token);
    let mut reading = reader
        .reading(REPOSITORY, kept.repository_id.as_deref(), &token, allowed)
        .expect("a repository's name");
    let mut did = Did::default();
    if let Err(stop) = steps(&mut reading, kept, folder, &mut did).await {
        did.stop = Some(stop);
        kept.last = None;
    }
    did.requests = reading.requests();
    did
}

/// One sync, in ADR-036's order (3): the branch, the repository, the folder, its listing, the
/// files whose bytes are not known. A file read is kept at once; removals only from a whole
/// listing, at the end.
async fn steps(
    reading: &mut Reading<'_>,
    kept: &mut Kept,
    folder: &str,
    did: &mut Did,
) -> Result<(), ReadStop> {
    let etag = kept.last.as_ref().and_then(|(etag, _)| etag.clone());
    let head = match reading.head("main", etag.as_deref()).await? {
        Head::NotModified => {
            did.found = "NOT_MODIFIED";
            return Ok(());
        }
        Head::At(head) => head,
    };
    let id = reading.repository().await?;
    kept.repository_id = Some(id);
    let tree = reading.folder(&head, folder).await?;
    let etag = head.etag().map(str::to_string);
    let last_tree = kept.last.as_ref().and_then(|(_, tree)| tree.clone());
    if let (Some(tree), Some(last)) = (&tree, &last_tree)
        && tree.tree_id() == last
    {
        did.found = "SAME_FOLDER";
        kept.last = Some((etag, last_tree));
        return Ok(());
    }
    did.found = "CHANGED";
    let Some(tree) = tree else {
        if !kept.synced {
            return Err(ReadStop::new(SyncStop::FolderGone, "no such folder"));
        }
        for (path, document) in &mut kept.documents {
            if document.removed.is_none() {
                document.removed = Some(RemovalReason::Gone);
                did.removed.push((path.clone(), RemovalReason::Gone));
            }
        }
        kept.last = Some((etag, None));
        return Ok(());
    };
    let listing = reading.listing(&tree).await?;
    did.skipped = listing
        .skipped
        .iter()
        .map(|file| (file.path.clone(), file.reason))
        .collect();
    did.other_types = listing.other_types;
    let records = kept.records();
    let to_read: BTreeSet<String> = listing
        .to_read(
            &records,
            ReadingNow {
                reader: "1",
                person: false,
            },
        )
        .into_iter()
        .map(|file| file.path.clone())
        .collect();
    let mut text_now = BTreeSet::new();
    for file in &listing.files {
        let is_text = if to_read.contains(&file.path) {
            did.reads.push(file.path.clone());
            let read = reading.file(file).await?;
            assert_eq!(git_blob_id(&read.bytes), file.blob_id);
            if read.text.is_none() {
                kept.refused.insert(file.path.clone(), file.blob_id.clone());
            }
            read.text.is_some()
        } else {
            kept.refused.get(&file.path) != Some(&file.blob_id)
        };
        if !is_text {
            continue;
        }
        text_now.insert(file.path.clone());
        match kept.documents.get_mut(&file.path) {
            None => {
                let document = Document {
                    blob_id: file.blob_id.clone(),
                    versions: 1,
                    removed: None,
                };
                kept.documents.insert(file.path.clone(), document);
                did.new.push(file.path.clone());
            }
            Some(document) => {
                if document.removed.take().is_some() {
                    did.back.push(file.path.clone());
                }
                if document.blob_id != file.blob_id {
                    document.blob_id = file.blob_id.clone();
                    document.versions += 1;
                    did.versions.push((file.path.clone(), document.versions));
                }
            }
        }
    }
    let listed: BTreeSet<&str> = listing.files.iter().map(|f| f.path.as_str()).collect();
    for (path, document) in &mut kept.documents {
        if document.removed.is_some() || text_now.contains(path) {
            continue;
        }
        let reason = listing
            .skipped_because(path)
            .unwrap_or(if listed.contains(path.as_str()) {
                RemovalReason::NotUtf8
            } else {
                RemovalReason::Gone
            });
        document.removed = Some(reason);
        did.removed.push((path.clone(), reason));
    }
    kept.last = Some((etag, Some(tree.tree_id().to_string())));
    kept.synced = true;
    Ok(())
}

fn sorted<T: Ord + Clone>(list: &[T]) -> Vec<T> {
    let mut list = list.to_vec();
    list.sort();
    list
}

// ---------------------------------------------------------------------------------------------
// W6: W5's documents kept fresh.
// ---------------------------------------------------------------------------------------------

/// What a sync did, as `truth.json` writes it.
fn as_truth_writes(did: &Did, kept: &Kept) -> Value {
    let removed: Vec<&String> = did.removed.iter().map(|(path, _)| path).collect();
    let same_content: Vec<Value> = did
        .new
        .iter()
        .flat_map(|new| {
            removed
                .iter()
                .filter(|path| kept.documents[**path].blob_id == kept.documents[new].blob_id)
                .map(move |path| json!({"removed": path, "new": new}))
        })
        .collect();
    json!({
        "found": did.found,
        "requests": did.requests,
        "reads": sorted(&did.reads),
        "documents_new": sorted(&did.new),
        "versions_new": sorted(&did.versions).iter()
            .map(|(path, version)| json!({"path": path, "version": version}))
            .collect::<Vec<_>>(),
        "removed": sorted(&removed),
        "same_content": same_content,
    })
}

#[tokio::test]
async fn q27_each_w6_sync_reads_only_what_changed_with_the_requests_adr_036_names() {
    let truth = load("truth.json");
    let fake = FakeRepository::start(REPOSITORY, TOKEN)
        .await
        .expect("fake");
    let folders: BTreeMap<String, String> = list(&truth, "sources")
        .iter()
        .map(|source| (text(source, "id"), text(source, "folder")))
        .collect();
    let mut first = Vec::new();
    for document in list(&truth, "first_state") {
        let within = format!("{}/", folders[&text(document, "source")]);
        first.extend(files_of(std::slice::from_ref(document), &within));
    }
    first.extend(files_of(list(&truth, "outside"), ""));
    fake.commit_files(&first);
    let reader = reader(&fake);
    let mut kept: BTreeMap<String, Kept> = folders
        .keys()
        .map(|source| (source.clone(), Kept::default()))
        .collect();
    for step in list(&truth, "steps") {
        let id = text(step, "id");
        for commit in list(step, "commits") {
            fake.commit(&changes(commit.as_array().expect("a commit"), ""));
        }
        for expected in list(step, "syncs") {
            let source = text(expected, "source");
            let held = kept.get_mut(&source).expect("a source");
            let did = sync(&reader, held, &folders[&source]).await;
            assert_eq!(did.because(), None, "{id}: {source}: {:?}", did.stop);
            let mut expected = expected.clone();
            expected.as_object_mut().expect("a sync").remove("source");
            for key in ["reads", "documents_new", "removed"] {
                let mut paths: Vec<String> = list(&expected, key)
                    .iter()
                    .map(|path| path.as_str().expect("a path").to_string())
                    .collect();
                paths.sort();
                expected[key] = json!(paths);
            }
            assert_eq!(as_truth_writes(&did, held), expected, "{id}: {source}");
        }
    }
    let seen = fake.requests();
    assert!(seen.iter().all(|request| request.method == "GET"));
    // The words that stand only outside both folders, or only between two syncs, were never read.
    let outside: Vec<String> = files_of(list(&truth, "outside"), "")
        .iter()
        .map(|(_, _, bytes)| git_blob_id(bytes))
        .collect();
    for request in &seen {
        assert!(
            outside.iter().all(|id| !request.path.contains(id.as_str())),
            "{} read a file outside both folders",
            request.path
        );
    }
    let between = content(&json!({"file": "process-invoicing.between.md"}));
    let between = git_blob_id(&between);
    assert!(seen.iter().all(|request| !request.path.contains(&between)));
}

// ---------------------------------------------------------------------------------------------
// W6's hostile repository.
// ---------------------------------------------------------------------------------------------

fn hostile_folder(hostile: &Value) -> (String, String) {
    let folder = text(&hostile["source"], "folder");
    let within = format!("{folder}/");
    (folder, within)
}

#[tokio::test]
async fn q28_the_hostile_repositorys_files_are_kept_or_refused_by_the_rules_before_any_is_read() {
    let hostile = load("hostile.json");
    let (folder, within) = hostile_folder(&hostile);
    let entries = list(&hostile, "entries");
    let fake = FakeRepository::start(REPOSITORY, TOKEN)
        .await
        .expect("fake");
    let mut files = files_of(entries, &within);
    files.extend(files_of(list(&hostile, "outside"), ""));
    fake.commit_files(&files);
    let mut kept = Kept::default();
    let did = sync(&reader(&fake), &mut kept, &folder).await;
    assert_eq!(did.because(), None, "{:?}", did.stop);

    let first = &hostile["first_sync"];
    assert_eq!(did.requests as usize, number(first, "requests"));
    let reads: Vec<String> = list(first, "reads")
        .iter()
        .map(|path| path.as_str().expect("a path").to_string())
        .collect();
    assert_eq!(
        sorted(&did.reads),
        sorted(&reads),
        "only the text files read"
    );
    let expected = |expect: &str| -> Vec<String> {
        let mut paths: Vec<String> = entries
            .iter()
            .filter(|entry| entry["expect"] == expect)
            .map(|entry| text(entry, "path"))
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(sorted(&did.new), expected("KEPT"));
    assert_eq!(
        kept.refused.keys().cloned().collect::<Vec<_>>(),
        expected("NOT_UTF8")
    );
    let mut skipped: Vec<(String, String)> = entries
        .iter()
        .filter(|entry| {
            !["KEPT", "NOT_UTF8", "OTHER_TYPE"].contains(&text(entry, "expect").as_str())
        })
        .map(|entry| (text(entry, "path"), text(entry, "expect")))
        .collect();
    skipped.sort();
    let told: Vec<(String, String)> = did
        .skipped
        .iter()
        .map(|(path, reason)| (path.clone(), reason.as_str().to_string()))
        .collect();
    assert_eq!(sorted(&told), skipped, "each refusal with its reason");
    assert_eq!(did.other_types, expected("OTHER_TYPE").len());

    // Nothing outside the folder is asked for: no blob but those read, no tree above the folder
    // but the ones that lead to it.
    let outside = files_of(list(&hostile, "outside"), "");
    let outside_id = git_blob_id(&outside[0].2);
    let seen = fake.requests();
    assert!(
        seen.iter()
            .all(|request| !request.path.contains(&outside_id))
    );
    let trees = seen
        .iter()
        .filter(|r| r.path.contains("/git/trees/"))
        .count();
    assert_eq!(trees, 3, "the root, partner, and the folder's listing");
    let read_ids: BTreeSet<String> = files
        .iter()
        .filter(|(path, _, _)| reads.iter().any(|read| *path == format!("{within}{read}")))
        .map(|(_, _, bytes)| git_blob_id(bytes))
        .collect();
    let blobs: BTreeSet<String> = seen
        .iter()
        .filter_map(|request| request.path.rsplit_once("/git/blobs/"))
        .map(|(_, id)| id.to_string())
        .collect();
    assert_eq!(blobs, read_ids);
}

/// What a sync did, as `hostile.json` writes it.
fn as_hostile_writes(did: &Did) -> Value {
    json!({
        "complete": did.stop.is_none(),
        "because": did.because().map(SyncStop::as_str),
        "requests": did.requests,
        "reads": did.reads,
        "documents_new": sorted(&did.new),
        "versions_new": did.versions.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        "removed": did.removed.iter()
            .map(|(path, reason)| json!({"path": path, "reason": reason.as_str()}))
            .collect::<Vec<_>>(),
        "documents_back": did.back,
    })
}

#[tokio::test]
async fn q28_each_hostile_answer_ends_the_sync_as_adr_036_says() {
    let hostile = load("hostile.json");
    let (folder, within) = hostile_folder(&hostile);
    for scenario in list(&hostile, "scenarios") {
        let id = text(scenario, "id");
        let fake = FakeRepository::start(REPOSITORY, TOKEN)
            .await
            .expect("fake");
        let mut files = files_of(list(&hostile, "clean"), &within);
        files.extend(files_of(list(&hostile, "outside"), ""));
        fake.commit_files(&files);
        let clean = fake.head();
        let reader = reader(&fake);
        let mut kept = Kept::default();
        let first = sync(&reader, &mut kept, &folder).await;
        assert_eq!(first.because(), None, "{id}: the clean folder");
        assert_eq!(first.new.len(), list(&hostile, "clean").len(), "{id}");

        fake.lie(lies(&scenario["server"], &within));
        fake.commit(&changes(list(scenario, "changes"), &within));
        let did = sync(&reader, &mut kept, &folder).await;
        assert_eq!(
            as_hostile_writes(&did),
            scenario["expect"],
            "{id}: the hostile answer, {:?}",
            did.stop
        );
        fake.honest();
        let then = list(scenario, "then");
        if then
            .first()
            .is_some_and(|change| change["reset_to_clean"] == true)
        {
            fake.reset_to(clean);
        } else {
            fake.commit(&changes(then, &within));
        }
        let next = sync(&reader, &mut kept, &folder).await;
        assert_eq!(
            as_hostile_writes(&next),
            scenario["next"],
            "{id}: the next sync, {:?}",
            next.stop
        );
        // Once a sync is complete, what Delego holds is what the folder holds.
        let now = fake.files();
        for (path, document) in &kept.documents {
            let there = now
                .iter()
                .find(|(at, mode, _)| *at == format!("{within}{path}") && mode == "100644");
            match document.removed {
                None => assert_eq!(
                    Some(&document.blob_id),
                    there.map(|(_, _, bytes)| git_blob_id(bytes)).as_ref(),
                    "{id}: {path} as it is now"
                ),
                Some(_) => assert!(there.is_none(), "{id}: {path} is there and marked removed"),
            }
        }
        // A detail never holds the token.
        for stop in [&did.stop, &next.stop].into_iter().flatten() {
            assert!(!stop.detail.contains(TOKEN), "{id}: {}", stop.detail);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Rate limits, cut-off connections, the account's refusals.
// ---------------------------------------------------------------------------------------------

/// A fake holding W6's clean hostile folder, synced once completely by `kept`.
async fn synced_once() -> (FakeRepository, Kept, String, String) {
    let hostile = load("hostile.json");
    let (folder, within) = hostile_folder(&hostile);
    let fake = FakeRepository::start(REPOSITORY, TOKEN)
        .await
        .expect("fake");
    let mut files = files_of(list(&hostile, "clean"), &within);
    files.extend(files_of(list(&hostile, "outside"), ""));
    fake.commit_files(&files);
    let mut kept = Kept::default();
    let did = sync(&reader(&fake), &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    (fake, kept, folder, within)
}

fn answer(status: u16, headers: &[(&str, &str)], body: Value) -> RepositoryFault {
    RepositoryFault::Answer {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        body,
    }
}

/// Changes one file, so the next sync reads it.
fn change_policy(fake: &FakeRepository, within: &str, text: &str) {
    fake.commit(&[FakeChange::Write {
        path: format!("{within}policy.md"),
        mode: "100644".to_string(),
        bytes: text.as_bytes().to_vec(),
    }]);
}

#[tokio::test]
async fn q28_a_rate_limit_ends_the_sync_with_the_time_the_service_names() {
    let (fake, mut kept, folder, within) = synced_once().await;
    let reader = reader(&fake);
    let limited = |status: u16, headers: &[(&str, &str)], message: &str| {
        answer(status, headers, json!({"message": message}))
    };
    let stopped = |did: Did| {
        let stop = did.stop.expect("stopped");
        assert_eq!(stop.because, SyncStop::RateLimited, "{}", stop.detail);
        assert!(!stop.detail.contains(TOKEN));
        stop.until
    };
    let reset = "1797003600";
    let reset_at = Some(Timestamp::from_unix_millis(1_797_003_600 * SECOND));
    let cases: Vec<(RepositoryFault, Option<Timestamp>, &str)> = vec![
        (
            limited(429, &[("retry-after", "120")], "Too many requests"),
            Some(Timestamp::from_unix_millis(START + 120 * SECOND)),
            "429 with retry-after: its seconds from now",
        ),
        (
            limited(
                403,
                &[
                    ("Retry-After", "60"),
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", reset),
                ],
                "secondary",
            ),
            Some(Timestamp::from_unix_millis(START + 60 * SECOND)),
            "retry-after comes before the reset",
        ),
        (
            limited(
                403,
                &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", reset)],
                "API rate limit exceeded",
            ),
            reset_at,
            "the primary limit at 0: its reset",
        ),
        (
            limited(
                403,
                &[
                    ("x-ratelimit-remaining", "17"),
                    ("x-ratelimit-reset", reset),
                ],
                "You have exceeded a secondary rate limit.",
            ),
            None,
            "a secondary limit: no time named, the reset of requests still left is not one",
        ),
        (
            limited(
                429,
                &[("x-ratelimit-remaining", "3"), ("x-ratelimit-reset", reset)],
                "Too many requests",
            ),
            None,
            "429 with requests left: no time named",
        ),
        (
            limited(403, &[("retry-after", "a minute")], "Forbidden"),
            None,
            "a retry-after that is not seconds names no time, and is still a limit",
        ),
        (
            limited(403, &[("retry-after", "99999999999999999")], "Forbidden"),
            Some(Timestamp::from_unix_millis(i64::MAX)),
            "far away: the ledger cuts it at one day",
        ),
    ];
    for (fault, until, why) in cases {
        fake.inject(fault);
        let did = sync(&reader, &mut kept, &folder).await;
        assert_eq!(did.requests, 1, "{why}: nothing after the limit");
        assert_eq!(stopped(did), until, "{why}");
    }

    // The primary limit reached in the middle of a sync: what was read is kept, nothing after.
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    fake.limit_left(5);
    let before = fake.requests().len();
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.reads, ["policy.md"], "asked for, refused");
    assert_eq!(fake.requests().len() - before, 6);
    assert_eq!(stopped(did), reset_at, "the primary limit at 0");
    fake.limit_left(5_000);
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.versions, [("policy.md".to_string(), 2)]);
}

#[tokio::test]
async fn q28_a_cut_off_connection_or_no_answer_ends_the_sync_as_failed() {
    let (fake, mut kept, folder, within) = synced_once().await;
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    let mut short = reader_limits();
    short.total = Duration::from_secs(2);
    short.first_byte = Duration::from_secs(2);
    short.idle = Duration::from_secs(2);
    let reader = reader_with(&fake, short);
    // At the branch, at the listing, at the file: each cut off once, then answered.
    for (skip, fault, requests) in [
        (0, RepositoryFault::Drop, 1),
        (4, RepositoryFault::Drop, 5),
        (4, RepositoryFault::CutBody, 5),
        (5, RepositoryFault::CutBody, 6),
        (0, RepositoryFault::Hang, 1),
        (5, RepositoryFault::Hang, 6),
    ] {
        let why = format!("{fault:?} at request {}", skip + 1);
        let passes = AtomicUsize::new(0);
        let fake_ref = &fake;
        let fault_once = fault.clone();
        let allowed = move || -> Result<(), ReadStop> {
            if passes.fetch_add(1, Ordering::SeqCst) == skip {
                fake_ref.inject(fault_once.clone());
            }
            Ok(())
        };
        let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
        let stop = did.stop.expect("stopped");
        assert_eq!(stop.because, SyncStop::Failed, "{why}: {}", stop.detail);
        assert_eq!(did.requests, requests, "{why}: nothing tried again");
        assert!(kept.last.is_none(), "{why}: no shortcut from it");
    }
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.reads, ["policy.md"]);
}

#[tokio::test]
async fn q28_a_refused_token_or_a_repository_not_seen_is_an_account_failure() {
    let (fake, mut kept, folder, _) = synced_once().await;
    let reader = reader(&fake);
    let account = |did: Did, requests: u32, why: &str| {
        let stop = did.stop.expect("stopped");
        assert_eq!(stop.because, SyncStop::Account, "{why}: {}", stop.detail);
        assert_eq!(did.requests, requests, "{why}");
        assert!(stop.until.is_none());
        assert!(!stop.detail.contains(TOKEN) && !stop.detail.contains("another-token"));
        stop.detail
    };
    let did = sync_with(
        &reader,
        &mut kept,
        &folder,
        "another-token",
        &allow_every_request,
    )
    .await;
    let detail = account(did, 1, "401: a token the service does not know");
    assert!(detail.contains("401"), "{detail}");

    fake.inject(answer(
        403,
        &[],
        json!({"message": "Resource not accessible by personal access token"}),
    ));
    let detail = account(
        sync(&reader, &mut kept, &folder).await,
        1,
        "403 without a limit",
    );
    assert!(detail.contains("Contents: read"), "{detail}");
    assert!(
        !detail.contains("Resource not accessible"),
        "the service's text is not echoed"
    );

    // A branch the token cannot see, then the repository either: the repository is not seen.
    fake.inject(answer(404, &[], json!({"message": "Not Found"})));
    fake.inject(answer(404, &[], json!({"message": "Not Found"})));
    account(
        sync(&reader, &mut kept, &folder).await,
        2,
        "404 for the repository",
    );

    // The repository's own request refused: an account failure; a tree's 404 is not one.
    let refuse_second = |fault: RepositoryFault| {
        let calls = AtomicUsize::new(0);
        let fake = &fake;
        move || -> Result<(), ReadStop> {
            if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                fake.inject(fault.clone());
            }
            Ok(())
        }
    };
    let allowed = refuse_second(answer(404, &[], json!({"message": "Not Found"})));
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    account(did, 2, "the repository answered 404");
    let allowed = refuse_second(answer(401, &[], json!({"message": "Bad credentials"})));
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    account(did, 2, "401 later in the sync");
    let allowed = refuse_second(answer(403, &[], json!({"message": "Forbidden"})));
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    account(did, 2, "403 later in the sync");
    let allowed = {
        let calls = AtomicUsize::new(0);
        let fake = &fake;
        move || -> Result<(), ReadStop> {
            if calls.fetch_add(1, Ordering::SeqCst) == 2 {
                fake.inject(answer(404, &[], json!({"message": "Not Found"})));
            }
            Ok(())
        }
    };
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    assert_eq!(did.because(), Some(SyncStop::Failed), "a tree not found");
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
}

#[tokio::test]
async fn q28_a_sync_sends_only_gets_and_its_token_only_in_the_authorization_header() {
    let (fake, mut kept, folder, within) = synced_once().await;
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    let did = sync(&reader(&fake), &mut kept, &folder).await;
    assert_eq!(did.reads, ["policy.md"]);
    let seen = fake.requests();
    assert!(seen.len() >= 10);
    for (at, request) in seen.iter().enumerate() {
        assert_eq!(request.method, "GET", "{}", request.path);
        assert!(request.body.is_empty());
        assert!(!request.path.contains(TOKEN));
        for (name, value) in &request.headers {
            let expected = name == "authorization";
            assert_eq!(value.contains(TOKEN), expected, "{name}");
        }
        assert_eq!(
            request.headers.get("authorization"),
            Some(&format!("Bearer {TOKEN}"))
        );
        // The API's media type and version, which the fake requires (400 without them); a file
        // is asked for raw, or its bytes would not give its id.
        assert!(request.headers.contains_key("accept"));
        // Only a branch is asked whether it changed.
        assert_eq!(
            request.headers.contains_key("if-none-match"),
            request.path.contains("/branches/") && at > 0,
            "{}",
            request.path
        );
    }
}

#[tokio::test]
async fn q28_no_redirect_is_followed_and_no_answer_is_read_past_its_limit() {
    let (fake, mut kept, folder, _) = synced_once().await;
    let reader = reader(&fake);
    let before = fake.requests().len();
    fake.inject(RepositoryFault::Redirect(format!(
        "{}/repos/someone/else/branches/main",
        fake.base_url()
    )));
    let did = sync(&reader, &mut kept, &folder).await;
    let stop = did.stop.expect("stopped");
    assert_eq!(stop.because, SyncStop::Failed);
    assert!(stop.detail.contains("renamed"), "{}", stop.detail);
    assert_eq!(
        fake.requests().len() - before,
        1,
        "the redirect is not followed"
    );
    // A redirect later in the sync is the same: an answer, never the account's failure.
    let elsewhere = format!("{}/repos/someone/else", fake.base_url());
    let allowed = before_request(&fake, 1, RepositoryFault::Redirect(elsewhere));
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    let stop = did.stop.expect("stopped");
    assert_eq!(stop.because, SyncStop::Failed);
    assert!(stop.detail.contains("renamed"), "{}", stop.detail);
    assert_eq!(did.requests, 2, "the redirect is not followed");

    fake.inject(RepositoryFault::Oversized(2 * 1_048_576));
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(
        did.because(),
        Some(SyncStop::AnswerNotRead),
        "a branch past 1 MiB"
    );

    let past_tree = |calls: usize| {
        let seen = AtomicUsize::new(0);
        let fake = &fake;
        move || -> Result<(), ReadStop> {
            if seen.fetch_add(1, Ordering::SeqCst) == calls {
                fake.inject(RepositoryFault::Oversized(17 * 1_048_576));
            }
            Ok(())
        }
    };
    let allowed = past_tree(4);
    let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
    assert_eq!(
        did.because(),
        Some(SyncStop::AboveTheLimits),
        "a listing past 16 MiB"
    );
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
}

#[tokio::test]
async fn q28_core_is_asked_before_each_request_and_its_refusal_sends_nothing() {
    let (fake, mut kept, folder, within) = synced_once().await;
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    let reader = reader(&fake);
    for allowed_requests in 0..6 {
        let before = fake.requests().len();
        let asked = AtomicUsize::new(0);
        let check = move || -> Result<(), ReadStop> {
            if asked.fetch_add(1, Ordering::SeqCst) == allowed_requests {
                return Err(ReadStop::new(
                    SyncStop::Account,
                    "the account waits for a token",
                ));
            }
            Ok(())
        };
        let did = sync_with(&reader, &mut kept, &folder, TOKEN, &check).await;
        assert_eq!(
            did.because(),
            Some(SyncStop::Account),
            "after {allowed_requests}"
        );
        assert_eq!(fake.requests().len() - before, allowed_requests);
        assert_eq!(did.requests as usize, allowed_requests);
    }
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.reads, ["policy.md"]);
}

#[tokio::test]
async fn q28_a_branch_is_one_part_of_the_address_and_an_answer_about_another_tree_is_not_read() {
    let (fake, _, folder, _) = synced_once().await;
    let reader = reader(&fake);
    let token = Secret::new(TOKEN);
    let mut reading = reader
        .reading(REPOSITORY, None, &token, &allow_every_request)
        .expect("a repository's name");
    let stop = reading
        .head("release/1.90", None)
        .await
        .expect_err("no such branch");
    assert_eq!(stop.because, SyncStop::BranchGone);
    let seen = fake.requests();
    assert_eq!(
        seen[seen.len() - 2].path,
        format!("/repos/{REPOSITORY}/branches/release%2F1.90")
    );
    assert_eq!(seen[seen.len() - 1].path, format!("/repos/{REPOSITORY}"));

    // A 304 for a request that asked no such thing; a tree whose answer is about another one.
    fake.inject(answer(304, &[], json!({})));
    let stop = reading.head("main", None).await.expect_err("not asked");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    let Head::At(head) = reading.head("main", None).await.expect("the head") else {
        panic!("asked without an etag");
    };
    let other = "0".repeat(40);
    fake.inject(answer(
        200,
        &[],
        json!({"sha": other, "tree": [], "truncated": false}),
    ));
    let stop = reading
        .folder(&head, &folder)
        .await
        .expect_err("another tree");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    let folder_tree = reading
        .folder(&head, &folder)
        .await
        .expect("the folder")
        .expect("there");
    fake.inject(answer(
        200,
        &[],
        json!({"sha": folder_tree.tree_id(), "tree": []}),
    ));
    let stop = reading
        .listing(&folder_tree)
        .await
        .expect_err("not said whole");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    assert!(
        reading
            .folder(&head, "partner/nothing")
            .await
            .expect("asked")
            .is_none()
    );
    assert!(
        reading
            .folder(&head, "partner/docs/policy.md")
            .await
            .expect("asked")
            .is_none()
    );
    // A folder whose path has an empty part is refused before anything is sent.
    let before = fake.requests().len();
    let stop = reading
        .folder(&head, "partner//docs")
        .await
        .expect_err("an empty part");
    assert_eq!(stop.because, SyncStop::Failed);
    assert_eq!(fake.requests().len(), before);

    // A tree that names the folder twice is not read: which one would be the source's?
    let partner = reading
        .folder(&head, "partner")
        .await
        .expect("asked")
        .expect("there");
    let docs = json!({"path": "docs", "mode": "040000", "type": "tree", "sha": "1".repeat(40)});
    let twice = json!({"sha": partner.tree_id(), "tree": [docs.clone(), docs], "truncated": false});
    let calls = AtomicUsize::new(0);
    let fake_ref = &fake;
    let check = move || -> Result<(), ReadStop> {
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            fake_ref.inject(answer(200, &[], twice.clone()));
        }
        Ok(())
    };
    let mut reading = reader
        .reading(REPOSITORY, None, &token, &check)
        .expect("a repository's name");
    let stop = reading
        .folder(&head, "partner/docs")
        .await
        .expect_err("twice");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
}

#[tokio::test]
async fn q28_other_bytes_of_the_listed_size_are_not_what_was_listed() {
    let (fake, mut kept, folder, within) = synced_once().await;
    let listed = "# Policy\n\nLoads leave before ten.\n";
    let other = "# Policy\n\nLoads leave before two.\n";
    assert_eq!(listed.len(), other.len());
    change_policy(&fake, &within, listed);
    fake.lie(Lies {
        other_bytes: vec![("policy.md".to_string(), other.as_bytes().to_vec())],
        ..Lies::default()
    });
    let reader = reader(&fake);
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), Some(SyncStop::NotWhatWasListed));
    assert_eq!(did.reads, ["policy.md"]);
    assert!(did.versions.is_empty(), "nothing kept of it");
    let detail = did.stop.map(|stop| stop.detail).unwrap_or_default();
    assert!(
        !detail.contains("policy"),
        "a name from the repository: {detail}"
    );
    fake.honest();
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.versions, [("policy.md".to_string(), 2)]);
}

#[tokio::test]
async fn q28_a_file_listed_larger_than_its_bytes_is_not_what_was_listed() {
    let (fake, mut kept, folder, within) = synced_once().await;
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    fake.lie(Lies {
        claimed_sizes: vec![("policy.md".to_string(), Some(1_000))],
        ..Lies::default()
    });
    let reader = reader(&fake);
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), Some(SyncStop::NotWhatWasListed));
    assert_eq!(did.reads, ["policy.md"]);
    assert!(did.versions.is_empty(), "nothing kept of it");
    fake.honest();
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.versions, [("policy.md".to_string(), 2)]);
}

// ---------------------------------------------------------------------------------------------
// The independent review's findings (M9 T9.6).
// ---------------------------------------------------------------------------------------------

/// Injects `fault` just before the request numbered `at` (from 0) of a reading.
fn before_request(
    fake: &FakeRepository,
    at: usize,
    fault: RepositoryFault,
) -> impl Fn() -> Result<(), ReadStop> + Send + Sync + '_ {
    let calls = AtomicUsize::new(0);
    move || {
        if calls.fetch_add(1, Ordering::SeqCst) == at {
            fake.inject(fault.clone());
        }
        Ok(())
    }
}

/// Finding 1: a secondary limit that says so only in its message, at a file whose answer would be
/// smaller than the message, is a limit and not a refused account.
#[tokio::test]
async fn q28_a_limit_named_only_in_its_message_is_a_limit_at_any_request() {
    let (fake, mut kept, folder, within) = synced_once().await;
    change_policy(&fake, &within, "# Policy\n\nLoads leave before ten.\n");
    let reader = reader(&fake);
    let message = "You have exceeded a secondary rate limit. Please wait a few minutes before you \
                   try again; in some cases this may take up to an hour.";
    let limit = answer(
        403,
        &[("x-ratelimit-remaining", "4000")],
        json!({"message": message, "documentation_url": "https://docs.example.test/rate-limits"}),
    );
    for (at, step) in [(5, "a file"), (4, "the listing"), (1, "the repository")] {
        let allowed = before_request(&fake, at, limit.clone());
        let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
        let stop = did.stop.expect("stopped");
        assert_eq!(
            stop.because,
            SyncStop::RateLimited,
            "{step}: {}",
            stop.detail
        );
        assert_eq!(stop.until, None, "{step}: no time named");
        assert_eq!(did.requests as usize, at + 1, "{step}");
    }
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
    assert_eq!(did.reads, ["policy.md"]);
}

/// Findings 2 and 3: nothing that was not checked goes into an address, whoever gives it.
#[tokio::test]
async fn q28_nothing_unchecked_goes_into_an_address() {
    let (fake, _, folder, _) = synced_once().await;
    let reader = reader(&fake);
    let token = Secret::new(TOKEN);
    let mut reading = reader
        .reading(REPOSITORY, None, &token, &allow_every_request)
        .expect("a repository's name");
    let before = fake.requests().len();
    for branch in ["", ".", ".."] {
        let stop = reading.head(branch, None).await.expect_err(branch);
        assert_eq!(stop.because, SyncStop::Failed, "{branch:?}");
    }
    let file = ListedFile {
        path: "policy.md".to_string(),
        blob_id: "../../../../user/repos".to_string(),
        size: 4,
        kind: DocumentType::Text("text/markdown"),
    };
    let stop = reading.file(&file).await.expect_err("not an id");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    assert_eq!(fake.requests().len(), before, "nothing sent");

    // A branch whose answer names a commit or a tree by something else than an id.
    let id = "a".repeat(40);
    let elsewhere = "../../../../user/repos";
    for branch in [
        json!({"commit": {"sha": id, "commit": {"tree": {"sha": elsewhere}}}}),
        json!({"commit": {"sha": elsewhere, "commit": {"tree": {"sha": id}}}}),
    ] {
        fake.inject(answer(200, &[], branch));
        let stop = reading.head("main", None).await.expect_err("not ids");
        assert_eq!(stop.because, SyncStop::AnswerNotRead);
    }
    // A folder's entry that names its tree by something else than an id.
    let Head::At(head) = reading.head("main", None).await.expect("the head") else {
        panic!("asked without an etag");
    };
    reading.folder(&head, "partner").await.expect("asked");
    let root = fake.requests().last().expect("a request").path.clone();
    let root = root.rsplit('/').next().expect("an id").to_string();
    let partner = json!({"path": "partner", "mode": "040000", "type": "tree", "sha": elsewhere});
    fake.inject(answer(
        200,
        &[],
        json!({"sha": root, "tree": [partner], "truncated": false}),
    ));
    let sent = fake.requests().len();
    let stop = reading.folder(&head, &folder).await.expect_err("not an id");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    assert_eq!(fake.requests().len(), sent + 1, "nothing asked of it");
}

/// Finding 4: each stop names its cause.
#[tokio::test]
async fn q28_a_stop_names_its_cause() {
    let (fake, mut kept, folder, _) = synced_once().await;
    let reader = reader(&fake);
    // Another repository under the name, without the branch: not a branch gone.
    fake.lie(Lies {
        branch_gone: true,
        other_repository: true,
        ..Lies::default()
    });
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), Some(SyncStop::AnotherRepository));
    assert_eq!(did.requests, 2);
    fake.honest();
    // A branch moved elsewhere names the branch too.
    fake.inject(answer(
        301,
        &[("Location", "https://api.example.test/x")],
        json!({}),
    ));
    let did = sync(&reader, &mut kept, &folder).await;
    let stop = did.stop.expect("stopped");
    assert_eq!(stop.because, SyncStop::Failed);
    assert!(stop.detail.contains("branch"), "{}", stop.detail);
    // A 304 to a request that asked no such thing is an answer not read, not a redirect.
    for at in [1, 2] {
        let allowed = before_request(&fake, at, answer(304, &[], json!({})));
        let did = sync_with(&reader, &mut kept, &folder, TOKEN, &allowed).await;
        assert_eq!(
            did.because(),
            Some(SyncStop::AnswerNotRead),
            "at request {at}"
        );
    }
    let did = sync(&reader, &mut kept, &folder).await;
    assert_eq!(did.because(), None);
}

/// Finding 6: an answer that is not of the documented shape is not read, whatever its size.
#[tokio::test]
async fn q28_an_answer_not_of_the_documented_shape_is_not_read() {
    let (fake, _, folder, _) = synced_once().await;
    let reader = reader(&fake);
    let token = Secret::new(TOKEN);
    let mut reading = reader
        .reading(REPOSITORY, None, &token, &allow_every_request)
        .expect("a repository's name");
    let Head::At(head) = reading.head("main", None).await.expect("the head") else {
        panic!("asked without an etag");
    };
    let tree = reading
        .folder(&head, &folder)
        .await
        .expect("asked")
        .expect("there");
    let shapeless: Vec<Value> = (0..1_000).map(|_| json!({"": 0})).collect();
    fake.inject(answer(
        200,
        &[],
        json!({"sha": tree.tree_id(), "tree": shapeless, "truncated": false}),
    ));
    let stop = reading.listing(&tree).await.expect_err("no entry");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
    for body in [
        json!([1, 2, 3]),
        json!({"commit": "main"}),
        json!({"commit": {"sha": 7}}),
    ] {
        fake.inject(answer(200, &[], body));
        let stop = reading.head("main", None).await.expect_err("not a branch");
        assert_eq!(stop.because, SyncStop::AnswerNotRead);
    }
    fake.inject(answer(200, &[], json!({"id": "1296269"})));
    let stop = reading.repository().await.expect_err("not a number");
    assert_eq!(stop.because, SyncStop::AnswerNotRead);
}
