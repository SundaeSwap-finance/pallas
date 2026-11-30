//! The Conway values of the cardano-cbor-dataset read by a build of pallas
//! without `unstable`, each compared with the snapshot of its reading.
#![cfg(not(feature = "unstable"))]

#[allow(dead_code)]
#[macro_use]
#[path = "../dataset/mod.rs"]
mod dataset;
#[path = "../dataset_conway/rules.rs"]
mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;

use dataset::{Era, Reader, corpus};
use ledger_oracle_judge::comparison::catch;
use pallas_crypto::hash::Hasher;

const CONWAY: Era = Era {
    dir: "conway",
    generator_table: "conwayRules",
    rules: rules::RULES,
    differences: &[],
};

/// The environment variable that, set to 1 outside a CI run, writes the snapshot from this build.
const UPDATE: &str = "UPDATE_SNAPSHOTS";

/// The environment variable that, set to anything but empty, 0 or false, marks a CI run.
const CI: &str = "CI";

/// What a run does with the snapshot file.
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// Compares this build's readings with the file.
    Compare,
    /// Writes this build's readings to the file.
    Write,
}

/// The mode the values of `UPDATE_SNAPSHOTS` and `CI` select, or why they select none.
fn mode(update: Result<String, std::env::VarError>, ci: Option<String>) -> Result<Mode, String> {
    let ci = ci.filter(|value| !matches!(value.as_str(), "" | "0" | "false"));
    match (update.as_deref(), ci) {
        (Err(std::env::VarError::NotPresent), _) => Ok(Mode::Compare),
        (Ok("1"), Some(ci)) => Err(format!(
            "{UPDATE}=1 is refused while {CI} is {ci:?}, because a CI run checks the snapshot"
        )),
        (Ok("1"), None) => Ok(Mode::Write),
        (other, _) => Err(format!(
            "{UPDATE} is {other:?}, and only 1 writes the snapshot"
        )),
    }
}

/// The number of leading bytes of an encoding's BLAKE2b-256 digest a snapshot holds.
const DIGEST: usize = 8;

/// What a build of pallas makes of one sample.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// The sample's first `read` bytes read as a value whose encoding has
    /// `length` bytes and begins its digest with `digest`.
    Writes {
        read: usize,
        length: usize,
        digest: [u8; DIGEST],
    },
    /// The sample's first `read` bytes read as a value that fails to encode.
    Unwritable { read: usize },
    /// The sample is refused.
    Refuses,
    /// The reading panics.
    Panics,
}

impl Outcome {
    fn written(read: usize, bytes: &[u8]) -> Self {
        let hash = Hasher::<256>::hash(bytes);
        let mut digest = [0; DIGEST];
        digest.copy_from_slice(&hash[..DIGEST]);
        Outcome::Writes {
            read,
            length: bytes.len(),
            digest,
        }
    }

    fn to_fields(&self) -> String {
        match self {
            Outcome::Writes {
                read,
                length,
                digest,
            } => format!("writes\t{read}\t{length}\t{}", hex::encode(digest)),
            Outcome::Unwritable { read } => format!("unwritable\t{read}"),
            Outcome::Refuses => "refuses".to_owned(),
            Outcome::Panics => "panics".to_owned(),
        }
    }

    fn from_fields(fields: &[&str]) -> Result<Self, String> {
        let count = |text: &str| {
            text.parse::<usize>()
                .map_err(|_| format!("not a count: {text}"))
        };
        match fields {
            ["writes", read, length, digest] => Ok(Outcome::Writes {
                read: count(read)?,
                length: count(length)?,
                digest: hex::decode(digest)
                    .ok()
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| format!("not a digest of {DIGEST} bytes: {digest}"))?,
            }),
            ["unwritable", read] => Ok(Outcome::Unwritable { read: count(read)? }),
            ["refuses"] => Ok(Outcome::Refuses),
            ["panics"] => Ok(Outcome::Panics),
            _ => Err(format!("not an outcome: {}", fields.join("\t"))),
        }
    }
}

/// The outcome of each sample of an era by the sample's path, with the corpus
/// commit it was read at.
#[derive(Debug, PartialEq)]
struct Snapshot {
    corpus: String,
    samples: BTreeMap<String, Outcome>,
}

impl Snapshot {
    fn to_text(&self) -> String {
        let mut text = format!("corpus\t{}\n", self.corpus);
        for (path, outcome) in &self.samples {
            text.push_str(&format!("{path}\t{}\n", outcome.to_fields()));
        }
        text
    }

    fn from_text(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let corpus = lines
            .next()
            .and_then(|line| line.strip_prefix("corpus\t"))
            .ok_or_else(|| "the snapshot does not begin with its corpus commit".to_owned())?
            .to_owned();
        let mut samples = BTreeMap::new();
        for (n, line) in lines.enumerate() {
            let fields: Vec<&str> = line.split('\t').collect();
            let outcome =
                Outcome::from_fields(&fields[1..]).map_err(|e| format!("line {}: {e}", n + 2))?;
            if samples.insert(fields[0].to_owned(), outcome).is_some() {
                return Err(format!("line {}: {} is named twice", n + 2, fields[0]));
            }
        }
        Ok(Snapshot { corpus, samples })
    }
}

/// The rule a sample's path names first.
fn rule_of(path: &str) -> &str {
    path.split('/').next().unwrap_or_default()
}

/// A build's readings compared with the snapshot: the count of samples and
/// of differing samples per rule, each differing sample, and each failure.
#[derive(Debug, Default)]
struct Comparison {
    rules: BTreeMap<String, (usize, usize)>,
    samples: usize,
    differing: Vec<String>,
    failures: Vec<String>,
}

fn compare(snapshot: &Snapshot, build: &Snapshot) -> Comparison {
    let mut comparison = Comparison::default();
    if snapshot.corpus != build.corpus {
        comparison.failures.push(format!(
            "the snapshot read corpus {}, this build corpus {}",
            snapshot.corpus, build.corpus
        ));
    }
    let paths: BTreeSet<&String> = snapshot
        .samples
        .keys()
        .chain(build.samples.keys())
        .collect();
    comparison.samples = paths.len();
    if paths.is_empty() {
        comparison.failures.push("no sample is read".to_owned());
    }
    for path in paths {
        let counts = comparison
            .rules
            .entry(rule_of(path).to_owned())
            .or_default();
        counts.0 += 1;
        let line = match (snapshot.samples.get(path), build.samples.get(path)) {
            (Some(s), Some(b)) if s == b => continue,
            (Some(s), Some(b)) => format!(
                "{path}: snapshot {}, this build {}",
                s.to_fields(),
                b.to_fields()
            ),
            (Some(_), None) => format!("{path}: in the snapshot only"),
            (None, _) => format!("{path}: read by this build only"),
        };
        counts.1 += 1;
        comparison.differing.push(line);
    }
    for (rule, (samples, differing)) in &comparison.rules {
        if *differing > 0 {
            comparison.failures.push(format!(
                "rule {rule}: {differing} of {samples} samples differ from the snapshot"
            ));
        }
    }
    comparison
}

/// What this build of pallas makes of a sample read by `read`.
fn outcome(read: dataset::Read, input: &[u8]) -> Outcome {
    match catch(AssertUnwindSafe(|| read(input))) {
        Err(_) => Outcome::Panics,
        Ok(Err(_)) => Outcome::Refuses,
        Ok(Ok(reading)) => match reading.encoding {
            Ok(bytes) => Outcome::written(reading.consumed, &bytes),
            Err(_) => Outcome::Unwritable {
                read: reading.consumed,
            },
        },
    }
}

/// This build's outcome for every sample of an era's typed rules and why
/// pallas has no type for each other rule.
fn read_era(era: &Era) -> (Snapshot, BTreeMap<String, String>) {
    let tree = dataset::tree();
    let pin = corpus::checked_out_pin(&tree, dataset::SUBMODULE).unwrap_or_else(|e| panic!("{e}"));
    let corpus_dir = tree.join(dataset::SUBMODULE);
    let source = std::fs::read_to_string(corpus_dir.join("app/Generation/EraSpec.hs"))
        .unwrap_or_else(|e| panic!("the generator source: {e}"));
    let generator =
        corpus::generator_rules(&source, era.generator_table).unwrap_or_else(|e| panic!("{e}"));
    let era_dir = corpus_dir.join("dataset").join(era.dir);
    let dirs = corpus::rule_dirs(&era_dir).unwrap_or_else(|e| panic!("{e}"));
    let failures = dataset::checked_rules(&generator, &dirs, era.rules);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let readers: BTreeMap<&str, Reader> = era.rules.iter().copied().collect();
    let mut samples = BTreeMap::new();
    let mut untyped = BTreeMap::new();
    for rule in &dirs {
        let read = match readers[rule.as_str()] {
            Reader::Type(t) => t.normalized,
            Reader::NoType { why } | Reader::Owned { why, .. } => {
                untyped.insert(rule.clone(), why.to_owned());
                continue;
            }
        };
        let (_, rows) =
            corpus::rule_rows(rule, &era_dir.join(rule)).unwrap_or_else(|e| panic!("{e}"));
        for row in rows {
            let path = row.variant.expect("a corpus row names its sample");
            samples.insert(path, outcome(read, &row.input));
        }
    }
    (
        Snapshot {
            corpus: pin,
            samples,
        },
        untyped,
    )
}

fn run(era: &'static Era) {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/stable_{}/snapshot.tsv", era.dir));
    let mode =
        mode(std::env::var(UPDATE), std::env::var(CI).ok()).unwrap_or_else(|e| panic!("{e}"));
    let (build, untyped) = read_era(era);
    match mode {
        Mode::Write => {
            assert!(!build.samples.is_empty(), "this build read no sample");
            std::fs::write(&file, build.to_text())
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            println!(
                "wrote {} samples of corpus {} to {}",
                build.samples.len(),
                build.corpus,
                file.display()
            );
        }
        Mode::Compare => {
            let text = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            let snapshot =
                Snapshot::from_text(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            report(era, &snapshot, &build, &untyped);
        }
    }
}

fn report(era: &Era, snapshot: &Snapshot, build: &Snapshot, untyped: &BTreeMap<String, String>) {
    let comparison = compare(snapshot, build);
    println!(
        "cardano-cbor-dataset {} {}, read without unstable",
        build.corpus, era.dir
    );
    println!("{:<36} {:>7} {:>7}", "rule", "samples", "differ");
    for (rule, (samples, differing)) in &comparison.rules {
        println!("{rule:<36} {samples:>7} {differing:>7}");
    }
    for (rule, why) in untyped {
        println!("{rule:<36} not compared, no pallas type: {why}");
    }
    const SHOWN: usize = 200;
    for line in comparison.differing.iter().take(SHOWN) {
        println!("{line}");
    }
    if comparison.differing.len() > SHOWN {
        println!("and {} more", comparison.differing.len() - SHOWN);
    }
    let summary = format!(
        "stable {}: {} of {} samples differ from the snapshot",
        era.dir,
        comparison.differing.len(),
        comparison.samples
    );
    println!("{summary}");
    let mut failures = comparison.failures;
    if !failures.is_empty() {
        println!("a change this build makes on purpose is written to the snapshot with {UPDATE}=1");
        failures.push(summary);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn pallas_reads_the_conway_dataset_as_the_snapshot_records() {
    dataset::on_large_stack(|| run(&CONWAY));
}

#[cfg(test)]
fn snapshot(samples: &[(&str, Outcome)]) -> Snapshot {
    Snapshot {
        corpus: "5f2fe7ed".to_owned(),
        samples: samples
            .iter()
            .map(|(p, o)| (p.to_string(), o.clone()))
            .collect(),
    }
}

#[test]
fn equal_readings_differ_nowhere() {
    let samples = [
        ("coin/valid/1", Outcome::written(1, &[0x01])),
        ("coin/invalid-zap-1/1", Outcome::Refuses),
        ("relay/valid/1", Outcome::written(4, &[0x82, 0x02, 0x60])),
    ];
    let comparison = compare(&snapshot(&samples), &snapshot(&samples));
    assert_eq!(comparison.differing, Vec::<String>::new());
    assert_eq!(comparison.failures, Vec::<String>::new());
    assert_eq!(comparison.samples, 3);
    assert_eq!(comparison.rules["coin"], (2, 0));
}

#[test]
fn a_changed_verdict_differs() {
    let recorded = snapshot(&[("credential/valid/1", Outcome::Refuses)]);
    let build = snapshot(&[("credential/valid/1", Outcome::written(3, &[0x80]))]);
    let comparison = compare(&recorded, &build);
    assert_eq!(comparison.differing.len(), 1);
    assert_eq!(
        comparison.failures,
        ["rule credential: 1 of 1 samples differ from the snapshot"]
    );
}

#[test]
fn changed_bytes_read_or_written_differ() {
    let recorded = snapshot(&[
        ("value/valid/1", Outcome::written(3, &[0x01])),
        ("value/valid/2", Outcome::written(3, &[0x01])),
        ("value/valid/3", Outcome::written(3, &[0x01])),
    ]);
    let build = snapshot(&[
        ("value/valid/1", Outcome::written(3, &[0x02])),
        ("value/valid/2", Outcome::written(2, &[0x01])),
        ("value/valid/3", Outcome::Unwritable { read: 3 }),
    ]);
    let comparison = compare(&recorded, &build);
    assert_eq!(comparison.differing.len(), 3);
    assert_eq!(comparison.rules["value"], (3, 3));
}

#[test]
fn a_sample_one_side_lacks_differs() {
    let recorded = snapshot(&[
        ("coin/valid/1", Outcome::written(1, &[0x01])),
        ("coin/valid/3", Outcome::written(1, &[0x03])),
    ]);
    let build = snapshot(&[
        ("coin/valid/1", Outcome::written(1, &[0x01])),
        ("coin/valid/2", Outcome::written(1, &[0x02])),
    ]);
    assert_eq!(
        compare(&recorded, &build).differing,
        [
            "coin/valid/2: read by this build only",
            "coin/valid/3: in the snapshot only"
        ]
    );
}

#[test]
fn readings_with_no_sample_fail() {
    let comparison = compare(&snapshot(&[]), &snapshot(&[]));
    assert_eq!(comparison.failures, ["no sample is read"]);
}

#[test]
fn readings_of_another_corpus_fail() {
    let recorded = snapshot(&[("coin/valid/1", Outcome::written(1, &[0x01]))]);
    let mut build = snapshot(&[("coin/valid/1", Outcome::written(1, &[0x01]))]);
    build.corpus = "00000000".to_owned();
    assert_eq!(
        compare(&recorded, &build).failures,
        ["the snapshot read corpus 5f2fe7ed, this build corpus 00000000"]
    );
}

#[test]
fn a_snapshot_reads_back_as_written() {
    let written = snapshot(&[
        ("coin/valid/1", Outcome::written(1, &[0x01])),
        ("coin/valid/2", Outcome::Unwritable { read: 1 }),
        ("coin/invalid-zap-1/1", Outcome::Refuses),
        ("coin/invalid-zap-1/2", Outcome::Panics),
    ]);
    assert_eq!(Snapshot::from_text(&written.to_text()), Ok(written));
}

#[test]
fn a_malformed_snapshot_is_refused() {
    for text in [
        "coin/valid/1\trefuses\n",
        "corpus\t5f2fe7ed\ncoin/valid/1\twrites\t1\n",
        "corpus\t5f2fe7ed\ncoin/valid/1\twrites\t1\t1\t00\n",
        "corpus\t5f2fe7ed\ncoin/valid/1\tagrees\n",
        "corpus\t5f2fe7ed\ncoin/valid/1\trefuses\ncoin/valid/1\tpanics\n",
    ] {
        assert!(Snapshot::from_text(text).is_err(), "{text:?}");
    }
}

#[test]
fn a_run_outside_ci_writes_the_snapshot_when_asked() {
    for ci in [None, Some(""), Some("0"), Some("false")] {
        let ci = ci.map(str::to_owned);
        assert_eq!(
            mode(Ok("1".to_owned()), ci.clone()),
            Ok(Mode::Write),
            "{ci:?}"
        );
    }
}

#[test]
fn a_run_not_asked_to_write_compares_in_or_out_of_ci() {
    for ci in [None, Some("true")] {
        let ci = ci.map(str::to_owned);
        let update = Err(std::env::VarError::NotPresent);
        assert_eq!(mode(update, ci.clone()), Ok(Mode::Compare), "{ci:?}");
    }
}

#[test]
fn a_ci_run_refuses_to_write_the_snapshot() {
    for ci in ["true", "1", "yes"] {
        assert!(
            mode(Ok("1".to_owned()), Some(ci.to_owned())).is_err(),
            "{ci}"
        );
    }
}

#[test]
fn an_update_value_other_than_1_is_refused() {
    for update in ["", "0", "true"] {
        assert!(mode(Ok(update.to_owned()), None).is_err(), "{update}");
    }
}
