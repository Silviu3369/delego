#!/usr/bin/env bash
# Credential scan for recorded fixtures (M0 T0.10).
#
# The fixture recorder refuses to write the key it used; this scan catches anything else that
# looks like a credential, from any tool or person. Matches are reported with the value masked.
#
# Usage: ci/scan-fixtures-for-secrets.sh [directory]   (default: fixtures)
set -euo pipefail

dir="${1:-fixtures}"
if [ ! -d "$dir" ]; then
  echo "secret-scan: $dir does not exist; nothing to scan."
  exit 0
fi

patterns=(
  'AIza[0-9A-Za-z_-]{35}'                                                   # Google API keys
  'sk-[0-9A-Za-z_-]{20,}'                                                   # sk- style API keys
  '[Bb]earer [0-9A-Za-z._~+/=-]{20,}'                                       # bearer tokens
  '"(api[_-]?key|x-api-key|authorization)"[[:space:]]*:[[:space:]]*"[^"]{8,}"'  # key fields
)

found=0
for pattern in "${patterns[@]}"; do
  while IFS= read -r hit; do
    [ -z "$hit" ] && continue
    found=1
    echo "secret-scan: possible credential: $(echo "$hit" | cut -d: -f1-2)  (${pattern%%[\[\(]*}…)"
  done < <(grep -rEnI -o "$pattern" "$dir" 2>/dev/null | sed -E 's/(:[0-9]+:).{0,6}.*/\1[masked]/' || true)
done

if [ "$found" -ne 0 ]; then
  echo "secret-scan: FAILED. Remove the credential and rotate it." >&2
  exit 1
fi
echo "secret-scan: no credentials found under $dir."
