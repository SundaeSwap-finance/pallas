#!/usr/bin/env bash
# Runs the stored check for tests that pin an unchecked input over the change from the merge base to the head, and passes only on zero instances.
# Usage: bash pinned-tests.sh <repo checked out at the head> <head sha> <base sha>
# The check plants a stored refusal, so it applies at a head that defines an item the refusal's hunks change, and fails there when the refusal does not apply.
# At a head that defines none of those items it reports not applicable and passes.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo=${1:?repo}; head=${2:?head}; base=${3:?base}
check=${RULE_28:-$here/maintainer-rules/rule-28.sh}
refusal=${REFUSAL:-$here/maintainer-rules/rule-28-refusal.patch}
items=$(sed -nE 's/^@@ .* @@.*(struct|enum|fn|trait|type) ([A-Za-z_][A-Za-z0-9_]*).*/\2/p' "$refusal" 2>/dev/null | sort -u | paste -sd' ' -)
[ -n "$items" ] || { echo "VERDICT pinned-tests: NO-ITEMS in $refusal"; exit 1; }
defined=""
for item in $items; do
  git -C "$repo" grep -qE "(struct|enum|fn|trait|type) $item([^A-Za-z0-9_]|\$)" "$head" -- '*.rs' && defined="$defined $item"
done
if [ -z "$defined" ]; then
  echo "VERDICT pinned-tests: NOT-APPLICABLE at $head, which defines none of $items"
  exit 0
fi
echo "APPLIES at $head, which defines$defined"
mb=$(git -C "$repo" merge-base "$base" "$head") || { echo "VERDICT pinned-tests: NO-MERGE-BASE $base $head"; exit 1; }
out=$(cd "$repo" && bash "$check" "$mb")
status=$?
echo "$out"
if [ $status -eq 0 ] && grep -qx 'VERDICT rule-28: INSTANCES 0' <<<"$out"; then
  echo "VERDICT pinned-tests: NONE at $head"
else
  echo "VERDICT pinned-tests: FAILED ($(grep '^VERDICT rule-28: ' <<<"$out" || echo 'no verdict line'), exit $status)"
  exit 1
fi
