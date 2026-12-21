//! Reads transactions from the blocks of the chain and compares their contents.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::{Assets, Chain, Output, Outputs, Script, Tip};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::{
    COMPARED, Redeemer, Transaction, sample, script_spend, with_sub_transaction,
};
use pallas::ledger::primitives::conway::DatumOption;
use pallas::ledger::primitives::dijkstra::{Guards, ScriptRef};
use pallas::ledger::primitives::{BigInt, Metadatum, PlutusData, StakeCredential};
use pallas::ledger::traverse::{
    MultiEraBlock, MultiEraOutput, MultiEraPolicyAssets, MultiEraRedeemer, MultiEraScriptRef,
    MultiEraSigners, MultiEraTx,
};
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::Point;
use pallas::network::miniprotocols::chainsync::NextResponse;
use serde_json::{Value, json};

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

    let blocks = blocks_after(&chain, &before, &chain.tip()?).await?;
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

/// Reads the blocks after `start` up to `end`.
async fn blocks_after(chain: &Chain, start: &Tip, end: &Tip) -> Result<Vec<Vec<u8>>, Stop> {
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

fn contents(transaction: &MultiEraTx) -> Result<Transaction, Stop> {
    let ids = |inputs: Vec<pallas::ledger::traverse::MultiEraInput>| {
        let mut ids: Vec<_> = inputs
            .iter()
            .map(|input| format!("{}#{}", input.hash(), input.index()))
            .collect();
        ids.sort();
        ids
    };
    let inputs = ids(transaction.inputs());

    Ok(Transaction {
        id: transaction.hash().to_string(),
        era: transaction.era().to_string(),
        collateral: ids(transaction.collateral()),
        fee: transaction.fee(),
        mint: assets(&transaction.mints()),
        metadata: transaction
            .metadata()
            .as_alonzo()
            .into_iter()
            .flat_map(|metadata| metadata.iter())
            .map(|(label, value)| (label.to_string(), metadatum(value)))
            .collect(),
        guards: guards(&transaction.required_signers())?,
        required_top_level_guards: transaction
            .required_top_level_guards()
            .into_iter()
            .flat_map(|guards| guards.keys())
            .map(credential)
            .collect(),
        redeemers: transaction
            .redeemers()
            .iter()
            .map(|item| redeemer(item, &inputs))
            .collect::<Result<_, _>>()?,
        sub_transactions: transaction
            .sub_transactions()
            .iter()
            .map(contents)
            .collect::<Result<_, _>>()?,
        inputs,
    })
}

/// The outputs of a transaction and of its sub-transactions.
fn outputs(transaction: &MultiEraTx) -> Result<Outputs, Stop> {
    let mut all = Outputs::new();

    for (index, item) in transaction.outputs().iter().enumerate() {
        all.insert(format!("{}#{index}", transaction.hash()), output(item)?);
    }
    for sub in transaction.sub_transactions() {
        all.extend(outputs(&sub)?);
    }

    Ok(all)
}

fn output(output: &MultiEraOutput) -> Result<Output, Stop> {
    let (datum_hash, inline_datum) = match output.datum() {
        Some(DatumOption::Hash(hash)) => (Some(hash.to_string()), None),
        Some(DatumOption::Data(data)) => (None, Some(hex::encode(data.raw_cbor()))),
        None => (None, None),
    };

    Ok(Output {
        address: output
            .address()
            .or_gap("MultiEraOutput::address")?
            .to_string(),
        lovelace: output.value().coin(),
        assets: assets(&output.value().assets()),
        datum_hash,
        inline_datum,
        reference_script: output
            .multi_era_script_ref()
            .map(|script| reference_script(&script))
            .transpose()?,
    })
}

fn reference_script(script: &MultiEraScriptRef) -> Result<Script, Stop> {
    if let MultiEraScriptRef::Dijkstra(script) = script
        && let ScriptRef::PlutusV3Script(script) = script.as_ref()
    {
        Ok(Script {
            language: "PlutusScriptV3".into(),
            cbor: hex::encode(&*script.0),
        })
    } else {
        Err(Stop::Gap(format!(
            "a Plutus V3 reference script reads as {script:?}"
        )))
    }
}

fn assets(policies: &[MultiEraPolicyAssets]) -> Assets {
    policies
        .iter()
        .map(|policy| {
            let amounts: BTreeMap<_, _> = policy
                .assets()
                .iter()
                .map(|asset| (hex::encode(asset.name()), asset.any_coin()))
                .collect();
            (policy.policy().to_string(), amounts)
        })
        .collect()
}

fn metadatum(value: &Metadatum) -> Value {
    match value {
        Metadatum::Int(value) => json!(i128::from(value.0)),
        Metadatum::Bytes(value) => json!(format!("0x{}", hex::encode(&**value))),
        Metadatum::Text(value) => json!(value),
        Metadatum::Array(values) => values.iter().map(metadatum).collect(),
        Metadatum::Map(entries) => entries
            .iter()
            .map(|(key, value)| json!([metadatum(key), metadatum(value)]))
            .collect(),
    }
}

fn guards(signers: &MultiEraSigners) -> Result<Vec<String>, Stop> {
    match signers {
        MultiEraSigners::Empty | MultiEraSigners::NotApplicable => Ok(vec![]),
        MultiEraSigners::Dijkstra(Guards::AddrKeyhashes(hashes)) => Ok(hashes
            .iter()
            .map(|hash| credential(&StakeCredential::AddrKeyhash(*hash)))
            .collect()),
        MultiEraSigners::Dijkstra(Guards::Credentials(credentials)) => {
            Ok(credentials.iter().map(credential).collect())
        }
        other => Err(Stop::Gap(format!("the guards read as {other:?}"))),
    }
}

fn credential(credential: &StakeCredential) -> String {
    match credential {
        StakeCredential::AddrKeyhash(hash) => format!("keyHash {hash}"),
        StakeCredential::ScriptHash(hash) => format!("scriptHash {hash}"),
    }
}

fn redeemer(redeemer: &MultiEraRedeemer, inputs: &[String]) -> Result<Redeemer, Stop> {
    let integer = match redeemer.data() {
        PlutusData::BigInt(BigInt::Int(integer)) => i64::try_from(integer.0).ok(),
        _ => None,
    };
    let input = inputs.get(redeemer.index() as usize);
    let units = redeemer.ex_units();

    match (input, integer) {
        (Some(input), Some(integer)) => Ok(Redeemer {
            input: input.clone(),
            integer,
            memory: units.mem,
            steps: units.steps,
        }),
        _ => Err(Stop::Gap(format!(
            "the redeemer of a spend with an integer reads as {redeemer:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use pallas::ledger::traverse::Era;

    use super::*;

    fn decoded(file: &str) -> Vec<u8> {
        let file: Value = serde_json::from_str(file).unwrap();
        hex::decode(file["cborHex"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn contents_equal_the_view_of_cardano_cli() {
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
            let cbor = decoded(file);
            let transaction = MultiEraTx::decode_for_era(Era::Dijkstra, &cbor).unwrap();
            let contents = contents(&transaction).unwrap();
            let view = serde_json::from_str(view).unwrap();
            let reference = Transaction::from_view(&contents.id, &view).unwrap();

            assert_eq!(contents, reference);
        }
    }

    #[test]
    fn outputs_equal_the_unspent_outputs_of_cardano_cli() {
        let reference =
            builder_actions::chain::parse_outputs(include_str!("../../testdata/utxo.json"))
                .unwrap();
        let cbor = decoded(include_str!("../../testdata/sample.tx.json"));
        let transaction = MultiEraTx::decode_for_era(Era::Dijkstra, &cbor).unwrap();
        let outputs = outputs(&transaction).unwrap();

        for index in [0, 2, 3, 4] {
            let id = format!("{}#{index}", transaction.hash());
            assert_eq!(outputs[&id], reference[&id]);
        }
    }
}
