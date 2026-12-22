//! The fields of the Cardano messages of UTxO RPC that are compared.
//!
//! A field with its default value is absent from the JSON form of protobuf.

use std::fmt::Display;
use std::str::FromStr;

use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Deserializer, de::Error};

#[derive(Deserialize)]
pub struct Block {
    pub header: BlockHeader,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct BlockHeader {
    #[serde(deserialize_with = "number")]
    pub slot: u64,
    pub hash: Bytes,
    #[serde(deserialize_with = "number")]
    pub height: u64,
}

/// A `Tx` of v1.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tx {
    pub common: TxCommon,
    pub collateral: Option<Collateral>,
    pub fee: Option<BigInt>,
    #[serde(default)]
    pub sub_transactions: Vec<TxCommon>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TxCommon {
    pub hash: Bytes,
    pub inputs: Vec<TxInput>,
    pub outputs: Vec<TxOutput>,
    pub mint: Vec<Multiasset>,
    pub auxiliary: Option<AuxData>,
    pub guards: Vec<Credential>,
    pub required_top_level_guards: Vec<RequiredTopLevelGuard>,
    pub witnesses: WitnessSet,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Collateral {
    pub collateral: Vec<TxInput>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TxInput {
    pub tx_hash: Bytes,
    pub output_index: u32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct WitnessSet {
    pub redeemers: Vec<Redeemer>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Redeemer {
    pub purpose: String,
    pub payload: Option<PlutusData>,
    pub index: u32,
    pub ex_units: ExUnits,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ExUnits {
    #[serde(deserialize_with = "number")]
    pub steps: u64,
    #[serde(deserialize_with = "number")]
    pub memory: u64,
}

#[derive(Deserialize)]
pub struct RequiredTopLevelGuard {
    pub credential: Credential,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Credential {
    AddrKeyHash(Bytes),
    ScriptHash(Bytes),
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AuxData {
    pub metadata: Vec<Metadata>,
}

#[derive(Deserialize)]
pub struct Metadata {
    #[serde(default, deserialize_with = "number")]
    pub label: u64,
    pub value: Metadatum,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metadatum {
    #[serde(deserialize_with = "number")]
    Int(i64),
    Bytes(Bytes),
    Text(String),
    Array(Items<Metadatum>),
    Map(Pairs<Metadatum>),
}

#[derive(Deserialize)]
pub struct TxOutput {
    pub address: Bytes,
    pub coin: BigInt,
    #[serde(default)]
    pub assets: Vec<Multiasset>,
    pub datum: Option<Datum>,
    pub script: Option<Script>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Multiasset {
    pub policy_id: Bytes,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub struct Asset {
    #[serde(default)]
    pub name: Bytes,
    /// The quantity, which v1alpha names by the kind of the asset.
    #[serde(alias = "outputCoin", alias = "mintCoin")]
    pub quantity: BigInt,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Datum {
    pub hash: Bytes,
    pub payload: Option<PlutusData>,
    pub original_cbor: Bytes,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Script {
    PlutusV1(Bytes),
    PlutusV2(Bytes),
    PlutusV3(Bytes),
    PlutusV4(Bytes),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlutusData {
    Constr(Constr),
    Map(Pairs<PlutusData>),
    BigInt(BigInt),
    BoundedBytes(Bytes),
    Array(Items<PlutusData>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Constr {
    #[serde(default)]
    pub tag: u32,
    #[serde(default, deserialize_with = "number")]
    pub any_constructor: u64,
    #[serde(default = "Vec::new")]
    pub fields: Vec<PlutusData>,
}

#[derive(Deserialize)]
pub struct Items<T> {
    #[serde(default = "Vec::new")]
    pub items: Vec<T>,
}

#[derive(Deserialize)]
pub struct Pairs<T> {
    #[serde(default = "Vec::new")]
    pub pairs: Vec<Pair<T>>,
}

#[derive(Deserialize)]
pub struct Pair<T> {
    pub key: T,
    pub value: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BigInt {
    #[serde(deserialize_with = "number")]
    Int(i64),
    BigUInt(Bytes),
    /// The magnitude of `-1 - n` for a negative integer `n`.
    BigNInt(Bytes),
}

impl BigInt {
    pub fn value(&self) -> Result<i128, String> {
        match self {
            Self::Int(value) => Ok((*value).into()),
            Self::BigUInt(bytes) => bytes.magnitude(),
            Self::BigNInt(bytes) => Ok(-1 - bytes.magnitude()?),
        }
    }

    pub fn natural(&self) -> Result<u64, String> {
        let value = self.value()?;
        value
            .try_into()
            .map_err(|_| format!("{value} is not a natural number of 64 bits"))
    }
}

/// Bytes, which are base64 text in JSON.
#[derive(Default)]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    pub fn hex(&self) -> String {
        hex::encode(&self.0)
    }

    fn magnitude(&self) -> Result<i128, String> {
        self.0
            .iter()
            .try_fold(0i128, |value, byte| {
                value.checked_mul(256)?.checked_add((*byte).into())
            })
            .ok_or_else(|| format!("the integer {} is wider than 127 bits", self.hex()))
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        BASE64_STANDARD
            .decode(text)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

/// Reads a 64 bit number, which is text in JSON.
fn number<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr<Err: Display>,
{
    String::deserialize(deserializer)?
        .parse()
        .map_err(D::Error::custom)
}
