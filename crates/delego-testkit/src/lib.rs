//! Test support: scripted model double, fake tools, failpoints. Dev-dependency only.
//!
//! - [`ScriptedModel`] answers each call with the next reply of a script and records requests.
//! - [`scripts`] holds ready-made replies, some mirroring recorded provider scenarios.
//! - The fake tools ([`FakeRead`], [`FakeWriteIdempotent`], [`FakeWriteNonIdempotent`],
//!   [`FakeSlow`]) and the [`EffectLog`], re-exported from `delego-tools` (feature `dev-fakes`).
//! - [`MemoryCredentials`] stands in for the credential store and records what was resolved.
//! - [`w7`] builds the documents no program writes: odd, damaged and hostile PDF, Word and Excel
//!   files, each with how a reading of it must end (M10 T10.4).
//! - [`failpoint_spec`] builds the `DELEGO_FAILPOINTS` value for a child process.

mod credentials;
mod model;
pub mod scripts;
mod sealer;
pub mod w7;

pub use credentials::MemoryCredentials;
pub use delego_observability::failpoint::ENV as FAILPOINTS_ENV;
pub use delego_tools::dev_fakes::{
    EffectLog, FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent, Fault,
    after_effect, before_effect,
};
pub use model::{Reply, ScriptedModel};
pub use sealer::{MovableSealer, TestSealer};

/// The value of `DELEGO_FAILPOINTS` for `(failpoint, action)` pairs, where the action is
/// `abort`, `error` or `drop`.
pub fn failpoint_spec(entries: &[(&str, &str)]) -> String {
    entries
        .iter()
        .map(|(point, action)| format!("{point}={action}"))
        .collect::<Vec<_>>()
        .join(",")
}
