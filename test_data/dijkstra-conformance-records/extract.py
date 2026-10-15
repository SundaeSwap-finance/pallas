#!/usr/bin/env python3
"""Write one fixture per record from a ledger conformance corpus.

Usage: extract.py CORPUS.jsonl.gz OUT_DIR
"""
import gzip
import json
import sys
from pathlib import Path

RECORDS = [
    4, 80, 84, 808, 810, 812, 818, 964, 1508, 1511, 1513, 1516, 1519, 1524, 1526, 1528,
    1574, 1578, 1581, 1586, 1945, 2305, 2310,
]


def redeemers(record):
    """The purpose, sub transaction and ex units the ledger spent of each redeemer of a record."""
    levels = [(None, record["ex_units"])]
    levels += list(enumerate(record.get("sub_ex_units") or []))
    out = []
    for sub, rows in levels:
        for row in rows:
            mem, steps = row["evaluation"]["ran"]
            redeemer = {"purpose": row["purpose"], "mem": mem, "steps": steps}
            if sub is not None:
                redeemer["sub"] = sub
            out.append(redeemer)
    return out


def main():
    corpus, out = sys.argv[1], Path(sys.argv[2])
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
        if record["n"] not in RECORDS:
            continue
        tx = record["tx"]
        fixture = {
            "record": record["n"],
            "tx": tx,
            "utxos": sorted([i, o] for i, o in utxo.items() if i[6:] in tx),
            "parameters": {k: v for k, v in record["pparams"].items() if k != "costModels"},
            "outcome": sorted(record["outcome"]),
            "min_fee": record["min_fee"],
        }
        pools = record["certs_pre"]["pstate"]["stakePools"]
        if pools:
            fixture["pools"] = {operator: pool["spsVrf"] for operator, pool in sorted(pools.items())}
        runs = redeemers(record)
        if runs:
            fixture["plutus_v4"] = record["pparams"]["costModels"]["PlutusV4"]
            fixture["redeemers"] = runs
        if "refused" in record["outcome"]:
            names = record["outcome"]["refused"]["failure_names"]
            fixture["failures"] = [path[-1] for path in names]
        path = out / f"{record['n']}.json"
        path.write_text(json.dumps(fixture, indent=1) + "\n")


if __name__ == "__main__":
    main()
