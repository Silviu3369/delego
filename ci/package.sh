#!/usr/bin/env bash
# Builds Delego's installer (M7 T7.6) and lists what it installs and where.
#   1. The engine: a release build with no test-support feature, copied where Tauri looks for an
#      external binary (apps/desktop/src-tauri/binaries/delego-engine-<target>.exe). The package
#      installs it as delego-engine.exe beside the desktop, where the shell starts it. The run
#      bundles' verifier (M7 T7.10, Silviu, 9 Dec 2026) the same way, as delego-verify.exe, and
#      beside the installer, for anyone who checks a proof without installing Delego. The reader
#      of PDF, Word and Excel files (M10 T10.7, ADR-037) the same way, as delego-reader.exe
#      beside the engine, which starts it and no other.
#   2. NSIS for Tauri's bundler, in target/.tauri (bundle.useLocalToolsDir): when it is not there,
#      the two files Tauri would download are downloaded here instead, each checked against the
#      SHA-256 recorded in docs/dependencies.md before it is used. Tauri checks its own SHA-1s too.
#   3. `tauri build` with tauri.package.conf.json: the desktop (release) and the NSIS installer.
#   4. Checks: no executable holds test-support code or the package test key, the engine holds
#      the release key (M7 T7.7); the installer's script installs exactly the desktop, the engine,
#      the reader and the verifier, into %LOCALAPPDATA%\Programs\Delego by default.
#   5. Only when every check passed: the installer's SHA-256 in <installer>.checked, the record
#      without which delego-signer signs nothing (M7 T7.7, independent review finding 1). The
#      record of an earlier build is removed before anything is built.
# Usage: bash ci/package.sh   (needs the network only the first time, for NSIS)
set -euo pipefail
cd "$(dirname "$0")/.."

target_triple="x86_64-pc-windows-msvc"
tools="target/.tauri"

# The NSIS that Tauri's bundler (@tauri-apps/cli 2.13.1) uses, and the SHA-256 of each download
# (docs/dependencies.md, "Build tools of the installer"). A new CLI may want other files: then
# its bundler downloads them itself, and this script stops below, since the files differ.
nsis_url="https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip"
nsis_sha256="ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8"
nsis_folder="$tools/NSIS-3.13"
utils_url="https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.6.1/nsis_tauri_utils.zip"
utils_zip_sha256="83aede92017ac290a7f2bd606b01950cab2c0e88093d5f2dc9d2ae83bd94db96"
utils_sha256="fc918620b9b0cf5166bf2d341e961c60a10b27161f668225e6bff41e5371a8b9"
utils_folder="$tools/NSIS-plugins/nsis_tauri_utils-0.6.1"
utils_path="$utils_folder/Plugins/x86-unicode/nsis_tauri_utils.dll"

# Strings only test-support code puts in an executable: failpoints, the fake tools and models,
# the development clock and sealer, the testkit (checked on a development build, M7 T7.6); the
# version a development build plays and its fake tools' version (M7 T7.8); the backups' and
# retention's test clocks (M7 T7.9).
test_markers=(DELEGO_FAILPOINTS dev-effects.log fake.write_idempotent dev-clock dev-sealer delego-testkit delego_testkit dev-version DELEGO_DEV_FAKE_TOOL_VERSION dev-backup-clock dev-retention-clock)

# The update package keys (M7 T7.7), read from crates/delego-package/src/lib.rs: a release build
# holds the release public key and nothing of the test key (its seeds and its public half).
package_source="crates/delego-package/src/lib.rs"
release_key="$(sed -n '/^pub const RELEASE_PUBLIC_KEY_HEX: &str =$/{n;s/^ *"\([0-9a-f]\{64\}\)";$/\1/p}' "$package_source")"
test_key="$(sed -n '/^    pub const PUBLIC_KEY_HEX: &str =$/{n;s/^ *"\([0-9a-f]\{64\}\)";$/\1/p}' "$package_source")"
test_seeds="$(sed -n 's/^    pub const [A-Z_]*SEED: &\[u8; 32\] = b"\(.*\)";$/\1/p' "$package_source")"

fail() {
  echo "package: $*" >&2
  exit 1
}

sha256_of() {
  sha256sum "$1" | cut -d' ' -f1
}

# Downloads $1 to $2 and checks its SHA-256 against $3; removes the file when it differs.
fetch() {
  local url="$1" out="$2" expected="$3"
  curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 -o "$out" "$url"
  local actual
  actual="$(sha256_of "$out")"
  if [ "$actual" != "$expected" ]; then
    rm -f "$out"
    fail "$url has SHA-256 $actual, not $expected"
  fi
}

rm -f target/release/bundle/nsis/*.checked target/release/bundle/nsis/delego-verify.exe

echo "== the engine (release, no test-support feature)"
cargo build --release --locked -p delego-engine
mkdir -p apps/desktop/src-tauri/binaries
cp target/release/delego-engine.exe "apps/desktop/src-tauri/binaries/delego-engine-$target_triple.exe"

echo "== the reader of PDF, Word and Excel files (release)"
cargo build --release --locked -p delego-reader --bin delego-reader
cp target/release/delego-reader.exe "apps/desktop/src-tauri/binaries/delego-reader-$target_triple.exe"

echo "== the run bundles' verifier (release)"
cargo build --release --locked -p delego-bundle --bin delego-verify
cp target/release/delego-verify.exe "apps/desktop/src-tauri/binaries/delego-verify-$target_triple.exe"

echo "== NSIS for the bundler ($tools)"
# Since 2.13.0 the bundler takes the makensis that NSIS_PATH or PATH names before its own, and
# checks nothing of it. Only the NSIS recorded above makes Delego's installer.
if [ -n "${NSIS_PATH:-}" ] || command -v makensis > /dev/null; then
  fail "another NSIS is on this computer's PATH or in NSIS_PATH, and the bundler would use it"
fi
if [ -f "$nsis_folder/makensis.exe" ] && [ -f "$utils_path" ]; then
  echo "already there; Tauri checks NSIS.exe and the plugin"
else
  rm -rf "$nsis_folder" "$tools/nsis-3.13" "$utils_folder" "$tools/downloads"
  mkdir -p "$tools/downloads" "$utils_folder"
  fetch "$nsis_url" "$tools/downloads/nsis-3.13.zip" "$nsis_sha256"
  unzip -q "$tools/downloads/nsis-3.13.zip" -d "$tools/downloads"
  mv "$tools/downloads/nsis-3.13" "$nsis_folder"
  fetch "$utils_url" "$tools/downloads/nsis_tauri_utils.zip" "$utils_zip_sha256"
  unzip -q "$tools/downloads/nsis_tauri_utils.zip" -d "$utils_folder"
  rm -rf "$tools/downloads"
fi
[ "$(sha256_of "$utils_path")" = "$utils_sha256" ] || fail "$utils_path is not the file recorded"

echo "== the desktop and its installer"
package_conf="$(cygpath -w "$PWD/apps/desktop/src-tauri/tauri.package.conf.json")"
npm --prefix apps/desktop run tauri build -- --config "$package_conf"

version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
installer="target/release/bundle/nsis/Delego_${version}_x64-setup.exe"
script="target/release/nsis/x64/installer.nsi"
[ -f "$installer" ] || fail "no installer at $installer"
[ -f "$script" ] || fail "no installer script at $script"

echo "== checks"
# M10 T10.1: the cryptography library comes from the source Cargo.lock names, and how its assembly
# was built is said here.
if ! bash ci/crypto-build.sh build --release -p delego-engine; then
  rm -f "$installer"
  fail "the cryptography library was not built as it must be; the installer was removed"
fi
[ "${#release_key}" = "64" ] && [ "${#test_key}" = "64" ] || fail "the package keys could not be read from $package_source"
[ "$(printf '%s\n' "$test_seeds" | grep -c '')" = "2" ] || fail "the test key's two seeds could not be read from $package_source"
while IFS= read -r seed; do
  test_markers+=("$seed")
done <<< "$test_seeds"
test_markers+=("$test_key")
if ! grep -q -a -F "$release_key" target/release/delego-engine.exe; then
  rm -f "$installer"
  fail "the engine does not hold the release key $release_key; the installer was removed"
fi
for exe in target/release/delego-desktop.exe target/release/delego-engine.exe target/release/delego-reader.exe target/release/delego-verify.exe; do
  for marker in "${test_markers[@]}"; do
    if grep -q -a -F "$marker" "$exe"; then
      rm -f "$installer"
      fail "$exe holds test-support code ($marker); the installer was removed"
    fi
  done
done
# What the installer's script copies: exactly the desktop, the engine, the reader and the verifier
# (and it writes its uninstaller). The WebView2 installers the template can embed go to $TEMP, and only in modes
# Delego does not use.
files="$(grep -E '^\s*File ' "$script" | grep -v -F '/oname=$TEMP' | sed -E 's/^\s+//')"
copied="$(printf '%s\n' "$files" | grep -c '' || true)"
[ "$copied" = "4" ] || fail "the installer copies $copied files, not 4: $files"
printf '%s\n' "$files" | grep -q -F 'File "${MAINBINARYSRCPATH}"' || fail "the desktop is not installed"
grep -q -E '^!define MAINBINARYSRCPATH ".*delego-desktop\.exe"' "$script" || fail "the main executable is not the desktop"
printf '%s\n' "$files" | grep -q -F '"/oname=delego-engine.exe"' || fail "the engine is not installed as delego-engine.exe"
printf '%s\n' "$files" | grep -q -F '"/oname=delego-reader.exe"' || fail "the reader is not installed as delego-reader.exe"
printf '%s\n' "$files" | grep -q -F '"/oname=delego-verify.exe"' || fail "the verifier is not installed as delego-verify.exe"
grep -q -F '!define INSTALLMODE "currentUser"' "$script" || fail "the installer is not for the current user"
grep -q -F '!define INSTALLWEBVIEW2MODE "downloadBootstrapper"' "$script" || fail "the installer embeds a WebView2 installer"
grep -q -F 'SetCompressor /SOLID "zlib"' "$script" || fail "the installer is not compressed with zlib (NSIS's LZMA module is under the CPL)"
grep -q -F 'StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"' "$script" \
  || fail "the default install folder is not %LOCALAPPDATA%\\Programs\\Delego"
grep -q -E '^!include ".*installer.hooks\.nsh"' "$script" || fail "Delego's hooks are not in the installer"

echo "== the package"
# Every check passed: the record that lets delego-signer sign this installer (ci/sign-package.sh).
sha256_of "$installer" > "$installer.checked"
# The verifier beside the installer (Silviu, 9 Dec 2026): checked above with the rest.
cp target/release/delego-verify.exe target/release/bundle/nsis/delego-verify.exe
bytes="$(wc -c < "$installer" | tr -d ' ')"
echo "installer: $installer"
echo "  $bytes bytes, SHA-256 $(sha256_of "$installer")"
echo "installs, for the current user and with no administrator:"
echo "  into %LOCALAPPDATA%\\Programs\\Delego (the person may choose another folder; never a data folder)"
echo "    delego-desktop.exe  SHA-256 $(sha256_of target/release/delego-desktop.exe)"
echo "    delego-engine.exe   SHA-256 $(sha256_of target/release/delego-engine.exe)"
echo "    delego-reader.exe   SHA-256 $(sha256_of target/release/delego-reader.exe)"
echo "    delego-verify.exe   SHA-256 $(sha256_of target/release/delego-verify.exe)"
echo "    uninstall.exe       written by the installer"
echo "  registry: HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Delego (Apps > Installed apps)"
echo "            HKCU\\Software\\delego\\Delego (the folder chosen, for the next install)"
echo "  shortcuts: Start menu and desktop (none with /NS)"
echo "  data: none; Delego's data folder stays %LOCALAPPDATA%\\Delego, which uninstalling never touches"
echo "beside it: target/release/bundle/nsis/delego-verify.exe, checks a task's proof without Delego"
echo "package: done"
