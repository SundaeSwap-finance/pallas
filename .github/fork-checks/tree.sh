#!/usr/bin/env bash
# Checks out a commit of the pallas fork network in a new directory, with every branch of the verdict repository and the base commit.
# Usage: VERDICT_REPO=<owner/repo> bash tree.sh <dir> <sha> <base sha>
set -euo pipefail
dir=${1:?dir}; sha=${2:?sha}; base=${3:?base sha}
for c in "$sha" "$base"; do
  [[ $c =~ ^[0-9a-f]{40}$ ]] || { echo "VERDICT tree: NOT-A-FULL-HASH '$c'"; exit 1; }
done
git init -q "$dir"
cd "$dir"
git remote add origin "https://github.com/${VERDICT_REPO:?VERDICT_REPO}.git"
git fetch -q origin '+refs/heads/*:refs/remotes/origin/*'
git fetch -q origin "$sha" "$base"
git -c advice.detachedHead=false checkout -q --detach "$sha"
git submodule update -q --init --recursive
echo "VERDICT tree: AT $sha"
