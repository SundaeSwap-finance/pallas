//! Maps an output with wide integers onto UTxO RPC v1alpha and v1beta and tells
//! where each message differs from cardano-cli.

use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action;
use builder_actions::chain::{Chain, Unspent};
use builder_actions::compare::differences;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::with_wide_integers;
use pallas::interop::utxorpc::{LedgerContext, TxoRef, UtxoMap, v1alpha, v1beta};
use pallas::ledger::addresses::Address;
use pallas::ledger::traverse::{Era, MultiEraTx};
use serde_json::Value;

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
    let (wide, outputs) = with_wide_integers(&chain)?;
    let id = format!("{}#0", wide.contents.id);
    let reference = chain.unspent(&["--tx-in", &id])?;
    if reference.outputs.is_empty() || !outputs.contains_key(&id) {
        return Err(Stop::Setup(format!("cardano-cli gave no output {id}")));
    }

    let cbor = hex::decode(&wide.cbor).or_setup("reading a signed transaction")?;
    let transaction =
        MultiEraTx::decode_for_era(Era::Dijkstra, &cbor).or_gap("MultiEraTx::decode_for_era")?;
    let outputs = transaction.outputs();
    let output = outputs
        .first()
        .ok_or("no output")
        .or_gap("MultiEraTx::outputs")?;

    let v1alpha = v1alpha::Mapper::new(NoLedger).map_tx_output(output, Some(&transaction));
    let v1alpha = serde_json::to_value(v1alpha).or_gap("writing a v1alpha output as JSON")?;
    let v1beta = v1beta::Mapper::new(NoLedger).map_tx_output(output, Some(&transaction));
    let v1beta = serde_json::to_value(v1beta).or_gap("writing a v1beta output as JSON")?;

    [("v1alpha", v1alpha), ("v1beta", v1beta)]
        .iter()
        .map(|(schema, message)| compared(schema, &id, &reference, message))
        .collect()
}

/// States where `message` differs from the output `id` of `reference`.
fn compared(schema: &str, id: &str, reference: &Unspent, message: &Value) -> Result<String, Stop> {
    let mut answer = Unspent::default();
    answer
        .insert(id.to_string(), message, &address)
        .or_gap("reading a mapped output")?;
    let reference = serde_json::to_value(reference).or_setup("comparing an output")?;
    let answer = serde_json::to_value(&answer).or_setup("comparing an output")?;

    let differences = differences(&reference, &answer);
    Ok(if differences.is_empty() {
        format!("{schema} equals cardano-cli on an output with integers beyond i64")
    } else {
        format!(
            "{schema} differs in {} places on an output with integers beyond i64: {}",
            differences.len(),
            differences.join(", ").replace(&format!("{id}."), "")
        )
    })
}

fn address(bytes: &[u8]) -> Result<String, String> {
    Address::from_bytes(bytes)
        .map(|address| address.to_string())
        .map_err(|error| error.to_string())
}
