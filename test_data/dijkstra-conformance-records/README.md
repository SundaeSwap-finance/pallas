# Dijkstra conformance records

Records of a Dijkstra ledger conformance corpus and its mutation corpus, with the ledger's outcome for each.

- Pool registrations. The ledger accepted 4, which registers a pool with a BLS key,
  and 2305 and 2310, which register a pool at a cost below the minimum pool cost,
  in a sub transaction and at the top level, 2310 for a pool already registered. It refused 964, which registers a new pool with a BLS key whose proof of
  possession does not verify.
- BLS keys another pool holds. The ledger refused 1013, 1015, 1023, 1033, 1059, 1067,
  1074, 1078, 1084 and 1092, each registering a pool with a BLS key that another pool
  holds through its active or future parameters, 1092 while that pool is retiring. It
  accepted re-registrations with the pool's own active key in 1039 and 1063 and with
  its own future key in 1047, and new keys replacing a future key in 1054 and 1065.
  1057 registers a new pool with a new BLS key in a sub transaction.
- Pool owner witnesses. The ledger accepted 1142, 1145, 1149, 1154, 1159, 1163, 1168,
  1171, 1175 and 1179, and mutation 9237, which reorders the witnesses of 1154. Each
  holds a re-registration whose parameters other than the BLS key equal the latest
  ones, with no owner witness. It accepted 1141, a new pool its owners witness. It
  refused 1185, 1251 and 1260, which change the pledge, 1207, which registers the pool
  twice in one level, and 1218 and 1225, where an earlier sub transaction changes the
  parameters, each without owner witnesses.
- Reference scripts the batch's own outputs create. A native script is created by a
  top level output in 1508 and 1513, by a sub transaction output in 1511, 1516 and
  1519, and by the collateral return in 1524, and the ledger accepted each. It
  refused 1526 and 1528, which also carry that script as a witness. A PlutusV4
  script is created by a top level output in 1574 and 1586, by a sub transaction
  output in 1578, and by the collateral return in 1581, and each redeemer runs it.
- Reference scripts sub transactions read. A sub transaction reads one in 80 and
  1945, and two sub transactions read the same one in 84. The ledger refused 80 and
  84 for the size of the reference scripts and 1945 for its fee.
- Pledge leverage. A parameter change proposal sets the maximum pledge leverage to
  0 in 808, 1/100 in 810, 9999/10000 in 812 and 1 in 818. The ledger refused the
  first three and accepted 818.

Each fixture holds the transaction, the UTxO entries it reads, the protocol
parameters of the record without its cost models, the outcome, the minimum fee
the ledger computed, and for a refused record the name of each failure. A record
made with pools registered holds in `pools` the active and future parameters of
each by operator and whether it is retiring, in `vrf_key_hashes` the ledger's count
of each VRF key hash and in `bls_key_hashes` the ledger's BLS key hashes. An accepted
record with pools before or after it holds the ledger's BLS key hashes after it in
`bls_key_hashes_after`. A reward account is written for the test network. A record
whose redeemers run also holds the PlutusV3 and PlutusV4 cost models and, per
redeemer, the ex units the ledger spent or that its script failed, with `sub` naming
the sub transaction of a sub transaction redeemer. A mutation record names its
mutation in `mutation`.

Sources:

- `ic.jsonl.gz`, sha256 `be8e8f30940894ea85519525e0b45e40bfa1c5b5da2e12ea6838f7de4055d91d`,
  the ledger conformance corpus written by cardano-ledger
  `7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f`.
- `mut.jsonl.gz`, sha256 `ff4cf06e6b617a12cc273e672196eb7fb0d52ef0ffe6cdc4374a297efedaa964`,
  the mutation corpus written with it.

Regenerate with:

```
python3 -I extract.py ic.jsonl.gz mut.jsonl.gz .
```

`compressed-bls-keys.jsonl` holds the reference writer's validation records at
cardano-ledger `7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f` of the batches of 4,
1013, 1039 and 1057 in the four element form of a block transaction, each once as
recorded and once with the 192 byte BLS key of its pool registration written in its
96 byte compressed form, every other byte kept. Its first input is the batch of 4
signed again by the writer's signer, which the writer requires. The ledger refuses
each compressed key at decoding. The file is its own input, and the inputs come
from `compress_bls_keys.py`. Regenerate with the writer image of that commit (`sh
../reference-writer/writer-image.sh 7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f`):

```
python3 -I compress_bls_keys.py . > inputs.jsonl
docker run --rm -v "$PWD":/records:ro IMAGE validation /records/inputs.jsonl \
  | grep -v '"class":"generated ' > compressed-bls-keys.jsonl
```

| File | sha256 |
|---|---|
| 4.json | 9e9d13759bf4a81de2e03a16d25c7bbc2f77e9900e1b653a8c302e14cd292e63 |
| 80.json | ef2b3ef82e708e27ad726e748fe49de9503f00ca10659ebe7b2462ea55b0dd2c |
| 84.json | c79d009c6b09993c1ec0235489bf3b3103738f9bf8e81f19624e2cc0f80f72ed |
| 808.json | 32324d1b0f697f7bdf34c08e3ceff5b5ffe38b555456d7665e5c5fa0743f5dbd |
| 810.json | 635da05a2d13d6e0a54a7c139681c1f94ce58c09e555d9b8d25fe97f19f409d0 |
| 812.json | ccf45b3d18a7c2fffa6e93fc2e3e8f0acef4bd132c9f8e626634433df56c9c24 |
| 818.json | 38741526afc6dab772d3750d72f772b9855956242f35ce918eb224830b66e445 |
| 964.json | 51c3ff93e64c5d98aa8ca3e3adbf2619d733548511cf9249a44eb355148950f0 |
| 1013.json | c0bd365ff2518f80f917d615f9f525fd1bdd4e4180870a13732ca30da8c8cb31 |
| 1015.json | 8c5279b4380dd92bbdaa9baa3507982c23f06565ee7fc17ca1de062dd78642d0 |
| 1023.json | 13f10e298f8164d0929ef0c8b00d44e182ef6832eeb63b22b0c847d0514b409c |
| 1033.json | b81a041d0e82be4440d574067328901d253866cec7a2b80d9702d797cb2f9b3a |
| 1039.json | 3f1fd5d1ea1e913e4e9fa64ec3bcee8a59b951fbb9151fca3a371fd2a7585a74 |
| 1047.json | f0978fabd6e0403f1eb3f3e40afe25ddfcf0bc0b076f2ed2385ec164dd997e6d |
| 1054.json | b7a55e79cdd09fddfe61b0399812e590a232c2637a537ce2c4ad866da88b6282 |
| 1057.json | 413db017cf8ca8a306605f2a6819ad8a1ff2196cd16a646f6844ad1f24cf25d0 |
| 1059.json | 4101bf074989acfa776c7e9a4673b13b9e867b8aa3b787b54273fe2a16db4a73 |
| 1063.json | f6a8d216a4638f1a6f6740da42803b3a6eb67b32619a41ede74ab95250c5c08f |
| 1065.json | b529b2edb7faeae1ff8dd3b1e09cb65e41b9ec2239e4d6ecddc9c2aa28333e8e |
| 1067.json | 1b5644b8d48f5c159d298215dac8042fba406acaaa22d8eef2efe2e2aa45be64 |
| 1074.json | d695db18046bf871f19cf4f29e24ec361b157e762446bdfca32c9132e1c7a658 |
| 1078.json | 13eb9f0593126635f78758617bd3718fe809ef1a6b0b7dd37b4c098876f94bdc |
| 1084.json | 239eb23e0428a5ee8a75d002f94cf1e90fc5b1d2bc6aeb2034ca4fa64de59b9d |
| 1092.json | 6594547d440ade76f0b90159b76babff199032d5575df0087593d60992e1e8bc |
| 1141.json | c5be819cef0eacbce51670bb316d4e22c6161c1ad3ae5ea23d6a66f94de17bb1 |
| 1142.json | d8e4b46e4c9ad707efb4dcaebe460c687e70c79d423749fa67215e9acce3df75 |
| 1145.json | 62d112567101be4ef2754fa3dd305a977a520e450468960031eda4fa4bf62788 |
| 1149.json | 37ec38e47ddee7fc08c7aa7d067c63a541b8c3f48cdb6b362b30b847498602d4 |
| 1154.json | 5659f6fc484892fc932d76c3217eb6a40b6aae3e5e1f92ec162515c183654ca1 |
| 1159.json | 023cd2a36fb1659e0d2f834c9fc706fbc11a32dae21e4e71e7e6d6567631f77a |
| 1163.json | 9237fab5d5cc62e79eb3053568226436b4c99753a2db56b926d575f71b4254ad |
| 1168.json | 081b27e52b32496cc13dc23c64d497ee65cae8fd623dbc450443d75490d417dd |
| 1171.json | 52615f126773c80a836b6e284778b37cf23e4c0ff23f0cc5ec6d1218c7ba7312 |
| 1175.json | a0275cdfbddcb8c118d4daba440d20f65c7742abd5ed4145e6ad073f1ad8c254 |
| 1179.json | f25209ffd9d146f91633d01820026fbcf465754bc1934c552165b2115ebc7e9d |
| 1185.json | 40cb36bb53a441966104b86b324e60424d4ad289682de795a9eac32178e5c264 |
| 1207.json | 53f333e26e0361d722ef72cf3849e3cf3025dd32a65cfe4ed1b10397b877de1e |
| 1218.json | 9707fb0010f2eedc7f325bc4bc96a091ffe9b97d8435809365dc7f4f566b81e6 |
| 1225.json | 0a9e76a9457beb1faa833c908f5be1d14a092b6fa80a0501721d13c98a873172 |
| 1251.json | 34bc9c1c2ac729ac9636c12d85ede3e1dc618e437f10e0ad83ec959a3c177f12 |
| 1260.json | 2b94bf7ece91b0ae4e6ada2d068b3b2b8bb612fe9e89c00262b724b96102d34e |
| 1508.json | a87b6cf73fb73a1ece6f6290d26e3fd979a26c981c931a6fdf7b276c53f45677 |
| 1511.json | 962f6f501dd7e18e7d7d4562612cd2f0ed0de5bd61ba2002933edfef1e2d4b57 |
| 1513.json | d06597452ba9412bac8286e2c63634f69965eea5c2d761ee0a948bbceb2240d1 |
| 1516.json | 9147928af4ddcc4525a71386388dd6a0d92eaeba4846e56ef266c0e64417a151 |
| 1519.json | 2e12659869f6a16f40a716adeaad1a94aff9b56c0861224e467684a011c71504 |
| 1524.json | d8ef9327f5fabdd2486ebe5e319d5e0f84ab834ba8345092696f93ddb9c23890 |
| 1526.json | b9947ad622dfdc874dc2aab67572c3862cf9cb0ecf444da22ea2795cb6433936 |
| 1528.json | d262d99652ef9d89bc069c50a29e540a6db15506c053cc0a70c2848ab8d564a0 |
| 1574.json | 71be0cf85544b1defcd3a4c4627ae369bcea6ad85893bad6dbddfcd706705559 |
| 1578.json | cecc7ff6d0f99d606da4f1c6f798f3c69820b5c1e5d15acb33e77107d5285e0e |
| 1581.json | 4fe1120846312c05c587f4743b0cf2a2b26e6956a2053ff6a38ac9969fa87b91 |
| 1586.json | 0e959f8e0be7b665a257d556003eb1cd27d3d7eeef1df23ea7bc09de10cfa2e5 |
| 1945.json | 05596200458a6b12224b0cd68a2a2c7ffb155425e04667225b823268eb60cb8c |
| 2305.json | f040f947ddbf32af863ead8bb747cef9b2c9a787774768ef6aa4e123892e182c |
| 2310.json | c00a2656a937a6b6c05c748b52bdd6b4e4a7a1e16d73cef354219b220a943938 |
| mut9237.json | 7a0fc786ad828e894b782cff6a43d10ef8c8581b628dbe325282955aeb3b76d1 |
| compressed-bls-keys.jsonl | bde8cebfa3a3e2ad610d86787dc867e17e6a70043f14237131a59f56d9a550f7 |
