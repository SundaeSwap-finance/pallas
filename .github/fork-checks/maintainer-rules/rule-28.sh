#!/usr/bin/env bash
# Runs rule 28's check in the pallas tree of the current directory: plants the refusal the tests would pin and names each failing test the change added or changed.
# Usage: bash rule-28.sh <base commit>
# The refusal is rule-28-refusal.patch, written against pallas-codec at 23fccdcca. It applies at 43a67cb20, 23fccdcca and 02fcbaec0.
# At a head where it does not apply the check prints "VERDICT rule-28: NO-PLANT-APPLIES" and exits 2, so no other head passes unchecked.
# The tests run for each crate the change touches, with no feature, with unstable and with unstable and blueprint, as far as the crate has them.
# NEW is a failing test absent at the base, CHANGED one whose text differs from the base, BASE one unchanged. NEW and CHANGED count.
set -uo pipefail
base=${1:?base commit}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
head=$(git rev-parse --short HEAD)
git submodule update -q --init --recursive 2>/dev/null
crates=$(git diff --name-only "$base" | awk -F/ '$1 ~ /^pallas-/ && NF > 1 { print $1 }' | sort -u)
if ! git apply "$here/rule-28-refusal.patch" 2>/dev/null; then
  echo "VERDICT rule-28: NO-PLANT-APPLIES at $head"
  exit 2
fi
log=$(mktemp -d)
broken=0
for crate in $crates; do
  features=$(awk '/^\[features\]/ { on = 1; next } /^\[/ { on = 0 } on && match($0, /^[a-z_-]+/) { print substr($0, RSTART, RLENGTH) }' "$crate/Cargo.toml")
  sets="-"
  echo "$features" | grep -qx unstable && sets="$sets unstable"
  echo "$features" | grep -qx unstable && echo "$features" | grep -qx blueprint && sets="$sets unstable,blueprint"
  for set in $sets; do
    label="$crate@$set"
    args=(-p "$crate")
    [ "$set" = - ] || args+=(--features "$set")
    cargo test --no-fail-fast "${args[@]}" > "$log/run.log" 2>&1
    if ! grep -qE '^test result' "$log/run.log" || grep -qE '^error(\[|: could not compile)' "$log/run.log"; then
      echo "BUILD-FAILED $label"
      grep -E '^error' "$log/run.log" | head -5
      broken=1
      continue
    fi
    grep -E '^test result' "$log/run.log" | awk -v l="$label" '{ p += $4; f += $6 } END { print "RESULT " l " passed=" p " failed=" f }'
    sed -nE 's/^test (.*) \.\.\. FAILED$/\1/p' "$log/run.log" | while read -r t; do echo "$label $t"; done >> "$log/failed"
  done
done
# Prints the text of the function $2 in the file $3 at the commit $1, from its fn line to the closing brace at its indent.
body() {
  git show "$1:$3" 2>/dev/null | awk -v name="$2" '
    !on && $0 ~ ("fn " name "\\(") { on = 1; match($0, /^ */); close_line = substr($0, 1, RLENGTH) "}" }
    on { print }
    on && $0 == close_line { exit }'
}
found=0
touch "$log/failed"
for t in $(awk '{ print $2 }' "$log/failed" | sort -u); do
  leaf=${t##*::}
  labels=$(awk -v t="$t" '$2 == t { print $1 }' "$log/failed" | paste -sd, -)
  file=$(grep -rlE "fn $leaf\(" $crates | head -1)
  if ! git grep -q -E "fn $leaf\(" "$base" -- $crates; then
    echo "NEW $t ($labels) $file"; found=$((found + 1))
  elif [ "$(body "$base" "$leaf" "$file")" != "$(body HEAD "$leaf" "$file")" ]; then
    echo "CHANGED $t ($labels) $file"; found=$((found + 1))
  else
    echo "BASE $t ($labels) $file"
  fi
done
rm -rf "$log"
git apply -R "$here/rule-28-refusal.patch"
if [ $broken = 1 ]; then echo "VERDICT rule-28: BUILD-FAILED at $head"; exit 1; fi
echo "VERDICT rule-28: INSTANCES $found"
