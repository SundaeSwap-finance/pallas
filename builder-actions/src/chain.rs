//! The local chain as cardano-cli reports it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, value::RawValue};

use crate::outcome::{IntoStop, Stop};

const CONFIRMATION_LIMIT: Duration = Duration::from_secs(120);
const NEXT_BLOCK_LIMIT: Duration = Duration::from_secs(60);

/// Asset amounts by policy and asset name, both in hex.
pub type Assets = BTreeMap<String, BTreeMap<String, i128>>;

/// Outputs by their transaction id and index, written `id#index`.
pub type Outputs = BTreeMap<String, Output>;

/// A local chain started by cardano-testnet.
pub struct Chain {
    pub socket: PathBuf,
    pub magic: u64,
    pub system_start: String,
    pub wallets: [Wallet; 3],
    /// The verification key of a registered stake address.
    pub stake_key_file: PathBuf,
    cli: PathBuf,
    files: PathBuf,
}

/// A funded address and the files of its keys.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wallet {
    pub address: String,
    pub signing_key_file: PathBuf,
    pub verification_key_file: PathBuf,
}

/// The last block of the chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tip {
    pub block: u64,
    pub hash: String,
    pub slot: u64,
}

/// A transaction output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Output {
    pub address: String,
    pub lovelace: u64,
    pub assets: Assets,
    pub datum_hash: Option<String>,
    /// The CBOR of the inline datum, in hex.
    pub inline_datum: Option<String>,
    pub reference_script: Option<Script>,
}

/// A script and the name cardano-cli gives its language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    #[serde(rename = "type")]
    pub language: String,
    #[serde(rename = "cborHex")]
    pub cbor: String,
}

/// Outputs and the inline datums they hold, by the id of the output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Unspent {
    pub outputs: Outputs,
    pub inline_datums: BTreeMap<String, InlineDatum>,
}

/// The hash and the value of an inline datum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InlineDatum {
    pub hash: String,
    pub value: PlutusData,
}

/// Plutus data in the detailed JSON form of cardano-cli.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlutusData {
    #[serde(serialize_with = "integer_as_text", deserialize_with = "integer")]
    pub int: Option<i128>,
    pub bytes: Option<String>,
    pub list: Option<Vec<PlutusData>>,
    pub map: Option<Vec<PlutusPair>>,
    pub constructor: Option<u64>,
    pub fields: Option<Vec<PlutusData>>,
}

/// An entry of a map in [`PlutusData`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlutusPair {
    pub k: PlutusData,
    pub v: PlutusData,
}

/// Writes an integer as text, since a JSON value holds 64 bits.
fn integer_as_text<S: Serializer>(
    integer: &Option<i128>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    integer
        .map(|integer| integer.to_string())
        .serialize(serializer)
}

fn integer<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i128>, D::Error> {
    let number = <&RawValue>::deserialize(deserializer)?.get();
    parse_integer(number)
        .map(Some)
        .ok_or_else(|| D::Error::custom(format!("{number} is not an integer of 128 bits")))
}

/// Parses an integer, which cardano-cli writes with an exponent above 10^19.
fn parse_integer(number: &str) -> Option<i128> {
    let Some((significand, exponent)) = number.split_once('e') else {
        return number.parse().ok();
    };
    let (whole, fraction) = significand.split_once('.').unwrap_or((significand, ""));
    let fraction = fraction.trim_end_matches('0');
    let zeros = exponent
        .parse::<u32>()
        .ok()?
        .checked_sub(fraction.len().try_into().ok()?)?;

    format!("{whole}{fraction}")
        .parse::<i128>()
        .ok()?
        .checked_mul(10_i128.checked_pow(zeros)?)
}

#[derive(Deserialize)]
struct Manifest {
    network: Network,
    nodes: Vec<Node>,
    wallets: Vec<Wallet>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Network {
    magic: u64,
    system_start: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    socket_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CliOutput {
    address: String,
    value: BTreeMap<String, Value>,
    #[serde(default)]
    datumhash: Option<String>,
    inline_datum_raw: Option<String>,
    reference_script: Option<CliReferenceScript>,
}

#[derive(Deserialize)]
struct CliInlineDatum {
    #[serde(rename = "inlineDatumhash")]
    hash: Option<String>,
    #[serde(rename = "inlineDatum")]
    value: Option<PlutusData>,
}

#[derive(Deserialize)]
struct CliReferenceScript {
    script: Script,
}

/// Reads the output of `cardano-cli query utxo --output-json`.
pub fn parse_outputs(json: &str) -> Result<Outputs, serde_json::Error> {
    serde_json::from_str::<BTreeMap<String, CliOutput>>(json)?
        .into_iter()
        .map(|(id, output)| Ok((id, output.try_into()?)))
        .collect()
}

/// Reads the inline datums in the output of `cardano-cli query utxo
/// --output-json`.
pub fn parse_inline_datums(json: &str) -> Result<BTreeMap<String, InlineDatum>, serde_json::Error> {
    let outputs: BTreeMap<String, CliInlineDatum> = serde_json::from_str(json)?;

    outputs
        .into_iter()
        .filter_map(|(id, output)| match (output.hash, output.value) {
            (None, None) => None,
            (Some(hash), Some(value)) => Some(Ok((id, InlineDatum { hash, value }))),
            _ => Some(Err(Error::custom(format!(
                "output {id} has an inline datum or its hash without the other"
            )))),
        })
        .collect()
}

impl TryFrom<CliOutput> for Output {
    type Error = serde_json::Error;

    fn try_from(output: CliOutput) -> Result<Self, Self::Error> {
        let mut lovelace = 0;
        let mut assets = Assets::new();

        for (key, amount) in output.value {
            if key == "lovelace" {
                lovelace = serde_json::from_value(amount)?;
            } else {
                assets.insert(key, serde_json::from_value(amount)?);
            }
        }

        Ok(Self {
            address: output.address,
            lovelace,
            assets,
            datum_hash: output.datumhash,
            inline_datum: output.inline_datum_raw,
            reference_script: output.reference_script.map(|reference| reference.script),
        })
    }
}

impl Chain {
    /// Opens the chain cardano-testnet wrote to `directory`.
    pub fn open(directory: &Path, cli: &Path, files: &Path) -> Result<Self, Stop> {
        let manifest = std::fs::read(directory.join("manifest.json"))
            .or_setup("reading the manifest of cardano-testnet")?;
        let manifest: Manifest = serde_json::from_slice(&manifest)
            .or_setup("parsing the manifest of cardano-testnet")?;

        let node = manifest
            .nodes
            .first()
            .ok_or("no node")
            .or_setup("reading the manifest of cardano-testnet")?;
        let wallets = manifest
            .wallets
            .into_iter()
            .map(|wallet| Wallet {
                address: wallet.address,
                signing_key_file: directory.join(wallet.signing_key_file),
                verification_key_file: directory.join(wallet.verification_key_file),
            })
            .collect::<Vec<_>>()
            .try_into()
            .or_setup("reading three wallets from the manifest of cardano-testnet")?;

        std::fs::create_dir_all(files).or_setup("creating the directory for transaction files")?;

        Ok(Self {
            socket: directory.join(&node.socket_path),
            magic: manifest.network.magic,
            system_start: manifest.network.system_start,
            wallets,
            stake_key_file: directory.join("stake-delegators/delegator1/staking.vkey"),
            cli: cli.to_path_buf(),
            files: files.to_path_buf(),
        })
    }

    /// Runs cardano-cli and returns what it printed.
    pub fn cli(&self, arguments: &[&str]) -> Result<String, Stop> {
        let output = Command::new(&self.cli)
            .args(arguments)
            .env("CARDANO_NODE_SOCKET_PATH", &self.socket)
            .env("CARDANO_NODE_NETWORK_ID", self.magic.to_string())
            .output()
            .or_setup("starting cardano-cli")?;

        if output.status.success() {
            String::from_utf8(output.stdout).or_setup("reading the output of cardano-cli")
        } else {
            Err(Stop::Setup(format!(
                "cardano-cli {} failed: {}",
                arguments.join(" "),
                String::from_utf8_lossy(&output.stderr)
            )))
        }
    }

    /// Runs cardano-cli and parses the JSON it printed.
    pub fn cli_json<T: DeserializeOwned>(&self, arguments: &[&str]) -> Result<T, Stop> {
        serde_json::from_str(&self.cli(arguments)?)
            .or_setup(&format!("parsing cardano-cli {}", arguments.join(" ")))
    }

    /// The path of a transaction file.
    pub fn file(&self, name: &str) -> String {
        self.files.join(name).display().to_string()
    }

    /// Writes a file for cardano-cli to read and returns its path.
    pub fn write(&self, name: &str, content: &str) -> Result<String, Stop> {
        let path = self.file(name);
        std::fs::write(&path, content).or_setup("writing a file for cardano-cli")?;
        Ok(path)
    }

    pub fn tip(&self) -> Result<Tip, Stop> {
        self.cli_json(&["dijkstra", "query", "tip"])
    }

    /// Waits for a block after the last one.
    pub fn wait_for_next_block(&self) -> Result<(), Stop> {
        wait_for_next_block(|| self.tip(), NEXT_BLOCK_LIMIT)
    }

    pub fn protocol_parameters(&self) -> Result<Value, Stop> {
        self.cli_json(&["dijkstra", "query", "protocol-parameters"])
    }

    /// Checks that the last block is in `era` at protocol `major`.
    pub fn check_protocol(&self, era: &str, major: u64) -> Result<(), Stop> {
        let tip: Value = self.cli_json(&["dijkstra", "query", "tip"])?;
        let version = &self.protocol_parameters()?["protocolVersion"]["major"];

        if tip["era"] == era && tip.get("hash").is_some() && *version == major {
            Ok(())
        } else {
            Err(Stop::Setup(format!(
                "the chain is at protocol {version} with the tip {tip}"
            )))
        }
    }

    /// The outputs `selection` names, in the options of `query utxo`.
    pub fn outputs(&self, selection: &[&str]) -> Result<Outputs, Stop> {
        parse_outputs(&self.query_outputs(selection)?)
            .or_setup("parsing the outputs of cardano-cli")
    }

    /// The outputs `selection` names and their inline datums.
    pub fn unspent(&self, selection: &[&str]) -> Result<Unspent, Stop> {
        let json = self.query_outputs(selection)?;

        Ok(Unspent {
            outputs: parse_outputs(&json).or_setup("parsing the outputs of cardano-cli")?,
            inline_datums: parse_inline_datums(&json)
                .or_setup("parsing the inline datums of cardano-cli")?,
        })
    }

    /// The outputs with the ids of `outputs` and their inline datums.
    pub fn unspent_of(&self, outputs: &Outputs) -> Result<Unspent, Stop> {
        let selection: Vec<&str> = outputs.keys().flat_map(|id| ["--tx-in", id]).collect();
        self.unspent(&selection)
    }

    fn query_outputs(&self, selection: &[&str]) -> Result<String, Stop> {
        let mut arguments = vec!["dijkstra", "query", "utxo", "--output-json"];
        arguments.extend(selection);
        self.cli(&arguments)
    }

    /// The output of `wallet` with the most lovelace and nothing else.
    pub fn largest_output(&self, wallet: &Wallet) -> Result<(String, u64), Stop> {
        self.outputs(&["--address", &wallet.address])?
            .into_iter()
            .filter(|(_, output)| output.assets.is_empty() && output.reference_script.is_none())
            .map(|(id, output)| (id, output.lovelace))
            .max_by_key(|(_, lovelace)| *lovelace)
            .ok_or("the wallet is empty")
            .or_setup("selecting an input")
    }

    pub fn key_hash(&self, wallet: &Wallet) -> Result<String, Stop> {
        let hash = self.cli(&[
            "dijkstra",
            "address",
            "key-hash",
            "--payment-verification-key-file",
            &wallet.verification_key_file.display().to_string(),
        ])?;

        Ok(hash.trim().to_string())
    }

    /// The first `count` outputs of a transaction, once they are on the chain.
    pub fn confirmed_outputs(&self, id: &str, count: usize) -> Result<Option<Outputs>, Stop> {
        let ids: Vec<String> = (0..count).map(|index| format!("{id}#{index}")).collect();
        let selection: Vec<&str> = ids.iter().flat_map(|id| ["--tx-in", id]).collect();
        let start = Instant::now();

        loop {
            let outputs = self.outputs(&selection)?;

            if outputs.len() == count {
                return Ok(Some(outputs));
            }
            if start.elapsed() > CONFIRMATION_LIMIT {
                return Ok(None);
            }

            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// Waits until `tip` returns a later block than it returned first.
fn wait_for_next_block(
    mut tip: impl FnMut() -> Result<Tip, Stop>,
    limit: Duration,
) -> Result<(), Stop> {
    let start = Instant::now();
    let last = tip()?.block;

    while tip()?.block <= last {
        if start.elapsed() >= limit {
            return Err(Stop::Setup(format!(
                "no block came after block {last} in {} s",
                limit.as_secs()
            )));
        }

        std::thread::sleep(Duration::from_millis(500));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip(block: u64) -> Tip {
        Tip {
            block,
            hash: "aa".into(),
            slot: 9,
        }
    }

    #[test]
    fn a_chain_that_stays_at_its_last_block_is_a_setup_failure() {
        assert!(matches!(
            wait_for_next_block(|| Ok(tip(7)), Duration::ZERO),
            Err(Stop::Setup(_))
        ));
    }

    #[test]
    fn a_chain_that_gains_a_block_has_a_next_block() {
        let mut blocks = [7, 7, 8].into_iter();
        let result = wait_for_next_block(|| Ok(tip(blocks.next().unwrap())), NEXT_BLOCK_LIMIT);

        assert_eq!(result, Ok(()));
        assert_eq!(blocks.next(), None);
    }

    #[test]
    fn an_output_keeps_its_datum_script_and_assets() {
        let outputs = parse_outputs(include_str!("../testdata/utxo.json")).unwrap();
        let sample = "988cbf4183ef28dbbffff8a2dc130c6530ee4e270a8cfdac78fb0c8b26d0b983";

        let output = &outputs[&format!("{sample}#0")];
        let policy = "4643392de1f99abc23cf7c6d88385a38310b1c7c907d17999f6c39ef";

        assert_eq!(output.lovelace, 5_000_000);
        assert_eq!(output.assets[policy]["6461790a"], 7);
        assert_eq!(output.inline_datum.as_deref(), Some("182a"));
        assert_eq!(output.datum_hash, None);
        assert_eq!(
            output.reference_script,
            Some(Script {
                language: "PlutusScriptV3".into(),
                cbor: "450101002499".into(),
            })
        );

        assert_eq!(
            outputs[&format!("{sample}#3")].datum_hash.as_deref(),
            Some("45262f40ee42b0f71855608c466ff80dec3728859a2de93ef71e56d9105510a6")
        );
    }

    #[test]
    fn an_inline_datum_keeps_integers_wider_than_64_bits() {
        let datums = parse_inline_datums(include_str!("../testdata/wide.utxo.json")).unwrap();
        let integers: Vec<_> = datums["aa#0"]
            .value
            .fields
            .iter()
            .flatten()
            .filter_map(|field| field.int)
            .collect();

        assert_eq!(integers, [42, (1 << 63) + 5, -(1 << 63) - 5, 1_i128 << 70]);
    }

    #[test]
    fn a_number_with_an_exponent_is_read_exactly() {
        assert_eq!(parse_integer("-1.2e20"), Some(-120_000_000_000_000_000_000));
        assert_eq!(parse_integer("1e20"), Some(100_000_000_000_000_000_000));
        assert_eq!(parse_integer("1.25e1"), None);
        assert_eq!(parse_integer("1e40"), None);
    }

    #[test]
    fn an_output_without_an_inline_datum_has_none() {
        let datums = parse_inline_datums(include_str!("../testdata/utxo.json")).unwrap();
        let sample = "988cbf4183ef28dbbffff8a2dc130c6530ee4e270a8cfdac78fb0c8b26d0b983";

        assert_eq!(
            datums[&format!("{sample}#0")].value,
            PlutusData {
                int: Some(42),
                ..PlutusData::default()
            }
        );
        assert!(!datums.contains_key(&format!("{sample}#3")));
    }
}
