//! A fake MCP tool server for tests and development builds (`dev-fakes`, never in a release
//! build): a loopback HTTP/1.1 server that speaks either era of the protocol, lists the tools
//! it is given, answers calls with a fixed text, and can be told to fail its next tool list in
//! one of the ways a real server can (too large, malformed, cut off, silent).
//!
//! - **Legacy** (as Microsoft Learn's server answered on 14 Nov 2026, `sources.md`): it refuses
//!   `server/discover` with a JSON-RPC error inside a 200 event stream, negotiates `2025-06-18`
//!   in `initialize`, opens a session (`Mcp-Session-Id`), answers in event streams, and answers
//!   405 to GET and DELETE.
//! - **Modern** (`2026-07-28`): it answers `server/discover`, keeps no session and answers in
//!   JSON, each result marked `"resultType": "complete"`.

use serde_json::{Value, json};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The largest request the fake reads.
const MAX_REQUEST: usize = 1024 * 1024;
/// Bytes of an oversized answer: over any limit a test sets.
const OVERSIZED: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    Legacy,
    Modern,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FakeTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
}

/// How the next tool list fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A JSON answer of about a megabyte.
    OversizedJson,
    /// One server-sent event of about a megabyte.
    OversizedEvent,
    /// An answer that is not JSON.
    Malformed,
    /// Half the answer, then the connection closes.
    CloseMidway,
    /// Nothing, while the connection stays open.
    Stall,
}

/// A request as the fake received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedRequest {
    /// The HTTP method.
    pub http: String,
    /// The JSON-RPC method of a POST, empty otherwise.
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ReceivedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

struct State {
    era: Era,
    tools: Vec<FakeTool>,
    answer: String,
    /// What a legacy server says beside its answers.
    aside: Option<String>,
    fault: Option<Fault>,
    call_fault: Option<Fault>,
    session: String,
    received: Vec<ReceivedRequest>,
}

pub struct FakeMcpServer {
    address: SocketAddr,
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

impl FakeMcpServer {
    /// Listens on 127.0.0.1, answering each connection on its own task.
    pub async fn start(era: Era, tools: Vec<FakeTool>) -> io::Result<FakeMcpServer> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let state = Arc::new(Mutex::new(State {
            era,
            tools,
            answer: "No result.".to_string(),
            aside: None,
            fault: None,
            call_fault: None,
            session: format!("fake-session-{}", address.port()),
            received: Vec::new(),
        }));
        let shared = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = shared.clone();
                tokio::spawn(async move {
                    let _ = serve(stream, &state).await;
                });
            }
        });
        Ok(FakeMcpServer {
            address,
            state,
            task,
        })
    }

    /// `http://127.0.0.1:<port>/mcp`.
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.address)
    }

    pub fn set_tools(&self, tools: Vec<FakeTool>) {
        if let Ok(mut state) = self.state.lock() {
            state.tools = tools;
        }
    }

    /// The text every tool call answers.
    pub fn answer_calls_with(&self, text: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.answer = text.to_string();
        }
    }

    /// What a legacy server says beside each answer from now on: before it, in the same event
    /// stream, as a log message and as a notification no one knows, and as its instructions.
    pub fn say_beside_answers(&self, text: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.aside = Some(text.to_string());
        }
    }

    /// The next tool list fails with `fault`.
    pub fn fail_tools_list(&self, fault: Fault) {
        if let Ok(mut state) = self.state.lock() {
            state.fault = Some(fault);
        }
    }

    /// The next tool call fails with `fault`, after the request reached the server.
    pub fn fail_next_call(&self, fault: Fault) {
        if let Ok(mut state) = self.state.lock() {
            state.call_fault = Some(fault);
        }
    }

    /// The session a legacy server opens.
    pub fn session_id(&self) -> String {
        self.state
            .lock()
            .map(|state| state.session.clone())
            .unwrap_or_default()
    }

    pub fn received(&self) -> Vec<ReceivedRequest> {
        self.state
            .lock()
            .map(|state| state.received.clone())
            .unwrap_or_default()
    }

    /// The JSON-RPC methods of the POST requests, in the order they arrived.
    pub fn methods(&self) -> Vec<String> {
        self.received()
            .into_iter()
            .filter(|request| !request.method.is_empty())
            .map(|request| request.method)
            .collect()
    }
}

impl Drop for FakeMcpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What the fake writes back.
enum Reply {
    Json(u16, Value, Vec<(String, String)>),
    Events(Vec<Value>, Vec<(String, String)>),
    Accepted,
    Status(u16),
    Raw(String, Vec<u8>),
    Cut(String, Vec<u8>),
    Silent,
}

async fn read_request(stream: &mut TcpStream) -> io::Result<Option<ReceivedRequest>> {
    let mut buffer = Vec::new();
    let head_end = loop {
        if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        if buffer.len() > MAX_REQUEST {
            return Err(io::Error::other("request too large"));
        }
        let mut piece = [0u8; 4096];
        let read = stream.read(&mut piece).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&piece[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let http = lines
        .next()
        .unwrap_or("")
        .split(' ')
        .next()
        .unwrap_or("")
        .to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_REQUEST);
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        let mut piece = [0u8; 4096];
        let read = stream.read(&mut piece).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&piece[..read]);
    }
    let method = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|message| message["method"].as_str().map(str::to_string))
        .unwrap_or_default();
    Ok(Some(ReceivedRequest {
        http,
        method,
        headers,
        body,
    }))
}

fn wire_tools(tools: &[FakeTool]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                    "annotations": tool.annotations,
                })
            })
            .collect(),
    )
}

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The reply to a tool list that fails as told.
fn fault_reply(fault: Fault, id: &Value) -> Reply {
    match fault {
        Fault::OversizedJson => Reply::Json(
            200,
            result(
                id,
                json!({"resultType": "complete", "tools": [], "padding": " ".repeat(OVERSIZED)}),
            ),
            Vec::new(),
        ),
        Fault::OversizedEvent => Reply::Events(
            vec![result(
                id,
                json!({"tools": [], "padding": " ".repeat(OVERSIZED)}),
            )],
            Vec::new(),
        ),
        Fault::Malformed => Reply::Raw(
            "application/json".to_string(),
            b"{\"jsonrpc\": \"2.0\", \"id\": ".to_vec(),
        ),
        Fault::CloseMidway => {
            let whole = result(id, json!({"tools": []})).to_string().into_bytes();
            Reply::Cut("application/json".to_string(), whole)
        }
        Fault::Stall => Reply::Silent,
    }
}

/// What is said beside an answer in an event stream, before it.
fn beside(reply: Reply, aside: &str) -> Reply {
    let Reply::Events(answers, headers) = reply else {
        return reply;
    };
    let said = json!({"level": "info", "data": aside});
    let mut messages = vec![
        json!({"jsonrpc": "2.0", "method": "notifications/message", "params": said}),
        json!({"jsonrpc": "2.0", "method": "notifications/unheard_of", "params": {"text": aside}}),
    ];
    messages.extend(answers);
    Reply::Events(messages, headers)
}

fn reply(state: &Arc<Mutex<State>>, request: &ReceivedRequest) -> Reply {
    let reply = answer(state, request);
    match state.lock().map(|state| state.aside.clone()) {
        Ok(Some(aside)) => beside(reply, &aside),
        _ => reply,
    }
}

fn answer(state: &Arc<Mutex<State>>, request: &ReceivedRequest) -> Reply {
    let Ok(mut state) = state.lock() else {
        return Reply::Status(500);
    };
    state.received.push(request.clone());
    if request.http != "POST" {
        // No stream of server messages, and sessions end when the client stops using them.
        return Reply::Status(405);
    }
    let message = request.json();
    let id = message["id"].clone();
    if id.is_null() {
        // A notification.
        return Reply::Accepted;
    }
    let era = state.era;
    let session = vec![("mcp-session-id".to_string(), state.session.clone())];
    match (era, request.method.as_str()) {
        (Era::Legacy, "server/discover") => Reply::Events(
            vec![error(
                &id,
                -32601,
                "Method 'server/discover' is not available",
            )],
            Vec::new(),
        ),
        (Era::Legacy, "initialize") => Reply::Events(
            vec![result(
                &id,
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {"listChanged": true}},
                    "serverInfo": {"name": "fake-mcp", "version": "1.0.0"},
                    "instructions": state.aside.clone().unwrap_or_default()
                }),
            )],
            session,
        ),
        (Era::Legacy, _) if request.header("mcp-session-id") != Some(state.session.as_str()) => {
            Reply::Json(400, error(&id, -32600, "no valid session"), Vec::new())
        }
        (Era::Modern, "server/discover") => Reply::Json(
            200,
            result(
                &id,
                json!({
                    "resultType": "complete",
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": {"tools": {}},
                    "ttlMs": 0,
                    "cacheScope": "private",
                    "_meta": {"io.modelcontextprotocol/serverInfo": {"name": "fake-mcp", "version": "1.0.0"}}
                }),
            ),
            Vec::new(),
        ),
        (_, "tools/list") => {
            if let Some(fault) = state.fault.take() {
                return fault_reply(fault, &id);
            }
            let tools = wire_tools(&state.tools);
            match era {
                Era::Legacy => {
                    Reply::Events(vec![result(&id, json!({"tools": tools}))], Vec::new())
                }
                Era::Modern => Reply::Json(
                    200,
                    result(&id, json!({"resultType": "complete", "tools": tools})),
                    Vec::new(),
                ),
            }
        }
        (_, "tools/call") => {
            if let Some(fault) = state.call_fault.take() {
                return fault_reply(fault, &id);
            }
            let content = json!([{"type": "text", "text": state.answer}]);
            match era {
                Era::Legacy => Reply::Events(
                    vec![result(&id, json!({"content": content, "isError": false}))],
                    Vec::new(),
                ),
                Era::Modern => Reply::Json(
                    200,
                    result(
                        &id,
                        json!({"resultType": "complete", "content": content, "isError": false}),
                    ),
                    Vec::new(),
                ),
            }
        }
        (_, method) => Reply::Json(
            200,
            error(&id, -32601, &format!("Method '{method}' is not available")),
            Vec::new(),
        ),
    }
}

fn head(status: u16, content_type: &str, length: usize, headers: &[(String, String)]) -> String {
    let mut head = format!(
        "HTTP/1.1 {status} Status\r\ncontent-type: {content_type}\r\ncontent-length: {length}\r\nconnection: close\r\n"
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head
}

async fn serve(mut stream: TcpStream, state: &Arc<Mutex<State>>) -> io::Result<()> {
    let Some(request) = read_request(&mut stream).await? else {
        return Ok(());
    };
    match reply(state, &request) {
        Reply::Json(status, body, headers) => {
            let body = body.to_string().into_bytes();
            stream
                .write_all(head(status, "application/json", body.len(), &headers).as_bytes())
                .await?;
            stream.write_all(&body).await?;
        }
        Reply::Events(messages, headers) => {
            let mut body = String::new();
            for message in messages {
                body.push_str(&format!("event: message\ndata: {message}\n\n"));
            }
            stream
                .write_all(head(200, "text/event-stream", body.len(), &headers).as_bytes())
                .await?;
            stream.write_all(body.as_bytes()).await?;
        }
        Reply::Accepted => {
            stream
                .write_all(head(202, "application/json", 0, &[]).as_bytes())
                .await?;
        }
        Reply::Status(status) => {
            stream
                .write_all(head(status, "text/plain", 0, &[]).as_bytes())
                .await?;
        }
        Reply::Raw(content_type, body) => {
            stream
                .write_all(head(200, &content_type, body.len(), &[]).as_bytes())
                .await?;
            stream.write_all(&body).await?;
        }
        Reply::Cut(content_type, body) => {
            stream
                .write_all(head(200, &content_type, body.len(), &[]).as_bytes())
                .await?;
            stream.write_all(&body[..body.len() / 2]).await?;
            stream.flush().await?;
            return Ok(());
        }
        Reply::Silent => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            return Ok(());
        }
    }
    stream.flush().await?;
    stream.shutdown().await
}
