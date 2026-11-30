//! Compares a u5c transaction with the view `cardano-cli debug transaction view --output-json` prints of the same transaction.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use pallas_addresses::Address;
use pallas_utxorpc::v1::spec::cardano as u5c;
use serde_json::{Map, Value, json};

use crate::common;
use crate::effects::natural;
use crate::values::{Token, u5c_datum};

/// The view keys this comparison renders from u5c.
pub const COMPARED: [&str; 12] = [
    "fee",
    "validity range",
    "metadata",
    "auxiliary scripts",
    "withdrawals",
    "mint",
    "certificates",
    "governance actions",
    "voters",
    "redeemers",
    "currentTreasuryValue",
    "treasuryDonation",
];

/// The view keys this comparison leaves unjudged, each beside the reason.
pub const UNJUDGED: [(&str, &str); 11] = [
    (
        "era",
        "the era of the block, which u5c holds outside the transaction",
    ),
    ("inputs", "body key 0, which the state replay judges"),
    ("outputs", "body key 1, which the state replay judges"),
    (
        "collateral inputs",
        "body key 13, which the state replay judges",
    ),
    (
        "return collateral",
        "body key 16, which the state replay judges",
    ),
    (
        "total collateral",
        "body key 17, which the coverage check compares with the block bytes",
    ),
    (
        "reference inputs",
        "body key 18, which the coverage check counts",
    ),
    (
        "required signers (payment key hashes needed for scripts)",
        "body key 14, which the guards value report judges",
    ),
    (
        "witnesses",
        "the key witnesses, outside the transaction body",
    ),
    (
        "scripts",
        "the witness scripts, outside the transaction body",
    ),
    ("datums", "the witness datums, outside the transaction body"),
];

/// One compared view key, its value as the node printed it, and the same key rendered from u5c.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub key: &'static str,
    pub node: Value,
    pub u5c: Value,
}

impl Comparison {
    /// Tells whether the node and u5c values are equal.
    pub fn agrees(&self) -> bool {
        self.node == self.u5c
    }
}

/// Each compared key of a node view beside its rendering from the u5c transaction, panicking on a view key neither list names.
pub fn compare(view: &Value, tx: &u5c::Tx) -> Vec<Comparison> {
    let view = view.as_object().expect("a view is a JSON object");
    for key in view.keys() {
        assert!(
            COMPARED.contains(&key.as_str()) || UNJUDGED.iter().any(|(k, _)| k == key),
            "the view key {key} is in neither the compared nor the unjudged list"
        );
    }
    COMPARED
        .iter()
        .map(|&key| {
            let node = view
                .get(key)
                .unwrap_or_else(|| panic!("the view lacks the key {key}"));
            Comparison {
                key,
                node: node_value(key, node),
                u5c: render(key, tx),
            }
        })
        .collect()
}

/// The value a u5c transaction that holds no field renders for each compared key.
pub fn empty() -> Vec<Comparison> {
    let tx = u5c::Tx {
        common: Some(u5c::TxCommon::default()),
        ..Default::default()
    };
    COMPARED
        .iter()
        .map(|&key| Comparison {
            key,
            node: Value::Null,
            u5c: render(key, &tx),
        })
        .collect()
}

/// The node's value for one key, reduced to what u5c can hold where the view prints more.
fn node_value(key: &str, value: &Value) -> Value {
    match key {
        "redeemers" => sorted(
            value
                .as_array()
                .expect("the view redeemers are a list")
                .iter()
                .map(|r| {
                    let purpose = r["purpose"].as_object().expect("a redeemer purpose object");
                    let (kind, target) = purpose.iter().next().expect("a redeemer purpose");
                    let target = match kind.as_str() {
                        "spending script witnessed input"
                        | "minting currency with policy id"
                        | "withdrawing reward from script address" => target.clone(),
                        "validating certificate with script credentials" => {
                            target["credential"].clone()
                        }
                        "submitting a proposal following proposal policy" => {
                            target["deposit"].clone()
                        }
                        other => panic!("no u5c form for the redeemer purpose {other}"),
                    };
                    json!({"purpose": {kind.as_str(): target}, "redeemer": r["redeemer"]})
                })
                .collect(),
        ),
        "auxiliary scripts" => match value {
            Value::Null => Value::Null,
            Value::String(shown) => node_scripts(shown),
            other => panic!("the view auxiliary scripts are {other}"),
        },
        _ => value.clone(),
    }
}

/// The native script key hashes and the versioned Plutus scripts the Haskell show of the auxiliary scripts names.
fn node_scripts(shown: &str) -> Value {
    let mut keys = Vec::new();
    for part in shown.split("unKeyHash = \"").skip(1) {
        keys.push(part.split('"').next().expect("a key hash").to_owned());
    }
    let mut plutus = Vec::new();
    for part in shown.split("(PlutusV").skip(1) {
        let (version, rest) = part.split_once(',').expect("a Plutus version");
        let list = rest.split(')').next().expect("a Plutus script list");
        for (i, s) in list.split('"').enumerate() {
            if i % 2 == 1 {
                plutus.push(json!([version.parse::<u64>().expect("a version"), s]));
            }
        }
    }
    assert!(
        !keys.is_empty() || !plutus.is_empty(),
        "no script read from the view auxiliary scripts {shown}"
    );
    script_summary(keys, plutus)
}

fn script_summary(mut keys: Vec<String>, plutus: Vec<Value>) -> Value {
    keys.sort();
    json!({"native key hashes": keys, "plutus": sorted(plutus)})
}

fn sorted(mut values: Vec<Value>) -> Value {
    values.sort_by_key(|v| v.to_string());
    Value::Array(values)
}

/// One compared key rendered from a u5c transaction in the form the view prints.
fn render(key: &str, tx: &u5c::Tx) -> Value {
    let c = common(tx);
    let aux = c.auxiliary.as_ref();
    match key {
        "fee" => json!(format!("{} Lovelace", natural(tx.fee.as_ref()))),
        "validity range" => {
            let v = c.validity.clone().unwrap_or_default();
            json!({"lower bound": v.start, "upper bound": v.ttl})
        }
        "metadata" => match aux.map(|a| &a.metadata) {
            Some(m) if !m.is_empty() => Value::Object(
                m.iter()
                    .map(|m| (m.label.to_string(), metadatum(m.value.as_ref())))
                    .collect(),
            ),
            _ => Value::Null,
        },
        "auxiliary scripts" => match aux.map(|a| &a.scripts) {
            Some(s) if !s.is_empty() => u5c_scripts(s),
            _ => Value::Null,
        },
        "withdrawals" if c.withdrawals.is_empty() => Value::Null,
        "withdrawals" => Value::Array(
            c.withdrawals
                .iter()
                .map(|w| {
                    let script = w.reward_account[0] & 0x10 != 0;
                    let kind = if script {
                        "stake credential script hash"
                    } else {
                        "stake credential key hash"
                    };
                    json!({
                        "address": Address::from_bytes(&w.reward_account).expect("a reward account").to_bech32().expect("bech32"),
                        "amount": format!("{} Lovelace", natural(w.coin.as_ref())),
                        "network": network(&w.reward_account),
                        kind: hex::encode(&w.reward_account[1..]),
                    })
                })
                .collect(),
        ),
        "mint" if c.mint.is_empty() => Value::Null,
        "mint" => Value::Object(
            c.mint
                .iter()
                .map(|m| {
                    let assets: Map<String, Value> = m
                        .assets
                        .iter()
                        .map(|a| {
                            let ascii: String = a.name.iter().map(|b| *b as char).collect();
                            let name = format!("asset {} ({ascii})", hex::encode(&a.name));
                            (name, json!(quantity(a.quantity.as_ref())))
                        })
                        .collect();
                    (format!("policy {}", hex::encode(&m.policy_id)), Value::Object(assets))
                })
                .collect(),
        ),
        "certificates" if c.certificates.is_empty() => Value::Null,
        "certificates" => Value::Array(c.certificates.iter().map(certificate).collect()),
        "governance actions" => Value::Array(c.proposals.iter().map(proposal).collect()),
        "voters" => Value::Object(
            c.votes
                .iter()
                .map(|v| {
                    let votes: Map<String, Value> = v
                        .votes
                        .iter()
                        .map(|p| {
                            let id = p.gov_action_id.as_ref().expect("a voted action id");
                            let decision = match p.vote {
                                1 => "VoteNo",
                                2 => "VoteYes",
                                3 => "Abstain",
                                other => panic!("the u5c vote {other}"),
                            };
                            (
                                format!("{}#{}", hex::encode(&id.transaction_id), id.governance_action_index),
                                json!({"anchor": anchor(p.anchor.as_ref()), "decision": decision}),
                            )
                        })
                        .collect();
                    (voter(v.voter.as_ref()), Value::Object(votes))
                })
                .collect(),
        ),
        "redeemers" => sorted(
            c.witnesses
                .iter()
                .flat_map(|w| &w.redeemers)
                .map(|r| redeemer(c, r))
                .collect(),
        ),
        "currentTreasuryValue" => match &c.treasury_value {
            Some(v) => json!(natural(Some(v))),
            None => Value::Null,
        },
        "treasuryDonation" => json!(natural(c.treasury_donation.as_ref())),
        other => panic!("no rendering for the view key {other}"),
    }
}

fn network(reward_account: &[u8]) -> &'static str {
    match reward_account[0] & 0x0f {
        0 => "Testnet",
        1 => "Mainnet",
        other => panic!("the network id {other}"),
    }
}

fn quantity(x: Option<&u5c::BigInt>) -> i64 {
    match x.and_then(|x| x.big_int.as_ref()) {
        Some(u5c::big_int::BigInt::Int(v)) => *v,
        other => panic!("the asset quantity {other:?}"),
    }
}

/// A metadatum in the form the view prints, with bytes as a list of hex octets and a map as a list of pairs.
fn metadatum(x: Option<&u5c::Metadatum>) -> Value {
    use u5c::metadatum::Metadatum as M;
    match x.and_then(|x| x.metadatum.as_ref()).expect("a metadatum") {
        M::Int(i) => json!(i),
        M::Bytes(b) => {
            let octets: Vec<String> = b.iter().map(|b| format!("0x{b:02x}")).collect();
            json!(format!("[{}]", octets.join(", ")))
        }
        M::Text(t) => json!(t),
        M::Array(a) => Value::Array(a.items.iter().map(|i| metadatum(Some(i))).collect()),
        M::Map(m) => Value::Array(
            m.pairs
                .iter()
                .map(|p| json!([metadatum(p.key.as_ref()), metadatum(p.value.as_ref())]))
                .collect(),
        ),
    }
}

fn u5c_scripts(scripts: &[u5c::Script]) -> Value {
    use u5c::script::Script as S;
    let mut keys = Vec::new();
    let mut plutus = Vec::new();
    for s in scripts {
        match s.script.as_ref().expect("a script") {
            S::Native(n) => native_keys(n, &mut keys),
            S::PlutusV1(b) => plutus.push(json!([1, STANDARD.encode(b)])),
            S::PlutusV2(b) => plutus.push(json!([2, STANDARD.encode(b)])),
            S::PlutusV3(b) => plutus.push(json!([3, STANDARD.encode(b)])),
            S::PlutusV4(b) => plutus.push(json!([4, STANDARD.encode(b)])),
        }
    }
    script_summary(keys, plutus)
}

fn native_keys(n: &u5c::NativeScript, keys: &mut Vec<String>) {
    use u5c::native_script::NativeScript as N;
    match n.native_script.as_ref().expect("a native script") {
        N::ScriptPubkeyHash(h) => keys.push(hex::encode(h)),
        N::ScriptAll(l) | N::ScriptAny(l) => l.items.iter().for_each(|i| native_keys(i, keys)),
        N::ScriptNOfK(k) => k.scripts.iter().for_each(|i| native_keys(i, keys)),
        N::InvalidBefore(_) | N::InvalidHereafter(_) | N::ScriptRequireGuard(_) => {}
    }
}

fn credential(c: Option<&u5c::StakeCredential>) -> Value {
    use u5c::stake_credential::StakeCredential as C;
    match c
        .and_then(|c| c.stake_credential.as_ref())
        .expect("a credential")
    {
        C::AddrKeyHash(h) => json!({"keyHash": hex::encode(h)}),
        C::ScriptHash(h) => json!({"scriptHash": hex::encode(h)}),
    }
}

fn account(reward_account: &[u8]) -> Value {
    let hash = hex::encode(&reward_account[1..]);
    let credential = if reward_account[0] & 0x10 != 0 {
        json!({"scriptHash": hash})
    } else {
        json!({"keyHash": hash})
    };
    json!({"credential": credential, "network": network(reward_account)})
}

fn anchor(a: Option<&u5c::Anchor>) -> Value {
    match a {
        Some(a) => json!({"dataHash": hex::encode(&a.content_hash), "url": a.url}),
        None => Value::Null,
    }
}

fn drep(d: Option<&u5c::DRep>) -> Value {
    use u5c::d_rep::Drep as D;
    match d.and_then(|d| d.drep.as_ref()).expect("a DRep") {
        D::Abstain(true) => json!("drep-alwaysAbstain"),
        D::NoConfidence(true) => json!("drep-alwaysNoConfidence"),
        other => panic!("no view form seen for the DRep {other:?}"),
    }
}

fn certificate(c: &u5c::Certificate) -> Value {
    use u5c::certificate::Certificate as C;
    let pool = |h: &[u8]| json!({"delegatee type": "stake", "key hash": hex::encode(h)});
    let vote = |d| json!({"DRep": drep(d), "delegatee type": "vote"});
    let both = |h: &[u8], d| json!({"DRep": drep(d), "delegatee type": "stake vote", "key hash": hex::encode(h)});
    match c.certificate.as_ref().expect("a certificate") {
        C::RegCert(r) => json!({"Stake address registration": {
            "deposit": natural(r.coin.as_ref()),
            "stake credential": credential(r.stake_credential.as_ref()),
        }}),
        C::UnregCert(r) => json!({"Stake address deregistration": {
            "refund": natural(r.coin.as_ref()),
            "stake credential": credential(r.stake_credential.as_ref()),
        }}),
        C::StakeDelegation(d) => json!({"Stake address delegation": {
            "delegatee": pool(&d.pool_keyhash),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::VoteDelegCert(d) => json!({"Stake address delegation": {
            "delegatee": vote(d.drep.as_ref()),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::StakeVoteDelegCert(d) => json!({"Stake address delegation": {
            "delegatee": both(&d.pool_keyhash, d.drep.as_ref()),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::StakeRegDelegCert(d) => json!({"Stake address registration and delegation": {
            "delegatee": pool(&d.pool_keyhash),
            "deposit": natural(d.coin.as_ref()),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::VoteRegDelegCert(d) => json!({"Stake address registration and delegation": {
            "delegatee": vote(d.drep.as_ref()),
            "deposit": natural(d.coin.as_ref()),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::StakeVoteRegDelegCert(d) => json!({"Stake address registration and delegation": {
            "delegatee": both(&d.pool_keyhash, d.drep.as_ref()),
            "deposit": natural(d.coin.as_ref()),
            "stake credential": credential(d.stake_credential.as_ref()),
        }}),
        C::RegDrepCert(d) => json!({"Drep registration certificate": {
            "anchor": anchor(d.anchor.as_ref()),
            "certificate": credential(d.drep_credential.as_ref()),
            "deposit": natural(d.coin.as_ref()),
        }}),
        C::UnregDrepCert(d) => json!({"Drep unregistration certificate": {
            "certificate": credential(d.drep_credential.as_ref()),
            "refund": natural(d.coin.as_ref()),
        }}),
        C::UpdateDrepCert(d) => json!({"Drep certificate update": {
            "Drep credential": credential(d.drep_credential.as_ref()),
            "anchor": anchor(d.anchor.as_ref()),
        }}),
        C::PoolRetirement(r) => json!({"Pool retirement": {
            "epoch": r.epoch,
            "stake pool key hash": hex::encode(&r.pool_keyhash),
        }}),
        C::PoolRegistration(p) => pool_registration(p),
        other => panic!("no view form seen for the certificate {other:?}"),
    }
}

fn pool_registration(p: &u5c::PoolRegistrationCert) -> Value {
    if let Some(m) = &p.pool_metadata {
        panic!("no view form seen for the pool metadata {m:?}");
    }
    json!({"Pool registration": {"pool params": {
            "accountAddress": account(&p.reward_account),
            "blsKey": p.bls_key.as_ref().map(|k| json!({
                "blsPossessionProof": hex::encode(&k.bls_possession_proof),
                "blsPubKey": hex::encode(&k.bls_pubkey),
            })),
            "cost": natural(p.cost.as_ref()),
            "margin": p.margin.as_ref().map(|m| f64::from(m.numerator) / f64::from(m.denominator)),
            "metadata": null,
            "owners": p.pool_owners.iter().map(hex::encode).collect::<Vec<_>>(),
            "pledge": natural(p.pledge.as_ref()),
            "poolId": hex::encode(&p.operator),
            "relays": p.relays.iter().map(relay).collect::<Vec<_>>(),
            "vrf": hex::encode(&p.vrf_keyhash),
    }}})
}

fn relay(r: &u5c::Relay) -> Value {
    if r.ip_v4.is_empty() && r.ip_v6.is_empty() && !r.dns_name.is_empty() && r.port != 0 {
        json!({"single host name": {"dnsName": r.dns_name, "port": r.port}})
    } else {
        panic!("no view form seen for the relay {r:?}")
    }
}

/// The credential a certificate names, which the view prints as the target of its redeemer.
fn certificate_credential(c: &u5c::Certificate) -> Value {
    use u5c::certificate::Certificate as C;
    let s = match c.certificate.as_ref().expect("a certificate") {
        C::RegCert(r) => r.stake_credential.as_ref(),
        C::UnregCert(r) => r.stake_credential.as_ref(),
        C::StakeDelegation(d) => d.stake_credential.as_ref(),
        C::VoteDelegCert(d) => d.stake_credential.as_ref(),
        C::StakeVoteDelegCert(d) => d.stake_credential.as_ref(),
        C::StakeRegDelegCert(d) => d.stake_credential.as_ref(),
        C::VoteRegDelegCert(d) => d.stake_credential.as_ref(),
        C::StakeVoteRegDelegCert(d) => d.stake_credential.as_ref(),
        C::RegDrepCert(d) => d.drep_credential.as_ref(),
        C::UnregDrepCert(d) => d.drep_credential.as_ref(),
        C::UpdateDrepCert(d) => d.drep_credential.as_ref(),
        other => panic!("no script credential in the certificate {other:?}"),
    };
    credential(s)
}

/// A credential as the view names it in a map key, its kind and its hex hash joined by a hyphen.
fn credential_key(c: Option<&u5c::StakeCredential>) -> String {
    let c = credential(c);
    let (kind, hash) = c
        .as_object()
        .expect("a credential")
        .iter()
        .next()
        .expect("a hash");
    format!("{kind}-{}", hash.as_str().expect("a hex hash"))
}

fn voter(v: Option<&u5c::voter_votes::Voter>) -> String {
    use u5c::voter_votes::Voter as V;
    match v.expect("a voter") {
        V::ConstitutionalCommittee(c) => format!("committee-{}", credential_key(Some(c))),
        V::Drep(c) => format!("drep-{}", credential_key(Some(c))),
        V::Spo(h) => format!("stakepool-keyHash-{}", hex::encode(h)),
    }
}

fn action_id(id: Option<&u5c::GovernanceActionId>) -> Value {
    match id {
        Some(id) => json!({
            "govActionIx": id.governance_action_index,
            "txId": hex::encode(&id.transaction_id),
        }),
        None => Value::Null,
    }
}

fn guardrail(hash: &[u8]) -> Value {
    match hash {
        [] => Value::Null,
        hash => json!(hex::encode(hash)),
    }
}

/// A ratio as the view prints it, a decimal when its lowest terms have a denominator of only twos and fives and a fraction otherwise.
fn ratio(r: &u5c::RationalNumber) -> Value {
    let n = u64::try_from(r.numerator).expect("a ratio below zero");
    let d = u64::from(r.denominator);
    let (mut a, mut b) = (n, d);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (n, d) = (n / a, d / a);
    assert!(d > 1, "no view form seen for the whole ratio {n}/{d}");
    let mut rest = d;
    for p in [2, 5] {
        while rest % p == 0 {
            rest /= p;
        }
    }
    if rest == 1 {
        json!(n as f64 / d as f64)
    } else {
        json!({"denominator": d, "numerator": n})
    }
}

fn proposal(p: &u5c::GovernanceActionProposal) -> Value {
    use u5c::governance_action::GovernanceAction as G;
    let action = match p
        .gov_action
        .as_ref()
        .and_then(|a| a.governance_action.as_ref())
        .expect("a governance action")
    {
        G::ParameterChangeAction(a) => json!({
            "contents": [
                action_id(a.gov_action_id.as_ref()),
                parameters(a.protocol_param_update.clone().unwrap_or_default()),
                guardrail(&a.policy_hash),
            ],
            "tag": "ParameterChange",
        }),
        G::HardForkInitiationAction(a) => {
            let v = a.protocol_version.as_ref().expect("a protocol version");
            json!({
                "contents": [
                    action_id(a.gov_action_id.as_ref()),
                    {"major": v.major, "minor": v.minor},
                ],
                "tag": "HardForkInitiation",
            })
        }
        G::TreasuryWithdrawalsAction(a) => {
            // The view lists the map in the ledger's order of reward accounts, network first and script credentials before key credentials.
            let mut withdrawals = a.withdrawals.iter().collect::<Vec<_>>();
            withdrawals.sort_by_key(|w| {
                let (header, hash) = w.reward_account.split_first().expect("a reward account");
                (header & 1, header & 0x10 == 0, hash)
            });
            json!({
                "contents": [
                    withdrawals
                        .into_iter()
                        .map(|w| json!([account(&w.reward_account), natural(w.coin.as_ref())]))
                        .collect::<Vec<_>>(),
                    guardrail(&a.policy_hash),
                ],
                "tag": "TreasuryWithdrawals",
            })
        }
        G::NoConfidenceAction(a) => json!({
            "contents": action_id(a.gov_action_id.as_ref()),
            "tag": "NoConfidence",
        }),
        G::UpdateCommitteeAction(a) => json!({
            "contents": [
                action_id(a.gov_action_id.as_ref()),
                a.remove_committee_credentials
                    .iter()
                    .map(|c| credential(Some(c)))
                    .collect::<Vec<_>>(),
                a.new_committee_credentials
                    .iter()
                    .map(|m| (
                        credential_key(m.committee_cold_credential.as_ref()),
                        json!(m.expires_epoch)
                    ))
                    .collect::<Map<_, _>>(),
                ratio(a.new_committee_threshold.as_ref().expect("a threshold")),
            ],
            "tag": "UpdateCommittee",
        }),
        G::NewConstitutionAction(a) => {
            let c = a.constitution.as_ref().expect("a constitution");
            let mut constitution = json!({"anchor": anchor(c.anchor.as_ref())});
            if !c.hash.is_empty() {
                constitution["script"] = json!(hex::encode(&c.hash));
            }
            json!({
                "contents": [action_id(a.gov_action_id.as_ref()), constitution],
                "tag": "NewConstitution",
            })
        }
        G::InfoAction(_) => json!({"tag": "InfoAction"}),
    };
    json!({
        "anchor": anchor(p.anchor.as_ref()),
        "deposit": natural(p.deposit.as_ref()),
        "governance action": action,
        "return address": account(&p.reward_account),
    })
}

/// The parameters an update sets, under the names the view prints, panicking on a set parameter without a name here.
fn parameters(mut u: u5c::PParamsUpdate) -> Value {
    let mut out = Map::new();
    if let Some(e) = u.max_endorser_block_execution_units.take() {
        out.insert(
            "maxEndorserBlockExecutionUnits".into(),
            json!({"memory": e.memory, "steps": e.steps}),
        );
    }
    if let Some(n) = u.max_endorser_block_references_size.take() {
        out.insert("maxEndorserBlockReferencesSize".into(), json!(n));
    }
    if let Some(n) = u.max_endorser_block_txs_size.take() {
        out.insert("maxEndorserBlockTxsSize".into(), json!(n));
    }
    if let Some(n) = u.max_ref_script_size_per_endorser_block.take() {
        out.insert("maxRefScriptSizePerEndorserBlock".into(), json!(n));
    }
    assert_eq!(
        u,
        u5c::PParamsUpdate::default(),
        "a parameter update sets a field without a view name here"
    );
    Value::Object(out)
}

/// A redeemer in the view's form, its purpose naming the u5c item its index points at.
fn redeemer(c: &u5c::TxCommon, r: &u5c::Redeemer) -> Value {
    let i = r.index as usize;
    let (kind, target) = match r.purpose {
        1 => {
            let input = at(&c.inputs, i);
            (
                "spending script witnessed input",
                json!(format!(
                    "{}#{}",
                    hex::encode(&input.tx_hash),
                    input.output_index
                )),
            )
        }
        2 => (
            "minting currency with policy id",
            json!(hex::encode(&at(&c.mint, i).policy_id)),
        ),
        3 => (
            "validating certificate with script credentials",
            certificate_credential(at(&c.certificates, i)),
        ),
        4 => (
            "withdrawing reward from script address",
            account(&at(&c.withdrawals, i).reward_account),
        ),
        6 => (
            "submitting a proposal following proposal policy",
            json!(natural(at(&c.proposals, i).deposit.as_ref())),
        ),
        other => panic!("no view form seen for the redeemer purpose {other}"),
    };
    let units = r.ex_units.clone().unwrap_or_default();
    let tokens = u5c_datum(r.payload.as_ref().expect("a redeemer payload"));
    let mut tokens = tokens.iter();
    json!({
        "purpose": {kind: target},
        "redeemer": {
            "data": shown(&mut tokens),
            "execution units": {"memory": units.memory, "steps": units.steps},
        },
    })
}

fn at<T>(items: &[T], i: usize) -> &T {
    items
        .get(i)
        .unwrap_or_else(|| panic!("no item at the redeemer index {i}"))
}

/// The Haskell show of the datum whose preorder tokens follow.
fn shown(tokens: &mut std::slice::Iter<Token>) -> String {
    match tokens.next().expect("a datum token").clone() {
        Token::Constr {
            tag,
            any_constructor,
            fields,
        } => {
            let index = match tag {
                121..=127 => tag - 121,
                1280..=1400 => tag - 1280 + 7,
                102 => any_constructor,
                other => panic!("the constructor tag {other}"),
            };
            format!("Constr {index} [{}]", items(tokens, fields, shown))
        }
        Token::Map(n) => format!(
            "Map [{}]",
            items(tokens, n, |t| format!("({},{})", shown(t), shown(t)))
        ),
        Token::Array(n) => format!("List [{}]", items(tokens, n, shown)),
        Token::Integer { negative, n } => {
            assert!(n.len() < 16, "an integer beyond i128");
            let v = n.iter().fold(0i128, |acc, b| (acc << 8) | i128::from(*b));
            if negative {
                format!("I ({})", -1 - v)
            } else {
                format!("I {v}")
            }
        }
        other => panic!("no view form seen for the datum token {other:?}"),
    }
}

fn items(
    tokens: &mut std::slice::Iter<Token>,
    n: usize,
    item: impl Fn(&mut std::slice::Iter<Token>) -> String,
) -> String {
    (0..n).map(|_| item(tokens)).collect::<Vec<_>>().join(",")
}
