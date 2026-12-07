# Dijkstra block fixtures

Real blocks from the Musashi testnet, as lowercase hex of the block exactly as
the node stored it, wrapper and all, no trailing newline.

| | |
| --- | --- |
| network | Musashi, network magic 164 |
| node release | ouroboros-leios `prototype-2026w36` |
| ledger commit | `1587f21a7d1306dc590c2749a5c66232ef66aad0` |
| shelley genesis hash | `1944510a4fd91415444285231058f6f6ff0f6f3ff3d0356c76c00c5a77f29567` |
| chain start | 2026-09-07T00:00:00Z, slot length 1, epoch length 21600 |
| Conway to Dijkstra | last Conway block 4254 at slot 86373, first Dijkstra block 4255 at slot 86463 |

The blocks were read out of the immutable chunks of a relay's chain database
(`https://leios1-rel-a-1.play.dev.cardano.org/leios.full.tar.zst`) with
pallas-hardano's chunk reader. Each hash is blake2b-256 of the header CBOR and
was checked against the header hash in the node's own secondary index, together
with the block's CRC32 and the header's offset and size.

| file | chunk/index | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| conway5.block | 00079/39 | 86373 | 4254 | `802112126cc600a6afc5193a0150aafd9f6563bec28207df7e6c20cc62e95f8e` | 862 | 7 | 0 | the last block before the fork, a Conway body under a twelve element header body |
| dijkstra1.block | 00080/0 | 86463 | 4255 | `d0c2a26a0192baf397b75cd38137987d82036c269089362842888279f3e19daf` | 862 | 8 | 0 | the first Dijkstra block, no transactions |
| dijkstra2.block | 00080/22 | 86855 | 4277 | `adb23531ebb61891912e6a4bdabcbaaa053223d2de342eedbaa9b6af4fb526f3` | 1689 | 8 | 1 | the first certificate |
| dijkstra3.block | 00264/18 | 285530 | 14094 | `294b3df1e6758e6f17f2b5a09ed469c6ec37c2db4d274264c8ee5edabe31229a` | 1064 | 8 | 1 | a plain transfer, the smallest block with a transaction |
| dijkstra4.block | 00268/0 | 289441 | 14212 | `f8926da4333a3ce5fdb7b60a00d80eb23da0823c6962f06abfdee149b59dae41` | 1827 | 8 | 1 | the first auxiliary data |
| dijkstra5.block | 00277/8 | 299514 | 14534 | `7b7c9f48ac331106e9f9ef03856090bc6275f09fca5bb4c789068d04c54b079a` | 2269 | 8 | 3 | three transactions |
| dijkstra6.block | 00270/0 | 291625 | 14278 | `dec1d7087ff0191191fd3bac1559ae1b9c40b93ad33ec9cfba1f2e4722019a23` | 3483 | 8 | 4 | four transactions with five certificates between them |
| dijkstra7.block | 00288/0 | 311104 | 14936 | `920a4883bf663cd3640af8ee87292edd391ff9b99debef2ba556f2f8e9d5761d` | 1232 | 8 | 1 | a one transaction block from a later chunk |
| dijkstra8.block | 00344/8 | 371723 | 17403 | `33a48eee693522320891dd4d1da8ee33c288c854eb25337802dbc4c912571d07` | 962 | 8 | 0 | the first Leios certificate, with an announcement |
| dijkstra9.block | 00346/20 | 374306 | 17512 | `112495349409ccaa7a57e810aa59b014337612438a3e07cd5ce1bb3126dfbbea` | 925 | 8 | 0 | a Leios certificate without an announcement |
| dijkstra10.block | 00341/23 | 369030 | 17297 | `917c72dcd2d2222df5cc82fcebea55c4f9135e5f1491afd66d79d48d52e42f60` | 3373 | 8 | 7 | body key 3, map and array outputs, certificates, auxiliary data, a bare set |
| dijkstra11.block | 00327/33 | 354033 | 16808 | `e45c1dc810ddfb36ffb9647eaf08861b4611fb4e872a227c00337dddf2680b8c` | 1088 | 8 | 1 | the smallest map form output |
| dijkstra12.block | 00352/29 | 380643 | 17794 | `3e0e56a9af0cb26e0641747ca835874135d02d35a29820a5e4de6beb37c17914` | 5689 | 8 | 24 | the smallest indefinite length container |
| dijkstra13.block | 00278/24 | 301082 | 14594 | `cf522686b27e452b3e261904058c7e323f3723e2f5c629e5a7542579b59474b4` | 1274 | 8 | 1 | certificate tag 9, vote delegation |
| dijkstra14.block | 00574/21 | 620349 | 28687 | `9b481f4b4fa46de9a1bde085570b5fc9d90f161f99bde7f63bfe4ed20dbc37bf` | 1734 | 8 | 1 | a transaction body writing its certificate set as a bare array rather than under tag 258 |
| dijkstra15.block | 00344/11 | 371916 | 17406 | `0db84efa0259153a240cecacd0f9e52f942d40f96b132ebd0d5b3526e19b3a7b` | 964 | 8 | 0 | an announced endorser block size of 71103, which needs the five byte uint |

The `tag` column is the block wrapper tag. A Dijkstra header arriving on its
own over chainsync carries envelope tag 7 rather than the wrapper tag 8, and
that number was observed on a node rather than read from any file here.

What each fixture's transactions carry. Every other key and shape the era
models is exercised by no fixture and is modelled from the CDDL alone.

| file | body keys | witness keys | outputs | certificate tags | set arms | indefinite | leios certificate | announcement |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| dijkstra2.block | 0, 1, 2, 4 | 0 | array | 3 | tagged | 0 | nil | nil |
| dijkstra3.block | 0, 1, 2 | 0 | array | none | tagged | 0 | nil | nil |
| dijkstra4.block | 0, 1, 2, 4, 7 | 0 | array | 3, 7 | tagged | 0 | nil | nil |
| dijkstra5.block | 0, 1, 2, 4, 7 | 0 | array | 3, 7 | tagged | 0 | nil | nil |
| dijkstra6.block | 0, 1, 2, 4, 7 | 0 | array | 2, 3, 7 | tagged | 0 | nil | nil |
| dijkstra7.block | 0, 1, 2, 4 | 0 | array | 2 | tagged | 0 | nil | nil |
| dijkstra8.block | none | none | none | none | none | 0 | present | present |
| dijkstra9.block | none | none | none | none | none | 0 | present | nil |
| dijkstra10.block | 0, 1, 2, 3, 4, 7 | 0 | map, array | 3, 7 | tagged, bare | 0 | nil | nil |
| dijkstra11.block | 0, 1, 2 | 0 | map | none | bare | 0 | nil | nil |
| dijkstra12.block | 0, 1, 2 | 0 | array | none | tagged | 1 | nil | nil |
| dijkstra13.block | 0, 1, 2, 4 | 0 | array | 7, 9 | tagged | 0 | nil | nil |
| dijkstra14.block | 0, 1, 2, 3, 4 | 0 | map | 3 | bare | 0 | nil | nil |
| dijkstra15.block | none | none | none | none | none | 0 | present | present |
| dijkstra-rc-2026w42-7.block | 0, 1, 2 | 0 | map, array | none | tagged | 1 | nil | nil |
| dijkstra-rc-2026w42-11.block | none | none | none | none | none | 0 | present | nil |

## A certifying block from local ChainSync

`dijkstra-rc-2026w45-23123.block` is lowercase hex of one block as the Musashi
node's local ChainSync sent it on 2026-11-17, the tag 24 payload of
`MsgRollForward` (wrapper and block), no trailing newline. The node runs the
ouroboros-leios `rc-2026w45` image, network magic 164, and its consensus pin
`1f2984cc9726f3c9f33a9e92298a6b3ce1237d88` sends a certifying block with the
certified endorser block's transactions spliced into its body
(`inlineCertifiedEbTxs` in `Ouroboros/Consensus/MiniProtocol/ChainSync/Server.hs`).
The header is the one on chain, so its `block_body_size` of 73 and its
`block_body_hash` describe the stored body, which held no transactions.

| file | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- |
| dijkstra-rc-2026w45-23123.block | 501373 | 23123 | `1cb41ea9a58a86f7c19740b8f0a94c54ac02dd0ca60d74ee02802cc598fd0eff` | 7784 | 8 | 13 | a Leios certificate with its endorser block's thirteen transactions in a definite length list |

The hash, transaction hashes and certificate signers were read with Python's
`cbor2` and `hashlib` rather than with pallas.

## Endorser block bodies

Three files are endorser block bodies, each the `endorser_block` map from
transaction hash to transaction size in bytes, as leios-fetch delivered it,
written as lowercase hex with no trailing newline. Each body's blake2b-256 and
length are the `eb_hash` and `eb_size` of the `eb_announcement` in the header of
the block named beside it.

`dijkstra-17402.ebbody` was fetched on 2026-09-22 over leios-fetch from a node
of the chain above, cardano-node `afa091b4af2795d1d9c46e59145ed16127760f7b`, at
the point of the announcing slot and the announced hash. Block 17402 (chunk and
index 00344/7) announces it and `dijkstra8.block` certifies it.

`dijkstra-eb1.ebbody` and `dijkstra-eb2.ebbody` come from an earlier Musashi
chain, with network magic 164 like the chain above, under node release
`prototype-2026w35`, whose node pins cardano-ledger
`f3104f00f9819ba94de119c38bc3e0109982821f`. They were pulled over leios-fetch
from that chain's relay.
Their announcing headers were cut from the same chain's immutable database, at
chunk and index 00397/47 and 00368/27, and each header hash equals what that
node's own secondary index records for the block.

The counts, first keys and first sizes were read with a standalone CBOR walker
and Python's `hashlib.blake2b` rather than with pallas.

| file | announced at slot | announcing block | announcing header hash | bytes | blake2b-256 | transactions | first key | first size | why |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| dijkstra-eb1.ebbody | 429789 | 21507 | `abba50f39b31ca7ed67ebe72f588668073a66090a33504a76d9abbc1d6a9d3b5` | 37 | `f753a2b1e556780d36961a1cde7ba05ea3ff9a58047b03385d5242b5c4610b5c` | 1 | `a69f9fc581e5914a101a3e619f5ce64b6bce76721fd5eed0cbad0e0f6d411cc5` | 229 | the smallest body, one transaction |
| dijkstra-eb2.ebbody | 397855 | 19847 | `779e95c2816db83f41528b1b8260034f68c8f817c4f32edadc05de0fc16f22fb` | 1082 | `8f21f4531c3d5e6cf6939821221d01bc6c4f33c6470de4b1a852dd99ea19883d` | 30 | `455a00b521f35f2c0a6ff0a59296c3316de6219af206c13d2e95870f66541fec` | 200 | thirty transactions whose keys are not in sorted order |
| dijkstra-17402.ebbody | 371680 | 17402 | `b0e696b02f5c527b43eabf2149b71c7f9579b4e2db1dbe0c04fe67881cdb8aa9` | 8786 | `29694e6d204e586f170a1f4f75da3703cb86289d08e7eaea2def826a6dcd7e90` | 244 | `2bc50f5b4942ca304e39e7cd7f1c4261d85437ea5464b2d1a623f47790254a3d` | 201 | the body `dijkstra8.block` certifies, 244 transactions with keys not in sorted order |

`pallas-primitives` decodes and re-encodes each body, and `pallas-traverse`
asserts the blake2b-256 of `dijkstra-17402.ebbody`.

## Transactions cut from the chain

One file here is a single transaction rather than a whole block, read from the
chain in the same way the blocks above were, and not hand built.

| file | slot | block | transaction | what it carries |
| --- | --- | --- | --- | --- |
| `dijkstra-subtx.tx` | 853600 | `0c88b1e221beb608ed37dcfabed93a4a4e8f1ea0ec96f2d93b84c04816d5ddb4` | `74e2116ca6e0c809f156aa062a9d4ee8b156322618846f1bdea5d9ad7a206a12` | body keys 0, 1, 2, 13, 18, 23, where key 23 is `sub_transactions` and holds one sub transaction whose own body carries keys 0, 1, 11, 14, 18, so the file exercises `guards` at key 14 inside a sub transaction body |

The file is the transaction as it sat in the block, 728 bytes in the four
element `block_transaction` form, written as lowercase hex with no trailing
newline. Blake2b-256 over the body alone gives the transaction hash in the
table, and `pallas-traverse` asserts that.

## Transactions with indefinite length byte strings

Two transactions that write byte strings in the indefinite length form, from
the chain with the network magic and shelley genesis hash above, read from a
node running ouroboros-leios `prototype-2026w40a`. Each file is the three
element mempool form (body, witness set, auxiliary data), written as lowercase
hex with no trailing newline. Blake2b-256 over the body alone gives the
transaction hash in the table, and `pallas-primitives` asserts that.

| file | transaction | bytes | indefinite byte strings in the body | where | source |
| --- | --- | --- | --- | --- | --- |
| `dijkstra-indef-bytes1.tx` | `943a88c97f86522b2cda39d1d6bd076ea51a696e5ad41c41e4c6d38ce8f7dd50` | 751 | 11 | an input id, an output address, a guard key hash, a reference input id, two account keys, and in the sub transaction an input id, an output address, a guard key hash and two account keys | transaction index 137 of the ranking block at slot 3438997, `5b7dd1bd0349ff307d8fb13b826de4d8ab83ee7e41feb0d8d1c16cb0c208ee0f`, without its validity flag |
| `dijkstra-indef-bytes2.tx` | `b026c42a9cf28aff7ce8624487f4d2b8f45df93454ac0ea2842408c1673cce5c` | 646 | 7 | an input id, two output addresses, a reference input id, and in the sub transaction an input id and two output addresses | transaction index 4825 of endorser block `4e4706aa2d7ad04581588af6efc4065f151bbe2e283f7b806c6661121b730dc4`, from the node's endorser block database |

## Transactions with PlutusV4 witness scripts

Two files are transactions cut from block 8 of a local network run from the
`ghcr.io/input-output-hk/ouroboros-leios/cardano-node-testnet:rc-2026w42` image
(cardano-node 11.2.0.164, network magic 164, every hard fork at epoch 0), at
slot 353, header hash
`f1524fe85164dbf31cc26f019a751e5598e439c1f67a35c59ca8e4f2f126767b`. Each is the
transaction bytes exactly as the block holds them, in the four element `block_transaction`
form, written as lowercase hex with no trailing newline.

| file | index in block | transaction | bytes | witness keys | what it carries |
| --- | --- | --- | --- | --- | --- |
| `dijkstra-v4-witness.tx` | 0 | `931a78483ed17437655db1ad49b1920f4cef45b3c48c165acd42e6759933d358` | 380 | 0, 5, 8 | a spend from a PlutusV4 script, with the script at witness key 8 |
| `dijkstra-v4-sub-witness.tx` | 1 | `a9e1e0c39a9d4536ad2cd75c6eac0aead02300adfb12e013147c21cdb8156ada` | 579 | 0 | two sub transactions, the first with witness key 0 and the second with keys 5 and 8, so the PlutusV4 script is only in a sub transaction |

The script at key 8 is `450101002499` in both. The spans, witness keys and
hashes were read with Python's `cbor2` and `hashlib` rather than with pallas.

## Transaction rejections

One file is a node's answer to a rejected submission, the `MsgRejectTx` message
of node-to-client local tx submission exactly as it came out of the node, as
lowercase hex with no trailing newline. It was captured on Musashi (network
magic 164) on 2026-11-10 at 15:05:56 UTC, from a `cardano-node` 11.2.0.164 built
from IntersectMBO/cardano-node `leios-prototype` at `7b8ca5a17` (cardano-ledger
`9df9f98cc`), with a `socat -x -v` proxy between a client and the node socket.
The client submitted the transaction tagged with era 6; the node answered for
era 7. That is the hard fork combinator at work: a transaction from another era
is re-encoded and decoded again as one of the ledger's current era, then
validated by that era's ledger, so the failures are Dijkstra's
(ouroboros-consensus `matchTx` in `Ouroboros/Consensus/HardFork/Combinator/InjectTxs.hs`,
commit `87f0fd0a3`).

| file | transaction | bytes | what it carries |
| --- | --- | --- | --- |
| `dijkstra-all-inputs-spent.reject` | `57afe39aa7272904411200f61189f1ac5a066f1cc7ccae5b847af592f6a87813` | 8 | `[2, [[7, [[3]]]]]`: `MsgRejectTx` for era 7 with a single `AllInputsAreSpent` mempool failure, every input of the transaction being already spent |

## Fixtures built rather than cut

Four files here are hand built CBOR, for shapes no block on this chain
reaches. Each is written by a builder in `pallas-traverse`, and a test there
asserts the file is byte for byte what that builder writes, so the file and
the builder cannot drift apart.

| file | what it is |
| --- | --- |
| `proposal-param-change-key0.hex` | a `proposal_procedure` whose parameter change sets key 0, a key every era since Shelley has |
| `proposal-param-change-key48.hex` | the same with key 48, `max_ref_script_size_per_endorser_block`, which only this era has |
| `dijkstra-proposal.tx` | a `block_transaction` carrying the key 48 proposal at body key 20 |
| `dijkstra-scripts.tx` | a `block_transaction` carrying a guard clause in its witness set, the same clause and a PlutusV4 script in its auxiliary data, and a PlutusV4 reference script on its output |

The two proposal files are read by `pallas-primitives` and by
`pallas-traverse`, and the two transaction files by `pallas-utxorpc`, so one
set of bytes serves every crate that needs the shape.

## A parameter change proposal

`dijkstra-param-change.tx` is transaction 0 of block 22625 at slot 488445,
header hash `89602eddedd1d817053e4f850c58bf663ffecf5a75d1e8d9911fd3999ee4a8a5`,
of a network whose nodes run the ouroboros-leios `rc-2026w42` release, with
network magic 164 and system start 2026-10-18. The block was fetched over
utxorpc `FetchBlock`, and blake2b-256 of its header gives the hash above. The
file is the transaction's 3072 bytes exactly as the block holds them, in the
four element `block_transaction` form, written as lowercase hex with no
trailing newline.

| transaction | body keys | witness keys | what it carries |
| --- | --- | --- | --- |
| `a1f781c4c4bb5c380fd0331cfc3ca3b4a3740491e274dcf8e58b0fe459a0d479` | 0, 1, 2, 11, 13, 16, 17, 20 | 0, 5, 7 | one proposal at body key 20, a parameter change setting keys 45 and 46 to 308000 and 2000000 under guardrail script `e3172285605e502bde008a7efe2b2eec516958b7bae911947a5c9373`, with a deposit of 100000000000 |

The keys, values and hashes were read with Python's `cbor2` and `hashlib`
rather than with pallas.

## rc-2026w42 blocks

Two blocks from a private devnet, as lowercase hex of the block exactly as the
node's volatile database stored it, wrapper and all, no trailing newline.

| | |
| --- | --- |
| node release | ouroboros-leios `rc-2026w42`, cardano-node 11.2.0.164 rev `2d6a2a66` |
| config | `demo/proto-devnet` of that tag (commit `49f7c4a2`), network magic 164, every hard fork at epoch 0 |
| ledger commit | `9df9f98cce86c5f2195142b2c02dd9b39dd9dc7c`, the ledger that node pins |

| file | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- |
| dijkstra-rc-2026w42-7.block | 245 | 7 | `0d88c2182f7b6f1c2796677109d918c430538bf6b4df11c1ebf29a94243a3cd6` | 5706 | 8 | 1 | a transaction paying 126 outputs in both forms |
| dijkstra-rc-2026w42-11.block | 413 | 11 | `f2fccd6e970425d1403101bc6553a4fb6a548a27d465fd29ae4c2ab11992b204` | 911 | 8 | 0 | a Leios certificate without an announcement |

The Haskell ledger at that commit decoded each block with its Dijkstra block
decoder and read the hash above, the header version info as highest supported
major version 12 and software tag 0, block 7's one input as
`9786e790..f24f#0` and its first output as 100000000 lovelace to
`601597b3..85c5`, and block 11's certificate signers as `e0`.

## Dijkstranet blocks

Blocks from Dijkstranet, as lowercase hex of the block as block fetch served
it, wrapper and all, no trailing newline. Each header body has the ten field
Praos form.

| | |
| --- | --- |
| network | Dijkstranet, network magic 6 |
| node release | cardano-node 11.2.1, ouroboros-consensus 5.4.0.0 |
| ledger commit | `95b369053fd32422695a81fb7d5289d6dd35eee2` |
| peer | `dijkstra-node.play.dev.cardano.org:3001` |

| file | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- |
| dijkstranet-153913.block | 3178776 | 153913 | `3765872ae453542afb13ae96c731c6838edfbe8ae75fe313c762abaefc8ce211` | 1064 | 8 | 1 | body keys 0, 1, 2 |
| dijkstranet-83548.block | 1678252 | 83548 | `330f81d235c2a5ea7d2a681f8b0b015bac8e1b1779906725f2939769cd365dd2` | 1875 | 8 | 1 | body keys 0, 1, 2, 4 |
| dijkstranet-68330.block | 1369463 | 68330 | `b4ec9af31fcd284f3af54c18020ba8227bd81c0cbf36badc248d539a57b76d32` | 1210 | 8 | 1 | body keys 0 to 4 |
| dijkstranet-101801.block | 2059298 | 101801 | `18d6c6cacb5d6d482926b13045e6b9ebf7a1fc7399a69c9583e733c7e3105146` | 1703 | 8 | 1 | body keys 0 to 3, 18, 23, protocol version 12.69 |
| dijkstranet-101821.block | 2059668 | 101821 | `4c77c2ffa373c77e4e9330e86b1e0d3d76de2137b8ed35d5952740c01d0a84e1` | 1828 | 8 | 1 | body keys 0 to 5, 18, 23 |
| dijkstranet-66086.block | 1323424 | 66086 | `3ca025672aea5bbb68cc38eedb4c55a640c0e723b3c9eaf927bcd911b50fefd7` | 1109 | 8 | 1 | body keys 0 to 3, 25 |
| dijkstranet-66639.block | 1335119 | 66639 | `c3e155c67cd0bb2830e24818d5f4caa1e0385706d7f2eeccea6dccede162a6b6` | 1107 | 8 | 1 | body keys 0 to 3 |
| dijkstranet-67128.block | 1344216 | 67128 | `998efaf41f50d590f398192e6743e087acd644c5f26dca294a09bc6ae7836766` | 1275 | 8 | 1 | body keys 0 to 3, 5 |
| dijkstranet-100887.block | 2042594 | 100887 | `0a4cee04726609c227aa3eecca86262b002229d332d7ae1238ac0cad3b8ddd63` | 1253 | 8 | 1 | body keys 0, 1, 2, 23 |
| dijkstranet-100930.block | 2043430 | 100930 | `71048c26f77c44dd7edc5344364ee75fbab6cce3c4481646e9f5ae36d085d532` | 1103 | 8 | 1 | body keys 0, 1, 2, 25 |
| dijkstranet-100933.block | 2043462 | 100933 | `fb19d3b8563c307b4d9e9721f481434b7e0590a240cc0d2696953a968adc33ba` | 1204 | 8 | 1 | body keys 0, 1, 2, 5 |
| dijkstranet-101244.block | 2049504 | 101244 | `6cdc9f838a7b666a49ee2d7a775afe93a081ae0578577714f7fc6fee28bbf474` | 1213 | 8 | 1 | body keys 0, 1, 2, 9 |
| dijkstranet-101807.block | 2059395 | 101807 | `e34b2cffd4d15d8582fc2924fcc8369918da19d4c730b169ae79a0c45e91831a` | 1792 | 8 | 1 | body keys 0 to 4, 18, 23 |
| dijkstranet-101810.block | 2059493 | 101810 | `be5e06fe75dae3392e6a9c1d25cda513b1b91ea4241e4486f6171f7df7ad7074` | 1687 | 8 | 1 | body keys 0 to 3, 18, 23, 25 |
| dijkstranet-101816.block | 2059595 | 101816 | `d7c8f5fab5bd38c16f36e704901795c93bf4bf34e6fedf1a7b5870e2c98cf68f` | 1787 | 8 | 1 | body keys 0 to 3, 5, 18, 23 |
| dijkstranet-104912.block | 2121890 | 104912 | `0a6c6ddcc753782a7a1ee49e21fb744a86f6b552a662043ad06241dd76681634` | 2716 | 8 | 1 | body keys 0, 1, 2, 7, 9, auxiliary data |
| dijkstranet-105251.block | 2129615 | 105251 | `fcaedf7e2c6950a54a8d4a3857ec018414c37f8870c9d5ebc8c2522c7e0a369f` | 1533 | 8 | 1 | body keys 0, 1, 2, 23, sub transaction keys 0, 1, 14 |
| dijkstranet-108317.block | 2193044 | 108317 | `a446ce788b8af3428cf4d2f23f3461a21c65bcb8780cc467fae56a385fd5eeb5` | 1565 | 8 | 1 | body keys 0, 1, 2, 14, 23, sub transaction key 24 |
| dijkstranet-126727.block | 2562121 | 126727 | `6f89073e92c8703ebc7267660172ffe5c9399f53bd0b81ac6174f1a7cbce9a6d` | 2222 | 8 | 2 | two transactions |

Each hash is blake2b-256 of the header CBOR, and each transaction id the test
expects is blake2b-256 of the transaction body bytes, both read with a Python
CBOR reader rather than pallas.

## Musashi blocks with twelve field headers

Blocks from Musashi, as lowercase hex of the block as the Dolos utxorpc
`DumpHistory` call served it on 2026-12-07, wrapper and all, no trailing
newline. Each header body has the twelve field Leios form, and the four
blocks hold each pairing of the Leios certificate flag and the endorser block
announcement. A certifying block holds the certified endorser block's
transactions in its body.

| | |
| --- | --- |
| network | Musashi |
| node image | `ghcr.io/input-output-hk/ouroboros-leios/cardano-node-testnet@sha256:9f10c52796370fc5a0aaceb81d7ffe492d9ac371970c8ea33ecfba1bae2c16cd` |
| source | `u5c.musashi.sundae.fi:443` |

| file | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- |
| musashi-132627.block | 3000001 | 132627 | `b8f42e75f1b89b8c3e1cf3b14fd2eb16c8f13e8ec86c827fdd79d76bde8b0dfd` | 456303 | 8 | 1836 | a Leios certificate and an announcement |
| musashi-132631.block | 3000161 | 132631 | `fc4e980ea194f08fe93f785b08e534c67fc21bf1bad489d27bdbdecb2df0f785` | 88700 | 8 | 354 | an announcement without a certificate |
| musashi-132637.block | 3000301 | 132637 | `a0206349c89a18d4ff44d74a42b673bba0adfe76a1f0c064e3a585665ef097ed` | 11780 | 8 | 44 | neither a certificate nor an announcement |
| musashi-132645.block | 3000430 | 132645 | `74673cd47d41d8ab4c164f528c5f85e30f65eb4c3a1aac17dbc0c41126f757f5` | 1232010 | 8 | 4964 | a Leios certificate without an announcement |

Each hash is blake2b-256 of the whole header CBOR, read with a Python CBOR
reader rather than pallas.

## A guarding redeemer

`dijkstra-guarding-redeemer.tx` is a transaction whose witness set was
generated from the Dijkstra CDDL of cardano-ledger
`9df9f98cce86c5f2195142b2c02dd9b39dd9dc7c`, under a body with no inputs, no
outputs and a zero fee and with null auxiliary data, written as lowercase hex
with no trailing newline. The ledger at that commit decodes the transaction
and reads two redeemers from witness key 5.

| tag | purpose | index | memory | steps |
| --- | --- | --- | --- | --- |
| 3 | withdrawing | 2498742861 | 7394972775039390592 | 4455026327047478000 |
| 6 | guarding | 3723616606 | 7982482519345238718 | 8267307830042052150 |

The purposes, indexes and units are the ledger's own print of the decoded
witness set, and the tags were read from the bytes with a standalone CBOR
walker rather than with pallas.

## A sub transaction output whose datum is in the top witnesses

`dijkstra-sub-output-top-datum.tx` is a transaction the Haskell ledger at
cardano-ledger `9df9f98cce86c5f2195142b2c02dd9b39dd9dc7c` accepted at slot
5179681 in its Dijkstra test harness, which then serialised it, written as
lowercase hex with no trailing newline. Its one sub transaction pays an output
locked by a datum hash, and the datum is in the top level witness set only.
The ledger accepts that because, when the batch runs no PlutusV3 or older
script, the datums a transaction may supply include the output datum hashes
of its sub transactions.

| transaction | bytes | body keys | witness keys | what it carries |
| --- | --- | --- | --- | --- |
| `73d919b0eaa7e106454451d8cafe6c494cf835f717004d7170d112d71aa43e17` | 496 | 0, 1, 2, 11, 23 | 0, 4 | the datum `182b` (the integer 43) at witness key 4, and sub transaction `1d249f2fe86ccf907db1ef5d1ff1b1b125e16d5a3ccd36a12a0c4406cd6fd255`, with witness key 0 only, whose output 0 carries datum hash `45262f40ee42b0f71855608c466ff80dec3728859a2de93ef71e56d9105510a6` |

The keys and hashes were read with Python's `cbor2` and `hashlib` rather than
with pallas.

## Musashi blocks with the node's views of them

`musashi/` holds what the `pallas-utxorpc` tests compare the v1 mapping
against: blocks the Musashi node served, the views `cardano-cli` printed of
their transactions, and the node's protocol parameters.

`musashi/blocks/<block>.block` is lowercase hex of one block as the Musashi
node's local ChainSync sent it, wrapper and all, no trailing newline. A
certifying block holds the certified endorser block's transactions in its
body, as in the section on local ChainSync above. The first eight files were
captured by 2026-10-14 from the chain that started 2026-09-07, and the other
thirteen on 2026-11-30 from the chain that started 2026-10-18, both with
network magic 164. `4277.block` holds the same bytes as `dijkstra2.block`.

| file | slot | block | hash | bytes | tag | txs | why |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 4277.block | 86855 | 4277 | `adb23531ebb61891912e6a4bdabcbaaa053223d2de342eedbaa9b6af4fb526f3` | 1689 | 8 | 1 | a pool registration with a BLS key |
| 104949.block | 2319629 | 104949 | `2881b7679d271cb356eac1c801006c39eb1de00bdb28eeaa6ad2e8198fe96c98` | 389710 | 8 | 1934 | a Leios certificate with its endorser block's transactions, a direct deposit |
| 104960.block | 2319827 | 104960 | `60fddae67a1b4caa11318f6a3314c8ffb51dda7d903a691dd07f0023a48c3a7e` | 88565 | 8 | 435 | a sub transaction, body keys 26 and 27 |
| 104966.block | 2320013 | 104966 | `de611615f406d2dfa36a112c8e6ecff32b641e9227e8f69709386f9a94bfa14e` | 36906 | 8 | 178 | a sub transaction, body keys 26 and 27 |
| 105475.block | 2330241 | 105475 | `f5136c001ce2dc3e8ed8ae9d2189bb5073191eb529af73b988d4a78304cba8f4` | 1350 | 8 | 1 | a failed transaction with a sub transaction |
| 105486.block | 2330429 | 105486 | `8435197579c423f8278d627040c6eabef0fc40ae1ef229a3920c982c9e910589` | 1350 | 8 | 1 | a failed transaction with a sub transaction |
| 106412.block | 2351256 | 106412 | `58ab42cd216d45828856415675992558c159abf9c269f48a9b3c512e60ba0857` | 1512 | 8 | 2 | guards at body key 14, a guard native script, a guarding redeemer |
| 112090.block | 2489365 | 112090 | `f203240d7c0597cca8eac9c5a1af94e679854ecd2cb1181af1b5cece9ac30db4` | 1440 | 8 | 1 | required top level guards at body key 24 |
| 142022.block | 3197775 | 142022 | `c634ff1fa6518658032f9475fcfff98c70c642f36395d6e12ed02904db336e63` | 89612 | 8 | 79 | body locations no earlier block holds |
| 142088.block | 3199473 | 142088 | `2ed67a086acaec7c3b8a947643f854e1041baccc274e95c0d5ba63aef1ddd6f8` | 570128 | 8 | 438 | a Leios certificate with its endorser block's transactions |
| 168526.block | 3770196 | 168526 | `af6b3f3bebe6e84fe6751d6ba76eceaa944948bb75f0e1351cc83fb82f386dad` | 2102 | 8 | 1 | a transaction with a node view |
| 168529.block | 3770234 | 168529 | `b891c5938ab9f252b98e54ed783559bd9bddf6f18bfc330ad834f2536ae7e940` | 1988 | 8 | 1 | a transaction with a node view |
| 168530.block | 3770310 | 168530 | `edcf7335e893ee877fc38c34af6689e9dfa8f20cb7516249ad41ebf8d29c6221` | 1546 | 8 | 1 | a transaction with a node view |
| 168534.block | 3770369 | 168534 | `3a03e303f6509b88a3dacbc12e4086099802d1414bb00b497345ce0fe0cd6b7e` | 1644 | 8 | 1 | a transaction with a node view |
| 168535.block | 3770391 | 168535 | `3a199892ed9ad70bbe479d0e05e62efeeee9d91f76381453c25eb7f208705c9e` | 1261 | 8 | 1 | a transaction with a node view |
| 168545.block | 3770649 | 168545 | `834eb36643ce32f7dd691f5433095cd1bf8c214adc835e40dbf658532865f2dc` | 1160 | 8 | 1 | a transaction with a node view |
| 168564.block | 3771074 | 168564 | `e33eaf0a0f7e912cbcff118844c086ab3721f0801466ef549897cbf51ec85e0f` | 1297 | 8 | 1 | a transaction with a node view |
| 168596.block | 3771653 | 168596 | `79166525039d1ae8a148dec781115df91ba2f46288dd25780c3edb9ecc4d3b73` | 1386 | 8 | 1 | a transaction with a node view |
| 169151.block | 3783186 | 169151 | `b067772cdb2aa4c5911c70f3c909c5f4e89028243aec7c9f04a071b08da0ab2e` | 2581 | 8 | 1 | a transaction with two sub transactions |
| 169154.block | 3783307 | 169154 | `0494b33b332aa03f380ae6e7040bb241b7d1eb39754bac3632df938ff56b7055` | 1520 | 8 | 1 | a sub transaction with certificates |
| 169156.block | 3783363 | 169156 | `dda1120c4b0d4446f717966e5e3140e628fd4e3847d3d683f921cd8726dbb782` | 1635 | 8 | 1 | a sub transaction with a withdrawal |

`musashi/views/<transaction>.json` is what `cardano-cli debug transaction view
--output-json` printed of the transaction its file is named for. Eleven name
transactions of the blocks above and were printed by cardano-cli 11.3.1.0.

`musashi/transactions/<transaction>.tx` is lowercase hex of an unsigned
Dijkstra transaction built offline with `cardano-cli dijkstra governance
action` and `transaction build-raw` from fixed hashes, keys and inputs, so a
second build writes the same bytes. The two are `ed4ef274...`, which proposes
every governance action kind with every optional field, and `d781151a...`,
which proposes them with none, and each has a view beside the eleven.

`musashi/protocol-parameters.json` is `cardano-cli dijkstra query
protocol-parameters --output-json` from the chain that started 2026-09-07.

Each hash is blake2b-256 of the header CBOR, and the transaction counts were
read with Python's `cbor2` and `hashlib` rather than with pallas.

## A Leios header from the consensus golden tests

The hashes in the tables above are the ones the nodes of those chains
recorded, blake2b-256 of the whole header. From cardano-ledger
`7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f` (`SafeToHash` of `Header` in
`libs/cardano-protocol/src/Cardano/Protocol/Leios/BlockHeader.hs`) and
ouroboros-consensus `d6856cd1ef9bf303cd73798f5aff6032f555c5d6`
(`pHeaderHash` of `Praos2`), the hash of a
header whose body has the Leios form of twelve fields is blake2b-256 of the
header body's bytes followed by the KES signature's bytes, without the CBOR
byte string head. A header body of the Praos form of ten fields is still
hashed whole.

`dijkstra-golden.header` is lowercase hex of the header in
`ouroboros-consensus-cardano/golden/cardano/CardanoNodeToNodeVersion2/Header_Dijkstra`
at that consensus commit, the 887 bytes inside its tag 24, no trailing newline.
`dijkstra-praos-golden.header` is the same file at ouroboros-consensus
`8307d87dc864faf889a5d6bd5d5536c85fa8aa9e`, the 849 bytes inside its tag 24.
The expected hash of each is the one in
`QueryVersion3/CardanoNodeToClientVersion19/Result_Dijkstra_LedgerTip` at the
same commit.

| file | body fields | hash by the whole header | hash by body and signature | LedgerTip |
| --- | --- | --- | --- | --- |
| dijkstra-golden.header | 12 | `a5732680ed1e4a3c686b0fad2c87c0025981a78d15498d84618cd110d73c9b24` | `95c6f1306a2559458c6ebd40da8b953dcad76c624bf645ef5c82002ca7d68928` | body and signature |
| dijkstra-praos-golden.header | 10 | `31ef52be348085ae4d2d4b1042b46d2bb89305770c386b89c578ee457d5b986d` | `b8b018e0c12340578df632414ba5b57ba30028048bb4259bbc139d53fcac5d59` | whole header |

The tests expect the body and signature hash for every Leios form header of
the tables above, read with Python's `hashlib` rather than with pallas.
