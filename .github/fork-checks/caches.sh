#!/usr/bin/env bash
# Fails when a Rust cache step of the fork checks workflow saves, or restores other than a cache the CI workflow saves on main.
# Usage: bash caches.sh <fork-checks.yml> <ci.yml>
# A restore matches when its shared-key is the id of a CI job that saves with the default key and it restores to the workspace target.
set -uo pipefail
ours=${1:?fork-checks.yml}; theirs=${2:?ci.yml}
saved=$(yq -r '.jobs | to_entries[] | select(.value | has("if") | not) | .key as $job | .value.steps[]?
  | select((.uses // "") | test("^Swatinem/rust-cache@")) | select((.with // {}) | (has("key") or has("shared-key") or has("save-if")) | not) | $job' \
  "$theirs" 2>/dev/null) || saved=""
steps=$(yq -r '.jobs | to_entries[] | .key as $job | .value.steps | to_entries[] | select((.value.uses // "") | test("^Swatinem/rust-cache@"))
  | [$job, .key, (.value.with."save-if" | tostring), (.value.with."shared-key" // ""), (.value.with.workspaces // "")] | join("|")' \
  "$ours" 2>/dev/null) || { echo "VERDICT caches: UNREADABLE $ours"; exit 1; }
[ -n "$saved" ] || { echo "VERDICT caches: NO-SAVED-CACHE in $theirs"; exit 1; }
n=0 wrong=0
while IFS='|' read -r job index save key workspaces; do
  [ -n "$job" ] || continue
  n=$((n + 1)) bad=0
  [ "$save" = false ] || { echo "SAVES $job"; bad=1; }
  grep -qx -- "$key" <<<"$saved" || { echo "UNSAVED-KEY $job '$key'"; bad=1; }
  next=$(yq -r ".jobs.\"$job\".steps[$((index + 1))].run // \"\"" "$ours")
  [ "$workspaces" = "tree -> ../target" ] && [ "$next" = 'echo "CARGO_TARGET_DIR=$GITHUB_WORKSPACE/target" >> "$GITHUB_ENV"' ] \
    || { echo "OTHER-TARGET $job"; bad=1; }
  [ $bad = 0 ] && echo "RESTORE-ONLY $job from $key" || wrong=$((wrong + 1))
done <<<"$steps"
[ "$wrong" -eq 0 ] || { echo "VERDICT caches: FAILED $wrong of $n"; exit 1; }
echo "VERDICT caches: RESTORE-ONLY $n of $n"
