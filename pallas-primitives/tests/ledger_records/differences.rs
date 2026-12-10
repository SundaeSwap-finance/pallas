//! The classes where pallas's reading differs from the ledger's, each with
//! what holds the difference.

use ledger_oracle_judge::comparison::{
    Allowance, Allowed, Answer, Commit, Disagreement, Layer, Owner,
};

use super::{Decoded, Refusal};

type Entry = (&'static str, Allowance<Decoded, Refusal>);

const KEPT_AS_READ: Owner = Owner::Rule {
    clause: "Everything else is accepted and kept as read: duplicates, emptiness, sizes, trailing bytes, indefinite or non canonical encodings.",
};
const EXTRA_ITEM_DROPPED: Owner = Owner::Upstream {
    commit: Commit::new("a8516e16bb38621eeb86b83bef0e146e6123b648"),
};
const OPTIONAL_SCRIPTS_DERIVED: Owner = Owner::Upstream {
    commit: Commit::new("f67d36e7fa32b1a690f8f74dd50bd7f62d801006"),
};
const OPTIONAL_GOVERNANCE_FIELDS: Owner = Owner::Upstream {
    commit: Commit::new("91f979f5c6e926a785049ceec80f62a1e9346be4"),
};

const TYPE_CANNOT_HOLD: Owner = Owner::Rule {
    clause: "The output type cannot hold the input: an unknown tag, variant or CBOR type, a wrong length for a fixed size type such as `Hash<N>`, a message the protocol state does not admit.",
};
const HEADER_HASHED_BY_TRAVERSE: Owner = Owner::Check {
    layer: Layer::Decode,
    test: "pallas-traverse hashes::tests::dijkstra_headers_hash_as_the_node_recorded_them",
};

/// A field at which pallas's reading of a kind of value differs from the
/// ledger's, with why and what holds the difference.
pub struct KnownDifference {
    pub kind: &'static str,
    pub path: &'static str,
    pub reason: &'static str,
    pub owner: Owner,
}

pub const KNOWN: &[KnownDifference] = &[
    KnownDifference {
        kind: "header",
        path: ".hash",
        reason: "pallas-primitives reads no header hash, pallas-traverse computes it",
        owner: HEADER_HASHED_BY_TRAVERSE,
    },
    KnownDifference {
        kind: "block",
        path: ".header.hash",
        reason: "pallas-primitives reads no header hash, pallas-traverse computes it",
        owner: HEADER_HASHED_BY_TRAVERSE,
    },
];

/// Whether an owner's text is all present.
const fn named(owner: &Owner) -> bool {
    match owner {
        Owner::Check { test, .. } => !test.is_empty(),
        Owner::Upstream { .. } => true,
        Owner::Rule { clause } => !clause.is_empty(),
        Owner::Defect { defect } => !defect.is_empty(),
        Owner::Decision { date, words } => !date.is_empty() && !words.is_empty(),
    }
}

const _: () = {
    let mut i = 0;
    while i < KNOWN.len() {
        assert!(
            !KNOWN[i].reason.is_empty() && named(&KNOWN[i].owner),
            "a known difference names its reason and its owner"
        );
        i += 1;
    }
};

fn any(answer: &Answer<Decoded, Refusal>) -> bool {
    matches!(answer, Answer::Accepts(_))
}

fn no_leios_flag(answer: &Answer<Decoded, Refusal>) -> bool {
    matches!(answer, Answer::Refuses(r) if r.error.contains("block_body_contains_leios_cert"))
}

const fn refuses(
    name: &'static str,
    owner: Owner,
    shown: fn(&Answer<Decoded, Refusal>) -> bool,
) -> Allowance<Decoded, Refusal> {
    Allowance {
        allowed: Allowed::new(name, Disagreement::Refuses, owner),
        shown,
    }
}

const PRAOS_FORM: &str = "the Leios form header body cannot hold a Praos form header";

const fn accepts(
    name: &'static str,
    owner: Owner,
    shown: fn(&Answer<Decoded, Refusal>) -> bool,
) -> Allowance<Decoded, Refusal> {
    Allowance {
        allowed: Allowed::new(name, Disagreement::Accepts, owner),
        shown,
    }
}

pub const LIST: &[Entry] = &[
    (
        "block array-extra",
        accepts("an extra array item is dropped", EXTRA_ITEM_DROPPED, any),
    ),
    (
        "block zap",
        accepts("a size is kept as read", KEPT_AS_READ, any),
    ),
    (
        "body array-extra",
        accepts("an extra array item is dropped", EXTRA_ITEM_DROPPED, any),
    ),
    (
        "body array-short",
        accepts(
            "a missing optional item reads as absent",
            OPTIONAL_GOVERNANCE_FIELDS,
            any,
        ),
    ),
    (
        "ppu array-extra",
        accepts("an extra array item is dropped", EXTRA_ITEM_DROPPED, any),
    ),
    (
        "tx array-extra",
        accepts("an extra array item is dropped", EXTRA_ITEM_DROPPED, any),
    ),
    (
        "tx array-short",
        accepts(
            "a missing optional item reads as absent",
            OPTIONAL_SCRIPTS_DERIVED,
            any,
        ),
    ),
    (
        "tx zap",
        accepts("a size is kept as read", KEPT_AS_READ, any),
    ),
    (
        "wits array-extra",
        accepts("an extra array item is dropped", EXTRA_ITEM_DROPPED, any),
    ),
    (
        "wits zap",
        accepts("a size is kept as read", KEPT_AS_READ, any),
    ),
    (
        "block praos",
        refuses(PRAOS_FORM, TYPE_CANNOT_HOLD, no_leios_flag),
    ),
    (
        "header praos",
        refuses(PRAOS_FORM, TYPE_CANNOT_HOLD, no_leios_flag),
    ),
    (
        "header_body praos",
        refuses(PRAOS_FORM, TYPE_CANNOT_HOLD, no_leios_flag),
    ),
];
