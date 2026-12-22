//! Transactions cardano-cli builds and how it describes them.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use crate::chain::{Assets, Chain, Outputs};
use crate::outcome::{IntoStop, Stop};

/// The fields of a transaction that are compared with cardano-cli, by the
/// names in its transaction view.
pub const COMPARED: [&str; 12] = [
    "id",
    "era",
    "inputs",
    "collateral inputs",
    "fee",
    "mint",
    "metadata",
    "guards",
    "required top-level guards",
    "redeemers",
    "sub-transactions",
    "outputs",
];

/// The other fields of a transaction view of cardano-cli.
pub const NOT_COMPARED: [&str; 18] = [
    "account balance intervals",
    "auxiliary scripts",
    "certificates",
    "currentTreasuryValue",
    "datums",
    "direct deposits",
    "governance actions",
    "reference inputs",
    "required signers (payment key hashes needed for scripts)",
    "return collateral",
    "scripts",
    "starting account balance intervals",
    "total collateral",
    "treasuryDonation",
    "validity range",
    "voters",
    "withdrawals",
    "witnesses",
];

/// The CBOR of a Plutus V3 script that accepts every spend.
pub const SPENDABLE_SCRIPT: &str = "450101002499";

/// Plutus data with integers below, in and above the range of `i64` and one
/// wider than 64 bits.
const WIDE_DATUM: &str = r#"{"constructor": 0, "fields": [
    {"int": 42},
    {"int": 9223372036854775813},
    {"int": -9223372036854775813},
    {"int": 1180591620717411303424},
    {"bytes": "00ff"},
    {"list": [{"int": 1}, {"int": 2}]},
    {"map": [{"k": {"int": 1}, "v": {"bytes": "aa"}}]}
]}"#;

/// The number of outputs of [`sample`], its change included.
const SAMPLE_OUTPUTS: usize = 5;

/// The contents of a transaction or of one of its sub-transactions.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Transaction {
    pub id: String,
    pub era: String,
    pub inputs: Vec<String>,
    pub collateral: Vec<String>,
    /// The amount in lovelace, which a sub-transaction does not have.
    pub fee: Option<u64>,
    pub mint: Assets,
    pub metadata: BTreeMap<String, Value>,
    /// Credentials, written `keyHash hex` or `scriptHash hex`.
    pub guards: Vec<String>,
    /// Credentials, written `keyHash hex` or `scriptHash hex`.
    pub required_top_level_guards: Vec<String>,
    pub redeemers: Vec<Redeemer>,
    pub sub_transactions: Vec<Transaction>,
}

/// The redeemer of a spent script output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Redeemer {
    pub input: String,
    pub integer: i64,
    pub memory: u64,
    pub steps: u64,
}

/// A signed transaction, its file and its contents.
pub struct Signed {
    /// The command group of cardano-cli for the era of the transaction.
    pub group: &'static str,
    pub file: String,
    pub cbor: String,
    pub contents: Transaction,
}

impl Transaction {
    /// Reads the output of `cardano-cli debug transaction view`.
    pub fn from_view(id: &str, view: &Value) -> Result<Self, String> {
        let mut fields = view.as_object().into_iter().flat_map(|view| view.keys());
        if let Some(field) = fields.find(|field| {
            !COMPARED.contains(&field.as_str()) && !NOT_COMPARED.contains(&field.as_str())
        }) {
            return Err(format!("unknown transaction view field {field}"));
        }

        let list = |key: &str| match &view[key] {
            Value::Null => Ok(vec![]),
            Value::Array(items) => Ok(items.clone()),
            other => Err(format!("{key} is {other}")),
        };
        let strings = |key: &str| list(key)?.iter().map(text).collect::<Result<Vec<_>, _>>();

        let fee = match &view["fee"] {
            Value::Null => None,
            fee => Some(
                text(fee)?
                    .trim_end_matches(" Lovelace")
                    .parse()
                    .map_err(|error| format!("fee {fee}: {error}"))?,
            ),
        };

        let sub_transactions = match view.get("sub-transactions") {
            Some(_) => list("sub-transactions")?,
            None => vec![],
        };

        let mut collateral = match view.get("collateral inputs") {
            Some(_) => strings("collateral inputs")?,
            None => vec![],
        };
        let mut inputs = strings("inputs")?;
        inputs.sort();
        collateral.sort();

        Ok(Self {
            id: id.to_string(),
            era: text(&view["era"])?,
            inputs,
            collateral,
            fee,
            mint: mint(&view["mint"])?,
            metadata: match &view["metadata"] {
                Value::Null => BTreeMap::new(),
                metadata => serde_json::from_value(metadata.clone())
                    .map_err(|error| format!("metadata: {error}"))?,
            },
            guards: list("guards")?
                .iter()
                .map(credential)
                .collect::<Result<_, _>>()?,
            required_top_level_guards: list("required top-level guards")?
                .iter()
                .map(|guard| credential(&guard["credential"]))
                .collect::<Result<_, _>>()?,
            redeemers: list("redeemers")?
                .iter()
                .map(redeemer)
                .collect::<Result<_, _>>()?,
            sub_transactions: sub_transactions
                .iter()
                .map(|sub| Self::from_view(&text(&sub["id"])?, sub))
                .collect::<Result<_, _>>()?,
        })
    }
}

fn text(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{value} is not text"))
}

fn credential(value: &Value) -> Result<String, String> {
    let (kind, hash) = value
        .as_object()
        .filter(|fields| fields.len() == 1)
        .and_then(|fields| fields.iter().next())
        .ok_or_else(|| format!("{value} is not a credential"))?;

    Ok(format!("{kind} {}", text(hash)?))
}

/// The hex of a key like `asset 746f6b656e (token)`.
fn second_word(key: &str) -> String {
    key.split(' ').nth(1).unwrap_or_default().to_string()
}

fn mint(value: &Value) -> Result<Assets, String> {
    let policies: BTreeMap<String, BTreeMap<String, i128>> = match value {
        Value::Null => return Ok(Assets::new()),
        _ => serde_json::from_value(value.clone()).map_err(|error| format!("mint: {error}"))?,
    };

    Ok(policies
        .into_iter()
        .map(|(policy, assets)| {
            let assets = assets
                .into_iter()
                .map(|(name, amount)| (second_word(&name), amount))
                .collect();
            (second_word(&policy), assets)
        })
        .collect())
}

fn redeemer(value: &Value) -> Result<Redeemer, String> {
    let units = &value["redeemer"]["execution units"];
    let number = |value: &Value| {
        value
            .as_u64()
            .ok_or_else(|| format!("{value} is not a natural number"))
    };
    let data = text(&value["redeemer"]["data"])?;

    Ok(Redeemer {
        input: text(&value["purpose"]["spending script witnessed input"])?,
        integer: data
            .strip_prefix("I ")
            .and_then(|integer| integer.parse().ok())
            .ok_or_else(|| format!("{data} is not an integer redeemer"))?,
        memory: number(&units["memory"])?,
        steps: number(&units["steps"])?,
    })
}

impl Chain {
    /// Signs the body `name` with a command of the era `group`.
    pub fn sign(&self, group: &'static str, name: &str, key: &str) -> Result<Signed, Stop> {
        let file = self.file(&format!("{name}.signed"));

        self.cli(&[
            group,
            "transaction",
            "sign",
            "--tx-body-file",
            &self.file(&format!("{name}.body")),
            "--signing-key-file",
            key,
            "--out-file",
            &file,
        ])?;

        let id = self.transaction_id(&file)?;
        let view: Value = self.cli_json(&[
            "debug",
            "transaction",
            "view",
            "--tx-file",
            &file,
            "--output-json",
        ])?;
        let envelope = std::fs::read(&file).or_setup("reading a signed transaction")?;
        let envelope: Value =
            serde_json::from_slice(&envelope).or_setup("parsing a signed transaction")?;

        Ok(Signed {
            group,
            file,
            cbor: text(&envelope["cborHex"]).or_setup("reading a signed transaction")?,
            contents: Transaction::from_view(&id, &view).or_setup("reading a transaction view")?,
        })
    }

    pub fn transaction_id(&self, file: &str) -> Result<String, Stop> {
        let id = self.cli(&[
            "dijkstra",
            "transaction",
            "txid",
            "--tx-file",
            file,
            "--output-text",
        ])?;

        Ok(id.trim().to_string())
    }

    /// Submits a transaction with cardano-cli and returns its first `outputs`
    /// outputs once they are on the chain.
    pub fn submit(&self, signed: &Signed, outputs: usize) -> Result<Outputs, Stop> {
        self.cli(&[
            signed.group,
            "transaction",
            "submit",
            "--tx-file",
            &signed.file,
        ])?;

        self.confirmed_outputs(&signed.contents.id, outputs)?
            .ok_or(&signed.contents.id)
            .or_setup("waiting for a transaction")
    }

    /// Writes the script every spend passes and returns its file and address.
    pub fn spendable_script(&self) -> Result<(String, String), Stop> {
        let script = json!({
            "type": "PlutusScriptV3",
            "description": "",
            "cborHex": format!("46{SPENDABLE_SCRIPT}"),
        });
        let file = self.write("spendable.script", &script.to_string())?;
        let address = self.cli(&[
            "dijkstra",
            "address",
            "build",
            "--payment-script-file",
            &file,
        ])?;

        Ok((file, address.trim().to_string()))
    }

    /// Writes a minting policy and returns its file and id.
    fn policy(&self, name: &str, script: &Value) -> Result<(String, String), Stop> {
        let file = self.write(name, &script.to_string())?;
        let id = self.cli(&[
            "dijkstra",
            "transaction",
            "policyid",
            "--script-file",
            &file,
        ])?;

        Ok((file, id.trim().to_string()))
    }
}

/// Puts a transaction on the chain that mints an asset and pays outputs with
/// an inline datum, a datum hash, a reference script and an asset.
///
/// Output 1 is at the address of the script every spend passes and output 2
/// holds only lovelace.
pub fn sample(chain: &Chain) -> Result<(Signed, Outputs), Stop> {
    let [wallet, other, _] = &chain.wallets;
    let (script, script_address) = chain.spendable_script()?;
    let policy = json!({"type": "sig", "keyHash": chain.key_hash(wallet)?});
    let (policy, policy_id) = chain.policy("policy.script", &policy)?;
    let assets = format!("7 {policy_id}.746f6b656e");
    let metadata = json!({"674": {"msg": ["a", 1]}});
    let (input, _) = chain.largest_output(wallet)?;
    let address = &wallet.address;

    chain.cli(&[
        "dijkstra",
        "transaction",
        "build",
        "--tx-in",
        &input,
        "--tx-out",
        &format!("{address} 5000000 + {assets}"),
        "--tx-out-inline-datum-value",
        "42",
        "--tx-out-reference-script-file",
        &script,
        "--tx-out",
        &format!("{script_address} 6000000"),
        "--tx-out-inline-datum-value",
        "42",
        "--tx-out",
        &format!("{address} 20000000"),
        "--tx-out",
        &format!("{} 3000000", other.address),
        "--tx-out-datum-hash-value",
        "43",
        "--mint",
        &assets,
        "--mint-script-file",
        &policy,
        "--metadata-json-file",
        &chain.write("metadata.json", &metadata.to_string())?,
        "--change-address",
        address,
        "--out-file",
        &chain.file("sample.body"),
    ])?;

    let key = wallet.signing_key_file.display().to_string();
    let signed = chain.sign("dijkstra", "sample", &key)?;
    let outputs = chain.submit(&signed, SAMPLE_OUTPUTS)?;

    Ok((signed, outputs))
}

/// Puts a transaction on the chain whose first output holds assets of two
/// policies, a quantity above 2^63, [`WIDE_DATUM`] and a reference script.
///
/// The quantity comes from two transactions, since one mints at most 2^63 - 1
/// of an asset.
pub fn with_wide_integers(chain: &Chain) -> Result<(Signed, Outputs), Stop> {
    let wallet = &chain.wallets[0];
    let address = &wallet.address;
    let key = wallet.signing_key_file.display().to_string();
    let (script, _) = chain.spendable_script()?;
    let signature = json!({"type": "sig", "keyHash": chain.key_hash(wallet)?});
    let (policy, id) = chain.policy("policy.script", &signature)?;
    let other = json!({"type": "all", "scripts": [signature]});
    let (other_policy, other_id) = chain.policy("other-policy.script", &other)?;
    let datum = chain.write("wide-datum.json", WIDE_DATUM)?;

    let (input, _) = chain.largest_output(wallet)?;
    let first_mint = format!("{} {id}.746f6b656e", i64::MAX);
    chain.cli(&[
        "dijkstra",
        "transaction",
        "build",
        "--tx-in",
        &input,
        "--tx-out",
        &format!("{address} 5000000 + {first_mint}"),
        "--mint",
        &first_mint,
        "--mint-script-file",
        &policy,
        "--change-address",
        address,
        "--out-file",
        &chain.file("first-mint.body"),
    ])?;
    let first = chain.sign("dijkstra", "first-mint", &key)?;
    chain.submit(&first, 2)?;
    let first = &first.contents.id;

    let others = format!("3 {id}.6f74686572 + 4 {other_id}.746f6b656e");
    let quantity = i128::from(i64::MAX) + 1000;
    chain.cli(&[
        "dijkstra",
        "transaction",
        "build",
        "--tx-in",
        &format!("{first}#0"),
        "--tx-in",
        &format!("{first}#1"),
        "--tx-out",
        &format!("{address} 5000000 + {quantity} {id}.746f6b656e + {others}"),
        "--tx-out-inline-datum-file",
        &datum,
        "--tx-out-reference-script-file",
        &script,
        "--mint",
        &format!("1000 {id}.746f6b656e + {others}"),
        "--mint-script-file",
        &policy,
        "--mint-script-file",
        &other_policy,
        "--change-address",
        address,
        "--out-file",
        &chain.file("wide.body"),
    ])?;

    let signed = chain.sign("dijkstra", "wide", &key)?;
    let outputs = chain.submit(&signed, 2)?;

    Ok((signed, outputs))
}

/// Builds a transaction that spends the script output of the [`sample`]
/// transaction `sample`.
pub fn script_spend(chain: &Chain, sample: &str) -> Result<Signed, Stop> {
    let wallet = &chain.wallets[0];
    let (script, _) = chain.spendable_script()?;

    chain.cli(&[
        "dijkstra",
        "transaction",
        "build",
        "--tx-in",
        &format!("{sample}#1"),
        "--tx-in-script-file",
        &script,
        "--tx-in-inline-datum-present",
        "--tx-in-redeemer-value",
        "9",
        "--tx-in-collateral",
        &format!("{sample}#2"),
        "--tx-out",
        &format!("{} 2000000", wallet.address),
        "--change-address",
        &wallet.address,
        "--out-file",
        &chain.file("spend.body"),
    ])?;

    let key = wallet.signing_key_file.display().to_string();
    chain.sign("dijkstra", "spend", &key)
}

/// Builds a transaction that holds a sub-transaction with a guard, which
/// requires a guard of the transaction that holds it.
pub fn with_sub_transaction(chain: &Chain) -> Result<Signed, Stop> {
    let [_, outer, inner] = &chain.wallets;
    let (outer_input, _) = chain.largest_output(outer)?;
    let (inner_input, lovelace) = chain.largest_output(inner)?;
    let outer_hash = chain.key_hash(outer)?;
    let body = chain.file("sub.body");
    let signed = chain.file("sub.signed");

    chain.cli(&[
        "dijkstra",
        "sub-transaction",
        "build-raw",
        "--tx-in",
        &inner_input,
        "--tx-out",
        &format!("{} {lovelace}", inner.address),
        "--guard-key-hash",
        &chain.key_hash(inner)?,
        "--top-level-guard-key-hash",
        &outer_hash,
        "--out-file",
        &body,
    ])?;
    chain.cli(&[
        "dijkstra",
        "sub-transaction",
        "sign",
        "--sub-tx-file",
        &body,
        "--signing-key-file",
        &inner.signing_key_file.display().to_string(),
        "--out-file",
        &signed,
    ])?;
    chain.cli(&[
        "dijkstra",
        "transaction",
        "build",
        "--tx-in",
        &outer_input,
        "--required-signer-hash",
        &outer_hash,
        "--signed-sub-tx-file",
        &signed,
        "--tx-out",
        &format!("{} 4000000", outer.address),
        "--change-address",
        &outer.address,
        "--out-file",
        &chain.file("outer.body"),
    ])?;

    let key = outer.signing_key_file.display().to_string();
    chain.sign("dijkstra", "outer", &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_keeps_the_sub_transaction_and_its_guards() {
        let view = serde_json::from_str(include_str!("../testdata/outer.view.json")).unwrap();
        let transaction = Transaction::from_view("outer", &view).unwrap();
        let [sub] = &transaction.sub_transactions[..] else {
            panic!("the view holds one sub-transaction");
        };

        assert_eq!(transaction.fee, Some(743));
        assert_eq!(transaction.guards.len(), 1);
        assert_eq!(sub.fee, None);
        assert_eq!(sub.guards.len(), 1);
        assert_eq!(sub.required_top_level_guards, transaction.guards);
    }

    #[test]
    fn a_view_keeps_the_redeemer_the_mint_and_the_metadata() {
        let view = |json: &str| {
            Transaction::from_view("id", &serde_json::from_str(json).unwrap()).unwrap()
        };
        let sample = view(include_str!("../testdata/sample.view.json"));
        let spend = view(include_str!("../testdata/spend.view.json"));

        assert_eq!(sample.mint.len(), 1);
        assert_eq!(sample.metadata["674"], json!([["msg", ["day one"]]]));
        assert_eq!(spend.collateral.len(), 1);
        assert_eq!(
            spend.redeemers,
            vec![Redeemer {
                input: spend.inputs[0].clone(),
                integer: 9,
                memory: 500,
                steps: 64100,
            }]
        );
    }

    #[test]
    fn a_mint_keeps_the_hex_of_a_name_that_is_also_shown_as_text() {
        let view = json!({"policy 46": {"asset 746f6b656e (token)": 7, "asset 0a": 8}});
        let assets = BTreeMap::from([("746f6b656e".to_string(), 7), ("0a".to_string(), 8)]);

        assert_eq!(mint(&view), Ok(Assets::from([("46".to_string(), assets)])));
    }

    #[test]
    fn a_view_with_a_field_in_neither_list_is_refused() {
        let mut view: Value =
            serde_json::from_str(include_str!("../testdata/outer.view.json")).unwrap();
        view["another field"] = json!(1);

        let error = Transaction::from_view("id", &view).unwrap_err();
        assert!(error.contains("another field"), "{error}");
    }

    #[test]
    fn a_view_without_an_era_is_refused() {
        assert!(Transaction::from_view("id", &json!({"inputs": []})).is_err());
    }
}
