//! The replies pallas does not read back to the node's bytes, each with what
//! pallas does and what the node sends.

use ledger_oracle_judge::comparison::{Allowance, Allowed, Answer, Disagreement, Owner};

/// A difference shown by replies to the named query.
pub type Known = (&'static str, Allowance<Vec<u8>, String>);

/// The differences replies show today, each failing the test once no reply
/// shows it.
pub const KNOWN: &[Known] = &[(
    "GetChainBlockNo",
    Allowance {
        allowed: Allowed::new(
            "the chain block number reply at Origin is refused",
            Disagreement::Refuses,
            Owner::Defect {
                defect: "pallas reads a chain block number as a tag and a number and the node sends the tag alone at Origin",
            },
        ),
        shown: |answer| matches!(answer, Answer::Refuses(error) if error.contains("ChainBlockNumber::block_number")),
    },
)];
