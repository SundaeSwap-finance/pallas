#!/usr/bin/env bash
# Functions the ledger record comparison scripts share.

fail() {
  echo "::error::$*"
  exit 1
}

# Sets comparisons to the directories of the ledger record, dataset and snapshot comparison tests and fails unless each holds a planted defect and every planted defect is in one of them.
list_comparisons() {
  local tested planted
  tested=$(git ls-files '*/tests/ledger_records/main.rs' '*/tests/dataset_*/main.rs' '*/tests/stable_*/main.rs' | sed 's,/main\.rs$,,' | sort)
  planted=$(git ls-files '*/planted-defects/*.patch' | sed 's,/planted-defects/[^/]*\.patch$,,' | sort -u)
  [[ -n $tested ]] || fail "no comparison is in the tree"
  [[ $tested == "$planted" ]] \
    || fail "comparisons are in [$(paste -sd' ' <<< "$tested")] and planted defects in [$(paste -sd' ' <<< "$planted")]"
  mapfile -t comparisons <<< "$tested"
}
