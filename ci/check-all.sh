#!/usr/bin/env bash
# Every check that must pass before a commit: the same ones CI runs. Stops at the first failure
# and says which one failed. Run it from anywhere: bash ci/check-all.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# Test data of earlier runs is not kept: every test makes its own folders under target/tmp (one
# per test and process) and leaves them, so they grew to thousands of folders and many gigabytes
# (14 Nov 2026). Each run starts with it empty; a failed run's data stays until the next run.
rm -rf target/tmp

step() {
  echo "== $*"
  if ! "$@"; then
    echo "check-all: FAILED at: $*" >&2
    exit 1
  fi
}

step cargo fmt --all -- --check
step cargo clippy --workspace --all-targets -- -D warnings
# The frontend before the tests: gate Q12 (tests/integration, with the development engine below)
# serves apps/desktop/dist on the development desktop's devUrl and reads the real window. The
# build type-checks too (tsc). The window opens for a few seconds.
# Installed again when the locked packages changed since the last install.
if [ ! -d apps/desktop/node_modules ]   || [ apps/desktop/package-lock.json -nt apps/desktop/node_modules/.package-lock.json ]; then
  step npm --prefix apps/desktop ci
fi
step npm --prefix apps/desktop run build
# M6 T6.10: the fast tests of the frontend's rendering rules (jsdom; no window).
step npm --prefix apps/desktop test
step cargo test --workspace
step bash ci/test-crypto-build.sh
step bash ci/crypto-build.sh
# The development build of the engine (dev-approvals, dev-fakes, failpoints): clippy, the
# end-to-end test through ctl and the recovery gates with real processes (tests/recovery).
# Cargo skips those tests without these features.
step cargo clippy -p delego-engine --all-targets --features dev-approvals,dev-fakes,failpoints -- -D warnings
step cargo test -p delego-engine --features dev-approvals,dev-fakes,failpoints
step cargo deny check
step cargo audit
step bash ci/test-check-gate-tests.sh
step bash ci/test-scan-fixtures-for-secrets.sh
step bash ci/scan-fixtures-for-secrets.sh fixtures
echo "check-all: every check passed"
