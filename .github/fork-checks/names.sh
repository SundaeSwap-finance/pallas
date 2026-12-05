#!/usr/bin/env bash
# Checks that every job of a workflow has a name of plain words, with an optional parenthesised matrix value and an optional [CI] mark.
# Usage: bash names.sh <workflow file>
set -uo pipefail
wf=${1:?workflow}
jobs=$(yq -r '.jobs | to_entries | .[] | .key + "|" + (.value.name // "")' "$wf" 2>/dev/null) || { echo "VERDICT names: UNREADABLE $wf"; exit 1; }
[ -n "$jobs" ] || { echo "VERDICT names: NO-JOBS $wf"; exit 1; }
plain='^[A-Za-z][A-Za-z -]*( \([^()]*\))?( \[CI\])?$'
n=0 bad=0
while IFS='|' read -r job name; do
  n=$((n + 1))
  if [[ $name =~ $plain ]]; then
    echo "PLAIN $job '$name'"
  else
    echo "NOT-PLAIN $job '$name'"; bad=$((bad + 1))
  fi
done <<<"$jobs"
if [ "$bad" -eq 0 ]; then echo "VERDICT names: PLAIN $n of $n"; else echo "VERDICT names: FAILED $bad of $n"; exit 1; fi
