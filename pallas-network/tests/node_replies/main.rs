//! Local state query replies a node wrote, decoded by pallas and encoded again
//! from the decoded value.
#![cfg(feature = "unstable")]

mod differences;

use std::collections::BTreeMap;
use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use differences::Known;
use ledger_oracle_judge::comparison::{
    Allowance, Allowed, Answer, Disagreement, Outcome, Owner, Reference, catch, judge,
};
use pallas_codec::minicbor::{self, Decode, Decoder, Encode, data::Type};
use pallas_codec::utils::CborWrap;
use pallas_network::miniprotocols::Point;
use pallas_network::miniprotocols::localstate::queries_v16::{self as q, dijkstra};
use serde_json::Value as Json;

/// The directory of replies, one directory per writing.
const REPLIES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../test_data/node-replies");

/// The note of a directory, naming the era its replies were written in.
const SOURCE: &str = "source.json";

/// The era number of Dijkstra.
const DIJKSTRA: q::Era = 7;

/// pallas's answer for a reply: its encoding of the decoded value, or the
/// decoder's message.
type Reply = Answer<Vec<u8>, String>;

/// A local state query a reply file answers, named by the file name up to its
/// first `-` or `.`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Query {
    CurrentEra,
    ChainPoint,
    ChainBlockNo,
    EpochNo,
    CurrentPParams,
    UTxOWhole,
    UTxOByAddress,
}

impl Query {
    const ALL: [Query; 7] = [
        Query::CurrentEra,
        Query::ChainPoint,
        Query::ChainBlockNo,
        Query::EpochNo,
        Query::CurrentPParams,
        Query::UTxOWhole,
        Query::UTxOByAddress,
    ];

    /// The query's name in the node's local state query protocol.
    fn name(self) -> &'static str {
        match self {
            Query::CurrentEra => "GetCurrentEra",
            Query::ChainPoint => "GetChainPoint",
            Query::ChainBlockNo => "GetChainBlockNo",
            Query::EpochNo => "GetEpochNo",
            Query::CurrentPParams => "GetCurrentPParams",
            Query::UTxOWhole => "GetUTxOWhole",
            Query::UTxOByAddress => "GetUTxOByAddress",
        }
    }

    /// The query whose name opens `file`.
    fn of_file(file: &str) -> Option<Query> {
        let stem = file.split(['-', '.']).next()?;
        Query::ALL.into_iter().find(|query| query.name() == stem)
    }

    /// pallas's answer for `reply` to this query in `era`, or why there is no
    /// decoder for it.
    fn answer(self, era: q::Era, reply: &[u8]) -> Result<Reply, String> {
        match era {
            DIJKSTRA => Ok(match self {
                Query::CurrentEra => reencode::<q::Era>(reply),
                Query::ChainPoint => reencode::<Point>(reply),
                Query::ChainBlockNo => reencode::<q::ChainBlockNumber>(reply),
                Query::EpochNo => reencode::<(u32,)>(reply),
                Query::CurrentPParams => reencode::<(CborWrap<dijkstra::ProtocolParam>,)>(reply),
                Query::UTxOWhole => reencode::<(CborWrap<dijkstra::UTxOWhole>,)>(reply),
                Query::UTxOByAddress => reencode::<(CborWrap<dijkstra::UTxOByAddress>,)>(reply),
            }),
            other => Err(format!("no decoder for replies in era {other}")),
        }
    }
}

/// The encoding of `bytes` decoded as `T`, or why pallas does not give one.
fn reencode<T>(bytes: &[u8]) -> Reply
where
    T: for<'b> Decode<'b, ()> + Encode<()>,
{
    match catch(AssertUnwindSafe(|| minicbor::decode::<T>(bytes))) {
        Err(message) => Answer::Panics(message),
        Ok(Err(error)) => Answer::Refuses(error.to_string()),
        Ok(Ok(value)) => match minicbor::to_vec(&value) {
            Ok(ours) => Answer::Accepts(ours),
            Err(error) => Answer::Refuses(format!("the encoder failed, {error}")),
        },
    }
}

/// One directory of replies, as read from disk.
#[derive(Debug, Default)]
struct Directory {
    name: String,
    source: Option<Vec<u8>>,
    files: Vec<(String, Vec<u8>)>,
}

/// Every directory under `root`, in name order.
fn read_all(root: &Path) -> Result<Vec<Directory>, String> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !path.is_dir() {
            return Err(format!("{name} is not a directory of replies"));
        }
        let mut dir = Directory {
            name: name.into_owned(),
            ..Directory::default()
        };
        for file in fs::read_dir(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            let file = file.map_err(|e| e.to_string())?.path();
            let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            if name == SOURCE {
                dir.source = Some(bytes);
            } else {
                dir.files.push((name.into_owned(), bytes));
            }
        }
        dir.files.sort();
        dirs.push(dir);
    }
    dirs.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(dirs)
}

/// What judging every reply found.
#[derive(Debug, Default)]
struct Report {
    judged: usize,
    shown: BTreeMap<usize, Vec<String>>,
    failures: Vec<String>,
}

/// Judges every reply of `dirs`, letting pass a difference `known` lists,
/// and fails each entry of `known` that no reply shows.
fn judge_all(dirs: &[Directory], known: &[Known]) -> Report {
    let mut report = Report::default();
    if dirs.is_empty() {
        report.failures.push("no directory of replies".to_owned());
    }
    for dir in dirs {
        judge_dir(dir, known, &mut report);
    }
    for (i, (query, allowance)) in known.iter().enumerate() {
        if !report.shown.contains_key(&i) {
            report.failures.push(format!(
                "the known difference of {query}, {}, shows in no reply, so its entry goes",
                allowance.allowed
            ));
        }
    }
    report
}

/// Judges every reply of `dir` into `report`.
fn judge_dir(dir: &Directory, known: &[Known], report: &mut Report) {
    let at = &dir.name;
    let era = match dir.source.as_deref().map(era_of) {
        Some(Ok(era)) => era,
        Some(Err(why)) => return report.failures.push(format!("{at}/{SOURCE}: {why}")),
        None => return report.failures.push(format!("{at} has no {SOURCE}")),
    };
    if dir.files.is_empty() {
        report.failures.push(format!("{at} holds no reply"));
    }
    for (file, reply) in &dir.files {
        let at = format!("{at}/{file}");
        let Some(query) = Query::of_file(file) else {
            report.failures.push(format!("{at} names no query"));
            continue;
        };
        if query == Query::CurrentEra && reply.as_slice() != era_reply(era) {
            report
                .failures
                .push(format!("{at} is not the era {era} that {SOURCE} names"));
        }
        let answer = match query.answer(era, reply) {
            Ok(answer) => answer,
            Err(why) => {
                report.failures.push(format!("{at}: {why}"));
                continue;
            }
        };
        report.judged += 1;
        let allowed = known
            .iter()
            .position(|(name, a)| *name == query.name() && (a.shown)(&answer));
        let reference = Reference::Accepts(reply.clone());
        let outcome = judge(
            &reference,
            &answer,
            |_, _| false,
            allowed.map(|i| known[i].1.allowed),
        );
        match (outcome, allowed) {
            (Outcome::Agree, _) => {}
            (Outcome::Allowed(_), Some(i)) => report.shown.entry(i).or_default().push(at),
            _ => report
                .failures
                .push(format!("{at}: {}", detail(query, reply, &answer))),
        }
    }
}

/// The era `source` names.
fn era_of(source: &[u8]) -> Result<q::Era, String> {
    let note: Json = serde_json::from_slice(source).map_err(|e| e.to_string())?;
    note.get("era")
        .and_then(Json::as_u64)
        .and_then(|era| q::Era::try_from(era).ok())
        .ok_or_else(|| format!("names no era: {note}"))
}

/// The node's GetCurrentEra reply for `era`.
fn era_reply(era: q::Era) -> Vec<u8> {
    minicbor::to_vec(era).expect("an era encodes")
}

/// What differs between `reply` and pallas's `answer` for it, output by output
/// for a UTxO reply.
fn detail(query: Query, reply: &[u8], answer: &Reply) -> String {
    let mut text = difference(reply, answer);
    if matches!(query, Query::UTxOWhole | Query::UTxOByAddress) {
        match outputs_that_differ(reply) {
            Ok(outputs) => {
                for output in outputs {
                    text.push_str("\n  ");
                    text.push_str(&output);
                }
            }
            Err(error) => text.push_str(&format!("\n  the outputs cannot be told apart, {error}")),
        }
    }
    text
}

/// What differs between `bytes` and pallas's `answer` for them.
fn difference(bytes: &[u8], answer: &Reply) -> String {
    match answer {
        Answer::Accepts(ours) => {
            let at = ours
                .iter()
                .zip(bytes)
                .position(|(a, b)| a != b)
                .unwrap_or(ours.len().min(bytes.len()));
            format!(
                "pallas re-encodes {} bytes against the node's {}, first difference at byte {at}",
                ours.len(),
                bytes.len()
            )
        }
        Answer::Refuses(error) => format!("pallas refuses them, {error}"),
        Answer::Panics(message) => format!("pallas panics, {message}"),
    }
}

/// Each output of a UTxO reply that pallas does not read back to the node's
/// bytes, named by its input and address.
fn outputs_that_differ(reply: &[u8]) -> Result<Vec<String>, minicbor::decode::Error> {
    let mut d = Decoder::new(reply);
    d.array()?;
    d.tag()?;
    let outputs = d.bytes()?;
    let mut d = Decoder::new(outputs);
    let count = d.map()?;
    let mut found = Vec::new();
    let mut seen = 0;
    while match count {
        Some(n) => seen < n,
        None => d.datatype()? != Type::Break,
    } {
        let start = d.position();
        d.skip()?;
        let middle = d.position();
        d.skip()?;
        let end = d.position();
        seen += 1;
        let (input, output) = (&outputs[start..middle], &outputs[middle..end]);
        for (part, bytes, answer) in [
            ("input", input, reencode::<q::UTxO>(input)),
            (
                "output",
                output,
                reencode::<dijkstra::TransactionOutput>(output),
            ),
        ] {
            if answer != Answer::Accepts(bytes.to_vec()) {
                found.push(format!(
                    "output {} at address {}, its {part}: {}",
                    input_name(input),
                    address_hex(output),
                    difference(bytes, &answer)
                ));
            }
        }
    }
    Ok(found)
}

/// An output's input as `transaction#index`, or its bytes in hex.
fn input_name(input: &[u8]) -> String {
    match minicbor::decode::<q::UTxO>(input) {
        Ok(utxo) => format!("{}#{}", utxo.transaction_id, u64::from(utxo.index)),
        Err(_) => hex::encode(input),
    }
}

/// The address an output holds in hex, read from either output form.
fn address_hex(output: &[u8]) -> String {
    let mut d = Decoder::new(output);
    let address = match d.datatype() {
        Ok(Type::Array | Type::ArrayIndef) => d.array().and_then(|_| d.bytes()),
        Ok(Type::Map | Type::MapIndef) => d.map().and_then(|_| {
            loop {
                match d.u8()? {
                    0 => break d.bytes(),
                    _ => d.skip()?,
                }
            }
        }),
        _ => Err(minicbor::decode::Error::message("not an output")),
    };
    address.map_or_else(|e| format!("unknown ({e})"), hex::encode)
}

#[test]
fn pallas_reads_the_node_replies_back_to_the_same_bytes() {
    let dirs = read_all(Path::new(REPLIES)).expect("the directory of replies reads");
    let report = judge_all(&dirs, differences::KNOWN);
    for (i, files) in &report.shown {
        println!("{}: {}", differences::KNOWN[*i].1.allowed, files.join(", "));
    }
    println!(
        "{} replies in {} directories judged, {} let pass by a known difference",
        report.judged,
        dirs.len(),
        report.shown.values().map(Vec::len).sum::<usize>()
    );
    assert!(report.failures.is_empty(), "{}", report.failures.join("\n"));
}

/// A directory named `written` with the note `source` and `files` given in hex.
fn directory(source: Option<&str>, files: &[(&str, &str)]) -> Directory {
    Directory {
        name: "written".to_owned(),
        source: source.map(|s| s.as_bytes().to_vec()),
        files: files
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), hex::decode(bytes).unwrap()))
            .collect(),
    }
}

/// The note of a directory written in Dijkstra.
const ERA_7: Option<&str> = Some(r#"{"era": 7}"#);

#[test]
fn a_reply_read_back_to_its_bytes_passes() {
    let dirs = [directory(
        ERA_7,
        &[("GetEpochNo.cbor", "811827"), ("GetCurrentEra.cbor", "07")],
    )];
    let report = judge_all(&dirs, &[]);
    assert_eq!((report.judged, report.failures), (2, Vec::<String>::new()));
}

#[test]
fn a_known_difference_no_reply_shows_fails() {
    let dirs = [directory(ERA_7, &[("GetChainBlockNo.cbor", "820119a02d")])];
    let report = judge_all(&dirs, &[REFUSED_BLOCK_NUMBER]);
    assert_eq!(
        report.failures,
        [
            "the known difference of GetChainBlockNo, a chain block number reply is refused (defect: pallas refuses the reply), shows in no reply, so its entry goes"
        ]
    );
}

/// A difference shown by a chain block number reply pallas refuses.
const REFUSED_BLOCK_NUMBER: Known = (
    "GetChainBlockNo",
    Allowance {
        allowed: Allowed::new(
            "a chain block number reply is refused",
            Disagreement::Refuses,
            Owner::Defect {
                defect: "pallas refuses the reply",
            },
        ),
        shown: |answer| matches!(answer, Answer::Refuses(_)),
    },
);

#[test]
fn a_known_difference_a_reply_shows_passes() {
    let dirs = [directory(ERA_7, &[("GetChainBlockNo.cbor", "8100")])];
    let report = judge_all(&dirs, &[REFUSED_BLOCK_NUMBER]);
    assert_eq!(report.failures, Vec::<String>::new());
    assert_eq!(report.shown[&0], ["written/GetChainBlockNo.cbor"]);
}

#[test]
fn a_reply_read_back_to_other_bytes_fails() {
    let dirs = [directory(ERA_7, &[("GetEpochNo.cbor", "811a00000027")])];
    let report = judge_all(&dirs, &[]);
    assert_eq!(
        report.failures,
        [
            "written/GetEpochNo.cbor: pallas re-encodes 3 bytes against the node's 6, first difference at byte 1"
        ]
    );
}

#[test]
fn a_directory_without_its_note_fails() {
    let report = judge_all(&[directory(None, &[("GetEpochNo.cbor", "811827")])], &[]);
    assert_eq!(report.failures, ["written has no source.json"]);
}

#[test]
fn a_file_naming_no_query_fails() {
    let report = judge_all(&[directory(ERA_7, &[("GetTip.cbor", "80")])], &[]);
    assert_eq!(report.failures, ["written/GetTip.cbor names no query"]);
}

#[test]
fn an_era_reply_other_than_the_note_fails() {
    let report = judge_all(&[directory(ERA_7, &[("GetCurrentEra.cbor", "06")])], &[]);
    assert_eq!(
        report.failures,
        ["written/GetCurrentEra.cbor is not the era 7 that source.json names"]
    );
}

#[test]
fn an_era_without_decoders_fails() {
    let report = judge_all(
        &[directory(
            Some(r#"{"era": 6}"#),
            &[("GetEpochNo.cbor", "811827")],
        )],
        &[],
    );
    assert_eq!(
        report.failures,
        ["written/GetEpochNo.cbor: no decoder for replies in era 6"]
    );
}

#[test]
fn no_directory_fails() {
    assert_eq!(judge_all(&[], &[]).failures, ["no directory of replies"]);
}

#[test]
fn a_utxo_reply_names_each_output_read_back_to_other_bytes() {
    let id = "11".repeat(32);
    let read_back = format!("825820{id}00a200416101182a");
    let not_read_back = format!("825820{id}01a2011a0000002a004162");
    let outputs = hex::decode(format!("a2{read_back}{not_read_back}")).unwrap();
    let mut reply = minicbor::Encoder::new(Vec::new());
    reply
        .array(1)
        .unwrap()
        .tag(minicbor::data::Tag::new(24))
        .unwrap()
        .bytes(&outputs)
        .unwrap();
    let dirs = [Directory {
        name: "written".to_owned(),
        source: ERA_7.map(|s| s.as_bytes().to_vec()),
        files: vec![("GetUTxOWhole.cbor".to_owned(), reply.into_writer())],
    }];
    let failures = judge_all(&dirs, &[]).failures;
    assert_eq!(failures.len(), 1, "{failures:?}");
    let lines: Vec<&str> = failures[0].lines().collect();
    assert_eq!(
        lines[1..],
        [format!(
            "  output {id}#1 at address 62, its output: pallas re-encodes 10 bytes against the node's 10, first difference at byte 1"
        )]
    );
}
