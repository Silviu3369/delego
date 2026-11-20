#!/usr/bin/env bash
# Tests with real sockets, N times in a row (default 20; M2 lesson 5), stopping at the first
# failure: loopback fake servers, the egress client, TLS, and the run engine over HTTP.
#   - crates/delego-models/tests/{egress,gateway,tls}.rs
#   - tests/contract: the provider contract suite (Q13), every family
#   - tests/conformance: the qualification scenarios against fake servers (T2.9)
#   - apps/engine/tests/providers.rs: providers through ctl with real processes (T2.8)
#   - crates/delego-artifacts/tests/store.rs: the content store killed at every step (T2.12)
#   - apps/engine/tests/w1.rs: W1 through ctl on the fake server of every family (T2.16)
#   - crates/delego-runtime/tests/engine.rs: the recorded round trip over HTTP
#   - crates/delego-tools/tests/repository.rs: the repository connector against its fake (T4.3)
#   - crates/delego-mcp/tests/client.rs: the MCP client against its fake server, both eras (T5.11)
#   - crates/delego-tools/tests/mcp.rs: MCP tools through the dispatcher, against the fake (T5.11)
#   - apps/engine/tests/toolservers.rs: tool servers and an MCP tool's run through ctl (T5.11)
# Usage: bash ci/network-suite.sh [runs]
set -euo pipefail
cd "$(dirname "$0")/.."

runs="${1:-20}"
cargo build -q -p delego-models --tests
cargo build -q -p delego-runtime --tests
cargo build -q -p delego-tools --tests
cargo build -q -p delego-mcp --tests
cargo build -q -p delego-engine --features dev-approvals,dev-fakes --tests
for i in $(seq 1 "$runs"); do
  rm -rf target/tmp # test data of the previous run (see ci/check-all.sh)
  echo "== network suite run $i/$runs"
  cargo test -q -p delego-models --test egress --test gateway --test tls --test contract --test conformance
  cargo test -q -p delego-runtime --test engine -- a_fixture_round_trip_over_http
  cargo test -q -p delego-engine --features dev-approvals,dev-fakes --test providers
  cargo test -q -p delego-artifacts --test store
  cargo test -q -p delego-engine --features dev-approvals,dev-fakes --test w1
  cargo test -q -p delego-tools --test repository
  cargo test -q -p delego-mcp --test client
  cargo test -q -p delego-tools --test mcp
  cargo test -q -p delego-engine --features dev-approvals,dev-fakes --test toolservers
done
echo "network suite: $runs consecutive runs passed"
