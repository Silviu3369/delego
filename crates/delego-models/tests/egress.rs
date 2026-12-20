//! The egress client against loopback fake servers (M2 T2.2; Q19 at this level): addresses
//! checked at connect time, DNS rebinding, literal addresses, schemes, redirects, limits, and
//! proxies from the environment ignored. Nothing here leaves the machine.

use delego_domain::Locality;
use delego_models::egress::{
    EgressError, EgressLimits, EgressRules, HttpClient, HttpRequest, Lookup, Method,
};
use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// --- A tiny HTTP/1.1 server on loopback. ---

#[derive(Clone)]
enum Reply {
    Ok(&'static str),
    Redirect(String),
    Big(usize),
    Hang,
}

struct FakeServer {
    port: u16,
    connections: Arc<AtomicUsize>,
}

async fn fake_server(routes: fn(&str, u16) -> Reply) -> FakeServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = connections.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buffer[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&request);
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, extra, body) = match routes(&path, port) {
                    Reply::Ok(body) => ("200 OK", String::new(), body.as_bytes().to_vec()),
                    Reply::Redirect(location) => {
                        ("302 Found", format!("Location: {location}\r\n"), Vec::new())
                    }
                    Reply::Big(size) => ("200 OK", String::new(), vec![b'x'; size]),
                    Reply::Hang => {
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        return;
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    FakeServer { port, connections }
}

fn routes(path: &str, port: u16) -> Reply {
    match path {
        "/ok" => Reply::Ok("ok"),
        "/same" => Reply::Redirect("/ok".to_string()),
        "/cross" => Reply::Redirect(format!("http://other.test:{port}/ok")),
        "/loop" => Reply::Redirect("/loop".to_string()),
        "/big" => Reply::Big(2 * 1024 * 1024),
        "/hang" => Reply::Hang,
        _ => Reply::Ok("unknown path"),
    }
}

// --- Name resolution under test control. ---

/// Answers from a table; each name can have a sequence of answers, the last one repeating
/// (DNS rebinding: one answer when configured, another when connecting).
struct FakeLookup {
    answers: Mutex<BTreeMap<String, Vec<Vec<IpAddr>>>>,
    asked: AtomicUsize,
}

impl FakeLookup {
    fn new(entries: &[(&str, &[&[&str]])]) -> Arc<Self> {
        let answers = entries
            .iter()
            .map(|(name, sequence)| {
                let sequence = sequence
                    .iter()
                    .map(|ips| ips.iter().map(|ip| ip.parse().expect("ip")).collect())
                    .collect();
                (name.to_string(), sequence)
            })
            .collect();
        Arc::new(FakeLookup {
            answers: Mutex::new(answers),
            asked: AtomicUsize::new(0),
        })
    }
}

impl Lookup for FakeLookup {
    fn lookup(&self, host: &str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut answers = self.answers.lock().expect("answers");
        let answer = match answers.get_mut(host) {
            Some(sequence) if sequence.len() > 1 => Ok(sequence.remove(0)),
            Some(sequence) => Ok(sequence[0].clone()),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "no such name")),
        };
        Box::pin(async move { answer })
    }
}

fn get(url: String) -> HttpRequest {
    HttpRequest {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn loopback_client(lookup: Arc<dyn Lookup>) -> HttpClient {
    HttpClient::new(EgressRules::loopback(), EgressLimits::default(), lookup).expect("client")
}

fn refused(result: Result<delego_models::egress::HttpResponse, EgressError>) -> String {
    match result {
        Err(EgressError::Refused(reason)) => reason,
        Err(other) => panic!("expected a refusal, got {other:?}"),
        Ok(response) => panic!("expected a refusal, got HTTP {}", response.status),
    }
}

// --- Tests. ---

#[tokio::test]
async fn a_local_server_is_reached_and_the_connected_address_is_reported() {
    let server = fake_server(routes).await;
    let client = loopback_client(FakeLookup::new(&[("provider.test", &[&["127.0.0.1"]])]));
    let response = client
        .send(get(format!("http://provider.test:{}/ok", server.port)))
        .await
        .expect("send");
    assert_eq!(response.status, 200);
    assert_eq!(response.locality, Locality::Local);
    assert_eq!(
        response.connected.to_string(),
        format!("127.0.0.1:{}", server.port)
    );
    assert_eq!(response.body().await.expect("body"), b"ok");
}

#[tokio::test]
async fn a_name_that_resolves_to_a_refused_address_is_never_connected() {
    let server = fake_server(routes).await;
    let lookup = FakeLookup::new(&[
        ("elsewhere.test", &[&["203.0.113.5"]]),
        ("metadata.test", &[&["169.254.169.254"]]),
        ("mixed.test", &[&["169.254.169.254", "127.0.0.1"]]),
    ]);
    let client = loopback_client(lookup.clone());
    let reason = refused(
        client
            .send(get(format!("http://elsewhere.test:{}/ok", server.port)))
            .await,
    );
    assert!(reason.contains("Remote"), "{reason}");
    let reason = refused(
        client
            .send(get(format!("http://metadata.test:{}/ok", server.port)))
            .await,
    );
    assert!(reason.contains("link-local"), "{reason}");
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
    // Of several addresses, only the allowed one is used.
    let response = client
        .send(get(format!("http://mixed.test:{}/ok", server.port)))
        .await
        .expect("the loopback address is used");
    assert_eq!(response.connected.ip().to_string(), "127.0.0.1");

    let everywhere = HttpClient::new(
        EgressRules::https(&[Locality::Local, Locality::Lan, Locality::Remote]),
        EgressLimits::default(),
        lookup,
    )
    .expect("client");
    let reason = refused(
        everywhere
            .send(get("https://metadata.test/".to_string()))
            .await,
    );
    assert!(
        reason.contains("link-local"),
        "metadata addresses are refused for every client: {reason}"
    );
}

#[tokio::test]
async fn q19_dns_rebinding_between_configuration_and_connection_is_refused() {
    let server = fake_server(routes).await;
    // When configured the name is local; when connecting it points elsewhere.
    let lookup = FakeLookup::new(&[("rebind.test", &[&["127.0.0.1"], &["203.0.113.5"]])]);
    let client = loopback_client(lookup.clone());
    let url = format!("http://rebind.test:{}/ok", server.port);
    let described = client.describe(&url).await.expect("describe");
    assert_eq!(
        described[0].1,
        Ok(Locality::Local),
        "looks local when configured"
    );
    let reason = refused(client.send(get(url)).await);
    assert!(reason.contains("203.0.113.5"), "{reason}");
    assert_eq!(
        server.connections.load(Ordering::SeqCst),
        0,
        "nothing was sent anywhere"
    );
    assert_eq!(
        lookup.asked.load(Ordering::SeqCst),
        2,
        "the name was resolved again to connect"
    );

    // The other way round: a remote provider whose name turns into a local address.
    let lookup = FakeLookup::new(&[("api.provider.test", &[&["203.0.113.5"], &["127.0.0.1"]])]);
    let remote = HttpClient::new(
        EgressRules::https(&[Locality::Remote]),
        EgressLimits::default(),
        lookup,
    )
    .expect("client");
    assert_eq!(
        remote
            .describe("https://api.provider.test/")
            .await
            .expect("describe")[0]
            .1,
        Ok(Locality::Remote)
    );
    let reason = refused(
        remote
            .send(get("https://api.provider.test/".to_string()))
            .await,
    );
    assert!(reason.contains("127.0.0.1"), "{reason}");
}

#[tokio::test]
async fn literal_addresses_follow_the_same_rules() {
    let server = fake_server(routes).await;
    let client = loopback_client(FakeLookup::new(&[]));
    let ok = client
        .send(get(format!("http://127.0.0.1:{}/ok", server.port)))
        .await
        .expect("literal loopback");
    assert_eq!(ok.locality, Locality::Local);
    for url in [
        "http://169.254.169.254/latest/meta-data/",
        "http://[::ffff:169.254.169.254]/",
        "http://10.0.0.5/",
        "http://[fe80::1]/",
        "http://0.0.0.0/",
    ] {
        refused(client.send(get(url.to_string())).await);
    }
    let remote = HttpClient::new(
        EgressRules::https(&[Locality::Remote]),
        EgressLimits::default(),
        FakeLookup::new(&[]),
    )
    .expect("client");
    refused(
        remote
            .send(get(format!("https://127.0.0.1:{}/ok", server.port)))
            .await,
    );
    assert_eq!(
        server.connections.load(Ordering::SeqCst),
        1,
        "only the allowed request connected"
    );
}

#[tokio::test]
async fn schemes_and_urls_are_checked() {
    let lookup = FakeLookup::new(&[("provider.test", &[&["203.0.113.5"]])]);
    let remote = HttpClient::new(
        EgressRules::https(&[Locality::Remote]),
        EgressLimits::default(),
        lookup.clone(),
    )
    .expect("client");
    for url in [
        "http://provider.test/",
        "ftp://provider.test/",
        "file:///C:/Windows/win.ini",
    ] {
        let reason = refused(remote.send(get(url.to_string())).await);
        assert!(reason.contains("scheme"), "{url}: {reason}");
    }
    let reason = refused(
        remote
            .send(get("https://user:pass@provider.test/".to_string()))
            .await,
    );
    assert!(reason.contains("credentials"), "{reason}");
    let plain_everywhere = EgressRules {
        allowed: [Locality::Local, Locality::Remote].into_iter().collect(),
        plain_http_to_loopback: true,
    };
    assert!(matches!(
        HttpClient::new(plain_everywhere, EgressLimits::default(), lookup),
        Err(EgressError::Config(_))
    ));
}

#[tokio::test]
async fn redirects_stay_within_the_origin_and_are_bounded() {
    let server = fake_server(routes).await;
    let lookup = FakeLookup::new(&[
        ("provider.test", &[&["127.0.0.1"]]),
        ("other.test", &[&["127.0.0.1"]]),
    ]);
    let client = loopback_client(lookup);
    let base = format!("http://provider.test:{}", server.port);
    let followed = client
        .send(get(format!("{base}/same")))
        .await
        .expect("same origin");
    assert_eq!(followed.status, 200);
    let reason = refused(client.send(get(format!("{base}/cross"))).await);
    assert!(reason.contains("another origin"), "{reason}");
    let reason = refused(client.send(get(format!("{base}/loop"))).await);
    assert!(reason.contains("too many redirects"), "{reason}");
}

/// A client that may follow no redirect is given the redirect itself, to say what it means (a
/// source's repository that was renamed, M9 T9.6), and connects nowhere else.
#[tokio::test]
async fn a_client_that_follows_no_redirect_gets_the_redirect_itself() {
    let server = fake_server(routes).await;
    let lookup = FakeLookup::new(&[
        ("provider.test", &[&["127.0.0.1"]]),
        ("other.test", &[&["127.0.0.1"]]),
    ]);
    let limits = EgressLimits {
        max_redirects: 0,
        ..EgressLimits::default()
    };
    let client = HttpClient::new(EgressRules::loopback(), limits, lookup).expect("client");
    let base = format!("http://provider.test:{}", server.port);
    for path in ["/same", "/cross", "/loop"] {
        let before = server.connections.load(Ordering::SeqCst);
        let answer = client
            .send(get(format!("{base}{path}")))
            .await
            .expect("the redirect");
        assert_eq!(answer.status, 302, "{path}");
        assert_eq!(
            server.connections.load(Ordering::SeqCst),
            before + 1,
            "{path}"
        );
    }
}

#[tokio::test]
async fn sizes_and_times_are_bounded() {
    let server = fake_server(routes).await;
    let limits = EgressLimits {
        first_byte: Duration::from_millis(300),
        max_request_bytes: 1024,
        max_response_bytes: 1024 * 1024,
        ..EgressLimits::default()
    };
    let lookup = FakeLookup::new(&[("provider.test", &[&["127.0.0.1"]])]);
    let client = HttpClient::new(EgressRules::loopback(), limits, lookup).expect("client");
    let base = format!("http://provider.test:{}", server.port);

    let large = client
        .send(get(format!("{base}/big")))
        .await
        .expect("headers");
    assert_eq!(
        large.body().await,
        Err(EgressError::TooLarge("response body"))
    );

    let before = server.connections.load(Ordering::SeqCst);
    let oversized = HttpRequest {
        method: Method::Post,
        url: format!("{base}/ok"),
        headers: Vec::new(),
        body: vec![0; 2048],
    };
    assert!(matches!(
        client.send(oversized).await,
        Err(EgressError::TooLarge("request body"))
    ));
    assert_eq!(
        server.connections.load(Ordering::SeqCst),
        before,
        "refused before connecting"
    );

    let started = std::time::Instant::now();
    assert!(matches!(
        client.send(get(format!("{base}/hang"))).await,
        Err(EgressError::Timeout(_))
    ));
    assert!(started.elapsed() < Duration::from_secs(10));
}

// --- Proxies from the environment are ignored (the child process gets them). ---

const PROXY_CHILD: &str = "DELEGO_EGRESS_PROXY_CHILD";

/// Does nothing unless started by the test below, with proxy variables in its environment.
#[tokio::test]
async fn proxy_child() {
    if std::env::var_os(PROXY_CHILD).is_none() {
        return;
    }
    let server = fake_server(routes).await;
    let client = loopback_client(FakeLookup::new(&[("provider.test", &[&["127.0.0.1"]])]));
    let response = client
        .send(get(format!("http://provider.test:{}/ok", server.port)))
        .await
        .expect("direct, not through the proxy");
    assert_eq!(response.connected.port(), server.port);
    println!("direct to {}", response.connected);
}

#[tokio::test]
async fn q19_proxies_from_the_environment_are_never_used() {
    let proxy = TcpListener::bind("127.0.0.1:0").await.expect("proxy");
    let proxy_url = format!(
        "http://127.0.0.1:{}",
        proxy.local_addr().expect("addr").port()
    );
    let used = Arc::new(AtomicUsize::new(0));
    let counted = used.clone();
    tokio::spawn(async move {
        while proxy.accept().await.is_ok() {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    let output = tokio::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["proxy_child", "--exact", "--nocapture", "--test-threads=1"])
        .env(PROXY_CHILD, "1")
        .env("HTTP_PROXY", &proxy_url)
        .env("HTTPS_PROXY", &proxy_url)
        .env("ALL_PROXY", &proxy_url)
        .env("http_proxy", &proxy_url)
        .env("https_proxy", &proxy_url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .await
        .expect("child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("direct to 127.0.0.1:"), "{stdout}");
    assert_eq!(
        used.load(Ordering::SeqCst),
        0,
        "the proxy got no connection"
    );
}

/// M4 T4.3: a PUT carries its method and its body (a connector creates a file with one), under
/// the same rules as every request.
#[tokio::test]
async fn a_put_sends_its_method_and_its_body() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        let head_end = loop {
            if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let n = socket.read(&mut buffer).await.expect("read");
            assert!(n > 0, "the request ended early");
            request.extend_from_slice(&buffer[..n]);
        };
        let head = String::from_utf8_lossy(&request[..head_end]).to_string();
        let length: usize = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())?
            })
            .unwrap_or(0);
        while request.len() < head_end + length {
            let n = socket.read(&mut buffer).await.expect("read body");
            assert!(n > 0, "the body ended early");
            request.extend_from_slice(&buffer[..n]);
        }
        let method = head.split_whitespace().next().unwrap_or("").to_string();
        let body = String::from_utf8_lossy(&request[head_end..head_end + length]).to_string();
        let reply = format!("{method} {body}");
        let answer = format!(
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
            reply.len()
        );
        socket.write_all(answer.as_bytes()).await.expect("write");
        let _ = socket.shutdown().await;
    });
    let client = loopback_client(FakeLookup::new(&[("repository.test", &[&["127.0.0.1"]])]));
    let response = client
        .send(HttpRequest {
            method: Method::Put,
            url: format!("http://repository.test:{port}/contents/a.json"),
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: br#"{"content":"e30="}"#.to_vec(),
        })
        .await
        .expect("send");
    assert_eq!(response.status, 201);
    assert_eq!(
        response.body().await.expect("body"),
        br#"PUT {"content":"e30="}"#
    );
}
