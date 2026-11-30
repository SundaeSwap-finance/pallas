//! The u5c fields of each fixture transaction compared with the view `cardano-cli` printed of it on the node.

use std::collections::BTreeMap;

use pallas_traverse::MultiEraBlock;
use pallas_utxorpc::v1::spec::cardano as u5c;
use serde_json::Value;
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

/// Every transaction of the fixture blocks as u5c holds it, by its hex id.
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
