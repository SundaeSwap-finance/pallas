#!/usr/bin/env bash
# Reverts the lines a fix commit changed outside its tests, in the pallas tree of the current directory checked out at that commit.
# Usage: bash revert-fix.sh <fix commit>
# Test lines are files under tests/, test_data/, tests.rs and testing.rs, and every line of a file from its first #[cfg(test)] on.
# It prints "REVERTED <hunks> hunks in <files> files", or "VERDICT revert: NOTHING-TO-REVERT" and exits 2 when the fix changed only tests.
set -uo pipefail
fix=${1:?fix commit}
[ "$(git rev-parse HEAD)" = "$(git rev-parse "$fix^{commit}")" ] || { echo "VERDICT revert: NOT-AT-FIX $fix"; exit 2; }
patch=$(mktemp)
files=0
for f in $(git show --name-only --format= "$fix" | awk '!/(^|\/)tests\/|^test_data\/|\/tests\.rs$|\/testing\.rs$/'); do
  test_line=$(git show "$fix:$f" 2>/dev/null | awk '/^[ \t]*#\[cfg\((all\(|any\()?test[,)]/ { print NR; exit }')
  git show -U0 --format= "$fix" -- "$f" | T="${test_line:-0}" awk '
    /^@@/ { split($3, n, ","); start = substr(n[1], 2) + 0; keep = (ENVIRON["T"] == 0 || start < ENVIRON["T"] + 0) }
    /^(diff|index|---|\+\+\+|new file|deleted file)/ { print; next }
    keep { print }' > "$patch.one"
  if grep -q '^@@' "$patch.one"; then cat "$patch.one" >> "$patch"; files=$((files + 1)); fi
done
hunks=$(grep -c '^@@' "$patch")
if [ "$hunks" = 0 ]; then echo "VERDICT revert: NOTHING-TO-REVERT"; rm -f "$patch" "$patch.one"; exit 2; fi
git apply -R --unidiff-zero "$patch" || { echo "VERDICT revert: DOES-NOT-APPLY"; exit 2; }
rm -f "$patch" "$patch.one"
echo "REVERTED $hunks hunks in $files files"
