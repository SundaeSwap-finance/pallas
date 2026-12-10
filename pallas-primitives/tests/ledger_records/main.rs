//! Dijkstra values decoded by pallas compared leaf by leaf with the ledger's
//! reading of them.
#![cfg(feature = "unstable")]

mod differences;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use differences::KnownDifference;
use ledger_oracle_judge::comparison::{
    self, Allowance, Allowed, Answer, ComparedLayer, Coverage, Disagreement, Expected, Key, Layer,
    Outcome, Owner, Records, Reference, Row, WholeInput, catch, cddl_pin, judge, kinds_from_env,
};
use pallas_codec::minicbor;
use pallas_codec::utils::{KeepRaw, Nullable};
use pallas_crypto::hash::Hasher;
use pallas_primitives::dijkstra as d;
use pallas_primitives::{
    BigInt, Metadatum, Nonce, NonceVariant, PlutusData, RationalNumber, Relay, StakeCredential,
    VrfCert,
};
use serde_json::{Map, Value, json};

/// The rules of `defs.cddl` no recorded value credits, with the reason none
/// does.
const UNCREDITED: &[(&str, &str)] = &[
    ("language", "no rule refers to it"),
    (
        "mempool_transaction",
        "the writer reads a transaction with the block decoder, so it draws block_transaction",
    ),
    ("potential_languages", "no rule refers to it"),
    ("signkey_kes", "no rule refers to it"),
];

/// The field paths of recorded values that no agreeing value sets, each under
/// its kind of value, with the reason none does.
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

const LACKS: &str = "pallas lacks a leaf";
const EXTRA: &str = "pallas has an extra leaf";
const DIFFERS: &str = "a leaf differs";

fn enc<T: minicbor::Encode<()>>(x: &T) -> Vec<u8> {
    minicbor::to_vec(x).expect("encode to a vec")
}

/// A value the ledger's reading gives as one leaf, written from the primitive
/// pallas holds.
trait Leaf {
    fn leaf(&self) -> Value;
}

/// The leaf of a primitive, written by minicbor's encoder of that primitive.
fn primitive<T: minicbor::Encode<()>>(x: T) -> Value {
    raw(&enc(&x))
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

fn cb<T: Leaf + ?Sized>(x: &T) -> Value {
    x.leaf()
}

/// A composite value as the bytes pallas encodes for it.
fn encoded<T: minicbor::Encode<()>>(x: &T) -> Value {
    raw(&enc(x))
}

fn raw(bytes: &[u8]) -> Value {
    json!({ "cbor": hex::encode(bytes) })
}

fn opt<T>(x: Option<&T>, f: impl FnOnce(&T) -> Value) -> Value {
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

fn obj(fields: Vec<(&str, Value)>) -> Value {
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

/// A set of composite values, each under its bytes and read field by field.
fn keyed<'a, T: minicbor::Encode<()> + 'a>(
    items: impl IntoIterator<Item = &'a T>,
    f: impl Fn(&T) -> Value,
) -> Value {
    map(items.into_iter().map(|x| (encoded(x), f(x))))
}

/// A map with composite keys, each entry under the bytes of its key with the
/// key and the value read field by field.
fn keyed_map<'a, K: minicbor::Encode<()> + 'a, V: 'a>(
    entries: impl IntoIterator<Item = (&'a K, &'a V)>,
    f: impl Fn(&K) -> Value,
    g: impl Fn(&V) -> Value,
) -> Value {
    map(entries
        .into_iter()
        .map(|(k, v)| (encoded(k), obj(vec![("key", f(k)), ("value", g(v))]))))
}

fn cred(x: &StakeCredential) -> Value {
    match x {
        StakeCredential::AddrKeyhash(h) => tagged("key", vec![("hash", cb(h))]),
        StakeCredential::ScriptHash(h) => tagged("script", vec![("hash", cb(h))]),
    }
}

fn input(x: &d::TransactionInput) -> Value {
    obj(vec![("tx", cb(&x.transaction_id)), ("index", int(x.index))])
}

fn input_set<'a>(xs: impl IntoIterator<Item = &'a d::TransactionInput>) -> Value {
    keyed(xs, input)
}

/// A rational's numerator and denominator in lowest terms.
fn ratio(x: &RationalNumber) -> Value {
    let g = gcd(x.numerator.into(), x.denominator.into()).max(1) as u64;
    obj(vec![
        ("numerator", int(x.numerator / g)),
        ("denominator", int(x.denominator / g)),
    ])
}

fn anchor(x: &d::Anchor) -> Value {
    obj(vec![("url", cb(&x.url)), ("hash", cb(&x.content_hash))])
}

fn action_id(x: &pallas_primitives::conway::GovActionId) -> Value {
    obj(vec![
        ("tx", cb(&x.transaction_id)),
        ("index", int(x.action_index)),
    ])
}

fn previous(x: Option<&d::GovActionId>) -> Value {
    opt(x, |id| action_id(id))
}

fn drep(x: &d::DRep) -> Value {
    match x {
        d::DRep::Key(h) => tagged("key", vec![("hash", cb(h))]),
        d::DRep::Script(h) => tagged("script", vec![("hash", cb(h))]),
        d::DRep::Abstain => tagged("abstain", vec![]),
        d::DRep::NoConfidence => tagged("no_confidence", vec![]),
    }
}

fn relay(x: &Relay) -> Value {
    match x {
        Relay::SingleHostAddr(port, v4, v6) => tagged(
            "addr",
            vec![
                ("port", opt(port.as_ref(), |p| int(p))),
                ("ipv4", opt(v4.as_ref(), cb)),
                ("ipv6", opt(v6.as_ref(), cb)),
            ],
        ),
        Relay::SingleHostName(port, dns) => tagged(
            "name",
            vec![("port", opt(port.as_ref(), |p| int(p))), ("dns", cb(dns))],
        ),
        Relay::MultiHostName(dns) => tagged("multi", vec![("dns", cb(dns))]),
    }
}

fn map_cb<'a, K: Leaf + 'a, V: Leaf + 'a>(
    x: Option<impl IntoIterator<Item = (&'a K, &'a V)>>,
) -> Value {
    match x {
        None => map([]),
        Some(it) => map(it.into_iter().map(|(k, v)| (cb(k), cb(v)))),
    }
}

/// The decimal digits of a big endian unsigned magnitude.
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

/// The decimal digits of the negative integer `-1 - n` for a big endian
/// magnitude `n`.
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

fn native(x: &d::NativeScript) -> Value {
    use d::NativeScript as S;
    let all = |xs: &[S]| Value::Array(xs.iter().map(native).collect());
    match x {
        S::ScriptPubkey(h) => tagged("sig", vec![("hash", cb(h))]),
        S::ScriptAll(xs) => tagged("all", vec![("scripts", all(xs))]),
        S::ScriptAny(xs) => tagged("any", vec![("scripts", all(xs))]),
        S::ScriptNOfK(m, xs) => tagged(
            "m_of",
            vec![("m", json!(m.to_string())), ("scripts", all(xs))],
        ),
        S::InvalidBefore(s) => tagged("start", vec![("slot", cb(s))]),
        S::InvalidHereafter(s) => tagged("expire", vec![("slot", cb(s))]),
        S::ScriptRequireGuard(c) => tagged("guard", vec![("cred", cred(c))]),
    }
}

fn native_script(x: &d::NativeScript) -> Value {
    tagged("native", vec![("script", native(x))])
}

fn plutus<const V: usize>(x: &d::PlutusScript<V>) -> Value {
    tagged(
        &format!("plutus_v{V}"),
        vec![("bytes", json!(hex::encode(x.0.as_slice())))],
    )
}

fn plutus_hash<const V: usize>(x: &d::PlutusScript<V>) -> Value {
    cb(&Hasher::<224>::hash_tagged(x.0.as_slice(), V as u8))
}

fn script_ref(x: &d::ScriptRef) -> Value {
    match x {
        d::ScriptRef::NativeScript(s) => native_script(s),
        d::ScriptRef::PlutusV1Script(s) => plutus(s),
        d::ScriptRef::PlutusV2Script(s) => plutus(s),
        d::ScriptRef::PlutusV3Script(s) => plutus(s),
        d::ScriptRef::PlutusV4Script(s) => plutus(s),
    }
}

fn assets<A: Leaf>(m: &d::Multiasset<A>) -> Value {
    map(m
        .iter()
        .map(|(p, names)| (cb(p), map_cb(Some(names.iter())))))
}

fn output(x: &d::TransactionOutput) -> Value {
    use pallas_primitives::{alonzo, conway};
    match x {
        d::TransactionOutput::Legacy(o) => {
            let (coin, multi) = match &o.amount {
                alonzo::Value::Coin(c) => (cb(c), map([])),
                alonzo::Value::Multiasset(c, m) => (cb(c), assets(m)),
            };
            obj(vec![
                ("address", cb(&o.address)),
                ("coin", coin),
                ("assets", multi),
                (
                    "datum",
                    opt(o.datum_hash.as_ref(), |h| {
                        tagged("hash", vec![("hash", cb(h))])
                    }),
                ),
                ("script", Value::Null),
            ])
        }
        d::TransactionOutput::PostAlonzo(o) => {
            let (coin, multi) = match &*o.value {
                conway::Value::Coin(c) => (cb(c), map([])),
                conway::Value::Multiasset(c, m) => (cb(c), assets(m)),
            };
            let datum = opt(o.datum_option.as_ref(), |x| match &**x {
                d::DatumOption::Hash(h) => tagged("hash", vec![("hash", cb(h))]),
                d::DatumOption::Data(w) => tagged("inline", vec![("data", data(&w.0))]),
            });
            obj(vec![
                ("address", cb(&o.address)),
                ("coin", coin),
                ("assets", multi),
                ("datum", datum),
                ("script", opt(o.script_ref.as_ref(), |s| script_ref(&s.0))),
            ])
        }
    }
}

fn cert(x: &d::Certificate) -> Value {
    match x {
        d::Certificate::PoolRegistration {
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
                ("operator", cb(operator)),
                ("vrf", cb(vrf_keyhash)),
                (
                    "bls",
                    opt(bls_key.as_ref(), |k| {
                        nullable(k, |k| {
                            obj(vec![
                                ("key", cb(&k.bls_pubkey)),
                                ("proof", cb(&k.bls_possession_proof)),
                            ])
                        })
                    }),
                ),
                ("pledge", cb(pledge)),
                ("cost", cb(cost)),
                ("margin", ratio(margin)),
                ("account", cb(reward_account)),
                ("owners", set(pool_owners.iter().map(cb))),
                ("relays", Value::Array(relays.iter().map(relay).collect())),
                (
                    "metadata",
                    opt(pool_metadata.as_ref(), |m| {
                        obj(vec![("url", cb(&m.url)), ("hash", cb(&m.hash))])
                    }),
                ),
            ],
        ),
        d::Certificate::PoolRetirement(pool, epoch) => tagged(
            "pool_retire",
            vec![("pool", cb(pool)), ("epoch", cb(epoch))],
        ),
        d::Certificate::Reg(c, coin) => {
            tagged("reg", vec![("cred", cred(c)), ("deposit", cb(coin))])
        }
        d::Certificate::UnReg(c, coin) => {
            tagged("unreg", vec![("cred", cred(c)), ("refund", cb(coin))])
        }
        d::Certificate::StakeDelegation(c, pool) => delegation(c, Some(pool), None, None),
        d::Certificate::VoteDeleg(c, to) => delegation(c, None, Some(to), None),
        d::Certificate::StakeVoteDeleg(c, pool, to) => delegation(c, Some(pool), Some(to), None),
        d::Certificate::StakeRegDeleg(c, pool, coin) => delegation(c, Some(pool), None, Some(coin)),
        d::Certificate::VoteRegDeleg(c, to, coin) => delegation(c, None, Some(to), Some(coin)),
        d::Certificate::StakeVoteRegDeleg(c, pool, to, coin) => {
            delegation(c, Some(pool), Some(to), Some(coin))
        }
        d::Certificate::AuthCommitteeHot(cold, hot) => tagged(
            "auth_committee_hot",
            vec![("cold", cred(cold)), ("hot", cred(hot))],
        ),
        d::Certificate::ResignCommitteeCold(cold, a) => tagged(
            "resign_committee_cold",
            vec![("cold", cred(cold)), ("anchor", opt(a.as_ref(), anchor))],
        ),
        d::Certificate::RegDRepCert(c, coin, a) => tagged(
            "reg_drep",
            vec![
                ("cred", cred(c)),
                ("deposit", cb(coin)),
                ("anchor", opt(a.as_ref(), anchor)),
            ],
        ),
        d::Certificate::UnRegDRepCert(c, coin) => {
            tagged("unreg_drep", vec![("cred", cred(c)), ("refund", cb(coin))])
        }
        d::Certificate::UpdateDRepCert(c, a) => tagged(
            "update_drep",
            vec![("cred", cred(c)), ("anchor", opt(a.as_ref(), anchor))],
        ),
    }
}

/// A delegation certificate, a registering one when it has a deposit.
fn delegation(
    c: &StakeCredential,
    pool: Option<&d::PoolKeyhash>,
    to: Option<&d::DRep>,
    deposit: Option<&d::Coin>,
) -> Value {
    let mut fields = vec![
        ("cred", cred(c)),
        ("pool", opt(pool, cb)),
        ("drep", opt(to, drep)),
    ];
    match deposit {
        Some(coin) => {
            fields.push(("deposit", cb(coin)));
            tagged("reg_deleg", fields)
        }
        None => tagged("deleg", fields),
    }
}

/// The ledger's Plutus data of an integer.
fn data_int(x: impl ToString) -> Value {
    tagged("int", vec![("v", int(x))])
}

fn data_list(items: impl IntoIterator<Item = Value>) -> Value {
    tagged(
        "list",
        vec![("items", Value::Array(items.into_iter().collect()))],
    )
}

/// The ledger's Plutus data of a rational, its numerator and denominator in
/// lowest terms.
fn data_ratio(x: &RationalNumber) -> Value {
    let g = gcd(x.numerator.into(), x.denominator.into()).max(1) as u64;
    data_list([data_int(x.numerator / g), data_int(x.denominator / g)])
}

/// The ledger's Plutus data of an optional value that may be set to nothing.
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

/// The parameters an update sets, each under its name in the ledger's
/// parameter list with the ledger's Plutus data of its value.
fn ppu(u: &d::ProtocolParamUpdate) -> Value {
    let d::ProtocolParamUpdate {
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
    obj(fields)
}

fn action(x: &d::GovAction) -> Value {
    match x {
        d::GovAction::ParameterChange(prev, update, policy) => tagged(
            "parameter_change",
            vec![
                ("prev", previous(prev.as_ref())),
                ("update", ppu(update)),
                ("policy", opt(policy.as_ref(), cb)),
            ],
        ),
        d::GovAction::HardForkInitiation(prev, version) => tagged(
            "hard_fork",
            vec![
                ("prev", previous(prev.as_ref())),
                ("major", cb(&version.0)),
                ("minor", int(version.1)),
            ],
        ),
        d::GovAction::TreasuryWithdrawals(ws, policy) => tagged(
            "treasury_withdrawals",
            vec![
                ("withdrawals", map_cb(Some(ws.iter()))),
                ("policy", opt(policy.as_ref(), cb)),
            ],
        ),
        d::GovAction::NoConfidence(prev) => {
            tagged("no_confidence", vec![("prev", previous(prev.as_ref()))])
        }
        d::GovAction::UpdateCommittee(prev, remove, add, threshold) => tagged(
            "update_committee",
            vec![
                ("prev", previous(prev.as_ref())),
                ("remove", keyed(remove.iter(), cred)),
                ("add", keyed_map(add.iter(), cred, cb)),
                ("threshold", ratio(threshold)),
            ],
        ),
        d::GovAction::NewConstitution(prev, constitution) => tagged(
            "new_constitution",
            vec![
                ("prev", previous(prev.as_ref())),
                ("anchor", anchor(&constitution.anchor)),
                ("policy", opt(constitution.guardrail_script.as_ref(), cb)),
            ],
        ),
        d::GovAction::Information => tagged("info", vec![]),
    }
}

fn proposal(x: &d::ProposalProcedure) -> Value {
    obj(vec![
        ("deposit", cb(&x.deposit)),
        ("account", cb(&x.reward_account)),
        ("action", action(&x.gov_action)),
        ("anchor", anchor(&x.anchor)),
    ])
}

fn voter(x: &d::Voter) -> Value {
    let (tag, c) = match x {
        d::Voter::ConstitutionalCommitteeKey(h) => ("committee", StakeCredential::AddrKeyhash(*h)),
        d::Voter::ConstitutionalCommitteeScript(h) => {
            ("committee", StakeCredential::ScriptHash(*h))
        }
        d::Voter::DRepKey(h) => ("drep", StakeCredential::AddrKeyhash(*h)),
        d::Voter::DRepScript(h) => ("drep", StakeCredential::ScriptHash(*h)),
        d::Voter::StakePoolKey(h) => return tagged("pool", vec![("hash", cb(h))]),
    };
    tagged(tag, vec![("cred", cred(&c))])
}

fn vote(x: &d::VotingProcedure) -> Value {
    let v = match x.vote {
        d::Vote::No => "no",
        d::Vote::Yes => "yes",
        d::Vote::Abstain => "abstain",
    };
    obj(vec![
        ("vote", json!(v)),
        ("anchor", opt(x.anchor.as_ref(), anchor)),
    ])
}

fn votes(x: Option<&d::VotingProcedures>) -> Value {
    match x {
        None => map([]),
        Some(m) => keyed_map(m.iter(), voter, |vs| keyed_map(vs.iter(), action_id, vote)),
    }
}

fn guards(x: Option<&d::Guards>) -> Value {
    match x {
        None => oset([]),
        Some(d::Guards::AddrKeyhashes(hs)) => {
            oset(hs.iter().map(|h| cred(&StakeCredential::AddrKeyhash(*h))))
        }
        Some(d::Guards::Credentials(cs)) => oset(cs.iter().map(cred)),
    }
}

fn top_guards(x: Option<&d::RequiredTopLevelGuards>) -> Value {
    match x {
        None => map([]),
        Some(m) => keyed_map(m.iter(), cred, |v| nullable(v, data)),
    }
}

fn interval(x: &d::AccountBalanceInterval) -> Value {
    use d::AccountBalanceInterval as I;
    match x {
        I::LowerBound(l) => tagged("lower", vec![("lower", cb(l))]),
        I::UpperBound(u) => tagged("upper", vec![("upper", cb(u))]),
        I::Bounded(l, u) => tagged("both", vec![("lower", cb(l)), ("upper", cb(u))]),
        I::Exact(c) => tagged("exact", vec![("coin", cb(c))]),
    }
}

fn intervals(x: Option<&d::AccountBalanceIntervals>) -> Value {
    map(x
        .into_iter()
        .flatten()
        .map(|(account, i)| (cb(account), interval(i))))
}

fn donation(x: Option<&d::PositiveCoin>) -> Value {
    cb(&x.map(|coin| u64::from(**coin)).unwrap_or(0))
}

/// The fields a top level body and a sub transaction body both hold, by the
/// ledger reading's names.
fn shared<'a>(
    inputs: &[d::TransactionInput],
    reference_inputs: Option<&d::NonEmptySet<d::TransactionInput>>,
    outputs: &[d::TransactionOutput<'a>],
    certs: Option<&d::NonEmptySet<d::Certificate>>,
    withdrawals: Option<&d::Withdrawals>,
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
            oset(certs.map(|x| &x[..]).unwrap_or(&[]).iter().map(cert)),
        ),
        ("withdrawals", map_cb(withdrawals.map(|w| w.iter()))),
        ("ttl", opt(ttl.as_ref(), cb)),
        ("start", opt(start.as_ref(), cb)),
    ]
}

fn proposals(x: Option<&d::NonEmptySet<d::ProposalProcedure>>) -> Value {
    oset(x.map(|x| &x[..]).unwrap_or(&[]).iter().map(proposal))
}

fn mint(x: Option<&d::Mint>) -> Value {
    x.map(assets).unwrap_or_else(|| map([]))
}

fn body(b: &d::TransactionBody) -> Value {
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
        ("fee", cb(&b.fee)),
        (
            "collateral",
            input_set(b.collateral.iter().flat_map(|x| x.iter())),
        ),
        (
            "collateral_return",
            opt(b.collateral_return.as_ref(), output),
        ),
        ("total_collateral", opt(b.total_collateral.as_ref(), cb)),
        ("guards", guards(b.guards.as_ref())),
        ("mint", mint(b.mint.as_ref())),
        ("script_data_hash", opt(b.script_data_hash.as_ref(), cb)),
        ("aux_hash", opt(b.auxiliary_data_hash.as_ref(), cb)),
        ("network", opt(b.network_id.as_ref(), cb)),
        ("votes", votes(b.voting_procedures.as_ref())),
        ("proposals", proposals(b.proposal_procedures.as_ref())),
        ("treasury", opt(b.treasury_value.as_ref(), cb)),
        ("donation", donation(b.donation.as_ref())),
        (
            "sub_txs",
            omap(subs.iter().map(|s| {
                (
                    cb(&Hasher::<256>::hash(s.sub_transaction_body.raw_cbor())),
                    sub_tx(s),
                )
            })),
        ),
        (
            "top_guards",
            top_guards(b.required_top_level_guards.as_ref()),
        ),
        (
            "deposits",
            map_cb(b.direct_deposits.as_ref().map(|x| x.iter())),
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
    obj(f)
}

fn sub_body(b: &d::SubTransactionBody) -> Value {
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
        ("script_data_hash", opt(b.script_data_hash.as_ref(), cb)),
        ("aux_hash", opt(b.auxiliary_data_hash.as_ref(), cb)),
        ("network", opt(b.network_id.as_ref(), cb)),
        ("votes", votes(b.voting_procedures.as_ref())),
        ("proposals", proposals(b.proposal_procedures.as_ref())),
        ("treasury", opt(b.treasury_value.as_ref(), cb)),
        ("donation", donation(b.donation.as_ref())),
        (
            "top_guards",
            top_guards(b.required_top_level_guards.as_ref()),
        ),
        (
            "deposits",
            map_cb(b.direct_deposits.as_ref().map(|x| x.iter())),
        ),
        (
            "balance_intervals",
            intervals(b.account_balance_intervals.as_ref()),
        ),
    ]);
    obj(f)
}

fn wits(w: &d::WitnessSet) -> Value {
    let mut scripts = Vec::new();
    for s in w.native_script.as_ref().map(|x| &x[..]).unwrap_or(&[]) {
        scripts.push((
            cb(&Hasher::<224>::hash_tagged(s.raw_cbor(), 0)),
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
            obj(vec![
                ("data", data(&v.data)),
                (
                    "units",
                    obj(vec![
                        ("mem", int(v.ex_units.mem)),
                        ("steps", int(v.ex_units.steps)),
                    ]),
                ),
            ])
        }),
    };
    let vkeys = keyed(w.vkeywitness.iter().flat_map(|x| x.iter()), |x| {
        obj(vec![("vkey", cb(&x.vkey)), ("sig", cb(&x.signature))])
    });
    let boots = keyed(w.bootstrap_witness.iter().flat_map(|x| x.iter()), |x| {
        obj(vec![
            ("key", cb(&x.public_key)),
            ("sig", cb(&x.signature)),
            ("chain_code", cb(&x.chain_code)),
            ("attributes", cb(&x.attributes)),
        ])
    });
    obj(vec![
        ("vkeys", vkeys),
        ("boots", boots),
        ("scripts", map(scripts)),
        (
            "datums",
            map(datums
                .iter()
                .map(|x| (cb(&Hasher::<256>::hash(x.raw_cbor())), data(x)))),
        ),
        ("redeemers", redeemers),
    ])
}

fn redeemer_key(x: &d::RedeemersKey) -> Value {
    let tag = match x.tag {
        d::RedeemerTag::Spend => "spend",
        d::RedeemerTag::Mint => "mint",
        d::RedeemerTag::Cert => "cert",
        d::RedeemerTag::Reward => "reward",
        d::RedeemerTag::Vote => "vote",
        d::RedeemerTag::Propose => "propose",
        d::RedeemerTag::Guarding => "guard",
    };
    obj(vec![("tag", json!(tag)), ("index", int(x.index))])
}

/// A metadata value, a list or a map by its items and any other value whole.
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

fn metadata(m: Option<&d::Metadata>) -> Value {
    map(m.into_iter().flatten().map(|(k, v)| (cb(k), metadatum(v))))
}

/// A native script as an auxiliary data field holds it, with or without its
/// original bytes.
trait AsNative {
    fn native(&self) -> &d::NativeScript;
}

impl AsNative for d::NativeScript {
    fn native(&self) -> &d::NativeScript {
        self
    }
}

impl AsNative for KeepRaw<'_, d::NativeScript> {
    fn native(&self) -> &d::NativeScript {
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

fn aux(a: &d::AuxiliaryData) -> Value {
    let (md, ns, ps) = match a {
        d::AuxiliaryData::Shelley(md) => (
            metadata(Some(md)),
            natives::<d::NativeScript>(None),
            map([]),
        ),
        d::AuxiliaryData::ShelleyMa(x) => (
            metadata(Some(&x.transaction_metadata)),
            natives(x.auxiliary_scripts.as_ref()),
            map([]),
        ),
        d::AuxiliaryData::PostAlonzo(x) => {
            fn lang<const V: usize>(
                xs: Option<&Vec<d::PlutusScript<V>>>,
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
                lang(x.plutus_v1_scripts.as_ref()),
                lang(x.plutus_v2_scripts.as_ref()),
                lang(x.plutus_v3_scripts.as_ref()),
                lang(x.plutus_v4_scripts.as_ref()),
            ];
            (
                metadata(x.metadata.as_ref()),
                natives(x.native_scripts.as_ref()),
                map(ps.into_iter().flatten()),
            )
        }
    };
    obj(vec![("metadata", md), ("native", ns), ("plutus", ps)])
}

fn sub_tx(s: &d::SubTransaction) -> Value {
    obj(vec![
        ("body", sub_body(&s.sub_transaction_body)),
        ("wits", wits(&s.transaction_witness_set)),
        ("aux", nullable(&s.auxiliary_data, |a| aux(a))),
    ])
}

fn tx(
    b: &KeepRaw<d::TransactionBody>,
    w: &d::WitnessSet,
    valid: bool,
    a: &Nullable<KeepRaw<d::AuxiliaryData>>,
) -> Value {
    obj(vec![
        ("id", cb(&Hasher::<256>::hash(b.raw_cbor()))),
        ("body", body(b)),
        ("wits", wits(w)),
        ("valid", json!(valid)),
        ("aux", nullable(a, |a| aux(a))),
    ])
}

fn vrf(x: &VrfCert) -> [(&'static str, Value); 2] {
    let VrfCert(output, proof) = x;
    [("vrf_output", cb(output)), ("vrf_proof", cb(proof))]
}

/// The ledger's leader value of a header body, pallas's leader output read as a big endian natural.
fn leader_value(x: &d::HeaderBody) -> Value {
    encoded(&BigInt::BigUInt(x.leader_vrf_output().into()))
}

/// The ledger's nonce value of a header body, the Blake2b hash of pallas's nonce output.
fn nonce_value(x: &d::HeaderBody) -> Value {
    encoded(&Nonce {
        variant: NonceVariant::Nonce,
        hash: Some(Hasher::<256>::hash(&x.nonce_vrf_output())),
    })
}

fn ocert(x: &d::OperationalCert) -> [(&'static str, Value); 4] {
    let d::OperationalCert {
        operational_cert_hot_vkey,
        operational_cert_sequence_number,
        operational_cert_kes_period,
        operational_cert_sigma,
    } = x;
    [
        ("ocert_hot_vk", cb(operational_cert_hot_vkey)),
        ("ocert_n", cb(operational_cert_sequence_number)),
        ("ocert_kes_period", cb(operational_cert_kes_period)),
        ("ocert_sigma", cb(operational_cert_sigma)),
    ]
}

fn header_body(x: &d::HeaderBody) -> Vec<(&'static str, Value)> {
    let values = [
        ("leader_value", leader_value(x)),
        ("nonce_value", nonce_value(x)),
    ];
    let d::HeaderBody {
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
        ("block_no", cb(block_number)),
        ("slot", cb(slot)),
        ("prev", cb(prev_hash)),
        ("issuer_vk", cb(issuer_vkey)),
        ("vrf_vk", cb(vrf_vkey)),
    ]
    .into_iter()
    .chain(vrf(vrf_result))
    .chain([
        ("body_size", cb(block_body_size)),
        ("body_hash", cb(block_body_hash)),
    ])
    .chain(ocert(operational_cert))
    .chain([
        (
            "version",
            obj(vec![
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
                obj(vec![("hash", cb(&a.eb_hash)), ("size", int(a.eb_size))])
            }),
        ),
    ])
    .chain(values)
    .collect()
}

fn header(x: &KeepRaw<d::Header>) -> Value {
    let d::Header {
        header_body: body,
        body_signature,
    } = &**x;
    let mut fields = header_body(body);
    fields.push(("sig", cb(body_signature)));
    obj(fields)
}

fn block(b: &d::Block) -> Value {
    let header = header(&b.header);
    let txs = b
        .block_body
        .transactions
        .iter()
        .map(|t| {
            tx(
                &t.transaction_body,
                &t.transaction_witness_set,
                t.success,
                &t.auxiliary_data,
            )
        })
        .collect();
    obj(vec![
        ("header", header),
        ("txs", Value::Array(txs)),
        (
            "leios_cert",
            nullable(&b.block_body.leios_certificate, |c| {
                obj(vec![
                    ("signers", cb(&c.signers)),
                    ("signature", cb(&c.signature)),
                ])
            }),
        ),
        ("peras_cert", nullable(&b.block_body.peras_certificate, cb)),
    ])
}

/// A value as pallas reads it, the bytes pallas encodes it to and the number
/// of bytes after it.
type Reading = Result<(Value, Vec<u8>, usize), String>;

/// Reads the first item of `bytes` and counts the bytes after it.
fn item<'b, T: minicbor::Decode<'b, ()>>(bytes: &'b [u8]) -> Result<(T, usize), String> {
    let mut decoder = minicbor::Decoder::new(bytes);
    let value = decoder.decode().map_err(|e| e.to_string())?;
    Ok((value, bytes.len() - decoder.position()))
}

fn read_tx(bytes: &[u8]) -> Reading {
    let (t, leftover): (d::BlockTransaction, _) = item(bytes)?;
    let dump = tx(
        &t.transaction_body,
        &t.transaction_witness_set,
        t.success,
        &t.auxiliary_data,
    );
    Ok((dump, enc(&t), leftover))
}

fn read_body(bytes: &[u8]) -> Reading {
    let (b, leftover): (d::TransactionBody, _) = item(bytes)?;
    let mut dump = body(&b);
    dump["id"] = cb(&Hasher::<256>::hash(&bytes[..bytes.len() - leftover]));
    Ok((dump, enc(&b), leftover))
}

fn read_wits(bytes: &[u8]) -> Reading {
    let (w, leftover): (d::WitnessSet, _) = item(bytes)?;
    Ok((wits(&w), enc(&w), leftover))
}

fn read_ppu(bytes: &[u8]) -> Reading {
    let (u, leftover): (d::ProtocolParamUpdate, _) = item(bytes)?;
    Ok((ppu(&u), enc(&u), leftover))
}

fn read_block(bytes: &[u8]) -> Reading {
    let (b, leftover): (d::Block, _) = item(bytes)?;
    Ok((block(&b), enc(&b), leftover))
}

fn read_header(bytes: &[u8]) -> Reading {
    let (h, leftover): (KeepRaw<d::Header>, _) = item(bytes)?;
    Ok((header(&h), enc(&*h), leftover))
}

fn read_header_body(bytes: &[u8]) -> Reading {
    let (b, leftover): (d::HeaderBody, _) = item(bytes)?;
    Ok((obj(header_body(&b)), enc(&b), leftover))
}

fn read_eb(bytes: &[u8]) -> Reading {
    let (e, leftover): (d::EndorserBlock, _) = item(bytes)?;
    let dump = omap(e.iter().map(|(h, n)| (cb(h), cb(n))));
    Ok((dump, enc(&e), leftover))
}

fn reader(kind: &str) -> fn(&[u8]) -> Reading {
    match kind {
        "tx" => read_tx,
        "body" => read_body,
        "wits" => read_wits,
        "ppu" => read_ppu,
        "block" => read_block,
        "header" => read_header,
        "header_body" => read_header_body,
        "eb" => read_eb,
        k => panic!("the records declare class {k}, which this layer has no reader for"),
    }
}

/// How a value's own encoding by pallas reads back.
#[derive(Debug, PartialEq)]
enum Reencoding {
    Same,
    Refused(String),
    Differs(String),
}

/// A reading of one value: its normal form, the paths of the duplicates it
/// holds, how its encoding reads back and the number of bytes after it.
#[derive(Debug, PartialEq)]
struct Decoded {
    value: Normal,
    duplicates: Vec<String>,
    reencoding: Reencoding,
    leftover: usize,
}

impl Decoded {
    /// The ledger's reading of a value, as its records write it, with no
    /// bytes after it.
    fn of_ledger(dump: &Value) -> Decoded {
        Decoded {
            value: normal(dump, "", &mut Vec::new()),
            duplicates: Vec::new(),
            reencoding: Reencoding::Same,
            leftover: 0,
        }
    }
}

/// Reads `bytes` as a value of `kind` with pallas and reads its encoding back.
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

/// Pallas's reading of the value a recorded change was made to.
#[derive(Debug, PartialEq)]
enum Base {
    Reads,
    Refuses(String),
    Unrecorded,
}

/// A refusal by pallas, with its reading of the value the change was made to.
#[derive(Debug, PartialEq)]
struct Refusal {
    error: String,
    base: Base,
}

/// The bytes of one record, the kind of value they are read as and the bytes
/// of the value the record's change was made to.
struct Encoded {
    kind: String,
    bytes: Vec<u8>,
    base: Option<Vec<u8>>,
}

/// Pallas's reading of one record, a refusal with its reading of the
/// record's base.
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

/// Whether pallas refuses for the reference's reason, which holds when it
/// reads the value the change was made to.
fn same_reason(_: &str, refusal: &Refusal) -> bool {
    refusal.base == Base::Reads
}

/// The kind of value a record holds.
fn value_kind(row: &Row) -> String {
    let key = Key {
        class: row.class.clone(),
        axis: WholeInput,
    };
    key.value_kind().to_owned()
}

/// Pallas's decoding of Dijkstra values.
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

    fn allowance(&self, _row: &Row, key: &Key<WholeInput>) -> Option<Allowance<Decoded, Refusal>> {
        differences::LIST
            .iter()
            .find(|(class, _)| *class == key.class)
            .map(|(_, a)| Allowance {
                allowed: a.allowed,
                shown: a.shown,
            })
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

/// A value in the form two readings share exactly when they read the same
/// value.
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

/// A CBOR reader that ignores the encoding choices that leave the value
/// unchanged.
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

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The value of a tagged item, with set tags dropped, bignums as integers and
/// rationals reduced.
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
                    let g = gcd(n.unsigned_abs(), d.unsigned_abs()).max(1) as i128;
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

/// The normal form of a reading, recording the path of each duplicate a set or
/// map removes.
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

/// The value without its transaction ids, which name the bytes rather than the
/// value.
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

/// The leaves of two normal forms that agree, and the paths and values of those
/// that differ.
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

/// The path segment naming a map key or set element: a small integer by its
/// value, anything else by a short hash.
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

/// The first leaf, in path order, at which pallas's value differs from the ledger's.
fn first_difference(ledger: &Normal, pallas: &Normal) -> Option<(&'static str, String, String)> {
    let mut diff = Diff::default();
    compare(Some(ledger), Some(pallas), "", &mut diff);
    diff.differ.into_iter().next()
}

/// A value's class with the ledger's and pallas's readings of it, or why pallas has none.
type ClassReadings<'a> = (&'a str, Result<(Decoded, Decoded), String>);

/// The failure lines naming, for each class, where pallas's reading of the
/// values whose readings disagree differs from the ledger's, with the number
/// of values.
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

/// The ledger's reading and pallas's reading of each row whose values disagree.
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

/// One line naming where pallas's answer for a row differs from the ledger's.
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
        (_, Answer::Panics(m)) => format!("{at}: pallas panics: {m}"),
        (Reference::Refuses(r), Answer::Accepts(_)) => {
            let r: String = r.chars().take(160).collect();
            format!("{at}: the ledger refuses ({r}) and pallas accepts")
        }
    }
}

/// The rule names of a CDDL text, generic rules by the name before their
/// parameters.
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

/// The failures of a rule credit, against the rules `defs.cddl` defines and the
/// ones listed as uncredited, in a run of every kind.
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

/// A record's reading without the fields of the known differences of its kind.
fn masked(kind: &str, dump: &Value) -> Value {
    let mut dump = dump.clone();
    for known in differences::KNOWN.iter().filter(|k| k.kind == kind) {
        let (parent, field) = known.path.rsplit_once('.').unwrap_or(("", known.path));
        let mut fields = parent.split('.').filter(|s| !s.is_empty());
        let record = fields.try_fold(&mut dump, |v, f| v.get_mut(f));
        if let Some(Value::Object(record)) = record {
            record.remove(field);
        }
    }
    dump
}

/// The value at a field path of a reading.
fn at<'v>(path: &str, dump: &'v Value) -> Option<&'v Value> {
    path.split('.')
        .filter(|s| !s.is_empty())
        .try_fold(dump, |v, f| v.get(f))
}

/// Whether two readings differ at a field path.
fn shows(path: &str, ledger: &Value, pallas: &Value) -> bool {
    let read = |dump| at(path, dump).map(|v| normal(v, path, &mut Vec::new()));
    read(ledger) != read(pallas)
}

/// The failure lines naming each known difference the readings no longer show.
fn stale_differences(known: &[KnownDifference], shown: &BTreeSet<(&str, &str)>) -> Vec<String> {
    known
        .iter()
        .filter(|k| !shown.contains(&(k.kind, k.path)))
        .map(|k| {
            format!(
                "{} {} no longer differs, so it leaves KNOWN: {} ({})",
                k.kind, k.path, k.reason, k.owner
            )
        })
        .collect()
}

/// Whether a value in a reading holds something, so neither nothing nor an
/// empty collection.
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

/// The tags of Plutus data, metadata and native scripts, whose fields are
/// credited by the rules of `defs.cddl` since they nest to any depth.
const NESTING: &[&str] = &[
    "int", "bytes", "list", "map", "constr", "all", "any", "m_of",
];

/// Adds the field paths under a value of a reading at a path.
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

/// Each field path of a reading, with whether a value at it is set.
fn field_paths(dump: &Value) -> BTreeMap<String, bool> {
    let mut out = BTreeMap::new();
    add_fields(dump, "", &mut out);
    out
}

/// The failures of a field credit, against the fields the records hold and the
/// ones listed as unexercised, in a run of every kind.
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

fn run() {
    let cddl = read("pallas-primitives/src/dijkstra/defs.cddl");
    let pin = cddl_pin(&cddl).expect("defs.cddl names no ledger commit");
    let dir = root().join("test_data/ledger-records").join(pin);
    let records = Records::read_dir(&dir, Layer::Decode).unwrap_or_else(|e| panic!("{e}"));
    let kinds = kinds_from_env();
    let judged = comparison::compare(&Arc::new(Decoding), &records, &kinds);
    let mut examples = BTreeMap::new();
    let mut credit = BTreeMap::new();
    let mut fields = BTreeSet::new();
    let mut exercised = BTreeSet::new();
    let mut shown = BTreeSet::new();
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
            for known in differences::KNOWN.iter().filter(|k| k.kind == kind) {
                if shown.contains(&(known.kind, known.path)) {
                    continue;
                }
                let read = catch(AssertUnwindSafe(|| reader(&kind)(&j.row.input)));
                if let Ok(Ok((pallas, _, _))) = read
                    && shows(known.path, &accepted.dump, &pallas)
                {
                    shown.insert((known.kind, known.path));
                }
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
        failures.extend(stale_differences(differences::KNOWN, &shown));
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

/// The ledger's reading of a recorded value and pallas's reading of another.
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
fn a_known_difference_is_dropped_from_both_readings() {
    let header = json!({ "sig": { "cbor": "01" }, "hash": { "cbor": "02" } });
    let signed = json!({ "sig": { "cbor": "01" } });
    assert_eq!(masked("header", &header), signed);
    assert_eq!(masked("header_body", &header), header);
    assert_eq!(
        masked("block", &json!({ "header": header, "txs": [] })),
        json!({ "header": signed, "txs": [] })
    );
}

#[test]
fn a_known_difference_shows_where_the_readings_differ_at_its_path() {
    let ledger = json!({ "header": { "hash": { "cbor": "4100" } } });
    let same = json!({ "header": { "hash": { "cbor": "5f4100ff" } } });
    let lacking = json!({ "header": {} });
    assert!(!shows(".header.hash", &ledger, &same));
    assert!(shows(".header.hash", &ledger, &lacking));
}

#[test]
fn a_known_difference_that_no_longer_shows_fails() {
    let known = [KnownDifference {
        kind: "header",
        path: ".hash",
        reason: "a reason",
        owner: Owner::Defect { defect: "a defect" },
    }];
    assert_eq!(
        stale_differences(&known, &BTreeSet::from([("header", ".hash")])),
        Vec::<String>::new()
    );
    assert_eq!(
        stale_differences(&known, &BTreeSet::new()),
        ["header .hash no longer differs, so it leaves KNOWN: a reason (defect: a defect)"]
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
