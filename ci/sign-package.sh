#!/usr/bin/env bash
# Signs the update package of this version (M7 T7.7, ADR-030) with Delego's release key, which is
# kept in Windows Credential Manager as delego/signing/release: the installer `bash ci/package.sh`
# built and its manifest, in one file beside it (Delego_<version>.delego-package).
# The key is never printed, logged or copied: delego-signer reads it from Credential Manager
# itself and prints only the package's version, size, SHA-256 and the public key.
# The signer signs only the installer ci/package.sh recorded after all its checks passed
# (<installer>.checked). Then the release engine checks the package as an installed Delego of the
# same version would: its signature must verify with the key compiled into that engine, and it is
# refused only as not newer. A package it refuses otherwise is deleted.
# Usage: bash ci/sign-package.sh   (after bash ci/package.sh)
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
  echo "sign-package: $*" >&2
  exit 1
}

version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
installer="target/release/bundle/nsis/Delego_${version}_x64-setup.exe"
package="target/release/bundle/nsis/Delego_${version}.delego-package"
[ -f "$installer" ] || fail "no installer at $installer; run bash ci/package.sh first"
[ -f "$installer.checked" ] || fail "ci/package.sh did not pass this installer (no $installer.checked)"
[ -f target/release/delego-engine.exe ] || fail "no release engine; run bash ci/package.sh first"

echo "== the signer"
cargo build --release --locked -p delego-signer

echo "== the package"
target/release/delego-signer.exe sign "$installer" --out "$package"

echo "== checked by the release engine"
check_dir="target/sign-package-check"
rm -rf "$check_dir"
mkdir -p "$check_dir"
answer="$(target/release/delego-engine.exe --role ctl --data-dir "$check_dir" package check "$package" || true)"
echo "$answer"
case "$answer" in
  *'"refusal":"not_newer"'*) ;;
  *)
    rm -f "$package"
    fail "the release engine did not verify the package's signature; the package was deleted: $answer"
    ;;
esac
echo "sign-package: done ($package)"
