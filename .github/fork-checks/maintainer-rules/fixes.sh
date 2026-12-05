#!/usr/bin/env bash
# Checks that every fix commit between a base and a head has a revert row in an arm table, or an exclusion with a reason.
# Usage: bash fixes.sh <repo> <base> <head> <table>
# A fix commit is one whose subject starts with "fix". The table names each with a line "# fix <commit> <row name>" or "# fix <commit> exclude <reason>".
set -u
repo=${1:?repo}; base=${2:?base}; head=${3:?head}; table=${4:?table}
fixes=$(git -C "$repo" log --format='%h %s' "$base..$head" | awk '$2 ~ /^fix/ { print $1 }')
covered=0 missing=""
for c in $fixes; do
  line=$(awk -v c="$c" '$1 == "#" && $2 == "fix" && (index($3, c) == 1 || index(c, $3) == 1) { print; exit }' "$table")
  row=$(echo "$line" | awk '{ print $4 }')
  if [ -z "$line" ]; then missing="$missing $c"
  elif [ "$row" = exclude ]; then
    [ -n "$(echo "$line" | awk '{ print $5 }')" ] && covered=$((covered + 1)) || missing="$missing $c(exclusion without reason)"
  elif awk -F'|' -v r="$row" '$1 == r { found = 1 } END { exit !found }' "$table"; then covered=$((covered + 1))
  else missing="$missing $c(no row $row)"
  fi
done
total=$(echo $fixes | wc -w | tr -d ' ')
[ "$total" -gt 0 ] || { echo "VERDICT fixes: NO-FIX-COMMITS $base..$head"; exit 0; }
if [ -n "$missing" ]; then echo "VERDICT fixes: UNCOVERED$missing"; exit 1; fi
echo "VERDICT fixes: COVERED $covered of $total"
