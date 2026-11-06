//! The model gateway over HTTP (architecture.md §5.6): one protocol adapter, one endpoint, the
//! egress client of `egress`. The credential is resolved right before the request and goes only
//! into its header; it is never kept, logged or returned.

use crate::adapters::{AdapterOptions, ProtocolAdapter};
use crate::egress::{EgressError, EgressRules, HttpClient, HttpRequest, Method};
use crate::message::{ModelError, ModelGateway, ModelRequest, StreamEvent};
use delego_domain::Locality;
pub use delego_secrets::CredentialRef;
use delego_secrets::CredentialStore;
use std::net::SocketAddr;
use std::sync::Arc;

/// The egress rules for a provider endpoint (model-gateway.md §4, security.md §9): plain HTTP
/// only to a loopback address, HTTPS to any locality up to the declared one. A declared
/// locality can only make the rules stricter; the address actually connected to is checked
/// against them at connect time.
pub fn egress_rules_for(base_url: &str, declared: Option<Locality>) -> Result<EgressRules, String> {
    let url = url::Url::parse(base_url).map_err(|error| format!("base URL: {error}"))?;
    if url.host().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err("base URL: a host and no credentials".to_string());
    }
    match url.scheme() {
        "http" => Ok(EgressRules::loopback()),
        "https" => {
            let limit = declared.unwrap_or(Locality::Remote);
            let allowed: Vec<Locality> = [Locality::Local, Locality::Lan, Locality::Remote]
                .into_iter()
                .filter(|locality| *locality <= limit)
                .collect();
            Ok(EgressRules::https(&allowed))
        }
        other => Err(format!(
            "base URL scheme `{other}`: only https, or http to a loopback address"
        )),
    }
}

/// How the endpoint authenticates a request (model-gateway.md §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Auth {
    /// Loopback servers usually need none; Delego never sends a secret to them unasked.
    None,
    /// `Authorization: Bearer <credential>`.
    Bearer(CredentialRef),
    /// `x-api-key: <credential>`.
    XApiKey(CredentialRef),
}

/// One provider endpoint and model, as configured by the user (T2.8); never a guessed name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// The endpoint root; the adapter's path is appended (`<base_url>/chat/completions`).
    pub base_url: String,
    pub model: String,
    pub auth: Auth,
    pub options: AdapterOptions,
}

/// A model call's events, with what the call reported about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelReply {
    pub events: Vec<StreamEvent>,
    /// The model the provider says answered (§5: compared, not trusted).
    pub reported_model: Option<String>,
    /// Whether the answer came as a stream. A provider may answer a streamed request whole
    /// (§2.1: parameters can be ignored silently); qualification checks this, not the request.
    pub streamed: bool,
    /// The address actually connected to, and its locality.
    pub connected: SocketAddr,
    pub locality: Locality,
}

/// The most pages of a model list read (`list_models`).
pub const MAX_MODEL_PAGES: usize = 10;

pub struct HttpGateway {
    client: HttpClient,
    adapter: Box<dyn ProtocolAdapter>,
    endpoint: Endpoint,
    credentials: Arc<dyn CredentialStore>,
}

/// An egress failure before any response arrived.
fn before_response(error: EgressError) -> ModelError {
    match error {
        EgressError::Refused(reason) => ModelError::Refused(reason),
        EgressError::Timeout(_) => ModelError::Timeout,
        // Only the request body can be too large before a response.
        EgressError::TooLarge(_) => ModelError::ContextTooLong,
        EgressError::Transport(reason) => ModelError::Unreachable(reason),
        EgressError::Config(reason) => ModelError::InvalidRequest(format!("endpoint: {reason}")),
    }
}

/// An egress failure while the body arrived: what came is not a whole answer.
fn during_body(error: EgressError) -> ModelError {
    match error {
        EgressError::Timeout(_) => ModelError::Timeout,
        EgressError::TooLarge(_) => {
            ModelError::InvalidRequest("the response is larger than the limit".to_string())
        }
        EgressError::Refused(reason) => ModelError::Refused(reason),
        EgressError::Transport(_) | EgressError::Config(_) => ModelError::Incomplete,
    }
}

impl HttpGateway {
    pub fn new(
        client: HttpClient,
        adapter: Box<dyn ProtocolAdapter>,
        endpoint: Endpoint,
        credentials: Arc<dyn CredentialStore>,
    ) -> Self {
        HttpGateway {
            client,
            adapter,
            endpoint,
            credentials,
        }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// The credential header the endpoint names, resolved right before a request; never kept.
    fn credential_header(&self) -> Result<Option<(String, String)>, ModelError> {
        let credential = match &self.endpoint.auth {
            Auth::None => None,
            Auth::Bearer(reference) => Some(("authorization", reference, "Bearer ")),
            Auth::XApiKey(reference) => Some(("x-api-key", reference, "")),
        };
        let Some((header, reference, prefix)) = credential else {
            return Ok(None);
        };
        let secret = self
            .credentials
            .resolve(reference)
            .map_err(|_| ModelError::Auth)?;
        Ok(Some((
            header.to_string(),
            format!("{prefix}{}", secret.expose()),
        )))
    }

    /// The model ids the provider lists, every page, through the same egress rules and
    /// credential as a model call (`ctl provider models`). At most [`MAX_MODEL_PAGES`] pages.
    pub async fn list_models(&self) -> Result<Vec<String>, ModelError> {
        let mut ids = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MAX_MODEL_PAGES {
            let wanted = self.adapter.models_request(after.as_deref())?;
            let mut headers = vec![("accept".to_string(), "application/json".to_string())];
            headers.extend(wanted.headers);
            headers.extend(self.credential_header()?);
            let url = format!(
                "{}{}",
                self.endpoint.base_url.trim_end_matches('/'),
                wanted.path
            );
            let response = self
                .client
                .send(HttpRequest {
                    method: Method::Get,
                    url,
                    headers,
                    body: Vec::new(),
                })
                .await
                .map_err(before_response)?;
            let status = response.status;
            let response_headers = response.headers.clone();
            let body = response.body().await.map_err(during_body)?;
            if !(200..300).contains(&status) {
                return Err(self.adapter.map_error(status, &response_headers, &body));
            }
            let page = self.adapter.decode_models(&body)?;
            ids.extend(page.ids);
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(ids),
            }
        }
        Err(ModelError::InvalidRequest(format!(
            "the model list has more than {MAX_MODEL_PAGES} pages"
        )))
    }

    /// One model call: build, send, decode. A missing credential fails before anything is sent.
    pub async fn complete(&self, request: &ModelRequest) -> Result<ModelReply, ModelError> {
        self.complete_as(request, self.endpoint.options.stream)
            .await
    }

    /// One model call, streamed or not whatever the endpoint's default (qualification tries
    /// both).
    pub async fn complete_as(
        &self,
        request: &ModelRequest,
        stream: bool,
    ) -> Result<ModelReply, ModelError> {
        let options = AdapterOptions {
            stream,
            ..self.endpoint.options.clone()
        };
        let wire = self
            .adapter
            .build_request(&self.endpoint.model, request, &options)?;
        let body = serde_json::to_vec(&wire.body)
            .map_err(|error| ModelError::InvalidRequest(format!("request body: {error}")))?;
        let accept = if wire.stream {
            "text/event-stream"
        } else {
            "application/json"
        };
        let mut headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("accept".to_string(), accept.to_string()),
        ];
        headers.extend(wire.headers.iter().cloned());
        headers.extend(self.credential_header()?);
        let url = format!(
            "{}{}",
            self.endpoint.base_url.trim_end_matches('/'),
            wire.path
        );
        let mut response = self
            .client
            .send(HttpRequest {
                method: Method::Post,
                url,
                headers,
                body,
            })
            .await
            .map_err(before_response)?;
        if !(200..300).contains(&response.status) {
            let status = response.status;
            let headers = response.headers.clone();
            let body = response.body().await.unwrap_or_default();
            return Err(self.adapter.map_error(status, &headers, &body));
        }
        let connected = response.connected;
        let locality = response.locality;
        // Decoded as what arrived, whatever was asked for.
        let streamed = response.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-type")
                && value
                    .trim_start()
                    .to_ascii_lowercase()
                    .starts_with("text/event-stream")
        });
        let mut wire = wire;
        wire.stream = streamed;
        let mut decoder = self.adapter.decoder(&wire);
        let mut events = Vec::new();
        while let Some(chunk) = response.next_chunk().await.map_err(during_body)? {
            events.extend(decoder.feed(&chunk)?);
        }
        events.extend(decoder.finish()?);
        Ok(ModelReply {
            events,
            reported_model: decoder.reported_model(),
            streamed,
            connected,
            locality,
        })
    }
}

impl ModelGateway for HttpGateway {
    async fn call(&self, request: ModelRequest) -> Result<Vec<StreamEvent>, ModelError> {
        self.complete(&request).await.map(|reply| reply.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn allowed(rules: &EgressRules) -> BTreeSet<Locality> {
        rules.allowed.clone()
    }

    #[test]
    fn provider_endpoints_get_the_strictest_rules_they_allow() {
        let local = egress_rules_for("http://127.0.0.1:11434/v1", None).expect("http");
        assert!(local.plain_http_to_loopback);
        assert_eq!(allowed(&local), BTreeSet::from([Locality::Local]));

        let hosted = egress_rules_for("https://models.example.test/v1", None).expect("https");
        assert!(!hosted.plain_http_to_loopback);
        assert_eq!(allowed(&hosted).len(), 3);

        let declared_lan =
            egress_rules_for("https://box.lan.example/v1", Some(Locality::Lan)).expect("lan");
        assert_eq!(
            allowed(&declared_lan),
            BTreeSet::from([Locality::Local, Locality::Lan]),
            "a declared locality only narrows"
        );

        for refused in [
            "ftp://models.example.test",
            "file:///C:/models",
            "https://user:pass@models.example.test/v1",
            "not a url",
        ] {
            assert!(egress_rules_for(refused, None).is_err(), "{refused}");
        }
    }
}
