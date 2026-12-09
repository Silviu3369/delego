#!/usr/bin/env bash
# The recovery suite, N times in a row (default 20; M1 T1.10), stopping at the first failure.
# Flaky recovery tests hide real bugs, so every run must pass.
#   - Q1, Q2 with real processes: tests/recovery (development build with failpoints), with the
#     fake tools and, since M4 T4.4, W2's repository connector against its fake (q01_w2_*, q03_w2_*);
#     since M5 T5.19 every q01_* case kills the worker with two runs in flight; since M5 T5.9
#     gate Q14 (q14_*): routines with Core's test clock, Core killed around a firing
#     since M6 T6.1 gate Q23 (q23_*): plans, Core killed around a step's start and while a
#     step's run is in its model call; since M6 T6.6 also with a fan-out in flight (around an
#     item's start, and while items are in their model calls)
#     since M7 T7.3 a backup made during it (q15_*): Core aborted before the backup's manifest
#     with a run in its model call and an approval pending
#     since M7 T7.5 a migration behind a backup (q16_*): Core aborted after the backup it makes
#     before migrating, before it migrates
#     since M7 T7.8 an update to a newer build (q16_*): Core stopped for an update with an
#     approval pending and an effect cut off, then started as the newer version
#   - Q3: crates/delego-tools/tests/dispatcher.rs; Q10, Q11: crates/delego-runtime/tests/engine.rs
# Usage: bash ci/recovery-suite.sh [runs]
set -euo pipefail
cd "$(dirname "$0")/.."

runs="${1:-20}"
features="dev-approvals,dev-fakes,failpoints"
cargo build -q -p delego-engine --features "$features" --tests
for i in $(seq 1 "$runs"); do
  rm -rf target/tmp # test data of the previous run (see ci/check-all.sh)
  echo "== recovery suite run $i/$runs"
  cargo test -q -p delego-engine --features "$features" --test recovery
  cargo test -q -p delego-tools --test dispatcher -- q03_
  cargo test -q -p delego-runtime --test engine -- q10_ q11_
done
echo "recovery suite: $runs consecutive runs passed"
