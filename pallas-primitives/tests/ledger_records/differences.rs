//! The classes where pallas's reading differs from the ledger's, each with
//! what holds the difference.

use crate::comparison::{Allowance, Allowed, Answer, Commit, Disagreement, Owner};

use super::{Decoded, Refusal};

type Entry = (&'static str, Allowance<Decoded, Refusal>);

const KEPT_AS_READ: Owner = Owner::Rule {
    clause: "Everything else is accepted and kept as read: duplicates, emptiness, sizes, trailing bytes, indefinite or non canonical encodings.",
};
const EXTRA_ITEM_DROPPED: Owner = Owner::Merged {
    commit: Commit::new("a8516e16bb38621eeb86b83bef0e146e6123b648"),
};
const OPTIONAL_SCRIPTS_DERIVED: Owner = Owner::Merged {
    commit: Commit::new("f67d36e7fa32b1a690f8f74dd50bd7f62d801006"),
};
const OPTIONAL_GOVERNANCE_FIELDS: Owner = Owner::Merged {
    commit: Commit::new("91f979f5c6e926a785049ceec80f62a1e9346be4"),
};

const TYPE_CANNOT_HOLD: Owner = Owner::Rule {
    clause: "The output type cannot hold the input: an unknown tag, variant or CBOR type, a wrong length for a fixed size type such as `Hash<N>`, a message the protocol state does not admit.",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Refusal(&'static str),
    Value(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowDifference {
    pub class: &'static str,
    pub variant: &'static str,
    pub shown: Shown,
    pub allowed: Allowed,
}

pub const ROWS: &[RowDifference] = &[];

pub const UNCHECKED: Option<Allowed> = None;
