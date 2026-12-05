#!/usr/bin/env bash
# Merges a head onto its base in memory and fails when the merge conflicts.
# Usage: bash merge.sh <repo> <head sha> <base sha>
# A unit stacked on another names the lower unit's branch as its base, so the base already holds every unit below it.
set -uo pipefail
repo=${1:?repo}; head=${2:?head}; base=${3:?base}
out=$(git -C "$repo" merge-tree --write-tree --name-only "$base" "$head" 2>&1)
case $? in
  0) echo "VERDICT merge: CLEAN tree=$(head -1 <<<"$out")" ;;
  1) sed -n '2,/^$/p' <<<"$out" | sed '/^$/d; s/^/CONFLICT /'; echo "VERDICT merge: CONFLICT"; exit 1 ;;
  *) echo "$out"; echo "VERDICT merge: ERROR"; exit 1 ;;
esac
