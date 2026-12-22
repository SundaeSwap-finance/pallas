//! Maps the blocks, the transactions and the UTxO of the chain onto UTxO RPC v1
//! and compares the messages.

use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::{Chain, Unspent};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::{
    Transaction, sample, script_spend, with_sub_transaction, with_wide_integers,
};
use builder_actions::utxorpc;
use pallas::codec::minicbor;
use pallas::interop::utxorpc::v1::Mapper;
use pallas::interop::utxorpc::{LedgerContext, TxoRef, UtxoMap};
use pallas::ledger::addresses::Address;
use pallas::ledger::traverse::{Era, MultiEraBlock, MultiEraOutput};
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::localstate::queries_v16::dijkstra::get_utxo_whole;
use pallas::network::miniprotocols::localstate::queries_v16::get_current_era;
use serde_json::Value;

use crate::blocks::Blocks;

#[path = "../../read-transactions/src/blocks.rs"]
mod blocks;

/// The fields of a transaction and of its outputs that are compared.
const COMPARED: &str = "id, inputs, collateral, fee, mint, metadata, guards, redeemers, \
     sub-transactions and outputs with their assets, datums and reference scripts";

/// A ledger that holds no outputs and no times.
#[derive(Clone)]
struct NoLedger;

impl LedgerContext for NoLedger {
    fn get_utxos(&self, _: &[TxoRef]) -> Option<UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _: u64) -> Option<u64> {
        None
    }
}

fn main() -> ExitCode {
    action::main(map)
}

async fn map(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let before = chain.tip()?;

    let (sample, outputs) = sample(&chain)?;
    let sample_outputs = chain.unspent_of(&outputs)?;
    let spend = script_spend(&chain, &sample.contents.id)?;
    let spend_outputs = chain.unspent_of(&chain.submit(&spend, 2)?)?;
    let outer = with_sub_transaction(&chain)?;
    let mut outputs = chain.submit(&outer, 2)?;
    for sub in &outer.contents.sub_transactions {
        let confirmed = chain
            .confirmed_outputs(&sub.id, 1)?
            .ok_or(&sub.id)
            .or_setup("waiting for a sub-transaction")?;
        outputs.extend(confirmed);
    }
    let outer_outputs = chain.unspent_of(&outputs)?;
    let (wide, outputs) = with_wide_integers(&chain)?;
    let wide_outputs = chain.unspent_of(&outputs)?;

    let tip = chain.tip()?;
    let blocks = Blocks::after(&chain, &before)
        .await?
        .up_to(&tip)
        .await?
        .iter()
        .map(|block| map_block(block))
        .collect::<Result<Vec<_>, _>>()?;
    let last = blocks
        .last()
        .map(|block| utxorpc::block(block).or_gap("reading a mapped block"))
        .transpose()?;

    let mut checked = vec![same(
        &format!("the number, hash and slot of block {}", tip.block),
        &Some(&tip),
        &last,
    )?];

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
        (
            "a transaction with integers beyond i64 in a quantity and a datum",
            wide,
            wide_outputs,
        ),
    ] {
        let reference = without_era(reference.contents);
        let message = transactions(&blocks)
            .find(|message| {
                utxorpc::transaction(message).is_ok_and(|mapped| mapped.id == reference.id)
            })
            .ok_or_else(|| Stop::Gap(format!("no mapped block holds {}", reference.id)))?;
        let answer = utxorpc::transaction(message).or_gap("reading a mapped transaction")?;
        let answer_outputs =
            utxorpc::outputs(message, &address).or_gap("reading mapped outputs")?;

        same(
            &format!("the outputs of {name}"),
            &reference_outputs,
            &answer_outputs,
        )?;
        checked.push(same(name, &reference, &answer)?);
    }
    checked.push(format!("each by its {COMPARED}"));

    let answer = whole_utxo(&chain).await?;
    let reference = chain.unspent(&["--whole-utxo"])?;
    checked.push(same(
        &format!("the whole UTxO of {} outputs", reference.outputs.len()),
        &reference,
        &answer,
    )?);

    Ok(checked)
}

fn map_block(cbor: &[u8]) -> Result<Value, Stop> {
    let block = MultiEraBlock::decode(cbor).or_gap("MultiEraBlock::decode")?;
    let message = Mapper::new(NoLedger).map_block(&block);
    serde_json::to_value(message).or_gap("writing a mapped block as JSON")
}

/// The `Tx` messages of `Block` messages.
fn transactions(blocks: &[Value]) -> impl Iterator<Item = &Value> {
    blocks
        .iter()
        .flat_map(|block| block["body"]["tx"].as_array())
        .flatten()
}

/// The transaction with no era, which a `Tx` message does not name.
fn without_era(transaction: Transaction) -> Transaction {
    Transaction {
        era: String::new(),
        sub_transactions: transaction
            .sub_transactions
            .into_iter()
            .map(without_era)
            .collect(),
        ..transaction
    }
}

fn address(bytes: &[u8]) -> Result<String, String> {
    Address::from_bytes(bytes)
        .map(|address| address.to_string())
        .map_err(|error| error.to_string())
}

/// Queries the whole UTxO and maps each output.
async fn whole_utxo(chain: &Chain) -> Result<Unspent, Stop> {
    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let state = client.statequery();
    answer("localstate acquire", state.acquire(None)).await?;
    let era = answer("get_current_era", get_current_era(state)).await?;
    let reply = answer("get_utxo_whole", get_utxo_whole(state, era)).await?;

    let mut unspent = Unspent::default();
    for (input, output) in reply.iter() {
        let id = format!("{}#{}", input.transaction_id, u64::from(&input.index));
        let cbor = minicbor::to_vec(output).or_gap("encoding a queried output")?;
        let output =
            MultiEraOutput::decode(Era::Dijkstra, &cbor).or_gap("MultiEraOutput::decode")?;
        let message = Mapper::new(NoLedger).map_tx_output(&output, None);
        let message = serde_json::to_value(message).or_gap("writing a mapped output as JSON")?;
        unspent
            .insert(id, &message, &address)
            .or_gap("reading a mapped output")?;
    }

    Ok(unspent)
}

#[cfg(test)]
mod tests {
    use builder_actions::chain::{parse_inline_datums, parse_outputs};
    use pallas::ledger::traverse::MultiEraTx;

    use super::*;

    fn mapped(file: &str) -> Value {
        let file: Value = serde_json::from_str(file).unwrap();
        let cbor = hex::decode(file["cborHex"].as_str().unwrap()).unwrap();
        let transaction = MultiEraTx::decode_for_era(Era::Dijkstra, &cbor).unwrap();
        serde_json::to_value(Mapper::new(NoLedger).map_tx(&transaction)).unwrap()
    }

    #[test]
    fn mapped_transactions_equal_the_views_of_cardano_cli() {
        for (file, view) in [
            (
                include_str!("../../testdata/sample.tx.json"),
                include_str!("../../testdata/sample.view.json"),
            ),
            (
                include_str!("../../testdata/spend.tx.json"),
                include_str!("../../testdata/spend.view.json"),
            ),
            (
                include_str!("../../testdata/outer.tx.json"),
                include_str!("../../testdata/outer.view.json"),
            ),
        ] {
            let answer = utxorpc::transaction(&mapped(file)).unwrap();
            let view = serde_json::from_str(view).unwrap();
            let reference = without_era(Transaction::from_view(&answer.id, &view).unwrap());

            assert_eq!(answer, reference);
        }
    }

    #[test]
    fn mapped_outputs_equal_the_unspent_outputs_of_cardano_cli() {
        let file = include_str!("../../testdata/utxo.json");
        let reference = parse_outputs(file).unwrap();
        let datums = parse_inline_datums(file).unwrap();
        let message = mapped(include_str!("../../testdata/sample.tx.json"));
        let id = utxorpc::transaction(&message).unwrap().id;
        let answer = utxorpc::outputs(&message, &address).unwrap();

        for index in [0, 2, 3, 4] {
            let id = format!("{id}#{index}");
            assert_eq!(answer.outputs[&id], reference[&id]);
            assert_eq!(answer.inline_datums.get(&id), datums.get(&id));
        }
    }
}
