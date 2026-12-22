//! The lines the check prints.

use crate::outcome::Outcome;
use crate::transactions::NOT_COMPARED;
use crate::trees::{LEIOS_UPSTREAM, Trees, UPSTREAM};

/// An action a transaction builder performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub name: &'static str,
    pub package: &'static str,
    pub protocol: Protocol,
}

/// The protocol versions of the chain an action runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Protocol 12 from the first block.
    Twelve,
    /// Protocol 11 until a hard fork action, then protocol 12.
    ElevenToTwelve,
}

pub const ACTIONS: [Action; 8] = [
    Action {
        name: "follow the chain",
        package: "follow-chain",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "read blocks and transactions",
        package: "read-transactions",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "query protocol parameters",
        package: "query-parameters",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "query UTxO",
        package: "query-utxo",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "build and submit a transaction",
        package: "submit-transaction",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "cost a script",
        package: "cost-script",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "map to UTxO RPC",
        package: "map-utxorpc",
        protocol: Protocol::Twelve,
    },
    Action {
        name: "follow and read across the step from protocol 11 to 12",
        package: "follow-protocol-step",
        protocol: Protocol::ElevenToTwelve,
    },
];

/// The mapping to the schemas before v1, which is noted and not counted.
pub const EARLIER_SCHEMAS: Action = Action {
    name: "map to UTxO RPC v1alpha and v1beta",
    package: "map-earlier-utxorpc",
    protocol: Protocol::Twelve,
};

/// The outcomes on one tree of every action, in the order of [`ACTIONS`], and
/// of [`EARLIER_SCHEMAS`].
pub struct TreeOutcomes {
    pub tree: String,
    pub outcomes: [Outcome; ACTIONS.len()],
    pub earlier_schemas: Outcome,
}

impl TreeOutcomes {
    /// The outcomes of a tree on which `reason` stopped every action.
    pub fn not_checked(tree: &str, reason: &str) -> Self {
        let not_checked = || Outcome::SetupFailure {
            reason: reason.to_string(),
        };

        Self {
            tree: tree.to_string(),
            outcomes: std::array::from_fn(|_| not_checked()),
            earlier_schemas: not_checked(),
        }
    }
}

/// The outcomes on both trees of [`Trees`].
pub struct Results {
    pub upstream: TreeOutcomes,
    /// Absent when both trees are the same commit.
    pub leios_upstream: Option<TreeOutcomes>,
}

impl Results {
    /// Runs `check` on the name and commit of each tree, once when both trees
    /// are the same commit.
    pub fn of(trees: &Trees, mut check: impl FnMut(&str, &str) -> TreeOutcomes) -> Self {
        Self {
            upstream: check(UPSTREAM, &trees.upstream),
            leios_upstream: (trees.leios_upstream != trees.upstream)
                .then(|| check(LEIOS_UPSTREAM, &trees.leios_upstream)),
        }
    }

    /// The results when `reason` stopped every action on both trees.
    pub fn not_checked(reason: &str) -> Self {
        Self {
            upstream: TreeOutcomes::not_checked(UPSTREAM, reason),
            leios_upstream: Some(TreeOutcomes::not_checked(LEIOS_UPSTREAM, reason)),
        }
    }

    fn trees(&self) -> impl Iterator<Item = &TreeOutcomes> {
        std::iter::once(&self.upstream).chain(&self.leios_upstream)
    }

    /// One line per action per tree, then what is not compared, then the count
    /// of actions with a result on every tree.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![];

        for tree in self.trees() {
            for (action, outcome) in ACTIONS.iter().zip(&tree.outcomes) {
                let result = result("PASS", outcome);
                lines.push(format!("{}: {}: {result}", tree.tree, action.name));
            }
            lines.push(format!(
                "{}: {} (not counted): {}",
                tree.tree,
                EARLIER_SCHEMAS.name,
                result("NOTE", &tree.earlier_schemas)
            ));
        }

        lines.push(
            "not compared in a block: every field except its number, hash, slot, era, previous \
             hash and transactions"
                .to_string(),
        );
        lines.push(format!(
            "not compared in a transaction: the datums of required top-level guards, {}",
            NOT_COMPARED.join(", ")
        ));
        lines.push(
            "not compared in UTxO RPC: the timestamp of a block, whether a transaction succeeded, \
             the output and redeemer inside an input, the original CBOR of an output and a \
             redeemer, metadata integers beyond i64 and what is not compared in a block or a \
             transaction"
                .to_string(),
        );
        lines.push(format!(
            "day one actions: {} of {} checked on {}",
            self.checked(),
            ACTIONS.len(),
            match self.trees().count() {
                1 => "1 tree".to_string(),
                count => format!("{count} trees"),
            }
        ));
        lines
    }

    /// Whether every action and [`EARLIER_SCHEMAS`] have a result on every tree.
    pub fn complete(&self) -> bool {
        self.checked() == ACTIONS.len()
            && self
                .trees()
                .all(|tree| !matches!(tree.earlier_schemas, Outcome::SetupFailure { .. }))
    }

    fn checked(&self) -> usize {
        (0..ACTIONS.len())
            .filter(|&action| {
                self.trees()
                    .all(|tree| !matches!(tree.outcomes[action], Outcome::SetupFailure { .. }))
            })
            .count()
    }
}

/// Writes an outcome on one line, with `pass` for [`Outcome::Pass`].
fn result(pass: &str, outcome: &Outcome) -> String {
    let result = match outcome {
        Outcome::Pass { checked } => format!("{pass}: {}", checked.join(", ")),
        Outcome::Gap { reason } => format!("FAIL: {reason}"),
        Outcome::SetupFailure { reason } => format!("NOT CHECKED: {reason}"),
    };
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(tree: &str) -> TreeOutcomes {
        TreeOutcomes {
            tree: tree.into(),
            outcomes: std::array::from_fn(|_| Outcome::Pass {
                checked: vec!["the tip".into()],
            }),
            earlier_schemas: Outcome::Pass {
                checked: vec!["v1alpha differs".into()],
            },
        }
    }

    fn both(upstream: TreeOutcomes, leios_upstream: TreeOutcomes) -> Results {
        Results {
            upstream,
            leios_upstream: Some(leios_upstream),
        }
    }

    fn count_line(count: usize, trees: &str) -> String {
        format!("day one actions: {count} of 8 checked on {trees}")
    }

    #[test]
    fn a_gap_is_a_result() {
        let mut upstream = passed("a");
        upstream.outcomes[5] = Outcome::Gap {
            reason: "no answer".into(),
        };
        let results = both(upstream, passed("b"));
        let lines = results.lines();

        assert_eq!(lines.last(), Some(&count_line(8, "2 trees")));
        assert!(results.complete());
        assert!(lines.contains(&"a: cost a script: FAIL: no answer".to_string()));
    }

    #[test]
    fn an_action_not_checked_on_one_tree_is_not_counted() {
        let mut leios_upstream = passed("b");
        leios_upstream.outcomes[2] = Outcome::SetupFailure {
            reason: "the node stopped".into(),
        };
        let results = both(passed("a"), leios_upstream);

        assert_eq!(results.lines().last(), Some(&count_line(7, "2 trees")));
        assert!(!results.complete());
    }

    #[test]
    fn the_earlier_schemas_are_noted_and_not_counted() {
        let results = both(passed("a"), passed("b"));
        let note = "a: map to UTxO RPC v1alpha and v1beta (not counted): NOTE: v1alpha differs";

        assert!(results.lines().contains(&note.to_string()));
        assert_eq!(results.lines().last(), Some(&count_line(8, "2 trees")));
        assert!(results.complete());
    }

    #[test]
    fn earlier_schemas_not_checked_on_one_tree_are_not_complete() {
        let mut upstream = passed("a");
        upstream.earlier_schemas = Outcome::SetupFailure {
            reason: "the node stopped".into(),
        };
        let results = both(upstream, passed("b"));

        assert_eq!(results.lines().last(), Some(&count_line(8, "2 trees")));
        assert!(!results.complete());
    }

    #[test]
    fn two_trees_of_one_commit_are_checked_once() {
        let trees = |leios_upstream: &str| Trees {
            upstream: "base".into(),
            leios_upstream: leios_upstream.into(),
        };
        let checked = |trees: &Trees| {
            let mut commits = vec![];
            let results = Results::of(trees, |name, commit| {
                commits.push(commit.to_string());
                passed(name)
            });
            (commits, results.lines().pop())
        };

        assert_eq!(
            checked(&trees("open")),
            (
                vec!["base".into(), "open".into()],
                Some(count_line(8, "2 trees"))
            )
        );
        assert_eq!(
            checked(&trees("base")),
            (vec!["base".into()], Some(count_line(8, "1 tree")))
        );
    }

    #[test]
    fn a_reason_of_several_lines_prints_on_one() {
        let results = both(
            TreeOutcomes::not_checked("a", "first\n  second"),
            passed("b"),
        );

        assert!(results.lines().iter().all(|line| !line.contains('\n')));
        assert_eq!(results.lines().len(), 22);
    }
}
