#!/usr/bin/env bash
# Self-test for ci/scan-fixtures-for-secrets.sh: clean data passes, planted fake credentials fail.
set -euo pipefail

scan="$(cd "$(dirname "$0")" && pwd)/scan-fixtures-for-secrets.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

expect() {
  local want="$1" what="$2" dir="$3" got
  if bash "$scan" "$dir" >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" = "$want" ]; then echo "ok   $what"; else echo "FAIL $what (expected $want, got $got)"; failures=$((failures + 1)); fi
}

case_dir() { mkdir -p "$work/$1"; echo "$work/$1"; }

d="$(case_dir clean)"
printf '{"choices":[{"message":{"content":"pong"}}],"note":"authorization header not recorded"}\n' > "$d/1-response.json"
printf 'data: {"delta":{"content":"one"}}\n\ndata: [DONE]\n' > "$d/1-response.sse"
expect pass "clean recordings" "$d"

d="$(case_dir google)"; printf 'key=AIza%s\n' "$(printf 'x%.0s' $(seq 35))" > "$d/f.txt"
expect fail "a Google-style API key" "$d"

d="$(case_dir sk)"; printf '{"k":"sk-%s"}\n' "$(printf 'a%.0s' $(seq 24))" > "$d/f.json"
expect fail "an sk- style key" "$d"

d="$(case_dir bearer)"; printf 'Authorization: Bearer %s\n' "$(printf 'b%.0s' $(seq 30))" > "$d/f.txt"
expect fail "a bearer token" "$d"

d="$(case_dir field)"; printf '{"x-api-key": "0123456789abcdef"}\n' > "$d/f.json"
expect fail "an api key field" "$d"

expect pass "a missing directory" "$work/does-not-exist"

if [ "$failures" -ne 0 ]; then echo "$failures self-test case(s) failed" >&2; exit 1; fi
echo "secret-scan self-test: all cases passed"
