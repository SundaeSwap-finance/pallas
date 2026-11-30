#!/usr/bin/env bash
# Applies each planted defect of each ledger record comparison in turn and passes only when every one fails its comparison with exactly the lines its list expects.
# Usage: bash .github/scripts/check-planted-defects.sh, from a tree with no unstaged changes.
set -euo pipefail

fail() {
  echo "::error::$*"
  exit 1
}

# The sorted lines that tests of the comparison in file $1 print after a panic location.
failure_lines() {
  awk '/panicked at [^ ]*tests\/ledger_records\//{f=1;next} f&&(/^note:/||/^$/||/^ *(PASS|FAIL) \[/){f=0} f' "$1" | sort
}

# Runs the comparison tests of crate $1 into file $2 and prints the exit code of nextest.
run_comparison() {
  local rc=0
  RUST_BACKTRACE=0 cargo nextest run --no-fail-fast --no-tests fail --run-ignored all --color never --no-capture \
    -p "$1" --features unstable --test ledger_records > "$2" 2>&1 || rc=$?
  echo "$rc"
}

cd "$(git rev-parse --show-toplevel)"
git diff --quiet || fail "the tree has unstaged changes, so a planted defect could not be removed cleanly"
work=$(mktemp -d)

mapfile -t comparisons < <(git ls-files '*/tests/ledger_records/main.rs')
(( ${#comparisons[@]} > 0 )) || fail "no ledger record comparison is in the tree"

counts=()
for main in "${comparisons[@]}"; do
  crate=${main%%/*}
  dir=$crate/tests/ledger_records/planted-defects
  list=$dir/planted.json
  [[ -f $list ]] || fail "the $crate comparison has no planted defect list $list"
  jq -e 'type == "array" and length > 0 and all(.[];
      (.planted | type == "string" and test("^[a-z0-9-]+$"))
      and (.expected | type == "array" and length > 0 and all(.[]; type == "string")))' "$list" > /dev/null \
    || fail "$list is not a list of one or more planted defects, each with a name and its expected lines"
  listed=$(jq -r '.[].planted' "$list" | sort)
  held=$(git ls-files "$dir/*.patch" | xargs -r -n1 basename | sed 's/\.patch$//' | sort)
  [[ $listed == "$held" ]] || fail "$list names [$(paste -sd' ' <<< "$listed")] and $dir holds [$(paste -sd' ' <<< "$held")]"

  rc=$(run_comparison "$crate" "$work/clean.out")
  if [[ $rc != 0 ]]; then
    cat "$work/clean.out"
    fail "the $crate comparison exited $rc with no planted defect"
  fi
  failure_lines "$work/clean.out" > "$work/clean"

  n=0
  for name in $listed; do
    patch=$dir/$name.patch
    git apply --check "$patch" || fail "$patch no longer applies"
    git apply "$patch"
    if git diff --quiet; then
      fail "$patch changed nothing"
    fi
    git diff --stat
    rc=$(run_comparison "$crate" "$work/planted.out")
    git apply -R "$patch" || fail "$patch could not be removed"
    git diff --quiet || fail "removing $patch left changes"
    cat "$work/planted.out"
    [[ $rc == 100 ]] || fail "the $crate comparison exited $rc with $name planted, and a failing test exits 100"
    failure_lines "$work/planted.out" > "$work/planted"
    comm -13 "$work/clean" "$work/planted" > "$work/added"
    comm -23 "$work/clean" "$work/planted" > "$work/removed"
    jq -r --arg name "$name" '.[] | select(.planted == $name) | .expected[]' "$list" | sort > "$work/expected"
    if ! diff "$work/expected" "$work/added" || [[ -s $work/removed ]]; then
      cat "$work/removed"
      fail "the failure lines $name changes in the $crate comparison differ from its expected lines"
    fi
    echo "$crate $name: $(wc -l < "$work/added") expected failure lines"
    n=$((n + 1))
  done
  counts+=("$crate: $n planted defects applied, each failed its comparison with its expected lines")
done

printf '%s\n' "${counts[@]}"
if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
  printf -- '- %s\n' "${counts[@]}" >> "$GITHUB_STEP_SUMMARY"
fi
