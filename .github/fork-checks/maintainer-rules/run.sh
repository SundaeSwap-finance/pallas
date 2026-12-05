#!/usr/bin/env bash
# Runs the rows of an arm table and exits 0 only when every selected row prints its expected verdict line.
# Usage: bash run.sh <table> <repo holding each row's commit> [row name ...]
#        bash run.sh --self-test
# A table line is name|commit|seconds|command|expected, split at its first three and its last "|", and "#" starts a comment line.
# A commit of "-" runs the command in an empty directory, any other commit in a detached worktree of the repo.
# A file <name>.patch beside the table is applied to the worktree before the command runs.
# The command runs under bash with RUN_DIR (the table's directory), CHECKS (this directory), REPO and TREE set.
# The verdict line is the first output line that starts with "VERDICT ", "test result" or "error[".
# It matches the expected line when equal to it, or when it continues it past a ";", "," or space.
set -u
CHECKS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export CHECKS

# Prints 0 when verdict $1 matches expected $2, else 1.
matches() {
  local v=$1 e=$2
  [[ -n "$e" && ( "$v" == "$e" || "$v" == "$e;"* || "$v" == "$e,"* || "$v" == "$e "* ) ]]
}

self_test() {
  local t ok=0 n=0
  t="$(mktemp -d)"
  git init -q "$t/repo" && git -C "$t/repo" -c user.name=t -c user.email=t@t commit -q --allow-empty -m root
  cat > "$t/table" <<'TABLE'
# One row per runner failure the self test plants, and two rows that must pass.
pass|HEAD|10|echo "VERDICT stub: OK"|VERDICT stub: OK
known-failing-arm|HEAD|10|echo "test result: FAILED. 0 passed; 1 failed; 0 ignored"; exit 101|test result: FAILED. 0 passed; 1 failed
silent|HEAD|10|true|VERDICT stub: OK
changed|HEAD|10|echo "VERDICT stub: CHANGED"|VERDICT stub: OK
count-prefix|HEAD|10|echo "test result: FAILED. 0 passed; 30 failed"|test result: FAILED. 0 passed; 3
slow|HEAD|1|sleep 5; echo "VERDICT stub: OK"|VERDICT stub: OK
bad-patch|HEAD|10|echo "VERDICT stub: OK"|VERDICT stub: OK
no-expected|HEAD|10|echo "VERDICT stub: OK"
piped|HEAD|10|echo "VERDICT stub: OK" | cat|VERDICT stub: OK
TABLE
  printf 'diff --git a/absent b/absent\n--- a/absent\n+++ b/absent\n@@ -1 +1 @@\n-x\n+y\n' > "$t/bad-patch.patch"
  : > "$t/empty"
  # case, the run's result (pass or fail), the output line that gives its reason, arguments after the repo
  local cases=(
    "pass|pass|RUN rows=1 passed=1 failed=0|pass"
    "piped|pass|RUN rows=1 passed=1 failed=0|piped"
    "known-failing-arm|pass|RUN rows=1 passed=1 failed=0|known-failing-arm"
    "silent|fail|FAILED silent@HEAD: no verdict line|silent"
    "changed|fail|FAILED changed@HEAD: expected|changed"
    "count-prefix|fail|FAILED count-prefix@HEAD: expected|count-prefix"
    "timeout|fail|FAILED slow@HEAD: timed out|slow"
    "bad-patch|fail|FAILED bad-patch@HEAD: patch bad-patch.patch does not apply|bad-patch"
    "no-expected|fail|FAILED no-expected@HEAD: row has no expected line|no-expected"
    "unknown-name|fail|FAILED no-such-row: no row of that name|pass no-such-row"
    "zero-rows|fail|RUN rows=0 passed=0 failed=0|"
  )
  for c in "${cases[@]}"; do
    IFS='|' read -r name want reason args <<<"$c"
    n=$((n + 1))
    local table="$t/table"
    [ "$name" = zero-rows ] && table="$t/empty"
    # shellcheck disable=SC2086
    local got=pass
    RUN_NO_SELF_TEST=1 bash "$CHECKS/run.sh" "$table" "$t/repo" $args > "$t/out" 2>&1 || got=fail
    if [ "$got" = "$want" ] && grep -qF "$reason" "$t/out"; then
      ok=$((ok + 1)); echo "SELFTEST $name ok"
    else
      echo "SELFTEST $name WRONG, run gave $got, wanted $want with \"$reason\""; sed 's/^/  /' "$t/out"
    fi
  done
  rm -rf "$t"
  echo "VERDICT self-test: PASSED $ok of $n"
  [ "$ok" -eq "$n" ]
}

if [ "${1:-}" = --self-test ]; then self_test; exit $?; fi
if [ $# -lt 2 ]; then echo "usage: bash run.sh <table> <repo> [row name ...] | bash run.sh --self-test" >&2; exit 2; fi
if [ -z "${RUN_NO_SELF_TEST:-}" ]; then
  self_test > /dev/null || { echo "REFUSED self-test: bash $CHECKS/run.sh --self-test"; exit 2; }
fi

TABLE="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
RUN_DIR="$(dirname "$TABLE")"
REPO="$(cd "$2" && pwd)"
shift 2
export RUN_DIR REPO TABLE
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$REPO/../readiness-target}"

rows=0 passed=0 failed=0
declare -A seen=()
fail_row() { echo "FAILED $1: $2"; failed=$((failed + 1)); }
while IFS='|' read -r name commit secs rest; do
  [[ -z "$name" || "$name" == \#* ]] && continue
  cmd="${rest%|*}" expected="${rest##*|}"
  [[ "$rest" == *"|"* ]] || expected=""
  if [ $# -gt 0 ]; then
    hit=0
    for want in "$@"; do [ "$want" = "$name" ] && hit=1; done
    [ $hit = 1 ] || continue
  fi
  seen[$name]=1
  rows=$((rows + 1))
  label="$name@$commit"
  if [ -z "$expected" ]; then fail_row "$label" "row has no expected line"; continue; fi
  work="$(mktemp -d)"
  TREE="$work/wt"
  if [ "$commit" = - ]; then
    mkdir "$TREE"
  elif ! git -C "$REPO" worktree add -q --detach "$TREE" "$commit" 2>/dev/null; then
    fail_row "$label" "no worktree at $commit"; rm -rf "$work"; continue
  fi
  export TREE
  if [ -f "$RUN_DIR/$name.patch" ] && ! (cd "$TREE" && git apply --binary "$RUN_DIR/$name.patch" && git apply --binary --check -R "$RUN_DIR/$name.patch") 2>/dev/null; then
    fail_row "$label" "patch $name.patch does not apply"
  else
    out="$(cd "$TREE" && timeout "$secs" bash -c "$cmd" 2>&1)"
    status=$?
    echo "$out" | grep -E '^(PROBE|FINDING|INSTANCE|NEW|CHANGED|DIFFERS|SELFTEST)|^error\[|^test result|panicked|left:|right:' | head -40
    line="$(echo "$out" | grep -E '^(VERDICT |test result|error\[)' | head -1)"
    echo "VERDICT $label: ${line:-no verdict line}"
    if [ $status -eq 124 ]; then fail_row "$label" "timed out after ${secs}s"
    elif [ -z "$line" ]; then fail_row "$label" "no verdict line"
    elif ! matches "$line" "$expected"; then fail_row "$label" "expected \"$expected\""
    else passed=$((passed + 1))
    fi
  fi
  [ "$commit" = - ] || git -C "$REPO" worktree remove --force "$TREE" 2>/dev/null
  rm -rf "$work"
done < "$TABLE"
for want in "$@"; do
  [ -n "${seen[$want]:-}" ] || { rows=$((rows + 1)); fail_row "$want" "no row of that name in $TABLE"; }
done
echo "RUN rows=$rows passed=$passed failed=$failed"
[ "$rows" -gt 0 ] && [ "$failed" -eq 0 ]
