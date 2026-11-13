//! Credential-reference interface; secret values never cross this boundary.
//!
//! A [`CredentialRef`] names a credential in the operating system's store; it comes from a
//! provider or connection record, never from model output (security.md §8.1). Only the
//! dispatcher and the model gateway resolve one, right before use. The Windows backend is
//! Credential Manager (ADR-021): [`WindowsCredentials`].

use std::fmt;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::WindowsCredentials;

/// The name of a credential in the store, for example `delego/connection/<id>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CredentialRef(String);

impl CredentialRef {
    pub fn new(name: impl Into<String>) -> Self {
        CredentialRef(name.into())
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// A resolved credential. `Debug` never shows it and there is no `Display`, so it cannot reach
/// a log line or an error message by formatting.
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    /// The value, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialError {
    NotFound,
    /// The store could not be read; the reason never contains the secret.
    Unavailable(String),
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CredentialError::NotFound => write!(f, "credential not found"),
            CredentialError::Unavailable(reason) => {
                write!(f, "credential store unavailable: {reason}")
            }
        }
    }
}

impl std::error::Error for CredentialError {}

pub trait CredentialStore: Send + Sync {
    fn resolve(&self, reference: &CredentialRef) -> Result<Secret, CredentialError>;

    /// Deletes the credential `reference` names (an account removed, M4 T4.2); `false` when
    /// there was none. A store that cannot delete says so.
    fn delete(&self, reference: &CredentialRef) -> Result<bool, CredentialError> {
        let _ = reference;
        Err(CredentialError::Unavailable(
            "this credential store cannot delete".to_string(),
        ))
    }
}

/// A store with no credentials, for configurations that need none.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoCredentials;

impl CredentialStore for NoCredentials {
    fn resolve(&self, _reference: &CredentialRef) -> Result<Secret, CredentialError> {
        Err(CredentialError::NotFound)
    }

    fn delete(&self, _reference: &CredentialRef) -> Result<bool, CredentialError> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_never_formatted() {
        let secret = Secret::new("token-123");
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert_eq!(format!("{:?}", Some(&secret)), "Some(Secret(<redacted>))");
        assert_eq!(secret.expose(), "token-123");
    }

    #[test]
    fn the_empty_store_finds_nothing() {
        assert_eq!(
            NoCredentials.resolve(&CredentialRef::new("x")).err(),
            Some(CredentialError::NotFound)
        );
    }
}
