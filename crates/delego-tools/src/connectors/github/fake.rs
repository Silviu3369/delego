//! A fake of GitHub's repository contents API (M4 T4.3), for tests and development builds
//! (`dev-fakes`, never in a release build): a loopback HTTP/1.1 server holding one repository's
//! files, answering the requests the connector makes as GitHub documents them (`sources.md`,
//! GitHub REST API, read 13 Nov 2026), and the faults a test injects. It keeps every request it
//! received.
//!
//! - `PUT /repos/{owner}/{repo}/contents/{path}` creates the file: 201 with `content` and
//!   `commit`; 422 when the path exists and no `sha` was sent (the answer the connector relies on,
//!   confirmed against GitHub before the first live write).
//! - `GET /repos/{owner}/{repo}/contents/{path}`: 200 with the content in Base64 (wrapped every
//!   60 characters, as GitHub sends it), or 404.
//! - `GET /repos/{owner}/{repo}`: 200 for this repository, 404 for any other.
//! - A request without `Authorization: Bearer <the token>` gets 401; one without
//!   `Accept: application/vnd.github+json` and `X-GitHub-Api-Version: 2026-03-10` gets 400.

use super::super::base64;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The largest request the fake reads, head and body.
const MAX_REQUEST: usize = 16 * 1024 * 1024;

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

/// One request as the fake received it. The `Authorization` value is kept so tests can check
/// the token was sent; it is a test token, never a real one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenRequest {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

struct State {
    full_name: String,
    token: String,
    files: BTreeMap<String, Vec<u8>>,
    faults: VecDeque<RepositoryFault>,
    requests: Vec<SeenRequest>,
    commits: u32,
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

impl FakeRepository {
    /// Serves the repository `owner/name`, accepting only `token`.
    pub async fn start(full_name: &str, token: &str) -> io::Result<FakeRepository> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State {
            full_name: full_name.to_string(),
            token: token.to_string(),
            files: BTreeMap::new(),
            faults: VecDeque::new(),
            requests: Vec::new(),
            commits: 0,
        }));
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

    /// A file already in the repository.
    pub fn put_file(&self, path: &str, bytes: &[u8]) {
        self.lock().files.insert(path.to_string(), bytes.to_vec());
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.lock().files.get(path).cloned()
    }

    /// Every path in the repository.
    pub fn paths(&self) -> Vec<String> {
        self.lock().files.keys().cloned().collect()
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
        302 => "Found",
        307 => "Temporary Redirect",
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

async fn write_reply(socket: &mut TcpStream, reply: Reply) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.status,
        reason(reply.status),
        reply.body.len()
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
    let reply = match fault {
        Some(RepositoryFault::Hang) => {
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            return;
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
            if let Some(path) = file_path(&request.path, &state) {
                state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .files
                    .insert(path, bytes);
            }
            handle(&request, &state)
        }
        None => handle(&request, &state),
    };
    write_reply(&mut socket, reply).await;
}

/// The file path a contents URL names in this repository, if it names one.
fn file_path(url_path: &str, state: &Arc<Mutex<State>>) -> Option<String> {
    let full_name = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .full_name
        .clone();
    url_path
        .strip_prefix(&format!("/repos/{full_name}/contents/"))
        .map(str::to_string)
}

fn blob_sha(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    digest[..20].iter().map(|b| format!("{b:02x}")).collect()
}

/// The file's JSON as GitHub describes it.
fn content_json(full_name: &str, path: &str, bytes: &[u8]) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({
        "type": "file",
        "name": name,
        "path": path,
        "sha": blob_sha(bytes),
        "size": bytes.len(),
        "url": format!("https://api.example.test/repos/{full_name}/contents/{path}"),
        "html_url": format!("https://example.test/{full_name}/blob/main/{path}"),
        "git_url": format!("https://api.example.test/repos/{full_name}/git/blobs/{}", blob_sha(bytes)),
        "download_url": format!("https://raw.example.test/{full_name}/main/{path}"),
    })
}

/// The answer to `request` from the repository's state.
fn handle(request: &SeenRequest, state: &Arc<Mutex<State>>) -> Reply {
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let authorised =
        request.headers.get("authorization") == Some(&format!("Bearer {}", state.token));
    if !authorised {
        return Reply::json(401, &json!({"message": "Bad credentials", "status": "401"}));
    }
    let versioned = request.headers.get("accept").map(String::as_str)
        == Some("application/vnd.github+json")
        && request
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
    if request.path == format!("/repos/{full_name}") && request.method == "GET" {
        return Reply::json(200, &json!({"full_name": full_name, "private": true}));
    }
    let Some(path) = request
        .path
        .strip_prefix(&format!("/repos/{full_name}/contents/"))
        .map(str::to_string)
    else {
        return not_found();
    };
    match request.method.as_str() {
        "GET" => match state.files.get(&path) {
            Some(bytes) => {
                let mut answer = content_json(&full_name, &path, bytes);
                let wrapped: String = base64::encode(bytes)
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
            if state.files.contains_key(&path) && body.get("sha").is_none() {
                return Reply::json(
                    422,
                    &json!({"message": "Invalid request.\n\n\"sha\" wasn't supplied.", "status": "422"}),
                );
            }
            state.commits += 1;
            let commit = format!("{:040x}", state.commits);
            let answer = json!({
                "content": content_json(&full_name, &path, &bytes),
                "commit": {"sha": commit, "message": body["message"]},
            });
            state.files.insert(path, bytes);
            Reply::json(201, &answer)
        }
        _ => not_found(),
    }
}
