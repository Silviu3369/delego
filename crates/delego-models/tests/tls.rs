//! TLS end to end (M2 T2.4, left open by T2.2): the egress client verifies certificates against
//! the platform's trust store. A loopback HTTPS server with a self-signed certificate is refused
//! during the handshake, before any request is sent. `tests/data/selfsigned-localhost.*.der` is
//! a throwaway certificate and key made for this test only (openssl, EC P-256, 100 years); it
//! protects nothing.

use delego_domain::Locality;
use delego_models::egress::{
    EgressError, EgressLimits, EgressRules, HttpClient, HttpRequest, Lookup, Method,
};
use rustls::NamedGroup;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::future::Future;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc;

const CERT: &[u8] = include_bytes!("data/selfsigned-localhost.cert.der");
const KEY: &[u8] = include_bytes!("data/selfsigned-localhost.key.der");

/// `localhost` is 127.0.0.1 only, where the server listens.
struct Loopback;

impl Lookup for Loopback {
    fn lookup(&self, _host: &str) -> Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send>> {
        Box::pin(async { Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]) })
    }
}

/// What the server saw: whether the handshake finished and any request bytes arrived.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    HandshakeFailed,
    RequestBytes(usize),
}

fn server_config() -> Arc<rustls::ServerConfig> {
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("versions")
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(CERT.to_vec())],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(KEY.to_vec())),
    )
    .expect("certificate");
    Arc::new(config)
}

fn start_tls_server() -> (u16, mpsc::Receiver<Seen>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("address").port();
    let (seen, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (socket, _) = listener.accept().expect("accept");
        let connection = rustls::ServerConnection::new(server_config()).expect("connection");
        let mut stream = rustls::StreamOwned::new(connection, socket);
        let mut buffer = [0u8; 1024];
        let _ = seen.send(match stream.read(&mut buffer) {
            Ok(read) => Seen::RequestBytes(read),
            Err(_) => Seen::HandshakeFailed,
        });
    });
    (port, receiver)
}

#[tokio::test]
async fn a_certificate_the_platform_does_not_trust_is_refused_before_any_request() {
    let (port, seen) = start_tls_server();
    let client = HttpClient::new(
        EgressRules::https(&[Locality::Local]),
        EgressLimits::default(),
        Arc::new(Loopback),
    )
    .expect("client");
    let result = client
        .send(HttpRequest {
            method: Method::Post,
            url: format!("https://localhost:{port}/v1/chat/completions"),
            headers: vec![("authorization".into(), "Bearer not-sent".into())],
            body: b"{}".to_vec(),
        })
        .await;
    let Err(EgressError::Transport(reason)) = result else {
        panic!(
            "an untrusted certificate must fail the connection: {:?}",
            result.map(|response| response.status)
        );
    };
    assert!(
        reason.to_ascii_lowercase().contains("certificate"),
        "the reason names the certificate: {reason}"
    );
    assert!(
        !reason.contains("not-sent"),
        "no header value in the reason"
    );
    assert_eq!(
        seen.recv().expect("server result"),
        Seen::HandshakeFailed,
        "no request reached the server"
    );
}

/// M10 T10.1: the client's first choice for agreeing on a connection's key is the hybrid of
/// X25519 and ML-KEM-768, so what is recorded today stays closed to a later quantum computer.
/// The classical groups stay behind it for servers that do not know it.
#[tokio::test]
async fn t101_the_key_exchange_is_post_quantum_where_the_server_knows_it() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().expect("address").port();
    let (seen, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("accept");
        let mut acceptor = rustls::server::Acceptor::default();
        let accepted = loop {
            acceptor.read_tls(&mut socket).expect("the client's hello");
            if let Some(accepted) = acceptor
                .accept()
                .map_err(|(error, _)| error)
                .expect("hello")
            {
                break accepted;
            }
        };
        let offered = accepted.client_hello().named_groups().map(<[_]>::to_vec);
        let mut connection = accepted
            .into_connection(server_config())
            .map_err(|(error, _)| error)
            .expect("connection");
        // The client refuses the certificate, but the key is agreed on before it sees one.
        let _ = connection.complete_io(&mut socket);
        let used = connection
            .negotiated_key_exchange_group()
            .map(|group| group.name());
        let _ = seen.send((offered, used));
    });
    let client = HttpClient::new(
        EgressRules::https(&[Locality::Local]),
        EgressLimits::default(),
        Arc::new(Loopback),
    )
    .expect("client");
    let result = client
        .send(HttpRequest {
            method: Method::Get,
            url: format!("https://localhost:{port}/"),
            headers: Vec::new(),
            body: Vec::new(),
        })
        .await;
    assert!(result.is_err(), "the certificate is not trusted");
    let (offered, used) = receiver.recv().expect("server result");
    assert_eq!(used, Some(NamedGroup::X25519MLKEM768));
    let groups = offered.expect("groups");
    assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768));
    // Their order is rustls's choice (0.23.48 changed it).
    for classical in [
        NamedGroup::X25519,
        NamedGroup::secp256r1,
        NamedGroup::secp384r1,
    ] {
        assert!(groups.contains(&classical), "{classical:?} in {groups:?}");
    }
    assert_eq!(groups.len(), 4, "{groups:?}");
}
