use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use node_query_replies::{DIJKSTRA, Query, wait_for, write};
use pallas_codec::utils::AnyCbor;
use pallas_network::facades::NodeClient;
use pallas_network::miniprotocols::localstate::queries_v16;

const USAGE: &str = "usage: node-query-replies <node socket> <network magic> <directory> [<seconds to wait for the node>]";

/// How long one query may take before its reply counts as missing.
const QUERY_SECONDS: u64 = 600;

/// How long the writer waits between two tries to reach the node in the
/// Dijkstra era.
const RETRY_SECONDS: u64 = 5;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (socket, magic, dir, wait) = match parse(&args) {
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
    match runtime.block_on(run(&socket, magic, &dir, wait)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(2)
        }
    }
}

fn parse(args: &[String]) -> Result<(String, u64, PathBuf, Duration), String> {
    let (socket, magic, dir, wait) = match args {
        [socket, magic, dir] => (socket, magic, dir, "600"),
        [socket, magic, dir, wait] => (socket, magic, dir, wait.as_str()),
        _ => {
            return Err(format!(
                "expected three or four arguments, found {}",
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
    Ok((
        socket.clone(),
        magic,
        PathBuf::from(dir),
        Duration::from_secs(wait),
    ))
}

/// Sends every query to one ledger state of the node at `socket` and writes the
/// replies to `dir` once every query has one.
async fn run(socket: &str, magic: u64, dir: &Path, wait: Duration) -> Result<(), String> {
    let mut client = wait_for(wait, Duration::from_secs(RETRY_SECONDS), || {
        reach(socket, magic)
    })
    .await
    .map_err(|reason| format!("the node is not ready, {reason}"))?;
    let replies = ask(&mut client).await;
    client.abort().await;
    let replies = replies?;
    write(dir, DIJKSTRA, &replies).map_err(|e| format!("cannot write {}, {e}", dir.display()))?;
    for (query, reply) in &replies {
        println!("{} {} bytes", query.name(), reply.len());
    }
    Ok(())
}

/// The reply of the node to each query, in the order sent.
async fn ask(client: &mut NodeClient) -> Result<Vec<(Query, Vec<u8>)>, String> {
    let mut replies = Vec::new();
    for query in Query::ALL {
        let request = AnyCbor::from_encode(query.request(DIJKSTRA));
        let reply = tokio::time::timeout(
            Duration::from_secs(QUERY_SECONDS),
            client.statequery().query_any(request),
        )
        .await
        .map_err(|_| format!("{} had no reply within {QUERY_SECONDS}s", query.name()))?
        .map_err(|e| format!("{} failed, {e}", query.name()))?;
        replies.push((query, reply.raw_bytes().to_vec()));
    }
    Ok(replies)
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
