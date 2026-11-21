//! Phase one verdicts on the batches of ledger conformance records, and on batches changed from them.
use crate::utils::{
    CertState, DijkstraTimeContext, DijkstraTimeError, EraTime, ForecastHorizon, GovernanceFailure,
    MultiEraProtocolParameters, PoolParam, PostAlonzoError, UTxOs, ValidationError,
    ValidationResult,
    dijkstra_state::{BlsVerKeyHash, DijkstraAccount, DijkstraPool, DijkstraPoolParams},
};
use pallas_codec::minicbor;
use pallas_crypto::hash::{Hash, Hasher};
use pallas_primitives::dijkstra as n;
use pallas_traverse::{Era, MultiEraInput, MultiEraOutput, MultiEraTx};

/// The slot every record batch is validated at.
const SLOT: u64 = 5179681;

pub(crate) fn read(record: u32) -> serde_json::Value {
    read_in("dijkstra-plutus-v4", record)
}

/// The fixture of `record` in the test data directory `dir`.
pub(crate) fn read_in(dir: &str, record: impl std::fmt::Display) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../test_data")
        .join(dir)
        .join(format!("{record}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub(crate) fn bytes(value: &serde_json::Value) -> Vec<u8> {
    hex::decode(value.as_str().unwrap()).unwrap()
}

pub(crate) fn params(fixture: &serde_json::Value) -> MultiEraProtocolParameters {
    let mut pp = super::dijkstra_registration_tests::params().prot_params;
    let MultiEraProtocolParameters::Dijkstra(ref mut p) = pp else {
        unreachable!()
    };
    p.cost_models_for_script_languages.plutus_v4 =
        Some(serde_json::from_value(fixture["plutus_v4"].clone()).unwrap());
    pp
}

/// The encoded inputs and outputs of the UTxO set a record names.
fn pairs(fixture: &serde_json::Value) -> Vec<(Vec<u8>, Vec<u8>)> {
    fixture["utxos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (bytes(&pair[0]), bytes(&pair[1])))
        .collect()
}

fn time(horizon: ForecastHorizon) -> DijkstraTimeContext {
    let era = EraTime {
        start_slot: 0,
        start_time_ms: 1506203091000,
        slot_length_ms: 1000,
    };
    DijkstraTimeContext::new(vec![era], horizon).unwrap()
}

/// The UTxO set of the encoded inputs and outputs `pairs`.
fn utxos(pairs: &[(Vec<u8>, Vec<u8>)]) -> UTxOs<'_> {
    pairs
        .iter()
        .map(|(input, output)| {
            let input: n::TransactionInput = minicbor::decode(input).unwrap();
            (
                MultiEraInput::AlonzoCompatible(Box::new(std::borrow::Cow::Owned(input.into()))),
                MultiEraOutput::decode(Era::Dijkstra, output).unwrap(),
            )
        })
        .collect()
}

/// Validates `tx` against the UTxO set `pairs` and the ledger state `state` of `tx`.
fn check(
    tx: &n::BlockTransaction<'_>,
    pairs: &[(Vec<u8>, Vec<u8>)],
    pp: MultiEraProtocolParameters,
    time: &DijkstraTimeContext,
) -> ValidationResult {
    check_in(tx, pairs, pp, time, state(tx))
}

/// Validates `tx` against the UTxO set `pairs` and the ledger state `state`.
fn check_in(
    tx: &n::BlockTransaction<'_>,
    pairs: &[(Vec<u8>, Vec<u8>)],
    pp: MultiEraProtocolParameters,
    time: &DijkstraTimeContext,
    mut state: CertState,
) -> ValidationResult {
    check_on(tx, pairs, pp, time, &mut state)
}

/// Validates `tx` against the UTxO set `pairs` and the ledger state `state`, writing the changes of an accepted `tx` into `state`.
fn check_on(
    tx: &n::BlockTransaction<'_>,
    pairs: &[(Vec<u8>, Vec<u8>)],
    pp: MultiEraProtocolParameters,
    time: &DijkstraTimeContext,
    state: &mut CertState,
) -> ValidationResult {
    let utxos = utxos(pairs);
    let mut env = super::dijkstra_registration_tests::params();
    env.prot_params = pp;
    env.block_slot = SLOT;
    super::validate_tx_with_time(
        &MultiEraTx::from_dijkstra(&n::Tx::from(tx.clone())),
        0,
        &env,
        &utxos,
        state,
        time,
    )
}

/// The ledger state of `tx`, with each account the batch registers unregistered and the return account of each proposal registered.
fn state(tx: &n::BlockTransaction<'_>) -> CertState {
    let b = &tx.transaction_body;
    let subs = b.sub_transactions.iter().flatten();
    let mut state = CertState::default();
    for certificate in std::iter::once(&b.certificates)
        .chain(subs.clone().map(|x| &x.sub_transaction_body.certificates))
        .flatten()
        .flat_map(|x| x.iter())
    {
        if let n::Certificate::Reg(credential, _) = certificate {
            state.dijkstra.accounts.insert(credential.clone(), None);
        }
    }
    for proposal in std::iter::once(&b.proposal_procedures)
        .chain(subs.map(|x| &x.sub_transaction_body.proposal_procedures))
        .flatten()
        .flat_map(|x| x.iter())
    {
        let (_, credential) =
            super::dijkstra_ledger::reward_account(&proposal.reward_account).unwrap();
        let account = DijkstraAccount {
            balance: 0,
            deposit: 2_000_000,
        };
        state.dijkstra.accounts.insert(credential, Some(account));
    }
    state
}

/// Runs `test` on the batch, UTxO set and parameters of `record`.
fn record(
    record: u32,
    test: impl FnOnce(n::BlockTransaction<'_>, Vec<(Vec<u8>, Vec<u8>)>, MultiEraProtocolParameters),
) {
    let fixture = read(record);
    let raw = bytes(&fixture["tx"]);
    let tx: n::MempoolTransaction = minicbor::decode(&raw).unwrap();
    test(tx.into(), pairs(&fixture), params(&fixture));
}

/// The batch `tx` with its first sub transaction changed by `f`.
fn change_sub<'b>(
    tx: &n::BlockTransaction<'b>,
    f: impl FnOnce(&mut n::SubTransaction<'b>),
) -> n::BlockTransaction<'b> {
    let mut tx = tx.clone();
    let mut body = (*tx.transaction_body).clone();
    let mut subs = body.sub_transactions.clone().unwrap().to_vec();
    f(&mut subs[0]);
    body.sub_transactions = n::NonEmptySet::from_vec(subs);
    tx.transaction_body = body.into();
    tx
}

fn accepts(number: u32) {
    record(number, |tx, pairs, pp| {
        let result = check(&tx, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(result.is_ok(), "record {number}: {result:?}");
    });
}

#[test]
fn phase_one_accepts_a_sub_transaction_running_a_plutus_v4_reference_script() {
    accepts(890);
}

/// The test data directory of the Dijkstra conformance records.
pub(crate) const CONFORMANCE: &str = "dijkstra-conformance-records";

/// The protocol parameters of a conformance record, for the fees, deposits, limits and cost models phase one reads.
fn record_params(fixture: &serde_json::Value) -> MultiEraProtocolParameters {
    let mut pp = super::dijkstra_registration_tests::params().prot_params;
    let MultiEraProtocolParameters::Dijkstra(ref mut p) = pp else {
        unreachable!()
    };
    if fixture.get("redeemers").is_some() {
        let models = &mut p.cost_models_for_script_languages;
        models.plutus_v3 = Some(serde_json::from_value(fixture["plutus_v3"].clone()).unwrap());
        models.plutus_v4 = Some(serde_json::from_value(fixture["plutus_v4"].clone()).unwrap());
    }
    let parameters = &fixture["parameters"];
    let int = |key: &str| parameters[key].as_u64().unwrap();
    p.minfee_a = int("txFeePerByte") as u32;
    p.minfee_b = int("txFeeFixed") as u32;
    p.key_deposit = int("stakeAddressDeposit");
    p.pool_deposit = int("stakePoolDeposit");
    p.min_pool_cost = int("minPoolCost");
    p.ada_per_utxo_byte = int("utxoCostPerByte");
    p.max_transaction_size = int("maxTxSize") as u32;
    p.max_value_size = int("maxValueSize") as u32;
    p.governance_action_deposit = int("govActionDeposit");
    p.minfee_refscript_cost_per_byte = n::RationalNumber {
        numerator: int("minFeeRefScriptCostPerByte"),
        denominator: 1,
    };
    p.max_ref_script_size_per_tx = int("maxRefScriptSizePerTx") as u32;
    p.ref_script_cost_stride = int("refScriptCostStride") as u32;
    assert_eq!(parameters["refScriptCostMultiplier"], 1.2);
    assert_eq!(
        parameters["executionUnitPrices"],
        serde_json::json!({"priceMemory": 0.0577, "priceSteps": 0.0000721})
    );
    pp
}

/// The hash a fixture writes in hex.
fn hash<const N: usize>(value: &serde_json::Value) -> Hash<N> {
    Hash::from(bytes(value).as_slice())
}

/// The hash of the BLS key of the pool parameters a fixture writes, if they hold one.
fn bls_key(params: &serde_json::Value) -> Option<BlsVerKeyHash> {
    let key = params["bls_key"].as_str()?;
    Some(BlsVerKeyHash::from_key(&hex::decode(key).unwrap()).unwrap())
}

/// The pool parameters a fixture writes.
fn pool_params(params: &serde_json::Value) -> DijkstraPoolParams {
    let margin = params["margin"].as_array().unwrap();
    assert_eq!(params["relays"], serde_json::json!([]));
    assert!(params["metadata"].is_null());
    DijkstraPoolParams(PoolParam {
        vrf_keyhash: hash(&params["vrf"]),
        pledge: params["pledge"].as_u64().unwrap(),
        cost: params["cost"].as_u64().unwrap(),
        margin: n::RationalNumber {
            numerator: margin[0].as_u64().unwrap(),
            denominator: margin[1].as_u64().unwrap(),
        },
        reward_account: bytes(&params["reward_account"]).into(),
        pool_owners: params["owners"]
            .as_array()
            .unwrap()
            .iter()
            .map(hash)
            .collect(),
        relays: vec![],
        pool_metadata: None,
    })
}

/// The BLS key hashes the fixture field `field` lists, in hex.
fn listed_bls_keys(fixture: &serde_json::Value, field: &str) -> Vec<String> {
    let hashes = fixture[field].as_array().into_iter().flatten();
    hashes.map(|x| x.as_str().unwrap().to_string()).collect()
}

/// The BLS key hashes `keys`, sorted in hex.
fn sorted_bls_keys<'a>(keys: impl IntoIterator<Item = &'a BlsVerKeyHash>) -> Vec<String> {
    let mut keys: Vec<_> = keys.into_iter().map(hex::encode).collect();
    keys.sort();
    keys
}

/// The ledger state of the batch `tx` of the conformance record `fixture`, with the pools the record names.
fn record_state(fixture: &serde_json::Value, tx: &n::BlockTransaction<'_>) -> CertState {
    let mut state = state(tx);
    let dijkstra = &mut state.dijkstra;
    for (operator, pool) in fixture["pools"].as_object().into_iter().flatten() {
        let active = &pool["active"];
        let future = Some(&pool["future"]).filter(|x| !x.is_null());
        let pool = DijkstraPool {
            vrf: hash(&active["vrf"]),
            future_vrf: future.map(|x| hash(&x["vrf"])),
            bls: bls_key(active),
            future_bls: future.and_then(bls_key),
        };
        let operator = Hash::from(hex::decode(operator).unwrap().as_slice());
        dijkstra.pools.insert(operator, pool);
        dijkstra
            .bls_keys
            .extend(pool.bls.into_iter().chain(pool.future_bls));
        let latest = future.unwrap_or(active);
        dijkstra.pool_params.insert(operator, pool_params(latest));
    }
    assert_eq!(
        sorted_bls_keys(&dijkstra.bls_keys),
        listed_bls_keys(fixture, "bls_key_hashes")
    );
    for (vrf, count) in fixture["vrf_key_hashes"].as_object().into_iter().flatten() {
        let vrf = Hash::from(hex::decode(vrf).unwrap().as_slice());
        dijkstra.vrf_counts.insert(vrf, count.as_u64().unwrap());
    }
    state
}

/// The fixture of the conformance record `name`, the phase one verdict on its batch over its ledger state changed by `change`, and that state after the batch.
fn verdict_with(
    name: impl std::fmt::Display,
    change: impl FnOnce(&mut CertState),
) -> (serde_json::Value, ValidationResult, CertState) {
    let fixture = read_in(CONFORMANCE, name);
    let raw = bytes(&fixture["tx"]);
    let tx: n::MempoolTransaction = minicbor::decode(&raw).unwrap();
    let tx = tx.into();
    let mut state = record_state(&fixture, &tx);
    change(&mut state);
    let result = check_on(
        &tx,
        &pairs(&fixture),
        record_params(&fixture),
        &time(ForecastHorizon::Unbounded),
        &mut state,
    );
    (fixture, result, state)
}

/// The fixture of the conformance record `name` and the phase one verdict on its batch.
fn verdict(name: impl std::fmt::Display) -> (serde_json::Value, ValidationResult) {
    let (fixture, result, _) = verdict_with(name, |_| ());
    (fixture, result)
}

/// Validates the conformance record `name`, which the ledger accepted.
fn accepts_record(name: impl std::fmt::Display + Copy) {
    let (fixture, result) = verdict(name);
    assert_eq!(fixture["outcome"], serde_json::json!(["accepted"]));
    assert!(result.is_ok(), "record {name}: {result:?}");
}

/// Checks that phase one refuses the conformance record `number` with `expected`, where the ledger refused it with the single failure `failure`.
fn refuses_record(number: u32, failure: &str, expected: &str) {
    let result = refused_record(number, failure);
    assert_eq!(format!("{result:?}"), expected, "record {number}");
}

/// The phase one verdict on the conformance record `number`, which the ledger refused with the single failure `failure`.
fn refused_record(number: u32, failure: &str) -> ValidationResult {
    let (fixture, result) = verdict(number);
    assert_eq!(
        fixture["failures"],
        serde_json::json!([failure]),
        "record {number}"
    );
    result
}

#[test]
fn phase_one_accepts_a_pool_registration_proving_an_uncompressed_bls_key() {
    accepts_record(4);
}

#[test]
fn phase_one_refuses_a_pool_registration_whose_bls_proof_does_not_verify() {
    let (fixture, result) = verdict(964);
    assert_eq!(
        fixture["failures"],
        serde_json::json!(["BlsKeyInvalidProofOfPossession"])
    );
    assert!(
        matches!(
            result,
            Err(ValidationError::DijkstraInvalidCertificate(
                crate::utils::CertificateFailure::BlsProofOfPossession
            ))
        ),
        "{result:?}"
    );
}

/// The refusal of a registration whose BLS key another pool holds.
const BLS_KEY_HELD: &str = "Err(DijkstraInvalidCertificate(\"BLS key already registered\"))";

/// The refusal of a batch missing a key witness.
const WITNESS_MISSING: &str = "Err(PostAlonzo(VKWitnessMissing))";

/// The verdict of the ledger rules alone on the batch of the conformance record `number` as `change` changes it, over the record's ledger state.
fn ledger_verdict(
    number: u32,
    change: impl FnOnce(n::BlockTransaction<'_>) -> n::BlockTransaction<'_>,
) -> ValidationResult {
    let fixture = read_in(CONFORMANCE, number);
    let raw = bytes(&fixture["tx"]);
    let tx: n::MempoolTransaction = minicbor::decode(&raw).unwrap();
    let tx = change(tx.into());
    let state = record_state(&fixture, &tx);
    let MultiEraProtocolParameters::Dijkstra(pp) = record_params(&fixture) else {
        unreachable!()
    };
    super::dijkstra::dijkstra_ledger_effects(&tx, &pp, 0, &state.dijkstra).map(|_| ())
}

/// The batch `tx` with `certificate` added to the certificates of its top level.
fn with_top_certificate<'b>(
    mut tx: n::BlockTransaction<'b>,
    certificate: n::Certificate,
) -> n::BlockTransaction<'b> {
    let mut body = (*tx.transaction_body).clone();
    let mut certificates: Vec<_> = body
        .certificates
        .iter()
        .flat_map(|x| x.iter())
        .cloned()
        .collect();
    certificates.push(certificate);
    body.certificates = n::NonEmptySet::from_vec(certificates);
    tx.transaction_body = body.into();
    tx
}

/// The BLS key of the first pool registration of `certificates`.
fn first_bls_key(certificates: &Option<n::NonEmptySet<n::Certificate>>) -> n::BlsKey {
    certificates
        .iter()
        .flat_map(|x| x.iter())
        .find_map(|x| match x {
            n::Certificate::PoolRegistration {
                bls_key: Some(pallas_codec::utils::Nullable::Some(key)),
                ..
            } => Some(key.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn phase_one_refuses_a_pool_registration_whose_bls_key_another_pool_holds() {
    for number in [1013, 1015, 1023, 1033, 1059, 1067, 1074, 1078, 1084, 1092] {
        refuses_record(number, "BlsKeyAlreadyRegistered", BLS_KEY_HELD);
    }
}

#[test]
fn phase_one_refuses_a_bls_key_a_retiring_pool_holds() {
    let fixture = read_in(CONFORMANCE, 1092);
    let pools = fixture["pools"].as_object().unwrap();
    assert!(pools.values().all(|x| x["retiring"] == true));
    refuses_record(1092, "BlsKeyAlreadyRegistered", BLS_KEY_HELD);
}

/// The reference writer's validation records of conformance batches with their BLS key in each encoding, and of the base batch, by class and record.
fn bls_key_encoding_records() -> std::collections::BTreeMap<(String, u32), serde_json::Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../test_data")
        .join(CONFORMANCE)
        .join("compressed-bls-keys.jsonl");
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().map(|x| serde_json::from_str(x).unwrap());
    let header: serde_json::Value = lines.next().unwrap();
    assert_eq!(
        header["reference"],
        "7e72138b4b4979d6b3159ea5c3adcd2c290f9e7f"
    );
    lines
        .map(|x: serde_json::Value| {
            let class = x["class"].as_str().unwrap().to_string();
            let number = x["variant"].as_str().unwrap().parse().unwrap();
            ((class, number), x)
        })
        .collect()
}

/// The phase one verdict on the block transaction `raw` over the UTxO set and ledger state of the conformance record `number`, under its parameters as `change` changes them.
fn verdict_on(
    number: u32,
    raw: &[u8],
    change: impl FnOnce(&mut crate::utils::DijkstraProtParams),
) -> ValidationResult {
    let fixture = read_in(CONFORMANCE, number);
    let tx: n::BlockTransaction = minicbor::decode(raw).unwrap();
    let mut pp = record_params(&fixture);
    let MultiEraProtocolParameters::Dijkstra(ref mut p) = pp else {
        unreachable!()
    };
    change(p);
    check_on(
        &tx,
        &pairs(&fixture),
        pp,
        &time(ForecastHorizon::Unbounded),
        &mut record_state(&fixture, &tx),
    )
}

#[test]
fn phase_one_refuses_a_pool_registration_whose_bls_key_is_not_192_bytes() {
    let records = bls_key_encoding_records();
    let small = |p: &mut crate::utils::DijkstraProtParams| p.max_transaction_size = 100;
    let malformed = "Err(DijkstraMalformed(\"BLS key\"))";
    for number in [4, 1013, 1039, 1057] {
        let recorded = &records[&("tx uncompressed-bls-key".to_string(), number)];
        let compressed = &records[&("tx compressed-bls-key".to_string(), number)];
        assert!(recorded["reference"]["accepts"].is_object(), "{number}");
        let refusal = compressed["reference"]["refuses"].as_str().unwrap();
        assert!(
            refusal.ends_with(
                "\"VerKeyDSIGN BLS12381DSIGN: deserialisation failed (BLST_BAD_ENCODING)\")"
            ),
            "{number}: {refusal}"
        );
        let recorded = bytes(&recorded["input"]);
        let compressed = bytes(&compressed["input"]);
        let tx = bytes(&read_in(CONFORMANCE, number)["tx"]);
        assert_eq!(recorded, [&[0x84][..], &tx[1..], &[0xf5]].concat());
        let at = recorded.windows(2).position(|x| x == [0x58, 0xc0]).unwrap();
        let key = &recorded[at + 2..at + 194];
        let short = &compressed[at + 2..at + 98];
        assert_eq!(compressed[at..at + 2], [0x58, 0x60]);
        assert_eq!(
            blst::min_sig::PublicKey::from_bytes(short)
                .unwrap()
                .serialize(),
            key
        );
        assert_eq!(compressed[..at], recorded[..at]);
        assert_eq!(compressed[at + 98..], recorded[at + 194..]);
        let fixture = read_in(CONFORMANCE, number);
        let expected = match fixture["outcome"].as_array().unwrap().as_slice() {
            [x] if x == "accepted" => "Ok(())",
            _ => match fixture["failures"].as_array().unwrap().as_slice() {
                [x] if x == "BlsKeyAlreadyRegistered" => BLS_KEY_HELD,
                x => panic!("{number}: {x:?}"),
            },
        };
        assert_eq!(
            format!("{:?}", verdict_on(number, &recorded, |_| ())),
            expected,
            "{number}"
        );
        assert_eq!(
            format!("{:?}", verdict_on(number, &recorded, small)),
            "Err(PostAlonzo(MaxTxSizeExceeded))",
            "{number}"
        );
        assert_eq!(
            format!("{:?}", verdict_on(number, &compressed, |_| ())),
            malformed,
            "{number}"
        );
        assert_eq!(
            format!("{:?}", verdict_on(number, &compressed, small)),
            malformed,
            "{number}"
        );
    }
}

#[test]
fn phase_one_refuses_a_second_pool_taking_a_bls_key_a_sub_transaction_registered_earlier() {
    let fixture = read_in(CONFORMANCE, 1057);
    let raw = bytes(&fixture["tx"]);
    let tx: n::MempoolTransaction = minicbor::decode(&raw).unwrap();
    let sub = &tx.transaction_body.sub_transactions.as_ref().unwrap()[0];
    let key = first_bls_key(&sub.sub_transaction_body.certificates);
    assert_eq!(key.bls_pubkey.len(), 192);
    let held = serde_json::json!(hex::encode(Hasher::<256>::hash(&key.bls_pubkey)));
    assert!(
        !fixture["bls_key_hashes"]
            .as_array()
            .unwrap()
            .contains(&held)
    );
    assert!(
        fixture["bls_key_hashes_after"]
            .as_array()
            .unwrap()
            .contains(&held)
    );
    let taking = |key: Option<n::BlsKey>| {
        ledger_verdict(1057, |tx| {
            let sub = &tx.transaction_body.sub_transactions.as_ref().unwrap()[0];
            let mut cert = sub
                .sub_transaction_body
                .certificates
                .iter()
                .flat_map(|x| x.iter())
                .find(|x| matches!(x, n::Certificate::PoolRegistration { .. }))
                .unwrap()
                .clone();
            if let n::Certificate::PoolRegistration {
                operator,
                vrf_keyhash,
                bls_key,
                ..
            } = &mut cert
            {
                *operator = Hash::from([1; 28]);
                *vrf_keyhash = Hash::from([1; 32]);
                *bls_key = key.map(pallas_codec::utils::Nullable::Some);
            }
            with_top_certificate(tx, cert)
        })
    };
    assert_eq!(format!("{:?}", taking(None)), "Ok(())");
    assert_eq!(format!("{:?}", taking(Some(key))), BLS_KEY_HELD);
}

#[test]
fn phase_one_accepts_a_pool_re_registration_with_its_own_active_bls_key() {
    for number in [1039, 1063] {
        accepts_record(number);
    }
}

#[test]
fn phase_one_accepts_a_pool_re_registration_with_its_own_future_bls_key() {
    accepts_record(1047);
}

/// The BLS key hashes the ledger holds before and after the accepted conformance record `name`, checking that phase one holds the same ones after it.
fn bls_keys_around(name: impl std::fmt::Display + Copy) -> (Vec<String>, Vec<String>) {
    let (fixture, result, state) = verdict_with(name, |_| ());
    assert!(result.is_ok(), "record {name}: {result:?}");
    let after = listed_bls_keys(&fixture, "bls_key_hashes_after");
    assert_eq!(
        sorted_bls_keys(&state.dijkstra.bls_keys),
        after,
        "record {name}"
    );
    (listed_bls_keys(&fixture, "bls_key_hashes"), after)
}

#[test]
fn phase_one_holds_the_ledger_bls_keys_after_a_pool_registration() {
    for number in [4, 1039, 1047, 1054, 1057, 1063, 1065, 1141, 2305, 2310] {
        bls_keys_around(number);
    }
}

#[test]
fn phase_one_holds_a_new_future_bls_key_and_keeps_a_replaced_one_the_active_parameters_hold() {
    let (before, after) = bls_keys_around(1065);
    assert_eq!((before.len(), after.len()), (1, 2));
    assert!(before.iter().all(|x| after.contains(x)));
}

#[test]
fn phase_one_releases_a_replaced_future_bls_key_the_active_parameters_do_not_hold() {
    let fixture = read_in(CONFORMANCE, 1054);
    let pool = fixture["pools"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    let released = hex::encode(bls_key(&pool["future"]).unwrap());
    let (before, after) = bls_keys_around(1054);
    assert!(before.contains(&released));
    assert!(!after.contains(&released));
    assert_eq!(after.len(), 2);
}

#[test]
fn phase_one_accepts_a_bls_key_whose_pool_was_reaped() {
    let fixture = read_in(CONFORMANCE, 1092);
    let (operator, pool) = fixture["pools"].as_object().unwrap().iter().next().unwrap();
    let operator: Hash<28> = Hash::from(hex::decode(operator).unwrap().as_slice());
    let (_, result, _) = verdict_with(1092, |state| {
        let reaped = state.dijkstra.pools.remove(&operator).unwrap();
        state.dijkstra.bls_keys.remove(&reaped.bls.unwrap());
        state.dijkstra.vrf_counts.remove(&reaped.vrf);
        state.dijkstra.pool_params.remove(&operator);
    });
    assert_eq!(pool["retiring"], true);
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn phase_one_accepts_a_pool_update_changing_only_the_bls_key_without_owner_witnesses() {
    for number in [1142, 1145, 1149, 1154, 1159, 1163, 1168, 1171] {
        accepts_record(number);
    }
    let (fixture, _) = verdict("mut9237");
    assert_eq!(fixture["mutation"]["parent"], "ic#1154");
    accepts_record("mut9237");
}

#[test]
#[cfg(feature = "phase2")]
fn phase_one_accepts_a_script_witnessed_pool_update_changing_only_the_bls_key_without_owner_witnesses()
 {
    accepts_record(1175);
    accepts_record(1179);
}

#[test]
fn phase_one_accepts_a_new_pool_registration_its_owners_witness() {
    accepts_record(1141);
}

#[test]
fn phase_one_refuses_a_pool_update_changing_the_pledge_without_owner_witnesses() {
    refuses_record(1185, "MissingVKeyWitnessesUTXOW", WITNESS_MISSING);
}

#[test]
#[cfg(feature = "phase2")]
fn phase_one_refuses_a_script_witnessed_pool_update_changing_the_pledge_without_owner_witnesses() {
    refuses_record(1251, "MissingVKeyWitnessesUTXOW", WITNESS_MISSING);
    refuses_record(1260, "SubMissingVKeyWitnessesUTXOW", WITNESS_MISSING);
}

#[test]
fn phase_one_refuses_a_pool_registered_twice_in_one_batch_without_owner_witnesses() {
    refuses_record(1207, "MissingVKeyWitnessesUTXOW", WITNESS_MISSING);
    refuses_record(1218, "MissingVKeyWitnessesUTXOW", WITNESS_MISSING);
    refuses_record(1225, "SubMissingVKeyWitnessesUTXOW", WITNESS_MISSING);
}

#[test]
fn phase_one_accepts_a_sub_transaction_pool_registration_below_the_minimum_pool_cost() {
    accepts_record(2305);
}

#[test]
fn phase_one_accepts_a_top_level_pool_registration_below_the_minimum_pool_cost() {
    accepts_record(2310);
}

#[test]
fn phase_one_accepts_a_batch_using_a_reference_script_its_own_outputs_create() {
    for number in [1508, 1511, 1513, 1516, 1519, 1524] {
        accepts_record(number);
    }
}

#[test]
fn phase_one_refuses_a_witness_script_its_own_outputs_also_create() {
    for number in [1526, 1528] {
        let result = refused_record(number, "ExtraneousScriptWitnessesUTXOW");
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::UnneededNativeScript
                ))
            ),
            "record {number}: {result:?}"
        );
    }
}

#[test]
fn min_fee_counts_reference_scripts_of_every_sub_transaction() {
    for number in [80, 84, 1945] {
        let fixture = read_in(CONFORMANCE, number);
        let raw = bytes(&fixture["tx"]);
        let tx: n::MempoolTransaction = minicbor::decode(&raw).unwrap();
        let pairs = pairs(&fixture);
        let MultiEraProtocolParameters::Dijkstra(pp) = record_params(&fixture) else {
            unreachable!()
        };
        assert_eq!(
            super::dijkstra::dijkstra_min_fee(&tx.into(), &utxos(&pairs), &pp).unwrap(),
            fixture["min_fee"].as_u64().unwrap(),
            "record {number}"
        );
    }
}

#[test]
fn phase_one_refuses_a_parameter_update_setting_pledge_leverage_below_one() {
    for number in [808, 810, 812] {
        let result = refused_record(number, "MalformedProposal");
        assert!(
            matches!(
                result,
                Err(ValidationError::DijkstraInvalidGovernance(
                    GovernanceFailure::MalformedParameterUpdate
                ))
            ),
            "record {number}: {result:?}"
        );
    }
}

#[test]
fn phase_one_accepts_a_parameter_update_setting_pledge_leverage_of_one() {
    accepts_record(818);
}

#[test]
#[cfg(feature = "phase2")]
fn phase_one_accepts_a_sub_transaction_witnessing_a_plutus_v4_script() {
    accepts(9820);
}

#[test]
#[cfg(feature = "phase2")]
fn phase_one_accepts_a_plutus_guard_required_with_a_datum() {
    accepts(1344);
}

#[test]
#[cfg(feature = "phase2")]
fn phase_one_refuses_a_plutus_guard_required_with_no_datum() {
    record(1344, |tx, pairs, pp| {
        let mut body = (*tx.transaction_body).clone();
        let mut subs = body.sub_transactions.clone().unwrap().to_vec();
        let mut sub_body = (*subs[0].sub_transaction_body).clone();
        let nulled: Option<n::RequiredTopLevelGuards> =
            sub_body.required_top_level_guards.take().map(|x| {
                x.into_keys()
                    .map(|k| (k, pallas_codec::utils::Nullable::Null))
                    .collect()
            });
        for (top, sub) in [(None, nulled.clone()), (nulled, None)] {
            let mut tx = tx.clone();
            let mut sub_body = sub_body.clone();
            sub_body.required_top_level_guards = sub;
            subs[0].sub_transaction_body = sub_body.into();
            body.sub_transactions = n::NonEmptySet::from_vec(subs.clone());
            body.required_top_level_guards = top;
            tx.transaction_body = body.clone().into();
            let result = check(&tx, &pairs, pp.clone(), &time(ForecastHorizon::Unbounded));
            assert!(
                matches!(result, Err(ValidationError::DijkstraMalformedGuardDatum)),
                "{result:?}"
            );
        }
    });
}

#[test]
fn sub_transaction_redeemers_require_batch_collateral() {
    record(890, |tx, pairs, pp| {
        let mut tx = tx.clone();
        let mut body = (*tx.transaction_body).clone();
        body.collateral = None;
        tx.transaction_body = body.into();
        let result = check(&tx, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::CollateralMissing
                ))
            ),
            "{result:?}"
        );
    });
}

#[test]
fn batch_execution_units_include_sub_transaction_redeemers() {
    record(890, |tx, pairs, pp| {
        let MultiEraProtocolParameters::Dijkstra(mut p) = pp else {
            unreachable!()
        };
        p.max_tx_ex_units.mem = 10000000;
        p.max_tx_ex_units.steps = 10000000000;
        let result = check(
            &tx,
            &pairs,
            MultiEraProtocolParameters::Dijkstra(p.clone()),
            &time(ForecastHorizon::Unbounded),
        );
        assert!(result.is_ok(), "{result:?}");
        p.max_tx_ex_units.mem = 9999999;
        let result = check(
            &tx,
            &pairs,
            MultiEraProtocolParameters::Dijkstra(p),
            &time(ForecastHorizon::Unbounded),
        );
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::TxExUnitsExceeded
                ))
            ),
            "{result:?}"
        );
    });
}

#[test]
fn sub_transaction_spending_a_datum_hash_requires_the_datum() {
    record(890, |tx, mut pairs, pp| {
        let sub = &tx.transaction_body.sub_transactions.as_ref().unwrap()[0];
        let spent = minicbor::to_vec(&sub.sub_transaction_body.inputs[0]).unwrap();
        let (_, output) = pairs.iter_mut().find(|(x, _)| *x == spent).unwrap();
        assert_eq!(output[0], 0x82);
        output[0] = 0x83;
        output.extend([0x58, 0x20]);
        output.extend([7; 32]);
        let result = check(&tx, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(PostAlonzoError::DatumMissing))
            ),
            "{result:?}"
        );
    });
}

#[test]
fn sub_transaction_refuses_a_datum_nothing_names() {
    record(890, |tx, pairs, pp| {
        let extra = change_sub(&tx, |sub| {
            let mut w = (*sub.transaction_witness_set).clone();
            w.plutus_data = Some(minicbor::decode(&[0x81, 0x01]).unwrap());
            sub.transaction_witness_set = w.into();
        });
        let result = check(&extra, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(PostAlonzoError::UnneededDatum))
            ),
            "{result:?}"
        );
    });
}

#[test]
fn sub_transaction_upper_bound_must_precede_the_forecast_horizon() {
    record(890, |tx, pairs, pp| {
        let horizon = ForecastHorizon::Slot(SLOT + 100);
        let result = check(&tx, &pairs, pp.clone(), &time(horizon));
        assert!(result.is_ok(), "{result:?}");
        let bounded = change_sub(&tx, |sub| {
            let mut body = (*sub.sub_transaction_body).clone();
            body.ttl = Some(SLOT + 200);
            sub.sub_transaction_body = body.into();
        });
        let result = check(&bounded, &pairs, pp.clone(), &time(horizon));
        assert!(
            matches!(
                result,
                Err(ValidationError::DijkstraTime(
                    DijkstraTimeError::PastHorizon { slot, .. }
                )) if slot == SLOT + 200
            ),
            "{result:?}"
        );
        let result = check(&bounded, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::VKWrongSignature
                ))
            ),
            "{result:?}"
        );
    });
}

#[test]
fn sub_transaction_integrity_hash_covers_the_views_of_its_languages() {
    record(890, |tx, pairs, pp| {
        let viewless = change_sub(&tx, |sub| {
            let redeemers = sub.transaction_witness_set.redeemer.as_ref().unwrap();
            let mut raw = minicbor::to_vec(redeemers).unwrap();
            raw.push(0xa0);
            let mut body = (*sub.sub_transaction_body).clone();
            body.script_data_hash = Some(Hasher::<256>::hash(&raw));
            sub.sub_transaction_body = body.into();
        });
        let result = check(&viewless, &pairs, pp, &time(ForecastHorizon::Unbounded));
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::ScriptIntegrityHash
                ))
            ),
            "{result:?}"
        );
    });
}

/// A testnet reward address, which no output may hold.
const REWARD: [u8; 29] = {
    let mut address = [5; 29];
    address[0] = 0xe0;
    address
};

/// `output` sent to `address`.
fn sent_to<'b>(output: &n::TransactionOutput<'b>, address: &[u8]) -> n::TransactionOutput<'b> {
    match output {
        n::TransactionOutput::PostAlonzo(o) => {
            let mut o = (**o).clone();
            o.address = address.to_vec().into();
            n::TransactionOutput::PostAlonzo(o.into())
        }
        n::TransactionOutput::Legacy(o) => {
            let mut o = pallas_primitives::alonzo::TransactionOutput::from((**o).clone());
            o.address = address.to_vec().into();
            n::TransactionOutput::Legacy(n::LegacyTransactionOutput::try_from(o).unwrap().into())
        }
    }
}

/// The verdict on `record` with no fee, after `f` changes its body.
fn feeless(
    record: u32,
    f: impl for<'b> FnOnce(&mut n::TransactionBody<'b>, &n::TransactionOutput<'b>),
) -> ValidationResult {
    let mut result = None;
    self::record(record, |tx, pairs, pp| {
        let mut tx = tx.clone();
        let mut body = (*tx.transaction_body).clone();
        body.fee = 0;
        let first = body.outputs[0].clone();
        f(&mut body, &first);
        tx.transaction_body = body.into();
        result = Some(check(&tx, &pairs, pp, &time(ForecastHorizon::Unbounded)));
    });
    result.unwrap()
}

#[test]
fn decodable_output_addresses_reach_the_fee_rule() {
    let result = feeless(890, |_, _| ());
    assert!(
        matches!(
            result,
            Err(ValidationError::PostAlonzo(PostAlonzoError::FeeBelowMin))
        ),
        "{result:?}"
    );
}

#[test]
fn an_output_to_a_reward_address_is_refused_before_every_rule() {
    let top = feeless(890, |body, first| {
        body.outputs = pallas_codec::utils::MaybeIndefArray::Def(vec![sent_to(first, &REWARD)]);
    });
    let collateral = feeless(890, |body, first| {
        body.collateral_return = Some(sent_to(first, &REWARD));
    });
    let sub = feeless(890, |body, first| {
        let mut subs = body.sub_transactions.clone().unwrap().to_vec();
        let mut sub_body = (*subs[0].sub_transaction_body).clone();
        sub_body.outputs = pallas_codec::utils::MaybeIndefArray::Def(vec![sent_to(first, &REWARD)]);
        subs[0].sub_transaction_body = sub_body.into();
        body.sub_transactions = n::NonEmptySet::from_vec(subs);
    });
    for (placement, result) in [("top", top), ("collateral", collateral), ("sub", sub)] {
        assert!(
            matches!(
                result,
                Err(ValidationError::PostAlonzo(
                    PostAlonzoError::AddressDecoding
                ))
            ),
            "{placement}: {result:?}"
        );
    }
}
