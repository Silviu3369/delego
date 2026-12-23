#!/usr/bin/env bash
# Says how a build's cryptography library was made, and refuses any other way (M10 T10.1).
#
# aws-lc-sys assembles its x86-64 code with NASM where NASM is installed, and uses the objects its
# own package brings where it is not (Silviu, 23 Dec 2026: nothing is installed for it). Both come
# from the crate whose checksum Cargo.lock names; an AWS-LC found on the computer never is linked
# (.cargo/config.toml). ci/crypto-build.mjs judges the build by what cargo says it linked and by
# the build's own record; ci/test-crypto-build.sh tests it.
#
# What a build's record does not show is refused before it starts: settings that change what the
# compiler, rustc, NASM or the linker makes of the same source. A developer's console sets some of
# them, so run it from an ordinary one. Who controls the build computer can still replace its
# compiler (docs/security.md).
#
# Usage: bash ci/crypto-build.sh [cargo command and arguments]
#        (default: test --workspace --no-run; what is already built is not built again)
set -euo pipefail
cd "$(dirname "$0")/.."

for name in $(compgen -e); do
  case "${name^^}" in
    CL | _CL_ | LINK | _LINK_ | INCLUDE | LIB | NASMENV | RUSTFLAGS | CARGO_ENCODED_RUSTFLAGS | CARGO_BUILD_RUSTFLAGS | CARGO_TARGET_*_RUSTFLAGS)
      echo "crypto-build: $name is set, which changes what is built; unset it" >&2
      exit 1
      ;;
  esac
done
# Cargo also reads the files of its home and of every folder above the repository, by their Windows
# paths. The repository's own sets env, and the build's record shows what came of it.
configs=("${CARGO_HOME:-${USERPROFILE:-$HOME}/.cargo}"/config{,.toml})
folder="$(dirname "$(pwd -W)")"
while true; do
  configs+=("$folder"/.cargo/config{,.toml})
  above="$(dirname "$folder")"
  if [ "$above" = "$folder" ]; then break; fi
  folder="$above"
done
refuse_config() { # a file, the pattern of what it may not set
  if [ -f "$1" ] && grep -qE "$2" "$1"; then
    echo "crypto-build: $1 sets rustflags, env or include, which change what is built" >&2
    exit 1
  fi
}
refuse_config .cargo/config.toml 'rustflags'
for config in "${configs[@]}"; do
  # The same file again sets the same: a working copy kept inside the repository.
  if cmp -s "$config" .cargo/config.toml; then continue; fi
  refuse_config "$config" 'rustflags|^[[:space:]]*\[?[[:space:]]*"?(env|include)"?[[:space:]]*[].=]'
done

if [ "$#" -eq 0 ]; then set -- test --workspace --no-run; fi
cargo "$@" --locked --message-format=json | node ci/crypto-build.mjs Cargo.lock
