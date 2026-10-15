#!/usr/bin/env python3
"""Write one fixture per record from a ledger conformance corpus and its mutation corpus.

Usage: extract.py CORPUS.jsonl.gz MUTATIONS.jsonl.gz OUT_DIR
"""
import gzip
import json
import sys
from pathlib import Path

RECORDS = [
    4, 80, 84, 808, 810, 812, 818, 964, 1013, 1015, 1023, 1033, 1039, 1047, 1054, 1057, 1059,
    1063, 1065, 1067, 1074, 1078, 1084, 1092, 1141, 1142, 1145, 1149, 1154, 1159, 1163,
    1168, 1171, 1175, 1179, 1185, 1207, 1218, 1225, 1251, 1260, 1508, 1511, 1513, 1516,
    1519, 1524, 1526, 1528, 1574, 1578, 1581, 1586, 1945, 2305, 2310,
]

MUTATIONS = [9237]

TESTNET_KEY, TESTNET_SCRIPT = 0xE0, 0xF0


def reward_account(credential):
    """The testnet reward account bytes of a credential the ledger writes as `keyHash` or `scriptHash`."""
    [(kind, digest)] = credential.items()
    header = {"keyHash": TESTNET_KEY, "scriptHash": TESTNET_SCRIPT}[kind]
    return f"{header:02x}{digest}"


def params(vrf, bls_key, pledge, cost, margin, account, owners, relays, metadata):
    """Pool parameters in the fixture's form, failing on a field the fixture cannot hold."""
    assert isinstance(margin, int) and 0 <= margin <= 1, margin
    assert relays == [] and metadata is None, (relays, metadata)
    return {
        "vrf": vrf,
        "bls_key": bls_key,
        "pledge": pledge,
        "cost": cost,
        "margin": [margin, 1],
        "reward_account": reward_account(account),
        "owners": sorted(owners),
        "relays": relays,
        "metadata": metadata,
    }


def pools(pstate):
    """The active and future parameters of each registered pool of a ledger pool state."""
    out = {}
    for operator, pool in sorted(pstate["stakePools"].items()):
        key = pool["spsBlsKey"]
        active = params(
            pool["spsVrf"], key and key["bksKey"], pool["spsPledge"], pool["spsCost"],
            pool["spsMargin"], pool["spsAccountId"], pool["spsOwners"], pool["spsRelays"],
            pool["spsMetadata"],
        )
        future = pstate["futureStakePoolParams"].get(operator)
        if future is not None:
            assert future["poolId"] == operator and future["accountAddress"]["network"] == "Testnet"
            key = future["blsKey"]
            future = params(
                future["vrf"], key and key["blsPubKey"], future["pledge"], future["cost"],
                future["margin"], future["accountAddress"]["credential"], future["owners"],
                future["relays"], future["metadata"],
            )
        out[operator] = {"active": active, "future": future, "retiring": operator in pstate["retiring"]}
    assert set(pstate["futureStakePoolParams"]) <= set(out)
    return out


def redeemers(record):
    """The purpose, sub transaction and ex units the ledger spent of each redeemer of a record."""
    levels = [(None, record["ex_units"])]
    levels += list(enumerate(record.get("sub_ex_units") or []))
    out = []
    for sub, rows in levels:
        for row in rows:
            evaluation = row["evaluation"]
            if "ran" in evaluation:
                mem, steps = evaluation["ran"]
                redeemer = {"purpose": row["purpose"], "mem": mem, "steps": steps}
            else:
                assert "failed" in evaluation, evaluation
                redeemer = {"purpose": row["purpose"], "failed": True}
            if sub is not None:
                redeemer["sub"] = sub
            out.append(redeemer)
    return out


def write(record, utxo, path, mutation=None):
    """Write the fixture of a record whose batch reads the UTxO set `utxo`."""
    tx = record["tx"]
    fixture = {
        "record": record["n"],
        "tx": tx,
        "utxos": sorted([i, o] for i, o in utxo.items() if i[6:] in tx),
        "parameters": {k: v for k, v in record["pparams"].items() if k != "costModels"},
        "outcome": sorted(record["outcome"]),
        "min_fee": record["min_fee"],
    }
    if mutation is not None:
        fixture["mutation"] = mutation
    pstate = record["certs_pre"]["pstate"]
    if pstate["stakePools"]:
        fixture["pools"] = pools(pstate)
        fixture["vrf_key_hashes"] = dict(sorted(pstate["vrfKeyHashes"].items()))
        fixture["bls_key_hashes"] = sorted(pstate["blsKeyHashes"])
    accepted = record["outcome"].get("accepted")
    if accepted and (fixture.get("pools") or accepted["certs_post"]["pstate"]["stakePools"]):
        fixture["bls_key_hashes_after"] = sorted(accepted["certs_post"]["pstate"]["blsKeyHashes"])
    runs = redeemers(record)
    if runs:
        fixture["plutus_v3"] = record["pparams"]["costModels"]["PlutusV3"]
        fixture["plutus_v4"] = record["pparams"]["costModels"]["PlutusV4"]
        fixture["redeemers"] = runs
    if "refused" in record["outcome"]:
        names = record["outcome"]["refused"]["failure_names"]
        fixture["failures"] = [path[-1] for path in names]
    path.write_text(json.dumps(fixture, indent=1) + "\n")


def main():
    corpus, mutations, out = sys.argv[1], sys.argv[2], Path(sys.argv[3])
    utxo = {}
    previous = None
    for line in gzip.open(corpus, "rt"):
        record = json.loads(line)
        if record["pre"] == "follows_prev":
            accepted = previous["outcome"].get("accepted") if previous else None
            if accepted:
                for spent in accepted["consumed"]:
                    utxo.pop(spent, None)
                utxo.update(dict(accepted["produced"]))
        else:
            utxo = dict(record["pre"]["fresh"])
        previous = record
        if record["n"] in RECORDS:
            write(record, utxo, out / f"{record['n']}.json")
    written = set()
    for line in gzip.open(mutations, "rt"):
        entry = json.loads(line)
        record = entry["record"]
        if record["n"] in MUTATIONS:
            write(record, dict(record["pre"]["fresh"]), out / f"mut{record['n']}.json", entry["mutation"])
            written.add(record["n"])
    assert written == set(MUTATIONS), written


if __name__ == "__main__":
    main()
