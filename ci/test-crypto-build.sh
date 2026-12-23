#!/usr/bin/env bash
# Self-test of ci/crypto-build.mjs on made-up builds, and of the settings ci/crypto-build.sh
# refuses before it builds (M10 T10.1, both independent reviews): each way a build may go is said
# as it was, and any other is refused.
set -euo pipefail
cd "$(dirname "$0")/.."

work="target/test-crypto-build"
rm -rf "$work"
failures=0

# A crate of version 9.9.9 with two objects, its lock file, and a build that used them.
fresh() {
  rm -rf "$work"
  source="$work/registry/src/index/aws-lc-sys-9.9.9"
  cache="$work/registry/cache/index"
  build="$work/target/debug/build/aws-lc-sys-0123"
  mkdir -p "$source/builder/prebuilt-nasm" "$cache" "$build/out"
  printf 'object one' > "$source/builder/prebuilt-nasm/one.obj"
  printf 'object two' > "$source/builder/prebuilt-nasm/two.obj"
  printf '[package]' > "$source/Cargo.toml"
  (cd "$work/registry/src/index" && tar -czf - aws-lc-sys-9.9.9) > "$cache/aws-lc-sys-9.9.9.crate"
  lock "$(sha256sum "$cache/aws-lc-sys-9.9.9.crate" | cut -d' ' -f1)"
  cp "$source"/builder/prebuilt-nasm/*.obj "$build/out/"
  printf 'library' > "$build/out/aws_lc_9_9_9_crypto.lib"
  cat > "$build/output" <<'OUTPUT'
cargo:rerun-if-env-changed=AWS_LC_SYS_USE_SYSTEM
cargo:warning=Environment Variable found 'AWS_LC_SYS_USE_SYSTEM_x86_64_pc_windows_msvc': '0'
cargo:warning=Building with: CC
cargo:warning=NASM command not found or failed to execute.
PATH = Some(C:\tools)
CFLAGS = None
OUTPUT
  messages 'static=aws_lc_9_9_9_crypto' "$build/out"
}

lock() {
  printf '[[package]]\nname = "aws-lc-sys"\nversion = "9.9.9"\nsource = "registry+x"\nchecksum = "%s"\n' "$1" > "$work/Cargo.lock"
}

# What cargo says of the build: the library linked, and where it is looked for.
messages() {
  node -e '
    const [root, lib, path, out] = process.argv.slice(1);
    const at = (p) => require("path").resolve(p);
    const id = "registry+x#aws-lc-sys@9.9.9";
    const say = (m) => console.log(JSON.stringify(m));
    say({ reason: "compiler-artifact", package_id: "registry+x#other@1.0.0", manifest_path: "x" });
    say({ reason: "compiler-artifact", package_id: id, manifest_path: at(root + "/registry/src/index/aws-lc-sys-9.9.9/Cargo.toml") });
    say({ reason: "build-script-executed", package_id: id, linked_libs: [lib], linked_paths: ["native=C:\\sdk", "native=" + at(path)], out_dir: at(out) });
  ' "$work" "$1" "$2" "$build/out" > "$work/messages.json"
}

expect() { # accepted|refused, the words it must say, the case
  local code=0 said
  said="$(node ci/crypto-build.mjs "$work/Cargo.lock" < "$work/messages.json" 2>&1)" || code=$?
  if { [ "$1" = accepted ] && [ "$code" -ne 0 ]; } || { [ "$1" = refused ] && [ "$code" -ne 1 ]; } ||
    ! grep -qF "$2" <<< "$said"; then
    echo "test-crypto-build: FAILED: $3: exit $code, said: $said" >&2
    failures=$((failures + 1))
  fi
}

fresh
expect accepted "the package's own 2 NASM objects" "the package's objects"

fresh
sed -i '/NASM command not found/d' "$build/output"
printf 'assembled here' > "$build/out/one.obj"
expect accepted "NASM of this computer" "NASM assembled them"

fresh
printf 'changed' > "$build/out/one.obj"
expect refused "one.obj" "an object of the build changed, and no NASM made it"

fresh
printf 'changed' > "$source/builder/prebuilt-nasm/one.obj"
printf 'changed' > "$build/out/one.obj"
expect refused "one.obj" "an object changed where cargo unpacked the crate"

fresh
rm "$build/out/two.obj"
expect refused "two.obj" "an object missing"

fresh
lock 0000000000000000000000000000000000000000000000000000000000000000
expect refused "checksum" "a crate that is not the one Cargo.lock names"

fresh
rm "$cache/aws-lc-sys-9.9.9.crate"
expect refused "cargo fetch" "no crate to compare with"

fresh
mkdir -p "$work/system"
messages 'static=crypto' "$work/system"
expect refused "static=crypto" "a library of the computer linked, old objects left in the folder"

fresh
messages 'static=aws_lc_9_9_9_crypto' "$work/system"
expect refused "not in the build's own folder" "the right name from another folder"

fresh
sed -i 's/Building with: CC/Building with: System Library/' "$build/output"
expect refused "Building with: CC" "another builder"

fresh
sed -i "s/': '0'/': '1'/" "$build/output"
expect refused "AWS_LC_SYS_USE_SYSTEM" "a system library allowed"

fresh
sed -i '/Environment Variable found/d' "$build/output"
expect refused "AWS_LC_SYS_USE_SYSTEM" "a build that never got the setting (started outside the repository)"

fresh
printf "cargo:warning=Environment Variable found 'AWS_LC_SYS_NO_ASM': '1'\n" >> "$build/output"
expect refused "AWS_LC_SYS_NO_ASM" "another setting of the library"

fresh
sed -i '/build-script-executed/d' "$work/messages.json"
expect refused "no build of aws-lc-sys" "nothing built"

fresh
printf "cargo:warning=Environment Variable found 'CFLAGS': '-DOTHER'\n" >> "$build/output"
expect refused "CFLAGS" "a compiler flag the library read"

fresh
printf 'CC_x86_64-pc-windows-msvc = Some(other-compiler)\n' >> "$build/output"
expect refused "CC_x86_64-pc-windows-msvc" "a compiler setting read"

fresh
printf 'INCLUDE = Some(C:\\other)\n' >> "$build/output"
expect refused "INCLUDE" "headers looked for in another place"

fresh
rm "$build/out/aws_lc_9_9_9_crypto.lib"
expect refused "not in the build's own folder" "the library missing from the build's folder"

fresh
cat "$work/Cargo.lock" > "$work/twice"
sed 's/9.9.9/9.9.8/' "$work/twice" >> "$work/Cargo.lock"
expect refused "2 versions" "two versions in Cargo.lock"

fresh
rm "$source"/builder/prebuilt-nasm/*.obj
(cd "$work/registry/src/index" && tar -czf - aws-lc-sys-9.9.9) > "$cache/aws-lc-sys-9.9.9.crate"
lock "$(sha256sum "$cache/aws-lc-sys-9.9.9.crate" | cut -d' ' -f1)"
expect refused "holds no NASM objects" "a crate with no objects to compare with"

# The settings refused before anything is built. A cargo that only says so stands in for the real
# one, so nothing is built or downloaded if one gets through.
mkdir -p "$work/bin"
printf '#!/usr/bin/env bash\necho "cargo was started"\n' > "$work/bin/cargo"
chmod +x "$work/bin/cargo"
# By Git Bash's own path: the colon of "C:/..." would cut PATH in two and find the real cargo.
stand_in="$(cygpath -u "$(pwd -W)/$work/bin"):$PATH"
if [ "$(PATH="$stand_in" cargo)" != "cargo was started" ]; then
  echo "test-crypto-build: the stand-in for cargo is not the one found" >&2
  exit 1
fi
expect_setting() { # the setting, the words it must be refused with, the script (this repository's)
  local code=0 said
  said="$(env -u CARGO_HOME PATH="$stand_in" "$1" bash "${3:-ci/crypto-build.sh}" 2>&1)" || code=$?
  if [ "$code" -ne 1 ] || ! grep -qF "$2" <<< "$said"; then
    echo "test-crypto-build: FAILED: with $1: exit $code, said: $said" >&2
    failures=$((failures + 1))
  fi
}
for name in CL _CL_ LINK _LINK_ INCLUDE LIB NASMENV RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS; do
  expect_setting "$name=-DOTHER" "$name is set"
done
# Cargo's own files outside the repository: its home by either name, and a folder above.
mkdir -p "$work/home" "$work/user/.cargo" "$work/above/.cargo" "$work/above/repository/ci"
for line in '[build]\nrustflags = ["-L", "native=other"]' '[env]\nCL = "-DOTHER"' 'env.CL = "-DOTHER"' 'include = ["more.toml"]'; do
  printf "$line\n" > "$work/home/config.toml"
  expect_setting "CARGO_HOME=$(cygpath -w "$PWD/$work/home")" "config.toml sets"
done
cp "$work/home/config.toml" "$work/user/.cargo/config.toml"
expect_setting "USERPROFILE=$(cygpath -w "$PWD/$work/user")" "user/.cargo/config.toml sets"
cp "$work/home/config.toml" "$work/above/.cargo/config.toml"
cp ci/crypto-build.sh "$work/above/repository/ci/"
expect_setting "SETTING=none" "above/.cargo/config.toml sets" "$work/above/repository/ci/crypto-build.sh"
mkdir "$work/above/repository/.cargo"
rm "$work/above/.cargo/config.toml"
printf '[build]\nrustflags = "-DOTHER"\n' > "$work/above/repository/.cargo/config.toml"
expect_setting "SETTING=none" "crypto-build: .cargo/config.toml sets" "$work/above/repository/ci/crypto-build.sh"
# The same file in the folder above, as for a working copy inside the repository, is no refusal.
cp .cargo/config.toml "$work/above/repository/.cargo/config.toml"
cp ci/crypto-build.mjs Cargo.lock "$work/above/repository/"
mv "$work/above/repository/crypto-build.mjs" "$work/above/repository/ci/"
expect_setting "SETTING=none" "in cargo's messages" "$work/above/repository/ci/crypto-build.sh"

rm -rf "$work"
if [ "$failures" -ne 0 ]; then
  echo "test-crypto-build: $failures case(s) failed" >&2
  exit 1
fi
echo "test-crypto-build: 39 cases, each as it must be"
