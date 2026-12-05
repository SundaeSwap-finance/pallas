# shellcheck shell=bash
# Functions the fork checks scripts share, read with "source".

# Prints the response to a GET of API path $1 filtered by jq filter $2, or nothing when the read fails.
read_api() {
  local out
  out=$(gh api "$1" -q "$2" 2>/dev/null) && printf '%s\n' "$out"
}

# Prints the commit at the head of branch $2 of repository $1, or nothing when the read fails.
live_head() { read_api "repos/$1/git/ref/heads/$2" .object.sha; }

# Prints the latest ci-passed check run at commit $2 in repository $1 as "status|external_id|run id", "none" when there is none, or nothing when the read fails.
# The run id is the workflow run its summary names in "Run <url>", or empty when it names none.
latest_ci_passed() {
  read_api "repos/$1/commits/$2/check-runs?check_name=ci-passed&filter=all&per_page=100" \
    '[.check_runs[]] | max_by(.id) | if . == null then "none" else
      [.status, (.external_id // ""), ([(.output.summary // "") | capture("Run https://github\\.com/[^ ]+/actions/runs/(?<id>[0-9]+)") | .id] | first // "")]
      | join("|") end'
}

# Prints the status of workflow run $2 in repository $1, or nothing when the read fails.
run_status() { read_api "repos/$1/actions/runs/$2" .status; }

# Prints the external_id a fork checks run posts: the checks commit $1, the base commit $2 and the base branch $3.
external_id() { echo "checks=$1 base=$2 base_ref=$3"; }
