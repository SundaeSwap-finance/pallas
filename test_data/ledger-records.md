# Ledger records

Values read by the Haskell ledger and written down with the ledger's reading
of each, one JSON line per value after a header line. The test
`pallas-primitives/tests/ledger_records` decodes each value with pallas and
compares the two readings. It reads the directory named by the ledger commit
on the first line of `pallas-primitives/src/dijkstra/defs.cddl`.

| | |
| --- | --- |
| ledger commit | `7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f` |
| file | `7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f/decode.jsonl` |
| writer | `reference-writer-e96b90f8d44c-7e72138b4b49-4c90ae79ad05`, the `generator` field of the header |
| values | 1,523, from the five sources below |

| source | values | `variant` |
| --- | --- | --- |
| the ledger's `Arbitrary` generators | 110 | `arb N` |
| the ledger's Dijkstra CDDL, through its generator in two encoding modes | 360 | `cddl N`, `cddl-plain N` |
| the headers and header bodies of four chain blocks of a Leios test network | 8 | the block's name |
| one change each to 219 values the ledger reads, which the writer draws from the ledger's Dijkstra CDDL in draws of its own, at one site of the value or to the encoding of all of it | 956 | the draw's number, then the change's detail if it has one |
| values the CDDL generator drew with a fault in them | 89 | `zap N` |

Each line names the kind of value and the kind of change as its `class`, the
bytes as `input`, and the ledger's answer as `reference`: the ledger's reading
under `accepts`, or its error under `refuses`.

## Writing the records at another ledger commit

The writer is a Haskell program in `test_data/reference-writer` of
SundaeSwap-finance/pallas, built in Docker against cardano-ledger. This
checkout holds the records and not the writer. These commands, run at the
root of this checkout, write the records at commit `<sha>`. They pull the
writer's published image, or build it when none is published at `<sha>`.

```sh
records=$PWD/test_data/ledger-records/<sha>
writer=$(mktemp -d)
git clone --depth 1 -b leios-musashi https://github.com/SundaeSwap-finance/pallas "$writer"
cd "$writer"
eval "$(sh test_data/reference-writer/writer-image.sh <sha>)"
docker pull "$image" || {
  docker build -t "$toolchain" test_data/reference-writer/image &&
    docker build -t "$image" --build-arg TOOLCHAIN="$toolchain" --build-arg LEDGER=<sha> --build-arg NAME="$name" test_data/reference-writer/writer
}
mkdir -p "$records"
docker run --rm -v "$PWD/test_data:/blocks:ro" "$image" decode /blocks/musashi-132627.block /blocks/musashi-132631.block /blocks/musashi-132637.block /blocks/musashi-132645.block > "$records/decode.jsonl"
```
