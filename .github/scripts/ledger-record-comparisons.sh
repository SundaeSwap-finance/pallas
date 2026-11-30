#!/usr/bin/env bash
# Functions the ledger record comparison scripts share.

fail() {
  echo "::error::$*"
  exit 1
}

# Sets crates to the crates holding a ledger record comparison and fails unless each holds both its test and its planted defect list.
list_ledger_record_comparisons() {
  local tested listed
  tested=$(git ls-files '*/tests/ledger_records/main.rs' | sed 's,/tests/ledger_records/main\.rs$,,' | sort)
  listed=$(git ls-files '*/planted-defects/planted.json' | sed 's,/tests/ledger_records/planted-defects/planted\.json$,,' | sort)
  [[ -n $tested ]] || fail "no ledger record comparison is in the tree"
  [[ $tested == "$listed" ]] \
    || fail "ledger record comparisons are in [$(paste -sd' ' <<< "$tested")] and planted defect lists in [$(paste -sd' ' <<< "$listed")]"
  mapfile -t crates <<< "$tested"
}
