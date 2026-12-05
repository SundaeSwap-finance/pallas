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

# Dispatches a run at commit $1 judged against base $2 unless its latest ci-passed names the live main and base.
judge() {
  local sha=$1 base=$2 base_sha ext
  [ -n "$sha" ] || { unresolved "head of a line judged on $base"; return; }
  base_sha=$(live_head "${base%@*}" "${base#*@}")
  [ -n "$base_sha" ] || { unresolved "base $base of $sha"; return; }
  ext=$(latest_external_id "$repo" "$sha")
  [ -n "$ext" ] || { unresolved "ci-passed of $sha"; return; }
  if [ "$ext" = "$(external_id "$main" "$base_sha" "$base")" ]; then
    echo "CURRENT $sha on $base"; current=$((current + 1)); return
  fi
  if gh workflow run fork-checks.yml -R "$repo" --ref main -f sha="$sha" -f base="$base" > /dev/null; then
    echo "DISPATCH $sha on $base at $base_sha, latest ci-passed: $ext"; dispatched=$((dispatched + 1))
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
