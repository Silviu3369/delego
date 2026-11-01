#!/usr/bin/env bash
# Every check that must pass before a commit: the same ones CI runs. Stops at the first failure
# and says which one failed. Run it from anywhere: bash ci/check-all.sh
set -euo pipefail
cd "$(dirname "$0")/.."

step() {
  echo "== $*"
  if ! "$@"; then
    echo "check-all: FAILED at: $*" >&2
    exit 1
  fi
}

step cargo fmt --all -- --check
step cargo clippy --workspace --all-targets -- -D warnings
step cargo test --workspace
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
if [ -d apps/desktop/node_modules ]; then
  step npm --prefix apps/desktop run typecheck
else
  echo "== skipped desktop type check: run npm ci in apps/desktop first"
fi
echo "check-all: every check passed"
