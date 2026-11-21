//! Unchanged native capture and synthetic phase-two boundaries; no submission.
use super::*;
use crate::utils::{EraCbor, TxoRef};
use pallas_codec::minicbor;
use pallas_crypto::hash::Hash;
use pallas_primitives::{conway as c, dijkstra as n};
use pallas_traverse::{
    ComputeHash, Era, MultiEraBlock, MultiEraRedeemerTag, MultiEraTx, OriginalHash,
};
use std::collections::BTreeMap;
use to_plutus_data::{MintValue, ToPlutusData, wrap_multiple_with_constr};

fn slots() -> SlotConfig {
    SlotConfig {
        zero_slot: 0,
        zero_time: 1788739200000,
        slot_length: 1000,
    }
}
fn params() -> MultiEraProtocolParameters {
    crate::phase1::dijkstra_registration_tests::params().prot_params
}
fn fixture(test: impl FnOnce(n::Tx<'_>, UtxoMap)) {
    let read = |name| {
        hex::decode(
            std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../test_data/musashi-registration/blocks")
                    .join(name),
            )
            .unwrap()
            .trim(),
        )
        .unwrap()
    };
    let raw = read("1401365.block");
    let raw_producer = read("1401345.block");
    let block = MultiEraBlock::decode(&raw).unwrap();
    let producer = MultiEraBlock::decode(&raw_producer).unwrap();
    let txs = block.txs();
    let producers = producer.txs();
    assert_eq!(
        txs[0].hash().to_string(),
        "da910a9bfbe657724d64b505099010dd47f86fb573aa1d20b4da0367163e94c6"
    );
    let tx = txs[0].as_dijkstra().unwrap();
    assert_eq!(tx.form, n::TxForm::Block { success: true });
    let outputs = producers[0].outputs();
    let utxos = outputs
        .iter()
        .enumerate()
        .map(|(i, o)| {
            assert_eq!(o.era(), Era::Dijkstra);
            (
                TxoRef(producers[0].hash(), i as u32),
                EraCbor(o.era(), o.encode()),
            )
        })
        .collect();
    test(tx.clone(), utxos);
}
fn run(tx: &n::Tx<'_>, u: &UtxoMap) -> Result<MultiEraEvalReport, Error> {
    evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(tx), &params(), u, &slots())
}
#[test]
fn native_registration_executes_with_historical_budget() {
    fixture(|tx, u| {
        let original = minicbor::to_vec(&tx).unwrap();
        let r = run(&tx, &u).expect("native protocol-12 registration must evaluate");
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].tag, r[0].index), (MultiEraRedeemerTag::Cert, 0));
        assert!(r[0].success, "{r:?}");
        let view = MultiEraTx::from_dijkstra(&tx);
        let budgets = view.redeemers();
        let budget = budgets[0].ex_units();
        assert!(r[0].units.mem > 0 && r[0].units.mem <= budget.mem, "{r:?}");
        assert!(
            r[0].units.steps > 0 && r[0].units.steps <= budget.steps,
            "{r:?}"
        );
        assert!(r[0].failure_message.is_none());
        assert_eq!(minicbor::to_vec(&tx).unwrap(), original);
        println!("native historical result: {r:?}; declared {budget:?}");
    });
}
#[test]
fn the_stable_report_refuses_a_dijkstra_redeemer_at_any_level() {
    fixture(|tx, u| {
        let view = MultiEraTx::from_dijkstra(&tx);
        let report = evaluate_multi_era_tx(&view, &params(), &u, &slots()).unwrap();
        assert_eq!(report.len(), 1);
        let stable = evaluate_tx(&view, &params(), &u, &slots());
        assert!(matches!(stable, Err(Error::WrongEra())), "{stable:?}");
        let redeemers = tx.transaction_witness_set.redeemer.clone();
        let mut tx = tx;
        let mut w = (*tx.transaction_witness_set).clone();
        w.redeemer = None;
        tx.transaction_witness_set = w.into();
        let none = evaluate_tx(&MultiEraTx::from_dijkstra(&tx), &params(), &u, &slots());
        assert!(matches!(none, Err(Error::WrongEra())), "{none:?}");
        let mut sub: n::SubTransaction =
            minicbor::decode(&[0x83, 0xa2, 0x00, 0x80, 0x01, 0x80, 0xa0, 0xf6]).unwrap();
        let mut w = (*sub.transaction_witness_set).clone();
        w.redeemer = redeemers;
        sub.transaction_witness_set = w.into();
        let mut b = (*tx.transaction_body).clone();
        b.sub_transactions = n::NonEmptySet::from_vec(vec![sub]);
        tx.transaction_body = b.into();
        let sub = evaluate_tx(&MultiEraTx::from_dijkstra(&tx), &params(), &u, &slots());
        assert!(matches!(sub, Err(Error::WrongEra())), "{sub:?}");
    });
}

fn change_redeemer(
    tx: &mut n::Tx<'_>,
    f: impl FnOnce(&mut n::RedeemersKey, &mut n::RedeemersValue),
) {
    let mut w = (*tx.transaction_witness_set).clone();
    let mut redeemers = w.redeemer.as_ref().unwrap().0.clone();
    let (mut key, mut value) = redeemers.pop_first().unwrap();
    f(&mut key, &mut value);
    redeemers.insert(key, value);
    w.redeemer = Some(n::Redeemers(redeemers).into());
    tx.transaction_witness_set = w.into();
}
/// A redeemer budget of `mem` and `steps`.
fn declared(mem: u64, steps: u64) -> n::ExUnits {
    c::ExUnits { mem, steps }.try_into().unwrap()
}
/// A value of `coin` and no assets.
fn coin_value(coin: u64) -> n::Value {
    c::Value::Coin(coin).try_into().unwrap()
}
fn error(result: Result<MultiEraEvalReport, Error>, expected: &str) {
    let actual = format!("{:?}", result.expect_err(expected));
    assert!(
        actual.contains(expected),
        "expected {expected}, got {actual}"
    );
}

// Historical V3 and V4 vectors keep the omission regressions independent of
// missing-cost-model errors. Fixture mutations are documented in
// test_data/musashi-guard-discovery/README.md.
fn guard_params() -> MultiEraProtocolParameters {
    let mut pp = params();
    let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
        unreachable!()
    };
    let historical: serde_json::Value = serde_json::from_str(include_str!(
        "../../../test_data/musashi-phase1/registration-epoch64-parameters.json"
    ))
    .unwrap();
    p.cost_models_for_script_languages.plutus_v4 =
        Some(serde_json::from_value(historical["cost_models_raw"]["PlutusV4"].clone()).unwrap());
    pp
}

#[test]
fn native_guard_without_witness_is_rejected() {
    fixture(|mut tx, u| {
        // Synthetic mutation: replace the captured certificate purpose with a guard.
        let script = n::PlutusScript::<4>(hex::decode("450101002499").unwrap().into());

        let mut body = (*tx.transaction_body).clone();
        body.certificates = None;
        body.guards = Some(n::Guards::Credentials(
            vec![n::StakeCredential::ScriptHash(script.compute_hash())]
                .try_into()
                .unwrap(),
        ));
        tx.transaction_body = body.into();

        let mut witness = (*tx.transaction_witness_set).clone();
        witness.plutus_v3_script = None;
        witness.plutus_v4_script = None;
        witness.redeemer = None;
        tx.transaction_witness_set = witness.into();

        let view = MultiEraTx::from_dijkstra(&tx);
        let results = [
            evaluate_multi_era_tx(&view, &guard_params(), &u, &slots()),
            estimate_tx(&view, &guard_params(), &u, &slots()),
        ];
        println!("[evaluate, estimate]: {results:?}");
        for result in results {
            error(result, "MissingRequiredScript");
        }
    });
}

#[test]
fn native_guard_with_v4_witness_requires_redeemer() {
    fixture(|mut tx, u| {
        // Synthetic mutation: replace the captured certificate purpose with a guard.
        let script = n::PlutusScript::<4>(hex::decode("450101002499").unwrap().into());

        let mut body = (*tx.transaction_body).clone();
        body.certificates = None;
        body.guards = Some(n::Guards::Credentials(
            vec![n::StakeCredential::ScriptHash(script.compute_hash())]
                .try_into()
                .unwrap(),
        ));
        tx.transaction_body = body.into();

        let mut witness = (*tx.transaction_witness_set).clone();
        witness.plutus_v3_script = None;
        witness.plutus_v4_script = Some(vec![script].try_into().unwrap());
        witness.redeemer = None;
        tx.transaction_witness_set = witness.into();

        let view = MultiEraTx::from_dijkstra(&tx);
        let results = [
            evaluate_multi_era_tx(&view, &guard_params(), &u, &slots()),
            estimate_tx(&view, &guard_params(), &u, &slots()),
        ];
        println!("[evaluate, estimate]: {results:?}");
        for result in results {
            match result {
                Err(Error::RequiredRedeemersMismatch { missing, extra }) => {
                    assert_eq!(missing, vec!["Guarding[0]".to_owned()]);
                    assert!(extra.is_empty());
                }
                other => panic!("expected the missing Guarding redeemer, got {other:?}"),
            }
        }
    });
}

#[test]
fn native_guard_absent_returns_empty_report() {
    fixture(|mut tx, u| {
        // Synthetic control: remove the captured certificates and all guards.

        let mut body = (*tx.transaction_body).clone();
        body.certificates = None;
        body.guards = None;
        tx.transaction_body = body.into();

        let mut witness = (*tx.transaction_witness_set).clone();
        witness.plutus_v3_script = None;
        witness.plutus_v4_script = None;
        witness.redeemer = None;
        tx.transaction_witness_set = witness.into();

        let view = MultiEraTx::from_dijkstra(&tx);
        let results = [
            evaluate_multi_era_tx(&view, &guard_params(), &u, &slots()),
            estimate_tx(&view, &guard_params(), &u, &slots()),
        ];
        println!("[evaluate, estimate]: {results:?}");
        for result in results {
            assert!(result.expect("no scripts need evaluation").is_empty());
        }
    });
}

#[test]
fn native_guard_native_script_is_filtered_before_redeemer_checks() {
    for reference in [false, true] {
        fixture(|mut tx, mut u| {
            // Synthetic native guard, supplied either directly or by reference.
            let bytes = minicbor::to_vec(n::NativeScript::ScriptAll(vec![])).unwrap();
            let native =
                minicbor::decode::<pallas_codec::utils::KeepRaw<'_, n::NativeScript>>(&bytes)
                    .unwrap()
                    .to_owned();
            let mut body = (*tx.transaction_body).clone();
            body.certificates = None;
            body.guards = Some(n::Guards::Credentials(
                vec![n::StakeCredential::ScriptHash(native.original_hash())]
                    .try_into()
                    .unwrap(),
            ));
            tx.transaction_body = body.into();
            let mut witness = (*tx.transaction_witness_set).clone();
            witness.plutus_v3_script = None;
            witness.plutus_v4_script = None;
            witness.redeemer = None;
            witness.native_script = if reference {
                None
            } else {
                Some(vec![native.clone()].try_into().unwrap())
            };
            tx.transaction_witness_set = witness.into();
            if reference {
                replace_script(
                    &mut tx,
                    &mut u,
                    Some(n::ScriptRef::NativeScript(native)),
                    false,
                );
            }
            let view = MultiEraTx::from_dijkstra(&tx);
            for result in [
                evaluate_multi_era_tx(&view, &guard_params(), &u, &slots()),
                estimate_tx(&view, &guard_params(), &u, &slots()),
            ] {
                assert!(
                    result
                        .expect("native guards require no phase-two redeemer")
                        .is_empty()
                );
            }
        });
    }
}

#[test]
fn native_guard_legacy_languages_remain_excluded() {
    for language in [1, 2, 3] {
        fixture(|mut tx, u| {
            // A supplied synthetic legacy script reaches context exclusion,
            // rather than failing earlier on a missing witness.
            let bytes = script("(program 1.0.0 (lam ctx (con unit ())))").0;
            let mut witness = (*tx.transaction_witness_set).clone();
            witness.plutus_v1_script = None;
            witness.plutus_v2_script = None;
            witness.plutus_v3_script = None;
            witness.plutus_v4_script = None;
            witness.redeemer = None;
            let hash = match language {
                1 => {
                    let script = n::PlutusScript::<1>(bytes);
                    let hash = script.compute_hash();
                    witness.plutus_v1_script = Some(vec![script].try_into().unwrap());
                    hash
                }
                2 => {
                    let script = n::PlutusScript::<2>(bytes);
                    let hash = script.compute_hash();
                    witness.plutus_v2_script = Some(vec![script].try_into().unwrap());
                    hash
                }
                _ => {
                    let script = n::PlutusScript::<3>(bytes);
                    let hash = script.compute_hash();
                    witness.plutus_v3_script = Some(vec![script].try_into().unwrap());
                    hash
                }
            };
            tx.transaction_witness_set = witness.into();
            let mut body = (*tx.transaction_body).clone();
            body.certificates = None;
            body.guards = Some(n::Guards::Credentials(
                vec![n::StakeCredential::ScriptHash(hash)]
                    .try_into()
                    .unwrap(),
            ));
            tx.transaction_body = body.into();
            let view = MultiEraTx::from_dijkstra(&tx);
            for result in [
                evaluate_multi_era_tx(&view, &guard_params(), &u, &slots()),
                estimate_tx(&view, &guard_params(), &u, &slots()),
            ] {
                error(result, "script guards");
            }
        });
    }
}

#[test]
fn native_guard_with_redeemer_evaluates_v4() {
    fixture(|mut tx, u| {
        // Synthetic positive control for upstream V4 support. Use the conformance
        // V4 model supplied by v4_params(), not the historical refusal-only vector.
        let script = n::PlutusScript::<4>(hex::decode("450101002499").unwrap().into());
        let mut body = (*tx.transaction_body).clone();
        body.certificates = None;
        body.guards = Some(n::Guards::Credentials(
            vec![n::StakeCredential::ScriptHash(script.compute_hash())]
                .try_into()
                .unwrap(),
        ));
        tx.transaction_body = body.into();
        let mut witness = (*tx.transaction_witness_set).clone();
        witness.plutus_v3_script = None;
        witness.plutus_v4_script = Some(vec![script].try_into().unwrap());
        tx.transaction_witness_set = witness.into();
        change_redeemer(&mut tx, |key, _| {
            key.tag = n::RedeemerTag::Guarding;
            key.index = 0;
        });
        let view = MultiEraTx::from_dijkstra(&tx);
        for result in [
            evaluate_multi_era_tx(&view, &v4_params(), &u, &slots()),
            estimate_tx(&view, &v4_params(), &u, &slots()),
        ] {
            let report = result.expect("the supplied Guarding redeemer must evaluate");
            assert_eq!(report.len(), 1);
            assert_eq!(
                (report[0].tag, report[0].index),
                (MultiEraRedeemerTag::Guarding, 0)
            );
            assert!(report[0].success, "{report:?}");
        }
    });
}

#[test]
fn native_registration_accepts_a_guard_native_witness() {
    fixture(|mut tx, u| {
        let guard =
            n::NativeScript::ScriptRequireGuard(n::StakeCredential::AddrKeyhash([2; 28].into()));
        let raw = minicbor::to_vec(&guard).unwrap();
        let native = minicbor::decode::<pallas_codec::utils::KeepRaw<'_, n::NativeScript>>(&raw)
            .unwrap()
            .to_owned();
        let mut w = (*tx.transaction_witness_set).clone();
        w.native_script = n::NonEmptySet::from_vec(vec![native]);
        tx.transaction_witness_set = w.into();
        let r = run(&tx, &u).expect("a guard in a native witness must not stop evaluation");
        assert!(r[0].success, "{r:?}");
    });
}
// Synthetic carrier mutations of the unchanged registration capture. Merely
// carrying a native guard script does not execute it or require a guard witness.
#[test]
fn native_registration_guard_reference_context() {
    use pallas_codec::utils::{CborWrap, KeepRaw};
    for nested in [false, true] {
        for carrier in ["spending", "reference", "output"] {
            fixture(|mut tx, mut u| {
                let guard = n::NativeScript::ScriptRequireGuard(n::StakeCredential::AddrKeyhash(
                    [2; 28].into(),
                ));
                let script = if nested {
                    n::NativeScript::ScriptAll(vec![guard])
                } else {
                    guard
                };
                let bytes = minicbor::to_vec(script).unwrap();
                let native: KeepRaw<'_, n::NativeScript> = minicbor::decode(&bytes).unwrap();
                let input = &tx.transaction_body.inputs[0];
                let key = TxoRef(input.transaction_id, input.index as u32);
                let output: n::TransactionOutput<'_> = minicbor::decode(&u[&key].1).unwrap();
                let with_reference = |output: &n::TransactionOutput<'_>| {
                    let view = pallas_traverse::MultiEraOutput::from_dijkstra(output);
                    n::TransactionOutput::PostAlonzo(
                        n::PostAlonzoTransactionOutput {
                            address: view.address().unwrap().to_vec().into(),
                            value: view.value().into_conway().try_into().unwrap(),
                            datum_option: view.datum().map(|d| {
                                match d {
                                    c::DatumOption::Hash(h) => c::DatumOption::Hash(h),
                                    c::DatumOption::Data(d) => {
                                        c::DatumOption::Data(CborWrap(d.0.unwrap().into()))
                                    }
                                }
                                .into()
                            }),
                            script_ref: Some(CborWrap(n::ScriptRef::NativeScript(
                                native.clone().to_owned(),
                            ))),
                        }
                        .into(),
                    )
                };
                let encoded = minicbor::to_vec(with_reference(&output)).unwrap();
                match carrier {
                    "spending" => {
                        u.insert(key, EraCbor(Era::Dijkstra, encoded));
                    }
                    "reference" => {
                        let extra = n::TransactionInput::new([7; 32].into(), 0);
                        let mut body = (*tx.transaction_body).clone();
                        let mut refs = body.reference_inputs.as_ref().unwrap().to_vec();
                        refs.push(extra.clone());
                        body.reference_inputs = n::NonEmptySet::from_vec(refs);
                        tx.transaction_body = body.into();
                        u.insert(
                            TxoRef(extra.transaction_id, 0),
                            EraCbor(Era::Dijkstra, encoded),
                        );
                    }
                    _ => {
                        let mut body = (*tx.transaction_body).clone();
                        let mut outputs = body.outputs.to_vec();
                        outputs[0] = with_reference(&outputs[0]);
                        body.outputs = pallas_codec::utils::MaybeIndefArray::Def(outputs);
                        tx.transaction_body = body.into();
                    }
                }
                let report = run(&tx, &u)
                    .expect("ledger permits guard-bearing native reference hashes in V3");
                assert_eq!(report.len(), 1);
                assert!(report[0].success, "{carrier} nested={nested}: {report:?}");
                assert_eq!(
                    report[0].units,
                    c::ExUnits {
                        mem: 18485,
                        steps: 4805428
                    }
                );
                let estimate =
                    estimate_tx(&MultiEraTx::from_dijkstra(&tx), &params(), &u, &slots()).unwrap();
                assert_eq!(estimate[0].units, report[0].units);
            });
        }
    }
}

#[test]
fn native_registration_missing_inputs_and_unrelated_utxos() {
    fixture(|tx, u| {
        for input in [
            &tx.transaction_body.inputs[0],
            &tx.transaction_body.reference_inputs.as_ref().unwrap()[0],
        ] {
            let mut missing = u.clone();
            missing.remove(&TxoRef(input.transaction_id, input.index as u32));
            error(run(&tx, &missing), "ResolvedInputNotFound");
        }
        let mut extra = u.clone();
        extra.insert(
            TxoRef([0; 32].into(), 0),
            EraCbor(Era::Dijkstra, vec![0xff]),
        );
        assert!(run(&tx, &extra).unwrap()[0].success);
    });
}
#[test]
fn native_registration_redeemer_presence_purpose_and_position() {
    fixture(|tx, u| {
        let mut missing = tx.clone();
        let mut w = (*missing.transaction_witness_set).clone();
        w.redeemer = None;
        missing.transaction_witness_set = w.into();
        error(run(&missing, &u), "RequiredRedeemersMismatch");
        for index in [1, u32::MAX] {
            let mut bad = tx.clone();
            change_redeemer(&mut bad, |k, _| k.index = index);
            error(run(&bad, &u), "ExtraneousRedeemer");
        }
        for tag in [
            n::RedeemerTag::Spend,
            n::RedeemerTag::Mint,
            n::RedeemerTag::Reward,
            n::RedeemerTag::Vote,
            n::RedeemerTag::Propose,
            n::RedeemerTag::Guarding,
        ] {
            let mut bad = tx.clone();
            change_redeemer(&mut bad, |k, _| k.tag = tag);
            error(run(&bad, &u), "ExtraneousRedeemer");
        }
        let mut shifted = tx.clone();
        let mut b = (*shifted.transaction_body).clone();
        let mut certificates = b.certificates.as_ref().unwrap().to_vec();
        certificates.insert(
            0,
            n::Certificate::Reg(n::StakeCredential::AddrKeyhash([0; 28].into()), 2000000),
        );
        b.certificates = Some(certificates.try_into().unwrap());
        shifted.transaction_body = b.into();
        change_redeemer(&mut shifted, |k, _| k.index = 1);
        let result = run(&shifted, &u).unwrap();
        assert!(result[0].success);
        assert_eq!(result[0].index, 1);
        change_redeemer(&mut shifted, |k, _| k.index = 0);
        error(run(&shifted, &u), "ExtraneousRedeemer");
    });
}
#[test]
fn native_registration_invalid_redeemer_and_budget() {
    fixture(|tx, u| {
        let mut bad = tx.clone();
        change_redeemer(&mut bad, |_, v| {
            v.data = super::data::Data::bytestring(vec![])
        });
        let result = run(&bad, &u).unwrap();
        assert!(
            result[0].success,
            "captured registration ignores redeemer data: {result:?}"
        );
        for (mem, remaining) in [(true, 0), (false, 0), (true, 18484), (false, 4805427)] {
            let mut exhausted = tx.clone();
            change_redeemer(&mut exhausted, |_, v| {
                let units = *v.ex_units;
                v.ex_units = if mem {
                    declared(remaining, units.steps)
                } else {
                    declared(units.mem, remaining)
                }
            });
            let result = run(&exhausted, &u).unwrap();
            assert!(!result[0].success, "{result:?}");
            assert!(result[0].failure_message.is_some());
        }
        let mut excess = tx.clone();
        change_redeemer(&mut excess, |_, v| {
            v.ex_units = declared(v.ex_units.mem, i64::MAX as u64)
        });
        assert!(run(&excess, &u).unwrap()[0].success);
    });
}
#[test]
fn native_registration_cost_model_is_applied_by_position() {
    fixture(|tx, u| {
        let original = run(&tx, &u).unwrap();
        let mut pp = params();
        let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
            unreachable!()
        };
        let costs = p
            .cost_models_for_script_languages
            .plutus_v3
            .as_mut()
            .unwrap();
        assert_eq!(costs.len(), 350);
        costs[29] += 1000; // V3 cekStartupCost-exBudgetCPU, a used historical coefficient.
        let changed =
            evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &pp, &u, &slots()).unwrap();
        assert_eq!(changed[0].units.steps, original[0].units.steps + 1000);
        assert!(
            !changed[0].success,
            "higher historical cost exceeds unchanged declared budget"
        );
        for len in [351, 369] {
            let mut pp = params();
            let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
                unreachable!()
            };
            p.cost_models_for_script_languages
                .plutus_v3
                .as_mut()
                .unwrap()
                .resize(len, 7);
            let result =
                evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &pp, &u, &slots()).unwrap();
            assert_eq!(result[0].units, original[0].units, "{len}");
            assert!(result[0].success, "{len}: {result:?}");
        }
        for len in [0, 29] {
            let mut pp = params();
            let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
                unreachable!()
            };
            p.cost_models_for_script_languages
                .plutus_v3
                .as_mut()
                .unwrap()
                .truncate(len);
            let result =
                evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &pp, &u, &slots()).unwrap();
            assert!(!result[0].success, "{len}: {result:?}");
        }
        let mut pp = params();
        let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
            unreachable!()
        };
        p.cost_models_for_script_languages.plutus_v3 = None;
        error(
            evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &pp, &u, &slots()),
            "CostModelNotFound",
        );
    });
}

#[test]
fn native_registration_builtin_inventory() {
    use amaru_uplc_native::{arena::Arena, binder::DeBruijn, flat, program::Program, term::Term};
    fixture(|tx, u| {
        let i = &tx.transaction_body.reference_inputs.as_ref().unwrap()[0];
        let raw = &u[&TxoRef(i.transaction_id, i.index as u32)].1;
        let output: n::TransactionOutput = minicbor::decode(raw).unwrap();
        let n::TransactionOutput::PostAlonzo(o) = output else {
            panic!()
        };
        let n::ScriptRef::PlutusV3Script(s) = &o.script_ref.as_ref().unwrap().0 else {
            panic!()
        };
        let bytes: pallas_codec::minicbor::bytes::ByteVec = minicbor::decode(s.as_ref()).unwrap();
        let arena = Arena::new();
        let program: &Program<DeBruijn> = flat::decode(
            &arena,
            &bytes,
            amaru_kernel::PlutusVersion::V3,
            amaru_kernel::ProtocolVersion::new(12, 0),
        )
        .unwrap()
        .0;
        let mut pending = vec![program.term];
        let mut names = std::collections::BTreeSet::new();
        while let Some(t) = pending.pop() {
            match t {
                Term::Builtin(f) => {
                    names.insert(format!("{f:?}"));
                }
                Term::Lambda { body, .. } | Term::Delay(body) | Term::Force(body) => {
                    pending.push(body)
                }
                Term::Apply { function, argument } => {
                    pending.push(function);
                    pending.push(argument);
                }
                Term::Constr { fields, .. } => pending.extend(*fields),
                Term::Case { constr, branches } => {
                    pending.push(constr);
                    pending.extend(*branches);
                }
                _ => (),
            }
        }
        println!("captured builtin inventory: {names:?}");
    });
}

fn script(source: &str) -> n::PlutusScript<3> {
    use amaru_uplc_native::{arena::Arena, flat, syn::parse_program};
    let arena = Arena::new();
    let p = parse_program(&arena, source, amaru_kernel::ProtocolVersion::new(12, 0))
        .into_result()
        .unwrap();
    n::PlutusScript(
        minicbor::to_vec(pallas_codec::minicbor::bytes::ByteVec::from(
            flat::encode(p).unwrap(),
        ))
        .unwrap()
        .into(),
    )
}
fn replace_script(
    tx: &mut n::Tx<'_>,
    u: &mut UtxoMap,
    script: Option<n::ScriptRef<'_>>,
    update_author: bool,
) {
    use pallas_traverse::ComputeHash;
    let i = &tx.transaction_body.reference_inputs.as_ref().unwrap()[0];
    let entry = u
        .get_mut(&TxoRef(i.transaction_id, i.index as u32))
        .unwrap();
    let mut o: n::TransactionOutput = minicbor::decode(&entry.1).unwrap();
    if update_author {
        let hash = match &script {
            Some(n::ScriptRef::PlutusV1Script(s)) => s.compute_hash(),
            Some(n::ScriptRef::PlutusV2Script(s)) => s.compute_hash(),
            Some(n::ScriptRef::PlutusV3Script(s)) => s.compute_hash(),
            Some(n::ScriptRef::PlutusV4Script(s)) => s.compute_hash(),
            _ => panic!(),
        };
        let mut b = (*tx.transaction_body).clone();
        b.certificates = Some(
            vec![n::Certificate::Reg(
                n::StakeCredential::ScriptHash(hash),
                2000000,
            )]
            .try_into()
            .unwrap(),
        );
        tx.transaction_body = b.into();
    }
    let n::TransactionOutput::PostAlonzo(ref mut output) = o else {
        panic!()
    };
    output.script_ref = script.map(pallas_codec::utils::CborWrap);
    entry.1 = minicbor::to_vec(o).unwrap();
}
#[test]
fn native_registration_script_presence_language_and_machine_failures() {
    fixture(|tx, u| {
        for s in [
            None,
            Some(n::ScriptRef::PlutusV3Script(script(
                "(program 1.1.0 (lam ctx (con unit ())))",
            ))),
        ] {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(&mut tx, &mut u, s, false);
            error(run(&tx, &u), "MissingRequiredScript");
        }
        for s in [
            n::ScriptRef::PlutusV1Script(n::PlutusScript(vec![0].into())),
            n::ScriptRef::PlutusV2Script(n::PlutusScript(vec![0].into())),
        ] {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(&mut tx, &mut u, Some(s.clone()), false);
            error(run(&tx, &u), "MissingRequiredScript");
            replace_script(&mut tx, &mut u, Some(s), true);
            error(run(&tx, &u), "CostModelNotFound");
        }
        let mut v4 = tx.clone();
        let mut v4_utxos = u.clone();
        replace_script(
            &mut v4,
            &mut v4_utxos,
            Some(v4_script("(program 1.1.0 (lam ctx (con unit ())))")),
            true,
        );
        error(run(&v4, &v4_utxos), "DijkstraCostModelNotFound(PlutusV4)");
        for source in [
            "(program 1.1.0 (lam ctx (error)))",
            "(program 1.1.0 (lam ctx (con integer 1)))",
        ] {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(
                &mut tx,
                &mut u,
                Some(n::ScriptRef::PlutusV3Script(script(source))),
                true,
            );
            assert!(!run(&tx, &u).unwrap()[0].success);
        }
        let mut tx = tx.clone();
        let mut u = u.clone();
        replace_script(
            &mut tx,
            &mut u,
            Some(n::ScriptRef::PlutusV3Script(script(
                "(program 1.1.0 (lam ctx [(lam ignore (con unit ())) [(builtin complementByteString) (con bytestring #00)]]))",
            ))),
            true,
        );
        assert!(run(&tx, &u).unwrap()[0].success);
    });
}
fn v4_script(source: &str) -> n::ScriptRef<'static> {
    n::ScriptRef::PlutusV4Script(n::PlutusScript(script(source).0))
}
fn v4_params() -> MultiEraProtocolParameters {
    let mut pp = params();
    let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
        unreachable!()
    };
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../test_data/dijkstra-plutus-v4/1896.json"
    ))
    .unwrap();
    p.cost_models_for_script_languages.plutus_v4 =
        Some(serde_json::from_value(fixture["plutus_v4"].clone()).unwrap());
    pp
}
#[test]
fn native_registration_runs_a_v4_script_on_the_v4_context() {
    // Unit when ctx is a list of at least four elements, which the V4 context is and the V3 context is not.
    let four = "(program 1.1.0 (lam ctx [(lam ignore (con unit ())) [(force (builtin headList)) [(force (builtin tailList)) [(force (builtin tailList)) [(force (builtin tailList)) [(builtin unListData) ctx]]]]]]))";
    fixture(|tx, u| {
        let run = |script: n::ScriptRef<'static>| {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(&mut tx, &mut u, Some(script), true);
            evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &v4_params(), &u, &slots())
        };
        let unit = run(v4_script("(program 1.1.0 (lam ctx (con unit ())))")).unwrap();
        assert!(unit[0].success, "{unit:?}");
        let failing = run(v4_script("(program 1.1.0 (lam ctx (error)))")).unwrap();
        assert!(!failing[0].success, "{failing:?}");
        let v4 = run(v4_script(four)).unwrap();
        assert!(v4[0].success, "{v4:?}");
        let v3 = run(n::ScriptRef::PlutusV3Script(script(four))).unwrap();
        assert!(!v3[0].success, "{v3:?}");
    });
}
#[test]
fn native_registration_refuses_a_pointer_output_in_a_v4_context_only() {
    use crate::phase1::dijkstra_ledger::Level;
    use crate::utils::ContextFailure;
    use crate::utils::dijkstra_context::{Untranslatable, check_translatable};
    use pallas_addresses::{
        Network, Pointer, ShelleyAddress, ShelleyDelegationPart, ShelleyPaymentPart,
    };
    fixture(|tx, u| {
        let unit = "(program 1.1.0 (lam ctx (con unit ())))";
        let run = |script: n::ScriptRef<'static>| {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(&mut tx, &mut u, Some(script), true);
            let mut b = (*tx.transaction_body).clone();
            let mut outputs = b.outputs.to_vec();
            let address = ShelleyAddress::new(
                Network::Testnet,
                ShelleyPaymentPart::Key([0; 28].into()),
                ShelleyDelegationPart::Pointer(Pointer::new(1, 2, 3)),
            );
            outputs.push(n::TransactionOutput::PostAlonzo(
                n::PostAlonzoTransactionOutput {
                    address: address.to_vec().into(),
                    value: coin_value(1),
                    datum_option: None,
                    script_ref: None,
                }
                .into(),
            ));
            b.outputs = pallas_codec::utils::MaybeIndefArray::Def(outputs);
            let level = Level::top(&b, Hash::new([0; 32]));
            let held = |language| check_translatable(&language, &level, &[], &[]);
            let held = (held(n::Language::PlutusV3), held(n::Language::PlutusV4));
            tx.transaction_body = b.into();
            let report =
                evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &v4_params(), &u, &slots());
            (report, held)
        };
        let (v3, held) = run(n::ScriptRef::PlutusV3Script(script(unit)));
        let v3 = v3.unwrap();
        assert!(v3[0].success, "{v3:?}");
        assert_eq!(
            held,
            (Ok(()), Err(Untranslatable(ContextFailure::PointerAddress)))
        );
        error(run(v4_script(unit)).0, "pointer address");
    });
}
#[test]
fn native_registration_refuses_a_byron_or_reward_account_output_in_every_context() {
    use crate::phase1::dijkstra_ledger::Level;
    use crate::utils::ContextFailure;
    use crate::utils::dijkstra_context::{Untranslatable, check_translatable};
    use pallas_addresses::byron::{AddrType, AddressPayload, ByronAddress};
    let byron = ByronAddress::from(AddressPayload {
        root: [0; 28].into(),
        attributes: vec![].into(),
        addrtype: AddrType::PubKey,
    })
    .to_vec();
    let reward = [vec![0xe0], vec![0x55; 28]].concat();
    fixture(|tx, u| {
        let unit = "(program 1.1.0 (lam ctx (con unit ())))";
        for (address, part) in [
            (byron, ContextFailure::ByronAddress),
            (reward, ContextFailure::RewardAccountAddress),
        ] {
            for s in [n::ScriptRef::PlutusV3Script(script(unit)), v4_script(unit)] {
                let mut tx = tx.clone();
                let mut u = u.clone();
                replace_script(&mut tx, &mut u, Some(s), true);
                let mut b = (*tx.transaction_body).clone();
                let mut outputs = b.outputs.to_vec();
                outputs.push(n::TransactionOutput::PostAlonzo(
                    n::PostAlonzoTransactionOutput {
                        address: address.clone().into(),
                        value: coin_value(1),
                        datum_option: None,
                        script_ref: None,
                    }
                    .into(),
                ));
                b.outputs = pallas_codec::utils::MaybeIndefArray::Def(outputs);
                let level = Level::top(&b, Hash::new([0; 32]));
                for language in [n::Language::PlutusV3, n::Language::PlutusV4] {
                    let held = check_translatable(&language, &level, &[], &[]);
                    assert_eq!(held, Err(Untranslatable(part)));
                }
                tx.transaction_body = b.into();
                let report = evaluate_multi_era_tx(
                    &MultiEraTx::from_dijkstra(&tx),
                    &v4_params(),
                    &u,
                    &slots(),
                );
                error(report, &format!("DijkstraInvalid(\"{part}\")"));
            }
        }
    });
}
fn with_v4_guard(tx: &mut n::Tx<'_>, u: &mut UtxoMap) -> Hash<28> {
    use pallas_traverse::ComputeHash;
    let n::ScriptRef::PlutusV4Script(script) = v4_script("(program 1.1.0 (lam ctx (con unit ())))")
    else {
        unreachable!()
    };
    let hash = script.compute_hash();
    replace_script(tx, u, Some(n::ScriptRef::PlutusV4Script(script)), true);
    let mut b = (*tx.transaction_body).clone();
    b.guards = Some(n::Guards::Credentials(
        vec![n::StakeCredential::ScriptHash(hash)]
            .try_into()
            .unwrap(),
    ));
    tx.transaction_body = b.into();
    hash
}
fn add_redeemer(tx: &mut n::Tx<'_>, key: n::RedeemersKey) {
    let mut w = (*tx.transaction_witness_set).clone();
    let mut redeemers = w.redeemer.as_ref().unwrap().0.clone();
    let value = redeemers.values().next().unwrap().clone();
    redeemers.insert(key, value);
    w.redeemer = Some(n::Redeemers(redeemers).into());
    tx.transaction_witness_set = w.into();
}
const GUARDING: n::RedeemersKey = n::RedeemersKey {
    tag: n::RedeemerTag::Guarding,
    index: 0,
};
#[test]
fn native_registration_runs_a_v4_guarding_redeemer_of_a_batch() {
    fixture(|mut tx, mut u| {
        with_v4_guard(&mut tx, &mut u);
        let evaluate = |tx: &n::Tx<'_>| {
            evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(tx), &v4_params(), &u, &slots())
        };
        error(evaluate(&tx), "RequiredRedeemersMismatch");
        add_redeemer(&mut tx, GUARDING);
        let report = evaluate(&tx).unwrap();
        let guarding = report
            .iter()
            .find(|r| (r.tag, r.index) == (MultiEraRedeemerTag::Guarding, 0))
            .unwrap_or_else(|| panic!("{report:?}"));
        assert!(guarding.success, "{report:?}");
        let sub: n::SubTransaction =
            minicbor::decode(&[0x83, 0xa2, 0x00, 0x80, 0x01, 0x80, 0xa0, 0xf6]).unwrap();
        let mut b = (*tx.transaction_body).clone();
        b.sub_transactions = n::NonEmptySet::from_vec(vec![sub]);
        tx.transaction_body = b.into();
        let report = evaluate(&tx).unwrap();
        assert!(
            report
                .iter()
                .all(|r| r.success && r.sub_transaction.is_none()),
            "{report:?}"
        );
    });
}
#[test]
fn native_registration_gives_only_a_top_level_guard_the_batch_view() {
    use crate::phase1::dijkstra_ledger::Level;
    use crate::utils::dijkstra_context::{LEGACY_IN_SUB, check_translatable};
    use c::PlutusData;
    fixture(|mut tx, mut u| {
        with_v4_guard(&mut tx, &mut u);
        add_redeemer(&mut tx, GUARDING);
        let mut sub: n::SubTransaction =
            minicbor::decode(&[0x83, 0xa2, 0x00, 0x80, 0x01, 0x80, 0xa0, 0xf6]).unwrap();
        let level = Level::sub(&sub.sub_transaction_body, Hash::new([0; 32]), 0);
        assert_eq!(
            check_translatable(&n::Language::PlutusV3, &level, &[], &[]),
            Err(LEGACY_IN_SUB)
        );
        assert_eq!(
            check_translatable(&n::Language::PlutusV4, &level, &[], &[]),
            Ok(())
        );
        let mut body = (*sub.sub_transaction_body).clone();
        body.guards = tx.transaction_body.guards.clone();
        sub.sub_transaction_body = body.into();
        let redeemers = &tx.transaction_witness_set.redeemer.as_ref().unwrap().0;
        let value = redeemers.values().next().unwrap().clone();
        let mut w = (*sub.transaction_witness_set).clone();
        w.redeemer = Some(n::Redeemers([(GUARDING, value)].into_iter().collect()).into());
        sub.transaction_witness_set = w.into();
        let mut b = (*tx.transaction_body).clone();
        b.sub_transactions = n::NonEmptySet::from_vec(vec![sub]);
        tx.transaction_body = b.into();
        let tx = MultiEraTx::from_dijkstra(&tx);
        let report = evaluate_multi_era_tx(&tx, &v4_params(), &u, &slots()).unwrap();
        let levels: Vec<_> = report
            .iter()
            .filter(|r| r.tag == MultiEraRedeemerTag::Guarding)
            .map(|r| (r.sub_transaction, r.success))
            .collect();
        assert_eq!(levels, [(Some(0), true), (None, true)], "{report:?}");
        let time = super::dijkstra::linear_time(&slots()).unwrap();
        let runs = super::dijkstra::runs(&tx, &v4_params(), &u, &time, false).unwrap();
        let view = |sub: Option<u32>| {
            let run = runs
                .iter()
                .find(|r| r.sub == sub && r.tag == n::RedeemerTag::Guarding)
                .unwrap();
            let PlutusData::Array(context) = &run.args[0] else {
                panic!("{:?}", run.args[0])
            };
            let PlutusData::Constr(info) = &context[2] else {
                panic!("{:?}", context[2])
            };
            info.fields[1].clone()
        };
        let none = None::<PlutusData>.to_plutus_data();
        assert_eq!(view(Some(0)), none);
        assert_ne!(view(None), none);
    });
}
#[test]
fn native_registration_guarding_info_splits_the_mint_and_reads_the_guard_datum() {
    use pallas_codec::utils::{KeepRaw, NonZeroInt, Nullable};
    use pallas_traverse::ComputeHash;
    fixture(|mut tx, mut u| {
        let hash = with_v4_guard(&mut tx, &mut u);
        let native = minicbor::to_vec(n::NativeScript::ScriptAll(vec![])).unwrap();
        let native: KeepRaw<'_, n::NativeScript> = minicbor::decode(&native).unwrap();
        let native = native.to_owned();
        let policy = native.compute_hash();
        add_redeemer(&mut tx, GUARDING);
        add_redeemer(
            &mut tx,
            n::RedeemersKey {
                tag: n::RedeemerTag::Mint,
                index: u32::from(policy < hash),
            },
        );
        let mut w = (*tx.transaction_witness_set).clone();
        w.native_script = n::NonEmptySet::from_vec(vec![native]);
        tx.transaction_witness_set = w.into();
        let amount = |x: i64| NonZeroInt::try_from(x).unwrap();
        let assets = |xs: &[(&[u8], i64)]| -> BTreeMap<_, _> {
            xs.iter()
                .map(|(name, x)| (name.to_vec().into(), amount(*x)))
                .collect()
        };
        let key = n::StakeCredential::AddrKeyhash([0; 28].into());
        let account = [&[0xe0][..], &[4; 28]].concat();
        let mut b = (*tx.transaction_body).clone();
        b.mint = Some(BTreeMap::from([
            (hash, assets(&[(b"a", 1), (b"b", -2)])),
            (policy, assets(&[(b"c", 5)])),
        ]));
        b.required_top_level_guards = Some(BTreeMap::from([
            (key.clone(), Nullable::Null),
            (
                n::StakeCredential::ScriptHash(hash),
                Nullable::Some(7u64.to_plutus_data()),
            ),
        ]));
        b.starting_account_balance_intervals = Some(BTreeMap::from([(
            account.into(),
            n::AccountBalanceInterval::Exact(9),
        )]));
        tx.transaction_body = b.into();
        let time = dijkstra::linear_time(&slots()).unwrap();
        let runs = dijkstra::runs(
            &MultiEraTx::from_dijkstra(&tx),
            &v4_params(),
            &u,
            &time,
            false,
        )
        .unwrap();
        let run = runs
            .iter()
            .find(|r| r.tag == n::RedeemerTag::Guarding)
            .unwrap();
        let items = |x: &c::PlutusData| match x {
            c::PlutusData::Array(xs) => xs.clone().to_vec(),
            c::PlutusData::Constr(x) => x.fields.clone().to_vec(),
            other => panic!("{other:?}"),
        };
        let context = items(&run.args[0]);
        let info = items(&context[2]);
        let top = items(&items(&info[1])[0]);
        let simplified = items(&top[3]);
        let mint = |x: c::Mint| MintValue { mint_value: x }.to_plutus_data();
        assert_eq!(
            [&simplified[4], &simplified[5]],
            [
                &mint(BTreeMap::from([
                    (hash, assets(&[(b"a", 1)])),
                    (policy, assets(&[(b"c", 5)])),
                ])),
                &mint(BTreeMap::from([(hash, assets(&[(b"b", -2)]))])),
            ],
            "mints, then burns, without the policy left empty"
        );
        assert_eq!(
            simplified[11],
            c::PlutusData::Array(pallas_codec::utils::MaybeIndefArray::Def(vec![
                n::StakeCredential::ScriptHash(hash).to_plutus_data(),
                key.to_plutus_data(),
            ])),
            "required guard credentials, script first"
        );
        let id = items(&context[0])[0].clone();
        assert_eq!(
            top[1],
            c::PlutusData::Map(pallas_codec::utils::KeyValuePairs::Def(vec![(
                id,
                7u64.to_plutus_data()
            )])),
            "the datum the transaction gives its guard, by transaction id"
        );
        assert_eq!(
            top[2],
            c::PlutusData::Map(pallas_codec::utils::KeyValuePairs::Def(vec![(
                n::StakeCredential::AddrKeyhash([4; 28].into()).to_plutus_data(),
                wrap_multiple_with_constr(3, vec![9u64.to_plutus_data()]),
            )])),
            "starting account balance intervals"
        );
    });
}
#[test]
fn native_registration_runs_beside_a_v1_or_v2_script_it_does_not_need() {
    fixture(|tx, u| {
        for s in [
            n::ScriptRef::PlutusV1Script(n::PlutusScript(vec![0].into())),
            n::ScriptRef::PlutusV2Script(n::PlutusScript(vec![0].into())),
        ] {
            let mut u = u.clone();
            let i = tx.transaction_body.inputs.iter().next().unwrap();
            let entry = u
                .get_mut(&TxoRef(i.transaction_id, i.index as u32))
                .unwrap();
            let o: n::TransactionOutput = minicbor::decode(&entry.1).unwrap();
            let n::TransactionOutput::Legacy(legacy) = o else {
                panic!()
            };
            let pallas_primitives::alonzo::Value::Coin(coin) = legacy.amount else {
                panic!()
            };
            let o = n::TransactionOutput::PostAlonzo(
                n::PostAlonzoTransactionOutput {
                    address: legacy.address.clone(),
                    value: coin_value(coin),
                    datum_option: None,
                    script_ref: Some(pallas_codec::utils::CborWrap(s)),
                }
                .into(),
            );
            entry.1 = minicbor::to_vec(o).unwrap();
            let r = run(&tx, &u).unwrap();
            assert!(r[0].success, "{r:?}");
        }
    });
}
#[test]
fn native_registration_synthetic_validator_reads_redeemer() {
    fixture(|mut tx, mut u| {
        // ctx is Constr 0 [txInfo, redeemer, scriptInfo]. Require integer 42.
        let s = integer_validator(&field("ctx", 1), 42);
        replace_script(&mut tx, &mut u, Some(n::ScriptRef::PlutusV3Script(s)), true);
        for value in [42, 41] {
            change_redeemer(&mut tx, |_, v| {
                v.data = super::data::Data::integer(n::BigInt::Int(value.into()))
            });
            let r = run(&tx, &u).unwrap();
            assert_eq!(r[0].success, value == 42, "{r:?}");
        }
    });
}
#[test]
fn native_registration_features_and_protocols() {
    fixture(|tx, u| {
        for version in [(9, 0), (11, 0), (12, 1), (13, 0)] {
            let mut pp = params();
            let MultiEraProtocolParameters::Dijkstra(p) = &mut pp else {
                unreachable!()
            };
            p.protocol_version = version;
            error(
                evaluate_multi_era_tx(&MultiEraTx::from_dijkstra(&tx), &pp, &u, &slots()),
                "protocol version (requires 12.0)",
            );
        }
        for feature in 1..15 {
            let mut changed = tx.clone();
            let mut b = (*changed.transaction_body).clone();
            let expected = match feature {
                1 => {
                    b.direct_deposits = Some(Default::default());
                    "evaluates"
                }
                2 => {
                    b.account_balance_intervals = Some(Default::default());
                    "evaluates"
                }
                3 => {
                    b.starting_account_balance_intervals = Some(Default::default());
                    "evaluates"
                }
                4 => {
                    let n::Certificate::Reg(registered, _) = &b.certificates.as_ref().unwrap()[0]
                    else {
                        unreachable!()
                    };
                    b.guards = Some(n::Guards::Credentials(
                        vec![registered.clone()].try_into().unwrap(),
                    ));
                    "script guards"
                }
                5 => {
                    b.treasury_value = Some(1);
                    "evaluates"
                }
                6 => {
                    b.donation = Some(
                        pallas_primitives::PositiveCoin::try_from(1)
                            .unwrap()
                            .try_into()
                            .unwrap(),
                    );
                    "evaluates"
                }
                7 => {
                    b.certificates = Some(
                        vec![n::Certificate::UnReg(
                            n::StakeCredential::ScriptHash([0; 28].into()),
                            2000000,
                        )]
                        .try_into()
                        .unwrap(),
                    );
                    "MissingRequiredScript"
                }
                8 => {
                    let mut references = b.reference_inputs.clone().unwrap().to_vec();
                    references.push(b.inputs[0].clone());
                    b.reference_inputs = Some(references.try_into().unwrap());
                    "inputs that are also reference inputs"
                }
                9 => {
                    b.required_top_level_guards = Some(Default::default());
                    "evaluates"
                }
                10 => {
                    b.mint = Some(Default::default());
                    "evaluates"
                }
                11 => {
                    b.withdrawals = Some(Default::default());
                    "evaluates"
                }
                12 => {
                    b.voting_procedures = Some(c::VotingProcedures::default().try_into().unwrap());
                    "evaluates"
                }
                13 => {
                    b.validity_interval_start = Some(u64::MAX);
                    "Overflow"
                }
                _ => {
                    b.inputs = vec![b.inputs[0].clone(), b.inputs[0].clone()].into();
                    "duplicate input"
                }
            };
            changed.transaction_body = b.into();
            if expected == "evaluates" {
                assert!(run(&changed, &u).unwrap()[0].success);
            } else {
                error(run(&changed, &u), expected);
            }
        }
    });
}

// UPLC helpers are only for synthetic context-sensitive validators.
fn field(value: &str, index: usize) -> String {
    let mut list = format!("[(force (force (builtin sndPair))) [(builtin unConstrData) {value}]]");
    for _ in 0..index {
        list = format!("[(force (builtin tailList)) {list}]");
    }
    format!("[(force (builtin headList)) {list}]")
}
fn integer_validator(data: &str, expected: u64) -> n::PlutusScript<3> {
    let condition =
        format!("[[(builtin equalsInteger) [(builtin unIData) {data}]] (con integer {expected})]");
    script(&format!(
        "(program 1.1.0 (lam ctx (force [[[(force (builtin ifThenElse)) {condition}] (delay (con unit ()))] (delay (error))])))"
    ))
}
#[test]
fn native_guard_reference_hash_reaches_v3_script() {
    use pallas_codec::utils::{CborWrap, KeepRaw};
    use pallas_traverse::OriginalHash;
    // Nonminimal native CBOR, intentionally distinct from semantic re-encoding.
    let bytes = hex::decode(format!("980218068200581c{}", "02".repeat(28))).unwrap();
    let native: KeepRaw<'_, n::NativeScript> = minicbor::decode(&bytes).unwrap();
    let original_hash = native.original_hash();
    let canonical = minicbor::to_vec(&*native).unwrap();
    let canonical_hash = minicbor::decode::<KeepRaw<'_, n::NativeScript>>(&canonical)
        .unwrap()
        .original_hash();
    assert_ne!(original_hash, canonical_hash);
    for (expected, accepts) in [(original_hash, true), (canonical_hash, false)] {
        fixture(|mut tx, mut u| {
            let mut body = (*tx.transaction_body).clone();
            let view = pallas_traverse::MultiEraOutput::from_dijkstra(&body.outputs[0]);
            let carried = n::TransactionOutput::PostAlonzo(
                n::PostAlonzoTransactionOutput {
                    address: view.address().unwrap().to_vec().into(),
                    value: view.value().into_conway().try_into().unwrap(),
                    datum_option: None,
                    script_ref: Some(CborWrap(n::ScriptRef::NativeScript(
                        native.clone().to_owned(),
                    ))),
                }
                .into(),
            );
            assert!(view.datum().is_none());
            let mut outputs = body.outputs.to_vec();
            outputs[0] = carried;
            body.outputs = pallas_codec::utils::MaybeIndefArray::Def(outputs);
            tx.transaction_body = body.into();
            let outputs = field(&field("ctx", 0), 2);
            let first = format!("[(force (builtin headList)) [(builtin unListData) {outputs}]]");
            let hash = field(&field(&first, 3), 0);
            let condition = format!(
                "[[(builtin equalsByteString) [(builtin unBData) {hash}]] (con bytestring #{expected})]"
            );
            let validator = script(&format!(
                "(program 1.1.0 (lam ctx (force [[[(force (builtin ifThenElse)) {condition}] (delay (con unit ()))] (delay (error))])))"
            ));
            replace_script(
                &mut tx,
                &mut u,
                Some(n::ScriptRef::PlutusV3Script(validator)),
                true,
            );
            assert_eq!(run(&tx, &u).unwrap()[0].success, accepts);
        });
    }
}

#[test]
fn native_post_bootstrap_context_reaches_script() {
    fixture(|mut tx, mut u| {
        // Active Certifying[1] -> Reg[1] -> Just[0] -> 2,000,000.
        let amount = field(&field(&field(&field("ctx", 2), 1), 1), 0);
        replace_script(
            &mut tx,
            &mut u,
            Some(n::ScriptRef::PlutusV3Script(integer_validator(
                &amount, 2000000,
            ))),
            true,
        );
        assert!(run(&tx, &u).unwrap()[0].success);
    });
}
#[test]
fn native_registration_resolves_synthetic_earlier_era_outputs() {
    use pallas_primitives::{alonzo, babbage};
    // Fresh synthetic outputs, not native captured CBOR with altered era
    // labels.
    let output = alonzo::TransactionOutput {
        address: [vec![0x60], vec![0x55; 28]].concat().into(),
        amount: alonzo::Value::Coin(50),
        datum_hash: None,
    };
    let earlier = [
        EraCbor(Era::Alonzo, minicbor::to_vec(&output).unwrap()),
        EraCbor(
            Era::Babbage,
            minicbor::to_vec(babbage::TransactionOutput::Legacy(output.clone().into())).unwrap(),
        ),
        EraCbor(
            Era::Conway,
            minicbor::to_vec(c::TransactionOutput::Legacy(output.into())).unwrap(),
        ),
    ];
    fixture(|mut tx, mut u| {
        // Synthetic phase-two-only transaction; signatures and balance are not
        // claims.
        replace_script(
            &mut tx,
            &mut u,
            Some(n::ScriptRef::PlutusV3Script(script(
                "(program 1.1.0 (lam ctx (con unit ())))",
            ))),
            true,
        );
        let key = TxoRef([0x77; 32].into(), 0);
        let mut body = (*tx.transaction_body).clone();
        body.inputs = vec![n::TransactionInput::new(key.0, 0)].try_into().unwrap();
        tx.transaction_body = body.into();
        for output in earlier {
            let era = output.0;
            let bytes = output.1.clone();
            u.insert(key.clone(), output);
            assert!(run(&tx, &u).unwrap()[0].success);
            assert_eq!(u[&key].0, era);
            assert_eq!(u[&key].1, bytes);
        }
    });
}
#[test]
fn native_registration_refuses_a_spent_input_at_a_reward_account() {
    use pallas_primitives::alonzo;
    let output = alonzo::TransactionOutput {
        address: [vec![0xe0], vec![0x55; 28]].concat().into(),
        amount: alonzo::Value::Coin(50),
        datum_hash: None,
    };
    fixture(|mut tx, mut u| {
        replace_script(
            &mut tx,
            &mut u,
            Some(n::ScriptRef::PlutusV3Script(script(
                "(program 1.1.0 (lam ctx (con unit ())))",
            ))),
            true,
        );
        let key = TxoRef([0x77; 32].into(), 0);
        let mut body = (*tx.transaction_body).clone();
        body.inputs = vec![n::TransactionInput::new(key.0, 0)].try_into().unwrap();
        tx.transaction_body = body.into();
        u.insert(
            key,
            EraCbor(Era::Alonzo, minicbor::to_vec(&output).unwrap()),
        );
        error(run(&tx, &u), "DijkstraInvalid(\"input address\")");
    });
}

#[test]
fn native_registration_excludes_collateral_and_unrelated_script_sources() {
    fixture(|mut tx, u| {
        let mut b = (*tx.transaction_body).clone();
        b.collateral = b.reference_inputs.take();
        tx.transaction_body = b.into();
        // The original script output is still in UTxO and is now collateral
        // only.
        error(run(&tx, &u), "MissingRequiredScript");
    });
}
#[test]
fn native_registration_invalid_script_encoding_and_witness_scripts() {
    fixture(|tx, u| {
        for (bytes, expected) in [(vec![1], "DecodeError"), (vec![0x41, 0xff], "FlatDecode")] {
            let mut tx = tx.clone();
            let mut u = u.clone();
            replace_script(
                &mut tx,
                &mut u,
                Some(n::ScriptRef::PlutusV3Script(n::PlutusScript(bytes.into()))),
                true,
            );
            error(run(&tx, &u), expected);
        }
        for language in [1, 2, 3] {
            let mut tx = tx.clone();
            let mut w = (*tx.transaction_witness_set).clone();
            match language {
                1 => {
                    w.plutus_v1_script =
                        Some(vec![n::PlutusScript(vec![0].into())].try_into().unwrap())
                }
                2 => {
                    w.plutus_v2_script =
                        Some(vec![n::PlutusScript(vec![0].into())].try_into().unwrap())
                }
                _ => {
                    w.plutus_v3_script =
                        Some(vec![n::PlutusScript(vec![0].into())].try_into().unwrap())
                }
            };
            tx.transaction_witness_set = w.into();
            error(run(&tx, &u), "DecodeError");
        }
    });
}

#[test]
fn native_registration_protocol12_bytestring_operand_boundary() {
    fixture(|mut tx, mut u| {
        // Build 131,072 bytes inside a small script. Protocol-12 semantics E
        // rejects this argument to blake2b_256 (limit 65,536 bytes).
        let mut body = "[(builtin blake2b_256) bytes]".to_string();
        for _ in 0..17 {
            body = format!("[(lam bytes {body}) [[(builtin appendByteString) bytes] bytes]]");
        }
        let source = format!(
            "(program 1.1.0 (lam ctx [(lam ignored (con unit ())) [(lam bytes {body}) (con bytestring #00)]]))"
        );
        replace_script(
            &mut tx,
            &mut u,
            Some(n::ScriptRef::PlutusV3Script(script(&source))),
            true,
        );
        change_redeemer(&mut tx, |_, v| v.ex_units = declared(1000000, 1000000000));
        let r = run(&tx, &u).unwrap();
        assert!(
            !r[0].success,
            "protocol-12 must reject oversized builtin operand: {r:?}"
        );
    });
}

/// Exports the extracted CLI comparison artifacts to `MUSASHI_EVAL_EXPORT`, or to a temporary directory when it is unset.
#[test]
fn export_registration_cli_comparison() {
    fixture(|mut tx, mut u| {
        let root = std::env::var_os("MUSASHI_EVAL_EXPORT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("musashi-eval-export-{}", std::process::id()))
            });
        if let Ok(source) = std::env::var("MUSASHI_EVAL_SCRIPT") {
            replace_script(
                &mut tx,
                &mut u,
                Some(n::ScriptRef::PlutusV3Script(script(&source))),
                true,
            );
            change_redeemer(&mut tx, |_, v| {
                v.ex_units = declared(16_500_000, 10_000_000_000)
            });
        }
        let directory = root;
        std::fs::create_dir_all(&directory).unwrap();
        let write = |name: &str, value: serde_json::Value| {
            std::fs::write(
                directory.join(name),
                serde_json::to_vec_pretty(&value).unwrap(),
            )
            .unwrap();
        };
        assert!(tx.transaction_body.validity_interval_start.is_none());
        assert!(tx.transaction_body.ttl.is_none());
        println!(
            "original validity: {:?} {:?}",
            tx.transaction_body.validity_interval_start, tx.transaction_body.ttl
        );
        let body = &tx.transaction_body;
        let witnesses = &tx.transaction_witness_set;
        // The node mempool envelope has four elements; the captured block form
        // omits null auxiliary data. Original body and witness CBOR are
        // retained.
        let success = matches!(
            tx.form,
            n::TxForm::Block { success: true } | n::TxForm::Mempool
        );
        let bytes = minicbor::to_vec((body, witnesses, success, None::<u8>)).unwrap();
        write(
            "settings.tx.json",
            serde_json::json!({"type":"Tx DijkstraEra","description":"Extracted original settings registration; no submission","cborHex":hex::encode(bytes)}),
        );
        let mut outputs = serde_json::Map::new();
        for (reference, raw) in &u {
            let output = pallas_traverse::MultiEraOutput::decode(raw.0, &raw.1).unwrap();
            let script = match output.multi_era_script_ref() {
                Some(pallas_traverse::MultiEraScriptRef::Dijkstra(s)) => match &*s {
                    n::ScriptRef::PlutusV3Script(s) => {
                        serde_json::json!({"scriptLanguage":"PlutusScriptV3","script":{"type":"PlutusScriptV3","description":"Original captured script","cborHex":hex::encode(s.as_ref())}})
                    }
                    _ => panic!(),
                },
                None => serde_json::Value::Null,
                _ => panic!(),
            };
            outputs.insert(
                format!("{}#{}", reference.0, reference.1),
                serde_json::json!({
                    "address":output.address().unwrap().to_bech32().unwrap(),
                    "value":{"lovelace":output.value().coin()},"datum":null,"datumhash":null,
                    "inlineDatum":null,"inlineDatumhash":null,"referenceScript":script
                }),
            );
        }
        write("settings.utxos.json", outputs.into());
        let result = match run(&tx, &u) {
            Ok(report) => {
                serde_json::json!({"success":report[0].success,"memory":report[0].units.mem,"steps":report[0].units.steps,"failure":report[0].failure_message})
            }
            Err(error) => serde_json::json!({"error":format!("{error:?}")}),
        };
        write("pallas-result.json", result);
    });
}

#[path = "dijkstra_estimation_tests.rs"]
mod estimation_tests;

#[test]
fn native_builtin_reports_preserve_historical_time() {
    fixture(|tx, utxos| {
        let tx = MultiEraTx::from_dijkstra(&tx);
        let slots = slots();
        let time = crate::utils::DijkstraTimeContext::new(
            vec![crate::utils::EraTime {
                start_slot: slots.zero_slot,
                start_time_ms: slots.zero_time,
                slot_length_ms: slots.slot_length,
            }],
            crate::utils::ForecastHorizon::Unbounded,
        )
        .unwrap();
        let ordinary = estimate_tx_calls(&tx, &params(), &utxos, &slots).unwrap();
        let historical = estimate_tx_calls_with_time(&tx, &params(), &utxos, &time).unwrap();
        assert!(!ordinary.is_empty());
        assert_eq!(ordinary.len(), historical.len());
        for ((expected, calls), (actual, historical_calls)) in ordinary.iter().zip(&historical) {
            assert!(expected.success && actual.success);
            assert_eq!(expected.units, actual.units);
            assert!(!calls.is_empty());
            assert_eq!(calls, historical_calls);
        }
    });
}
#[test]
fn a_v3_context_holds_every_key_of_a_dijkstra_parameter_update() {
    use c::PlutusData;
    use data::Data;
    use pallas_codec::utils::Nullable;
    let proposed = |update: n::ProtocolParamUpdate| {
        let mut entries = None;
        fixture(|mut tx, u| {
            let mut b = (*tx.transaction_body).clone();
            b.proposal_procedures = n::NonEmptySet::from_vec(vec![n::ProposalProcedure {
                deposit: 0,
                reward_account: [vec![0xe0], vec![1; 28]].concat().into(),
                gov_action: n::GovAction::ParameterChange(None, Box::new(update), None),
                anchor: c::Anchor {
                    url: String::new(),
                    content_hash: [0; 32].into(),
                },
            }]);
            tx.transaction_body = b.into();
            let time = dijkstra::linear_time(&slots()).unwrap();
            let tx = MultiEraTx::from_dijkstra(&tx);
            let runs = dijkstra::runs(&tx, &params(), &u, &time, false).unwrap();
            let field = |data: &PlutusData, index: usize| {
                let PlutusData::Constr(x) = data else {
                    panic!("{data:?}")
                };
                x.fields[index].clone()
            };
            let PlutusData::Array(proposals) = field(&field(&runs[0].args[0], 0), 13) else {
                panic!("{:?}", runs[0].args[0])
            };
            entries = Some(field(&field(&proposals[0], 2), 1));
        });
        entries.unwrap()
    };
    let key = |key: u64, value: PlutusData| (key.to_plutus_data(), value);
    let mut update: n::ProtocolParamUpdate = minicbor::decode(&[0xa0]).unwrap();
    update.minfee_a = Some(44);
    assert_eq!(
        proposed(update.clone()),
        Data::map(vec![key(0, 44u64.to_plutus_data())])
    );
    update.peras_cert_boost = Some(7);
    update.peras_bootstrap_round = Some(Nullable::Null);
    assert_eq!(
        proposed(update),
        Data::map(vec![
            key(0, 44u64.to_plutus_data()),
            key(51, 7u64.to_plutus_data()),
            key(53, wrap_multiple_with_constr(1, vec![])),
        ])
    );
}
