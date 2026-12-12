# Leios rc-2026w49 wire fixtures

Mini protocol messages captured between a pallas-network2 client and a relay of
the public Leios testnet, each file the CBOR of one message exactly as it
crossed the wire, with no mux header.

| | |
| --- | --- |
| node release | ouroboros-leios `rc-2026w49`, cardano-node rev `2d43d1c5`, ouroboros-network `7732e7ec`, ouroboros-consensus `d6856cd1` |
| network | network magic 164 |
| relay | `leios3-rel-c-1.play.dev.cardano.org:3001` |
| capture | tcpdump of the client's connection, 2026-12-07 |
| leios-fetch capture | tcpdump of the client's connection to `leios-node.play.dev.cardano.org:3001` (52.29.179.71), 2026-12-11, the client asking for transactions 0, 1, 2, 63, 64 and 1348 of an endorser block holding 1349 |
| schema | `leios-fetch.cddl` is the leios-fetch CDDL of ouroboros-consensus `d6856cd1`, with a header naming its source |

| file | protocol | sent | message |
| --- | --- | --- | --- |
| handshake-propose.cbor | 0 | client to relay as initiator | `[0, {11..16: [164, true, 0, false]}]`, which the relay accepted at version 16 before serving a leios-fetch endorser block on the same connection |
| fetch-block.cbor | 19 | relay to client as responder | `[2, 24(eb)]`, the endorser block at slot 765082 whose hash is `0d7ef006..`, 1349 references |
| fetch-block-txs-request.cbor | 19 | client to relay as initiator | `[3, [765082, 0d7ef006..], bitmaps]`, windows 0, 1 and 21 each an eight byte string, naming transactions 0, 1, 2, 63, 64 and 1348 |
| fetch-block-txs.cbor | 19 | relay to client as responder | `[4, txs]`, those six transactions in that order, each hashing to its reference in the endorser block |

## Protocol parameters of epoch 39

The local state query reply of a node of the same release and the view
cardano-cli printed of the same parameters, both read on 2026-12-12 at the
point of block 40696, slot 850719, hash `9b892385..`, in epoch 39.

| file | what |
| --- | --- |
| get-current-pparams.cbor | the result of `GetCurrentPParams` in era 7, 4098 bytes, sha256 `65b002d6..`, without the `MsgResult` and hard fork wrappers |
| protocol-parameters.json | the output of `cardano-cli dijkstra query protocol-parameters --testnet-magic 164` 11.7.0.0, sha256 `beaba850..` |
