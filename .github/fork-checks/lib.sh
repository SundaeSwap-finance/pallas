# shellcheck shell=bash
# Functions the fork checks scripts share, read with "source".

# Prints the commit at the head of branch $2 of repository $1, or nothing when the read fails.
live_head() { gh api "repos/$1/git/ref/heads/$2" -q .object.sha 2>/dev/null; }

# Prints the external_id of the latest ci-passed check run at commit $2 in repository $1, "none" when there is none, or nothing when the read fails.
latest_external_id() {
  gh api "repos/$1/commits/$2/check-runs?check_name=ci-passed&filter=all&per_page=100" \
    -q '[.check_runs[]] | max_by(.id) | if . == null then "none" else (.external_id // "") end' 2>/dev/null
}

# Prints the external_id a fork checks run posts: the checks commit $1, the base commit $2 and the base branch $3.
external_id() { echo "checks=$1 base=$2 base_ref=$3"; }
