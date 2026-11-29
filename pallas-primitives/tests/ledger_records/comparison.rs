//! One implementation layer compared with its reference on recorded inputs: the
//! records, the outcome of each input, the owner of each allowed difference and
//! the per class tally a run passes or fails by.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    panic::AssertUnwindSafe,
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Decode,
    Validation,
    Mapping,
    Networking,
}

impl Layer {
    pub fn name(self) -> &'static str {
        match self {
            Layer::Decode => "decode",
            Layer::Validation => "validation",
            Layer::Mapping => "mapping",
            Layer::Networking => "networking",
        }
    }

    pub fn from_name(name: &str) -> Option<Layer> {
        [
            Layer::Decode,
            Layer::Validation,
            Layer::Mapping,
            Layer::Networking,
        ]
        .into_iter()
        .find(|l| l.name() == name)
    }
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Disagreement {
    Accepts,
    Refuses,
    OtherReason,
    Values,
}

impl Disagreement {
    pub const ALL: [Disagreement; 4] = [
        Disagreement::Accepts,
        Disagreement::Refuses,
        Disagreement::OtherReason,
        Disagreement::Values,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Disagreement::Accepts => "accepts",
            Disagreement::Refuses => "refuses",
            Disagreement::OtherReason => "other reason",
            Disagreement::Values => "values",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Commit(&'static str);

impl Commit {
    pub const fn new(hash: &'static str) -> Commit {
        let digits = hash.as_bytes();
        let mut i = 0;
        while i < digits.len() {
            assert!(
                matches!(digits[i], b'0'..=b'9' | b'a'..=b'f'),
                "a commit is 40 lowercase hex digits"
            );
            i += 1;
        }
        assert!(digits.len() == 40, "a commit is 40 lowercase hex digits");
        Commit(hash)
    }
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Merged {
        commit: Commit,
    },
    Rule {
        clause: &'static str,
    },
    Defect {
        defect: &'static str,
    },
    Decision {
        date: &'static str,
        words: &'static str,
    },
}

impl fmt::Display for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Owner::Merged { commit } => write!(f, "accepted by pallas main at {commit}"),
            Owner::Rule { clause } => write!(f, "rule: {clause}"),
            Owner::Defect { defect } => write!(f, "defect: {defect}"),
            Owner::Decision { date, words } => write!(f, "decision of {date}: {words:?}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Allowed {
    name: &'static str,
    allows: Disagreement,
    owner: Owner,
}

impl Allowed {
    pub const fn new(name: &'static str, allows: Disagreement, owner: Owner) -> Self {
        Allowed {
            name,
            allows,
            owner,
        }
    }
}

impl fmt::Display for Allowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.owner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reference<D> {
    Accepts(D),
    Refuses(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer<D, E> {
    Accepts(D),
    Refuses(E),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Agree,
    Disagree(Disagreement),
    Panic(String),
    Allowed(Allowed),
    Timeout,
    Unpaired,
}

pub fn judge<D: PartialEq, E>(
    reference: &Reference<D>,
    answer: &Answer<D, E>,
    same_reason: impl Fn(&str, &E) -> bool,
    allowed: Option<Allowed>,
) -> Outcome {
    let disagreement = match (reference, answer) {
        (Reference::Accepts(want), Answer::Accepts(got)) if want == got => return Outcome::Agree,
        (Reference::Accepts(_), Answer::Accepts(_)) => Disagreement::Values,
        (Reference::Accepts(_), Answer::Refuses(_)) => Disagreement::Refuses,
        (Reference::Refuses(_), Answer::Accepts(_)) => Disagreement::Accepts,
        (Reference::Refuses(reason), Answer::Refuses(error)) if same_reason(reason, error) => {
            return Outcome::Agree;
        }
        (Reference::Refuses(_), Answer::Refuses(_)) => Disagreement::OtherReason,
    };
    match allowed {
        Some(class) if class.allows == disagreement => Outcome::Allowed(class),
        _ => Outcome::Disagree(disagreement),
    }
}

pub struct Allowance<D, E> {
    pub allowed: Allowed,
    pub shown: fn(&Answer<D, E>) -> bool,
}

pub fn catch<T>(f: impl FnOnce() -> T + std::panic::UnwindSafe) -> Result<T, String> {
    std::panic::catch_unwind(f).map_err(|payload| {
        payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic with a non string payload".to_owned())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WholeInput;

impl fmt::Display for WholeInput {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key<A> {
    pub class: String,
    pub axis: A,
}

impl<A> Key<A> {
    pub fn value_kind(&self) -> &str {
        self.class.split(' ').next().unwrap_or_default()
    }
}

impl<A: fmt::Display> fmt::Display for Key<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let axis = self.axis.to_string();
        match axis.is_empty() {
            true => f.write_str(&self.class),
            false => write!(f, "{} {axis}", self.class),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts {
    pub inputs: usize,
    pub agree: usize,
    pub disagree: BTreeMap<Disagreement, usize>,
    pub panic: usize,
    pub allowed: BTreeMap<Allowed, usize>,
    pub timeout: usize,
    pub unpaired: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally<A = WholeInput> {
    layer: Layer,
    classes: BTreeMap<String, BTreeMap<A, Counts>>,
    undeclared: BTreeMap<String, usize>,
}

impl<A: Ord + Clone + fmt::Display> Tally<A> {
    pub fn new<S: AsRef<str>>(layer: Layer, classes: &[S]) -> Self {
        Tally {
            layer,
            classes: classes
                .iter()
                .map(|c| (c.as_ref().to_owned(), BTreeMap::new()))
                .collect(),
            undeclared: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, key: &Key<A>, outcome: &Outcome) {
        let Some(class) = self.classes.get_mut(&key.class) else {
            *self.undeclared.entry(key.class.clone()).or_default() += 1;
            return;
        };
        let counts = class.entry(key.axis.clone()).or_default();
        counts.inputs += 1;
        match outcome {
            Outcome::Agree => counts.agree += 1,
            Outcome::Disagree(d) => *counts.disagree.entry(*d).or_default() += 1,
            Outcome::Panic(_) => counts.panic += 1,
            Outcome::Allowed(class) => *counts.allowed.entry(*class).or_default() += 1,
            Outcome::Timeout => counts.timeout += 1,
            Outcome::Unpaired => counts.unpaired += 1,
        }
    }

    pub fn undeclared(&mut self, class: &str) {
        *self.undeclared.entry(class.to_owned()).or_default() += 1;
    }

    pub fn judged(&self) -> (usize, usize) {
        let counts = self.classes.values().flat_map(BTreeMap::values);
        counts.fold((0, 0), |(n, keys), c| (n + c.inputs, keys + 1))
    }

    pub fn failures(&self) -> Vec<String> {
        let layer = self.layer;
        let mut out = Vec::new();
        if self.judged().0 == 0 {
            out.push(format!("{layer}: no observation judged"));
        }
        for (class, axes) in &self.classes {
            if axes.is_empty() {
                out.push(format!(
                    "{layer}: class {class:?} has no judged observation"
                ));
            }
            for (axis, c) in axes {
                let key = Key {
                    class: class.clone(),
                    axis: axis.clone(),
                }
                .to_string();
                for (d, n) in &c.disagree {
                    out.push(format!(
                        "{layer}: class {key:?} disagrees ({}) {n}",
                        d.name()
                    ));
                }
                for (what, n) in [
                    ("panics", c.panic),
                    ("times out", c.timeout),
                    ("has unpaired observations", c.unpaired),
                ] {
                    if n > 0 {
                        out.push(format!("{layer}: class {key:?} {what} {n}"));
                    }
                }
            }
        }
        for (class, n) in &self.undeclared {
            out.push(format!(
                "{layer}: class {class:?} is not declared, {n} inputs"
            ));
        }
        out
    }

    pub fn unused(&self, listed: &[(&str, Allowed)], declared: &[String]) -> Vec<String> {
        let layer = self.layer;
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for (class, allowed) in listed {
            if !seen.insert(*class) {
                out.push(format!("{layer}: class {class:?} is listed twice"));
            }
            if !declared.iter().any(|d| d == class) {
                out.push(format!("{layer}: listed class {class:?} is not declared"));
                continue;
            }
            let Some(counts) = self.classes.get(*class) else {
                continue;
            };
            let used = counts
                .values()
                .any(|c| c.allowed.get(allowed).is_some_and(|n| *n > 0));
            if !used {
                out.push(format!(
                    "{layer}: listed {allowed} in class {class:?} matched no observation"
                ));
            }
        }
        out
    }
}

impl<A: Ord + Clone + fmt::Display> fmt::Display for Tally<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:<10} {:<32} {:>6} {:>6}",
            "layer", "class", "inputs", "agree"
        )?;
        for d in Disagreement::ALL {
            write!(f, " {:>12}", d.name())?;
        }
        writeln!(f, " {:>6}  allowed with owner", "panic")?;
        let mut stopped = Vec::new();
        for (class, counts) in &self.classes {
            let none = Counts::default();
            let mut rows: Vec<(String, &Counts)> = counts
                .iter()
                .map(|(axis, c)| {
                    let key = Key {
                        class: class.clone(),
                        axis: axis.clone(),
                    };
                    (key.to_string(), c)
                })
                .collect();
            if rows.is_empty() {
                rows.push((class.clone(), &none));
            }
            for (key, c) in rows {
                write!(
                    f,
                    "{:<10} {:<32} {:>6} {:>6}",
                    self.layer.name(),
                    key,
                    c.inputs,
                    c.agree
                )?;
                for d in Disagreement::ALL {
                    write!(f, " {:>12}", c.disagree.get(&d).copied().unwrap_or(0))?;
                }
                let allowed: Vec<String> =
                    c.allowed.iter().map(|(a, n)| format!("{n} {a}")).collect();
                writeln!(f, " {:>6}  {}", c.panic, allowed.join(", "))?;
                if c.timeout > 0 || c.unpaired > 0 {
                    stopped.push((key, c.timeout, c.unpaired));
                }
            }
        }
        for (class, n) in &self.undeclared {
            writeln!(
                f,
                "{:<10} {:<32} {:>6} undeclared",
                self.layer.name(),
                class,
                n
            )?;
        }
        for (key, timeout, unpaired) in stopped {
            writeln!(
                f,
                "{:<10} {:<32} {:>6} timed out, {unpaired} unpaired",
                self.layer.name(),
                key,
                timeout
            )?;
        }
        Ok(())
    }
}

pub struct Expected<A, D> {
    first: (A, Reference<D>),
    rest: Vec<(A, Reference<D>)>,
}

impl<A, D> Expected<A, D> {
    pub fn one(axis: A, reference: Reference<D>) -> Self {
        Expected {
            first: (axis, reference),
            rest: Vec::new(),
        }
    }
}

pub trait ComparedLayer: Send + Sync + 'static {
    const LAYER: Layer;
    const TIME_LIMIT: Duration;
    type Input: Send + 'static;
    type Axis: Ord + Clone + fmt::Display + Send + 'static;
    type Value: PartialEq + fmt::Debug + Send + 'static;
    type Refusal: fmt::Debug + Send + 'static;

    fn input(&self, row: &Row) -> Self::Input;

    fn reference(&self, row: &Row) -> Expected<Self::Axis, Self::Value>;

    #[allow(clippy::type_complexity)]
    fn run(&self, input: &Self::Input) -> Vec<(Self::Axis, Result<Self::Value, Self::Refusal>)>;

    fn same_reason(&self, reason: &str, refusal: &Self::Refusal) -> bool;

    fn allowance(
        &self,
        row: &Row,
        key: &Key<Self::Axis>,
        answer: &Answer<Self::Value, Self::Refusal>,
    ) -> Option<Allowed>;

    fn detail(
        &self,
        row: &Row,
        reference: &Reference<Self::Value>,
        answer: &Answer<Self::Value, Self::Refusal>,
    ) -> String {
        let variant = row.variant.as_deref().unwrap_or("");
        format!(
            "{} {variant}: reference {reference:?}, implementation {answer:?}",
            row.class
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement<'r, A> {
    pub row: &'r Row,
    pub key: Key<A>,
    pub outcome: Outcome,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRun<'r, A> {
    pub tally: Tally<A>,
    pub judgements: Vec<Judgement<'r, A>>,
    failures: Vec<String>,
}

impl<A: Ord + Clone + fmt::Display> LayerRun<'_, A> {
    pub fn failures(&self) -> Vec<String> {
        let mut out = self.failures.clone();
        out.extend(self.tally.failures());
        out
    }
}

impl<A: Ord + Clone + fmt::Display> fmt::Display for LayerRun<'_, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (n, keys) = self.tally.judged();
        write!(f, "{}", self.tally)?;
        writeln!(
            f,
            "{}: {n} observations judged under {keys} keys",
            self.tally.layer
        )
    }
}

pub const KINDS: &str = "REFERENCE_COMPARISON_KINDS";

pub fn kinds_from_env() -> Vec<String> {
    std::env::var(KINDS)
        .unwrap_or_default()
        .split(',')
        .filter(|k| !k.is_empty())
        .map(str::to_owned)
        .collect()
}

fn selected(class: &str, kinds: &[String]) -> bool {
    kinds.is_empty()
        || kinds
            .iter()
            .any(|k| class == k || class.split_once(' ').is_some_and(|(_, change)| change == k))
}

const STACK: usize = 1 << 28;

enum Ended<T> {
    Answered(T),
    Panicked(String),
    TimedOut,
}

fn run_limited<L: ComparedLayer>(layer: &Arc<L>, input: L::Input) -> Ended<Observed<L>> {
    let (send, receive) = mpsc::channel();
    let layer = Arc::clone(layer);
    let spawned = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || {
            let answer = catch(AssertUnwindSafe(|| layer.run(&input)));
            let _ = send.send(answer);
        });
    if let Err(e) = spawned {
        return Ended::Panicked(format!("the run could not start: {e}"));
    }
    match receive.recv_timeout(L::TIME_LIMIT) {
        Ok(Ok(observed)) => Ended::Answered(observed),
        Ok(Err(message)) => Ended::Panicked(message),
        Err(mpsc::RecvTimeoutError::Timeout) => Ended::TimedOut,
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Ended::Panicked("the run ended without an answer".to_owned())
        }
    }
}

type Observed<L> = Vec<(
    <L as ComparedLayer>::Axis,
    Result<<L as ComparedLayer>::Value, <L as ComparedLayer>::Refusal>,
)>;

pub fn compare<'r, L: ComparedLayer>(
    layer: &Arc<L>,
    records: &'r Records,
    kinds: &[String],
) -> LayerRun<'r, L::Axis> {
    let declared: Vec<&String> = records
        .classes()
        .iter()
        .filter(|c| selected(c, kinds))
        .collect();
    let mut run = LayerRun {
        tally: Tally::new(L::LAYER, &declared),
        judgements: Vec::new(),
        failures: Vec::new(),
    };
    if records.layer() != L::LAYER {
        run.failures.push(format!(
            "the records are for {}, not {}",
            records.layer(),
            L::LAYER
        ));
        return run;
    }
    let mut hits: BTreeMap<&str, usize> = kinds.iter().map(|k| (k.as_str(), 0)).collect();
    for row in records.rows() {
        if !records.classes().contains(&row.class) {
            run.tally.undeclared(&row.class);
            continue;
        }
        if !selected(&row.class, kinds) {
            continue;
        }
        for (kind, n) in hits.iter_mut() {
            if selected(&row.class, &[(*kind).to_owned()]) {
                *n += 1;
            }
        }
        let Expected { first, rest } = layer.reference(row);
        let expected = std::iter::once(first).chain(rest).collect();
        judge_row(layer, row, expected, &mut run);
    }
    for (kind, n) in hits {
        if n == 0 {
            run.failures
                .push(format!("{}: filter kind {kind:?} has no input", L::LAYER));
        }
    }
    run
}

fn judge_row<'r, L: ComparedLayer>(
    layer: &Arc<L>,
    row: &'r Row,
    expected: Vec<(L::Axis, Reference<L::Value>)>,
    run: &mut LayerRun<'r, L::Axis>,
) {
    let key = |axis: L::Axis| Key {
        class: row.class.clone(),
        axis,
    };
    let mut observed = match run_limited(layer, layer.input(row)) {
        Ended::Answered(observed) => observed,
        Ended::Panicked(message) => {
            for (axis, _) in expected {
                let outcome = Outcome::Panic(message.clone());
                run.record(row, key(axis), outcome, format!("panics: {message}"));
            }
            return;
        }
        Ended::TimedOut => {
            for (axis, _) in expected {
                let detail = format!("no answer within {:?}", L::TIME_LIMIT);
                run.record(row, key(axis), Outcome::Timeout, detail);
            }
            return;
        }
    };
    for (axis, reference) in expected {
        let Some(at) = observed.iter().position(|(a, _)| *a == axis) else {
            let detail = "the implementation makes no observation under this key".to_owned();
            run.record(row, key(axis), Outcome::Unpaired, detail);
            continue;
        };
        let answer = match observed.remove(at).1 {
            Ok(value) => Answer::Accepts(value),
            Err(refusal) => Answer::Refuses(refusal),
        };
        let key = key(axis);
        let allowed = layer.allowance(row, &key, &answer);
        let outcome = judge(
            &reference,
            &answer,
            |reason, refusal| layer.same_reason(reason, refusal),
            allowed,
        );
        let detail = layer.detail(row, &reference, &answer);
        run.record(row, key, outcome, detail);
    }
    for (axis, _) in observed {
        let detail = "the reference makes no observation under this key".to_owned();
        run.record(row, key(axis), Outcome::Unpaired, detail);
    }
}

impl<'r, A: Ord + Clone + fmt::Display> LayerRun<'r, A> {
    fn record(&mut self, row: &'r Row, key: Key<A>, outcome: Outcome, detail: String) {
        self.tally.add(&key, &outcome);
        self.judgements.push(Judgement {
            row,
            key,
            outcome,
            detail,
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub dump: Value,
    pub encoding: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub class: String,
    pub variant: Option<String>,
    pub input: Vec<u8>,
    pub reference: Reference<Accepted>,
    pub rules: Vec<String>,
    pub site: Option<String>,
    pub mutated: Option<String>,
    pub base: Option<Vec<u8>>,
}

impl Row {
    pub fn change(&self) -> Option<(&str, &str)> {
        let (_, kind) = self.class.split_once(' ')?;
        Some((self.mutated.as_deref()?, kind))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub rule: String,
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coverage {
    layer: Layer,
    counts: BTreeMap<(String, String), usize>,
}

impl Coverage {
    pub fn new(layer: Layer, targets: &[Target], rows: &[Row]) -> Self {
        let mut counts: BTreeMap<(String, String), usize> = targets
            .iter()
            .flat_map(|t| t.kinds.iter().map(|k| ((t.rule.clone(), k.clone()), 0)))
            .collect();
        for (rule, kind) in rows.iter().filter_map(Row::change) {
            if let Some(n) = counts.get_mut(&(rule.to_owned(), kind.to_owned())) {
                *n += 1;
            }
        }
        Coverage { layer, counts }
    }

    pub fn failures(&self) -> Vec<String> {
        self.counts
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|((rule, kind), _)| format!("{}: no input changes {rule} by {kind}", self.layer))
            .collect()
    }
}

impl fmt::Display for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let made = self.counts.values().filter(|n| **n > 0).count();
        writeln!(
            f,
            "{}: {} target changes, {made} made, {} not made",
            self.layer,
            self.counts.len(),
            self.counts.len() - made
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Records {
    generator: String,
    layer: Layer,
    classes: Vec<String>,
    targets: Vec<Target>,
    rows: Vec<Row>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RecordsError {
    #[error("records were written at reference pin {records}, the head vendors {head}")]
    PinDiffers { records: String, head: String },
    #[error("line {line}: {reason}")]
    Malformed { line: usize, reason: String },
    #[error("{path}: {reason}")]
    Unreadable { path: String, reason: String },
}

impl Records {
    pub fn read(text: &str, pin: &str) -> Result<Records, RecordsError> {
        let mut lines = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty());
        let malformed = |line: usize, reason: &str| RecordsError::Malformed {
            line: line + 1,
            reason: reason.to_owned(),
        };
        let (n, header) = lines.next().ok_or_else(|| malformed(0, "no header"))?;
        let header: Value =
            serde_json::from_str(header).map_err(|e| malformed(n, &e.to_string()))?;
        let field = |name: &str| {
            header
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| malformed(n, &format!("header has no {name}")))
        };
        let records_pin = field("reference")?;
        if records_pin != pin {
            return Err(RecordsError::PinDiffers {
                records: records_pin,
                head: pin.to_owned(),
            });
        }
        let classes = header
            .get("classes")
            .and_then(Value::as_array)
            .and_then(|a| a.iter().map(|c| c.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| malformed(n, "header has no class list"))?;
        let names = |v: Option<&Value>| -> Option<Vec<String>> {
            v?.as_array()?
                .iter()
                .map(|x| x.as_str().map(str::to_owned))
                .collect()
        };
        let targets = match header.get("targets") {
            None => Vec::new(),
            Some(t) => t
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .map(|t| {
                            Some(Target {
                                rule: t.get("rule")?.as_str()?.to_owned(),
                                kinds: names(t.get("kinds"))?,
                            })
                        })
                        .collect()
                })
                .ok_or_else(|| malformed(n, "targets is not a list of rules with kinds"))?,
        };
        let mut rows = Vec::new();
        for (n, line) in lines {
            let v: Value = serde_json::from_str(line).map_err(|e| malformed(n, &e.to_string()))?;
            let text = |name: &str| v.get(name).and_then(Value::as_str);
            let class = text("class").ok_or_else(|| malformed(n, "row has no class"))?;
            let input = text("input")
                .and_then(|h| hex::decode(h).ok())
                .ok_or_else(|| malformed(n, "row has no hex input"))?;
            let reference = match v.get("reference") {
                Some(r) => match (r.get("accepts"), r.get("refuses"), r.get("encoding")) {
                    (Some(dump), None, encoding) => Reference::Accepts(Accepted {
                        dump: dump.clone(),
                        encoding: match encoding {
                            None => None,
                            Some(e) => Some(
                                e.as_str()
                                    .and_then(|h| hex::decode(h).ok())
                                    .ok_or_else(|| malformed(n, "encoding is not hex"))?,
                            ),
                        },
                    }),
                    (None, Some(Value::String(reason)), None) => Reference::Refuses(reason.clone()),
                    (None, Some(_), Some(_)) => {
                        return Err(malformed(n, "an encoding beside a refusal"));
                    }
                    _ => return Err(malformed(n, "reference is neither accepts nor refuses")),
                },
                None => return Err(malformed(n, "row has no reference")),
            };
            let rules = match v.get("rules") {
                None => Vec::new(),
                Some(r) => {
                    names(Some(r)).ok_or_else(|| malformed(n, "rules is not a list of names"))?
                }
            };
            let base = match v.get("base") {
                None => None,
                Some(b) => Some(
                    b.as_str()
                        .and_then(|h| hex::decode(h).ok())
                        .ok_or_else(|| malformed(n, "base is not hex"))?,
                ),
            };
            rows.push(Row {
                class: class.to_owned(),
                variant: text("variant").map(str::to_owned),
                input,
                reference,
                rules,
                site: text("site").map(str::to_owned),
                mutated: text("mutated").map(str::to_owned),
                base,
            });
        }
        Ok(Records {
            generator: field("generator")?,
            layer: Layer::from_name(&field("layer")?)
                .ok_or_else(|| malformed(n, "header names no known layer"))?,
            classes,
            targets,
            rows,
        })
    }

    pub fn targets(&self) -> &[Target] {
        &self.targets
    }

    pub fn generator(&self) -> &str {
        &self.generator
    }

    pub fn layer(&self) -> Layer {
        self.layer
    }

    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn read_dir(dir: &Path, layer: Layer) -> Result<Records, RecordsError> {
        let path = dir.join(format!("{}.jsonl", layer.name()));
        let unreadable = |reason: String| RecordsError::Unreadable {
            path: path.display().to_string(),
            reason,
        };
        let pin = dir
            .file_name()
            .and_then(|p| p.to_str())
            .ok_or_else(|| unreadable("the directory names no pin".to_owned()))?;
        let text = std::fs::read_to_string(&path).map_err(|e| unreadable(e.to_string()))?;
        Records::read(&text, pin)
    }
}

pub fn cddl_pin(cddl: &str) -> Option<&str> {
    let first = cddl.lines().next()?;
    first
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|word| word.len() == 40)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRAILING: Allowed = Allowed::new(
        "trailing bytes",
        Disagreement::Accepts,
        Owner::Rule {
            clause: "phase one refuses leftover bytes",
        },
    );
    const EXTRA: Allowed = Allowed::new(
        "extra array elements",
        Disagreement::Accepts,
        Owner::Merged {
            commit: Commit::new("a8516e16bb38621eeb86b83bef0e146e6123b648"),
        },
    );

    fn refuses() -> Reference<()> {
        Reference::Refuses("Denominator cannot be zero".into())
    }

    fn any_reason(_: &str, _: &&str) -> bool {
        true
    }

    fn no_reason(_: &str, _: &&str) -> bool {
        false
    }

    fn whole(class: &str) -> Key<WholeInput> {
        Key {
            class: class.to_owned(),
            axis: WholeInput,
        }
    }

    fn tally(layer: Layer, classes: &[&str]) -> Tally {
        Tally::new(layer, classes)
    }

    #[test]
    fn equal_acceptances_agree() {
        let outcome = judge(
            &Reference::Accepts(1),
            &Answer::<_, &str>::Accepts(1),
            any_reason,
            None,
        );
        assert_eq!(outcome, Outcome::Agree);
    }

    #[test]
    fn a_panic_fails_its_class() {
        let mut tally = tally(Layer::Validation, &["zero denominator"]);
        tally.add(
            &whole("zero denominator"),
            &Outcome::Panic("index out of bounds".into()),
        );
        assert_eq!(
            tally.failures(),
            ["validation: class \"zero denominator\" panics 1"]
        );
    }

    #[test]
    fn a_difference_pallas_main_accepts_names_its_commit() {
        let outcome = judge(
            &refuses(),
            &Answer::<(), &str>::Accepts(()),
            any_reason,
            Some(EXTRA),
        );
        let mut tally = tally(Layer::Validation, &["generated extra"]);
        tally.add(&whole("generated extra"), &outcome);
        assert!(tally.failures().is_empty());
        assert!(tally.to_string().contains(
            "1 extra array elements (accepted by pallas main at a8516e16bb38621eeb86b83bef0e146e6123b648)"
        ));
    }

    #[test]
    #[should_panic(expected = "a commit is 40 lowercase hex digits")]
    fn a_short_commit_is_refused() {
        Commit::new("a8516e16");
    }

    #[test]
    fn a_refusal_for_another_reason_disagrees() {
        let outcome = judge(
            &refuses(),
            &Answer::<(), _>::Refuses("fee"),
            no_reason,
            None,
        );
        assert_eq!(outcome, Outcome::Disagree(Disagreement::OtherReason));
    }

    #[test]
    fn an_allowed_class_passes_only_its_own_disagreement() {
        let accepts = judge(
            &refuses(),
            &Answer::<(), &str>::Accepts(()),
            any_reason,
            Some(TRAILING),
        );
        assert_eq!(accepts, Outcome::Allowed(TRAILING));
        let other = judge(
            &refuses(),
            &Answer::<(), _>::Refuses("fee"),
            no_reason,
            Some(TRAILING),
        );
        assert_eq!(other, Outcome::Disagree(Disagreement::OtherReason));
        let mut tally = tally(Layer::Decode, &["trailing"]);
        tally.add(&whole("trailing"), &accepts);
        assert!(tally.failures().is_empty());
        assert!(
            tally
                .to_string()
                .contains("1 trailing bytes (rule: phase one refuses leftover bytes)")
        );
    }

    #[test]
    fn an_agreeing_run_has_no_failure() {
        let mut tally = tally(Layer::Validation, &["base", "zero denominator"]);
        tally.add(&whole("base"), &Outcome::Agree);
        tally.add(&whole("zero denominator"), &Outcome::Agree);
        assert_eq!(tally.failures(), Vec::<String>::new());
    }

    #[test]
    fn a_declared_class_with_no_input_fails() {
        let mut tally = tally(Layer::Validation, &["base", "zero denominator"]);
        tally.add(&whole("base"), &Outcome::Agree);
        assert_eq!(
            tally.failures(),
            ["validation: class \"zero denominator\" has no judged observation"]
        );
    }

    #[test]
    fn an_undeclared_class_fails() {
        let mut tally = tally(Layer::Validation, &["base"]);
        tally.add(&whole("base"), &Outcome::Agree);
        tally.add(&whole("bese"), &Outcome::Agree);
        assert_eq!(
            tally.failures(),
            ["validation: class \"bese\" is not declared, 1 inputs"]
        );
    }

    const RECORDS: &str = r#"{"reference":"9df9f98c","generator":"g1","layer":"validation","classes":["base","zero denominator"]}
{"class":"base","input":"a0","reference":{"accepts":{"fee":1}}}
{"class":"zero denominator","variant":"pool margin","input":"a1","reference":{"refuses":"Denominator cannot be zero"}}
"#;

    #[test]
    fn records_at_the_head_pin_are_read() {
        let records = Records::read(RECORDS, "9df9f98c").unwrap();
        assert_eq!(records.layer(), Layer::Validation);
        assert_eq!(records.classes(), ["base", "zero denominator"]);
        assert_eq!(records.rows().len(), 2);
        assert_eq!(records.rows()[1].variant.as_deref(), Some("pool margin"));
        assert_eq!(
            records.rows()[1].reference,
            Reference::Refuses("Denominator cannot be zero".into())
        );
    }

    #[test]
    fn records_at_another_pin_are_refused() {
        assert_eq!(
            Records::read(RECORDS, "1587f21a"),
            Err(RecordsError::PinDiffers {
                records: "9df9f98c".into(),
                head: "1587f21a".into()
            })
        );
    }

    #[test]
    fn the_rules_of_a_row_are_read() {
        let text = RECORDS.replace(
            r#""input":"a0","reference":{"accepts":{"fee":1}}"#,
            r#""input":"a0","reference":{"accepts":{"fee":1}},"rules":["coin","transaction_body"]"#,
        );
        let records = Records::read(&text, "9df9f98c").unwrap();
        assert_eq!(records.rows()[0].rules, ["coin", "transaction_body"]);
        assert!(records.rows()[1].rules.is_empty());
    }

    #[test]
    fn rules_that_are_not_names_are_refused() {
        let text = RECORDS.replace(
            r#""input":"a0","reference":{"accepts":{"fee":1}}"#,
            r#""input":"a0","reference":{"accepts":{"fee":1}},"rules":[1]"#,
        );
        assert!(matches!(
            Records::read(&text, "9df9f98c"),
            Err(RecordsError::Malformed { line: 2, .. })
        ));
    }

    #[test]
    fn a_row_with_both_answers_is_refused() {
        let text = RECORDS.replace(
            r#"{"accepts":{"fee":1}}"#,
            r#"{"accepts":{"fee":1},"refuses":"x"}"#,
        );
        assert!(matches!(
            Records::read(&text, "9df9f98c"),
            Err(RecordsError::Malformed { line: 2, .. })
        ));
    }

    #[test]
    fn the_encoding_of_an_accepted_row_is_read() {
        let text = RECORDS.replace(
            r#"{"accepts":{"fee":1}}"#,
            r#"{"accepts":{"fee":1},"encoding":"a10101"}"#,
        );
        let records = Records::read(&text, "9df9f98c").unwrap();
        assert_eq!(
            records.rows()[0].reference,
            Reference::Accepts(Accepted {
                dump: serde_json::json!({"fee": 1}),
                encoding: Some(vec![0xa1, 0x01, 0x01]),
            })
        );
        let plain = Records::read(RECORDS, "9df9f98c").unwrap();
        assert!(matches!(
            &plain.rows()[0].reference,
            Reference::Accepts(Accepted { encoding: None, .. })
        ));
    }

    #[test]
    fn an_encoding_beside_a_refusal_is_refused() {
        let text = RECORDS.replace(
            r#"{"refuses":"Denominator cannot be zero"}"#,
            r#"{"refuses":"Denominator cannot be zero","encoding":"a1"}"#,
        );
        assert_eq!(
            Records::read(&text, "9df9f98c"),
            Err(RecordsError::Malformed {
                line: 3,
                reason: "an encoding beside a refusal".into()
            })
        );
    }

    #[test]
    fn records_of_an_unknown_layer_are_refused() {
        let text = RECORDS.replace("\"validation\"", "\"valuation\"");
        assert!(matches!(
            Records::read(&text, "9df9f98c"),
            Err(RecordsError::Malformed { line: 1, .. })
        ));
    }

    const CHANGED: &str = r#"{"reference":"9df9f98c","generator":"g1","targets":[{"rule":"voter","kinds":["unknown-arm","array-short"]},{"rule":"transaction_body","kinds":["wide-heads"]}],"layer":"decode","classes":["body","body unknown-arm"]}
{"class":"body","input":"a0","reference":{"accepts":{"fee":1}}}
{"class":"body unknown-arm","variant":"80 5","input":"a1","reference":{"refuses":"unknown tag"},"site":"voting_procedures key","mutated":"voter","base":"a0"}
"#;

    #[test]
    fn the_change_of_a_row_is_read() {
        let records = Records::read(CHANGED, "9df9f98c").unwrap();
        let row = &records.rows()[1];
        assert_eq!(row.site.as_deref(), Some("voting_procedures key"));
        assert_eq!(row.mutated.as_deref(), Some("voter"));
        assert_eq!(row.base.as_deref(), Some(&[0xa0][..]));
        assert_eq!(row.change(), Some(("voter", "unknown-arm")));
        let plain = &records.rows()[0];
        assert_eq!((plain.base.as_deref(), plain.change()), (None, None));
    }

    #[test]
    fn a_base_that_is_not_hex_is_refused() {
        let text = CHANGED.replace(r#""base":"a0""#, r#""base":"ag""#);
        assert!(matches!(
            Records::read(&text, "9df9f98c"),
            Err(RecordsError::Malformed { line: 3, .. })
        ));
    }

    #[test]
    fn the_targets_of_records_are_read() {
        let records = Records::read(CHANGED, "9df9f98c").unwrap();
        assert_eq!(
            records.targets(),
            [
                Target {
                    rule: "voter".into(),
                    kinds: vec!["unknown-arm".into(), "array-short".into()]
                },
                Target {
                    rule: "transaction_body".into(),
                    kinds: vec!["wide-heads".into()]
                },
            ]
        );
        assert!(
            Records::read(RECORDS, "9df9f98c")
                .unwrap()
                .targets()
                .is_empty()
        );
    }

    #[test]
    fn a_target_change_no_row_makes_fails() {
        let records = Records::read(CHANGED, "9df9f98c").unwrap();
        let coverage = Coverage::new(records.layer(), records.targets(), records.rows());
        assert_eq!(
            coverage.failures(),
            [
                "decode: no input changes transaction_body by wide-heads",
                "decode: no input changes voter by array-short",
            ]
        );
    }

    #[test]
    fn targets_each_changed_pass() {
        let rows = [
            "\n{\"class\":\"body array-short\",\"input\":\"a1\",\"reference\":{\"refuses\":\"r\"},\"mutated\":\"voter\"}",
            "\n{\"class\":\"body wide-heads\",\"input\":\"a1\",\"reference\":{\"accepts\":{}},\"mutated\":\"transaction_body\"}",
        ];
        let records = Records::read(
            &(CHANGED.trim_end().to_owned() + rows[0] + rows[1]),
            "9df9f98c",
        )
        .unwrap();
        let coverage = Coverage::new(records.layer(), records.targets(), records.rows());
        assert_eq!(coverage.failures(), Vec::<String>::new());
        assert_eq!(
            coverage.to_string(),
            "decode: 3 target changes, 3 made, 0 not made\n"
        );
    }

    #[test]
    fn the_cddl_pin_is_the_first_line_commit() {
        let cddl =
            "; Copied from cardano-ledger commit 9df9f98cce86c5f2195142b2c02dd9b39dd9dc7c,\n";
        assert_eq!(
            cddl_pin(cddl),
            Some("9df9f98cce86c5f2195142b2c02dd9b39dd9dc7c")
        );
        assert_eq!(cddl_pin("; no commit here\n"), None);
    }

    #[test]
    fn catch_returns_the_panic_message() {
        let caught = catch(|| -> u8 { panic!("boom") });
        assert_eq!(caught, Err("boom".to_owned()));
        assert_eq!(catch(|| 3), Ok(3));
    }
}
