#!/usr/bin/env python3
"""Write the reference writer inputs of batches whose pool registration carries a compressed BLS key, and of the same batches as recorded.

Usage: compress_bls_keys.py FIXTURE_DIR > INPUTS.jsonl
"""
import hashlib
import json
import sys
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

RECORDS = [4, 1013, 1039, 1057]

BASE = 4

# The field modulus of BLS12-381.
P = 0x1A0111EA397FE69A4B1BA7B6434BACD764774B84F38512BF6730D2A0F6B0F6241EABFFFEB153FFFFB9FEFFFFFFFFAAAB

# The seed of the key that signs the writer's base transaction.
SIGNER_SEED = bytes([7] * 32)


def end(data, at):
    """The offset after the CBOR item that starts at `at`."""
    major, info = data[at] >> 5, data[at] & 0x1F
    at += 1
    if info < 24:
        arg = info
    elif info <= 27:
        size = 1 << (info - 24)
        arg = int.from_bytes(data[at:at + size], "big")
        at += size
    else:
        assert info == 31 and major in (2, 3, 4, 5), (major, info)
        while data[at] != 0xFF:
            at = end(data, at)
        return at + 1
    if major in (2, 3):
        return at + arg
    if major == 4:
        for _ in range(arg):
            at = end(data, at)
        return at
    if major == 5:
        for _ in range(2 * arg):
            at = end(data, at)
        return at
    if major == 6:
        return end(data, at)
    return at


def items(data, at):
    """The offsets of the items of the definite array or map that starts at `at`."""
    major, info = data[at] >> 5, data[at] & 0x1F
    assert major in (4, 5) and info < 24, (major, info)
    count = info * (2 if major == 5 else 1)
    out, at = [], at + 1
    for _ in range(count):
        out.append(at)
        at = end(data, at)
    return out


def compressed(key):
    """The compressed encoding of the uncompressed encoding `key` of a G2 point."""
    assert len(key) == 192 and key[0] & 0xE0 == 0, key[:1]
    y1, y0 = int.from_bytes(key[96:144], "big"), int.from_bytes(key[144:], "big")
    larger = y1 > P - y1 if y1 else y0 > P - y0
    out = bytearray(key[:96])
    out[0] |= 0x80 | (0x20 if larger else 0)
    return bytes(out)


def block_form(tx):
    """The three element batch `tx` in the four element form of a block transaction, which the writer reads."""
    assert tx[0] == 0x83, tx[:1]
    return b"\x84" + tx[1:] + b"\xf5"


def with_compressed_key(tx):
    """The batch `tx` with its one 192 byte BLS key written compressed and every other byte kept."""
    head = b"\x58\xc0"
    at = tx.find(head)
    assert at > 0 and tx.find(head, at + 1) == -1, at
    key = tx[at + 2:at + 194]
    return tx[:at] + b"\x58\x60" + compressed(key) + tx[at + 194:]


def signed(tx):
    """The batch `tx` with the signature of its first key witness replaced by the signer's signature over its body, as the writer's base must be."""
    body, witnesses = items(tx, 0)[:2]
    digest = hashlib.blake2b(tx[body:witnesses], digest_size=32).digest()
    signature = Ed25519PrivateKey.from_private_bytes(SIGNER_SEED).sign(digest)
    fields = items(tx, witnesses)
    keys = [tx[k] for k in fields[0::2]]
    vkeys = fields[2 * keys.index(0) + 1]
    if tx[vkeys] == 0xD9:
        vkeys += 3
    first = items(tx, vkeys)[0]
    _, old = items(tx, first)
    assert tx[old:old + 2] == b"\x58\x40", tx[old:old + 2]
    return tx[:old + 2] + signature + tx[old + 66:]


def line(class_, variant, tx):
    """One input of the writer's validation layer."""
    return json.dumps({"class": class_, "variant": str(variant), "input": tx.hex()}, separators=(",", ":"))


def main():
    fixtures = Path(sys.argv[1])
    batch = lambda n: block_form(bytes.fromhex(json.loads((fixtures / f"{n}.json").read_text())["tx"]))
    print(line("base", BASE, signed(batch(BASE))))
    for n in RECORDS:
        print(line("tx compressed-bls-key", n, with_compressed_key(batch(n))))
        print(line("tx uncompressed-bls-key", n, batch(n)))


if __name__ == "__main__":
    main()
