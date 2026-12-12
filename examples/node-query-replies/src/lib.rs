//! Judges whether pallas reads a node's local state query replies back to the
//! bytes the node sent.
#![cfg(feature = "unstable")]

use std::any::Any;
use std::future::Future;
use std::panic;
use std::time::Duration;

use pallas_codec::minicbor::{self, Decode, Encode};
use pallas_codec::utils::CborWrap;
use pallas_network::miniprotocols::Point;
use pallas_network::miniprotocols::localstate::queries_v16::{
    BlockQuery, ChainBlockNumber, DijkstraProtocolParam, Era, HardForkQuery, LedgerQuery, Request,
    dijkstra,
};
use tokio::time::Instant;

/// The era number of Dijkstra, the era whose replies the probe reads.
pub const DIJKSTRA: Era = 7;

/// A local state query the probe sends, in the order it sends them.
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
    /// Every query the probe sends.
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

    /// The request the probe sends for the query to a ledger state in `era`.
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

    /// The name of the type pallas reads the query's reply as.
    pub fn read_as(self) -> &'static str {
        match self {
            Query::CurrentEra => "Era",
            Query::ChainPoint => "Point",
            Query::ChainBlockNo => "ChainBlockNumber",
            Query::EpochNo => "(u32,)",
            Query::CurrentPParams => "(CborWrap<DijkstraProtocolParam>,)",
            Query::UTxOWhole => "(CborWrap<dijkstra::UTxOWhole>,)",
        }
    }

    /// The verdict on `reply` read as the type [`Query::read_as`] names.
    pub fn judge(self, reply: &[u8]) -> Verdict {
        match self {
            Query::CurrentEra => verdict::<Era>(reply),
            Query::ChainPoint => verdict::<Point>(reply),
            Query::ChainBlockNo => verdict::<ChainBlockNumber>(reply),
            Query::EpochNo => verdict::<(u32,)>(reply),
            Query::CurrentPParams => verdict::<(CborWrap<DijkstraProtocolParam>,)>(reply),
            Query::UTxOWhole => verdict::<(CborWrap<dijkstra::UTxOWhole>,)>(reply),
        }
    }
}

/// What the probe found for one reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The re-encoding of the decoded value is the node's `len` bytes.
    Same { len: usize },
    /// The reply decodes, and its re-encoding differs from the node's bytes.
    Differs {
        ours: usize,
        theirs: usize,
        at: usize,
    },
    /// pallas refuses the reply, with pallas's error.
    Refused(String),
    /// The probe has no reply to judge, for the reason given.
    CannotTell(String),
}

/// The verdict on `reply` decoded as `T` and encoded again from the decoded
/// value.
pub fn verdict<T>(reply: &[u8]) -> Verdict
where
    T: for<'b> Decode<'b, ()> + Encode<()>,
{
    let value = match panic::catch_unwind(|| minicbor::decode::<T>(reply)) {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => return Verdict::Refused(error.to_string()),
        Err(payload) => {
            return Verdict::Refused(format!(
                "the decoder panicked, {}",
                panic_message(&*payload)
            ));
        }
    };
    let ours = match minicbor::to_vec(&value) {
        Ok(ours) => ours,
        Err(error) => return Verdict::Refused(format!("the encoder failed, {error}")),
    };
    if ours == reply {
        return Verdict::Same { len: ours.len() };
    }
    let at = ours
        .iter()
        .zip(reply)
        .position(|(a, b)| a != b)
        .unwrap_or(ours.len().min(reply.len()));
    Verdict::Differs {
        ours: ours.len(),
        theirs: reply.len(),
        at,
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("with a payload that is not text")
}

/// The line the probe prints for one query, opening with PASS or FAIL.
pub fn line(query: Query, verdict: &Verdict) -> String {
    let (name, read_as) = (query.name(), query.read_as());
    match verdict {
        Verdict::Same { len } => {
            format!("PASS {name} read as {read_as}: {len} bytes re-encode the same")
        }
        Verdict::Differs { ours, theirs, at } => format!(
            "FAIL {name} read as {read_as}: re-encoding differs, {ours} bytes against the node's {theirs}, first difference at byte {at}"
        ),
        Verdict::Refused(error) => {
            format!("FAIL {name} read as {read_as}: pallas refuses the reply, {error}")
        }
        Verdict::CannotTell(reason) => {
            format!("FAIL {name} read as {read_as}: cannot tell, {reason}")
        }
    }
}

/// The probe's exit status: 0 when every reply passed, 2 when any reply could
/// not be judged, and 1 otherwise.
pub fn exit_code(verdicts: &[Verdict]) -> u8 {
    if verdicts.is_empty() || verdicts.iter().any(|v| matches!(v, Verdict::CannotTell(_))) {
        2
    } else if verdicts.iter().all(|v| matches!(v, Verdict::Same { .. })) {
        0
    } else {
        1
    }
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
