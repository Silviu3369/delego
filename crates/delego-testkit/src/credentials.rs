//! An in-memory credential store that records which references were resolved.

use delego_secrets::{CredentialError, CredentialRef, CredentialStore, Secret};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Default)]
pub struct MemoryCredentials {
    values: Mutex<BTreeMap<String, String>>,
    resolved: Mutex<Vec<String>>,
}

impl MemoryCredentials {
    /// A store holding `(reference name, value)` pairs.
    pub fn new(entries: &[(&str, &str)]) -> Self {
        MemoryCredentials {
            values: Mutex::new(
                entries
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
            ),
            resolved: Mutex::new(Vec::new()),
        }
    }

    /// Stores `value` under `name`, replacing what was there: a person entering a new token.
    pub fn set(&self, name: &str, value: &str) {
        self.values
            .lock()
            .expect("values lock")
            .insert(name.to_string(), value.to_string());
    }

    /// The names resolved so far, in order, found or not.
    pub fn resolved(&self) -> Vec<String> {
        self.resolved.lock().expect("resolved lock").clone()
    }
}

impl CredentialStore for MemoryCredentials {
    fn resolve(&self, reference: &CredentialRef) -> Result<Secret, CredentialError> {
        self.resolved
            .lock()
            .expect("resolved lock")
            .push(reference.name().to_string());
        self.values
            .lock()
            .expect("values lock")
            .get(reference.name())
            .map(|value| Secret::new(value.clone()))
            .ok_or(CredentialError::NotFound)
    }
}
