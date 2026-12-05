#!/usr/bin/env bash
# Posts the ci-passed check run of a fork checks run at the judged commit in the verdict repository.
# Usage: bash post.sh start, then bash post.sh finish, with the environment below.
# Both read VERDICT_REPO, SHA, BASE (owner/repo@branch), CHECKS (the commit the checks ran from) and DETAILS_URL.
# start prints base=, posting= and check-run= lines for GITHUB_OUTPUT, and posts in_progress only when CHECKS is the live main.
# finish also reads BASE_SHA, POSTING, CHECK_RUN and CONCLUSION, rereads main and the base, and posts only when neither moved.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=lib.sh
source "$here/lib.sh"
repo=${VERDICT_REPO:?VERDICT_REPO}
sha=${SHA:?SHA}; base=${BASE:?BASE}; checks=${CHECKS:?CHECKS}; url=${DETAILS_URL:?DETAILS_URL}
log() { echo "$*" >&2; }

if ! [[ $sha =~ ^[0-9a-f]{40}$ && $base =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+@[^[:space:]]+$ ]]; then
  log "VERDICT post: REFUSED sha '$sha' is not a full hash or base '$base' is not owner/repo@branch"
  exit 1
fi

case ${1:-} in
  start)
    main=$(live_head "$repo" main)
    base_sha=$(live_head "${base%@*}" "${base#*@}")
    log "LIVE main=${main:-unresolved} base=${base_sha:-unresolved}"
    echo "base=$base_sha"
    if [ -z "$main" ] || [ "$main" != "$checks" ]; then
      log "VERDICT post: NONE the checks commit $checks is not the live main ${main:-unresolved}"
      echo "posting=false"; echo "check-run="
      exit 0
    fi
    echo "posting=true"
    if [ -z "$base_sha" ]; then
      gh api -X POST "repos/$repo/check-runs" -f name=ci-passed -f head_sha="$sha" -f status=completed -f conclusion=failure \
        -f external_id="$(external_id "$checks" unresolved "$base")" -f details_url="$url" \
        -f "output[title]=base unresolved" -f "output[summary]=The base $base did not resolve. Run $url" -q .id >&2
      log "VERDICT post: FAILURE the base $base did not resolve"
      echo "check-run="
      exit 1
    fi
    id=$(gh api -X POST "repos/$repo/check-runs" -f name=ci-passed -f head_sha="$sha" -f status=in_progress \
      -f external_id="$(external_id "$checks" "$base_sha" "$base")" -f details_url="$url" \
      -f "output[title]=in progress" -f "output[summary]=Checks $checks on $base at $base_sha. Run $url" -q .id) \
      || { log "VERDICT post: ERROR the in_progress post failed"; echo "check-run="; exit 1; }
    log "VERDICT post: IN-PROGRESS check run $id"
    echo "check-run=$id"
    ;;
  finish)
    base_sha=${BASE_SHA:-}; posting=${POSTING:-false}; id=${CHECK_RUN:-}; conclusion=${CONCLUSION:-failure}
    [ "$conclusion" = success ] || conclusion=failure
    if [ "$posting" != true ]; then
      log "VERDICT post: NONE conclusion $conclusion, the run did not start from the live main"
      [ "$conclusion" = success ]; exit $?
    fi
    main=$(live_head "$repo" main)
    now=$(live_head "${base%@*}" "${base#*@}")
    log "LIVE main=${main:-unresolved} base=${now:-unresolved}"
    if [ -z "$main" ] || [ "$main" != "$checks" ]; then
      log "VERDICT post: WITHHELD main moved from $checks to ${main:-unresolved}"; exit 1
    fi
    if [ -z "$base_sha" ] || [ -z "$now" ] || [ "$now" != "$base_sha" ]; then
      log "VERDICT post: WITHHELD the base $base moved from ${base_sha:-unresolved} to ${now:-unresolved}"; exit 1
    fi
    fields=(-f status=completed -f conclusion="$conclusion" -f external_id="$(external_id "$checks" "$base_sha" "$base")"
      -f details_url="$url" -f "output[title]=$conclusion" -f "output[summary]=Checks $checks on $base at $base_sha. Run $url")
    if [ -n "$id" ]; then
      gh api -X PATCH "repos/$repo/check-runs/$id" "${fields[@]}" -q .id >&2 || { log "VERDICT post: ERROR the completed post failed"; exit 1; }
    else
      gh api -X POST "repos/$repo/check-runs" -f name=ci-passed -f head_sha="$sha" "${fields[@]}" -q .id >&2 \
        || { log "VERDICT post: ERROR the completed post failed"; exit 1; }
    fi
    log "VERDICT post: COMPLETED $conclusion"
    [ "$conclusion" = success ]
    ;;
  *) log "usage: bash post.sh start | finish"; exit 2 ;;
esac
