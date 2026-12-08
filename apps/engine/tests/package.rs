//! Update packages through `ctl package check` (M7 T7.7, ADR-030): the key a build trusts, and a
//! package's refusal reaching the person with its reason. The check's own cases are the unit
//! tests of `delego-package`.

mod common;

use common::{ctl, fresh_dir};

#[test]
fn a_build_trusts_only_its_own_key() {
    let dir = fresh_dir("engine-package", "trusted-key");
    let file = dir.join("not-a-package.delego-package");
    std::fs::write(&file, b"MZ, an installer on its own").expect("file");
    let (code, lines, stderr) = ctl(&dir, &["package", "check", file.to_str().expect("path")]);
    assert_eq!(code, Some(1), "{stderr}");
    let answer = &lines[0];
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["refusal"], "not_a_package");
    assert_eq!(answer["reason"], "This file is not a Delego package.");
    let trusted = answer["trusted_key"].as_str().expect("key");
    // A development build trusts the test key; every other build, the release key alone.
    #[cfg(feature = "dev-fakes")]
    assert_eq!(trusted, delego_package::test_key::PUBLIC_KEY_HEX);
    #[cfg(not(feature = "dev-fakes"))]
    {
        use delego_package::{PublicKey, RELEASE_PUBLIC_KEY_HEX};
        assert_eq!(trusted, RELEASE_PUBLIC_KEY_HEX);
        assert_eq!(PublicKey::from_hex(trusted), Ok(PublicKey::release()));
    }
}

#[cfg(feature = "dev-fakes")]
mod development {
    use super::*;
    use delego_package::{Version, build_package, installer_digest, test_key, to_hex};
    use std::path::{Path, PathBuf};

    fn running() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).expect("version")
    }

    fn next() -> Version {
        let running = running();
        Version {
            minor: running.minor + 1,
            patch: 0,
            ..running
        }
    }

    fn installer(dir: &Path) -> PathBuf {
        let path = dir.join(format!("Delego_{}_x64-setup.exe", next()));
        let bytes: Vec<u8> = (0..100_000u32).map(|n| (n % 253) as u8).collect();
        std::fs::write(&path, bytes).expect("installer");
        path
    }

    fn check(dir: &Path, package: &Path) -> (Option<i32>, serde_json::Value) {
        let (code, lines, stderr) =
            ctl(dir, &["package", "check", package.to_str().expect("path")]);
        assert_eq!(lines.len(), 1, "{stderr}");
        (code, lines[0].clone())
    }

    #[test]
    fn a_newer_package_signed_with_the_test_key_is_accepted() {
        let dir = fresh_dir("engine-package", "accepted");
        let installer = installer(&dir);
        let package = dir.join("next.delego-package");
        test_key::build(&package, &next(), &installer).expect("package");
        let (bytes, sha256) = installer_digest(&installer).expect("digest");
        let (code, answer) = check(&dir, &package);
        assert_eq!(code, Some(0), "{answer}");
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["version"], next().to_string());
        assert_eq!(answer["running"], env!("CARGO_PKG_VERSION"));
        assert_eq!(answer["installer_bytes"], bytes);
        assert_eq!(answer["installer_sha256"], to_hex(&sha256));
    }

    #[test]
    fn each_refusal_reaches_ctl_with_its_reason() {
        let dir = fresh_dir("engine-package", "refused");
        let installer = installer(&dir);

        let same = dir.join("same.delego-package");
        test_key::build(&same, &running(), &installer).expect("package");
        let (code, answer) = check(&dir, &same);
        assert_eq!(code, Some(1));
        assert_eq!(answer["refusal"], "not_newer");
        let running = running().to_string();
        assert_eq!(
            answer["reason"],
            format!(
                "The package holds Delego {running}, which is not newer than the running {running}."
            )
        );

        let other_key = dir.join("other-key.delego-package");
        build_package(&other_key, &next(), &installer, &test_key::other_key_pair())
            .expect("package");
        let (code, answer) = check(&dir, &other_key);
        assert_eq!(code, Some(1));
        assert_eq!(answer["refusal"], "bad_signature");

        let changed = dir.join("changed.delego-package");
        test_key::build(&changed, &next(), &installer).expect("package");
        let mut bytes = std::fs::read(&changed).expect("read");
        let last = bytes.len() - 1;
        bytes[last] ^= 0x80;
        std::fs::write(&changed, bytes).expect("write");
        let (code, answer) = check(&dir, &changed);
        assert_eq!(code, Some(1));
        assert_eq!(answer["refusal"], "installer_changed");

        let missing = dir.join("missing.delego-package");
        let (code, answer) = check(&dir, &missing);
        assert_eq!(code, Some(1));
        assert_eq!(answer["refusal"], "unreadable");
    }
}
