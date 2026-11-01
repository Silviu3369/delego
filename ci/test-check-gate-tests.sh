#!/usr/bin/env bash
# Self-test for ci/check-gate-tests.sh: builds throwaway repositories and checks that the gate
# check passes and fails exactly when it should. Runs in CI before the real check.
set -euo pipefail

check="$(cd "$(dirname "$0")" && pwd)/check-gate-tests.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0

git_() { git -c user.name=gate-test -c user.email=gate-test@invalid -c commit.gpgsign=false -c core.autocrlf=false "$@"; }

# new_repo: a repository whose first commit has two gate tests and one ordinary test.
new_repo() {
  local dir="$work/$1"
  mkdir -p "$dir/tests"
  cd "$dir"
  git_ init -q
  cat > tests/recovery.rs <<'EOF'
#[test]
fn q01_recovery_kill_after_intent() {}

#[test]
#[ignore]
fn helper_that_is_slow() {}

#[test]
fn q03_unknown_outcome() {}
EOF
  git_ add -A
  git_ commit -q -m base
}

# expect <pass|fail> <description>: runs the check from the first to the last commit.
expect() {
  local want="$1" what="$2" got
  if bash "$check" "$(git rev-list --max-parents=0 HEAD)" HEAD >/dev/null 2>&1; then got=pass; else got=fail; fi
  if [ "$got" = "$want" ]; then echo "ok   $what"; else echo "FAIL $what (expected $want, got $got)"; failures=$((failures + 1)); fi
}

new_repo unchanged
echo "// unrelated change" >> tests/recovery.rs; git_ commit -qam "unrelated"
expect pass "unrelated change"

new_repo removed
sed -i '/q03_unknown_outcome/d' tests/recovery.rs; git_ commit -qam "remove q03"
expect fail "gate test removed"

new_repo ignored
sed -i 's/^fn q01_recovery_kill_after_intent/#[ignore]\nfn q01_recovery_kill_after_intent/' tests/recovery.rs; git_ commit -qam "ignore q01"
expect fail "gate test gains #[ignore]"

new_repo ignored_reason
sed -i 's/^fn q03_unknown_outcome/#[ignore = "flaky"]\nfn q03_unknown_outcome/' tests/recovery.rs; git_ commit -qam "ignore q03"
expect fail "gate test gains #[ignore = \"...\"]"

new_repo cfg_attr
sed -i 's/^fn q03_unknown_outcome/#[cfg_attr(windows, ignore)]\nfn q03_unknown_outcome/' tests/recovery.rs; git_ commit -qam "cfg_attr ignore q03"
expect fail "gate test gains #[cfg_attr(..., ignore)]"

new_repo moved
mkdir -p tests/security; git_ mv tests/recovery.rs tests/security/moved.rs; git_ commit -qm "move file"
expect pass "gate tests moved to another file"

new_repo renamed_ordinary
sed -i 's/helper_that_is_slow/helper_renamed/' tests/recovery.rs; git_ commit -qam "rename ordinary test"
expect pass "ordinary ignored test renamed"

new_repo with_trailer
sed -i '/q03_unknown_outcome/d' tests/recovery.rs
git_ commit -qam "remove q03" -m "Gate-Change: replaced by q03_unknown_outcome_v2 in a later commit"
expect pass "gate test removed with Gate-Change trailer"

if [ "$failures" -ne 0 ]; then echo "$failures self-test case(s) failed" >&2; exit 1; fi
echo "gate-check self-test: all cases passed"
