#!/usr/bin/env bash
# GitHub Actions usage this calendar month (UTC), across every private repository of the
# account, against the $12 a month that GitHub Free includes (docs/sources.md, checked
# 6 Nov 2026: Windows 2-core $0.010 a minute, Linux 2-core $0.006; each job rounded up to a
# whole minute; runs in public repositories are free and not counted).
#
# The CI strategy (AGENTS.md, "CI usage"): under 50% normal; 50-98% only task ends and gates;
# 98% and above no push to main (Silviu, 14 Nov 2026; 80% until then). ci/hooks/pre-push runs this before every push to main.
#
# Usage: bash ci/actions-usage.sh
# Exit: 0 under 98%, 2 at or above 98%, 1 when the usage cannot be read.
set -euo pipefail

since="$(date -u +%Y-%m-01)"
owner="$(gh api user --jq .login)" || { echo "actions-usage: gh is not signed in" >&2; exit 1; }

repos="$(gh repo list "$owner" --limit 200 --json name,isPrivate --jq '.[] | select(.isPrivate) | .name')" \
  || { echo "actions-usage: cannot list repositories" >&2; exit 1; }

# One line per job: seconds it ran, then its runner labels.
jobs_file="$(mktemp)"
trap 'rm -f "$jobs_file"' EXIT
for repo in $repos; do
  runs="$(gh api --paginate "repos/$owner/$repo/actions/runs?per_page=100&created=>=$since" \
    --jq '.workflow_runs[].id')" || { echo "actions-usage: cannot read runs of $repo" >&2; exit 1; }
  for run in $runs; do
    gh api --paginate "repos/$owner/$repo/actions/runs/$run/jobs?per_page=100&filter=all" \
      --jq '.jobs[] | select(.started_at != null and .completed_at != null)
            | "\((.completed_at | fromdateiso8601) - (.started_at | fromdateiso8601))\t\(.labels | join(","))"' \
      >> "$jobs_file" || { echo "actions-usage: cannot read jobs of run $run" >&2; exit 1; }
  done
done

# Tenths of a cent per minute: Windows 10, Linux 6; anything else counted like Windows, flagged.
awk -F'\t' -v since="$since" '
  {
    seconds = $1 + 0
    minutes = (seconds <= 0) ? 0 : int((seconds + 59) / 60)
    labels = tolower($2)
    if (labels ~ /ubuntu|linux/) { rate = 6; linux += minutes }
    else if (labels ~ /windows/) { rate = 10; windows += minutes }
    else { rate = 10; other += minutes }
    cost += minutes * rate
  }
  END {
    included = 12000
    percent = int(cost * 100 / included)
    printf "actions-usage: since %s: %d Windows, %d Linux, %d other job minutes; $%.2f of $12.00 (%d%%)\n", \
      since, windows, linux, other, cost / 1000, percent
    if (other > 0) print "actions-usage: other runners counted at the Windows rate; check their real price" > "/dev/stderr"
    if (percent >= 98) { print "actions-usage: 98% or more: no push to main this month (work goes to wip)"; exit 2 }
    if (percent >= 50) { print "actions-usage: 50-98%: push to main only at task ends and gates, no manual runs"; exit 0 }
    print "actions-usage: under 50%: normal"
  }' "$jobs_file"
