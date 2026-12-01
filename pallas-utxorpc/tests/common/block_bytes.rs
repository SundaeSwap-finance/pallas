//! The bytes a Dijkstra block holds for each body and witness set entry, the redeemers and the auxiliary data of each transaction, cut where minicbor reads each item's end.

use pallas_codec::minicbor::Decoder;
use pallas_codec::minicbor::data::Type;

use super::coverage::{each_entry, each_item, end_indefinite, is_null, skip_tags};

/// How a CBOR array or map states its length.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Length {
    Definite,
    Indefinite,
}

/// The bytes one redeemer is written as in a witness set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Written<'b> {
    /// An element of the list form.
    Listed(&'b [u8]),
    /// The key and the value of an entry of the map form.
    Mapped { key: &'b [u8], value: &'b [u8] },
}

/// One redeemer of a witness set with the tag and index it is written under.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Redeemer<'b> {
    pub tag: u64,
    pub index: u64,
    pub written: Written<'b>,
}

/// The redeemers field of a witness set, its entries in the order the block writes them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Redeemers<'b> {
    pub map: bool,
    pub length: Length,
    pub entries: Vec<Redeemer<'b>>,
}

/// What one transaction or sub transaction of a block holds at the locations the byte checks read.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Transaction<'b> {
    pub body: &'b [u8],
    pub body_entries: Vec<(u64, &'b [u8])>,
    pub witness_entries: Vec<(u64, &'b [u8])>,
    pub auxiliary_data_hash: Option<&'b [u8]>,
    pub script_data_hash: Option<&'b [u8]>,
    pub auxiliary_data: Option<&'b [u8]>,
    pub redeemers: Option<Redeemers<'b>>,
    pub subs: Vec<Transaction<'b>>,
}

/// Reads each transaction of the Dijkstra block `block`, the array of header and body.
pub fn transactions(block: &[u8]) -> Vec<Transaction<'_>> {
    let mut out = Vec::new();
    each_item(&mut Decoder::new(block), |d, part| match part {
        1 => each_item(d, |d, pos| match pos {
            0 => each_item(d, |d, _| out.push(transaction(d))),
            _ => d.skip().expect("a certificate"),
        }),
        _ => d.skip().expect("a header"),
    });
    out
}

/// The bytes of the item at the decoder, which it moves past.
pub(crate) fn item<'b>(d: &mut Decoder<'b>) -> &'b [u8] {
    let start = d.position();
    d.skip().expect("a CBOR item");
    &d.input()[start..d.position()]
}

/// The tag and the index at the head of the redeemer key or list element `written`.
fn tag_and_index(written: &[u8]) -> (u64, u64) {
    let d = &mut Decoder::new(written);
    d.array().expect("a redeemer array");
    (
        d.u64().expect("a redeemer tag"),
        d.u64().expect("a redeemer index"),
    )
}

/// Reads a block transaction or a sub transaction, the array that starts with its body and witness set.
fn transaction<'b>(d: &mut Decoder<'b>) -> Transaction<'b> {
    let mut out = Transaction::default();
    each_item(d, |d, part| match part {
        0 => {
            let start = d.position();
            each_entry(d, |d, key| {
                let at = d.position();
                match key {
                    Some(7) => out.auxiliary_data_hash = Some(d.bytes().expect("a hash")),
                    Some(11) => out.script_data_hash = Some(d.bytes().expect("a hash")),
                    Some(23) => each_item(d, |d, _| out.subs.push(transaction(d))),
                    _ => d.skip().expect("a body value"),
                }
                if let Some(k) = key {
                    out.body_entries.push((k, &d.input()[at..d.position()]));
                }
            });
            out.body = &d.input()[start..d.position()];
        }
        1 => each_entry(d, |d, key| {
            let at = d.position();
            match key {
                Some(5) => out.redeemers = Some(redeemers(d)),
                _ => d.skip().expect("a witness"),
            }
            if let Some(k) = key {
                out.witness_entries.push((k, &d.input()[at..d.position()]));
            }
        }),
        2 if is_null(d) => d.skip().expect("null"),
        2 => out.auxiliary_data = Some(item(d)),
        _ => d.skip().expect("a validity flag"),
    });
    out
}

/// Reads a redeemers field in its map or list form.
fn redeemers<'b>(d: &mut Decoder<'b>) -> Redeemers<'b> {
    skip_tags(d);
    let kind = d.datatype().expect("redeemers");
    let map = matches!(kind, Type::Map | Type::MapIndef);
    let length = match kind {
        Type::MapIndef | Type::ArrayIndef => Length::Indefinite,
        _ => Length::Definite,
    };
    let mut entries = Vec::new();
    let mut push = |written: Written<'b>, head: &[u8]| {
        let (tag, index) = tag_and_index(head);
        entries.push(Redeemer {
            tag,
            index,
            written,
        });
    };
    if map {
        let mut entry = |d: &mut Decoder<'b>| {
            let key = item(d);
            let value = item(d);
            push(Written::Mapped { key, value }, key);
        };
        match d.map().expect("a redeemer map") {
            Some(n) => (0..n).for_each(|_| entry(d)),
            None => {
                while !end_indefinite(d) {
                    entry(d);
                }
            }
        }
    } else {
        each_item(d, |d, _| {
            let listed = item(d);
            push(Written::Listed(listed), listed);
        });
    }
    Redeemers {
        map,
        length,
        entries,
    }
}
