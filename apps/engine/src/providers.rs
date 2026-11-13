//! Providers as Core and the worker use them (M2 T2.8): what the user may add, and the gateway
//! for one model of a provider.
//!
//! - A provider's credential reference must name an entry of Delego's own provider namespace
//!   (`delego/provider/<name>`), so configuration can never point Core at another
//!   application's credentials.
//! - The gateway goes through the egress rules of its endpoint (plain HTTP only to loopback);
//!   the credential is resolved by the gateway right before each request.

use delego_ledger::{ProviderAuth, ProviderRecord};
use delego_models::adapters::{AdapterOptions, adapter_for};
use delego_models::egress::{EgressLimits, EgressRules, HttpClient, SystemLookup};
use delego_models::gateway::{Auth, CredentialRef, Endpoint, HttpGateway, egress_rules_for};
use delego_models::{Message, ModelRequest};
use delego_secrets::CredentialStore;
use std::sync::Arc;

/// The only credential names a provider may use.
pub const CREDENTIAL_PREFIX: &str = "delego/provider/";
const MAX_ID: usize = 64;

/// Provider ids: letters, digits, `.`, `_` and `-`, 1 to 64 characters.
pub fn check_provider_id(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "provider id `{id}`: letters, digits, `.`, `_` and `-`, 1 to {MAX_ID} characters"
        ))
    }
}

/// A credential reference in Delego's provider namespace, with a name after the prefix.
pub fn check_credential_ref(reference: &str) -> Result<(), String> {
    let name = reference.strip_prefix(CREDENTIAL_PREFIX).unwrap_or("");
    if name.is_empty() || reference.chars().any(char::is_control) {
        return Err(format!(
            "credential reference `{reference}`: must be `{CREDENTIAL_PREFIX}<name>`"
        ));
    }
    Ok(())
}

/// The gateway for `model` of `provider`, under the egress rules of its endpoint. Fails for an
/// unknown protocol family or an endpoint the egress rules refuse; never sends anything.
pub fn gateway_for(
    provider: &ProviderRecord,
    model: &str,
    credentials: Arc<dyn CredentialStore>,
) -> Result<HttpGateway, String> {
    let rules = egress_rules_for(&provider.base_url, provider.locality)?;
    gateway_with_rules(provider, model, credentials, rules)
}

/// The same under narrower rules: those the data policy leaves for a run (T2.10).
pub fn gateway_with_rules(
    provider: &ProviderRecord,
    model: &str,
    credentials: Arc<dyn CredentialStore>,
    rules: EgressRules,
) -> Result<HttpGateway, String> {
    let adapter = adapter_for(&provider.protocol)
        .ok_or_else(|| format!("unknown protocol family `{}`", provider.protocol))?;
    let client = HttpClient::new(rules, EgressLimits::default(), Arc::new(SystemLookup))
        .map_err(|error| error.to_string())?;
    let reference = || {
        provider
            .credential_ref
            .as_deref()
            .map(CredentialRef::new)
            .ok_or_else(|| "the provider has no credential reference".to_string())
    };
    let auth = match provider.auth {
        ProviderAuth::None => Auth::None,
        ProviderAuth::Bearer => Auth::Bearer(reference()?),
        ProviderAuth::XApiKey => Auth::XApiKey(reference()?),
    };
    Ok(HttpGateway::new(
        client,
        adapter,
        Endpoint {
            base_url: provider.base_url.clone(),
            model: model.to_string(),
            auth,
            options: AdapterOptions::default(),
        },
        credentials,
    ))
}

/// The one short call `provider.test` makes: no tools, no user data.
pub fn echo_request() -> ModelRequest {
    ModelRequest {
        system: Vec::new(),
        messages: vec![Message::User(
            "Reply with exactly the word: pong".to_string(),
        )],
        max_output_tokens: 256,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_ids_are_short_plain_names() {
        for good in ["local", "gpu-box.lan", "a_b-1"] {
            assert!(check_provider_id(good).is_ok(), "{good}");
        }
        for bad in ["", "has space", "slash/name", &"x".repeat(65)] {
            assert!(check_provider_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn credentials_come_only_from_the_provider_namespace() {
        assert!(check_credential_ref("delego/provider/hosted").is_ok());
        for bad in [
            "delego/provider/",
            "delego/connection/mail",
            "git:https://forge.example.test",
            "delego/provider/a\nb",
        ] {
            assert!(check_credential_ref(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_gateway_needs_a_known_family_and_an_allowed_endpoint() {
        let record = |protocol: &str, base_url: &str| ProviderRecord {
            id: "p".into(),
            protocol: protocol.into(),
            base_url: base_url.into(),
            auth: ProviderAuth::None,
            credential_ref: None,
            locality: None,
            enabled: true,
        };
        let family = delego_models::adapters::FAMILIES[0];
        let none: Arc<dyn CredentialStore> = Arc::new(delego_secrets::NoCredentials);
        assert!(gateway_for(&record(family, "http://127.0.0.1:9/v1"), "m", none.clone()).is_ok());
        assert!(
            gateway_for(
                &record("no-such-family", "http://127.0.0.1:9/v1"),
                "m",
                none.clone()
            )
            .is_err()
        );
        assert!(gateway_for(&record(family, "ftp://127.0.0.1/v1"), "m", none.clone()).is_err());
        let mut keyless = record(family, "https://models.example.test/v1");
        keyless.auth = ProviderAuth::Bearer;
        assert!(
            gateway_for(&keyless, "m", none).is_err(),
            "bearer without a reference"
        );
    }
}
