//! Dijkstra values decoded by pallas compared leaf by leaf with the ledger's
//! reading of them.
#![cfg(feature = "unstable")]

mod comparison;
mod differences;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use comparison::{
    Accepted, Allowance, Allowed, Answer, ComparedLayer, Coverage, Disagreement, Expected,
    Judgement, Key, Layer, Outcome, Owner, Records, Reference, Row, WholeInput, catch, cddl_pin,
    judge, kinds_from_env,
};
use differences::{RowDifference, Shown};
use pallas_codec::minicbor;
use pallas_codec::utils::{KeepRaw, Nullable};
use pallas_crypto::hash::Hasher;
use pallas_primitives::dijkstra;
use pallas_primitives::{
    BigInt, Metadatum, Nonce, NonceVariant, PlutusData, RationalNumber, Relay, StakeCredential,
    VrfCert,
};
use serde_json::{Map, Value, json};

const UNCREDITED: &[(&str, &str)] = &[
    ("language", "no rule refers to it"),
    (
        "mempool_transaction",
        "the writer reads a transaction with the block decoder, so it draws block_transaction",
    ),
    ("potential_languages", "no rule refers to it"),
    ("signkey_kes", "no rule refers to it"),
];

const UNEXERCISED: &[(&str, &str)] = &[
    ("block .txs[].aux.plutus", DRAWS_LEAVE_UNSET),
    ("block .txs[].body.certs[]#pool_reg.bls", DRAWS_LEAVE_UNSET),
    (
        "block .txs[].body.sub_txs{}.body.certs[]#pool_reg.bls",
        DRAWS_LEAVE_UNSET,
    ),
    (
        "block .txs[].body.sub_txs{}.body.proposals[].action#hard_fork.prev",
        DRAWS_LEAVE_UNSET,
    ),
    ("body .sub_txs{}.body.certs[]#deleg.pool", DRAWS_LEAVE_UNSET),
    (
        "body .sub_txs{}.body.certs[]#pool_reg.bls",
        DRAWS_LEAVE_UNSET,
    ),
    (
        "tx .body.proposals[].action#no_confidence.prev",
        DRAWS_LEAVE_UNSET,
    ),
    (
        "tx .body.sub_txs{}.body.certs[]#pool_reg.bls",
        DRAWS_LEAVE_UNSET,
    ),
    (
        "tx .body.sub_txs{}.body.certs[]#reg_deleg.pool",
        DRAWS_LEAVE_UNSET,
    ),
];

const DRAWS_LEAVE_UNSET: &str = "no value the writer draws for this kind sets the field";

const UNENCODED: &[(&str, &str)] = &[
    ("block .header.hash", HEADER_HASH),
    ("header .hash", HEADER_HASH),
];

const HEADER_HASH: &str = "the header's hash, which the ledger computes from the header";

const LACKS: &str = "pallas lacks a leaf";
const EXTRA: &str = "pallas has an extra leaf";
const DIFFERS: &str = "a leaf differs";

fn encode<T: minicbor::Encode<()>>(x: &T) -> Vec<u8> {
    minicbor::to_vec(x).expect("encode to a vec")
}

trait Leaf {
    fn leaf(&self) -> Value;
}

fn primitive<T: minicbor::Encode<()>>(x: T) -> Value {
    raw(&encode(&x))
}

fn bytes_leaf(x: &[u8]) -> Value {
    primitive(<&minicbor::bytes::ByteSlice>::from(x))
}

impl<T: Leaf> Leaf for Option<T> {
    fn leaf(&self) -> Value {
        self.as_ref()
            .map_or_else(|| primitive(None::<u8>), Leaf::leaf)
    }
}

impl Leaf for pallas_primitives::NetworkId {
    fn leaf(&self) -> Value {
        primitive(u8::from(*self))
    }
}

impl<T: Leaf + ?Sized> Leaf for &T {
    fn leaf(&self) -> Value {
        (**self).leaf()
    }
}

macro_rules! unsigned_leaf {
    ($($t:ty),*) => {$(
        impl Leaf for $t {
            fn leaf(&self) -> Value {
                primitive(*self)
            }
        }
    )*};
}

unsigned_leaf!(u8, u16, u32, u64);

impl<const N: usize> Leaf for pallas_crypto::hash::Hash<N> {
    fn leaf(&self) -> Value {
        bytes_leaf(self.as_ref())
    }
}

impl Leaf for pallas_codec::utils::Bytes {
    fn leaf(&self) -> Value {
        bytes_leaf(self)
    }
}

impl Leaf for String {
    fn leaf(&self) -> Value {
        primitive(self.as_str())
    }
}

impl Leaf for pallas_codec::utils::NonZeroInt {
    fn leaf(&self) -> Value {
        primitive(i64::from(self))
    }
}

impl Leaf for pallas_codec::utils::PositiveCoin {
    fn leaf(&self) -> Value {
        primitive(u64::from(*self))
    }
}

impl Leaf for pallas_codec::utils::Int {
    fn leaf(&self) -> Value {
        primitive(self.0)
    }
}

fn leaf<T: Leaf + ?Sized>(x: &T) -> Value {
    x.leaf()
}

fn encoded<T: minicbor::Encode<()>>(x: &T) -> Value {
    raw(&encode(x))
}

fn raw(bytes: &[u8]) -> Value {
    json!({ "cbor": hex::encode(bytes) })
}

fn optional<T>(x: Option<&T>, f: impl FnOnce(&T) -> Value) -> Value {
    x.map(f).unwrap_or(Value::Null)
}

fn nullable<T: Clone>(x: &Nullable<T>, f: impl FnOnce(&T) -> Value) -> Value {
    match x {
        Nullable::Some(v) => f(v),
        Nullable::Null | Nullable::Undefined => Value::Null,
    }
}

fn set(items: impl IntoIterator<Item = Value>) -> Value {
    json!({ "set": items.into_iter().collect::<Vec<_>>() })
}

fn oset(items: impl IntoIterator<Item = Value>) -> Value {
    json!({ "oset": items.into_iter().collect::<Vec<_>>() })
}

fn map(pairs: impl IntoIterator<Item = (Value, Value)>) -> Value {
    json!({ "map": pairs.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>() })
}

fn omap(pairs: impl IntoIterator<Item = (Value, Value)>) -> Value {
    json!({ "omap": pairs.into_iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>() })
}

fn tagged(tag: &str, fields: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    m.insert("tag".into(), json!(tag));
    for (k, v) in fields {
        m.insert(k.into(), v);
    }
    Value::Object(m)
}

fn object(fields: Vec<(&str, Value)>) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn int(x: impl ToString) -> Value {
    json!(x.to_string())
}

fn keyed<'a, T: minicbor::Encode<()> + 'a>(
    items: impl IntoIterator<Item = &'a T>,
    f: impl Fn(&T) -> Value,
) -> Value {
    map(items.into_iter().map(|x| (encoded(x), f(x))))
}

fn keyed_map<'a, K: minicbor::Encode<()> + 'a, V: 'a>(
    entries: impl IntoIterator<Item = (&'a K, &'a V)>,
    f: impl Fn(&K) -> Value,
    g: impl Fn(&V) -> Value,
) -> Value {
    map(entries
        .into_iter()
        .map(|(k, v)| (encoded(k), object(vec![("key", f(k)), ("value", g(v))]))))
}

fn credential(x: &StakeCredential) -> Value {
    match x {
        StakeCredential::AddrKeyhash(h) => tagged("key", vec![("hash", leaf(h))]),
        StakeCredential::ScriptHash(h) => tagged("script", vec![("hash", leaf(h))]),
    }
}

fn input(x: &dijkstra::TransactionInput) -> Value {
    object(vec![
        ("tx", leaf(&x.transaction_id)),
        ("index", int(x.index)),
    ])
}

fn input_set<'a>(xs: impl IntoIterator<Item = &'a dijkstra::TransactionInput>) -> Value {
    keyed(xs, input)
}

fn ratio(x: &RationalNumber) -> Value {
    let g = greatest_common_divisor(x.numerator.into(), x.denominator.into()).max(1) as u64;
    object(vec![
        ("numerator", int(x.numerator / g)),
        ("denominator", int(x.denominator / g)),
    ])
}

fn anchor(x: &dijkstra::Anchor) -> Value {
    object(vec![("url", leaf(&x.url)), ("hash", leaf(&x.content_hash))])
}

fn action_id(x: &pallas_primitives::conway::GovActionId) -> Value {
    object(vec![
        ("tx", leaf(&x.transaction_id)),
        ("index", int(x.action_index)),
    ])
}

fn previous(x: Option<&dijkstra::GovActionId>) -> Value {
    optional(x, |id| action_id(id))
}

fn drep(x: &dijkstra::DRep) -> Value {
    match x {
        dijkstra::DRep::Key(h) => tagged("key", vec![("hash", leaf(h))]),
        dijkstra::DRep::Script(h) => tagged("script", vec![("hash", leaf(h))]),
        dijkstra::DRep::Abstain => tagged("abstain", vec![]),
        dijkstra::DRep::NoConfidence => tagged("no_confidence", vec![]),
    }
}

fn relay(x: &Relay) -> Value {
    match x {
        Relay::SingleHostAddr(port, v4, v6) => tagged(
            "addr",
            vec![
                ("port", optional(port.as_ref(), |p| int(p))),
                ("ipv4", optional(v4.as_ref(), leaf)),
                ("ipv6", optional(v6.as_ref(), leaf)),
            ],
        ),
        Relay::SingleHostName(port, dns) => tagged(
            "name",
            vec![
                ("port", optional(port.as_ref(), |p| int(p))),
                ("dns", leaf(dns)),
            ],
        ),
        Relay::MultiHostName(dns) => tagged("multi", vec![("dns", leaf(dns))]),
    }
}

fn leaf_map<'a, K: Leaf + 'a, V: Leaf + 'a>(
    x: Option<impl IntoIterator<Item = (&'a K, &'a V)>>,
) -> Value {
    match x {
        None => map([]),
        Some(it) => map(it.into_iter().map(|(k, v)| (leaf(k), leaf(v)))),
    }
}

fn decimal(be: &[u8]) -> String {
    let mut n: Vec<u8> = be.iter().copied().skip_while(|b| *b == 0).collect();
    if n.is_empty() {
        return "0".into();
    }
    let mut out = Vec::new();
    while !n.is_empty() {
        let mut rem: u32 = 0;
        let mut q = Vec::with_capacity(n.len());
        for &b in &n {
            let cur = rem * 256 + b as u32;
            let digit = cur / 10;
            rem = cur % 10;
            if !(q.is_empty() && digit == 0) {
                q.push(digit as u8);
            }
        }
        out.push(b'0' + rem as u8);
        n = q;
    }
    out.reverse();
    String::from_utf8(out).expect("ascii digits")
}

fn negative_decimal(be: &[u8]) -> String {
    let mut v = be.to_vec();
    let mut i = v.len();
    loop {
        if i == 0 {
            v.insert(0, 1);
            break;
        }
        i -= 1;
        if v[i] == 255 {
            v[i] = 0;
        } else {
            v[i] += 1;
            break;
        }
    }
    format!("-{}", decimal(&v))
}

fn data(x: &PlutusData) -> Value {
    match x {
        PlutusData::Constr(c) => {
            let ix = match c.tag {
                121..=127 => (c.tag - 121).to_string(),
                1280..=1400 => (c.tag - 1280 + 7).to_string(),
                102 => c.any_constructor.map(|i| i.to_string()).unwrap_or_default(),
                t => format!("tag {t}"),
            };
            tagged(
                "constr",
                vec![
                    ("ix", json!(ix)),
                    ("fields", Value::Array(c.fields.iter().map(data).collect())),
                ],
            )
        }
        PlutusData::Map(kvs) => tagged(
            "map",
            vec![(
                "entries",
                Value::Array(kvs.iter().map(|(k, v)| json!([data(k), data(v)])).collect()),
            )],
        ),
        PlutusData::Array(xs) => tagged(
            "list",
            vec![("items", Value::Array(xs.iter().map(data).collect()))],
        ),
        PlutusData::BigInt(BigInt::Int(i)) => {
            tagged("int", vec![("v", json!(i128::from(i.0).to_string()))])
        }
        PlutusData::BigInt(BigInt::BigUInt(b)) => tagged("int", vec![("v", json!(decimal(b)))]),
        PlutusData::BigInt(BigInt::BigNInt(b)) => {
            tagged("int", vec![("v", json!(negative_decimal(b)))])
        }
        PlutusData::BoundedBytes(b) => {
            tagged("bytes", vec![("v", json!(hex::encode(b.as_slice())))])
        }
    }
}

fn native(x: &dijkstra::NativeScript) -> Value {
    use dijkstra::NativeScript as S;
    let all = |xs: &[S]| Value::Array(xs.iter().map(native).collect());
    match x {
        S::ScriptPubkey(h) => tagged("sig", vec![("hash", leaf(h))]),
        S::ScriptAll(xs) => tagged("all", vec![("scripts", all(xs))]),
        S::ScriptAny(xs) => tagged("any", vec![("scripts", all(xs))]),
        S::ScriptNOfK(m, xs) => tagged(
            "m_of",
            vec![("m", json!(m.to_string())), ("scripts", all(xs))],
        ),
        S::InvalidBefore(s) => tagged("start", vec![("slot", leaf(s))]),
        S::InvalidHereafter(s) => tagged("expire", vec![("slot", leaf(s))]),
        S::ScriptRequireGuard(c) => tagged("guard", vec![("cred", credential(c))]),
    }
}

fn native_script(x: &dijkstra::NativeScript) -> Value {
    tagged("native", vec![("script", native(x))])
}

fn plutus<const V: usize>(x: &dijkstra::PlutusScript<V>) -> Value {
    tagged(
        &format!("plutus_v{V}"),
        vec![("bytes", json!(hex::encode(x.0.as_slice())))],
    )
}

fn plutus_hash<const V: usize>(x: &dijkstra::PlutusScript<V>) -> Value {
    leaf(&Hasher::<224>::hash_tagged(x.0.as_slice(), V as u8))
}

fn script_ref(x: &dijkstra::ScriptRef) -> Value {
    match x {
        dijkstra::ScriptRef::NativeScript(s) => native_script(s),
        dijkstra::ScriptRef::PlutusV1Script(s) => plutus(s),
        dijkstra::ScriptRef::PlutusV2Script(s) => plutus(s),
        dijkstra::ScriptRef::PlutusV3Script(s) => plutus(s),
        dijkstra::ScriptRef::PlutusV4Script(s) => plutus(s),
    }
}

fn assets<A: Leaf>(m: &dijkstra::Multiasset<A>) -> Value {
    map(m
        .iter()
        .map(|(p, names)| (leaf(p), leaf_map(Some(names.iter())))))
}

fn output(x: &dijkstra::TransactionOutput) -> Value {
    use pallas_primitives::{alonzo, conway};
    match x {
        dijkstra::TransactionOutput::Legacy(o) => {
            let (coin, multi) = match &o.amount {
                alonzo::Value::Coin(c) => (leaf(c), map([])),
                alonzo::Value::Multiasset(c, m) => (leaf(c), assets(m)),
            };
            object(vec![
                ("address", leaf(&o.address)),
                ("coin", coin),
                ("assets", multi),
                (
                    "datum",
                    optional(o.datum_hash.as_ref(), |h| {
                        tagged("hash", vec![("hash", leaf(h))])
                    }),
                ),
                ("script", Value::Null),
            ])
        }
        dijkstra::TransactionOutput::PostAlonzo(o) => {
            let (coin, multi) = match &*o.value {
                conway::Value::Coin(c) => (leaf(c), map([])),
                conway::Value::Multiasset(c, m) => (leaf(c), assets(m)),
            };
            let datum = optional(o.datum_option.as_ref(), |x| match &**x {
                dijkstra::DatumOption::Hash(h) => tagged("hash", vec![("hash", leaf(h))]),
                dijkstra::DatumOption::Data(w) => tagged("inline", vec![("data", data(&w.0))]),
            });
            object(vec![
                ("address", leaf(&o.address)),
                ("coin", coin),
                ("assets", multi),
                ("datum", datum),
                (
                    "script",
                    optional(o.script_ref.as_ref(), |s| script_ref(&s.0)),
                ),
            ])
        }
    }
}

fn certificate(x: &dijkstra::Certificate) -> Value {
    match x {
        dijkstra::Certificate::PoolRegistration {
            operator,
            vrf_keyhash,
            bls_key,
            pledge,
            cost,
            margin,
            reward_account,
            pool_owners,
            relays,
            pool_metadata,
        } => tagged(
            "pool_reg",
            vec![
                ("operator", leaf(operator)),
                ("vrf", leaf(vrf_keyhash)),
                (
                    "bls",
                    optional(bls_key.as_ref(), |k| {
                        nullable(k, |k| {
                            object(vec![
                                ("key", leaf(&k.bls_pubkey)),
                                ("proof", leaf(&k.bls_possession_proof)),
                            ])
                        })
                    }),
                ),
                ("pledge", leaf(pledge)),
                ("cost", leaf(cost)),
                ("margin", ratio(margin)),
                ("account", leaf(reward_account)),
                ("owners", set(pool_owners.iter().map(leaf))),
                ("relays", Value::Array(relays.iter().map(relay).collect())),
                (
                    "metadata",
                    optional(pool_metadata.as_ref(), |m| {
                        object(vec![("url", leaf(&m.url)), ("hash", leaf(&m.hash))])
                    }),
                ),
            ],
        ),
        dijkstra::Certificate::PoolRetirement(pool, epoch) => tagged(
            "pool_retire",
            vec![("pool", leaf(pool)), ("epoch", leaf(epoch))],
        ),
        dijkstra::Certificate::Reg(c, coin) => tagged(
            "reg",
            vec![("cred", credential(c)), ("deposit", leaf(coin))],
        ),
        dijkstra::Certificate::UnReg(c, coin) => tagged(
            "unreg",
            vec![("cred", credential(c)), ("refund", leaf(coin))],
        ),
        dijkstra::Certificate::StakeDelegation(c, pool) => delegation(c, Some(pool), None, None),
        dijkstra::Certificate::VoteDeleg(c, to) => delegation(c, None, Some(to), None),
        dijkstra::Certificate::StakeVoteDeleg(c, pool, to) => {
            delegation(c, Some(pool), Some(to), None)
        }
        dijkstra::Certificate::StakeRegDeleg(c, pool, coin) => {
            delegation(c, Some(pool), None, Some(coin))
        }
        dijkstra::Certificate::VoteRegDeleg(c, to, coin) => {
            delegation(c, None, Some(to), Some(coin))
        }
        dijkstra::Certificate::StakeVoteRegDeleg(c, pool, to, coin) => {
            delegation(c, Some(pool), Some(to), Some(coin))
        }
        dijkstra::Certificate::AuthCommitteeHot(cold, hot) => tagged(
            "auth_committee_hot",
            vec![("cold", credential(cold)), ("hot", credential(hot))],
        ),
        dijkstra::Certificate::ResignCommitteeCold(cold, a) => tagged(
            "resign_committee_cold",
            vec![
                ("cold", credential(cold)),
                ("anchor", optional(a.as_ref(), anchor)),
            ],
        ),
        dijkstra::Certificate::RegDRepCert(c, coin, a) => tagged(
            "reg_drep",
            vec![
                ("cred", credential(c)),
                ("deposit", leaf(coin)),
                ("anchor", optional(a.as_ref(), anchor)),
            ],
        ),
        dijkstra::Certificate::UnRegDRepCert(c, coin) => tagged(
            "unreg_drep",
            vec![("cred", credential(c)), ("refund", leaf(coin))],
        ),
        dijkstra::Certificate::UpdateDRepCert(c, a) => tagged(
            "update_drep",
            vec![
                ("cred", credential(c)),
                ("anchor", optional(a.as_ref(), anchor)),
            ],
        ),
    }
}

fn delegation(
    c: &StakeCredential,
    pool: Option<&dijkstra::PoolKeyhash>,
    to: Option<&dijkstra::DRep>,
    deposit: Option<&dijkstra::Coin>,
) -> Value {
    let mut fields = vec![
        ("cred", credential(c)),
        ("pool", optional(pool, leaf)),
        ("drep", optional(to, drep)),
    ];
    match deposit {
        Some(coin) => {
            fields.push(("deposit", leaf(coin)));
            tagged("reg_deleg", fields)
        }
        None => tagged("deleg", fields),
    }
}

fn data_int(x: impl ToString) -> Value {
    tagged("int", vec![("v", int(x))])
}

fn data_list(items: impl IntoIterator<Item = Value>) -> Value {
    tagged(
        "list",
        vec![("items", Value::Array(items.into_iter().collect()))],
    )
}

fn data_ratio(x: &RationalNumber) -> Value {
    let g = greatest_common_divisor(x.numerator.into(), x.denominator.into()).max(1) as u64;
    data_list([data_int(x.numerator / g), data_int(x.denominator / g)])
}

fn data_nullable<T: Clone>(x: &Nullable<T>, f: impl FnOnce(&T) -> Value) -> Value {
    let (ix, fields) = match x {
        Nullable::Some(v) => ("0", vec![f(v)]),
        Nullable::Null | Nullable::Undefined => ("1", vec![]),
    };
    tagged(
        "constr",
        vec![("ix", json!(ix)), ("fields", Value::Array(fields))],
    )
}

fn parameter_update(u: &dijkstra::ProtocolParamUpdate) -> Value {
    let dijkstra::ProtocolParamUpdate {
        minfee_a,
        minfee_b,
        max_block_body_size,
        max_transaction_size,
        max_block_header_size,
        key_deposit,
        pool_deposit,
        maximum_epoch,
        desired_number_of_stake_pools,
        pool_pledge_influence,
        expansion_rate,
        treasury_growth_rate,
        min_pool_cost,
        ada_per_utxo_byte,
        cost_models_for_script_languages,
        execution_costs,
        max_tx_ex_units,
        max_block_ex_units,
        max_value_size,
        collateral_percentage,
        max_collateral_inputs,
        pool_voting_thresholds,
        drep_voting_thresholds,
        min_committee_size,
        committee_term_limit,
        governance_action_validity_period,
        governance_action_deposit,
        drep_deposit,
        drep_inactivity_period,
        minfee_refscript_cost_per_byte,
        max_ref_script_size_per_block,
        max_ref_script_size_per_tx,
        ref_script_cost_stride,
        ref_script_cost_multiplier,
        max_pledge_leverage,
        min_pool_margin,
        leios_announcement_period_length,
        leios_vote_period_length,
        leios_diffusion_period_length,
        leios_committee_size,
        leios_quorum_stake_threshold,
        max_endorser_block_references_size,
        max_endorser_block_txs_size,
        max_endorser_block_execution_units,
        max_ref_script_size_per_endorser_block,
        peras_min_candidate_block_age,
        peras_healing_factor,
        peras_cert_boost,
        peras_target_committee_size,
        peras_bootstrap_round,
        peras_quorum_threshold_safety_margin,
        ref_inputs_cost_per_multi_asset_byte,
        ref_inputs_cost_per_datum_byte,
    } = u;
    let mut fields: Vec<(&str, Value)> = Vec::new();
    let ints: [(&str, Option<u64>); 35] = [
        ("txFeePerByte", *minfee_a),
        ("txFeeFixed", *minfee_b),
        ("maxBlockBodySize", max_block_body_size.map(u64::from)),
        ("maxTxSize", max_transaction_size.map(u64::from)),
        ("maxBlockHeaderSize", max_block_header_size.map(u64::from)),
        ("stakeAddressDeposit", *key_deposit),
        ("stakePoolDeposit", *pool_deposit),
        ("poolRetireMaxEpoch", maximum_epoch.map(u64::from)),
        (
            "stakePoolTargetNum",
            desired_number_of_stake_pools.map(u64::from),
        ),
        ("minPoolCost", *min_pool_cost),
        ("utxoCostPerByte", *ada_per_utxo_byte),
        ("maxValueSize", max_value_size.map(u64::from)),
        ("collateralPercentage", collateral_percentage.map(u64::from)),
        ("maxCollateralInputs", max_collateral_inputs.map(u64::from)),
        ("committeeMinSize", min_committee_size.map(u64::from)),
        (
            "committeeMaxTermLength",
            committee_term_limit.map(u64::from),
        ),
        (
            "govActionLifetime",
            governance_action_validity_period.map(u64::from),
        ),
        ("govActionDeposit", *governance_action_deposit),
        ("dRepDeposit", *drep_deposit),
        ("dRepActivity", drep_inactivity_period.map(u64::from)),
        (
            "maxRefScriptSizePerBlock",
            max_ref_script_size_per_block.map(u64::from),
        ),
        (
            "maxRefScriptSizePerTx",
            max_ref_script_size_per_tx.map(u64::from),
        ),
        (
            "refScriptCostStride",
            ref_script_cost_stride.map(|x| u64::from(x.get())),
        ),
        (
            "leiosAnnouncementPeriodLength",
            leios_announcement_period_length.map(u64::from),
        ),
        (
            "leiosVotePeriodLength",
            leios_vote_period_length.map(u64::from),
        ),
        (
            "leiosDiffusionPeriodLength",
            leios_diffusion_period_length.map(u64::from),
        ),
        ("leiosCommitteeSize", leios_committee_size.map(u64::from)),
        (
            "maxEndorserBlockReferencesSize",
            max_endorser_block_references_size.map(u64::from),
        ),
        (
            "maxEndorserBlockTxsSize",
            max_endorser_block_txs_size.map(u64::from),
        ),
        (
            "maxRefScriptSizePerEndorserBlock",
            max_ref_script_size_per_endorser_block.map(u64::from),
        ),
        (
            "perasMinCandidateBlockAge",
            peras_min_candidate_block_age.map(u64::from),
        ),
        ("perasCertBoost", peras_cert_boost.map(u64::from)),
        (
            "perasTargetCommitteeSize",
            peras_target_committee_size.map(u64::from),
        ),
        (
            "refInputsCostPerMultiAssetByte",
            *ref_inputs_cost_per_multi_asset_byte,
        ),
        ("refInputsCostPerDatumByte", *ref_inputs_cost_per_datum_byte),
    ];
    for (name, value) in ints {
        if let Some(value) = value {
            fields.push((name, data_int(value)));
        }
    }
    let ratios: [(&str, Option<&RationalNumber>); 9] = [
        ("poolPledgeInfluence", pool_pledge_influence.as_deref()),
        ("monetaryExpansion", expansion_rate.as_deref()),
        ("treasuryCut", treasury_growth_rate.as_deref()),
        (
            "minFeeRefScriptCostPerByte",
            minfee_refscript_cost_per_byte.as_deref(),
        ),
        (
            "refScriptCostMultiplier",
            ref_script_cost_multiplier.as_deref(),
        ),
        ("minPoolMargin", min_pool_margin.as_deref()),
        (
            "leiosQuorumStakeThreshold",
            leios_quorum_stake_threshold.as_deref(),
        ),
        ("perasHealingFactor", peras_healing_factor.as_deref()),
        (
            "perasQuorumThresholdSafetyMargin",
            peras_quorum_threshold_safety_margin.as_deref(),
        ),
    ];
    for (name, value) in ratios {
        if let Some(value) = value {
            fields.push((name, data_ratio(value)));
        }
    }
    let units = [
        ("maxTxExecutionUnits", max_tx_ex_units),
        ("maxBlockExecutionUnits", max_block_ex_units),
        (
            "maxEndorserBlockExecutionUnits",
            max_endorser_block_execution_units,
        ),
    ];
    for (name, value) in units {
        if let Some(x) = value {
            fields.push((name, data_list([data_int(x.mem), data_int(x.steps)])));
        }
    }
    if let Some(models) = cost_models_for_script_languages {
        let named = [
            (0, &models.plutus_v1),
            (1, &models.plutus_v2),
            (2, &models.plutus_v3),
            (3, &models.plutus_v4),
        ];
        let entries = named
            .into_iter()
            .filter_map(|(language, model)| Some((language, model.as_ref()?)))
            .chain(models.unknown.iter().map(|(l, m)| (*l, m)))
            .map(|(language, model)| {
                json!([data_int(language), data_list(model.iter().map(data_int))])
            });
        fields.push((
            "costModels",
            tagged("map", vec![("entries", Value::Array(entries.collect()))]),
        ));
    }
    if let Some(prices) = execution_costs {
        fields.push((
            "executionUnitPrices",
            data_list([
                data_ratio(&prices.mem_price),
                data_ratio(&prices.step_price),
            ]),
        ));
    }
    if let Some(t) = pool_voting_thresholds {
        let all = [
            &t.motion_no_confidence,
            &t.committee_normal,
            &t.committee_no_confidence,
            &t.hard_fork_initiation,
            &t.security_voting_threshold,
        ];
        fields.push((
            "poolVotingThresholds",
            data_list(all.into_iter().map(|x| data_ratio(x))),
        ));
    }
    if let Some(t) = drep_voting_thresholds {
        let all = [
            &t.motion_no_confidence,
            &t.committee_normal,
            &t.committee_no_confidence,
            &t.update_constitution,
            &t.hard_fork_initiation,
            &t.pp_network_group,
            &t.pp_economic_group,
            &t.pp_technical_group,
            &t.pp_governance_group,
            &t.treasury_withdrawal,
        ];
        fields.push((
            "dRepVotingThresholds",
            data_list(all.into_iter().map(|x| data_ratio(x))),
        ));
    }
    if let Some(x) = max_pledge_leverage {
        fields.push(("maxPledgeLeverage", data_nullable(x, |r| data_ratio(r))));
    }
    if let Some(x) = peras_bootstrap_round {
        fields.push(("perasBootstrapRound", data_nullable(x, |r| data_int(r))));
    }
    object(fields)
}

fn action(x: &dijkstra::GovAction) -> Value {
    match x {
        dijkstra::GovAction::ParameterChange(prev, update, policy) => tagged(
            "parameter_change",
            vec![
                ("prev", previous(prev.as_ref())),
                ("update", parameter_update(update)),
                ("policy", optional(policy.as_ref(), leaf)),
            ],
        ),
        dijkstra::GovAction::HardForkInitiation(prev, version) => tagged(
            "hard_fork",
            vec![
                ("prev", previous(prev.as_ref())),
                ("major", leaf(&version.0)),
                ("minor", int(version.1)),
            ],
        ),
        dijkstra::GovAction::TreasuryWithdrawals(ws, policy) => tagged(
            "treasury_withdrawals",
            vec![
                ("withdrawals", leaf_map(Some(ws.iter()))),
                ("policy", optional(policy.as_ref(), leaf)),
            ],
        ),
        dijkstra::GovAction::NoConfidence(prev) => {
            tagged("no_confidence", vec![("prev", previous(prev.as_ref()))])
        }
        dijkstra::GovAction::UpdateCommittee(prev, remove, add, threshold) => tagged(
            "update_committee",
            vec![
                ("prev", previous(prev.as_ref())),
                ("remove", keyed(remove.iter(), credential)),
                ("add", keyed_map(add.iter(), credential, leaf)),
                ("threshold", ratio(threshold)),
            ],
        ),
        dijkstra::GovAction::NewConstitution(prev, constitution) => tagged(
            "new_constitution",
            vec![
                ("prev", previous(prev.as_ref())),
                ("anchor", anchor(&constitution.anchor)),
                (
                    "policy",
                    optional(constitution.guardrail_script.as_ref(), leaf),
                ),
            ],
        ),
        dijkstra::GovAction::Information => tagged("info", vec![]),
    }
}

fn proposal(x: &dijkstra::ProposalProcedure) -> Value {
    object(vec![
        ("deposit", leaf(&x.deposit)),
        ("account", leaf(&x.reward_account)),
        ("action", action(&x.gov_action)),
        ("anchor", anchor(&x.anchor)),
    ])
}

fn voter(x: &dijkstra::Voter) -> Value {
    let (tag, c) = match x {
        dijkstra::Voter::ConstitutionalCommitteeKey(h) => {
            ("committee", StakeCredential::AddrKeyhash(*h))
        }
        dijkstra::Voter::ConstitutionalCommitteeScript(h) => {
            ("committee", StakeCredential::ScriptHash(*h))
        }
        dijkstra::Voter::DRepKey(h) => ("drep", StakeCredential::AddrKeyhash(*h)),
        dijkstra::Voter::DRepScript(h) => ("drep", StakeCredential::ScriptHash(*h)),
        dijkstra::Voter::StakePoolKey(h) => return tagged("pool", vec![("hash", leaf(h))]),
    };
    tagged(tag, vec![("cred", credential(&c))])
}

fn vote(x: &dijkstra::VotingProcedure) -> Value {
    let v = match x.vote {
        dijkstra::Vote::No => "no",
        dijkstra::Vote::Yes => "yes",
        dijkstra::Vote::Abstain => "abstain",
    };
    object(vec![
        ("vote", json!(v)),
        ("anchor", optional(x.anchor.as_ref(), anchor)),
    ])
}

fn votes(x: Option<&dijkstra::VotingProcedures>) -> Value {
    match x {
        None => map([]),
        Some(m) => keyed_map(m.iter(), voter, |vs| keyed_map(vs.iter(), action_id, vote)),
    }
}

fn guards(x: Option<&dijkstra::Guards>) -> Value {
    match x {
        None => oset([]),
        Some(dijkstra::Guards::AddrKeyhashes(hs)) => oset(
            hs.iter()
                .map(|h| credential(&StakeCredential::AddrKeyhash(*h))),
        ),
        Some(dijkstra::Guards::Credentials(cs)) => oset(cs.iter().map(credential)),
    }
}

fn top_level_guards(x: Option<&dijkstra::RequiredTopLevelGuards>) -> Value {
    match x {
        None => map([]),
        Some(m) => keyed_map(m.iter(), credential, |v| nullable(v, data)),
    }
}

fn interval(x: &dijkstra::AccountBalanceInterval) -> Value {
    use dijkstra::AccountBalanceInterval as I;
    match x {
        I::LowerBound(l) => tagged("lower", vec![("lower", leaf(l))]),
        I::UpperBound(u) => tagged("upper", vec![("upper", leaf(u))]),
        I::Bounded(l, u) => tagged("both", vec![("lower", leaf(l)), ("upper", leaf(u))]),
        I::Exact(c) => tagged("exact", vec![("coin", leaf(c))]),
    }
}

fn intervals(x: Option<&dijkstra::AccountBalanceIntervals>) -> Value {
    map(x
        .into_iter()
        .flatten()
        .map(|(account, i)| (leaf(account), interval(i))))
}

fn donation(x: Option<&dijkstra::PositiveCoin>) -> Value {
    leaf(&x.map(|coin| u64::from(**coin)).unwrap_or(0))
}

fn shared<'a>(
    inputs: &[dijkstra::TransactionInput],
    reference_inputs: Option<&dijkstra::NonEmptySet<dijkstra::TransactionInput>>,
    outputs: &[dijkstra::TransactionOutput<'a>],
    certs: Option<&dijkstra::NonEmptySet<dijkstra::Certificate>>,
    withdrawals: Option<&dijkstra::Withdrawals>,
    ttl: Option<u64>,
    start: Option<u64>,
) -> Vec<(&'static str, Value)> {
    vec![
        ("inputs", input_set(inputs.iter())),
        (
            "reference_inputs",
            input_set(reference_inputs.into_iter().flat_map(|x| x.iter())),
        ),
        (
            "outputs",
            Value::Array(outputs.iter().map(output).collect()),
        ),
        (
            "certs",
            oset(certs.map(|x| &x[..]).unwrap_or(&[]).iter().map(certificate)),
        ),
        ("withdrawals", leaf_map(withdrawals.map(|w| w.iter()))),
        ("ttl", optional(ttl.as_ref(), leaf)),
        ("start", optional(start.as_ref(), leaf)),
    ]
}

fn proposals(x: Option<&dijkstra::NonEmptySet<dijkstra::ProposalProcedure>>) -> Value {
    oset(x.map(|x| &x[..]).unwrap_or(&[]).iter().map(proposal))
}

fn mint(x: Option<&dijkstra::Mint>) -> Value {
    x.map(assets).unwrap_or_else(|| map([]))
}

fn body(b: &dijkstra::TransactionBody) -> Value {
    let mut f = shared(
        &b.inputs,
        b.reference_inputs.as_ref(),
        &b.outputs,
        b.certificates.as_ref(),
        b.withdrawals.as_ref(),
        b.ttl,
        b.validity_interval_start,
    );
    let subs = b.sub_transactions.as_ref().map(|x| &x[..]).unwrap_or(&[]);
    f.extend(vec![
        ("fee", leaf(&b.fee)),
        (
            "collateral",
            input_set(b.collateral.iter().flat_map(|x| x.iter())),
        ),
        (
            "collateral_return",
            optional(b.collateral_return.as_ref(), output),
        ),
        (
            "total_collateral",
            optional(b.total_collateral.as_ref(), leaf),
        ),
        ("guards", guards(b.guards.as_ref())),
        ("mint", mint(b.mint.as_ref())),
        (
            "script_data_hash",
            optional(b.script_data_hash.as_ref(), leaf),
        ),
        ("aux_hash", optional(b.auxiliary_data_hash.as_ref(), leaf)),
        ("network", optional(b.network_id.as_ref(), leaf)),
        ("votes", votes(b.voting_procedures.as_ref())),
        ("proposals", proposals(b.proposal_procedures.as_ref())),
        ("treasury", optional(b.treasury_value.as_ref(), leaf)),
        ("donation", donation(b.donation.as_ref())),
        (
            "sub_txs",
            omap(subs.iter().map(|s| {
                (
                    leaf(&Hasher::<256>::hash(s.sub_transaction_body.raw_cbor())),
                    sub_transaction(s),
                )
            })),
        ),
        (
            "top_guards",
            top_level_guards(b.required_top_level_guards.as_ref()),
        ),
        (
            "deposits",
            leaf_map(b.direct_deposits.as_ref().map(|x| x.iter())),
        ),
        (
            "balance_intervals",
            intervals(b.account_balance_intervals.as_ref()),
        ),
        (
            "starting_balance_intervals",
            intervals(b.starting_account_balance_intervals.as_ref()),
        ),
    ]);
    object(f)
}

fn sub_transaction_body(b: &dijkstra::SubTransactionBody) -> Value {
    let mut f = shared(
        &b.inputs,
        b.reference_inputs.as_ref(),
        &b.outputs,
        b.certificates.as_ref(),
        b.withdrawals.as_ref(),
        b.ttl,
        b.validity_interval_start,
    );
    f.extend(vec![
        ("guards", guards(b.guards.as_ref())),
        ("mint", mint(b.mint.as_ref())),
        (
            "script_data_hash",
            optional(b.script_data_hash.as_ref(), leaf),
        ),
        ("aux_hash", optional(b.auxiliary_data_hash.as_ref(), leaf)),
        ("network", optional(b.network_id.as_ref(), leaf)),
        ("votes", votes(b.voting_procedures.as_ref())),
        ("proposals", proposals(b.proposal_procedures.as_ref())),
        ("treasury", optional(b.treasury_value.as_ref(), leaf)),
        ("donation", donation(b.donation.as_ref())),
        (
            "top_guards",
            top_level_guards(b.required_top_level_guards.as_ref()),
        ),
        (
            "deposits",
            leaf_map(b.direct_deposits.as_ref().map(|x| x.iter())),
        ),
        (
            "balance_intervals",
            intervals(b.account_balance_intervals.as_ref()),
        ),
    ]);
    object(f)
}

fn witness_set(w: &dijkstra::WitnessSet) -> Value {
    let mut scripts = Vec::new();
    for s in w.native_script.as_ref().map(|x| &x[..]).unwrap_or(&[]) {
        scripts.push((
            leaf(&Hasher::<224>::hash_tagged(s.raw_cbor(), 0)),
            native_script(s),
        ));
    }
    macro_rules! push_plutus {
        ($field:ident) => {
            for s in w.$field.as_ref().map(|x| &x[..]).unwrap_or(&[]) {
                scripts.push((plutus_hash(s), plutus(s)));
            }
        };
    }
    push_plutus!(plutus_v1_script);
    push_plutus!(plutus_v2_script);
    push_plutus!(plutus_v3_script);
    push_plutus!(plutus_v4_script);
    let datums: &[KeepRaw<PlutusData>] = w.plutus_data.as_ref().map(|x| &x[..]).unwrap_or(&[]);
    let redeemers = match &w.redeemer {
        None => map([]),
        Some(r) => keyed_map(r.0.iter(), redeemer_key, |v| {
            object(vec![
                ("data", data(&v.data)),
                (
                    "units",
                    object(vec![
                        ("mem", int(v.ex_units.mem)),
                        ("steps", int(v.ex_units.steps)),
                    ]),
                ),
            ])
        }),
    };
    let vkeys = keyed(w.vkeywitness.iter().flat_map(|x| x.iter()), |x| {
        object(vec![("vkey", leaf(&x.vkey)), ("sig", leaf(&x.signature))])
    });
    let boots = keyed(w.bootstrap_witness.iter().flat_map(|x| x.iter()), |x| {
        object(vec![
            ("key", leaf(&x.public_key)),
            ("sig", leaf(&x.signature)),
            ("chain_code", leaf(&x.chain_code)),
            ("attributes", leaf(&x.attributes)),
        ])
    });
    object(vec![
        ("vkeys", vkeys),
        ("boots", boots),
        ("scripts", map(scripts)),
        (
            "datums",
            map(datums
                .iter()
                .map(|x| (leaf(&Hasher::<256>::hash(x.raw_cbor())), data(x)))),
        ),
        ("redeemers", redeemers),
    ])
}

fn redeemer_key(x: &dijkstra::RedeemersKey) -> Value {
    let tag = match x.tag {
        dijkstra::RedeemerTag::Spend => "spend",
        dijkstra::RedeemerTag::Mint => "mint",
        dijkstra::RedeemerTag::Cert => "cert",
        dijkstra::RedeemerTag::Reward => "reward",
        dijkstra::RedeemerTag::Vote => "vote",
        dijkstra::RedeemerTag::Propose => "propose",
        dijkstra::RedeemerTag::Guarding => "guard",
    };
    object(vec![("tag", json!(tag)), ("index", int(x.index))])
}

fn metadatum(x: &Metadatum) -> Value {
    match x {
        Metadatum::Array(xs) => tagged(
            "list",
            vec![("items", Value::Array(xs.iter().map(metadatum).collect()))],
        ),
        Metadatum::Map(kvs) => tagged(
            "map",
            vec![(
                "entries",
                Value::Array(
                    kvs.iter()
                        .map(|(k, v)| json!([metadatum(k), metadatum(v)]))
                        .collect(),
                ),
            )],
        ),
        other => encoded(other),
    }
}

fn metadata(m: Option<&dijkstra::Metadata>) -> Value {
    map(m
        .into_iter()
        .flatten()
        .map(|(k, v)| (leaf(k), metadatum(v))))
}

trait AsNative {
    fn native(&self) -> &dijkstra::NativeScript;
}

impl AsNative for dijkstra::NativeScript {
    fn native(&self) -> &dijkstra::NativeScript {
        self
    }
}

impl AsNative for KeepRaw<'_, dijkstra::NativeScript> {
    fn native(&self) -> &dijkstra::NativeScript {
        self
    }
}

fn natives<T: AsNative>(xs: Option<&Vec<T>>) -> Value {
    Value::Array(
        xs.into_iter()
            .flatten()
            .map(|x| native(x.native()))
            .collect(),
    )
}

fn auxiliary(a: &dijkstra::AuxiliaryData) -> Value {
    let (md, ns, ps) = match a {
        dijkstra::AuxiliaryData::Shelley(md) => (
            metadata(Some(md)),
            natives::<dijkstra::NativeScript>(None),
            map([]),
        ),
        dijkstra::AuxiliaryData::ShelleyMa(x) => (
            metadata(Some(&x.transaction_metadata)),
            natives(x.auxiliary_scripts.as_ref()),
            map([]),
        ),
        dijkstra::AuxiliaryData::PostAlonzo(x) => {
            fn language<const V: usize>(
                xs: Option<&Vec<dijkstra::PlutusScript<V>>>,
            ) -> Option<(Value, Value)> {
                xs.filter(|xs| !xs.is_empty()).map(|xs| {
                    (
                        json!(format!("plutus_v{V}")),
                        Value::Array(
                            xs.iter()
                                .map(|s| json!(hex::encode(s.0.as_slice())))
                                .collect(),
                        ),
                    )
                })
            }
            let ps = [
                language(x.plutus_v1_scripts.as_ref()),
                language(x.plutus_v2_scripts.as_ref()),
                language(x.plutus_v3_scripts.as_ref()),
                language(x.plutus_v4_scripts.as_ref()),
            ];
            (
                metadata(x.metadata.as_ref()),
                natives(x.native_scripts.as_ref()),
                map(ps.into_iter().flatten()),
            )
        }
    };
    object(vec![("metadata", md), ("native", ns), ("plutus", ps)])
}

fn sub_transaction(s: &dijkstra::SubTransaction) -> Value {
    object(vec![
        ("body", sub_transaction_body(&s.sub_transaction_body)),
        ("wits", witness_set(&s.transaction_witness_set)),
        ("aux", nullable(&s.auxiliary_data, |a| auxiliary(a))),
    ])
}

fn transaction(
    b: &KeepRaw<dijkstra::TransactionBody>,
    w: &dijkstra::WitnessSet,
    valid: bool,
    a: &Nullable<KeepRaw<dijkstra::AuxiliaryData>>,
) -> Value {
    object(vec![
        ("id", leaf(&Hasher::<256>::hash(b.raw_cbor()))),
        ("body", body(b)),
        ("wits", witness_set(w)),
        ("valid", json!(valid)),
        ("aux", nullable(a, |a| auxiliary(a))),
    ])
}

fn vrf(x: &VrfCert) -> [(&'static str, Value); 2] {
    let VrfCert(output, proof) = x;
    [("vrf_output", leaf(output)), ("vrf_proof", leaf(proof))]
}

fn leader_value(x: &dijkstra::HeaderBody) -> Value {
    encoded(&BigInt::BigUInt(x.leader_vrf_output().into()))
}

fn nonce_value(x: &dijkstra::HeaderBody) -> Value {
    encoded(&Nonce {
        variant: NonceVariant::Nonce,
        hash: Some(Hasher::<256>::hash(&x.nonce_vrf_output())),
    })
}

fn operational_certificate(x: &dijkstra::OperationalCert) -> [(&'static str, Value); 4] {
    let dijkstra::OperationalCert {
        operational_cert_hot_vkey,
        operational_cert_sequence_number,
        operational_cert_kes_period,
        operational_cert_sigma,
    } = x;
    [
        ("ocert_hot_vk", leaf(operational_cert_hot_vkey)),
        ("ocert_n", leaf(operational_cert_sequence_number)),
        ("ocert_kes_period", leaf(operational_cert_kes_period)),
        ("ocert_sigma", leaf(operational_cert_sigma)),
    ]
}

fn header_body(x: &dijkstra::HeaderBody) -> Vec<(&'static str, Value)> {
    let values = [
        ("leader_value", leader_value(x)),
        ("nonce_value", nonce_value(x)),
    ];
    let dijkstra::HeaderBody {
        block_number,
        slot,
        prev_hash,
        issuer_vkey,
        vrf_vkey,
        vrf_result,
        block_body_size,
        block_body_hash,
        operational_cert,
        header_version_info,
        block_body_contains_leios_cert,
        eb_references_announcement,
    } = x;
    [
        ("block_no", leaf(block_number)),
        ("slot", leaf(slot)),
        ("prev", leaf(prev_hash)),
        ("issuer_vk", leaf(issuer_vkey)),
        ("vrf_vk", leaf(vrf_vkey)),
    ]
    .into_iter()
    .chain(vrf(vrf_result))
    .chain([
        ("body_size", leaf(block_body_size)),
        ("body_hash", leaf(block_body_hash)),
    ])
    .chain(operational_certificate(operational_cert))
    .chain([
        (
            "version",
            object(vec![
                (
                    "major",
                    int(header_version_info.highest_supported_major_version),
                ),
                ("tag", int(header_version_info.self_reported_software_tag)),
            ]),
        ),
        ("leios_cert", json!(block_body_contains_leios_cert)),
        (
            "eb",
            nullable(eb_references_announcement, |a| {
                object(vec![("hash", leaf(&a.eb_hash)), ("size", int(a.eb_size))])
            }),
        ),
    ])
    .chain(values)
    .collect()
}

fn header(x: &KeepRaw<dijkstra::Header>) -> Value {
    let dijkstra::Header {
        header_body: body,
        body_signature,
    } = &**x;
    let mut fields = header_body(body);
    fields.push(("sig", leaf(body_signature)));
    object(fields)
}

fn block(b: &dijkstra::Block) -> Value {
    let header = header(&b.header);
    let txs = b
        .block_body
        .transactions
        .iter()
        .map(|t| {
            transaction(
                &t.transaction_body,
                &t.transaction_witness_set,
                t.success,
                &t.auxiliary_data,
            )
        })
        .collect();
    object(vec![
        ("header", header),
        ("txs", Value::Array(txs)),
        (
            "leios_cert",
            nullable(&b.block_body.leios_certificate, |c| {
                object(vec![
                    ("signers", leaf(&c.signers)),
                    ("signature", leaf(&c.signature)),
                ])
            }),
        ),
        (
            "peras_cert",
            nullable(&b.block_body.peras_certificate, leaf),
        ),
    ])
}

type Reading = Result<(Value, Vec<u8>, usize), String>;

fn item<'b, T: minicbor::Decode<'b, ()>>(bytes: &'b [u8]) -> Result<(T, usize), String> {
    let mut decoder = minicbor::Decoder::new(bytes);
    let value = decoder.decode().map_err(|e| e.to_string())?;
    Ok((value, bytes.len() - decoder.position()))
}

fn read_transaction(bytes: &[u8]) -> Reading {
    let (t, leftover): (dijkstra::BlockTransaction, _) = item(bytes)?;
    let dump = transaction(
        &t.transaction_body,
        &t.transaction_witness_set,
        t.success,
        &t.auxiliary_data,
    );
    Ok((dump, encode(&t), leftover))
}

fn read_body(bytes: &[u8]) -> Reading {
    let (b, leftover): (dijkstra::TransactionBody, _) = item(bytes)?;
    let mut dump = body(&b);
    dump["id"] = leaf(&Hasher::<256>::hash(&bytes[..bytes.len() - leftover]));
    Ok((dump, encode(&b), leftover))
}

fn read_witness_set(bytes: &[u8]) -> Reading {
    let (w, leftover): (dijkstra::WitnessSet, _) = item(bytes)?;
    Ok((witness_set(&w), encode(&w), leftover))
}

fn read_parameter_update(bytes: &[u8]) -> Reading {
    let (u, leftover): (dijkstra::ProtocolParamUpdate, _) = item(bytes)?;
    Ok((parameter_update(&u), encode(&u), leftover))
}

fn read_block(bytes: &[u8]) -> Reading {
    let (b, leftover): (dijkstra::Block, _) = item(bytes)?;
    Ok((block(&b), encode(&b), leftover))
}

fn read_header(bytes: &[u8]) -> Reading {
    let (h, leftover): (KeepRaw<dijkstra::Header>, _) = item(bytes)?;
    Ok((header(&h), encode(&*h), leftover))
}

fn read_header_body(bytes: &[u8]) -> Reading {
    let (b, leftover): (dijkstra::HeaderBody, _) = item(bytes)?;
    Ok((object(header_body(&b)), encode(&b), leftover))
}

fn read_endorser_block(bytes: &[u8]) -> Reading {
    let (e, leftover): (dijkstra::EndorserBlock, _) = item(bytes)?;
    let dump = omap(e.iter().map(|(h, n)| (leaf(h), leaf(n))));
    Ok((dump, encode(&e), leftover))
}

fn reader(kind: &str) -> fn(&[u8]) -> Reading {
    match kind {
        "tx" => read_transaction,
        "body" => read_body,
        "wits" => read_witness_set,
        "ppu" => read_parameter_update,
        "block" => read_block,
        "header" => read_header,
        "header_body" => read_header_body,
        "eb" => read_endorser_block,
        k => panic!("the records declare class {k}, which this layer has no reader for"),
    }
}

#[derive(Debug, PartialEq)]
enum Reencoding {
    Same,
    Refused(String),
    Differs(String),
}

#[derive(Debug, PartialEq)]
struct Decoded {
    value: Normal,
    duplicates: Vec<String>,
    reencoding: Reencoding,
    leftover: usize,
}

impl Decoded {
    fn of_ledger(dump: &Value) -> Decoded {
        Decoded {
            value: normal(dump, "", &mut Vec::new()),
            duplicates: Vec::new(),
            reencoding: Reencoding::Same,
            leftover: 0,
        }
    }
}

fn decode(kind: &str, bytes: &[u8]) -> Result<Decoded, String> {
    let read = reader(kind);
    let (dump, again, leftover) = read(bytes)?;
    let mut duplicates = Vec::new();
    let value = normal(&masked(kind, &dump), "", &mut duplicates);
    let reread = (again != bytes[..bytes.len() - leftover]).then(|| read(&again));
    let reencoding = match reread {
        None => Reencoding::Same,
        Some(Err(e)) => Reencoding::Refused(e),
        Some(Ok((dump, _, _))) => {
            let back = normal(&dump, "", &mut Vec::new());
            let mut diff = Diff::default();
            compare(
                Some(&without_ids(&value)),
                Some(&without_ids(&back)),
                "",
                &mut diff,
            );
            match diff.differ.first() {
                None => Reencoding::Same,
                Some((_, path, detail)) => Reencoding::Differs(format!("{path}: {detail}")),
            }
        }
    };
    Ok(Decoded {
        value,
        duplicates,
        reencoding,
        leftover,
    })
}

#[derive(Debug, PartialEq)]
enum Base {
    Reads,
    Refuses(String),
    Unrecorded,
}

#[derive(Debug, PartialEq)]
struct Refusal {
    error: String,
    base: Base,
}

struct Encoded {
    kind: String,
    bytes: Vec<u8>,
    base: Option<Vec<u8>>,
}

fn reading(input: &Encoded) -> Result<Decoded, Refusal> {
    let error = match decode(&input.kind, &input.bytes) {
        Ok(decoded) => return Ok(decoded),
        Err(error) => error,
    };
    let base = match &input.base {
        None => Base::Unrecorded,
        Some(bytes) => match catch(AssertUnwindSafe(|| reader(&input.kind)(bytes))) {
            Ok(Ok(_)) => Base::Reads,
            Ok(Err(e)) | Err(e) => Base::Refuses(e),
        },
    };
    Err(Refusal { error, base })
}

fn same_reason(_: &str, refusal: &Refusal) -> bool {
    refusal.base == Base::Reads
}

fn value_kind(row: &Row) -> String {
    let key = Key {
        class: row.class.clone(),
        axis: WholeInput,
    };
    key.value_kind().to_owned()
}

fn allowance(
    row: &Row,
    answer: &Answer<Decoded, Refusal>,
    rows: &[RowDifference],
    list: &[(&str, Allowance<Decoded, Refusal>)],
    unchecked: Option<Allowed>,
) -> Option<Allowed> {
    let variant = row.variant.as_deref().unwrap_or("");
    if let Some(entry) = rows
        .iter()
        .find(|e| e.class == row.class && e.variant == variant)
    {
        let shown = match (entry.shown, &row.reference, answer) {
            (Shown::Refusal(error), _, Answer::Refuses(refusal)) => refusal.error == error,
            (Shown::Value(path), Reference::Accepts(accepted), Answer::Accepts(read)) => {
                let ledger = Decoded::of_ledger(&masked(&value_kind(row), &accepted.dump));
                first_difference(&ledger.value, &read.value).is_some_and(|(_, at, _)| at == path)
            }
            _ => false,
        };
        return shown.then_some(entry.allowed);
    }
    list.iter()
        .find(|(class, a)| *class == row.class && (a.shown)(answer))
        .map(|(_, a)| a.allowed)
        .or(unchecked)
}

struct Decoding;

impl ComparedLayer for Decoding {
    const LAYER: Layer = Layer::Decode;
    const TIME_LIMIT: Duration = Duration::from_secs(60);
    type Input = Encoded;
    type Axis = WholeInput;
    type Value = Decoded;
    type Refusal = Refusal;

    fn input(&self, row: &Row) -> Encoded {
        Encoded {
            kind: value_kind(row),
            bytes: row.input.clone(),
            base: row.base.clone(),
        }
    }

    fn reference(&self, row: &Row) -> Expected<WholeInput, Decoded> {
        let reference = match &row.reference {
            Reference::Accepts(accepted) => Reference::Accepts(Decoded::of_ledger(&masked(
                &value_kind(row),
                &accepted.dump,
            ))),
            Reference::Refuses(reason) => Reference::Refuses(reason.clone()),
        };
        Expected::one(WholeInput, reference)
    }

    fn run(&self, input: &Encoded) -> Vec<(WholeInput, Result<Decoded, Refusal>)> {
        vec![(WholeInput, reading(input))]
    }

    fn same_reason(&self, reason: &str, refusal: &Refusal) -> bool {
        same_reason(reason, refusal)
    }

    fn allowance(
        &self,
        row: &Row,
        _key: &Key<WholeInput>,
        answer: &Answer<Decoded, Refusal>,
    ) -> Option<Allowed> {
        allowance(
            row,
            answer,
            differences::ROWS,
            differences::LIST,
            differences::UNCHECKED,
        )
    }

    fn detail(
        &self,
        row: &Row,
        reference: &Reference<Decoded>,
        answer: &Answer<Decoded, Refusal>,
    ) -> String {
        difference(row, reference, answer)
    }
}

fn stale_rows(rows: &[RowDifference], judgements: &[Judgement<'_, WholeInput>]) -> Vec<String> {
    rows.iter()
        .filter(|e| {
            !judgements.iter().any(|j| {
                j.row.class == e.class
                    && j.row.variant.as_deref() == Some(e.variant)
                    && j.outcome == Outcome::Allowed(e.allowed)
            })
        })
        .map(|e| {
            format!(
                "{} {} no longer differs as {:?}, so it leaves ROWS: {}",
                e.class, e.variant, e.shown, e.allowed
            )
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Normal {
    Null,
    Undefined,
    Bool(bool),
    Str(String),
    Int(String),
    Ratio(i128, i128),
    Bytes(Vec<u8>),
    Text(String),
    Float(Vec<u8>),
    Simple(u8),
    Tag(u64, Box<Normal>),
    List(Vec<Normal>),
    Map(BTreeMap<Normal, Normal>),
    Set(BTreeSet<Normal>),
    OSet(Vec<Normal>),
    OMap(Vec<(Normal, Normal)>),
    Record(BTreeMap<String, Normal>),
    Unreadable(String),
}

struct Cbor<'a> {
    b: &'a [u8],
    p: usize,
}

impl Cbor<'_> {
    fn byte(&mut self) -> Result<u8, String> {
        let x = *self.b.get(self.p).ok_or("end of input")?;
        self.p += 1;
        Ok(x)
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.p.checked_add(n).filter(|e| *e <= self.b.len());
        let end = end.ok_or("end of input")?;
        let out = &self.b[self.p..end];
        self.p = end;
        Ok(out)
    }

    fn arg(&mut self, info: u8) -> Result<u64, String> {
        let n = match info {
            0..=23 => return Ok(info as u64),
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return Err(format!("additional info {info}")),
        };
        Ok(self
            .take(n)?
            .iter()
            .fold(0u64, |acc, b| (acc << 8) | *b as u64))
    }

    fn at_break(&self) -> bool {
        self.b.get(self.p) == Some(&0xff)
    }

    fn count(&mut self, info: u8) -> Result<Option<u64>, String> {
        if info == 31 {
            Ok(None)
        } else {
            self.arg(info).map(Some)
        }
    }

    fn items<T>(
        &mut self,
        len: Option<u64>,
        mut one: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let mut out = Vec::new();
        match len {
            Some(n) => {
                for _ in 0..n {
                    out.push(one(self)?);
                }
            }
            None => {
                while !self.at_break() {
                    out.push(one(self)?);
                }
                self.p += 1;
            }
        }
        Ok(out)
    }

    fn chunks(&mut self, major: u8, info: u8) -> Result<Vec<u8>, String> {
        if info != 31 {
            let n = self.arg(info)? as usize;
            return Ok(self.take(n)?.to_vec());
        }
        let mut out = Vec::new();
        while !self.at_break() {
            let ib = self.byte()?;
            if ib >> 5 != major || ib & 31 == 31 {
                return Err("bad string chunk".into());
            }
            let n = self.arg(ib & 31)? as usize;
            out.extend_from_slice(self.take(n)?);
        }
        self.p += 1;
        Ok(out)
    }

    fn item(&mut self) -> Result<Normal, String> {
        let ib = self.byte()?;
        let (major, info) = (ib >> 5, ib & 31);
        Ok(match major {
            0 => Normal::Int(self.arg(info)?.to_string()),
            1 => Normal::Int((-1 - self.arg(info)? as i128).to_string()),
            2 => Normal::Bytes(self.chunks(2, info)?),
            3 => Normal::Text(String::from_utf8_lossy(&self.chunks(3, info)?).into_owned()),
            4 => {
                let len = self.count(info)?;
                Normal::List(self.items(len, |r| r.item())?)
            }
            5 => {
                let len = self.count(info)?;
                Normal::Map(
                    self.items(len, |r| Ok((r.item()?, r.item()?)))?
                        .into_iter()
                        .collect(),
                )
            }
            6 => {
                let tag = self.arg(info)?;
                tagged_value(tag, self.item()?)
            }
            _ => match info {
                20 => Normal::Bool(false),
                21 => Normal::Bool(true),
                22 => Normal::Null,
                23 => Normal::Undefined,
                25 => Normal::Float(self.take(2)?.to_vec()),
                26 => Normal::Float(self.take(4)?.to_vec()),
                27 => Normal::Float(self.take(8)?.to_vec()),
                _ => Normal::Simple(self.arg(info)? as u8),
            },
        })
    }
}

fn greatest_common_divisor(a: u128, b: u128) -> u128 {
    if b == 0 {
        a
    } else {
        greatest_common_divisor(b, a % b)
    }
}

fn tagged_value(tag: u64, inner: Normal) -> Normal {
    match (tag, inner) {
        (258, inner) => inner,
        (2, Normal::Bytes(b)) => Normal::Int(decimal(&b)),
        (3, Normal::Bytes(b)) => Normal::Int(negative_decimal(&b)),
        (30, Normal::List(xs)) if xs.len() == 2 => {
            let parsed: Vec<Option<i128>> = xs
                .iter()
                .map(|x| match x {
                    Normal::Int(s) => s.parse().ok(),
                    _ => None,
                })
                .collect();
            match parsed[..] {
                [Some(n), Some(d)] if d != 0 => {
                    let g =
                        greatest_common_divisor(n.unsigned_abs(), d.unsigned_abs()).max(1) as i128;
                    let sign = if d < 0 { -1 } else { 1 };
                    Normal::Ratio(sign * n / g, sign * d / g)
                }
                _ => Normal::Tag(30, Box::new(Normal::List(xs))),
            }
        }
        (tag, inner) => Normal::Tag(tag, Box::new(inner)),
    }
}

fn cbor_hex(hexstr: &str) -> Normal {
    let Ok(bytes) = hex::decode(hexstr) else {
        return Normal::Unreadable(hexstr.to_string());
    };
    let mut r = Cbor { b: &bytes, p: 0 };
    match r.item() {
        Ok(v) if r.p == bytes.len() => v,
        _ => Normal::Unreadable(hexstr.to_string()),
    }
}

fn normal(v: &Value, path: &str, dups: &mut Vec<String>) -> Normal {
    match v {
        Value::Object(m) if m.len() == 1 && m.contains_key("cbor") => {
            cbor_hex(m["cbor"].as_str().unwrap_or_default())
        }
        Value::Object(m) if m.len() == 1 && m.contains_key("set") => {
            let items = elements(&m["set"], path, dups);
            let n = items.len();
            let out: BTreeSet<Normal> = items.into_iter().collect();
            if out.len() != n {
                dups.push(path.to_string());
            }
            Normal::Set(out)
        }
        Value::Object(m) if m.len() == 1 && m.contains_key("oset") => {
            let mut out: Vec<Normal> = Vec::new();
            for x in elements(&m["oset"], path, dups) {
                if out.contains(&x) {
                    dups.push(path.to_string());
                } else {
                    out.push(x);
                }
            }
            Normal::OSet(out)
        }
        Value::Object(m) if m.len() == 1 && (m.contains_key("map") || m.contains_key("omap")) => {
            let ordered = m.contains_key("omap");
            let pairs = m.values().next().and_then(Value::as_array);
            let mut out: Vec<(Normal, Normal)> = Vec::new();
            for pair in pairs.into_iter().flatten() {
                let k = normal(&pair[0], path, dups);
                let v = normal(&pair[1], path, dups);
                match out.iter().position(|(x, _)| *x == k) {
                    Some(at) => {
                        dups.push(path.to_string());
                        if !ordered {
                            out[at].1 = v;
                        }
                    }
                    None => out.push((k, v)),
                }
            }
            if ordered {
                Normal::OMap(out)
            } else {
                Normal::Map(out.into_iter().collect())
            }
        }
        Value::Object(m) => Normal::Record(
            m.iter()
                .map(|(k, x)| (k.clone(), normal(x, &format!("{path}.{k}"), dups)))
                .collect(),
        ),
        Value::Array(xs) => Normal::List(
            xs.iter()
                .map(|x| normal(x, &format!("{path}[]"), dups))
                .collect(),
        ),
        Value::String(s) => Normal::Str(s.clone()),
        Value::Bool(b) => Normal::Bool(*b),
        Value::Null => Normal::Null,
        Value::Number(n) => Normal::Str(n.to_string()),
    }
}

fn elements(v: &Value, path: &str, dups: &mut Vec<String>) -> Vec<Normal> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|x| normal(x, &format!("{path}[]"), dups))
        .collect()
}

fn without_ids(v: &Normal) -> Normal {
    match v {
        Normal::Record(m) => Normal::Record(
            m.iter()
                .filter(|(k, _)| k.as_str() != "id")
                .map(|(k, x)| (k.clone(), without_ids(x)))
                .collect(),
        ),
        Normal::List(xs) => Normal::List(xs.iter().map(without_ids).collect()),
        Normal::OMap(xs) => Normal::OMap(
            xs.iter()
                .map(|(k, x)| (k.clone(), without_ids(x)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[derive(Default)]
struct Diff {
    agree: usize,
    differ: Vec<(&'static str, String, String)>,
}

fn leaves(v: &Normal) -> usize {
    let sum = match v {
        Normal::List(xs) | Normal::OSet(xs) => xs.iter().map(leaves).sum(),
        Normal::Set(xs) => xs.iter().map(leaves).sum(),
        Normal::Map(m) => m.iter().map(|(k, x)| leaves(k) + leaves(x)).sum(),
        Normal::OMap(m) => m.iter().map(|(k, x)| leaves(k) + leaves(x)).sum(),
        Normal::Record(m) => m.values().map(leaves).sum(),
        Normal::Tag(_, x) => leaves(x),
        _ => 1,
    };
    sum.max(1)
}

fn short(v: &Normal) -> String {
    let s = format!("{v:?}");
    if s.len() > 160 {
        format!("{}...", s.chars().take(160).collect::<String>())
    } else {
        s
    }
}

fn segment(k: &Normal) -> String {
    match k {
        Normal::Int(s) if s.len() < 4 => format!("<{s}>"),
        _ => {
            use std::hash::{DefaultHasher, Hash, Hasher as _};
            let mut h = DefaultHasher::new();
            format!("{k:?}").hash(&mut h);
            format!("{{{:012x}}}", h.finish() & 0xffff_ffff_ffff)
        }
    }
}

fn compare(ledger: Option<&Normal>, pallas: Option<&Normal>, path: &str, out: &mut Diff) {
    match (ledger, pallas) {
        (Some(a), Some(b)) if a == b => out.agree += leaves(a),
        (Some(Normal::Record(a)), Some(Normal::Record(b))) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for k in keys {
                compare(a.get(k), b.get(k), &format!("{path}.{k}"), out);
            }
        }
        (Some(Normal::List(a)), Some(Normal::List(b)))
        | (Some(Normal::OSet(a)), Some(Normal::OSet(b))) => {
            for i in 0..a.len().max(b.len()) {
                compare(a.get(i), b.get(i), &format!("{path}[{i}]"), out);
            }
        }
        (Some(Normal::Set(a)), Some(Normal::Set(b))) => {
            for x in a.union(b) {
                let p = format!("{path}{}", segment(x));
                compare(a.get(x), b.get(x), &p, out);
            }
        }
        (Some(Normal::Map(a)), Some(Normal::Map(b))) => {
            let keys: BTreeSet<&Normal> = a.keys().chain(b.keys()).collect();
            for k in keys {
                compare(a.get(k), b.get(k), &format!("{path}{}", segment(k)), out);
            }
        }
        (Some(Normal::OMap(a)), Some(Normal::OMap(b))) => {
            let order =
                |m: &[(Normal, Normal)]| m.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
            if order(a) != order(b) {
                out.differ
                    .push((DIFFERS, format!("{path}.order"), String::new()));
            }
            let a: BTreeMap<Normal, Normal> = a.iter().cloned().collect();
            let b: BTreeMap<Normal, Normal> = b.iter().cloned().collect();
            compare(Some(&Normal::Map(a)), Some(&Normal::Map(b)), path, out);
        }
        (Some(Normal::Tag(t, a)), Some(Normal::Tag(u, b))) if t == u => {
            compare(Some(a), Some(b), &format!("{path}#{t}"), out)
        }
        (Some(a), None) => out.differ.push((LACKS, path.to_string(), short(a))),
        (None, Some(b)) => out.differ.push((EXTRA, path.to_string(), short(b))),
        (Some(a), Some(b)) => out.differ.push((
            DIFFERS,
            path.to_string(),
            format!("ledger {} pallas {}", short(a), short(b)),
        )),
        (None, None) => {}
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn first_difference(ledger: &Normal, pallas: &Normal) -> Option<(&'static str, String, String)> {
    let mut diff = Diff::default();
    compare(Some(ledger), Some(pallas), "", &mut diff);
    diff.differ.into_iter().next()
}

type ClassReadings<'a> = (&'a str, Result<(Decoded, Decoded), String>);

fn leaf_failures<'a>(values: impl IntoIterator<Item = ClassReadings<'a>>) -> Vec<String> {
    let mut counts: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for (class, readings) in values {
        let place = match readings {
            Ok((ledger, pallas)) => match first_difference(&ledger.value, &pallas.value) {
                Some((_, path, _)) => format!("differs first at {path}"),
                None => "differs in its duplicates, reencoding or bytes after it".to_string(),
            },
            Err(e) => format!("has no second reading by pallas: {e}"),
        };
        *counts.entry((class, place)).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|((class, place), n)| format!("decode: class {class:?} {place} {n}"))
        .collect()
}

fn disagreeing_values<'r>(
    judgements: &[comparison::Judgement<'r, WholeInput>],
) -> Vec<ClassReadings<'r>> {
    judgements
        .iter()
        .filter(|j| j.outcome == Outcome::Disagree(Disagreement::Values))
        .map(|j| {
            let readings = match (&j.row.reference, reading(&Decoding.input(j.row))) {
                (Reference::Accepts(accepted), Ok(pallas)) => Ok((
                    Decoded::of_ledger(&masked(&value_kind(j.row), &accepted.dump)),
                    pallas,
                )),
                (Reference::Refuses(_), _) => Err("the ledger refuses it".to_string()),
                (_, Err(refusal)) => Err(refusal.error),
            };
            (j.row.class.as_str(), readings)
        })
        .collect()
}

fn difference(
    row: &Row,
    reference: &Reference<Decoded>,
    answer: &Answer<Decoded, Refusal>,
) -> String {
    let mut at = format!("{} {}", row.class, row.variant.as_deref().unwrap_or(""));
    if let (Some(site), Some(rule)) = (&row.site, &row.mutated) {
        at.push_str(&format!(" ({rule} at {site})"));
    }
    match (reference, answer) {
        (Reference::Accepts(want), Answer::Accepts(got)) => {
            match first_difference(&want.value, &got.value) {
                Some((class, path, detail)) => format!("{at}: {class} at {path}: {detail}"),
                None => format!(
                    "{at}: duplicates {:?}, reencoding {:?}, {} bytes after it",
                    got.duplicates, got.reencoding, got.leftover
                ),
            }
        }
        (_, Answer::Refuses(Refusal { error, base })) => {
            format!("{at}: pallas refuses: {error}, its base: {base:?}")
        }
        (Reference::Refuses(r), Answer::Accepts(_)) => {
            let r: String = r.chars().take(160).collect();
            format!("{at}: the ledger refuses ({r}) and pallas accepts")
        }
    }
}

fn rule_names(cddl: &str) -> Vec<String> {
    cddl.lines()
        .filter_map(|line| {
            let name: String = line
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
                .collect();
            let rest = line[name.len()..].trim_start();
            let rest = match rest.strip_prefix('<') {
                Some(r) => r.split_once('>')?.1.trim_start(),
                None => rest,
            };
            (!name.is_empty() && rest.starts_with('=')).then_some(name)
        })
        .collect()
}

fn credit_failures(
    rules: &[String],
    credit: &BTreeMap<String, usize>,
    uncredited: &[(&str, &str)],
    kinds: &[String],
) -> Vec<String> {
    let mut failures = Vec::new();
    if !kinds.is_empty() {
        return failures;
    }
    for rule in rules {
        let credited = credit.get(rule).is_some_and(|n| *n > 0);
        let listed = uncredited.iter().any(|(name, _)| name == rule);
        match (credited, listed) {
            (false, false) => failures.push(format!("no value credits {rule}")),
            (true, true) => failures.push(format!("{rule} is credited, so it leaves UNCREDITED")),
            _ => {}
        }
    }
    for name in credit.keys().filter(|n| !rules.contains(n)) {
        failures.push(format!(
            "a value credits {name}, which defs.cddl does not define"
        ));
    }
    for (name, _) in uncredited
        .iter()
        .filter(|(n, _)| !rules.iter().any(|r| r == n))
    {
        failures.push(format!(
            "UNCREDITED names {name}, which defs.cddl does not define"
        ));
    }
    failures
}

fn masked(kind: &str, dump: &Value) -> Value {
    let mut dump = dump.clone();
    let paths = UNENCODED
        .iter()
        .filter_map(|(field, _)| field.split_once(' '))
        .filter(|(k, _)| *k == kind);
    for (_, path) in paths {
        let (parent, field) = path.rsplit_once('.').unwrap_or(("", path));
        let mut fields = parent.split('.').filter(|s| !s.is_empty());
        let record = fields.try_fold(&mut dump, |v, f| v.get_mut(f));
        if let Some(Value::Object(record)) = record {
            record.remove(field);
        }
    }
    dump
}

fn set_value(v: &Value) -> bool {
    let empty = |items: Option<&Value>| items.and_then(Value::as_array).is_some_and(Vec::is_empty);
    match v {
        Value::Null => false,
        Value::Array(items) => !items.is_empty(),
        Value::Object(o) => !["set", "oset", "map", "omap"]
            .iter()
            .any(|k| empty(o.get(*k))),
        _ => true,
    }
}

const NESTING: &[&str] = &[
    "int", "bytes", "list", "map", "constr", "all", "any", "m_of",
];

fn add_fields(v: &Value, path: &str, out: &mut BTreeMap<String, bool>) {
    match v {
        Value::Array(items) => {
            let path = format!("{path}[]");
            items.iter().for_each(|x| add_fields(x, &path, out));
        }
        Value::Object(o) if o.contains_key("cbor") => {}
        Value::Object(o) => {
            if let Some(items) = o.get("set").or_else(|| o.get("oset")) {
                return add_fields(items, path, out);
            }
            if let Some(entries) = o.get("map").or_else(|| o.get("omap")) {
                let path = format!("{path}{{}}");
                for value in entries
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.get(1))
                {
                    add_fields(value, &path, out);
                }
                return;
            }
            let path = match o.get("tag").and_then(Value::as_str) {
                Some(tag) if NESTING.contains(&tag) => return,
                Some(tag) => format!("{path}#{tag}"),
                None => path.to_string(),
            };
            for (k, x) in o.iter().filter(|(k, _)| *k != "tag") {
                let field = format!("{path}.{k}");
                *out.entry(field.clone()).or_insert(false) |= set_value(x);
                add_fields(x, &field, out);
            }
        }
        _ => {}
    }
}

fn field_paths(dump: &Value) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    add_fields(dump, "", &mut out);
    out
}

fn field_credit_failures(
    fields: &BTreeSet<String>,
    exercised: &BTreeSet<String>,
    unexercised: &[(&str, &str)],
    kinds: &[String],
) -> Vec<String> {
    let mut failures = Vec::new();
    if !kinds.is_empty() {
        return failures;
    }
    for field in fields {
        let listed = unexercised.iter().any(|(name, _)| name == field);
        match (exercised.contains(field), listed) {
            (false, false) => failures.push(format!("no value exercises {field}")),
            (true, true) => {
                failures.push(format!("{field} is exercised, so it leaves UNEXERCISED"))
            }
            _ => {}
        }
    }
    for (name, _) in unexercised
        .iter()
        .filter(|(n, _)| !fields.iter().any(|f| f == n))
    {
        failures.push(format!("UNEXERCISED names {name}, which no record holds"));
    }
    failures
}

fn writing_commands(pin: &str) -> String {
    let note = include_str!("../../../test_data/ledger-records.md");
    note.split_once("## Writing the records at another ledger commit")
        .and_then(|(_, section)| section.split_once("```sh\n"))
        .and_then(|(_, block)| block.split_once("```"))
        .map_or(String::new(), |(commands, _)| {
            commands.replace("<sha>", pin)
        })
}

fn decode_records(root: &Path, cddl: &str) -> Result<Records, String> {
    let pin = cddl_pin(cddl).ok_or("defs.cddl names no ledger commit")?;
    let dir = root.join("test_data/ledger-records").join(pin);
    Records::read_dir(&dir, Layer::Decode).map_err(|e| {
        format!(
            "{e}. These commands, from test_data/ledger-records.md and run at the root of this checkout, write the records at {pin}:\n{}",
            writing_commands(pin)
        )
    })
}

fn run() {
    let cddl = read("pallas-primitives/src/dijkstra/defs.cddl");
    let records = decode_records(&root(), &cddl).unwrap_or_else(|e| panic!("{e}"));
    let kinds = kinds_from_env();
    let judged = comparison::compare(&Arc::new(Decoding), &records, &kinds);
    let mut examples = BTreeMap::new();
    let mut credit = BTreeMap::new();
    let mut fields = BTreeSet::new();
    let mut exercised = BTreeSet::new();
    for j in &judged.judgements {
        let kind = value_kind(j.row);
        let owned = matches!(j.outcome, Outcome::Allowed(_));
        if let (Reference::Accepts(accepted), false) = (&j.row.reference, owned) {
            for (path, set) in field_paths(&masked(&kind, &accepted.dump)) {
                let field = format!("{kind} {path}");
                if set && j.outcome == Outcome::Agree {
                    exercised.insert(field.clone());
                }
                fields.insert(field);
            }
        }
        if j.outcome == Outcome::Agree {
            for rule in &j.row.rules {
                *credit.entry(rule.clone()).or_insert(0) += 1;
            }
        } else {
            examples
                .entry((j.row.class.clone(), j.row.mutated.clone()))
                .or_insert(&j.detail);
        }
    }
    let rules = rule_names(&cddl);
    let counts: Vec<String> = rules
        .iter()
        .map(|r| format!("{r}={}", credit.get(r).copied().unwrap_or(0)))
        .collect();
    let coverage = Coverage::new(Layer::Decode, records.targets(), records.rows());
    println!("records: {}", records.generator());
    println!("{judged}");
    print!("{coverage}");
    println!("rules {}: {}", rules.len(), counts.join(" "));
    println!(
        "rules credited {} of {}{}",
        rules.iter().filter(|r| credit.contains_key(*r)).count(),
        rules.len(),
        if kinds.is_empty() {
            ""
        } else {
            ", not checked in a run of the given kinds only"
        }
    );
    examples.values().for_each(|e| println!("{e}"));
    let mut failures = judged.failures();
    failures.extend(leaf_failures(disagreeing_values(&judged.judgements)));
    failures.extend(coverage.failures());
    failures.extend(credit_failures(&rules, &credit, UNCREDITED, &kinds));
    failures.extend(field_credit_failures(
        &fields,
        &exercised,
        UNEXERCISED,
        &kinds,
    ));
    if kinds.is_empty() {
        failures.extend(stale_rows(differences::ROWS, &judged.judgements));
    }
    let listed: Vec<(&str, Allowed)> = differences::LIST
        .iter()
        .map(|(class, a)| (*class, a.allowed))
        .collect();
    failures.extend(judged.tally.unused(&listed, records.classes()));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn pallas_decodes_what_the_ledger_writes() {
    let outcome = std::thread::Builder::new()
        .stack_size(1 << 28)
        .spawn(run)
        .expect("spawn")
        .join();
    if let Err(e) = outcome {
        std::panic::resume_unwind(e);
    }
}

const VENDORED: &str = "1111111111111111111111111111111111111111";
const WRITTEN: &str = "2222222222222222222222222222222222222222";

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ledger-records-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create a scratch directory");
    dir
}

fn vendored_cddl() -> String {
    format!("; Copied from cardano-ledger commit {VENDORED},\n")
}

#[test]
fn missing_records_name_the_commands_that_write_them() {
    let root = scratch("missing");
    let error = decode_records(&root, &vendored_cddl()).unwrap_err();
    let commands = writing_commands(VENDORED);
    assert!(
        commands.contains(&format!("LEDGER={VENDORED}")),
        "{commands}"
    );
    assert!(error.ends_with(&commands), "{error}");
}

#[test]
fn records_written_at_another_ledger_commit_fail() {
    let root = scratch("another");
    let dir = root.join("test_data/ledger-records").join(VENDORED);
    std::fs::create_dir_all(&dir).expect("create the records directory");
    let header = json!({ "reference": WRITTEN, "generator": "g", "layer": "decode" });
    std::fs::write(dir.join("decode.jsonl"), format!("{header}\n")).expect("write records");
    let error = decode_records(&root, &vendored_cddl()).unwrap_err();
    assert!(
        error.starts_with(&format!(
            "records were written at reference pin {WRITTEN}, the head vendors {VENDORED}"
        )),
        "{error}"
    );
    assert!(error.ends_with(&writing_commands(VENDORED)), "{error}");
}

fn refused_change(input: &[u8], base: Option<&[u8]>) -> Outcome {
    let input = Encoded {
        kind: "wits".into(),
        bytes: input.to_vec(),
        base: base.map(<[u8]>::to_vec),
    };
    let answer = match reading(&input) {
        Ok(decoded) => Answer::Accepts(decoded),
        Err(refusal) => Answer::Refuses(refusal),
    };
    judge(
        &Reference::Refuses("unknown tag".into()),
        &answer,
        same_reason,
        None,
    )
}

#[test]
fn the_bytes_after_a_value_are_counted() {
    let leftover = |hex: &str| {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        decode("wits", &bytes).map(|d| d.leftover)
    };
    assert_eq!(leftover("a0"), Ok(0));
    assert_eq!(leftover("a000"), Ok(1));
    assert_eq!(leftover("a0a0ff"), Ok(2));
}

#[test]
fn a_refused_change_to_a_value_pallas_reads_agrees() {
    assert_eq!(refused_change(&[0xff], Some(&[0xa0])), Outcome::Agree);
}

#[test]
fn a_refused_change_to_a_value_pallas_refuses_disagrees() {
    assert_eq!(
        refused_change(&[0xff], Some(&[0xff])),
        Outcome::Disagree(Disagreement::OtherReason)
    );
    assert_eq!(
        refused_change(&[0xff], None),
        Outcome::Disagree(Disagreement::OtherReason)
    );
}

fn readings(ledger: Value, pallas: Value) -> (Decoded, Decoded) {
    (Decoded::of_ledger(&ledger), Decoded::of_ledger(&pallas))
}

#[test]
fn values_equal_at_every_leaf_name_no_leaf() {
    let value = json!({ "ocert_n": { "cbor": "01" }, "ocert_kes_period": { "cbor": "02" } });
    let (ledger, mut pallas) = readings(value.clone(), value);
    pallas.reencoding = Reencoding::Differs(".ocert_n: a leaf differs".to_string());
    assert_eq!(leaf_failures([]), Vec::<String>::new());
    let line =
        "decode: class \"header leios\" differs in its duplicates, reencoding or bytes after it 1";
    assert_eq!(
        leaf_failures([("header leios", Ok((ledger, pallas)))]),
        [line]
    );
}

#[test]
fn values_that_differ_at_a_leaf_name_its_path() {
    let ledger = json!({ "issuer_vk": { "cbor": "4100" }, "ocert_n": { "cbor": "01" }, "ocert_kes_period": { "cbor": "02" } });
    let swapped = json!({ "issuer_vk": { "cbor": "4100" }, "ocert_n": { "cbor": "02" }, "ocert_kes_period": { "cbor": "01" } });
    let block = |header: &Value| json!({ "header": header, "txs": [] });
    let header = || Ok(readings(ledger.clone(), swapped.clone()));
    assert_eq!(
        leaf_failures([
            ("header leios", header()),
            ("header leios", header()),
            ("block", Ok(readings(block(&ledger), block(&swapped)))),
            ("header praos", Err("a refusal".to_string())),
        ]),
        [
            "decode: class \"block\" differs first at .header.ocert_kes_period 1",
            "decode: class \"header leios\" differs first at .ocert_kes_period 2",
            "decode: class \"header praos\" has no second reading by pallas: a refusal 1",
        ]
    );
}

#[test]
fn rules_credited_and_listed_as_defs_names_them_pass() {
    let rules = ["coin", "eb_reference", "language"].map(String::from);
    let credit = BTreeMap::from([("coin".to_string(), 2)]);
    let uncredited = [("eb_reference", "a reason"), ("language", "a reason")];
    assert_eq!(
        credit_failures(&rules, &credit, &uncredited, &[]),
        Vec::<String>::new()
    );
}

#[test]
fn rule_credit_is_judged_only_in_a_run_of_every_kind() {
    let rules = ["coin"].map(String::from);
    let credit = BTreeMap::new();
    assert_eq!(
        credit_failures(&rules, &credit, &[], &[]),
        ["no value credits coin"]
    );
    assert_eq!(
        credit_failures(&rules, &credit, &[], &["block".to_string()]),
        Vec::<String>::new()
    );
}

#[test]
fn rules_credited_or_listed_against_defs_fail() {
    let rules = ["coin", "eb_reference", "language"].map(String::from);
    let credit = BTreeMap::from([("eb_reference".to_string(), 1), ("nonce".to_string(), 1)]);
    let uncredited = [("eb_reference", "a reason"), ("signkey_kes", "a reason")];
    assert_eq!(
        credit_failures(&rules, &credit, &uncredited, &[]),
        [
            "no value credits coin",
            "eb_reference is credited, so it leaves UNCREDITED",
            "no value credits language",
            "a value credits nonce, which defs.cddl does not define",
            "UNCREDITED names signkey_kes, which defs.cddl does not define",
        ]
    );
}

#[test]
fn rule_names_are_read_from_definitions() {
    let cddl = "; a comment\nblock = [header]\nnonempty_set<a0> = #6.258([+ a0])\n  foo = 1\nhash32 = bytes .size 32\n";
    assert_eq!(rule_names(cddl), ["block", "nonempty_set", "hash32"]);
}

#[test]
fn equal_values_in_other_encodings_agree() {
    let pairs = [
        ("d9010282 0102", "820102"),
        ("a2 0102 0304", "a2 0304 0102"),
        ("d81e82 0204", "d81e82 0102"),
        ("c241 05", "05"),
        ("c341 05", "25"),
        ("5f 4101 4102 ff", "42 0102"),
    ];
    for (a, b) in pairs {
        let (a, b) = (a.replace(' ', ""), b.replace(' ', ""));
        let mut diff = Diff::default();
        compare(Some(&cbor_hex(&a)), Some(&cbor_hex(&b)), "", &mut diff);
        assert!(diff.differ.is_empty(), "{a} and {b}: {:?}", diff.differ);
    }
    let set_a = json!({ "set": [{ "cbor": "01" }, { "cbor": "02" }] });
    let set_b = json!({ "set": [{ "cbor": "02" }, { "cbor": "01" }] });
    let mut diff = Diff::default();
    let (a, b) = (
        normal(&set_a, "", &mut vec![]),
        normal(&set_b, "", &mut vec![]),
    );
    compare(Some(&a), Some(&b), "", &mut diff);
    assert!(diff.differ.is_empty());
}

#[test]
fn different_values_differ() {
    let pairs = [
        ("820102", "820201", DIFFERS),
        ("a10102", "a10103", DIFFERS),
        ("a2 0102 0304", "a1 0102", LACKS),
        ("82 01 02", "83 01 02 03", EXTRA),
        ("d81e82 0102", "d81e82 0103", DIFFERS),
        ("c241 05", "06", DIFFERS),
        ("41 00", "40", DIFFERS),
    ];
    for (a, b, class) in pairs {
        let (a, b) = (a.replace(' ', ""), b.replace(' ', ""));
        let mut diff = Diff::default();
        compare(Some(&cbor_hex(&a)), Some(&cbor_hex(&b)), "", &mut diff);
        assert!(
            diff.differ.iter().any(|(c, _, _)| *c == class),
            "{a} and {b}: {:?}",
            diff.differ
        );
    }
    let ordered_a = json!({ "omap": [[{ "cbor": "01" }, { "cbor": "02" }], [{ "cbor": "03" }, { "cbor": "04" }]] });
    let ordered_b = json!({ "omap": [[{ "cbor": "03" }, { "cbor": "04" }], [{ "cbor": "01" }, { "cbor": "02" }]] });
    let mut diff = Diff::default();
    let (a, b) = (
        normal(&ordered_a, "", &mut vec![]),
        normal(&ordered_b, "", &mut vec![]),
    );
    compare(Some(&a), Some(&b), "", &mut diff);
    assert_eq!(diff.differ.len(), 1);
    let mut dups = Vec::new();
    normal(
        &json!({ "set": [{ "cbor": "01" }, { "cbor": "01" }] }),
        "",
        &mut dups,
    );
    assert_eq!(dups.len(), 1);
}

#[test]
fn an_unencoded_field_is_dropped_from_both_readings() {
    let header = json!({ "sig": { "cbor": "01" }, "hash": { "cbor": "02" } });
    let signed = json!({ "sig": { "cbor": "01" } });
    assert_eq!(masked("header", &header), signed);
    assert_eq!(masked("header_body", &header), header);
    assert_eq!(
        masked("block", &json!({ "header": header, "txs": [] })),
        json!({ "header": signed, "txs": [] })
    );
}

fn transaction_row(variant: &str, reference: Reference<Accepted>) -> Row {
    Row {
        class: "tx".into(),
        variant: Some(variant.into()),
        input: Vec::new(),
        reference,
        rules: Vec::new(),
        site: None,
        mutated: None,
        base: None,
    }
}

const A_DEFECT: Owner = Owner::Defect { defect: "a defect" };

#[test]
fn a_row_entry_lets_pass_only_the_refusal_it_names() {
    let entry = RowDifference {
        class: "tx",
        variant: "cddl 5",
        shown: Shown::Refusal("an error"),
        allowed: Allowed::new("a refusal", Disagreement::Refuses, A_DEFECT),
    };
    let accepted = Reference::Accepts(Accepted {
        dump: json!({}),
        encoding: None,
    });
    let refusal = |error: &str| -> Answer<Decoded, Refusal> {
        Answer::Refuses(Refusal {
            error: error.into(),
            base: Base::Unrecorded,
        })
    };
    let row = transaction_row("cddl 5", accepted.clone());
    let other = transaction_row("cddl 6", accepted);
    let allowed =
        |row: &Row, answer: &Answer<Decoded, Refusal>| allowance(row, answer, &[entry], &[], None);
    assert_eq!(allowed(&row, &refusal("an error")), Some(entry.allowed));
    assert_eq!(allowed(&row, &refusal("another error")), None);
    assert_eq!(allowed(&other, &refusal("an error")), None);
}

#[test]
fn a_row_entry_lets_pass_only_a_value_that_differs_first_at_its_path() {
    let entry = |path| RowDifference {
        class: "tx",
        variant: "cddl 5",
        shown: Shown::Value(path),
        allowed: Allowed::new("a value", Disagreement::Values, A_DEFECT),
    };
    let row = transaction_row(
        "cddl 5",
        Reference::Accepts(Accepted {
            dump: json!({ "fee": { "cbor": "01" }, "id": { "cbor": "01" } }),
            encoding: None,
        }),
    );
    let read = Answer::Accepts(Decoded::of_ledger(
        &json!({ "fee": { "cbor": "01" }, "id": { "cbor": "02" } }),
    ));
    let at = entry(".id");
    let elsewhere = entry(".fee");
    assert_eq!(allowance(&row, &read, &[at], &[], None), Some(at.allowed));
    assert_eq!(allowance(&row, &read, &[elsewhere], &[], None), None);
}

#[test]
fn a_row_entry_no_judgement_lets_pass_fails() {
    let entry = RowDifference {
        class: "tx",
        variant: "cddl 5",
        shown: Shown::Refusal("an error"),
        allowed: Allowed::new("a refusal", Disagreement::Refuses, A_DEFECT),
    };
    let row = transaction_row("cddl 5", Reference::Refuses("a reason".into()));
    let judgement = |outcome| Judgement {
        row: &row,
        key: Key {
            class: "tx".into(),
            axis: WholeInput,
        },
        outcome,
        detail: String::new(),
    };
    assert_eq!(
        stale_rows(&[entry], &[judgement(Outcome::Allowed(entry.allowed))]),
        Vec::<String>::new()
    );
    assert_eq!(
        stale_rows(&[entry], &[judgement(Outcome::Agree)]),
        [
            "tx cddl 5 no longer differs as Refusal(\"an error\"), so it leaves ROWS: a refusal (defect: a defect)"
        ]
    );
}

#[test]
fn a_value_the_ledger_refuses_and_pallas_reads_is_let_pass_unpinned() {
    let unchecked = Allowed::new(
        "a check pallas does not make",
        Disagreement::Accepts,
        Owner::Decision {
            date: "2026-10-02",
            words: "some words",
        },
    );
    let row = transaction_row("cddl 5", Reference::Refuses("a reason".into()));
    let read = Answer::Accepts(Decoded::of_ledger(&json!({})));
    let allowed = allowance(&row, &read, &[], &[], Some(unchecked));
    assert_eq!(allowed, Some(unchecked));
    assert_eq!(allowance(&row, &read, &[], &[], None), None);
    let refused: Answer<Decoded, Refusal> = Answer::Refuses(Refusal {
        error: "an error".into(),
        base: Base::Reads,
    });
    assert_eq!(
        judge(
            &Reference::Refuses("a reason".into()),
            &refused,
            same_reason,
            allowed
        ),
        Outcome::Agree
    );
}

#[test]
fn the_fields_of_a_reading_are_named_by_their_path() {
    let dump = json!({
        "fee": { "cbor": "01" },
        "certs": { "oset": [{
            "tag": "reg",
            "cred": { "tag": "key", "hash": { "cbor": "4100" } },
            "deposit": { "cbor": "02" },
        }] },
        "mint": { "map": [] },
        "aux": null,
        "datum": { "tag": "constr", "ix": "0", "fields": [{ "tag": "int", "v": "1" }] },
        "outputs": [{ "address": { "cbor": "40" } }],
        "intervals": { "map": [[{ "cbor": "40" }, { "tag": "exact", "coin": { "cbor": "01" } }]] },
    });
    let fields = [
        (".aux", false),
        (".certs", true),
        (".certs[]#reg.cred", true),
        (".certs[]#reg.cred#key.hash", true),
        (".certs[]#reg.deposit", true),
        (".datum", true),
        (".fee", true),
        (".intervals", true),
        (".intervals{}#exact.coin", true),
        (".mint", false),
        (".outputs", true),
        (".outputs[].address", true),
    ];
    assert_eq!(
        field_paths(&dump),
        BTreeMap::from(fields.map(|(p, set)| (p.to_string(), set)))
    );
}

#[test]
fn fields_exercised_or_listed_pass() {
    let fields = BTreeSet::from(["body .fee", "body .donation"].map(String::from));
    let exercised = BTreeSet::from(["body .fee".to_string()]);
    let listed = [("body .donation", "a reason")];
    assert_eq!(
        field_credit_failures(&fields, &exercised, &listed, &[]),
        Vec::<String>::new()
    );
}

#[test]
fn fields_unexercised_or_listed_against_the_records_fail() {
    let fields = BTreeSet::from(["body .donation", "body .fee", "body .mint"].map(String::from));
    let exercised = BTreeSet::from(["body .fee", "body .mint"].map(String::from));
    let listed = [("body .mint", "a reason"), ("body .gone", "a reason")];
    assert_eq!(
        field_credit_failures(&fields, &exercised, &listed, &[]),
        [
            "no value exercises body .donation",
            "body .mint is exercised, so it leaves UNEXERCISED",
            "UNEXERCISED names body .gone, which no record holds",
        ]
    );
    assert_eq!(
        field_credit_failures(&fields, &exercised, &listed, &["body".to_string()]),
        Vec::<String>::new()
    );
}
