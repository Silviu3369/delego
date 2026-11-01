//! Fake tools for tests and development workers (feature `dev-fakes`, never in a release build:
//! architecture test, gate Q7). Each fake writes every real effect to an [`EffectLog`] on disk
//! before it answers, so a test can count effects after the process that made them crashed.

mod effects;
mod tools;

pub use effects::EffectLog;
pub use tools::{
    FakeRead, FakeSlow, FakeWriteIdempotent, FakeWriteNonIdempotent, Fault, after_effect,
    before_effect,
};
