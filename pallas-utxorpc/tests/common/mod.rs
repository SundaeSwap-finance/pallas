//! Readers of the Musashi fixtures and of what u5c maps from them.

pub mod block_bytes;
pub mod coverage;
pub mod effects;
pub mod fields;
pub mod model;
pub mod node;
pub mod schema;
pub mod transaction_view;
pub mod tx_fields;
pub mod values;

use std::path::PathBuf;

use pallas_utxorpc::v1::Mapper;
use pallas_utxorpc::v1::spec::cardano as u5c;
use pallas_utxorpc::{LedgerContext, TxoRef, UtxoMap};

/// A ledger context that resolves nothing, so the mapper reads only the block.
#[derive(Clone, Default)]
pub struct NoLedger;

impl LedgerContext for NoLedger {
    fn get_utxos(&self, _refs: &[TxoRef]) -> Option<UtxoMap> {
        None
    }

    fn get_slot_timestamp(&self, _slot: u64) -> Option<u64> {
        None
    }
}

/// The mapper the tests check.
pub fn mapper() -> Mapper<NoLedger> {
    Mapper::default()
}

/// The fields a mapped transaction shares with a sub transaction.
pub fn common(tx: &u5c::Tx) -> &u5c::TxCommon {
    tx.common
        .as_ref()
        .expect("the mapper fills the shared fields of every transaction")
}

/// Returns the block element of an `[era, block]` record.
pub fn inner_block(raw: &[u8]) -> &[u8] {
    let mut d = pallas_codec::minicbor::Decoder::new(raw);
    d.array().expect("an era wrapper");
    d.u64().expect("an era");
    &raw[d.position()..]
}

/// The path of `name` in the Musashi fixture directory.
pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../test_data/musashi")
        .join(name)
}

/// The sorted paths of the files in the Musashi fixture directory `dir`, panicking when it holds none.
pub fn fixtures(dir: &str) -> Vec<PathBuf> {
    let dir = fixture(dir);
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.expect("a directory entry").path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no fixture is in {}", dir.display());
    paths
}

/// The bytes of a fixture file written as lowercase hex.
pub fn hex_fixture(path: &std::path::Path) -> Vec<u8> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    hex::decode(text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
