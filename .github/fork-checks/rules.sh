#!/usr/bin/env bash
# Runs every stored maintainer rule check over the whole change from the merge base to the head, and passes only on zero findings.
# Usage: bash rules.sh <repo> <head sha> <base sha>
# HITS are instances a reader judges, so they are printed and do not fail the run.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo=${1:?repo}; head=${2:?head}; base=${3:?base}
mb=$(git -C "$repo" merge-base "$base" "$head") || { echo "VERDICT rules: NO-MERGE-BASE $base $head"; exit 1; }
diff=$(mktemp)
git -C "$repo" diff -U400 "$mb" "$head" > "$diff"
files=$(git -C "$repo" diff --name-only "$mb" "$head" | wc -l | tr -d ' ')
echo "DIFF $mb..$head files=$files"
[ "$files" -gt 0 ] || { echo "VERDICT rules: EMPTY-DIFF $mb..$head"; exit 1; }
out=$(bash "$here/maintainer-rules/check.sh" all "$diff" "$repo" "$head" "$base")
status=$?
rm -f "$diff"
echo "$out"
verdict=$(grep '^VERDICT all: ' <<<"$out")
if [ $status -eq 0 ] && [[ $verdict =~ ^VERDICT\ all:\ FINDINGS\ 0\ HITS\ ([0-9]+)$ ]]; then
  echo "VERDICT rules: CLEAN files=$files hits=${BASH_REMATCH[1]}"
else
  echo "VERDICT rules: FAILED (${verdict:-no verdict line}, exit $status)"
  exit 1
fi
