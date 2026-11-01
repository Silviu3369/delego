//! Test support: scripted model double, fake tools, failpoints. Dev-dependency only.
//!
//! - [`ScriptedModel`] answers each call with the next reply of a script and records requests.
//! - [`scripts`] holds ready-made replies, some mirroring recorded provider scenarios.
//! - The fake tools ([`FakeRead`], [`FakeWriteIdempotent`], [`FakeWriteNonIdempotent`],
//!   [`FakeSlow`]) write every real effect to an [`EffectLog`] on disk before they answer, so a
//!   test can count effects after the process that made them crashed.
//! - [`MemoryCredentials`] stands in for the credential store and records what was resolved.
//! - [`failpoint_spec`] builds the `DELEGO_FAILPOINTS` value for a child process.

mod credentials;
mod effects;
mod model;
pub mod scripts;
mod tools;

pub use credentials::MemoryCredentials;
pub use delego_observability::failpoint::ENV as FAILPOINTS_ENV;
pub use effects::EffectLog;
pub use model::{Reply, ScriptedModel};
pub use tools::{
    FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent, Fault, after_effect,
    before_effect,
};

/// The value of `DELEGO_FAILPOINTS` for `(failpoint, action)` pairs, where the action is
/// `abort`, `error` or `drop`.
pub fn failpoint_spec(entries: &[(&str, &str)]) -> String {
    entries
        .iter()
        .map(|(point, action)| format!("{point}={action}"))
        .collect::<Vec<_>>()
        .join(",")
}
