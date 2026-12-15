//! Fixture decoding for the schema test modules.

use pallas_codec::minicbor;

/// A Conway parameter update read from the CBOR map given.
pub fn conway_update(update_cbor: &[u8]) -> pallas_primitives::conway::ProtocolParamUpdate {
    minicbor::decode(update_cbor).expect("a parameter update map decodes")
}
