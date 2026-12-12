#![cfg(feature = "unstable")]

use std::cell::Cell;
use std::time::Duration;

use node_query_replies::{Query, Verdict, exit_code, line, verdict, wait_for};
use pallas_codec::minicbor::{self, Decode, Decoder, Encode, Encoder};

/// The protocol parameters a Musashi node sent in week 49, as the bytes inside
/// the reply's tag 24.
const PPARAMS_W49: &[u8] = include_bytes!("data/pparams-w49.cbor");

/// The outputs a Musashi node sent in week 49 for an address holding Plutus V2
/// reference scripts, as the bytes inside the reply's tag 24.
const UTXO_V2_REFS_W49: &[u8] = include_bytes!("data/utxo-address-plutus-v2-refs-w49.cbor");

/// The outputs a Musashi node sent in week 49 for an address holding Plutus V3
/// reference scripts, as the bytes inside the reply's tag 24.
const UTXO_V3_REFS_W49: &[u8] = include_bytes!("data/utxo-address-plutus-v3-refs-w49.cbor");

/// The reply the node sends to a GetCBOR query around `inner`.
fn get_cbor_reply(inner: &[u8]) -> Vec<u8> {
    let mut encoder = Encoder::new(Vec::new());
    encoder
        .array(1)
        .unwrap()
        .tag(minicbor::data::IanaTag::Cbor)
        .unwrap()
        .bytes(inner)
        .unwrap();
    encoder.into_writer()
}

#[test]
fn reads_an_era_back_to_the_same_bytes() {
    assert_eq!(Query::CurrentEra.judge(&[0x07]), Verdict::Same { len: 1 });
}

#[test]
fn names_the_first_byte_where_the_re_encoding_differs() {
    assert_eq!(
        Query::CurrentEra.judge(&[0x18, 0x07]),
        Verdict::Differs {
            ours: 1,
            theirs: 2,
            at: 0
        }
    );
}

#[test]
fn names_trailing_bytes_as_a_difference() {
    assert_eq!(
        Query::CurrentEra.judge(&[0x07, 0x00]),
        Verdict::Differs {
            ours: 1,
            theirs: 2,
            at: 1
        }
    );
}

#[test]
fn reports_pallas_refusal_of_a_reply() {
    let Verdict::Refused(error) = Query::CurrentPParams.judge(&[0x80]) else {
        panic!("an empty array is not a pparams reply");
    };
    assert!(!error.is_empty());
}

#[test]
fn reports_an_empty_reply_as_refused() {
    assert!(matches!(Query::CurrentEra.judge(&[]), Verdict::Refused(_)));
}

/// A type whose decoder panics.
struct Panics;

impl<'b> Decode<'b, ()> for Panics {
    fn decode(_: &mut Decoder<'b>, _: &mut ()) -> Result<Self, minicbor::decode::Error> {
        panic!("a decoder that panics")
    }
}

impl Encode<()> for Panics {
    fn encode<W: minicbor::encode::Write>(
        &self,
        _: &mut Encoder<W>,
        _: &mut (),
    ) -> Result<(), minicbor::encode::Error<W::Error>> {
        Ok(())
    }
}

#[test]
fn reports_a_decoder_panic_as_refused() {
    let Verdict::Refused(error) = verdict::<Panics>(&[0x00]) else {
        panic!("a panic is a refusal");
    };
    assert!(error.contains("a decoder that panics"), "{error}");
}

/// The verdict the live check gives the week 49 parameters, which pallas reads
/// as 46 fields while the node sends 54.
#[test]
fn refuses_the_week_49_protocol_parameters_by_their_field_count() {
    let found = Query::CurrentPParams.judge(&get_cbor_reply(PPARAMS_W49));
    let Verdict::Refused(error) = &found else {
        panic!("expected a refusal, found {found:?}");
    };
    assert!(
        error.contains("expected 46") && error.contains("54"),
        "{error}"
    );
    let printed = line(Query::CurrentPParams, &found);
    assert!(printed.starts_with("FAIL GetCurrentPParams "), "{printed}");
    assert!(printed.contains("found an array of 54"), "{printed}");
}

#[test]
fn reads_week_49_outputs_back_to_the_same_bytes() {
    for inner in [UTXO_V2_REFS_W49, UTXO_V3_REFS_W49] {
        let reply = get_cbor_reply(inner);
        assert_eq!(
            Query::UTxOWhole.judge(&reply),
            Verdict::Same { len: reply.len() }
        );
    }
}

#[test]
fn names_a_wrong_tag_around_the_outputs_as_a_difference() {
    let mut reply = get_cbor_reply(UTXO_V2_REFS_W49);
    reply[2] = 0x19;
    assert_eq!(
        Query::UTxOWhole.judge(&reply),
        Verdict::Differs {
            ours: reply.len(),
            theirs: reply.len(),
            at: 2
        }
    );
}

#[test]
fn prints_pass_with_the_type_read_as() {
    let printed = line(Query::UTxOWhole, &Verdict::Same { len: 3 });
    assert_eq!(
        printed,
        "PASS GetUTxOWhole read as (CborWrap<dijkstra::UTxOWhole>,): 3 bytes re-encode the same"
    );
}

#[test]
fn prints_a_difference_as_fail() {
    let printed = line(
        Query::UTxOWhole,
        &Verdict::Differs {
            ours: 5,
            theirs: 6,
            at: 2,
        },
    );
    assert_eq!(
        printed,
        "FAIL GetUTxOWhole read as (CborWrap<dijkstra::UTxOWhole>,): re-encoding differs, 5 bytes against the node's 6, first difference at byte 2"
    );
}

#[test]
fn prints_cannot_tell_as_fail() {
    let printed = line(Query::ChainPoint, &Verdict::CannotTell("no reply".into()));
    assert_eq!(
        printed,
        "FAIL GetChainPoint read as Point: cannot tell, no reply"
    );
}

#[test]
fn exits_0_only_when_every_reply_passed() {
    assert_eq!(
        exit_code(&[Verdict::Same { len: 1 }, Verdict::Same { len: 2 }]),
        0
    );
    assert_eq!(
        exit_code(&[Verdict::Same { len: 1 }, Verdict::Refused("x".into())]),
        1
    );
    assert_eq!(
        exit_code(&[
            Verdict::Differs {
                ours: 1,
                theirs: 2,
                at: 0
            },
            Verdict::Same { len: 1 }
        ]),
        1
    );
    assert_eq!(
        exit_code(&[
            Verdict::Refused("x".into()),
            Verdict::CannotTell("y".into())
        ]),
        2
    );
    assert_eq!(exit_code(&[]), 2);
}

#[tokio::test(start_paused = true)]
async fn waits_until_an_attempt_succeeds() {
    let tries = Cell::new(0);
    let found = wait_for(Duration::from_secs(10), Duration::from_secs(1), || {
        tries.set(tries.get() + 1);
        let now = tries.get();
        async move {
            if now < 3 {
                Err(format!("try {now}"))
            } else {
                Ok(now)
            }
        }
    })
    .await;
    assert_eq!(found, Ok(3));
}

#[tokio::test(start_paused = true)]
async fn gives_the_last_reason_when_the_wait_runs_out() {
    let tries = Cell::new(0);
    let found: Result<(), String> =
        wait_for(Duration::from_secs(10), Duration::from_secs(1), || {
            tries.set(tries.get() + 1);
            let now = tries.get();
            async move { Err(format!("try {now}")) }
        })
        .await;
    let reason = found.unwrap_err();
    assert!(reason.starts_with("waited 10s"), "{reason}");
    assert!(
        reason.ends_with(&format!("try {}", tries.get())),
        "{reason}"
    );
    assert!(tries.get() > 1);
}

#[test]
fn sends_every_query_once_in_order() {
    let names: Vec<_> = Query::ALL.iter().map(|query| query.name()).collect();
    assert_eq!(
        names,
        [
            "GetCurrentEra",
            "GetChainPoint",
            "GetChainBlockNo",
            "GetEpochNo",
            "GetCurrentPParams",
            "GetUTxOWhole"
        ]
    );
}
