//! Delego's update packages (ADR-030, M7 T7.7).
//!
//! A package is one file: the installer of a new version, and a manifest that names the product,
//! the version and the installer's size and SHA-256, signed with Delego's own Ed25519 key. Core
//! checks a package before anything installs it (T7.8), so [`check_package`] decides what code
//! runs on the person's computer. It is kept small and readable, and every change to it is
//! reviewed independently, like the security-critical crates (`docs/review/security-review.md`).
//!
//! The file, in order:
//!
//! 1. 8 bytes: [`MAGIC`].
//! 2. 4 bytes: the manifest's length, little-endian, 1 to [`MAX_MANIFEST_BYTES`].
//! 3. The manifest: JSON, [`Manifest`].
//! 4. 64 bytes: the Ed25519 signature over [`SIGNATURE_CONTEXT`] followed by the manifest's
//!    bytes, exactly as they are in the file.
//! 5. The installer: exactly as many bytes as the manifest says, and nothing after them.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;

use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The product a package must name.
pub const PRODUCT: &str = "Delego";

/// The first bytes of every package.
pub const MAGIC: &[u8; 8] = b"DELEGOPK";

/// The only manifest format there is.
pub const FORMAT: u32 = 1;

/// What the signature covers before the manifest's bytes, so that a signature Delego's key made
/// for anything else can never pass as a package's.
pub const SIGNATURE_CONTEXT: &[u8] = b"Delego package manifest, format 1\n";

/// A longer manifest is refused unread.
pub const MAX_MANIFEST_BYTES: u32 = 4096;

/// A larger installer is refused unread. Delego's is about 13 MB (M7 T7.6).
pub const MAX_INSTALLER_BYTES: u64 = 1 << 30;

/// An Ed25519 signature.
pub const SIGNATURE_BYTES: usize = 64;

/// The bytes before the manifest: [`MAGIC`] and the manifest's length.
const PREFIX_BYTES: u64 = 12;

/// The public half of Delego's release key (M7 T7.7). Its private half is in Windows Credential
/// Manager on the developer's computer, as `delego/signing/release`, seen by no one and in no
/// backup. Losing it means installed copies accept no new package (`README.md`).
pub const RELEASE_PUBLIC_KEY_HEX: &str =
    "d3b3216406c1a5bebf427450356fa20f32022acc4b7133e4a81c3f965322015e";

/// The signed manifest. Unknown and repeated fields are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub product: String,
    pub version: String,
    pub installer_bytes: u64,
    /// Lowercase hex, 64 characters.
    pub installer_sha256: String,
}

/// A version as Delego writes it: MAJOR.MINOR.PATCH, decimal, without leading zeros or anything
/// else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    // The derived order compares these fields in this order: major, then minor, then patch.
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn parse(text: &str) -> Result<Version, String> {
        let parts: Vec<&str> = text.split('.').collect();
        if parts.len() != 3 {
            return Err(format!("{text:?} is not MAJOR.MINOR.PATCH"));
        }
        Ok(Version {
            major: version_number(parts[0], text)?,
            minor: version_number(parts[1], text)?,
            patch: version_number(parts[2], text)?,
        })
    }
}

/// One number of a version: ASCII digits only, no leading zero except `0` itself.
fn version_number(part: &str, whole: &str) -> Result<u64, String> {
    let digits_only = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let leading_zero = part.len() > 1 && part.starts_with('0');
    if !digits_only || leading_zero {
        return Err(format!("{whole:?} is not MAJOR.MINOR.PATCH"));
    }
    part.parse::<u64>()
        .map_err(|_| format!("{whole:?} has a number too large"))
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// An Ed25519 public key: the one a build trusts, or the public half of a signing key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey([u8; 32]);

impl PublicKey {
    /// From 64 lowercase hex characters.
    pub fn from_hex(text: &str) -> Result<PublicKey, String> {
        Ok(PublicKey(decode_hex::<32>(text)?))
    }

    /// The release key compiled into this build.
    pub fn release() -> PublicKey {
        // black_box: the hex text stays in the binary as written, where ci/package.sh finds it.
        match PublicKey::from_hex(std::hint::black_box(RELEASE_PUBLIC_KEY_HEX)) {
            Ok(key) => key,
            // A unit test proves the constant decodes; this is never reached in a tested build.
            Err(error) => panic!("RELEASE_PUBLIC_KEY_HEX is not a key: {error}"),
        }
    }

    /// The public half of a signing key.
    pub fn of(key_pair: &Ed25519KeyPair) -> PublicKey {
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(key_pair.public_key().as_ref());
        PublicKey(bytes)
    }

    pub fn to_hex(&self) -> String {
        to_hex(&self.0)
    }
}

/// What a check found in an accepted package.
///
/// Its fields are private, so only [`check_package`] makes one: holding an `Accepted` means a
/// package passed the check (independent review, finding 5).
///
/// ```compile_fail
/// let accepted = delego_package::Accepted {
///     version: delego_package::Version { major: 9, minor: 0, patch: 0 },
///     installer_offset: 0,
///     installer_bytes: 1,
///     installer_sha256: [0; 32],
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    version: Version,
    installer_offset: u64,
    installer_bytes: u64,
    installer_sha256: [u8; 32],
}

impl Accepted {
    /// The version the signed manifest names.
    pub fn version(&self) -> Version {
        self.version
    }

    /// Where the installer starts in the package file.
    pub fn installer_offset(&self) -> u64 {
        self.installer_offset
    }

    /// The installer's size the signed manifest names, which the bytes read had.
    pub fn installer_bytes(&self) -> u64 {
        self.installer_bytes
    }

    /// The installer's SHA-256 the signed manifest names, which the bytes read had. The bytes
    /// are those read during the check; whoever uses the file later hashes what it reads again.
    pub fn installer_sha256(&self) -> &[u8; 32] {
        &self.installer_sha256
    }
}

/// Why a package is refused. [`Refusal::code`] names it for programs; `Display` says it for a
/// person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The file could not be opened or read.
    Unreadable(String),
    /// It does not start like a package, or ends before its signature.
    NotAPackage,
    /// Not signed with the trusted key, or its manifest changed after it was signed.
    BadSignature,
    /// Signed, but its manifest is not one this build reads.
    Malformed(String),
    /// Signed, for another product.
    OtherProduct(String),
    /// Signed, but not newer than the running version.
    NotNewer { running: Version, package: Version },
    /// The installer's bytes are not the ones the signed manifest names.
    InstallerChanged,
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Unreadable(_) => "unreadable",
            Refusal::NotAPackage => "not_a_package",
            Refusal::BadSignature => "bad_signature",
            Refusal::Malformed(_) => "malformed",
            Refusal::OtherProduct(_) => "other_product",
            Refusal::NotNewer { .. } => "not_newer",
            Refusal::InstallerChanged => "installer_changed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unreadable(error) => write!(f, "The package could not be read: {error}."),
            Refusal::NotAPackage => write!(f, "This file is not a Delego package."),
            Refusal::BadSignature => write!(
                f,
                "The package is not signed with Delego's key, or its manifest was changed after it was signed."
            ),
            Refusal::Malformed(what) => {
                write!(
                    f,
                    "The package's manifest is not one this Delego reads: {what}."
                )
            }
            Refusal::OtherProduct(product) => {
                write!(f, "The package is for {product:?}, not for Delego.")
            }
            Refusal::NotNewer { running, package } => write!(
                f,
                "The package holds Delego {package}, which is not newer than the running {running}."
            ),
            Refusal::InstallerChanged => write!(
                f,
                "The installer in the package is not the one its signed manifest names: a byte or its size changed."
            ),
        }
    }
}

/// Checks the package at `path` against the key this build trusts and the version it runs.
///
/// Invariants:
/// - nothing in the manifest is believed before its signature verifies with `trusted`;
/// - `Ok` only for a package that names Delego, whose version is newer than `running`, and whose
///   installer is exactly the manifest's size and SHA-256, with nothing after it;
/// - the file is read once, from its start to its end, through one handle, so the bytes checked
///   are the bytes that were read.
pub fn check_package(
    path: &Path,
    trusted: &PublicKey,
    running: &Version,
) -> Result<Accepted, Refusal> {
    let mut file = File::open(path).map_err(|error| Refusal::Unreadable(error.to_string()))?;
    let header = read_header(&mut file)?;
    // The signature first: until it verifies, the manifest is unknown bytes.
    verify_signature(trusted, &header.manifest, &header.signature)?;
    let manifest: Manifest = serde_json::from_slice(&header.manifest)
        .map_err(|error| Refusal::Malformed(error.to_string()))?;
    if manifest.format != FORMAT {
        return Err(Refusal::Malformed(format!("format {}", manifest.format)));
    }
    if manifest.product != PRODUCT {
        return Err(Refusal::OtherProduct(manifest.product));
    }
    let version = Version::parse(&manifest.version).map_err(Refusal::Malformed)?;
    if version <= *running {
        return Err(Refusal::NotNewer {
            running: *running,
            package: version,
        });
    }
    let expected = decode_hex::<32>(&manifest.installer_sha256)
        .map_err(|error| Refusal::Malformed(format!("installer_sha256: {error}")))?;
    if manifest.installer_bytes == 0 || manifest.installer_bytes > MAX_INSTALLER_BYTES {
        return Err(Refusal::Malformed(format!(
            "an installer of {} bytes",
            manifest.installer_bytes
        )));
    }
    let found = hash_installer(&mut file, manifest.installer_bytes)?;
    if found != expected {
        return Err(Refusal::InstallerChanged);
    }
    Ok(Accepted {
        version,
        installer_offset: header.installer_offset,
        installer_bytes: manifest.installer_bytes,
        installer_sha256: expected,
    })
}

/// Everything before the installer.
struct Header {
    manifest: Vec<u8>,
    signature: [u8; SIGNATURE_BYTES],
    installer_offset: u64,
}

/// Reads the magic, the manifest's length, the manifest and the signature.
fn read_header(file: &mut File) -> Result<Header, Refusal> {
    let mut magic = [0u8; 8];
    read_part(file, &mut magic)?;
    if &magic != MAGIC {
        return Err(Refusal::NotAPackage);
    }
    let mut length = [0u8; 4];
    read_part(file, &mut length)?;
    let manifest_length = u32::from_le_bytes(length);
    if manifest_length == 0 || manifest_length > MAX_MANIFEST_BYTES {
        return Err(Refusal::NotAPackage);
    }
    let mut manifest = vec![0u8; manifest_length as usize];
    read_part(file, &mut manifest)?;
    let mut signature = [0u8; SIGNATURE_BYTES];
    read_part(file, &mut signature)?;
    Ok(Header {
        manifest,
        signature,
        installer_offset: PREFIX_BYTES + u64::from(manifest_length) + SIGNATURE_BYTES as u64,
    })
}

/// Fills `buffer`. A file that ends first is not a package.
fn read_part(file: &mut File, buffer: &mut [u8]) -> Result<(), Refusal> {
    file.read_exact(buffer).map_err(|error| match error.kind() {
        io::ErrorKind::UnexpectedEof => Refusal::NotAPackage,
        _ => Refusal::Unreadable(error.to_string()),
    })
}

/// `Ok` only if `signature` is the trusted key's over [`signed_message`] of `manifest`.
fn verify_signature(
    trusted: &PublicKey,
    manifest: &[u8],
    signature: &[u8; SIGNATURE_BYTES],
) -> Result<(), Refusal> {
    UnparsedPublicKey::new(&ED25519, trusted.0)
        .verify(&signed_message(manifest), signature)
        .map_err(|_| Refusal::BadSignature)
}

/// The SHA-256 of the next `expected_bytes` bytes of `file`, which must be its last ones.
fn hash_installer(file: &mut File, expected_bytes: u64) -> Result<[u8; 32], Refusal> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut remaining = expected_bytes;
    while remaining > 0 {
        let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = read_some(file, &mut buffer[..want])?;
        if read == 0 {
            // The file ends before the installer the manifest names.
            return Err(Refusal::InstallerChanged);
        }
        hasher.update(&buffer[..read]);
        remaining -= read as u64;
    }
    let mut after = [0u8; 1];
    if read_some(file, &mut after)? != 0 {
        // Bytes after the installer the manifest names.
        return Err(Refusal::InstallerChanged);
    }
    Ok(hasher.finalize().into())
}

/// One read, tried again if Windows interrupted it.
fn read_some(file: &mut File, buffer: &mut [u8]) -> Result<usize, Refusal> {
    loop {
        match file.read(buffer) {
            Ok(read) => return Ok(read),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Refusal::Unreadable(error.to_string())),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Taking the installer out of a checked package (M7 T7.8).
// ---------------------------------------------------------------------------------------------

/// Copies the installer of the package at `package`, which [`check_package`] accepted as
/// `accepted`, to `out`, a new file.
///
/// Invariants (the T7.7 review, for T7.8): `Accepted` describes the bytes the check read, not
/// the file afterwards, so the bytes are read again here: exactly `installer_bytes()` of them
/// from `installer_offset()`, hashed as they are copied, and kept only if their SHA-256 is
/// `installer_sha256()`, what the signed manifest names. A copy that differs or could not be
/// finished is removed; an existing `out` is never written over.
pub fn extract_installer(package: &Path, accepted: &Accepted, out: &Path) -> Result<(), String> {
    let mut source = File::open(package).map_err(|error| format!("the package: {error}"))?;
    source
        .seek(io::SeekFrom::Start(accepted.installer_offset))
        .map_err(|error| format!("the package: {error}"))?;
    let mut copy = File::create_new(out).map_err(|error| format!("the installer: {error}"))?;
    let copied = copy_installer(&mut source, &mut copy, accepted);
    drop(copy);
    if copied.is_err() {
        let _ = std::fs::remove_file(out);
    }
    copied
}

/// Copies `accepted.installer_bytes` bytes from `source` to `copy`, then checks their SHA-256.
fn copy_installer(source: &mut File, copy: &mut File, accepted: &Accepted) -> Result<(), String> {
    let changed = || "the installer in the package changed after the check".to_string();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut remaining = accepted.installer_bytes;
    while remaining > 0 {
        let want = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = read_some(source, &mut buffer[..want]).map_err(|refusal| refusal.to_string())?;
        if read == 0 {
            return Err(changed());
        }
        hasher.update(&buffer[..read]);
        copy.write_all(&buffer[..read])
            .map_err(|error| format!("the installer: {error}"))?;
        remaining -= read as u64;
    }
    let sha256: [u8; 32] = hasher.finalize().into();
    if sha256 != accepted.installer_sha256 {
        return Err(changed());
    }
    copy.sync_all()
        .map_err(|error| format!("the installer: {error}"))
}

// ---------------------------------------------------------------------------------------------
// Making a package: the signer tool (`tools/package-signer`) and the tests.
// ---------------------------------------------------------------------------------------------

/// The installer's size and SHA-256, for its manifest.
pub fn installer_digest(installer: &Path) -> io::Result<(u64, [u8; 32])> {
    let mut file = File::open(installer)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut bytes = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((bytes, hasher.finalize().into()));
        }
        hasher.update(&buffer[..read]);
        bytes += read as u64;
    }
}

/// The manifest of Delego `version` with an installer of this size and SHA-256.
pub fn manifest_for(
    version: &Version,
    installer_bytes: u64,
    installer_sha256: &[u8; 32],
) -> Manifest {
    Manifest {
        format: FORMAT,
        product: PRODUCT.to_string(),
        version: version.to_string(),
        installer_bytes,
        installer_sha256: to_hex(installer_sha256),
    }
}

/// The manifest's bytes, as they are signed and written.
pub fn encode_manifest(manifest: &Manifest) -> Result<Vec<u8>, String> {
    serde_json::to_vec(manifest).map_err(|error| error.to_string())
}

/// What the signature covers: [`SIGNATURE_CONTEXT`], then the manifest's bytes.
pub fn signed_message(manifest: &[u8]) -> Vec<u8> {
    let mut message = SIGNATURE_CONTEXT.to_vec();
    message.extend_from_slice(manifest);
    message
}

/// Signs a manifest's bytes.
pub fn sign_manifest(key_pair: &Ed25519KeyPair, manifest: &[u8]) -> [u8; SIGNATURE_BYTES] {
    let signature = key_pair.sign(&signed_message(manifest));
    let mut bytes = [0u8; SIGNATURE_BYTES];
    bytes.copy_from_slice(signature.as_ref());
    bytes
}

/// Writes a package at `out`, which must not exist: the header, `manifest`, `signature`, then
/// `installer`. A file it could not finish is removed.
pub fn write_package(
    out: &Path,
    manifest: &[u8],
    signature: &[u8; SIGNATURE_BYTES],
    installer: &[u8],
) -> io::Result<()> {
    let length = u32::try_from(manifest.len())
        .ok()
        .filter(|length| (1..=MAX_MANIFEST_BYTES).contains(length))
        .ok_or_else(|| io::Error::other("the manifest is empty or longer than 4096 bytes"))?;
    let mut file = File::create_new(out)?;
    let written = write_parts(
        &mut file,
        &length.to_le_bytes(),
        manifest,
        signature,
        installer,
    );
    if written.is_err() {
        drop(file);
        let _ = std::fs::remove_file(out);
    }
    written
}

fn write_parts(
    file: &mut File,
    length: &[u8; 4],
    manifest: &[u8],
    signature: &[u8; SIGNATURE_BYTES],
    installer: &[u8],
) -> io::Result<()> {
    file.write_all(MAGIC)?;
    file.write_all(length)?;
    file.write_all(manifest)?;
    file.write_all(signature)?;
    file.write_all(installer)?;
    file.sync_all()
}

/// Makes the package of Delego `version` holding the installer at `installer`, signed with
/// `key_pair`, at `out`.
///
/// Invariant: the installer is read once, so the bytes its manifest names are the bytes written
/// (independent review, finding 2).
pub fn build_package(
    out: &Path,
    version: &Version,
    installer: &Path,
    key_pair: &Ed25519KeyPair,
) -> io::Result<()> {
    let mut bytes = Vec::new();
    File::open(installer)?
        .take(MAX_INSTALLER_BYTES + 1)
        .read_to_end(&mut bytes)?;
    build_package_from(out, version, &bytes, key_pair)
}

/// Makes the package of Delego `version` holding `installer`, signed with `key_pair`, at `out`.
pub fn build_package_from(
    out: &Path,
    version: &Version,
    installer: &[u8],
    key_pair: &Ed25519KeyPair,
) -> io::Result<()> {
    let size = installer.len() as u64;
    if size == 0 || size > MAX_INSTALLER_BYTES {
        return Err(io::Error::other(
            "the installer is empty or larger than 1 GiB",
        ));
    }
    let sha256: [u8; 32] = Sha256::digest(installer).into();
    let manifest =
        encode_manifest(&manifest_for(version, size, &sha256)).map_err(io::Error::other)?;
    let signature = sign_manifest(key_pair, &manifest);
    write_package(out, &manifest, &signature, installer)
}

// ---------------------------------------------------------------------------------------------
// Hex.
// ---------------------------------------------------------------------------------------------

/// Lowercase hex.
pub fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// Exactly 64 lowercase hex characters to 32 bytes.
pub fn decode_hex_32(text: &str) -> Result<[u8; 32], String> {
    decode_hex::<32>(text)
}

/// Exactly `2 * N` lowercase hex characters to `N` bytes.
fn decode_hex<const N: usize>(text: &str) -> Result<[u8; N], String> {
    let characters = text.as_bytes();
    if characters.len() != 2 * N {
        return Err(format!(
            "{} hex characters expected, {} found",
            2 * N,
            characters.len()
        ));
    }
    let mut bytes = [0u8; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = hex_value(characters[2 * index])? * 16 + hex_value(characters[2 * index + 1])?;
    }
    Ok(bytes)
}

fn hex_value(character: u8) -> Result<u8, String> {
    match character {
        b'0'..=b'9' => Ok(character - b'0'),
        b'a'..=b'f' => Ok(character - b'a' + 10),
        _ => Err("only lowercase hex is accepted".to_string()),
    }
}

// ---------------------------------------------------------------------------------------------
// The test key.
// ---------------------------------------------------------------------------------------------

/// The test key (M7 T7.7). Its seed is written here, so it signs nothing anyone may trust. Only
/// test builds have it (feature `test-key`, test-only in `tests/architecture`); a development
/// engine (`dev-fakes`) trusts it instead of the release key, and ci/package.sh checks that the
/// release binaries hold neither its seed nor its public key.
#[cfg(any(test, feature = "test-key"))]
pub mod test_key {
    use std::io;
    use std::path::Path;

    use aws_lc_rs::signature::Ed25519KeyPair;

    use super::{PublicKey, Version};

    /// 32 bytes, readable on purpose.
    pub const SEED: &[u8; 32] = b"delego test key, never a release";

    /// The public half of [`SEED`]'s key (a unit test derives it again).
    pub const PUBLIC_KEY_HEX: &str =
        "1de9a762c40384f6bb15034ad674603a632f5216a792630b68016b990b34c14c";

    pub fn key_pair() -> Ed25519KeyPair {
        match Ed25519KeyPair::from_seed_unchecked(SEED) {
            Ok(key_pair) => key_pair,
            Err(error) => panic!("a 32-byte seed is always a key: {error}"),
        }
    }

    pub fn public_key() -> PublicKey {
        PublicKey::of(&key_pair())
    }

    /// A second key, never trusted by any build: for "signed with another key".
    pub const OTHER_SEED: &[u8; 32] = b"another key, also never released";

    pub fn other_key_pair() -> Ed25519KeyPair {
        match Ed25519KeyPair::from_seed_unchecked(OTHER_SEED) {
            Ok(key_pair) => key_pair,
            Err(error) => panic!("a 32-byte seed is always a key: {error}"),
        }
    }

    /// The package of Delego `version` holding `installer`, signed with the test key, at `out`.
    pub fn build(out: &Path, version: &Version, installer: &Path) -> io::Result<()> {
        super::build_package(out, version, installer, &key_pair())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn running() -> Version {
        Version::parse("0.7.0").expect("version")
    }

    fn newer() -> Version {
        Version::parse("0.8.0").expect("version")
    }

    /// A fresh folder with a fake installer of 200 000 bytes (more than one read buffer).
    fn fresh(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir()
            .join("delego-package-unit")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let installer = dir.join("Delego_0.8.0_x64-setup.exe");
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&installer, bytes).expect("installer");
        (dir, installer)
    }

    fn read(path: &Path) -> Vec<u8> {
        std::fs::read(path).expect("read")
    }

    fn check(package: &Path) -> Result<Accepted, Refusal> {
        check_package(package, &test_key::public_key(), &running())
    }

    /// Flips one bit of the byte at `offset` from the end (`from_end`) or the start.
    fn flip(package: &Path, offset: usize, from_end: bool) {
        let mut bytes = std::fs::read(package).expect("read");
        let index = if from_end {
            bytes.len() - 1 - offset
        } else {
            offset
        };
        bytes[index] ^= 0x01;
        std::fs::write(package, bytes).expect("write");
    }

    /// A package with this manifest, signed with the test key.
    fn signed(dir: &Path, name: &str, manifest: &Manifest, installer: &Path) -> PathBuf {
        let bytes = encode_manifest(manifest).expect("manifest");
        let signature = sign_manifest(&test_key::key_pair(), &bytes);
        let out = dir.join(name);
        write_package(&out, &bytes, &signature, &read(installer)).expect("package");
        out
    }

    fn good_manifest(installer: &Path, version: &Version) -> Manifest {
        let (bytes, sha256) = installer_digest(installer).expect("digest");
        manifest_for(version, bytes, &sha256)
    }

    #[test]
    fn a_good_package_is_accepted() {
        let (dir, installer) = fresh("good");
        let package = dir.join("good.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let (bytes, sha256) = installer_digest(&installer).expect("digest");
        let accepted = check(&package).expect("accepted");
        assert_eq!(accepted.version(), newer());
        assert_eq!(accepted.installer_bytes(), bytes);
        assert_eq!(accepted.installer_sha256(), &sha256);
        let length = std::fs::metadata(&package).expect("metadata").len();
        assert_eq!(accepted.installer_offset() + bytes, length);
    }

    #[test]
    fn a_package_signed_with_another_key_is_refused() {
        let (dir, installer) = fresh("other-key");
        let package = dir.join("other.delego-package");
        let other = test_key::other_key_pair();
        build_package(&package, &newer(), &installer, &other).expect("package");
        assert_eq!(check(&package), Err(Refusal::BadSignature));
        // And the other way: a build trusting the other key refuses the test key's package.
        let test_signed = dir.join("test.delego-package");
        test_key::build(&test_signed, &newer(), &installer).expect("package");
        let refused = check_package(&test_signed, &PublicKey::of(&other), &running());
        assert_eq!(refused, Err(Refusal::BadSignature));
    }

    #[test]
    fn one_changed_byte_in_the_manifest_is_refused() {
        let (dir, installer) = fresh("manifest-byte");
        let manifest = encode_manifest(&good_manifest(&installer, &newer())).expect("manifest");
        // Every byte of the manifest, one at a time.
        for index in 0..manifest.len() {
            let package = dir.join(format!("changed-{index}.delego-package"));
            test_key::build(&package, &newer(), &installer).expect("package");
            flip(&package, PREFIX_BYTES as usize + index, false);
            assert_eq!(check(&package), Err(Refusal::BadSignature), "byte {index}");
        }
    }

    #[test]
    fn one_changed_byte_in_the_signature_or_the_length_is_refused() {
        let (dir, installer) = fresh("signature-byte");
        let manifest = encode_manifest(&good_manifest(&installer, &newer())).expect("manifest");
        let signature_start = PREFIX_BYTES as usize + manifest.len();
        for index in [signature_start, signature_start + 31, signature_start + 63] {
            let package = dir.join(format!("signature-{index}.delego-package"));
            test_key::build(&package, &newer(), &installer).expect("package");
            flip(&package, index, false);
            assert_eq!(check(&package), Err(Refusal::BadSignature), "byte {index}");
        }
        // The manifest's length, one off: the manifest is read a byte short or long, the signature shifted.
        let package = dir.join("length.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        flip(&package, 8, false);
        assert_eq!(check(&package), Err(Refusal::BadSignature));
    }

    #[test]
    fn one_changed_byte_in_the_installer_is_refused() {
        let (dir, installer) = fresh("installer-byte");
        let (bytes, _) = installer_digest(&installer).expect("digest");
        for offset in [0, 1, 70_000, bytes as usize - 1] {
            let package = dir.join(format!("installer-{offset}.delego-package"));
            test_key::build(&package, &newer(), &installer).expect("package");
            flip(&package, offset, true);
            assert_eq!(
                check(&package),
                Err(Refusal::InstallerChanged),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn an_installer_shorter_or_longer_than_its_manifest_is_refused() {
        let (dir, installer) = fresh("installer-size");
        let package = dir.join("short.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let mut bytes = std::fs::read(&package).expect("read");
        bytes.pop();
        std::fs::write(&package, &bytes).expect("write");
        assert_eq!(check(&package), Err(Refusal::InstallerChanged));

        let package = dir.join("long.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let mut bytes = std::fs::read(&package).expect("read");
        bytes.push(0);
        std::fs::write(&package, &bytes).expect("write");
        assert_eq!(check(&package), Err(Refusal::InstallerChanged));
    }

    #[test]
    fn the_same_or_an_older_version_is_refused() {
        let (dir, installer) = fresh("versions");
        for text in ["0.7.0", "0.6.9", "0.6.99", "0.0.1"] {
            let version = Version::parse(text).expect("version");
            let package = dir.join(format!("{text}.delego-package"));
            test_key::build(&package, &version, &installer).expect("package");
            assert_eq!(
                check(&package),
                Err(Refusal::NotNewer {
                    running: running(),
                    package: version
                }),
                "{text}"
            );
        }
        for text in ["0.7.1", "0.10.0", "1.0.0"] {
            let version = Version::parse(text).expect("version");
            let package = dir.join(format!("{text}.delego-package"));
            test_key::build(&package, &version, &installer).expect("package");
            assert_eq!(check(&package).map(|a| a.version()), Ok(version), "{text}");
        }
    }

    #[test]
    fn a_manifest_for_another_product_is_refused() {
        let (dir, installer) = fresh("product");
        for product in ["Other", "delego", "Delego ", ""] {
            let mut manifest = good_manifest(&installer, &newer());
            manifest.product = product.to_string();
            let package = signed(
                &dir,
                &format!("{}.delego-package", product.len()),
                &manifest,
                &installer,
            );
            assert_eq!(
                check(&package),
                Err(Refusal::OtherProduct(product.to_string())),
                "{product:?}"
            );
        }
    }

    #[test]
    fn a_signature_over_a_different_manifest_is_refused() {
        let (dir, installer) = fresh("swapped");
        // A real signature, by the trusted key, over the manifest of 0.8.0 …
        let signed_manifest =
            encode_manifest(&good_manifest(&installer, &newer())).expect("manifest");
        let signature = sign_manifest(&test_key::key_pair(), &signed_manifest);
        // … put on the manifest of 9.0.0, or on the same manifest with the context left out.
        let other_version = Version::parse("9.0.0").expect("version");
        let other = encode_manifest(&good_manifest(&installer, &other_version)).expect("manifest");
        let package = dir.join("swapped.delego-package");
        write_package(&package, &other, &signature, &read(&installer)).expect("package");
        assert_eq!(check(&package), Err(Refusal::BadSignature));

        let bare = test_key::key_pair().sign(&signed_manifest);
        let mut bare_bytes = [0u8; SIGNATURE_BYTES];
        bare_bytes.copy_from_slice(bare.as_ref());
        let package = dir.join("no-context.delego-package");
        write_package(&package, &signed_manifest, &bare_bytes, &read(&installer)).expect("package");
        assert_eq!(check(&package), Err(Refusal::BadSignature));
    }

    #[test]
    fn a_file_that_is_not_a_package_is_refused() {
        let (dir, installer) = fresh("not-a-package");
        // The installer itself, an empty file, a file that ends inside the signature.
        assert_eq!(check(&installer), Err(Refusal::NotAPackage));
        let empty = dir.join("empty.delego-package");
        std::fs::write(&empty, b"").expect("write");
        assert_eq!(check(&empty), Err(Refusal::NotAPackage));
        let package = dir.join("cut.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let bytes = std::fs::read(&package).expect("read");
        let manifest = encode_manifest(&good_manifest(&installer, &newer())).expect("manifest");
        let cut = dir.join("cut-short.delego-package");
        std::fs::write(&cut, &bytes[..PREFIX_BYTES as usize + manifest.len() + 10]).expect("write");
        assert_eq!(check(&cut), Err(Refusal::NotAPackage));
        // A length of zero or over the limit, refused before anything is read: the file is long
        // enough to hold such a manifest and a signature, so without the limit the check would
        // read them and refuse the signature instead (independent review, finding 3).
        let room = MAX_MANIFEST_BYTES as usize + 1 + SIGNATURE_BYTES + 100;
        for length in [0u32, MAX_MANIFEST_BYTES + 1, u32::MAX] {
            let mut bytes = MAGIC.to_vec();
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&vec![b'{'; room]);
            let odd = dir.join(format!("length-{length}.delego-package"));
            std::fs::write(&odd, bytes).expect("write");
            assert_eq!(check(&odd), Err(Refusal::NotAPackage), "length {length}");
        }
        let missing = dir.join("missing.delego-package");
        assert_eq!(check(&missing).map_err(|r| r.code()), Err("unreadable"));
    }

    #[test]
    fn a_signed_manifest_naming_an_empty_installer_is_refused() {
        // Size 0 and the SHA-256 of nothing, with nothing after the signature: everything else
        // about it matches (independent review, finding 3).
        let (dir, _) = fresh("empty-installer");
        let empty: [u8; 32] = Sha256::digest(b"").into();
        let manifest = encode_manifest(&manifest_for(&newer(), 0, &empty)).expect("manifest");
        let signature = sign_manifest(&test_key::key_pair(), &manifest);
        let package = dir.join("empty.delego-package");
        write_package(&package, &manifest, &signature, b"").expect("package");
        assert_eq!(
            check(&package),
            Err(Refusal::Malformed("an installer of 0 bytes".to_string()))
        );
    }

    #[test]
    fn a_package_is_built_from_one_read_of_its_installer() {
        // The bytes hashed into the manifest are the bytes written after it: both come from one
        // read (independent review, finding 2). A package of these bytes checks.
        let (dir, _) = fresh("one-read");
        let bytes: Vec<u8> = (0..70_000u32).map(|n| (n % 241) as u8).collect();
        let package = dir.join("bytes.delego-package");
        build_package_from(&package, &newer(), &bytes, &test_key::key_pair()).expect("package");
        let accepted = check(&package).expect("accepted");
        let sha256: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(accepted.installer_sha256(), &sha256);
        assert_eq!(accepted.installer_bytes(), 70_000);
        // An empty or missing installer makes no package.
        let none = dir.join("none.delego-package");
        assert!(build_package_from(&none, &newer(), b"", &test_key::key_pair()).is_err());
        assert!(!none.exists());
        assert!(test_key::build(&none, &newer(), &dir.join("missing.exe")).is_err());
        assert!(!none.exists());
    }

    #[test]
    fn a_signed_manifest_this_build_cannot_read_is_refused() {
        let (dir, installer) = fresh("malformed");
        let good = good_manifest(&installer, &newer());
        let mut format_two = good.clone();
        format_two.format = 2;
        let mut bad_version = good.clone();
        bad_version.version = "0.8".to_string();
        let mut upper_hex = good.clone();
        upper_hex.installer_sha256 = upper_hex.installer_sha256.to_uppercase();
        let mut huge = good.clone();
        huge.installer_bytes = MAX_INSTALLER_BYTES + 1;
        for (name, manifest) in [
            ("format", format_two),
            ("version", bad_version),
            ("hex", upper_hex),
            ("huge", huge),
        ] {
            let package = signed(
                &dir,
                &format!("{name}.delego-package"),
                &manifest,
                &installer,
            );
            assert_eq!(
                check(&package).map_err(|r| r.code()),
                Err("malformed"),
                "{name}"
            );
        }
        // Signed bytes that are not a manifest at all: an unknown field, a repeated one, text.
        let text = serde_json::to_string(&good).expect("json");
        let unknown = text.replacen('{', "{\"extra\":1,", 1);
        let repeated = text.replacen('{', "{\"product\":\"Delego\",", 1);
        for (name, bytes) in [
            ("unknown", unknown.into_bytes()),
            ("repeated", repeated.into_bytes()),
            ("text", b"not json".to_vec()),
        ] {
            let signature = sign_manifest(&test_key::key_pair(), &bytes);
            let package = dir.join(format!("{name}.delego-package"));
            write_package(&package, &bytes, &signature, &read(&installer)).expect("package");
            assert_eq!(
                check(&package).map_err(|r| r.code()),
                Err("malformed"),
                "{name}"
            );
        }
    }

    #[test]
    fn versions_are_strict_and_ordered_by_number() {
        for good in [
            "0.0.0",
            "0.7.0",
            "1.2.3",
            "10.20.30",
            "18446744073709551615.0.0",
        ] {
            assert_eq!(Version::parse(good).expect(good).to_string(), good);
        }
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3-beta",
            "+1.2.3",
            " 1.2.3",
            "1.2.3 ",
            "1..3",
            "a.b.c",
            "1.2.x",
            "18446744073709551616.0.0",
            "１.2.3",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad:?}");
        }
        let v = |text: &str| Version::parse(text).expect(text);
        assert!(v("0.10.0") > v("0.9.0"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.7.1") > v("0.7.0"));
        assert_eq!(v("0.7.0"), v("0.7.0"));
    }

    #[test]
    fn the_test_key_is_its_seeds_key_and_not_the_release_key() {
        assert_eq!(test_key::public_key().to_hex(), test_key::PUBLIC_KEY_HEX);
        assert_ne!(test_key::public_key(), PublicKey::release());
        assert_ne!(test_key::PUBLIC_KEY_HEX, RELEASE_PUBLIC_KEY_HEX);
    }

    /// A manifest's bytes and their signature by the test key, made with ring 0.17.14 before
    /// aws-lc-rs took its place (M10 T10.1). Ed25519 signs without chance, so the same key and
    /// bytes give the same signature in every library.
    const SIGNED_BEFORE: &[u8] = br#"{"format":1,"product":"Delego","version":"0.7.1"}"#;
    const SIGNATURE_BEFORE_HEX: &str = "b65b40c4f890086eca7f86e7ff020dfe3d5a2c930fc0fb0e6a964680c6a395dc05e99e5341a0b10dd64fc97ac70eff2b8ebc3954319f7799bac4cde0c37b890f";

    fn signature_before() -> [u8; SIGNATURE_BYTES] {
        decode_hex::<SIGNATURE_BYTES>(SIGNATURE_BEFORE_HEX).expect("hex")
    }

    /// Packages signed before the library changed must still install.
    #[test]
    fn t101_a_signature_made_before_the_library_changed_is_accepted_and_made_again() {
        let signature = signature_before();
        verify_signature(&test_key::public_key(), SIGNED_BEFORE, &signature).expect("accepted");
        assert_eq!(
            sign_manifest(&test_key::key_pair(), SIGNED_BEFORE),
            signature
        );
        assert_eq!(
            verify_signature(&PublicKey::release(), SIGNED_BEFORE, &signature),
            Err(Refusal::BadSignature)
        );
    }

    /// Delego 0.7.1's own package (M7 T7.14): its manifest and its signature by the release key,
    /// made while ring was the library. Installed copies' updates rest on this key.
    #[test]
    fn t101_the_release_keys_signature_of_0_7_1_is_accepted() {
        const MANIFEST: &[u8] =
            br#"{"format":1,"product":"Delego","version":"0.7.1","installer_bytes":14235929,"installer_sha256":"21eed0af7f584d6a83c8ed679d777578ad72d0eb96e171e19c65e8cd1060be65"}"#;
        const SIGNATURE: &str = "fb2107c771962d0471f0660090f6f7df97a07236e87e9494b07cc12ec3ac461f7311be3030b55d37a1af0df179b00fba75e191cf7d5a46e933a47be07a547c08";
        let signature = decode_hex::<SIGNATURE_BYTES>(SIGNATURE).expect("hex");
        verify_signature(&PublicKey::release(), MANIFEST, &signature).expect("accepted");
        let mut changed = MANIFEST.to_vec();
        changed[20] ^= 0x01;
        assert_eq!(
            verify_signature(&PublicKey::release(), &changed, &signature),
            Err(Refusal::BadSignature)
        );
        assert_eq!(
            verify_signature(&test_key::public_key(), MANIFEST, &signature),
            Err(Refusal::BadSignature)
        );
    }

    /// RFC 8032, 7.1, tests 1 and 2: seed, public key, message, signature.
    #[test]
    fn t101_the_library_signs_and_verifies_as_rfc_8032_says() {
        for (seed, public, message, signature) in [
            (
                "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                &b""[..],
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            ),
            (
                "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                &b"\x72"[..],
                "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            ),
        ] {
            let seed = decode_hex::<32>(seed).expect("seed");
            let key_pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("key");
            assert_eq!(PublicKey::of(&key_pair).to_hex(), public);
            let signed = key_pair.sign(message);
            assert_eq!(to_hex(signed.as_ref()), signature);
            UnparsedPublicKey::new(&ED25519, PublicKey::of(&key_pair).0)
                .verify(message, signed.as_ref())
                .expect("verifies");
        }
    }

    /// Adding the group's order to a signature's second half gives other bytes that satisfy the
    /// same equation. RFC 8032 (5.1.7) refuses them: one package has one signature.
    #[test]
    fn t101_a_signature_moved_by_the_groups_order_is_refused() {
        const ORDER: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
            0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
        ];
        let mut moved = signature_before();
        let mut carry = 0u16;
        for (byte, order) in moved[32..].iter_mut().zip(ORDER) {
            let sum = u16::from(*byte) + u16::from(order) + carry;
            *byte = sum.to_le_bytes()[0];
            carry = sum >> 8;
        }
        assert_eq!(carry, 0, "still 32 bytes");
        assert_eq!(
            verify_signature(&test_key::public_key(), SIGNED_BEFORE, &moved),
            Err(Refusal::BadSignature)
        );
    }

    #[test]
    fn the_release_key_is_a_key() {
        let key = PublicKey::release();
        assert_eq!(key.to_hex(), RELEASE_PUBLIC_KEY_HEX);
        assert_ne!(key.0, [0u8; 32], "the release key is still the placeholder");
    }

    #[test]
    fn hex_is_strict() {
        assert_eq!(to_hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
        assert_eq!(decode_hex::<2>("0fa0"), Ok([0x0f, 0xa0]));
        for bad in ["0FA0", "0fa", "0fa0f", "0fg0", " fa0", "0fa０"] {
            assert!(decode_hex::<2>(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_package_is_never_written_over_an_existing_file() {
        let (dir, installer) = fresh("no-overwrite");
        let package = dir.join("p.delego-package");
        std::fs::write(&package, b"keep").expect("write");
        assert!(test_key::build(&package, &newer(), &installer).is_err());
        assert_eq!(std::fs::read(&package).expect("read"), b"keep");
    }

    // M7 T7.8: the installer taken out of the checked copy.

    #[test]
    fn the_installer_is_taken_out_exactly_as_the_signed_manifest_names_it() {
        let (dir, installer) = fresh("extract");
        let package = dir.join("p.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let accepted = check(&package).expect("accepted");
        let out = dir.join("setup.exe");
        extract_installer(&package, &accepted, &out).expect("taken out");
        assert_eq!(read(&out), read(&installer));
    }

    #[test]
    fn an_installer_changed_after_the_check_is_not_taken_out() {
        let (dir, installer) = fresh("extract-changed");
        let package = dir.join("p.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let accepted = check(&package).expect("accepted");
        // A byte of the installer changes between the check and the copy.
        flip(&package, 1000, true);
        let out = dir.join("setup.exe");
        let refused = extract_installer(&package, &accepted, &out).expect_err("refused");
        assert!(refused.contains("changed after the check"), "{refused}");
        assert!(!out.exists(), "nothing is left behind");
    }

    #[test]
    fn an_installer_cut_short_after_the_check_is_not_taken_out() {
        let (dir, installer) = fresh("extract-short");
        let package = dir.join("p.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let accepted = check(&package).expect("accepted");
        let mut bytes = read(&package);
        bytes.truncate(bytes.len() - 10);
        std::fs::write(&package, bytes).expect("write");
        let out = dir.join("setup.exe");
        let refused = extract_installer(&package, &accepted, &out).expect_err("refused");
        assert!(refused.contains("changed after the check"), "{refused}");
        assert!(!out.exists(), "nothing is left behind");
    }

    #[test]
    fn an_installer_is_never_taken_out_over_an_existing_file() {
        let (dir, installer) = fresh("extract-no-overwrite");
        let package = dir.join("p.delego-package");
        test_key::build(&package, &newer(), &installer).expect("package");
        let accepted = check(&package).expect("accepted");
        let out = dir.join("setup.exe");
        std::fs::write(&out, b"keep").expect("write");
        assert!(extract_installer(&package, &accepted, &out).is_err());
        assert_eq!(read(&out), b"keep");
    }
}
