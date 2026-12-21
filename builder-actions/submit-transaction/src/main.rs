//! Builds, signs and submits a payment and a script spend.

use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::{Chain, Output as ChainOutput, Outputs, Wallet};
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::SPENDABLE_SCRIPT;
use pallas::crypto::hash::Hash;
use pallas::crypto::key::ed25519::SecretKey;
use pallas::ledger::addresses::Address;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::localstate::queries_v16::dijkstra::get_current_pparams;
use pallas::network::miniprotocols::localstate::queries_v16::get_current_era;
use pallas::network::miniprotocols::localtxsubmission::{EraTx, Response};
use pallas::txbuilder::{BuiltTransaction, ExUnits, Input, Output, ScriptKind, StagingTransaction};
use serde_json::{Value, json};

const FEE: u64 = 100_000;
const PAYMENT: u64 = 5_000_000;
const SCRIPT_PAYMENT: u64 = 6_000_000;
const DATUM: [u8; 2] = [0x18, 0x2a];
const REDEEMER: [u8; 1] = [0x09];

fn main() -> ExitCode {
    action::main(submit)
}

async fn submit(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let [wallet, other, _] = &chain.wallets;
    let key = signing_key(wallet)?;
    let (_, script_address) = chain.spendable_script()?;
    let (input, lovelace) = chain.largest_output(wallet)?;
    let change = lovelace - PAYMENT - SCRIPT_PAYMENT - FEE;

    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let state = client.statequery();
    answer("localstate acquire", state.acquire(None)).await?;
    let era = answer("get_current_era", get_current_era(state)).await?;
    let parameters = answer("get_current_pparams", get_current_pparams(state, era)).await?;

    let payment = StagingTransaction::new()
        .input(input_of(&input)?)
        .output(Output::new(address(&other.address)?, PAYMENT))
        .output(
            Output::new(address(&script_address)?, SCRIPT_PAYMENT).set_inline_datum(DATUM.to_vec()),
        )
        .output(Output::new(address(&wallet.address)?, change))
        .fee(FEE)
        .build_conway_raw_with_redeemer_map()
        .or_gap("build_conway_raw_with_redeemer_map")?
        .sign(&key)
        .or_gap("BuiltTransaction::sign")?;
    let expected = [
        paid(&other.address, PAYMENT, None),
        paid(&script_address, SCRIPT_PAYMENT, Some(&DATUM)),
        paid(&wallet.address, change, None),
    ];
    let mut checked = vec![send(&chain, &mut client, era, "payment", &payment, &expected).await?];

    let cost_model = parameters
        .cost_models_for_script_languages
        .plutus_v3
        .ok_or("no Plutus V3 cost model")
        .or_gap("get_current_pparams")?;
    let hash = Hash::from(payment.tx_hash.0);
    let script_input = Input::new(hash, 1);
    let script = hex::decode(SPENDABLE_SCRIPT).or_setup("reading the script")?;
    let units = ExUnits {
        mem: 10_000,
        steps: 10_000_000,
    };
    let spend = StagingTransaction::new()
        .input(script_input.clone())
        .collateral_input(Input::new(hash, 2))
        .output(Output::new(address(&wallet.address)?, SCRIPT_PAYMENT - FEE))
        .fee(FEE)
        .script(ScriptKind::PlutusV3, script)
        .add_language(ScriptKind::PlutusV3, cost_model)
        .add_spend_redeemer(script_input, REDEEMER.to_vec(), Some(units))
        .build_conway_raw_with_redeemer_map()
        .or_gap("build_conway_raw_with_redeemer_map")?
        .sign(&key)
        .or_gap("BuiltTransaction::sign")?;
    let expected = [paid(&wallet.address, SCRIPT_PAYMENT - FEE, None)];
    checked.push(send(&chain, &mut client, era, "script spend", &spend, &expected).await?);

    Ok(checked)
}

/// Submits a transaction and compares its id and outputs with cardano-cli.
async fn send(
    chain: &Chain,
    client: &mut NodeClient,
    era: u16,
    name: &str,
    transaction: &BuiltTransaction,
    expected: &[ChainOutput],
) -> Result<String, Stop> {
    let id = hex::encode(transaction.tx_hash.0);
    let cbor = transaction.tx_bytes.0.clone();
    let submission = client.submission().submit_tx(EraTx(era, cbor.clone()));

    if let Response::Rejected(reason) = answer("submit_tx", submission).await? {
        return Err(Stop::Gap(format!(
            "the node rejected the {name} built by pallas-txbuilder, {}: {reason:?}",
            hex::encode(cbor)
        )));
    }

    let envelope = json!({
        "type": "Tx DijkstraEra",
        "description": "",
        "cborHex": hex::encode(cbor),
    });
    let file = chain.write(&format!("{name}.tx"), &envelope.to_string())?;
    same(
        &format!("the id of a {name}"),
        &chain.transaction_id(&file)?,
        &id,
    )?;

    let outputs = chain
        .confirmed_outputs(&id, expected.len())?
        .ok_or_else(|| {
            Stop::Gap(format!(
                "the node accepted {name} {id} and no block holds it"
            ))
        })?;
    let expected: Outputs = expected
        .iter()
        .enumerate()
        .map(|(index, output)| (format!("{id}#{index}"), output.clone()))
        .collect();

    same(
        &format!("the id and outputs of a {name}"),
        &outputs,
        &expected,
    )
}

fn paid(address: &str, lovelace: u64, datum: Option<&[u8]>) -> ChainOutput {
    ChainOutput {
        address: address.to_string(),
        lovelace,
        inline_datum: datum.map(hex::encode),
        ..ChainOutput::default()
    }
}

fn address(address: &str) -> Result<Address, Stop> {
    Address::from_bech32(address).or_gap("Address::from_bech32")
}

fn input_of(id: &str) -> Result<Input, Stop> {
    let (hash, index) = id
        .split_once('#')
        .ok_or(id)
        .or_setup("reading an input of cardano-cli")?;
    let index = index.parse().or_setup("reading an input of cardano-cli")?;

    Ok(Input::new(
        Hash::from_str(hash).or_gap("Hash::from_str")?,
        index,
    ))
}

fn signing_key(wallet: &Wallet) -> Result<SecretKey, Stop> {
    let step = "reading a signing key";
    let file = std::fs::read(&wallet.signing_key_file).or_setup(step)?;
    let file: Value = serde_json::from_slice(&file).or_setup(step)?;
    let key = file["cborHex"]
        .as_str()
        .and_then(|cbor| cbor.strip_prefix("5820"))
        .ok_or("no key")
        .or_setup(step)?;
    let key: [u8; 32] = hex::decode(key)
        .or_setup(step)?
        .try_into()
        .map_err(|_| "a key of another length")
        .or_setup(step)?;

    Ok(SecretKey::from(key))
}
