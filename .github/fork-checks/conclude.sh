#!/usr/bin/env bash
# Prints the conclusion of a run, success only when every other job of its workflow is a job it needs and every one of them succeeded.
# Usage: NEEDS='<the needs context as JSON>' WORKFLOW=<the workflow file> JOB=<the concluding job id> bash conclude.sh
set -uo pipefail
results=$(jq -r 'to_entries[] | "\(.key) \(.value.result)"' <<<"${NEEDS:-}" 2>/dev/null) || results=""
jobs=$(yq -r '.jobs | keys | .[]' "${WORKFLOW:?WORKFLOW}" 2>/dev/null) || jobs=""
n=0 ok=0 unneeded=0
while read -r job result; do
  [ -n "$job" ] || continue
  n=$((n + 1))
  echo "NEED $job $result" >&2
  [ "$result" = success ] && ok=$((ok + 1))
done <<<"$results"
for job in $jobs; do
  [ "$job" = "${JOB:?JOB}" ] && continue
  grep -q "^$job " <<<"$results" || { echo "UNNEEDED $job" >&2; unneeded=$((unneeded + 1)); }
done
if [ -n "$jobs" ] && [ "$n" -gt 0 ] && [ "$ok" -eq "$n" ] && [ "$unneeded" -eq 0 ]; then
  echo "VERDICT conclude: SUCCESS $ok of $n" >&2
  echo "conclusion=success"
else
  echo "VERDICT conclude: FAILURE $ok of $n succeeded, $unneeded jobs not needed" >&2
  echo "conclusion=failure"
fi
