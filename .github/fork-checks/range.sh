#!/usr/bin/env bash
# Lists the commits from the merge base of a base and a head to the head, and fails on an empty range.
# Usage: bash range.sh <repo> <head sha> <base sha>
set -uo pipefail
repo=${1:?repo}; head=${2:?head}; base=${3:?base}
for c in "$head" "$base"; do
  [[ $c =~ ^[0-9a-f]{40}$ ]] || { echo "VERDICT range: NOT-A-FULL-HASH '$c'"; exit 1; }
done
mb=$(git -C "$repo" merge-base "$base" "$head") || { echo "VERDICT range: NO-MERGE-BASE $base $head"; exit 1; }
echo "RANGE head=$head base=$base merge-base=$mb"
git -C "$repo" log --format='COMMIT %H %s' "$mb..$head"
n=$(git -C "$repo" rev-list --count "$mb..$head")
[ "$n" -gt 0 ] || { echo "VERDICT range: EMPTY $mb..$head"; exit 1; }
echo "VERDICT range: COMMITS $n"
