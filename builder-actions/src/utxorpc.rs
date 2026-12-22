//! The Cardano messages of UTxO RPC, read from their protobuf JSON.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::chain::{Assets, InlineDatum, Output, PlutusData, PlutusPair, Script, Tip, Unspent};
use crate::transactions::{Redeemer, Transaction};

mod message;

/// Writes the bytes of an address as cardano-cli does.
pub type AddressText<'a> = &'a dyn Fn(&[u8]) -> Result<String, String>;

/// Reads the number, hash and slot of a `Block`.
pub fn block(message: &Value) -> Result<Tip, String> {
    let header = read::<message::Block>(message)?.header;

    Ok(Tip {
        block: header.height,
        hash: header.hash.hex(),
        slot: header.slot,
    })
}

/// Reads a `Tx` of v1, whose `era` is empty as the message has none.
pub fn transaction(message: &Value) -> Result<Transaction, String> {
    let message: message::Tx = read(message)?;
    let mut transaction = common(&message.common)?;

    transaction.collateral = ids(&message.collateral.unwrap_or_default().collateral);
    transaction.fee = message.fee.map(|fee| fee.natural()).transpose()?;
    transaction.sub_transactions = message
        .sub_transactions
        .iter()
        .map(common)
        .collect::<Result<_, _>>()?;

    Ok(transaction)
}

/// Reads the outputs of a `Tx` of v1 and of its sub-transactions.
pub fn outputs(message: &Value, address: AddressText) -> Result<Unspent, String> {
    let message: message::Tx = read(message)?;
    let mut unspent = Unspent::default();

    for transaction in std::iter::once(&message.common).chain(&message.sub_transactions) {
        for (index, output) in transaction.outputs.iter().enumerate() {
            let id = format!("{}#{index}", transaction.hash.hex());
            unspent.insert_output(id, output, address)?;
        }
    }

    Ok(unspent)
}

impl Unspent {
    /// Adds the `TxOutput` with the id `id`.
    pub fn insert(
        &mut self,
        id: String,
        message: &Value,
        address: AddressText,
    ) -> Result<(), String> {
        self.insert_output(id, &read(message)?, address)
    }

    fn insert_output(
        &mut self,
        id: String,
        message: &message::TxOutput,
        address: AddressText,
    ) -> Result<(), String> {
        let mut output = Output {
            address: address(&message.address.0)?,
            lovelace: message.coin.natural()?,
            assets: assets(&message.assets)?,
            reference_script: message.script.as_ref().map(script),
            ..Output::default()
        };

        if let Some(datum) = &message.datum {
            let hash = datum.hash.hex();

            if !datum.original_cbor.0.is_empty() {
                let payload = datum
                    .payload
                    .as_ref()
                    .ok_or_else(|| format!("the inline datum of output {id} has no payload"))?;
                let value = plutus_data(payload)?;

                output.inline_datum = Some(datum.original_cbor.hex());
                self.inline_datums
                    .insert(id.clone(), InlineDatum { hash, value });
            } else if !hash.is_empty() {
                output.datum_hash = Some(hash);
            }
        }

        self.outputs.insert(id, output);
        Ok(())
    }
}

fn read<T: DeserializeOwned>(message: &Value) -> Result<T, String> {
    T::deserialize(message).map_err(|error| error.to_string())
}

fn common(message: &message::TxCommon) -> Result<Transaction, String> {
    let inputs = ids(&message.inputs);

    Ok(Transaction {
        id: message.hash.hex(),
        mint: assets(&message.mint)?,
        metadata: message
            .auxiliary
            .iter()
            .flat_map(|auxiliary| &auxiliary.metadata)
            .map(|metadata| (metadata.label.to_string(), metadatum(&metadata.value)))
            .collect(),
        guards: message.guards.iter().map(credential).collect(),
        required_top_level_guards: message
            .required_top_level_guards
            .iter()
            .map(|guard| credential(&guard.credential))
            .collect(),
        redeemers: message
            .witnesses
            .redeemers
            .iter()
            .map(|item| redeemer(item, &inputs))
            .collect::<Result<_, _>>()?,
        inputs,
        ..Transaction::default()
    })
}

fn ids(inputs: &[message::TxInput]) -> Vec<String> {
    let mut ids: Vec<_> = inputs
        .iter()
        .map(|input| format!("{}#{}", input.tx_hash.hex(), input.output_index))
        .collect();
    ids.sort();
    ids
}

fn assets(policies: &[message::Multiasset]) -> Result<Assets, String> {
    let mut all = Assets::new();

    for policy in policies {
        let amounts = all.entry(policy.policy_id.hex()).or_default();
        for asset in &policy.assets {
            let name = asset.name.hex();
            if amounts
                .insert(name.clone(), asset.quantity.value()?)
                .is_some()
            {
                return Err(format!("the asset {name} is given twice"));
            }
        }
    }

    Ok(all)
}

fn credential(credential: &message::Credential) -> String {
    match credential {
        message::Credential::AddrKeyHash(hash) => format!("keyHash {}", hash.hex()),
        message::Credential::ScriptHash(hash) => format!("scriptHash {}", hash.hex()),
    }
}

fn redeemer(redeemer: &message::Redeemer, inputs: &[String]) -> Result<Redeemer, String> {
    let integer = match &redeemer.payload {
        Some(message::PlutusData::BigInt(integer)) => i64::try_from(integer.value()?).ok(),
        _ => None,
    };
    let input = inputs.get(redeemer.index as usize);

    match (redeemer.purpose.as_str(), input, integer) {
        ("REDEEMER_PURPOSE_SPEND", Some(input), Some(integer)) => Ok(Redeemer {
            input: input.clone(),
            integer,
            memory: redeemer.ex_units.memory,
            steps: redeemer.ex_units.steps,
        }),
        (purpose, ..) => Err(format!(
            "the redeemer {} with the purpose {purpose} does not spend an input with an integer",
            redeemer.index
        )),
    }
}

fn metadatum(value: &message::Metadatum) -> Value {
    match value {
        message::Metadatum::Int(value) => json!(value),
        message::Metadatum::Bytes(value) => json!(format!("0x{}", value.hex())),
        message::Metadatum::Text(value) => json!(value),
        message::Metadatum::Array(values) => values.items.iter().map(metadatum).collect(),
        message::Metadatum::Map(entries) => entries
            .pairs
            .iter()
            .map(|entry| json!([metadatum(&entry.key), metadatum(&entry.value)]))
            .collect(),
    }
}

fn script(script: &message::Script) -> Script {
    let (language, bytes) = match script {
        message::Script::PlutusV1(bytes) => ("PlutusScriptV1", bytes),
        message::Script::PlutusV2(bytes) => ("PlutusScriptV2", bytes),
        message::Script::PlutusV3(bytes) => ("PlutusScriptV3", bytes),
        message::Script::PlutusV4(bytes) => ("PlutusScriptV4", bytes),
    };

    Script {
        language: language.into(),
        cbor: bytes.hex(),
    }
}

fn plutus_data(data: &message::PlutusData) -> Result<PlutusData, String> {
    let all = |items: &[message::PlutusData]| -> Result<Vec<_>, String> {
        items.iter().map(plutus_data).collect()
    };
    let mut result = PlutusData::default();

    match data {
        message::PlutusData::BigInt(integer) => result.int = Some(integer.value()?),
        message::PlutusData::BoundedBytes(bytes) => result.bytes = Some(bytes.hex()),
        message::PlutusData::Array(array) => result.list = Some(all(&array.items)?),
        message::PlutusData::Map(map) => {
            result.map = Some(
                map.pairs
                    .iter()
                    .map(|entry| {
                        Ok(PlutusPair {
                            k: plutus_data(&entry.key)?,
                            v: plutus_data(&entry.value)?,
                        })
                    })
                    .collect::<Result<_, String>>()?,
            );
        }
        message::PlutusData::Constr(constr) => {
            result.constructor = Some(constructor(constr)?);
            result.fields = Some(all(&constr.fields)?);
        }
    }

    Ok(result)
}

/// The constructor index for the CBOR tag that `Constr.tag` holds.
fn constructor(constr: &message::Constr) -> Result<u64, String> {
    match constr.tag {
        tag @ 121..=127 => Ok(u64::from(tag) - 121),
        tag @ 1280..=1400 => Ok(u64::from(tag) - 1280 + 7),
        102 => Ok(constr.any_constructor),
        tag => Err(format!("{tag} is not the tag of a constructor")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::chain::{parse_inline_datums, parse_outputs};
    use crate::compare::differences;

    fn address(bytes: &[u8]) -> Result<String, String> {
        Ok(format!("address {}", bytes.len()))
    }

    fn mapped(file: &str) -> Unspent {
        let message = serde_json::from_str(file).unwrap();
        let mut answer = Unspent::default();
        answer.insert("aa#0".into(), &message, &address).unwrap();
        answer
    }

    fn reference() -> Unspent {
        let file = include_str!("../testdata/wide.utxo.json");
        Unspent {
            outputs: parse_outputs(file).unwrap(),
            inline_datums: parse_inline_datums(file).unwrap(),
        }
    }

    fn compared(answer: &Unspent) -> Vec<String> {
        differences(
            &serde_json::to_value(reference()).unwrap(),
            &serde_json::to_value(answer).unwrap(),
        )
    }

    #[test]
    fn an_output_with_wide_integers_equals_the_output_of_cardano_cli() {
        let answer = mapped(include_str!("../testdata/wide.output.v1.json"));

        assert_eq!(compared(&answer), Vec::<String>::new());
    }

    #[test]
    fn an_integer_cut_to_64_bits_differs() {
        let answer = mapped(include_str!("../testdata/wide.output.v1alpha.json"));

        assert_eq!(
            compared(&answer),
            vec![
                "inline_datums.aa#0.value.fields[1].int: cardano-cli \"9223372036854775813\", \
                 pallas \"-9223372036854775803\"",
                "inline_datums.aa#0.value.fields[2].int: cardano-cli \"-9223372036854775813\", \
                 pallas \"9223372036854775803\"",
            ]
        );
    }

    #[test]
    fn an_output_without_a_datum_has_none() {
        let mut answer = Unspent::default();
        for (id, datum) in [("a#0", json!({})), ("b#0", Value::Null)] {
            let message = json!({"address": "AA==", "coin": {"int": "5"}, "datum": datum});
            answer.insert(id.into(), &message, &address).unwrap();

            assert_eq!(answer.outputs[id].lovelace, 5);
            assert_eq!(answer.outputs[id].datum_hash, None);
            assert_eq!(answer.outputs[id].inline_datum, None);
        }

        assert!(answer.inline_datums.is_empty());
    }

    #[test]
    fn a_datum_hash_is_not_an_inline_datum() {
        let mut answer = Unspent::default();
        let message = json!({"address": "AA==", "coin": {"int": "5"}, "datum": {"hash": "qg=="}});
        answer.insert("a#0".into(), &message, &address).unwrap();

        assert_eq!(answer.outputs["a#0"].datum_hash.as_deref(), Some("aa"));
        assert!(answer.inline_datums.is_empty());
    }

    #[test]
    fn an_output_without_a_coin_is_refused() {
        let message = json!({"address": "AA=="});
        let error = Unspent::default()
            .insert("a#0".into(), &message, &address)
            .unwrap_err();

        assert!(error.contains("coin"), "{error}");
    }

    #[test]
    fn a_block_keeps_its_number_hash_and_slot() {
        let message = json!({"header": {"slot": "9", "hash": "qg==", "height": "7"}});

        assert_eq!(
            block(&message),
            Ok(Tip {
                block: 7,
                hash: "aa".into(),
                slot: 9,
            })
        );
    }

    #[test]
    fn a_transaction_without_common_fields_is_refused() {
        let error = transaction(&json!({"fee": {"int": "5"}})).unwrap_err();

        assert!(error.contains("common"), "{error}");
    }
}
