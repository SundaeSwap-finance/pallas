//! The classes where pallas's reading differs from the ledger's, each with
//! what holds the difference.

use crate::comparison::{Allowance, Allowed, Answer, Disagreement, Owner};

use super::{Decoded, Refusal};

type Entry = (&'static str, Allowance<Decoded, Refusal>);

const TYPE_CANNOT_HOLD: Owner = Owner::Rule {
    clause: "The output type cannot hold the input: an unknown tag, variant or CBOR type, a wrong length for a fixed size type such as `Hash<N>`, a message the protocol state does not admit.",
};
const UNCHECKED_LEFT_UNTESTED: Owner = Owner::Decision {
    date: "2026-10-02",
    words: "I'd leave unimplemented checks untested rather than pinned",
};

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

pub const LIST: &[Entry] = &[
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

pub const UNCHECKED: Option<Allowed> = Some(Allowed::new(
    "a check the ledger makes and pallas does not",
    Disagreement::Accepts,
    UNCHECKED_LEFT_UNTESTED,
));
