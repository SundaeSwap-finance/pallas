#!/usr/bin/env bash
# Fails when the judged tree's CI workflow has a job that the fork checks workflow does not run as a job with the "ci-" prefix.
# Usage: bash ci-jobs.sh <the judged tree's ci.yml> <fork-checks.yml>
set -uo pipefail
theirs=$(yq -r '.jobs | keys | .[]' "${1:?ci.yml}" 2>/dev/null) || theirs=""
ours=$(yq -r '.jobs | keys | .[] | select(test("^ci-")) | sub("^ci-"; "")' "${2:?fork-checks.yml}" 2>/dev/null) || ours=""
[ -n "$theirs" ] || { echo "VERDICT ci-jobs: NO-JOBS in $1"; exit 1; }
n=0 missing=0
for job in $theirs; do
  n=$((n + 1))
  if grep -qx "$job" <<<"$ours"; then echo "MIRRORED $job"; else echo "UNMIRRORED $job"; missing=$((missing + 1)); fi
done
[ "$missing" -eq 0 ] || { echo "VERDICT ci-jobs: UNMIRRORED $missing of $n"; exit 1; }
echo "VERDICT ci-jobs: MIRRORED $n of $n"
