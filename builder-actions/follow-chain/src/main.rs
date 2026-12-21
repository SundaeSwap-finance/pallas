//! Follows the chain from its first block and compares its tips.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use builder_actions::action::{self, answer};
use builder_actions::chain::{Chain, Tip};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use pallas::ledger::traverse::MultiEraBlock;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::Point;
use pallas::network::miniprotocols::chainsync::{N2CClient, NextResponse};

const BLOCKS_AFTER_FIRST_TIP: u64 = 3;

fn main() -> ExitCode {
    action::main(follow)
}

async fn follow(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let sync = client.chainsync();
    answer("chainsync intersect_origin", sync.intersect_origin()).await?;

    let first = chain.tip()?;
    let mut blocks = vec![];
    let mut checked = vec![];
    follow_to(sync, &mut blocks, &first).await?;
    checked.push(same(
        &format!("the tip at block {}", first.block),
        &Some(&first),
        &blocks.last(),
    )?);

    let mut later = chain.tip()?;
    while later.block < first.block + BLOCKS_AFTER_FIRST_TIP {
        tokio::time::sleep(Duration::from_secs(1)).await;
        later = chain.tip()?;
    }
    follow_to(sync, &mut blocks, &later).await?;
    checked.push(same(
        &format!("the later tip at block {}", later.block),
        &Some(&later),
        &blocks.last(),
    )?);

    Ok(checked)
}

/// Reads blocks until the last one has the number of `target`.
async fn follow_to(sync: &mut N2CClient, blocks: &mut Vec<Tip>, target: &Tip) -> Result<(), Stop> {
    while blocks.last().is_none_or(|last| last.block < target.block) {
        let next = answer(
            "chainsync request_or_await_next",
            sync.request_or_await_next(),
        )
        .await?;

        match next {
            NextResponse::RollForward(content, _) => {
                let block = MultiEraBlock::decode(&content).or_gap("MultiEraBlock::decode")?;
                let previous = block.header().previous_hash().map(|hash| hash.to_string());

                if let Some(last) = blocks.last()
                    && previous.as_ref() != Some(&last.hash)
                {
                    return Err(Stop::Gap(format!(
                        "block {} names the previous block {previous:?}, not {}",
                        block.number(),
                        last.hash
                    )));
                }

                blocks.push(Tip {
                    block: block.number(),
                    hash: block.hash().to_string(),
                    slot: block.slot(),
                });
            }
            NextResponse::RollBackward(Point::Origin, _) => blocks.clear(),
            NextResponse::RollBackward(Point::Specific(slot, _), _) => {
                blocks.retain(|block| block.slot <= slot);
            }
            NextResponse::Await => {}
        }
    }

    Ok(())
}
