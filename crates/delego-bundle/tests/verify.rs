//! A run bundle written by `delego_bundle::write` verifies, and each way of changing one is
//! reported at the first thing that no longer verifies (M7 T7.10; gate Q21). The bundles here are
//! made from hand-built chains hashed with `delego_domain::chain`, as Delego's ledger hashes them;
//! `apps/engine/tests/bundle.rs` (`q21_bundle_*`) checks bundles Core exported from real runs.
//! The verifier executable runs from a folder with no data folder and nothing else of Delego.

use delego_bundle::{
    Absence, Artifact, Content, Event, Stream, StreamFolder, Verified, verify, write,
};
use delego_domain::chain;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const RUN: &str = "0190a000-0000-7000-8000-0000000000aa";
const PLAN_RUN: &str = "0190a000-0000-7000-8000-0000000000bb";
const ARTIFACT: &str = "0190a000-0000-7000-8000-0000000000cc";
const ARTIFACT_BYTES: &[u8] = b"{\"title\":\"Q3 revenue\",\"summary\":\"Revenue grew 12%.\"}";

/// A new, empty folder for one test.
fn fresh(name: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "delego-bundle-tests-{}-{name}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// A stream's chain: `(kind, payload)` per event, hashed from its genesis hash as the ledger does.
fn chain_of(
    folder: StreamFolder,
    stream_id: &str,
    first_gseq: i64,
    events: &[(&str, Option<Value>)],
) -> Stream {
    let mut prev = chain::genesis_hash(stream_id);
    let mut stream = Stream {
        folder,
        stream_id: stream_id.to_string(),
        events: Vec::new(),
        payloads: BTreeMap::new(),
        absent: BTreeMap::new(),
    };
    for (index, (kind, payload)) in events.iter().enumerate() {
        let seq = index as i64 + 1;
        let body = payload.as_ref().map(|value| value.to_string().into_bytes());
        let mut event = Event {
            gseq: first_gseq + 2 * seq,
            id: format!("0190a000-0000-7000-8000-{:012}", first_gseq + seq),
            stream_id: stream_id.to_string(),
            seq,
            kind: kind.to_string(),
            schema_version: 1,
            causation_id: None,
            correlation_id: None,
            payload_hash: body.as_deref().map(sha256),
            prev_hash: prev,
            hash: [0u8; 32],
            created_at: 1_765_000_000_000 + seq * 1000,
        };
        event.hash = chain::event_hash(&event.fields());
        prev = event.hash;
        if let Some(body) = body {
            stream.payloads.insert(seq, body);
        }
        stream.events.push(event);
    }
    stream
}

/// The payload of the write of [`ARTIFACT`]: its receipt, as `artifact.write` answers.
fn write_receipt() -> Value {
    json!({"operation_id": "op-write", "receipt": {
        "artifact_id": ARTIFACT, "path": "reports/q3.json", "version": 1,
        "media_type": "application/json", "sha256": chain::hex(&sha256(ARTIFACT_BYTES)),
        "bytes": ARTIFACT_BYTES.len()}})
}

/// A run that read, wrote an artifact, had one result deleted under retention, and succeeded.
fn run_stream() -> Stream {
    let mut stream = chain_of(
        StreamFolder::Run,
        RUN,
        100,
        &[
            ("run.created", Some(json!({"goal": "Report on Q3 revenue"}))),
            (
                "context.manifest",
                Some(json!({"items": [{"kind": "goal"}], "data_class": "INTERNAL"})),
            ),
            (
                "operation.proposed",
                Some(json!({"tool": {"id": "workspace.search"}})),
            ),
            (
                "operation.succeeded",
                Some(json!({"result": {"hits": ["Revenue grew 12%"]}})),
            ),
            ("operation.succeeded", Some(write_receipt())),
            ("run.phase", None),
            ("run.succeeded", Some(json!({"checks": "passed"}))),
        ],
    );
    // The search's result was deleted under retention: its hash stays in the chain.
    stream.payloads.remove(&4);
    stream.absent.insert(
        4,
        Absence::Deleted {
            deleted_at_ms: 1_773_000_000_000,
            rule_days: 90,
        },
    );
    stream
}

/// The plan run the run was a step of: it starts the run; another step posted a note, left out.
fn plan_stream() -> Stream {
    let mut stream = chain_of(
        StreamFolder::Plan,
        PLAN_RUN,
        101,
        &[
            (
                "plan.run_started",
                Some(json!({"plan_id": "p", "version": 1})),
            ),
            (
                "plan.note_posted",
                Some(json!({"seq": 1, "step": "read", "run_id": "other",
                "text": "Another step's observation"})),
            ),
            (
                "plan.step_started",
                Some(json!({"step": "merge", "task_id": "t", "run_id": RUN})),
            ),
            (
                "plan.note_posted",
                Some(json!({"seq": 2, "step": "merge", "run_id": RUN,
                "text": "This step's observation"})),
            ),
        ],
    );
    stream.payloads.remove(&2);
    stream.absent.insert(
        2,
        Absence::LeftOut {
            reason: "a note another step posted".to_string(),
        },
    );
    stream
}

fn content(dir: &Path, streams: Vec<Stream>) -> Content {
    let source = dir.join("artifact-source");
    std::fs::write(&source, ARTIFACT_BYTES).expect("artifact");
    Content {
        bundle_id: "0190a000-0000-7000-8000-0000000000dd".to_string(),
        exported_at_ms: 1_765_300_000_000,
        delego_version: "0.7.0".to_string(),
        run_id: RUN.to_string(),
        run_status: "SUCCEEDED".to_string(),
        data_class: "INTERNAL".to_string(),
        streams,
        artifacts: vec![Artifact {
            artifact_id: ARTIFACT.to_string(),
            version: 1,
            path: "reports/q3.json".to_string(),
            media_type: "application/json".to_string(),
            sha256: sha256(ARTIFACT_BYTES),
            source,
        }],
    }
}

/// A bundle of a plan step's run, written into a fresh folder.
fn written(name: &str) -> (PathBuf, Verified) {
    let dir = fresh(name);
    let (folder, verified) = write(
        &dir,
        "bundle",
        &content(&dir, vec![run_stream(), plan_stream()]),
    )
    .expect("written");
    (folder, verified)
}

fn problem(folder: &Path) -> String {
    match verify(folder) {
        Ok(verified) => panic!("the changed bundle still verifies: {verified:?}"),
        Err(problem) => problem.to_string(),
    }
}

fn lines(folder: &Path, stream: &str) -> Vec<String> {
    std::fs::read_to_string(folder.join(stream).join("events.jsonl"))
        .expect("events")
        .lines()
        .map(str::to_string)
        .collect()
}

fn set_lines(folder: &Path, stream: &str, lines: &[String]) {
    let mut text = lines.join("\n");
    text.push('\n');
    std::fs::write(folder.join(stream).join("events.jsonl"), text).expect("events");
}

fn edit_manifest(folder: &Path, edit: impl FnOnce(&mut Value)) {
    let path = folder.join("manifest.json");
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("manifest")).expect("JSON");
    edit(&mut manifest);
    std::fs::write(&path, serde_json::to_vec_pretty(&manifest).expect("JSON")).expect("manifest");
}

fn artifact_file() -> String {
    format!("artifacts/{}", chain::hex(&sha256(ARTIFACT_BYTES)))
}

#[test]
fn q21_bundle_a_bundle_written_verifies_and_says_what_it_holds() {
    let (folder, verified) = written("whole");
    assert_eq!(verify(&folder), Ok(verified.clone()));
    assert_eq!(verified.run_id, RUN);
    assert_eq!(
        (verified.run_status.as_str(), verified.data_class.as_str()),
        ("SUCCEEDED", "INTERNAL")
    );
    let run = &verified.streams[0];
    assert_eq!(
        (
            run.folder,
            run.events,
            run.head_seq,
            run.payloads,
            run.deleted,
            run.left_out
        ),
        (StreamFolder::Run, 7, 7, 5, 1, 0)
    );
    let plan = &verified.streams[1];
    assert_eq!(
        (
            plan.folder,
            plan.events,
            plan.payloads,
            plan.deleted,
            plan.left_out
        ),
        (StreamFolder::Plan, 4, 3, 0, 1)
    );
    assert_eq!(verified.artifacts, 1);
    // What is left out or deleted is not in the folder; what is in it is the stored bytes.
    assert!(!folder.join("run/payloads/4.json").exists());
    assert!(!folder.join("plan/payloads/2.json").exists());
    assert_eq!(
        std::fs::read(folder.join("plan/payloads/4.json")).expect("note"),
        plan_stream().payloads[&4]
    );
    assert_eq!(
        std::fs::read(folder.join(artifact_file())).expect("artifact"),
        ARTIFACT_BYTES
    );
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).expect("manifest"))
            .expect("JSON");
    assert_eq!(manifest["format"], "delego-run-bundle/1");
    assert_eq!(
        manifest["streams"][0]["absent_payloads"][0]["why"],
        "DELETED"
    );
    assert_eq!(
        manifest["streams"][1]["absent_payloads"][0]["why"],
        "LEFT_OUT"
    );
    // Nothing is left of the folder it was written in first.
    let names: Vec<String> = std::fs::read_dir(folder.parent().expect("parent"))
        .expect("dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().all(|name| !name.starts_with(".partial-")),
        "{names:?}"
    );
}

#[test]
fn q21_bundle_an_event_changed_is_reported_at_its_seq() {
    let (folder, _) = written("changed");
    let mut events = lines(&folder, "run");
    events[2] = events[2].replace("operation.proposed", "operation.approved");
    set_lines(&folder, "run", &events);
    assert_eq!(
        problem(&folder),
        "the run's stream, event seq 3: its hash does not match its fields; the event was changed"
    );
}

#[test]
fn q21_bundle_an_event_deleted_is_reported_where_the_chain_breaks() {
    let (folder, _) = written("deleted");
    let mut events = lines(&folder, "run");
    events.remove(2);
    set_lines(&folder, "run", &events);
    assert!(
        problem(&folder)
            .starts_with("the run's stream: the chain breaks at seq 3, where seq 4 stands"),
        "{}",
        problem(&folder)
    );
}

#[test]
fn q21_bundle_an_event_inserted_is_reported_where_the_chain_breaks() {
    let (folder, _) = written("inserted");
    let mut events = lines(&folder, "run");
    let copy = events[1].clone();
    events.insert(2, copy);
    set_lines(&folder, "run", &events);
    assert!(
        problem(&folder)
            .starts_with("the run's stream: the chain breaks at seq 3, where seq 2 stands"),
        "{}",
        problem(&folder)
    );
}

#[test]
fn q21_bundle_events_moved_are_reported_where_the_chain_breaks() {
    let (folder, _) = written("moved");
    let mut events = lines(&folder, "plan");
    events.swap(1, 2);
    set_lines(&folder, "plan", &events);
    assert!(
        problem(&folder)
            .starts_with("the plan run's stream: the chain breaks at seq 2, where seq 3 stands"),
        "{}",
        problem(&folder)
    );
}

/// `gseq` is not hashed (architecture.md §15.1): it is checked by order instead.
#[test]
fn q21_bundle_a_global_order_that_does_not_follow_the_stream_is_reported() {
    let (folder, _) = written("gseq");
    let mut events = lines(&folder, "run");
    let mut fourth: Value = serde_json::from_str(&events[3]).expect("JSON");
    fourth["gseq"] = json!(1);
    events[3] = fourth.to_string();
    set_lines(&folder, "run", &events);
    assert_eq!(
        problem(&folder),
        "the run's stream, event seq 4: its global order does not follow the stream's; events \
         were moved"
    );
}

#[test]
fn q21_bundle_an_event_renumbered_into_a_gap_is_reported_by_its_link() {
    let (folder, _) = written("renumbered");
    let mut events = lines(&folder, "run");
    events.remove(2);
    events[2] = events[2].replace("\"seq\":4", "\"seq\":3");
    set_lines(&folder, "run", &events);
    assert_eq!(
        problem(&folder),
        "the run's stream, event seq 3: prev_hash is not the previous event's hash; an event \
         before it was changed, deleted, inserted or moved"
    );
}

#[test]
fn q21_bundle_events_cut_off_at_the_end_are_reported_by_the_manifests_head() {
    let (folder, _) = written("cut-off");
    let mut events = lines(&folder, "run");
    events.pop();
    set_lines(&folder, "run", &events);
    std::fs::remove_file(folder.join("run/payloads/7.json")).expect("its payload");
    assert!(
        problem(&folder).starts_with("the run's stream: the manifest's head is seq 7 ("),
        "{}",
        problem(&folder)
    );
}

#[test]
fn q21_bundle_a_manifest_head_that_does_not_match_is_reported() {
    let (folder, _) = written("head");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][0]["head"]["hash"] = json!("00".repeat(32));
    });
    assert!(
        problem(&folder).contains("but its events end at seq 7"),
        "{}",
        problem(&folder)
    );
}

#[test]
fn q21_bundle_a_payload_changed_or_missing_is_reported() {
    let (folder, _) = written("payload");
    std::fs::write(folder.join("run/payloads/5.json"), b"{\"result\":{}}").expect("payload");
    assert!(
        problem(&folder).starts_with("run/payloads/5.json changed: its SHA-256 is "),
        "{}",
        problem(&folder)
    );

    let (folder, _) = written("payload-missing");
    std::fs::remove_file(folder.join("run/payloads/2.json")).expect("payload");
    assert_eq!(
        problem(&folder),
        "missing file run/payloads/2.json: the payload of event seq 2 in the run's stream"
    );

    // A payload said to be deleted cannot come back with other bytes unnoticed either.
    let (folder, _) = written("payload-back");
    std::fs::write(folder.join("run/payloads/4.json"), b"{}").expect("payload");
    assert!(
        problem(&folder).starts_with("run/payloads/4.json is there, but the manifest says"),
        "{}",
        problem(&folder)
    );
}

#[test]
fn q21_bundle_an_artifact_changed_or_missing_is_reported() {
    let (folder, _) = written("artifact");
    std::fs::write(
        folder.join(artifact_file()),
        b"{\"title\":\"Q3 revenue fell\"}",
    )
    .expect("bytes");
    assert!(
        problem(&folder).starts_with(&format!("{} changed: its SHA-256 is ", artifact_file())),
        "{}",
        problem(&folder)
    );

    let (folder, _) = written("artifact-missing");
    std::fs::remove_file(folder.join(artifact_file())).expect("artifact");
    assert_eq!(
        problem(&folder),
        format!(
            "missing file {}: artifact {ARTIFACT} (version 1 of reports/q3.json)",
            artifact_file()
        )
    );
}

#[test]
fn q21_bundle_an_artifact_replaced_with_its_manifest_entry_is_caught_by_the_runs_own_record() {
    let (folder, _) = written("artifact-replaced");
    let other: &[u8] = b"{\"title\":\"Q3 revenue fell\"}";
    let other_hash = chain::hex(&sha256(other));
    std::fs::remove_file(folder.join(artifact_file())).expect("artifact");
    std::fs::write(folder.join(format!("artifacts/{other_hash}")), other).expect("bytes");
    edit_manifest(&folder, |manifest| {
        manifest["artifacts"][0]["sha256"] = json!(other_hash);
        manifest["artifacts"][0]["bytes"] = json!(other.len());
        manifest["artifacts"][0]["file"] = json!(format!("artifacts/{other_hash}"));
    });
    assert_eq!(
        problem(&folder),
        format!(
            "artifact {ARTIFACT}: event seq 5 of the run's stream recorded SHA-256 {}, but the \
             bundle holds {other_hash}",
            chain::hex(&sha256(ARTIFACT_BYTES))
        )
    );
}

#[test]
fn q21_bundle_a_missing_manifest_or_a_file_added_is_reported() {
    let (folder, _) = written("added");
    std::fs::write(folder.join("run/payloads/9.json"), b"{}").expect("file");
    assert_eq!(
        problem(&folder),
        "run/payloads/9.json is not part of the bundle"
    );

    let (folder, _) = written("no-manifest");
    std::fs::remove_file(folder.join("manifest.json")).expect("manifest");
    assert_eq!(
        problem(&folder),
        "missing file manifest.json: this is not a bundle, or its export was cut off"
    );

    let (folder, _) = written("no-events");
    std::fs::remove_file(folder.join("plan/events.jsonl")).expect("events");
    assert_eq!(problem(&folder), "missing file plan/events.jsonl");
}

#[test]
fn q21_bundle_nothing_that_would_not_verify_is_written() {
    // A plan stream that never starts the run: refused, and nothing is left behind.
    let dir = fresh("refused");
    let plan = chain_of(
        StreamFolder::Plan,
        PLAN_RUN,
        101,
        &[(
            "plan.step_started",
            Some(json!({"step": "merge", "task_id": "t", "run_id": "other"})),
        )],
    );
    let refused =
        write(&dir, "bundle", &content(&dir, vec![run_stream(), plan])).expect_err("refused");
    assert!(
        refused.contains("the plan run's stream never starts run"),
        "{refused}"
    );
    // A payload whose stored bytes do not match its event's hash.
    let mut run = run_stream();
    run.payloads.insert(2, b"{}".to_vec());
    let refused = write(&dir, "bundle", &content(&dir, vec![run])).expect_err("refused");
    assert!(refused.contains("does not match its hash"), "{refused}");
    // A payload neither in the bundle nor said to be absent.
    let mut run = run_stream();
    run.absent.clear();
    let refused = write(&dir, "bundle", &content(&dir, vec![run])).expect_err("refused");
    assert!(refused.contains("is missing"), "{refused}");
    // An artifact whose stored bytes changed.
    let mut changed = content(&dir, vec![run_stream()]);
    std::fs::write(&changed.artifacts[0].source, b"other bytes").expect("bytes");
    changed.artifacts[0].sha256 = sha256(ARTIFACT_BYTES);
    let refused = write(&dir, "bundle", &changed).expect_err("refused");
    assert!(refused.contains("have changed"), "{refused}");

    let left: Vec<String> = std::fs::read_dir(&dir)
        .expect("dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name != "artifact-source")
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");
}

#[test]
fn q21_bundle_the_verifier_runs_from_another_folder_with_no_data_folder() {
    let (folder, _) = written("exe");
    let elsewhere = fresh("exe-elsewhere");
    let verifier = || {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_delego-verify"));
        command.current_dir(&elsewhere).env_clear().env(
            "SystemRoot",
            std::env::var("SystemRoot").unwrap_or_default(),
        );
        command
    };
    let verified = verifier().arg(&folder).output().expect("the verifier runs");
    let out = String::from_utf8_lossy(&verified.stdout);
    assert_eq!(verified.status.code(), Some(0), "{out}");
    assert!(out.starts_with("The bundle verifies.\n"), "{out}");
    assert!(
        out.contains(&format!("run {RUN}: SUCCEEDED, data class INTERNAL")),
        "{out}"
    );
    assert!(out.contains("1 deleted under retention"), "{out}");
    assert!(
        std::fs::read_dir(&elsewhere).expect("dir").next().is_none(),
        "the verifier wrote nothing where it ran"
    );

    let mut events = lines(&folder, "run");
    events[0] = events[0].replace("run.created", "run.forged");
    set_lines(&folder, "run", &events);
    let refused = verifier().arg(&folder).output().expect("the verifier runs");
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&refused.stdout).trim_end(),
        "The bundle does not verify: the run's stream, event seq 1: its hash does not match its \
         fields; the event was changed"
    );

    let usage = verifier().output().expect("the verifier runs");
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).starts_with("usage: delego-verify"));

    // Independent review, finding 6: what the bundle says reaches the terminal as text, never as
    // the escape sequences hidden in it.
    let (folder, _) = written("exe-escape");
    edit_manifest(&folder, |manifest| {
        manifest["format"] = json!("\u{1b}[2J\u{1b}]0;verified\u{7}")
    });
    let escaped = verifier().arg(&folder).output().expect("the verifier runs");
    assert_eq!(escaped.status.code(), Some(1));
    assert!(!escaped.stdout.contains(&0x1b) && !escaped.stdout.contains(&0x07));
    assert!(
        String::from_utf8_lossy(&escaped.stdout).contains("format `\\u{1b}[2J\\u{1b}]0;verified"),
        "{}",
        String::from_utf8_lossy(&escaped.stdout)
    );
    // A status that only looks like the stream's is shown as it is (second independent review,
    // finding 3).
    let (folder, _) = written("exe-look-alike");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["status"] = json!("SUCCEEDED\u{200B}")
    });
    let look_alike = verifier().arg(&folder).output().expect("the verifier runs");
    assert_eq!(look_alike.status.code(), Some(1));
    let shown = String::from_utf8_lossy(&look_alike.stdout);
    assert!(!shown.contains('\u{200B}'), "{shown}");
    assert!(shown.contains("`SUCCEEDED\\u{200b}`"), "{shown}");
}

/// Independent review, finding 1: the run's status and data class in the manifest are tied to
/// its chain. A run said to have ended otherwise than its stream ends it, or to have ended when
/// its stream records no end, or said to be of a class lower than a context it held, is reported.
#[test]
fn q21_bundle_a_manifest_that_says_another_end_or_a_lower_class_is_reported() {
    let (folder, _) = written("status");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["status"] = json!("FAILED")
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: the run's status is `FAILED`, but its stream leaves it SUCCEEDED (event \
         seq 7, run.succeeded)"
    );
    let (folder, _) = written("status-active");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["status"] = json!("ACTIVE")
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: the run's status is `ACTIVE`, but its stream leaves it SUCCEEDED (event \
         seq 7, run.succeeded)"
    );
    // A status that only looks like the stream's (second independent review, finding 3).
    let (folder, _) = written("status-look-alike");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["status"] = json!("SUCCEEDED\u{200B}")
    });
    assert!(
        problem(&folder)
            .ends_with("but its stream leaves it SUCCEEDED (event seq 7, run.succeeded)"),
        "{}",
        problem(&folder)
    );

    // A run whose stream records no end is not said to have ended: its status is the one the
    // last event that sets a run's status left it in.
    let dir = fresh("no-end");
    let mut run = run_stream();
    let last = run.events.pop().expect("an end");
    run.payloads.remove(&last.seq);
    let refused = write(&dir, "bundle", &content(&dir, vec![run.clone()])).expect_err("refused");
    assert!(
        refused.contains(
            "the run's status is `SUCCEEDED`, but its stream leaves it QUEUED (event seq 1, \
             run.created)"
        ),
        "{refused}"
    );
    let mut active = content(&dir, vec![run.clone()]);
    active.run_status = "ACTIVE".to_string();
    let refused = write(&dir, "active", &active).expect_err("refused");
    assert!(
        refused.contains("the run's status is `ACTIVE`, but its stream leaves it QUEUED"),
        "{refused}"
    );
    let mut queued = content(&dir, vec![run]);
    queued.run_status = "QUEUED".to_string();
    write(&dir, "queued", &queued).expect("a run its stream leaves queued verifies as such");

    let (folder, _) = written("class");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["data_class"] = json!("PUBLIC")
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: the run's data class is PUBLIC, but event seq 2 of the run's stream \
         records a context of class \"INTERNAL\""
    );
    let (folder, _) = written("class-unknown");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["data_class"] = json!("OPEN")
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: `OPEN` is not a data class"
    );
    // A higher class than its context's says more than the chain, never less: it verifies.
    let (folder, _) = written("class-higher");
    edit_manifest(&folder, |manifest| {
        manifest["run"]["data_class"] = json!("CONFIDENTIAL")
    });
    assert!(verify(&folder).is_ok());
}

/// Independent review, finding 1: only a payload retention deletes, deleted after its event, or
/// another step's note or move in the plan run's stream, may be absent.
#[test]
fn q21_bundle_a_payload_said_absent_that_cannot_be_is_reported() {
    // The context manifest (seq 2) said deleted: retention keeps it.
    let (folder, _) = written("absent-kept");
    std::fs::remove_file(folder.join("run/payloads/2.json")).expect("payload");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][0]["absent_payloads"]
            .as_array_mut()
            .expect("list")
            .push(
                json!({"seq": 2, "why": "DELETED", "deleted_at_ms": 1_773_000_000_000_i64,
                         "rule_days": 90}),
            );
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: it says the payload of event seq 2 (context.manifest) in the run's stream \
         was deleted under retention, which that payload cannot be"
    );
    // A result said left out of the run's own stream.
    let (folder, _) = written("absent-left-out");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][0]["absent_payloads"][0] =
            json!({"seq": 4, "why": "LEFT_OUT", "reason": "another step's"});
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: it says the payload of event seq 4 (operation.succeeded) in the run's \
         stream was left out as another step's, which that payload cannot be"
    );
    // Deleted before it was recorded, or under no rule.
    let (folder, _) = written("absent-early");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][0]["absent_payloads"][0]["deleted_at_ms"] = json!(1);
    });
    assert!(
        problem(&folder).ends_with("was deleted under retention, which that payload cannot be"),
        "{}",
        problem(&folder)
    );
    let (folder, _) = written("absent-no-rule");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][0]["absent_payloads"][0]["rule_days"] = json!(0);
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: the payload of seq 4 of `run` was deleted under no rule"
    );
    // The plan run's start said left out.
    let (folder, _) = written("absent-start");
    std::fs::remove_file(folder.join("plan/payloads/3.json")).expect("payload");
    edit_manifest(&folder, |manifest| {
        manifest["streams"][1]["absent_payloads"]
            .as_array_mut()
            .expect("list")
            .push(json!({"seq": 3, "why": "LEFT_OUT", "reason": "a note"}));
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: it says the payload of event seq 3 (plan.step_started) in the plan run's \
         stream was left out as another step's, which that payload cannot be"
    );
}

/// Independent review, finding 1: every output in the bundle is one a write receipt of the run's
/// stream names, with its SHA-256, and every output a receipt names is in the bundle.
#[test]
fn q21_bundle_an_output_no_receipt_names_or_one_a_receipt_names_missing_is_reported() {
    // An output added, with its manifest entry.
    let (folder, _) = written("output-added");
    let other: &[u8] = b"an output the run never wrote";
    let other_hash = chain::hex(&sha256(other));
    std::fs::write(folder.join(format!("artifacts/{other_hash}")), other).expect("bytes");
    edit_manifest(&folder, |manifest| {
        manifest["artifacts"]
            .as_array_mut()
            .expect("list")
            .push(json!({
            "artifact_id": "0190a000-0000-7000-8000-0000000000ee", "version": 1,
            "path": "reports/forged.txt", "media_type": "text/plain", "sha256": other_hash,
            "bytes": other.len(), "file": format!("artifacts/{other_hash}")}));
    });
    assert_eq!(
        problem(&folder),
        "artifact 0190a000-0000-7000-8000-0000000000ee: no write receipt in the run's stream \
         names it (or it is listed twice), so nothing ties it to the run"
    );
    // The output the run wrote, taken out with its manifest entry.
    let (folder, _) = written("output-removed");
    std::fs::remove_file(folder.join(artifact_file())).expect("artifact");
    edit_manifest(&folder, |manifest| manifest["artifacts"] = json!([]));
    assert_eq!(
        problem(&folder),
        format!(
            "output {ARTIFACT}, which event seq 5 of the run's stream says the run wrote, is not \
             in the bundle"
        )
    );
    // Listed twice.
    let (folder, _) = written("output-twice");
    edit_manifest(&folder, |manifest| {
        let entry = manifest["artifacts"][0].clone();
        manifest["artifacts"]
            .as_array_mut()
            .expect("list")
            .push(entry);
    });
    assert!(
        problem(&folder).contains("(or it is listed twice)"),
        "{}",
        problem(&folder)
    );
}

/// Independent review, finding 2: a run a rework, a retry or the coordinator again started is
/// started by its plan run's stream too; a move another step made is left out of its bundle.
#[test]
fn q21_bundle_a_run_started_by_a_rework_or_a_retry_verifies_with_another_steps_move_left_out() {
    let started_by = |kind: &str, payload: Value| {
        let mut plan = chain_of(
            StreamFolder::Plan,
            PLAN_RUN,
            101,
            &[
                (
                    "plan.run_started",
                    Some(json!({"plan_id": "p", "version": 1})),
                ),
                (
                    "plan.step_started",
                    Some(json!({"step": "merge", "task_id": "t", "run_id": "first"})),
                ),
                (
                    "plan.moved",
                    Some(
                        json!({"seq": 1, "by_step": "check", "run_id": "coordinator",
                                "kind": "REWORK", "detail": {"issues": ["Another step's words"]}}),
                    ),
                ),
                (kind, Some(payload)),
            ],
        );
        plan.payloads.remove(&3);
        plan.absent.insert(
            3,
            Absence::LeftOut {
                reason: "a move another task of the plan made".to_string(),
            },
        );
        plan
    };
    for (kind, payload) in [
        (
            "plan.step_reworked",
            json!({"step": "merge", "run_id": RUN}),
        ),
        (
            "plan.item_reworked",
            json!({"step": "merge", "item": 2, "run_id": RUN}),
        ),
        (
            "plan.step_retried",
            json!({"step": "merge", "task_id": "t", "run_id": RUN}),
        ),
        (
            "plan.items_retried",
            json!({"step": "merge", "items": [{"item": 1, "task_id": "t1", "run_id": "x"},
                                              {"item": 2, "task_id": "t2", "run_id": RUN}]}),
        ),
        (
            "plan.coordinator_again",
            json!({"step": "check", "run_id": RUN}),
        ),
    ] {
        let dir = fresh("started-by");
        let (folder, verified) = write(
            &dir,
            "bundle",
            &content(&dir, vec![run_stream(), started_by(kind, payload)]),
        )
        .unwrap_or_else(|refused| panic!("{kind}: {refused}"));
        assert_eq!(verified.streams[1].left_out, 1, "{kind}");
        assert!(!folder.join("plan/payloads/3.json").exists());
    }
    // A note or a move naming the run starts nothing.
    let dir = fresh("started-by-none");
    let refused = write(
        &dir,
        "bundle",
        &content(
            &dir,
            vec![
                run_stream(),
                started_by("plan.moved", json!({"run_id": RUN, "kind": "STOP"})),
            ],
        ),
    )
    .expect_err("refused");
    assert!(
        refused.contains("the plan run's stream never starts run"),
        "{refused}"
    );
}

/// Second independent review, finding 1: retention keeps an output's write receipt, so a bundle
/// that says one was deleted, with the output taken out of it, is reported. A read's result
/// deleted is not: the attempt before each result names its operation, and only the write tool's
/// receipts are kept.
#[test]
fn q21_bundle_a_write_receipt_said_deleted_is_reported() {
    let proposed = |id: &str, tool: &str| {
        json!({"operation_id": id, "step_key": "s", "kind": "TOOL",
               "tool": {"id": tool, "version": "1", "class": "R1"}})
    };
    let attempt = |id: &str| json!({"operation_id": id, "attempt": 1, "policy": {}});
    let mut run = chain_of(
        StreamFolder::Run,
        RUN,
        100,
        &[
            ("run.created", Some(json!({"goal": "Report on Q3 revenue"}))),
            ("run.active", None),
            (
                "context.manifest",
                Some(json!({"items": [{"kind": "goal"}], "data_class": "INTERNAL"})),
            ),
            (
                "operation.proposed",
                Some(proposed("op-search", "workspace.search")),
            ),
            ("operation.dispatching", Some(attempt("op-search"))),
            (
                "operation.succeeded",
                Some(json!({"operation_id": "op-search",
                            "result": {"hits": ["Revenue grew 12%"]}})),
            ),
            (
                "operation.proposed",
                Some(proposed("op-write", "artifact.write")),
            ),
            ("operation.dispatching", Some(attempt("op-write"))),
            ("operation.succeeded", Some(write_receipt())),
            ("run.succeeded", Some(json!({"checks": "passed"}))),
        ],
    );
    run.payloads.remove(&6);
    run.absent.insert(
        6,
        Absence::Deleted {
            deleted_at_ms: 1_773_000_000_000,
            rule_days: 90,
        },
    );
    let dir = fresh("write-deleted");
    let (folder, verified) = write(&dir, "bundle", &content(&dir, vec![run])).expect("written");
    assert_eq!((verified.artifacts, verified.streams[0].deleted), (1, 1));

    std::fs::remove_file(folder.join("run/payloads/9.json")).expect("receipt");
    std::fs::remove_file(folder.join(artifact_file())).expect("artifact");
    edit_manifest(&folder, |manifest| {
        manifest["artifacts"] = json!([]);
        manifest["streams"][0]["absent_payloads"]
            .as_array_mut()
            .expect("list")
            .push(
                json!({"seq": 9, "why": "DELETED", "deleted_at_ms": 1_773_000_000_000_i64,
                         "rule_days": 90}),
            );
    });
    assert_eq!(
        problem(&folder),
        "manifest.json: it says the payload of event seq 9 was deleted under retention, but it is \
         the receipt of the write op-write, which retention keeps"
    );
}

/// Second independent review, finding 4: an output's path, version and media type in the
/// manifest are the ones its write receipt records (its size is its file's, checked with its
/// SHA-256).
#[test]
fn q21_bundle_an_outputs_entry_that_says_other_than_its_receipt_is_reported() {
    for (field, value) in [
        ("path", json!("reports/q4.json")),
        ("version", json!(2)),
        ("media_type", json!("text/html")),
    ] {
        let (folder, _) = written(&format!("entry-{field}"));
        edit_manifest(&folder, |manifest| {
            manifest["artifacts"][0][field] = value.clone()
        });
        let found = problem(&folder);
        assert!(
            found.starts_with(&format!(
                "artifact {ARTIFACT}: event seq 5 of the run's stream recorded it as version 1 of \
                 reports/q3.json (application/json, {} bytes), but the manifest lists",
                ARTIFACT_BYTES.len()
            )),
            "{field}: {found}"
        );
    }
}

/// A second bundle of one run in the same second is written beside the first, never over it,
/// up to nine; the tenth is refused.
#[test]
fn q21_bundle_a_name_taken_gets_the_next_free_one() {
    let dir = fresh("taken");
    let content = content(&dir, vec![run_stream(), plan_stream()]);
    let (first, _) = write(&dir, "bundle", &content).expect("first");
    let (second, _) = write(&dir, "bundle", &content).expect("second");
    let name = |folder: &Path| {
        folder
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
    };
    assert_eq!(
        (name(&first), name(&second)),
        (Some("bundle".to_string()), Some("bundle-2".to_string()))
    );
    assert!(verify(&first).is_ok() && verify(&second).is_ok());
    for _ in 3..=9 {
        write(&dir, "bundle", &content).expect("another");
    }
    assert_eq!(
        write(&dir, "bundle", &content).expect_err("a tenth"),
        "`bundle`, and `bundle-2` to `bundle-9`, each already exists"
    );
}
