#!/usr/bin/env bash
# Runs one group of the stored plants table: "git" for every row at commit "-", or the name of one row at a commit.
# Usage: bash plants.sh groups (prints every group as a JSON list), or bash plants.sh <repo> <group>
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
table="$here/maintainer-rules/plants/plants.table"
rows() { awk -F'|' -v want="$1" '!/^#/ && NF > 1 && (($2 == "-") == (want == "git")) { print $1 }' "$table"; }
if [ "${1:-}" = groups ]; then
  { [ -n "$(rows git)" ] && echo git; rows commit; } | jq -R . | jq -cs .
  exit 0
fi
repo=${1:?repo}; group=${2:?group}
if [ "$group" = git ]; then
  mapfile -t names < <(rows git)
else
  names=("$group")
fi
[ ${#names[@]} -gt 0 ] || { echo "VERDICT plants: NO-ROWS in group $group"; exit 1; }
bash "$here/maintainer-rules/run.sh" "$table" "$repo" "${names[@]}"
