//! Runs the check of one action and writes its outcome.

use std::fmt::Debug;
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::chain::Chain;
use crate::outcome::{IntoStop, Outcome, Stop};

const ANSWER_LIMIT: Duration = Duration::from_secs(60);

/// Waits for the answer of the pallas item `call`.
pub async fn answer<T, E: Debug>(
    call: &str,
    future: impl Future<Output = Result<T, E>>,
) -> Result<T, Stop> {
    match tokio::time::timeout(ANSWER_LIMIT, future).await {
        Ok(result) => result.or_gap(call),
        Err(_) => Err(Stop::Gap(format!(
            "{call} gave no answer in {} s",
            ANSWER_LIMIT.as_secs()
        ))),
    }
}

/// The outcome of a panic at `file` in a build of the checkout `tree`.
fn panicked(tree: &Path, file: &Path, message: &str) -> Stop {
    let in_pallas = file
        .strip_prefix(tree)
        .ok()
        .and_then(|file| file.iter().next())
        .and_then(|directory| directory.to_str())
        .is_some_and(|directory| directory.starts_with("pallas"));

    if in_pallas {
        Stop::Gap(message.to_string())
    } else {
        Stop::Setup(message.to_string())
    }
}

/// Runs `action` with the chain directory, the path of cardano-cli and the
/// outcome file given as the arguments of the program.
pub fn main<F>(action: impl FnOnce(Arc<Chain>) -> F) -> ExitCode
where
    F: Future<Output = Result<Vec<String>, Stop>>,
{
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [directory, cli, outcome_file] = &arguments[..] else {
        eprintln!("expected a chain directory, a path of cardano-cli and an outcome file");
        return ExitCode::FAILURE;
    };

    let files = outcome_file.with_extension("files");
    let outcome = Outcome::from(run(action, directory, cli, &files));

    match serde_json::to_vec(&outcome).map(|json| std::fs::write(outcome_file, json)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        error => {
            eprintln!("writing the outcome failed: {error:?}");
            ExitCode::FAILURE
        }
    }
}

fn run<F>(
    action: impl FnOnce(Arc<Chain>) -> F,
    directory: &Path,
    cli: &Path,
    files: &Path,
) -> Result<Vec<String>, Stop>
where
    F: Future<Output = Result<Vec<String>, Stop>>,
{
    let chain = Arc::new(Chain::open(directory, cli, files)?);
    let runtime = tokio::runtime::Runtime::new().or_setup("starting the runtime")?;

    let last_panic = Arc::new(Mutex::new(None));
    let hook_panic = Arc::clone(&last_panic);
    let print_panic = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        print_panic(info);
        let file = info
            .location()
            .map(|location| PathBuf::from(location.file()));
        if let Ok(mut last) = hook_panic.lock() {
            *last = Some((file.unwrap_or_default(), info.to_string()));
        }
    }));

    let future = action(Arc::clone(&chain));
    let result = panic::catch_unwind(AssertUnwindSafe(|| runtime.block_on(future)));
    runtime.shutdown_background();

    let result = result.unwrap_or_else(|_| {
        let last = last_panic.lock().ok().and_then(|mut last| last.take());
        let (file, message) = last.unwrap_or_default();
        let tree = Path::new(env!("CARGO_MANIFEST_DIR")).parent();

        Err(panicked(tree.unwrap_or(Path::new("/")), &file, &message))
    });

    if let Err(Stop::Gap(reason)) = &result {
        chain
            .wait_for_next_block()
            .map_err(|stop| Stop::Setup(format!("the chain stopped ({stop:?}) after {reason}")))?;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_a_pallas_crate_is_a_gap() {
        let stop = panicked(
            Path::new("/work/pallas"),
            Path::new("/work/pallas/pallas-codec/src/utils.rs"),
            "index out of bounds",
        );

        assert!(matches!(stop, Stop::Gap(reason) if reason.contains("index out of bounds")));
    }

    #[test]
    fn a_panic_elsewhere_is_a_setup_failure() {
        for file in [
            "/work/pallas/builder-actions/src/chain.rs",
            "follow-chain/src/main.rs",
            "/cargo/registry/src/serde-1.0/src/lib.rs",
            "",
        ] {
            let stop = panicked(Path::new("/work/pallas"), Path::new(file), "failed");

            assert!(matches!(stop, Stop::Setup(_)), "{file}");
        }
    }
}
