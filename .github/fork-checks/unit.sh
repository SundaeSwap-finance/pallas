#!/usr/bin/env bash
# Finds the rows table of the unit a head belongs to and runs it, after checking that every path the table names exists.
# Usage: bash unit.sh <repo> <head sha> <base sha> <units dir>
# A unit's table names the first commit of its range in a line "# first <commit>".
# It holds a row named "fixes", and a row comparing the head with the ledger's reading, whose name starts with "ledger-", or a line "# ledger exclude <reason>".
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo=${1:?repo}; head=${2:?head}; base=${3:?base}; units=${4:?units dir}
mb=$(git -C "$repo" merge-base "$base" "$head") || { echo "VERDICT unit: NO-MERGE-BASE $base $head"; exit 1; }
first=$(git -C "$repo" rev-list --reverse "$mb..$head" | head -1)
[ -n "$first" ] || { echo "VERDICT unit: EMPTY-RANGE $mb..$head"; exit 1; }
tables=()
for t in "$units"/*.table; do
  [ -f "$t" ] || continue
  awk -v c="$first" '$1 == "#" && $2 == "first" && length($3) >= 7 && index(c, $3) == 1 { found = 1 } END { exit !found }' "$t" && tables+=("$t")
done
case ${#tables[@]} in
  0) echo "VERDICT unit: NO-TABLE first=$first"; exit 1 ;;
  1) table=${tables[0]} ;;
  *) echo "VERDICT unit: AMBIGUOUS first=$first ${tables[*]}"; exit 1 ;;
esac
echo "UNIT table=$table first=$first range=$mb..$head"
missing=0 named=0
while read -r ref; do
  named=$((named + 1))
  case $ref in
    '$RUN_DIR/'*) p="$(dirname "$table")/${ref#\$RUN_DIR/}" ;;
    '$CHECKS/'*) p="$here/maintainer-rules/${ref#\$CHECKS/}" ;;
  esac
  [ -e "$p" ] || { echo "MISSING $ref"; missing=$((missing + 1)); }
done < <(grep -v '^#' "$table" | grep -oE '\$(RUN_DIR|CHECKS)/[A-Za-z0-9_./-]+' | sort -u)
[ "$missing" -eq 0 ] || { echo "VERDICT unit: MISSING-PATHS $missing of $named"; exit 1; }
echo "PATHS $named named, all present"
grep -q '^fixes|' "$table" || { echo "VERDICT unit: NO-FIXES-ROW"; exit 1; }
grep -qE '^ledger-[^|]*\||^# ledger exclude [^ ]' "$table" || { echo "VERDICT unit: NO-LEDGER-ROW"; exit 1; }
UNIT_BASE=$mb UNIT_HEAD=$head bash "$here/maintainer-rules/run.sh" "$table" "$repo"
