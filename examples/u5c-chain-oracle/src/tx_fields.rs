//! The fields u5c serves for a sub transaction, read once from the bytes its block writes and once from u5c, as JSON values named by their u5c field.

use std::collections::BTreeMap;

use pallas_codec::minicbor::Decoder;
use pallas_codec::minicbor::data::Type;
use pallas_crypto::hash::Hasher;
use pallas_utxorpc::v1::spec::cardano as u5c;
use serde_json::{Value, json};

use crate::block_bytes::{Transaction, item};
use crate::coverage::{byte_string, each_item, end_indefinite, skip_tags};
use crate::values::{Token, integer, small, u5c_credential, u5c_datum};

/// The sub transaction body keys the Dijkstra CDDL defines, less votes and proposals.
pub const BODY_KEYS: [u64; 17] = [0, 1, 3, 4, 5, 7, 8, 9, 11, 14, 15, 18, 21, 22, 24, 25, 26];

/// The witness set keys the Dijkstra CDDL defines, less bootstrap witnesses.
pub const WITNESS_KEYS: [u64; 8] = [0, 1, 3, 4, 5, 6, 7, 8];

/// The fields u5c serves for a sub transaction, each as a JSON value.
pub struct Fields {
    pub inputs: Value,
    pub outputs: Value,
    pub certificates: Value,
    pub withdrawals: Value,
    pub mint: Value,
    pub reference_inputs: Value,
    pub vkey_witnesses: Value,
    pub scripts: Value,
    pub plutus_datums: Value,
    pub bootstrap_witnesses: Value,
    pub validity: Value,
    pub auxiliary: Value,
    pub proposals: Value,
    pub votes: Value,
    pub guards: Value,
    pub required_top_level_guards: Value,
    pub direct_deposits: Value,
    pub account_balance_intervals: Value,
    pub network_id: Value,
    pub treasury_value: Value,
    pub treasury_donation: Value,
}

impl Fields {
    /// Each field beside its name.
    pub fn named(self) -> [(&'static str, Value); 21] {
        let Self {
            inputs,
            outputs,
            certificates,
            withdrawals,
            mint,
            reference_inputs,
            vkey_witnesses,
            scripts,
            plutus_datums,
            bootstrap_witnesses,
            validity,
            auxiliary,
            proposals,
            votes,
            guards,
            required_top_level_guards,
            direct_deposits,
            account_balance_intervals,
            network_id,
            treasury_value,
            treasury_donation,
        } = self;
        [
            ("inputs", inputs),
            ("outputs", outputs),
            ("certificates", certificates),
            ("withdrawals", withdrawals),
            ("mint", mint),
            ("reference_inputs", reference_inputs),
            ("vkey_witnesses", vkey_witnesses),
            ("scripts", scripts),
            ("plutus_datums", plutus_datums),
            ("bootstrap_witnesses", bootstrap_witnesses),
            ("validity", validity),
            ("auxiliary", auxiliary),
            ("proposals", proposals),
            ("votes", votes),
            ("guards", guards),
            ("required_top_level_guards", required_top_level_guards),
            ("direct_deposits", direct_deposits),
            ("account_balance_intervals", account_balance_intervals),
            ("network_id", network_id),
            ("treasury_value", treasury_value),
            ("treasury_donation", treasury_donation),
        ]
    }
}

/// A byte string as lowercase hex.
fn hex(b: &[u8]) -> Value {
    Value::String(hex::encode(b))
}

/// The bytes of each item of the array `b` holds.
fn items(b: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    each_item(&mut Decoder::new(b), |d, _| out.push(item(d)));
    out
}

/// The bytes of each key and value of the map `b` holds, in the order written.
fn entries(b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let d = &mut Decoder::new(b);
    skip_tags(d);
    let len = d.map().expect("a map");
    let mut out = Vec::new();
    loop {
        let more = match len {
            Some(len) => (out.len() as u64) < len,
            None => !end_indefinite(d),
        };
        if !more {
            return out;
        }
        let key = item(d);
        out.push((key, item(d)));
    }
}

/// The unsigned integer `b` holds.
fn uint(b: &[u8]) -> u64 {
    let d = &mut Decoder::new(b);
    skip_tags(d);
    d.u64().expect("a uint")
}

/// The integer `b` holds, in decimal.
fn int(b: &[u8]) -> Value {
    let n = Decoder::new(b).int().expect("an int");
    Value::String(i128::from(n).to_string())
}

/// The byte string `b` holds, as hex.
fn bytes(b: &[u8]) -> Value {
    hex(&byte_string(&mut Decoder::new(b)))
}

/// The values sorted by their JSON text, for a field whose order the CDDL leaves open.
fn sorted(mut values: Vec<Value>) -> Value {
    values.sort_by_cached_key(Value::to_string);
    Value::Array(values)
}

/// The script flag and the hash of the credential `b` holds.
fn credential(b: &[u8]) -> Value {
    let x = items(b);
    match uint(x[0]) {
        0 => json!([false, bytes(x[1])]),
        1 => json!([true, bytes(x[1])]),
        k => panic!("a credential has the kind {k}, which the CDDL does not define"),
    }
}

/// The preorder tokens of the Plutus data at the decoder, which it moves past.
fn data(d: &mut Decoder, out: &mut Vec<Token>) {
    match d.datatype().expect("plutus data") {
        Type::Tag => {
            let tag = u64::from(d.tag().expect("a tag"));
            match tag {
                2 | 3 => out.push(integer(tag == 3, &byte_string(d))),
                102 => {
                    d.array().expect("a general constructor");
                    let any_constructor = d.u64().expect("a constructor index");
                    constr(d, out, tag, any_constructor);
                }
                121..=127 | 1280..=1400 => constr(d, out, tag, 0),
                _ => panic!("plutus data has the tag {tag}, which the CDDL does not define"),
            }
        }
        Type::Map | Type::MapIndef => {
            let at = out.len();
            out.push(Token::Map(0));
            let len = d.map().expect("a map");
            let mut n = 0;
            loop {
                let more = match len {
                    Some(len) => (n as u64) < len,
                    None => !end_indefinite(d),
                };
                if !more {
                    break;
                }
                data(d, out);
                data(d, out);
                n += 1;
            }
            out[at] = Token::Map(n);
        }
        Type::Array | Type::ArrayIndef => {
            let at = out.len();
            out.push(Token::Array(0));
            let mut n = 0;
            each_item(d, |d, _| {
                data(d, out);
                n += 1;
            });
            out[at] = Token::Array(n);
        }
        Type::Bytes | Type::BytesIndef => out.push(Token::Bytes(byte_string(d))),
        _ => out.push(small(i128::from(d.int().expect("an int")))),
    }
}

/// The tokens of a constructor with the tag `tag`, its fields at the decoder.
fn constr(d: &mut Decoder, out: &mut Vec<Token>, tag: u64, any_constructor: u64) {
    let at = out.len();
    out.push(Token::Constr {
        tag,
        any_constructor,
        fields: 0,
    });
    let mut fields = 0;
    each_item(d, |d, _| {
        data(d, out);
        fields += 1;
    });
    out[at] = Token::Constr {
        tag,
        any_constructor,
        fields,
    };
}

/// The tokens of the Plutus data `b` holds.
fn tokens(b: &[u8]) -> Value {
    let mut out = Vec::new();
    data(&mut Decoder::new(b), &mut out);
    Value::String(format!("{out:?}"))
}

/// The clause and the operands of the native script `b` holds.
fn native(b: &[u8]) -> Value {
    let x = items(b);
    let list = |b: &[u8]| Value::Array(items(b).into_iter().map(native).collect());
    match uint(x[0]) {
        0 => json!(["pubkey", bytes(x[1])]),
        1 => json!(["all", list(x[1])]),
        2 => json!(["any", list(x[1])]),
        3 => json!(["n_of_k", uint(x[1]), list(x[2])]),
        4 => json!(["invalid_before", uint(x[1])]),
        5 => json!(["invalid_hereafter", uint(x[1])]),
        6 => json!(["require_guard", credential(x[1])]),
        k => panic!("a native script has the clause {k}, which the CDDL does not define"),
    }
}

/// A script of the CDDL `script` kind `kind`, its native script or Plutus bytes held in `b`.
fn script(kind: u64, b: &[u8]) -> Value {
    match kind {
        0 => json!([0, native(b)]),
        1..=4 => json!([kind, bytes(b)]),
        k => panic!("a script has the kind {k}, which the CDDL does not define"),
    }
}

/// The coin and the assets of the output value `b` holds.
fn amount(b: &[u8]) -> (Value, Value) {
    match Decoder::new(b).datatype().expect("a value") {
        Type::U8 | Type::U16 | Type::U32 | Type::U64 => (int(b), json!([])),
        _ => {
            let x = items(b);
            (int(x[0]), multiasset(x[1]))
        }
    }
}

/// Each policy of the multiasset `b` holds with each of its asset names and amounts.
fn multiasset(b: &[u8]) -> Value {
    sorted(
        entries(b)
            .into_iter()
            .map(|(policy, assets)| {
                let assets = entries(assets)
                    .into_iter()
                    .map(|(name, n)| json!([bytes(name), int(n)]))
                    .collect();
                json!([bytes(policy), sorted(assets)])
            })
            .collect(),
    )
}

/// The datum of an output that writes the datum hash `b`, with the payload of the witness datum of that hash if `witnessed` holds one.
fn datum_hash(b: &[u8], witnessed: &[&[u8]]) -> Value {
    let hash = byte_string(&mut Decoder::new(b));
    match witnessed
        .iter()
        .find(|w| Hasher::<256>::hash(w)[..] == hash[..])
    {
        Some(w) => json!({"hash": hex(&hash), "payload": tokens(w), "cbor": hex(w)}),
        None => json!({"hash": hex(&hash), "payload": null, "cbor": null}),
    }
}

/// The datum of the datum option `b` holds.
fn datum_option(b: &[u8], witnessed: &[&[u8]]) -> Value {
    let x = items(b);
    match uint(x[0]) {
        0 => datum_hash(x[1], witnessed),
        1 => {
            let inline = byte_string(&mut Decoder::new(x[1]));
            json!({
                "hash": hex(&Hasher::<256>::hash(&inline)[..]),
                "payload": tokens(&inline),
                "cbor": hex(&inline),
            })
        }
        k => panic!("a datum option has the kind {k}, which the CDDL does not define"),
    }
}

/// The script of the script reference `b` holds.
fn script_ref(b: &[u8]) -> Value {
    let inner = byte_string(&mut Decoder::new(b));
    let x = items(&inner);
    script(uint(x[0]), x[1])
}

/// The fields of the output `b` holds, its datum hash resolved against the datums of `witnessed`.
fn output(b: &[u8], witnessed: &[&[u8]]) -> Value {
    let (address, value, datum, script) = match Decoder::new(b).datatype().expect("an output") {
        Type::Array | Type::ArrayIndef => {
            let x = items(b);
            let datum = x.get(2).map(|h| datum_hash(h, witnessed));
            (x[0], x[1], datum, None)
        }
        _ => {
            let mut fields: [Option<&[u8]>; 4] = [None; 4];
            for (k, v) in entries(b) {
                let k = uint(k);
                let slot = fields.get_mut(k as usize);
                *slot.unwrap_or_else(|| {
                    panic!("an output has the key {k}, which the CDDL does not define")
                }) = Some(v);
            }
            let datum = fields[2].map(|d| datum_option(d, witnessed));
            (
                fields[0].expect("an output address"),
                fields[1].expect("an output value"),
                datum,
                fields[3].map(script_ref),
            )
        }
    };
    let (coin, assets) = amount(value);
    json!({
        "address": bytes(address),
        "coin": coin,
        "assets": assets,
        "datum": datum.unwrap_or(Value::Null),
        "script": script.unwrap_or(Value::Null),
        "cbor": hex(b),
    })
}

/// The id and the index of the transaction input `b` holds.
fn input(b: &[u8]) -> (Vec<u8>, u64) {
    let x = items(b);
    (byte_string(&mut Decoder::new(x[0])), uint(x[1]))
}

/// The inputs of the set `b` holds in the ledger's order, by id and then index.
fn inputs(b: Option<&[u8]>) -> Value {
    let mut inputs: Vec<_> = b
        .map(items)
        .unwrap_or_default()
        .into_iter()
        .map(input)
        .collect();
    inputs.sort();
    inputs
        .into_iter()
        .map(|(id, i)| json!([hex(&id), i]))
        .collect()
}

/// The delegatee of the drep `b` holds.
fn drep(b: &[u8]) -> Value {
    let x = items(b);
    match uint(x[0]) {
        0 => json!(["key", bytes(x[1])]),
        1 => json!(["script", bytes(x[1])]),
        2 => json!(["abstain"]),
        3 => json!(["no_confidence"]),
        k => panic!("a drep has the kind {k}, which the CDDL does not define"),
    }
}

/// The kind and the fields of the certificate `b` holds.
fn certificate(b: &[u8]) -> Value {
    let x = items(b);
    match uint(x[0]) {
        7 => json!(["reg_cert", credential(x[1]), int(x[2])]),
        12 => json!([
            "vote_reg_deleg_cert",
            credential(x[1]),
            drep(x[2]),
            int(x[3])
        ]),
        k => panic!("no check here covers the certificate kind {k}"),
    }
}

/// The interval of the account balance interval `b` holds.
fn interval(b: &[u8]) -> Value {
    match Decoder::new(b).datatype().expect("an interval") {
        Type::Array | Type::ArrayIndef => {
            let bound = |b: &[u8]| {
                if Decoder::new(b).datatype().expect("a bound") == Type::Null {
                    Value::Null
                } else {
                    int(b)
                }
            };
            let x = items(b);
            json!({"lower": bound(x[0]), "upper": bound(x[1])})
        }
        _ => json!({"exact": int(b)}),
    }
}

/// The label and the value of each metadatum of the metadata `b` holds.
fn metadata(b: &[u8]) -> Vec<Value> {
    entries(b)
        .into_iter()
        .map(|(label, m)| json!([uint(label), metadatum(m)]))
        .collect()
}

/// The metadatum `b` holds, its maps and arrays in the order written.
fn metadatum(b: &[u8]) -> Value {
    let d = &mut Decoder::new(b);
    match d.datatype().expect("a metadatum") {
        Type::Map | Type::MapIndef => {
            let pairs: Vec<_> = entries(b)
                .into_iter()
                .map(|(k, v)| json!([metadatum(k), metadatum(v)]))
                .collect();
            json!({ "map": pairs })
        }
        Type::Array | Type::ArrayIndef => {
            let values: Vec<_> = items(b).into_iter().map(metadatum).collect();
            json!({ "array": values })
        }
        Type::Bytes | Type::BytesIndef => json!({ "bytes": bytes(b) }),
        Type::String | Type::StringIndef => {
            let mut text = String::new();
            for chunk in d.str_iter().expect("a text") {
                text.push_str(chunk.expect("a text chunk"));
            }
            json!({ "text": text })
        }
        _ => json!({ "int": int(b) }),
    }
}

/// The metadata and the scripts of the auxiliary data `b` holds.
fn auxiliary(b: &[u8]) -> Value {
    let d = &mut Decoder::new(b);
    let mut metadata_bytes = None;
    let mut scripts = Vec::new();
    match d.datatype().expect("auxiliary data") {
        Type::Tag => {
            let tag = u64::from(d.tag().expect("a tag"));
            assert_eq!(
                tag, 259,
                "auxiliary data has the tag {tag}, which the CDDL does not define"
            );
            for (k, v) in entries(b) {
                match uint(k) {
                    0 => metadata_bytes = Some(v),
                    kind @ 1..=5 => {
                        scripts.extend(items(v).into_iter().map(|s| script(kind - 1, s)))
                    }
                    k => panic!("auxiliary data has the key {k}, which the CDDL does not define"),
                }
            }
        }
        Type::Map | Type::MapIndef => metadata_bytes = Some(b),
        _ => {
            let x = items(b);
            metadata_bytes = Some(x[0]);
            scripts.extend(items(x[1]).into_iter().map(|s| script(0, s)));
        }
    }
    json!({
        "metadata": sorted(metadata_bytes.map(metadata).unwrap_or_default()),
        "scripts": sorted(scripts),
    })
}

/// The entries of `entries` keyed by their key, panicking on a key outside `judged` or a key written twice.
fn keyed<'b>(entries: &[(u64, &'b [u8])], judged: &[u64], what: &str) -> BTreeMap<u64, &'b [u8]> {
    let mut out = BTreeMap::new();
    for (k, v) in entries {
        assert!(
            judged.contains(k),
            "no check here covers the {what} key {k}"
        );
        assert!(
            out.insert(*k, *v).is_none(),
            "the {what} key {k} is written twice, which no check here covers"
        );
    }
    out
}

/// The value of each item of the array `b` holds, read by `f`.
fn each(b: Option<&[u8]>, f: impl Fn(&[u8]) -> Value) -> Vec<Value> {
    b.map(items)
        .unwrap_or_default()
        .into_iter()
        .map(f)
        .collect()
}

/// The value of each entry of the map `b` holds, read by `f`.
fn each_pair(b: Option<&[u8]>, f: impl Fn(&[u8], &[u8]) -> Value) -> Vec<Value> {
    b.map(entries)
        .unwrap_or_default()
        .into_iter()
        .map(|(k, v)| f(k, v))
        .collect()
}

/// Each field u5c serves for the sub transaction `t`, as the bytes its block writes give it.
pub fn written(t: &Transaction) -> Fields {
    let body = keyed(&t.body_entries, &BODY_KEYS, "body");
    let wits = keyed(&t.witness_entries, &WITNESS_KEYS, "witness set");
    let b = |k: u64| body.get(&k).copied();
    let w = |k: u64| wits.get(&k).copied();
    let witnessed = w(4).map(items).unwrap_or_default();
    let mut scripts = each(w(1), |s| script(0, s));
    for (key, kind) in [(3, 1), (6, 2), (7, 3), (8, 4)] {
        scripts.extend(each(w(key), |s| script(kind, s)));
    }
    let or_null = |v: Option<&[u8]>, f: fn(&[u8]) -> Value| v.map(f).unwrap_or(Value::Null);
    Fields {
        inputs: inputs(b(0)),
        outputs: Value::Array(each(b(1), |o| output(o, &witnessed))),
        certificates: Value::Array(each(b(4), certificate)),
        withdrawals: sorted(each_pair(b(5), |a, c| json!([bytes(a), int(c)]))),
        mint: b(9).map(multiasset).unwrap_or(json!([])),
        reference_inputs: sorted(inputs(b(18)).as_array().cloned().unwrap_or_default()),
        vkey_witnesses: sorted(each(w(0), |v| {
            let x = items(v);
            json!([bytes(x[0]), bytes(x[1])])
        })),
        scripts: sorted(scripts),
        plutus_datums: sorted(each(w(4), tokens)),
        bootstrap_witnesses: json!(0),
        validity: json!({"start": b(8).map(uint), "ttl": b(3).map(uint)}),
        auxiliary: t.auxiliary_data.map(auxiliary).unwrap_or(Value::Null),
        proposals: json!(0),
        votes: json!(0),
        guards: sorted(each(b(14), |g| {
            match Decoder::new(g).datatype().expect("a guard") {
                Type::Bytes => json!([false, bytes(g)]),
                _ => credential(g),
            }
        })),
        required_top_level_guards: sorted(each_pair(b(24), |c, d| {
            let datum = if Decoder::new(d).datatype().expect("a datum") == Type::Null {
                Value::Null
            } else {
                tokens(d)
            };
            json!([credential(c), datum])
        })),
        direct_deposits: sorted(each_pair(b(25), |a, c| json!([bytes(a), int(c)]))),
        account_balance_intervals: sorted(each_pair(b(26), |a, i| json!([bytes(a), interval(i)]))),
        network_id: or_null(b(15), |v| json!(uint(v))),
        treasury_value: or_null(b(21), int),
        treasury_donation: or_null(b(22), int),
    }
}

/// The decimal value of a u5c integer, or null when it is absent.
fn served_int(x: Option<&u5c::BigInt>) -> Value {
    use u5c::big_int::BigInt as B;
    let wide = |n: &[u8]| {
        n.iter().fold(0i128, |a, b| {
            a.checked_mul(256)
                .and_then(|a| a.checked_add(i128::from(*b)))
                .expect("no check here covers an integer wider than i128")
        })
    };
    match x.and_then(|x| x.big_int.as_ref()) {
        Some(B::Int(i)) => Value::String(i.to_string()),
        Some(B::BigUInt(n)) => Value::String(wide(n).to_string()),
        Some(B::BigNInt(n)) => Value::String((-1 - wide(n)).to_string()),
        None => Value::Null,
    }
}

/// The script flag and the hash of a u5c credential, or null when it is absent.
fn served_credential(x: Option<&u5c::StakeCredential>) -> Value {
    match u5c_credential(x) {
        Some((script, hash)) => json!([script, hex(&hash)]),
        None => Value::Null,
    }
}

/// The tokens of a u5c Plutus datum.
fn served_tokens(x: &u5c::PlutusData) -> Value {
    Value::String(format!("{:?}", u5c_datum(x)))
}

/// The clause and the operands of a u5c native script.
fn served_native(x: &u5c::NativeScript) -> Value {
    use u5c::native_script::NativeScript as N;
    let list = |l: &[u5c::NativeScript]| Value::Array(l.iter().map(served_native).collect());
    match x.native_script.as_ref() {
        Some(N::ScriptPubkeyHash(h)) => json!(["pubkey", hex(h)]),
        Some(N::ScriptAll(l)) => json!(["all", list(&l.items)]),
        Some(N::ScriptAny(l)) => json!(["any", list(&l.items)]),
        Some(N::ScriptNOfK(k)) => json!(["n_of_k", k.k, list(&k.scripts)]),
        Some(N::InvalidBefore(s)) => json!(["invalid_before", s]),
        Some(N::InvalidHereafter(s)) => json!(["invalid_hereafter", s]),
        Some(N::ScriptRequireGuard(c)) => json!(["require_guard", served_credential(Some(c))]),
        None => Value::Null,
    }
}

/// The CDDL `script` kind and the native script or Plutus bytes of a u5c script.
fn served_script(x: &u5c::Script) -> Value {
    use u5c::script::Script as S;
    match x.script.as_ref() {
        Some(S::Native(n)) => json!([0, served_native(n)]),
        Some(S::PlutusV1(b)) => json!([1, hex(b)]),
        Some(S::PlutusV2(b)) => json!([2, hex(b)]),
        Some(S::PlutusV3(b)) => json!([3, hex(b)]),
        Some(S::PlutusV4(b)) => json!([4, hex(b)]),
        None => Value::Null,
    }
}

/// Each policy of a u5c multiasset with each of its asset names and amounts.
fn served_multiasset(x: &[u5c::Multiasset]) -> Value {
    sorted(
        x.iter()
            .map(|m| {
                let assets = m
                    .assets
                    .iter()
                    .map(|a| json!([hex(&a.name), served_int(a.quantity.as_ref())]))
                    .collect();
                json!([hex(&m.policy_id), sorted(assets)])
            })
            .collect(),
    )
}

/// The fields of a u5c output.
fn served_output(x: &u5c::TxOutput) -> Value {
    let u5c::TxOutput {
        address,
        coin,
        assets,
        datum,
        script,
        original_cbor,
    } = x;
    // The default mapper serves an output without a datum with an empty datum.
    let datum = datum.as_ref().filter(|d| **d != u5c::Datum::default());
    let datum = datum.map(|d| {
        json!({
            "hash": hex(&d.hash),
            "payload": d.payload.as_ref().map(served_tokens),
            "cbor": d.original_cbor.as_ref().map(|b| hex(b)),
        })
    });
    json!({
        "address": hex(address),
        "coin": served_int(coin.as_ref()),
        "assets": served_multiasset(assets),
        "datum": datum,
        "script": script.as_ref().map(served_script),
        "cbor": original_cbor.as_ref().map(|b| hex(b)),
    })
}

/// The id and the index of each u5c input, in the order u5c serves them.
fn served_inputs(x: &[u5c::TxInput]) -> Vec<Value> {
    x.iter()
        .map(|i| {
            let u5c::TxInput {
                tx_hash,
                output_index,
                as_output: _,
                redeemer: _,
            } = i;
            json!([hex(tx_hash), output_index])
        })
        .collect()
}

/// The delegatee of a u5c drep.
fn served_drep(x: Option<&u5c::DRep>) -> Value {
    use u5c::d_rep::Drep as D;
    match x.and_then(|x| x.drep.as_ref()) {
        Some(D::AddrKeyHash(h)) => json!(["key", hex(h)]),
        Some(D::ScriptHash(h)) => json!(["script", hex(h)]),
        Some(D::Abstain(true)) => json!(["abstain"]),
        Some(D::NoConfidence(true)) => json!(["no_confidence"]),
        other => json!(["no drep the CDDL defines", format!("{other:?}")]),
    }
}

/// The kind and the fields of a u5c certificate.
fn served_certificate(x: &u5c::Certificate) -> Value {
    use u5c::certificate::Certificate as C;
    let u5c::Certificate {
        redeemer: _,
        certificate,
    } = x;
    match certificate.as_ref() {
        Some(C::RegCert(c)) => json!([
            "reg_cert",
            served_credential(c.stake_credential.as_ref()),
            served_int(c.coin.as_ref())
        ]),
        Some(C::VoteRegDelegCert(c)) => json!([
            "vote_reg_deleg_cert",
            served_credential(c.stake_credential.as_ref()),
            served_drep(c.drep.as_ref()),
            served_int(c.coin.as_ref())
        ]),
        other => json!(["no check here covers", format!("{other:?}")]),
    }
}

/// The interval of a u5c account balance interval.
fn served_interval(x: Option<&u5c::account_balance_interval::Interval>) -> Value {
    use u5c::account_balance_interval::Interval as I;
    match x {
        Some(I::Range(r)) => json!({
            "lower": served_int(r.inclusive_lower_bound.as_ref()),
            "upper": served_int(r.exclusive_upper_bound.as_ref()),
        }),
        Some(I::Exact(c)) => json!({ "exact": served_int(Some(c)) }),
        None => Value::Null,
    }
}

/// Each field u5c serves for the sub transaction `t`.
pub fn served(t: &u5c::TxCommon) -> Fields {
    // The id, the redeemers and the two body hashes have their own byte checks.
    let u5c::TxCommon {
        inputs,
        outputs,
        certificates,
        withdrawals,
        mint,
        reference_inputs,
        witnesses,
        validity,
        auxiliary,
        hash: _,
        proposals,
        votes,
        guards,
        required_top_level_guards,
        direct_deposits,
        account_balance_intervals,
        auxiliary_data_hash: _,
        script_data_hash: _,
        network_id,
        treasury_value,
        treasury_donation,
    } = t;
    let u5c::WitnessSet {
        vkeywitness,
        script,
        plutus_datums,
        redeemers: _,
        bootstrap_witnesses,
    } = witnesses.clone().unwrap_or_default();
    let validity = validity.clone().unwrap_or_default();
    let auxiliary = auxiliary.as_ref().map(|a| {
        let u5c::AuxData { metadata, scripts } = a;
        let metadata = metadata
            .iter()
            .map(|m| json!([m.label, served_metadatum(m.value.as_ref())]))
            .collect();
        json!({
            "metadata": sorted(metadata),
            "scripts": sorted(scripts.iter().map(served_script).collect()),
        })
    });
    Fields {
        inputs: Value::Array(served_inputs(inputs)),
        outputs: outputs.iter().map(served_output).collect(),
        certificates: certificates.iter().map(served_certificate).collect(),
        withdrawals: sorted(
            withdrawals
                .iter()
                .map(|x| {
                    let u5c::Withdrawal {
                        reward_account,
                        coin,
                        redeemer: _,
                    } = x;
                    json!([hex(reward_account), served_int(coin.as_ref())])
                })
                .collect(),
        ),
        mint: served_multiasset(mint),
        reference_inputs: sorted(served_inputs(reference_inputs)),
        vkey_witnesses: sorted(
            vkeywitness
                .iter()
                .map(|v| json!([hex(&v.vkey), hex(&v.signature)]))
                .collect(),
        ),
        scripts: sorted(script.iter().map(served_script).collect()),
        plutus_datums: sorted(plutus_datums.iter().map(served_tokens).collect()),
        bootstrap_witnesses: json!(bootstrap_witnesses.len()),
        validity: json!({"start": validity.start, "ttl": validity.ttl}),
        auxiliary: auxiliary.unwrap_or(Value::Null),
        proposals: json!(proposals.len()),
        votes: json!(votes.len()),
        guards: sorted(guards.iter().map(|g| served_credential(Some(g))).collect()),
        required_top_level_guards: sorted(
            required_top_level_guards
                .iter()
                .map(|g| {
                    json!([
                        served_credential(g.credential.as_ref()),
                        g.datum.as_ref().map(served_tokens)
                    ])
                })
                .collect(),
        ),
        direct_deposits: sorted(
            direct_deposits
                .iter()
                .map(|x| json!([hex(&x.reward_account), served_int(x.coin.as_ref())]))
                .collect(),
        ),
        account_balance_intervals: sorted(
            account_balance_intervals
                .iter()
                .map(|x| json!([hex(&x.reward_account), served_interval(x.interval.as_ref())]))
                .collect(),
        ),
        network_id: json!(network_id),
        treasury_value: served_int(treasury_value.as_ref()),
        treasury_donation: served_int(treasury_donation.as_ref()),
    }
}

/// The value of a u5c metadatum, its maps and arrays in the order u5c serves them.
fn served_metadatum(x: Option<&u5c::Metadatum>) -> Value {
    use u5c::metadatum::Metadatum as M;
    match x.and_then(|x| x.metadatum.as_ref()) {
        Some(M::Int(i)) => json!({ "int": i.to_string() }),
        Some(M::Bytes(b)) => json!({ "bytes": hex(b) }),
        Some(M::Text(s)) => json!({ "text": s }),
        Some(M::Array(a)) => {
            let values: Vec<_> = a.items.iter().map(|x| served_metadatum(Some(x))).collect();
            json!({ "array": values })
        }
        Some(M::Map(m)) => {
            let pairs: Vec<_> = m
                .pairs
                .iter()
                .map(|p| {
                    json!([
                        served_metadatum(p.key.as_ref()),
                        served_metadatum(p.value.as_ref())
                    ])
                })
                .collect();
            json!({ "map": pairs })
        }
        None => Value::Null,
    }
}
