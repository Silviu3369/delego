//! Update packages in this build (M7 T7.7, ADR-030): which key it trusts and the check of a
//! package against it and the running version. Core's update (T7.8) runs the same check on its
//! own copy of a package; `ctl package check` runs it on a file, without Core.

use delego_package::{PublicKey, Refusal, Version, check_package, to_hex};
use std::path::Path;

/// The key whose packages this build accepts.
///
/// Invariant: a release build trusts the release key only. A development build (`dev-fakes`,
/// never in a release build: tests/architecture) trusts the test key instead, so tests can sign
/// packages; ci/package.sh checks that the release binaries hold no trace of the test key.
pub fn trusted_key() -> PublicKey {
    #[cfg(feature = "dev-fakes")]
    {
        delego_package::test_key::public_key()
    }
    #[cfg(not(feature = "dev-fakes"))]
    {
        PublicKey::release()
    }
}

/// The version this build runs, from the workspace's `version` (one for every part, M7 T7.6).
pub fn running_version() -> Result<Version, String> {
    Version::parse(env!("CARGO_PKG_VERSION"))
}

/// Checks the package at `file`: the answer as one JSON line, and the exit code (1: refused).
pub fn check(file: &Path) -> (serde_json::Value, u8) {
    let trusted = trusted_key();
    let running = match running_version() {
        Ok(running) => running,
        Err(error) => {
            let refusal = Refusal::Malformed(format!("this build's own version: {error}"));
            return (refused(&refusal, &trusted), 1);
        }
    };
    match check_package(file, &trusted, &running) {
        Ok(accepted) => (
            serde_json::json!({
                "ok": true,
                "version": accepted.version().to_string(),
                "running": running.to_string(),
                "installer_bytes": accepted.installer_bytes(),
                "installer_sha256": to_hex(accepted.installer_sha256()),
                "trusted_key": trusted.to_hex(),
            }),
            0,
        ),
        Err(refusal) => {
            tracing::info!(refusal = refusal.code(), "update package refused");
            (refused(&refusal, &trusted), 1)
        }
    }
}

fn refused(refusal: &Refusal, trusted: &PublicKey) -> serde_json::Value {
    serde_json::json!({
        "ok": false,
        "refusal": refusal.code(),
        "reason": refusal.to_string(),
        "trusted_key": trusted.to_hex(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_builds_version_is_a_package_version() {
        let running = running_version().expect("the workspace version is MAJOR.MINOR.PATCH");
        assert_eq!(running.to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn a_build_trusts_the_release_key_unless_it_is_a_development_build() {
        if cfg!(feature = "dev-fakes") {
            assert_ne!(trusted_key(), PublicKey::release());
        } else {
            assert_eq!(trusted_key(), PublicKey::release());
        }
    }
}
