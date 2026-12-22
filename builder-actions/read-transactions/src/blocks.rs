//! The blocks of the chain as pallas follows it.

use builder_actions::action::answer;
use builder_actions::chain::{Chain, Tip};
use builder_actions::outcome::{IntoStop, Stop};
use pallas::ledger::traverse::MultiEraBlock;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::Point;
use pallas::network::miniprotocols::chainsync::NextResponse;

/// The blocks after a point, in the order of the chain.
pub struct Blocks {
    client: NodeClient,
}

impl Blocks {
    pub async fn after(chain: &Chain, start: &Tip) -> Result<Self, Stop> {
        let connect = NodeClient::connect(&chain.socket, chain.magic);
        let mut client = answer("NodeClient::connect", connect).await?;
        let start_hash = hex::decode(&start.hash).or_setup("reading a block hash")?;
        let start = Point::Specific(start.slot, start_hash);
        let find = client.chainsync().find_intersect(vec![start]);
        answer("chainsync find_intersect", find).await?;

        Ok(Self { client })
    }

    /// Reads the CBOR of the next block, once it is on the chain.
    pub async fn next(&mut self) -> Result<Vec<u8>, Stop> {
        loop {
            let next = self.client.chainsync().request_or_await_next();
            let next = answer("chainsync request_or_await_next", next).await?;

            if let NextResponse::RollForward(content, _) = next {
                return Ok(content.to_vec());
            }
        }
    }

    /// Reads the blocks from the next one to `end`.
    pub async fn up_to(&mut self, end: &Tip) -> Result<Vec<Vec<u8>>, Stop> {
        let mut blocks = vec![];

        loop {
            let block = self.next().await?;
            let number = MultiEraBlock::decode(&block)
                .or_gap("MultiEraBlock::decode")?
                .number();
            blocks.push(block);

            if number >= end.block {
                return Ok(blocks);
            }
        }
    }
}
