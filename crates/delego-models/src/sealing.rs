//! Opaque provider state at rest (model-gateway.md §7, ADR-021).
//!
//! Reasoning items, thought signatures and similar state must be sent back to the provider, so
//! Delego stores them with the run, sealed: DPAPI for the current user on this computer in Delego
//! builds, a stand-in in tests. A sealed blob that was changed never opens to other data.

/// Seals and opens opaque provider state.
pub trait StateSealer: Send + Sync {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, String>;
}
