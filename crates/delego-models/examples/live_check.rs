//! An opt-in live check of one provider endpoint, never part of `cargo test` (M2 lesson 4): one
//! short request through the real gateway, over HTTPS with the platform's certificate checks,
//! with a key read from Credential Manager. The key is never printed; everything else the call
//! reported is.
//!
//! ```text
//! cargo run -p delego-models --example live_check -- <family> <base-url> <model> <credential> [stream-usage]
//! ```
//!
//! `stream-usage` also asks for usage at the end of the stream.
//!
//! The model id and endpoint come from the command line, never from this file.

#[cfg(windows)]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    use delego_domain::Locality;
    use delego_models::adapters::{AdapterOptions, adapter_for};
    use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
    use delego_models::gateway::{Auth, CredentialRef, Endpoint, HttpGateway};
    use delego_models::{Message, ModelRequest, assemble};
    use delego_secrets::WindowsCredentials;
    use std::sync::Arc;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (family, base_url, model, credential, stream_usage) = match args.as_slice() {
        [family, base_url, model, credential] => (family, base_url, model, credential, false),
        [family, base_url, model, credential, flag] if flag == "stream-usage" => {
            (family, base_url, model, credential, true)
        }
        _ => {
            return Err(
                "usage: live_check <family> <base-url> <model> <credential> [stream-usage]"
                    .to_string(),
            );
        }
    };
    let adapter = adapter_for(family).ok_or_else(|| format!("unknown family `{family}`"))?;
    let client = HttpClient::new(
        EgressRules::https(&[Locality::Remote]),
        EgressLimits::default(),
        Arc::new(SystemLookup),
    )
    .map_err(|error| error.to_string())?;
    let gateway = HttpGateway::new(
        client,
        adapter,
        Endpoint {
            base_url: base_url.clone(),
            model: model.clone(),
            auth: Auth::Bearer(CredentialRef::new(credential.clone())),
            options: AdapterOptions {
                stream_usage,
                ..AdapterOptions::default()
            },
        },
        Arc::new(WindowsCredentials),
    );
    let request = ModelRequest {
        system: vec!["You are a terse assistant.".to_string()],
        messages: vec![Message::User(
            "Reply with exactly the word: pong".to_string(),
        )],
        tools: Vec::new(),
        max_output_tokens: 256,
        ..Default::default()
    };
    let reply = gateway
        .complete(&request)
        .await
        .map_err(|error| format!("{error:?}"))?;
    let response = assemble(&reply.events).map_err(|error| format!("{error:?}"))?;
    println!("connected:      {} ({:?})", reply.connected, reply.locality);
    println!("reported model: {:?}", reply.reported_model);
    println!("streamed:       {}", reply.streamed);
    println!("text:           {:?}", response.text);
    println!("opaque states:  {}", response.opaque.len());
    println!("usage:          {:?}", response.usage);
    println!("finish:         {:?}", response.finish);
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("live_check reads keys from Windows Credential Manager");
}
