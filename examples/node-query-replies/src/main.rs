use std::process::ExitCode;
use std::time::Duration;

use node_query_replies::{DIJKSTRA, Query, Verdict, exit_code, line, wait_for};
use pallas_codec::utils::AnyCbor;
use pallas_network::facades::NodeClient;
use pallas_network::miniprotocols::localstate::queries_v16;

const USAGE: &str =
    "usage: node-query-replies <node socket> <network magic> [<seconds to wait for the node>]";

/// How long one query may take before its reply counts as missing.
const QUERY_SECONDS: u64 = 600;

/// How long the probe waits between two tries to reach the node in the Dijkstra
/// era.
const RETRY_SECONDS: u64 = 5;

fn main() -> ExitCode {
    println!(
        "node-query-replies built from pallas {}",
        option_env!("GITHUB_SHA").unwrap_or("unknown")
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (socket, magic, wait) = match parse(&args) {
        Ok(parsed) => parsed,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("cannot start the runtime, {error}");
            return ExitCode::from(2);
        }
    };
    let verdicts = runtime.block_on(probe(&socket, magic, wait));
    ExitCode::from(exit_code(&verdicts))
}

fn parse(args: &[String]) -> Result<(String, u64, Duration), String> {
    let (socket, magic, wait) = match args {
        [socket, magic] => (socket, magic, "600"),
        [socket, magic, wait] => (socket, magic, wait.as_str()),
        _ => {
            return Err(format!(
                "expected two or three arguments, found {}",
                args.len()
            ));
        }
    };
    let magic = magic
        .parse()
        .map_err(|e| format!("network magic {magic}, {e}"))?;
    let wait = wait
        .parse()
        .map_err(|e| format!("seconds to wait {wait}, {e}"))?;
    Ok((socket.clone(), magic, Duration::from_secs(wait)))
}

/// Sends every query to one ledger state of the node at `socket` and prints a
/// line per reply.
async fn probe(socket: &str, magic: u64, wait: Duration) -> Vec<Verdict> {
    let reached = wait_for(wait, Duration::from_secs(RETRY_SECONDS), || {
        reach(socket, magic)
    })
    .await;
    let mut client = match reached {
        Ok(client) => client,
        Err(reason) => return cannot_tell_all(&format!("the node is not ready, {reason}")),
    };
    let mut verdicts = Vec::new();
    for query in Query::ALL {
        let request = AnyCbor::from_encode(query.request(DIJKSTRA));
        let sent = tokio::time::timeout(
            Duration::from_secs(QUERY_SECONDS),
            client.statequery().query_any(request),
        )
        .await;
        let verdict = match sent {
            Ok(Ok(reply)) => query.judge(reply.raw_bytes()),
            Ok(Err(error)) => Verdict::CannotTell(format!("the query failed, {error}")),
            Err(_) => Verdict::CannotTell(format!("no reply within {QUERY_SECONDS}s")),
        };
        println!("{}", line(query, &verdict));
        let lost = matches!(verdict, Verdict::CannotTell(_));
        verdicts.push(verdict);
        if lost {
            for rest in &Query::ALL[verdicts.len()..] {
                let verdict = Verdict::CannotTell(format!("{} went unanswered", query.name()));
                println!("{}", line(*rest, &verdict));
                verdicts.push(verdict);
            }
            break;
        }
    }
    client.abort().await;
    verdicts
}

/// Connects to the node and acquires its tip, once the node's ledger is in the
/// Dijkstra era.
async fn reach(socket: &str, magic: u64) -> Result<NodeClient, String> {
    let mut client = NodeClient::connect(socket, magic)
        .await
        .map_err(|e| format!("cannot connect to {socket}, {e}"))?;
    let state = client.statequery();
    if let Err(error) = state.acquire(None).await {
        client.abort().await;
        return Err(format!("cannot acquire the tip, {error}"));
    }
    match queries_v16::get_current_era(client.statequery()).await {
        Ok(era) if era == DIJKSTRA => Ok(client),
        Ok(era) => {
            client.abort().await;
            Err(format!("the node is in era {era}, not {DIJKSTRA}"))
        }
        Err(error) => {
            client.abort().await;
            Err(format!("cannot read the era, {error}"))
        }
    }
}

fn cannot_tell_all(reason: &str) -> Vec<Verdict> {
    Query::ALL
        .iter()
        .map(|query| {
            let verdict = Verdict::CannotTell(reason.to_string());
            println!("{}", line(*query, &verdict));
            verdict
        })
        .collect()
}
