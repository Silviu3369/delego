//! Delego's release key and package signer (M7 T7.7, ADR-030). The developer runs it; it is never
//! part of Delego.
//!
//! - `key generate` makes Delego's release key, an Ed25519 key from aws-lc-rs's random generator,
//!   and stores its 32-byte seed in Windows Credential Manager as `delego/signing/release`, on
//!   this computer only. It never replaces a stored key. It prints the public half only, which
//!   goes into the source as `RELEASE_PUBLIC_KEY_HEX` (`crates/delego-package`).
//! - `key show` prints the stored key's public half.
//! - `sign <installer>` makes the update package of this source's version: the installer and its
//!   manifest, signed with the stored key, in one file. It signs only with the key this source
//!   trusts, and checks the package it wrote as an installed Delego would.
//!
//! The private key never leaves Credential Manager except into this process's memory: it is
//! never printed, logged, written to a file or given on a command line, and the copies this
//! program holds are overwritten before they are dropped (best effort: the library's key pair keeps
//! its own copy until the process ends, seconds later).

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::Ed25519KeyPair;
use clap::{Parser, Subcommand};
use delego_package::{
    Accepted, PublicKey, Version, build_package, check_package, decode_hex_32, to_hex,
};
use delego_win::credentials::{CONFIRMATION, WindowsVault, read_credential, write_confirmed};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Where the release key is kept.
const RELEASE_KEY_TARGET: &str = "delego/signing/release";

#[derive(Parser)]
#[command(
    name = "delego-signer",
    about = "Delego's release key and package signer (M7 T7.7)"
)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(subcommand)]
    Key(KeyCommand),
    /// Makes the update package of this version from its installer, signed with the stored key.
    Sign {
        /// The installer: `Delego_<version>_x64-setup.exe` (`bash ci/package.sh` builds it).
        installer: PathBuf,
        /// The package to write; beside the installer, as `Delego_<version>.delego-package`,
        /// when not given.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum KeyCommand {
    /// Makes the release key and stores it; prints its public half. Never replaces a stored key.
    Generate,
    /// Prints the stored key's public half.
    Show,
}

fn main() -> ExitCode {
    let result = match Args::parse().command {
        Command::Key(KeyCommand::Generate) => {
            generate(RELEASE_KEY_TARGET).map(|public| public_line(&public))
        }
        Command::Key(KeyCommand::Show) => {
            stored_key(RELEASE_KEY_TARGET).map(|key_pair| public_line(&PublicKey::of(&key_pair)))
        }
        Command::Sign { installer, out } => sign_release(&installer, out),
    };
    match result {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("delego-signer: {error}");
            ExitCode::from(1)
        }
    }
}

fn public_line(public: &PublicKey) -> String {
    serde_json::json!({ "target": RELEASE_KEY_TARGET, "public_key": public.to_hex() }).to_string()
}

/// A copy of the key held by this program, overwritten before it is dropped.
struct Wiped(Vec<u8>);

impl Drop for Wiped {
    fn drop(&mut self) {
        self.0.fill(0);
        // The overwrite counts as read, so the compiler keeps it.
        std::hint::black_box(&self.0);
    }
}

/// Makes a key, stores its seed as `target` and reads it back; its public half.
///
/// Invariant: a key already stored as `target` is never replaced: packages signed with it would
/// otherwise no longer match the key in the source. Credential Manager replaces a credential
/// silently, so the look and the write happen under one lock that every `key generate` on this
/// computer takes (independent review, finding 4).
fn generate(target: &str) -> Result<PublicKey, String> {
    let _one_at_a_time = generate_lock()?;
    if let Some(stored) = read_credential(target).map_err(credential_error)? {
        drop(Wiped(stored.secret.into_bytes()));
        return Err(format!(
            "a key is already stored as {target}; it is never replaced (README.md: Delego's signing key)"
        ));
    }
    let mut seed = Wiped(vec![0u8; 32]);
    SystemRandom::new()
        .fill(&mut seed.0)
        .map_err(|_| "the random generator gave no bytes".to_string())?;
    let made = Ed25519KeyPair::from_seed_unchecked(&seed.0)
        .map_err(|error| format!("the new key: {error}"))?;
    let text = Wiped(to_hex(&seed.0).into_bytes());
    drop(seed);
    let secret = std::str::from_utf8(&text.0).map_err(|_| "hex is text".to_string())?;
    write_confirmed(&WindowsVault, target, secret, &CONFIRMATION).map_err(credential_error)?;
    drop(text);
    // Read back as `sign` will read it.
    let stored = stored_key(target)?;
    if PublicKey::of(&stored) != PublicKey::of(&made) {
        return Err(format!("{target} does not read back as the key just made"));
    }
    Ok(PublicKey::of(&made))
}

/// An exclusive lock on one file in this user's temporary folder, held until it is dropped or the
/// process ends.
fn generate_lock() -> Result<std::fs::File, String> {
    let path = std::env::temp_dir().join("delego-signer-generate.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.lock()
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(file)
}

/// The key stored as `target`.
fn stored_key(target: &str) -> Result<Ed25519KeyPair, String> {
    let stored = read_credential(target)
        .map_err(credential_error)?
        .ok_or_else(|| format!("no key is stored as {target} (`key generate` makes it)"))?;
    let text = Wiped(stored.secret.into_bytes());
    let mut seed = decode_hex_32(std::str::from_utf8(&text.0).unwrap_or_default())
        .map_err(|error| format!("{target} is not a key: {error}"))?;
    let key_pair = Ed25519KeyPair::from_seed_unchecked(&seed);
    seed.fill(0);
    std::hint::black_box(&seed);
    key_pair.map_err(|error| format!("{target} is not a key: {error}"))
}

/// The error Windows gave, which never contains a secret.
fn credential_error(error: std::io::Error) -> String {
    format!("Credential Manager: {error}")
}

/// Where `ci/package.sh` records an installer that passed every check: beside it, its name with
/// `.checked` added, holding its SHA-256.
fn checked_record(installer: &Path) -> PathBuf {
    let mut name = installer.as_os_str().to_owned();
    name.push(".checked");
    PathBuf::from(name)
}

/// Where a package is made before it is checked and put at `out`.
fn partial_path(out: &Path) -> PathBuf {
    let mut name = out.as_os_str().to_owned();
    name.push(".partial");
    PathBuf::from(name)
}

/// Signs the package of this source's version with the release key.
fn sign_release(installer: &Path, out: Option<PathBuf>) -> Result<String, String> {
    let version = Version::parse(env!("CARGO_PKG_VERSION"))?;
    let key_pair = stored_key(RELEASE_KEY_TARGET)?;
    let out =
        out.unwrap_or_else(|| installer.with_file_name(format!("Delego_{version}.delego-package")));
    let accepted = sign(installer, &out, &version, &key_pair, &PublicKey::release())?;
    Ok(serde_json::json!({
        "package": out.display().to_string(),
        "version": accepted.version().to_string(),
        "installer_bytes": accepted.installer_bytes(),
        "installer_sha256": to_hex(accepted.installer_sha256()),
        "public_key": PublicKey::release().to_hex(),
    })
    .to_string())
}

/// Makes the package of `version` at `out` and checks it as an installed Delego would.
///
/// Invariants:
/// - only an installer named for `version` is signed, and only with the key whose public half is
///   `trusted` (the one in the source), so no package is made that no build accepts;
/// - only the installer `ci/package.sh` recorded after every one of its checks passed: the bytes
///   signed have the SHA-256 of its record (independent review, finding 1);
/// - a package is made beside `out` and put there only once it checks; otherwise it is removed,
///   so no signed file is left that was refused (finding 2).
fn sign(
    installer: &Path,
    out: &Path,
    version: &Version,
    key_pair: &Ed25519KeyPair,
    trusted: &PublicKey,
) -> Result<Accepted, String> {
    let expected = format!("Delego_{version}_x64-setup.exe");
    let name = installer.file_name().and_then(|name| name.to_str());
    if name != Some(expected.as_str()) {
        return Err(format!(
            "the installer of Delego {version} is {expected}, not {}",
            installer.display()
        ));
    }
    if PublicKey::of(key_pair) != *trusted {
        return Err(
            "the stored key is not the one the source trusts (RELEASE_PUBLIC_KEY_HEX); nothing signed"
                .to_string(),
        );
    }
    let checked = checked_sha256(installer)?;
    let partial = partial_path(out);
    if partial.exists() {
        std::fs::remove_file(&partial)
            .map_err(|error| format!("{}: {error}", partial.display()))?;
    }
    build_package(&partial, version, installer, key_pair)
        .map_err(|error| format!("{}: {error}", partial.display()))?;
    match check_made(&partial, trusted, &checked) {
        Ok(accepted) => {
            // Replaces an older package at `out`.
            std::fs::rename(&partial, out).map_err(|error| {
                let _ = std::fs::remove_file(&partial);
                format!("{}: {error}", out.display())
            })?;
            Ok(accepted)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            Err(error)
        }
    }
}

/// The SHA-256 in `ci/package.sh`'s record of `installer`.
fn checked_sha256(installer: &Path) -> Result<[u8; 32], String> {
    let record = checked_record(installer);
    let text = std::fs::read_to_string(&record).map_err(|error| {
        format!(
            "{}: {error}; only an installer that bash ci/package.sh checked is signed",
            record.display()
        )
    })?;
    decode_hex_32(text.trim_end()).map_err(|error| {
        format!(
            "{} is not bash ci/package.sh's record: {error}",
            record.display()
        )
    })
}

/// Checks the package just made as an installed Delego older than any version would, and that
/// its installer is the one `ci/package.sh` checked.
fn check_made(package: &Path, trusted: &PublicKey, checked: &[u8; 32]) -> Result<Accepted, String> {
    let oldest = Version {
        major: 0,
        minor: 0,
        patch: 0,
    };
    let accepted = check_package(package, trusted, &oldest)
        .map_err(|refusal| format!("the package just made is refused: {refusal}"))?;
    if accepted.installer_sha256() != checked {
        return Err(format!(
            "the installer is not the one ci/package.sh checked (SHA-256 {}, recorded {}); nothing signed",
            to_hex(accepted.installer_sha256()),
            to_hex(checked)
        ));
    }
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use delego_win::credentials::delete_confirmed;

    /// A test key's target, deleted when dropped, also when the test fails.
    struct TestTarget(String);

    impl TestTarget {
        fn new(name: &str) -> TestTarget {
            TestTarget(format!("delego/test/signing-{name}-{}", std::process::id()))
        }
    }

    impl Drop for TestTarget {
        fn drop(&mut self) {
            let _ = delete_confirmed(&WindowsVault, &self.0, &CONFIRMATION);
        }
    }

    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("delego-signer-unit")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn version() -> Version {
        Version::parse("0.9.0").expect("version")
    }

    /// Records `installer` as `ci/package.sh` does once every check passed.
    fn record_checked(installer: &Path) {
        let (_, sha256) = delego_package::installer_digest(installer).expect("digest");
        std::fs::write(checked_record(installer), format!("{}\n", to_hex(&sha256)))
            .expect("record");
    }

    /// No package and no partial file at `out`.
    fn nothing_at(out: &Path) -> bool {
        !out.exists() && !partial_path(out).exists()
    }

    #[test]
    fn a_generated_key_is_stored_read_back_and_never_replaced() {
        let target = TestTarget::new("generate");
        let public = generate(&target.0).expect("generated");
        assert_eq!(
            PublicKey::of(&stored_key(&target.0).expect("stored")),
            public
        );
        // The stored text is the seed in hex: 64 characters, not the public half.
        let stored = read_credential(&target.0).expect("read").expect("stored");
        assert_eq!(stored.secret.len(), 64);
        assert_ne!(stored.secret, public.to_hex());
        drop(Wiped(stored.secret.into_bytes()));

        let again = generate(&target.0).expect_err("never replaced");
        assert!(again.contains("never replaced"), "{again}");
        assert_eq!(
            PublicKey::of(&stored_key(&target.0).expect("stored")),
            public
        );
    }

    #[test]
    fn two_generated_keys_differ() {
        let first = TestTarget::new("first");
        let second = TestTarget::new("second");
        assert_ne!(
            generate(&first.0).expect("first"),
            generate(&second.0).expect("second")
        );
    }

    #[test]
    fn a_missing_key_signs_nothing() {
        let target = TestTarget::new("missing");
        let Err(error) = stored_key(&target.0) else {
            panic!("a key read where none is stored")
        };
        assert!(error.contains("no key is stored"), "{error}");
    }

    #[test]
    fn a_package_is_signed_with_the_trusted_key_only_and_checks() {
        let target = TestTarget::new("sign");
        let public = generate(&target.0).expect("generated");
        let key_pair = stored_key(&target.0).expect("stored");
        let dir = fresh("sign");
        let installer = dir.join("Delego_0.9.0_x64-setup.exe");
        std::fs::write(&installer, vec![7u8; 50_000]).expect("installer");
        let out = dir.join("Delego_0.9.0.delego-package");

        record_checked(&installer);
        let accepted = sign(&installer, &out, &version(), &key_pair, &public).expect("signed");
        assert!(!partial_path(&out).exists());
        assert_eq!(accepted.version(), version());
        assert_eq!(accepted.installer_bytes(), 50_000);
        // Signed again over the old package.
        sign(&installer, &out, &version(), &key_pair, &public).expect("signed again");

        // Another trusted key: nothing is signed, the old package stays as it was.
        let before = std::fs::read(&out).expect("package");
        let other = PublicKey::from_hex(&"ab".repeat(32)).expect("key");
        let refused = sign(&installer, &out, &version(), &key_pair, &other).expect_err("refused");
        assert!(
            refused.contains("not the one the source trusts"),
            "{refused}"
        );
        assert_eq!(std::fs::read(&out).expect("package"), before);
    }

    #[test]
    fn only_an_installer_that_ci_package_sh_checked_is_signed() {
        // Independent review, finding 1: an installer whose checks did not all pass, or that
        // changed since, is never signed, and no signed file is left behind (finding 2).
        let target = TestTarget::new("checked");
        let public = generate(&target.0).expect("generated");
        let key_pair = stored_key(&target.0).expect("stored");
        let dir = fresh("checked");
        let installer = dir.join("Delego_0.9.0_x64-setup.exe");
        std::fs::write(&installer, vec![9u8; 30_000]).expect("installer");
        let out = dir.join("Delego_0.9.0.delego-package");

        // No record: ci/package.sh stopped before its last check, or never ran.
        let refused =
            sign(&installer, &out, &version(), &key_pair, &public).expect_err("no record");
        assert!(refused.contains("ci/package.sh"), "{refused}");
        assert!(nothing_at(&out));

        // A record of other bytes: the installer changed after it was checked. It is found only
        // once the package is made, from the bytes read: the signed file is removed.
        record_checked(&installer);
        std::fs::write(&installer, vec![8u8; 30_000]).expect("installer changed");
        let refused = sign(&installer, &out, &version(), &key_pair, &public).expect_err("changed");
        assert!(
            refused.contains("not the one ci/package.sh checked"),
            "{refused}"
        );
        assert!(nothing_at(&out));

        // A record that is not a SHA-256.
        std::fs::write(checked_record(&installer), "yes\n").expect("record");
        let refused =
            sign(&installer, &out, &version(), &key_pair, &public).expect_err("bad record");
        assert!(refused.contains("ci/package.sh"), "{refused}");
        assert!(nothing_at(&out));

        record_checked(&installer);
        sign(&installer, &out, &version(), &key_pair, &public).expect("signed");
        assert!(out.exists() && !partial_path(&out).exists());
    }

    #[test]
    fn two_generations_at_once_store_one_key() {
        // Independent review, finding 4: Credential Manager replaces a credential silently, so
        // two `key generate` at once must not both find none and both store one.
        let target = TestTarget::new("race");
        let start = std::sync::Barrier::new(4);
        let results: Vec<Result<PublicKey, String>> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        generate(&target.0)
                    })
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("thread"))
                .collect()
        });
        let made: Vec<&PublicKey> = results
            .iter()
            .filter_map(|result| result.as_ref().ok())
            .collect();
        assert_eq!(made.len(), 1, "{results:?}");
        assert_eq!(
            PublicKey::of(&stored_key(&target.0).expect("stored")),
            *made[0]
        );
    }

    #[test]
    fn only_the_installer_of_the_version_is_signed() {
        let target = TestTarget::new("name");
        let public = generate(&target.0).expect("generated");
        let key_pair = stored_key(&target.0).expect("stored");
        let dir = fresh("name");
        for name in [
            "Delego_0.8.0_x64-setup.exe",
            "other.exe",
            "Delego_0.9.0_x64-setup.msi",
        ] {
            let installer = dir.join(name);
            std::fs::write(&installer, b"MZ").expect("installer");
            record_checked(&installer);
            let out = dir.join(format!("{name}.delego-package"));
            let refused = sign(&installer, &out, &version(), &key_pair, &public).expect_err(name);
            assert!(refused.contains("Delego_0.9.0_x64-setup.exe"), "{refused}");
            assert!(!out.exists(), "{name}");
        }
    }
}
