//! `rmcp`'s HTTP backend, written over Delego's egress client (ADR-014 as amended at M5 T5.0).
//!
//! Invariants protected here:
//! - Every request goes through [`HttpClient::send`]: the caller's localities, TLS, resolver,
//!   redirect policy and time limits apply; nothing here opens a connection.
//! - Every body is bounded before it is parsed: a JSON answer at most the message limit, an
//!   error answer at most [`MAX_ERROR_BYTES`], each server-sent event at most the message limit
//!   (Delego's own SSE parser, `delego_models::sse`).
//! - An event whose data is not JSON is malformed and ends the stream: a JSON-RPC message never
//!   reaches `rmcp` repaired or half read.
//! - The first precise reason an exchange failed (refused, too large, malformed, unreachable) is
//!   kept in [`Failure`], so the caller reports it rather than `rmcp`'s generic error.

use crate::McpError;
use delego_models::egress::{EgressError, HttpClient, HttpRequest, HttpResponse, Method};
use delego_models::sse::{SseError as ParseError, SseLimits, SseParser};
use futures::StreamExt;
use futures::stream::BoxStream;
use http::{HeaderName, HeaderValue};
use rmcp::model::{ClientJsonRpcMessage, ClientRequest, ErrorData, ServerJsonRpcMessage};
use rmcp::transport::common::http_header::{
    EVENT_STREAM_MIME_TYPE, HEADER_LAST_EVENT_ID, HEADER_SESSION_ID, JSON_MIME_TYPE,
};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
};
use sse_stream::{Error as SseError, Sse};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// The most of an error answer read, to find a JSON-RPC error in it.
pub(crate) const MAX_ERROR_BYTES: usize = 64 * 1024;

/// The first precise reason an exchange failed.
#[derive(Clone, Default)]
pub(crate) struct Failure(Arc<Mutex<Option<McpError>>>);

impl Failure {
    fn note(&self, error: McpError) {
        if let Ok(mut slot) = self.0.lock()
            && slot.is_none()
        {
            *slot = Some(error);
        }
    }

    pub(crate) fn take(&self) -> Option<McpError> {
        self.0.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// What an egress failure means for a tool server.
fn from_egress(error: &EgressError) -> McpError {
    match error {
        EgressError::Refused(reason) => McpError::Refused(reason.clone()),
        EgressError::Config(reason) => McpError::Refused(format!("configuration: {reason}")),
        EgressError::Timeout(_) => McpError::Timeout,
        EgressError::TooLarge(what) => McpError::TooLarge((*what).to_string()),
        EgressError::Transport(reason) => McpError::Unreachable(reason.clone()),
    }
}

#[derive(Clone)]
pub(crate) struct DelegoHttp {
    http: Arc<HttpClient>,
    max_message_bytes: usize,
    failure: Failure,
}

impl DelegoHttp {
    pub(crate) fn new(http: Arc<HttpClient>, max_message_bytes: usize) -> (Self, Failure) {
        let failure = Failure::default();
        (
            DelegoHttp {
                http,
                max_message_bytes,
                failure: failure.clone(),
            },
            failure,
        )
    }

    /// Records `error` as the reason and gives `rmcp` an error to stop on.
    fn fail(&self, error: McpError) -> StreamableHttpError<EgressError> {
        let text = error.to_string();
        self.failure.note(error);
        StreamableHttpError::UnexpectedServerResponse(Cow::Owned(text))
    }

    async fn send(
        &self,
        method: Method,
        uri: &str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Result<HttpResponse, StreamableHttpError<EgressError>> {
        self.http
            .send(HttpRequest {
                method,
                url: uri.to_string(),
                headers,
                body,
            })
            .await
            .map_err(|error| {
                self.failure.note(from_egress(&error));
                StreamableHttpError::Client(error)
            })
    }

    /// The whole body, refused once it is larger than `max`.
    async fn bounded_body(
        &self,
        response: &mut HttpResponse,
        max: usize,
        what: &str,
    ) -> Result<Vec<u8>, StreamableHttpError<EgressError>> {
        let mut body = Vec::new();
        loop {
            match response.next_chunk().await {
                Ok(None) => return Ok(body),
                Ok(Some(chunk)) => {
                    body.extend_from_slice(&chunk);
                    if body.len() > max {
                        return Err(
                            self.fail(McpError::TooLarge(format!("{what} over {max} bytes")))
                        );
                    }
                }
                Err(error) => {
                    self.failure.note(from_egress(&error));
                    return Err(StreamableHttpError::Client(error));
                }
            }
        }
    }

    /// The server's events, parsed by Delego's SSE parser within the event limit.
    fn events(
        &self,
        response: HttpResponse,
        max_event_bytes: usize,
    ) -> BoxStream<'static, Result<Sse, SseError>> {
        let parser = SseParser::new(SseLimits {
            max_event_bytes,
            max_stream_bytes: usize::MAX,
        });
        let state = EventState {
            response,
            parser: Some(parser),
            pending: VecDeque::new(),
            failure: self.failure.clone(),
            done: false,
        };
        futures::stream::unfold(state, next_event).boxed()
    }
}

struct EventState {
    response: HttpResponse,
    parser: Option<SseParser>,
    pending: VecDeque<Sse>,
    failure: Failure,
    done: bool,
}

fn body_error(error: McpError) -> SseError {
    SseError::Body(Box::new(error))
}

async fn next_event(mut state: EventState) -> Option<(Result<Sse, SseError>, EventState)> {
    loop {
        if let Some(event) = state.pending.pop_front() {
            return Some((Ok(event), state));
        }
        if state.done {
            return None;
        }
        let chunk = state.response.next_chunk().await;
        let parser = state.parser.as_mut()?;
        match chunk {
            Ok(Some(bytes)) => match parser.feed(&bytes) {
                Ok(events) => {
                    let retry = parser.retry();
                    for event in events {
                        // An event that carries data must carry a JSON-RPC message. A priming
                        // event (an id and no data) is passed on as it is.
                        if !event.data.is_empty()
                            && serde_json::from_str::<serde_json::Value>(&event.data).is_err()
                        {
                            let error =
                                McpError::Malformed("an event that is not JSON".to_string());
                            state.failure.note(error.clone());
                            state.done = true;
                            return Some((Err(body_error(error)), state));
                        }
                        state.pending.push_back(Sse {
                            event: Some(event.event),
                            data: Some(event.data),
                            id: (!event.id.is_empty()).then_some(event.id),
                            retry,
                        });
                    }
                }
                Err(error) => {
                    let error = match error {
                        ParseError::EventTooLarge | ParseError::StreamTooLarge => {
                            McpError::TooLarge("a server-sent event over the limit".to_string())
                        }
                        ParseError::InvalidUtf8 => {
                            McpError::Malformed("an event that is not UTF-8".to_string())
                        }
                    };
                    state.failure.note(error.clone());
                    state.done = true;
                    return Some((Err(body_error(error)), state));
                }
            },
            Ok(None) => {
                state.done = true;
                if let Some(parser) = state.parser.take()
                    && parser.finish().cut_off
                {
                    // The stream stopped inside an event: that event is dropped (WHATWG), and
                    // the exchange is reported as cut off.
                    state.failure.note(McpError::Unreachable(
                        "the answer stopped in the middle of an event".to_string(),
                    ));
                }
            }
            Err(error) => {
                let reason = from_egress(&error);
                state.failure.note(reason.clone());
                state.done = true;
                return Some((Err(body_error(reason)), state));
            }
        }
    }
}

fn header<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn request_headers(
    accept: &str,
    session_id: Option<&str>,
    auth_header: Option<String>,
    custom_headers: HashMap<HeaderName, HeaderValue>,
) -> Vec<(String, String)> {
    let mut headers = vec![("accept".to_string(), accept.to_string())];
    for (name, value) in custom_headers {
        if let Ok(value) = value.to_str() {
            headers.push((name.as_str().to_string(), value.to_string()));
        }
    }
    if let Some(session_id) = session_id {
        headers.push((HEADER_SESSION_ID.to_string(), session_id.to_string()));
    }
    if let Some(token) = auth_header {
        headers.push(("authorization".to_string(), format!("Bearer {token}")));
    }
    headers
}

/// A legacy server refuses the modern `server/discover` with a client error that is not a
/// JSON-RPC error (an empty body, plain text). The specification's backward compatibility
/// treats it as legacy: the refusal is given to `rmcp` as a JSON-RPC error for that request,
/// so its lifecycle falls back to `initialize`.
fn legacy_discover_refusal(
    message: &ClientJsonRpcMessage,
    session_attached: bool,
    status: u16,
    body: &str,
) -> Option<StreamableHttpPostResponse> {
    if session_attached || !(400..500).contains(&status) || status == 401 || status == 403 {
        return None;
    }
    let ClientJsonRpcMessage::Request(request) = message else {
        return None;
    };
    if !matches!(request.request, ClientRequest::DiscoverRequest(_)) {
        return None;
    }
    let error = match serde_json::from_str::<ServerJsonRpcMessage>(body) {
        Ok(ServerJsonRpcMessage::Error(error)) => error.error,
        _ => {
            ErrorData::invalid_request(format!("server/discover refused with HTTP {status}"), None)
        }
    };
    Some(StreamableHttpPostResponse::Json(
        ServerJsonRpcMessage::error(error, Some(request.id.clone())),
        None,
    ))
}

fn expects_no_reply(message: &ClientJsonRpcMessage) -> bool {
    matches!(
        message,
        ClientJsonRpcMessage::Notification(_)
            | ClientJsonRpcMessage::Response(_)
            | ClientJsonRpcMessage::Error(_)
    )
}

impl StreamableHttpClient for DelegoHttp {
    type Error = EgressError;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        self.post_message_with_max_sse_event_size(
            uri,
            message,
            session_id,
            auth_header,
            custom_headers,
            self.max_message_bytes,
        )
        .await
    }

    async fn post_message_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
        max_sse_event_size: usize,
    ) -> Result<StreamableHttpPostResponse, StreamableHttpError<Self::Error>> {
        let session_attached = session_id.is_some();
        let mut headers = request_headers(
            &[EVENT_STREAM_MIME_TYPE, JSON_MIME_TYPE].join(", "),
            session_id.as_deref(),
            auth_header,
            custom_headers,
        );
        headers.push(("content-type".to_string(), JSON_MIME_TYPE.to_string()));
        let body = serde_json::to_vec(&message)?;
        let mut response = self.send(Method::Post, &uri, headers, body).await?;
        let status = response.status;
        if status == 202 || status == 204 {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if status == 404 && session_attached {
            return Err(StreamableHttpError::SessionExpired);
        }
        let content_type = header(&response, "content-type").map(str::to_string);
        let session = header(&response, HEADER_SESSION_ID).map(str::to_string);
        let is_json = content_type
            .as_deref()
            .is_some_and(|value| value.starts_with(JSON_MIME_TYPE));
        if !(200..300).contains(&status) {
            let body = self
                .bounded_body(&mut response, MAX_ERROR_BYTES, "an error answer")
                .await?;
            let body = String::from_utf8_lossy(&body).to_string();
            if let Some(refusal) =
                legacy_discover_refusal(&message, session_attached, status, &body)
            {
                return Ok(refusal);
            }
            if status == 401 || status == 403 {
                return Err(self.fail(McpError::Refused(format!(
                    "the tool server asks for authorisation (HTTP {status}); Delego does not sign in to tool servers"
                ))));
            }
            if is_json
                && let Ok(error @ ServerJsonRpcMessage::Error(_)) =
                    serde_json::from_str::<ServerJsonRpcMessage>(&body)
            {
                return Ok(StreamableHttpPostResponse::Json(error, session));
            }
            return Err(self.fail(McpError::Server {
                code: i64::from(status),
                message: format!("HTTP {status}"),
            }));
        }
        match content_type.as_deref() {
            Some(value) if value.starts_with(EVENT_STREAM_MIME_TYPE) => Ok(
                StreamableHttpPostResponse::Sse(self.events(response, max_sse_event_size), session),
            ),
            Some(value) if value.starts_with(JSON_MIME_TYPE) => {
                let body = self
                    .bounded_body(&mut response, self.max_message_bytes, "an answer")
                    .await?;
                match serde_json::from_slice::<ServerJsonRpcMessage>(&body) {
                    Ok(parsed) => Ok(StreamableHttpPostResponse::Json(parsed, session)),
                    Err(_) if expects_no_reply(&message) => {
                        Ok(StreamableHttpPostResponse::Accepted)
                    }
                    Err(error) => Err(self.fail(McpError::Malformed(format!(
                        "an answer that is not a JSON-RPC message: {error}"
                    )))),
                }
            }
            _ if expects_no_reply(&message) => Ok(StreamableHttpPostResponse::Accepted),
            other => Err(self.fail(McpError::Malformed(format!(
                "an answer of type {}",
                other.unwrap_or("none")
            )))),
        }
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<(), StreamableHttpError<Self::Error>> {
        // Closing a legacy session is a courtesy: its failure is not the exchange's.
        let headers = request_headers(
            JSON_MIME_TYPE,
            Some(&session_id),
            auth_header,
            custom_headers,
        );
        let response = self
            .http
            .send(HttpRequest {
                method: Method::Delete,
                url: uri.to_string(),
                headers,
                body: Vec::new(),
            })
            .await
            .map_err(StreamableHttpError::Client)?;
        match response.status {
            405 => Err(StreamableHttpError::ServerDoesNotSupportDeleteSession),
            status if (200..300).contains(&status) => Ok(()),
            status => Err(StreamableHttpError::UnexpectedServerResponse(Cow::Owned(
                format!("HTTP {status} to closing the session"),
            ))),
        }
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
    ) -> Result<BoxStream<'static, Result<Sse, SseError>>, StreamableHttpError<Self::Error>> {
        self.get_stream_with_max_sse_event_size(
            uri,
            session_id,
            last_event_id,
            auth_header,
            custom_headers,
            self.max_message_bytes,
        )
        .await
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        custom_headers: HashMap<HeaderName, HeaderValue>,
        max_sse_event_size: usize,
    ) -> Result<BoxStream<'static, Result<Sse, SseError>>, StreamableHttpError<Self::Error>> {
        // The optional stream of server messages: a server without one answers 405, which is
        // not a failure of the exchange.
        let mut headers = request_headers(
            &[EVENT_STREAM_MIME_TYPE, JSON_MIME_TYPE].join(", "),
            session_id.as_deref(),
            auth_header,
            custom_headers,
        );
        if let Some(last_event_id) = last_event_id {
            headers.push((HEADER_LAST_EVENT_ID.to_string(), last_event_id));
        }
        let response = self
            .http
            .send(HttpRequest {
                method: Method::Get,
                url: uri.to_string(),
                headers,
                body: Vec::new(),
            })
            .await
            .map_err(StreamableHttpError::Client)?;
        let is_events = header(&response, "content-type")
            .is_some_and(|value| value.starts_with(EVENT_STREAM_MIME_TYPE));
        match response.status {
            405 => Err(StreamableHttpError::ServerDoesNotSupportSse),
            status if (200..300).contains(&status) && is_events => {
                Ok(self.events(response, max_sse_event_size))
            }
            status => Err(StreamableHttpError::UnexpectedServerResponse(Cow::Owned(
                format!("HTTP {status} to the stream of server messages"),
            ))),
        }
    }
}
