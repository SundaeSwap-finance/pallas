//! Checks the actions of a transaction builder on both pallas trees under the
//! checked out commit.
//!
//! Arguments: the directory of the cardano-node programs and an empty work
//! directory.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use builder_actions::build::build;
use builder_actions::chain::Chain;
use builder_actions::outcome::{IntoStop, Outcome, Stop};
use builder_actions::protocol_step;
use builder_actions::summary::{ACTIONS, Action, EARLIER_SCHEMAS, Protocol, Results, TreeOutcomes};
use builder_actions::trees::{self, Trees};

const UPSTREAM_URL: &str = "https://github.com/txpipe/pallas.git";

// The timeout of the job in builder-actions.yml is longer than these limits
// add up to on two trees with every action.
const START_LIMIT: Duration = Duration::from_secs(300);
const ACTION_LIMIT: Duration = Duration::from_secs(300);
const STOP_LIMIT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [programs, work] = &arguments[..] else {
        eprintln!("expected the directory of the cardano-node programs and a work directory");
        return ExitCode::FAILURE;
    };

    let (mut lines, results) = match find_trees() {
        Ok(trees) => {
            let results = Results::of(&trees, |name, commit| {
                check_tree(name, commit, programs, work)
                    .unwrap_or_else(|error| TreeOutcomes::not_checked(name, &error))
            });
            (trees.lines().to_vec(), results)
        }
        Err(error) => (
            vec![],
            Results::not_checked(&format!("finding the trees failed: {error}")),
        ),
    };
    lines.extend(results.lines());

    let printed = print(&lines);
    if let Err(error) = &printed {
        eprintln!("writing the summary failed: {error}");
    }

    if printed.is_ok() && results.complete() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Prints the lines to the log and to the summary of the GitHub job.
fn print(lines: &[String]) -> io::Result<()> {
    for line in lines {
        println!("{line}");
    }

    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        for line in lines {
            writeln!(file, "- {line}")?;
        }
    }

    Ok(())
}

fn find_trees() -> Result<Trees, String> {
    run(Command::new("git").args([
        "fetch",
        "--no-tags",
        UPSTREAM_URL,
        "+refs/heads/main:refs/remotes/upstream/main",
        "+refs/heads/dijkstra:refs/remotes/upstream/dijkstra",
    ]))?;

    let commits = |arguments: &[&str]| {
        run(Command::new("git").arg("rev-list").args(arguments))
            .map(|output| trees::parse_commits(&output))
    };
    let ids = |branch: &str| -> Result<HashSet<String>, String> {
        let commits = commits(&[branch])?;
        Ok(commits.into_iter().map(|commit| commit.id).collect())
    };

    trees::find(
        &commits(&["--first-parent", "--parents", "HEAD"])?,
        &ids("refs/remotes/upstream/main")?,
        &ids("refs/remotes/upstream/dijkstra")?,
    )
}

/// Builds the action programs against `commit` and runs them on new chains.
fn check_tree(
    name: &str,
    commit: &str,
    programs: &Path,
    work: &Path,
) -> Result<TreeOutcomes, String> {
    // The path of a node's socket under this directory holds at most 108 bytes.
    let directory = work.join(format!("{commit:.12}"));
    fs::create_dir_all(&directory).map_err(|error| format!("creating a directory: {error}"))?;
    let tree = directory.join("pallas");
    let head = run(Command::new("git").args(["rev-parse", "HEAD"]))?;

    run(Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&tree)
        .arg(commit))?;
    run(Command::new("git").arg("-C").arg(&tree).args([
        "checkout",
        head.trim(),
        "--",
        "builder-actions",
    ]))?;

    let source = tree.join("builder-actions");
    let builds = ACTIONS.map(|action| build(action.package, &source));
    let earlier_schemas = build(EARLIER_SCHEMAS.package, &source);

    let mut outcomes = TreeOutcomes::not_checked(name, "no chain ran for the action");
    for protocol in [Protocol::Twelve, Protocol::ElevenToTwelve] {
        let chain = LocalChain::at(protocol, programs, &directory);
        let run = |action: &Action, build: &Result<PathBuf, Stop>| {
            let chain = chain.as_ref().map_err(|error| Stop::Setup(error.clone()));
            build
                .clone()
                .and_then(|program| run_action(action, &program, chain?, &directory))
                .unwrap_or_else(|stop| Outcome::from(Err(stop)))
        };

        for (index, action) in ACTIONS.iter().enumerate() {
            if action.protocol == protocol {
                outcomes.outcomes[index] = run(action, &builds[index]);
            }
        }
        if EARLIER_SCHEMAS.protocol == protocol {
            outcomes.earlier_schemas = run(&EARLIER_SCHEMAS, &earlier_schemas);
        }
    }

    Ok(outcomes)
}

fn run_action(
    action: &Action,
    program: &Path,
    chain: &LocalChain,
    directory: &Path,
) -> Result<Outcome, Stop> {
    let outcome_file = directory.join(format!("{}.json", action.package));
    let mut child = Command::new(program)
        .arg(&chain.directory)
        .arg(&chain.cli)
        .arg(&outcome_file)
        .spawn()
        .or_setup("starting the action")?;

    if !ended_within(&mut child, ACTION_LIMIT) {
        let stopped = child.kill().and_then(|()| child.wait());
        return Err(Stop::Setup(format!(
            "the action ran for {} s and was stopped: {stopped:?}",
            ACTION_LIMIT.as_secs()
        )));
    }

    let outcome = fs::read(&outcome_file).or_setup("reading the outcome of the action")?;
    serde_json::from_slice(&outcome).or_setup("parsing the outcome of the action")
}

/// A chain of cardano-testnet, which stops when this value is dropped.
struct LocalChain {
    testnet: Child,
    directory: PathBuf,
    cli: PathBuf,
}

impl LocalChain {
    /// Starts a chain of `protocol` in a new directory under `directory`.
    fn at(protocol: Protocol, programs: &Path, directory: &Path) -> Result<Self, String> {
        match protocol {
            Protocol::Twelve => Self::start(
                programs,
                "--output-dir",
                &directory.join("protocol-12"),
                |chain| chain.check_protocol("Dijkstra", 12),
            ),
            Protocol::ElevenToTwelve => {
                let chain = directory.join("protocol-11-to-12");
                run(Command::new(programs.join("cardano-testnet"))
                    .args(["create-env", "--output"])
                    .arg(&chain)
                    .env("CARDANO_CLI", programs.join("cardano-cli"))
                    .env("CARDANO_NODE", programs.join("cardano-node")))?;
                protocol_step::configure(&chain)?;

                Self::start(programs, "--node-env", &chain, |chain| {
                    chain.check_protocol("Conway", 11)
                })
            }
        }
    }

    /// Starts a chain in `directory`, which is the value of the `option` of
    /// cardano-testnet, and waits until it is `ready`.
    fn start(
        programs: &Path,
        option: &str,
        directory: &Path,
        ready: impl Fn(&Chain) -> Result<(), Stop>,
    ) -> Result<Self, String> {
        let log = directory.with_extension("log");
        let output = File::create(&log).map_err(|error| format!("creating a log: {error}"))?;
        let errors = output
            .try_clone()
            .map_err(|error| format!("creating a log: {error}"))?;
        let cli = programs.join("cardano-cli");

        let testnet = Command::new(programs.join("cardano-testnet"))
            .args(["cardano", option])
            .arg(directory)
            .env("CARDANO_CLI", &cli)
            .env("CARDANO_NODE", programs.join("cardano-node"))
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(errors)
            .spawn()
            .map_err(|error| format!("starting cardano-testnet failed: {error}"))?;
        let mut local = Self {
            testnet,
            directory: directory.to_path_buf(),
            cli,
        };

        let files = directory.with_extension("files");
        let start = Instant::now();
        loop {
            let state = Chain::open(directory, &local.cli, &files).and_then(|chain| ready(&chain));

            match state {
                Ok(()) => return Ok(local),
                Err(stop) if start.elapsed() > START_LIMIT => {
                    return Err(format!("the local chain did not start: {stop:?}"));
                }
                Err(_) => {}
            }
            if let Ok(Some(status)) = local.testnet.try_wait() {
                let log = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("cardano-testnet ended with {status}: {log}"));
            }

            sleep(Duration::from_secs(1));
        }
    }
}

impl Drop for LocalChain {
    fn drop(&mut self) {
        let interrupted = Command::new("kill")
            .args(["-INT", &self.testnet.id().to_string()])
            .status();

        if !(interrupted.is_ok_and(|status| status.success())
            && ended_within(&mut self.testnet, STOP_LIMIT))
        {
            let stopped = self.testnet.kill().and_then(|()| self.testnet.wait());
            eprintln!("cardano-testnet did not stop on an interrupt: {stopped:?}");
        }
    }
}

fn ended_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();

    while start.elapsed() < limit {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        sleep(Duration::from_millis(200));
    }

    false
}

/// Runs a command and returns what it printed.
fn run(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|error| format!("starting {command:?} failed: {error}"))?;

    if output.status.success() {
        String::from_utf8(output.stdout).map_err(|error| format!("{command:?}: {error}"))
    } else {
        Err(format!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}
