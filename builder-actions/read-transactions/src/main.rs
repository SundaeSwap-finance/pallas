//! Reads transactions from the blocks of the chain and compares their contents.

use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action;
use builder_actions::chain::Chain;
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::{COMPARED, sample, script_spend, with_sub_transaction};
use pallas::ledger::traverse::MultiEraBlock;

use crate::blocks::Blocks;
use crate::contents::{contents, outputs};

mod blocks;
mod contents;

fn main() -> ExitCode {
    action::main(read)
}

async fn read(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let before = chain.tip()?;

    let (sample, sample_outputs) = sample(&chain)?;
    let spend = script_spend(&chain, &sample.contents.id)?;
    let spend_outputs = chain.submit(&spend, 2)?;
    let outer = with_sub_transaction(&chain)?;
    let mut outer_outputs = chain.submit(&outer, 2)?;
    for sub in &outer.contents.sub_transactions {
        let outputs = chain
            .confirmed_outputs(&sub.id, 1)?
            .ok_or(&sub.id)
            .or_setup("waiting for a sub-transaction")?;
        outer_outputs.extend(outputs);
    }

    let blocks = Blocks::after(&chain, &before)
        .await?
        .up_to(&chain.tip()?)
        .await?;
    let blocks = blocks
        .iter()
        .map(|block| MultiEraBlock::decode(block))
        .collect::<Result<Vec<_>, _>>()
        .or_gap("MultiEraBlock::decode")?;
    let transactions: Vec<_> = blocks.iter().flat_map(|block| block.txs()).collect();

    let mut checked = vec![];

    for (name, reference, reference_outputs) in [
        (
            "a transaction with a mint and metadata",
            sample,
            sample_outputs,
        ),
        ("a transaction that spends a script", spend, spend_outputs),
        (
            "a transaction with a sub-transaction and guards",
            outer,
            outer_outputs,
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
