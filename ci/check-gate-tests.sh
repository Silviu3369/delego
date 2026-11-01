#!/usr/bin/env bash
# Gate protection (M0 T0.2).
#
# Fails when, between two commits, a gate test (a Rust function named `qNN_...`) disappears or
# gains an ignore attribute (`#[ignore]`, `#[ignore = "..."]`, `#[cfg_attr(..., ignore)]`).
# This enforces "never weaken, skip or delete a test" for every person and every AI tool,
# instead of trusting the tool that wrote the change (ADR-027).
#
# A deliberate change to a gate test is allowed only when a commit in the range carries the
# trailer `Gate-Change: <reason>`, which Silviu adds himself after review.
#
# Usage: ci/check-gate-tests.sh <base-commit> <head-commit>
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <base-commit> <head-commit>" >&2
  exit 2
fi
base="$1"
head="$2"

# A push that creates a branch has no usable base (GitHub sends forty zeros).
if ! git cat-file -e "${base}^{commit}" 2>/dev/null; then
  echo "gate-check: base '${base}' is not a commit; nothing to compare."
  exit 0
fi
git cat-file -e "${head}^{commit}"

# Names of all gate test functions in the Rust sources of one commit.
gate_tests() {
  { git grep -h -o -E 'fn q[0-9]{2}_[A-Za-z0-9_]+' "$1" -- '*.rs' || true; } \
    | sed -E 's/^fn //' | sort -u
}

# Names of gate test functions that carry an ignore attribute in one commit.
# git grep keeps file order, and an attribute always precedes its function in the same file,
# so a flag set by an ignore attribute is consumed by the next function declaration.
ignored_gate_tests() {
  { git grep -h -E '#\[[[:space:]]*(ignore|cfg_attr\(.*ignore)|fn [A-Za-z_][A-Za-z0-9_]*' "$1" -- '*.rs' || true; } \
    | awk '
        $0 ~ /#\[[[:space:]]*(ignore|cfg_attr\(.*ignore)/ { pending = 1 }
        match($0, /fn [A-Za-z_][A-Za-z0-9_]*/) {
          name = substr($0, RSTART + 3, RLENGTH - 3)
          if (pending && name ~ /^q[0-9][0-9]_/) print name
          pending = 0
        }' \
    | sort -u
}

removed="$(comm -23 <(gate_tests "$base") <(gate_tests "$head"))"
newly_ignored="$(comm -13 <(ignored_gate_tests "$base") <(ignored_gate_tests "$head"))"

if [ -z "${removed}${newly_ignored}" ]; then
  echo "gate-check: gate tests intact ($(gate_tests "$head" | grep -c . || true) at head)."
  exit 0
fi

[ -n "$removed" ] && { echo "gate-check: gate tests removed:"; echo "$removed" | sed 's/^/  - /'; }
[ -n "$newly_ignored" ] && { echo "gate-check: gate tests newly ignored:"; echo "$newly_ignored" | sed 's/^/  - /'; }

reasons="$(git log --format='%(trailers:key=Gate-Change,valueonly)' "${base}..${head}" | sed '/^[[:space:]]*$/d')"
if [ -n "$reasons" ]; then
  echo "gate-check: allowed by Gate-Change trailer:"
  echo "$reasons" | sed 's/^/  > /'
  exit 0
fi

echo "gate-check: FAILED. Restore the tests, or have Silviu add a 'Gate-Change: <reason>' trailer." >&2
exit 1
