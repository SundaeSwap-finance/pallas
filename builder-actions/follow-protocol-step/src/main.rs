//! Follows the chain while it steps from protocol 11 to 12 and compares its
//! blocks and a transaction from each side of the step.

use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action;
use builder_actions::chain::{Chain, Tip};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::protocol_step::{Block, compare, stepped};
use builder_actions::transactions::{COMPARED, sample};
use pallas::ledger::traverse::MultiEraBlock;

use crate::blocks::Blocks;
use crate::contents::{contents, outputs};

#[path = "../../read-transactions/src/blocks.rs"]
mod blocks;
#[path = "../../read-transactions/src/contents.rs"]
mod contents;

fn main() -> ExitCode {
    action::main(follow)
}

async fn follow(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let start = chain.tip()?;
    let mut following = Blocks::after(&chain, &start).await?;

    let proposal = chain.hard_fork_proposal()?;
    let proposal_outputs = chain.submit(&proposal, 1)?;

    let mut blocks = vec![];
    let mut tips = vec![];
    loop {
        blocks.push(following.next().await?);
        let tip = chain.epoch_tip()?;
        let done = stepped(&tip)?;
        tips.push(tip);
        if done {
            break;
        }
    }
    chain.check_protocol("Dijkstra", 12)?;

    let (sample, sample_outputs) = sample(&chain)?;
    let end = chain.epoch_tip()?;
    blocks.extend(following.up_to(&end.tip).await?);
    tips.push(end);

    let blocks = blocks
        .iter()
        .map(|block| MultiEraBlock::decode(block))
        .collect::<Result<Vec<_>, _>>()
        .or_gap("MultiEraBlock::decode")?;
    let read: Vec<Block> = blocks.iter().map(read).collect();
    let mut checked = compare(&tips, &read)?;

    let transactions: Vec<_> = blocks.iter().flat_map(|block| block.txs()).collect();
    for (name, reference, reference_outputs) in [
        (
            "a transaction before the step that proposes the hard fork",
            proposal,
            proposal_outputs,
        ),
        (
            "a transaction after the step with a mint and metadata",
            sample,
            sample_outputs,
        ),
    ] {
        let id = &reference.contents.id;
        let transaction = transactions
            .iter()
            .find(|transaction| transaction.hash().to_string() == *id)
            .ok_or_else(|| Stop::Gap(format!("no block pallas read holds transaction {id}")))?;

        same(
            &format!("the outputs of {name}"),
            &reference_outputs,
            &outputs(transaction)?,
        )?;
        checked.push(same(name, &reference.contents, &contents(transaction)?)?);
    }

    checked.push(format!("each by its {}", COMPARED.join(", ")));
    Ok(checked)
}

fn read(block: &MultiEraBlock) -> Block {
    Block {
        tip: Tip {
            block: block.number(),
            hash: block.hash().to_string(),
            slot: block.slot(),
        },
        era: block.era().to_string(),
        previous_hash: block.header().previous_hash().map(|hash| hash.to_string()),
    }
}
