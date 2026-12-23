//! A fake of the GitHub API the repository connector uses (M4 T4.3, M9 T9.6), for tests and
//! development builds (`dev-fakes`, never in a release build): a loopback HTTP/1.1 server holding
//! one repository as git keeps it, a branch `main` whose commits each hold every file, answering as
//! GitHub documents it (`sources.md`, GitHub REST API, read 13 Nov 2026 and 20 Dec 2026), and the
//! faults and lies a test asks for. It keeps every request it received.
//!
//! - `PUT /repos/{owner}/{repo}/contents/{path}` creates the file in a new commit: 201 with
//!   `content` and `commit`; 422 when the path exists and no `sha` was sent.
//! - `GET /repos/{owner}/{repo}/contents/{path}`: 200 with the content in Base64 (wrapped every
//!   60 characters, as GitHub sends it), or 404.
//! - `GET /repos/{owner}/{repo}`: 200 with the repository's numeric `id`.
//! - `GET /repos/{owner}/{repo}/branches/main`: the head commit and its root tree, with a weak
//!   `etag`; 304 when `If-None-Match` names the head's.
//! - `GET /repos/{owner}/{repo}/git/trees/{id}`, with `recursive` for the whole tree below it,
//!   of any commit served: `sha`, `truncated` and the entries, a blob's with its `size`.
//! - `GET /repos/{owner}/{repo}/git/blobs/{id}` with `Accept: application/vnd.github.raw+json`:
//!   the bytes. Blob ids are git's own (SHA-1); tree and commit ids are only unique.
//! - A request without `Authorization: Bearer <the token>` gets 401; one without the API's media
//!   type and `X-GitHub-Api-Version: 2026-03-10` gets 400. Every answer has the rate limit headers.

use super::super::base64;
use crate::connectors::listing::git_blob_id;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The largest request the fake reads, head and body.
const MAX_REQUEST: usize = 16 * 1024 * 1024;
/// The repository's own id, and the one another repository under its name has.
const REPOSITORY_ID: u64 = 1_296_269;
const ANOTHER_REPOSITORY_ID: u64 = 1_300_192;
const REGULAR: &str = "100644";

/// What the fake does with the next request, instead of or before answering it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryFault {
    /// Answered with this status, headers and JSON body; nothing changes.
    Answer {
        status: u16,
        headers: Vec<(String, String)>,
        body: Value,
    },
    /// A create is stored, then answered with this status and body (a rate limit or a server
    /// error after the write).
    WriteThenAnswer { status: u16, body: Value },
    /// A create is stored, then the connection closes without an answer.
    DropAfterWrite,
    /// The connection closes without an answer; nothing changes.
    Drop,
    /// The answer's head promises more bytes than are sent, then the connection closes.
    CutBody,
    /// Other bytes are placed at the requested path first; the request is then answered as
    /// usual (a different file already there).
    PlaceOther(Vec<u8>),
    /// Never answered.
    Hang,
    /// Answered with a redirect to `location`.
    Redirect(String),
    /// Answered 200 with a body of this many bytes.
    Oversized(usize),
}

/// One change of the branch's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeChange {
    /// The file at `path` is these bytes with this mode (`100644`, `100755`, `120000` or
    /// `160000`), in place of the first file at that path, or added.
    Write {
        path: String,
        mode: String,
        bytes: Vec<u8>,
    },
    Delete(String),
    Move {
        from: String,
        to: String,
    },
}

/// What the fake says that is not so, until [`FakeRepository::honest`]. Paths are those of the
/// folder's whole listing, relative to the folder listed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lies {
    /// The branch is not there, while the repository is.
    pub branch_gone: bool,
    /// Another repository has taken the name.
    pub other_repository: bool,
    /// A whole listing leaves these out and says it is truncated.
    pub truncated_without: Vec<String>,
    /// Made right after the branch was answered: one commit.
    pub after_branch: Vec<FakeChange>,
    /// The blob of this path at the head answers these bytes.
    pub other_bytes: Vec<(String, Vec<u8>)>,
    /// A whole listing gives this size, or none, for this path.
    pub claimed_sizes: Vec<(String, Option<u64>)>,
    /// A whole listing gives this id for this path.
    pub given_ids: Vec<(String, String)>,
}

/// One request as the fake received it. The `Authorization` value is kept so tests can check
/// the token was sent; it is a test token, never a real one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenRequest {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// A file of a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FakeFile {
    path: String,
    mode: String,
    bytes: Vec<u8>,
}

/// An entry of a tree: its name in that tree, its mode, type, id and, for a blob, size.
#[derive(Clone, Debug)]
struct TreeEntry {
    name: String,
    mode: String,
    kind: &'static str,
    id: String,
    size: Option<u64>,
}

struct Commit {
    id: String,
    root: String,
}

struct State {
    full_name: String,
    token: String,
    /// The branch's files now, sorted by path; a path may be there twice (a hostile listing).
    files: Vec<FakeFile>,
    commits: Vec<Commit>,
    /// The branch's head, an index into `commits`.
    head: usize,
    /// Every tree of every commit made, by id.
    trees: BTreeMap<String, Vec<TreeEntry>>,
    /// Every blob of every commit made, by id.
    blobs: BTreeMap<String, Vec<u8>>,
    faults: VecDeque<RepositoryFault>,
    lies: Lies,
    requests: Vec<SeenRequest>,
    /// Requests the primary limit still allows.
    remaining: u32,
}

pub struct FakeRepository {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    server: JoinHandle<()>,
}

impl Drop for FakeRepository {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn sha1_hex(bytes: &[u8]) -> String {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl State {
    /// Records the files now as a new commit on the branch, with its trees and blobs.
    fn commit(&mut self) {
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        let State {
            files,
            trees,
            blobs,
            ..
        } = self;
        let split: Vec<(Vec<&str>, &FakeFile)> = files
            .iter()
            .map(|file| (file.path.split('/').collect(), file))
            .collect();
        let root = build_tree(&split, trees, blobs);
        let number = self.commits.len();
        let id = sha1_hex(format!("commit {number} {root}").as_bytes());
        self.commits.push(Commit { id, root });
        self.head = number;
    }

    /// `changes` applied to the files now, in order: a write replaces the first file at its path
    /// or adds one; a delete or a move takes the first file at its path.
    fn apply(&mut self, changes: &[FakeChange]) {
        let mut first: HashMap<String, usize> = HashMap::new();
        for (at, file) in self.files.iter().enumerate() {
            first.entry(file.path.clone()).or_insert(at);
        }
        let mut deleted = vec![false; self.files.len()];
        for change in changes {
            match change {
                FakeChange::Write { path, mode, bytes } => {
                    let file = FakeFile {
                        path: path.clone(),
                        mode: mode.clone(),
                        bytes: bytes.clone(),
                    };
                    match first.get(path) {
                        Some(&at) => self.files[at] = file,
                        None => {
                            first.insert(path.clone(), self.files.len());
                            self.files.push(file);
                            deleted.push(false);
                        }
                    }
                }
                FakeChange::Delete(path) => {
                    if let Some(at) = first.remove(path) {
                        deleted[at] = true;
                    }
                }
                FakeChange::Move { from, to } => {
                    if let Some(at) = first.remove(from) {
                        self.files[at].path = to.clone();
                        first.insert(to.clone(), at);
                    }
                }
            }
        }
        let mut at = 0;
        self.files.retain(|_| {
            at += 1;
            !deleted[at - 1]
        });
    }

    fn head_commit(&self) -> &Commit {
        &self.commits[self.head]
    }

    /// The entries below tree `id`, with paths relative to it (`above` is the path of the tree
    /// below the one asked for), in git's order.
    fn whole(&self, id: &str, above: Option<&str>, out: &mut Vec<(String, TreeEntry)>) {
        for entry in self.trees.get(id).into_iter().flatten() {
            let path = match above {
                None => entry.name.clone(),
                Some(above) => format!("{above}/{}", entry.name),
            };
            out.push((path.clone(), entry.clone()));
            if entry.kind == "tree" {
                self.whole(&entry.id, Some(&path), out);
            }
        }
    }
}

/// Builds the tree of `files` (each split into its path's parts), registering every tree and
/// blob; answers its id, which is the same for the same content.
fn build_tree(
    files: &[(Vec<&str>, &FakeFile)],
    trees: &mut BTreeMap<String, Vec<TreeEntry>>,
    blobs: &mut BTreeMap<String, Vec<u8>>,
) -> String {
    let mut entries = Vec::new();
    let mut at = 0;
    while at < files.len() {
        let (parts, file) = &files[at];
        if parts.len() == 1 {
            let (kind, id, size) = if file.mode == "160000" {
                ("commit", sha1_hex(&file.bytes), None)
            } else {
                let id = git_blob_id(&file.bytes);
                blobs
                    .entry(id.clone())
                    .or_insert_with(|| file.bytes.clone());
                ("blob", id, Some(file.bytes.len() as u64))
            };
            entries.push(TreeEntry {
                name: parts[0].to_string(),
                mode: file.mode.clone(),
                kind,
                id,
                size,
            });
            at += 1;
            continue;
        }
        let name = parts[0];
        let mut below = Vec::new();
        while at < files.len() && files[at].0.len() > 1 && files[at].0[0] == name {
            below.push((files[at].0[1..].to_vec(), files[at].1));
            at += 1;
        }
        let id = build_tree(&below, trees, blobs);
        entries.push(TreeEntry {
            name: name.to_string(),
            mode: "040000".to_string(),
            kind: "tree",
            id,
            size: None,
        });
    }
    let described: String = entries
        .iter()
        .map(|e| format!("{} {} {} {}\n", e.mode, e.kind, e.name, e.id))
        .collect();
    let id = sha1_hex(format!("tree\n{described}").as_bytes());
    trees.insert(id.clone(), entries);
    id
}

impl FakeRepository {
    /// Serves the repository `owner/name`, accepting only `token`, with no file yet.
    pub async fn start(full_name: &str, token: &str) -> io::Result<FakeRepository> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let mut state = State {
            full_name: full_name.to_string(),
            token: token.to_string(),
            files: Vec::new(),
            commits: Vec::new(),
            head: 0,
            trees: BTreeMap::new(),
            blobs: BTreeMap::new(),
            faults: VecDeque::new(),
            lies: Lies::default(),
            requests: Vec::new(),
            remaining: 5_000,
        };
        state.commit();
        let state = Arc::new(Mutex::new(state));
        let shared = state.clone();
        let server = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, shared.clone()));
            }
        });
        Ok(FakeRepository {
            address,
            state,
            server,
        })
    }

    /// The API's base URL: `http://127.0.0.1:<port>`.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// What happens to the next request; faults apply in the order given.
    pub fn inject(&self, fault: RepositoryFault) {
        self.lock().faults.push_back(fault);
    }

    /// A file already in the repository: one commit.
    pub fn put_file(&self, path: &str, bytes: &[u8]) {
        self.commit(&[FakeChange::Write {
            path: path.to_string(),
            mode: REGULAR.to_string(),
            bytes: bytes.to_vec(),
        }]);
    }

    /// `changes` as one commit on the branch; none makes no commit.
    pub fn commit(&self, changes: &[FakeChange]) {
        if changes.is_empty() {
            return;
        }
        let mut state = self.lock();
        state.apply(changes);
        state.commit();
    }

    /// Files as they are, each a path, a mode and bytes, in one commit; a path may be there
    /// twice.
    pub fn commit_files(&self, files: &[(String, String, Vec<u8>)]) {
        let mut state = self.lock();
        state
            .files
            .extend(files.iter().map(|(path, mode, bytes)| FakeFile {
                path: path.clone(),
                mode: mode.clone(),
                bytes: bytes.clone(),
            }));
        state.commit();
    }

    /// The branch's head commit, by number from 0.
    pub fn head(&self) -> usize {
        self.lock().head
    }

    /// Puts the branch back to commit `number`, with its files.
    pub fn reset_to(&self, number: usize) {
        let mut state = self.lock();
        assert!(number < state.commits.len(), "no commit {number}");
        // The files of that commit, read back from its trees.
        let mut whole = Vec::new();
        let root = state.commits[number].root.clone();
        state.whole(&root, None, &mut whole);
        let files = whole
            .into_iter()
            .filter(|(_, entry)| entry.kind != "tree")
            .map(|(path, entry)| FakeFile {
                path,
                mode: entry.mode.clone(),
                bytes: state.blobs.get(&entry.id).cloned().unwrap_or_default(),
            })
            .collect();
        state.files = files;
        state.head = number;
    }

    /// What the fake says that is not so, from now on.
    pub fn lie(&self, lies: Lies) {
        self.lock().lies = lies;
    }

    /// The fake says what is so again.
    pub fn honest(&self) {
        self.lock().lies = Lies::default();
    }

    /// The bytes of the first file at `path` now.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        let state = self.lock();
        state
            .files
            .iter()
            .find(|file| file.path == path)
            .map(|file| file.bytes.clone())
    }

    /// Every path in the repository now.
    pub fn paths(&self) -> Vec<String> {
        self.lock()
            .files
            .iter()
            .map(|file| file.path.clone())
            .collect()
    }

    /// Every file now: its path, mode and bytes.
    pub fn files(&self) -> Vec<(String, String, Vec<u8>)> {
        self.lock()
            .files
            .iter()
            .map(|file| (file.path.clone(), file.mode.clone(), file.bytes.clone()))
            .collect()
    }

    /// How many more requests the primary rate limit allows; past them, each is refused with
    /// 403, as GitHub does, until this is called again.
    pub fn limit_left(&self, requests: u32) {
        self.lock().remaining = requests;
    }

    pub fn requests(&self) -> Vec<SeenRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// One answer: status, extra headers, body.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn json(status: u16, body: &Value) -> Reply {
        Reply {
            status,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        }
    }
}

/// Reads one request: the head, then `Content-Length` bytes of body.
async fn read_request(socket: &mut TcpStream) -> Option<SeenRequest> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if data.len() > MAX_REQUEST {
            return None;
        }
        let n = socket.read(&mut buffer).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..n]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some((name.trim().to_ascii_lowercase(), value.trim().to_string()))
        })
        .collect();
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    if length > MAX_REQUEST {
        return None;
    }
    while data.len() < head_end + length {
        let n = socket.read(&mut buffer).await.ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..n]);
    }
    Some(SeenRequest {
        method,
        path,
        headers,
        body: data[head_end..head_end + length].to_vec(),
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

async fn write_reply(socket: &mut TcpStream, reply: Reply, cut: bool) {
    let promised = if cut {
        reply.body.len() + 1024
    } else {
        reply.body.len()
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {promised}\r\nConnection: close\r\n",
        reply.status,
        reason(reply.status),
    );
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(&reply.body).await;
    let _ = socket.shutdown().await;
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<State>>) {
    let Some(request) = read_request(&mut socket).await else {
        return;
    };
    let fault = {
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.requests.push(request.clone());
        state.faults.pop_front()
    };
    let mut cut = false;
    let reply = match fault {
        Some(RepositoryFault::Hang) => {
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            return;
        }
        Some(RepositoryFault::Drop) => return,
        Some(RepositoryFault::CutBody) => {
            cut = true;
            handle(&request, &state)
        }
        Some(RepositoryFault::Answer {
            status,
            headers,
            body,
        }) => Reply {
            status,
            headers,
            body: body.to_string().into_bytes(),
        },
        Some(RepositoryFault::Redirect(location)) => Reply {
            status: 307,
            headers: vec![("Location".to_string(), location)],
            body: Vec::new(),
        },
        Some(RepositoryFault::Oversized(size)) => Reply {
            status: 200,
            headers: Vec::new(),
            body: vec![b' '; size],
        },
        Some(RepositoryFault::DropAfterWrite) => {
            let _ = handle(&request, &state);
            // The write happened; the answer is lost.
            return;
        }
        Some(RepositoryFault::WriteThenAnswer { status, body }) => {
            let _ = handle(&request, &state);
            Reply::json(status, &body)
        }
        Some(RepositoryFault::PlaceOther(bytes)) => {
            if let Some(path) = contents_path(&request.path, &state) {
                let mut state = state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state.apply(&[FakeChange::Write {
                    path,
                    mode: REGULAR.to_string(),
                    bytes,
                }]);
                state.commit();
            }
            handle(&request, &state)
        }
        None => handle(&request, &state),
    };
    write_reply(&mut socket, reply, cut).await;
}

/// The file path a contents URL names in this repository, if it names one.
fn contents_path(url_path: &str, state: &Arc<Mutex<State>>) -> Option<String> {
    let full_name = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .full_name
        .clone();
    url_path
        .strip_prefix(&format!("/repos/{full_name}/contents/"))
        .map(str::to_string)
}

/// The file's JSON as GitHub describes it.
fn content_json(full_name: &str, path: &str, bytes: &[u8]) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({
        "type": "file",
        "name": name,
        "path": path,
        "sha": git_blob_id(bytes),
        "size": bytes.len(),
        "url": format!("https://api.example.test/repos/{full_name}/contents/{path}"),
        "html_url": format!("https://example.test/{full_name}/blob/main/{path}"),
        "git_url": format!("https://api.example.test/repos/{full_name}/git/blobs/{}", git_blob_id(bytes)),
        "download_url": format!("https://raw.example.test/{full_name}/main/{path}"),
    })
}

/// `%XX` in a part of an address, back to its bytes.
fn decode_part(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The rate limit headers every answer has.
fn limit_headers(state: &State) -> Vec<(String, String)> {
    vec![
        ("x-ratelimit-limit".to_string(), "5000".to_string()),
        (
            "x-ratelimit-remaining".to_string(),
            state.remaining.to_string(),
        ),
        ("x-ratelimit-reset".to_string(), "1797003600".to_string()),
        (
            "x-ratelimit-used".to_string(),
            (5_000 - state.remaining).to_string(),
        ),
        ("x-ratelimit-resource".to_string(), "core".to_string()),
    ]
}

/// The answer to `request` from the repository's state.
fn handle(request: &SeenRequest, state: &Arc<Mutex<State>>) -> Reply {
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut reply = answer(request, &mut state);
    // A conditional request answered "unchanged", or one refused for the limit, costs nothing.
    if reply.status != 304 && state.remaining > 0 {
        state.remaining -= 1;
    }
    reply.headers.extend(limit_headers(&state));
    reply
}

fn answer(request: &SeenRequest, state: &mut State) -> Reply {
    let authorised =
        request.headers.get("authorization") == Some(&format!("Bearer {}", state.token));
    if !authorised {
        return Reply::json(401, &json!({"message": "Bad credentials", "status": "401"}));
    }
    if state.remaining == 0 {
        return Reply::json(
            403,
            &json!({"message": "API rate limit exceeded for user ID 1.", "status": "403"}),
        );
    }
    let accept = request.headers.get("accept").map(String::as_str);
    let versioned = matches!(
        accept,
        Some("application/vnd.github+json" | "application/vnd.github.raw+json")
    ) && request
        .headers
        .get("x-github-api-version")
        .map(String::as_str)
        == Some("2026-03-10");
    if !versioned {
        return Reply::json(
            400,
            &json!({"message": "the fake expects the API's media type and version headers"}),
        );
    }
    let full_name = state.full_name.clone();
    let not_found = || Reply::json(404, &json!({"message": "Not Found", "status": "404"}));
    let Some(rest) = request.path.strip_prefix(&format!("/repos/{full_name}")) else {
        return not_found();
    };
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    if request.method == "GET" {
        if rest.is_empty() {
            let id = if state.lies.other_repository {
                ANOTHER_REPOSITORY_ID
            } else {
                REPOSITORY_ID
            };
            return Reply::json(
                200,
                &json!({"id": id, "full_name": full_name, "private": true, "default_branch": "main"}),
            );
        }
        if let Some(branch) = rest.strip_prefix("/branches/") {
            return branch_answer(state, decode_part(branch).as_deref(), request);
        }
        if let Some(id) = rest.strip_prefix("/git/trees/") {
            return tree_answer(state, id, query.contains("recursive"));
        }
        if let Some(id) = rest.strip_prefix("/git/blobs/") {
            return blob_answer(state, id, accept);
        }
    }
    let Some(path) = rest.strip_prefix("/contents/").map(str::to_string) else {
        return not_found();
    };
    match request.method.as_str() {
        "GET" => match state.files.iter().find(|file| file.path == path) {
            Some(file) => {
                let mut answer = content_json(&full_name, &path, &file.bytes);
                let wrapped: String = base64::encode(&file.bytes)
                    .as_bytes()
                    .chunks(60)
                    .map(|line| format!("{}\n", String::from_utf8_lossy(line)))
                    .collect();
                answer["encoding"] = json!("base64");
                answer["content"] = json!(wrapped);
                Reply::json(200, &answer)
            }
            None => not_found(),
        },
        "PUT" => {
            let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
                return Reply::json(400, &json!({"message": "Problems parsing JSON"}));
            };
            let content = body["content"].as_str().and_then(base64::decode);
            let (Some(_), Some(bytes)) = (body["message"].as_str(), content) else {
                return Reply::json(
                    422,
                    &json!({"message": "Invalid request.\n\n\"content\" or \"message\" wasn't supplied.", "status": "422"}),
                );
            };
            let exists = state.files.iter().any(|file| file.path == path);
            if exists && body.get("sha").is_none() {
                return Reply::json(
                    422,
                    &json!({"message": "Invalid request.\n\n\"sha\" wasn't supplied.", "status": "422"}),
                );
            }
            state.apply(&[FakeChange::Write {
                path: path.clone(),
                mode: REGULAR.to_string(),
                bytes: bytes.clone(),
            }]);
            state.commit();
            let answer = json!({
                "content": content_json(&full_name, &path, &bytes),
                "commit": {"sha": state.head_commit().id, "message": body["message"]},
            });
            Reply::json(201, &answer)
        }
        _ => not_found(),
    }
}

fn branch_answer(state: &mut State, branch: Option<&str>, request: &SeenRequest) -> Reply {
    if branch != Some("main") || state.lies.branch_gone {
        return Reply::json(
            404,
            &json!({"message": "Branch not found", "status": "404"}),
        );
    }
    let commit = state.head_commit();
    let etag = format!("W/\"{}\"", sha1_hex(commit.id.as_bytes()));
    if request.headers.get("if-none-match") == Some(&etag) {
        return Reply {
            status: 304,
            headers: vec![("ETag".to_string(), etag)],
            body: Vec::new(),
        };
    }
    let body = json!({
        "name": "main",
        "commit": {"sha": commit.id, "commit": {"tree": {"sha": commit.root}}},
        "protected": false,
    });
    // The branch moves right after it was answered.
    let after = std::mem::take(&mut state.lies.after_branch);
    if !after.is_empty() {
        state.apply(&after);
        state.commit();
    }
    let mut reply = Reply::json(200, &body);
    reply.headers.push(("ETag".to_string(), etag));
    reply
}

fn tree_answer(state: &State, id: &str, recursive: bool) -> Reply {
    if !state.trees.contains_key(id) {
        return Reply::json(404, &json!({"message": "Not Found", "status": "404"}));
    }
    let entries: Vec<(String, TreeEntry)> = if recursive {
        let mut whole = Vec::new();
        state.whole(id, None, &mut whole);
        whole
    } else {
        state.trees[id]
            .iter()
            .map(|entry| (entry.name.clone(), entry.clone()))
            .collect()
    };
    let lies = if recursive {
        state.lies.clone()
    } else {
        Lies::default()
    };
    let truncated = !lies.truncated_without.is_empty();
    let tree: Vec<Value> = entries
        .into_iter()
        .filter(|(path, _)| !lies.truncated_without.contains(path))
        .map(|(path, entry)| {
            let id = lies
                .given_ids
                .iter()
                .find(|(lied, _)| *lied == path)
                .map_or(entry.id.clone(), |(_, id)| id.clone());
            let mut value = json!({
                "path": path,
                "mode": entry.mode,
                "type": entry.kind,
                "sha": id,
                "url": format!("https://api.example.test/git/{}", entry.id),
            });
            let claimed = lies.claimed_sizes.iter().find(|(lied, _)| *lied == path);
            let size = claimed.map_or(entry.size, |(_, size)| *size);
            if let Some(size) = size {
                value["size"] = json!(size);
            }
            value
        })
        .collect();
    Reply::json(
        200,
        &json!({"sha": id, "url": "https://api.example.test/git/trees", "tree": tree, "truncated": truncated}),
    )
}

fn blob_answer(state: &State, id: &str, accept: Option<&str>) -> Reply {
    let Some(bytes) = state.blobs.get(id) else {
        return Reply::json(404, &json!({"message": "Not Found", "status": "404"}));
    };
    // The lie names a path at the head; the id asked for is that path's blob.
    let lie = state.lies.other_bytes.iter().find(|(path, _)| {
        state.files.iter().any(|file| {
            (file.path == *path || file.path.ends_with(&format!("/{path}")))
                && git_blob_id(&file.bytes) == id
        })
    });
    let bytes = lie.map_or(bytes.clone(), |(_, other)| other.clone());
    if accept == Some("application/vnd.github.raw+json") {
        Reply {
            status: 200,
            headers: Vec::new(),
            body: bytes,
        }
    } else {
        Reply::json(
            200,
            &json!({"sha": id, "size": bytes.len(), "encoding": "base64", "content": base64::encode(&bytes)}),
        )
    }
}
