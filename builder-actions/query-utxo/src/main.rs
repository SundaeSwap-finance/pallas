//! Queries the UTxO by address, by input and whole, and compares every output.

use std::collections::{BTreeMap, BTreeSet};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::{Chain, Output, Outputs, Script};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::sample;
use pallas::codec::minicbor;
use pallas::crypto::hash::Hash;
use pallas::ledger::addresses::Address;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::localstate::queries_v16::dijkstra::{
    DatumOption, ScriptRef, TransactionOutput, UTxOByAddress, Value, get_utxo_by_address,
    get_utxo_by_txin, get_utxo_whole,
};
use pallas::network::miniprotocols::localstate::queries_v16::{TransactionInput, get_current_era};

fn main() -> ExitCode {
    action::main(query)
}

async fn query(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let (sample, _) = sample(&chain)?;
    let id = &sample.contents.id;
    let address = &chain.wallets[0].address;
    let (_, script_address) = chain.spendable_script()?;

    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let state = client.statequery();
    answer("localstate acquire", state.acquire(None)).await?;
    let era = answer("get_current_era", get_current_era(state)).await?;

    let addresses = [address, &script_address]
        .iter()
        .map(|address| Ok(Address::from_bech32(address)?.to_vec().into()))
        .collect::<Result<Vec<_>, pallas::ledger::addresses::Error>>()
        .or_gap("Address::from_bech32")?;
    let hash = Hash::<32>::from_str(id).or_gap("Hash::from_str")?;
    let inputs: BTreeSet<_> = [0, 3]
        .into_iter()
        .map(|index| TransactionInput {
            transaction_id: hash,
            index,
        })
        .collect();

    let by_address = get_utxo_by_address(state, era, addresses);
    let by_address = answer("get_utxo_by_address", by_address).await?;
    let by_input = answer("get_utxo_by_txin", get_utxo_by_txin(state, era, inputs)).await?;
    let whole = answer("get_utxo_whole", get_utxo_whole(state, era)).await?;

    Ok(vec![
        check(
            "by address",
            chain.outputs(&["--address", address, "--address", &script_address])?,
            &by_address,
        )?,
        check(
            "by input",
            chain.outputs(&["--tx-in", &format!("{id}#0"), "--tx-in", &format!("{id}#3")])?,
            &by_input,
        )?,
        check("whole", chain.outputs(&["--whole-utxo"])?, &whole)?,
    ])
}

fn check(selection: &str, reference: Outputs, reply: &UTxOByAddress) -> Result<String, Stop> {
    let answer = reply
        .iter()
        .map(|(input, item)| {
            let id = format!("{}#{}", input.transaction_id, u64::from(&input.index));
            Ok((id, output(item)?))
        })
        .collect::<Result<Outputs, Stop>>()?;

    same(
        &format!("{} outputs {selection}", reference.len()),
        &reference,
        &answer,
    )
}

fn output(output: &TransactionOutput) -> Result<Output, Stop> {
    let (address, amount) = match output {
        TransactionOutput::Current(output) => (&output.address, &output.amount),
        TransactionOutput::Legacy(output) => (&output.address, &output.amount),
    };
    let (datum_hash, inline_datum) = match output {
        TransactionOutput::Legacy(output) => (output.datum_hash.map(|hash| hash.to_string()), None),
        TransactionOutput::Current(output) => match &output.inline_datum {
            Some(DatumOption::Hash(hash)) => (Some(hash.to_string()), None),
            Some(DatumOption::Data(data)) => {
                let cbor = minicbor::to_vec(&data.0).or_gap("encoding an inline datum")?;
                (None, Some(hex::encode(cbor)))
            }
            None => (None, None),
        },
    };
    let reference_script = match output {
        TransactionOutput::Legacy(_) => None,
        TransactionOutput::Current(output) => output.script_ref.as_ref(),
    };
    let mut result = Output {
        address: Address::from_bytes(address)
            .or_gap("Address::from_bytes")?
            .to_string(),
        datum_hash,
        inline_datum,
        reference_script: reference_script
            .map(|script| reference_script_of(&script.0))
            .transpose()?,
        ..Output::default()
    };

    match amount {
        Value::Coin(coin) => result.lovelace = coin.into(),
        Value::Multiasset(coin, assets) => {
            result.lovelace = coin.into();
            for (policy, amounts) in assets.iter() {
                let amounts: BTreeMap<_, _> = amounts
                    .iter()
                    .map(|(name, amount)| (hex::encode(&**name), u64::from(amount).into()))
                    .collect();
                result.assets.insert(policy.to_string(), amounts);
            }
        }
    }

    Ok(result)
}

fn reference_script_of(script: &ScriptRef) -> Result<Script, Stop> {
    match script {
        ScriptRef::PlutusV3Script(script) => Ok(Script {
            language: "PlutusScriptV3".into(),
            cbor: hex::encode(&*script.0),
        }),
        other => Err(Stop::Gap(format!(
            "a Plutus V3 reference script reads as {other:?}"
        ))),
    }
}
