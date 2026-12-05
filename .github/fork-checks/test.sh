#!/usr/bin/env bash
# Tests the fork checks scripts against scratch git repositories and a stand in for gh, one case per verdict each script can give.
# Usage: bash test.sh
# Each case names the script's exit (pass or fail), a line its output must hold, and for gh a call that must or must not be made.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t="$(mktemp -d)"
trap 'rm -rf "$t"' EXIT
ok=0 n=0

# Records case $1 as passed when the exit $2 is the wanted $3 and the output file $4 holds the line $5.
check() {
  local name=$1 got=$2 want=$3 out=$4 line=$5
  n=$((n + 1))
  if [ "$got" = "$want" ] && grep -qF -- "$line" "$out"; then
    ok=$((ok + 1)); echo "TEST $name ok"
  else
    echo "TEST $name WRONG, exit $got wanted $want with \"$line\""; sed 's/^/  /' "$out"
  fi
}
# Runs a command with its output in $t/out and prints pass or fail.
run() { if "$@" > "$t/out" 2>&1; then echo pass; else echo fail; fi; }

# The stand in for gh: heads, check runs, workflow runs and pull requests come from files under $FAKE as the JSON the API returns,
# filtered by the call's -q through jq, and every call is logged. A failed read prints the API's error body and exits 1, as gh does.
# A check run's external_id is in ext/<sha>, its status in status/<sha> (completed when absent) and its run id in run/<sha> (9 when absent).
export FAKE="$t/fake"
mkdir -p "$FAKE/bin" "$FAKE/heads" "$FAKE/ext" "$FAKE/status" "$FAKE/run" "$FAKE/runs"
cat > "$FAKE/bin/gh" <<'GH'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE/calls"
if [ "$1" = workflow ]; then [ -f "$FAKE/dispatch-fails" ] && exit 1; exit 0; fi
shift
[ "$1" = --paginate ] && shift
method=GET
[ "$1" = -X ] && { method=$2; shift 2; }
path=$1 filter=.
while [ $# -gt 0 ]; do [ "$1" = -q ] && filter=$2; shift; done
body() {
  case $method in
    POST) echo '{"id":101}'; return ;;
    PATCH) jq -n --arg id "${path##*/}" '{id: ($id | tonumber)}'; return ;;
  esac
  case $path in
    repos/*/git/ref/heads/*)
      r=${path#repos/}; f="$FAKE/heads/${r%%/git/ref/heads/*}/${r#*/git/ref/heads/}"
      [ -f "$f" ] || return 1
      jq -n --arg sha "$(cat "$f")" '{object: {sha: $sha}}' ;;
    repos/*/commits/*/check-runs*)
      s=${path#repos/*/commits/}; s=${s%%/*}; f="$FAKE/ext/$s"
      if [ ! -f "$f" ]; then echo '{"check_runs":[]}'; return; fi
      [ "$(cat "$f")" = FAIL ] && return 1
      jq -n --arg ext "$(cat "$f")" --arg status "$(cat "$FAKE/status/$s" 2>/dev/null || echo completed)" \
        --arg run "$(cat "$FAKE/run/$s" 2>/dev/null || echo 9)" \
        '{check_runs: [{id: 1, status: $status, external_id: $ext}, {id: 2, status: $status, external_id: $ext,
          output: {summary: ("Checks on a base. " + (if $run == "" then "" else "Run https://github.com/fork/pallas/actions/runs/" + $run end))}}]}' ;;
    repos/*/actions/runs/*)
      f="$FAKE/runs/${path##*/}"
      [ -f "$f" ] || return 1
      jq -n --arg status "$(cat "$f")" '{status: $status}' ;;
    repos/*/pulls*)
      jq -R 'split("\t") | {user: {login: "me"}, head: {sha: .[0]}, base: {ref: .[1]}}' "$FAKE/pulls" | jq -s . ;;
    *) return 1 ;;
  esac
}
out=$(body) || { echo '{"message":"Not Found","status":"404"}'; exit 1; }
jq -r "$filter" <<<"$out"
GH
chmod +x "$FAKE/bin/gh"
export PATH="$FAKE/bin:$PATH"
# Sets the head of branch $2 of repository $1 to $3, or removes it when $3 is empty.
head_of() { mkdir -p "$FAKE/heads/$1/$(dirname "$2")"; if [ -n "$3" ]; then echo "$3" > "$FAKE/heads/$1/$2"; else rm -f "$FAKE/heads/$1/$2"; fi; }
reset_calls() { : > "$FAKE/calls"; }
called() { grep -qF -- "$1" "$FAKE/calls"; }

# A scratch repository: a base commit, a head with one commit on it, and a side branch that conflicts with the head.
repo="$t/repo"
git init -q "$repo"
g() { git -C "$repo" -c user.name=t -c user.email=t@t "$@"; }
mkdir -p "$repo/pallas-primitives/src"
echo 'pub fn a() {}' > "$repo/pallas-primitives/src/a.rs"
g add -A && g commit -q -m base
base=$(g rev-parse HEAD)
echo 'pub fn b() {}' > "$repo/pallas-primitives/src/b.rs"
echo 'pub fn a() { let _ = 1; }' > "$repo/pallas-primitives/src/a.rs"
g add -A && g commit -q -m 'feat: add b'
head=$(g rev-parse HEAD)
g checkout -q -b side "$base"
echo 'pub fn a() { let _ = 2; }' > "$repo/pallas-primitives/src/a.rs"
g commit -q -am 'feat: change a'
side=$(g rev-parse HEAD)
g checkout -q -b planted "$head"
printf 'pub struct Qplant {\n    pub id: u64,\n}\n' > "$repo/pallas-primitives/src/qplant.rs"
g add -A && g commit -q -m 'plant rule-10'
planted=$(g rev-parse HEAD)
g checkout -q --detach "$head"

# range.sh
check range-commits "$(run bash "$here/range.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT range: COMMITS 1"
check range-empty "$(run bash "$here/range.sh" "$repo" "$base" "$head")" fail "$t/out" "VERDICT range: EMPTY"
check range-short-hash "$(run bash "$here/range.sh" "$repo" "${head:0:9}" "$base")" fail "$t/out" "VERDICT range: NOT-A-FULL-HASH"

# merge.sh
check merge-clean "$(run bash "$here/merge.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT merge: CLEAN"
check merge-conflict "$(run bash "$here/merge.sh" "$repo" "$head" "$side")" fail "$t/out" "CONFLICT pallas-primitives/src/a.rs"

# rules.sh
check rules-clean "$(run bash "$here/rules.sh" "$repo" "$head" "$base")" pass "$t/out" "VERDICT rules: CLEAN files=2"
check rules-plant "$(run bash "$here/rules.sh" "$repo" "$planted" "$base")" fail "$t/out" "FINDING rule-10 pallas-primitives/src/qplant.rs"
check rules-empty "$(run bash "$here/rules.sh" "$repo" "$base" "$base")" fail "$t/out" "VERDICT rules: EMPTY-DIFF"
check rules-base-not-contained "$(run bash "$here/rules.sh" "$repo" "$head" "$side")" fail "$t/out" "FINDING rule-41"

# unit.sh
units="$t/units"
mkdir -p "$units"
check unit-no-table "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" fail "$t/out" "VERDICT unit: NO-TABLE first=$head"
cat > "$units/u.table" <<TABLE
# first ${head:0:9}
fixes|-|10|echo "VERDICT fixes: COVERED 0 of 0"|VERDICT fixes: COVERED
ledger-stub|-|10|cat \$RUN_DIR/u.data|VERDICT data: OK
range|-|10|echo "VERDICT range: \$UNIT_BASE..\$UNIT_HEAD"|VERDICT range: $base..$head
TABLE
echo 'VERDICT data: OK' > "$units/u.data"
check unit-runs "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" pass "$t/out" "RUN rows=3 passed=3 failed=0"
rm "$units/u.data"
check unit-missing-path "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" fail "$t/out" "MISSING \$RUN_DIR/u.data"
echo 'VERDICT data: OK' > "$units/u.data"
grep -v '^ledger-' "$units/u.table" > "$units/u.next" && mv "$units/u.next" "$units/u.table"
check unit-no-ledger "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" fail "$t/out" "VERDICT unit: NO-LEDGER-ROW"
echo '# ledger exclude no ledger reading exists for this stub' >> "$units/u.table"
check unit-ledger-excluded "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" pass "$t/out" "RUN rows=2 passed=2 failed=0"
grep -v '^fixes|' "$units/u.table" > "$units/u.next" && cp "$units/u.table" "$t/u.keep" && mv "$units/u.next" "$units/u.table"
check unit-no-fixes "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" fail "$t/out" "VERDICT unit: NO-FIXES-ROW"
mv "$t/u.keep" "$units/u.table"
cp "$units/u.table" "$units/v.table"
check unit-ambiguous "$(run bash "$here/unit.sh" "$repo" "$head" "$base" "$units")" fail "$t/out" "VERDICT unit: AMBIGUOUS"
rm "$units/v.table"

# pinned-tests.sh
check pinned-tests-not-applicable "$(run bash "$here/pinned-tests.sh" "$repo" "$head" "$base")" pass "$t/out" \
  "VERDICT pinned-tests: NOT-APPLICABLE at $head, which defines none of ArrayFields skip_array_rest"
codec="$t/codec"
git init -q "$codec"
mkdir -p "$codec/pallas-codec/src"
printf 'pub struct ArrayFields<'"'"'a, '"'"'b> {}\npub fn skip_array_rest() {}\n' > "$codec/pallas-codec/src/utils.rs"
git -C "$codec" add -A && git -C "$codec" -c user.name=t -c user.email=t@t commit -q -m base
codec_base=$(git -C "$codec" rev-parse HEAD)
echo '// a change' >> "$codec/pallas-codec/src/utils.rs"
git -C "$codec" -c user.name=t -c user.email=t@t commit -q -am change
codec_head=$(git -C "$codec" rev-parse HEAD)
check pinned-tests-plant-does-not-apply "$(run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" fail "$t/out" "VERDICT rule-28: NO-PLANT-APPLIES"
printf 'echo "VERDICT rule-28: INSTANCES $N"\n' > "$t/rule-28-stub.sh"
check pinned-tests-none "$(N=0 RULE_28="$t/rule-28-stub.sh" run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" pass "$t/out" "VERDICT pinned-tests: NONE at $codec_head"
check pinned-tests-instances "$(N=1 RULE_28="$t/rule-28-stub.sh" run bash "$here/pinned-tests.sh" "$codec" "$codec_head" "$codec_base")" fail "$t/out" "VERDICT pinned-tests: FAILED (VERDICT rule-28: INSTANCES 1"
printf 'diff --git a/x.rs b/x.rs\n--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b\n' > "$t/no-items.patch"
check pinned-tests-no-items "$(REFUSAL="$t/no-items.patch" run bash "$here/pinned-tests.sh" "$repo" "$head" "$base")" fail "$t/out" "VERDICT pinned-tests: NO-ITEMS"

# conclude.sh
printf 'jobs:\n  a: {}\n  b: {}\n  verdict: {}\n' > "$t/workflow.yml"
export WORKFLOW="$t/workflow.yml" JOB=verdict
check conclude-unneeded "$(NEEDS='{"a":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "UNNEEDED b"
grep -q 'conclusion=failure' "$t/out" && check conclude-unneeded-failure pass pass "$t/out" "UNNEEDED b" || check conclude-unneeded-failure fail pass "$t/out" "conclusion=failure"
check conclude-success "$(NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=success"
check conclude-failure "$(NEEDS='{"a":{"result":"success"},"b":{"result":"failure"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-skipped "$(NEEDS='{"a":{"result":"success"},"b":{"result":"skipped"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-empty "$(NEEDS='{}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-malformed "$(NEEDS='not json' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
check conclude-no-workflow "$(WORKFLOW="$t/absent.yml" NEEDS='{"a":{"result":"success"},"b":{"result":"success"}}' run bash "$here/conclude.sh")" pass "$t/out" "conclusion=failure"
unset WORKFLOW JOB

# post.sh
C=cccccccccccccccccccccccccccccccccccccccc B=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb S=5555555555555555555555555555555555555555
export VERDICT_REPO=fork/pallas SHA=$S BASE=up/pallas@dev CHECKS=$C DETAILS_URL=https://example.invalid/run
head_of fork/pallas main $C
head_of up/pallas dev $B
reset_calls
check post-start "$(run bash "$here/post.sh" start)" pass "$t/out" "check-run=101"
called "status=in_progress" && called "external_id=checks=$C base=$B base_ref=up/pallas@dev" && called "head_sha=$S" \
  && called "Run https://example.invalid/run" \
  && check post-start-call pass pass "$t/out" "posting=true" || check post-start-call fail pass "$t/out" "the in_progress call"
reset_calls
head_of fork/pallas main 1111111111111111111111111111111111111111
check post-start-not-main "$(run bash "$here/post.sh" start)" pass "$t/out" "posting=false"
called "-X POST" && check post-start-not-main-call fail pass "$t/out" "no POST call" || check post-start-not-main-call pass pass "$t/out" "posting=false"
head_of fork/pallas main $C
head_of up/pallas dev ""
reset_calls
check post-start-base-unresolved "$(run bash "$here/post.sh" start)" fail "$t/out" "VERDICT post: FAILURE the base up/pallas@dev did not resolve"
called "external_id=checks=$C base=unresolved" && called "conclusion=failure" \
  && check post-start-base-unresolved-call pass pass "$t/out" "did not resolve" || check post-start-base-unresolved-call fail pass "$t/out" "the failure call"
head_of up/pallas dev $B
export BASE_SHA=$B POSTING=true CHECK_RUN=101 CONCLUSION=success
reset_calls
check post-finish-success "$(run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: COMPLETED success"
called "-X PATCH repos/fork/pallas/check-runs/101" && called "conclusion=success" && called "external_id=checks=$C base=$B base_ref=up/pallas@dev" \
  && called "Run https://example.invalid/run" \
  && check post-finish-success-call pass pass "$t/out" "COMPLETED" || check post-finish-success-call fail pass "$t/out" "the PATCH call"
reset_calls
check post-finish-failure "$(CONCLUSION=failure run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: COMPLETED failure"
called "conclusion=failure" && check post-finish-failure-call pass pass "$t/out" "COMPLETED" || check post-finish-failure-call fail pass "$t/out" "the failure PATCH"
reset_calls
check post-finish-unknown-conclusion "$(CONCLUSION=cancelled run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: COMPLETED failure"
reset_calls
check post-finish-no-id "$(CHECK_RUN='' run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: COMPLETED success"
called "-X POST repos/fork/pallas/check-runs" && called "status=completed" \
  && check post-finish-no-id-call pass pass "$t/out" "COMPLETED" || check post-finish-no-id-call fail pass "$t/out" "the completed POST"
head_of fork/pallas main 1111111111111111111111111111111111111111
reset_calls
check post-finish-main-moved "$(run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: WITHHELD main moved"
called "-X" && check post-finish-main-moved-call fail pass "$t/out" "no post" || check post-finish-main-moved-call pass pass "$t/out" "WITHHELD"
head_of fork/pallas main $C
head_of up/pallas dev 2222222222222222222222222222222222222222
reset_calls
check post-finish-base-moved "$(run bash "$here/post.sh" finish)" fail "$t/out" "VERDICT post: WITHHELD the base up/pallas@dev moved"
called "-X" && check post-finish-base-moved-call fail pass "$t/out" "no post" || check post-finish-base-moved-call pass pass "$t/out" "WITHHELD"
head_of up/pallas dev $B
reset_calls
check post-finish-not-posting "$(POSTING=false run bash "$here/post.sh" finish)" pass "$t/out" "VERDICT post: NONE conclusion success"
called "-X" && check post-finish-not-posting-call fail pass "$t/out" "no post" || check post-finish-not-posting-call pass pass "$t/out" "NONE"
check post-refuses-short-sha "$(SHA=${S:0:9} run bash "$here/post.sh" start)" fail "$t/out" "VERDICT post: REFUSED"
unset SHA BASE CHECKS DETAILS_URL BASE_SHA POSTING CHECK_RUN CONCLUSION

# schedule.sh
U=4444444444444444444444444444444444444444 P1=6666666666666666666666666666666666666666 P2=7777777777777777777777777777777777777777
head_of fork/pallas main $C
head_of me/pallas unit/one $U
head_of up/pallas dev $B
head_of up/pallas next 8888888888888888888888888888888888888888
cat > "$t/heads" <<HEADS
# A unit and the open pull requests of one author.
unit me/pallas unit/one up/pallas@dev
pulls up/pallas me
HEADS
printf '%s\tdev\n%s\tnext\n' $P1 $P2 > "$FAKE/pulls"
reset_calls
check schedule-none "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "VERDICT schedule: DISPATCHED 3 CURRENT 0 UNRESOLVED 0"
called "workflow run fork-checks.yml -R fork/pallas --ref main -f sha=$U -f base=up/pallas@dev" \
  && check schedule-none-call pass pass "$t/out" "DISPATCH $U" || check schedule-none-call fail pass "$t/out" "the unit dispatch"
echo "checks=$C base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$U"
echo "checks=$C base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$P1"
echo "checks=$C base=8888888888888888888888888888888888888888 base_ref=up/pallas@next" > "$FAKE/ext/$P2"
reset_calls
check schedule-current "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "VERDICT schedule: DISPATCHED 0 CURRENT 3 UNRESOLVED 0"
called "workflow run" && check schedule-current-call fail pass "$t/out" "no dispatch" || check schedule-current-call pass pass "$t/out" "CURRENT"
echo "checks=1111111111111111111111111111111111111111 base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-stale-checks "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "DISPATCH $U on up/pallas@dev"
echo "checks=$C base=2222222222222222222222222222222222222222 base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-stale-base "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "DISPATCH $U on up/pallas@dev"
echo "7505bf49-f841-57bc-ae67-821bf5ae5d52" > "$FAKE/ext/$U"
check schedule-in-tree-verdict "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "DISPATCH $U on up/pallas@dev"
echo "checks=$C base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$U"
echo in_progress > "$FAKE/status/$U"
echo 77 > "$FAKE/run/$U"
echo in_progress > "$FAKE/runs/77"
reset_calls
check schedule-running "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "CURRENT $U on up/pallas@dev, run 77 is in_progress"
called "workflow run" && check schedule-running-call fail pass "$t/out" "no dispatch" || check schedule-running-call pass pass "$t/out" "CURRENT"
echo completed > "$FAKE/runs/77"
check schedule-run-ended "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "DISPATCH $U on up/pallas@dev, its ci-passed is in_progress and run 77 is completed"
rm "$FAKE/runs/77"
check schedule-run-unread "$(run bash "$here/schedule.sh" "$t/heads")" fail "$t/out" "UNRESOLVED run 77 of the in_progress ci-passed of $U"
echo '' > "$FAKE/run/$U"
check schedule-no-run "$(run bash "$here/schedule.sh" "$t/heads")" pass "$t/out" "DISPATCH $U on up/pallas@dev, its ci-passed is in_progress and names no run"
rm "$FAKE/status/$U" "$FAKE/run/$U"
echo FAIL > "$FAKE/ext/$U"
check schedule-read-fails "$(run bash "$here/schedule.sh" "$t/heads")" fail "$t/out" "UNRESOLVED ci-passed of $U"
echo "checks=$C base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$U"
head_of up/pallas next ""
check schedule-base-unresolved "$(run bash "$here/schedule.sh" "$t/heads")" fail "$t/out" "UNRESOLVED base up/pallas@next of $P2"
head_of up/pallas next 8888888888888888888888888888888888888888
touch "$FAKE/dispatch-fails"
echo "checks=1111111111111111111111111111111111111111 base=$B base_ref=up/pallas@dev" > "$FAKE/ext/$U"
check schedule-dispatch-fails "$(run bash "$here/schedule.sh" "$t/heads")" fail "$t/out" "UNRESOLVED dispatch of $U"
rm "$FAKE/dispatch-fails"
head_of fork/pallas main ""
check schedule-main-unresolved "$(run bash "$here/schedule.sh" "$t/heads")" fail "$t/out" "VERDICT schedule: UNRESOLVED main"
head_of fork/pallas main $C

# ci-jobs.sh
printf 'jobs:\n  fmt: {}\n  test: {}\n' > "$t/ci.yml"
printf 'jobs:\n  ci-fmt: {}\n  ci-test: {}\n  mirror: {}\n' > "$t/ours.yml"
check ci-jobs-mirrored "$(run bash "$here/ci-jobs.sh" "$t/ci.yml" "$t/ours.yml")" pass "$t/out" "VERDICT ci-jobs: MIRRORED 2 of 2"
printf 'jobs:\n  ci-fmt: {}\n  mirror: {}\n' > "$t/ours.yml"
check ci-jobs-unmirrored "$(run bash "$here/ci-jobs.sh" "$t/ci.yml" "$t/ours.yml")" fail "$t/out" "UNMIRRORED test"
check ci-jobs-no-file "$(run bash "$here/ci-jobs.sh" "$t/absent.yml" "$t/ours.yml")" fail "$t/out" "VERDICT ci-jobs: NO-JOBS"

# caches.sh
cat > "$t/ci.yml" <<'YML'
jobs:
  clippy:
    steps:
      - uses: Swatinem/rust-cache@v2
  public-api:
    if: github.event_name == 'pull_request'
    steps:
      - uses: Swatinem/rust-cache@v2
YML
cache_job() {
  printf '  %s:\n    steps:\n      - uses: Swatinem/rust-cache@v2\n        with:\n          workspaces: %s\n          shared-key: %s\n' "$1" "$2" "$3"
  [ -n "$4" ] && printf '          save-if: %s\n' "$4"
  printf '      - run: echo "CARGO_TARGET_DIR=$GITHUB_WORKSPACE/target" >> "$GITHUB_ENV"\n'
}
{ echo 'jobs:'; cache_job ci-clippy 'tree -> ../target' clippy false; } > "$t/ours.yml"
check caches-restore-only "$(run bash "$here/caches.sh" "$t/ours.yml" "$t/ci.yml")" pass "$t/out" "VERDICT caches: RESTORE-ONLY 1 of 1"
{ echo 'jobs:'; cache_job ci-clippy 'tree -> ../target' clippy ''; } > "$t/ours.yml"
check caches-saves "$(run bash "$here/caches.sh" "$t/ours.yml" "$t/ci.yml")" fail "$t/out" "SAVES ci-clippy"
{ echo 'jobs:'; cache_job ci-public-api 'tree -> ../target' public-api false; } > "$t/ours.yml"
check caches-unsaved-key "$(run bash "$here/caches.sh" "$t/ours.yml" "$t/ci.yml")" fail "$t/out" "UNSAVED-KEY ci-public-api 'public-api'"
{ echo 'jobs:'; cache_job ci-clippy tree clippy false; } > "$t/ours.yml"
check caches-other-target "$(run bash "$here/caches.sh" "$t/ours.yml" "$t/ci.yml")" fail "$t/out" "OTHER-TARGET ci-clippy"
check caches-workflow "$(run bash "$here/caches.sh" "$here/../workflows/fork-checks.yml" "$here/../workflows/ci.yml")" pass "$t/out" "VERDICT caches: RESTORE-ONLY"

# names.sh
named_jobs() { echo 'jobs:'; for name in "$@"; do printf '  j%s:\n    name: "%s"\n' "${#name}" "$name"; done; }
named_jobs 'Start' 'Tests that pin unchecked input' 'test (${{ matrix.os }}) [CI]' 'semver-checks (stable build) [CI]' > "$t/ours.yml"
check names-plain "$(run bash "$here/names.sh" "$t/ours.yml")" pass "$t/out" "VERDICT names: PLAIN 4 of 4"
named_jobs 'Start [R1]' > "$t/ours.yml"
check names-row-id "$(run bash "$here/names.sh" "$t/ours.yml")" fail "$t/out" "NOT-PLAIN j10 'Start [R1]'"
named_jobs 'Rule 28 at the head' > "$t/ours.yml"
check names-number "$(run bash "$here/names.sh" "$t/ours.yml")" fail "$t/out" "NOT-PLAIN j19 'Rule 28 at the head'"
printf 'jobs:\n  start:\n    runs-on: ubuntu-latest\n' > "$t/ours.yml"
check names-unnamed "$(run bash "$here/names.sh" "$t/ours.yml")" fail "$t/out" "NOT-PLAIN start ''"
check names-no-file "$(run bash "$here/names.sh" "$t/absent.yml")" fail "$t/out" "VERDICT names: UNREADABLE"
check names-workflow "$(run bash "$here/names.sh" "$here/../workflows/fork-checks.yml")" pass "$t/out" "VERDICT names: PLAIN"
check names-schedule-workflow "$(run bash "$here/names.sh" "$here/../workflows/fork-checks-schedule.yml")" pass "$t/out" "VERDICT names: PLAIN"

if [ "$n" -gt 0 ] && [ "$ok" -eq "$n" ]; then
  echo "VERDICT test: PASSED $ok of $n"
else
  echo "VERDICT test: FAILED $((n - ok)) of $n"
  exit 1
fi
