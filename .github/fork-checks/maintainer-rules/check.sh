#!/usr/bin/env bash
# Runs the stored check of one maintainer rule, or of every rule, over a unified diff.
# Usage: bash check.sh <rule number | all> <diff file> [<repo> <head> [<base>]]
# Each rule prints a FINDING line per instance and then "VERDICT rule-<n>: FINDINGS <count>".
# A rule whose instances are read before they count prints HITS in place of FINDINGS.
# A rule that errors, needs the repo and was not given it, or has no stored check prints a VERDICT naming that and exits 2.
set -u
RULES="1 4 5 6 10 14 15 16 17 20 26 27 29 39 41 45 46"
rule=${1:?rule}; diff=${2:?diff file}; repo=${3:-}; head=${4:-}; base=${5:-}
[ -r "$diff" ] || { echo "VERDICT rule-$rule: NO-DIFF $diff"; exit 2; }

# Prints each diff line as file, kind, text, tab separated. Kind is A (added), R (removed), C (context) or N (a new file).
rows() {
  awk '
    /^diff --git / { file = ""; next }
    /^--- / { from = substr($0, 5); next }
    /^\+\+\+ / { file = substr($0, 7); if (from == "/dev/null") print file "\tN\t"; next }
    /^@@/ { next }
    file == "" { next }
    /^\+/ { print file "\tA\t" substr($0, 2); next }
    /^-/ { print file "\tR\t" substr($0, 2); next }
    /^ / { print file "\tC\t" substr($0, 2); next }
  ' "$diff"
}

# Prints the added lines of files matching the regex $1 whose text matches the regex $2.
added() { rows | F="$1" T="$2" awk -F'\t' '$2 == "A" && $1 ~ ENVIRON["F"] && $3 ~ ENVIRON["T"] { print $1 ": " $3 }'; }

# Prints the word a rule's verdict counts in.
word() { case $1 in 1|14|15|16|26|46) echo HITS ;; *) echo FINDINGS ;; esac; }

# Prints one line per instance of rule $1 in the diff.
instances() {
  case $1 in
    1) rows | awk -F'\t' '$2 == "R" && $1 ~ /\.rs$/ && $3 ~ /^[ \t]*pub (fn|enum|struct|type|trait) / { print $1 ": " $3 }' ;;
    4)
      local names name
      names=$(rows | awk -F'\t' '$2 == "A" && $3 ~ /#\[deprecated/ { want = 1; next }
        want && $2 == "A" && match($3, /fn [A-Za-z_0-9]+/) { print substr($3, RSTART + 3, RLENGTH - 3); want = 0 }' | sort -u)
      for name in $names; do
        if [ -n "$repo" ] && [ -n "$head" ]; then
          git -C "$repo" grep -n -F "$name(" "$head" -- '*.rs' | N="$name" awk '$0 !~ ("fn " ENVIRON["N"] "[(<]")' | cut -d: -f2-
        else
          rows | N="$name" awk -F'\t' '$2 == "A" && index($3, ENVIRON["N"] "(") && $3 !~ ("fn " ENVIRON["N"] "[(<]") { print $1 ": " $3 }'
        fi
      done ;;
    5) rows | awk -F'\t' '$2 == "A" && $3 ~ /^[ \t]*#\[non_exhaustive\]/ { pend = $1; next }
        pend != "" { if ($2 == "C" && $3 ~ /pub enum /) print pend ": " $3; pend = "" }' ;;
    6) rows | awk -F'\t' '$2 == "C" && $3 ~ /pub enum [A-Za-z]*Error[ <{]/ { inside = 1; gated = 0; next }
        inside && $3 ~ /^}/ { inside = 0 }
        inside && $2 != "R" && $3 ~ /cfg\(feature = "unstable"\)/ { gated = 1; next }
        inside && $2 == "A" && $3 ~ /^[ \t]+[A-Z][A-Za-z0-9]+(\(|\{|,)/ && !gated { print $1 ": " $3 }
        inside && $2 != "R" && $3 !~ /^[ \t]*(#|\/\/)/ { gated = 0 }' ;;
    10) rows | awk -F'\t' '$1 ~ /^pallas-primitives\/src\// { if ($2 == "N") neu[$1] = 1; if ($2 == "A" && $3 ~ /(^|[^a-z_])(fn|impl) /) code[$1] = 1 }
        END { for (f in neu) if (!(f in code)) print f ": a new file with no fn and no impl" }' ;;
    14) rows | awk -F'\t' '$2 == "N" && $1 ~ /^pallas-traverse\/src\// { print $1 ": a new module" }'
        rows | awk -F'\t' '$1 == "pallas-traverse/src/lib.rs" && $2 != "R" { if (gated && $2 == "A" && $3 ~ /mod /) print $1 ": " $3; gated = ($3 ~ /cfg\(feature/) }' ;;
    15) added '^pallas-traverse/' '^[ \t]*pub (struct|enum) ' ;;
    16) added '^pallas-traverse/' '(Err\(|return Err|ensure|!=|len\(\) ==)' ;;
    17) added '^pallas-traverse/' '^[ \t]*pub enum [A-Za-z_0-9]*Error' ;;
    20) added '^pallas-(traverse|primitives)/' '(AnyCbor|ByteSlice)' ;;
    26) rows | awk -F'\t' '$2 == "A" && $1 ~ /^pallas-(primitives|traverse)\// && match($3, /test_data\/[A-Za-z0-9_.\/-]+/) {
          path = substr($3, RSTART, RLENGTH); crate = ($1 ~ /^pallas-primitives/) ? "p" : "t"; seen[path, crate] = 1; paths[path] = 1 }
        END { for (p in paths) if (seen[p, "p"] && seen[p, "t"]) print p ": read by added test lines in pallas-primitives and pallas-traverse" }' ;;
    27) rows | awk -F'\t' '$1 ~ /^pallas-primitives\/src\/[^\/]+\/[^\/]+\.rs$/ && $1 !~ /\/tests\.rs$/ && $2 != "R" {
          if (test && $2 == "A" && $3 ~ /^[ \t]*mod /) print $1 ": " $3; test = ($3 ~ /^[ \t]*#\[cfg\((all\(|any\()?test[,)]/) }' ;;
    29) rows | awk -F'\t' '$2 == "R" && $1 ~ /^test_data\/[^\/]*\.md$/ { print $1 ": " $3 }' ;;
    39)
      added 'Cargo\.toml$' '^[ \t]*rust-version'
      local f b
      for f in $(rows | awk -F'\t' '$2 == "N" && $1 ~ /^test_data\// && $1 !~ /\.md$/ { print $1 }'); do
        b=$(basename "$f")
        rows | B="$b" awk -F'\t' '$2 == "A" && $1 !~ /^test_data\// && index($3, ENVIRON["B"]) { found = 1 } END { exit !found }' && continue
        if [ -n "$repo" ] && [ -n "$head" ] && git -C "$repo" grep -q -F "$b" "$head" -- ':!test_data'; then continue; fi
        echo "$f: an added test data file no added line or head source names"
      done ;;
    41) git -C "$repo" merge-base --is-ancestor "$base" "$head" || echo "$head does not contain the base $base" ;;
    45) added 'Cargo\.toml$' '^[ \t]*\[\[bin\]\]' ;;
    46) added '\.rs$' 'impl.*Decode<' ;;
  esac
}

# Prints the instances of rule $1 and its verdict, and returns 2 when the rule cannot give one.
run_rule() {
  local n=$1 out err count
  case " $RULES " in *" $n "*) ;; *) echo "VERDICT rule-$n: NO-STORED-CHECK"; return 2 ;; esac
  if [ "$n" = 41 ] && { [ -z "$repo" ] || [ -z "$head" ] || [ -z "$base" ]; }; then
    echo "VERDICT rule-41: NEEDS <repo> <head> <base>"; return 2
  fi
  err=$(mktemp)
  out=$(instances "$n" 2> "$err")
  if [ -s "$err" ]; then
    echo "VERDICT rule-$n: ERROR $(head -1 "$err")"; rm -f "$err"; return 2
  fi
  rm -f "$err"
  count=0
  if [ -n "$out" ]; then
    echo "$out" | sed "s/^/FINDING rule-$n /"
    count=$(echo "$out" | wc -l | tr -d ' ')
  fi
  echo "VERDICT rule-$n: $(word "$n") $count"
}

if [ "$rule" = all ]; then
  status=0
  out=$(for r in $RULES; do run_rule "$r" || echo "STATUS 2"; done)
  echo "$out" | grep -v '^STATUS' | sed 's/^VERDICT /RESULT /'
  echo "$out" | grep -q '^STATUS' && status=2
  echo "$out" | awk '/^VERDICT / { rule = substr($2, 1, length($2) - 1) }
    /^VERDICT / && ($3 == "FINDINGS" || $3 == "HITS") { n[$3] += $4; if ($4 > 0) r[$3] = r[$3] " " rule; next }
    /^VERDICT / { bad = bad " " rule }
    END { if (bad != "") { print "VERDICT all: INCOMPLETE," bad; exit }
      printf "VERDICT all: FINDINGS %d HITS %d", n["FINDINGS"], n["HITS"]; if (r["FINDINGS"] != "") printf " in%s", r["FINDINGS"]; print "" }'
  exit $status
fi
run_rule "$rule"
