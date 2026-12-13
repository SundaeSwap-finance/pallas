# Leios rc-2026w49 local state query fixtures

The local state query reply of a node of the public Leios testnet and the view
cardano-cli printed of the same parameters, both read on 2026-12-12 at the
point of block 40696, slot 850719, hash `9b892385..`, in epoch 39.

| | |
| --- | --- |
| node release | ouroboros-leios `rc-2026w49`, cardano-node 11.3.0.164 rev `2d43d1c5` |
| network | network magic 164 |

| file | what |
| --- | --- |
| leios-rc-2026w49-local-state-query/get-current-pparams.cbor | the result of `GetCurrentPParams` in era 7, 4098 bytes, sha256 `65b002d6..`, without the `MsgResult` and hard fork wrappers |
| leios-rc-2026w49-local-state-query/protocol-parameters.json | the output of `cardano-cli dijkstra query protocol-parameters --testnet-magic 164` 11.7.0.0, sha256 `beaba850..` |
