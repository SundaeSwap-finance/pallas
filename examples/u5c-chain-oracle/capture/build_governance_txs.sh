#!/usr/bin/env bash
# Build one unsigned Dijkstra transaction per proposal set with cardano-cli, offline, into <fixtures dir>.
#
# Usage: build_governance_txs.sh <fixtures dir>
#
# Writes each transaction's bytes to transactions/<id>.cbor and the view
# `cardano-cli debug transaction view` prints of it to views/<id>.json. Every
# hash, key and input is fixed, so a second run writes the same bytes. Needs
# cardano-cli, jq and xxd on the PATH.
set -euo pipefail

out="$1"
mkdir -p "$out/transactions" "$out/views"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

hash28() { printf "$1%.0s" {1..28}; }
hash32() { printf "$1%.0s" {1..32}; }

deposit=100000000000
anchor=(--anchor-url "https://example.com/proposal.json" --anchor-data-hash "$(hash32 a1)")
guardrail=$(hash28 b2)
script_file() { echo "{\"type\":\"sig\",\"keyHash\":\"$(hash28 "$1")\"}" > "$2"; }

script_file c3 return.script
script_file c4 receive.script
script_file c5 pay.script
cardano-cli address build --payment-script-file pay.script --testnet-magic 42 --out-file pay.addr

# Every optional field set, two items in each map or set.
cardano-cli dijkstra governance action create-treasury-withdrawal --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --funds-receiving-stake-key-hash "$(hash28 d2)" --transfer 1000000 \
  --funds-receiving-stake-script-file receive.script --transfer 2000000 \
  --constitution-script-hash "$guardrail" --out-file set-treasury.action
cardano-cli dijkstra governance action create-no-confidence --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --prev-governance-action-tx-id "$(hash32 e1)" --prev-governance-action-index 0 --out-file set-no-confidence.action
cardano-cli dijkstra governance action update-committee --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --remove-cc-cold-verification-key-hash "$(hash28 f1)" --remove-cc-cold-script-hash "$(hash28 f2)" \
  --add-cc-cold-verification-key-hash "$(hash28 f3)" --epoch 300 \
  --add-cc-cold-script-hash "$(hash28 f4)" --epoch 400 \
  --threshold 2/3 --prev-governance-action-tx-id "$(hash32 e2)" --prev-governance-action-index 1 \
  --out-file set-committee.action
cardano-cli dijkstra governance action create-constitution --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --prev-governance-action-tx-id "$(hash32 e3)" --prev-governance-action-index 2 \
  --constitution-url "https://example.com/constitution.txt" --constitution-hash "$(hash32 a2)" \
  --constitution-script-hash "$guardrail" --out-file set-constitution.action
cardano-cli dijkstra governance action create-hardfork --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --prev-governance-action-tx-id "$(hash32 e4)" --prev-governance-action-index 3 \
  --protocol-major-version 12 --protocol-minor-version 1 --out-file set-hardfork.action
cardano-cli dijkstra governance action create-info --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --out-file set-info.action
cardano-cli dijkstra governance action create-protocol-parameters-update --testnet \
  --governance-action-deposit "$deposit" --deposit-return-stake-key-hash "$(hash28 d1)" "${anchor[@]}" \
  --prev-governance-action-tx-id "$(hash32 e5)" --prev-governance-action-index 4 \
  --constitution-script-hash "$guardrail" --max-endorser-block-txs-size 4096 --out-file set-parameters.action

# Every optional field left out, the fewest items the command takes, and a script deposit return.
unset_return=(--governance-action-deposit "$deposit" --deposit-return-stake-script-file return.script "${anchor[@]}")
cardano-cli dijkstra governance action create-treasury-withdrawal --testnet "${unset_return[@]}" \
  --funds-receiving-stake-key-hash "$(hash28 d2)" --transfer 3000000 --out-file unset-treasury.action
cardano-cli dijkstra governance action create-no-confidence --testnet "${unset_return[@]}" \
  --out-file unset-no-confidence.action
cardano-cli dijkstra governance action update-committee --testnet "${unset_return[@]}" \
  --threshold 1/2 --out-file unset-committee.action
cardano-cli dijkstra governance action create-constitution --testnet "${unset_return[@]}" \
  --constitution-url "https://example.com/constitution.txt" --constitution-hash "$(hash32 a2)" \
  --out-file unset-constitution.action
cardano-cli dijkstra governance action create-hardfork --testnet "${unset_return[@]}" \
  --protocol-major-version 11 --protocol-minor-version 0 --out-file unset-hardfork.action
cardano-cli dijkstra governance action create-protocol-parameters-update --testnet "${unset_return[@]}" \
  --max-endorser-block-txs-size 8192 --out-file unset-parameters.action

for set in set unset; do
  proposals=()
  for action in "$set"-*.action; do
    proposals+=(--proposal-file "$action")
  done
  cardano-cli dijkstra transaction build-raw --tx-in "$(hash32 01)#0" \
    --tx-out "$(cat pay.addr)+5000000" --fee 1000000 "${proposals[@]}" --out-file "$set.tx"
  id=$(cardano-cli dijkstra transaction txid --tx-file "$set.tx" --output-json | jq -r .txhash)
  jq -r .cborHex "$set.tx" | xxd -r -p > "$out/transactions/$id.cbor"
  cardano-cli debug transaction view --output-json --tx-file "$set.tx" > "$out/views/$id.json"
  echo "$set $id"
done
