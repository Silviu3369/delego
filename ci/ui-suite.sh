#!/usr/bin/env bash
# The UI process suite, N times in a row (default 20; M3 T3.3), stopping at the first failure:
# gates Q12 and Q8 (approvals), answering an agent (T3.6b) and adding a document through the
# Windows file dialog (T3.7), W1 from the window only (T3.9), stray typing in the native
# confirmation (T4.1), an account added and removed (T4.2), W2 from a report's page (T4.6),
# a provider and a wider data rule confirmed natively (T5.16), W3 with its CSV copy (T5.6) and a
# standing permission made and revoked (T5.17), a tool server added, its tool reviewed and the
# server removed (T5.12), a fact kept, corrected and rejected in Library → Memory (T5.8), and a
# weekly routine made and enabled in Workflows that fires on the inbox's new file with Core's test
# clock (T5.10), a tool disabled and enabled again in the catalogue and a skill written in Agent
# Studio, tried, enabled and its agent given work (T5.13), a plan with its coordinator written in
# Workflows and run from the native confirmation (M6 T6.5), a plan changed into its next
# version in Workflows (M7 T7.2), Settings → Engine's diagnostics, the database checked and
# the file saved through the Windows save dialog (M7 T7.11), and the tray icon's count of an
# approval, the window closed to the tray and brought back by a second start (M7 T7.12; the
# windows notify quietly, so nothing reaches the notification centre), a table's relations imported
# in Library → Knowledge (M8 T8.5), and proposals confirmed in batches, corrected, merged and
# looked at again there (M8 T8.7), and a source added, synced and removed in Connections → Sources
# on the fake repository, its changed table imported again and a plan started over what the sync
# changed (M9 T9.9), with the real desktop window
# (tests/integration/main.rs), one
# window at a time. Builds what it needs first: the frontend (apps/desktop/dist), the development
# desktop and the development engine.
# Usage: bash ci/ui-suite.sh [runs]
set -euo pipefail
cd "$(dirname "$0")/.."

runs="${1:-20}"
features="dev-approvals,dev-fakes"
[ -d apps/desktop/node_modules ] || npm --prefix apps/desktop ci
npm --prefix apps/desktop run build
cargo build -q -p delego-desktop
cargo build -q -p delego-engine --features "$features" --tests
for i in $(seq 1 "$runs"); do
  rm -rf target/tmp # test data of the previous run (see ci/check-all.sh)
  echo "== UI suite run $i/$runs"
  cargo test -q -p delego-engine --features "$features" --test ui
done
echo "UI suite: $runs consecutive runs passed"
