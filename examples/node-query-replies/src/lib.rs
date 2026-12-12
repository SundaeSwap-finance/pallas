//! Writes the bytes of a node's local state query replies to a directory.

use std::fs;
use std::future::Future;
use std::io;
use std::path::Path;
use std::time::Duration;

use pallas_network::miniprotocols::localstate::queries_v16::{
    BlockQuery, Era, HardForkQuery, LedgerQuery, Request,
};
use tokio::time::Instant;

/// The era number of Dijkstra, the era whose replies the writer asks for.
pub const DIJKSTRA: Era = 7;

/// A local state query the writer sends, in the order it sends them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    CurrentEra,
    ChainPoint,
    ChainBlockNo,
    EpochNo,
    CurrentPParams,
    UTxOWhole,
}

impl Query {
    /// Every query the writer sends.
    pub const ALL: [Query; 6] = [
        Query::CurrentEra,
        Query::ChainPoint,
        Query::ChainBlockNo,
        Query::EpochNo,
        Query::CurrentPParams,
        Query::UTxOWhole,
    ];

    /// The query's name in the node's local state query protocol.
    pub fn name(self) -> &'static str {
        match self {
            Query::CurrentEra => "GetCurrentEra",
            Query::ChainPoint => "GetChainPoint",
            Query::ChainBlockNo => "GetChainBlockNo",
            Query::EpochNo => "GetEpochNo",
            Query::CurrentPParams => "GetCurrentPParams",
            Query::UTxOWhole => "GetUTxOWhole",
        }
    }

    /// The request the writer sends for the query to a ledger state in `era`.
    pub fn request(self, era: Era) -> Request {
        let block = |query| Request::LedgerQuery(LedgerQuery::BlockQuery(era, query));
        match self {
            Query::CurrentEra => {
                Request::LedgerQuery(LedgerQuery::HardForkQuery(HardForkQuery::GetCurrentEra))
            }
            Query::ChainPoint => Request::GetChainPoint,
            Query::ChainBlockNo => Request::GetChainBlockNo,
            Query::EpochNo => block(BlockQuery::GetEpochNo),
            Query::CurrentPParams => {
                block(BlockQuery::GetCBOR(Box::new(BlockQuery::GetCurrentPParams)))
            }
            Query::UTxOWhole => block(BlockQuery::GetCBOR(Box::new(BlockQuery::GetUTxOWhole))),
        }
    }
}

/// Writes each reply to `dir` as `<query name>.cbor` and the era they answer
/// in `source.json`, creating `dir`.
pub fn write(dir: &Path, era: Era, replies: &[(Query, Vec<u8>)]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    for (query, reply) in replies {
        fs::write(dir.join(format!("{}.cbor", query.name())), reply)?;
    }
    fs::write(dir.join("source.json"), format!("{{\"era\": {era}}}\n"))
}

/// Runs `attempt` every `every` until it succeeds or `within` has passed,
/// giving the last reason it failed.
pub async fn wait_for<T, F, Fut>(
    within: Duration,
    every: Duration,
    mut attempt: F,
) -> Result<T, String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let start = Instant::now();
    loop {
        match attempt().await {
            Ok(found) => return Ok(found),
            Err(reason) if start.elapsed() >= within => {
                return Err(format!("waited {}s, {reason}", within.as_secs()));
            }
            Err(_) => tokio::time::sleep(every).await,
        }
    }
}
