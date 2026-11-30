#!/usr/bin/env bash
# Runs the ledger record comparisons under cargo llvm-cov and writes the branch coverage of the pallas library sources built into them to a directory as lcov, HTML and a summary.
# Usage: bash .github/scripts/measure-ledger-record-coverage.sh <output dir>, with a nightly toolchain, its llvm-tools-preview and cargo-llvm-cov.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/ledger-record-comparisons.sh"

[[ $# -eq 1 ]] || fail "usage: bash .github/scripts/measure-ledger-record-coverage.sh <output dir>"
out=$(realpath -m "$1")
cd "$(git rev-parse --show-toplevel)"

list_comparisons
crates=()
for dir in "${comparisons[@]}"; do
  if [[ $dir == */tests/ledger_records ]]; then
    crates+=("${dir%/tests/ledger_records}")
  fi
done
[[ ${#crates[@]} -gt 0 ]] || fail "no ledger record comparison is in the tree"
# The ledger records are decoded with pallas-codec, so the report must hold its sources too.
measured=("${crates[@]}" pallas-codec)
packages=()
for crate in "${crates[@]}"; do
  packages+=(-p "$crate")
done

cargo llvm-cov clean --workspace
rc=0
cargo llvm-cov nextest --no-report --branch --no-fail-fast --no-tests fail --run-ignored all \
  "${packages[@]}" --features unstable --test ledger_records || rc=$?
[[ $rc == 0 ]] || fail "the comparisons exited $rc under coverage"

mkdir -p "$out"
cargo llvm-cov report --branch --lcov --output-path "$out/lcov.info"
cargo llvm-cov report --branch --html --output-dir "$out"
cargo llvm-cov report --branch > "$out/summary.txt"
[[ -s $out/lcov.info ]] || fail "the lcov report is empty"
for crate in "${measured[@]}"; do
  if ! grep -q "^$crate/src/" "$out/summary.txt"; then
    cat "$out/summary.txt"
    fail "the report holds no source of $crate, so $crate was not measured"
  fi
done

{
  echo "### Branch coverage of ${measured[*]} under the ledger record comparisons of ${crates[*]}"
  echo '```'
  head -n 2 "$out/summary.txt"
  grep -E "^(($(IFS='|'; echo "${measured[*]}"))/src/|TOTAL)" "$out/summary.txt"
  echo '```'
  echo 'The lcov file, the HTML report and the summary of every instrumented source are in the coverage artifact.'
} > "$out/step-summary.md"
cat "$out/step-summary.md"
if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
  cat "$out/step-summary.md" >> "$GITHUB_STEP_SUMMARY"
fi
