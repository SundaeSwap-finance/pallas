# Dijkstra conformance records

Records of a Dijkstra ledger conformance corpus, with the ledger's outcome for each.

- Pool registrations. The ledger accepted 4, which registers a pool with a BLS key,
  and 2305 and 2310, which register a pool at a cost below the minimum pool cost,
  in a sub transaction and at the top level, 2310 for a pool already registered. It refused 964, which registers a new pool with a BLS key whose proof of
  possession does not verify.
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
made with pools registered holds their VRF key hashes by operator in `pools`. A record
whose redeemers run also holds the PlutusV4 cost model and, per redeemer, the ex
units the ledger spent, with `sub` naming the sub transaction of a sub
transaction redeemer.

Sources:

- `ic.jsonl.gz`, sha256 `be8e8f30940894ea85519525e0b45e40bfa1c5b5da2e12ea6838f7de4055d91d`,
  the ledger conformance corpus written by cardano-ledger
  `7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f`.

Regenerate with:

```
python3 -I extract.py ic.jsonl.gz .
```

| File | sha256 |
|---|---|
| 4.json | 5e6652a1bcfbf54eedc5c1a5f5bf3e2922bfbd26f821af3a85566d8dbf32cc88 |
| 80.json | ef2b3ef82e708e27ad726e748fe49de9503f00ca10659ebe7b2462ea55b0dd2c |
| 84.json | c79d009c6b09993c1ec0235489bf3b3103738f9bf8e81f19624e2cc0f80f72ed |
| 808.json | 32324d1b0f697f7bdf34c08e3ceff5b5ffe38b555456d7665e5c5fa0743f5dbd |
| 810.json | 635da05a2d13d6e0a54a7c139681c1f94ce58c09e555d9b8d25fe97f19f409d0 |
| 812.json | ccf45b3d18a7c2fffa6e93fc2e3e8f0acef4bd132c9f8e626634433df56c9c24 |
| 818.json | 38741526afc6dab772d3750d72f772b9855956242f35ce918eb224830b66e445 |
| 964.json | 51c3ff93e64c5d98aa8ca3e3adbf2619d733548511cf9249a44eb355148950f0 |
| 1508.json | a87b6cf73fb73a1ece6f6290d26e3fd979a26c981c931a6fdf7b276c53f45677 |
| 1511.json | 962f6f501dd7e18e7d7d4562612cd2f0ed0de5bd61ba2002933edfef1e2d4b57 |
| 1513.json | d06597452ba9412bac8286e2c63634f69965eea5c2d761ee0a948bbceb2240d1 |
| 1516.json | 9147928af4ddcc4525a71386388dd6a0d92eaeba4846e56ef266c0e64417a151 |
| 1519.json | 2e12659869f6a16f40a716adeaad1a94aff9b56c0861224e467684a011c71504 |
| 1524.json | d8ef9327f5fabdd2486ebe5e319d5e0f84ab834ba8345092696f93ddb9c23890 |
| 1526.json | b9947ad622dfdc874dc2aab67572c3862cf9cb0ecf444da22ea2795cb6433936 |
| 1528.json | d262d99652ef9d89bc069c50a29e540a6db15506c053cc0a70c2848ab8d564a0 |
| 1574.json | 7a659e694f02c1e17c50948bac14dcaacded6e413c15a161119579c085fed5bf |
| 1578.json | 6cc770cd937a435f35135c73169635884a350cd914e7ec9d9664819b25887a96 |
| 1581.json | a08ec0339309ebe3f798f9314fa7a1f85a383c6db3ba6c818540d55fd8e210cf |
| 1586.json | cbc59e9652d405ff755a70713c7873bbfb26ee5b7f8750f8888457321ec53227 |
| 1945.json | 05596200458a6b12224b0cd68a2a2c7ffb155425e04667225b823268eb60cb8c |
| 2305.json | ec7266c58649167b5f6a55142596f48ad775e83080cd7f874b49be7d9f0f18a3 |
| 2310.json | 8fe5812abfa4a1f52d6632813af8c05c3724b556b15d67e20fac47b2221557c2 |
