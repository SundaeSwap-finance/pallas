#!/usr/bin/env bash
# Functions the ledger record comparison scripts share.

fail() {
  echo "::error::$*"
  exit 1
}

# Sets comparisons to the directories of the ledger record, dataset and snapshot comparison tests and fails unless each holds its planted defect list.
list_comparisons() {
  local tested listed
  tested=$(git ls-files '*/tests/ledger_records/main.rs' '*/tests/dataset_*/main.rs' '*/tests/stable_*/main.rs' | sed 's,/main\.rs$,,' | sort)
  listed=$(git ls-files '*/planted-defects/planted.json' | sed 's,/planted-defects/planted\.json$,,' | sort)
  [[ -n $tested ]] || fail "no comparison is in the tree"
  [[ $tested == "$listed" ]] \
    || fail "comparisons are in [$(paste -sd' ' <<< "$tested")] and planted defect lists in [$(paste -sd' ' <<< "$listed")]"
  mapfile -t comparisons <<< "$tested"
}
