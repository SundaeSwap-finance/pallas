//! What the check of one action on one tree found.

use std::fmt::Debug;

use serde::{Deserialize, Serialize};

/// The result of one action on one tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Every answer pallas gave equals the reference.
    Pass { checked: Vec<String> },
    /// Pallas gave no answer or one that differs from the reference.
    Gap { reason: String },
    /// The action was not checked.
    SetupFailure { reason: String },
}

/// Why an action ended before all of its checks passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Gap(String),
    Setup(String),
}

impl From<Result<Vec<String>, Stop>> for Outcome {
    fn from(result: Result<Vec<String>, Stop>) -> Self {
        match result {
            Ok(checked) if checked.is_empty() => Outcome::SetupFailure {
                reason: "the action compared nothing".into(),
            },
            Ok(checked) => Outcome::Pass { checked },
            Err(Stop::Gap(reason)) => Outcome::Gap { reason },
            Err(Stop::Setup(reason)) => Outcome::SetupFailure { reason },
        }
    }
}

/// Turns an error into a [`Stop`].
pub trait IntoStop<T> {
    /// Turns an error of the pallas item `call` into a gap.
    fn or_gap(self, call: &str) -> Result<T, Stop>;

    /// Turns an error of the setup step `step` into a setup failure.
    fn or_setup(self, step: &str) -> Result<T, Stop>;
}

impl<T, E: Debug> IntoStop<T> for Result<T, E> {
    fn or_gap(self, call: &str) -> Result<T, Stop> {
        self.map_err(|error| Stop::Gap(format!("{call} returned {error:?}")))
    }

    fn or_setup(self, step: &str) -> Result<T, Stop> {
        self.map_err(|error| Stop::Setup(format!("{step} failed: {error:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_that_compared_nothing_does_not_pass() {
        assert!(matches!(
            Outcome::from(Ok(vec![])),
            Outcome::SetupFailure { .. }
        ));
    }

    #[test]
    fn an_action_that_compared_something_passes() {
        let checked = vec!["the tip".to_string()];

        assert_eq!(
            Outcome::from(Ok(checked.clone())),
            Outcome::Pass { checked }
        );
    }
}
