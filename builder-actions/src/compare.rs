//! Comparison of an answer from pallas with the reference from cardano-cli.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Number, Value};

use crate::outcome::{IntoStop, Stop};

const DIFFERENCES_SHOWN: usize = 5;

/// Every place where `answer` differs from `reference`, by its JSON path.
pub fn differences(reference: &Value, answer: &Value) -> Vec<String> {
    let mut found = vec![];
    compare("", Some(reference), Some(answer), &mut found);
    found
}

fn compare(path: &str, reference: Option<&Value>, answer: Option<&Value>, found: &mut Vec<String>) {
    match (reference, answer) {
        (Some(Value::Object(reference)), Some(Value::Object(answer))) => {
            let keys: BTreeSet<_> = reference.keys().chain(answer.keys()).collect();
            for key in keys {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                compare(&path, reference.get(key), answer.get(key), found);
            }
        }
        (Some(Value::Array(reference)), Some(Value::Array(answer))) => {
            for index in 0..reference.len().max(answer.len()) {
                let path = format!("{path}[{index}]");
                compare(&path, reference.get(index), answer.get(index), found);
            }
        }
        (Some(Value::Number(reference)), Some(Value::Number(answer)))
            if equal_numbers(reference, answer) => {}
        (reference, answer) if reference == answer => {}
        (reference, answer) => {
            let print = |value: Option<&Value>| match value {
                Some(value) => value.to_string(),
                None => "nothing".to_string(),
            };
            found.push(format!(
                "{path}: cardano-cli {}, pallas {}",
                print(reference),
                print(answer)
            ));
        }
    }
}

fn equal_numbers(reference: &Number, answer: &Number) -> bool {
    match (reference.as_i128(), answer.as_i128()) {
        (Some(reference), Some(answer)) => reference == answer,
        _ => reference.as_f64() == answer.as_f64(),
    }
}

/// Checks that `answer` equals a `reference` that holds something.
pub fn same(
    what: &str,
    reference: &impl Serialize,
    answer: &impl Serialize,
) -> Result<String, Stop> {
    let step = format!("comparing {what}");
    let reference = serde_json::to_value(reference).or_setup(&step)?;
    let answer = serde_json::to_value(answer).or_setup(&step)?;

    let empty = match &reference {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    };
    if empty {
        return Err(Stop::Setup(format!("cardano-cli gave nothing for {what}")));
    }

    let differences = differences(&reference, &answer);
    if differences.is_empty() {
        return Ok(what.to_string());
    }

    let shown = differences
        .iter()
        .take(DIFFERENCES_SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    Err(Stop::Gap(format!(
        "{what} differs in {} places: {shown}",
        differences.len()
    )))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn equal_values_have_no_difference() {
        let reference = json!({"a": [1, {"b": null}], "price": 0.0577, "zero": 0});
        let answer = json!({"a": [1, {"b": null}], "price": 577.0 / 10000.0, "zero": 0.0});

        assert_eq!(differences(&reference, &answer), Vec::<String>::new());
    }

    #[test]
    fn a_changed_a_missing_and_an_added_entry_are_each_named() {
        let reference = json!({"a": [1, 2], "gone": 3});
        let answer = json!({"a": [1, 4], "new": 5});

        assert_eq!(
            differences(&reference, &answer),
            vec![
                "a[1]: cardano-cli 2, pallas 4",
                "gone: cardano-cli 3, pallas nothing",
                "new: cardano-cli nothing, pallas 5",
            ]
        );
    }

    #[test]
    fn a_list_of_another_length_differs() {
        assert_eq!(
            differences(&json!([1]), &json!([1, 2])),
            vec!["[1]: cardano-cli nothing, pallas 2"]
        );
    }

    #[test]
    fn large_integers_are_compared_exactly() {
        let reference = json!(9_007_199_254_740_993u64);
        let answer = json!(9_007_199_254_740_992u64);

        assert_eq!(differences(&reference, &answer).len(), 1);
    }

    #[test]
    fn an_empty_reference_is_a_setup_failure() {
        assert!(matches!(
            same("the outputs", &json!({}), &json!({})),
            Err(Stop::Setup(_))
        ));
    }

    #[test]
    fn a_difference_is_a_gap_and_equality_is_named() {
        assert!(matches!(
            same("the fee", &json!(1), &json!(2)),
            Err(Stop::Gap(_))
        ));
        assert_eq!(
            same("the fee", &json!(1), &json!(1)),
            Ok("the fee".to_string())
        );
    }
}
