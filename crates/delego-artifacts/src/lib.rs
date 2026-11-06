//! Managed files (architecture.md §11.2, §11.3; M2 T2.12): path rules, and the content store
//! for artifacts and sources.

/// The path rules live with the managed files in `delego-storage` (moved in T2.15, so skill
/// packages use the same rules); re-exported here for the content store's callers.
pub use delego_storage::paths;
pub mod store;
