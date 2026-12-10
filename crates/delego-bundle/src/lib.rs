//! Run bundles (M7 T7.10; architecture.md §15.1; gate Q21): one run's proof, exported to a
//! folder, and the check anyone can run on it with nothing else of Delego.
//!
//! A bundle is a folder (`docs/bundle.md` gives the procedure to check one by hand):
//!
//! - `manifest.json`: what the bundle is (`delego-run-bundle/1`), which run, its status and data
//!   class, when and by which Delego it was exported, each stream's head (its last event's `seq`
//!   and `hash`), which payloads are not in the bundle and why, and the artifacts with their
//!   SHA-256. Written last: a folder without it was cut off.
//! - `run/events.jsonl`: the run's events, one JSON object per line, in `seq` order, with every
//!   field the chain's hash covers plus `gseq` and `hash`. `plan/events.jsonl` likewise when the
//!   run was a plan step: the plan run's own stream.
//! - `run/payloads/<seq>.json`: the payload event `seq` carried, byte for byte as Delego stored it.
//!   A payload deleted under retention (T7.9), or a note another step of the plan posted or a move
//!   another step made (Silviu, 9 and 10 Dec 2026), is not there; the manifest says which and why,
//!   and its hash stays in the chain.
//! - `artifacts/<sha256>`: each output the run's write receipts name, named by the SHA-256 of its
//!   bytes.
//!
//! [`verify`] reports the first thing that does not verify, in this order: the manifest; each
//! stream's chain from its genesis hash (an event changed, deleted, inserted or moved); the
//! stream's head against the manifest's (events cut off at the end); each payload against the
//! hash its event recorded, and each absent one against what may be absent; that the plan run's
//! stream starts the run; the run's status and data class against its chain; each artifact
//! against its SHA-256 and against the write receipt that names it, and every output a receipt
//! names against the bundle; any file the bundle does not account for.
//!
//! Only what the chain records ties the manifest down (independent review, finding 1): which
//! payloads may be absent (only those retention deletes, or another step's notes and moves), the
//! run's end, the least data class its context held, and the outputs it wrote. The chain is
//! tamper-evident, not tamper-proof (ADR-024): someone who rewrites a bundle whole can make it
//! verify, which only a head kept elsewhere reveals (`ctl events verify <run> --head <bundle>`).

use delego_domain::DataClass;
use delego_domain::chain::{self, ChainFields};
use delego_domain::outputs::{OUTPUT_WRITE_TOOL, WrittenOutput, written_output};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// What a bundle's manifest says it is.
pub const FORMAT: &str = "delego-run-bundle/1";
/// The manifest's file name; written last.
pub const MANIFEST: &str = "manifest.json";
/// A stream's events, in its folder.
pub const EVENTS: &str = "events.jsonl";
/// A stream's payloads, a folder in its folder.
pub const PAYLOADS: &str = "payloads";
/// The artifacts' folder.
pub const ARTIFACTS: &str = "artifacts";
/// The start of a bundle folder's name until its manifest is written.
pub const PARTIAL_PREFIX: &str = ".partial-";
/// The kinds of the run's events whose payloads retention deletes (`delego_ledger::retention`):
/// what a model or a tool answered, the agent's questions and the person's answers.
const DELETED_RUN_KINDS: [&str; 3] = ["operation.succeeded", "run.input_provided", "run.waiting"];
/// The kinds of the plan run's events whose payloads retention deletes: its notes.
const DELETED_PLAN_KINDS: [&str; 1] = ["plan.note_posted"];
/// The kinds of the plan run's events another step's payload of which a step's bundle leaves out.
const LEFT_OUT_PLAN_KINDS: [&str; 2] = ["plan.note_posted", "plan.moved"];
/// The kinds of the plan run's events that start a run of a step (M6): the payload names the run
/// as `run_id`, or, for items retried (`plan.items_retried`) only, as an item's `run_id`.
const PLAN_START_KINDS: [&str; 7] = [
    "plan.step_started",
    "plan.item_started",
    "plan.step_retried",
    "plan.items_retried",
    "plan.step_reworked",
    "plan.item_reworked",
    "plan.coordinator_again",
];
/// The run's events that set its status, and the status each leaves it in. Every change of a
/// run's status appends one of them in the same transaction (`delego_ledger::runs`, the only
/// writer of a run's status), so the last one is the run's status.
const RUN_STATUS_EVENTS: [(&str, &str); 9] = [
    ("run.created", "QUEUED"),
    ("run.requeued", "QUEUED"),
    ("run.input_provided", "QUEUED"),
    ("run.active", "ACTIVE"),
    ("run.waiting", "WAITING"),
    ("run.succeeded", "SUCCEEDED"),
    ("run.failed", "FAILED"),
    ("run.cancelled", "CANCELLED"),
    ("run.expired", "EXPIRED"),
];
/// The run's events that start or end an attempt at an operation without its result; each
/// payload names the operation as `operation_id`, and retention never deletes them. A run's one
/// worker carries one operation at a time, so an `operation.succeeded` is the result of the
/// operation the last of these before it names.
const ATTEMPT_KINDS: [&str; 3] = [
    "operation.dispatching",
    "attempt.started",
    "operation.unknown",
];
/// What the manifest tells whoever opens it.
const ABOUT: &str = "One Delego run's proof. Check it with delego-verify.exe, installed beside \
                     Delego, or by the procedure in Delego's docs/bundle.md.";

/// A stream of the bundle, by its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StreamFolder {
    /// The run's own stream.
    Run,
    /// The plan run's stream, when the run was a plan step.
    Plan,
}

impl StreamFolder {
    pub fn name(self) -> &'static str {
        match self {
            StreamFolder::Run => "run",
            StreamFolder::Plan => "plan",
        }
    }

    fn parse(text: &str) -> Option<StreamFolder> {
        match text {
            "run" => Some(StreamFolder::Run),
            "plan" => Some(StreamFolder::Plan),
            _ => None,
        }
    }

    /// How a report names the stream.
    pub fn words(self) -> &'static str {
        match self {
            StreamFolder::Run => "the run's stream",
            StreamFolder::Plan => "the plan run's stream",
        }
    }
}

/// One event, as `events.jsonl` holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub gseq: i64,
    pub id: String,
    pub stream_id: String,
    pub seq: i64,
    pub kind: String,
    pub schema_version: i64,
    pub causation_id: Option<String>,
    pub correlation_id: Option<String>,
    pub payload_hash: Option<[u8; 32]>,
    pub prev_hash: [u8; 32],
    pub hash: [u8; 32],
    pub created_at: i64,
}

const EVENT_FIELDS: [&str; 12] = [
    "causation_id",
    "correlation_id",
    "created_at",
    "gseq",
    "hash",
    "id",
    "kind",
    "payload_hash",
    "prev_hash",
    "schema_version",
    "seq",
    "stream_id",
];

impl Event {
    /// The fields the chain's hash covers.
    pub fn fields(&self) -> ChainFields<'_> {
        ChainFields {
            id: &self.id,
            stream_id: &self.stream_id,
            seq: self.seq,
            kind: &self.kind,
            schema_version: self.schema_version,
            causation_id: self.causation_id.as_deref(),
            correlation_id: self.correlation_id.as_deref(),
            payload_hash: self.payload_hash.as_ref().map(|hash| hash.as_slice()),
            prev_hash: &self.prev_hash,
            created_at: self.created_at,
        }
    }

    /// One line of `events.jsonl`.
    pub fn to_line(&self) -> String {
        json!({
            "gseq": self.gseq,
            "id": self.id,
            "stream_id": self.stream_id,
            "seq": self.seq,
            "kind": self.kind,
            "schema_version": self.schema_version,
            "causation_id": self.causation_id,
            "correlation_id": self.correlation_id,
            "payload_hash": self.payload_hash.map(|hash| chain::hex(&hash)),
            "prev_hash": chain::hex(&self.prev_hash),
            "hash": chain::hex(&self.hash),
            "created_at": self.created_at,
        })
        .to_string()
    }

    /// Reads one line of `events.jsonl`: an object with exactly the event's fields.
    pub fn from_line(line: &str) -> Result<Event, String> {
        let value: Value = serde_json::from_str(line).map_err(|e| format!("not JSON: {e}"))?;
        let object = value.as_object().ok_or("not a JSON object")?;
        if let Some(unknown) = object
            .keys()
            .find(|key| !EVENT_FIELDS.contains(&key.as_str()))
        {
            return Err(format!("an unknown field `{unknown}`"));
        }
        Ok(Event {
            gseq: integer(object, "gseq")?,
            id: text(object, "id")?,
            stream_id: text(object, "stream_id")?,
            seq: integer(object, "seq")?,
            kind: text(object, "kind")?,
            schema_version: integer(object, "schema_version")?,
            causation_id: optional_text(object, "causation_id")?,
            correlation_id: optional_text(object, "correlation_id")?,
            payload_hash: match object.get("payload_hash") {
                Some(Value::Null) => None,
                Some(_) => Some(hash_field(object, "payload_hash")?),
                None => return Err("no `payload_hash`".to_string()),
            },
            prev_hash: hash_field(object, "prev_hash")?,
            hash: hash_field(object, "hash")?,
            created_at: integer(object, "created_at")?,
        })
    }
}

fn integer(object: &Map<String, Value>, key: &str) -> Result<i64, String> {
    object
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("`{key}` is missing or not an integer"))
}

fn text(object: &Map<String, Value>, key: &str) -> Result<String, String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("`{key}` is missing or not a string"))
}

fn optional_text(object: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match object.get(key) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(format!("`{key}` is missing or not a string or null")),
    }
}

fn hash_field(object: &Map<String, Value>, key: &str) -> Result<[u8; 32], String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .and_then(parse_hash)
        .ok_or_else(|| format!("`{key}` is missing or not 64 lowercase hexadecimal digits"))
}

/// 64 lowercase hexadecimal digits as 32 bytes.
pub fn parse_hash(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    if digits.len() != 64 {
        return None;
    }
    let value = |digit: u8| match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (index, pair) in digits.chunks(2).enumerate() {
        out[index] = (value(pair[0])? << 4) | value(pair[1])?;
    }
    Some(out)
}

/// Why a payload of the chain is not in the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Absence {
    /// Deleted under retention (M7 T7.9): when, under which rule.
    Deleted { deleted_at_ms: i64, rule_days: i64 },
    /// Not the run's own content: a note another step of its plan posted or a move it made.
    LeftOut { reason: String },
}

/// One stream, as the exporter hands it over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub folder: StreamFolder,
    pub stream_id: String,
    /// In `seq` order.
    pub events: Vec<Event>,
    /// The payloads in the bundle, by their event's `seq`: the stored bytes.
    pub payloads: BTreeMap<i64, Vec<u8>>,
    /// The payloads of the chain that are not, by their event's `seq`.
    pub absent: BTreeMap<i64, Absence>,
}

/// An artifact the run produced, and where its bytes are now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub artifact_id: String,
    pub version: i64,
    /// Its path among the workspace's artifacts (`reports/q3.json`).
    pub path: String,
    pub media_type: String,
    pub sha256: [u8; 32],
    /// The file its bytes are copied from.
    pub source: PathBuf,
}

/// Everything a bundle holds, as the exporter hands it over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub bundle_id: String,
    pub exported_at_ms: i64,
    pub delego_version: String,
    pub run_id: String,
    pub run_status: String,
    pub data_class: String,
    /// The run's stream first; the plan run's, if the run was a plan step.
    pub streams: Vec<Stream>,
    pub artifacts: Vec<Artifact>,
}

/// What a bundle that verifies holds, stream by stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamSummary {
    pub folder: StreamFolder,
    pub stream_id: String,
    pub events: u64,
    pub head_seq: i64,
    pub head_hash: String,
    /// Payloads in the bundle.
    pub payloads: u64,
    /// Payloads deleted under retention.
    pub deleted: u64,
    /// Payloads left out: other steps' notes and moves.
    pub left_out: u64,
}

/// A bundle that verifies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    pub bundle_id: String,
    pub run_id: String,
    pub run_status: String,
    pub data_class: String,
    pub exported_at_ms: i64,
    pub delego_version: String,
    pub streams: Vec<StreamSummary>,
    /// Outputs in the bundle: each matches its SHA-256 and the run's write receipt that names it,
    /// and every output a write receipt names is one of them.
    pub artifacts: u64,
}

/// The first thing in a bundle that does not verify.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem(pub String);

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn problem(text: impl Into<String>) -> Problem {
    Problem(text.into())
}

// ---- Writing ----

/// Writes `content` as a new bundle in `parent`, named `name`, or `<name>-2` to `<name>-9` when
/// that name is taken (two exports of one run in one second). It is written first as
/// `.partial-<name>`, its manifest last, then checked with [`verify`], and only then renamed. A
/// bundle that would not verify, or that cannot be renamed, is removed, so a folder of that name
/// is always a whole bundle that verified when it was written. Its errors name files relative to
/// `parent`, never a full path (independent review, finding 4): they reach the window.
pub fn write(parent: &Path, name: &str, content: &Content) -> Result<(PathBuf, Verified), String> {
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain {
        return Err(format!("`{name}` is not a bundle folder's name"));
    }
    for n in 1..=9 {
        let candidate = if n == 1 {
            name.to_string()
        } else {
            format!("{name}-{n}")
        };
        let taken = parent.join(&candidate).exists()
            || parent.join(format!("{PARTIAL_PREFIX}{candidate}")).exists();
        if !taken {
            return write_named(parent, &candidate, content);
        }
    }
    Err(format!(
        "`{name}`, and `{name}-2` to `{name}-9`, each already exists"
    ))
}

fn write_named(
    parent: &Path,
    name: &str,
    content: &Content,
) -> Result<(PathBuf, Verified), String> {
    let folder = parent.join(name);
    if folder.exists() {
        return Err(format!("`{name}` already exists"));
    }
    let partial_name = format!("{PARTIAL_PREFIX}{name}");
    let partial = parent.join(&partial_name);
    std::fs::create_dir(&partial).map_err(|e| format!("{partial_name}: {e}"))?;
    let written = write_into(&partial, content).and_then(|()| {
        verify(&partial).map_err(|problem| format!("the bundle written does not verify: {problem}"))
    });
    let verified = match written {
        Ok(verified) => verified,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(error);
        }
    };
    finish(&partial, &folder).map_err(|e| format!("{name}: {e}"))?;
    Ok((folder, verified))
}

/// Renames the bundle written as `partial` to `folder`; when it cannot, removes `partial`, so
/// nothing but a whole bundle is left (independent review, finding 7).
fn finish(partial: &Path, folder: &Path) -> std::io::Result<()> {
    std::fs::rename(partial, folder).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(partial);
    })
}

fn write_into(folder: &Path, content: &Content) -> Result<(), String> {
    for stream in &content.streams {
        accounted_for(stream)?;
        let name = stream.folder.name();
        std::fs::create_dir_all(folder.join(name).join(PAYLOADS)).map_err(io(name))?;
        let mut lines = String::new();
        for event in &stream.events {
            lines.push_str(&event.to_line());
            lines.push('\n');
        }
        write_new(folder, &format!("{name}/{EVENTS}"), lines.as_bytes())?;
        for (seq, body) in &stream.payloads {
            write_new(folder, &format!("{name}/{PAYLOADS}/{seq}.json"), body)?;
        }
    }
    let mut copied = BTreeSet::new();
    for artifact in &content.artifacts {
        if !copied.insert(artifact.sha256) {
            continue;
        }
        let sha256 = copy_hashed(&artifact.source, folder, artifact)?;
        if sha256 != artifact.sha256 {
            return Err(format!(
                "the stored bytes of artifact {} have changed; no bundle is written",
                artifact.artifact_id
            ));
        }
    }
    let manifest =
        serde_json::to_vec_pretty(&manifest_of(folder, content)?).map_err(|e| e.to_string())?;
    write_new(folder, MANIFEST, &manifest)
}

/// Each payload of the chain is in the bundle, with the bytes its event's hash names, or said to
/// be absent; nothing else is.
fn accounted_for(stream: &Stream) -> Result<(), String> {
    let carried: BTreeMap<i64, [u8; 32]> = stream
        .events
        .iter()
        .filter_map(|event| event.payload_hash.map(|hash| (event.seq, hash)))
        .collect();
    for (seq, hash) in &carried {
        match (stream.payloads.get(seq), stream.absent.contains_key(seq)) {
            (Some(body), false) if Sha256::digest(body).as_slice() == hash.as_slice() => {}
            (Some(_), false) => {
                return Err(format!(
                    "the stored payload of event seq {seq} in {} does not match its hash",
                    stream.folder.words()
                ));
            }
            (None, true) => {}
            (Some(_), true) => {
                return Err(format!(
                    "the payload of event seq {seq} is both in the bundle and absent"
                ));
            }
            (None, false) => {
                return Err(format!(
                    "the payload of event seq {seq} in {} is missing",
                    stream.folder.words()
                ));
            }
        }
    }
    if let Some(seq) = stream
        .payloads
        .keys()
        .chain(stream.absent.keys())
        .find(|seq| !carried.contains_key(seq))
    {
        return Err(format!("event seq {seq} carries no payload"));
    }
    Ok(())
}

fn manifest_of(folder: &Path, content: &Content) -> Result<Value, String> {
    let streams: Vec<Value> = content
        .streams
        .iter()
        .map(|stream| {
            let head = stream
                .events
                .last()
                .ok_or_else(|| format!("{} has no event", stream.folder.words()))?;
            let absent: Vec<Value> = stream
                .absent
                .iter()
                .map(|(seq, absence)| match absence {
                    Absence::Deleted {
                        deleted_at_ms,
                        rule_days,
                    } => json!({"seq": seq, "why": "DELETED", "deleted_at_ms": deleted_at_ms,
                                "rule_days": rule_days}),
                    Absence::LeftOut { reason } => {
                        json!({"seq": seq, "why": "LEFT_OUT", "reason": reason})
                    }
                })
                .collect();
            Ok(json!({
                "folder": stream.folder.name(),
                "stream_id": stream.stream_id,
                "head": {"seq": head.seq, "hash": chain::hex(&head.hash)},
                "absent_payloads": absent,
            }))
        })
        .collect::<Result<_, String>>()?;
    let mut listed = BTreeSet::new();
    let mut artifacts = Vec::new();
    for artifact in &content.artifacts {
        let sha256 = chain::hex(&artifact.sha256);
        let file = format!("{ARTIFACTS}/{sha256}");
        let bytes = std::fs::metadata(folder.join(&file))
            .map_err(io(&file))?
            .len();
        if listed.insert(artifact.artifact_id.clone()) {
            artifacts.push(json!({
                "artifact_id": artifact.artifact_id,
                "version": artifact.version,
                "path": artifact.path,
                "media_type": artifact.media_type,
                "sha256": sha256,
                "bytes": bytes,
                "file": file,
            }));
        }
    }
    Ok(json!({
        "format": FORMAT,
        "about": ABOUT,
        "bundle_id": content.bundle_id,
        "exported_at_ms": content.exported_at_ms,
        "delego_version": content.delego_version,
        "run": {"run_id": content.run_id, "status": content.run_status,
                "data_class": content.data_class},
        "streams": streams,
        "artifacts": artifacts,
    }))
}

/// An I/O error, naming the file by its place in the bundle (`what`), never by a full path.
fn io(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |error| format!("{what}: {error}")
}

/// Writes the new file `relative` of the bundle in `folder` and syncs it.
fn write_new(folder: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let path = folder.join(relative);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(io(relative))?;
    file.write_all(bytes).map_err(io(relative))?;
    file.sync_all().map_err(io(relative))
}

/// Copies `artifact`'s stored bytes to the new file `artifacts/<sha256>` of the bundle in
/// `folder`, hashing what it copies, and syncs it. Its errors name the artifact, not where Delego
/// stores it.
fn copy_hashed(source: &Path, folder: &Path, artifact: &Artifact) -> Result<[u8; 32], String> {
    let stored = format!("the stored bytes of artifact {}", artifact.artifact_id);
    let relative = format!("{ARTIFACTS}/{}", chain::hex(&artifact.sha256));
    let mut from = std::fs::File::open(source).map_err(io(&stored))?;
    std::fs::create_dir_all(folder.join(ARTIFACTS)).map_err(io(ARTIFACTS))?;
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(folder.join(&relative))
        .map_err(io(&relative))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = from.read(&mut buffer).map_err(io(&stored))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        to.write_all(&buffer[..read]).map_err(io(&relative))?;
    }
    to.sync_all().map_err(io(&relative))?;
    Ok(hasher.finalize().into())
}

// ---- Checking ----

/// Why the manifest says a payload is absent.
enum Why {
    Deleted { deleted_at_ms: i64 },
    LeftOut,
}

/// What the manifest says of one stream.
struct ListedStream {
    folder: StreamFolder,
    stream_id: String,
    head_seq: i64,
    head_hash: [u8; 32],
    absent: BTreeMap<i64, Why>,
}

/// What the manifest says of one artifact.
struct ListedArtifact {
    artifact_id: String,
    version: i64,
    path: String,
    media_type: String,
    sha256: [u8; 32],
    bytes: u64,
    file: String,
}

struct Manifest {
    bundle_id: String,
    exported_at_ms: i64,
    delego_version: String,
    run_id: String,
    run_status: String,
    data_class: String,
    streams: Vec<ListedStream>,
    artifacts: Vec<ListedArtifact>,
}

fn in_manifest(text: String) -> Problem {
    problem(format!("{MANIFEST}: {text}"))
}

fn read_manifest(folder: &Path) -> Result<Manifest, Problem> {
    let path = folder.join(MANIFEST);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(problem(format!(
                "missing file {MANIFEST}: this is not a bundle, or its export was cut off"
            )));
        }
        Err(error) => return Err(problem(format!("{MANIFEST}: {error}"))),
    };
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| in_manifest(format!("not JSON: {e}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| in_manifest("not a JSON object".to_string()))?;
    let format = text(object, "format").map_err(in_manifest)?;
    if format != FORMAT {
        return Err(in_manifest(format!(
            "format `{format}` is not `{FORMAT}`, the one this verifier checks"
        )));
    }
    let run = object
        .get("run")
        .and_then(Value::as_object)
        .ok_or_else(|| in_manifest("`run` is missing or not an object".to_string()))?;
    let run_id = text(run, "run_id").map_err(in_manifest)?;
    let streams = object
        .get("streams")
        .and_then(Value::as_array)
        .ok_or_else(|| in_manifest("`streams` is missing or not a list".to_string()))?
        .iter()
        .map(listed_stream)
        .collect::<Result<Vec<_>, String>>()
        .map_err(in_manifest)?;
    let order: Vec<StreamFolder> = streams.iter().map(|stream| stream.folder).collect();
    if order != [StreamFolder::Run] && order != [StreamFolder::Run, StreamFolder::Plan] {
        return Err(in_manifest(
            "`streams` is not the run's stream, and the plan run's after it".to_string(),
        ));
    }
    if streams[0].stream_id != run_id {
        return Err(in_manifest(format!(
            "the run's stream is `{}`, not the run `{run_id}`",
            streams[0].stream_id
        )));
    }
    let artifacts = object
        .get("artifacts")
        .and_then(Value::as_array)
        .ok_or_else(|| in_manifest("`artifacts` is missing or not a list".to_string()))?
        .iter()
        .map(listed_artifact)
        .collect::<Result<Vec<_>, String>>()
        .map_err(in_manifest)?;
    Ok(Manifest {
        bundle_id: text(object, "bundle_id").map_err(in_manifest)?,
        exported_at_ms: integer(object, "exported_at_ms").map_err(in_manifest)?,
        delego_version: text(object, "delego_version").map_err(in_manifest)?,
        run_status: text(run, "status").map_err(in_manifest)?,
        data_class: text(run, "data_class").map_err(in_manifest)?,
        run_id,
        streams,
        artifacts,
    })
}

fn listed_stream(value: &Value) -> Result<ListedStream, String> {
    let object = value.as_object().ok_or("a stream is not an object")?;
    let name = text(object, "folder")?;
    let folder = StreamFolder::parse(&name)
        .ok_or_else(|| format!("a stream's folder `{name}` is neither `run` nor `plan`"))?;
    let head = object
        .get("head")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("the `{name}` stream's `head` is missing"))?;
    let mut absent = BTreeMap::new();
    for entry in object
        .get("absent_payloads")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("the `{name}` stream's `absent_payloads` is not a list"))?
    {
        let entry = entry
            .as_object()
            .ok_or_else(|| format!("an absent payload of `{name}` is not an object"))?;
        let seq = integer(entry, "seq")?;
        let why = match text(entry, "why")?.as_str() {
            "DELETED" => {
                if integer(entry, "rule_days")? < 1 {
                    return Err(format!(
                        "the payload of seq {seq} of `{name}` was deleted under no rule"
                    ));
                }
                Why::Deleted {
                    deleted_at_ms: integer(entry, "deleted_at_ms")?,
                }
            }
            "LEFT_OUT" => {
                text(entry, "reason")?;
                Why::LeftOut
            }
            other => return Err(format!("`{other}` is not why a payload is absent")),
        };
        if absent.insert(seq, why).is_some() {
            return Err(format!(
                "the payload of seq {seq} of `{name}` is listed twice"
            ));
        }
    }
    Ok(ListedStream {
        folder,
        stream_id: text(object, "stream_id")?,
        head_seq: integer(head, "seq")?,
        head_hash: hash_field(head, "hash")?,
        absent,
    })
}

fn listed_artifact(value: &Value) -> Result<ListedArtifact, String> {
    let object = value.as_object().ok_or("an artifact is not an object")?;
    let bytes = integer(object, "bytes")?;
    Ok(ListedArtifact {
        artifact_id: text(object, "artifact_id")?,
        version: integer(object, "version")?,
        path: text(object, "path")?,
        media_type: text(object, "media_type")?,
        sha256: hash_field(object, "sha256")?,
        bytes: u64::try_from(bytes).map_err(|_| "an artifact's `bytes` is negative")?,
        file: text(object, "file")?,
    })
}

fn sha256_of_file(path: &Path) -> std::io::Result<([u8; 32], u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((hasher.finalize().into(), bytes));
        }
        hasher.update(&buffer[..read]);
        bytes += read as u64;
    }
}

/// A file the manifest needs, read whole; a missing one is reported as such.
fn needed(folder: &Path, relative: &str) -> Result<Vec<u8>, Problem> {
    std::fs::read(folder.join(relative)).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            problem(format!("missing file {relative}"))
        } else {
            problem(format!("{relative}: {error}"))
        }
    })
}

/// A payload in the bundle, with its event's kind.
struct Included {
    kind: String,
    value: Value,
}

/// One stream, checked.
struct Checked {
    summary: StreamSummary,
    /// The `seq` of every payload in the bundle.
    present: Vec<i64>,
    /// The payloads in the bundle that are JSON, by their event's `seq`.
    included: BTreeMap<i64, Included>,
    /// Every event's kind, in `seq` order (from 1).
    kinds: Vec<String>,
    /// The `seq` of each payload said deleted under retention.
    deleted: BTreeSet<i64>,
    /// The status the stream's last status event leaves the run in (`RUN_STATUS_EVENTS`), with
    /// that event's `seq` and kind.
    status: Option<(&'static str, i64, String)>,
}

/// Whether a payload of an event of `kind` in `folder` may be absent for `why`: only what
/// retention deletes, after the event, or another step's note or move in the plan run's stream.
fn may_be_absent(folder: StreamFolder, kind: &str, created_at: i64, why: &Why) -> bool {
    match (why, folder) {
        (Why::Deleted { deleted_at_ms }, StreamFolder::Run) => {
            DELETED_RUN_KINDS.contains(&kind) && *deleted_at_ms >= created_at
        }
        (Why::Deleted { deleted_at_ms }, StreamFolder::Plan) => {
            DELETED_PLAN_KINDS.contains(&kind) && *deleted_at_ms >= created_at
        }
        (Why::LeftOut, StreamFolder::Plan) => LEFT_OUT_PLAN_KINDS.contains(&kind),
        (Why::LeftOut, StreamFolder::Run) => false,
    }
}

/// Checks one stream's chain from its genesis hash, its head against the manifest's, and its
/// payloads against their events' hashes, or against what may be absent.
fn check_stream(folder: &Path, listed: &ListedStream) -> Result<Checked, Problem> {
    let name = listed.folder.name();
    let words = listed.folder.words();
    let events_file = format!("{name}/{EVENTS}");
    let bytes = needed(folder, &events_file)?;
    let lines = String::from_utf8(bytes)
        .map_err(|_| problem(format!("{events_file} is not UTF-8 text")))?;
    let mut events = Vec::new();
    for (index, line) in lines.lines().enumerate() {
        let event = Event::from_line(line).map_err(|reason| {
            problem(format!(
                "{events_file} line {} is not an event: {reason}",
                index + 1
            ))
        })?;
        events.push(event);
    }
    let mut expected_prev = chain::genesis_hash(&listed.stream_id);
    let mut last_gseq = i64::MIN;
    for (index, event) in events.iter().enumerate() {
        let expected_seq = index as i64 + 1;
        if event.stream_id != listed.stream_id {
            return Err(problem(format!(
                "{words}, line {}: event seq {} belongs to stream `{}`, not `{}`",
                index + 1,
                event.seq,
                event.stream_id,
                listed.stream_id
            )));
        }
        if event.seq != expected_seq {
            return Err(problem(format!(
                "{words}: the chain breaks at seq {expected_seq}, where seq {} stands; an event \
                 was deleted, inserted or moved",
                event.seq
            )));
        }
        if event.gseq <= last_gseq {
            return Err(problem(format!(
                "{words}, event seq {}: its global order does not follow the stream's; events \
                 were moved",
                event.seq
            )));
        }
        if event.prev_hash != expected_prev {
            return Err(problem(format!(
                "{words}, event seq {}: prev_hash is not the previous event's hash; an event \
                 before it was changed, deleted, inserted or moved",
                event.seq
            )));
        }
        if event.hash != chain::event_hash(&event.fields()) {
            return Err(problem(format!(
                "{words}, event seq {}: its hash does not match its fields; the event was changed",
                event.seq
            )));
        }
        expected_prev = event.hash;
        last_gseq = event.gseq;
    }
    let Some(last) = events.last() else {
        return Err(problem(format!("{events_file} holds no event")));
    };
    if (last.seq, last.hash) != (listed.head_seq, listed.head_hash) {
        return Err(problem(format!(
            "{words}: the manifest's head is seq {} ({}), but its events end at seq {} ({}); \
             events were cut off or added at the end",
            listed.head_seq,
            chain::hex(&listed.head_hash),
            last.seq,
            chain::hex(&last.hash)
        )));
    }

    let mut summary = StreamSummary {
        folder: listed.folder,
        stream_id: listed.stream_id.clone(),
        events: events.len() as u64,
        head_seq: last.seq,
        head_hash: chain::hex(&last.hash),
        payloads: 0,
        deleted: 0,
        left_out: 0,
    };
    let mut included = BTreeMap::new();
    let mut present = Vec::new();
    let mut deleted = BTreeSet::new();
    for event in &events {
        let Some(recorded) = event.payload_hash else {
            continue;
        };
        let file = format!("{name}/{PAYLOADS}/{}.json", event.seq);
        let there = folder.join(&file).exists();
        match listed.absent.get(&event.seq) {
            Some(why) => {
                if there {
                    return Err(problem(format!(
                        "{file} is there, but the manifest says the payload of event seq {} is \
                         not in the bundle",
                        event.seq
                    )));
                }
                if !may_be_absent(listed.folder, &event.kind, event.created_at, why) {
                    let said = match why {
                        Why::Deleted { .. } => "deleted under retention",
                        Why::LeftOut => "left out as another step's",
                    };
                    return Err(in_manifest(format!(
                        "it says the payload of event seq {} ({}) in {words} was {said}, which \
                         that payload cannot be",
                        event.seq, event.kind
                    )));
                }
                match why {
                    Why::Deleted { .. } => {
                        summary.deleted += 1;
                        deleted.insert(event.seq);
                    }
                    Why::LeftOut => summary.left_out += 1,
                }
            }
            None => {
                let body = needed(folder, &file).map_err(|missing| {
                    problem(format!(
                        "{missing}: the payload of event seq {} in {words}",
                        event.seq
                    ))
                })?;
                let actual: [u8; 32] = Sha256::digest(&body).into();
                if actual != recorded {
                    return Err(problem(format!(
                        "{file} changed: its SHA-256 is {}, and event seq {} recorded {}",
                        chain::hex(&actual),
                        event.seq,
                        chain::hex(&recorded)
                    )));
                }
                summary.payloads += 1;
                present.push(event.seq);
                if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                    let kind = event.kind.clone();
                    included.insert(event.seq, Included { kind, value });
                }
            }
        }
    }
    let carried: BTreeSet<i64> = events
        .iter()
        .filter(|event| event.payload_hash.is_some())
        .map(|event| event.seq)
        .collect();
    if let Some(seq) = listed.absent.keys().find(|seq| !carried.contains(seq)) {
        return Err(in_manifest(format!(
            "it lists the payload of event seq {seq} in {words} as absent, but that event carries \
             no payload"
        )));
    }
    let status = events.iter().rev().find_map(|event| {
        RUN_STATUS_EVENTS
            .iter()
            .find(|(kind, _)| *kind == event.kind)
            .map(|(_, status)| (*status, event.seq, event.kind.clone()))
    });
    Ok(Checked {
        summary,
        present,
        included,
        kinds: events.iter().map(|event| event.kind.clone()).collect(),
        deleted,
        status,
    })
}

/// Whether the plan run's event payload `included` starts `run`: an event of a start kind whose
/// payload names it, or, for items retried, one of whose items does.
fn starts(included: &Included, run: &str) -> bool {
    let names = |value: &Value| value.get("run_id").and_then(Value::as_str) == Some(run);
    match included.kind.as_str() {
        "plan.items_retried" => included
            .value
            .get("items")
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(names)),
        kind => PLAN_START_KINDS.contains(&kind) && names(&included.value),
    }
}

/// The run's status and data class, as the manifest says them, against its chain: a run said to
/// have ended ends there, with that status, and one whose chain records an end is said to have
/// ended so; its data class is at least the class of every context its chain records.
fn check_run_against_chain(manifest: &Manifest, run: &Checked) -> Result<(), Problem> {
    let status = manifest.run_status.as_str();
    match &run.status {
        Some((recorded, _, _)) if *recorded == status => {}
        Some((recorded, seq, kind)) => {
            return Err(in_manifest(format!(
                "the run's status is `{status}`, but its stream leaves it {recorded} (event seq \
                 {seq}, {kind})"
            )));
        }
        None => {
            return Err(in_manifest(
                "the run's stream records no status of the run".to_string(),
            ));
        }
    }
    let class = DataClass::parse(&manifest.data_class)
        .ok_or_else(|| in_manifest(format!("`{}` is not a data class", manifest.data_class)))?;
    for (seq, included) in &run.included {
        if included.kind != "context.manifest" {
            continue;
        }
        let held = match included.value.get("data_class") {
            None | Some(Value::Null) => continue,
            Some(value) => value.as_str().and_then(DataClass::parse),
        };
        match held {
            Some(held) if held <= class => {}
            _ => {
                return Err(in_manifest(format!(
                    "the run's data class is {}, but event seq {seq} of the run's stream records \
                     a context of class {}",
                    class.as_str(),
                    included.value["data_class"]
                )));
            }
        }
    }
    Ok(())
}

/// The outputs the run's write receipts name (`delego_domain::outputs`), by id: the receipt and
/// its `seq`. Two receipts that name one output differently are a problem.
fn outputs_written(run: &Checked) -> Result<BTreeMap<String, (WrittenOutput, i64)>, Problem> {
    let mut written: BTreeMap<String, (WrittenOutput, i64)> = BTreeMap::new();
    for (seq, included) in &run.included {
        if included.kind != "operation.succeeded" {
            continue;
        }
        let Some(output) = written_output(&included.value) else {
            continue;
        };
        if let Some((first, first_seq)) = written.get(&output.artifact_id) {
            if *first != output {
                return Err(problem(format!(
                    "the run's stream records output {} twice, differently, at event seq \
                     {first_seq} and {seq}",
                    output.artifact_id
                )));
            }
            continue;
        }
        written.insert(output.artifact_id.clone(), (output, *seq));
    }
    Ok(written)
}

/// No write receipt is said deleted (second independent review, finding 1): retention keeps an
/// output's write receipt, so a bundle that says one was deleted hides an output. The operation
/// of a deleted result is the one the last attempt before it names (`ATTEMPT_KINDS`); it is a
/// write when its proposal names the write tool (`OUTPUT_WRITE_TOOL`). In a stream Delego wrote,
/// every result follows an attempt that names its operation, and no attempt's payload may be
/// absent (`may_be_absent`), so a bundle cannot hide which operation a deleted result was of.
fn check_no_write_receipt_deleted(run: &Checked) -> Result<(), Problem> {
    let writes: BTreeSet<&str> = run
        .included
        .values()
        .filter(|included| {
            included.kind == "operation.proposed"
                && included.value["tool"]["id"].as_str() == Some(OUTPUT_WRITE_TOOL)
        })
        .filter_map(|included| included.value["operation_id"].as_str())
        .collect();
    let mut operation: Option<&str> = None;
    for (index, kind) in run.kinds.iter().enumerate() {
        let seq = index as i64 + 1;
        if ATTEMPT_KINDS.contains(&kind.as_str()) {
            operation = run
                .included
                .get(&seq)
                .and_then(|included| included.value["operation_id"].as_str());
            continue;
        }
        if kind != "operation.succeeded" || !run.deleted.contains(&seq) {
            continue;
        }
        if let Some(id) = operation.filter(|id| writes.contains(id)) {
            return Err(in_manifest(format!(
                "it says the payload of event seq {seq} was deleted under retention, but it is \
                 the receipt of the write {id}, which retention keeps"
            )));
        }
    }
    Ok(())
}

/// Every file under `folder`, as paths relative to it with `/`.
fn files_in(folder: &Path) -> Result<Vec<String>, Problem> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let entries = std::fs::read_dir(folder.join(&relative)).map_err(|e| {
            let shown = relative.to_string_lossy().replace('\\', "/");
            let what = if shown.is_empty() {
                "the bundle's folder"
            } else {
                &shown
            };
            problem(format!("{what}: {e}"))
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| problem(e.to_string()))?;
            let path = relative.join(entry.file_name());
            let kind = entry.file_type().map_err(|e| problem(e.to_string()))?;
            if kind.is_dir() {
                pending.push(path);
            } else {
                found.push(path.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Checks the bundle in `folder` (see the module's notes) and reports the first thing that does
/// not verify. Reads only the folder: no database, no data folder, no network.
pub fn verify(folder: &Path) -> Result<Verified, Problem> {
    let manifest = read_manifest(folder)?;
    let mut streams = Vec::new();
    let mut expected: BTreeSet<String> = BTreeSet::from([MANIFEST.to_string()]);
    let mut run = None;
    for listed in &manifest.streams {
        let checked = check_stream(folder, listed)?;
        let name = listed.folder.name();
        expected.insert(format!("{name}/{EVENTS}"));
        for seq in &checked.present {
            expected.insert(format!("{name}/{PAYLOADS}/{seq}.json"));
        }
        streams.push(checked.summary.clone());
        if listed.folder == StreamFolder::Plan {
            let starts_the_run = checked
                .included
                .values()
                .any(|included| starts(included, &manifest.run_id));
            if !starts_the_run {
                return Err(problem(format!(
                    "the plan run's stream never starts run `{}`",
                    manifest.run_id
                )));
            }
        } else {
            run = Some(checked);
        }
    }
    let Some(run) = run else {
        return Err(in_manifest("it lists no run stream".to_string()));
    };
    check_run_against_chain(&manifest, &run)?;
    check_no_write_receipt_deleted(&run)?;

    let mut written = outputs_written(&run)?;
    for artifact in &manifest.artifacts {
        let sha256 = chain::hex(&artifact.sha256);
        if artifact.file != format!("{ARTIFACTS}/{sha256}") {
            return Err(in_manifest(format!(
                "artifact {} is filed as `{}`, not under its SHA-256",
                artifact.artifact_id, artifact.file
            )));
        }
        let path = folder.join(&artifact.file);
        let (actual, bytes) = match sha256_of_file(&path) {
            Ok(found) => found,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(problem(format!(
                    "missing file {}: artifact {} (version {} of {})",
                    artifact.file, artifact.artifact_id, artifact.version, artifact.path
                )));
            }
            Err(error) => return Err(problem(format!("{}: {error}", artifact.file))),
        };
        if actual != artifact.sha256 || bytes != artifact.bytes {
            return Err(problem(format!(
                "{} changed: its SHA-256 is {} ({bytes} bytes), and artifact {} was recorded as \
                 {sha256} ({} bytes)",
                artifact.file,
                chain::hex(&actual),
                artifact.artifact_id,
                artifact.bytes
            )));
        }
        match written.remove(&artifact.artifact_id) {
            Some((recorded, seq)) if recorded.sha256 != sha256 => {
                return Err(problem(format!(
                    "artifact {}: event seq {seq} of the run's stream recorded SHA-256 {}, but \
                     the bundle holds {sha256}",
                    artifact.artifact_id, recorded.sha256
                )));
            }
            Some((recorded, seq))
                if (
                    recorded.path.as_str(),
                    recorded.version,
                    recorded.media_type.as_str(),
                    recorded.bytes,
                ) != (
                    artifact.path.as_str(),
                    artifact.version,
                    artifact.media_type.as_str(),
                    artifact.bytes,
                ) =>
            {
                return Err(problem(format!(
                    "artifact {}: event seq {seq} of the run's stream recorded it as version {} \
                     of {} ({}, {} bytes), but the manifest lists version {} of {} ({}, {} bytes)",
                    artifact.artifact_id,
                    recorded.version,
                    recorded.path,
                    recorded.media_type,
                    recorded.bytes,
                    artifact.version,
                    artifact.path,
                    artifact.media_type,
                    artifact.bytes
                )));
            }
            Some(_) => {}
            None => {
                return Err(problem(format!(
                    "artifact {}: no write receipt in the run's stream names it (or it is listed \
                     twice), so nothing ties it to the run",
                    artifact.artifact_id
                )));
            }
        }
        expected.insert(artifact.file.clone());
    }
    if let Some((id, (_, seq))) = written.iter().next() {
        return Err(problem(format!(
            "output {id}, which event seq {seq} of the run's stream says the run wrote, is not in \
             the bundle"
        )));
    }

    for file in files_in(folder)? {
        if !expected.contains(&file) {
            return Err(problem(format!("{file} is not part of the bundle")));
        }
    }

    Ok(Verified {
        bundle_id: manifest.bundle_id,
        run_id: manifest.run_id,
        run_status: manifest.run_status,
        data_class: manifest.data_class,
        exported_at_ms: manifest.exported_at_ms,
        delego_version: manifest.delego_version,
        streams,
        artifacts: manifest.artifacts.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_64_lowercase_hexadecimal_digits() {
        let hash = [0xa5u8; 32];
        assert_eq!(parse_hash(&chain::hex(&hash)), Some(hash));
        assert_eq!(parse_hash(&"A5".repeat(32)), None);
        assert_eq!(parse_hash(&"a5".repeat(31)), None);
        assert_eq!(parse_hash(&"g5".repeat(32)), None);
    }

    #[test]
    fn an_event_line_reads_back_as_it_was_written_and_refuses_an_unknown_field() {
        let event = Event {
            gseq: 7,
            id: "e".to_string(),
            stream_id: "s".to_string(),
            seq: 1,
            kind: "run.created".to_string(),
            schema_version: 1,
            causation_id: None,
            correlation_id: Some("c".to_string()),
            payload_hash: Some([1u8; 32]),
            prev_hash: [2u8; 32],
            hash: [3u8; 32],
            created_at: 9,
        };
        assert_eq!(Event::from_line(&event.to_line()), Ok(event.clone()));
        let mut value: Value = serde_json::from_str(&event.to_line()).expect("JSON");
        value["extra"] = json!(1);
        assert_eq!(
            Event::from_line(&value.to_string()),
            Err("an unknown field `extra`".to_string())
        );
    }

    /// Independent review, finding 7: a bundle that cannot take its name leaves nothing behind.
    #[test]
    fn a_bundle_that_cannot_be_renamed_is_removed() {
        let dir = std::env::temp_dir().join(format!("delego-bundle-finish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (partial, folder) = (dir.join(".partial-b"), dir.join("b"));
        std::fs::create_dir_all(partial.join("run")).expect("partial");
        std::fs::write(partial.join("run").join("events.jsonl"), b"{}").expect("file");
        // The name is taken meanwhile, by a folder that is not empty: the rename fails.
        std::fs::create_dir_all(folder.join("taken")).expect("taken");
        assert!(finish(&partial, &folder).is_err());
        assert!(!partial.exists(), "the partial bundle is removed");
        assert!(
            folder.join("taken").exists(),
            "the other folder is left alone"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_start_kind_naming_the_run_starts_it() {
        let included = |kind: &str, value: Value| Included {
            kind: kind.to_string(),
            value,
        };
        for kind in PLAN_START_KINDS {
            let named = starts(&included(kind, json!({"run_id": "r1"})), "r1");
            assert_eq!(named, kind != "plan.items_retried", "{kind}");
        }
        // Only items retried name their runs as items.
        assert!(!starts(
            &included(
                "plan.step_started",
                json!({"items": [{"item": 1, "run_id": "r1"}]})
            ),
            "r1"
        ));
        assert!(starts(
            &included(
                "plan.items_retried",
                json!({"step": "s", "items": [{"item": 1, "run_id": "r0"}, {"item": 2, "run_id": "r1"}]})
            ),
            "r1"
        ));
        assert!(!starts(
            &included("plan.step_started", json!({"run_id": "r2"})),
            "r1"
        ));
        // A note or a move names its run too, but starts none.
        assert!(!starts(
            &included("plan.note_posted", json!({"run_id": "r1"})),
            "r1"
        ));
        assert!(!starts(
            &included("plan.moved", json!({"run_id": "r1"})),
            "r1"
        ));
    }

    #[test]
    fn only_what_retention_deletes_or_another_steps_part_may_be_absent() {
        let deleted = Why::Deleted { deleted_at_ms: 10 };
        assert!(may_be_absent(
            StreamFolder::Run,
            "operation.succeeded",
            5,
            &deleted
        ));
        assert!(may_be_absent(
            StreamFolder::Run,
            "run.input_provided",
            5,
            &deleted
        ));
        assert!(may_be_absent(
            StreamFolder::Run,
            "run.waiting",
            10,
            &deleted
        ));
        assert!(may_be_absent(
            StreamFolder::Plan,
            "plan.note_posted",
            5,
            &deleted
        ));
        // Deleted before it was recorded, or something retention keeps.
        assert!(!may_be_absent(
            StreamFolder::Run,
            "operation.succeeded",
            11,
            &deleted
        ));
        assert!(!may_be_absent(
            StreamFolder::Run,
            "context.manifest",
            5,
            &deleted
        ));
        assert!(!may_be_absent(
            StreamFolder::Run,
            "run.succeeded",
            5,
            &deleted
        ));
        assert!(!may_be_absent(
            StreamFolder::Plan,
            "plan.moved",
            5,
            &deleted
        ));
        assert!(may_be_absent(
            StreamFolder::Plan,
            "plan.note_posted",
            5,
            &Why::LeftOut
        ));
        assert!(may_be_absent(
            StreamFolder::Plan,
            "plan.moved",
            5,
            &Why::LeftOut
        ));
        assert!(!may_be_absent(
            StreamFolder::Plan,
            "plan.step_started",
            5,
            &Why::LeftOut
        ));
        assert!(!may_be_absent(
            StreamFolder::Run,
            "operation.succeeded",
            5,
            &Why::LeftOut
        ));
    }
}
