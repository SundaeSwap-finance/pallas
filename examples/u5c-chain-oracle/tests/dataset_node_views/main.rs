//! The u5c fields of each fixture transaction compared with the view `cardano-cli` printed of it on the node.
#![cfg(feature = "unstable")]

use std::collections::BTreeMap;

use pallas_traverse::{Era, MultiEraBlock, MultiEraTx};
use pallas_utxorpc::v1::spec::cardano as u5c;
use serde_json::{Map, Value};
use u5c::governance_action::GovernanceAction as G;
use u5c_chain_oracle::transaction_view::{COMPARED, Comparison, compare, empty};
use u5c_chain_oracle::{common, mapper};

const AUXILIARY: &str = "24142b446e6c06a121530bdd52d64ebef550af13fe022b8a9210032e925e9c48";
const MINT: &str = "e094d4e90423ec4695bbfe3d3e9a3eb4398105bcc4f13107590ba94ca47bed1d";
const PLAIN: &str = "92d226e58887a1324265d53313a902f8bdb6259c9a85c9bc2e9bf7409c576322";
const PROPOSAL: &str = "4c404fe5fc51fabda3e2dd0b17e7cf23b615a1e76f0f64c198a70337a70b077a";
const REFUNDS: &str = "f527628c1e06f9d77e2df0f85b567b9427e5b4b5cb2dfa6160cf364cefebc336";
const SPEND: &str = "79d792eaddf49c8dedd72025666bae09f7ea1708cb42e3361b1d4b65647ec734";
const VOTES: &str = "794037555a13af0b81102723df3923f41c08fd0c3647f8ab9c6b99acfb026400";
const WITHDRAWALS: &str = "d390d607d12ca6a69967679c21b3d2e84915be6926d1a5257477e7d1d95aea20";
const EVERY_FIELD: &str = "ed4ef2749cf65cbcae080bebce461a2c04edb55b23da3bb71a68cbe21370d0ce";
const NO_OPTIONAL_FIELD: &str = "d781151a92e4a752ab39aea66b9dc1ed95c8ac57e4d3029aa80b4c4bd9f9c396";

/// The sorted paths of the files in the fixture directory `dir`.
fn fixtures(dir: &str) -> Vec<std::path::PathBuf> {
    let dir = format!("{}/fixtures/{dir}", env!("CARGO_MANIFEST_DIR"));
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{dir}: {e}"))
        .map(|e| e.expect("a directory entry").path())
        .collect();
    paths.sort();
    paths
}

/// Every transaction of the fixture blocks and of the fixture transaction files as u5c holds it, by its hex id.
fn mapped_txs() -> BTreeMap<String, u5c::Tx> {
    let mut out = BTreeMap::new();
    for path in fixtures("blocks") {
        let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let block = MultiEraBlock::decode(&raw).expect("a block");
        let mapped = mapper().map_block(&block);
        for tx in mapped.body.into_iter().flat_map(|b| b.tx) {
            out.insert(hex::encode(&common(&tx).hash), tx);
        }
    }
    for path in fixtures("transactions") {
        let raw = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let tx = MultiEraTx::decode_for_era(Era::Dijkstra, &raw).expect("a Dijkstra transaction");
        let mapped = mapper().map_tx(&tx);
        out.insert(hex::encode(&common(&mapped).hash), mapped);
    }
    out
}

/// Every node view beside the transaction id its file is named for.
fn views() -> Vec<(String, Value)> {
    fixtures("views")
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("a view named by its id");
            (
                id.to_owned(),
                serde_json::from_str(&text).expect("a JSON view"),
            )
        })
        .collect()
}

/// Each view compared with the u5c transaction it names, panicking on a view no fixture block holds.
fn comparisons(txs: &BTreeMap<String, u5c::Tx>) -> Vec<(String, Comparison)> {
    let views = views();
    assert!(!views.is_empty(), "no node view is in the fixtures");
    views
        .into_iter()
        .flat_map(|(id, view)| {
            let tx = txs
                .get(&id)
                .unwrap_or_else(|| panic!("no fixture block holds the view transaction {id}"));
            compare(&view, tx).into_iter().map(move |c| (id.clone(), c))
        })
        .collect()
}

/// One line for each compared key whose u5c value differs from the node's, with both values written to stderr.
fn differences(comparisons: &[(String, Comparison)]) -> Vec<String> {
    comparisons
        .iter()
        .filter(|(_, c)| !c.agrees())
        .map(|(id, c)| {
            eprintln!("{id} {}\n  node {}\n  u5c  {}", c.key, c.node, c.u5c);
            format!("{} differs in {id}", c.key)
        })
        .collect()
}

/// The difference lines of the keys whose u5c value changing the transaction `id` alters and the node's value then differs from.
fn added(id: &str, change: fn(&mut u5c::Tx)) -> Vec<String> {
    let mut txs = mapped_txs();
    let before = comparisons(&txs);
    change(txs.get_mut(id).expect("the changed transaction"));
    let after = comparisons(&txs);
    before
        .iter()
        .zip(&after)
        .filter(|((_, b), (_, a))| a.u5c != b.u5c && !a.agrees())
        .map(|(_, (id, a))| format!("{} differs in {id}", a.key))
        .collect()
}

/// The fields a transaction shares with its sub transactions.
fn shared(tx: &mut u5c::Tx) -> &mut u5c::TxCommon {
    tx.common.as_mut().expect("the shared fields")
}

/// The u5c integer `v`.
fn int(v: i64) -> Option<u5c::BigInt> {
    Some(u5c::BigInt {
        big_int: Some(u5c::big_int::BigInt::Int(v)),
    })
}

/// A compared key, the id of a fixture transaction and a change to that transaction's value at the key.
type Change = (&'static str, &'static str, fn(&mut u5c::Tx));

/// One change for each compared key.
const CHANGES: [Change; 12] = [
    ("fee", PLAIN, |tx| tx.fee = int(1)),
    ("validity range", SPEND, |tx| {
        shared(tx).validity.as_mut().expect("a validity").start = Some(1)
    }),
    ("metadata", AUXILIARY, |tx| {
        shared(tx)
            .auxiliary
            .as_mut()
            .expect("auxiliary data")
            .metadata[0]
            .label += 1
    }),
    ("auxiliary scripts", AUXILIARY, |tx| {
        shared(tx)
            .auxiliary
            .as_mut()
            .expect("auxiliary data")
            .scripts
            .pop();
    }),
    ("withdrawals", WITHDRAWALS, |tx| {
        shared(tx).withdrawals[1].coin = int(1)
    }),
    ("mint", MINT, |tx| {
        shared(tx).mint[0].assets[0].quantity = int(8)
    }),
    ("certificates", REFUNDS, |tx| {
        shared(tx).certificates.swap(0, 2)
    }),
    ("governance actions", PROPOSAL, |tx| {
        shared(tx).proposals[0]
            .anchor
            .as_mut()
            .expect("an anchor")
            .url += "x"
    }),
    ("voters", VOTES, |tx| shared(tx).votes[0].votes[0].vote = 1),
    ("redeemers", MINT, |tx| {
        let w = shared(tx).witnesses.as_mut().expect("witnesses");
        w.redeemers[0].ex_units.as_mut().expect("units").steps += 1
    }),
    ("currentTreasuryValue", WITHDRAWALS, |tx| {
        shared(tx).treasury_value = int(1)
    }),
    ("treasuryDonation", PLAIN, |tx| {
        shared(tx).treasury_donation = int(5)
    }),
];

/// The action of kind `$kind` that proposal `$i` of the transaction `$tx` makes.
macro_rules! action {
    ($tx:expr, $i:expr, $kind:ident) => {
        match shared($tx).proposals[$i]
            .gov_action
            .as_mut()
            .and_then(|a| a.governance_action.as_mut())
        {
            Some(G::$kind(a)) => a,
            other => panic!("{other:?} is not a {}", stringify!($kind)),
        }
    };
}

/// The credential `c` with its hash read as the other kind.
fn flip(c: &mut u5c::StakeCredential) {
    use u5c::stake_credential::StakeCredential as C;
    c.stake_credential = match c.stake_credential.take().expect("a credential") {
        C::AddrKeyHash(h) => Some(C::ScriptHash(h)),
        C::ScriptHash(h) => Some(C::AddrKeyHash(h)),
    };
}

/// The reward account `a` with its credential read as the other kind.
fn flip_account<B: AsRef<[u8]> + From<Vec<u8>>>(a: &mut B) {
    let mut bytes = a.as_ref().to_vec();
    bytes[0] ^= 0x10;
    *a = bytes.into();
}

/// An action id that no fixture proposal names.
fn other_id() -> Option<u5c::GovernanceActionId> {
    Some(u5c::GovernanceActionId {
        transaction_id: vec![7; 32].into(),
        governance_action_index: 9,
    })
}

/// A field of a governance action, the id of a fixture transaction and a change to that field.
type GovernanceChange = (&'static str, &'static str, fn(&mut u5c::Tx));

/// One change for each governance action field the comparison renders.
const GOVERNANCE_CHANGES: [GovernanceChange; 23] = [
    ("proposal deposit", EVERY_FIELD, |tx| {
        shared(tx).proposals[0].deposit = int(1)
    }),
    ("proposal anchor", NO_OPTIONAL_FIELD, |tx| {
        shared(tx).proposals[0]
            .anchor
            .as_mut()
            .expect("an anchor")
            .content_hash = vec![0; 32].into()
    }),
    ("proposal return address", NO_OPTIONAL_FIELD, |tx| {
        flip_account(&mut shared(tx).proposals[0].reward_account)
    }),
    ("committee previous action", EVERY_FIELD, |tx| {
        let id = action!(tx, 0, UpdateCommitteeAction).gov_action_id.as_mut();
        id.expect("an id").governance_action_index += 1
    }),
    ("committee removed member", EVERY_FIELD, |tx| {
        flip(&mut action!(tx, 0, UpdateCommitteeAction).remove_committee_credentials[0])
    }),
    ("committee added member", EVERY_FIELD, |tx| {
        let member = &mut action!(tx, 0, UpdateCommitteeAction).new_committee_credentials[0];
        flip(member.committee_cold_credential.as_mut().expect("a member"))
    }),
    ("committee member expiry", EVERY_FIELD, |tx| {
        action!(tx, 0, UpdateCommitteeAction).new_committee_credentials[1].expires_epoch += 1
    }),
    ("committee fraction threshold", EVERY_FIELD, |tx| {
        let threshold = action!(tx, 0, UpdateCommitteeAction)
            .new_committee_threshold
            .as_mut();
        threshold.expect("a threshold").numerator = 1
    }),
    ("committee decimal threshold", NO_OPTIONAL_FIELD, |tx| {
        let threshold = action!(tx, 0, UpdateCommitteeAction)
            .new_committee_threshold
            .as_mut();
        threshold.expect("a threshold").denominator = 4
    }),
    ("constitution anchor", EVERY_FIELD, |tx| {
        let c = action!(tx, 1, NewConstitutionAction).constitution.as_mut();
        c.and_then(|c| c.anchor.as_mut()).expect("an anchor").url += "x"
    }),
    ("constitution guardrail script", EVERY_FIELD, |tx| {
        let c = action!(tx, 1, NewConstitutionAction).constitution.as_mut();
        c.expect("a constitution").hash = Default::default()
    }),
    ("hard fork protocol version", EVERY_FIELD, |tx| {
        let v = action!(tx, 2, HardForkInitiationAction)
            .protocol_version
            .as_mut();
        v.expect("a version").minor += 1
    }),
    ("hard fork previous action", NO_OPTIONAL_FIELD, |tx| {
        action!(tx, 2, HardForkInitiationAction).gov_action_id = other_id()
    }),
    ("info action kind", EVERY_FIELD, |tx| {
        action!(tx, 3, InfoAction);
        shared(tx).proposals[3].gov_action = Some(u5c::GovernanceAction {
            governance_action: Some(G::NoConfidenceAction(Default::default())),
        })
    }),
    ("no confidence previous action", EVERY_FIELD, |tx| {
        let id = action!(tx, 4, NoConfidenceAction).gov_action_id.as_mut();
        id.expect("an id").transaction_id = vec![7; 32].into()
    }),
    (
        "no confidence absent previous action",
        NO_OPTIONAL_FIELD,
        |tx| action!(tx, 3, NoConfidenceAction).gov_action_id = other_id(),
    ),
    ("parameter change previous action", EVERY_FIELD, |tx| {
        action!(tx, 5, ParameterChangeAction).gov_action_id = None
    }),
    ("parameter change parameters", NO_OPTIONAL_FIELD, |tx| {
        let update = action!(tx, 4, ParameterChangeAction)
            .protocol_param_update
            .as_mut();
        update.expect("an update").max_endorser_block_txs_size = Some(1)
    }),
    ("parameter change guardrail script", EVERY_FIELD, |tx| {
        action!(tx, 5, ParameterChangeAction).policy_hash = Default::default()
    }),
    ("treasury withdrawal amount", EVERY_FIELD, |tx| {
        action!(tx, 6, TreasuryWithdrawalsAction).withdrawals[1].coin = int(1)
    }),
    ("treasury withdrawal account", EVERY_FIELD, |tx| {
        flip_account(&mut action!(tx, 6, TreasuryWithdrawalsAction).withdrawals[0].reward_account)
    }),
    (
        "treasury withdrawal guardrail script",
        NO_OPTIONAL_FIELD,
        |tx| action!(tx, 5, TreasuryWithdrawalsAction).policy_hash = vec![1; 28].into(),
    ),
    ("treasury withdrawal count", NO_OPTIONAL_FIELD, |tx| {
        action!(tx, 5, TreasuryWithdrawalsAction)
            .withdrawals
            .clear()
    }),
];

#[test]
fn each_governance_field_differs_for_a_changed_value() {
    for (field, id, change) in GOVERNANCE_CHANGES {
        assert_eq!(
            added(id, change),
            vec![format!("governance actions differs in {id}")],
            "{field}"
        );
    }
}

#[test]
fn each_compared_key_differs_for_a_changed_value() {
    let keys: Vec<&str> = CHANGES.iter().map(|(key, _, _)| *key).collect();
    assert_eq!(keys, COMPARED);
    for (key, id, change) in CHANGES {
        assert_eq!(added(id, change), vec![format!("{key} differs in {id}")]);
    }
}

#[test]
fn u5c_holds_what_the_node_shows_of_each_transaction() {
    let comparisons = comparisons(&mapped_txs());
    let differences = differences(&comparisons);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    let empty = empty();
    let unheld: Vec<&str> = COMPARED
        .iter()
        .zip(&empty)
        .filter(|(key, e)| {
            !comparisons
                .iter()
                .any(|(_, c)| c.key == **key && c.node != e.u5c)
        })
        .map(|(key, _)| *key)
        .collect();
    assert!(
        unheld.is_empty(),
        "no node view holds a value for {unheld:?}"
    );
}

/// Every proposal the node views print.
fn view_proposals() -> Vec<Value> {
    views()
        .into_iter()
        .flat_map(|(_, view)| {
            view["governance actions"]
                .as_array()
                .expect("the view governance actions are a list")
                .clone()
        })
        .collect()
}

/// The contents of proposal `p` when its action has the tag `tag`.
fn contents<'a>(p: &'a Value, tag: &str) -> Option<&'a Value> {
    let action = &p["governance action"];
    (action["tag"] == tag).then(|| &action["contents"])
}

/// Item `i` of the contents of proposal `p` when its action has the tag `tag` and its contents are a list that long.
fn item<'a>(p: &'a Value, tag: &str, i: usize) -> Option<&'a Value> {
    contents(p, tag)
        .and_then(Value::as_array)
        .and_then(|c| c.get(i))
}

/// The credential kinds the list or map `v` names, as `keyHash` or `scriptHash`.
fn credential_kinds(v: &Value) -> Vec<String> {
    let names: Vec<String> = match v {
        Value::Array(items) => items
            .iter()
            .flat_map(|c| c.as_object().into_iter().flat_map(|o| o.keys().cloned()))
            .collect(),
        Value::Object(map) => map.keys().cloned().collect(),
        _ => Vec::new(),
    };
    let mut kinds: Vec<String> = names
        .iter()
        .map(|n| n.split('-').next().expect("a kind").to_owned())
        .collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// A governance action class and a test on a proposal the node view prints.
type Class = (&'static str, fn(&Value) -> bool);

/// The governance action classes some node view must hold.
const GOVERNANCE_CLASSES: [Class; 29] = [
    ("ParameterChange with a previous action", |p| {
        item(p, "ParameterChange", 0).is_some_and(Value::is_object)
    }),
    ("ParameterChange without a previous action", |p| {
        item(p, "ParameterChange", 0).is_some_and(Value::is_null)
    }),
    ("ParameterChange with a guardrail script", |p| {
        item(p, "ParameterChange", 2).is_some_and(Value::is_string)
    }),
    ("ParameterChange without a guardrail script", |p| {
        item(p, "ParameterChange", 2).is_some_and(Value::is_null)
    }),
    ("HardForkInitiation with a previous action", |p| {
        item(p, "HardForkInitiation", 0).is_some_and(Value::is_object)
    }),
    ("HardForkInitiation without a previous action", |p| {
        item(p, "HardForkInitiation", 0).is_some_and(Value::is_null)
    }),
    ("TreasuryWithdrawals with several withdrawals", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| w.len() > 1)
    }),
    ("TreasuryWithdrawals with one withdrawal", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| w.len() == 1)
    }),
    ("TreasuryWithdrawals to key and script credentials", |p| {
        item(p, "TreasuryWithdrawals", 0)
            .and_then(Value::as_array)
            .is_some_and(|w| {
                let accounts: Vec<Value> = w.iter().map(|w| w[0]["credential"].clone()).collect();
                credential_kinds(&Value::Array(accounts)) == ["keyHash", "scriptHash"]
            })
    }),
    ("TreasuryWithdrawals with a guardrail script", |p| {
        item(p, "TreasuryWithdrawals", 1).is_some_and(Value::is_string)
    }),
    ("TreasuryWithdrawals without a guardrail script", |p| {
        item(p, "TreasuryWithdrawals", 1).is_some_and(Value::is_null)
    }),
    ("NoConfidence with a previous action", |p| {
        contents(p, "NoConfidence").is_some_and(Value::is_object)
    }),
    ("NoConfidence without a previous action", |p| {
        contents(p, "NoConfidence").is_some_and(Value::is_null)
    }),
    ("UpdateCommittee with a previous action", |p| {
        item(p, "UpdateCommittee", 0).is_some_and(Value::is_object)
    }),
    ("UpdateCommittee without a previous action", |p| {
        item(p, "UpdateCommittee", 0).is_some_and(Value::is_null)
    }),
    ("UpdateCommittee removing key and script members", |p| {
        item(p, "UpdateCommittee", 1)
            .is_some_and(|r| credential_kinds(r) == ["keyHash", "scriptHash"])
    }),
    ("UpdateCommittee removing no member", |p| {
        item(p, "UpdateCommittee", 1).is_some_and(|r| r.as_array().is_some_and(Vec::is_empty))
    }),
    ("UpdateCommittee adding key and script members", |p| {
        item(p, "UpdateCommittee", 2)
            .is_some_and(|a| credential_kinds(a) == ["keyHash", "scriptHash"])
    }),
    ("UpdateCommittee adding no member", |p| {
        item(p, "UpdateCommittee", 2).is_some_and(|a| a.as_object().is_some_and(Map::is_empty))
    }),
    (
        "UpdateCommittee with a threshold printed as a decimal",
        |p| item(p, "UpdateCommittee", 3).is_some_and(Value::is_number),
    ),
    (
        "UpdateCommittee with a threshold printed as a fraction",
        |p| item(p, "UpdateCommittee", 3).is_some_and(Value::is_object),
    ),
    ("NewConstitution with a previous action", |p| {
        item(p, "NewConstitution", 0).is_some_and(Value::is_object)
    }),
    ("NewConstitution without a previous action", |p| {
        item(p, "NewConstitution", 0).is_some_and(Value::is_null)
    }),
    ("NewConstitution with a guardrail script", |p| {
        item(p, "NewConstitution", 1).is_some_and(|c| c.get("script").is_some())
    }),
    ("NewConstitution without a guardrail script", |p| {
        item(p, "NewConstitution", 1).is_some_and(|c| c.is_object() && c.get("script").is_none())
    }),
    ("InfoAction", |p| {
        contents(p, "InfoAction").is_some_and(Value::is_null)
    }),
    (
        "a proposal returning its deposit to a key credential",
        |p| p["return address"]["credential"].get("keyHash").is_some(),
    ),
    (
        "a proposal returning its deposit to a script credential",
        |p| {
            p["return address"]["credential"]
                .get("scriptHash")
                .is_some()
        },
    ),
    ("a proposal whose anchor has a URL and a data hash", |p| {
        p["anchor"]["url"].is_string() && p["anchor"]["dataHash"].is_string()
    }),
];

/// The names of the governance action classes no proposal in `proposals` holds.
fn unheld_classes(proposals: &[Value]) -> Vec<&'static str> {
    GOVERNANCE_CLASSES
        .iter()
        .filter(|(_, held)| !proposals.iter().any(held))
        .map(|(name, _)| *name)
        .collect()
}

#[test]
fn the_node_views_hold_every_governance_action_class() {
    assert_eq!(unheld_classes(&view_proposals()), Vec::<&str>::new());
}

#[test]
fn a_governance_action_class_no_view_holds_is_named() {
    let without_info: Vec<Value> = view_proposals()
        .into_iter()
        .filter(|p| p["governance action"]["tag"] != "InfoAction")
        .collect();
    assert_eq!(unheld_classes(&without_info), vec!["InfoAction"]);
}

#[test]
#[should_panic(expected = "the view key extra is in neither the compared nor the unjudged list")]
fn a_view_key_neither_list_names_fails() {
    let txs = mapped_txs();
    let (id, mut view) = views().remove(0);
    view["extra"] = Value::Null;
    compare(&view, &txs[&id]);
}

#[test]
#[should_panic(expected = "the view lacks the key fee")]
fn a_view_without_a_compared_key_fails() {
    let txs = mapped_txs();
    let (id, mut view) = views().remove(0);
    view.as_object_mut().expect("an object").remove("fee");
    compare(&view, &txs[&id]);
}
