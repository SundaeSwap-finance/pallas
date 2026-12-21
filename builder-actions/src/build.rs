//! Builds the program of one action and tells a missing pallas item from
//! another failure.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::outcome::{IntoStop, Stop};

/// The rustc errors for a name that is absent, private or of another kind of
/// item than the code uses.
const MISSING_ITEM: [&str; 31] = [
    "E0026", "E0220", "E0223", "E0404", "E0405", "E0407", "E0412", "E0422", "E0423", "E0425",
    "E0432", "E0433", "E0437", "E0438", "E0451", "E0531", "E0532", "E0533", "E0559", "E0560",
    "E0573", "E0574", "E0575", "E0576", "E0599", "E0603", "E0609", "E0610", "E0615", "E0616",
    "E0624",
];

/// The rustc errors a missing item causes elsewhere.
const CAUSED_BY_MISSING_ITEM: [&str; 2] = ["E0282", "E0283"];

/// Builds `package` of the workspace in `directory` and returns its program.
pub fn build(package: &str, directory: &Path) -> Result<PathBuf, Stop> {
    let output = Command::new("cargo")
        .args(["build", "--message-format=json"])
        .args(["--package", package])
        .current_dir(directory)
        .stderr(Stdio::inherit())
        .output()
        .or_setup("starting cargo")?;

    program(package, &String::from_utf8_lossy(&output.stdout))
}

/// The program `package` builds to, or why there is none.
fn program(package: &str, messages: &str) -> Result<PathBuf, Stop> {
    let mut missing = vec![];
    let mut other = vec![];

    for message in messages.lines() {
        let Ok(message) = serde_json::from_str::<Value>(message) else {
            continue;
        };
        let target = message["target"]["name"].as_str().unwrap_or("no target");

        if message["reason"] == "compiler-artifact"
            && target == package
            && let Some(executable) = message["executable"].as_str()
        {
            return Ok(PathBuf::from(executable));
        }
        if message["reason"] != "compiler-message" || message["message"]["level"] != "error" {
            continue;
        }

        if let Some(rendered) = message["message"]["rendered"].as_str() {
            eprint!("{rendered}");
        }

        let text = message["message"]["message"].as_str().unwrap_or("no text");
        match message["message"]["code"]["code"].as_str() {
            Some(code) if target == package && MISSING_ITEM.contains(&code) => {
                missing.push(text.to_string());
            }
            Some(code) if target == package && CAUSED_BY_MISSING_ITEM.contains(&code) => {}
            None if target == package => {}
            _ => other.push(format!("{target}: {text}")),
        }
    }

    if !other.is_empty() {
        Err(Stop::Setup(format!(
            "building {package} failed: {}",
            other.join(", ")
        )))
    } else if missing.is_empty() {
        Err(Stop::Setup(format!(
            "building {package} gave no program and named no missing item"
        )))
    } else {
        Err(Stop::Gap(format!(
            "pallas lacks an item the action needs: {}",
            missing.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn error(target: &str, code: Option<&str>, message: &str) -> String {
        json!({
            "reason": "compiler-message",
            "target": {"name": target},
            "message": {
                "level": "error",
                "message": message,
                "code": code.map(|code| json!({"code": code})),
            },
        })
        .to_string()
    }

    fn artifact(target: &str) -> String {
        json!({
            "reason": "compiler-artifact",
            "target": {"name": target},
            "executable": "/target/debug/follow-chain",
        })
        .to_string()
    }

    #[test]
    fn a_built_package_names_its_program() {
        assert_eq!(
            program("follow-chain", &artifact("follow-chain")),
            Ok(PathBuf::from("/target/debug/follow-chain"))
        );
    }

    #[test]
    fn an_item_pallas_lacks_is_a_gap_that_names_the_item() {
        let messages = [
            error(
                "follow-chain",
                Some("E0432"),
                "unresolved import `pallas::a`",
            ),
            error("follow-chain", Some("E0282"), "type annotations needed"),
            error("follow-chain", None, "aborting due to 2 previous errors"),
        ]
        .join("\n");

        let Err(Stop::Gap(reason)) = program("follow-chain", &messages) else {
            panic!("a missing item is a gap");
        };

        assert!(reason.contains("unresolved import `pallas::a`"));
    }

    #[test]
    fn an_error_in_another_crate_is_a_setup_failure() {
        let messages = error("builder-actions", Some("E0432"), "unresolved import `a`");

        assert!(matches!(
            program("follow-chain", &messages),
            Err(Stop::Setup(_))
        ));
    }

    #[test]
    fn an_error_that_names_no_missing_item_is_a_setup_failure() {
        for code in ["E0308", "E0282"] {
            let messages = error("follow-chain", Some(code), "mismatched types");

            assert!(matches!(
                program("follow-chain", &messages),
                Err(Stop::Setup(_))
            ));
        }
    }

    #[test]
    fn a_build_with_no_message_is_a_setup_failure() {
        assert!(matches!(program("follow-chain", ""), Err(Stop::Setup(_))));
    }
}
