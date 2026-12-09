## Summary

<!-- Briefly describe the problem solved or feature added. -->

## Public Surface Impact

<!--
Check all buckets that apply. If any public surface changes (Rust API, feature-gated / `unstable` API,
`pallas-network2`, wire/CBOR/protocol codecs, or Cargo features/deps/MSRV), add a short explanation below
of WHAT changed and WHY it is minimal and necessary.

Run locally before opening a PR:
  ./scripts/surface-audit --base upstream/main
-->

- [ ] No public surface changes (internal / tests / docs / examples only)
- [ ] Stable default-feature Rust API (additive)
- [ ] Stable default-feature Rust API (breaking — requires maintainer alignment / `vnext`)
- [ ] Feature-gated / `unstable` Rust API (e.g., Dijkstra, `phase2`, `hardano`, `relaxed`)
- [ ] Experimental crate Rust API (`pallas-network2`)
- [ ] Wire / CBOR / protocol contract (`pallas-primitives`, `pallas-codec`, `pallas-network*`, `pallas-addresses`)
- [ ] Cargo / packaging contract (features, non-dev dependencies, `[patch.*]`, MSRV)

> If any surface box above is checked, briefly explain what changed and why it is minimal and necessary:

## Testing

<!-- Commands run or test fixtures added/updated. -->
