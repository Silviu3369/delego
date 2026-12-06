//! A fake provider for tests and development builds (`dev-fakes`, never in a release build): a
//! loopback HTTP/1.1 server that answers each request with the next scripted reply, usually a
//! recorded response from `fixtures/providers`, and keeps every request it received. Since M6
//! T6.9 a fake may instead answer each request with what a test's function makes of its body, so
//! several runs at once can share one fake, each getting its own turns, and a turn can name what
//! only the request says (an id Delego gave the run).

use serde_json::Value;
use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// The largest request head the fake reads.
const MAX_HEAD: usize = 64 * 1024;
/// Replies are written in pieces this small, so decoders see bodies split at odd places.
const WRITE_PIECE: usize = 61;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeReply {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl FakeReply {
    pub fn json(status: u16, body: &Value) -> Self {
        FakeReply {
            status,
            content_type: "application/json".to_string(),
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        }
    }

    pub fn sse(body: impl Into<Vec<u8>>) -> Self {
        FakeReply {
            status: 200,
            content_type: "text/event-stream".to_string(),
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// Step `n` of a recorded scenario: `<n>-response.json` or `.sse`, with the status and
    /// content type of `<n>-response-meta.json`.
    pub fn recorded(scenario: &Path, n: u32) -> io::Result<Self> {
        let meta: Value = serde_json::from_slice(&std::fs::read(
            scenario.join(format!("{n}-response-meta.json")),
        )?)
        .map_err(io::Error::other)?;
        let json = scenario.join(format!("{n}-response.json"));
        let body = if json.exists() {
            std::fs::read(json)?
        } else {
            std::fs::read(scenario.join(format!("{n}-response.sse")))?
        };
        let status = meta["status"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .ok_or_else(|| io::Error::other("recorded status missing"))?;
        Ok(FakeReply {
            status,
            content_type: meta["content_type"]
                .as_str()
                .unwrap_or("application/json")
                .to_string(),
            headers: Vec::new(),
            body,
        })
    }
}

/// Points the first tool call of a whole response (`<n>-response.json`) of `family` at another
/// tool, keeping everything else as it came (ids, opaque provider state). Tests use it to drive
/// fake tools with a provider turn from the fixtures; it knows each family's response shape so
/// that code outside this crate does not have to.
pub fn retarget_tool_call(
    family: &str,
    response: &mut Value,
    wire_name: &str,
    arguments: &Value,
) -> Result<(), String> {
    let call = match family {
        crate::adapters::openai_chat::FAMILY => {
            let call = response
                .pointer_mut("/choices/0/message/tool_calls/0/function")
                .ok_or("no tool call in the response")?;
            call["arguments"] = Value::String(arguments.to_string());
            call
        }
        crate::adapters::openai_responses::FAMILY => {
            let call = response
                .get_mut("output")
                .and_then(Value::as_array_mut)
                .and_then(|items| {
                    items
                        .iter_mut()
                        .find(|item| item["type"] == "function_call")
                })
                .ok_or("no function_call item in the response")?;
            call["arguments"] = Value::String(arguments.to_string());
            call
        }
        crate::adapters::anthropic_messages::FAMILY => {
            let call = response
                .get_mut("content")
                .and_then(Value::as_array_mut)
                .and_then(|blocks| blocks.iter_mut().find(|block| block["type"] == "tool_use"))
                .ok_or("no tool_use block in the response")?;
            call["input"] = arguments.clone();
            call
        }
        other => return Err(format!("unknown family `{other}`")),
    };
    call["name"] = Value::String(wire_name.to_string());
    Ok(())
}

/// A request as the fake received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedRequest {
    pub method: String,
    pub path: String,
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

type Shared<T> = Arc<Mutex<T>>;

/// What a fake answers a request with, from the request's body: `None` when it has nothing left
/// to say, which answers HTTP 500.
pub type Respond = Box<dyn FnMut(&[u8]) -> Option<FakeReply> + Send>;

pub struct FakeProvider {
    address: SocketAddr,
    received: Shared<Vec<ReceivedRequest>>,
    task: JoinHandle<()>,
}

impl FakeProvider {
    /// Listens on 127.0.0.1. When the script runs out, every request gets HTTP 500.
    pub async fn start(replies: Vec<FakeReply>) -> io::Result<FakeProvider> {
        let mut replies: VecDeque<FakeReply> = replies.into();
        FakeProvider::start_responding(Box::new(move |_| replies.pop_front())).await
    }

    /// Listens on 127.0.0.1 and answers each request with what `respond` makes of its body
    /// (M6 T6.9); `None` answers HTTP 500.
    pub async fn start_responding(respond: Respond) -> io::Result<FakeProvider> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let received: Shared<Vec<ReceivedRequest>> = Arc::default();
        let replies: Shared<Respond> = Arc::new(Mutex::new(respond));
        let log = received.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // One connection at a time: requests are answered in script order.
                let _ = serve(stream, &log, &replies).await;
            }
        });
        Ok(FakeProvider {
            address,
            received,
            task,
        })
    }

    /// `http://127.0.0.1:<port><prefix>`, for example with prefix `/v1`.
    pub fn base_url(&self, prefix: &str) -> String {
        format!("http://{}{prefix}", self.address)
    }

    pub fn received(&self) -> Vec<ReceivedRequest> {
        self.received
            .lock()
            .map(|log| log.clone())
            .unwrap_or_default()
    }
}

impl Drop for FakeProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

async fn serve(
    mut stream: TcpStream,
    log: &Shared<Vec<ReceivedRequest>>,
    replies: &Shared<Respond>,
) -> io::Result<()> {
    let mut buffer = Vec::new();
    let head_end = loop {
        if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break end;
        }
        if buffer.len() > MAX_HEAD {
            return Err(io::Error::other("request head too large"));
        }
        let mut piece = [0u8; 4096];
        let read = stream.read(&mut piece).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&piece[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or("").split(' ');
    let method = request_line.next().unwrap_or("").to_string();
    let path = request_line.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        let mut piece = [0u8; 4096];
        let read = stream.read(&mut piece).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&piece[..read]);
    }
    let reply = replies.lock().ok().and_then(|mut respond| respond(&body));
    if let Ok(mut log) = log.lock() {
        log.push(ReceivedRequest {
            method,
            path,
            headers,
            body,
        });
    }
    let reply = reply.unwrap_or_else(|| {
        FakeReply::json(
            500,
            &serde_json::json!({"error": {"message": "the fake provider's script ran out"}}),
        )
    });
    let mut head = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n",
        reply.status,
        reason(reply.status),
        reply.content_type,
        reply.body.len()
    );
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    for piece in reply.body.chunks(WRITE_PIECE) {
        stream.write_all(piece).await?;
        stream.flush().await?;
    }
    stream.shutdown().await
}
