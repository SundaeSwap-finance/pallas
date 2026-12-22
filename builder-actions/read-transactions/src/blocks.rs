//! The blocks of the chain as pallas follows it.

use builder_actions::action::answer;
use builder_actions::chain::{Chain, Tip};
use builder_actions::outcome::{IntoStop, Stop};
use pallas::ledger::traverse::MultiEraBlock;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::Point;
use pallas::network::miniprotocols::chainsync::NextResponse;

/// Reads the blocks after `start` up to `end`.
pub async fn blocks_after(chain: &Chain, start: &Tip, end: &Tip) -> Result<Vec<Vec<u8>>, Stop> {
    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let sync = client.chainsync();
    let start_hash = hex::decode(&start.hash).or_setup("reading a block hash")?;
    let start = Point::Specific(start.slot, start_hash);
    answer("chainsync find_intersect", sync.find_intersect(vec![start])).await?;

    let mut blocks = vec![];

    loop {
        let next = answer(
            "chainsync request_or_await_next",
            sync.request_or_await_next(),
        )
        .await?;

        if let NextResponse::RollForward(content, _) = next {
            let number = MultiEraBlock::decode(&content)
                .or_gap("MultiEraBlock::decode")?
                .number();
            blocks.push(content.to_vec());

            if number >= end.block {
                return Ok(blocks);
            }
        }
    }
}
