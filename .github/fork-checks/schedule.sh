#!/usr/bin/env bash
# Dispatches the fork checks at each live head whose latest ci-passed does not name the live main and the live base.
# Usage: VERDICT_REPO=<owner/repo> bash schedule.sh <heads file>
# A heads line is "unit <owner/repo> <branch> <base as owner/repo@branch>" or "pulls <owner/repo> <author>", and "#" starts a comment.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$here/lib.sh"
repo=${VERDICT_REPO:?VERDICT_REPO}
heads=${1:?heads file}
main=$(live_head "$repo" main)
[ -n "$main" ] || { echo "VERDICT schedule: UNRESOLVED main of $repo"; exit 1; }
echo "LIVE main=$main"
dispatched=0 current=0 unresolved=0
unresolved() { echo "UNRESOLVED $*"; unresolved=$((unresolved + 1)); }

# Dispatches a run at commit $1 judged against base $2 unless its latest ci-passed names the live main and base,
# and is completed or was posted by a run that has not ended.
judge() {
  local sha=$1 base=$2 base_sha latest status ext run run_now why
  [ -n "$sha" ] || { unresolved "head of a line judged on $base"; return; }
  base_sha=$(live_head "${base%@*}" "${base#*@}")
  [ -n "$base_sha" ] || { unresolved "base $base of $sha"; return; }
  latest=$(latest_ci_passed "$repo" "$sha")
  [ -n "$latest" ] || { unresolved "ci-passed of $sha"; return; }
  IFS='|' read -r status ext run <<<"$latest"
  if [ "$latest" = none ]; then
    why="it has no ci-passed"
  elif [ "$ext" != "$(external_id "$main" "$base_sha" "$base")" ]; then
    why="latest ci-passed: $ext"
  elif [ "$status" = completed ]; then
    echo "CURRENT $sha on $base"; current=$((current + 1)); return
  elif [ -z "$run" ]; then
    why="its ci-passed is $status and names no run"
  else
    run_now=$(run_status "$repo" "$run")
    [ -n "$run_now" ] || { unresolved "run $run of the $status ci-passed of $sha"; return; }
    if [ "$run_now" != completed ]; then
      echo "CURRENT $sha on $base, run $run is $run_now"; current=$((current + 1)); return
    fi
    why="its ci-passed is $status and run $run is completed"
  fi
  if gh workflow run fork-checks.yml -R "$repo" --ref main -f sha="$sha" -f base="$base" > /dev/null; then
    echo "DISPATCH $sha on $base, $why"; dispatched=$((dispatched + 1))
  else
    unresolved "dispatch of $sha on $base"
  fi
}

while read -r kind a b c _; do
  case $kind in
    '' | \#*) ;;
    unit) judge "$(live_head "$a" "$b")" "$c" ;;
    pulls)
      if pulls=$(gh api --paginate "repos/$a/pulls?state=open&per_page=100" \
        -q ".[] | select(.user.login == \"$b\") | [.head.sha, .base.ref] | @tsv" 2>/dev/null); then
        while IFS=$'\t' read -r sha ref; do
          [ -n "$sha" ] && judge "$sha" "$a@$ref"
        done <<<"$pulls"
      else
        unresolved "open pull requests of $b in $a"
      fi
      ;;
    *) unresolved "heads line '$kind $a $b $c'" ;;
  esac
done < "$heads"
echo "VERDICT schedule: DISPATCHED $dispatched CURRENT $current UNRESOLVED $unresolved"
[ "$unresolved" -eq 0 ]
