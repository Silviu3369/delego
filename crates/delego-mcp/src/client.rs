//! Discovering a tool server and calling one reviewed tool, each in one bounded exchange.
//!
//! Each exchange opens its own connection and closes it: no session outlives a call, so a
//! changed server is seen at the next call. The era is detected by `rmcp` as the specification
//! says: the modern `server/discover` first, the legacy `initialize` when the server refuses it.

use crate::transport::{DelegoHttp, Failure};
use crate::{Discovery, McpError, McpLimits, Reviewed, ServerTool, ToolAnswer, tool_digest};
use delego_models::egress::HttpClient;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, ContentBlock, Implementation,
    PaginatedRequestParams, ProtocolVersion, Tool,
};
use rmcp::service::{ClientInitializeError, RoleClient, RunningService, ServiceError};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::common::client_side_sse::NeverRetry;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Map, Value};
use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Connection = RunningService<RoleClient, ClientConfig>;

/// Runs `work` within the time limit, reporting the transport's precise reason first.
async fn bounded<T>(
    limits: &McpLimits,
    failure: &Failure,
    work: impl Future<Output = Result<T, McpError>>,
) -> Result<T, McpError> {
    match tokio::time::timeout(limits.time_limit, work).await {
        Err(_) => Err(McpError::Timeout),
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(failure.take().unwrap_or(error)),
    }
}

fn from_service(error: ServiceError) -> McpError {
    match error {
        ServiceError::McpError(data) => McpError::Server {
            code: i64::from(data.code.0),
            message: data.message.to_string(),
        },
        ServiceError::Timeout { .. } => McpError::Timeout,
        ServiceError::TransportSend(error) => McpError::Unreachable(error.to_string()),
        ServiceError::TransportClosed => {
            McpError::Unreachable("the connection to the tool server ended".to_string())
        }
        ServiceError::Cancelled { .. } => {
            McpError::Unreachable("the exchange was cancelled".to_string())
        }
        ServiceError::UnexpectedResponse => {
            McpError::Malformed("an answer of the wrong kind".to_string())
        }
        other => McpError::Malformed(other.to_string()),
    }
}

fn from_initialize(error: ClientInitializeError) -> McpError {
    match error {
        ClientInitializeError::JsonRpcError(data) => McpError::Server {
            code: i64::from(data.code.0),
            message: data.message.to_string(),
        },
        ClientInitializeError::LegacyFallbackFailed { fallback, .. } => from_initialize(*fallback),
        ClientInitializeError::NoCompatibleProtocolVersion { .. }
        | ClientInitializeError::NoPreferredProtocolVersion => McpError::Unsupported(
            "the tool server speaks no protocol revision Delego speaks".to_string(),
        ),
        ClientInitializeError::ConnectionClosed(reason) => McpError::Unreachable(reason),
        ClientInitializeError::TransportError { error, .. } => {
            McpError::Unreachable(error.to_string())
        }
        other => McpError::Malformed(other.to_string()),
    }
}

/// Opens an exchange with the server at `url`, in whichever era it speaks.
async fn connect(
    http: Arc<HttpClient>,
    url: &str,
    limits: &McpLimits,
) -> Result<(Connection, Failure), McpError> {
    let (client, failure) = DelegoHttp::new(http, limits.max_message_bytes);
    let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string())
        .max_sse_event_size(limits.max_message_bytes)
        .reinit_on_expired_session(false);
    // No hidden retries: a stream that ends is the end of the exchange.
    config.retry_config = Arc::new(NeverRetry::default());
    let transport = StreamableHttpClientTransport::with_client(client, config);
    let identity = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("delego", env!("CARGO_PKG_VERSION")),
    );
    let lifecycle = ClientLifecycleMode::Auto {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        legacy_version: Some(ProtocolVersion::LATEST_WITH_INITIALIZE),
    };
    let connection = identity
        .serve_with_lifecycle(transport, lifecycle)
        .await
        .map_err(|error| failure.take().unwrap_or_else(|| from_initialize(error)))?;
    Ok((connection, failure))
}

fn server_tool(tool: Tool) -> Result<ServerTool, McpError> {
    let name = tool.name.to_string();
    let description = tool
        .description
        .as_deref()
        .map(str::to_string)
        .unwrap_or_default();
    let input_schema = Value::Object((*tool.input_schema).clone());
    let digest = tool_digest(&name, &description, &input_schema)?;
    Ok(ServerTool {
        name,
        title: tool.title,
        description,
        input_schema,
        annotations: tool
            .annotations
            .and_then(|annotations| serde_json::to_value(annotations).ok())
            .unwrap_or(Value::Null),
        digest,
    })
}

/// Every tool the server lists, within the page and tool limits.
async fn tools(connection: &Connection, limits: &McpLimits) -> Result<Vec<ServerTool>, McpError> {
    let mut listed = Vec::new();
    let mut cursor = None;
    for _ in 0..limits.max_pages {
        let page = connection
            .peer()
            .list_tools(Some(PaginatedRequestParams::default().with_cursor(cursor)))
            .await
            .map_err(from_service)?;
        for tool in page.tools {
            if listed.len() == limits.max_tools {
                return Err(McpError::TooLarge(format!(
                    "a tool list of more than {} tools",
                    limits.max_tools
                )));
            }
            listed.push(server_tool(tool)?);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(listed);
        }
    }
    Err(McpError::TooLarge(format!(
        "a tool list of more than {} pages",
        limits.max_pages
    )))
}

/// What the server at `url` is and which tools it lists (for the person's review).
pub async fn discover(
    http: Arc<HttpClient>,
    url: &str,
    limits: &McpLimits,
) -> Result<Discovery, McpError> {
    let failure = Failure::default();
    let work = async {
        let (connection, transport_failure) = connect(http, url, limits).await?;
        let result = async {
            let info = connection.peer().peer_info().ok_or_else(|| {
                McpError::Malformed("the tool server did not say what it is".to_string())
            })?;
            let tools = tools(&connection, limits).await?;
            Ok(Discovery {
                protocol_version: info.protocol_version.as_str().to_string(),
                server_name: info
                    .server_info
                    .as_ref()
                    .map(|server| server.name.clone())
                    .unwrap_or_default(),
                server_version: info
                    .server_info
                    .as_ref()
                    .map(|server| server.version.clone())
                    .unwrap_or_default(),
                tools,
            })
        }
        .await;
        let _ = connection.cancel().await;
        result.map_err(|error| transport_failure.take().unwrap_or(error))
    };
    bounded(limits, &failure, work).await
}

/// Why a call failed, and whether its `tools/call` request had been sent when it did: once sent,
/// the tool's effect may have happened, whatever the error says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallFailure {
    pub error: McpError,
    pub sent: bool,
}

impl fmt::Display for CallFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for CallFailure {}

/// Calls `tool` with `arguments`, only if the server still lists it exactly as reviewed.
pub async fn call_reviewed(
    http: Arc<HttpClient>,
    url: &str,
    tool: &Reviewed,
    arguments: Map<String, Value>,
    limits: &McpLimits,
) -> Result<ToolAnswer, CallFailure> {
    let failure = Failure::default();
    let sent = AtomicBool::new(false);
    let work = async {
        let (connection, transport_failure) = connect(http, url, limits).await?;
        let result = async {
            let listed = tools(&connection, limits).await?;
            let current = listed
                .iter()
                .find(|listed| listed.name == tool.name)
                .ok_or_else(|| McpError::Missing {
                    tool: tool.name.clone(),
                })?;
            if current.digest != tool.digest {
                return Err(McpError::Changed {
                    tool: tool.name.clone(),
                });
            }
            // From here on the tool may act: a failure no longer proves nothing happened.
            sent.store(true, Ordering::SeqCst);
            let response = connection
                .peer()
                .call_tool_once(
                    CallToolRequestParams::new(tool.name.clone()).with_arguments(arguments),
                )
                .await
                .map_err(from_service)?;
            let rmcp::model::CallToolResponse::Complete(result) = response else {
                return Err(McpError::Unsupported(
                    "a tool that asks for more input or starts a task".to_string(),
                ));
            };
            let text = result
                .content
                .iter()
                .map(|block| match block {
                    ContentBlock::Text(text) => text.text.clone(),
                    _ => "[a non-text block, not read]".to_string(),
                })
                .collect::<Vec<_>>()
                .join("\n");
            Ok(ToolAnswer {
                text,
                structured: result.structured_content,
                is_error: result.is_error.unwrap_or(false),
            })
        }
        .await;
        let _ = connection.cancel().await;
        result.map_err(|error| transport_failure.take().unwrap_or(error))
    };
    bounded(limits, &failure, work)
        .await
        .map_err(|error| CallFailure {
            error,
            sent: sent.load(Ordering::SeqCst),
        })
}
