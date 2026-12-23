//! The one HTTP client of `delego-models` (security.md §11).
//!
//! Rules this module keeps:
//! - No proxy, ever: `no_proxy()` clears the proxies reqwest would read from the environment
//!   (and the Windows settings feature is not compiled in). A proxy would carry a "local"
//!   request off the machine and make every address check apply to the proxy.
//! - The address is checked when connecting, not when configuring: the resolver applies the
//!   rules to every address a name resolves to, and the connection can only go to an address
//!   that passed. A literal address in the URL is checked the same way before sending. The
//!   address actually connected to is checked again and reported, with its locality.
//! - HTTPS, or plain HTTP only to loopback, for a local server the user configured; such a
//!   client can reach nothing but loopback.
//! - Redirects only within the same origin, a few hops at most; each hop goes through the same
//!   resolver. A client allowed none follows none: it is given the redirect itself (M9 T9.6).
//! - Request and response sizes are bounded; connect, first byte, idle and total times too.

use super::address::classify;
use delego_domain::Locality;
use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Once};
use std::time::Duration;

/// Where a client may connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EgressRules {
    /// The localities this client may reach.
    pub allowed: BTreeSet<Locality>,
    /// Plain HTTP to loopback (a local model server the user configured). A client with this
    /// set may reach only `Local`.
    pub plain_http_to_loopback: bool,
}

impl EgressRules {
    /// HTTPS to `allowed` localities.
    pub fn https(allowed: &[Locality]) -> Self {
        EgressRules {
            allowed: allowed.iter().copied().collect(),
            plain_http_to_loopback: false,
        }
    }

    /// A local server on loopback, HTTP or HTTPS.
    pub fn loopback() -> Self {
        EgressRules {
            allowed: [Locality::Local].into_iter().collect(),
            plain_http_to_loopback: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EgressLimits {
    pub connect: Duration,
    /// Until the response headers arrive (for a model: the first token, roughly).
    pub first_byte: Duration,
    /// Between two reads of the body.
    pub idle: Duration,
    pub total: Duration,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
    pub max_redirects: usize,
}

impl Default for EgressLimits {
    fn default() -> Self {
        EgressLimits {
            connect: Duration::from_secs(10),
            first_byte: Duration::from_secs(120),
            idle: Duration::from_secs(120),
            total: Duration::from_secs(900),
            max_request_bytes: 8 * 1024 * 1024,
            max_response_bytes: 32 * 1024 * 1024,
            max_redirects: 3,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum EgressError {
    /// Refused by the egress rules before or while connecting; nothing reached a refused host.
    Refused(String),
    Timeout(&'static str),
    TooLarge(&'static str),
    Transport(String),
    Config(String),
}

impl fmt::Display for EgressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EgressError::Refused(reason) => write!(f, "refused: {reason}"),
            EgressError::Timeout(phase) => write!(f, "timed out: {phase}"),
            EgressError::TooLarge(what) => write!(f, "too large: {what}"),
            EgressError::Transport(reason) => write!(f, "transport: {reason}"),
            EgressError::Config(reason) => write!(f, "configuration: {reason}"),
        }
    }
}

impl std::error::Error for EgressError {}

/// The refusal a resolver or redirect policy raises inside reqwest, recognised on the way out.
#[derive(Debug)]
struct Refusal(String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// Name resolution, replaceable in tests (to simulate DNS rebinding).
pub trait Lookup: Send + Sync + 'static {
    fn lookup(&self, host: &str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>>;
}

/// The operating system's resolver.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemLookup;

impl Lookup for SystemLookup {
    fn lookup(&self, host: &str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> {
        let host = host.to_string();
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((host.as_str(), 0)).await?;
            Ok(addresses.map(|address| address.ip()).collect())
        })
    }
}

/// Whether `ip` may be reached under `allowed`, with its locality.
fn permitted(ip: IpAddr, allowed: &BTreeSet<Locality>) -> Result<Locality, String> {
    let locality = classify(ip).map_err(|refused| format!("{ip}: {}", refused.as_str()))?;
    if allowed.contains(&locality) {
        Ok(locality)
    } else {
        Err(format!(
            "{ip} is {locality:?}, not allowed for this connection"
        ))
    }
}

struct CheckedResolver {
    lookup: Arc<dyn Lookup>,
    allowed: BTreeSet<Locality>,
}

impl Resolve for CheckedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let lookup = self.lookup.clone();
        let allowed = self.allowed.clone();
        Box::pin(async move {
            let found = lookup.lookup(&host).await?;
            let passed: Vec<SocketAddr> = found
                .iter()
                .filter(|ip| permitted(**ip, &allowed).is_ok())
                .map(|ip| SocketAddr::new(*ip, 0))
                .collect();
            if passed.is_empty() {
                let reasons: Vec<String> = found
                    .iter()
                    .filter_map(|ip| permitted(*ip, &allowed).err())
                    .collect();
                let detail = if reasons.is_empty() {
                    "no address".to_string()
                } else {
                    reasons.join("; ")
                };
                return Err(Box::new(Refusal(format!("{host}: {detail}")))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(passed.into_iter()) as Addrs)
        })
    }
}

fn origin(url: &Url) -> (String, Option<String>, Option<u16>) {
    (
        url.scheme().to_string(),
        url.host_str().map(str::to_ascii_lowercase),
        url.port_or_known_default(),
    )
}

/// The refusal inside a reqwest error, if that is what stopped it.
fn refusal_in(error: &reqwest::Error) -> Option<String> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(refusal) = current.downcast_ref::<Refusal>() {
            return Some(refusal.0.clone());
        }
        source = current.source();
    }
    None
}

fn map_error(error: reqwest::Error, phase: &'static str) -> EgressError {
    if let Some(reason) = refusal_in(&error) {
        EgressError::Refused(reason)
    } else if error.is_timeout() {
        EgressError::Timeout(phase)
    } else {
        // reqwest's own message names only the URL; the cause (a refused connection, an
        // untrusted certificate) is in the chain. Neither ever holds a header value.
        let mut reason = error.to_string();
        let mut source = std::error::Error::source(&error);
        while let Some(cause) = source {
            reason.push_str(": ");
            reason.push_str(&cause.to_string());
            source = cause.source();
        }
        EgressError::Transport(reason)
    }
}

static CRYPTO: Once = Once::new();

/// rustls needs a process-wide crypto provider before a client is built: aws-lc-rs, whose first
/// choice for a connection's key is post-quantum (M10 T10.1; `ring` until then).
fn install_crypto_provider() {
    CRYPTO.call_once(|| {
        // Err means another provider is already installed; that one is then used.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    /// Creating a file at a path a connector chose (M4 T4.3).
    Put,
    /// Closing a tool server's legacy session (M5 T5.11).
    Delete,
}

/// One request. Header values may hold a credential: they are never logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub struct HttpClient {
    client: reqwest::Client,
    rules: EgressRules,
    limits: EgressLimits,
    lookup: Arc<dyn Lookup>,
}

impl HttpClient {
    pub fn new(
        rules: EgressRules,
        limits: EgressLimits,
        lookup: Arc<dyn Lookup>,
    ) -> Result<Self, EgressError> {
        if rules.allowed.is_empty() {
            return Err(EgressError::Config("no locality is allowed".to_string()));
        }
        if rules.plain_http_to_loopback
            && rules
                .allowed
                .iter()
                .any(|locality| *locality != Locality::Local)
        {
            return Err(EgressError::Config(
                "plain HTTP is only for loopback; this client may reach other localities"
                    .to_string(),
            ));
        }
        install_crypto_provider();
        let max_redirects = limits.max_redirects;
        let follow = reqwest::redirect::Policy::custom(move |attempt| {
            let same_origin = attempt
                .previous()
                .last()
                .is_some_and(|previous| origin(previous) == origin(attempt.url()));
            if attempt.previous().len() > max_redirects {
                attempt.error(Refusal("too many redirects".to_string()))
            } else if !same_origin {
                let target = attempt.url().host_str().unwrap_or("").to_string();
                attempt.error(Refusal(format!(
                    "redirect to another origin refused: {target}"
                )))
            } else {
                attempt.follow()
            }
        });
        let redirects = if max_redirects == 0 {
            reqwest::redirect::Policy::none()
        } else {
            follow
        };
        let client = reqwest::Client::builder()
            .no_proxy()
            .dns_resolver(Arc::new(CheckedResolver {
                lookup: lookup.clone(),
                allowed: rules.allowed.clone(),
            }))
            .redirect(redirects)
            .connect_timeout(limits.connect)
            .read_timeout(limits.idle)
            .timeout(limits.total)
            .user_agent(concat!("delego/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| EgressError::Config(error.to_string()))?;
        Ok(HttpClient {
            client,
            rules,
            limits,
            lookup,
        })
    }

    fn checked_url(&self, text: &str) -> Result<Url, EgressError> {
        let url = Url::parse(text).map_err(|error| EgressError::Config(format!("URL: {error}")))?;
        match url.scheme() {
            "https" => {}
            "http" if self.rules.plain_http_to_loopback => {}
            scheme => {
                return Err(EgressError::Refused(format!(
                    "scheme `{scheme}` is not allowed for this connection"
                )));
            }
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(EgressError::Refused(
                "credentials in the URL are not allowed".to_string(),
            ));
        }
        match url.host() {
            Some(url::Host::Ipv4(ip)) => {
                permitted(IpAddr::V4(ip), &self.rules.allowed).map_err(EgressError::Refused)?;
            }
            Some(url::Host::Ipv6(ip)) => {
                permitted(IpAddr::V6(ip), &self.rules.allowed).map_err(EgressError::Refused)?;
            }
            Some(url::Host::Domain(_)) => {}
            None => return Err(EgressError::Config("URL without a host".to_string())),
        }
        Ok(url)
    }

    /// Where `url` resolves now, with each address's locality or refusal. For showing a
    /// provider's locality when it is configured; it authorises nothing (the connection is
    /// checked again when it is made).
    pub async fn describe(
        &self,
        url: &str,
    ) -> Result<Vec<(IpAddr, Result<Locality, String>)>, EgressError> {
        let url = Url::parse(url).map_err(|error| EgressError::Config(format!("URL: {error}")))?;
        let addresses = match url.host() {
            Some(url::Host::Ipv4(ip)) => vec![IpAddr::V4(ip)],
            Some(url::Host::Ipv6(ip)) => vec![IpAddr::V6(ip)],
            Some(url::Host::Domain(name)) => self
                .lookup
                .lookup(name)
                .await
                .map_err(|error| EgressError::Transport(error.to_string()))?,
            None => return Err(EgressError::Config("URL without a host".to_string())),
        };
        Ok(addresses
            .into_iter()
            .map(|ip| (ip, permitted(ip, &self.rules.allowed)))
            .collect())
    }

    pub async fn send(&self, request: HttpRequest) -> Result<HttpResponse, EgressError> {
        let url = self.checked_url(&request.url)?;
        if request.body.len() > self.limits.max_request_bytes {
            return Err(EgressError::TooLarge("request body"));
        }
        let mut builder = match request.method {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
            Method::Put => self.client.put(url),
            Method::Delete => self.client.delete(url),
        };
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if matches!(request.method, Method::Post | Method::Put) {
            builder = builder.body(request.body);
        }
        let response = tokio::time::timeout(self.limits.first_byte, builder.send())
            .await
            .map_err(|_| EgressError::Timeout("first byte"))?
            .map_err(|error| map_error(error, "connect"))?;
        let connected = response
            .remote_addr()
            .ok_or_else(|| EgressError::Refused("the connected address is unknown".to_string()))?;
        let locality =
            permitted(connected.ip(), &self.rules.allowed).map_err(EgressError::Refused)?;
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    value.to_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        Ok(HttpResponse {
            status: response.status().as_u16(),
            headers,
            connected,
            locality,
            inner: response,
            received: 0,
            max: self.limits.max_response_bytes,
        })
    }
}

/// A response whose body is read in bounded chunks.
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// The address actually connected to, and its locality.
    pub connected: SocketAddr,
    pub locality: Locality,
    inner: reqwest::Response,
    received: usize,
    max: usize,
}

impl HttpResponse {
    /// The next chunk of the body, or `None` at its end.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, EgressError> {
        let chunk = self
            .inner
            .chunk()
            .await
            .map_err(|error| map_error(error, "reading the response"))?;
        match chunk {
            None => Ok(None),
            Some(bytes) => {
                self.received += bytes.len();
                if self.received > self.max {
                    return Err(EgressError::TooLarge("response body"));
                }
                Ok(Some(bytes.to_vec()))
            }
        }
    }

    /// The whole body, within the size limit.
    pub async fn body(mut self) -> Result<Vec<u8>, EgressError> {
        let mut body = Vec::new();
        while let Some(chunk) = self.next_chunk().await? {
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}
