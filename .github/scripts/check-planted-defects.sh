#!/usr/bin/env bash
# Applies each planted defect of each comparison in turn and passes only when every one fails its comparison with exactly the lines its patch names above its diff.
# Usage: bash .github/scripts/check-planted-defects.sh, from a tree with no unstaged changes.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/ledger-record-comparisons.sh"

# The sorted lines that tests of the comparison in directory $1 print after a panic location, read from file $2.
failure_lines() {
  awk -v at="panicked at [^ ]*$1/" '$0 ~ at {f=1;next} f&&(/^note:/||/^$/||/^ *(PASS|FAIL) \[/){f=0} f' "$2" | sort
}

diff_start='^diff --git '

# The failure lines the planted defect in file $1 names above its diff.
expected_lines() {
  sed "/$diff_start/,\$d" "$1"
}

# The diff of the planted defect in file $1, without the lines above it.
planted_diff() {
  sed -n "/$diff_start/,\$p" "$1"
}

# Runs the comparison in directory $1 into file $2 and prints the exit code of nextest.
# A comparison named stable_* or in a package without an unstable feature reads a build without unstable.
run_comparison() {
  local manifest="${1%%/tests/*}/Cargo.toml" features=(--features unstable) rc=0
  if [[ ${1##*/} == stable_* ]] || ! grep -q '^unstable *=' "$manifest"; then
    features=()
  fi
  RUST_BACKTRACE=0 cargo nextest run --no-fail-fast --no-tests fail --run-ignored all --color never --no-capture \
    --manifest-path "$manifest" "${features[@]}" --test "${1##*/}" > "$2" 2>&1 || rc=$?
  echo "$rc"
}

cd "$(git rev-parse --show-toplevel)"
git diff --quiet || fail "the tree has unstaged changes, so a planted defect could not be removed cleanly"
work=$(mktemp -d)

list_comparisons

counts=()
for dir in "${comparisons[@]}"; do
  mapfile -t patches < <(git ls-files "$dir/planted-defects/*.patch")
  for patch in "${patches[@]}"; do
    [[ -n $(expected_lines "$patch") ]] || fail "$patch names no expected failure line above its diff"
  done

  rc=$(run_comparison "$dir" "$work/clean.out")
  if [[ $rc != 0 ]]; then
    cat "$work/clean.out"
    fail "the $dir comparison exited $rc with no planted defect"
  fi
  failure_lines "$dir" "$work/clean.out" > "$work/clean"

  n=0
  for patch in "${patches[@]}"; do
    name=$(basename "$patch" .patch)
    planted_diff "$patch" | git apply --check || fail "$patch no longer applies"
    planted_diff "$patch" | git apply
    if git diff --quiet; then
      fail "$patch changed nothing"
    fi
    git diff --stat
    rc=$(run_comparison "$dir" "$work/planted.out")
    planted_diff "$patch" | git apply -R || fail "$patch could not be removed"
    git diff --quiet || fail "removing $patch left changes"
    cat "$work/planted.out"
    [[ $rc == 100 ]] || fail "the $dir comparison exited $rc with $name planted, and a failing test exits 100"
    failure_lines "$dir" "$work/planted.out" > "$work/planted"
    comm -13 "$work/clean" "$work/planted" > "$work/added"
    comm -23 "$work/clean" "$work/planted" > "$work/removed"
    expected_lines "$patch" | sort > "$work/expected"
    if ! diff "$work/expected" "$work/added" || [[ -s $work/removed ]]; then
      cat "$work/removed"
      fail "the failure lines $name changes in the $dir comparison differ from its expected lines"
    fi
    echo "$dir $name: $(wc -l < "$work/added") expected failure lines"
    n=$((n + 1))
  done
  counts+=("$dir: $n planted defects applied, each failed its comparison with its expected lines")
done

printf '%s\n' "${counts[@]}"
if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
  printf -- '- %s\n' "${counts[@]}" >> "$GITHUB_STEP_SUMMARY"
fi
